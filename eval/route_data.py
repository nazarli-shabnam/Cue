"""Label controls by whether the OCR step can find them by name, to train the glyph route (see eval/methods/hybrid.route).

A control is "findable" when the pipeline's own first step would answer it: the best OCR line for the name scores >= TEXT_MIN
and its centre lies inside the control's box. Windows controls (UI Automation names, fresh app windows from the harvest) get this
exact label. Rico captions describe a widget's function rather than its printed text, so Rico controls get the looser label
"an OCR line sits inside the box" (`has_text`); it is noisier and the trainer weights it lower. Apps shared with the window-crop
benchmark (ranker_data.BENCH_APPS) are never written.

Writes <out>/rows.jsonl (source, group, app, name, label, label_kind). Safe to stop and rerun: finished screens are skipped.
    python -m eval.route_data harvest --src eval/data/harvest --out eval/data/route
    python -m eval.route_data rico --screens 1500 --out eval/data/route
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from .metrics import Box, center, point_in_box
from .methods.uia import score

TEXT_MIN = 0.8  # same default as hybrid's CUE_HYBRID_TEXT_MIN


def findable(name: str, box: Box, lines: list[tuple[str, Box]], text_min: float = TEXT_MIN) -> bool:
    """True when the best-scoring OCR line for `name` (>= text_min) is centred inside `box`."""
    scored = [(score(name, text), b) for text, b in lines]
    scored = [s for s in scored if s[0] >= text_min]
    if not scored:
        return False
    return point_in_box(center(max(scored, key=lambda s: s[0])[1]), box)


def has_text(box: Box, lines: list[tuple[str, Box]]) -> bool:
    """True when any OCR line is centred inside `box` (the looser Rico label)."""
    return any(text.strip() and point_in_box(center(b), box) for text, b in lines)


def _done(rows_path: Path) -> set[str]:
    if not rows_path.exists():
        return set()
    return {json.loads(l)["group"] for l in rows_path.read_text(encoding="utf-8").splitlines() if l.strip()}


def harvest_rows(src: Path, read) -> list[dict]:
    """One row per usable Windows control of the harvest, benchmark apps excluded. `read(image path)` returns OCR lines."""
    from .ranker_data import BENCH_APPS, harvest_pairs

    by_image: dict[str, list] = {}
    for p in harvest_pairs(src):
        if p.app not in BENCH_APPS:
            by_image.setdefault(p.image, []).append(p)
    rows = []
    for image, pairs in by_image.items():
        lines = read(src / image)
        rows += [{"source": "harvest", "group": image, "app": p.app, "name": p.name,
                  "label": findable(p.name, p.box, lines), "label_kind": "findable"} for p in pairs]
    return rows


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="eval.route_data")
    ap.add_argument("source", choices=["harvest", "rico"])
    ap.add_argument("--src", default="eval/data/harvest")
    ap.add_argument("--split", default="train", choices=["train", "val"])
    ap.add_argument("--screens", type=int, default=1500, help="rico: stop after this many screens")
    ap.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    from PIL import Image

    from .methods import ocr

    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    rows_path = out / "rows.jsonl"
    seen = _done(rows_path)
    ocr.read(Image.new("RGB", (64, 64)))  # warm up
    n = 0
    with rows_path.open("a", encoding="utf-8") as f:
        if a.source == "harvest":
            rows = [r for r in harvest_rows(Path(a.src), lambda p: ocr.read(Image.open(p))) if r["group"] not in seen]
            f.write("".join(json.dumps(r) + "\n" for r in rows))
            n = len(rows)
        else:
            from .pack_hardneg import _screens

            for i, (sid, img, controls) in enumerate(_screens(a.split, 10 ** 9)):
                if i >= a.screens:
                    break
                group = f"rico:{a.split}:{sid}"
                if group in seen:
                    continue
                lines = ocr.read(img)
                f.write("".join(json.dumps({"source": "rico", "group": group, "app": "rico", "name": name,
                                            "label": has_text(box, lines), "label_kind": "has_text"}) + "\n"
                                for name, box in controls))
                f.flush()
                n += len(controls)
                if i % 50 == 0:
                    print(f"{i} screens, {n} controls", flush=True)
    rows = [json.loads(l) for l in rows_path.read_text(encoding="utf-8").splitlines() if l.strip()]
    for kind in ("findable", "has_text"):
        k = [r for r in rows if r["label_kind"] == kind]
        if k:
            print(f"{kind}: {len(k)} controls, {sum(r['label'] for r in k) / len(k):.0%} labelled True, {len({r['group'] for r in k})} screens")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
