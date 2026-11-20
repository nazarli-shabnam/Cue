"""python -m eval.run --method uia|florence --data <dir> [--limit N] [--out <results.md>]

A method module exposes predict(item) -> (box | None, latency_ms). A miss (None) counts as wrong.
The predicted point is the center of the returned box.
"""
from __future__ import annotations

import argparse
import importlib
import json
import time
from pathlib import Path

from . import data
from .metrics import center, percentile, point_in_box, summarize


def evaluate(method, items) -> dict:
    hits: list[bool] = []
    lat: list[float] = []
    cpu: list[float] = []  # process CPU time per item: still meaningful when other apps slow the wall clock
    per_app: dict[str, list[bool]] = {}
    for it in items:
        c0 = time.process_time()
        box, ms = method.predict(it)
        cpu.append((time.process_time() - c0) * 1000)
        ok = box is not None and point_in_box(center(box), it.bbox)
        hits.append(ok)
        lat.append(ms)
        per_app.setdefault(it.app or "?", []).append(ok)
    out = summarize(hits, lat)
    out["cpu_p50_ms"] = percentile(cpu, 50)
    out["per_app"] = {k: sum(v) / len(v) for k, v in per_app.items()}
    return out


def render(name: str, r: dict) -> str:
    rows = "\n".join(f"| {k} | {v:.0%} |" for k, v in sorted(r["per_app"].items()))
    return (
        f"## {name}\n\n| n | accuracy | p50 ms | p95 ms | cpu p50 ms |\n|---|---|---|---|---|\n"
        f"| {r['n']} | {r['accuracy']:.1%} | {r['p50_ms']:.0f} | {r['p95_ms']:.0f} | {r['cpu_p50_ms']:.0f} |\n\n"
        f"| app | accuracy |\n|---|---|\n{rows}\n"
    )


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="eval.run")
    ap.add_argument("--method", required=True, choices=["uia", "florence", "ocr", "icons", "hybrid"])
    ap.add_argument("--data", required=True)
    ap.add_argument("--limit", type=int)
    ap.add_argument("--only", default="", help="keep items whose app contains this text (e.g. icon)")
    ap.add_argument("--out")
    ap.add_argument("--exclude", help="JSON list of [image, instruction] pairs to leave out (items already looked at while tuning)")
    a = ap.parse_args(argv)
    method = importlib.import_module(f"eval.methods.{a.method}")
    items = [i for i in data.load(a.data) if a.only in i.app]
    if a.exclude:
        skip = {tuple(x) for x in json.loads(Path(a.exclude).read_text(encoding="utf-8"))}
        items = [i for i in items if (i.image.name, i.instruction) not in skip]
    if a.limit and len(items) > a.limit:  # evenly spaced subset
        items = [items[int(k * len(items) / a.limit)] for k in range(a.limit)]
    if not items:
        print("no items")
        return 1
    r = evaluate(method, items)
    text = render(a.method, r)
    if hasattr(method, "extra"):
        text += "\n" + "\n".join(f"{k}: {v:.1%}" if isinstance(v, float) else f"{k}: {v}" for k, v in method.extra().items()) + "\n"
    print(text)
    if a.out:
        p = Path(a.out)
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
