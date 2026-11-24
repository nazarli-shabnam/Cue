import random

from eval import pack_hardneg as p


def test_a_detector_box_close_to_the_control_stands_in_for_it():
    rows, _ = p.label_screen([("close", (0.1, 0.1, 0.2, 0.2))], [((0.11, 0.1, 0.21, 0.2), 0.9)], 4, random.Random(0))
    assert rows == [("close", (0.11, 0.1, 0.21, 0.2), True)]


def test_a_missed_control_keeps_its_labelled_box():
    rows, negs = p.label_screen([("close", (0.1, 0.1, 0.2, 0.2))], [((0.6, 0.6, 0.7, 0.7), 0.9)], 4, random.Random(0))
    assert rows == [("close", (0.1, 0.1, 0.2, 0.2), False)] and negs == [(0.6, 0.6, 0.7, 0.7)]


def test_boxes_over_a_named_control_are_never_negatives():
    ctl = [("close", (0.1, 0.1, 0.3, 0.3))]
    cands = [((0.15, 0.15, 0.2, 0.2), 0.9),  # centre inside the control: a duplicate of it
             ((0.7, 0.7, 0.8, 0.8), 0.7)]
    _, negs = p.label_screen(ctl, cands, 8, random.Random(0))
    assert negs == [(0.7, 0.7, 0.8, 0.8)]


def test_large_boxes_are_not_candidates_like_at_run_time():
    _, negs = p.label_screen([], [((0.0, 0.0, 0.9, 0.9), 0.9), ((0.5, 0.5, 0.6, 0.6), 0.5)], 4, random.Random(0))
    assert negs == [(0.5, 0.5, 0.6, 0.6)]


def test_negatives_are_capped_best_scoring_first_then_random():
    cands = [((0.05 * i, 0.9, 0.05 * i + 0.04, 0.94), 1 - i / 100) for i in range(15)]
    _, negs = p.label_screen([], cands, 6, random.Random(0))
    assert len(negs) == 6 and negs[:4] == [c[0] for c in cands[:4]]
