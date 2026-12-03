/**
 * Seamless background tiles. Every tile starts with a full-size rectangle in the secondary
 * colour and draws its motif in the primary colour. Motifs that would cross an edge are cut
 * at the edge and their missing part is drawn at the opposite edge, so all geometry stays
 * inside the tile and the pieces meet exactly when tiles are laid side by side.
 */
import { BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE } from "../../model/index.ts";
import {
  circle,
  clipToRect,
  type Pt,
  poly,
  polygonArea,
  pts,
  rect,
  translate,
} from "../path-kit.ts";
import type { PatternDef, TwoToneDefaults, VectorPath } from "../types.ts";

const EPSILON_AREA = 1e-6;

function primary(d: string): VectorPath {
  return { d, fill: { slot: "primary" }, stroke: null };
}

/** Clips each polygon, and its copies one tile away in every direction, to the tile box. */
function wrapClip(polygons: readonly (readonly Pt[])[], w: number, h: number): string {
  let d = "";
  for (const shape of polygons) {
    for (const dx of [-w, 0, w]) {
      for (const dy of [-h, 0, h]) {
        const piece = clipToRect(translate(shape, dx, dy), 0, 0, w, h);
        if (piece.length >= 3 && Math.abs(polygonArea(piece)) > EPSILON_AREA) d += poly(piece);
      }
    }
  }
  return d;
}

/** Bands between the lines x + y = a and x + y = a + width, repeating every `period`. */
function diagonalBands(w: number, h: number, period: number, width: number): string {
  let d = "";
  for (let a = -Math.ceil((h + width) / period) * period; a <= w + h; a += period) {
    const band = pts(a + 1, -1, a + width + 1, -1, a + width - h - 1, h + 1, a - h - 1, h + 1);
    const piece = clipToRect(band, 0, 0, w, h);
    if (piece.length >= 3 && Math.abs(polygonArea(piece)) > EPSILON_AREA) d += poly(piece);
  }
  return d;
}

function square(cx: number, cy: number, half: number): Pt[] {
  return pts(
    cx - half,
    cy - half,
    cx + half,
    cy - half,
    cx + half,
    cy + half,
    cx - half,
    cy + half,
  );
}

function diamond(cx: number, cy: number, half: number): Pt[] {
  return pts(cx, cy - half, cx + half, cy, cx, cy + half, cx - half, cy);
}

function triangleUp(cx: number, base: number, half: number, height: number): Pt[] {
  return pts(cx - half, base, cx, base - height, cx + half, base);
}

function pattern(
  name: string,
  tile: { width: number; height: number },
  tileWidthMm: number,
  motif: string,
  defaults: TwoToneDefaults,
  bicolorDefaults: TwoToneDefaults,
): PatternDef {
  const id = `pattern-${name}`;
  return {
    id,
    labelKey: `assets.pattern.${id}`,
    tile,
    tileWidthMm,
    paths: [
      { d: rect(0, 0, tile.width, tile.height), fill: { slot: "secondary" }, stroke: null },
      primary(motif),
    ],
    defaults,
    bicolorDefaults,
  };
}

const RED_ON_WHITE = { primary: BICOLOR_RED, secondary: BICOLOR_WHITE } as const;
const BLACK_ON_WHITE = { primary: BICOLOR_BLACK, secondary: BICOLOR_WHITE } as const;

function chevronBand(w: number, h: number, top: number, low: number, thickness: number): Pt[] {
  const upper: Pt[] = [];
  for (let x = -w / 2; x <= w * 1.5; x += w / 2) {
    upper.push([x, Math.round((x / (w / 2)) % 2) === 0 ? top : low]);
  }
  const lower = upper.map(([x, y]) => [x, y + thickness] as const).reverse();
  return clipToRect([...upper, ...lower], 0, 0, w, h);
}

function waveBand(w: number, top: number, thickness: number, swing: number): string {
  const s = w / 6;
  const bottom = top + thickness;
  return (
    `M0 ${top}C${s} ${top - swing} ${2 * s} ${top - swing} ${w / 2} ${top}` +
    `C${4 * s} ${top + swing} ${5 * s} ${top + swing} ${w} ${top}L${w} ${bottom}` +
    `C${5 * s} ${bottom + swing} ${4 * s} ${bottom + swing} ${w / 2} ${bottom}` +
    `C${2 * s} ${bottom - swing} ${s} ${bottom - swing} 0 ${bottom}Z`
  );
}

