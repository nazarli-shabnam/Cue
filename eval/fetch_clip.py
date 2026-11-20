"""Download CLIP ViT-B/32 ONNX parts (Xenova export, MIT licence) into models/clip-vit-b32 (gitignored).

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.fetch_clip
"""
from pathlib import Path

from huggingface_hub import snapshot_download

DEST = Path(__file__).resolve().parent.parent / "models" / "clip-vit-b32"
PATTERNS = ["onnx/vision_model.onnx", "onnx/vision_model_int8.onnx", "onnx/text_model_int8.onnx", "tokenizer.json",
            "preprocessor_config.json", "config.json"]

if __name__ == "__main__":
    print(snapshot_download("Xenova/clip-vit-base-patch32", local_dir=DEST, allow_patterns=PATTERNS))
