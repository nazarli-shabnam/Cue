"""Download the INT8 ONNX parts of Florence-2-base (MIT licence) into models/florence-2-base-int8 (gitignored).

    ml-sidecar\\.venv\\Scripts\\python.exe -m eval.fetch_florence
"""
from pathlib import Path

from huggingface_hub import snapshot_download

DEST = Path(__file__).resolve().parent.parent / "models" / "florence-2-base-int8"
PATTERNS = [
    "onnx/vision_encoder_int8.onnx",
    "onnx/embed_tokens_int8.onnx",
    "onnx/encoder_model_int8.onnx",
    "onnx/decoder_model_merged_int8.onnx",
    "*.json",
    "merges.txt",
]

if __name__ == "__main__":
    print(snapshot_download("onnx-community/Florence-2-base", local_dir=DEST, allow_patterns=PATTERNS))
