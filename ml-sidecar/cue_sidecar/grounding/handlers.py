"""ground: locate a named control in a window screenshot (OCR, then icon detector + rules + ranker; see eval/methods/hybrid).

Request payload {image_b64 (any image Pillow reads: PNG, BMP), instruction}; result {box: [x0,y0,x1,y1] normalized | null, stage, ms}.
`stage` is the rule that fired ("text", "ranker", ...), "none" when nothing matched, "error" (with `message`) when the image or the
models are unusable. Inference runs on one worker thread, so a request cancelled by a newer one never runs next to it.
"""
import asyncio
import base64
import binascii
import io
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

from PIL import Image, UnidentifiedImageError

_REPO = str(Path(__file__).resolve().parents[3])  # the eval package lives at the repo root (bundled as a package when frozen)
if _REPO not in sys.path:
    sys.path.append(_REPO)

_POOL = ThreadPoolExecutor(max_workers=1, thread_name_prefix="ground")


def _engine(img: Image.Image, instruction: str):
    """Production configuration: trained ranker + glyph routing (the 51.2% window-crop benchmark setup). Tests replace this."""
    from eval.methods import hybrid

    # text_rank_margin: a live tutorial prefers "not found" (the planner can retry) to a ring on the wrong control (benchmark: 83% fewer wrong boxes, -2.4 points)
    box, ms, rule = hybrid.ground(img, instruction, ranker_on=True, route_on=True, text_rank_margin=0.01)
    return box, ms, rule


ENGINE = _engine


def _decode(b64: Any) -> Image.Image:
    if not isinstance(b64, str) or not b64:
        raise ValueError("image_b64 is required")
    try:
        img = Image.open(io.BytesIO(base64.b64decode(b64, validate=True)))
        img.load()
    except (binascii.Error, UnidentifiedImageError, OSError) as e:
        raise ValueError("image_b64 is not a valid image") from e
    return img.convert("RGB")


def _error(message: str) -> dict[str, Any]:
    return {"box": None, "stage": "error", "message": message, "ms": 0}


async def ground(session, payload: dict[str, Any]) -> dict[str, Any]:
    instruction = payload.get("instruction")
    if not isinstance(instruction, str) or not instruction.strip():
        return _error("instruction is required")
    try:
        img = _decode(payload.get("image_b64"))
    except ValueError as e:
        return _error(str(e))
    gen = session.state["ground_gen"] = session.state.get("ground_gen", 0) + 1

    def work():
        if session.state.get("ground_gen") != gen:  # superseded while queued behind a running call
            return None
        return ENGINE(img, instruction)

    try:
        out = await asyncio.get_running_loop().run_in_executor(_POOL, work)
    except FileNotFoundError as e:
        return _error(f"grounding models are missing: {Path(str(e.filename or e)).name}")
    except ImportError as e:
        return _error(f"grounding dependencies are missing: {e.name}")
    if out is None:
        return _error("superseded")
    box, ms, rule = out
    return {"box": [float(v) for v in box] if box is not None else None, "stage": rule, "ms": round(float(ms))}


HANDLERS = {"ground": ground}
