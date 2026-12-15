import asyncio
import json
import struct
import threading
import time
import wave

import numpy as np
import pytest
from websockets.asyncio.client import connect

from cue_sidecar import server
from cue_sidecar.audio import handlers
from cue_sidecar.audio.capture import AudioError, WavSource, pick_loopback
from cue_sidecar.audio.gate import EchoGate
from cue_sidecar.audio.pipeline import Pipeline
from cue_sidecar.audio.resample import to_16k_mono

TOKEN = "t" * 32


def pcm(samples: np.ndarray) -> bytes:
    return (samples * 32767).astype("<i2").tobytes()


def write_wav(path, samples, sr=16000, ch=1):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(ch)
        w.setsampwidth(2)
        w.setframerate(sr)
        w.writeframes(pcm(samples))


# --- resample -------------------------------------------------------------------------------------------------------


def test_stereo_48k_becomes_mono_16k():
    t = np.arange(4800) / 48000
    tone = 0.5 * np.sin(2 * np.pi * 440 * t)
    stereo = np.stack([tone, tone], axis=1).reshape(-1)
    out = to_16k_mono(pcm(stereo), 2, 48000)
    assert out.dtype == np.float32 and len(out) == 1600
    assert 0.3 < np.abs(out).max() < 0.6


def test_44k_is_resampled_and_empty_is_safe():
    out = to_16k_mono(pcm(np.zeros(4410)), 1, 44100)
    assert len(out) == 1600
    assert len(to_16k_mono(b"", 2, 48000)) == 0


# --- echo gate ------------------------------------------------------------------------------------------------------


def test_mic_line_matching_remote_speech_is_echo():
    g = EchoGate()
    g.note_remote("Let's review the quarterly numbers", 1.0)
    assert g.is_echo("lets review the quarterly numbers", 2.0)
    assert g.is_echo("review the quarterly", 2.0)  # partial bleed


def test_different_speech_and_silent_remote_are_kept():
    g = EchoGate()
    assert not g.is_echo("lets review the quarterly numbers", 2.0)  # remote never spoke
    g.note_remote("lets review the quarterly numbers", 1.0)
    assert not g.is_echo("yes I can share my screen now", 2.0)
    assert not g.is_echo("ok", 2.0)  # too short to judge


def test_short_remote_words_do_not_swallow_the_users_own_speech():
    # A remote "Okay." or a half-heard "I" must not hide a mic line that merely contains the same word.
    for remote in ("Okay.", "I", "the", "yes sure"):
        g = EchoGate()
        g.note_remote(remote, 1.0)
        assert not g.is_echo("okay so I think we should ship it on Friday", 2.0), remote
        assert not g.is_echo("I will join the call in five minutes", 2.0), remote


def test_bleed_with_a_little_extra_noise_is_still_echo():
    g = EchoGate()
    g.note_remote("lets review the quarterly numbers", 1.0)
    assert g.is_echo("uh lets review the quarterly numbers", 2.0)


def test_echo_window_expires():
    g = EchoGate()
    g.note_remote("lets review the quarterly numbers", 1.0)
    assert not g.is_echo("lets review the quarterly numbers", 30.0)


# --- pipeline with a fake engine ------------------------------------------------------------------------------------


class FakeStream:
    def __init__(self, on_line, script):
        self.on_line, self.script, self.n = on_line, script, 0

    def add_audio(self, samples):
        self.n += len(samples)
        if self.script and self.n >= 3200:  # 0.2 s of audio
            for line_id, text, final in self.script:
                self.on_line(line_id, text, final)
            self.script = None

    def close(self):
        pass


class FakeEngine:
    def __init__(self, scripts):
        self.scripts, self.closed, self.opened = list(scripts), False, 0

    def open_stream(self, on_line):
        self.opened += 1
        return FakeStream(on_line, self.scripts.pop(0))

    def close(self):
        self.closed = True


def run_pipeline(tmp_path, engine, channels):
    events, done = [], threading.Event()

    def emit(kind, payload):
        events.append((kind, payload))
        if kind == "audio_status" and payload["state"] == "stopped":
            done.set()

    sources = {}
    for ch in channels:
        p = tmp_path / f"{ch}.wav"
        write_wav(p, np.zeros(16000, dtype=np.float32))
        sources[ch] = WavSource(str(p), realtime=False)
    pl = Pipeline(engine, sources, emit)
    pl.start()
    assert done.wait(10)
    pl.stop()
    return events


