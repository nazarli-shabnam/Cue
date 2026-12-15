"""OmniParser icon_detect_v3 (MIT, YOLOv9-E) ONNX icon/region proposals. No torch at runtime.

Export once with notebooks/export_icon_detect_v3.py -> models/icon-detect-v3/icon_detect_v3.onnx (gitignored).
Contract (model card): letterbox into a square canvas (pad 114), RGB/255, NCHW; raw heads (cls logits, box ltrb in grid
units) for strides 8/16/32; decode = sigmoid(cls), box = (cell center -/+ ltrb) * stride; conf 0.05, NMS IoU 0.45.
Env: CUE_DETECT_SIZE (default 640, multiple of 32), CUE_DETECT_THREADS (default 4), CUE_DETECT_RECT=0 for the model card's square canvas (default: padded to multiples of 32 only, same recall, ~40% faster).
"""
from __future__ import annotations

import os
from pathlib import Path

import numpy as np
from PIL import Image

from ..metrics import Box
from ..paths import MODELS, ModelLoadError

MODEL = MODELS / "icon-detect-v3" / "icon_detect_v3.onnx"
STRIDES = (8, 16, 32)
PAD = 114
CONF = 0.05
IOU = 0.45

_session = None


def letterbox(img: Image.Image, size: int, rect: bool = False) -> tuple[np.ndarray, float]:
    """Image -> (1,3,H,W) float32 in [0,1], pasted top-left on a gray canvas; returns the scale used.
    Square canvas (size x size) as in the model card, or with rect=True only padded to multiples of 32
    (the ONNX export has dynamic H/W), which is about 40% fewer pixels for a 16:9 screen."""
    w, h = img.size
    scale = min(size / w, size / h)
    rw, rh = max(1, round(w * scale)), max(1, round(h * scale))
    resized = img.convert("RGB").resize((rw, rh), Image.BILINEAR)
    cw, ch = (-(-rw // 32) * 32, -(-rh // 32) * 32) if rect else (size, size)
    canvas = Image.new("RGB", (cw, ch), (PAD, PAD, PAD))
    canvas.paste(resized, (0, 0))
    return (np.asarray(canvas, dtype=np.float32) / 255.0).transpose(2, 0, 1)[None], scale


def decode(outputs: list[np.ndarray], conf: float = CONF) -> tuple[np.ndarray, np.ndarray]:
    """Raw heads -> (boxes xyxy in canvas pixels (n,4), scores (n,)), scores above `conf`."""
    boxes, scores = [], []
    for i, stride in enumerate(STRIDES):
        cls = 1.0 / (1.0 + np.exp(-outputs[2 * i][0, 0]))
        left, top, right, bottom = outputs[2 * i + 1][0]
        gh, gw = cls.shape
        cx = np.arange(gw, dtype=np.float32)[None, :] + 0.5
        cy = np.arange(gh, dtype=np.float32)[:, None] + 0.5
        b = np.stack([(cx - left) * stride, (cy - top) * stride, (cx + right) * stride, (cy + bottom) * stride], axis=-1)
        keep = cls > conf
        boxes.append(b[keep])
        scores.append(cls[keep])
    return np.concatenate(boxes).reshape(-1, 4), np.concatenate(scores)


def iou(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """IoU of one box `a` (4,) against many `b` (n,4)."""
    x1, y1 = np.maximum(a[0], b[:, 0]), np.maximum(a[1], b[:, 1])
    x2, y2 = np.minimum(a[2], b[:, 2]), np.minimum(a[3], b[:, 3])
    inter = np.clip(x2 - x1, 0, None) * np.clip(y2 - y1, 0, None)
    area = lambda r: np.clip(r[..., 2] - r[..., 0], 0, None) * np.clip(r[..., 3] - r[..., 1], 0, None)
    return inter / np.maximum(area(a) + area(b) - inter, 1e-9)


def nms(boxes: np.ndarray, scores: np.ndarray, thr: float = IOU) -> list[int]:
    order = list(np.argsort(-scores))
    keep: list[int] = []
    while order:
        i = order.pop(0)
        keep.append(i)
        if order:
            rest = np.array(order)
            order = [j for j, o in zip(order, iou(boxes[i], boxes[rest])) if o <= thr]
    return keep


def _get():
    global _session
    if _session is None:
        import onnxruntime as ort

        if not MODEL.exists():
            raise FileNotFoundError(f"{MODEL} missing: run notebooks/export_icon_detect_v3.py (see README)")
        so = ort.SessionOptions()
        so.log_severity_level = 3
        so.intra_op_num_threads = int(os.environ.get("CUE_DETECT_THREADS", "4"))
        try:
            _session = ort.InferenceSession(str(MODEL), so, providers=["CPUExecutionProvider"])
        except Exception as e:  # onnxruntime raises its own types, not OSError
            raise ModelLoadError(f"the icon detector could not be loaded ({type(e).__name__})") from e
    return _session


def detect(img: Image.Image, size: int | None = None, conf: float = CONF) -> list[tuple[Box, float]]:
    """Candidate regions as (normalized box, score), best first."""
    size = size or int(os.environ.get("CUE_DETECT_SIZE", "640"))
    x, scale = letterbox(img, size, rect=os.environ.get("CUE_DETECT_RECT", "1") == "1")
    outputs = _get().run(None, {"images": x})
    boxes, scores = decode(outputs, conf)
    if not len(scores):
        return []
    w, h = img.size
    px = boxes / scale  # canvas px -> original px
    norm = np.stack([px[:, 0] / w, px[:, 1] / h, px[:, 2] / w, px[:, 3] / h], axis=1).clip(0, 1)
    keep = nms(norm, scores)
    return [(tuple(float(v) for v in norm[i]), float(scores[i])) for i in keep]  # type: ignore[misc]
