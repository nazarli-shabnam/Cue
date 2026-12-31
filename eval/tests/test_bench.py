from eval import build_bench as bb


def el(name, role, box):
    return {"name": name, "role": role, "bbox": list(box)}


def capture(*elements, exe="notepad.exe"):
    return {"image": "shots/a.png", "exe": exe, "state": "notepad", "size": "default", "elements": list(elements)}


def test_instruction_is_role_shaped_and_deterministic():
    assert bb.instruction("MenuItem", "File") in ("Click the File menu", "Open the File menu")
    assert bb.instruction("TabItem", "Display").endswith("tab") or "Switch to" in bb.instruction("TabItem", "Display")
    assert bb.instruction("Button", "Close Tab") == bb.instruction("Button", "Close Tab")
    assert bb.instruction("CheckBox", "Dark mode") in ("Select Dark mode", "Click Dark mode")


def test_kind_rule():
    close = el("Close Tab", "Button", (0.5, 0.0, 0.55, 0.05))
    home = el("Home", "Button", (0.0, 0.1, 0.2, 0.2))
    label = el("Home", "Text", (0.02, 0.12, 0.1, 0.18))  # the button's visible label lies inside it
    file = el("File", "MenuItem", (0.0, 0.0, 0.05, 0.05))
    all_ = [close, home, label, file]
    assert bb.kind(close, all_) == "icon"
    assert bb.kind(home, all_) == "text"
    assert bb.kind(file, all_) == "text"
    swatch = el("Light yellow", "ListItem", (0.3, 0.3, 0.33, 0.33))  # a colour swatch has no text inside: an icon
    assert bb.kind(swatch, [swatch]) == "icon"


def test_items_skip_duplicates_containers_and_non_targets():
    ok = el("Save", "Button", (0.1, 0.1, 0.2, 0.15))
    dup1, dup2 = el("Item", "Button", (0.3, 0.1, 0.4, 0.15)), el("Item", "Button", (0.5, 0.1, 0.6, 0.15))
    big = el("Panel", "Button", (0.0, 0.0, 0.9, 0.9))
    tiny = el("Dot", "Button", (0.1, 0.1, 0.101, 0.101))
    doc = el("Text editor", "Document", (0.1, 0.2, 0.2, 0.25))
    multi = el("Line 1,\nColumn 1", "Button", (0.6, 0.2, 0.7, 0.25))
    items = bb.items_for(capture(ok, dup1, dup2, big, tiny, doc, multi))
    assert [i["name"] for i in items] == ["Save"]
    i = items[0]
    assert i["app"] == "notepad-icon" and i["bbox"] == ok["bbox"] and i["elements"]


def test_items_ignore_only_same_name_text_centred_inside_the_control():
    button = el("Save", "Button", (0.1, 0.1, 0.3, 0.2))
    caption = el("Save", "Text", (0.08, 0.12, 0.2, 0.18))  # extends past the edge, centre inside
    outside = el("Save", "Text", (0.28, 0.12, 0.4, 0.18))  # overlaps, centre outside
    items = bb.items_for(capture(caption, button))
    assert [(i["name"], i["app"]) for i in items] == [("Save", "notepad-text")]
    assert bb.items_for(capture(button, caption, outside)) == []
    assert bb.items_for(capture(button, caption, el("Save", "Button", caption["bbox"]))) == []


def test_select_caps_per_state_and_kind_and_keeps_controls_across_sizes():
    def item(state, size, name):
        return {"state": state, "size": size, "name": name, "app": "calculator-icon"}

    names = [f"Key {i}" for i in range(30)]
    items = [item("calc", size, n) for size in ("default", "big") for n in names]
    out = bb.select(items, cap=5)
    assert len(out) == 10  # 5 controls x 2 sizes
    assert {i["name"] for i in out if i["size"] == "default"} == {i["name"] for i in out if i["size"] == "big"}
    assert out == bb.select(items, cap=5)  # stable


def test_list_item_kind_uses_pixel_aspect():
    row = el("Dark", "ListItem", (0.1, 0.1, 0.4, 0.14))  # 0.3 x 0.04 of a 1000x800 crop = 300 x 32 px: a labelled row
    swatch = el("Yellow", "ListItem", (0.1, 0.5, 0.14, 0.55))  # 40 x 40 px
    assert bb.kind(row, [row], (1000, 800)) == "text"
    assert bb.kind(swatch, [swatch], (1000, 800)) == "icon"
