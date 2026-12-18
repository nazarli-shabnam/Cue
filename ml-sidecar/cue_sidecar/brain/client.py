"""Minimal OpenAI-compatible streaming chat client (works with OpenAI, Ollama, LM Studio, OpenRouter, ...)."""
import json
from collections.abc import AsyncIterator

import httpx


class LLMError(Exception):
    """A failure whose message is safe and useful to show on the HUD (never contains the key or the response body)."""


class LLMBadRequest(LLMError):
    """HTTP 400: some servers reject optional parameters such as response_format."""


def _status_message(status: int) -> str:
    if status in (401, 403):
        return "The API key was rejected"
    if status == 404:
        return "Model or service URL not found"
    if status == 429:
        return "Rate limited, try again shortly"
    return f"The model service returned an error ({status})"


async def stream_chat(
    base_url: str,
    key: str | None,
    model: str,
    messages: list[dict],
    *,
    timeout_s: float = 30.0,
    max_tokens: int = 600,
    temperature: float = 0.3,
    json_mode: bool = False,
) -> AsyncIterator[str]:
    """Yield text deltas as they arrive."""
    url = base_url.rstrip("/") + "/chat/completions"
    headers = {"Content-Type": "application/json"}
    if key:
        headers["Authorization"] = f"Bearer {key}"
    body = {"model": model, "messages": messages, "stream": True, "temperature": temperature, "max_tokens": max_tokens}
    if json_mode:
        body["response_format"] = {"type": "json_object"}
    timeout = httpx.Timeout(timeout_s, connect=10.0)
    try:
        async with httpx.AsyncClient(timeout=timeout) as client:
            async with client.stream("POST", url, headers=headers, json=body) as resp:
                if resp.status_code != 200:
                    raise (LLMBadRequest if resp.status_code == 400 else LLMError)(_status_message(resp.status_code))
                async for line in resp.aiter_lines():
                    if not line.startswith("data:"):
                        continue
                    data = line[5:].strip()
                    if data == "[DONE]":
                        return
                    try:
                        delta = (json.loads(data)["choices"][0].get("delta") or {}).get("content")
                    except (ValueError, KeyError, IndexError, TypeError):
                        continue  # keep-alives and odd chunks are skipped
                    if delta:
                        yield delta
    except httpx.TimeoutException as e:
        raise LLMError("The model service timed out") from e
    except httpx.HTTPError as e:
        raise LLMError("Cannot reach the model service") from e


async def complete(base_url: str, key: str | None, model: str, messages: list[dict], *, json_mode: bool = False, **kw) -> str:
    """The whole reply as one string. With json_mode, a server that rejects response_format (HTTP 400) is retried without it."""
    for mode in ([True, False] if json_mode else [False]):
        text = ""
        try:
            async for delta in stream_chat(base_url, key, model, messages, json_mode=mode, **kw):
                text += delta
            return text
        except LLMBadRequest:
            if not mode:
                raise
    return ""
