// Payloads emitted by Rust (src-tauri/src/hud.rs). Rust owns this state; the webview only renders it.
export type Phase = "pill" | "card" | "quicktype";
export type Mode = "copilot" | "tutor";

export interface Code {
  lang: string;
  text: string;
}

export interface Content {
  question: string | null;
  bullets: string[];
  code: Code | null;
  pending: boolean;
  error: string | null;
}

export interface Line {
  who: "me" | "remote";
  text: string;
  isFinal: boolean;
}

export interface TutorView {
  step: number;
  total: number;
  instruction: string;
  status: string | null;
}

export interface HudState {
  phase: Phase;
  mode: Mode;
  listening: boolean;
  transcriptLine: string;
  lines: Line[];
  content: Content;
  warning: string | null;
  toast: string | null;
  tutor: TutorView | null;
}
