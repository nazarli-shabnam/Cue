"""CLIP ViT-B/32 (ONNX, MIT) text-vs-crop similarity for ranking icon candidates. CPU, no torch.

Fetch weights: python -m eval.fetch_clip (-> models/clip-vit-b32, gitignored).
Env: CUE_CLIP_VISION=int8|fp32 (default int8), CUE_CLIP_THREADS (default 4).
"""
from __future__ import annotations

import os
import re
from pathlib import Path

import numpy as np
from PIL import Image
from tokenizers import Tokenizer
from ..paths import MODELS, ModelLoadError

DIR = MODELS / "clip-vit-b32"
MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32)
STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32)
TEMPLATES = ("an icon of {}", "a {} button icon")
_FILLER = re.compile(r"\b(click|press|tap|open|select|the|a|an|on|this|that|button|icon|to)\b", re.I)

_vision = _text = _tok = None


MAX_TOKENS = 77  # CLIP's text context: longer input fails inside ONNX Runtime


def _load():
    global _vision, _text, _tok
    if _vision is None:
        import onnxruntime as ort

        so = ort.SessionOptions()
        so.log_severity_level = 3
        so.intra_op_num_threads = int(os.environ.get("CUE_CLIP_THREADS", "4"))
        v = "vision_model.onnx" if os.environ.get("CUE_CLIP_VISION") == "fp32" else "vision_model_int8.onnx"
        try:
            vision = ort.InferenceSession(str(DIR / "onnx" / v), so, providers=["CPUExecutionProvider"])
            text = ort.InferenceSession(str(DIR / "onnx" / "text_model_int8.onnx"), so, providers=["CPUExecutionProvider"])
            tok = Tokenizer.from_file(str(DIR / "tokenizer.json"))
        except Exception as e:  # onnxruntime and tokenizers raise their own types, not OSError
            raise ModelLoadError(f"the CLIP model could not be loaded ({type(e).__name__})") from e
        tok.enable_truncation(max_length=MAX_TOKENS)  # keeps the end-of-text token last, where the text model pools
        _vision, _text, _tok = vision, text, tok  # all three or none: a failed load must not leave a half-loaded model
    return _vision, _text, _tok


def phrase(instruction: str) -> str:
    return re.sub(r"\s+", " ", _FILLER.sub(" ", instruction)).strip() or instruction.strip()


def crop_square(img: Image.Image, box: tuple[float, float, float, float], margin: float = 0.1) -> Image.Image:
    """Normalized box -> 224x224 RGB: the box plus a little context, squared up (out-of-image area is black)."""
    w, h = img.size
    x1, y1, x2, y2 = box[0] * w, box[1] * h, box[2] * w, box[3] * h
    side = max(x2 - x1, y2 - y1) * (1 + 2 * margin)
    side = max(side, 8.0)
    cx, cy = (x1 + x2) / 2, (y1 + y2) / 2
    crop = img.convert("RGB").crop((round(cx - side / 2), round(cy - side / 2), round(cx + side / 2), round(cy + side / 2)))
    return crop.resize((224, 224), Image.BICUBIC)


def normalize_crop(crop: Image.Image) -> np.ndarray:
    return ((np.asarray(crop, dtype=np.float32) / 255.0 - MEAN) / STD).transpose(2, 0, 1)


def prep_crop(img: Image.Image, box: tuple[float, float, float, float], margin: float = 0.1) -> np.ndarray:
    """Normalized box -> (3,224,224) CLIP input."""
    return normalize_crop(crop_square(img, box, margin))


def embed_text(instruction: str) -> np.ndarray:
    _, text, tok = _load()
    p = phrase(instruction)
    ids = [tok.encode(t.format(p)).ids for t in TEMPLATES]
    n = max(map(len, ids))
    arr = np.array([i + [0] * (n - len(i)) for i in ids], dtype=np.int64)  # pooling takes the EOS (largest id) position
    e = text.run(None, {"input_ids": arr})[0]
    e = e / np.linalg.norm(e, axis=1, keepdims=True)
    m = e.mean(axis=0)
    return m / np.linalg.norm(m)


def embed_crops(img: Image.Image, boxes: list) -> np.ndarray:
    vision, _, _ = _load()
    x = np.stack([prep_crop(img, b) for b in boxes])
    e = vision.run(None, {"pixel_values": x})[0]
    return e / np.linalg.norm(e, axis=1, keepdims=True)


def rank(img: Image.Image, boxes: list, instruction: str) -> list[float]:
    """Cosine similarity of the instruction with each candidate crop."""
    if not boxes:
        return []
    return (embed_crops(img, boxes) @ embed_text(instruction)).tolist()
