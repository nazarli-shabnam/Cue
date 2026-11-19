import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef } from "react";
import { Card } from "./Card";
import { Pill } from "./Pill";
import { useHud } from "./useHud";

export default function App() {
  const s = useHud();
  const root = useRef<HTMLDivElement>(null);
  const phase = s?.phase;

  // The window is sized to its content so empty transparent area never blocks clicks on the app underneath.
  useEffect(() => {
    const el = root.current;
    if (!el || phase === undefined || phase === "pill") return;
    const report = () => invoke("hud_resize", { height: Math.ceil(el.getBoundingClientRect().height) });
    const ro = new ResizeObserver(report);
    ro.observe(el);
    report();
    return () => ro.disconnect();
  }, [phase]);

  if (!s) return null;
  return <div ref={root}>{s.phase === "pill" ? <Pill s={s} /> : <Card s={s} />}</div>;
}
