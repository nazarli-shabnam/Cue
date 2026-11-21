import pytest

from eval.methods import hybrid


@pytest.mark.parametrize("text", [
    "Click the Minimize Settings button", "Click the Close Tab button", "Press Back", "Click the Maximize Settings button",
    "Click the Show more settings button", "Press Open Navigation", "Click the user icon", "Press Search",
])
def test_icon_like_instructions_route_to_the_detector(text):
    assert hybrid.route(text) == "icon"


@pytest.mark.parametrize("text", [
    "Click the File menu", "Switch to the Display tab", "Press Percent", "Select Light gray", "Click the Fill button",
    "Click the Settings tab", "Click the Help link",
])
def test_named_text_controls_route_to_ocr(text):
    assert hybrid.route(text) == "text"


def test_margin_is_gap_between_the_two_best_scores():
    assert hybrid.margin([0.2, 0.5, 0.45]) == pytest.approx(0.05)


def test_single_candidate_has_no_competition():
    assert hybrid.margin([0.3]) == float("inf")


def test_no_candidates_has_no_margin():
    assert hybrid.margin([]) == 0.0
