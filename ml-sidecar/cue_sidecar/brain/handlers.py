"""`answer` request: stream a model reply and push it as `answer` events. A newer `answer` cancels this one
(server-level cancel-older), so cancellation just stops quietly."""
import time
from typing import Any

from . import answer_format
from . import planner
from .client import LLMError, complete, stream_chat
from .prompt import build_messages

EMIT_EVERY_S = 0.05


def _event(request_id: str, text: str, done: bool, error: str | None = None) -> dict[str, Any]:
    a = answer_format.parse(text)
    ev: dict[str, Any] = {"request_id": request_id, "bullets": a.bullets, "done": done}
    if a.code:
        ev["code"] = a.code
    if error:
        ev["error"] = error
    return ev


async def answer(session, payload: dict[str, Any]) -> dict[str, Any]:
    rid = str(payload.get("request_id", ""))
    question = str(payload.get("question", "")).strip()
    base_url = str(payload.get("base_url", ""))
    model = str(payload.get("model", ""))
    if not (rid and question and model and base_url.startswith(("http://", "https://"))):
        session.emit("answer", _event(rid, "", True, "Invalid answer request"))
        return {"ok": False}
    messages = build_messages(question, payload.get("transcript") or [])
    text, last = "", 0.0
    try:
        async for delta in stream_chat(base_url, payload.get("key") or None, model, messages):
            text += delta
            now = time.monotonic()
            if now - last >= EMIT_EVERY_S:
                last = now
                session.emit("answer", _event(rid, text, False))
    except LLMError as e:
        session.emit("answer", _event(rid, text, True, str(e)))
        return {"ok": False}
    session.emit("answer", _event(rid, text, True, None if text.strip() else "The model returned no answer"))
    return {"ok": True}


async def llm_test(session, payload: dict[str, Any]) -> dict[str, Any]:
    """Settings panel "Test": one tiny request to prove the address, model and key work. Never raises."""
    base_url, model = str(payload.get("base_url", "")), str(payload.get("model", ""))
    if not (model and base_url.startswith(("http://", "https://"))):
        return {"ok": False, "message": "Provider or model is missing"}
    messages = [{"role": "user", "content": "Reply with the single word OK."}]
    stream = stream_chat(base_url, payload.get("key") or None, model, messages, timeout_s=15, max_tokens=5)
    try:
        await anext(stream)  # the first token (or a clean end) means the service accepted us
    except StopAsyncIteration:
        pass
    except LLMError as e:
        return {"ok": False, "message": str(e)}
    finally:
        await stream.aclose()
    return {"ok": True}


async def plan(session, payload: dict[str, Any]) -> dict[str, Any]:
    """`plan` request: question + foreground exe + visible control labels -> a Tutorial v1 dict, or {ok: False, error}. One repair retry.
    Only the cleaned exe name, labels and roles reach the model; anything else in the payload (titles, values) is ignored."""
    question = str(payload.get("question", "")).strip()[:500]
    base_url, model = str(payload.get("base_url", "")), str(payload.get("model", ""))
    exe = planner.clean_exe(payload.get("exe"))
    if not (question and exe and model and base_url.startswith(("http://", "https://"))):
        return {"ok": False, "error": "Invalid plan request"}
    done = [planner._one_line(d, planner.MAX_TEXT) for d in (payload.get("done") or [])[: planner.MAX_DONE] if str(d).strip()]
    controls = planner.clean_controls(payload.get("controls"))
    messages = planner.build_messages(question, exe, controls, done)
    key = payload.get("key") or None
    for attempt in range(2):
        try:
            text = await complete(base_url, key, model, messages, json_mode=True, timeout_s=90, max_tokens=1500, temperature=0.2)
            return {"ok": True, "tutorial": planner.parse_plan(text, exe, controls)}
        except planner.CannotHelp:
            return {"ok": False, "error": "Cue can't turn that into steps in this app"}
        except planner.PlanError as e:
            if attempt == 1:
                if isinstance(e, planner.UnseenFirstStep):
                    return {"ok": False, "error": "The model's first step is not a control on screen"}
                return {"ok": False, "error": "The model's plan could not be used"}
            messages = planner.repair_messages(messages, text, str(e))
        except LLMError as e:
            return {"ok": False, "error": str(e)}
    return {"ok": False, "error": "The model's plan could not be used"}


HANDLERS = {"answer": answer, "llm_test": llm_test, "plan": plan}
