import type { HudState, TutorView } from "../shared/events";

type PillState = Pick<HudState, "voice" | "voiceLeft" | "tutor" | "toast" | "transcriptLine">;
type PillLine = { kind: "voice" | "toast" | "transcript"; text: string } | { kind: "tutor"; tutor: TutorView };

export function pillLine(s: PillState): PillLine {
  if (s.voice === "working") return { kind: "voice", text: "Got it, working it out…" };
  if (s.voice === "listening") {
    return {
      kind: "voice",
      text: s.voiceLeft !== null
        ? `Listening… stops by itself in ${s.voiceLeft} s`
        : "Listening… let go of right Ctrl+Alt when you are done",
    };
  }
  if (s.tutor) return { kind: "tutor", tutor: s.tutor };
  if (s.toast) return { kind: "toast", text: s.toast };
  return { kind: "transcript", text: s.transcriptLine };
}