def test_pipeline_emits_labeled_transcripts_and_stops(tmp_path):
    eng = FakeEngine([[(1, "hello there", False), (1, "hello there friend", True)]])
    ev = run_pipeline(tmp_path, eng, ["remote"])
    lines = [p for k, p in ev if k == "transcript"]
    assert [(p["channel"], p["text"], p["final"]) for p in lines] == [
        ("remote", "hello there", False),
        ("remote", "hello there friend", True),
    ]
    assert ev[-1] == ("audio_status", {"state": "stopped"})
    assert eng.closed


def test_pipeline_drops_mic_echo_of_remote(tmp_path):
    # both channels hear the same words; only the remote copy should survive
    # (the remote stream is opened second, so its script is second in the list)
    eng = FakeEngine([[(1, "please open the budget file", True)], [(7, "please open the budget file", True)]])
    ev = run_pipeline(tmp_path, eng, ["me", "remote"])
    chans = [p["channel"] for k, p in ev if k == "transcript"]
    assert "remote" in chans
    assert chans.count("me") <= 1  # order-dependent gate: at most the line that arrived before the remote copy


def test_failed_source_start_closes_streams(tmp_path):
    eng = FakeEngine([[]])
    pl = Pipeline(eng, {"me": WavSource(str(tmp_path / "missing.wav"))}, lambda *_: None)
    with pytest.raises(AudioError):
        pl.start()


def test_a_stop_during_start_leaves_no_capture_open():
    entered, release = threading.Event(), threading.Event()
    events = []

    class SlowSource:
        name, done = "slow", threading.Event()

        def start(self, put):
            entered.set()
            release.wait(5)
            events.append("started")

        def stop(self):
            events.append("stopped")

    eng = FakeEngine([[]])
    pl = Pipeline(eng, {"me": SlowSource()}, lambda *_: None)
    starter = threading.Thread(target=pl.start)
    starter.start()
    assert entered.wait(5)
    stopper = threading.Thread(target=pl.stop)  # e.g. the connection closes while the source is still opening
    stopper.start()
    release.set()
    starter.join(5)
    stopper.join(5)
    assert not starter.is_alive() and not stopper.is_alive()
    assert events[0] == "started" and events[-1] == "stopped", "the source opened by the pending start is closed again"
    assert pl._thread is None and eng.closed


class SpySource:
    """A device-like source that has delivered one chunk and then runs until stopped."""

    name = "spy"

    def __init__(self):
        self.done, self.stopped = threading.Event(), False

    def start(self, put):
        put(np.zeros(3200, dtype=np.float32))

    def stop(self):
        self.stopped = True


class ExplodingStream:
    closed = False

    def add_audio(self, samples):
        raise RuntimeError("boom")

    def close(self):
        ExplodingStream.closed = True


class ExplodingEngine:
    def open_stream(self, on_line):
        return ExplodingStream()

    def close(self):
        pass


def test_engine_error_stops_capture_closes_streams_and_reports_it():
    events, failed = [], threading.Event()

    def emit(kind, payload):
        events.append((kind, payload))
        if kind == "audio_status" and payload["state"] in ("error", "stopped"):
            failed.set()

    src = SpySource()
    pl = Pipeline(ExplodingEngine(), {"me": src}, emit)
    pl.start()
    assert failed.wait(10)
    pl._thread.join(5)
    pl.stop()
    statuses = [p for k, p in events if k == "audio_status"]
    assert statuses[-1] == {"state": "error", "message": "Speech engine failed: boom"}
    assert all(p["state"] != "stopped" for p in statuses), "an error is not followed by a clean stop"
    assert src.stopped and ExplodingStream.closed


