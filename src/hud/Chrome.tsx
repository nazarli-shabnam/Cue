import { invoke } from "@tauri-apps/api/core";
import type { ReactNode } from "react";
import type { HudState } from "../shared/events";

/** Everything the HUD buttons can do goes through one Rust command (see ctl::hud_action). */
export function act(name: string) {
  void invoke("hud_action", { name });
}

/** Quiet until hovered. Never takes keyboard focus, so clicking it cannot pull focus from the user's app. */
export function IconButton({ label, onClick, children }: { label: string; onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={label}
      title={label}
      onMouseDown={(e) => e.preventDefault()}
      onClick={onClick}
      className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-white/35 transition-colors hover:bg-white/10 hover:text-white"
    >
      {children}
    </button>
  );
}

const svg = { width: 14, height: 14, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor", strokeWidth: 1.5, strokeLinecap: "round", strokeLinejoin: "round" } as const;

export const Icons = {
  ask: (
    <svg {...svg}>
      <path d="M2.5 3.5h11v7h-6l-3 2.5v-2.5h-2z" />
    </svg>
  ),
  settings: (
    <svg {...svg}>
      <path d="M2 4h4M10 4h4M2 8h8M13 8h1M2 12h2M8 12h6" />
      <circle cx="8" cy="4" r="1.6" />
      <circle cx="11.5" cy="8" r="1.6" />
      <circle cx="6" cy="12" r="1.6" />
    </svg>
  ),
  copy: (
    <svg {...svg}>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M10.5 5.5v-2a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2" />
    </svg>
  ),
  collapse: (
    <svg {...svg}>
      <path d="M4 10l4-4 4 4" />
    </svg>
  ),
  expand: (
    <svg {...svg}>
      <path d="M4 6l4 4 4-4" />
    </svg>
  ),
  back: (
    <svg {...svg}>
      <path d="M10 3L5 8l5 5" />
    </svg>
  ),
  skip: (
    <svg {...svg}>
      <path d="M6 3l5 5-5 5" />
    </svg>
  ),
  stop: (
    <svg {...svg}>
      <rect x="4" y="4" width="8" height="8" rx="1" />
    </svg>
  ),
  close: (
    <svg {...svg}>
      <path d="M4 4l8 8M12 4l-8 8" />
    </svg>
  ),
};

/** The listening dot doubles as the start/stop button. */
export function ListenButton({ listening }: { listening: boolean }) {
  const label = listening ? "Stop listening" : "Start listening";
  return (
    <IconButton label={label} onClick={() => act("listen")}>
      <span className={`h-2.5 w-2.5 rounded-full ${listening ? "cue-pulse bg-emerald-400" : "bg-white/45"}`} />
    </IconButton>
  );
}

/** Copilot / Tutor; click to switch. */
export function ModeChip({ mode }: { mode: HudState["mode"] }) {
  const tutor = mode === "tutor";
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-label={tutor ? "Switch to Copilot" : "Switch to Tutor"}
      title={tutor ? "Switch to Copilot" : "Switch to Tutor"}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => act("mode")}
      className={`shrink-0 rounded-full px-2 py-0.5 text-[11px] font-medium transition-opacity hover:opacity-100 ${
        tutor ? "bg-amber-400/20 text-amber-200" : "bg-indigo-400/20 text-indigo-200"
      } opacity-80`}
    >
      {tutor ? "Tutor" : "Copilot"}
    </button>
  );
}
