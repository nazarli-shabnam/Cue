import json

from eval import ranker_data as rd


def _cap(image, app, elements):
    return json.dumps({"image": image, "app": app, "state": "s", "size": "default", "elements": elements})


def test_clean_name_rejects_multiline_and_long():
    assert rd.clean_name("  Open​  Navigation ") == "Open Navigation"
    assert rd.clean_name("a\nb") == ""
    assert rd.clean_name("one two three four five six seven") == ""
    assert rd.clean_name("   ") == ""


def test_name_for_takes_shortest_usable_caption_lowercase():
    assert rd.name_for(["Go back to the previous page now please ok", "Back", "go back"]) == "back"
    assert rd.name_for(["", "x\ny"]) == ""


def test_harvest_pairs_filters_roles_duplicates_and_sizes(tmp_path):
    els = [
        {"name": "Close", "role": "Button", "bbox": [0.9, 0.0, 0.95, 0.05]},
        {"name": "Close", "role": "Button", "bbox": [0.1, 0.5, 0.15, 0.55]},  # repeated name: dropped (both)
        {"name": "File", "role": "MenuItem", "bbox": [0.0, 0.0, 0.05, 0.04]},
        {"name": "Body", "role": "Pane", "bbox": [0.0, 0.1, 1.0, 1.0]},  # not a control role
        {"name": "Huge", "role": "Button", "bbox": [0.0, 0.0, 0.9, 0.9]},  # a container
        {"name": "Tiny", "role": "Button", "bbox": [0.5, 0.5, 0.501, 0.501]},
    ]
    (tmp_path / "raw.jsonl").write_text(_cap("shots/a.png", "notepad", els) + "\n\n", encoding="utf-8")
    pairs = rd.harvest_pairs(tmp_path)
    assert [p.name for p in pairs] == ["File"]
    assert pairs[0].app == "notepad" and pairs[0].group == "shots/a.png"


def test_harvest_pairs_keeps_a_labelled_button_but_rejects_an_outside_duplicate(tmp_path):
    button = {"name": "Save", "role": "Button", "bbox": [0.1, 0.1, 0.3, 0.2]}
    caption = {"name": "Save", "role": "Text", "bbox": [0.12, 0.12, 0.2, 0.18]}
    outside = {"name": "Save", "role": "Text", "bbox": [0.4, 0.1, 0.5, 0.2]}
    rows = [
        _cap("a.png", "editor", [button, caption]),
        _cap("b.png", "editor", [button, caption, outside]),
    ]
    (tmp_path / "raw.jsonl").write_text("\n".join(rows), encoding="utf-8")
    assert [(p.image, p.name) for p in rd.harvest_pairs(tmp_path)] == [("a.png", "Save")]


def test_is_val_is_stable_and_roughly_proportional():
    groups = [f"shots/{i}.png" for i in range(2000)]
    first = [rd.is_val(g) for g in groups]
    assert first == [rd.is_val(g) for g in groups]
    assert 0.10 < sum(first) / len(first) < 0.20
