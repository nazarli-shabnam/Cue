import assert from "node:assert/strict";
import { test } from "node:test";
import { pillLine } from "./pill-line.ts";

const tutor = { step: 2, total: 3, instruction: "Open Settings", status: "Waiting", replan: false };
const state = { voice: "off" as const, voiceLeft: null, tutor, toast: "Saved", transcriptLine: "Me: hello" };

test("working takes priority over the countdown and tutor", () => {
  assert.deepEqual(pillLine({ ...state, voice: "working", voiceLeft: 1 }), {
    kind: "voice", text: "Got it, working it out…",
  });
});

test("listening shows the release hint until the countdown starts", () => {
  assert.deepEqual(pillLine({ ...state, voice: "listening" }), {
    kind: "voice", text: "Listening… let go of right Ctrl+Alt when you are done",
  });
});

test("listening shows the remaining seconds, including zero", () => {
  for (const voiceLeft of [3, 0]) {
    assert.deepEqual(pillLine({ ...state, voice: "listening", voiceLeft }), {
      kind: "voice", text: `Listening… stops by itself in ${voiceLeft} s`,
    });
  }
});

test("the tutor takes priority over a toast and keeps its step and status", () => {
  assert.deepEqual(pillLine(state), { kind: "tutor", tutor });
});

test("a toast takes priority over the transcript", () => {
  assert.deepEqual(pillLine({ ...state, tutor: null }), { kind: "toast", text: "Saved" });
});

test("a missing or empty toast leaves the transcript visible", () => {
  for (const toast of [null, ""]) {
    assert.deepEqual(pillLine({ ...state, tutor: null, toast }), { kind: "transcript", text: "Me: hello" });
  }
});
