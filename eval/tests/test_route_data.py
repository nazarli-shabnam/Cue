import json

from eval import route_data
from eval.route_data import findable, has_text, harvest_rows

BOX = (0.10, 0.10, 0.20, 0.20)


def test_findable_when_best_line_is_inside_the_box():
    assert findable("Save", BOX, [("Save", (0.12, 0.12, 0.18, 0.18))])


def test_not_findable_when_text_differs_from_the_name():
    # a calculator key named "Three" prints "3"
    assert not findable("Three", BOX, [("3", (0.12, 0.12, 0.18, 0.18))])


def test_not_findable_when_the_matching_line_is_elsewhere():
    assert not findable("Save", BOX, [("Save", (0.60, 0.60, 0.70, 0.70))])


def test_best_scoring_line_decides_not_any_line():
    lines = [("Save as", (0.12, 0.12, 0.18, 0.18)), ("Save", (0.60, 0.60, 0.70, 0.70))]
    assert not findable("Save", BOX, lines)  # exact match elsewhere beats the prefix match inside the box


def test_has_text_is_any_line_centred_in_the_box():
    assert has_text(BOX, [("x", (0.12, 0.12, 0.18, 0.18))])
    assert not has_text(BOX, [("x", (0.60, 0.60, 0.70, 0.70))])
    assert not has_text(BOX, [("  ", (0.12, 0.12, 0.18, 0.18))])


def test_harvest_rows_skip_benchmark_apps_and_label_with_ocr(tmp_path):
    def cap(app, image):
        return {"image": image, "app": app, "elements": [
            {"name": "Save", "role": "Button", "bbox": [0.10, 0.10, 0.20, 0.20]},
            {"name": "Plus", "role": "Button", "bbox": [0.30, 0.30, 0.40, 0.40]}]}

    (tmp_path / "raw.jsonl").write_text("\n".join(json.dumps(c) for c in (cap("explorer", "a.png"), cap("calculator", "b.png"))), encoding="utf-8")
    seen = []

    def read(path):
        seen.append(path.name)
        return [("Save", (0.12, 0.12, 0.18, 0.18)), ("+", (0.32, 0.32, 0.38, 0.38))]

    rows = harvest_rows(tmp_path, read)
    assert seen == ["a.png"]  # the benchmark app is never even read
    assert {r["name"]: r["label"] for r in rows} == {"Save": True, "Plus": False}
    assert all(r["label_kind"] == "findable" and r["app"] == "explorer" for r in rows)


def test_done_groups_come_from_existing_rows(tmp_path):
    p = tmp_path / "rows.jsonl"
    p.write_text(json.dumps({"group": "g1"}) + "\n" + json.dumps({"group": "g2"}) + "\n", encoding="utf-8")
    assert route_data._done(p) == {"g1", "g2"}
    assert route_data._done(tmp_path / "missing.jsonl") == set()
