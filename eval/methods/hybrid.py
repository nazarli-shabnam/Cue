"""Staged pipeline for screenshots without UIA: OCR first, icon rules only when no text line matches strongly.

1. OCR lines (needed anyway for snapping). A line scoring >= TEXT_MIN against the instruction is returned as the target.
2. Otherwise run the icon detector and let `rules.choose` pick (window controls, OCR snap, toolbar order).
3. If no rule fires: with CUE_HYBRID_RANKER=1 rank the small candidates with the trained ranker, with CUE_HYBRID_CLIP=1 with
   zero-shot CLIP, else fall back to a weak text match
   (score >= uia.MIN_SCORE) or abstain.
Env: CUE_HYBRID_TEXT_MIN (default 0.8). Per-rule coverage and stage timings are reported by `extra()`.
"""
from __future__ import annotations

import os
import time
from collections import defaultdict

from PIL import Image

from ..metrics import Box, center, percentile, point_in_box
from . import clip, detect, icons, ocr, ranker, rules
from .uia import MIN_SCORE, score

_fired: dict[str, list[bool]] = defaultdict(list)
_ocr_ms: list[float] = []
_det_ms: list[float] = []


def _best_text(lines, instruction):
    scored = [(score(instruction, t), b) for t, b in lines]
    return max(scored, key=lambda s: s[0]) if scored else (0.0, None)


def _clip_pick(img, cands, instruction, rank=clip.rank) -> Box | None:
    small = [(b, s) for b, s in cands if (b[2] - b[0]) <= 0.25 and (b[3] - b[1]) <= 0.25][:16]
    if not small:
        return None
    sims = rank(img, [b for b, _ in small], instruction)
    return small[max(range(len(sims)), key=sims.__getitem__)][0]


def predict(item) -> tuple[Box | None, float]:
    ocr._get(), detect._get()
    use_ranker = os.environ.get("CUE_HYBRID_RANKER") == "1"  # trained ranker (models/icon-ranker) instead of zero-shot CLIP
    use_clip = use_ranker or os.environ.get("CUE_HYBRID_CLIP") == "1"
    if use_ranker:
        ranker._load()
    elif use_clip:
        clip._load()
    text_min = float(os.environ.get("CUE_HYBRID_TEXT_MIN", "0.8"))
    img = Image.open(item.image)
    t0 = time.perf_counter()
    lines = ocr.read(img)
    t1 = time.perf_counter()
    s, tbox = _best_text(lines, item.instruction)
    if tbox is not None and s >= text_min:
        _ocr_ms.append((t1 - t0) * 1000)
        _fired["text"].append(point_in_box(center(tbox), item.bbox))
        return tbox, (time.perf_counter() - t0) * 1000
    cands = detect.detect(img)
    t2 = time.perf_counter()
    pick = rules.choose(item.instruction, cands, lines, img.size)
    box, rule = (pick.box, pick.rule) if pick else (None, "none")
    if box is None and use_clip:
        box, rule = _clip_pick(img, cands, item.instruction, ranker.rank if use_ranker else clip.rank), "ranker" if use_ranker else "clip"
    if box is None and tbox is not None and s >= MIN_SCORE:
        box, rule = tbox, "weak_text"
    _ocr_ms.append((t1 - t0) * 1000)
    _det_ms.append((t2 - t1) * 1000)
    _fired[rule].append(box is not None and point_in_box(center(box), item.bbox))
    return box, (time.perf_counter() - t0) * 1000


def extra() -> dict:
    out = {}
    for rule, hits in sorted(_fired.items()):
        out[f"rule {rule}"] = f"fired {len(hits)}, correct {sum(hits)} ({sum(hits) / len(hits):.0%})"
    if _ocr_ms:
        out["stage ocr ms p50"] = f"{percentile(_ocr_ms, 50):.0f}"
    if _det_ms:
        out["stage detector ms p50"] = f"{percentile(_det_ms, 50):.0f} (n={len(_det_ms)})"
    return out
