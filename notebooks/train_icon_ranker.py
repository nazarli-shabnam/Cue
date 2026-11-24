"""Train the icon ranker: small residual adapters on frozen CLIP ViT-B/32 embeddings (Colab T4, or CPU for a smoke test).

Single source for notebooks/train_icon_ranker.ipynb (Colab) and for running locally:
    pip install torch transformers datasets pillow numpy
    python notebooks/train_icon_ranker.py --out icon-ranker   # Rico only; add --harvest ranker-harvest.zip to mix in the UIA harvest

Data (see NOTICE for licences): the UIA harvest packed by `python -m eval.pack_harvest` (224 px control crops + pairs.jsonl) and
Widget Captioning streamed from Hugging Face (CC BY 4.0, Android). ScreenSpot and the window-crop benchmark are never used.
Model: CLIP image/text embeddings stay frozen; each side gets x -> normalize(x + x @ W) with W zero-initialised, so training
starts from zero-shot CLIP. Loss: contrastive over batches made of whole screens, so the other controls of the same screen are
the negatives (controls with the same name count as positives). Evaluation: for each validation control, rank the crops of its
screen against its name (top-1), zero-shot vs trained, per source and app. With --hardneg-train/--hardneg-val (packs from
`python -m eval.pack_hardneg`) the screens' unlabelled detector boxes join both the loss and the evaluation as extra candidates
that never match, i.e. the run-time situation. Output: ranker.npz (w_img, w_txt) that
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
            if len(crops) > 2000 and (i // bs) % 16 == 15:  # a long silent run looks dead to Colab and to whoever watches it
                print(f"  embedded {i + bs} of {len(crops)} crops", flush=True)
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
        self.img, self.name, self.group, self.app, self.source, self.crops = [], [], [], [], [], []

    def add(self, emb, names, groups, apps, source, crops=None):
        self.img.append(emb)
        self.name += names
        self.group += groups
        self.app += apps
        self.source += [source] * len(names)
        if crops is not None:  # --unfreeze re-embeds the raw 224 px crops every step
            self.crops += [np.asarray(c) for c in crops]


def load_harvest(path, clip, device, table, drop_apps, keep_crops=False):
    root = Path(path)
    if root.suffix == ".zip":
        root = Path("harvest-unzipped")
        zipfile.ZipFile(path).extractall(root)
    rows = [json.loads(l) for l in (root / "pairs.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    rows = [r for r in rows if r["app"] not in drop_apps]
    crops = [Image.open(root / r["crop"]).convert("RGB") for r in rows]
    table.add(embed_crops(clip, crops, device), [r["name"] for r in rows], [r["group"] for r in rows], [r["app"] for r in rows], "harvest",
              crops if keep_crops else None)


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


def cap_duplicates(emb, cos=0.95, keep=3):
    """Mask keeping at most `keep` look-alikes (cosine >= `cos`) of every crop: Android's status/navigation bars would otherwise
    supply thousands of identical negatives that teach "ignore system chrome" and nothing about real distractors."""
    centers, counts, mask = np.zeros((0, emb.shape[1]), np.float32), [], np.zeros(len(emb), bool)
    for i, e in enumerate(emb):
        j = int(np.argmax(centers @ e)) if len(centers) else -1
        if j >= 0 and float(centers[j] @ e) >= cos:
            if counts[j] < keep:
                counts[j] += 1
                mask[i] = True
        else:
            centers = np.vstack([centers, e[None]])
            counts.append(1)
            mask[i] = True
    return mask


def load_hardneg(path, clip, device, table, negs, dup_keep=3, keep_crops=False):
    """A pack from eval/pack_hardneg.py: named controls go into the table, unlabelled detector boxes into `negs`."""
    root = Path(path)
    if root.suffix == ".zip":
        root = Path(root.stem + "-unzipped")
        zipfile.ZipFile(path).extractall(root)
    rows = [json.loads(l) for l in (root / "pairs.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    for kind in ("ctl", "neg"):
        part = [r for r in rows if r["kind"] == kind]
        crops = [Image.open(root / r["crop"]).convert("RGB") for r in part]
        emb = embed_crops(clip, crops, device)
        if kind == "ctl":
            table.add(emb, [r["name"] for r in part], [r["group"] for r in part], ["rico"] * len(part), "rico", crops if keep_crops else None)
        else:
            keep = cap_duplicates(emb, keep=dup_keep) if dup_keep else np.ones(len(emb), bool)
            print(f"  {path}: {int(keep.sum())} of {len(emb)} negatives kept after capping look-alikes")
            negs.img.append(emb[keep])
            negs.group += [r["group"] for r, k in zip(part, keep) if k]
            if keep_crops:
                negs.crops += [np.asarray(c) for c, k in zip(crops, keep) if k]


class Negatives:
    """Unlabelled detector boxes (hard negatives): cached embeddings, the screen each one belongs to, optionally the raw crops."""

    def __init__(self):
        self.img, self.group, self.crops = [], [], []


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
    ap.add_argument("--hardneg-train", default="", help="pack from eval.pack_hardneg (train split): replaces the Rico stream")
    ap.add_argument("--hardneg-val", default="", help="pack from eval.pack_hardneg (val split)")
    ap.add_argument("--neg-dup-keep", type=int, default=3, help="keep at most this many near-identical negatives (0 = keep all)")
    ap.add_argument("--unfreeze", type=int, default=0, help="also train the last N blocks of CLIP's vision tower (needs --hardneg-train and a GPU)")
    ap.add_argument("--tower-lr", type=float, default=1e-5)
    ap.add_argument("--baseline-weights", default="", help="ranker.npz scored on the same validation screens, for comparison")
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
    if a.unfreeze and not a.hardneg_train:
        raise SystemExit("--unfreeze needs --hardneg-train (it re-embeds the packed crops)")
    keep_crops = a.unfreeze > 0
    if a.harvest:
        load_harvest(a.harvest, clip, device, t, drop, keep_crops)
    negs = Negatives()
    if a.hardneg_train:
        load_hardneg(a.hardneg_train, clip, device, t, negs, a.neg_dup_keep, keep_crops)
        if a.hardneg_val:
            load_hardneg(a.hardneg_val, clip, device, t, negs, a.neg_dup_keep, keep_crops)
    else:
        load_rico("train", a.rico_train or None, clip, device, t)
        if a.rico_val:
            load_rico("val", a.rico_val, clip, device, t)
    img = np.concatenate(t.img)
    neg_img = np.concatenate(negs.img) if negs.img else np.zeros((0, img.shape[1]), np.float32)
    neg_by_group = defaultdict(list)
    for i, g in enumerate(negs.group):
        neg_by_group[g].append(i)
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
    I, T = torch.from_numpy(img).to(device), torch.from_numpy(txt).to(device)
    ids = torch.from_numpy(name_id).to(device)
    N = torch.from_numpy(neg_img).to(device)
    nrm = torch.nn.functional.normalize

    tower_modules, tower_params = [], []
    if a.unfreeze:  # the last N blocks of the vision tower train too; text side and the lower blocks stay frozen
        model = clip[0]
        for p in model.parameters():
            p.requires_grad_(False)
        vm = model.vision_model
        tower_modules = list(vm.encoder.layers[-a.unfreeze:]) + [vm.post_layernorm, model.visual_projection]
        tower_params = [p for m in tower_modules for p in m.parameters()]
        for p in tower_params:
            p.requires_grad_(True)
        CI = torch.from_numpy(np.stack(t.crops))
        CN = torch.from_numpy(np.stack(negs.crops)) if negs.crops else torch.zeros(0, 224, 224, 3, dtype=torch.uint8)
        mean_t, std_t = torch.from_numpy(MEAN).to(device), torch.from_numpy(STD).to(device)
    groups = [{"params": [w_img, w_txt, log_scale], "lr": a.lr}] + ([{"params": tower_params, "lr": a.tower_lr}] if tower_params else [])
    opt = torch.optim.AdamW(groups, weight_decay=1e-2)

    def tower(crops):
        """Normalized embeddings of uint8 crops (n, 224, 224, 3) through the vision tower (gradients reach the unfrozen blocks)."""
        x = ((crops.to(device).float() / 255.0 - mean_t) / std_t).permute(0, 3, 1, 2)
        e = clip[0].get_image_features(pixel_values=x)
        e = e.pooler_output if hasattr(e, "pooler_output") else e
        return nrm(e, dim=-1)

    val_ix = [i for g in val_groups for i in by_group[g]]
    val_nix = [j for g in val_groups for j in neg_by_group.get(g, [])]

    def current():
        """Image embeddings to evaluate with: the cached frozen ones, or (unfrozen) the validation crops through the current tower."""
        if not a.unfreeze:
            return I, N
        Ic, Nc = I.clone(), N.clone()
        with torch.no_grad():
            for rows, src, dst in ((val_ix, CI, Ic), (val_nix, CN, Nc)):
                for k in range(0, len(rows), 256):
                    r = rows[k:k + 256]
                    dst[torch.tensor(r, device=device)] = tower(src[torch.tensor(r)])
        return Ic, Nc

    def evaluate(wi, wt):
        with torch.no_grad():
            Ic, Nc = current()
            ai, at = nrm(Ic + Ic @ wi, dim=-1), nrm(T + T @ wt, dim=-1)
            an = nrm(Nc + Nc @ wi, dim=-1)
            res = defaultdict(lambda: [0, 0, 0.0])  # key -> hits, n, chance
            for g in val_groups:
                ix = by_group[g]
                nx = neg_by_group.get(g, [])
                if len(set(name_id[ix])) < 2 and not nx:
                    continue
                # the run-time situation: a name picks among the screen's controls and the detector's unlabelled boxes
                sims = at[ids[ix]] @ torch.cat([ai[ix], an[nx]]).T
                top = sims.argmax(1).cpu().numpy()
                for r, i in enumerate(ix):
                    hit = top[r] < len(ix) and name_id[ix[top[r]]] == name_id[i]
                    chance = float(np.sum(name_id[ix] == name_id[i]) / (len(ix) + len(nx)))
                    for key in ("all", t.source[i] if t.source[i] == "rico" else f"harvest:{t.app[i]}"):
                        s = res[key]
                        s[0] += hit; s[1] += 1; s[2] += chance
            return {k: {"top1": v[0] / v[1], "chance": v[2] / v[1], "n": v[1]} for k, v in sorted(res.items())}

    zero = evaluate(torch.zeros(d, d, device=device), torch.zeros(d, d, device=device))
    print("zero-shot CLIP:", json.dumps({k: round(v["top1"], 3) for k, v in zero.items()}))
    base = None
    if a.baseline_weights:
        z = np.load(a.baseline_weights)
        base = evaluate(torch.from_numpy(z["w_img"]).to(device), torch.from_numpy(z["w_txt"]).to(device))
        print("baseline weights:", json.dumps({k: round(v["top1"], 3) for k, v in base.items()}))
    best, best_state, history = -1.0, None, []
    for epoch in range(a.epochs):
        random.shuffle(train_groups)
        batch, batch_groups, count, total = [], [], 0, 0.0
        for g in train_groups + [None]:
            if g is not None:
                batch += by_group[g]
                batch_groups.append(g)
                count += len(by_group[g])
            if g is None or count >= 192:
                if len(batch) > 1:
                    ix = torch.tensor(batch, device=device)
                    Ib = tower(CI[ix.cpu()]) if a.unfreeze else I[ix]
                    ai = nrm(Ib + Ib @ w_img, dim=-1)
                    at = nrm(T[ids[ix]] + T[ids[ix]] @ w_txt, dim=-1)
                    scale = log_scale.exp().clamp(max=100)
                    logits = scale * ai @ at.T
                    pos = (ids[ix][:, None] == ids[ix][None, :]).float()
                    li = -(torch.log_softmax(logits, 1).exp() * pos).sum(1).clamp_min(1e-8).log().mean()
                    # a name must also beat the detector's unlabelled boxes of these screens (extra rows, never positives)
                    nb = [j for g_ in batch_groups for j in neg_by_group.get(g_, [])]
                    if nb:
                        nj = torch.tensor(nb, device=device)
                        Nb = tower(CN[nj.cpu()]) if a.unfreeze else N[nj]
                        an = nrm(Nb + Nb @ w_img, dim=-1)
                        logits_t = torch.cat([logits, scale * an @ at.T])
                        pos_t = torch.cat([pos, torch.zeros(len(nb), pos.shape[1], device=device)])
                    else:
                        logits_t, pos_t = logits, pos
                    lt = -(torch.log_softmax(logits_t, 0).exp() * pos_t).sum(0).clamp_min(1e-8).log().mean()
                    loss = (li + lt) / 2
                    opt.zero_grad(); loss.backward(); opt.step()
                    total += loss.item()
                batch, batch_groups, count = [], [], 0
        cur = evaluate(w_img.detach(), w_txt.detach())
        history.append({"epoch": epoch, "loss": total, "val": {k: round(v["top1"], 4) for k, v in cur.items()}})
        print(history[-1], flush=True)
        score = cur["all"]["top1"]
        if score > best:
            top_state = {f"{n}.{k}": v.detach().cpu().clone() for n, m in enumerate(tower_modules) for k, v in m.state_dict().items()}
            best, best_state = score, (w_img.detach().cpu().numpy().copy(), w_txt.detach().cpu().numpy().copy(), cur, top_state)

    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    wi, wt, final, top_state = best_state
    np.savez(out / "ranker.npz", w_img=wi.astype(np.float32), w_txt=wt.astype(np.float32))
    if top_state:  # only the unfrozen blocks, for a later ONNX export if this turns out to be worth it
        torch.save(top_state, out / "vision_top.pt")
    # numpy parity: the runtime applies x + x @ W then normalizes, exactly like the torch path
    x = img[:64]
    ref = nrm(torch.from_numpy(x) + torch.from_numpy(x) @ torch.from_numpy(wi), dim=-1).numpy()
    mine = x + x @ wi
    mine /= np.linalg.norm(mine, axis=1, keepdims=True)
    parity = float(np.abs(ref - mine).max())
    report = {"zero_shot": zero, "baseline": base, "trained": final, "history": history, "numpy_parity_max_abs": parity,
              "train_screens": len(train_groups), "val_screens": len(val_groups), "controls": int(len(img)),
              "args": vars(a)}
    (out / "report.json").write_text(json.dumps(report, indent=1), encoding="utf-8")
    print("best val top-1 (all):", round(best, 4), "| numpy parity", parity)
    print("trained:", json.dumps({k: [round(v["top1"], 3), round(v["chance"], 3), v["n"]] for k, v in final.items()}))
    return 0


if __name__ == "__main__" and "ipykernel" not in sys.modules:  # a notebook cell calls main() itself
    raise SystemExit(main())
