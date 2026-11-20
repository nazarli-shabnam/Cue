"""Export Microsoft OmniParser `icon_detect_v3` (MIT, TorchScript YOLOv9-E) to ONNX for CPU inference.

Single source for notebooks/export_icon_detect_v3.ipynb (Colab) and for running locally:
    pip install torch onnx onnxruntime huggingface_hub numpy pillow
    python notebooks/export_icon_detect_v3.py --out models/icon-detect-v3

Writes <out>/icon_detect_v3.onnx (dynamic H/W, multiples of 32) and prints a parity check against the TorchScript
module and ONNX Runtime CPU timings. torch is needed only for this export; the app/eval runtime uses ONNX Runtime.
Model contract (from the model card): RGB /255, NCHW, letterboxed into a square canvas (pad value 114/255); raw outputs
are (cls_logits, box_ltrb) for strides 8, 16, 32 in that order (decoded and NMS'd in eval/methods/detect.py).
"""
from __future__ import annotations

import argparse
import time
from pathlib import Path

import numpy as np

REPO = "microsoft/OmniParser-v2.0"
OUTPUT_NAMES = ["cls8", "ltrb8", "cls16", "ltrb16", "cls32", "ltrb32"]


def sample(size: int) -> np.ndarray:
    rng = np.random.default_rng(0)
    return rng.random((1, 3, size, size), dtype=np.float32)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="models/icon-detect-v3")
    ap.add_argument("--sizes", default="640,960,1280", help="input sizes to time (parity is checked at the first)")
    a = ap.parse_args()

    import onnxruntime as ort
    import torch
    from huggingface_hub import hf_hub_download

    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    weights = hf_hub_download(REPO, "icon_detect_v3/model.pt")
    lic = hf_hub_download(REPO, "icon_detect_v3/LICENSE")
    print("licence:", Path(lic).read_text(encoding="utf-8").splitlines()[0])
    (out / "LICENSE").write_text(Path(lic).read_text(encoding="utf-8"), encoding="utf-8")

    model = torch.jit.load(weights, map_location="cpu").eval()
    sizes = [int(s) for s in a.sizes.split(",")]
    x0 = torch.from_numpy(sample(sizes[0]))
    with torch.no_grad():
        ref = model(x0)
    print("torchscript outputs:", [tuple(t.shape) for t in ref])

    path = out / "icon_detect_v3.onnx"
    dyn = {"images": {2: "h", 3: "w"}}
    for n in OUTPUT_NAMES:
        dyn[n] = {2: f"{n}_h", 3: f"{n}_w"}
    with torch.no_grad():
        torch.onnx.export(model, x0, str(path), input_names=["images"], output_names=OUTPUT_NAMES,
                          dynamic_axes=dyn, opset_version=17, dynamo=False)
    print("wrote", path, round(path.stat().st_size / 1e6, 1), "MB")

    so = ort.SessionOptions()
    so.intra_op_num_threads = 4
    sess = ort.InferenceSession(str(path), so, providers=["CPUExecutionProvider"])
    got = sess.run(None, {"images": x0.numpy()})
    for n, r, g in zip(OUTPUT_NAMES, ref, got):
        print(f"parity {n}: max abs diff {float(np.abs(r.numpy() - g).max()):.2e}")
    for size in sizes:
        x = sample(size)
        sess.run(None, {"images": x})
        ts = []
        for _ in range(3):
            t = time.perf_counter()
            sess.run(None, {"images": x})
            ts.append(round((time.perf_counter() - t) * 1000))
        print(f"onnxruntime cpu 4 threads, {size}x{size}: {ts} ms")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
