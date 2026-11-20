import type { HudState } from "../shared/events";
import { Dot, ModeChip } from "./Chrome";

export function Pill({ s }: { s: HudState }) {
  return (
    <div className="cue-in flex h-11 items-center gap-3 rounded-full border border-white/10 bg-[rgba(14,14,20,0.88)] px-4">
      <Dot listening={s.listening} />
      {s.tutor ? (
        <span className="min-w-0 flex-1 truncate text-[13px] text-white/90">
          <span className="mr-2 text-white/50">
            {s.tutor.step}/{s.tutor.total}
          </span>
          {s.tutor.instruction}
          {s.tutor.status && <span className="ml-2 text-amber-300">{s.tutor.status}</span>}
        </span>
      ) : s.toast ? (
        <span className="min-w-0 flex-1 truncate text-[13px] text-emerald-300">{s.toast}</span>
      ) : (
        <span className="min-w-0 flex-1 truncate text-[13px] text-white/80">{s.transcriptLine}</span>
      )}
      {s.warning && (
        <span title={s.warning} className="shrink-0 text-[13px] font-semibold text-amber-300">
          !
        </span>
      )}
      <ModeChip mode={s.mode} />
    </div>
  );
}
