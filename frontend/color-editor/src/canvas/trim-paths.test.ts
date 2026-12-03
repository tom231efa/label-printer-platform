import { describe, expect, it } from "vitest";
import type { FrameDef, PatternDef, StickerDef } from "../assets/types.ts";
import { TRIM_SHAPES } from "../model/index.ts";
import { createAssetRegistry, resolvePaintRef, resolveStickerPalette } from "./asset-registry.ts";
import { type ClipPathContext, sampleTrimShapeOutline, traceTrimShapePath } from "./trim-paths.ts";

function createMockClipContext() {
  const ops: string[] = [];
  const ctx: ClipPathContext = {
    beginPath: () => ops.push("beginPath"),
    moveTo: () => ops.push("moveTo"),
    lineTo: () => ops.push("lineTo"),
    bezierCurveTo: () => ops.push("bezierCurveTo"),
    quadraticCurveTo: () => ops.push("quadraticCurveTo"),
    ellipse: () => ops.push("ellipse"),
    rect: () => ops.push("rect"),
    closePath: () => ops.push("closePath"),
  };
  return { ctx, ops };
}

describe("image trim mask paths", () => {
  it("traces valid closed paths for all 8 trim shapes and guards zero sizes", () => {
    expect(TRIM_SHAPES).toHaveLength(8);
    for (const shape of TRIM_SHAPES) {
      const { ctx, ops } = createMockClipContext();
      traceTrimShapePath(ctx, shape, 120, 80);
      expect(ops[0]).toBe("beginPath");
      expect(ops.length).toBeGreaterThanOrEqual(2);
      if (shape === "rectangle") {
        expect(ops).toContain("rect");
      } else {
        expect(ops[ops.length - 1]).toBe("closePath");
      }

      const empty = createMockClipContext();
      traceTrimShapePath(empty.ctx, shape, 0, 80);
      expect(empty.ops).toEqual(["beginPath"]);
    }
  });

  it("samples finite outline points bounded inside [0, w] x [0, h]", () => {
    for (const shape of TRIM_SHAPES) {
      const pts = sampleTrimShapeOutline(shape, 100, 60);
      expect(pts.length).toBeGreaterThanOrEqual(4);
      for (const pt of pts) {
        expect(Number.isFinite(pt.x)).toBe(true);
        expect(Number.isFinite(pt.y)).toBe(true);
        expect(pt.x).toBeGreaterThanOrEqual(-1e-6);
        expect(pt.x).toBeLessThanOrEqual(100 + 1e-6);
        expect(pt.y).toBeGreaterThanOrEqual(-1e-6);
        expect(pt.y).toBeLessThanOrEqual(60 + 1e-6);
      }
    }
  });
});

describe("canvas asset registry and slot color resolution", () => {
  it("resolves stickers, patterns, frames, and slot overrides for full_color and bicolor", () => {
    const sticker: StickerDef = {
      id: "stk-star",
      category: "symbols",
      labelKey: "asset.sticker.star",
      box: { width: 100, height: 100 },
      paths: [{ d: "M 50 5 L 95 95 L 5 95 Z", fill: { slot: "primary" }, stroke: null }],
      palette: { primary: "#F1C40F", accent: "#E67E22" },
      bicolorPalette: { primary: "#D62828", accent: "#000000" },
    };
    const pattern: PatternDef = {
      id: "pat-stripe",
      labelKey: "asset.pattern.stripe",
      tile: { width: 20, height: 20 },
      tileWidthMm: 5,
      paths: [
        { d: "M 0 0 H 20 V 20 H 0 Z", fill: { slot: "primary" }, stroke: null },
        { d: "M 0 0 H 10 V 20 H 0 Z", fill: { slot: "secondary" }, stroke: null },
      ],
      defaults: { primary: "#FFFFFF", secondary: "#EAF4FC" },
      bicolorDefaults: { primary: "#FFFFFF", secondary: "#D62828" },
    };
    const frame: FrameDef = {
      id: "frm-simple",
      labelKey: "asset.frame.simple",
      render: ({ widthMm, heightMm, strokeScale }) => [
        {
          d: `M 0 0 H ${String(widthMm)} V ${String(heightMm)} H 0 Z`,
          fill: null,
          stroke: { slot: "primary" },
          strokeWidth: 0.6 * strokeScale,
        },
      ],
      defaults: { primary: "#2980B9", secondary: "#E67E22" },
      bicolorDefaults: { primary: "#000000", secondary: "#D62828" },
    };

    const registry = createAssetRegistry({
      stickers: [sticker],
      patterns: [pattern],
      frames: [frame],
    });

    expect(registry.getSticker("stk-star")).toBe(sticker);
    expect(registry.getPattern("pat-stripe")).toBe(pattern);
    expect(registry.getFrame("frm-simple")).toBe(frame);
    expect(registry.getSticker("missing")).toBeUndefined();

    const fullPalette = resolveStickerPalette(sticker, "full_color", { primary: "#27AE60" });
    expect(fullPalette).toEqual({ primary: "#27AE60", accent: "#E67E22" });

    const biPalette = resolveStickerPalette(sticker, "bicolor_black_red", {});
    expect(biPalette).toEqual({ primary: "#D62828", accent: "#000000" });

    expect(resolvePaintRef({ slot: "primary" }, fullPalette)).toBe("#27AE60");
    expect(resolvePaintRef({ color: "#112233" }, fullPalette)).toBe("#112233");
    expect(resolvePaintRef(null, fullPalette)).toBeNull();
  });
});
