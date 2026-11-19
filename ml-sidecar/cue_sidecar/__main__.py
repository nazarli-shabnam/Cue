"""Entry point. The token arrives as the first stdin line (never argv/env); the chosen port is the first stdout line.
Closing stdin (parent exited or died) shuts the sidecar down."""
import asyncio
import json
import sys

from . import server


async def main() -> int:
    loop = asyncio.get_running_loop()
    token = (await loop.run_in_executor(None, sys.stdin.readline)).strip()
    if len(token) < 16:
        print("cue-sidecar: missing token on stdin", file=sys.stderr)
        return 2
    srv = await server.start(token)
    print(json.dumps({"port": srv.sockets[0].getsockname()[1]}), flush=True)
    await loop.run_in_executor(None, sys.stdin.read)  # returns at EOF
    srv.close()
    await srv.wait_closed()
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
