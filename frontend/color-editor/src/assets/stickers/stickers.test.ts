import { describe, expect, it } from "vitest";
import {
  isAllowedBicolorColor,
  isValidColorString,
  MAX_STICKER_PALETTE_SLOTS,
} from "../../model/index.ts";
import { IDENTIFIER_RE } from "../../model/validation-objects.ts";
import { boundsOf, parsePathData } from "../testing/path-data.ts";
import { STICKER_CATEGORIES, type VectorPath } from "../types.ts";
import { STICKERS } from "./index.ts";

function slotsOf(paths: readonly VectorPath[]): Set<string> {
  const slots = new Set<string>();
  for (const p of paths) {
    for (const paint of [p.fill, p.stroke]) {
      if (paint && "slot" in paint) slots.add(paint.slot);
    }
  }
  return slots;
}

describe("sticker library", () => {
  it("has 40 stickers, eight per category", () => {
    expect(STICKERS).toHaveLength(40);
    for (const category of STICKER_CATEGORIES) {
      expect(STICKERS.filter((s) => s.category === category)).toHaveLength(8);
    }
  });

  it("uses unique, valid identifiers and label keys", () => {
    const ids = STICKERS.map((s) => s.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(new Set(STICKERS.map((s) => s.labelKey)).size).toBe(ids.length);
    for (const s of STICKERS) {
      expect(s.id).toMatch(IDENTIFIER_RE);
      expect(s.id.startsWith(`${s.category}-`)).toBe(true);
      expect(s.labelKey).toBe(`assets.sticker.${s.id}`);
    }
  });

  describe.each(STICKERS.map((s) => [s.id, s] as const))("%s", (_id, s) => {
    it("has parseable path data inside its box", () => {
      expect(s.paths.length).toBeGreaterThan(0);
      for (const p of s.paths) {
        const parsed = parsePathData(p.d);
        expect(parsed.error).toBeUndefined();
        expect(p.fill !== null || p.stroke !== null).toBe(true);
        const pad = p.stroke ? (p.strokeWidth ?? 0) / 2 : 0;
        if (p.stroke) expect(p.strokeWidth).toBeGreaterThan(0);
        const b = boundsOf(parsed.points);
        expect(b.minX).toBeGreaterThanOrEqual(pad - 1e-6);
        expect(b.minY).toBeGreaterThanOrEqual(pad - 1e-6);
        expect(b.maxX).toBeLessThanOrEqual(s.box.width - pad + 1e-6);
        expect(b.maxY).toBeLessThanOrEqual(s.box.height - pad + 1e-6);
      }
    });

    it("defines every used slot in both palettes and nothing more", () => {
      const used = [...slotsOf(s.paths)].sort();
      expect(used.length).toBeGreaterThanOrEqual(2);
      expect(used.length).toBeLessThanOrEqual(4);
      expect(used.length).toBeLessThanOrEqual(MAX_STICKER_PALETTE_SLOTS);
      expect(Object.keys(s.palette).sort()).toEqual(used);
      expect(Object.keys(s.bicolorPalette).sort()).toEqual(used);
      for (const slot of used) expect(slot).toMatch(/^[a-z]+$/);
    });

    it("uses valid full-colour defaults and only black, red and white for black/red", () => {
      for (const color of Object.values(s.palette)) expect(isValidColorString(color)).toBe(true);
      for (const color of Object.values(s.bicolorPalette)) {
        expect(isAllowedBicolorColor(color)).toBe(true);
      }
    });

    it("never relies on transparency or fixed colours", () => {
      for (const p of s.paths) {
        expect(p.opacity).toBeUndefined();
        for (const paint of [p.fill, p.stroke]) {
          if (paint) expect("slot" in paint).toBe(true);
        }
      }
    });
  });
});
