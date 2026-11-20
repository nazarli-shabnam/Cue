import json

from eval import data, run
from eval.data import Element
from eval.methods import uia
from eval.metrics import center, percentile, point_in_box, summarize


def test_metrics():
    assert center((0, 0, 1, 0.5)) == (0.5, 0.25)
    assert point_in_box((0.5, 0.5), (0.4, 0.4, 0.6, 0.6))
    assert not point_in_box((0.7, 0.5), (0.4, 0.4, 0.6, 0.6))
    assert percentile([1, 2, 3, 4], 50) == 2
    assert percentile([1, 2, 3, 4], 95) == 4
    assert percentile([], 50) == 0.0
    s = summarize([True, False], [10, 30])
    assert s["accuracy"] == 0.5 and s["p95_ms"] == 30


def test_uia_ranking():
    els = [Element("Save As...", "MenuItem", (0, 0, 0.1, 0.1)), Element("File", "MenuItem", (0.2, 0, 0.3, 0.1)),
           Element("Edit", "MenuItem", (0.4, 0, 0.5, 0.1))]
    assert uia.best("Click the File menu", els).name == "File"
    assert uia.best("Save", els).name == "Save As..."
    assert uia.best("Zoom slider", els) is None


def _dataset(tmp_path):
    (tmp_path / "a.png").write_bytes(b"")
    row = {"image": "a.png", "instruction": "Click File", "bbox": [0.2, 0, 0.3, 0.1], "app": "notepad",
           "elements": [{"name": "File", "role": "MenuItem", "bbox": [0.2, 0, 0.3, 0.1]}]}
    (tmp_path / "items.jsonl").write_text(json.dumps(row) + "\n\n", encoding="utf-8")


def test_load_and_run(tmp_path):
    _dataset(tmp_path)
    items = data.load(tmp_path)
    assert len(items) == 1 and items[0].elements[0].name == "File"
    r = run.evaluate(uia, items)
    assert r["accuracy"] == 1.0 and r["per_app"] == {"notepad": 1.0}


def test_bad_bbox_rejected(tmp_path):
    (tmp_path / "items.jsonl").write_text(
        json.dumps({"image": "a.png", "instruction": "x", "bbox": [0.5, 0, 0.2, 1]}), encoding="utf-8")
    try:
        data.load(tmp_path)
    except ValueError:
        return
    raise AssertionError("expected ValueError")
