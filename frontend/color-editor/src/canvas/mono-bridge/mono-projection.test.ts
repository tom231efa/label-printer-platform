import { describe, expect, it, vi } from "vitest";
import type { StickerDef } from "../../assets/types.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  createDefaultImageFilter,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  MONO_BLACK,
  MONO_WHITE,
  type UnifiedBarcodeObject,
  type UnifiedDateTimeObject,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedSymbolObject,
  type UnifiedTableGroup,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  editorBarcode,
  editorFrames,
  editorImageKey,
  editorShapes,
  editorSymbols,
  editorTableGrid,
  editorText,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import {
  drawUnifiedBarcodeInLocalBox,
  drawUnifiedFrameOnContext,
  drawUnifiedImageOnContext,
  drawUnifiedShapeOrLineOnContext,
  drawUnifiedSymbolOnContext,
  drawUnifiedTableGridOnContext,
  drawUnifiedTextOnContext,
} from "./mono-draw-objects.ts";
import {
  isExpandableMonoText,
  projectUnifiedBarcodeToMono,
  projectUnifiedDateTimeToMono,
  projectUnifiedDocumentToMono,
  projectUnifiedFrameToMono,
  projectUnifiedImageToMono,
  projectUnifiedLineToMono,
  projectUnifiedShapeToMono,
  projectUnifiedTextToMono,
  resolveColorForRender,
  resolveEffectiveBarcodeColor,
  resolveEffectiveImageFilter,
  resolveEffectiveMonoEffect,
  resolveEffectiveShapeStyle,
  resolveEffectiveStickerPalette,
  resolveEffectiveTextDeco,
  resolveOpacityForRender,
  resolveTableRegionColor,
} from "./mono-projection.ts";

function createMock2dCtx(): CanvasRenderingContext2D {
  const noop = () => {};
  const ctx = {
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    miterLimit: 10,
    font: "10px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    globalAlpha: 1,
    globalCompositeOperation: "source-over",
    imageSmoothingEnabled: true,
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save: noop,
    restore: noop,
    scale: noop,
    rotate: noop,
    translate: noop,
    setTransform: noop,
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    clearRect: noop,
    fillRect: noop,
    strokeRect: noop,
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    bezierCurveTo: noop,
    quadraticCurveTo: noop,
    arc: noop,
    ellipse: noop,
    rect: noop,
    roundRect: noop,
    fill: noop,
    stroke: noop,
    clip: noop,
    setLineDash: noop,
    getLineDash: () => [],
    fillText: noop,
    strokeText: noop,
    measureText: (text: string) => ({ width: text.length * 7 }),
    drawImage: noop,
    createPattern: () => ({}),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, Math.round(w)),
      height: Math.max(1, Math.round(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
    }),
    putImageData: noop,
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

const SAMPLE_STICKER: StickerDef = {
  id: "test-badge",
  category: "symbols",
  labelKey: "sticker.test",
  box: { width: 100, height: 100 },
  paths: [{ d: "M 0 0 H 100 V 100 H 0 Z", fill: { slot: "primary" }, stroke: null }],
  palette: { primary: "#2980B9", accent: "#E74C3C", highlight: "#FFFFFF" },
  bicolorPalette: { primary: "#000000", accent: "#D62828", highlight: "#FFFFFF" },
};

function makeSampleText(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id: "txt-1",
    type: "text",
    name: "Text 1",
    parent_id: null,
    x_mm: 2,
    y_mm: 3,
    width_mm: 30,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.6,
    visible: true,
    locked: false,
    content: "Hello",
    font_family: "sans-serif",
    font_size_mm: 3.5,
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
    text_box_mode: "fixed_frame",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    thousand_sep: false,
    color: "#2980B9",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "outline",
    outline_width_mm: 0.3,
    color_deco: {
      ...createDefaultUnifiedTextDeco(),
      style: "shadow_outline",
      stroke_color: "#27AE60",
      shadow_color: "#8E44AD",
      shadow_opacity: 0.5,
    },
    ...overrides,
  };
}

