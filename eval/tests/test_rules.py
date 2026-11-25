from eval.methods import rules

SIZE = (1000, 500)  # 1 px = 0.001 wide, 0.002 high


def sq(cx, cy, s=20):
    """Square of s px centred at pixel (cx, cy), as a normalized box."""
    return ((cx - s / 2) / SIZE[0], (cy - s / 2) / SIZE[1], (cx + s / 2) / SIZE[0], (cy + s / 2) / SIZE[1])


def cands(*boxes):
    return [(b, 0.9) for b in boxes]


def test_intent():
    assert rules.intent("Close the dialog") == "close"
    assert rules.intent("minimize this window") == "minimize"
    assert rules.intent("search in the website") == "search"
    assert rules.intent("go back to previous page") == "back"
    assert rules.intent("share the file") is None


def test_window_controls_are_ordered_right_to_left():
    mn, mx, cl = sq(900, 15), sq(940, 15), sq(980, 15)
    other = sq(300, 300)  # a lone icon elsewhere must not matter
    c = cands(mn, mx, cl, other)
    assert rules.choose("close", c, [], SIZE).box == cl
    assert rules.choose("maximize this window", c, [], SIZE).box == mx
    assert rules.choose("minimize", c, [], SIZE).box == mn
    assert rules.choose("close", c, [], SIZE).rule == "window_control"


def test_two_caption_buttons_cannot_tell_minimize_from_maximize():
    # a real Notepad window: the detector missed [minimize], leaving [maximize][close]; guessing returned maximize for "minimize"
    mx, cl = sq(940, 15), sq(980, 15)
    c = cands(mx, cl)
    assert rules.choose("close", c, [], SIZE).box == cl
    assert rules.choose("minimize", c, [], SIZE) is None
    assert rules.choose("maximize", c, [], SIZE) is None


def test_window_control_needs_a_cluster_and_abstains_otherwise():
    assert rules.choose("close", cands(sq(980, 15), sq(300, 300)), [], SIZE) is None


def test_ocr_snap_encloses_field_label():
    field = (0.2, 0.3, 0.8, 0.36)  # wide input field
    label = ("Email address", (0.25, 0.31, 0.4, 0.35))
    p = rules.choose("enter email address", cands(field, sq(100, 400)), [label], SIZE)
    assert p.box == field and p.rule == "ocr_snap"


def test_ocr_snap_prefers_icon_before_label():
    label = ("Settings", (0.30, 0.5, 0.37, 0.54))  # px x 300..370
    icon = sq(280, 260, 24)  # ends at x=292, gap 8 px
    far = sq(600, 260, 24)
    p = rules.choose("open settings", cands(far, icon), [label], SIZE)
    assert p.box == icon


def test_search_magnifier_inside_field():
    field = (0.1, 0.05, 0.6, 0.11)
    mag = sq(120, 27, 18)  # inside the field at its left end
    label = ("Search", (0.14, 0.06, 0.2, 0.1))
    p = rules.choose("search", cands(field, mag), [label], SIZE)
    assert p.box == mag


def test_toolbar_ordering_back_and_settings():
    row = [sq(40 + 50 * i, 20) for i in range(5)]
    c = cands(*row)
    assert rules.choose("back to the previous page", c, [], SIZE).box == row[0]
    assert rules.choose("open settings", c, [], SIZE) is None  # settings by position is deliberately not a rule


def test_abstains_without_evidence():
    assert rules.choose("do something odd", cands(sq(500, 250)), [], SIZE) is None


def test_dedupe_keeps_outer_icon_sized_box_and_drops_glyph():
    button, glyph = sq(980, 15, 30), sq(980, 15, 12)
    field = (0.1, 0.05, 0.6, 0.11)
    inner = sq(120, 27, 14)  # glyph inside a wide field is NOT merged away
    out = rules.dedupe([glyph, button, field, inner], SIZE)
    assert button in out and glyph not in out and field in out and inner in out


def test_window_controls_use_the_right_edge_cluster_with_nested_boxes():
    mn, mx, cl = sq(900, 15, 30), sq(940, 15, 30), sq(980, 15, 30)
    glyphs = [sq(900, 15, 12), sq(940, 15, 12), sq(980, 15, 12)]
    toolbar = [sq(40 + 50 * i, 25, 30) for i in range(4)]  # left toolbar sits slightly lower; must not win
    c = cands(*glyphs, mn, mx, cl, *toolbar)
    assert rules.choose("close", c, [], SIZE).box == cl
    assert rules.choose("minimize", c, [], SIZE).box == mn


def test_tab_close_is_not_a_window_control():
    mn, mx, cl = sq(900, 15, 30), sq(940, 15, 30), sq(980, 15, 30)
    assert rules.choose("close tab", cands(mn, mx, cl), [], SIZE) is None


def test_back_uses_leftmost_cluster_not_caption_buttons():
    left = [sq(40, 25, 30), sq(90, 25, 30)]
    caption = [sq(900, 15, 30), sq(940, 15, 30), sq(980, 15, 30)]
    assert rules.choose("back", cands(*caption, *left), [], SIZE).box == left[0]


def test_menu_is_not_guessed_by_position():
    row = [sq(40 + 50 * i, 20) for i in range(3)]
    assert rules.choose("open the menu", cands(*row), [], SIZE) is None
