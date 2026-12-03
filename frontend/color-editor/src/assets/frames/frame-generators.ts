/**
 * Parametric frames. Every frame is drawn as filled outlines in millimetres inside the framed
 * area, so line weights never depend on the renderer's stroke settings. Corners keep a fixed
 * size; repeated edge motifs keep their own size and only the spacing between them is spread
 * so that a whole number fits each edge. Areas smaller than a frame's `minSideMm` scale the
 * whole design down evenly instead of distorting it.
 */
import { BICOLOR_BLACK, BICOLOR_RED } from "../../model/index.ts";
import {
  arcTo,
  circle,
  clipToRect,
  num,
  type Pt,
  polar,
  poly,
  polygonArea,
  pts,
  rect,
  rrect,
} from "../path-kit.ts";
import type { FrameDef, FrameRenderInput, TwoToneDefaults, VectorPath } from "../types.ts";
import { renderContourColorFramePaths } from "./contour-frame-paths.ts";

export interface FrameLayout {
  /** Size of the fixed corner region at a line weight of 1; nothing in it depends on the area. */
  readonly cornerMm: number;
  /** Shortest side that shows the design at full size; smaller areas scale it down. */
  readonly minSideMm: number;
}

/** Line weight multipliers outside this range are clamped so every frame still fits a 9 mm tape. */
export const FRAME_WEIGHT_RANGE = { min: 0.25, max: 3 } as const;

interface Ctx {
  readonly w: number;
  readonly h: number;
  /** Design scale: 1 at or above the frame's minimum side. */
  readonly k: number;
  /** Line weight multiplier after clamping. */
  readonly m: number;
}

type Draw = (c: Ctx) => VectorPath[];

const BLACK_RED: TwoToneDefaults = { primary: BICOLOR_BLACK, secondary: BICOLOR_RED };

function fill(slot: "primary" | "secondary", d: string, evenodd = false): VectorPath {
  return evenodd
    ? { d, fill: { slot }, stroke: null, fillRule: "evenodd" }
    : { d, fill: { slot }, stroke: null };
}

/** Rounded-rectangle band of thickness `t` drawn inwards from the given outer box. */
function ring(x: number, y: number, w: number, h: number, r: number, t: number): string {
  if (w <= 0 || h <= 0) return "";
  const outer = rrect(x, y, w, h, r);
  if (w - 2 * t <= 0 || h - 2 * t <= 0) return outer;
  return outer + rrect(x + t, y + t, w - 2 * t, h - 2 * t, Math.max(0, r - t));
}

/** Number of motifs and their pitch for a span: the motif keeps its size, the pitch flexes. */
function spread(span: number, pitch: number): { count: number; step: number } {
  const count = Math.max(1, Math.round(span / pitch));
  return { count, step: span / count };
}

/** Evenly spaced dashes of fixed length between `from` and `to`, with gaps at both ends. */
function dashes(from: number, to: number, length: number, gap: number): number[] {
  const span = to - from;
  let count = Math.max(0, Math.round((span - gap) / (length + gap)));
  while (count > 0 && (span - count * length) / (count + 1) < gap * 0.45) count--;
  const realGap = (span - count * length) / (count + 1);
  return Array.from({ length: count }, (_, i) => from + realGap + i * (length + realGap));
}

/** Rectangles along all four edges: `along` positions, `depth` from the edge, size `len x t`. */
function edgeBars(c: Ctx, offset: number, t: number, len: number, gap: number, corner: number) {
  let d = "";
  for (const x of dashes(corner, c.w - corner, len, gap)) {
    d += rect(x, offset, len, t) + rect(x, c.h - offset - t, len, t);
  }
  for (const y of dashes(corner, c.h - corner, len, gap)) {
    d += rect(offset, y, t, len) + rect(c.w - offset - t, y, t, len);
  }
  return d;
}

/** The four corners of an L-shaped bracket of arm `a` and thickness `t`. */
function brackets(c: Ctx, a: number, t: number): string {
  const l = pts(0, 0, a, 0, a, t, t, t, t, a, 0, a);
  const flip = (fx: boolean, fy: boolean): Pt[] =>
    l.map(([x, y]) => [fx ? c.w - x : x, fy ? c.h - y : y] as const);
  return [flip(false, false), flip(true, false), flip(true, true), flip(false, true)]
    .map((p) => poly(p))
    .join("");
}

