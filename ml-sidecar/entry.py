"""PyInstaller entry point (the package's __main__ uses relative imports)."""
import asyncio
import sys

from cue_sidecar.__main__ import main

if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
