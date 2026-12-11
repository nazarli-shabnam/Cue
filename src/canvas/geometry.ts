// Pure geometry and easing for the cursor companion. Everything here is in one coordinate space (the caller decides which).

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Controls this small are not worth tracing: the guide hovers on them instead. */
export function isSmall(w: number, h: number): boolean {
  return Math.min(w, h) < 24 || w * h < 3600;
}

export const easeInOutCubic = (t: number): number => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);

export const clamp = (v: number, lo: number, hi: number): number => Math.min(hi, Math.max(lo, v));

/** Corner radius used for the traced outline (UI Automation gives only a box, so this is a look, not a measurement). */
export function cornerRadius(b: Box): number {
  return Math.min(6, b.w / 2, b.h / 2);
}

/**
 * Point at fraction `t` (0..1) along the outline of a rounded rectangle, clockwise from the end of the top-left corner.
 * Matches how an SVG `<rect>` is stroked, so the guide can ride the line that is being drawn.
 */
export function perimeterPoint(b: Box, r: number, t: number): { x: number; y: number } {
  const top = b.w - 2 * r;
  const side = b.h - 2 * r;
  const arc = (Math.PI * r) / 2;
  const total = 2 * top + 2 * side + 4 * arc;
  let d = clamp(t, 0, 1) * total;
  const x2 = b.x + b.w;
  const y2 = b.y + b.h;
  const onArc = (cx: number, cy: number, a0: number, len: number) => {
    const a = a0 + (r > 0 ? d / r : 0);
    d -= len;
    return { x: cx + r * Math.cos(a), y: cy + r * Math.sin(a) };
  };
  if (d <= top) return { x: b.x + r + d, y: b.y };
  d -= top;
  if (d <= arc) return onArc(x2 - r, b.y + r, -Math.PI / 2, arc);
  d -= arc;
  if (d <= side) return { x: x2, y: b.y + r + d };
  d -= side;
  if (d <= arc) return onArc(x2 - r, y2 - r, 0, arc);
  d -= arc;
  if (d <= top) return { x: x2 - r - d, y: y2 };
  d -= top;
  if (d <= arc) return onArc(b.x + r, y2 - r, Math.PI / 2, arc);
  d -= arc;
  if (d <= side) return { x: b.x, y: y2 - r - d };
  d -= side;
  return onArc(b.x + r, b.y + r, Math.PI, arc);
}

/** Where the instruction bubble goes: below the target when there is room, else above, kept inside the screen. */
export function bubbleSpot(target: Box, bubbleW: number, bubbleH: number, screenW: number, screenH: number, gap = 14): { x: number; y: number } {
  const below = target.y + target.h + gap;
  const y = below + bubbleH <= screenH ? below : Math.max(0, target.y - gap - bubbleH);
  return { x: clamp(target.x, 8, Math.max(8, screenW - bubbleW - 8)), y };
}
