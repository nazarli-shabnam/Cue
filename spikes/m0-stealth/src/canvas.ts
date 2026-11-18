import { listen } from "@tauri-apps/api/event";

// All values crossing the Rust/JS boundary are PHYSICAL pixels in virtual-desktop space.
// css = (physical - monitorOrigin) / devicePixelRatio
const q = new URLSearchParams(location.search);
const originX = Number(q.get("ox") ?? 0);
const originY = Number(q.get("oy") ?? 0);
const svg = document.getElementById("svg") as unknown as SVGSVGElement;

type Target = { x: number; y: number; w: number; h: number };

function draw(t: Target) {
  const dpr = window.devicePixelRatio;
  const toCss = (v: number, o: number) => (v - o) / dpr;
  const x = toCss(t.x, originX);
  const y = toCss(t.y, originY);
  const w = t.w / dpr;
  const h = t.h / dpr;
  const sw = 4 / dpr; // 4 physical px stroke, drawn inside the box
  const rect = document.createElementNS("http://www.w3.org/2000/svg", "rect");
  const attrs: Record<string, string> = {
    x: String(x + sw / 2),
    y: String(y + sw / 2),
    width: String(w - sw),
    height: String(h - sw),
    fill: "none",
    stroke: "#ff00ff",
    "stroke-width": String(sw),
    "shape-rendering": "crispEdges",
  };
  for (const [k, v] of Object.entries(attrs)) rect.setAttribute(k, v);
  svg.replaceChildren(rect);
}

listen<Target>("render-target", (e) => draw(e.payload));
listen("clear-target", () => svg.replaceChildren());
