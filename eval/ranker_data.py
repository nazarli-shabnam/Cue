"""Training pairs (control box, functional name) for the icon ranker.

Two sources:
- our own UI Automation harvest (`eval\\harvest.ps1` -> `eval\\data\\harvest\\raw.jsonl`): every named control of freshly launched,
  clean app windows, ground truth straight from UI Automation;
- Widget Captioning (Google Research, CC BY 4.0, built on Rico, see NOTICE): short human captions of Android widgets, read from
  the Hugging Face mirror `rootsautomation/RICO-WidgetCaptioning` (needs `datasets`; used from the Colab notebook).
Never used for training: ScreenSpot and the window-crop benchmark (wc-bench).

A pair says "this box on this screen is called <name>". `group` ties pairs of one screen together so the trainer can use the
other controls of the same screen as hard negatives. `app` lets the trainer hold out whole apps.
"""
from __future__ import annotations

import json
import re
import zlib
from dataclasses import dataclass
from pathlib import Path

from .build_bench import MAX_AREA, MIN_SIDE, TARGET_ROLES

MAX_WORDS = 6
BENCH_APPS = {"notepad", "paint", "calculator", "settings"}  # app identities shared with wc-bench (images differ)


@dataclass(frozen=True)
class Pair:
    source: str  # "harvest" | "rico"
    image: str  # harvest: path relative to the harvest folder; rico: screen id
    group: str  # one id per screen
    app: str
    box: tuple[float, float, float, float]  # normalized x1, y1, x2, y2
    name: str
    role: str = ""


def clean_name(text: str) -> str:
    """A short single-line functional name, or "" when the text is not usable as one."""
    if "\n" in text:
        return ""
    t = re.sub(r"\s+", " ", text.replace("​", "")).strip()
    return t if t and len(t.split()) <= MAX_WORDS else ""


def name_for(captions: list[str]) -> str:
    """Widget Captioning has several human captions per widget: take the shortest usable one, lower-cased."""
    usable = [c for c in (clean_name(c) for c in captions) if c]
    return min(usable, key=lambda c: (len(c), c)).lower() if usable else ""


def harvest_pairs(root: str | Path) -> list[Pair]:
    """Usable controls from raw.jsonl: control roles, a name that is unique in its capture, a control-sized box."""
    root = Path(root)
    out: list[Pair] = []
    for line in (root / "raw.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        cap = json.loads(line)
        names = [e["name"] for e in cap["elements"]]
        for e in cap["elements"]:
            x1, y1, x2, y2 = e["bbox"]
            w, h = x2 - x1, y2 - y1
            name = clean_name(e["name"])
            if (not name or e["role"] not in TARGET_ROLES or names.count(e["name"]) != 1
                    or w < MIN_SIDE or h < MIN_SIDE or w * h > MAX_AREA):
                continue
            out.append(Pair("harvest", cap["image"], cap["image"], cap["app"], (x1, y1, x2, y2), name, e["role"]))
    return out


def is_val(group: str, percent: int = 15) -> bool:
    """Stable per-screen split: the same screen is always train or always validation."""
    return zlib.crc32(group.encode("utf-8")) % 100 < percent


def rico_pairs(split: str, limit: int | None = None):
    """Yield (Pair, PIL image) from Widget Captioning. Streams, so nothing large is stored; one row = one widget."""
    from datasets import load_dataset

    ds = load_dataset("rootsautomation/RICO-WidgetCaptioning", split=split, streaming=True)
    n = 0
    for row in ds:
        name = name_for(row["captions"])
        x1, y1, x2, y2 = row["bbox"]
        if not name or x2 <= x1 or y2 <= y1 or (x2 - x1) * (y2 - y1) > MAX_AREA or min(x2 - x1, y2 - y1) < MIN_SIDE:
            continue
        yield Pair("rico", str(row["screenId"]), f"rico:{row['screenId']}", "rico", (x1, y1, x2, y2), name), row["image"]
        n += 1
        if limit and n >= limit:
            return
