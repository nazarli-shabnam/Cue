"""Train the icon ranker: small residual adapters on frozen CLIP ViT-B/32 embeddings (Colab T4, or CPU for a smoke test).

Single source for notebooks/train_icon_ranker.ipynb (Colab) and for running locally:
    pip install torch transformers datasets pillow numpy
    python notebooks/train_icon_ranker.py --out icon-ranker   # Rico only; add --harvest ranker-harvest.zip to mix in the UIA harvest

Data (see NOTICE for licences): the UIA harvest packed by `python -m eval.pack_harvest` (224 px control crops + pairs.jsonl) and
Widget Captioning streamed from Hugging Face (CC BY 4.0, Android). ScreenSpot and the window-crop benchmark are never used.
Model: CLIP image/text embeddings stay frozen; each side gets x -> normalize(x + x @ W) with W zero-initialised, so training
starts from zero-shot CLIP. Loss: contrastive over batches made of whole screens, so the other controls of the same screen are
the negatives (controls with the same name count as positives). Evaluation: for each validation control, rank the crops of its
screen against its name (top-1), zero-shot vs trained, per source and app. Output: ranker.npz (w_img, w_txt) that
eval/methods/ranker.py applies in numpy on top of the existing int8 ONNX CLIP, plus report.json.
The crop/name helpers below are copies of eval/methods/clip.py and eval/ranker_data.py (a test keeps them identical).
"""
from __future__ import annotations

import argparse
import json
import random
import re
import sys
import zipfile
import zlib
from collections import defaultdict
from pathlib import Path

import numpy as np
from PIL import Image

MEAN = np.array([0.48145466, 0.4578275, 0.40821073], dtype=np.float32)
STD = np.array([0.26862954, 0.26130258, 0.27577711], dtype=np.float32)
TEMPLATES = ("an icon of {}", "a {} button icon")
_FILLER = re.compile(r"\b(click|press|tap|open|select|the|a|an|on|this|that|button|icon|to)\b", re.I)
MAX_WORDS, MAX_AREA, MIN_SIDE = 6, 0.30, 0.008


def crop_square(img, box, margin=0.1):
    w, h = img.size
    x1, y1, x2, y2 = box[0] * w, box[1] * h, box[2] * w, box[3] * h
    side = max(max(x2 - x1, y2 - y1) * (1 + 2 * margin), 8.0)
    cx, cy = (x1 + x2) / 2, (y1 + y2) / 2
    crop = img.convert("RGB").crop((round(cx - side / 2), round(cy - side / 2), round(cx + side / 2), round(cy + side / 2)))
    return crop.resize((224, 224), Image.BICUBIC)


def normalize_crop(crop):
    return ((np.asarray(crop, dtype=np.float32) / 255.0 - MEAN) / STD).transpose(2, 0, 1)


def phrase(text):
    return re.sub(r"\s+", " ", _FILLER.sub(" ", text)).strip() or text.strip()


def clean_name(text):
    if "\n" in text:
        return ""
    t = re.sub(r"\s+", " ", text.replace("​", "")).strip()
    return t if t and len(t.split()) <= MAX_WORDS else ""


def name_for(captions):
    usable = [c for c in (clean_name(c) for c in captions) if c]
    return min(usable, key=lambda c: (len(c), c)).lower() if usable else ""


def is_val(group, percent=15):
    return zlib.crc32(group.encode("utf-8")) % 100 < percent


# ---------------------------------------------------------------- features (torch, frozen CLIP)

def load_clip(device):
    import torch
    from transformers import CLIPModel, CLIPTokenizer

    model = CLIPModel.from_pretrained("openai/clip-vit-base-patch32").to(device).eval()
    return model, CLIPTokenizer.from_pretrained("openai/clip-vit-base-patch32"), torch


def embed_crops(clip, crops, device, bs=128):
    model, _, torch = clip
    out = []
    with torch.no_grad():
        for i in range(0, len(crops), bs):
            x = torch.from_numpy(np.stack([normalize_crop(c) for c in crops[i:i + bs]])).to(device)
            e = model.get_image_features(pixel_values=x)
            e = e.pooler_output if hasattr(e, "pooler_output") else e
            out.append(torch.nn.functional.normalize(e, dim=-1).cpu().numpy())
    return np.concatenate(out) if out else np.zeros((0, 512), np.float32)


def embed_names(clip, names, device, bs=256):
    """Same as runtime: mean of the two prompt templates' normalized text embeddings."""
    model, tok, torch = clip
    out = []
    with torch.no_grad():
        for i in range(0, len(names), bs):
            chunk = [phrase(n) for n in names[i:i + bs]]
            per = []
            for t in TEMPLATES:
                enc = tok([t.format(c) for c in chunk], padding=True, truncation=True, max_length=77, return_tensors="pt").to(device)
                e = model.get_text_features(**enc)
                e = e.pooler_output if hasattr(e, "pooler_output") else e
                per.append(torch.nn.functional.normalize(e, dim=-1))
            m = torch.nn.functional.normalize(torch.stack(per).mean(0), dim=-1)
            out.append(m.cpu().numpy())
    return np.concatenate(out)