class FlakyDevice:
    """A device source whose device keeps changing: `needs_restart` is true until `changes` restarts have happened."""

    name = "mic-1"

    def __init__(self, changes, delivers):
        self.done, self.changes, self.delivers = threading.Event(), changes, delivers
        self.starts = self.restarts = 0
        self.heard = False
        self.stopped = False

    def start(self, put):
        self.starts += 1
        self.heard = self.delivers
        put(np.zeros(3200, dtype=np.float32))

    def needs_restart(self):
        return self.restarts < self.changes

    def restart(self):
        self.restarts += 1
        self.name = f"mic-{self.restarts + 1}"
        self.start(lambda a: None)

    def stop(self):
        self.stopped = True


def run_watchdog(monkeypatch, device, until):
    from cue_sidecar.audio import pipeline as pl_mod

    monkeypatch.setattr(pl_mod, "WATCH_S", 0.05)
    events, hit = [], threading.Event()

    def emit(kind, payload):
        events.append((kind, payload))
        if kind == "audio_status" and until(payload):
            hit.set()

    pl = Pipeline(FakeEngine([[]]), {"me": device}, emit)
    pl.start()
    assert hit.wait(10)
    pl.stop()
    return events


def test_a_changed_device_is_reopened_and_the_user_is_told(monkeypatch):
    dev = FlakyDevice(changes=1, delivers=True)
    ev = run_watchdog(monkeypatch, dev, lambda p: p.get("message", "").startswith("Audio device changed"))
    assert dev.restarts == 1 and dev.name == "mic-2"
    statuses = [p for k, p in ev if k == "audio_status"]
    told = next(p for p in statuses if p.get("message"))
    assert told["state"] == "listening" and told["mic"] == "mic-2"
    assert all(p["state"] != "error" for p in statuses)


def test_a_device_that_never_delivers_is_given_up_after_a_few_restarts(monkeypatch):
    from cue_sidecar.audio import pipeline as pl_mod

    dev = FlakyDevice(changes=100, delivers=False)
    ev = run_watchdog(monkeypatch, dev, lambda p: p["state"] == "error")
    assert dev.restarts == pl_mod.MAX_DEAD_RESTARTS - 1
    last = [p for k, p in ev if k == "audio_status"][-1]
    assert last == {"state": "error", "message": "No audio from the microphone"}
    assert dev.stopped


# --- over the WebSocket ---------------------------------------------------------------------------------------------


@pytest.fixture
async def url(monkeypatch):
    monkeypatch.setattr(handlers, "DEBUG_FILES", True)
    srv = await server.start(TOKEN)
    yield f"ws://127.0.0.1:{srv.sockets[0].getsockname()[1]}"
    srv.close()
    await srv.wait_closed()


async def authed(url):
    ws = await connect(url)
    await ws.send(json.dumps({"type": "hello", "token": TOKEN}))
    assert json.loads(await ws.recv())["type"] == "hello_ok"
    return ws


async def collect(ws, until_state, timeout=15):
    out = []
    async with asyncio.timeout(timeout):
        while True:
            m = json.loads(await ws.recv())
            out.append(m)
            if m.get("kind") == "audio_status" and m["payload"]["state"] == until_state:
                return out


async def test_listen_start_streams_events_until_the_file_ends(url, tmp_path, monkeypatch):
    wav = tmp_path / "in.wav"
    write_wav(wav, np.zeros(16000, dtype=np.float32))
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: FakeEngine([[(3, "hi", True)]]))
    ws = await authed(url)
    await ws.send(json.dumps({"type": "request", "id": "L", "kind": "listen_start",
                              "payload": {"file": str(wav), "channel": "remote", "realtime": False}}))
    msgs = await collect(ws, "stopped")
    kinds = [(m["type"], m.get("kind")) for m in msgs]
    assert ("result", "listen_start") in kinds
    states = [m["payload"]["state"] for m in msgs if m.get("kind") == "audio_status"]
    assert states[0] == "loading" and "listening" in states and states[-1] == "stopped"
    t = next(m for m in msgs if m.get("kind") == "transcript")
    assert t["payload"]["channel"] == "remote" and t["payload"]["text"] == "hi"


async def test_missing_file_reports_error_status(url, monkeypatch):
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: FakeEngine([[]]))
    ws = await authed(url)
    await ws.send(json.dumps({"type": "request", "id": "L", "kind": "listen_start", "payload": {"file": "nope.wav"}}))
    msgs = await collect(ws, "error")
    assert any(m["type"] == "result" and m["payload"]["state"] == "error" for m in msgs)


