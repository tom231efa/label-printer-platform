import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { BICOLOR_RED, MONO_BLACK } from "../model/index.ts";
import {
  buildSymbolPaintLayers,
  computeSymbolBoxFit,
  documentHasSymbols,
  hasSymbolInLibrary,
  resolveSymbolInkColor,
  resolveSymbolRenderOpacity,
  resolveUnifiedSymbolGraphic,
} from "./symbol-vector.ts";
import { createUnifiedSymbolLoader, UNIFIED_SYMBOL_GRID } from "./unified-symbols.ts";

const WEB_DIR = path.resolve(import.meta.dirname, "../../../../web");

function createDiskFetcher() {
  return async (assetPath: string): Promise<string> => {
    const fileName = assetPath.split("/").pop() ?? "";
    return fs.readFileSync(path.join(WEB_DIR, fileName), "utf8");
  };
}

describe("symbol-vector shared pure layer", () => {
  it("resolves real symbol graphics, box fit, colors, opacity, flip, and rotation", async () => {
    const loader = createUnifiedSymbolLoader({ fetchText: createDiskFetcher() });
    const lib = await loader.loadAll();

    expect(hasSymbolInLibrary("fire-extinguisher", lib)).toBe(true);
    expect(hasSymbolInLibrary("no-such-symbol", lib)).toBe(false);
    expect(hasSymbolInLibrary("fire-extinguisher", null)).toBe(false);

    const monoGraphic = resolveUnifiedSymbolGraphic(
      {
        symbol_id: "fire-extinguisher",
        color: "#2980B9",
        opacity: 0.4,
        rotation_deg: 90,
        flip_x: true,
        flip_y: false,
      },
      "monochrome",
      lib,
    );
    expect(monoGraphic).not.toBeNull();
    expect(monoGraphic?.grid).toBe(UNIFIED_SYMBOL_GRID);
    expect(monoGraphic?.color).toBe(MONO_BLACK);
    expect(monoGraphic?.opacity).toBe(1);
    expect(monoGraphic?.rotationDeg).toBe(90);
    expect(monoGraphic?.flipX).toBe(true);
    expect(monoGraphic?.flipY).toBe(false);
    expect(monoGraphic?.paintLayers.length).toBeGreaterThan(0);

    const biGraphic = resolveUnifiedSymbolGraphic(
      {
        symbol_id: "high-voltage",
        color: "#FF1111",
        opacity: 0.5,
        rotation_deg: 0,
        flip_x: false,
        flip_y: true,
      },
      "bicolor_black_red",
      lib,
    );
    expect(biGraphic?.color).toBe(BICOLOR_RED);
    expect(biGraphic?.opacity).toBe(1);

    const colorGraphic = resolveUnifiedSymbolGraphic(
      {
        symbol_id: "high-voltage",
        color: "#2980B9",
        opacity: 0.65,
        rotation_deg: 45,
        flip_x: false,
        flip_y: false,
      },
      "full_color",
      lib,
    );
    expect(colorGraphic?.color).toBe("#2980B9");
    expect(colorGraphic?.opacity).toBe(0.65);

    expect(
      resolveUnifiedSymbolGraphic(
        {
          symbol_id: "does-not-exist",
          color: MONO_BLACK,
          opacity: 1,
          rotation_deg: 0,
          flip_x: false,
          flip_y: false,
        },
        "monochrome",
        lib,
      ),
    ).toBeNull();
  });

  it("applies ordered knockout layers only to earlier ink layers and centers non-square boxes", () => {
    const layers = [
      { cut: false, paths: ["M0 0H10V10H0Z"] },
      { cut: true, paths: ["M2 2H6V6H2Z"] },
      { cut: false, paths: ["M3 3H5V5H3Z"] },
    ];
    const paint = buildSymbolPaintLayers(layers);
    expect(paint).toEqual([
      { inkPaths: ["M0 0H10V10H0Z"], cutPaths: ["M2 2H6V6H2Z"] },
      { inkPaths: ["M3 3H5V5H3Z"], cutPaths: [] },
    ]);
    // Subsequent call hits WeakMap cache
    expect(buildSymbolPaintLayers(layers)).toBe(paint);

    const fit = computeSymbolBoxFit(20, 10);
    expect(fit.grid).toBe(48);
    expect(fit.scale).toBeCloseTo(10 / 48, 6);
    expect(fit.offsetX).toBeCloseTo(5, 6);
    expect(fit.offsetY).toBeCloseTo(0, 6);

    expect(resolveSymbolInkColor("#2980B9", "monochrome")).toBe(MONO_BLACK);
    expect(resolveSymbolRenderOpacity(0.3, "monochrome")).toBe(1);
    expect(resolveSymbolRenderOpacity(0.3, "full_color")).toBe(0.3);
    expect(documentHasSymbols({ objects: [] })).toBe(false);
  });
});
