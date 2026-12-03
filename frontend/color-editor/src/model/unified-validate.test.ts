import { describe, expect, it } from "vitest";
import { BICOLOR_RED } from "./color-ops.ts";
import { createDefaultCropRect, createDefaultImageFilter } from "./schema.ts";
import {
  createDefaultDateTimeOffset,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  inferMarginPreset,
  type UnifiedBarcodeObject,
  type UnifiedDateTimeObject,
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedTableGroup,
  type UnifiedTextObject,
} from "./unified-schema.ts";
import {
  assertValidUnifiedDocument,
  extractUnifiedAssetReferences,
  validateUnifiedDocument,
} from "./unified-validate.ts";

const TINY_PNG_DATA_URL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

function makeBaseText(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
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
    content: "Hello",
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

function makeBaseBarcode(overrides: Partial<UnifiedBarcodeObject> = {}): UnifiedBarcodeObject {
  return {
    id: "bc-1",
    type: "barcode",
    name: "条码",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 30,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "12345678",
    symbology: "CODE_128",
    size_mode: "px",
    scale: 3,
    bar_height: 60,
    include_text: false,
    color: "#000000",
    options: {},
    ...overrides,
  };
}

function makeBaseDateTime(overrides: Partial<UnifiedDateTimeObject> = {}): UnifiedDateTimeObject {
  const { content: _c, type: _t, ...common } = makeBaseText({ id: "dt-1", name: "日期" });
  return {
    ...common,
    type: "datetime",
    dt_format: "YYYY-MM-DD",
    dt_update_mode: "manual",
    dt_fixed_value: "2024-02-29 12:30:00",
    dt_offset: createDefaultDateTimeOffset(),
    dt_offset_field: "",
    dt_offset_field_unit: "days",
    dt_offset_field_sign: 1,
    dt_half_width: true,
    ...overrides,
  };
}

describe("unified-validate", () => {
  it("accepts default documents for all 3 color modes and infers margin presets", () => {
    for (const mode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({ colorMode: mode });
      const res = validateUnifiedDocument(doc);
      expect(res.issues).toEqual([]);
      expect(res.valid).toBe(true);
      expect(() => assertValidUnifiedDocument(doc)).not.toThrow();
    }
    expect(inferMarginPreset({ top: 0, right: 0, bottom: 0, left: 0 })).toBe("none");
    expect(inferMarginPreset({ top: 1, right: 1, bottom: 1, left: 1 })).toBe("small");
    expect(inferMarginPreset({ top: 2, right: 2, bottom: 2, left: 2 })).toBe("custom");
    expect(inferMarginPreset({ top: 4, right: 4, bottom: 4, left: 4 })).toBe("medium");
    expect(inferMarginPreset({ top: 8, right: 8, bottom: 8, left: 8 })).toBe("large");
    expect(inferMarginPreset({ top: 2, right: 1, bottom: 2, left: 1 })).toBe("custom");
  });

  it("rejects non-object, wrong schema_version, invalid color_mode, and canvas budget overflow", () => {
    expect(validateUnifiedDocument(null).issues[0]?.code).toBe("DOC_NOT_OBJECT");

    const bad = createDefaultUnifiedDocument({ colorMode: "monochrome" }) as unknown as Record<
      string,
      unknown
    >;
    bad.schema_version = 2;
    bad.color_mode = "cmyk";
    const r1 = validateUnifiedDocument(bad);
    expect(r1.issues.map((i) => i.code)).toContain("SCHEMA_VERSION_UNSUPPORTED");
    expect(r1.issues.map((i) => i.code)).toContain("COLOR_MODE_INVALID");

    const huge = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 500,
      heightMm: 500,
      dpi: 600,
    });
    expect(validateUnifiedDocument(huge).issues.map((i) => i.code)).toContain(
      "CANVAS_PIXEL_BUDGET_EXCEEDED",
    );

    const badMargin = createDefaultUnifiedDocument({ widthMm: 20, heightMm: 10 });
    badMargin.canvas.margins_mm = { top: 6, bottom: 6, left: 1, right: 1 };
    expect(validateUnifiedDocument(badMargin).issues.map((i) => i.code)).toContain(
      "CANVAS_MARGIN_EXCEEDS_SIZE",
    );
  });

  it("enforces mode restrictions across monochrome, bicolor_black_red, and full_color", () => {
    const mono = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    mono.background = { kind: "color", color: "#000000" };
    mono.objects.push(
      makeBaseText({
        id: "t-bad",
        color: BICOLOR_RED,
        opacity: 0.5,
        color_deco: { ...createDefaultUnifiedTextDeco(), style: "outline" },
      }),
    );
    const monoCodes = new Set(validateUnifiedDocument(mono).issues.map((i) => i.code));
    expect(monoCodes.has("COLOR_NOT_ALLOWED_IN_MODE")).toBe(true);
    expect(monoCodes.has("OBJECT_OPACITY_NOT_ALLOWED_IN_MODE")).toBe(true);
    expect(monoCodes.has("TEXT_DECO_NOT_ALLOWED_IN_MODE")).toBe(true);

    const bi = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    bi.background = {
      kind: "image",
      asset_id: "bg-1",
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    bi.objects.push(
      makeBaseText({
        id: "t-shd",
        color: BICOLOR_RED,
        color_deco: { ...createDefaultUnifiedTextDeco(), style: "shadow" },
      }),
      makeBaseBarcode({ id: "bc-red", color: BICOLOR_RED }),
      {
        id: "img-flt",
        type: "image",
        name: "图",
        parent_id: null,
        x_mm: 2,
        y_mm: 2,
        width_mm: 10,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        asset_id: "img-1",
        natural_width: 100,
        natural_height: 100,
        fit: "contain",
        crop_rect: createDefaultCropRect(),
        trim_shape: "rectangle",
        transparent_bg: false,
        filter: { ...createDefaultImageFilter(), preset: "warm_red" },
        bicolor_mode: "dither",
      } satisfies UnifiedImageObject,
    );
    const biCodes = new Set(validateUnifiedDocument(bi).issues.map((i) => i.code));
    expect(biCodes.has("BACKGROUND_NOT_ALLOWED_IN_MODE")).toBe(true);
    expect(biCodes.has("TEXT_DECO_NOT_ALLOWED_IN_MODE")).toBe(true);
    expect(biCodes.has("COLOR_NOT_ALLOWED_IN_MODE")).toBe(true);
    expect(biCodes.has("IMAGE_FILTER_NOT_ALLOWED_IN_MODE")).toBe(true);
  });

  it("validates barcode options, flip rejection, and leap-year datetimes", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.objects.push(
      makeBaseDateTime({ id: "dt-leap", dt_fixed_value: "2024-02-29" }),
      makeBaseBarcode({
        id: "bc-ok",
        symbology: "PDF_417",
        options: { pdf417_cols: 10, pdf417_rows: 20, pdf417_ec_level: 3 },
      }),
    );
    expect(validateUnifiedDocument(doc).valid).toBe(true);

    const badDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    badDoc.objects.push(
      makeBaseDateTime({ id: "dt-nonleap", dt_fixed_value: "2025-02-29" }),
      makeBaseBarcode({
        id: "bc-flip",
        flip_x: true,
        symbology: "MICRO_QR_CODE",
        options: { qr_version: 1, qr_ec_level: "L" },
      }),
      makeBaseBarcode({
        id: "bc-pdf",
        symbology: "PDF_417",
        options: { pdf417_cols: 20, pdf417_rows: 50 },
      }),
      makeBaseBarcode({
        id: "bc-rmqr",
        symbology: "RMQR_CODE",
        options: { qr_ec_level: "L", rmqr_size: "INVALID" },
      }),
    );
    const res = validateUnifiedDocument(badDoc);
    const codes = new Set(res.issues.map((i) => i.code));
    expect(codes.has("DATETIME_INVALID")).toBe(true);
    expect(codes.has("BARCODE_FLIP_UNSUPPORTED")).toBe(true);
    expect(codes.has("BARCODE_INVALID")).toBe(true);
  });

  it("validates table cell grid coverage and rejects overlaps or missing cells", () => {
    const makeTable = (cells: UnifiedTableGroup["cells"]): UnifiedTableGroup => ({
      id: "t1",
      rows: 2,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 40,
      height_mm: 16,
      font_size_mm: 3.5,
      line_width_mm: 0.25,
      line_style: "solid",
      padding_mm: 1,
      cells,
    });

    const okDoc = createDefaultUnifiedDocument();
    okDoc.table_groups.push(
      makeTable([
        { row: 0, col: 0, rowspan: 1, colspan: 2, text: "Merged" },
        { row: 1, col: 0, rowspan: 1, colspan: 1, text: "BL" },
        { row: 1, col: 1, rowspan: 1, colspan: 1, text: "BR" },
      ]),
    );
    expect(validateUnifiedDocument(okDoc).valid).toBe(true);

    const overlapDoc = createDefaultUnifiedDocument();
    overlapDoc.table_groups.push(
      makeTable([
        { row: 0, col: 0, rowspan: 2, colspan: 1, text: "A" },
        { row: 1, col: 0, rowspan: 1, colspan: 2, text: "Overlap" },
      ]),
    );
    expect(validateUnifiedDocument(overlapDoc).issues.map((i) => i.code)).toContain(
      "TABLE_CELL_INVALID",
    );

    const incompleteDoc = createDefaultUnifiedDocument();
    incompleteDoc.table_groups.push(
      makeTable([{ row: 0, col: 0, rowspan: 1, colspan: 1, text: "Only one" }]),
    );
    expect(validateUnifiedDocument(incompleteDoc).issues.map((i) => i.code)).toContain(
      "TABLE_CELL_INVALID",
    );
  });

  it("extracts unique sorted asset references from background, image objects, and table cells", () => {
    const doc: UnifiedDocument = createDefaultUnifiedDocument({ colorMode: "full_color" });
    doc.background = {
      kind: "image",
      asset_id: "bg-asset-01",
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    const imgAsset: UnifiedImageObject = {
      id: "img-a",
      type: "image",
      name: "AssetImg",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 12,
      height_mm: 12,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      asset_id: "photo-asset-02",
      natural_width: 200,
      natural_height: 200,
      fit: "contain",
      crop_rect: createDefaultCropRect(),
      trim_shape: "rectangle",
      transparent_bg: false,
      filter: createDefaultImageFilter(),
      bicolor_mode: "dither",
    };
    const imgInline: UnifiedImageObject = {
      ...imgAsset,
      id: "img-inline",
      asset_id: null,
      inline_source: TINY_PNG_DATA_URL,
      natural_width: 0,
      natural_height: 0,
    };
    const shape: UnifiedShapeObject = {
      id: "sh-1",
      type: "shape",
      name: "Shape",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 10,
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
      fill_color: "#22AA66",
      fill_pattern: "solid",
      stroke_color: "#000000",
      stroke_width_mm: 0.3,
      line_style: "solid",
      dash: [],
    };
    const sticker: UnifiedStickerObject = {
      id: "stk-1",
      type: "sticker",
      name: "Sticker",
      parent_id: null,
      x_mm: 15,
      y_mm: 2,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: "star-01",
      palette_overrides: { primary: "#FF8800" },
    };
    doc.objects.push(imgAsset, imgInline, shape, sticker);
    doc.table_groups.push({
      id: "tbl-img",
      rows: 1,
      columns: 1,
      x_mm: 2,
      y_mm: 20,
      width_mm: 20,
      height_mm: 15,
      font_size_mm: 3.5,
      line_width_mm: 0.25,
      line_style: "solid",
      padding_mm: 1,
      cells: [
        {
          row: 0,
          col: 0,
          rowspan: 1,
          colspan: 1,
          text: "",
          kind: "image",
          image: {
            asset_id: "cell-asset-03",
            fit: "contain",
            flip_x: false,
            flip_y: false,
            transparent_bg: false,
            crop_rect: createDefaultCropRect(),
          },
        },
      ],
    });

    expect(validateUnifiedDocument(doc).issues).toEqual([]);
    expect(extractUnifiedAssetReferences(doc)).toEqual([
      "bg-asset-01",
      "cell-asset-03",
      "photo-asset-02",
    ]);
  });

  it("enforces aligned v3 contract rules for mono image settings, monochrome stickers, group/object ID collisions, sequence segments, and table cells", () => {
    // 1. Monochrome sticker: converted mono palette passes; empty palette fails
    const monoSticker: UnifiedStickerObject = {
      id: "stk-mono",
      type: "sticker",
      name: "Mono Sticker",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: "star-01",
      palette_overrides: { primary: "#000000", accent: "#FFFFFF" },
    };
    const monoStickerOk = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    monoStickerOk.objects.push(monoSticker);
    expect(validateUnifiedDocument(monoStickerOk).issues).toEqual([]);

    const monoStickerEmpty = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    monoStickerEmpty.objects.push({ ...monoSticker, palette_overrides: {} });
    expect(validateUnifiedDocument(monoStickerEmpty).issues.map((i) => i.code)).toContain(
      "STICKER_INVALID",
    );

    // 2. Object ID colliding with Group ID
    const idCollision = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    idCollision.groups.push({
      id: "dup-id",
      name: "Group",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    });
    idCollision.objects.push(makeBaseText({ id: "dup-id" }));
    expect(validateUnifiedDocument(idCollision).issues.map((i) => i.code)).toContain(
      "OBJECT_ID_DUPLICATE",
    );

    // 3. Aligned MonoImageSettings bounds (brightness [-1,1], odd adaptive_window 3..=101, target pixel budget)
    const badImgSettings = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    badImgSettings.image_settings = {
      algorithm: "sauvola",
      threshold: 128.5,
      brightness: 1.5,
      contrast: 3.5,
      gamma: 4.5,
      sharpen: 2.5,
      adaptive_window: 16,
      adaptive_k: 1.5,
      target_width: 5000,
      target_height: 5000,
    };
    const imgCodes = validateUnifiedDocument(badImgSettings).issues;
    expect(imgCodes.length).toBeGreaterThanOrEqual(8);
    expect(imgCodes.every((i) => i.code === "IMAGE_SETTINGS_INVALID")).toBe(true);

    // 4. Sequence segment inner field validation
    const badSeq = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    badSeq.sequence.segments = [
      {
        kind: "numeric",
        radix: 2 as unknown as 10,
        start: 0,
        start_text: "0",
        step: 1,
        repeat: 0,
        digits: 20,
        zero_fill: false,
        thousand_sep: false,
        limit: "",
        format: "",
      },
    ];
    expect(validateUnifiedDocument(badSeq).issues.map((i) => i.code)).toContain("SEQUENCE_INVALID");

    // 5. Table cell barcode & image validation
    const badTable = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    badTable.table_groups.push({
      id: "tbl-bad",
      name: "Bad\u0007Table",
      rows: 1,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 40,
      height_mm: 12,
      font_size_mm: 3,
      line_width_mm: 0.25,
      line_style: "solid",
      padding_mm: 1,
      cells: [
        {
          row: 0,
          col: 0,
          rowspan: 1,
          colspan: 1,
          text: "1234",
          kind: "barcode",
          barcode: { symbology: "CODE_128", size_mode: "mm" },
        },
        {
          row: 0,
          col: 1,
          rowspan: 1,
          colspan: 1,
          text: "",
          kind: "image",
          image: {
            asset_id: "../escape",
            inline_source: TINY_PNG_DATA_URL,
            fit: "contain",
            flip_x: false,
            flip_y: false,
            transparent_bg: false,
            crop_rect: createDefaultCropRect(),
          },
        },
      ],
    });
    const tblIssues = validateUnifiedDocument(badTable).issues;
    expect(tblIssues.some((i) => i.code === "TABLE_GROUPS_INVALID")).toBe(true);
    expect(tblIssues.filter((i) => i.code === "TABLE_CELL_INVALID").length).toBeGreaterThanOrEqual(
      2,
    );
  });

  it("validates optional boolean legacy_star_stroke on shape objects", () => {
    const baseShape: UnifiedShapeObject = {
      id: "sh-star",
      type: "shape",
      name: "Star",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: "polygon",
      radius_mm: 0,
      sides: 5,
      star: true,
      star_ratio: 44,
      legacy_star_stroke: true,
      arc_kind: "pie",
      start_angle: 0,
      end_angle: 270,
      fill_color: "#F1C40F",
      fill_pattern: "solid",
      stroke_color: "#000000",
      stroke_width_mm: 0.4,
      line_style: "solid",
      dash: [],
    };
    const okDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    okDoc.objects.push(baseShape);
    expect(validateUnifiedDocument(okDoc).valid).toBe(true);

    const badDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    badDoc.objects.push({
      ...baseShape,
      legacy_star_stroke: "yes" as unknown as boolean,
    });
    expect(validateUnifiedDocument(badDoc).valid).toBe(false);
  });

  it("validates optional canvas.media_selection follow_loaded and manual states", () => {
    const followDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    followDoc.canvas.media_selection = { mode: "follow_loaded" };
    expect(validateUnifiedDocument(followDoc).valid).toBe(true);

    const manualDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    manualDoc.canvas.media_selection = {
      mode: "manual",
      adapter: "brother_raster",
      media_id: "brother_raster:tape:12",
      label: "12 mm 标签带",
      kind: "tape",
      width_mm: 12,
      length_mm: null,
      media_type: 1,
      media_code: null,
      custom: false,
    };
    expect(validateUnifiedDocument(manualDoc).valid).toBe(true);

    const customDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    customDoc.canvas.media_selection = {
      mode: "manual",
      label: "自定义尺寸",
      custom: true,
    };
    expect(validateUnifiedDocument(customDoc).valid).toBe(true);

    for (const badSelection of [
      null,
      "manual",
      { mode: "unknown" },
      { mode: "manual", width_mm: 0 },
      { mode: "manual", width_mm: 2000 },
      { mode: "manual", length_mm: -5 },
      { mode: "manual", media_type: 999 },
      { mode: "manual", media_type: 1.5 },
      { mode: "manual", label: "bad\u0007ctrl" },
      { mode: "manual", custom: "yes" },
    ]) {
      const badDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      (badDoc.canvas as unknown as Record<string, unknown>).media_selection = badSelection;
      const res = validateUnifiedDocument(badDoc);
      expect(res.valid, `expected invalid for ${JSON.stringify(badSelection)}`).toBe(false);
      expect(res.issues.some((i) => i.code === "CANVAS_INVALID")).toBe(true);
    }
  });

  it("validates optional auto_fit boolean on text and datetime objects", () => {
    for (const flag of [undefined, false, true] as const) {
      const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      doc.objects.push(
        makeBaseText({
          id: "t-ok",
          ...(flag !== undefined ? { auto_fit: flag } : {}),
        }),
        makeBaseDateTime({
          id: "dt-ok",
          ...(flag !== undefined ? { auto_fit: flag } : {}),
        }),
      );
      expect(validateUnifiedDocument(doc).valid).toBe(true);
    }

    for (const badVal of ["yes", 1, null, {}]) {
      const badTextDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      badTextDoc.objects.push(
        makeBaseText({
          id: "t-bad",
          auto_fit: badVal as unknown as boolean,
        }),
      );
      const textRes = validateUnifiedDocument(badTextDoc);
      expect(textRes.valid, `expected invalid text auto_fit=${JSON.stringify(badVal)}`).toBe(false);
      expect(
        textRes.issues.some((i) => i.code === "TEXT_INVALID" && i.path.endsWith(".auto_fit")),
      ).toBe(true);

      const badDtDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      badDtDoc.objects.push(
        makeBaseDateTime({
          id: "dt-bad",
          auto_fit: badVal as unknown as boolean,
        }),
      );
      const dtRes = validateUnifiedDocument(badDtDoc);
      expect(dtRes.valid, `expected invalid datetime auto_fit=${JSON.stringify(badVal)}`).toBe(
        false,
      );
      expect(
        dtRes.issues.some((i) => i.code === "TEXT_INVALID" && i.path.endsWith(".auto_fit")),
      ).toBe(true);
    }
  });

  it("validates optional auto_fit_anchor coordinates on text and datetime objects", () => {
    for (const anchor of [undefined, null, { x_mm: 30, y_mm: 10 }, { x_mm: -5, y_mm: 0 }]) {
      const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      doc.objects.push(
        makeBaseText({
          id: "t-ok",
          auto_fit: true,
          ...(anchor !== undefined ? { auto_fit_anchor: anchor } : {}),
        }),
        makeBaseDateTime({
          id: "dt-ok",
          auto_fit: true,
          ...(anchor !== undefined ? { auto_fit_anchor: anchor } : {}),
        }),
      );
      expect(validateUnifiedDocument(doc).valid).toBe(true);
    }

    for (const badAnchor of [
      "center",
      123,
      [],
      { x_mm: 10 },
      { x_mm: "10", y_mm: 5 },
      { x_mm: 20000, y_mm: 5 },
    ]) {
      const badTextDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
      badTextDoc.objects.push(
        makeBaseText({
          id: "t-bad",
          auto_fit: true,
          auto_fit_anchor: badAnchor as unknown as { x_mm: number; y_mm: number },
        }),
      );
      const res = validateUnifiedDocument(badTextDoc);
      expect(res.valid, `expected invalid anchor=${JSON.stringify(badAnchor)}`).toBe(false);
      expect(
        res.issues.some((i) => i.code === "TEXT_INVALID" && i.path.includes(".auto_fit_anchor")),
      ).toBe(true);
    }
  });
});