/** Closed outline whose corners are concave quarter circles of radius `r`, offset by `t`. */
function notchedOutline(c: Ctx, r: number, t: number): string {
  const radius = r + t;
  const beta = (Math.asin(Math.min(1, t / radius)) * 180) / Math.PI;
  const corners: [number, number, number][] = [
    [c.w, 0, 180],
    [c.w, c.h, 270],
    [0, c.h, 360],
    [0, 0, 450],
  ];
  const [x0, y0, a0] = corners[0] as [number, number, number];
  let d = poly([polar(x0, y0, radius, a0 - beta)], false);
  corners.forEach(([x, y, a], i) => {
    d += arcTo(x, y, radius, a - beta, a - 90 + beta);
    const [nx, ny, na] = corners[(i + 1) % 4] as [number, number, number];
    const next = polar(nx, ny, radius, na - beta);
    d += i === 3 ? "Z" : `L${num(next[0])} ${num(next[1])}`;
  });
  return d;
}

/** Outer edge with semicircular bites every `pitch`, first bite centred `corner` from a corner. */
function bittenEdge(c: Ctx, r: number, corner: number, pitch: number): string {
  const along = (len: number) => {
    const { count, step } = spread(len - 2 * corner, pitch);
    return Array.from({ length: count + 1 }, (_, i) => corner + i * step);
  };
  let d = "M0 0";
  for (const x of along(c.w)) d += `L${num(x - r)} 0${arcTo(x, 0, r, 180, 0)}`;
  d += `L${num(c.w)} 0`;
  for (const y of along(c.h)) d += `L${num(c.w)} ${num(y - r)}${arcTo(c.w, y, r, 270, 90)}`;
  d += `L${num(c.w)} ${num(c.h)}`;
  for (const x of along(c.w).reverse())
    d += `L${num(x + r)} ${num(c.h)}${arcTo(x, c.h, r, 0, -180)}`;
  d += `L0 ${num(c.h)}`;
  for (const y of along(c.h).reverse()) d += `L0 ${num(y + r)}${arcTo(0, y, r, 90, -90)}`;
  return `${d}Z`;
}

/** Slanted stripes inside a border band of depth `b`, between fixed corner squares. */
function hazardStripes(c: Ctx, b: number, width: number, pitch: number): string {
  let d = "";
  const keep = (shape: Pt[], x0: number, y0: number, x1: number, y1: number) => {
    const piece = clipToRect(shape, x0, y0, x1, y1);
    if (piece.length >= 3 && Math.abs(polygonArea(piece)) > 1e-9) d += poly(piece);
  };
  const run = (len: number, place: (start: number) => void) => {
    const { count, step } = spread(len - 2 * b, pitch);
    for (let i = -1; i <= count; i++) place(b + i * step + (step - width - b) / 2);
  };
  run(c.w, (x) => {
    keep(pts(x, b, x + width, b, x + width + b, 0, x + b, 0), b, 0, c.w - b, b);
    keep(
      pts(x, c.h, x + width, c.h, x + width + b, c.h - b, x + b, c.h - b),
      b,
      c.h - b,
      c.w - b,
      c.h,
    );
  });
  run(c.h, (y) => {
    keep(pts(0, y + b, 0, y + b + width, b, y + width, b, y), 0, b, b, c.h - b);
    keep(
      pts(c.w - b, y + b, c.w - b, y + b + width, c.w, y + width, c.w, y),
      c.w - b,
      b,
      c.w,
      c.h - b,
    );
  });
  return d;
}

/** Ring-sector band of an arc: radius `r` with half thickness `half`. */
function arcBand(cx: number, cy: number, r: number, half: number, a0: number, a1: number): string {
  const start = polar(cx, cy, r + half, a0);
  const inner = polar(cx, cy, r - half, a1);
  return (
    `${poly([start], false)}${arcTo(cx, cy, r + half, a0, a1)}` +
    `L${num(inner[0])} ${num(inner[1])}${arcTo(cx, cy, r - half, a1, a0)}Z`
  );
}

function stitches(c: Ctx, inset: number, radius: number, t: number, len: number, gap: number) {
  const cr = inset + radius;
  let d = "";
  const centres: [number, number, number][] = [
    [cr, cr, 180],
    [c.w - cr, cr, 270],
    [c.w - cr, c.h - cr, 0],
    [cr, c.h - cr, 90],
  ];
  for (const [x, y, a] of centres) d += arcBand(x, y, radius, t / 2, a + 20, a + 70);
  return d + edgeBars(c, inset - t / 2, t, len, gap, cr);
}

interface Recipe {
  readonly name: string;
  readonly layout: FrameLayout;
  readonly draw: Draw;
  readonly defaults: TwoToneDefaults;
  readonly bicolorDefaults?: TwoToneDefaults;
}

