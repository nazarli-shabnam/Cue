import asyncio
import json

import pytest
from websockets.asyncio.client import connect
from websockets.exceptions import ConnectionClosed

from cue_sidecar import server

TOKEN = "t" * 32


@pytest.fixture
async def url():
    srv = await server.start(TOKEN)
    yield f"ws://127.0.0.1:{srv.sockets[0].getsockname()[1]}"
    srv.close()
    await srv.wait_closed()


async def authed(url):
    ws = await connect(url)
    await ws.send(json.dumps({"type": "hello", "token": TOKEN}))
    assert json.loads(await ws.recv())["type"] == "hello_ok"
    return ws


def req(i, kind="ping", **payload):
    return json.dumps({"type": "request", "id": i, "kind": kind, "payload": payload})


async def test_wrong_token_closes_4401(url):
    ws = await connect(url)
    await ws.send(json.dumps({"type": "hello", "token": "x" * 32}))
    with pytest.raises(ConnectionClosed) as e:
        await ws.recv()
    assert e.value.rcvd.code == 4401


async def test_request_before_hello_is_rejected(url):
    ws = await connect(url)
    await ws.send(req("1"))
    with pytest.raises(ConnectionClosed) as e:
        await ws.recv()
    assert e.value.rcvd.code == 4401


async def test_ping_echoes_payload(url):
    ws = await authed(url)
    await ws.send(req("a", n=7))
    m = json.loads(await ws.recv())
    assert m == {"type": "result", "id": "a", "kind": "ping", "payload": {"n": 7}}


async def test_unknown_kind_and_malformed(url):
    ws = await authed(url)
    await ws.send(req("u", kind="nope"))
    assert json.loads(await ws.recv())["code"] == "unknown_kind"
    await ws.send('{"type":"request","id":"m"}')  # no kind
    m = json.loads(await ws.recv())
    assert m["code"] == "bad_request" and m["id"] == "m"
    await ws.send("not json")
    assert json.loads(await ws.recv())["code"] == "bad_request"
    await ws.send(req("ok"))  # connection still alive
    assert json.loads(await ws.recv())["type"] == "result"


async def test_newer_request_of_same_kind_cancels_older(url):
    ws = await authed(url)
    await ws.send(req("slow", kind="echo", delay_ms=5000))
    await ws.send(req("fast", kind="echo", delay_ms=0))
    got = [json.loads(await asyncio.wait_for(ws.recv(), 2)) for _ in range(2)]
    assert {(m["type"], m["id"]) for m in got} == {("cancelled", "slow"), ("result", "fast")}


async def test_different_kinds_do_not_cancel_each_other(url):
    ws = await authed(url)
    await ws.send(req("e", kind="echo", delay_ms=150))
    await ws.send(req("p", kind="ping"))
    got = {json.loads(await asyncio.wait_for(ws.recv(), 2))["id"] for _ in range(2)}
    assert got == {"e", "p"}


async def test_binary_frames_are_ignored(url):
    ws = await authed(url)
    await ws.send(b"\x00\x01")
    await ws.send(req("after"))
    assert json.loads(await ws.recv())["id"] == "after"
