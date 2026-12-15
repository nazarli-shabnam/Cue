"""Feeds each channel's audio to its own engine stream on ONE worker thread (the native engine is not shared across
threads), applies the echo gate and turns line updates into `transcript` events."""
import logging
import queue
import threading
import time
from collections.abc import Callable

import numpy as np

from .capture import AudioError
from .engine import Engine, Stream
from .gate import EchoGate
from .types import Source

log = logging.getLogger(__name__)

Emit = Callable[[str, dict], None]
JOIN_S = 5.0  # how long stop waits for each thread before it stops waiting
FEED_TICK_S = 0.06  # audio is handed to the engine in ~60 ms batches
WATCH_S = 3.0  # how often device sources are asked whether their device went away or changed
MAX_DEAD_RESTARTS = 3  # restarts in a row that brought no audio before capture is given up


class Pipeline:
    def __init__(self, engine: Engine, sources: dict[str, Source], emit: Emit):
        """`sources` maps a channel ('me' or 'remote') to an unstarted source."""
        self.engine, self.sources, self.emit = engine, sources, emit
        self._q: dict[str, queue.Queue[np.ndarray]] = {c: queue.Queue() for c in sources}
        self._streams: dict[str, Stream] = {}
        self._gate = EchoGate()
        self._shown: set[tuple[str, int]] = set()  # mic lines whose interim text reached the HUD and are not final yet
        self._retracted: set[tuple[str, int]] = set()  # mic lines taken back as echo; nothing more is emitted for them
        self._stop = threading.Event()
        self._lock = threading.Lock()  # one start, stop or restart at a time: a stop waits for a start in progress and undoes it
        self._error: str | None = None  # set by the watchdog; the worker (sole owner of the streams) reports it
        self._thread: threading.Thread | None = None
        # The engine is closed once, and never while the worker may still be inside it: if stop gives up waiting, the worker closes it.
        self._engine_lock = threading.Lock()
        self._worker_exited = True  # False from the moment the worker starts until it has finished
        self._engine_orphaned = False  # stop gave up waiting: the worker closes the engine when it ends
        self._engine_closed = False
        self._watcher: threading.Thread | None = None
        self._t0 = time.monotonic()

    def _on_line(self, channel: str, line_id: int, text: str, final: bool) -> None:
        t = time.monotonic() - self._t0
        if channel == "remote":
            self._gate.note_remote(text, t)
        else:
            key = (channel, line_id)
            if key in self._retracted:  # a late interim must not bring a retracted line back
                if final:
                    self._retracted.discard(key)
                return
            if self._gate.is_echo(text, t):
                if key in self._shown:  # an earlier interim passed before the remote text caught up: take it back
                    self._shown.discard(key)
                    self._emit_line(channel, line_id, "", True, t)  # empty final = retract (see the protocol schema)
                    if not final:
                        self._retracted.add(key)
                return
            if final:
                self._shown.discard(key)
            else:
                self._shown.add(key)
        self._emit_line(channel, line_id, text, final, t)

    def _emit_line(self, channel: str, line_id: int, text: str, final: bool, t: float) -> None:
        self.emit("transcript", {"channel": channel, "line_id": line_id, "text": text, "final": final, "t_ms": int(t * 1000)})

    def start(self) -> None:
        with self._lock:
            if not self._stop.is_set():
                self._start()

    def _start(self) -> None:
        for ch in self.sources:
            self._streams[ch] = self.engine.open_stream(lambda i, tx, fin, ch=ch: self._on_line(ch, i, tx, fin))
        started: list[Source] = []
        try:
            for ch, src in self.sources.items():
                src.start(self._q[ch].put)
                started.append(src)
        except Exception:
            for s in started:
                s.stop()
            self._close_streams()
            raise
        if self._stop.is_set():  # stopped while the sources were opening: nothing is listening to them any more
            for s in started:
                s.stop()
            self._close_streams()
            return
        self._t0 = time.monotonic()
        # announced before the worker starts so a short file cannot report "stopped" first
        self.emit("audio_status", self._status())
        self._worker_exited = False
        self._thread = threading.Thread(target=self._work, name="asr", daemon=True)
        self._thread.start()
        self._watcher = threading.Thread(target=self._watch, name="audio-watch", daemon=True)
        self._watcher.start()

    def _status(self, **extra) -> dict:
        return {"state": "listening", "mic": self.sources["me"].name if "me" in self.sources else "",
                "loopback": self.sources["remote"].name if "remote" in self.sources else "", **extra}

    def _watch(self) -> None:
        """Reopen a device that was unplugged or is no longer the default, and give up when that brings no audio."""
        dead = {ch: 0 for ch in self.sources}
        while not self._stop.wait(WATCH_S):
            for ch, src in self.sources.items():
                if not getattr(src, "needs_restart", lambda: False)():
                    continue
                dead[ch] = 0 if src.heard else dead[ch] + 1
                with self._lock:
                    if self._stop.is_set():
                        return
                    try:
                        if dead[ch] >= MAX_DEAD_RESTARTS:
                            raise AudioError("No audio from the " + ("microphone" if ch == "me" else "speakers"))
                        src.restart()
                    except Exception as e:
                        self._error = str(e) if isinstance(e, AudioError) else f"Audio device failed: {e}"
                        self._stop.set()
                        return
                self.emit("audio_status", self._status(message="Audio device changed, capture restarted"))

    def _work(self) -> None:
        try:
            self._run()
        finally:
            with self._engine_lock:
                self._worker_exited = True
                if self._engine_orphaned:
                    try:
                        self._close_engine()
                    except Exception:
                        log.warning("closing the speech engine failed", exc_info=True)

    def _close_engine(self) -> None:
        """Caller holds `_engine_lock`."""
        if not self._engine_closed:
            self._engine_closed = True
            self.engine.close()

    def _run(self) -> None:
        try:
            self._feed()
        except Exception as e:
            # The engine failed: stop capture (nothing drains the queues any more), close the streams and tell the user.
            self._fail(f"Speech engine failed: {e}")
            return
        if self._error:
            self._fail(self._error)
            return
        self._close_streams()
        self.emit("audio_status", {"state": "stopped"})

    def _fail(self, message: str) -> None:
        for src in self.sources.values():
            try:
                src.stop()
            except Exception:
                pass
        self._close_streams()
        self.emit("audio_status", {"state": "error", "message": message})

    def _feed(self) -> None:
        while not self._stop.is_set():
            fed = False
            for ch, q in self._q.items():
                chunks = []
                try:
                    while True:
                        chunks.append(q.get_nowait())
                except queue.Empty:
                    pass
                if chunks:  # one call per tick: each call into the engine has a fixed cost
                    self._streams[ch].add_audio(np.concatenate(chunks))
                    fed = True
            if self._finished(fed):
                break
            time.sleep(FEED_TICK_S)

    def _finished(self, fed: bool) -> bool:
        """File sources that ended and were fully fed."""
        return not fed and all(s.done.is_set() for s in self.sources.values()) and all(q.empty() for q in self._q.values())

    def _close_streams(self) -> None:
        for s in self._streams.values():
            try:
                s.close()  # flushes the last line
            except Exception:
                pass
        self._streams.clear()

    def stop(self) -> None:
        self._stop.set()  # before the lock: a start in progress sees it as soon as its sources are open
        with self._lock:
            for src in self.sources.values():
                src.stop()
        for t in (self._thread, self._watcher):  # joined outside the lock: the watchdog may be waiting for it
            if t:
                t.join(timeout=JOIN_S)
        with self._engine_lock:
            if not self._worker_exited:
                self._engine_orphaned = True
                log.warning("the audio worker did not stop within %.0f s; the speech engine closes when it ends", JOIN_S)
                return
            self._close_engine()
