import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, migrateV1ToV3 } from "../model/index.ts";
import {
  buildFontFamilyStack,
  createFontAvailabilityProbe,
  findMissingDocumentFonts,
} from "../shared-mono/editor-fonts.ts";
import {
  DEFAULT_UNIFIED_FONT_FAMILY,
  getUnifiedBuiltinFontCatalog,
  getUnifiedBuiltinFontOptions,
  getUnifiedFontDisplayLabel,
  mergeUnifiedFontOptions,
  normalizeUnifiedFontFamilyInput,
} from "./unified-fonts.ts";
import { createUnifiedObject } from "./unified-object-factory.ts";

describe("unified-fonts single source of truth (P-12, UF-06)", () => {
  it("creates new text and datetime objects with cross-platform default font that triggers zero missing-font warnings on Linux, macOS, and Windows", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const txt = createUnifiedObject("text", doc);
    const dt = createUnifiedObject("datetime", doc);

    expect(txt.font_family).toBe(DEFAULT_UNIFIED_FONT_FAMILY);
    expect(dt.font_family).toBe(DEFAULT_UNIFIED_FONT_FAMILY);
    expect(txt.font_family).toBe("system-ui");

    // Simulate real Linux/macOS/Windows probes where Microsoft YaHei is absent on Linux/macOS.
    const linuxInstalled = new Set(["noto sans cjk sc", "dejavu sans", "liberation sans"]);
    const baseWidth = (spec: string, text: string): number => {
      if (spec.endsWith("sans-serif")) return 100 + text.length;
      if (spec.endsWith("monospace")) return 180 + text.length;
      if (spec.endsWith("serif")) return 120 + text.length;
      return 100 + text.length;
    };
    const linuxProbe = createFontAvailabilityProbe({
      platform: "linux",
      measureTextWidth: (spec, text) => {
        const m = spec.match(/"([^"]+)"/);
        if (m?.[1] && linuxInstalled.has(m[1].toLowerCase())) return 145 + text.length;
        return baseWidth(spec, text);
      },
    });

    expect(linuxProbe.isAvailable("Microsoft YaHei")).toBe(false);
    expect(linuxProbe.isAvailable(txt.font_family)).toBe(true);
    expect(
      findMissingDocumentFonts(
        {
          objects: [
            { type: "text", hidden: false, font_family: txt.font_family },
            { type: "datetime", hidden: false, font_family: dt.font_family },
          ],
        } as never,
        { isAvailable: (fam) => linuxProbe.isAvailable(fam) },
      ),
    ).toEqual([]);

    // Render-time fallback stacks still include each OS's preferred CJK/Latin sans faces.
    expect(buildFontFamilyStack(txt.font_family, { platform: "linux" })).toContain(
      '"Noto Sans CJK SC"',
    );
    expect(buildFontFamilyStack(txt.font_family, { platform: "windows" })).toContain(
      '"Microsoft YaHei"',
    );
    expect(buildFontFamilyStack(txt.font_family, { platform: "macos" })).toContain('"PingFang SC"');
  });

  it("does not alter font_family on existing migrated v1 documents", () => {
    const migrated = migrateV1ToV3({
      schema_version: 1,
      width_mm: 60,
      height_mm: 24,
      dpi: 360,
      orientation: "landscape",
      length_mode: "fixed",
      margins_mm: { top: 1, right: 1, bottom: 1, left: 1 },
      margin_uniform: true,
      objects: [
        {
          id: "legacy_txt",
          type: "text",
          text: "Legacy",
          x_mm: 2,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          rotation: 0,
        },
      ],
    });
    const first = migrated.objects[0];
    expect(first?.type === "text" && first.font_family).toBe("Microsoft YaHei");
  });

  it("exposes a single deduplicated catalog starting with cross-platform generics and merges custom fonts", () => {
    const linuxCatalog = getUnifiedBuiltinFontCatalog({
      platform: "linux",
      isAvailable: (fam) =>
        fam === "Noto Sans CJK SC" || fam === "DejaVu Sans" || fam === "DejaVu Sans Mono",
    });
    expect(linuxCatalog.slice(0, 4).map((item) => item.family)).toEqual([
      "system-ui",
      "sans-serif",
      "serif",
      "monospace",
    ]);
    expect(linuxCatalog.slice(0, 4).every((item) => item.source === "generic")).toBe(true);
    expect(linuxCatalog.map((item) => item.family)).toContain("Noto Sans CJK SC");
    expect(linuxCatalog.map((item) => item.family)).not.toContain("Microsoft YaHei");

    const options = getUnifiedBuiltinFontOptions({
      platform: "linux",
      isAvailable: (fam) => fam === "Noto Sans CJK SC",
    });
    expect(options.map((o) => o.family)).toEqual([
      "system-ui",
      "sans-serif",
      "serif",
      "monospace",
      "Noto Sans CJK SC",
    ]);

    const merged = mergeUnifiedFontOptions(options, [
      { family: "noto sans cjk sc", label: "Duplicate" },
      { family: "Brand Sans", label: "品牌字体" },
    ]);
    expect(merged.map((o) => o.family)).toEqual([
      "system-ui",
      "sans-serif",
      "serif",
      "monospace",
      "Noto Sans CJK SC",
      "Brand Sans",
    ]);
  });

  it("sanitizes custom font family names and maps generic display labels", () => {
    expect(normalizeUnifiedFontFamilyInput('  "Noto Sans\\nSC"  ')).toBe("Noto SansnSC");
    expect(normalizeUnifiedFontFamilyInput("  PingFang SC  ")).toBe("PingFang SC");
    expect(normalizeUnifiedFontFamilyInput('""   ')).toBe("");
    expect(getUnifiedFontDisplayLabel("system-ui")).toBe("系统默认");
    expect(getUnifiedFontDisplayLabel("sans-serif")).toBe("系统无衬线");
    expect(getUnifiedFontDisplayLabel("serif")).toBe("系统衬线");
    expect(getUnifiedFontDisplayLabel("monospace")).toBe("系统等宽");
    expect(getUnifiedFontDisplayLabel("Noto Sans CJK SC")).toBe("思源黑体");
  });
});