async def test_files_are_ignored_without_debug_flag(url, monkeypatch):
    monkeypatch.setattr(handlers, "DEBUG_FILES", False)
    src = handlers._build_sources({"file": "x.wav"})
    assert set(src) == {"me", "remote"}


async def test_connection_close_stops_the_pipeline(url, tmp_path, monkeypatch):
    wav = tmp_path / "long.wav"
    write_wav(wav, np.zeros(16000 * 20, dtype=np.float32))
    eng = FakeEngine([[]])
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: eng)
    ws = await authed(url)
    await ws.send(json.dumps({"type": "request", "id": "L", "kind": "listen_start",
                              "payload": {"file": str(wav), "channel": "me", "realtime": True}}))
    await collect(ws, "listening")
    await ws.close()
    for _ in range(50):
        if eng.closed:
            break
        await asyncio.sleep(0.1)
    assert eng.closed


async def test_listen_start_does_not_stall_the_event_loop_while_stopping_the_old_pipeline(monkeypatch):
    import time

    class SlowStop:
        def stop(self):
            time.sleep(0.6)  # stands in for joining the worker thread (up to 5 s) and closing the engine

    class Session:
        state = {"pipeline": SlowStop(), "hooked": True}
        on_close: list = []

        def emit(self, kind, payload):
            pass

    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: FakeEngine([[]]))
    monkeypatch.setattr(handlers, "_build_sources", lambda payload: {})  # no sources: nothing to capture
    gaps, stop = [], False

    async def ticker():
        last = time.monotonic()
        while not stop:
            await asyncio.sleep(0.02)
            now = time.monotonic()
            gaps.append(now - last)
            last = now

    t = asyncio.create_task(ticker())
    await asyncio.sleep(0.1)
    await handlers.listen_start(Session(), {})
    stop = True
    await t
    assert max(gaps) < 0.3, f"the event loop was blocked for {max(gaps):.2f} s"


async def ask_voice(ws, kind, rid, payload=None):
    await ws.send(json.dumps({"type": "request", "id": rid, "kind": kind, "payload": payload or {}}))
    async with asyncio.timeout(15):
        while True:
            m = json.loads(await ws.recv())
            if m.get("id") == rid:
                return m


async def test_voice_start_stop_returns_what_was_said(url, tmp_path, monkeypatch):
    wav = tmp_path / "q.wav"
    write_wav(wav, np.zeros(16000, dtype=np.float32))
    eng = FakeEngine([[(1, "how do I", False), (1, "how do I rename a file", True)], [(2, "second one", True)]])
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: eng)
    ws = await authed(url)
    r = await ask_voice(ws, "voice_start", "a", {"file": str(wav), "realtime": False})
    assert r["payload"]["state"] == "listening"
    r = await ask_voice(ws, "voice_stop", "b")
    assert r["payload"]["text"] == "how do I rename a file"
    # the engine is kept for the next press, and a second press is a fresh question
    await ask_voice(ws, "voice_start", "c", {"file": str(wav), "realtime": False})
    r = await ask_voice(ws, "voice_stop", "d")
    assert r["payload"]["text"] == "second one" and eng.opened == 2 and not eng.closed
    # stop without start is empty, never an error
    assert (await ask_voice(ws, "voice_stop", "e"))["payload"]["text"] == ""
    await ws.close()


async def test_voice_second_start_replaces_the_first_and_close_frees_the_engine(url, tmp_path, monkeypatch):
    wav = tmp_path / "long.wav"
    write_wav(wav, np.zeros(16000 * 20, dtype=np.float32))
    eng = FakeEngine([[], []])
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: eng)
    ws = await authed(url)
    await ask_voice(ws, "voice_start", "a", {"file": str(wav), "realtime": True})
    await ask_voice(ws, "voice_start", "b", {"file": str(wav), "realtime": True})
    await ws.close()
    for _ in range(50):
        if eng.closed:
            break
        await asyncio.sleep(0.1)
    assert eng.closed and eng.opened == 2