/** Row of half-discs standing on a strip; the strip continues across the top and bottom edges. */
function scallopRow(w: number, h: number, base: number, radius: number, topStrip: number): string {
  const lift = base - (4 / 3) * radius;
  let d = `M0 ${h}L0 ${base}`;
  for (let x = 0; x < w - 1e-9; x += radius * 2) {
    d += `C${x} ${lift} ${x + radius * 2} ${lift} ${x + radius * 2} ${base}`;
  }
  return `${d}L${w} ${h}Z${rect(0, 0, w, topStrip)}`;
}

export const PATTERNS: readonly PatternDef[] = [
  pattern(
    "stripes",
    { width: 8, height: 8 },
    2.4,
    rect(2.5, 0, 3, 8),
    { primary: "#CFE6F5", secondary: "#FFFFFF" },
    RED_ON_WHITE,
  ),
  pattern(
    "diagonal",
    { width: 20, height: 20 },
    4,
    diagonalBands(20, 20, 10, 4),
    { primary: "#F6D7C9", secondary: "#FFF9F4" },
    RED_ON_WHITE,
  ),
  pattern(
    "hazard",
    { width: 20, height: 20 },
    7,
    diagonalBands(20, 20, 20, 10),
    { primary: "#2B2F36", secondary: "#F7D154" },
    RED_ON_WHITE,
  ),
  pattern(
    "dots",
    { width: 20, height: 20 },
    4,
    `${circle(5, 5, 3.2)}${circle(15, 15, 3.2)}`,
    { primary: "#F4B6C2", secondary: "#FFF7F9" },
    RED_ON_WHITE,
  ),
  pattern(
    "dot-grid",
    { width: 10, height: 10 },
    2.5,
    circle(5, 5, 1.1),
    { primary: "#B8BFCA", secondary: "#FFFFFF" },
    BLACK_ON_WHITE,
  ),
  pattern(
    "grid",
    { width: 20, height: 20 },
    4,
    wrapClip(
      [pts(0, -0.6, 20, -0.6, 20, 0.6, 0, 0.6), pts(-0.6, 0, 0.6, 0, 0.6, 20, -0.6, 20)],
      20,
      20,
    ),
    { primary: "#C7DBEC", secondary: "#FFFFFF" },
    RED_ON_WHITE,
  ),
  pattern(
    "checker",
    { width: 20, height: 20 },
    5,
    wrapClip([square(0, 0, 5), square(10, 10, 5)], 20, 20),
    { primary: "#DDEFD9", secondary: "#FFFFFF" },
    RED_ON_WHITE,
  ),
  pattern(
    "diamond",
    { width: 20, height: 20 },
    4,
    wrapClip([diamond(0, 0, 8), diamond(10, 10, 8)], 20, 20),
    { primary: "#F3E3B5", secondary: "#FFFBEF" },
    RED_ON_WHITE,
  ),
  pattern(
    "waves",
    { width: 20, height: 12 },
    5,
    waveBand(20, 4.5, 3, 3),
    { primary: "#BFE0F5", secondary: "#F4FAFE" },
    RED_ON_WHITE,
  ),
  pattern(
    "scallops",
    { width: 20, height: 10 },
    5,
    scallopRow(20, 10, 8, 5, 1),
    { primary: "#F9D9A8", secondary: "#FFF8EC" },
    RED_ON_WHITE,
  ),
  pattern(
    "triangles",
    { width: 20, height: 20 },
    5,
    wrapClip(
      [
        triangleUp(5, 9.5, 4.5, 8),
        triangleUp(15, 9.5, 4.5, 8),
        triangleUp(0, 19.5, 4.5, 8),
        triangleUp(10, 19.5, 4.5, 8),
      ],
      20,
      20,
    ),
    { primary: "#CDE9E4", secondary: "#FFFFFF" },
    RED_ON_WHITE,
  ),
  pattern(
    "chevron",
    { width: 20, height: 12 },
    5,
    poly(chevronBand(20, 12, 2, 8, 3.5)),
    { primary: "#E3D7F3", secondary: "#FFFFFF" },
    RED_ON_WHITE,
  ),
];
