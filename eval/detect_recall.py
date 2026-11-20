"""Detection-only probe: can the icon detector propose a box on the ground-truth target, and how fast?

    python -m eval.detect_recall --data eval\\data\\screenspot --only icon --limit 60 --sizes 640,960 [--draw out_dir]

Per input size: latency p50/p95 (detector only), candidates per image, and recall = share of items where some
candidate has IoU >= 0.5 with the ground-truth box (iou50) or whose center lies inside it (center).
"""
from __future__ import annotations

import argparse
import time
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

from . import data
from .methods import detect
from .metrics import Box, center, percentile, point_in_box


def box_iou(a: Box, b: Box) -> float:
    return float(detect.iou(np.array(a), np.array([b]))[0])


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="eval.detect_recall")
    ap.add_argument("--data", required=True)
    ap.add_argument("--only", default="", help="keep items whose app contains this text (e.g. icon)")
    ap.add_argument("--limit", type=int, default=60)
    ap.add_argument("--sizes", default="640")
    ap.add_argument("--draw", help="write annotated images of the first 4 items to this folder")
    a = ap.parse_args(argv)

    items = [i for i in data.load(a.data) if a.only in i.app]
    step = max(1, len(items) / a.limit)
    items = [items[int(k * step)] for k in range(min(a.limit, len(items)))]
    for size in (int(s) for s in a.sizes.split(",")):
        lat, n_cand, iou_hits, center_hits = [], [], [], []
        detect.detect(Image.new("RGB", (64, 64)), size)  # warm up
        for k, it in enumerate(items):
            img = Image.open(it.image)
            t0 = time.perf_counter()
            cands = detect.detect(img, size)
            lat.append((time.perf_counter() - t0) * 1000)
            n_cand.append(len(cands))
            iou_hits.append(any(box_iou(b, it.bbox) >= 0.5 for b, _ in cands))
            center_hits.append(any(point_in_box(center(b), it.bbox) for b, _ in cands))
            if a.draw and k < 4:
                im = img.convert("RGB")
                d = ImageDraw.Draw(im)
                for b, s in cands[:60]:
                    d.rectangle([b[0] * im.width, b[1] * im.height, b[2] * im.width, b[3] * im.height], outline=(255, 0, 0))
                g = it.bbox
                d.rectangle([g[0] * im.width, g[1] * im.height, g[2] * im.width, g[3] * im.height], outline=(0, 255, 0), width=3)
                Path(a.draw).mkdir(parents=True, exist_ok=True)
                im.save(Path(a.draw) / f"{size}_{k}.png")
        print(f"size {size}: n={len(items)} latency p50 {percentile(lat, 50):.0f} ms p95 {percentile(lat, 95):.0f} ms | "
              f"candidates/img median {percentile(n_cand, 50):.0f} | recall iou50 {np.mean(iou_hits):.0%} center {np.mean(center_hits):.0%}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
