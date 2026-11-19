import type { HudState } from "../shared/events";

export function Dot({ listening }: { listening: boolean }) {
  return (
    <span
      className={`h-2 w-2 shrink-0 rounded-full ${listening ? "cue-pulse bg-emerald-400" : "bg-white/30"}`}
      aria-label={listening ? "listening" : "not listening"}
    />
  );
}

export function ModeChip({ mode }: { mode: HudState["mode"] }) {
  const tutor = mode === "tutor";
  return (
    <span
      className={`shrink-0 rounded-full px-2 py-0.5 text-[11px] font-medium ${
        tutor ? "bg-amber-400/20 text-amber-200" : "bg-indigo-400/20 text-indigo-200"
      }`}
    >
      {tutor ? "Tutor" : "Copilot"}
    </span>
  );
}
