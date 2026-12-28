import type { HudState } from "../shared/events";
import { pillLine } from "./pill-line";
import { act, IconButton, Icons, ListenButton } from "./Chrome";

export function Pill({ s }: { s: HudState }) {
  const line = pillLine(s);
  return (
    <div className="cue-in flex h-11 items-center gap-1 rounded-full border border-white/10 bg-[rgba(14,14,20,0.88)] pl-2 pr-3">
      <ListenButton listening={s.listening} />
      {line.kind === "voice" ? (
        <span className="min-w-0 flex-1 truncate px-1 text-[13px] text-indigo-200">
          {line.text}
        </span>
      ) : line.kind === "tutor" ? (
        <span className="min-w-0 flex-1 truncate px-1 text-[13px] text-white/90">
          <span className="mr-2 text-white/50">
            {line.tutor.step}/{line.tutor.total}
          </span>
          {line.tutor.instruction}
          {line.tutor.status && <span className="ml-2 text-amber-300">{line.tutor.status}</span>}
        </span>
      ) : line.kind === "toast" ? (
        <span className="min-w-0 flex-1 truncate px-1 text-[13px] text-emerald-300">{line.text}</span>
      ) : (
        <span className="min-w-0 flex-1 truncate px-1 text-[13px] text-white/80">{line.text}</span>
      )}
      {s.warning && (
        <span title={s.warning} className="shrink-0 px-1 text-[13px] font-semibold text-amber-300">
          !
        </span>
      )}
      {s.tutor ? (
        <>
          {s.tutor.replan && (
            <button
              type="button"
              tabIndex={-1}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => act("tutor_replan")}
              className="shrink-0 rounded-md bg-white/10 px-2 py-0.5 text-[12px] text-white/90 hover:bg-white/20"
            >
              Re-plan
            </button>
          )}
          <IconButton label="Previous step" onClick={() => act("tutor_back")}>
            {Icons.back}
          </IconButton>
          <IconButton label="Skip step" onClick={() => act("tutor_next")}>
            {Icons.skip}
          </IconButton>
          <IconButton label="Stop tutorial" onClick={() => act("tutor_stop")}>
            {Icons.stop}
          </IconButton>
        </>
      ) : (
        <>
          <IconButton label="Ask a question" onClick={() => act("ask")}>
            {Icons.ask}
          </IconButton>
          <IconButton label="Show answer" onClick={() => act("expand")}>
            {Icons.expand}
          </IconButton>
        </>
      )}
      <IconButton label="Settings" onClick={() => act("settings")}>
        {Icons.settings}
      </IconButton>
    </div>
  );
}
