"""Turn the Voxel51/ScreenSpot copy (Apache-2.0, evaluation only, never trained on) into eval/data/screenspot/items.jsonl.

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.import_screenspot

Download first (desktop + web parts only, about 360 MB, git-ignored):
    snapshot_download("Voxel51/ScreenSpot", repo_type="dataset", local_dir="eval/data/screenspot",
                      allow_patterns=["data/pc_*", "data/web_*", "samples.json"])
`app` becomes "<platform>-<text|icon>" so eval.run reports accuracy split by target type.
"""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent / "data" / "screenspot"


def main() -> int:
    samples = json.loads((ROOT / "samples.json").read_text(encoding="utf-8"))["samples"]
    rows = []
    for s in samples:
        path = s["filepath"]
        if not (ROOT / path).exists():  # only the parts that were downloaded
            continue
        x, y, w, h = s["detection"]["bounding_box"]  # normalized [x, y, w, h]
        kind = "icon" if s["detection"]["label"] == "icon" else "text"
        rows.append({"image": path, "instruction": s["instruction"], "bbox": [x, y, x + w, y + h],
                     "app": f"{s['data_source']['label']}-{kind}"})
    (ROOT / "items.jsonl").write_text("\n".join(json.dumps(r) for r in rows) + "\n", encoding="utf-8")
    print(f"{len(rows)} items")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
