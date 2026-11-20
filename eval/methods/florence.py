"""Florence-2-base ONNX INT8 grounding baseline (CPU, no PyTorch).

Fetch the weights once:  python -m eval.fetch_florence   (to models/florence-2-base-int8, gitignored)
Pipeline: image -> vision_encoder -> [image feats ; embedded prompt] -> encoder -> greedy decoder with KV cache.
Task: phrase grounding ("Locate the phrases in the caption: <instruction>"); the first <loc_*> group is the box.
"""
from __future__ import annotations

import os
import re
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from PIL import Image
from tokenizers import Tokenizer

from ..metrics import Box

MODEL_DIR = Path(__file__).resolve().parents[2] / "models" / "florence-2-base-int8"
SIZE = int(os.environ.get("CUE_FLORENCE_SIZE", "768"))  # the vision encoder accepts other sizes (multiples of 32)
MEAN = np.array([0.485, 0.456, 0.406], dtype=np.float32)
STD = np.array([0.229, 0.224, 0.225], dtype=np.float32)
LAYERS, HEADS, HEAD_DIM = 6, 12, 64
EOS, BOS, DECODER_START = 2, 0, 2
MAX_NEW_TOKENS = 40
_LOC = re.compile(r"<loc_(\d+)>")
_FILLER = re.compile(r"^(click|press|open|select)( on)?( the)?\s+", re.I)


class Florence:
    def __init__(self, model_dir: Path = MODEL_DIR):
        so = ort.SessionOptions()
        so.log_severity_level = 3
        so.intra_op_num_threads = int(os.environ.get("CUE_FLORENCE_THREADS", "4"))  # default (all cores) was slower on the dev laptop
        mk = lambda n: ort.InferenceSession(str(model_dir / "onnx" / f"{n}_int8.onnx"), so, providers=["CPUExecutionProvider"])
        self.vision, self.embed, self.encoder = mk("vision_encoder"), mk("embed_tokens"), mk("encoder_model")
        if os.environ.get("CUE_FLORENCE_VISION") == "fp32":  # fp32 vision encoder was faster than INT8 on the dev laptop
            self.vision = ort.InferenceSession(str(model_dir / "onnx" / "vision_encoder.onnx"), so, providers=["CPUExecutionProvider"])
        self.decoder = ort.InferenceSession(str(model_dir / "onnx" / "decoder_model_merged_int8.onnx"), so, providers=["CPUExecutionProvider"])
        self.tok = Tokenizer.from_file(str(model_dir / "tokenizer.json"))
        self.past_names = [f"past_key_values.{i}.{a}.{b}" for i in range(LAYERS) for a in ("decoder", "encoder") for b in ("key", "value")]

    @staticmethod
    def preprocess(img: Image.Image) -> np.ndarray:
        a = np.asarray(img.convert("RGB").resize((SIZE, SIZE), Image.BICUBIC), dtype=np.float32) / 255.0
        return ((a - MEAN) / STD).transpose(2, 0, 1)[None]

    def _embed(self, ids: list[int]) -> np.ndarray:
        return self.embed.run(None, {"input_ids": np.array([ids], dtype=np.int64)})[0]

    def generate(self, img: Image.Image, instruction: str) -> list[int]:
        feats = self.vision.run(None, {"pixel_values": self.preprocess(img)})[0]
        prompt = "Locate the phrases in the caption: " + _FILLER.sub("", instruction.strip())
        ids = self.tok.encode(prompt).ids  # tokenizer adds <s> ... </s>
        emb = np.concatenate([feats, self._embed(ids)], axis=1)
        mask = np.ones(emb.shape[:2], dtype=np.int64)
        enc = self.encoder.run(None, {"inputs_embeds": emb, "attention_mask": mask})[0]

        empty = np.zeros((1, HEADS, 0, HEAD_DIM), dtype=np.float32)
        past = {n: empty for n in self.past_names}
        enc_kv: dict[str, np.ndarray] = {}
        out_ids = [DECODER_START]
        token = DECODER_START
        for step in range(MAX_NEW_TOKENS):
            feed = {"encoder_attention_mask": mask, "encoder_hidden_states": enc, "inputs_embeds": self._embed([token]),
                    "use_cache_branch": np.array([step > 0]), **past}
            res = self.decoder.run(None, feed)
            logits, present = res[0], dict(zip([o.name for o in self.decoder.get_outputs()][1:], res[1:]))
            for n in self.past_names:
                p = present[n.replace("past_key_values", "present")]
                if ".encoder." in n:
                    if step == 0:
                        enc_kv[n] = p  # cross-attention keys never change; later steps return empty tensors
                    past[n] = enc_kv[n]
                else:
                    past[n] = p
            token = BOS if step == 0 else int(np.argmax(logits[0, -1]))  # forced <s> after the start token
            out_ids.append(token)
            if token == EOS:
                break
        return out_ids

    def box(self, img: Image.Image, instruction: str) -> Box | None:
        toks = [self.tok.id_to_token(i) or "" for i in self.generate(img, instruction)]
        locs = [int(m.group(1)) for t in toks for m in [_LOC.fullmatch(t)] if m]
        if len(locs) < 4:
            return None
        x1, y1, x2, y2 = (min(v, 999) / 1000 for v in locs[:4])
        return (x1, y1, x2, y2) if x2 > x1 and y2 > y1 else None


_model: Florence | None = None


def predict(item) -> tuple[Box | None, float]:
    global _model
    if _model is None:
        _model = Florence()  # load time is not counted in latency
        _model.box(Image.new("RGB", (64, 64)), "warm up")
    img = Image.open(item.image)
    t0 = time.perf_counter()
    box = _model.box(img, item.instruction)
    return box, (time.perf_counter() - t0) * 1000
