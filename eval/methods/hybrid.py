"""Staged pipeline for screenshots without UIA: OCR first, icon rules only when no text line matches strongly.

1. OCR lines (needed anyway for snapping). A line scoring >= TEXT_MIN against the instruction is returned as the target.
2. Otherwise run the icon detector and let `rules.choose` pick (window controls, OCR snap, toolbar order).
3. If no rule fires: with CUE_HYBRID_RANKER=1 rank the small candidates with the trained ranker, with CUE_HYBRID_CLIP=1 with
   zero-shot CLIP, else fall back to a weak text match
   (score >= uia.MIN_SCORE) or abstain.
With CUE_HYBRID_RANKER=1 and CUE_HYBRID_ROUTE=1, instructions that name a glyph (`route() == "icon"`) skip OCR: detector, the OCR-free
rules (window control, toolbar) and the ranker answer when its top-1/top-2 margin is >= CUE_RANK_MARGIN; otherwise OCR runs and the
steps above apply, so a wrong route costs time, not accuracy.
On the unrouted ranker path a pick whose top-1/top-2 margin is below `text_rank_margin` (env CUE_TEXT_RANK_MARGIN, default 0 = always guess) is
dropped: on the window-crop benchmark that pick is right 12% of the time and still returns a box when the label is not on screen.
Env: CUE_HYBRID_TEXT_MIN (default 0.8). Per-rule coverage and stage timings are reported by `extra()`.
"""
from __future__ import annotations

import os
import re
import time
from collections import defaultdict

from PIL import Image

from ..metrics import Box, center, percentile, point_in_box
from . import clip, detect, icons, ocr, ranker, rules
from .uia import MIN_SCORE, score

_fired: dict[str, list[bool]] = defaultdict(list)
_ocr_ms: list[float] = []
_det_ms: list[float] = []
_ranker_margins: list[tuple[float, bool]] = []  # eval only: (top-1/top-2 margin, was the pick right) on the unrouted ranker path


def _best_text(lines, instruction):
    scored = [(score(instruction, t), b) for t, b in lines]
    return max(scored, key=lambda s: s[0]) if scored else (0.0, None)


_GLYPH_WORDS = r"\b(icon|glyph|symbol|arrow|avatar|logo|hamburger|navigation|gear)\b"
_ICON_INTENTS = ("close", "minimize", "maximize", "back", "settings", "search")
_TEXT_NOUNS = r"\b(menu|tab|link)\b"


def route(instruction: str) -> str:
    """"icon" when the control is probably a glyph with no label (so OCR cannot find it), else "text"."""
    t = instruction.lower()
    if re.search(_GLYPH_WORDS, t):
        return "icon"
    want = rules.intent(instruction)
    if want not in _ICON_INTENTS:
        return "text"
    if re.search(_TEXT_NOUNS, t) and want not in ("close", "minimize", "maximize"):
        return "text"  # "the Settings tab" is a labelled tab, not the gear
    return "icon"


def margin(sims: list[float]) -> float:
    """Gap between the best and second best similarity: how sure the ranker is."""
    if len(sims) < 2:
        return float("inf") if sims else 0.0
    best = sorted(sims, reverse=True)
    return best[0] - best[1]


def _clip_pick(img, cands, instruction, rank=clip.rank) -> tuple[Box | None, float]:
    small = [(b, s) for b, s in cands if (b[2] - b[0]) <= 0.25 and (b[3] - b[1]) <= 0.25][:16]
    if not small:
        return None, 0.0
    sims = rank(img, [b for b, _ in small], instruction)
    return small[max(range(len(sims)), key=sims.__getitem__)][0], margin(sims)


def _hit(rule, box, truth, ocr_ms=None, det_ms=None):
    """Eval bookkeeping: only when the ground truth is known (a live call passes none, so nothing accumulates)."""
    if truth is None:
        return
    _fired[rule].append(box is not None and point_in_box(center(box), truth))
    if ocr_ms is not None:
        _ocr_ms.append(ocr_ms)
    if det_ms is not None:
        _det_ms.append(det_ms)


