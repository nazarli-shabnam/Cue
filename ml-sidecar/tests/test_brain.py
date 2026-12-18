import asyncio
import json

import pytest
from websockets.asyncio.client import connect

from cue_sidecar import server
from cue_sidecar.brain import answer_format, prompt
from cue_sidecar.brain.client import LLMError, stream_chat
from tests.fake_llm import FakeLLM

TOKEN = "t" * 32


# --- answer_format ----------------------------------------------------------------------------------------------------


def test_bullets_and_code_block():
    a = answer_format.parse("- Shard by **tenant** id\n* Queue writes\n1. Cache reads\n```python\nx = 1\n```\n")
    assert a.bullets == ["Shard by tenant id", "Queue writes", "Cache reads"]
    assert a.code == {"lang": "python", "text": "x = 1"}


def test_partial_stream_is_tolerated():
    assert answer_format.parse("").bullets == []
    assert answer_format.parse("- half a bul").bullets == ["half a bul"]
    a = answer_format.parse("- a\n```js\nconst x = 1;\nconst y")  # fence still open
    assert a.bullets == ["a"] and a.code == {"lang": "js", "text": "const x = 1;\nconst y"}
    assert answer_format.parse("```\n").code is None  # nothing in it yet


def test_prose_and_wrapped_lines_are_kept():
    a = answer_format.parse("Use a queue.\n- Batch writes to\n  the database")
    assert a.bullets == ["Use a queue.", "Batch writes to the database"]


def test_only_first_code_block_counts():
    a = answer_format.parse("```a\n1\n```\n```b\n2\n```")
    assert a.code == {"lang": "a", "text": "1"}


# --- prompt -----------------------------------------------------------------------------------------------------------


def test_prompt_labels_and_orders_context():
    m = prompt.build_messages("What is a mutex?", [{"who": "remote", "text": "hi"}, {"who": "me", "text": "hello"}])
    assert m[0]["role"] == "system"
    assert m[1]["content"] == "Recent conversation:\nRemote: hi\nMe: hello\n\nQuestion: What is a mutex?"


def test_prompt_without_context_and_trimming():
    assert prompt.build_messages("q", [])[1]["content"] == "Question: q"
    many = [{"who": "remote", "text": "x" * 500} for _ in range(40)]
    body = prompt.build_messages("q", many)[1]["content"]
    assert len(body) < prompt.MAX_CONTEXT_CHARS + 200
    assert body.count("Remote:") <= prompt.MAX_LINES


# --- client against the fake server -----------------------------------------------------------------------------------


@pytest.fixture
async def llm():
    s = await FakeLLM().start()
    yield s
    await s.close()


async def collect(llm, key="sk-good", user="hello"):
    msgs = [{"role": "user", "content": user}]
    return "".join([d async for d in stream_chat(llm.base_url, key, "m", msgs)])


async def test_stream_yields_text_and_sends_the_key(llm):
    text = await collect(llm)
    assert "Shard by tenant id" in text and "```python" in text
    assert llm.requests[0]["auth"] == "Bearer sk-good"
    assert llm.requests[0]["body"]["stream"] is True


async def test_bad_key_is_a_clear_error_without_the_key(llm):
    with pytest.raises(LLMError) as e:
        await collect(llm, key="sk-secret-wrong")
    assert "rejected" in str(e.value) and "sk-secret" not in str(e.value)


async def test_unreachable_service_is_a_clear_error():
    with pytest.raises(LLMError, match="Cannot reach"):
        async for _ in stream_chat("http://127.0.0.1:9/v1", "k", "m", []):
            pass


async def test_null_delta_chunk_is_skipped():
    srv = await FakeLLM(null_delta=True).start()
    try:
        text = await collect(srv)
    finally:
        await srv.close()
    assert "Shard by tenant id" in text


async def test_no_key_sends_no_authorization_header(llm):
    with pytest.raises(LLMError):  # the fake server insists on a key, but we only care what was sent
        await collect(llm, key=None)
    assert llm.requests[0]["auth"] == ""


# --- over the WebSocket -----------------------------------------------------------------------------------------------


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


def ask(llm, rid, question="hello", key="sk-good"):
    return json.dumps({
        "type": "request", "id": f"r-{rid}", "kind": "answer",
        "payload": {"request_id": rid, "question": question, "transcript": [{"who": "remote", "text": "context"}],
                    "base_url": llm.base_url, "model": "m", "key": key},
    })


async def answer_events(ws, rid, timeout=10):
    out = []
    async with asyncio.timeout(timeout):
        while True:
            m = json.loads(await ws.recv())
            if m.get("type") == "event" and m["payload"].get("request_id") == rid:
                out.append(m["payload"])
                if m["payload"]["done"]:
                    return out


async def test_answer_streams_bullets_then_done(url, llm):
    ws = await authed(url)
    await ws.send(ask(llm, "a1"))
    evs = await answer_events(ws, "a1")
    last = evs[-1]
    assert last["done"] and "error" not in last
    assert last["bullets"] == ["Shard by tenant id", "Queue writes and batch them"]
    assert last["code"]["lang"] == "python"
    assert "Remote: context" in llm.requests[0]["body"]["messages"][1]["content"]


async def test_wrong_key_reports_error_event(url, llm):
    ws = await authed(url)
    await ws.send(ask(llm, "a2", key="sk-bad"))
    last = (await answer_events(ws, "a2"))[-1]
    assert last["done"] and "rejected" in last["error"]


async def test_invalid_request_is_rejected_cleanly(url, llm):
    ws = await authed(url)
    await ws.send(json.dumps({"type": "request", "id": "x", "kind": "answer",
                              "payload": {"request_id": "a3", "question": "", "base_url": llm.base_url, "model": "m"}}))
    last = (await answer_events(ws, "a3"))[-1]
    assert last["done"] and last["error"] == "Invalid answer request"


async def test_newer_answer_cancels_the_older_one(url, llm):
    ws = await authed(url)
    await ws.send(ask(llm, "old", question="SLOW question"))
    await asyncio.sleep(0.3)
    await ws.send(ask(llm, "new", question="fast one"))
    new = await answer_events(ws, "new")
    assert new[-1]["done"] and not new[-1].get("error")
    await asyncio.sleep(1.5)  # the old stream must never report done
    ws.close_timeout = 1
    try:
        async with asyncio.timeout(0.3):
            while True:
                m = json.loads(await ws.recv())
                assert not (m.get("type") == "event" and m["payload"].get("request_id") == "old" and m["payload"]["done"])
    except TimeoutError:
        pass


async def test_llm_test_reports_ok_and_clear_failures(url, llm):
    ws = await authed(url)

    async def run(rid, **kw):
        payload = {"base_url": llm.base_url, "model": "m", "key": "sk-good"} | kw
        await ws.send(json.dumps({"type": "request", "id": rid, "kind": "llm_test", "payload": payload}))
        while True:
            m = json.loads(await asyncio.wait_for(ws.recv(), 10))
            if m.get("id") == rid:
                return m["payload"]

    assert await run("t1") == {"ok": True}
    bad = await run("t2", key="sk-wrong")
    assert bad["ok"] is False and "rejected" in bad["message"]
    assert (await run("t3", base_url="http://127.0.0.1:9/v1"))["message"].startswith("Cannot reach")
    assert (await run("t4", model=""))["ok"] is False
