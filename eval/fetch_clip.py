"""Download CLIP ViT-B/32 ONNX parts (Xenova export, MIT licence) into models/clip-vit-b32 (gitignored).

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.fetch_clip [--full]

By default only what the runtime reads (the int8 text and vision models and the tokenizer). `--full` also fetches the 336 MB fp32
vision model, used when CUE_CLIP_VISION=fp32.
"""
import argparse

from .paths import MODELS

REPO = "Xenova/clip-vit-base-patch32"
DEST = MODELS / "clip-vit-b32"
RUNTIME = ["onnx/vision_model_int8.onnx", "onnx/text_model_int8.onnx", "tokenizer.json", "preprocessor_config.json", "config.json"]
FULL = ["onnx/vision_model.onnx"]


def patterns(full: bool = False) -> list[str]:
    return RUNTIME + (FULL if full else [])


def fetch(full: bool = False):
    from huggingface_hub import snapshot_download

    return snapshot_download(REPO, local_dir=DEST, allow_patterns=patterns(full))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--full", action="store_true", help="also fetch the fp32 vision model (336 MB)")
    print(fetch(ap.parse_args().full))