def _icon_route(img, instruction, truth, text_min, t0) -> tuple[Box | None, float, str]:
    """Detector first, no OCR. Window-control/toolbar rules and a confident ranker answer; anything else runs OCR as before."""
    cands = detect.detect(img)
    t1 = time.perf_counter()
    pick = rules.choose(instruction, cands, [], img.size)  # no OCR lines: only the OCR-free rules can fire
    box, rule, conf = (pick.box, pick.rule, float("inf")) if pick else (None, "none", 0.0)
    if box is None:
        box, conf = _clip_pick(img, cands, instruction, ranker.rank)
        rule = "ranker"
    if box is not None and conf >= float(os.environ.get("CUE_RANK_MARGIN", "0.02")):
        _hit(f"icon-route {rule}", box, truth, det_ms=(t1 - t0) * 1000)
        return box, (time.perf_counter() - t0) * 1000, rule
    lines = ocr.read(img)  # fallback: same decisions as the unrouted path
    s, tbox = _best_text(lines, instruction)
    pick = None if (tbox is not None and s >= text_min) else rules.choose(instruction, cands, lines, img.size)
    if tbox is not None and s >= text_min:
        box, rule = tbox, "text"
    elif pick:
        box, rule = pick.box, pick.rule
    elif box is None and tbox is not None and s >= MIN_SCORE:
        box, rule = tbox, "weak_text"
    elif box is not None:
        rule = "ranker"
    else:
        rule = "none"
    _hit(f"icon-route fallback {rule}", box, truth, det_ms=(t1 - t0) * 1000)
    return box, (time.perf_counter() - t0) * 1000, rule


def ground(img: Image.Image, instruction: str, truth: Box | None = None, *, ranker_on: bool | None = None,
           route_on: bool | None = None, clip_on: bool | None = None, text_rank_margin: float | None = None) -> tuple[Box | None, float, str]:
    """Locate the control named by `instruction` in an in-memory screenshot: (normalized box or None, ms, rule that fired).
    Flags default to the CUE_HYBRID_* env switches (eval); a live caller passes them explicitly. `truth` only feeds eval stats."""
    use_ranker = ranker_on if ranker_on is not None else os.environ.get("CUE_HYBRID_RANKER") == "1"
    use_route = route_on if route_on is not None else os.environ.get("CUE_HYBRID_ROUTE") == "1"
    use_clip = use_ranker or (clip_on if clip_on is not None else os.environ.get("CUE_HYBRID_CLIP") == "1")
    ocr._get(), detect._get()
    if use_ranker:
        ranker._load()
    elif use_clip:
        clip._load()
    text_min = float(os.environ.get("CUE_HYBRID_TEXT_MIN", "0.8"))
    t0 = time.perf_counter()
    if use_ranker and use_route and route(instruction) == "icon":
        return _icon_route(img, instruction, truth, text_min, t0)
    lines = ocr.read(img)
    t1 = time.perf_counter()
    s, tbox = _best_text(lines, instruction)
    if tbox is not None and s >= text_min:
        _hit("text", tbox, truth, ocr_ms=(t1 - t0) * 1000)
        return tbox, (time.perf_counter() - t0) * 1000, "text"
    cands = detect.detect(img)
    t2 = time.perf_counter()
    pick = rules.choose(instruction, cands, lines, img.size)
    box, rule = (pick.box, pick.rule) if pick else (None, "none")
    if box is None and use_clip:
        box, conf = _clip_pick(img, cands, instruction, ranker.rank if use_ranker else clip.rank)
        rule = "ranker" if use_ranker else "clip"
        if truth is not None:
            _ranker_margins.append((conf, box is not None and point_in_box(center(box), truth)))
        if box is not None and conf < (text_rank_margin if text_rank_margin is not None else float(os.environ.get("CUE_TEXT_RANK_MARGIN", "0"))):
            box, rule = None, "none"  # a guess is worse than "not found": a miss lets the planner try again
    if box is None and tbox is not None and s >= MIN_SCORE:
        box, rule = tbox, "weak_text"
    _hit(rule, box, truth, ocr_ms=(t1 - t0) * 1000, det_ms=(t2 - t1) * 1000)
    return box, (time.perf_counter() - t0) * 1000, rule


def predict(item) -> tuple[Box | None, float]:
    box, ms, _ = ground(Image.open(item.image), item.instruction, item.bbox)
    return box, ms


def extra() -> dict:
    out = {}
    for rule, hits in sorted(_fired.items()):
        out[f"rule {rule}"] = f"fired {len(hits)}, correct {sum(hits)} ({sum(hits) / len(hits):.0%})"
    if _ocr_ms:
        out["stage ocr ms p50"] = f"{percentile(_ocr_ms, 50):.0f}"
    if _det_ms:
        out["stage detector ms p50"] = f"{percentile(_det_ms, 50):.0f} (n={len(_det_ms)})"
    return out