const RECIPES: readonly Recipe[] = [
  {
    name: "line",
    layout: { cornerMm: 0.35, minSideMm: 2 },
    draw: (c) => [fill("primary", ring(0, 0, c.w, c.h, 0, 0.35 * c.m * c.k), true)],
    defaults: { primary: "#2B2F36", secondary: "#E05A4F" },
  },
  {
    name: "double",
    layout: { cornerMm: 1.05, minSideMm: 4 },
    draw: (c) => {
      const t = 0.3 * c.m * c.k;
      const g = t + 0.45 * c.k;
      return [
        fill("primary", ring(0, 0, c.w, c.h, 0, t), true),
        fill("secondary", ring(g, g, c.w - 2 * g, c.h - 2 * g, 0, t), true),
      ];
    },
    defaults: { primary: "#3A6EA5", secondary: "#8DB8E2" },
  },
  {
    name: "rounded",
    layout: { cornerMm: 2, minSideMm: 6 },
    draw: (c) => [fill("primary", ring(0, 0, c.w, c.h, 2 * c.k, 0.4 * c.m * c.k), true)],
    defaults: { primary: "#5BAA6A", secondary: "#CDE9C6" },
  },
  {
    name: "dashed",
    layout: { cornerMm: 1.6, minSideMm: 5 },
    draw: (c) => {
      const t = 0.35 * c.m * c.k;
      const a = 1.6 * c.k;
      return [
        fill("secondary", brackets(c, a, t)),
        fill("primary", edgeBars(c, 0, t, 1 * c.k, 0.7 * c.k, a)),
      ];
    },
    defaults: { primary: "#2B2F36", secondary: "#E05A4F" },
  },
  {
    name: "dotted",
    layout: { cornerMm: 1.1, minSideMm: 4 },
    draw: (c) => {
      const rc = 0.55 * c.k;
      const rd = 0.28 * c.k * Math.min(1.9, c.m);
      let edge = "";
      const lineAt = rc;
      const xs = spread(c.w - 2 * rc, 1.3 * c.k);
      for (let i = 1; i < xs.count; i++) {
        const x = rc + i * xs.step;
        edge += circle(x, lineAt, rd) + circle(x, c.h - lineAt, rd);
      }
      const ys = spread(c.h - 2 * rc, 1.3 * c.k);
      for (let i = 1; i < ys.count; i++) {
        const y = rc + i * ys.step;
        edge += circle(lineAt, y, rd) + circle(c.w - lineAt, y, rd);
      }
      const corners =
        circle(rc, rc, rc) +
        circle(c.w - rc, rc, rc) +
        circle(c.w - rc, c.h - rc, rc) +
        circle(rc, c.h - rc, rc);
      return [fill("secondary", corners), ...(edge ? [fill("primary", edge)] : [])];
    },
    defaults: { primary: "#E05A4F", secondary: "#F2A541" },
  },
  {
    name: "bold-thin",
    layout: { cornerMm: 1.27, minSideMm: 4 },
    draw: (c) => {
      const outer = 0.7 * c.m * c.k;
      const inner = 0.22 * c.m * c.k;
      const g = outer + 0.35 * c.k;
      return [
        fill("primary", ring(0, 0, c.w, c.h, 0, outer), true),
        fill("secondary", ring(g, g, c.w - 2 * g, c.h - 2 * g, 0, inner), true),
      ];
    },
    defaults: { primary: "#2B2F36", secondary: "#B9875A" },
  },
  {
    name: "corners",
    layout: { cornerMm: 2.6, minSideMm: 7 },
    draw: (c) => {
      const o = 0.9 * c.k;
      const dot = 1.75 * c.k;
      const r = 0.4 * c.k;
      return [
        fill("primary", ring(o, o, c.w - 2 * o, c.h - 2 * o, 0, 0.25 * c.m * c.k), true),
        fill(
          "secondary",
          brackets(c, 2.6 * c.k, 0.55 * c.m * c.k) +
            circle(dot, dot, r) +
            circle(c.w - dot, dot, r) +
            circle(c.w - dot, c.h - dot, r) +
            circle(dot, c.h - dot, r),
        ),
      ];
    },
    defaults: { primary: "#6F55A8", secondary: "#E8A93A" },
  },
  {
    name: "ticket",
    layout: { cornerMm: 1.85, minSideMm: 5 },
    draw: (c) => {
      const r = 1.5 * c.k;
      const t = 0.35 * c.m * c.k;
      const out = [fill("primary", notchedOutline(c, r, 0) + notchedOutline(c, r, t), true)];
      const dashT = 0.25 * c.m * c.k;
      let perf = "";
      if (c.w >= 2.2 * c.h) {
        const x = c.w - c.h;
        for (const y of dashes(t, c.h - t, 0.6 * c.k, 0.5 * c.k)) {
          perf += rect(x - dashT / 2, y, dashT, 0.6 * c.k);
        }
      } else if (c.h >= 2.2 * c.w) {
        const y = c.h - c.w;
        for (const x of dashes(t, c.w - t, 0.6 * c.k, 0.5 * c.k)) {
          perf += rect(x, y - dashT / 2, 0.6 * c.k, dashT);
        }
      }
      return perf ? [...out, fill("secondary", perf)] : out;
    },
    defaults: { primary: "#E05A4F", secondary: "#2B2F36" },
  },
  {
    name: "stamp",
    layout: { cornerMm: 1.45, minSideMm: 5 },
    draw: (c) => {
      const b = 1.1 * c.k;
      const lineInset = b + 0.35 * c.k;
      return [
        fill(
          "primary",
          bittenEdge(c, 0.45 * c.k, 1 * c.k, 1.3 * c.k) + rect(b, b, c.w - 2 * b, c.h - 2 * b),
          true,
        ),
        fill(
          "secondary",
          ring(lineInset, lineInset, c.w - 2 * lineInset, c.h - 2 * lineInset, 0, 0.2 * c.m * c.k),
          true,
        ),
      ];
    },
    defaults: { primary: "#3FA7A0", secondary: "#1F6E69" },
  },
  {
    name: "ribbon",
    layout: { cornerMm: 4.1, minSideMm: 8 },
    draw: (c) => {
      const band = (p0: number, p1: number) =>
        poly(pts(p0, 0, p1, 0, 0, p1, 0, p0)) +
        poly(pts(c.w - p0, c.h, c.w - p1, c.h, c.w, c.h - p1, c.w, c.h - p0));
      return [
        fill("primary", ring(0, 0, c.w, c.h, 0, 0.3 * c.m * c.k), true),
        fill("secondary", band(1.6 * c.k, 3.2 * c.k) + band(3.6 * c.k, 4.1 * c.k)),
      ];
    },
    defaults: { primary: "#2B2F36", secondary: "#E05A4F" },
  },
  {
    name: "hazard",
    layout: { cornerMm: 1.1, minSideMm: 4 },
    draw: (c) => {
      const b = 1.1 * c.k * Math.min(1.5, c.m);
      const corners =
        rect(0, 0, b, b) +
        rect(c.w - b, 0, b, b) +
        rect(c.w - b, c.h - b, b, b) +
        rect(0, c.h - b, b, b);
      return [
        fill("primary", ring(0, 0, c.w, c.h, 0, b), true),
        fill("secondary", corners + hazardStripes(c, b, 0.55 * c.k, 1.1 * c.k)),
      ];
    },
    defaults: { primary: "#2B2F36", secondary: "#F7D154" },
  },
  {
    name: "stitch",
    layout: { cornerMm: 1.95, minSideMm: 6 },
    draw: (c) => [
      fill("primary", ring(0, 0, c.w, c.h, 1.6 * c.k, 0.45 * c.m * c.k), true),
      fill("secondary", stitches(c, 1.05 * c.k, 0.9 * c.k, 0.2 * c.m * c.k, 0.7 * c.k, 0.5 * c.k)),
    ],
    defaults: { primary: "#4A8FD9", secondary: "#2B5F9E" },
  },
];

