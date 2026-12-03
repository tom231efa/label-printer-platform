import { describe, expect, it } from "vitest";
import { isAllowedBicolorColor, isValidColorString } from "../../model/index.ts";
import { IDENTIFIER_RE } from "../../model/validation-objects.ts";
import type { Pt } from "../path-kit.ts";
import { parsePathData } from "../testing/path-data.ts";
import { TWO_TONE_SLOTS, type VectorPath } from "../types.ts";
import { FRAME_LAYOUTS, FRAMES } from "./frame-generators.ts";

const EPS = 1e-6;

/** Very flat, very small, square and long sizes, in millimetres. */
const SIZES: readonly [number, number][] = [
  [100, 9],
  [100, 7.8],
  [431.8, 8],
  [16, 8],
  [50, 50],
  [48, 48],
  [61, 99],
  [8, 120],
  [3, 3],
  [1.2, 40],
  [0.5, 0.5],
];

const STROKE_SCALES = [0.1, 0.5, 1, 2, 10];

function allPoints(paths: readonly VectorPath[]): Pt[] {
  return paths.flatMap((p) => {
    const parsed = parsePathData(p.d);
    expect(parsed.error).toBeUndefined();
    return [...parsed.points];
  });
}

/** Points within `k` of a corner, moved so that corner is at the origin (and mirrored). */
function cornerKeys(points: readonly Pt[], w: number, h: number, k: number) {
  const topLeft = points
    .filter(([x, y]) => x < k - EPS && y < k - EPS)
    .map(([x, y]) => `${x.toFixed(4)},${y.toFixed(4)}`);
  const bottomRight = points
    .filter(([x, y]) => x > w - k + EPS && y > h - k + EPS)
    .map(([x, y]) => `${(w - x).toFixed(4)},${(h - y).toFixed(4)}`);
  return { topLeft: [...new Set(topLeft)].sort(), bottomRight: [...new Set(bottomRight)].sort() };
}

describe("frames", () => {
  it("has 12 frames with unique identifiers and layouts", () => {
    expect(FRAMES).toHaveLength(12);
    expect(new Set(FRAMES.map((f) => f.id)).size).toBe(12);
    for (const f of FRAMES) {
      expect(f.id).toMatch(IDENTIFIER_RE);
      expect(f.labelKey).toBe(`assets.frame.${f.id}`);
      expect(FRAME_LAYOUTS[f.id]).toBeDefined();
    }
  });

  describe.each(FRAMES.map((f) => [f.id, f] as const))("%s", (id, frame) => {
    it("has valid defaults, black/red ones from the allowed palette", () => {
      for (const d of [frame.defaults, frame.bicolorDefaults]) {
        expect(isValidColorString(d.primary)).toBe(true);
        expect(isValidColorString(d.secondary)).toBe(true);
      }
      expect(isAllowedBicolorColor(frame.bicolorDefaults.primary)).toBe(true);
      expect(isAllowedBicolorColor(frame.bicolorDefaults.secondary)).toBe(true);
    });

    it.each(SIZES)("stays inside a %s x %s mm area at every line weight", (w, h) => {
      for (const strokeScale of STROKE_SCALES) {
        const paths = frame.render({ widthMm: w, heightMm: h, strokeScale });
        expect(paths.length).toBeGreaterThan(0);
        for (const p of paths) {
          expect(p.stroke).toBeNull();
          expect(p.opacity).toBeUndefined();
          const slot = p.fill && "slot" in p.fill ? p.fill.slot : "";
          expect(TWO_TONE_SLOTS as readonly string[]).toContain(slot);
        }
        for (const [x, y] of allPoints(paths)) {
          expect(Number.isFinite(x) && Number.isFinite(y)).toBe(true);
          expect(x).toBeGreaterThanOrEqual(-EPS);
          expect(y).toBeGreaterThanOrEqual(-EPS);
          expect(x).toBeLessThanOrEqual(w + EPS);
          expect(y).toBeLessThanOrEqual(h + EPS);
        }
      }
    });

    it("keeps its corners identical whatever the length and width", () => {
      const layout = FRAME_LAYOUTS[id];
      expect(layout).toBeDefined();
      if (!layout) return;
      const k = layout.cornerMm;
      const sizes = SIZES.filter(([w, h]) => Math.min(w, h) >= layout.minSideMm);
      expect(sizes.length).toBeGreaterThanOrEqual(5);
      const reference = sizes[0] as [number, number];
      const ref = cornerKeys(
        allPoints(frame.render({ widthMm: reference[0], heightMm: reference[1], strokeScale: 1 })),
        reference[0],
        reference[1],
        k,
      );
      expect(ref.topLeft.length).toBeGreaterThan(0);
      for (const [w, h] of sizes) {
        const got = cornerKeys(
          allPoints(frame.render({ widthMm: w, heightMm: h, strokeScale: 1 })),
          w,
          h,
          k,
        );
        expect(got).toEqual(ref);
      }
    });

    it("returns nothing for an empty or invalid area", () => {
      expect(frame.render({ widthMm: 0, heightMm: 10, strokeScale: 1 })).toEqual([]);
      expect(frame.render({ widthMm: 10, heightMm: Number.NaN, strokeScale: 1 })).toEqual([]);
      expect(frame.render({ widthMm: -5, heightMm: 10, strokeScale: 1 })).toEqual([]);
    });

    it("is pure", () => {
      const input = { widthMm: 70, heightMm: 19, strokeScale: 1.2 };
      expect(frame.render(input)).toEqual(frame.render({ ...input }));
    });
  });

  it("spreads repeated edge motifs without changing their size", () => {
    const dashed = FRAMES.find((f) => f.id === "frame-dashed");
    expect(dashed).toBeDefined();
    if (!dashed) return;
    const widths = (w: number) => {
      const primary = dashed.render({ widthMm: w, heightMm: 9, strokeScale: 1 })[1];
      const subpaths = (primary?.d ?? "").split("M").filter(Boolean);
      return subpaths.map((sp) => {
        const xs = parsePathData(`M${sp}`).points.map((p) => p[0]);
        return Math.max(...xs) - Math.min(...xs);
      });
    };
    const short = widths(40);
    const long = widths(97);
    expect(long.length).toBeGreaterThan(short.length);
    expect(Math.max(...short, ...long)).toBeCloseTo(1, 6);
  });
});
