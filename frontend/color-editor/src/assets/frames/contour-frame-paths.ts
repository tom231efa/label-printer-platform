/**
 * Pure millimeter-space contour page-frame path generators for circular and elliptical
 * die-cut labels (`contour: "round" | "oval"`).
 *
 * Every path stays mathematically inside the ellipse inscribed in `[0, w] x [0, h]`:
 * - Concentric ellipse rings use exact outer `(rx, ry)` and inner `(rx - t, ry - t)` arcs.
 * - Dots and scallop disks clamp their radius to the ellipse's minimum osculating radius
 *   `min(rx^2 / ry, ry^2 / rx)` and inset along the inward normal, guaranteeing zero points
 *   escape the outer ellipse at any aspect ratio.
 * - Curved dashes trace sampled chords between outer `(rx, ry)` and inner `(rx - t, ry - t)`,
 *   so convexity keeps every polygon vertex and edge strictly inside the outer ellipse.
 */
import { num } from "../path-kit.ts";
import type { VectorPath } from "../types.ts";

const SAMPLES = 720;
const TAU = Math.PI * 2;

interface ArcTable {
  readonly rx: number;
  readonly ry: number;
  readonly cx: number;
  readonly cy: number;
  readonly cumLen: readonly number[];
  readonly totalLen: number;
  readonly minOsculatingRadius: number;
}

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

function fillPath(slot: "primary" | "secondary", d: string, evenodd = false): VectorPath {
  return evenodd
    ? { d, fill: { slot }, stroke: null, fillRule: "evenodd" }
    : { d, fill: { slot }, stroke: null };
}

/**
 * Sub-pixel anti-alias safety inset (mm) keeping rasterized circular/elliptical frame
 * edges strictly inside the die-cut `RoundMask::allows` boundary at 180–600 DPI even when
 * document margins and `inset_mm` are both `0`.
 */
const RASTER_EDGE_PAD_MM = 0.12;

function buildEllipseArcTable(w: number, h: number): ArcTable {
  const cx = w / 2;
  const cy = h / 2;
  const edgePad = Math.min(RASTER_EDGE_PAD_MM, Math.min(w, h) * 0.02);
  const rx = Math.max(0.05, cx - edgePad);
  const ry = Math.max(0.05, cy - edgePad);
  const cumLen = new Array<number>(SAMPLES + 1);
  cumLen[0] = 0;
  let px = cx + rx;
  let py = cy;
  let total = 0;
  for (let i = 1; i <= SAMPLES; i++) {
    const theta = (i / SAMPLES) * TAU;
    const x = cx + rx * Math.cos(theta);
    const y = cy + ry * Math.sin(theta);
    total += Math.hypot(x - px, y - py);
    cumLen[i] = total;
    px = x;
    py = y;
  }
  const minOsculatingRadius = Math.min((rx * rx) / ry, (ry * ry) / rx);
  return { rx, ry, cx, cy, cumLen, totalLen: total, minOsculatingRadius };
}

function angleAtArcLength(table: ArcTable, sRaw: number): number {
  const total = table.totalLen;
  if (total <= 0) return 0;
  let s = sRaw % total;
  if (s < 0) s += total;
  let lo = 0;
  let hi = SAMPLES;
  while (lo + 1 < hi) {
    const mid = (lo + hi) >> 1;
    if ((table.cumLen[mid] ?? 0) <= s) lo = mid;
    else hi = mid;
  }
  const s0 = table.cumLen[lo] ?? 0;
  const s1 = table.cumLen[hi] ?? total;
  const frac = s1 > s0 ? (s - s0) / (s1 - s0) : 0;
  return ((lo + frac) / SAMPLES) * TAU;
}

function ellipsePointAndInwardNormal(
  table: ArcTable,
  theta: number,
): { readonly x: number; readonly y: number; readonly nx: number; readonly ny: number } {
  const c = Math.cos(theta);
  const s = Math.sin(theta);
  const x = table.cx + table.rx * c;
  const y = table.cy + table.ry * s;
  // Outward normal is proportional to (ry * cos(theta), rx * sin(theta))
  const ox = table.ry * c;
  const oy = table.rx * s;
  const len = Math.hypot(ox, oy) || 1;
  return { x, y, nx: -ox / len, ny: -oy / len };
}

