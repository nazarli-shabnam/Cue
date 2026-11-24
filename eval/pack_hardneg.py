"""Pack Rico screens with the detector's own boxes, for training the icon ranker against realistic distractors.

    <py with datasets+onnxruntime> -m eval.pack_hardneg --split train --widgets 8000 --out eval\\data\\hardneg-train
    <py with datasets+onnxruntime> -m eval.pack_hardneg --split val --widgets 2000 --out eval\\data\\hardneg-val

At run time the ranker scores boxes from the icon detector. A control row is the crop of the named control (the detector box that
matches it when there is one, else the labelled box); a `neg` row is a detector box that overlaps no named control: the
unlabelled decoration and duplicates the ranker must not pick. Writes <out>\\crops\\*.png and <out>\\pairs.jsonl
(crop, group = screen, kind = "ctl" | "neg", name, matched) and <out>.zip; Widget Captioning is public (CC BY 4.0, see NOTICE).
Safe to stop and rerun: finished screens are skipped.
"""
from __future__ import annotations

import argparse
import io
import json
import random
import shutil
from pathlib import Path

from . import ranker_data
from .metrics import Box, center, point_in_box

MATCH_IOU = 0.5  # a detector box this close to a control stands in for it
OVERLAP_IOU = 0.3  # overlapping a named control at all: not a negative
MAX_SIDE = 0.25  # the run-time candidate filter (hybrid._clip_pick)


def iou(a: Box, b: Box) -> float:
    w, h = min(a[2], b[2]) - max(a[0], b[0]), min(a[3], b[3]) - max(a[1], b[1])
    inter = max(w, 0.0) * max(h, 0.0)
    union = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / union if union > 0 else 0.0


def overlaps(a: Box, b: Box) -> bool:
    return iou(a, b) >= OVERLAP_IOU or point_in_box(center(a), b) or point_in_box(center(b), a)


def label_screen(controls: list[tuple[str, Box]], cands: list[tuple[Box, float]], max_neg: int, rng: random.Random):
    """controls: (name, box) of one screen; cands: detector (box, score), best first.

    Returns (rows, negs): rows[i] = (name, box used for the crop, matched by a detector box); negs = boxes of unlabelled
    detector candidates: the best scoring ones (two thirds) plus random ones, at most `max_neg`.
    """
    small = [(b, s) for b, s in cands if (b[2] - b[0]) <= MAX_SIDE and (b[3] - b[1]) <= MAX_SIDE]
    rows = []
    for name, box in controls:
        best = max(small, key=lambda c: iou(c[0], box), default=None)
        hit = best is not None and iou(best[0], box) >= MATCH_IOU
        rows.append((name, best[0] if hit else box, hit))
    free = [b for b, _ in small if not any(overlaps(b, box) for _, box in controls)]
    top = free[: max_neg * 2 // 3]
    rest = free[len(top):]
    rng.shuffle(rest)
    return rows, top + rest[: max_neg - len(top)]


def _screens(split: str, widgets: int):
    """(screen id, image, [(name, box)]) from the Widget Captioning stream, filtered like the trainer's loader."""
    from datasets import Image as HFImage
    from datasets import load_dataset
    from PIL import Image

    ds = load_dataset("rootsautomation/RICO-WidgetCaptioning", split=split, streaming=True).cast_column("image", HFImage(decode=False))
    sid, data, ctl, n = None, None, [], 0

    def done():
        return (sid, Image.open(io.BytesIO(data)).convert("RGB"), ctl) if ctl else None

    for row in ds:
        if row["screenId"] != sid:
            out = done()
            if out:
                yield out
            if n >= widgets:
                return
            sid, data, ctl = row["screenId"], row["image"]["bytes"], []
        name = ranker_data.name_for(row["captions"])
        x1, y1, x2, y2 = row["bbox"]
        if not name or x2 <= x1 or y2 <= y1 or (x2 - x1) * (y2 - y1) > ranker_data.MAX_AREA or min(x2 - x1, y2 - y1) < ranker_data.MIN_SIDE:
            continue
        ctl.append((name, (x1, y1, x2, y2)))
        n += 1
    out = done()
    if out:
        yield out


def main(argv=None) -> int:
    from PIL import Image

    from .methods import detect
    from .methods.clip import crop_square

    ap = argparse.ArgumentParser(prog="eval.pack_hardneg")
    ap.add_argument("--split", default="train", choices=["train", "val"])
    ap.add_argument("--widgets", type=int, default=8000, help="stop after the screen that reaches this many kept widgets")
    ap.add_argument("--max-neg", type=int, default=12)
    ap.add_argument("--out", required=True)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    out = Path(a.out)
    (out / "crops").mkdir(parents=True, exist_ok=True)
    pairs = out / "pairs.jsonl"
    seen = {json.loads(l)["group"] for l in pairs.read_text(encoding="utf-8").splitlines() if l.strip()} if pairs.exists() else set()
    k = len(list((out / "crops").glob("*.png")))
    rng = random.Random(a.seed)
    detect.detect(Image.new("RGB", (64, 64)))  # warm up
    with pairs.open("a", encoding="utf-8") as f:
        for i, (sid, img, controls) in enumerate(_screens(a.split, a.widgets)):
            group = f"rico:{a.split}:{sid}"
            if group in seen:
                continue
            rows, negs = label_screen(controls, detect.detect(img), a.max_neg, rng)
            lines = []
            for kind, name, box, matched in [("ctl", n, b, m) for n, b, m in rows] + [("neg", "", b, False) for b in negs]:
                rel = f"crops/{k:06d}.png"
                crop_square(img, box).save(out / rel)
                lines.append(json.dumps({"crop": rel, "group": group, "kind": kind, "name": name, "matched": matched}))
                k += 1
            f.write("\n".join(lines) + "\n")
            f.flush()
            if i % 50 == 0:
                print(f"{i} screens, {k} crops", flush=True)
    rows = [json.loads(l) for l in pairs.read_text(encoding="utf-8").splitlines() if l.strip()]
    ctl = [r for r in rows if r["kind"] == "ctl"]
    print(f"{len(ctl)} controls ({sum(r['matched'] for r in ctl) / max(len(ctl), 1):.0%} matched by a detector box), "
          f"{len(rows) - len(ctl)} negatives, {len({r['group'] for r in rows})} screens")
    shutil.make_archive(str(out), "zip", out)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
