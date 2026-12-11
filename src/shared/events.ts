// Payloads emitted by Rust (src-tauri/src/hud.rs). Rust owns this state; the webview only renders it.
export type Phase = "pill" | "card" | "quicktype" | "settings";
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
  errorAction: "settings" | null;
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
  /** The step could not be found on screen: offer to plan the rest again. */
  replan: boolean;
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
  companion: boolean;
}

/** Settings panel data (Rust `llm_get`). The API key itself never reaches the webview. */
export interface PresetView {
  id: string;
  label: string;
  needsKey: boolean;
  defaultModel: string;
}

export interface LlmView {
  provider: string;
  model: string;
  defaultModel: string;
  baseUrl: string;
  hasKey: boolean;
  needsKey: boolean;
  presets: PresetView[];
}
