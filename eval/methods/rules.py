"""Zero-cost icon picking: UI-convention rules over detector candidates and OCR lines. Pure functions, no I/O.

choose(instruction, candidates, ocr_lines, size) -> Pick(box, rule) | None (abstain).
Rules, in order (all geometry-local, since the target window can be anywhere in the image):
  window_control  close / minimize / maximize: a row cluster of small square candidates (Windows caption buttons,
                  [min][max][close]); close = rightmost, maximize = next, minimize = next. macOS traffic lights are not handled.
  ocr_snap        words of the instruction match an OCR line: the smallest candidate enclosing the line (field, labelled
                  button), or a small candidate adjacent on the same row (icon next to its label). For "search" prefer the
                  small magnifier inside/next to the field.
  toolbar         back = leftmost small icon of the leftmost toolbar cluster in the topmost band (menu/settings are not
                  handled: a hamburger may follow a back arrow, and the caption buttons share the right edge with a gear).
Boxes are normalized (x1, y1, x2, y2); `size` is the image (width, height) in pixels so shapes can be judged in pixels.
"""
from __future__ import annotations

import re
from dataclasses import dataclass

from ..metrics import Box
from .uia import score as text_score

SMALL_H = 0.06  # an icon is at most this share of the image height ...
MIN_PX = 8  # ... and at least this many pixels tall/wide
ASPECT = (0.65, 1.5)  # width/height of a roughly square icon
SNAP_MIN = 0.6  # OCR line score needed to anchor on text
ADJ_GAP = 1.5  # max gap between icon and its label, in icon widths

INTENTS = {
    "close": r"\b(close|exit|dismiss)\b",
    "minimize": r"\bminimi[sz]e\b",
    "maximize": r"\b(maximi[sz]e|restore)\b",
    "search": r"\b(search|find)\b",
    "back": r"\b(back|previous)\b",
    "menu": r"\b(menu|hamburger|navigation)\b",
    "settings": r"\b(settings?|gear|preferences?)\b",
}


@dataclass(frozen=True)
class Pick:
    box: Box
    rule: str


def intent(instruction: str) -> str | None:
    t = instruction.lower()
    for name, pat in INTENTS.items():
        if re.search(pat, t):
            return name
    return None


def _px(b: Box, size: tuple[int, int]) -> tuple[float, float, float, float]:
    return (b[0] * size[0], b[1] * size[1], b[2] * size[0], b[3] * size[1])


def _wh(b: Box, size) -> tuple[float, float]:
    x1, y1, x2, y2 = _px(b, size)
    return x2 - x1, y2 - y1


def _c(b: Box) -> tuple[float, float]:
    return (b[0] + b[2]) / 2, (b[1] + b[3]) / 2


def small_squares(boxes: list[Box], size) -> list[Box]:
    out = []
    for b in boxes:
        w, h = _wh(b, size)
        if MIN_PX <= h <= SMALL_H * size[1] and MIN_PX <= w and ASPECT[0] <= w / h <= ASPECT[1]:
            out.append(b)
    return out


def dedupe(boxes: list[Box], size) -> list[Box]:
    """The detector often returns a button and the glyph inside it. Keep the outer box when it is still icon-sized
    (it is what a UI element's bounds look like) and drop boxes that lie (>= 90%) inside a kept icon-sized box."""
    kept: list[Box] = []
    for b in sorted(boxes, key=_area, reverse=True):
        if any(_inter(b, k) >= 0.9 * _area(b) for k in kept if small_squares([k], size)):
            continue
        kept.append(b)
    return kept


def _inter(a: Box, b: Box) -> float:
    return max(0.0, min(a[2], b[2]) - max(a[0], b[0])) * max(0.0, min(a[3], b[3]) - max(a[1], b[1]))


def row_clusters(boxes: list[Box], size, min_members: int = 2) -> list[list[Box]]:
    """Groups of small squares on one row (centers within half an icon height), each sorted left to right.
    Members further apart than 3 icon widths start a new cluster."""
    rows: list[list[Box]] = []
    for b in sorted(boxes, key=lambda b: _c(b)[1]):
        h = _wh(b, size)[1]
        for r in rows:
            if abs(_c(r[0])[1] - _c(b)[1]) * size[1] <= 0.5 * h:
                r.append(b)
                break
        else:
            rows.append([b])
    out = []
    for r in rows:
        r.sort(key=lambda b: _c(b)[0])
        cur = [r[0]]
        for b in r[1:]:
            gap = (b[0] - cur[-1][2]) * size[0]
            if gap <= 3 * _wh(b, size)[0]:
                cur.append(b)
            else:
                if len(cur) >= min_members:
                    out.append(cur)
                cur = [b]
        if len(cur) >= min_members:
            out.append(cur)
    return sorted(out, key=lambda c: _c(c[0])[1])  # topmost first