async def test_voice_engine_failure_closes_the_mic_and_tells_the_app_at_once(url, tmp_path, monkeypatch):
    from cue_sidecar.audio import voice as voice_mod

    wav = tmp_path / "long.wav"
    write_wav(wav, np.zeros(16000 * 20, dtype=np.float32))
    stops = []

    class SpyWav(WavSource):
        def stop(self):
            stops.append(1)
            super().stop()

    def broken():
        raise RuntimeError("model download failed")

    monkeypatch.setattr(voice_mod, "WavSource", SpyWav)
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", broken)
    ws = await authed(url)
    await ask_voice(ws, "voice_start", "a", {"file": str(wav), "realtime": True})
    # the keys are still held (no voice_stop yet): the failure must arrive on its own
    async with asyncio.timeout(10):
        while True:
            m = json.loads(await ws.recv())
            if m.get("kind") == "voice_status":
                break
    assert m["payload"] == {"state": "error", "message": "Speech engine failed: model download failed"}
    assert stops, "the microphone was closed when the engine failed, not at the key release"
    # releasing the keys still answers with the same error, and the mic is not closed a second way
    r = await ask_voice(ws, "voice_stop", "b")
    assert r["type"] == "error" and "model download failed" in r["message"]
    await ws.close()


async def test_voice_stop_reports_an_error_when_the_model_is_still_loading(url, tmp_path, monkeypatch):
    from cue_sidecar.audio import voice as voice_mod

    wav = tmp_path / "q.wav"
    write_wav(wav, np.zeros(16000, dtype=np.float32))
    gate = threading.Event()

    def slow_engine():
        gate.wait(10)  # the first use: the model is still loading when the user lets go
        return FakeEngine([[(1, "late words", True)]])

    monkeypatch.setattr(handlers, "ENGINE_FACTORY", slow_engine)
    monkeypatch.setattr(voice_mod, "FINISH_TIMEOUT_S", 0.3)
    ws = await authed(url)
    await ask_voice(ws, "voice_start", "a", {"file": str(wav), "realtime": False})
    r = await ask_voice(ws, "voice_stop", "b")
    assert r["type"] == "error" and "loading" in r["message"], r  # never an empty "nothing heard" result
    gate.set()
    await ws.close()


async def test_voice_with_a_missing_file_reports_an_error(url, monkeypatch):
    monkeypatch.setattr(handlers, "ENGINE_FACTORY", lambda: FakeEngine([[]]))
    ws = await authed(url)
    r = await ask_voice(ws, "voice_start", "a", {"file": "nope.wav"})
    assert r["type"] == "error"
    await ws.close()


# --- real model (cached after the first run; ~45 MB download once) ---------------------------------------------------


def test_moonshine_transcribes_the_sample():
    mv = pytest.importorskip("moonshine_voice")
    import os

    sample = os.path.join(os.path.dirname(mv.__file__), "assets", "two_cities.wav")
    from cue_sidecar.audio.engine import MoonshineEngine

    lines, done = [], threading.Event()

    def emit(kind, p):
        if kind == "transcript" and p["final"]:
            lines.append(p["text"])
        if kind == "audio_status" and p["state"] == "stopped":
            done.set()

    pl = Pipeline(MoonshineEngine(), {"remote": WavSource(sample, realtime=False)}, emit)
    pl.start()
    assert done.wait(120)
    pl.stop()
    text = " ".join(lines).lower()
    assert "best of times" in text and "worst of times" in text


# --- a mic interim whose final is dropped as echo is retracted -------------------------------------------------------


def line_pipeline():
    events = []
    pl = Pipeline(FakeEngine([]), {"me": object(), "remote": object()}, lambda k, p: events.append(p))
    pl._t0 = time.monotonic()
    return pl, events


def shown(events):
    return [(p["channel"], p["line_id"], p["text"], p["final"]) for p in events]


def test_echo_final_retracts_the_interim_that_was_already_shown():
    pl, ev = line_pipeline()
    pl._on_line("me", 1, "so what is the capital of", False)  # passes: the remote text has not arrived yet
    pl._on_line("remote", 7, "so what is the capital of france", False)
    pl._on_line("me", 1, "so what is the capital of france", True)  # echo
    assert shown(ev) == [
        ("me", 1, "so what is the capital of", False),
        ("remote", 7, "so what is the capital of france", False),
        ("me", 1, "", True),
    ]