function makeSampleShape(overrides: Partial<UnifiedShapeObject> = {}): UnifiedShapeObject {
  return {
    id: "shp-1",
    type: "shape",
    name: "Shape 1",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 16,
    height_mm: 12,
    rotation_deg: 15,
    flip_x: false,
    flip_y: false,
    opacity: 0.75,
    visible: true,
    locked: false,
    shape_kind: "polygon",
    radius_mm: 0,
    sides: 5,
    star: true,
    star_ratio: 45,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#2980B9",
    fill_pattern: "diag_cross",
    pattern_color: "#D62828",
    pattern_bg: "#FFFFFF",
    pattern_spacing_mm: 1.2,
    stroke_color: "#27AE60",
    stroke_width_mm: 0.4,
    line_style: "dash",
    dash: [],
    ...overrides,
  };
}

describe("mono-projection color-mode clipping & v3->mono mapping", () => {
  it("clips opacity strictly by color mode", () => {
    expect(resolveOpacityForRender(0.4, "monochrome")).toBe(1);
    expect(resolveOpacityForRender(0.4, "bicolor_black_red")).toBe(1);
    expect(resolveOpacityForRender(0.4, "full_color")).toBe(0.4);
    expect(resolveOpacityForRender(2, "full_color")).toBe(1);
    expect(resolveOpacityForRender(-1, "full_color")).toBe(0);
  });

  it("clips colors, barcode colors, mono_effect, text deco and image filters across all 3 modes", () => {
    expect(resolveColorForRender("#D62828", "monochrome")).toBe(MONO_BLACK);
    expect(resolveColorForRender("#D62828", "bicolor_black_red")).toBe(BICOLOR_RED);
    expect(resolveColorForRender("#2980B9", "bicolor_black_red")).toBe(BICOLOR_BLACK);
    expect(resolveColorForRender("#2980B9", "full_color")).toBe("#2980B9");
    expect(resolveColorForRender("none", "monochrome", { allowNone: true })).toBe("none");

    expect(resolveEffectiveBarcodeColor("#2980B9", "monochrome")).toBe(MONO_BLACK);
    expect(resolveEffectiveBarcodeColor("#D62828", "bicolor_black_red")).toBe(MONO_BLACK);
    expect(resolveEffectiveBarcodeColor("#2980B9", "full_color")).toBe("#2980B9");

    expect(resolveEffectiveMonoEffect("surround", "monochrome")).toBe("surround");
    expect(resolveEffectiveMonoEffect("surround", "bicolor_black_red")).toBe("none");
    expect(resolveEffectiveMonoEffect("surround", "full_color")).toBe("none");

    const deco = {
      ...createDefaultUnifiedTextDeco(),
      style: "shadow_outline" as const,
      stroke_color: "#D62828",
      shadow_color: "#2980B9",
      shadow_opacity: 0.4,
    };
    expect(resolveEffectiveTextDeco(deco, "monochrome").style).toBe("none");
    const biDeco = resolveEffectiveTextDeco(deco, "bicolor_black_red");
    expect(biDeco.style).toBe("outline");
    expect(biDeco.stroke_color).toBe(BICOLOR_RED);
    expect(biDeco.shadow_opacity).toBe(1);
    expect(resolveEffectiveTextDeco(deco, "full_color").style).toBe("shadow_outline");

    const filter = { preset: "vivid" as const, brightness: 15, contrast: 10, saturation: 20 };
    expect(resolveEffectiveImageFilter(filter, "monochrome")).toEqual(createDefaultImageFilter());
    expect(resolveEffectiveImageFilter(filter, "bicolor_black_red")).toEqual(
      createDefaultImageFilter(),
    );
    expect(resolveEffectiveImageFilter(filter, "full_color")).toEqual(filter);
  });

  it("clips shape fill patterns and sticker palettes by color mode", () => {
    const shape = makeSampleShape();
    const monoStyle = resolveEffectiveShapeStyle(shape, "monochrome");
    expect(monoStyle.fillPattern).toBe("diag_cross");
    expect(monoStyle.patternColor).toBe(MONO_BLACK);
    expect(monoStyle.strokeColor).toBe(MONO_BLACK);

    const monoWhitePattern = resolveEffectiveShapeStyle(
      makeSampleShape({ pattern_color: "#FFFFFF", pattern_bg: "#000000" }),
      "monochrome",
    );
    expect(monoWhitePattern.patternColor).toBe(MONO_WHITE);
    expect(monoWhitePattern.patternBg).toBe(MONO_BLACK);

    const biStyle = resolveEffectiveShapeStyle(shape, "bicolor_black_red");
    expect(biStyle.fillPattern).toBe("diag_cross");
    expect(biStyle.patternColor).toBe(BICOLOR_RED);

    const fullStyle = resolveEffectiveShapeStyle(shape, "full_color");
    expect(fullStyle.fillPattern).toBe("solid");
    expect(fullStyle.fillColor).toBe("#2980B9");

    const monoSticker = resolveEffectiveStickerPalette(SAMPLE_STICKER, "monochrome", {
      primary: "#FFFFFF",
      accent: "#FFFFFF",
      highlight: "#FFFFFF",
    });
    expect(Object.values(monoSticker).every((c) => c === MONO_BLACK || c === MONO_WHITE)).toBe(
      true,
    );
    expect(Object.values(monoSticker).includes(MONO_BLACK)).toBe(true);

    const biSticker = resolveEffectiveStickerPalette(SAMPLE_STICKER, "bicolor_black_red", {
      primary: "#2980B9",
      accent: "#FF0000",
    });
    expect(biSticker.primary).toBe(BICOLOR_BLACK);
    expect(biSticker.accent).toBe(BICOLOR_RED);
    expect(biSticker.highlight).toBe(BICOLOR_WHITE);
  });

  it("projects all v3 object types into exact shared-mono field names", () => {
    const txt = makeSampleText({ mono_shadow: true, mono_shadow_x_mm: 0.4 });
    const monoTxt = projectUnifiedTextToMono(txt, "monochrome");
    expect(monoTxt.type).toBe("text");
    expect(monoTxt.text).toBe("Hello");
    expect(monoTxt.text_effect).toBe("outline");
    expect(monoTxt.shadow).toBe(true);
    expect(monoTxt.shadow_x_mm).toBe(0.4);
    expect(monoTxt.color).toBe(MONO_BLACK);
    expect(isExpandableMonoText(txt)).toBe(false);
    expect(
      isExpandableMonoText(makeSampleText({ text_box_mode: "free_size", fix_frame_size: false })),
    ).toBe(true);
    expect(
      isExpandableMonoText(
        makeSampleText({ text_box_mode: "free_size", fix_frame_size: false, text_path: "arc" }),
      ),
    ).toBe(false);
    expect(
      isExpandableMonoText(
        makeSampleText({ text_box_mode: "free_size", fix_frame_size: false, table_group: "tbl-1" }),
      ),
    ).toBe(false);

    const dt: UnifiedDateTimeObject = {
      ...makeSampleText(),
      type: "datetime",
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "manual",
      dt_fixed_value: "2026-06-15T09:30:00",
      dt_offset: { years: 0, months: 0, weeks: 0, days: 5, hours: 0, minutes: 0 },
      dt_offset_field: "",
      dt_offset_field_unit: "days",
      dt_offset_field_sign: 1,
      dt_half_width: true,
    };
    const monoDt = projectUnifiedDateTimeToMono(dt, "monochrome");
    expect(monoDt.type).toBe("datetime");
    expect(monoDt.dt_format).toBe("YYYY-MM-DD");

    const bc: UnifiedBarcodeObject = {
      id: "bc-1",
      type: "barcode",
      name: "BC",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 30,
      height_mm: 12,
      rotation_deg: 90,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      content: "AB-01",
      symbology: "CODE_39",
      size_mode: "mm",
      scale: 2,
      bar_height: 50,
      narrow_bar_mm: 0.25,
      bar_height_mm: 8,
      include_text: true,
      color: "#000000",
      options: { check_digit: true, wide_ratio: 2.5 },
    };
    const monoBc = projectUnifiedBarcodeToMono(bc);
    expect(monoBc.text).toBe("AB-01");
    expect(monoBc.rotation).toBe(90);
    expect(monoBc.check_digit).toBe(true);
    expect(monoBc.wide_ratio).toBe(2.5);

    const shp = projectUnifiedShapeToMono(
      makeSampleShape({ table_group: "tbl-1", table_cell: { row: 1, col: 2 } }),
      "monochrome",
    );
    expect(shp.type).toBe("polygon");
    expect(shp.star_ratio).toBe(45);
    expect(shp.table_cell).toBe("1:2");

    const ln: UnifiedLineObject = {
      id: "ln-1",
      type: "line",
      name: "Line",
      parent_id: null,
      x_mm: 1,
      y_mm: 2,
      width_mm: 20,
      height_mm: 3,
      rotation_deg: -35,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      stroke_color: "#D62828",
      stroke_width_mm: 0.4,
      line_style: "dash",
      dash: [],
      start_cap: "circle",
      end_cap: "arrow_filled",
      cap_angle: 30,
      cap_length_mm: 2.2,
    };
    const monoLn = projectUnifiedLineToMono(ln, "bicolor_black_red");
    expect(monoLn.line_start_cap).toBe("circle");
    expect(monoLn.line_end_cap).toBe("arrow_filled");
    expect(monoLn.stroke).toBe(BICOLOR_RED);

    const monoWhiteLn = projectUnifiedLineToMono({ ...ln, stroke_color: "#FFFFFF" }, "monochrome");
    expect(monoWhiteLn.stroke).toBe(MONO_WHITE);

    const img: UnifiedImageObject = {
      id: "img-1",
      type: "image",
      name: "Img",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: true,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      asset_id: null,
      inline_source: "data:image/png;base64,AA==",
      natural_width: 16,
      natural_height: 16,
      fit: "cover",
      crop_rect: { x: 0.1, y: 0.2, w: 0.7, h: 0.6 },
      trim_shape: "rectangle",
      transparent_bg: true,
      filter: createDefaultImageFilter(),
      bicolor_mode: "dither",
    };
    const monoImg = projectUnifiedImageToMono(img);
    expect(monoImg.source).toBe("data:image/png;base64,AA==");
    expect(monoImg.mirror_x).toBe(true);
    expect(monoImg.crop?.width).toBe(0.7);

    const fr: UnifiedFrameObject = {
      id: "fr-1",
      type: "frame",
      name: "Frame",
      parent_id: null,
      x_mm: 1,
      y_mm: 1,
      width_mm: 20,
      height_mm: 12,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      frame_id: "double",
      stroke_mm: 0.4,
      corner_mm: 2,
      color: "#000000",
    };
    const monoFr = projectUnifiedFrameToMono(fr);
    expect(monoFr.frame_id).toBe("double");
    expect(monoFr.corner_mm).toBe(2);

    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.groups = [
      {
        id: "grp-hidden",
        name: "Hidden",
        parent_id: null,
        collapsed: false,
        visible: false,
        locked: false,
      },
    ];
    doc.objects = [makeSampleText({ id: "t-vis", parent_id: "grp-hidden", visible: true })];
    const projectedDoc = projectUnifiedDocumentToMono(doc);
    expect(projectedDoc.objects[0]?.hidden).toBe(true);

    const tbl: UnifiedTableGroup = {
      id: "tbl-1",
      rows: 2,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 20,
      height_mm: 10,
      font_size_mm: 2.5,
      line_width_mm: 0.3,
      line_style: "solid",
      line_color: "#2980B9",
      padding_mm: 0.5,
      borders: { outer: { style: "solid", width_mm: 0.4, color: "#D62828" } },
      cells: [],
    };
    expect(resolveTableRegionColor(tbl, "outer", MONO_BLACK, "bicolor_black_red")).toBe(
      BICOLOR_RED,
    );
    expect(resolveTableRegionColor(tbl, "outer", MONO_BLACK, "monochrome")).toBe(MONO_BLACK);
  });
});