function renderWith(recipe: Recipe, input: FrameRenderInput): readonly VectorPath[] {
  const { widthMm: w, heightMm: h } = input;
  if (!(Number.isFinite(w) && Number.isFinite(h) && w > 0 && h > 0)) return [];
  const raw = Number.isFinite(input.strokeScale) ? input.strokeScale : 1;
  const m = Math.min(FRAME_WEIGHT_RANGE.max, Math.max(FRAME_WEIGHT_RANGE.min, raw));
  const k = Math.min(1, Math.min(w, h) / recipe.layout.minSideMm);
  if (input.contour === "round" || input.contour === "oval") {
    const contourPaths = renderContourColorFramePaths(recipe.name, w, h, k, m);
    if (contourPaths !== null) {
      return contourPaths.filter((p) => p.d.length > 0);
    }
  }
  return recipe.draw({ w, h, k, m }).filter((p) => p.d.length > 0);
}

export const FRAME_LAYOUTS: Readonly<Record<string, FrameLayout>> = Object.fromEntries(
  RECIPES.map((r) => [`frame-${r.name}`, r.layout]),
);

export const FRAMES: readonly FrameDef[] = RECIPES.map((recipe) => {
  const id = `frame-${recipe.name}`;
  return {
    id,
    labelKey: `assets.frame.${id}`,
    render: (input: FrameRenderInput) => renderWith(recipe, input),
    defaults: recipe.defaults,
    bicolorDefaults: recipe.bicolorDefaults ?? BLACK_RED,
  };
});
