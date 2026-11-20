"""A tiny OpenAI-compatible streaming server for tests and live checks (no network, no real key).

Bearer 'sk-good' streams an answer; any other key gets 401. If the last user message contains SLOW the chunks are
spaced 0.4 s apart so cancellation can be tested. Run directly to get {"port": N} on stdout."""
import asyncio
import json
import sys

ANSWER = ["- Shard by tenant id", "\n- Queue writes and batch them", "\n```python\nprint('hi')\n```\n"]


class FakeLLM:
    def __init__(self) -> None:
        self.requests: list[dict] = []  # {"auth": str, "body": dict}
        self._server: asyncio.AbstractServer | None = None
        self.port = 0

    async def start(self) -> "FakeLLM":
        self._server = await asyncio.start_server(self._handle, "127.0.0.1", 0)
        self.port = self._server.sockets[0].getsockname()[1]
        return self

    @property
    def base_url(self) -> str:
        return f"http://127.0.0.1:{self.port}/v1"

    async def close(self) -> None:
        self._server.close()
        await self._server.wait_closed()

    async def _handle(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            head = await reader.readuntil(b"\r\n\r\n")
            headers = {}
            for line in head.decode().split("\r\n")[1:]:
                if ":" in line:
                    k, v = line.split(":", 1)
                    headers[k.strip().lower()] = v.strip()
            body = json.loads(await reader.readexactly(int(headers.get("content-length", "0"))) or b"{}")
            auth = headers.get("authorization", "")
            self.requests.append({"auth": auth, "body": body})
            if auth != "Bearer sk-good":
                writer.write(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                await writer.drain()
                return
            slow = "SLOW" in body["messages"][-1]["content"]
            writer.write(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")
            for piece in ANSWER:
                chunk = {"choices": [{"delta": {"content": piece}}]}
                writer.write(b"data: " + json.dumps(chunk).encode() + b"\n\n")
                await writer.drain()
                await asyncio.sleep(0.4 if slow else 0.02)
            writer.write(b"data: [DONE]\n\n")
            await writer.drain()
        except (asyncio.IncompleteReadError, ConnectionError):
            pass
        finally:
            writer.close()


async def main() -> None:
    srv = await FakeLLM().start()
    print(json.dumps({"port": srv.port}), flush=True)
    await asyncio.Event().wait()


if __name__ == "__main__":
    asyncio.run(main())
