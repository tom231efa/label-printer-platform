import { describe, expect, it } from "vitest";
import { resolveUnifiedTapePreview } from "../canvas/guides/tape-preview.ts";
import { BUILTIN_LAYOUT_STYLES, styleMediaCompatibility } from "../features/layouts/index.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import { buildLayoutMediaContext, buildTapePreviewInput } from "./unified-device-context.ts";

function findStyle(id: string) {
  const style = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!style) throw new Error(`missing style ${id}`);
  return style;
}

function makePrinter(overrides: Partial<PrinterSummary>): PrinterSummary {
  return {
    id: "p-1",
    name: "Test Printer",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    ...overrides,
  };
}

function makeCaps(
  adapter: string,
  loadedMedia?: Record<string, unknown>,
): PrinterPrintCapabilities {
  return {
    adapter,
    model: "Test",
    native: true,
    default_settings: {},
    modes: [],
    fields: {},
    ...(loadedMedia ? { loaded_media: loadedMedia } : {}),
  } as unknown as PrinterPrintCapabilities;
}

describe("buildLayoutMediaContext (V-01)", () => {
  it("resolves Brother PT laminated tape from appearance.kind instead of Chinese media_name", () => {
    const printer = makePrinter({
      adapter: "brother_raster",
      model: "PT-P950NW",
      media_width_mm: 24,
      supply: { kind: "tape", kind_name: "覆膜带", width_mm: 24 },
    });
    const media: PrinterMediaResponse = {
      source: "brother_raster_status",
      recognized: true,
      media_type: 1,
      media_name: "覆膜带",
      width_mm: 24,
      length_mm: null,
      appearance: {
        kind: "tape",
        kind_name: "覆膜带",
        width_mm: 24,
        tape: { code: 1, name: "白色", rgb: "#ffffff", finish: "plain" },
        text: { code: 8, name: "黑色", rgb: "#000000", finish: "plain" },
      },
    };
    const caps = makeCaps("brother_raster", media as unknown as Record<string, unknown>);

    const ctx = buildLayoutMediaContext(printer, caps, media);
    expect(ctx).toEqual({
      adapter: "brother_raster",
      widthMm: 24,
      lengthMm: null,
      mediaKind: "tape",
      mediaType: 1,
    });

    for (const id of ["general", "address", "barcode", "cable_wrap", "faceplate", "patch_panel"]) {
      expect(styleMediaCompatibility(findStyle(id), ctx).compatible, id).toBe(true);
    }
    expect(styleMediaCompatibility(findStyle("heat_shrink"), ctx).compatible).toBe(false);
    expect(styleMediaCompatibility(findStyle("die_cut"), ctx).compatible).toBe(false);
    expect(styleMediaCompatibility(findStyle("diecut_flag"), ctx).compatible).toBe(false);
  });

  it("handles Brother PT heat-shrink tube, flag, ribbon, fabric, flexible, and self-laminating", () => {
    const printer = makePrinter({ adapter: "brother_raster", model: "PT-P950NW" });

    const tubeCtx = buildLayoutMediaContext(printer, makeCaps("brother_raster"), {
      source: "brother_raster_status",
      recognized: true,
      media_type: 0x11,
      media_name: "热缩管 2:1",
      width_mm: 11.7,
      appearance: { kind: "tube", kind_name: "热缩管 2:1", width_mm: 11.7 },
    });
    expect(tubeCtx?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(findStyle("heat_shrink"), tubeCtx).compatible).toBe(true);
    expect(styleMediaCompatibility(findStyle("cable_flag"), tubeCtx).compatible).toBe(false);

    const flagCtx = buildLayoutMediaContext(printer, makeCaps("brother_raster"), {
      source: "brother_raster_status",
      recognized: true,
      media_type: 0x13,
      media_name: "FLe 模切旗帜",
      width_mm: 21,
      length_mm: 45,
      appearance: { kind: "flag", width_mm: 21 },
    });
    expect(flagCtx?.mediaKind).toBe("flag");
    expect(styleMediaCompatibility(findStyle("diecut_flag"), flagCtx).compatible).toBe(true);

    // Self-laminating (0x16) falls back to code inference when appearance.kind defaulted to "tape".
    const selfLamCtx = buildLayoutMediaContext(printer, makeCaps("brother_raster"), {
      source: "brother_raster_status",
      recognized: true,
      media_type: 0x16,
      media_name: "自覆膜标签带",
      width_mm: 24,
      appearance: { kind: "tape", width_mm: 24 },
    });
    expect(selfLamCtx?.mediaKind).toBe("self_laminating");
    expect(styleMediaCompatibility(findStyle("self_laminating"), selfLamCtx).compatible).toBe(true);
  });

  it("covers Epson LabelWorks tape, tube, die-cut, round die-cut, ribbon, and self-laminating", () => {
    const printer = makePrinter({ adapter: "epson_labelworks", model: "LW-Z5000" });

    const tapeCtx = buildLayoutMediaContext(printer, makeCaps("epson_labelworks"), {
      source: "epson_labelworks_status",
      recognized: true,
      media_type: 0,
      media_name: "常规标签带",
      width_mm: 24,
      appearance: { kind: "tape", kind_name: "常规标签带", width_mm: 24 },
    });
    expect(tapeCtx?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(findStyle("general"), tapeCtx).compatible).toBe(true);

    const tube82Ctx = buildLayoutMediaContext(printer, makeCaps("epson_labelworks"), {
      source: "epson_labelworks_status",
      recognized: true,
      media_type: 82,
      media_name: "套管",
      width_mm: 12,
      appearance: { kind: "tape", width_mm: 12 },
    });
    expect(tube82Ctx?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(findStyle("pvc_tube"), tube82Ctx).compatible).toBe(true);

    const roundCutCtx = buildLayoutMediaContext(printer, makeCaps("epson_labelworks"), {
      source: "epson_labelworks_status",
      recognized: true,
      media_type: 96,
      media_name: "圆形模切标签",
      width_mm: 24,
      appearance: { kind: "die_cut", width_mm: 24 },
    });
    expect(roundCutCtx?.mediaKind).toBe("die_cut_round");
    expect(styleMediaCompatibility(findStyle("die_cut"), roundCutCtx).compatible).toBe(true);
  });

  it("normalizes Brother QL/QL2 continuous, rectangular die-cut, round die-cut, and no_media", () => {
    const ql = makePrinter({ adapter: "brother_ql", model: "QL-820NWB" });
    const contCtx = buildLayoutMediaContext(ql, makeCaps("brother_ql"), {
      source: "brother_ql_status",
      recognized: true,
      media_type: 0x0a,
      media_name: "连续卷 62 mm",
      kind: "continuous",
      shape: "continuous",
      width_mm: 62,
      length_mm: null,
    });
    expect(contCtx?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(findStyle("address"), contCtx).compatible).toBe(true);

    const dieCutCtx = buildLayoutMediaContext(ql, makeCaps("brother_ql"), {
      source: "brother_ql_status",
      recognized: true,
      media_type: 0x0b,
      media_name: "模切标签 29×90 mm",
      kind: "die_cut",
      shape: "rectangular",
      width_mm: 29,
      length_mm: 90,
      appearance: { kind: "die_cut", width_mm: 29 },
    });
    expect(dieCutCtx?.mediaKind).toBe("die_cut");
    expect(styleMediaCompatibility(findStyle("die_cut"), dieCutCtx).compatible).toBe(true);
    expect(styleMediaCompatibility(findStyle("cable_flag"), dieCutCtx).compatible).toBe(false);

    const roundCtx = buildLayoutMediaContext(
      makePrinter({ adapter: "brother_ql2", model: "QL-2150NWB" }),
      makeCaps("brother_ql2"),
      {
        source: "brother_ql2_status",
        recognized: true,
        media_type: 0x0b,
        media_name: "模切标签 Ø58 mm",
        kind: "die_cut",
        shape: "round",
        width_mm: 58,
        length_mm: 58,
      },
    );
    expect(roundCtx?.mediaKind).toBe("die_cut_round");
    expect(styleMediaCompatibility(findStyle("die_cut"), roundCtx).compatible).toBe(true);

    const emptyCtx = buildLayoutMediaContext(ql, makeCaps("brother_ql"), {
      source: "brother_ql_status",
      recognized: false,
      media_type: null,
      media_name: "未装标签卷",
      kind: "no_media",
      width_mm: null,
      length_mm: null,
    });
    expect(emptyCtx).toBeNull();
  });

  it("handles Brother TD/RJ, FBPL, and VC-500W continuous and die-cut supplies", () => {
    const tdrj = makePrinter({ adapter: "brother_tdrj", model: "TD-4550DNWB" });
    const tdrjCont = buildLayoutMediaContext(tdrj, makeCaps("brother_tdrj"), {
      source: "brother_tdrj_status",
      recognized: true,
      media_type: 0x4a,
      media_name: "58mm",
      kind: "continuous",
      width_mm: 58,
      appearance: { kind: "tape", width_mm: 58 },
    });
    expect(tdrjCont?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(findStyle("general"), tdrjCont).compatible).toBe(true);

    const tdrjDie = buildLayoutMediaContext(tdrj, makeCaps("brother_tdrj"), {
      source: "brother_tdrj_status",
      recognized: true,
      media_type: 0x4b,
      media_name: "102mm x 152mm",
      kind: "die_cut",
      width_mm: 102,
      length_mm: 152,
      appearance: { kind: "die_cut", width_mm: 102 },
    });
    expect(tdrjDie?.mediaKind).toBe("die_cut");
    expect(styleMediaCompatibility(findStyle("die_cut"), tdrjDie).compatible).toBe(true);

    const vc = makePrinter({ adapter: "brother_vc500w", model: "VC-500W" });
    const vcCtx = buildLayoutMediaContext(vc, makeCaps("brother_vc500w"), {
      source: "brother_vc500w_xml",
      recognized: true,
      media_type: null,
      media_name: "50 mm 全彩连续卷",
      width_mm: 50,
      length_mm: null,
      appearance: { kind: "tape", width_mm: 50 },
    });
    expect(vcCtx?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(findStyle("general"), vcCtx).compatible).toBe(true);

    const fbpl = makePrinter({ adapter: "brother_fbpl", model: "TD-4420TN" });
    const fbplCtx = buildLayoutMediaContext(fbpl, makeCaps("brother_fbpl"), {
      source: "brother_fbpl_status",
      recognized: false,
      media_type: null,
      media_name: null,
      width_mm: null,
      length_mm: null,
      appearance: { kind: "tape", width_mm: null },
    });
    expect(fbplCtx?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(findStyle("general"), fbplCtx).compatible).toBe(true);
  });

  it("falls back to capabilities.loaded_media or printer.supply when live media is absent", () => {
    const printer = makePrinter({
      adapter: "brother_raster",
      model: "PT-P950NW",
      media_width_mm: 18,
      supply: { kind: "ribbon", kind_name: "缎带", width_mm: 18 },
    });
    const ctx = buildLayoutMediaContext(printer, makeCaps("brother_raster"), null);
    expect(ctx?.mediaKind).toBe("ribbon");
    expect(styleMediaCompatibility(findStyle("ribbon_repeat"), ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(findStyle("barcode"), ctx).compatible).toBe(false);
  });
});

describe("buildTapePreviewInput (V-07)", () => {
  it("returns null when preview is disabled", () => {
    const media: PrinterMediaResponse = {
      source: "epson_labelworks_status",
      recognized: true,
      appearance: {
        kind: "tape",
        width_mm: 24,
        tape: { code: 0, name: "黑色", rgb: "#000000", finish: "plain" },
        text: { code: 0xc0, name: "白色", rgb: "#ffffff", finish: "plain" },
      },
    };
    expect(buildTapePreviewInput(false, null, media)).toBeNull();
  });

  it("reads nested appearance.tape/text/finish and activates dark-surface preview", () => {
    const media: PrinterMediaResponse = {
      source: "epson_labelworks_status",
      recognized: true,
      media_type: 0,
      media_name: "常规标签带",
      width_mm: 24,
      appearance: {
        kind: "tape",
        kind_name: "常规标签带",
        width_mm: 24,
        tape: { code: 0, name: "黑色", rgb: "#000000", finish: "plain" },
        text: { code: 0, name: "黑色", rgb: "#000000", finish: "plain" },
      },
    };
    const input = buildTapePreviewInput(true, null, media);
    expect(input).not.toBeNull();
    expect(input?.tapeRgb).toBe("#000000");
    expect(input?.inkRgb).toBe("#000000");
    expect(input?.finish).toBe("plain");

    const resolved = resolveUnifiedTapePreview(input, "monochrome");
    expect(resolved.active).toBe(true);
    expect(resolved.darkSurface).toBe(true);
    expect(resolved.tapeRgb).toBe("#000000");
    expect(resolved.inkRgb).toBe("#000000");
    expect(resolved.label).toBe("黑底 / 黑色字");
  });

  it("supports clear, matte_clear, and metallic finishes from nested capabilities.loaded_media.appearance", () => {
    const clearCaps = makeCaps("brother_raster", {
      width_mm: 12,
      appearance: {
        kind: "tape",
        width_mm: 12,
        tape: { code: 3, name: "透明", rgb: "#eefbfe", finish: "clear" },
        text: { code: 1, name: "白色", rgb: "#ffffff", finish: "plain" },
      },
    });
    const clearInput = buildTapePreviewInput(true, clearCaps, null);
    expect(clearInput?.finish).toBe("clear");
    const clearResolved = resolveUnifiedTapePreview(clearInput, "monochrome");
    expect(clearResolved.active).toBe(true);
    expect(clearResolved.isClear).toBe(true);
    expect(clearResolved.inkRgb).toBe("#ffffff");

    const metallicMedia: PrinterMediaResponse = {
      source: "brother_raster_status",
      recognized: true,
      appearance: {
        kind: "tape",
        width_mm: 24,
        tape: { code: 35, name: "缎面金", rgb: "#fddc77", finish: "metallic" },
        text: { code: 8, name: "黑色", rgb: "#000000", finish: "plain" },
      },
    };
    const metallicResolved = resolveUnifiedTapePreview(
      buildTapePreviewInput(true, null, metallicMedia),
      "monochrome",
    );
    expect(metallicResolved.active).toBe(true);
    expect(metallicResolved.finish).toBe("metallic");
    expect(metallicResolved.tapeRgb).toBe("#fddc77");
  });

  it("ignores Brother 'other' and 'special' finishes so unknown colours do not tint the canvas", () => {
    const otherMedia: PrinterMediaResponse = {
      source: "brother_raster_status",
      recognized: true,
      appearance: {
        kind: "tape",
        width_mm: 12,
        tape: { code: 2, name: "其他", rgb: "#fffefe", finish: "other" },
        text: { code: 2, name: "其他", rgb: "#000001", finish: "other" },
      },
    };
    const input = buildTapePreviewInput(true, null, otherMedia);
    expect(input?.tapeRgb).toBeUndefined();
    expect(input?.inkRgb).toBeUndefined();
    const resolved = resolveUnifiedTapePreview(input, "monochrome");
    expect(resolved.active).toBe(false);
  });

  it("keeps backward compatibility with flat tape_rgb/ink_rgb/finish payloads", () => {
    const flatMedia: PrinterMediaResponse = {
      source: "test",
      recognized: true,
      appearance: {
        tape_rgb: "#ffd400",
        ink_rgb: "#000000",
        finish: "plain",
      },
    };
    const input = buildTapePreviewInput(true, null, flatMedia);
    expect(input?.tapeRgb).toBe("#ffd400");
    expect(input?.inkRgb).toBe("#000000");
    const resolved = resolveUnifiedTapePreview(input, "monochrome");
    expect(resolved.active).toBe(true);
    expect(resolved.tapeRgb).toBe("#ffd400");
  });
});
