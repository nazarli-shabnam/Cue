"""UIA baseline: fuzzy-match the instruction against the element names dumped with the screenshot.

Mirrors the ranking in src-tauri/src/win32/uia_match.rs (exact > prefix > contains > token overlap).
"""
from __future__ import annotations

import re
import time

from ..data import Element, Item
from ..metrics import Box

_WORD = re.compile(r"[a-z0-9]+")
_FILLER = {"click", "press", "open", "the", "a", "an", "on", "button", "menu", "item", "tab", "to", "select"}


def _tokens(s: str) -> list[str]:
    return [t for t in _WORD.findall(s.lower()) if t not in _FILLER]


def score(query: str, name: str) -> float:
    q, n = _tokens(query), _tokens(name)
    if not q or not n:
        return 0.0
    qs, ns = " ".join(q), " ".join(n)
    if qs == ns:
        return 1.0
    if ns.startswith(qs) or qs.startswith(ns):
        return 0.8
    if qs in ns or ns in qs:
        return 0.6
    overlap = len(set(q) & set(n)) / len(set(q) | set(n))
    return 0.5 * overlap


MIN_SCORE = 0.3


def best(query: str, elements: list[Element], min_score: float = MIN_SCORE) -> Element | None:
    ranked = sorted(elements, key=lambda e: score(query, e.name), reverse=True)
    if ranked and score(query, ranked[0].name) >= min_score:
        return ranked[0]
    return None


def predict(item: Item) -> tuple[Box | None, float]:
    """Returns (box or None, latency in ms). Latency covers matching only; the UIA tree walk is measured in Rust."""
    t0 = time.perf_counter()
    e = best(item.instruction, item.elements)
    ms = (time.perf_counter() - t0) * 1000
    return (e.bbox if e else None), ms