def _window_control(which: str, boxes: list[Box], size) -> Box | None:
    clusters = [c for c in row_clusters(small_squares(boxes, size), size) if len(c) <= 4]
    if not clusters:
        return None
    top = min(_c(c[0])[1] for c in clusters)
    band = [c for c in clusters if _c(c[0])[1] - top <= 0.05]  # caption buttons share the topmost band of a window
    c = max(band, key=lambda c: c[-1][2])  # and sit at its right edge
    n = len(c)
    if n < 3 and which != "close":
        return None  # [min][close], [max][close] (a button was missed) and [min][max] look alike: abstain rather than guess
    idx = {"close": n - 1, "maximize": n - 2, "minimize": n - 3}[which]
    return c[idx] if 0 <= idx < n else None


def _contains(outer: Box, inner: tuple[float, float]) -> bool:
    return outer[0] <= inner[0] <= outer[2] and outer[1] <= inner[1] <= outer[3]


def _area(b: Box) -> float:
    return max(0.0, b[2] - b[0]) * max(0.0, b[3] - b[1])


def _ocr_snap(instruction: str, boxes: list[Box], ocr: list[tuple[str, Box]], size, want: str | None) -> Box | None:
    scored = sorted(((text_score(instruction, t), b) for t, b in ocr), key=lambda s: -s[0])
    if not scored or scored[0][0] < SNAP_MIN:
        return None
    line = scored[0][1]
    squares = small_squares(boxes, size)
    enclosing = [b for b in boxes if _contains(b, _c(line)) and _area(b) >= _area(line) * 0.9 and _area(b) <= 0.35]
    if want == "search":  # the magnifier sits inside or at the end of the field
        for field in sorted(enclosing, key=_area):
            inside = [s for s in squares if _contains(field, _c(s)) and _area(s) < _area(field)]
            if inside:
                return min(inside, key=lambda s: min(abs(_c(s)[0] - field[0]), abs(_c(s)[0] - field[2])))
    if enclosing:
        return min(enclosing, key=_area)
    lh = max(1e-6, line[3] - line[1])
    near = []
    for s in squares:
        if abs(_c(s)[1] - _c(line)[1]) > lh:  # same row
            continue
        w = _wh(s, size)[0]
        gap = (line[0] - s[2]) * size[0] if s[2] <= line[0] else (s[0] - line[2]) * size[0]
        if 0 <= gap <= ADJ_GAP * w:
            near.append((0 if s[2] <= line[0] else 1, gap, s))  # icon-before-label first
    return min(near, key=lambda n: (n[0], n[1]))[2] if near else None


def _toolbar(boxes: list[Box], size) -> Box | None:
    """Back: the leftmost icon of the leftmost toolbar cluster in the topmost band."""
    clusters = row_clusters(small_squares(boxes, size), size, min_members=2)
    if not clusters:
        return None
    top = min(_c(c[0])[1] for c in clusters)
    band = [c for c in clusters if _c(c[0])[1] - top <= 0.05]
    return min(band, key=lambda c: c[0][0])[0]


def choose(instruction: str, candidates: list[tuple[Box, float]], ocr: list[tuple[str, Box]], size: tuple[int, int]) -> Pick | None:
    boxes = dedupe([b for b, _ in candidates], size)
    want = intent(instruction)
    if want in ("close", "minimize", "maximize") and not re.search(r"\b(tab|dialog|popup|banner)\b", instruction.lower()):
        b = _window_control(want, boxes, size)
        if b:
            return Pick(b, "window_control")
    b = _ocr_snap(instruction, boxes, ocr, size, want)
    if b:
        return Pick(b, "ocr_snap")
    if want == "back":
        b = _toolbar(boxes, size)
        if b:
            return Pick(b, "toolbar")
    return None
