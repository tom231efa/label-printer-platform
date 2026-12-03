import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { ZH_CN } from "../i18n/index.ts";
import { BICOLOR_RED, MONO_BLACK } from "../model/index.ts";
import { parsePathData } from "./testing/path-data.ts";
import {
  compileUnifiedSymbol,
  createUnifiedSymbolLoader,
  drawUnifiedSymbolLayers,
  isSymbolAvailableInMode,
  renderUnifiedSymbolSvg,
  resolveSymbolColorForMode,
  searchUnifiedSymbols,
  UNIFIED_SYMBOL_CATEGORY_IDS,
  UNIFIED_SYMBOL_GRID,
  UNIFIED_SYMBOL_ID_PATTERN,
  UNIFIED_SYMBOL_PACK_MANIFEST,
  UNIFIED_SYMBOL_TOTAL_COUNT,
} from "./unified-symbols.ts";
import type { StaticAssetTextFetcher } from "./unified-templates/types.ts";

const WEB_DIR = path.resolve(import.meta.dirname, "../../../../web");

function createSymbolDiskFetcher(counter?: {
  calls: number;
  paths: string[];
}): StaticAssetTextFetcher {
  return async (assetPath: string) => {
    if (counter) {
      counter.calls += 1;
      counter.paths.push(assetPath);
    }
    const fileName = assetPath.split("/").pop() ?? "";
    return fs.readFileSync(path.join(WEB_DIR, fileName), "utf8");
  };
}