class Table:
    """Pairs with cached image embeddings: one row per control."""

    def __init__(self):
        self.img, self.name, self.group, self.app, self.source = [], [], [], [], []

    def add(self, emb, names, groups, apps, source):
        self.img.append(emb)
        self.name += names
        self.group += groups
        self.app += apps
        self.source += [source] * len(names)


def load_harvest(path, clip, device, table, drop_apps):
    root = Path(path)
    if root.suffix == ".zip":
        root = Path("harvest-unzipped")
        zipfile.ZipFile(path).extractall(root)
    rows = [json.loads(l) for l in (root / "pairs.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    rows = [r for r in rows if r["app"] not in drop_apps]
    crops = [Image.open(root / r["crop"]).convert("RGB") for r in rows]
    table.add(embed_crops(clip, crops, device), [r["name"] for r in rows], [r["group"] for r in rows], [r["app"] for r in rows], "harvest")


def load_rico(split, limit, clip, device, table):
    import io

    from datasets import Image as HFImage, load_dataset

    ds = load_dataset("rootsautomation/RICO-WidgetCaptioning", split=split, streaming=True)
    ds = ds.cast_column("image", HFImage(decode=False))  # decode a screenshot once per screen, not once per widget
    crops, names, groups = [], [], []
    last_id, last_img = None, None

    def flush():
        if crops:
            table.add(embed_crops(clip, crops, device), list(names), list(groups), ["rico"] * len(crops), "rico")
            crops.clear(), names.clear(), groups.clear()

    n = seen = 0
    for row in ds:
        seen += 1
        if seen % 5000 == 0:
            print(f"  {split}: {seen} rows read, {n} widgets kept", flush=True)
        name = name_for(row["captions"])
        x1, y1, x2, y2 = row["bbox"]
        if not name or x2 <= x1 or y2 <= y1 or (x2 - x1) * (y2 - y1) > MAX_AREA or min(x2 - x1, y2 - y1) < MIN_SIDE:
            continue
        if row["screenId"] != last_id:
            last_id, last_img = row["screenId"], Image.open(io.BytesIO(row["image"]["bytes"])).convert("RGB")
        crops.append(crop_square(last_img, (x1, y1, x2, y2)))
        names.append(name)
        groups.append(f"rico:{split}:{row['screenId']}")
        n += 1
        if len(crops) >= 512:
            flush()
        if limit and n >= limit:
            break
    flush()


# ---------------------------------------------------------------- training

def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="train_icon_ranker")
    ap.add_argument("--harvest", default="", help="packed UIA harvest zip; omit for a Rico-only model (the reported baseline)")
    ap.add_argument("--out", default="icon-ranker")
    ap.add_argument("--rico-train", type=int, default=0, help="Widget Captioning train widgets; 0 = all")
    ap.add_argument("--rico-val", type=int, default=2000)
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--drop-apps", default="", help="comma list of harvest apps left out of training and validation")
    ap.add_argument("--holdout-apps", default="", help="comma list of harvest apps used only for validation")
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args(argv)
    random.seed(a.seed), np.random.seed(a.seed)
    drop = {x for x in a.drop_apps.split(",") if x}
    hold = {x for x in a.holdout_apps.split(",") if x}

    import torch

    device = "cuda" if torch.cuda.is_available() else "cpu"
    torch.manual_seed(a.seed)
    clip = load_clip(device)
    t = Table()
    if a.harvest:
        load_harvest(a.harvest, clip, device, t, drop)
    load_rico("train", a.rico_train or None, clip, device, t)
    if a.rico_val:
        load_rico("val", a.rico_val, clip, device, t)
    img = np.concatenate(t.img)
    uniq = sorted(set(t.name))
    txt = embed_names(clip, uniq, device)
    index = {n: i for i, n in enumerate(uniq)}
    name_id = np.array([index[n] for n in t.name])
    is_hold = np.array([ap_ in hold for ap_ in t.app])
    val = np.array([g.startswith("rico:val:") or (s == "harvest" and (h or is_val(g))) for g, s, h in zip(t.group, t.source, is_hold)])
    print(f"{len(img)} controls ({int(val.sum())} validation), {len(uniq)} distinct names, {len(set(t.group))} screens")

    by_group = defaultdict(list)
    for i, g in enumerate(t.group):
        by_group[g].append(i)
    train_groups = [g for g, ix in by_group.items() if not val[ix[0]]]
    val_groups = [g for g, ix in by_group.items() if val[ix[0]]]

    d = img.shape[1]
    w_img = torch.zeros(d, d, device=device, requires_grad=True)
    w_txt = torch.zeros(d, d, device=device, requires_grad=True)
    log_scale = torch.tensor(float(np.log(50.0)), device=device, requires_grad=True)
    opt = torch.optim.AdamW([w_img, w_txt, log_scale], lr=a.lr, weight_decay=1e-2)
    I, T = torch.from_numpy(img).to(device), torch.from_numpy(txt).to(device)
    ids = torch.from_numpy(name_id).to(device)
    nrm = torch.nn.functional.normalize

    def adapt(wi, wt):
        return nrm(I + I @ wi, dim=-1), nrm(T + T @ wt, dim=-1)

    def evaluate(wi, wt):
        with torch.no_grad():
            ai, at = adapt(wi, wt)
            res = defaultdict(lambda: [0, 0, 0.0])  # key -> hits, n, chance
            for g in val_groups:
                ix = by_group[g]
                if len(set(name_id[ix])) < 2:
                    continue
                sims = at[ids[ix]] @ ai[ix].T  # row i: name of control i against all crops of the screen
                top = sims.argmax(1).cpu().numpy()
                for r, i in enumerate(ix):
                    hit = name_id[ix[top[r]]] == name_id[i]
                    chance = float(np.mean(name_id[ix] == name_id[i]))
                    for key in ("all", t.source[i] if t.source[i] == "rico" else f"harvest:{t.app[i]}"):
                        s = res[key]
                        s[0] += hit; s[1] += 1; s[2] += chance
            return {k: {"top1": v[0] / v[1], "chance": v[2] / v[1], "n": v[1]} for k, v in sorted(res.items())}

    zero = evaluate(torch.zeros(d, d, device=device), torch.zeros(d, d, device=device))
    print("zero-shot CLIP:", json.dumps({k: round(v["top1"], 3) for k, v in zero.items()}))
    best, best_state, history = -1.0, None, []
    for epoch in range(a.epochs):
        random.shuffle(train_groups)
        batch, count, total = [], 0, 0.0
        for g in train_groups + [None]:
            if g is not None:
                batch += by_group[g]
                count += len(by_group[g])
            if g is None or count >= 192:
                if len(batch) > 1:
                    ix = torch.tensor(batch, device=device)
                    ai = nrm(I[ix] + I[ix] @ w_img, dim=-1)
                    at = nrm(T[ids[ix]] + T[ids[ix]] @ w_txt, dim=-1)
                    logits = log_scale.exp().clamp(max=100) * ai @ at.T
                    pos = (ids[ix][:, None] == ids[ix][None, :]).float()
                    li = -(torch.log_softmax(logits, 1).exp() * pos).sum(1).clamp_min(1e-8).log().mean()
                    lt = -(torch.log_softmax(logits, 0).exp() * pos).sum(0).clamp_min(1e-8).log().mean()
                    loss = (li + lt) / 2
                    opt.zero_grad(); loss.backward(); opt.step()
                    total += loss.item()
                batch, count = [], 0
        cur = evaluate(w_img.detach(), w_txt.detach())
        history.append({"epoch": epoch, "loss": total, "val": {k: round(v["top1"], 4) for k, v in cur.items()}})
        print(history[-1], flush=True)
        score = cur["all"]["top1"]
        if score > best:
            best, best_state = score, (w_img.detach().cpu().numpy().copy(), w_txt.detach().cpu().numpy().copy(), cur)

    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    wi, wt, final = best_state
    np.savez(out / "ranker.npz", w_img=wi.astype(np.float32), w_txt=wt.astype(np.float32))
    # numpy parity: the runtime applies x + x @ W then normalizes, exactly like the torch path
    x = img[:64]
    ref = nrm(torch.from_numpy(x) + torch.from_numpy(x) @ torch.from_numpy(wi), dim=-1).numpy()
    mine = x + x @ wi
    mine /= np.linalg.norm(mine, axis=1, keepdims=True)
    parity = float(np.abs(ref - mine).max())
    report = {"zero_shot": zero, "trained": final, "history": history, "numpy_parity_max_abs": parity,
              "train_screens": len(train_groups), "val_screens": len(val_groups), "controls": int(len(img)),
              "args": vars(a)}
    (out / "report.json").write_text(json.dumps(report, indent=1), encoding="utf-8")
    print("best val top-1 (all):", round(best, 4), "| numpy parity", parity)
    print("trained:", json.dumps({k: [round(v["top1"], 3), round(v["chance"], 3), v["n"]] for k, v in final.items()}))
    return 0


if __name__ == "__main__" and "ipykernel" not in sys.modules:  # a notebook cell calls main() itself
    raise SystemExit(main())
