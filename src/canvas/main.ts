import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { COLORS, createCueCursor, type CueState } from "../companion/cue-cursor";
import { bubbleSpot, clamp, cornerRadius, easeInOutCubic, isSmall, perimeterPoint, type Box } from "./geometry";

// All values crossing the Rust/JS boundary are PHYSICAL pixels in virtual-desktop space.
// css = (physical - monitorOrigin) / devicePixelRatio
// The canvas is click-through, so it never sees the mouse: Rust sends the cursor (`companion-cursor`) and the tutorial
// target (`render-target`). The guide is the same comet as everywhere else (`../companion/cue-cursor`): it rests beside
// the cursor, flies to a target, traces a large control's border or hovers over a small one, and returns to the cursor
// when the step is cleared. This file decides where it goes; the comet smooths and draws itself.
const q = new URLSearchParams(location.search);
const originX = Number(q.get("ox") ?? 0);
const originY = Number(q.get("oy") ?? 0);
const $ = <T extends Element>(id: string) => document.getElementById(id) as unknown as T;
const outline = $<SVGRectElement>("outline");
const halo = $<SVGRectElement>("halo");
const cue = createCueCursor();
cue.setOrigin({ x: originX, y: originY });
const bubble = $<HTMLDivElement>("bubble");

interface Marker {
  x: number;
  y: number;
  w: number;
  h: number;
  step: number;
  total: number;
  instruction: string;
}
type Mode = "rest" | "fly" | "trace" | "hold";
interface Pt {
  x: number;
  y: number;
}

const FLY_MS = 420;
const TRACE_MS = 700;
const REST_OFFSET = 18; // css px right/below the real cursor, so the guide never covers what is being clicked
let GUIDE: string = COLORS.green; // follows the comet color chosen in Settings
const DONE = "#ffffff"; // a step verified: a white flash, so it differs from the green guide
const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
const dpr = () => window.devicePixelRatio;

let cursor: Pt | null = null; // physical
let guide: Pt | null = null; // physical
let mode: Mode = "rest";
let marker: Marker | null = null;
let from: Pt = { x: 0, y: 0 };
let t0 = 0;
let raf = 0;
let flashUntil = 0;

const boxCss = (m: Marker): Box => ({ x: (m.x - originX) / dpr(), y: (m.y - originY) / dpr(), w: m.w / dpr(), h: m.h / dpr() });
const onScreen = (p: Pt) => p.x >= -20 && p.y >= -20 && p.x <= window.innerWidth + 20 && p.y <= window.innerHeight + 20;
const small = (m: Marker) => isSmall(m.w / dpr(), m.h / dpr());
/** Where the guide parks for a target: the start of the outline (large) or the top-right corner (small), so it never hides the label. */
function anchor(m: Marker): Pt {
  if (small(m)) return { x: m.x + m.w, y: m.y };
  const b = boxCss(m);
  const s = perimeterPoint(b, cornerRadius(b), 0);
  return { x: s.x * dpr() + originX, y: s.y * dpr() + originY };
}
function restSpot(): Pt | null {
  return cursor && { x: cursor.x + REST_OFFSET * dpr(), y: cursor.y + REST_OFFSET * dpr() };
}

function drawOutline(color: string, progress: number) {
  if (!marker || progress <= 0 || small(marker)) {
    outline.style.display = "none";
    return;
  }
  const b = boxCss(marker);
  const sw = 3;
  const r = cornerRadius(b);
  outline.setAttribute("x", String(b.x + sw / 2));
  outline.setAttribute("y", String(b.y + sw / 2));
  outline.setAttribute("width", String(Math.max(0, b.w - sw)));
  outline.setAttribute("height", String(Math.max(0, b.h - sw)));
  outline.setAttribute("rx", String(r));
  outline.setAttribute("stroke", color);
  outline.setAttribute("stroke-width", String(sw));
  outline.setAttribute("stroke-dasharray", "1 1");
  outline.setAttribute("stroke-dashoffset", String(1 - clamp(progress, 0, 1)));
  outline.style.filter = `drop-shadow(0 0 5px ${color})`;
  outline.style.display = "";
}

function drawHoverGlow(color: string, pulse: number) {
  // small controls get a soft halo instead of an outline
  const b = marker && small(marker) ? boxCss(marker) : null;
  const el = halo;
  if (!b) return void (el.style.display = "none");
  const pad = 3 + pulse * 2;
  el.setAttribute("x", String(b.x - pad));
  el.setAttribute("y", String(b.y - pad));
  el.setAttribute("width", String(b.w + 2 * pad));
  el.setAttribute("height", String(b.h + 2 * pad));
  el.setAttribute("rx", String(Math.min(8, (b.h + 2 * pad) / 2)));
  el.setAttribute("fill", color);
  el.setAttribute("fill-opacity", String(0.14 + pulse * 0.1));
  el.setAttribute("stroke", color);
  el.setAttribute("stroke-opacity", "0.55");
  el.setAttribute("stroke-width", "1.5");
  el.style.display = "";
}

let pinned = false;
let lastSpot = "";
/** Put the comet at `p` (physical px, virtual desktop); it is drawn in world css px. Only a changed spot is sent: the comet
 *  stops redrawing (and its breathing pauses) once it has settled, and resending the same spot every frame would keep it awake. */
