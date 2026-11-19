"""Feeds each channel's audio to its own engine stream on ONE worker thread (the native engine is not shared across
threads), applies the echo gate and turns line updates into `transcript` events."""
import queue
import threading
import time
from collections.abc import Callable

import numpy as np

from .engine import Engine, Stream
from .gate import EchoGate
from .types import Source

Emit = Callable[[str, dict], None]
FEED_TICK_S = 0.06  # audio is handed to the engine in ~60 ms batches


class Pipeline:
    def __init__(self, engine: Engine, sources: dict[str, Source], emit: Emit):
        """`sources` maps a channel ('me' or 'remote') to an unstarted source."""
        self.engine, self.sources, self.emit = engine, sources, emit
        self._q: dict[str, queue.Queue[np.ndarray]] = {c: queue.Queue() for c in sources}
        self._streams: dict[str, Stream] = {}
        self._gate = EchoGate()
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._t0 = time.monotonic()

    def _on_line(self, channel: str, line_id: int, text: str, final: bool) -> None:
        t = time.monotonic() - self._t0
        if channel == "remote":
            self._gate.note_remote(text, t)
        elif self._gate.is_echo(text, t):
            return
        self.emit("transcript", {"channel": channel, "line_id": line_id, "text": text, "final": final, "t_ms": int(t * 1000)})

    def start(self) -> None:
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
        self._t0 = time.monotonic()
        # announced before the worker starts so a short file cannot report "stopped" first
        self.emit("audio_status", {"state": "listening", "mic": self.sources["me"].name if "me" in self.sources else "",
                                   "loopback": self.sources["remote"].name if "remote" in self.sources else ""})
        self._thread = threading.Thread(target=self._work, name="asr", daemon=True)
        self._thread.start()

    def _work(self) -> None:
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
        self._close_streams()
        self.emit("audio_status", {"state": "stopped"})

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
        for src in self.sources.values():
            src.stop()
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=5)
        self.engine.close()
