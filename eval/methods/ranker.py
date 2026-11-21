"""Trained icon ranker: the int8 ONNX CLIP of `clip.py` plus two small trained residual adapters (numpy).

Train with notebooks/train_icon_ranker.ipynb (or .py); put its output in models/icon-ranker/ranker.npz (gitignored).
Same interface as `clip.rank`: cosine similarity of the instruction with each candidate crop, after the adapters.
"""
from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image

from . import clip

PATH = Path(__file__).resolve().parents[2] / "models" / "icon-ranker" / "ranker.npz"
_w: tuple[np.ndarray, np.ndarray] | None = None


def available() -> bool:
    return PATH.exists()


def _load() -> tuple[np.ndarray, np.ndarray]:
    global _w
    if _w is None:
        z = np.load(PATH)
        _w = (z["w_img"], z["w_txt"])
    clip._load()
    return _w


def _adapt(x: np.ndarray, w: np.ndarray) -> np.ndarray:
    y = x + x @ w
    return y / np.linalg.norm(y, axis=-1, keepdims=True)


def rank(img: Image.Image, boxes: list, instruction: str) -> list[float]:
    if not boxes:
        return []
    w_img, w_txt = _load()
    return (_adapt(clip.embed_crops(img, boxes), w_img) @ _adapt(clip.embed_text(instruction), w_txt)).tolist()