describe("mono-draw-objects delegates directly to shared-mono in monochrome mode", () => {
  it("invokes original shared-mono drawing functions for text, shape, line, table, frame, symbol, image and barcode", () => {
    const ctx = createMock2dCtx();

    const textSpy = vi.spyOn(editorText, "drawText");
    drawUnifiedTextOnContext(ctx, makeSampleText(), "monochrome", 120, 40, 10);
    expect(textSpy).toHaveBeenCalledTimes(1);
    textSpy.mockRestore();

    const shapeSpy = vi.spyOn(editorShapes, "drawShape");
    drawUnifiedShapeOrLineOnContext(ctx, makeSampleShape(), "monochrome", 80, 60, 10);
    drawUnifiedShapeOrLineOnContext(
      ctx,
      {
        id: "l1",
        type: "line",
        name: "Line",
        parent_id: null,
        x_mm: 0,
        y_mm: 0,
        width_mm: 20,
        height_mm: 2,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        stroke_color: "#000000",
        stroke_width_mm: 0.3,
        line_style: "solid",
        dash: [],
        start_cap: "none",
        end_cap: "arrow_filled",
        cap_angle: 30,
        cap_length_mm: 2,
      },
      "monochrome",
      80,
      10,
      10,
    );
    expect(shapeSpy).toHaveBeenCalledTimes(2);
    shapeSpy.mockRestore();

    const tableSpy = vi.spyOn(editorTableGrid, "drawTableGrid");
    const cellRects = [
      projectUnifiedShapeToMono(
        makeSampleShape({
          id: "c0",
          shape_kind: "rect",
          x_mm: 2,
          y_mm: 2,
          width_mm: 10,
          height_mm: 6,
          rotation_deg: 0,
          radius_mm: 0,
          fill_color: "none",
          fill_pattern: "none",
          stroke_color: "#000000",
          stroke_width_mm: 0.3,
          line_style: "solid",
          table_group: "t1",
        }),
        "monochrome",
      ),
    ];
    const grid = editorTableGrid.tableGridPixelGeometry(cellRects, "t1", {
      feedDpi: 360,
      headDpi: 360,
    });
    expect(grid).not.toBeNull();
    if (grid) {
      drawUnifiedTableGridOnContext(ctx, grid, null, "monochrome");
      expect(tableSpy).toHaveBeenCalledTimes(1);
    }
    tableSpy.mockRestore();

    const origPath2D = globalThis.Path2D;
    globalThis.Path2D = class MockPath2D {
      addPath() {}
      rect() {}
    } as unknown as typeof Path2D;
    try {
      const frameSpy = vi.spyOn(editorFrames, "drawFrameObject");
      drawUnifiedFrameOnContext(
        ctx,
        {
          id: "f1",
          type: "frame",
          name: "Frame",
          parent_id: null,
          x_mm: 0,
          y_mm: 0,
          width_mm: 20,
          height_mm: 12,
          rotation_deg: 0,
          flip_x: false,
          flip_y: false,
          opacity: 1,
          visible: true,
          locked: false,
          frame_id: "single",
          stroke_mm: 0.4,
          color: "#000000",
        },
        "monochrome",
        200,
        120,
        10,
      );
      expect(frameSpy).toHaveBeenCalledTimes(1);
      frameSpy.mockRestore();

      const symbolSpy = vi.spyOn(editorSymbols, "drawSymbolLayers");
      const compiled = editorSymbols.compileSymbol("c 24 24 18");
      const symLib: SymbolLibrary = {
        categories: [],
        all: [],
        byId: new Map([
          [
            "dot",
            {
              id: "dot",
              name: "Dot",
              zh: [],
              en: [],
              d: "c 24 24 18",
              category: "marks",
              categoryName: "Marks",
              layers: compiled,
            },
          ],
        ]),
      };
      const symObj: UnifiedSymbolObject = {
        id: "s1",
        type: "symbol",
        name: "Sym",
        parent_id: null,
        x_mm: 0,
        y_mm: 0,
        width_mm: 10,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        symbol_id: "dot",
        color: "#000000",
      };
      expect(drawUnifiedSymbolOnContext(ctx, symObj, "monochrome", symLib, 80, 80)).toBe(true);
      expect(symbolSpy).toHaveBeenCalledTimes(1);
      symbolSpy.mockRestore();
    } finally {
      globalThis.Path2D = origPath2D;
    }

    const keySpy = vi
      .spyOn(editorImageKey, "getKeyedImageCanvas")
      .mockReturnValue({ width: 16, height: 16 } as unknown as HTMLCanvasElement);
    const fakeImg = { width: 16, height: 16 } as unknown as HTMLCanvasElement;
    drawUnifiedImageOnContext(
      ctx,
      {
        id: "i1",
        type: "image",
        name: "Img",
        parent_id: null,
        x_mm: 0,
        y_mm: 0,
        width_mm: 10,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        asset_id: null,
        inline_source: "data:image/png;base64,AA==",
        natural_width: 16,
        natural_height: 16,
        fit: "contain",
        crop_rect: { x: 0, y: 0, w: 1, h: 1 },
        trim_shape: "rectangle",
        transparent_bg: true,
        filter: createDefaultImageFilter(),
        bicolor_mode: "dither",
      },
      "monochrome",
      fakeImg,
      "k1",
      100,
      100,
    );
    expect(keySpy).toHaveBeenCalledTimes(1);
    keySpy.mockRestore();

    const bcSpy = vi.spyOn(editorBarcode, "barcodeRenderPlacement");
    drawUnifiedBarcodeInLocalBox(
      ctx,
      {
        id: "b1",
        type: "barcode",
        name: "BC",
        parent_id: null,
        x_mm: 2,
        y_mm: 2,
        width_mm: 40,
        height_mm: 16,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        content: "1234",
        symbology: "CODE_128",
        size_mode: "px",
        scale: 2,
        bar_height: 50,
        include_text: false,
        color: "#000000",
        options: {},
      },
      "monochrome",
      { width: 80, height: 40 } as unknown as HTMLCanvasElement,
      160,
      64,
      4,
      { effectiveScale: 2, feedDpi: 360, headDpi: 360 },
    );
    expect(bcSpy).toHaveBeenCalledTimes(1);
    bcSpy.mockRestore();
  });

  it("projects active auto_fit text as free_size non-wrapping expandable and strips conflicting drag_box", () => {
    const base = makeSampleText({
      auto_fit: true,
      text_box_mode: "clip",
      fix_frame_size: true,
      wrap_text: true,
      drag_box: { max_font_size_mm: 18, max_text_width_mm: 20, variable_length: true },
    });
    expect(isExpandableMonoText(base)).toBe(true);
    const projected = projectUnifiedTextToMono(base, "monochrome");
    expect(projected.text_box_mode).toBe("free_size");
    expect(projected.fix_frame_size).toBe(false);
    expect(projected.wrap_text).toBe(false);
    expect(projected.drag_box).toEqual({ max_font_size_mm: 18 });

    const arcAutoFit = makeSampleText({ auto_fit: true, text_path: "arc", fix_frame_size: true });
    expect(isExpandableMonoText(arcAutoFit)).toBe(false);
  });
});