/**
 * Builds a closed ellipse using 4 quarter-arcs (`large-arc-flag = 0`) instead of two 180° arcs.
 * Avoids SVG's `sqrt(2 * r * delta)` rounding-error amplification on half-circle arcs that can
 * otherwise shift arc centers perpendicularly by >1 px when `cx ± rx` and `rx` round separately.
 */
function ellipseLoop(cx: number, cy: number, rx: number, ry: number, reverse = false): string {
  if (rx <= 0 || ry <= 0) return "";
  const rxS = num(rx);
  const ryS = num(ry);
  const cxS = num(cx);
  const cyS = num(cy);
  const xPos = num(cx + rx);
  const xNeg = num(cx - rx);
  const yPos = num(cy + ry);
  const yNeg = num(cy - ry);
  if (reverse) {
    return (
      `M${xPos} ${cyS}` +
      `A${rxS} ${ryS} 0 0 0 ${cxS} ${yNeg}` +
      `A${rxS} ${ryS} 0 0 0 ${xNeg} ${cyS}` +
      `A${rxS} ${ryS} 0 0 0 ${cxS} ${yPos}` +
      `A${rxS} ${ryS} 0 0 0 ${xPos} ${cyS}Z`
    );
  }
  return (
    `M${xPos} ${cyS}` +
    `A${rxS} ${ryS} 0 0 1 ${cxS} ${yPos}` +
    `A${rxS} ${ryS} 0 0 1 ${xNeg} ${cyS}` +
    `A${rxS} ${ryS} 0 0 1 ${cxS} ${yNeg}` +
    `A${rxS} ${ryS} 0 0 1 ${xPos} ${cyS}Z`
  );
}

/** Closed elliptical ring of thickness `t` drawn strictly inward from `(rx, ry)`. */
function ellipseRing(cx: number, cy: number, rx: number, ry: number, t: number): string {
  if (rx <= 0 || ry <= 0 || t <= 0) return "";
  const outer = ellipseLoop(cx, cy, rx, ry, false);
  const irx = rx - t;
  const iry = ry - t;
  if (irx <= 0.02 || iry <= 0.02) return outer;
  return outer + ellipseLoop(cx, cy, irx, iry, true);
}

/** Curved dash ribbon between arc lengths `[s0, s1]` on `(rx, ry)` with inward thickness `t`. */
function curvedDashRibbon(
  table: ArcTable,
  s0: number,
  s1: number,
  t: number,
  outerInset = 0,
): string {
  const orx = table.rx - outerInset;
  const ory = table.ry - outerInset;
  if (orx <= 0.05 || ory <= 0.05 || t <= 0) return "";
  const irx = Math.max(0.02, orx - t);
  const iry = Math.max(0.02, ory - t);
  const span = Math.max(0, s1 - s0);
  if (span <= 1e-4) return "";
  const segs = Math.max(4, Math.ceil(span / 0.35));
  const outerPts: string[] = [];
  const innerPts: string[] = [];
  for (let i = 0; i <= segs; i++) {
    const theta = angleAtArcLength(table, s0 + (span * i) / segs);
    const c = Math.cos(theta);
    const s = Math.sin(theta);
    outerPts.push(`${num(table.cx + orx * c)} ${num(table.cy + ory * s)}`);
    innerPts.push(`${num(table.cx + irx * c)} ${num(table.cy + iry * s)}`);
  }
  innerPts.reverse();
  return `M${outerPts.join("L")}L${innerPts.join("L")}Z`;
}

