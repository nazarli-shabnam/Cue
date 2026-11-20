import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef } from "react";
import type { HudState } from "../shared/events";
import { Dot, ModeChip } from "./Chrome";
import { CodeBlock } from "./CodeBlock";

const SCROLL_STEP = 110;

export function Card({ s }: { s: HudState }) {
  const body = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const { question, bullets, code, pending, error } = s.content;
  const typing = s.phase === "quicktype";

  // Scrolling is hotkey-driven (the HUD is never focused or clicked in read-only mode).
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    listen<number>("hud-scroll", (e) =>
      body.current?.scrollBy({ top: e.payload * SCROLL_STEP, behavior: "smooth" }),
    ).then((fn) => (alive ? (unlisten = fn) : fn()));
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (typing) input.current?.focus();
  }, [typing]);

  return (
    <div className="cue-in flex max-h-[340px] flex-col rounded-2xl border border-white/10 bg-[rgba(14,14,20,0.93)]">
      <div className="flex shrink-0 items-center gap-3 px-4 pb-1 pt-3">
        <Dot listening={s.listening} />
        <ModeChip mode={s.mode} />
        <span className="flex-1" />
        {s.toast && <span className="text-[11px] text-emerald-300">{s.toast}</span>}
      </div>

      {/* bottom edge fades so cut-off content reads as "scrollable" (scroll with the hotkeys) */}
      <div
        ref={body}
        className="no-scrollbar min-h-0 flex-1 overflow-y-auto px-4 pb-5 [mask-image:linear-gradient(to_bottom,black_calc(100%-22px),transparent)]"
      >
        {s.warning && <p className="mb-2 text-[11px] text-amber-300">{s.warning}</p>}

        {s.lines.length > 0 && (
          <div className="mb-2 space-y-0.5 text-[12px] leading-snug">
            {s.lines.slice(-4).map((l, i) => (
              <p key={i} className={l.isFinal ? "text-white/70" : "text-white/45"}>
                <span className={l.who === "me" ? "text-indigo-300" : "text-emerald-300"}>
                  {l.who === "me" ? "Me" : "Remote"}
                </span>{" "}
                {l.text}
              </p>
            ))}
          </div>
        )}

        {typing && (
          <input
            ref={input}
            className="mb-2 w-full rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-[13px] text-white outline-none placeholder:text-white/35 focus:border-indigo-300/60"
            placeholder="Type a question · Enter to ask · Esc to cancel"
            onKeyDown={(e) => {
              if (e.key === "Enter") invoke("hud_quick_submit", { text: e.currentTarget.value });
              else if (e.key === "Escape") invoke("hud_quick_cancel");
            }}
          />
        )}

        {question && <p className="mb-2 text-[12px] leading-snug text-white/50">{question}</p>}

        {bullets.length > 0 && (
          <ul className="m-0 mb-2 list-disc space-y-1 pl-4 text-[14px] leading-snug text-white/95">
            {bullets.map((b, i) => (
              <li key={i}>{b}</li>
            ))}
          </ul>
        )}

        {code && <CodeBlock code={code} />}

        {pending && bullets.length === 0 && !code && <p className="text-[13px] text-white/45">Thinking…</p>}
        {error && <p className="mt-1 text-[12px] text-amber-300">{error}</p>}

        {!question && !typing && <p className="text-[13px] text-white/45">Waiting for a question…</p>}
      </div>
    </div>
  );
}
