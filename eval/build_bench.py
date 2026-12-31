"""Turn eval/data/wc-bench/raw.jsonl (from collect_bench.ps1) into items.jsonl for eval.run.

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.build_bench [--data eval\\data\\wc-bench]

Each capture is a window crop (what Cue crops for a tutorial target) with its UI Automation elements. An item is one
uniquely named, reasonably sized control, with a tutorial-style instruction built from its role:
  "Click the File menu", "Switch to the Display tab", "Click the Close Tab button", ...
`kind` says whether the control shows its name as text (text) or is an icon you must recognise (icon). Heuristic: menu items,
tabs, links, check boxes and radio buttons are text; otherwise (buttons, list items such as colour swatches) it is text when a
Text element lies inside the control, else icon. `app` = "<exe>-<kind>" so eval.run reports accuracy per app and kind. The UIA element dump is kept per
item for the uia method (a ceiling by construction: ground truth comes from UIA).
"""
from __future__ import annotations

import argparse
import json
import zlib
from collections.abc import Iterator
from pathlib import Path

from PIL import Image

TARGET_ROLES = {"Button", "MenuItem", "TabItem", "Hyperlink", "CheckBox", "RadioButton", "ListItem", "SplitButton"}
TEXT_ROLES = {"MenuItem", "Hyperlink", "TabItem", "CheckBox", "RadioButton"}  # a list item or button needs a visible Text inside
PER_STATE_KIND = 18  # controls kept per (app state, kind), the same ones at every window size: no single app dominates
TEMPLATES = {
    "MenuItem": ["Click the {n} menu", "Open the {n} menu"],
    "TabItem": ["Switch to the {n} tab", "Click the {n} tab"],
    "Button": ["Click the {n} button", "Press {n}"],
    "SplitButton": ["Click the {n} button"],
    "Hyperlink": ["Click the {n} link"],
}
DEFAULT_TEMPLATES = ["Select {n}", "Click {n}"]
MAX_AREA = 0.30  # larger boxes are containers, not controls
MIN_SIDE = 0.008  # normalized; smaller than a few pixels is noise


def instruction(role: str, name: str) -> str:
    options = TEMPLATES.get(role, DEFAULT_TEMPLATES)
    return options[zlib.crc32(name.encode("utf-8")) % len(options)].format(n=name)


def _inside(inner: list[float], outer: list[float]) -> bool:
    cx, cy = (inner[0] + inner[2]) / 2, (inner[1] + inner[3]) / 2
    return outer[0] <= cx <= outer[2] and outer[1] <= cy <= outer[3]


def kind(el: dict, elements: list[dict], size: tuple[int, int] | None = None) -> str:
    if el["role"] in TEXT_ROLES:
        return "text"
    if el["role"] == "ListItem" and size:  # a wide list item is a labelled row (a combo-box value); a square one is a swatch
        w, h = (el["bbox"][2] - el["bbox"][0]) * size[0], (el["bbox"][3] - el["bbox"][1]) * size[1]
        if h > 0 and w / h >= 2:
            return "text"
    has_text = any(o is not el and o["role"] == "Text" and _inside(o["bbox"], el["bbox"]) for o in elements)
    return "text" if has_text else "icon"


def unambiguous_controls(elements: list[dict]) -> Iterator[dict]:
    """A control's own Text caption does not make its name ambiguous."""
    by_name: dict[str, list[dict]] = {}
    for el in elements:
        by_name.setdefault(el["name"], []).append(el)
    for el in elements:
        if el["role"] in TARGET_ROLES and all(
            other is el or (other["role"] == "Text" and _inside(other["bbox"], el["bbox"]))
            for other in by_name[el["name"]]
        ):
            yield el


def items_for(capture: dict, size: tuple[int, int] | None = None) -> list[dict]:
    els = capture["elements"]
    out = []
    for e in unambiguous_controls(els):
        x1, y1, x2, y2 = e["bbox"]
        w, h = x2 - x1, y2 - y1
        if "\n" in e["name"] or w < MIN_SIDE or h < MIN_SIDE or w * h > MAX_AREA:
            continue
        k = kind(e, els, size)
        out.append({
            "image": capture["image"], "instruction": instruction(e["role"], e["name"]), "bbox": e["bbox"],
            "app": f"{capture['exe'].removesuffix('.exe')}-{k}", "state": capture["state"], "size": capture["size"],
            "role": e["role"], "name": e["name"], "elements": els,
        })
    return out


def select(items: list[dict], cap: int = PER_STATE_KIND) -> list[dict]:
    """Keep at most `cap` distinct controls per (state, kind), picked by a stable hash so reruns agree; a kept control
    stays in every capture of that state (default and big window)."""
    names: dict[tuple[str, str], set[str]] = {}
    for i in items:
        names.setdefault((i["state"], i["app"].rsplit("-", 1)[1]), set()).add(i["name"])
    keep = {k: set(sorted(v, key=lambda n: zlib.crc32(f"{k[0]}:{n}".encode("utf-8")))[:cap]) for k, v in names.items()}
    return [i for i in items if i["name"] in keep[(i["state"], i["app"].rsplit("-", 1)[1])]]


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="eval.build_bench")
    ap.add_argument("--data", default=str(Path(__file__).resolve().parent / "data" / "wc-bench"))
    a = ap.parse_args(argv)
    root = Path(a.data)
    rows = []
    for line in (root / "raw.jsonl").read_text(encoding="utf-8").splitlines():
        if line.strip():
            cap = json.loads(line)
            with Image.open(root / cap["image"]) as im:
                rows += items_for(cap, im.size)
    rows = select(rows)
    (root / "items.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n", encoding="utf-8")
    by: dict[str, int] = {}
    for r in rows:
        by[r["app"]] = by.get(r["app"], 0) + 1
    print(f"{len(rows)} items: {by}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
