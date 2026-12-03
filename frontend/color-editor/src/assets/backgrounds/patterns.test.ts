import { describe, expect, it } from "vitest";
import { isAllowedBicolorColor, isValidColorString } from "../../model/index.ts";
import { IDENTIFIER_RE } from "../../model/validation-objects.ts";
import { rect } from "../path-kit.ts";
import { parsePathData } from "../testing/path-data.ts";
import { TWO_TONE_SLOTS } from "../types.ts";
import { PATTERNS } from "./pattern-generators.ts";

const TOL = 1e-3;

/** Coordinates (rounded) of every point lying on one tile edge, per slot. */
function edgeKeys(
  paths: (typeof PATTERNS)[number]["paths"],
  axis: 0 | 1,
  value: number,
  tileWidth: number,
  tileHeight: number,
): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  for (const p of paths) {
    const slot = p.fill && "slot" in p.fill ? p.fill.slot : "?";
    const set = out.get(slot) ?? new Set<string>();
    for (const point of parsePathData(p.d).points) {
      const along = point[axis === 0 ? 1 : 0];
      const limit = axis === 0 ? tileHeight : tileWidth;
      // Tile corners sit on two edges at once and only ever touch neighbours at a point.
      const atCorner = Math.abs(along) < TOL || Math.abs(along - limit) < TOL;
      if (Math.abs(point[axis] - value) < TOL && !atCorner) {
        set.add(along.toFixed(2));
      }
    }
    out.set(slot, set);
  }
  return out;
}

describe("background patterns", () => {
  it("has 12 patterns with unique identifiers", () => {
    expect(PATTERNS).toHaveLength(12);
    const ids = PATTERNS.map((p) => p.id);
    expect(new Set(ids).size).toBe(12);
    for (const p of PATTERNS) {
      expect(p.id).toMatch(IDENTIFIER_RE);
      expect(p.labelKey).toBe(`assets.pattern.${p.id}`);
    }
  });

  describe.each(PATTERNS.map((p) => [p.id, p] as const))("%s", (_id, p) => {
    const { width: w, height: h } = p.tile;

    it("fills only with the primary and secondary slots", () => {
      for (const path of p.paths) {
        expect(path.stroke).toBeNull();
        expect(path.opacity).toBeUndefined();
        expect(path.fill).not.toBeNull();
        const fill = path.fill as { slot?: string };
        expect(TWO_TONE_SLOTS as readonly string[]).toContain(fill.slot);
      }
    });

    it("starts with a full tile of the secondary colour", () => {
      expect(p.paths[0]).toEqual({
        d: rect(0, 0, w, h),
        fill: { slot: "secondary" },
        stroke: null,
      });
      expect(p.paths.some((path) => (path.fill as { slot?: string }).slot === "primary")).toBe(
        true,
      );
    });

    it("keeps all geometry inside the tile", () => {
      expect(w).toBeGreaterThan(0);
      expect(h).toBeGreaterThan(0);
      expect(p.tileWidthMm).toBeGreaterThan(0);
      for (const path of p.paths) {
        const parsed = parsePathData(path.d);
        expect(parsed.error).toBeUndefined();
        for (const [x, y] of parsed.points) {
          expect(x).toBeGreaterThanOrEqual(-TOL);
          expect(y).toBeGreaterThanOrEqual(-TOL);
          expect(x).toBeLessThanOrEqual(w + TOL);
          expect(y).toBeLessThanOrEqual(h + TOL);
        }
      }
    });

    it("meets the opposite edge wherever a shape is cut by an edge", () => {
      const left = edgeKeys(p.paths, 0, 0, w, h);
      const right = edgeKeys(p.paths, 0, w, w, h);
      const top = edgeKeys(p.paths, 1, 0, w, h);
      const bottom = edgeKeys(p.paths, 1, h, w, h);
      for (const slot of TWO_TONE_SLOTS) {
        expect([...(left.get(slot) ?? [])].sort()).toEqual([...(right.get(slot) ?? [])].sort());
        expect([...(top.get(slot) ?? [])].sort()).toEqual([...(bottom.get(slot) ?? [])].sort());
      }
    });

    it("has distinct valid defaults, black/red ones from the allowed palette", () => {
      for (const d of [p.defaults, p.bicolorDefaults]) {
        expect(isValidColorString(d.primary)).toBe(true);
        expect(isValidColorString(d.secondary)).toBe(true);
        expect(d.primary.toUpperCase()).not.toBe(d.secondary.toUpperCase());
      }
      expect(isAllowedBicolorColor(p.bicolorDefaults.primary)).toBe(true);
      expect(isAllowedBicolorColor(p.bicolorDefaults.secondary)).toBe(true);
    });
  });

  it("continues the wave smoothly across the seam", () => {
    const waves = PATTERNS.find((p) => p.id === "pattern-waves");
    const d = waves?.paths[1]?.d ?? "";
    const points = parsePathData(d).points;
    const [start, firstControl] = points;
    const lastTopEnd = points[6];
    const lastTopControl = points[5];
    expect(start && firstControl && lastTopEnd && lastTopControl).toBeTruthy();
    if (!start || !firstControl || !lastTopEnd || !lastTopControl) return;
    const slopeIn = (firstControl[1] - start[1]) / (firstControl[0] - start[0]);
    const slopeOut = (lastTopEnd[1] - lastTopControl[1]) / (lastTopEnd[0] - lastTopControl[0]);
    expect(slopeIn).toBeCloseTo(slopeOut, 6);
    expect(start[1]).toBeCloseTo(lastTopEnd[1], 6);
  });
});
