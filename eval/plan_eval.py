"""Planner precision eval: fixed control lists + questions -> real model -> plan quality.

Scores each plan against `eval/plan_cases.json` without touching any window:
  valid     the reply parsed into a plan (after the planner's one repair retry), or was a correct refusal
  in_list   share of click steps whose `find` equals a visible control label (the rest rely on a menu opening first)
  gold      every required step group is matched, in order, by some step (its `find` or hotkey keys contain an accepted word);
            a case may list `gold_alt` (other valid paths, e.g. a shortcut alone); a case with empty gold passes only when the model refuses ("cannot help")
Usage (from ml-sidecar so `cue_sidecar` imports): python -m eval.plan_eval --base-url URL --model NAME [--key-env CUE_API_KEY] [--out f.json]
"""
from __future__ import annotations

import argparse
import asyncio
import json
import os
import time
from pathlib import Path
from typing import Awaitable, Callable

from cue_sidecar.brain import client, planner

CASES = Path(__file__).parent / "plan_cases.json"
Complete = Callable[[list[dict]], Awaitable[str]]


def load_cases(path: Path = CASES) -> list[dict]:
    return json.loads(path.read_text(encoding="utf-8"))["cases"]


def _key_of(step: dict) -> str:
    exp = step.get("expect", {})
    return (exp.get("keys") if exp.get("kind") == "hotkey" else step.get("target", {}).get("find", "")).casefold()


def gold_hit(plan: dict, gold: list[list[str]]) -> bool:
    """Every group is matched by a step at or after the step that matched the previous group."""
    keys, i = [_key_of(s) for s in plan["steps"]], 0
    for group in gold:
        j = next((k for k in range(i, len(keys)) if any(w.casefold() in keys[k] for w in group)), None)
        if j is None:
            return False
        i = j + 1
    return True


def in_list_rate(plan: dict, controls: list[list[str]]) -> tuple[int, int]:
    names = {c[0].casefold() for c in controls}
    clicks = [s for s in plan["steps"] if s["expect"]["kind"] == "click"]
    return sum(s["target"]["find"].casefold() in names for s in clicks), len(clicks)


def _transient(e: client.LLMError) -> bool:
    return str(e).startswith(("The model service returned an error", "The model service timed out", "Cannot reach"))


async def _call(complete: Complete, messages: list[dict]) -> str:
    """One model call; a transient server error (5xx, timeout) is retried once so it is not scored as a bad plan."""
    try:
        return await complete(messages)
    except client.LLMError as e:
        if not _transient(e):
            raise
        await asyncio.sleep(2)
        return await complete(messages)


async def run_case(case: dict, complete: Complete) -> dict:
    exe = planner.clean_exe(case["exe"])
    controls = planner.clean_controls([{"name": n, "role": r} for n, r in case["controls"]])
    messages = planner.build_messages(case["question"], exe, controls, [])
    t0, plan, refused, row_error, first_miss = time.perf_counter(), None, False, "", False
    for _ in range(2):  # same budget as the sidecar: one repair retry
        try:
            text = await _call(complete, messages)
        except client.LLMError as e:  # e.g. a free-tier rate limit: record it, do not abort the whole run
            row_error = str(e)
            break
        try:
            plan = planner.parse_plan(text, exe, controls)
            break
        except planner.CannotHelp:
            refused = True
            break
        except planner.PlanError as e:
            first_miss = first_miss or isinstance(e, planner.UnseenFirstStep)
            messages = planner.repair_messages(messages, text, str(e))
    row = {"id": case["id"], "ms": round((time.perf_counter() - t0) * 1000), "valid": plan is not None, "refused": refused,
           "first_miss": first_miss, "repaired": first_miss and plan is not None}
    if row_error:
        row["error"] = row_error
    if plan:
        hit, total = in_list_rate(plan, case["controls"])
        row.update(steps=len(plan["steps"]), in_list=hit, clicks=total, gold=bool(case["gold"]) and any(gold_hit(plan, g) for g in [case["gold"], *case.get("gold_alt", [])]))
    else:
        row["gold"] = refused and not case["gold"]
    return row


def summarize(rows: list[dict]) -> dict:
    n = len(rows)
    clicks = sum(r.get("clicks", 0) for r in rows)
    per_case: dict[str, str] = {}
    for r in rows:
        ok, tot = map(int, per_case.get(r["id"], "0/0").split("/"))
        per_case[r["id"]] = f"{ok + bool(r['gold'])}/{tot + 1}"
    return {
        "runs": n,
        "valid_or_refused": sum(r["valid"] or r["refused"] for r in rows) / n,
        "gold_pass": sum(r["gold"] for r in rows) / n,
        "in_list": (sum(r.get("in_list", 0) for r in rows) / clicks) if clicks else 0.0,
        "p50_ms": sorted(r["ms"] for r in rows)[n // 2],
        "max_ms": max(r["ms"] for r in rows),
        "errors": sum("error" in r for r in rows),
        # step 1 named a control we never sent (before any repair), and how many of those the one repair fixed
        "first_step_miss": sum(r["first_miss"] for r in rows) / n,
        "first_step_repaired": sum(r["repaired"] for r in rows),
        # valid plans that missed a required step although step 1 was fine: the multi-step reasoning failures
        "missed_steps": sum(r["valid"] and not r["gold"] and not r["first_miss"] for r in rows),
        "per_case_passes": per_case,
    }


async def run_all(cases: list[dict], complete: Complete, delay_s: float = 0.0, repeat: int = 1) -> dict:
    rows = []
    for _ in range(repeat):
        for c in cases:
            rows.append(await run_case(c, complete))
            await asyncio.sleep(delay_s)
    return {"summary": summarize(rows), "rows": rows}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-url", required=True)
    ap.add_argument("--model", required=True)
    ap.add_argument("--key-env", default="CUE_API_KEY")
    ap.add_argument("--delay", type=float, default=0.0, help="seconds between cases (use ~8 on a free-tier key)")
    ap.add_argument("--repeat", type=int, default=1, help="run every case this many times (single runs are noisy)")
    ap.add_argument("--out")
    a = ap.parse_args()
    key = os.environ.get(a.key_env) or None

    async def complete(messages: list[dict]) -> str:
        return await client.complete(a.base_url, key, a.model, messages, json_mode=True, max_tokens=900, temperature=0.2)

    result = asyncio.run(run_all(load_cases(), complete, a.delay, a.repeat))
    print(json.dumps(result["summary"], indent=2))
    for r in result["rows"]:
        print(r)
    if a.out:
        Path(a.out).write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
