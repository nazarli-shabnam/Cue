"""Icon-only targets: detector proposals (icon_detect_v3 ONNX) ranked by CLIP similarity to the instruction.

Env: CUE_ICON_TOPK (default 16) candidates kept by detector score; CUE_ICON_MAX_SIDE (default 0.25) drops boxes wider or
taller than this share of the image (whole panels are not icons). Detector env: see detect.py; CLIP env: see clip.py.
`extra()` reports the oracle (the target's center lies inside some kept candidate) so ranking errors can be told apart
from proposal misses.
"""
from __future__ import annotations

import os
import time

from PIL import Image

from ..metrics import Box, center, point_in_box
from . import clip, detect

_oracle: list[bool] = []


def candidates(img: Image.Image) -> list[tuple[Box, float]]:
    top = int(os.environ.get("CUE_ICON_TOPK", "16"))
    mx = float(os.environ.get("CUE_ICON_MAX_SIDE", "0.25"))
    boxes = [(b, s) for b, s in detect.detect(img) if (b[2] - b[0]) <= mx and (b[3] - b[1]) <= mx]
    return boxes[:top]  # detect() returns best first


def best(img: Image.Image, instruction: str) -> tuple[Box | None, float, list[tuple[Box, float]]]:
    cands = candidates(img)
    if not cands:
        return None, 0.0, cands
    sims = clip.rank(img, [b for b, _ in cands], instruction)
    i = max(range(len(sims)), key=sims.__getitem__)
    return cands[i][0], sims[i], cands


def predict(item) -> tuple[Box | None, float]:
    detect._get(), clip._load()
    img = Image.open(item.image)
    t0 = time.perf_counter()
    box, _sim, cands = best(img, item.instruction)
    ms = (time.perf_counter() - t0) * 1000
    _oracle.append(any(point_in_box(center(b), item.bbox) for b, _ in cands))
    return box, ms


def extra() -> dict:
    return {"oracle (target centre inside a kept candidate)": sum(_oracle) / len(_oracle) if _oracle else 0.0}