function buildDottedPaths(
  table: ArcTable,
  dotR: number,
  pitch: number,
  accentR: number | null,
): VectorPath[] {
  const maxSafeR = Math.min(table.minOsculatingRadius * 0.96, Math.min(table.rx, table.ry) * 0.45);
  const r = clamp(dotR, 0.08, maxSafeR);
  const rAccent = accentR !== null ? clamp(accentR, r, maxSafeR) : null;
  const effectivePitch = Math.max(r * 2.6, pitch);

  if (rAccent !== null) {
    const quarterCount = Math.max(2, Math.round(table.totalLen / effectivePitch / 4));
    const count = quarterCount * 4;
    const step = table.totalLen / count;
    let primaryD = "";
    let secondaryD = "";
    for (let i = 0; i < count; i++) {
      const theta = angleAtArcLength(table, i * step);
      const isCardinal = i % quarterCount === 0;
      const rad = isCardinal ? rAccent : r;
      const pt = ellipsePointAndInwardNormal(table, theta);
      const d = ellipseLoop(pt.x + pt.nx * rad, pt.y + pt.ny * rad, rad, rad);
      if (isCardinal) secondaryD += d;
      else primaryD += d;
    }
    const out: VectorPath[] = [];
    if (secondaryD) out.push(fillPath("secondary", secondaryD));
    if (primaryD) out.push(fillPath("primary", primaryD));
    return out;
  }

  const count = Math.max(6, Math.round(table.totalLen / effectivePitch));
  const step = table.totalLen / count;
  let d = "";
  for (let i = 0; i < count; i++) {
    const theta = angleAtArcLength(table, i * step);
    const pt = ellipsePointAndInwardNormal(table, theta);
    d += ellipseLoop(pt.x + pt.nx * r, pt.y + pt.ny * r, r, r);
  }
  return d ? [fillPath("primary", d)] : [];
}

function buildDashedPaths(
  table: ArcTable,
  thickness: number,
  dashLen: number,
  gapLen: number,
  twoTone: boolean,
  outerInset = 0,
): VectorPath[] {
  const pitch = Math.max(thickness * 2, dashLen + gapLen);
  const rawCount = Math.max(6, Math.round(table.totalLen / pitch));
  const count = twoTone ? Math.max(8, Math.round(rawCount / 4) * 4) : rawCount;
  const step = table.totalLen / count;
  const duty = clamp(dashLen / Math.max(1e-4, dashLen + gapLen), 0.35, 0.72);
  const actualDash = step * duty;

  if (twoTone) {
    const quarter = count / 4;
    let primaryD = "";
    let secondaryD = "";
    for (let i = 0; i < count; i++) {
      const center = i * step;
      const seg = curvedDashRibbon(
        table,
        center - actualDash / 2,
        center + actualDash / 2,
        thickness,
        outerInset,
      );
      if (i % quarter === 0) secondaryD += seg;
      else primaryD += seg;
    }
    const out: VectorPath[] = [];
    if (secondaryD) out.push(fillPath("secondary", secondaryD));
    if (primaryD) out.push(fillPath("primary", primaryD));
    return out;
  }

  let d = "";
  for (let i = 0; i < count; i++) {
    const center = i * step;
    d += curvedDashRibbon(
      table,
      center - actualDash / 2,
      center + actualDash / 2,
      thickness,
      outerInset,
    );
  }
  return d ? [fillPath("primary", d)] : [];
}

/**
 * Renders a contour-capable monochrome frame (`single`, `double`, `bold_thin`, `dashed`,
 * `dotted`, `scallop`) along the ellipse inscribed in `[0, widthMm] x [0, heightMm]`.
 * Returns `null` if `styleId` is not contour-capable.
 */
