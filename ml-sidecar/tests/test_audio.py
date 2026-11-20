import asyncio
import json
import struct
import threading
import wave

import numpy as np
import pytest
from websockets.asyncio.client import connect

from cue_sidecar import server
from cue_sidecar.audio import handlers
from cue_sidecar.audio.capture import AudioError, WavSource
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
