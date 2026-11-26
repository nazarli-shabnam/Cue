import asyncio
import json

from eval import plan_eval as pe

PLAN = {"title": "t", "steps": [
    {"instruction": "Open File", "target": {"find": "File"}, "expect": {"kind": "click"}},
    {"instruction": "Save", "target": {"find": "Save as"}, "expect": {"kind": "click"}}]}


def fake(reply):
    async def complete(messages):
        return reply
    return complete


def case(cid):
    return next(c for c in pe.load_cases() if c["id"] == cid)


def test_cases_are_well_formed():
    cases = pe.load_cases()
    assert len({c["id"] for c in cases}) == len(cases)
    for c in cases:
        assert c["question"] and c["exe"] and all(len(x) == 2 for x in c["controls"])


def test_good_plan_passes_gold_and_in_list():
    row = asyncio.run(pe.run_case(case("notepad-save"), fake(json.dumps(PLAN))))
    assert row["valid"] and row["gold"] and row["in_list"] == 1 and row["clicks"] == 2


def test_wrong_order_fails_gold():
    plan = {"title": "t", "steps": list(reversed(PLAN["steps"]))}
    assert not asyncio.run(pe.run_case(case("notepad-save"), fake(json.dumps(plan))))["gold"]


def test_refusal_is_a_pass_only_when_nothing_is_expected():
    refusal = '{"title": "Cannot help", "steps": []}'
    assert asyncio.run(pe.run_case(case("cannot"), fake(refusal)))["gold"]
    assert not asyncio.run(pe.run_case(case("notepad-save"), fake(refusal)))["gold"]


def test_garbage_gets_one_repair_then_fails():
    calls = []

    async def complete(m):
        calls.append(1)
        return "nope"

    row = asyncio.run(pe.run_case(pe.load_cases()[0], complete))
    assert not row["valid"] and len(calls) == 2


def test_a_model_error_is_recorded_not_raised():
    from cue_sidecar.brain.client import LLMError

    async def complete(m):
        raise LLMError("Rate limited, try again shortly")

    row = asyncio.run(pe.run_case(pe.load_cases()[0], complete))
    assert row["error"].startswith("Rate limited") and not row["valid"] and not row["gold"]
    assert pe.summarize([row])["errors"] == 1