export function renderContourMonoFramePaths(
  styleId: string,
  widthMm: number,
  heightMm: number,
  strokeMm: number,
  cornerMm: number,
): readonly VectorPath[] | null {
  const minSide = Math.min(widthMm, heightMm);
  if (!(Number.isFinite(minSide) && minSide > 0)) return [];
  const table = buildEllipseArcTable(widthMm, heightMm);
  const t = clamp(strokeMm, Math.min(0.1, minSide / 16), minSide / 8);
  const c = Math.max(t, cornerMm);

  switch (styleId) {
    case "single":
      return [fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, t), true)];
    case "double": {
      const g = 2 * t;
      const out = [
        fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, t), true),
      ];
      if (table.rx - g > t && table.ry - g > t) {
        out.push(
          fillPath("primary", ellipseRing(table.cx, table.cy, table.rx - g, table.ry - g, t), true),
        );
      }
      return out;
    }
    case "bold_thin": {
      const outerT = Math.min(2 * t, minSide / 6);
      const g = outerT + t;
      const out = [
        fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, outerT), true),
      ];
      if (table.rx - g > t && table.ry - g > t) {
        out.push(
          fillPath("primary", ellipseRing(table.cx, table.cy, table.rx - g, table.ry - g, t), true),
        );
      }
      return out;
    }
    case "dashed": {
      const dashLen = Math.max(2 * t, c * 0.65);
      const gapLen = Math.max(1.2 * t, dashLen * 0.75);
      return buildDashedPaths(table, t, dashLen, gapLen, false);
    }
    case "dotted": {
      const dotR = Math.max(0.12, t);
      const pitch = Math.max(3 * dotR, c);
      return buildDottedPaths(table, dotR, pitch, null);
    }
    case "scallop": {
      const maxBump = Math.min(
        minSide / 6,
        table.minOsculatingRadius * 0.94,
        Math.min(table.rx, table.ry) * 0.35,
      );
      const bumpR = clamp(c / 2, t, Math.max(t, maxBump));
      const count = Math.max(8, Math.round(table.totalLen / (2.15 * bumpR)));
      const step = table.totalLen / count;
      const q = Math.min(bumpR, step * 0.46, table.minOsculatingRadius * 0.94);
      let bumpsD = "";
      for (let i = 0; i < count; i++) {
        const theta = angleAtArcLength(table, (i + 0.5) * step);
        const pt = ellipsePointAndInwardNormal(table, theta);
        bumpsD += ellipseLoop(pt.x + pt.nx * q, pt.y + pt.ny * q, q, q);
      }
      const out: VectorPath[] = [];
      if (table.rx - q > t && table.ry - q > t) {
        out.push(
          fillPath("primary", ellipseRing(table.cx, table.cy, table.rx - q, table.ry - q, t), true),
        );
      }
      if (bumpsD) out.push(fillPath("primary", bumpsD));
      return out;
    }
    default:
      return null;
  }
}

/**
 * Renders a contour-capable two-tone colour/bicolour frame (`frame-line`, `frame-double`,
 * `frame-bold-thin`, `frame-dashed`, `frame-dotted`, `frame-stitch`) along the ellipse
 * inscribed in `[0, w] x [0, h]`. Returns `null` if `recipeName` is not contour-capable.
 */
export function renderContourColorFramePaths(
  recipeName: string,
  w: number,
  h: number,
  k: number,
  m: number,
): readonly VectorPath[] | null {
  const minSide = Math.min(w, h);
  if (!(Number.isFinite(minSide) && minSide > 0)) return [];
  const table = buildEllipseArcTable(w, h);

  switch (recipeName) {
    case "line":
      return [
        fillPath(
          "primary",
          ellipseRing(table.cx, table.cy, table.rx, table.ry, 0.35 * m * k),
          true,
        ),
      ];
    case "double": {
      const t = 0.3 * m * k;
      const g = t + 0.45 * k;
      const out = [
        fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, t), true),
      ];
      if (table.rx - g > t && table.ry - g > t) {
        out.push(
          fillPath(
            "secondary",
            ellipseRing(table.cx, table.cy, table.rx - g, table.ry - g, t),
            true,
          ),
        );
      }
      return out;
    }
    case "bold-thin": {
      const outer = 0.7 * m * k;
      const inner = 0.22 * m * k;
      const g = outer + 0.35 * k;
      const out = [
        fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, outer), true),
      ];
      if (table.rx - g > inner && table.ry - g > inner) {
        out.push(
          fillPath(
            "secondary",
            ellipseRing(table.cx, table.cy, table.rx - g, table.ry - g, inner),
            true,
          ),
        );
      }
      return out;
    }
    case "dashed":
      return buildDashedPaths(table, 0.35 * m * k, 1.0 * k, 0.7 * k, true);
    case "dotted": {
      const rc = 0.55 * k;
      const rd = 0.28 * k * Math.min(1.9, m);
      return buildDottedPaths(table, rd, 1.3 * k, rc);
    }
    case "stitch": {
      const outerT = 0.45 * m * k;
      const stitchInset = 1.05 * k;
      const stitchT = 0.2 * m * k;
      const out: VectorPath[] = [
        fillPath("primary", ellipseRing(table.cx, table.cy, table.rx, table.ry, outerT), true),
      ];
      if (table.rx - stitchInset > stitchT && table.ry - stitchInset > stitchT) {
        const innerStitches = buildDashedPaths(
          table,
          stitchT,
          0.7 * k,
          0.5 * k,
          false,
          stitchInset,
        ).map((p) => fillPath("secondary", p.d, p.fillRule === "evenodd"));
        out.push(...innerStitches);
      }
      return out;
    }
    default:
      return null;
  }
}