function drawGuide(p: Pt, bob = 0) {
  const x = p.x / dpr();
  const y = p.y / dpr() + bob;
  const spot = `${x.toFixed(2)},${y.toFixed(2)}`;
  if (pinned && spot === lastSpot) return;
  pinned = true;
  lastSpot = spot;
  cue.moveTo(x, y, "", reduced);
}
/** No step: the comet goes back to following the cursor by itself. */
function releaseGuide() {
  guide = null;
  if (pinned) {
    pinned = false;
    lastSpot = "";
    if (cursor) cue.release();
    else cue.hide(); // nothing to return to: do not leave it at the target (or the desktop corner)
  }
}

function drawBubble(show: boolean) {
  if (!show || !marker) return void (bubble.style.display = "none");
  const b = boxCss(marker);
  if (!onScreen({ x: b.x + b.w / 2, y: b.y + b.h / 2 })) return void (bubble.style.display = "none");
  bubble.replaceChildren();
  const n = document.createElement("b");
  n.textContent = `${marker.step}/${marker.total}`;
  n.style.color = GUIDE; // the step number takes the chosen comet color
  bubble.append(n, document.createTextNode(marker.instruction)); // text nodes only: the instruction may come from a model
  bubble.style.display = "block";
  const spot = bubbleSpot(b, bubble.offsetWidth, bubble.offsetHeight, window.innerWidth, window.innerHeight);
  bubble.style.transform = `translate(${spot.x}px, ${spot.y}px)`;
}

/** One animation frame. Returns true while something still moves. */
function frame(now: number): boolean {
  const verified = now < flashUntil;
  if (!marker) {
    // resting: the comet follows the cursor on its own (`companion-cursor`), so nothing here needs to keep animating
    outline.style.display = "none";
    drawHoverGlow(GUIDE, 0);
    drawBubble(false);
    releaseGuide();
    return false;
  }
  const color = verified ? DONE : GUIDE;
  const to = anchor(marker);
  if (mode === "fly") {
    const k = clamp((now - t0) / FLY_MS, 0, 1);
    const e = easeInOutCubic(k);
    guide = { x: from.x + (to.x - from.x) * e, y: from.y + (to.y - from.y) * e };
    drawGuide(guide, -Math.sin(k * Math.PI) * 14); // a little arc, so it flies rather than slides
    drawOutline(color, 0);
    drawHoverGlow(color, 0);
    drawBubble(false);
    if (k >= 1) {
      mode = small(marker) ? "hold" : "trace";
      t0 = now;
    }
    return true;
  }
  if (mode === "trace") {
    const k = clamp((now - t0) / TRACE_MS, 0, 1);
    const b = boxCss(marker);
    const pt = perimeterPoint(b, cornerRadius(b), k);
    guide = { x: pt.x * dpr() + originX, y: pt.y * dpr() + originY };
    drawOutline(color, k);
    drawGuide(guide);
    drawBubble(true);
    if (k >= 1) mode = "hold";
    return true;
  }
  // hold: the target is lit; the guide waits at its anchor and bobs (small) or breathes (large)
  const pulse = reduced ? 0.5 : (Math.sin(now / 320) + 1) / 2;
  guide = to;
  drawOutline(color, 1);
  drawHoverGlow(color, pulse);
  drawGuide(guide); // the comet breathes on its own: no extra bob
  drawBubble(true);
  return !reduced || verified;
}

function loop(now: number) {
  raf = 0;
  if (frame(now)) raf = requestAnimationFrame(loop);
}
const kick = () => {
  if (!raf) raf = requestAnimationFrame(loop);
};

function setMarker(m: Marker) {
  const sameStep = marker?.step === m.step && marker?.instruction === m.instruction;
  marker = m; // a moved window re-sends the same step with a new rect: follow it without replaying the flight
  if (sameStep && mode !== "fly") return kick();
  from = guide ?? restSpot() ?? anchor(m);
  t0 = performance.now();
  mode = reduced ? "hold" : "fly";
  kick();
}

await listen<Marker>("render-target", (e) => {
  flashUntil = 0;
  setMarker(e.payload);
});
await listen("clear-target", () => {
  marker = null;
  mode = "rest";
  kick();
});
await listen<Marker>("step-verified", () => {
  flashUntil = performance.now() + 450; // green flash; the next step's render-target usually follows at once
  kick();
});
await listen<Pt>("companion-cursor", (e) => {
  cursor = e.payload;
  cue.track(cursor, { x: originX, y: originY });
  if (!marker) kick();
});
// The look (color, size, redraw cap, smoothing) and state (ripples while listening, spinner while thinking) are the ones the
// companion window uses; Rust sends them to every page and resends them when this one reports ready.
await listen<{ color: string; size: number; hz: number; tau: number; state: CueState }>("companion-style", (e) => {
  cue.set({ color: e.payload.color, size: e.payload.size });
  cue.configure(e.payload);
  cue.setState(e.payload.state);
  GUIDE = COLORS[e.payload.color as keyof typeof COLORS] ?? COLORS.green;
  kick();
});
// Listeners are in place: ask Rust for the current ring and cursor (this window may have been created after they were sent).
void invoke("canvas_ready");
