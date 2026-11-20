"""OCR + ranking baseline: RapidOCR (PaddleOCR det+rec on ONNX Runtime, CPU) finds text boxes, the same fuzzy scorer
as the UIA method ranks them against the instruction. Only finds targets that have visible text.

Env: CUE_OCR_MAX_SIDE (default 960) downscales the longer image side before detection (0 = no resize);
CUE_OCR_THREADS (default 4) sets ONNX Runtime intra-op threads (more was slower on the dev laptop).
"""
from __future__ import annotations

import os
import time

import numpy as np
from PIL import Image

from ..metrics import Box
from .uia import MIN_SCORE, score

_engine = None


def _get():
    global _engine
    if _engine is None:
        from rapidocr_onnxruntime import RapidOCR

        _engine = RapidOCR(intra_op_num_threads=int(os.environ.get("CUE_OCR_THREADS", "4")), inter_op_num_threads=1)
        _engine(np.zeros((64, 64, 3), dtype=np.uint8), use_cls=False)  # warm up; load time is not counted
    return _engine


def read(img: Image.Image) -> list[tuple[str, Box]]:
    """Text lines with normalized boxes."""
    img = img.convert("RGB")
    side = int(os.environ.get("CUE_OCR_MAX_SIDE", "960"))
    if side and max(img.size) > side:
        k = side / max(img.size)
        img = img.resize((round(img.width * k), round(img.height * k)), Image.BILINEAR)
    w, h = img.size
    result, _ = _get()(np.asarray(img)[:, :, ::-1], use_cls=False)  # BGR input; UI text is horizontal, skip the angle classifier
    out = []
    for pts, text, _conf in result or []:
        xs, ys = [p[0] for p in pts], [p[1] for p in pts]
        out.append((text, (max(0.0, min(xs) / w), max(0.0, min(ys) / h), min(1.0, max(xs) / w), min(1.0, max(ys) / h))))
    return out


def best_box(lines: list[tuple[str, Box]], instruction: str) -> Box | None:
    scored = [(score(instruction, t), b) for t, b in lines]
    scored = [s for s in scored if s[0] >= MIN_SCORE]
    return max(scored, key=lambda s: s[0])[1] if scored else None


def predict(item) -> tuple[Box | None, float]:
    _get()
    img = Image.open(item.image)
    t0 = time.perf_counter()
    box = best_box(read(img), item.instruction)
    return box, (time.perf_counter() - t0) * 1000
