"""Authenticated local WebSocket server. One client (the Rust hub); a newer request of a kind cancels the older."""
import asyncio
import hmac
import json
from collections.abc import Awaitable, Callable
from typing import Any

from pydantic import ValidationError
from websockets.asyncio.server import Server, ServerConnection, serve
from websockets.exceptions import ConnectionClosed

from . import __version__
from .audio import handlers as audio_handlers
from .brain import handlers as brain_handlers
from .grounding import handlers as grounding_handlers
from .protocol import Cancelled, Code, Error, Event, Hello, HelloOk, Kind, Request, Result

AUTH_FAILED = 4401
HELLO_TIMEOUT_S = 5.0


async def ping(session: "Session", payload: dict[str, Any]) -> dict[str, Any]:
    return payload


async def echo(session: "Session", payload: dict[str, Any]) -> dict[str, Any]:
    await asyncio.sleep(float(payload.get("delay_ms", 0)) / 1000)
    return payload


Handler = Callable[["Session", dict[str, Any]], Awaitable[dict[str, Any]]]
HANDLERS: dict[str, Handler] = {"ping": ping, "echo": echo, **audio_handlers.HANDLERS, **brain_handlers.HANDLERS, **grounding_handlers.HANDLERS}


def _dump(msg: Any) -> str:
    return msg.model_dump_json(exclude_none=True)


class Session:
    """State for one connection: the running request per kind."""

    def __init__(self, ws: ServerConnection, handlers: dict[str, Handler]):
        self.ws = ws
        self.handlers = handlers
        self._loop = asyncio.get_running_loop()
        self.running: dict[str, tuple[str, asyncio.Task]] = {}
        self.on_close: list[Callable[[], None]] = []  # e.g. stop the audio pipeline with the connection
        self.state: dict[str, Any] = {}  # per-connection handler state

    def emit(self, kind: str, payload: dict[str, Any]) -> None:
        """Push an event. Safe to call from other threads."""
        loop = self._loop
        msg = Event(type="event", kind=Kind(kind), payload=payload)
        loop.call_soon_threadsafe(lambda: asyncio.ensure_future(self.send(msg)))

    async def send(self, msg: Any) -> None:
        try:
            await self.ws.send(_dump(msg))
        except ConnectionClosed:
            pass

    async def on_request(self, req: Request) -> None:
        handler = self.handlers.get(req.kind)
        if handler is None:
            await self.send(Error(type="error", id=req.id, code=Code.unknown_kind, message=f"unknown kind '{req.kind}'"))
            return
        old = self.running.pop(req.kind, None)
        if old is not None:
            old_id, old_task = old
            old_task.cancel()
            await self.send(Cancelled(type="cancelled", id=old_id, kind=req.kind))
        task = asyncio.create_task(self._run(req, handler))
        self.running[req.kind] = (req.id, task)

    async def _run(self, req: Request, handler: Handler) -> None:
        try:
            out = await handler(self, req.payload or {})
        except asyncio.CancelledError:
            raise
        except Exception as e:  # a handler bug must not kill the connection
            await self.send(Error(type="error", id=req.id, code=Code.internal, message=str(e)))
        else:
            await self.send(Result(type="result", id=req.id, kind=req.kind, payload=out))
        finally:
            cur = self.running.get(req.kind)
            if cur is not None and cur[0] == req.id:
                del self.running[req.kind]

    def cancel_all(self) -> None:
        for _, task in self.running.values():
            task.cancel()
        self.running.clear()
        for fn in self.on_close:
            fn()
        self.on_close.clear()


async def _authenticate(ws: ServerConnection, token: str) -> bool:
    hello = None
    try:
        raw = await asyncio.wait_for(ws.recv(), HELLO_TIMEOUT_S)
        if isinstance(raw, str):
            hello = Hello.model_validate_json(raw)
    except (asyncio.TimeoutError, ConnectionClosed, ValidationError):
        pass
    if hello is None or not hmac.compare_digest(hello.token.encode(), token.encode()):
        await ws.close(AUTH_FAILED, "unauthorized")
        return False
    await ws.send(_dump(HelloOk(type="hello_ok", version=__version__)))
    return True


def _best_effort_id(raw: str) -> str:
    try:
        v = json.loads(raw).get("id")
        return v if isinstance(v, str) else ""
    except (ValueError, AttributeError):
        return ""


def make_connection_handler(token: str, handlers: dict[str, Handler] = HANDLERS):
    async def handle(ws: ServerConnection) -> None:
        if not await _authenticate(ws, token):
            return
        session = Session(ws, handlers)
        try:
            async for raw in ws:
                if isinstance(raw, bytes):
                    continue  # binary frames (audio/images) get handlers in M4/M6
                try:
                    req = Request.model_validate_json(raw)
                except ValidationError as e:
                    await session.send(
                        Error(type="error", id=_best_effort_id(raw), code=Code.bad_request, message=e.errors()[0]["msg"])
                    )
                    continue
                await session.on_request(req)
        except ConnectionClosed:
            pass
        finally:
            session.cancel_all()

    return handle


async def start(token: str, host: str = "127.0.0.1", port: int = 0) -> Server:
    return await serve(make_connection_handler(token), host, port, max_size=64 * 1024 * 1024)