describe("unified symbols catalog and lazy loader (160 original symbols)", () => {
  it("matches all 10 web/symbols-*.json packs and totals 160 unique symbols", async () => {
    expect(UNIFIED_SYMBOL_CATEGORY_IDS).toHaveLength(10);
    expect(UNIFIED_SYMBOL_PACK_MANIFEST).toHaveLength(10);
    expect(UNIFIED_SYMBOL_TOTAL_COUNT).toBe(160);

    for (const pack of UNIFIED_SYMBOL_PACK_MANIFEST) {
      expect(ZH_CN[pack.labelKey], `missing i18n key ${pack.labelKey}`).toBe(pack.name);
    }

    const stats = { calls: 0, paths: [] as string[] };
    const loader = createUnifiedSymbolLoader({
      fetchText: createSymbolDiskFetcher(stats),
      basePath: "/assets/symver",
    });

    expect(loader.getLoadedLibrary()).toBeNull();
    const lib = await loader.loadAll();
    expect(stats.calls).toBe(10);
    expect(stats.paths.every((p) => p.startsWith("/assets/symver/symbols-"))).toBe(true);

    expect(lib.categories).toHaveLength(10);
    expect(lib.all).toHaveLength(160);
    expect(lib.byId.size).toBe(160);

    for (const meta of UNIFIED_SYMBOL_PACK_MANIFEST) {
      const cat = lib.categories.find((c) => c.id === meta.category);
      expect(cat, `missing category ${meta.category}`).toBeDefined();
      expect(cat?.name).toBe(meta.name);
      expect(cat?.symbols).toHaveLength(meta.expectedCount);
      expect(loader.isPackLoaded(meta.category)).toBe(true);
    }

    for (const sym of lib.all) {
      expect(sym.id).toMatch(UNIFIED_SYMBOL_ID_PATTERN);
      const layers = compileUnifiedSymbol(sym.d);
      expect(
        layers.some((l) => !l.cut),
        `${sym.id} has visible layer`,
      ).toBe(true);
      for (const layer of layers) {
        for (const d of layer.paths) {
          const parsed = parsePathData(d);
          expect(parsed.error, `${sym.id} path parse error`).toBeUndefined();
          if (layer.cut) continue;
          for (const [x, y] of parsed.points) {
            expect(x).toBeGreaterThanOrEqual(-0.05);
            expect(x).toBeLessThanOrEqual(UNIFIED_SYMBOL_GRID + 0.05);
            expect(y).toBeGreaterThanOrEqual(-0.05);
            expect(y).toBeLessThanOrEqual(UNIFIED_SYMBOL_GRID + 0.05);
          }
        }
      }
    }
  });

  it("loads single packs on demand, reuses them in loadAll(), and recovers from transient failures", async () => {
    const stats = { calls: 0, paths: [] as string[] };
    const disk = createSymbolDiskFetcher(stats);
    let failNext = true;

    const loader = createUnifiedSymbolLoader({
      fetchText: async (assetPath) => {
        if (failNext) {
          failNext = false;
          throw new Error("temporary failure");
        }
        return disk(assetPath);
      },
    });

    await expect(loader.loadPack("electric")).rejects.toThrow("temporary failure");
    expect(loader.isPackLoaded("electric")).toBe(false);

    const electric = await loader.loadPack("electric");
    expect(electric.symbols).toHaveLength(21);
    expect(stats.calls).toBe(1);
    expect(loader.isPackLoaded("electric")).toBe(true);
    expect(loader.getLoadedSymbol("high-voltage")?.category).toBe("electric");
    expect(loader.getLoadedLibrary()).toBeNull();

    // loadAll() reuses already-fetched electric pack and only fetches the other 9 packs.
    const lib = await loader.loadAll();
    expect(lib.all).toHaveLength(160);
    expect(stats.calls).toBe(10);
    expect(loader.getLoadedLibrary()).toBe(lib);

    // Subsequent loadAll() is a cache hit.
    const again = await loader.loadAll();
    expect(again).toBe(lib);
    expect(stats.calls).toBe(10);
  });

  it("searches symbols by Chinese/English keywords, category, and applies colour-mode tinting", async () => {
    const loader = createUnifiedSymbolLoader({ fetchText: createSymbolDiskFetcher() });
    const lib = await loader.loadAll();

    expect(isSymbolAvailableInMode("monochrome")).toBe(true);
    expect(isSymbolAvailableInMode("bicolor_black_red")).toBe(true);
    expect(isSymbolAvailableInMode("full_color")).toBe(true);

    expect(
      searchUnifiedSymbols(lib, { query: "高压" })
        .slice(0, 3)
        .map((s) => s.id),
    ).toContain("high-voltage");
    expect(searchUnifiedSymbols(lib, { query: "wifi" }).map((s) => s.id)).toContain("wifi");
    expect(searchUnifiedSymbols(lib, { category: "arrows" })).toHaveLength(13);
    expect(
      searchUnifiedSymbols(lib, { category: "warning", query: "禁止 吸烟" }).map((s) => s.id),
    ).toEqual(["no-smoking"]);
    expect(searchUnifiedSymbols(lib, { query: "不存在的符号词" })).toEqual([]);
    expect(searchUnifiedSymbols(null, { query: "高压" })).toEqual([]);

    expect(resolveSymbolColorForMode("#2980B9", "monochrome")).toBe(MONO_BLACK);
    expect(resolveSymbolColorForMode("#D62828", "bicolor_black_red")).toBe(BICOLOR_RED);
    expect(resolveSymbolColorForMode("#FF1111", "bicolor_black_red")).toBe(BICOLOR_RED);
    expect(resolveSymbolColorForMode("#2980B9", "full_color")).toBe("#2980B9");

    const hv = lib.byId.get("high-voltage");
    expect(hv).toBeDefined();
    if (!hv) return;
    expect(renderUnifiedSymbolSvg(hv)).toContain('fill="currentColor"');
    expect(renderUnifiedSymbolSvg(hv, { color: "#2980B9", colorMode: "monochrome" })).toContain(
      'fill="#000000"',
    );
    expect(
      renderUnifiedSymbolSvg(hv, { color: BICOLOR_RED, colorMode: "bicolor_black_red" }),
    ).toContain(`fill="${BICOLOR_RED}"`);
    expect(renderUnifiedSymbolSvg(hv, { color: "#2980B9", colorMode: "full_color" })).toContain(
      'fill="#2980B9"',
    );
  });

  it("draws compiled layers in monochrome and coloured modes via Canvas2D Path2D", async () => {
    const loader = createUnifiedSymbolLoader({ fetchText: createSymbolDiskFetcher() });
    const cat = await loader.loadPack("electric");
    const sym = cat.symbols[0];
    expect(sym).toBeDefined();
    if (!sym) return;

    class MockPath2D {
      readonly d: string;
      constructor(d = "") {
        this.d = d;
      }
      rect(): void {}
      addPath(): void {}
    }

    const prevPath2D = globalThis.Path2D;
    globalThis.Path2D = MockPath2D as unknown as typeof Path2D;
    try {
      const fills: string[] = [];
      const mockCtx = {
        fillStyle: "",
        save() {},
        restore() {},
        translate() {},
        scale() {},
        clip() {},
        fill() {
          fills.push(String(mockCtx.fillStyle));
        },
      };
      const ctx = mockCtx as unknown as CanvasRenderingContext2D;

      drawUnifiedSymbolLayers(ctx, sym.layers, 48, 48, MONO_BLACK);
      expect(fills.length).toBeGreaterThan(0);
      expect(fills.every((c) => c === "#000" || c === "#000000")).toBe(true);

      fills.length = 0;
      drawUnifiedSymbolLayers(ctx, sym.layers, 48, 48, BICOLOR_RED);
      expect(fills.length).toBeGreaterThan(0);
      expect(fills.every((c) => c === BICOLOR_RED)).toBe(true);
    } finally {
      globalThis.Path2D = prevPath2D;
    }
  });
});
