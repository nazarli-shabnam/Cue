"""The Colab notebook embeds notebooks/train_icon_ranker.py and that script keeps small copies of eval helpers: keep them identical."""
import importlib.util
import json
from pathlib import Path

import numpy as np
from PIL import Image

from eval import ranker_data
from eval.methods import clip

NB = Path(__file__).resolve().parents[2] / "notebooks"


def _script():
    spec = importlib.util.spec_from_file_location("train_icon_ranker", NB / "train_icon_ranker.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def test_notebook_embeds_the_script():
    nb = json.loads((NB / "train_icon_ranker.ipynb").read_text(encoding="utf-8"))
    script = (NB / "train_icon_ranker.py").read_text(encoding="utf-8")
    assert any(script in "".join(c["source"]) for c in nb["cells"] if c["cell_type"] == "code")


def test_look_alike_negatives_are_capped():
    s = _script()
    rng = np.random.default_rng(0)
    a, b = rng.normal(size=(2, 512)).astype(np.float32)
    emb = np.stack([a / np.linalg.norm(a)] * 5 + [b / np.linalg.norm(b)] * 2)
    assert s.cap_duplicates(emb, keep=3).tolist() == [True] * 3 + [False] * 2 + [True] * 2


def test_script_helpers_match_the_eval_modules():
    s = _script()
    assert s.TEMPLATES == clip.TEMPLATES and s._FILLER.pattern == clip._FILLER.pattern
    assert (s.MAX_WORDS, s.MAX_AREA, s.MIN_SIDE) == (ranker_data.MAX_WORDS, ranker_data.MAX_AREA, ranker_data.MIN_SIDE)
    for text in ("Click the Close button", "Open Navigation", "press the icon", "x"):
        assert s.phrase(text) == clip.phrase(text)
    for text in ("  Open​  Navigation ", "a\nb", "one two three four five six seven", ""):
        assert s.clean_name(text) == ranker_data.clean_name(text)
    caps = ["Go back to the previous page now please ok", "Back", "go back"]
    assert s.name_for(caps) == ranker_data.name_for(caps)
    for g in ("shots/a.png", "rico:val:12", "x"):
        assert s.is_val(g) == ranker_data.is_val(g)
    img = Image.effect_noise((300, 200), 60).convert("RGB")
    box = (0.2, 0.3, 0.4, 0.6)
    assert np.array_equal(np.asarray(s.crop_square(img, box)), np.asarray(clip.crop_square(img, box)))
