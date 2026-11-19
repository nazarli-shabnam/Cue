import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { HudState } from "../shared/events";

/** Latest HUD state from Rust (initial fetch + live `hud-state` events). */
export function useHud(): HudState | null {
  const [state, setState] = useState<HudState | null>(null);
  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    listen<HudState>("hud-state", (e) => setState(e.payload)).then((fn) => (alive ? (unlisten = fn) : fn()));
    // an event that arrived first is newer than the initial fetch, so never overwrite it
    invoke<HudState>("hud_get").then((v) => setState((prev) => prev ?? v));
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);
  return state;
}
