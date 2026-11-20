"""listen_start / listen_stop. One pipeline per connection; it stops when the connection closes."""
import asyncio
import ctypes
import os
from typing import Any

from .capture import AudioError, DeviceSource, WavSource
from .engine import MoonshineEngine
from .pipeline import Pipeline

ENGINE_FACTORY = MoonshineEngine  # tests replace this
DEBUG_FILES = os.environ.get("CUE_SIDECAR_DEBUG") == "1"  # set by debug builds of the app only


def _below_normal_priority() -> None:
    try:
        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x4000)
    except Exception:
        pass


def _stop(session) -> None:
    p: Pipeline | None = session.state.pop("pipeline", None)
    if p is not None:
        p.stop()


def _build_sources(payload: dict[str, Any]):
    if payload.get("file") and DEBUG_FILES:
        channel = "me" if payload.get("channel") == "me" else "remote"
        return {channel: WavSource(str(payload["file"]), realtime=bool(payload.get("realtime", True)))}
    return {"me": DeviceSource("mic"), "remote": DeviceSource("loopback")}


async def listen_start(session, payload: dict[str, Any]) -> dict[str, Any]:
    loop = asyncio.get_running_loop()
    _stop(session)
    session.emit("audio_status", {"state": "loading"})
    engine = None
    try:
        _below_normal_priority()
        engine = await loop.run_in_executor(None, ENGINE_FACTORY)  # may download the model on first use
        sources = _build_sources(payload)
        pipeline = Pipeline(engine, sources, session.emit)
        await loop.run_in_executor(None, pipeline.start)
    except Exception as e:
        if engine is not None:
            engine.close()
        msg = str(e) if isinstance(e, AudioError) else f"Speech engine failed: {e}"
        session.emit("audio_status", {"state": "error", "message": msg})
        return {"state": "error", "message": msg}
    session.state["pipeline"] = pipeline
    if not session.state.get("hooked"):
        session.state["hooked"] = True
        session.on_close.append(lambda: _stop(session))
    return {"state": "listening"}


async def listen_stop(session, payload: dict[str, Any]) -> dict[str, Any]:
    await asyncio.get_running_loop().run_in_executor(None, _stop, session)
    session.emit("audio_status", {"state": "stopped"})
    return {"state": "stopped"}


HANDLERS = {"listen_start": listen_start, "listen_stop": listen_stop}
