import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { build } from "vite";
import { describe, expect, it } from "vitest";
import { t, ZH_CN } from "../i18n/index.ts";
import { isAllowedBicolorColor, isColorAllowedInMode } from "../model/index.ts";
import {
  createUnifiedAssetRegistry,
  createUnifiedSymbolLoader,
  getAssetModeSummary,
  getUnifiedPattern,
  getUnifiedSticker,
  isPatternAvailableInMode,
  isStickerAvailableInMode,
  listUnifiedPatterns,
  listUnifiedStickers,
  resolveUnifiedPatternDefaults,
  resolveUnifiedStickerPalette,
  STICKER_CATEGORIES,
  UNIFIED_BUILTIN_TEMPLATES,
  UNIFIED_CATALOG_COUNTS,
  UNIFIED_FRAMES,
  UNIFIED_PATTERNS,
  UNIFIED_STICKERS,
  UNIFIED_SYMBOL_PACK_MANIFEST,
  UNIFIED_TEMPLATE_CATEGORIES,
} from "./unified-catalog.ts";

const COLOR_EDITOR_ROOT = path.resolve(import.meta.dirname, "../..");
const CONFIG_FILE = path.join(COLOR_EDITOR_ROOT, "vite.config.ts");
const WEB_DIR = path.resolve(COLOR_EDITOR_ROOT, "../../web");