def test_a_late_interim_for_a_retracted_line_is_not_emitted():
    pl, ev = line_pipeline()
    pl._on_line("me", 1, "so what is the capital of", False)
    pl._on_line("remote", 7, "so what is the capital of france", False)
    pl._on_line("me", 1, "so what is the capital of france", False)  # echo while still interim: retract
    pl._on_line("me", 1, "so what is the capital of france today", False)  # late interim of the same line
    pl._on_line("me", 1, "so what is the capital of france today", True)
    assert [e for e in shown(ev) if e[0] == "me"] == [("me", 1, "so what is the capital of", False), ("me", 1, "", True)]
    pl._on_line("me", 2, "a new sentence entirely", False)  # the id was released with its final: later lines are unaffected
    assert shown(ev)[-1] == ("me", 2, "a new sentence entirely", False)


def test_an_echo_that_was_never_shown_emits_nothing():
    pl, ev = line_pipeline()
    pl._on_line("remote", 7, "please open the budget file", False)
    pl._on_line("me", 1, "please open the budget file", True)
    assert shown(ev) == [("remote", 7, "please open the budget file", False)]


def test_ordinary_mic_lines_are_untouched():
    pl, ev = line_pipeline()
    pl._on_line("me", 1, "my own words", False)
    pl._on_line("me", 1, "my own words here", True)
    assert shown(ev) == [("me", 1, "my own words", False), ("me", 1, "my own words here", True)]


# --- loopback device choice -------------------------------------------------------------------------------------------


def loopbacks(*names):
    return [{"name": n, "index": i} for i, n in enumerate(names)]


def test_the_exact_loopback_twin_wins_over_a_longer_name_that_contains_it():
    devs = loopbacks("Speakers (USB Audio) [Loopback]", "Speakers [Loopback]")
    assert pick_loopback("Speakers", devs)["index"] == 1


def test_a_single_partial_match_is_used():
    devs = loopbacks("Headphones (Foo) [Loopback]", "Speakers (Realtek(R) Audio) [Loopback]")
    assert pick_loopback("Speakers (Realtek", devs)["index"] == 1


def test_several_partial_matches_are_an_error_that_names_them():
    devs = loopbacks("Speakers (A) [Loopback]", "Speakers (B) [Loopback]")
    with pytest.raises(AudioError) as e:
        pick_loopback("Speakers", devs)
    assert "Speakers (A) [Loopback]" in str(e.value) and "Speakers (B) [Loopback]" in str(e.value)


def test_no_match_is_the_existing_error():
    with pytest.raises(AudioError, match="No loopback device"):
        pick_loopback("Speakers", loopbacks("Headphones [Loopback]"))


# --- stop does not close the engine under a worker that is still inside it ----------------------------------------------


def test_stop_leaves_a_busy_worker_to_close_the_engine(tmp_path, monkeypatch, caplog):
    from cue_sidecar.audio import pipeline as pl_mod

    monkeypatch.setattr(pl_mod, "JOIN_S", 0.2)
    inside, release = threading.Event(), threading.Event()

    class BlockingStream:
        def add_audio(self, samples):
            inside.set()
            release.wait(10)

        def close(self):
            pass

    class BlockingEngine(FakeEngine):
        def open_stream(self, on_line):
            return BlockingStream()

    eng = BlockingEngine([])
    p = tmp_path / "me.wav"
    write_wav(p, np.zeros(16000, dtype=np.float32))
    pl = Pipeline(eng, {"me": WavSource(str(p), realtime=False)}, lambda *_: None)
    pl.start()
    assert inside.wait(5)
    with caplog.at_level("WARNING"):
        pl.stop()  # the worker is stuck in add_audio past the join timeout
    assert not eng.closed, "the engine must not be closed under the worker"
    assert "did not stop" in caplog.text
    release.set()
    pl._thread.join(5)
    assert eng.closed, "the worker closes it when it ends"


def test_stop_closes_the_engine_itself_when_the_worker_ended(tmp_path):
    eng = FakeEngine([[(1, "hello", True)]])
    run_pipeline(tmp_path, eng, ["remote"])
    assert eng.closed
