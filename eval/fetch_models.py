"""Put every model weight the grounding stack needs under models/ (gitignored), from a clean clone.

    pip install -r eval/requirements.txt
    python -m eval.fetch_models [--models-dir DIR] [--skip-detector]

- CLIP ViT-B/32 (int8 text + vision, tokenizer): downloaded from Hugging Face (Xenova export, MIT).
- Icon ranker: copied from the tracked assets/icon-ranker/ranker.npz (trained by us, see its README).
- icon_detect_v3 detector (OmniParser v2.0, MIT): exported to ONNX once, in a throwaway CPU-torch virtual environment that is
  deleted afterwards (needs `uv` on PATH and about 1 GB of temporary disk). Pass --skip-detector to leave it out.
Safe to rerun: parts that are already complete are skipped. ml-sidecar\\build.ps1 stages exactly the files listed in REQUIRED.
"""
from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

from .paths import MODELS

REPO = Path(__file__).resolve().parents[1]
RANKER_SRC = REPO / "assets" / "icon-ranker" / "ranker.npz"

# part -> files (relative to the models folder) the runtime reads; build.ps1 stages these and nothing else
REQUIRED: dict[str, list[str]] = {
    "clip": ["clip-vit-b32/tokenizer.json", "clip-vit-b32/onnx/text_model_int8.onnx", "clip-vit-b32/onnx/vision_model_int8.onnx"],
    "ranker": ["icon-ranker/ranker.npz"],
    "detector": ["icon-detect-v3/icon_detect_v3.onnx", "icon-detect-v3/LICENSE"],
}


def missing(models: Path, parts=tuple(REQUIRED)) -> list[str]:
    """Parts with at least one required file absent or empty."""
    return [p for p in parts if any(not (models / f).is_file() or (models / f).stat().st_size == 0 for f in REQUIRED[p])]


def fetch_clip(models: Path) -> None:
    from . import fetch_clip as fc

    fc.DEST = models / "clip-vit-b32"
    fc.fetch()


def copy_ranker(models: Path) -> None:
    if not RANKER_SRC.is_file():
        raise SystemExit(f"{RANKER_SRC} is missing from this checkout")
    dst = models / REQUIRED["ranker"][0]
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(RANKER_SRC, dst)


def export_detector(models: Path) -> None:
    uv = shutil.which("uv")
    if not uv:
        raise SystemExit("`uv` is needed to export the detector (https://docs.astral.sh/uv/). Or run notebooks/export_icon_detect_v3.py yourself "
                         f"with torch installed and --out {models / 'icon-detect-v3'}.")
    venv = models / ".export-venv"
    py = venv / "Scripts" / "python.exe"
    try:
        subprocess.run([uv, "venv", "--python", "3.12", str(venv)], check=True)
        subprocess.run([uv, "pip", "install", "--python", str(py), "torch", "--index-url", "https://download.pytorch.org/whl/cpu"], check=True)
        subprocess.run([uv, "pip", "install", "--python", str(py), "onnx", "onnxruntime", "huggingface_hub", "numpy"], check=True)
        subprocess.run([str(py), str(REPO / "notebooks" / "export_icon_detect_v3.py"), "--out", str(models / "icon-detect-v3")], check=True)
    finally:
        shutil.rmtree(venv, ignore_errors=True)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="eval.fetch_models")
    ap.add_argument("--models-dir", type=Path, default=MODELS)
    ap.add_argument("--skip-detector", action="store_true", help="do not export the detector (slow, needs uv)")
    a = ap.parse_args(argv)
    models = a.models_dir
    models.mkdir(parents=True, exist_ok=True)
    steps = {"clip": fetch_clip, "ranker": copy_ranker, "detector": export_detector}
    todo = [p for p in missing(models) if not (a.skip_detector and p == "detector")]
    for part in todo:
        print(f"[{part}] fetching...", flush=True)
        steps[part](models)
    left = missing(models)
    for part, files in REQUIRED.items():
        for f in files:
            p = models / f
            print(f"{'ok     ' if p.is_file() and p.stat().st_size else 'MISSING'} {f}" + (f"  {p.stat().st_size / 1e6:.1f} MB" if p.is_file() else ""))
    if left:
        print("still missing: " + ", ".join(left), file=sys.stderr)
    return 1 if left and not (set(left) == {"detector"} and a.skip_detector) else 0


if __name__ == "__main__":
    raise SystemExit(main())
