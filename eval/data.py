"""Eval dataset loader. Datasets are eval-only and never committed.

Layout: <dir>/items.jsonl, one JSON object per line:
  {"image": "shots/a.png", "instruction": "File menu", "bbox": [x1,y1,x2,y2],   # normalized [0,1]
   "app": "notepad", "elements": [{"name": "File", "role": "MenuItem", "bbox": [..]}]}
`elements` is the UI Automation dump taken with the screenshot (used by the uia method only).
"""
from __future__ import annotations

import json
from dataclasses import dataclass, field
from pathlib import Path

from .metrics import Box


@dataclass
class Element:
    name: str
    role: str
    bbox: Box


@dataclass
class Item:
    image: Path
    instruction: str
    bbox: Box
    app: str = ""
    elements: list[Element] = field(default_factory=list)


def _box(v) -> Box:
    b = tuple(float(x) for x in v)
    if len(b) != 4 or not (0 <= b[0] < b[2] <= 1 and 0 <= b[1] < b[3] <= 1):
        raise ValueError(f"bad normalized bbox: {v}")
    return b  # type: ignore[return-value]


def load(directory: str | Path, limit: int | None = None) -> list[Item]:
    root = Path(directory)
    items: list[Item] = []
    with open(root / "items.jsonl", encoding="utf-8") as f:
        for line in f:
            if not line.strip():
                continue
            o = json.loads(line)
            items.append(
                Item(
                    image=root / o["image"],
                    instruction=o["instruction"],
                    bbox=_box(o["bbox"]),
                    app=o.get("app", ""),
                    elements=[Element(e["name"], e.get("role", ""), _box(e["bbox"])) for e in o.get("elements", [])],
                )
            )
    if limit and len(items) > limit:  # evenly spaced subset, so a small run still covers every platform and target type
        step = len(items) / limit
        items = [items[int(i * step)] for i in range(limit)]
    return items
