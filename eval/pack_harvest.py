"""Pack the UIA harvest into 224 px control crops + pairs.jsonl for the Colab ranker notebook.

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.pack_harvest [--data eval\\data\\harvest] [--out eval\\data\\ranker-harvest]

Writes <out>\\crops\\*.png and <out>\\pairs.jsonl (crop, group = source capture, app, name, role) and <out>.zip. Look at the
crops (a contact sheet of random ones is written to <out>\\sheet.png) before uploading: only control crops leave the machine.
"""
from __future__ import annotations

import argparse
import json
import random
import shutil
from pathlib import Path

from PIL import Image, ImageDraw

from . import ranker_data
from .methods.clip import crop_square


def main(argv=None) -> int:
    root = Path(__file__).resolve().parent / "data"
    ap = argparse.ArgumentParser(prog="eval.pack_harvest")
    ap.add_argument("--data", default=str(root / "harvest"))
    ap.add_argument("--out", default=str(root / "ranker-harvest"))
    a = ap.parse_args(argv)
    src, out = Path(a.data), Path(a.out)
    shutil.rmtree(out, ignore_errors=True)
    (out / "crops").mkdir(parents=True)
    rows, opened = [], {}
    for k, p in enumerate(ranker_data.harvest_pairs(src)):
        img = opened.setdefault(p.image, Image.open(src / p.image))
        rel = f"crops/{k:05d}.png"
        crop_square(img, p.box).save(out / rel)
        rows.append({"crop": rel, "group": p.group, "app": p.app, "name": p.name, "role": p.role})
    (out / "pairs.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n", encoding="utf-8")
    sample = random.Random(0).sample(rows, min(48, len(rows)))
    sheet = Image.new("RGB", (8 * 112, 6 * 128), "white")
    d = ImageDraw.Draw(sheet)
    for i, r in enumerate(sample):
        x, y = (i % 8) * 112, (i // 8) * 128
        sheet.paste(Image.open(out / r["crop"]).resize((108, 108)), (x, y))
        d.text((x, y + 110), r["name"][:18], fill="black")
    sheet.save(out / "sheet.png")
    shutil.make_archive(str(out), "zip", out)
    apps: dict[str, int] = {}
    for r in rows:
        apps[r["app"]] = apps.get(r["app"], 0) + 1
    print(f"{len(rows)} crops from {len({r['group'] for r in rows})} captures: {apps}\nzip: {out}.zip")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
