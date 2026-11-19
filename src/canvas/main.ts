import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// All values crossing the Rust/JS boundary are PHYSICAL pixels in virtual-desktop space.
// css = (physical - monitorOrigin) / devicePixelRatio
const q = new URLSearchParams(location.search);
const originX = Number(q.get("ox") ?? 0);
const originY = Number(q.get("oy") ?? 0);
const svg = document.getElementById("svg") as unknown as SVGSVGElement;
const NS = "http://www.w3.org/2000/svg";

type Marker = { x: number; y: number; w: number; h: number; step: number };

function el(name: string, attrs: Record<string, string>): SVGElement {
  const e = document.createElementNS(NS, name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
}

/** CSS-pixel box of the marker on this monitor, or null when it lies on another monitor. */
function box(t: Marker) {
  const dpr = window.devicePixelRatio;
  const x = (t.x - originX) / dpr;
  const y = (t.y - originY) / dpr;
  const w = t.w / dpr;
  const h = t.h / dpr;
  const onScreen = x + w > 0 && y + h > 0 && x < window.innerWidth && y < window.innerHeight;
  return onScreen ? { x, y, w, h, sw: 4 / dpr } : null;
}

function draw(t: Marker, color = "#ff00ff") {
  const b = box(t);
  if (!b) return svg.replaceChildren();
  const ring = el("rect", {
    x: String(b.x + b.sw / 2),
    y: String(b.y + b.sw / 2),
    width: String(b.w - b.sw),
    height: String(b.h - b.sw),
    rx: String(4 / window.devicePixelRatio),
    fill: "none",
    stroke: color,
    "stroke-width": String(b.sw),
    style: `filter: drop-shadow(0 0 6px ${color})`,
  });
  const r = 11;
  const cx = Math.max(r, b.x);
  const cy = Math.max(r, b.y - r - 2);
  const badge = el("circle", { cx: String(cx), cy: String(cy), r: String(r), fill: color });
  const label = el("text", {
    x: String(cx),
    y: String(cy + 4),
    "text-anchor": "middle",
    "font-size": "12",
    "font-family": "Segoe UI, sans-serif",
    "font-weight": "700",
    fill: "#fff",
  });
  label.textContent = String(t.step);
  svg.replaceChildren(ring, badge, label);
}

let flashTimer: number | undefined;

await listen<Marker>("render-target", (e) => {
  clearTimeout(flashTimer);
  draw(e.payload);
});
await listen("clear-target", () => {
  clearTimeout(flashTimer);
  svg.replaceChildren();
});
await listen<Marker>("step-verified", (e) => {
  draw(e.payload, "#22c55e");
  flashTimer = window.setTimeout(() => svg.replaceChildren(), 250);
});
// Listeners are in place: ask Rust for the current ring (this window may have been created after it was sent).
void invoke("canvas_ready");
