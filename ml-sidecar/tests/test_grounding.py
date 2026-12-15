import asyncio
import base64
import io
import json

import pytest
from PIL import Image
from websockets.asyncio.client import connect

from cue_sidecar import server
from cue_sidecar.grounding import handlers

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


def req(i, **payload):
    return json.dumps({"type": "request", "id": i, "kind": "ground", "payload": payload})


def png_b64(size=(40, 30)) -> str:
    buf = io.BytesIO()
    Image.new("RGB", size, "white").save(buf, "PNG")
    return base64.b64encode(buf.getvalue()).decode()


async def ask(ws, i, **payload):
    await ws.send(req(i, **payload))
    return json.loads(await ws.recv())


async def test_ground_returns_the_engine_box(url, monkeypatch):
    seen = {}

    def fake(img, instruction):
        seen["size"], seen["text"] = img.size, instruction
        return (0.1, 0.2, 0.3, 0.4), 12.4, "text"

    monkeypatch.setattr(handlers, "ENGINE", fake)
    ws = await authed(url)
    m = await ask(ws, "g1", image_b64=png_b64(), instruction="Click the Save button")
    assert m["type"] == "result" and m["id"] == "g1"
    assert m["payload"] == {"box": [0.1, 0.2, 0.3, 0.4], "stage": "text", "ms": 12}
    assert seen == {"size": (40, 30), "text": "Click the Save button"}


async def test_ground_reports_no_match_as_null_box(url, monkeypatch):
    monkeypatch.setattr(handlers, "ENGINE", lambda img, ins: (None, 3.0, "none"))
    ws = await authed(url)
    m = await ask(ws, "g1", image_b64=png_b64(), instruction="x")
    assert m["payload"]["box"] is None and m["payload"]["stage"] == "none"


@pytest.mark.parametrize("payload", [
    {"instruction": "x"},
    {"image_b64": "!!notbase64!!", "instruction": "x"},
    {"image_b64": base64.b64encode(b"not an image").decode(), "instruction": "x"},
    {"image_b64": "AAAA", "instruction": "  "},
])
async def test_ground_rejects_bad_payloads_without_calling_the_engine(url, monkeypatch, payload):
    monkeypatch.setattr(handlers, "ENGINE", lambda *a: pytest.fail("engine must not run"))
    ws = await authed(url)
    m = await ask(ws, "g1", **payload)
    assert m["type"] == "result" and m["payload"]["stage"] == "error" and m["payload"]["box"] is None


async def test_ground_missing_models_is_a_clean_error(url, monkeypatch):
    def boom(img, ins):
        raise FileNotFoundError(2, "no such file", "icon_detect_v3.onnx")

    monkeypatch.setattr(handlers, "ENGINE", boom)
    ws = await authed(url)
    m = await ask(ws, "g1", image_b64=png_b64(), instruction="x")
    assert m["payload"]["stage"] == "error" and "icon_detect_v3.onnx" in m["payload"]["message"]


async def test_newer_ground_cancels_older_and_stale_queued_work_never_runs(url, monkeypatch):
    import threading

    gate, calls = threading.Event(), []

    def slow(img, ins):
        calls.append(ins)
        gate.wait(5)
        return (0, 0, 1, 1), 1.0, "text"

    monkeypatch.setattr(handlers, "ENGINE", slow)
    ws = await authed(url)
    await ws.send(req("a", image_b64=png_b64(), instruction="first"))
    await asyncio.sleep(0.2)  # "first" now occupies the worker
    await ws.send(req("b", image_b64=png_b64(), instruction="second"))
    await ws.send(req("c", image_b64=png_b64(), instruction="third"))
    await asyncio.sleep(0.2)
    gate.set()
    got = [json.loads(await asyncio.wait_for(ws.recv(), 5)) for _ in range(3)]
    assert [(m["type"], m["id"]) for m in got[:2]] == [("cancelled", "a"), ("cancelled", "b")]
    assert got[2]["type"] == "result" and got[2]["id"] == "c"
    assert calls == ["first", "third"]  # "second" was superseded while queued


async def test_decompression_bomb_is_a_clean_error(url, monkeypatch):
    monkeypatch.setattr(handlers, "ENGINE", lambda *a: pytest.fail("engine must not run"))
    monkeypatch.setattr(Image, "MAX_IMAGE_PIXELS", 100)  # 40x30 = 1200 px is now more than twice the limit
    ws = await authed(url)
    m = await ask(ws, "g1", image_b64=png_b64(), instruction="x")
    assert m["type"] == "result" and m["payload"]["stage"] == "error" and "too large" in m["payload"]["message"]


async def test_model_that_cannot_be_loaded_is_a_clean_error(url, monkeypatch):
    def boom(img, ins):
        raise handlers.ModelLoadError("the CLIP model could not be loaded (InvalidProtobuf)")

    monkeypatch.setattr(handlers, "ENGINE", boom)
    ws = await authed(url)
    m = await ask(ws, "g1", image_b64=png_b64(), instruction="x")
    assert m["type"] == "result" and m["payload"]["stage"] == "error" and "InvalidProtobuf" in m["payload"]["message"]


async def test_decode_runs_off_the_event_loop_and_not_for_superseded_requests(url, monkeypatch):
    import threading

    decoded, gate = [], threading.Event()
    real = handlers._decode

    def spy(b64):
        decoded.append(threading.current_thread().name)
        return real(b64)

    def slow(img, ins):
        gate.wait(5)
        return (0, 0, 1, 1), 1.0, "text"

    monkeypatch.setattr(handlers, "_decode", spy)
    monkeypatch.setattr(handlers, "ENGINE", slow)
    ws = await authed(url)
    await ws.send(req("a", image_b64=png_b64(), instruction="first"))
    await asyncio.sleep(0.2)  # "first" occupies the worker
    await ws.send(req("b", image_b64=png_b64(), instruction="second"))
    await ws.send(req("c", image_b64=png_b64(), instruction="third"))
    await asyncio.sleep(0.2)
    gate.set()
    for _ in range(3):
        await asyncio.wait_for(ws.recv(), 5)
    assert len(decoded) == 2 and all(n.startswith("ground") for n in decoded)  # "second" was superseded before it decoded
