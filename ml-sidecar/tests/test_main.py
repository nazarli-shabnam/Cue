"""The real entry point: token via stdin, port on stdout, exit when stdin closes."""
import json
import subprocess
import sys
from pathlib import Path

from websockets.sync.client import connect

TOKEN = "k" * 32
ROOT = Path(__file__).resolve().parent.parent


def test_stdin_token_port_line_and_exit_on_eof():
    p = subprocess.Popen(
        [sys.executable, "-m", "cue_sidecar"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        cwd=ROOT,
    )
    try:
        p.stdin.write(TOKEN + "\n")
        p.stdin.flush()
        port = json.loads(p.stdout.readline())["port"]
        with connect(f"ws://127.0.0.1:{port}") as ws:
            ws.send(json.dumps({"type": "hello", "token": TOKEN}))
            assert json.loads(ws.recv())["type"] == "hello_ok"
        p.stdin.close()  # parent gone
        assert p.wait(timeout=10) == 0
    finally:
        if p.poll() is None:
            p.kill()


def test_short_token_is_refused():
    p = subprocess.run([sys.executable, "-m", "cue_sidecar"], input="short\n", capture_output=True, text=True, timeout=10, cwd=ROOT)
    assert p.returncode == 2
    assert "short" not in p.stderr  # the token is never echoed
