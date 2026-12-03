import { describe, expect, it } from "vitest";
import { BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE } from "./color-ops.ts";
import {
  analyzeDowngradeImpact,
  compareColorModes,
  convertDocumentToColorMode,
  getModeCapabilities,
  isColorAllowedInMode,
  MONO_BLACK,
  MONO_WHITE,
  mapColorToBicolor,
  mapColorToMonochrome,
  removeColorElementsForMode,
} from "./color-rules.ts";
import { createDefaultCropRect } from "./schema.ts";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
  type UnifiedTextObject,
} from "./unified-schema.ts";
import { validateUnifiedDocument } from "./unified-validate.ts";

function makeText(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id: "txt-1",
    type: "text",
    name: "文字",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 30,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Label",
    font_family: "Microsoft YaHei",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "clip",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
    ...overrides,
  };
}

function buildRichFullColorDoc(): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
  doc.background = {
    kind: "image",
    asset_id: "bg-photo-1",
    fit: "cover",
    crop_rect: createDefaultCropRect(),
    filter: { preset: "vivid", brightness: 10, contrast: 5, saturation: 15 },
    opacity: 0.85,
  };
  doc.page_frame = {
    frame_id: "border-ribbon",
    primary_color: "#2266CC",
    secondary_color: "#FFCC00",
    inset_mm: 1.5,
    stroke_scale: 1,
  };
  doc.groups = [
    {
      id: "grp-mixed",
      name: "混合组",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
    {
      id: "grp-color-only",
      name: "纯彩组",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
  ];

  const blackText = makeText({ id: "t-black", parent_id: "grp-mixed", color: "#000000" });
  const redText = makeText({
    id: "t-red",
    parent_id: "grp-mixed",
    color: BICOLOR_RED,
    opacity: 0.8,
    color_deco: {
      ...createDefaultUnifiedTextDeco(),
      style: "shadow_outline",
      stroke_color: "#0055FF",
    },
  });
  const blueBarcode: UnifiedBarcodeObject = {
    id: "bc-blue",
    type: "barcode",
    name: "蓝条码",
    parent_id: null,
    x_mm: 4,
    y_mm: 14,
    width_mm: 24,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "987654",
    symbology: "CODE_128",
    size_mode: "px",
    scale: 2,
    bar_height: 40,
    include_text: false,
    color: "#1144AA",
    options: {},
  };
  const photo: UnifiedImageObject = {
    id: "img-photo",
    type: "image",
    name: "照片",
    parent_id: "grp-color-only",
    x_mm: 32,
    y_mm: 4,
    width_mm: 16,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.9,
    visible: true,
    locked: false,
    asset_id: "photo-1",
    natural_width: 400,
    natural_height: 300,
    fit: "cover",
    crop_rect: createDefaultCropRect(),
    trim_shape: "ellipse",
    transparent_bg: false,
    filter: { preset: "warm_red", brightness: 12, contrast: 0, saturation: 20 },
    bicolor_mode: "threshold",
  };
  const sticker: UnifiedStickerObject = {
    id: "stk-1",
    type: "sticker",
    name: "贴纸",
    parent_id: "grp-color-only",
    x_mm: 52,
    y_mm: 4,
    width_mm: 14,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    sticker_id: "badge-star",
    palette_overrides: { primary: "#FF2222", accent: "#22AA44" },
  };
  const shape: UnifiedShapeObject = {
    id: "sh-green",
    type: "shape",
    name: "绿框",
    parent_id: null,
    x_mm: 4,
    y_mm: 28,
    width_mm: 16,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 1,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#22AA44",
    fill_pattern: "solid",
    stroke_color: "#003388",
    stroke_width_mm: 0.5,
    line_style: "solid",
    dash: [],
  };
  const line: UnifiedLineObject = {
    id: "ln-orange",
    type: "line",
    name: "橙线",
    parent_id: null,
    x_mm: 24,
    y_mm: 30,
    width_mm: 20,
    height_mm: 2,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    stroke_color: "#FF6600",
    stroke_width_mm: 0.5,
    line_style: "solid",
    dash: [],
    start_cap: "none",
    end_cap: "arrow_filled",
    cap_angle: 30,
    cap_length_mm: 2,
  };
  const sym: UnifiedSymbolObject = {
    id: "sym-1",
    type: "symbol",
    name: "符号",
    parent_id: null,
    x_mm: 48,
    y_mm: 28,
    width_mm: 8,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    symbol_id: "warning-sign",
    color: "#E02020",
  };
  const frame: UnifiedFrameObject = {
    id: "fr-1",
    type: "frame",
    name: "边框",
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 80,
    height_mm: 44,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    frame_id: "single",
    stroke_mm: 0.4,
    color: "#000000",
  };
  const tableCellText = makeText({
    id: "tbl-txt-0",
    table_group: "tbl-1",
    table_cell: { row: 0, col: 0 },
    color: "#2244CC",
  });

  doc.objects = [
    blackText,
    redText,
    photo,
    sticker,
    blueBarcode,
    shape,
    line,
    sym,
    frame,
    tableCellText,
  ];
  doc.table_groups = [
    {
      id: "tbl-1",
      rows: 1,
      columns: 1,
      x_mm: 60,
      y_mm: 28,
      width_mm: 18,
      height_mm: 10,
      font_size_mm: 3.5,
      line_width_mm: 0.25,
      line_style: "solid",
      line_color: "#2244CC",
      padding_mm: 1,
      cells: [{ row: 0, col: 0, rowspan: 1, colspan: 1, text: "Cell" }],
    },
  ];
  doc.print_prefs.cut_mode = "half";
  return doc;
}

describe("color-rules", () => {
  it("exposes mode capabilities, palette checks, and color mapping", () => {
    expect(compareColorModes("monochrome", "bicolor_black_red")).toBe("upgrade");
    expect(compareColorModes("full_color", "monochrome")).toBe("downgrade");
    expect(compareColorModes("bicolor_black_red", "bicolor_black_red")).toBe("same");

    const monoCap = getModeCapabilities("monochrome");
    expect(monoCap.allowedPalette).toEqual([MONO_BLACK, MONO_WHITE]);
    expect(monoCap.supportsOpacity).toBe(false);
    expect(monoCap.supportsStickers).toBe(false);

    const biCap = getModeCapabilities("bicolor_black_red");
    expect(biCap.allowedPalette).toEqual([BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE]);
    expect(biCap.supportsColorTextStroke).toBe(true);
    expect(biCap.supportsColorTextShadow).toBe(false);

    expect(isColorAllowedInMode("#000000", "monochrome")).toBe(true);
    expect(isColorAllowedInMode(BICOLOR_RED, "monochrome")).toBe(false);
    expect(isColorAllowedInMode(BICOLOR_RED, "bicolor_black_red")).toBe(true);
    expect(isColorAllowedInMode(BICOLOR_RED, "bicolor_black_red", { barcodeOnly: true })).toBe(
      false,
    );

    expect(mapColorToMonochrome("#F8F8F8", { allowWhite: false })).toBe(MONO_BLACK);
    expect(mapColorToMonochrome("#F8F8F8", { allowWhite: true })).toBe(MONO_WHITE);
    expect(mapColorToBicolor("#E52020")).toBe(BICOLOR_RED);
    expect(mapColorToBicolor("#111111")).toBe(BICOLOR_BLACK);
    expect(mapColorToBicolor("#F7F7F7")).toBe(BICOLOR_WHITE);
  });

  it("handles upgrades and zero-impact downgrades silently without confirmation", () => {
    const mono = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    mono.objects.push(makeText({ id: "t1", color: "#000000" }));
    const up = convertDocumentToColorMode(mono, "full_color");
    expect(up.impact.transition).toBe("upgrade");
    expect(up.impact.requiresConfirmation).toBe(false);
    expect(up.document.color_mode).toBe("full_color");
    expect(validateUnifiedDocument(up.document).issues).toEqual([]);

    const pureBlackFullColor = createDefaultUnifiedDocument({ colorMode: "full_color" });
    pureBlackFullColor.objects.push(makeText({ id: "t-plain", color: "#000000" }));
    const zeroImpact = analyzeDowngradeImpact(pureBlackFullColor, "monochrome");
    expect(zeroImpact.isDowngrade).toBe(true);
    expect(zeroImpact.totalAffected).toBe(0);
    expect(zeroImpact.requiresConfirmation).toBe(false);
  });

  it("downgrades full_color -> monochrome (both convert and remove produce valid v3 docs)", () => {
    const doc = buildRichFullColorDoc();
    const snapBefore = JSON.stringify(doc);

    const impact = analyzeDowngradeImpact(doc, "monochrome");
    expect(impact.requiresConfirmation).toBe(true);
    expect(impact.backgroundAffected).toBe(true);
    expect(impact.backgroundCategory).toBe("background_image");
    expect(impact.pageFrameAffected).toBe(true);
    expect(impact.affectedTableIds).toEqual(["tbl-1"]);
    expect(impact.affectedObjects.map((o) => o.id).sort()).toEqual([
      "bc-blue",
      "img-photo",
      "ln-orange",
      "sh-green",
      "stk-1",
      "sym-1",
      "t-red",
    ]);

    const converted = convertDocumentToColorMode(doc, "monochrome");
    expect(JSON.stringify(doc)).toBe(snapBefore); // pure / immutable
    expect(converted.document.color_mode).toBe("monochrome");
    expect(converted.document.background).toEqual({ kind: "color", color: "#FFFFFF" });
    expect(converted.document.objects).toHaveLength(doc.objects.length);
    const convRed = converted.document.objects.find((o) => o.id === "t-red");
    expect(convRed?.type === "text" && convRed.mono_effect).toBe("outline");
    expect(convRed?.type === "text" && convRed.color_deco.style).toBe("none");
    expect(convRed?.opacity).toBe(1);
    expect(validateUnifiedDocument(converted.document).issues).toEqual([]);

    const removed = removeColorElementsForMode(doc, "monochrome");
    expect(removed.document.color_mode).toBe("monochrome");
    expect(removed.document.background).toEqual({ kind: "color", color: "#FFFFFF" });
    expect(removed.document.page_frame).toBeNull();
    // Black text, black frame, and table cell stay; color objects deleted; empty grp-color-only pruned; 1-member grp-mixed preserved!
    expect(removed.document.objects.map((o) => o.id)).toEqual(["t-black", "fr-1", "tbl-txt-0"]);
    expect(removed.document.groups.map((g) => g.id)).toEqual(["grp-mixed"]);
    expect(removed.prunedGroupIds).toEqual(["grp-color-only"]);
    expect(removed.document.table_groups[0]?.line_color).toBe("#000000");
    expect(validateUnifiedDocument(removed.document).issues).toEqual([]);
  });

  it("downgrades full_color -> bicolor_black_red (convert & remove both valid)", () => {
    const doc = buildRichFullColorDoc();
    const impact = analyzeDowngradeImpact(doc, "bicolor_black_red");
    expect(impact.requiresConfirmation).toBe(true);
    expect(impact.backgroundCategory).toBe("background_image");
    expect(impact.affectedTableIds).toEqual(["tbl-1"]);

    const converted = convertDocumentToColorMode(doc, "bicolor_black_red");
    expect(converted.document.color_mode).toBe("bicolor_black_red");
    expect(converted.document.print_prefs.cut_mode).toBe("full");
    expect(converted.document.background).toEqual({ kind: "color", color: BICOLOR_WHITE });
    const convRed = converted.document.objects.find((o) => o.id === "t-red");
    expect(convRed?.type === "text" && convRed.color_deco.style).toBe("outline");
    const convBc = converted.document.objects.find((o) => o.id === "bc-blue");
    expect(convBc?.type === "barcode" && convBc.color).toBe(BICOLOR_BLACK);
    const convSym = converted.document.objects.find((o) => o.id === "sym-1");
    expect(convSym?.type === "symbol" && convSym.color).toBe(BICOLOR_RED);
    expect(validateUnifiedDocument(converted.document).issues).toEqual([]);

    const removed = removeColorElementsForMode(doc, "bicolor_black_red");
    expect(removed.document.color_mode).toBe("bicolor_black_red");
    expect(removed.document.page_frame).toBeNull();
    expect(removed.document.objects.map((o) => o.id)).toContain("t-black");
    expect(removed.document.objects.map((o) => o.id)).toContain("fr-1");
    expect(removed.document.objects.map((o) => o.id)).not.toContain("img-photo");
    expect(validateUnifiedDocument(removed.document).issues).toEqual([]);
  });

  it("downgrades bicolor_black_red -> monochrome (convert & remove both valid)", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    doc.background = {
      kind: "pattern",
      pattern_id: "stripes-diag",
      primary_color: BICOLOR_RED,
      secondary_color: BICOLOR_WHITE,
      scale: 1,
      rotation_deg: 0,
    };
    doc.page_frame = {
      frame_id: "border-solid",
      primary_color: BICOLOR_RED,
      secondary_color: BICOLOR_BLACK,
      inset_mm: 1,
      stroke_scale: 1,
    };
    doc.objects = [
      makeText({ id: "keep-black", color: BICOLOR_BLACK }),
      makeText({
        id: "red-outline",
        color: BICOLOR_RED,
        color_deco: {
          ...createDefaultUnifiedTextDeco(),
          style: "outline",
          stroke_color: BICOLOR_RED,
        },
      }),
      {
        id: "stk-bi",
        type: "sticker",
        name: "双色贴纸",
        parent_id: null,
        x_mm: 10,
        y_mm: 10,
        width_mm: 12,
        height_mm: 12,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        sticker_id: "warn-01",
        palette_overrides: { primary: BICOLOR_RED, bg: BICOLOR_WHITE },
      } satisfies UnifiedStickerObject,
    ];
    expect(validateUnifiedDocument(doc).issues).toEqual([]);

    const impact = analyzeDowngradeImpact(doc, "monochrome");
    expect(impact.backgroundCategory).toBe("background_pattern");
    expect(impact.pageFrameAffected).toBe(true);
    expect(impact.affectedObjects.map((o) => o.id).sort()).toEqual(["red-outline", "stk-bi"]);

    const converted = convertDocumentToColorMode(doc, "monochrome");
    expect(converted.document.background).toEqual({ kind: "color", color: MONO_WHITE });
    expect(converted.document.page_frame?.primary_color).toBe(MONO_BLACK);
    const stk = converted.document.objects.find((o) => o.id === "stk-bi");
    expect(stk?.type === "sticker" && stk.palette_overrides.primary).toBe(MONO_BLACK);
    expect(validateUnifiedDocument(converted.document).issues).toEqual([]);

    const removed = removeColorElementsForMode(doc, "monochrome");
    expect(removed.document.objects.map((o) => o.id)).toEqual(["keep-black"]);
    expect(removed.document.page_frame).toBeNull();
    expect(validateUnifiedDocument(removed.document).issues).toEqual([]);
  });

  it("preserves luminance contrast across multi-slot color stickers converted to monochrome (UF-13)", () => {
    const stickerPalettes: Readonly<Record<string, Readonly<Record<string, string>>>> = {
      "nature-leaf": { body: "#5BAA6A", accent: "#8CC87A", outline: "#2B2F36" },
      "office-warning": { body: "#F7D154", mark: "#2B2F36", outline: "#2B2F36" },
      "office-star": { body: "#F7D154", outline: "#2B2F36" },
      "celebration-gift": { body: "#E05A4F", accent: "#F7D154", outline: "#2B2F36" },
      "nature-sun": { body: "#F7D154", accent: "#F2A541", outline: "#2B2F36" },
      "food-fruit": { body: "#E05A4F", accent: "#5BAA6A", outline: "#2B2F36" },
      "uniform-dark": { body: "#111111", outline: "#000000" },
      "uniform-mid": { body: "#5BAA6A", accent: "#5BAA6A" },
      "all-light": { body: "#FFFFFF", accent: "#FFF4DC" },
    };

    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const makeSticker = (id: string, stickerId: string): UnifiedStickerObject => ({
      id,
      type: "sticker",
      name: id,
      parent_id: null,
      x_mm: 5,
      y_mm: 5,
      width_mm: 14,
      height_mm: 14,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: stickerId,
      palette_overrides: {},
    });

    doc.objects = Object.keys(stickerPalettes).map((sid) => makeSticker(`stk-${sid}`, sid));

    const converted = convertDocumentToColorMode(doc, "monochrome", {
      stickerDefaultPalette: (sid) => stickerPalettes[sid],
    });
    expect(validateUnifiedDocument(converted.document).issues).toEqual([]);

    const paletteOf = (sid: string): Record<string, string> => {
      const found = converted.document.objects.find((o) => o.id === `stk-${sid}`);
      expect(found?.type).toBe("sticker");
      return found?.type === "sticker" ? found.palette_overrides : {};
    };

    // nature-leaf: bright veins (accent) stay white, leaf body & outline stay black
    expect(paletteOf("nature-leaf")).toEqual({
      body: MONO_BLACK,
      accent: MONO_WHITE,
      outline: MONO_BLACK,
    });
    // office-warning: bright triangle body white, exclamation mark & outline black
    expect(paletteOf("office-warning")).toEqual({
      body: MONO_WHITE,
      mark: MONO_BLACK,
      outline: MONO_BLACK,
    });
    // office-star: yellow fill white, dark outline black
    expect(paletteOf("office-star")).toEqual({
      body: MONO_WHITE,
      outline: MONO_BLACK,
    });
    // celebration-gift: bright ribbon white, red box & outline black
    expect(paletteOf("celebration-gift")).toEqual({
      body: MONO_BLACK,
      accent: MONO_WHITE,
      outline: MONO_BLACK,
    });
    // nature-sun: yellow disc white, rays & outline black
    expect(paletteOf("nature-sun")).toEqual({
      body: MONO_WHITE,
      accent: MONO_BLACK,
      outline: MONO_BLACK,
    });
    // food-fruit: brighter leaf accent white, red fruit & outline black
    expect(paletteOf("food-fruit")).toEqual({
      body: MONO_BLACK,
      accent: MONO_WHITE,
      outline: MONO_BLACK,
    });

    // Edge cases: uniform or near-black stay solid black; all-light darkens darkest slot so visible
    expect(paletteOf("uniform-dark")).toEqual({ body: MONO_BLACK, outline: MONO_BLACK });
    expect(paletteOf("uniform-mid")).toEqual({ body: MONO_BLACK, accent: MONO_BLACK });
    expect(paletteOf("all-light")).toEqual({ body: MONO_WHITE, accent: MONO_BLACK });
  });
});