describe("unified built-in asset catalog facade", () => {
  it("reports complete original asset totals across all 5 resource classes", () => {
    expect(UNIFIED_CATALOG_COUNTS).toEqual({
      templates: 64,
      symbols: 160,
      frames: 32,
      monoFrames: 20,
      colorFrames: 12,
      stickers: 40,
      patterns: 12,
    });

    expect(getAssetModeSummary("monochrome")).toEqual({
      colorMode: "monochrome",
      totalTemplates: 64,
      modeTemplates: 35,
      compatibleTemplates: 35,
      symbols: 160,
      pageFrames: 20,
      objectFrames: 20,
      stickers: 0,
      patterns: 0,
      supportsStickers: false,
      supportsPatterns: false,
      supportsColorFrames: false,
    });

    expect(getAssetModeSummary("bicolor_black_red")).toEqual({
      colorMode: "bicolor_black_red",
      totalTemplates: 64,
      modeTemplates: 4,
      compatibleTemplates: 39,
      symbols: 160,
      pageFrames: 32,
      objectFrames: 20,
      stickers: 40,
      patterns: 12,
      supportsStickers: true,
      supportsPatterns: true,
      supportsColorFrames: true,
    });

    expect(getAssetModeSummary("full_color")).toEqual({
      colorMode: "full_color",
      totalTemplates: 64,
      modeTemplates: 8,
      compatibleTemplates: 47,
      symbols: 160,
      pageFrames: 32,
      objectFrames: 20,
      stickers: 40,
      patterns: 12,
      supportsStickers: true,
      supportsPatterns: true,
      supportsColorFrames: true,
    });
  });

  it("filters 40 stickers and 12 patterns by colour mode, category, and query with mode-safe colours", () => {
    expect(isStickerAvailableInMode("monochrome")).toBe(false);
    expect(isStickerAvailableInMode("bicolor_black_red")).toBe(true);
    expect(isStickerAvailableInMode("full_color")).toBe(true);

    expect(listUnifiedStickers({ colorMode: "monochrome" })).toEqual([]);
    expect(listUnifiedStickers({ colorMode: "bicolor_black_red" })).toHaveLength(40);
    expect(listUnifiedStickers({ colorMode: "full_color" })).toHaveLength(40);
    for (const cat of STICKER_CATEGORIES) {
      expect(listUnifiedStickers({ colorMode: "full_color", category: cat })).toHaveLength(8);
    }
    expect(
      listUnifiedStickers({ colorMode: "full_color", query: "易碎", resolveLabel: t }).map(
        (s) => s.id,
      ),
    ).toEqual(["symbols-fragile"]);

    const heart = getUnifiedSticker("symbols-heart");
    expect(heart).toBeDefined();
    if (heart) {
      const biPalette = resolveUnifiedStickerPalette(heart, "bicolor_black_red", {
        body: "#2980B9",
        unknown: "#123456",
      });
      expect(biPalette).not.toHaveProperty("unknown");
      for (const c of Object.values(biPalette)) {
        expect(isAllowedBicolorColor(c), c).toBe(true);
      }

      const monoPalette = resolveUnifiedStickerPalette(heart, "monochrome");
      for (const c of Object.values(monoPalette)) {
        expect(isColorAllowedInMode(c, "monochrome"), c).toBe(true);
      }

      const fullPalette = resolveUnifiedStickerPalette(heart, "full_color", { body: "#123456" });
      expect(fullPalette.body).toBe("#123456");
    }

    expect(isPatternAvailableInMode("monochrome")).toBe(false);
    expect(isPatternAvailableInMode("bicolor_black_red")).toBe(true);
    expect(isPatternAvailableInMode("full_color")).toBe(true);

    expect(listUnifiedPatterns({ colorMode: "monochrome" })).toEqual([]);
    expect(listUnifiedPatterns({ colorMode: "bicolor_black_red" })).toHaveLength(12);
    expect(listUnifiedPatterns({ colorMode: "full_color" })).toHaveLength(12);
    expect(
      listUnifiedPatterns({ colorMode: "full_color", query: "波点", resolveLabel: t }).map(
        (p) => p.id,
      ),
    ).toEqual(["pattern-dots"]);

    const dots = getUnifiedPattern("pattern-dots");
    expect(dots).toBeDefined();
    if (dots) {
      expect(resolveUnifiedPatternDefaults(dots, "monochrome")).toBeNull();
      const bi = resolveUnifiedPatternDefaults(dots, "bicolor_black_red");
      expect(bi).toEqual(dots.bicolorDefaults);
      expect(resolveUnifiedPatternDefaults(dots, "full_color")).toEqual(dots.defaults);
    }
  });

  it("provides a unified asset registry and complete i18n coverage across every asset labelKey", async () => {
    const symLoader = createUnifiedSymbolLoader({
      fetchText: async (assetPath) => {
        const name = assetPath.split("/").pop() ?? "";
        return fs.readFileSync(path.join(WEB_DIR, name), "utf8");
      },
    });
    const symLib = await symLoader.loadAll();
    const registry = createUnifiedAssetRegistry(symLib);

    for (const s of UNIFIED_STICKERS) expect(registry.getSticker(s.id)).toBe(s);
    for (const p of UNIFIED_PATTERNS) expect(registry.getPattern(p.id)).toBe(p);
    for (const f of UNIFIED_FRAMES) {
      expect(registry.getFrame(f.id)).toBe(f);
      expect(registry.getUnifiedFrame(f.id)).toBe(f);
    }
    expect(registry.getSymbol("high-voltage")?.id).toBe("high-voltage");

    const allLabelKeys = [
      ...UNIFIED_TEMPLATE_CATEGORIES.map((c) => c.labelKey),
      ...UNIFIED_SYMBOL_PACK_MANIFEST.map((p) => p.labelKey),
      ...UNIFIED_FRAMES.map((f) => f.labelKey),
      ...UNIFIED_STICKERS.map((s) => s.labelKey),
      ...UNIFIED_PATTERNS.map((p) => p.labelKey),
      ...UNIFIED_BUILTIN_TEMPLATES.map((tpl) => tpl.labelKey).filter(
        (k): k is string => k !== null,
      ),
    ];
    for (const key of allLabelKeys) {
      expect(ZH_CN[key], `missing i18n label ${key}`).toBeTruthy();
      expect(t(key)).not.toBe(key);
    }
  });

  it("bundles unified-catalog via Vite without emitting or inlining mono JSON assets", async () => {
    const virtualId = "\0unified-catalog-build-verify";
    const outDir = fs.mkdtempSync(path.join(os.tmpdir(), "unified-catalog-vite-build-"));
    try {
      await build({
        configFile: CONFIG_FILE,
        root: COLOR_EDITOR_ROOT,
        logLevel: "silent",
        plugins: [
          {
            name: "unified-catalog-virtual-entry",
            resolveId(id) {
              return id === virtualId ? virtualId : null;
            },
            load(id) {
              if (id !== virtualId) return null;
              return 'export * as unifiedCatalog from "./src/assets/unified-catalog.ts";\n';
            },
          },
        ],
        build: {
          outDir,
          emptyOutDir: true,
          manifest: "manifest.json",
          rolldownOptions: {
            input: { verify: virtualId },
          },
        },
      });

      const manifest = JSON.parse(
        fs.readFileSync(path.join(outDir, "manifest.json"), "utf8"),
      ) as Record<string, { file: string; assets?: string[] }>;

      const emittedFiles: string[] = [];
      for (const entry of Object.values(manifest)) {
        emittedFiles.push(entry.file);
        for (const asset of entry.assets ?? []) emittedFiles.push(asset);
      }
      expect(emittedFiles.length).toBeGreaterThan(0);
      const allowedBuildExtensions = new Set([".js", ".css", ".svg", ".woff2"]);
      for (const file of emittedFiles) {
        expect(file.endsWith(".json"), `unexpected JSON asset in manifest: ${file}`).toBe(false);
        expect(
          allowedBuildExtensions.has(path.extname(file)),
          `disallowed manifest extension for build.rs: ${file}`,
        ).toBe(true);
      }

      const jsFiles = emittedFiles.filter((file) => file.endsWith(".js"));
      expect(jsFiles.length).toBeGreaterThan(0);
      const bundleCode = jsFiles
        .map((file) => fs.readFileSync(path.join(outDir, file), "utf8"))
        .join("\n");
      // Mono template/symbol JSON payloads must NOT be inlined or base64-encoded into JS bundles.
      expect(bundleCode).not.toContain("data:application/json");
      expect(bundleCode).not.toContain("食品留样 · 48 小时");
      expect(bundleCode).not.toContain("非专业人员禁止操作");
      expect(bundleCode).not.toContain("t-sample");
      expect(bundleCode).not.toContain("high-voltage");
      expect(bundleCode).not.toContain("G 4 24 4 46 42 2 42");
    } finally {
      fs.rmSync(outDir, { recursive: true, force: true });
    }
  }, 30_000);
});
