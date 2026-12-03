// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedDateTimeObject,
  type UnifiedDocument,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { drawUnifiedShapeOrLineOnContext } from "../mono-bridge/index.ts";
import {
  exportUnifiedJson,
  exportUnifiedPdf,
  exportUnifiedPng,
  pdfColorModeForDocument,
  prepareUnifiedMonoDocumentForNative,
  prepareUnifiedMonoPages,
  sanitizeExportFilename,
} from "./index.ts";
import { drawColorObjectLocal } from "./unified-color-objects.ts";

// Minimal 1x1 white PNG base64 for happy-dom canvas stubs
const TINY_PNG_BASE64 =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

function mockCanvas2dForHappyDom(): void {
  const noop = () => {};
  const ctxStub = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    beginPath: noop,
    closePath: noop,
    rect: noop,
    clip: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    ellipse: noop,
    arc: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    fillText: noop,
    strokeText: noop,
    drawImage: noop,
    setLineDash: noop,
    setTransform: noop,
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({ width: text.length * 6 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: w,
      height: h,
      data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
    }),
    putImageData: noop,
    createPattern: () => ({}),
    imageSmoothingEnabled: true,
    fillStyle: "#000",
    strokeStyle: "#000",
    lineWidth: 1,
    lineJoin: "miter",
    lineCap: "butt",
    miterLimit: 10,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
  };

  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctxStub as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(
    () => `data:image/png;base64,${TINY_PNG_BASE64}`,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => {
    cb(new Blob([Uint8Array.from([137, 80, 78, 71])], { type: "image/png" }));
  });
}

function makeMonoText(id: string, content: string): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 3,
    y_mm: 3,
    width_mm: 30,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content,
    font_family: "sans-serif",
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
    drag_box: null,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: {
      style: "none",
      stroke_color: "#FFFFFF",
      stroke_width_mm: 0,
      shadow_color: "#000000",
      shadow_opacity: 0.35,
      shadow_blur_mm: 0,
      shadow_offset_x_mm: 0,
      shadow_offset_y_mm: 0,
    },
  };
}

function makeDateTime(id: string): UnifiedDateTimeObject {
  const base = makeMonoText(id, "");
  return {
    ...base,
    type: "datetime",
    dt_format: "YYYY-MM-DD HH:mm",
    dt_update_mode: "at_print",
    dt_fixed_value: "",
    dt_half_width: true,
    dt_offset: { years: 0, months: 0, weeks: 0, days: 0, hours: 0, minutes: 0 },
    dt_offset_field: "",
    dt_offset_field_unit: "days",
    dt_offset_field_sign: 1,
  };
}

describe("unified-exporter and monochrome data pipeline", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    mockCanvas2dForHappyDom();
  });

  it("rotates portrait monochrome docs -90 deg CCW and crops feed margins for native profiles", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 24,
      heightMm: 60,
      dpi: 360,
      orientation: "portrait",
    });
    const textObj: UnifiedTextObject = {
      ...makeMonoText("t1", "HI"),
      x_mm: 4,
      y_mm: 10,
      width_mm: 16,
      height_mm: 8,
      mono_effect: "shadow",
      mono_shadow: true,
      mono_shadow_x_mm: 0.4,
      mono_shadow_y_mm: 0.2,
    };
    const doc: UnifiedDocument = {
      ...base,
      canvas: {
        ...base.canvas,
        margins_mm: { top: 4, bottom: 4, left: 1, right: 1 },
        margin_preset: "custom",
        margin_uniform: false,
      },
      objects: [textObj],
    };

    const capabilities: PrintCapabilities = {
      native: true,
      adapter: "brother_raster",
      fields: {
        margin_mm: { supported: true, adjustable: true, min: 2, max: 20 },
      },
    };
    const profile: PrintModeProfile = {
      feed_dpi: 360,
      head_dpi: 360,
      printable_height_points: 340,
      min_length_dots: 200,
      max_length_dots: 14000,
      min_margin_dots: 28,
      max_margin_dots: 280,
      margin_dots: 28,
    };

    const prepared = prepareUnifiedMonoDocumentForNative(doc, capabilities, profile);
    expect(prepared.rotated).toBe(true);
    expect(prepared.doc.canvas.orientation).toBe("landscape");
    expect(prepared.split.croppedFeedMm).toBeGreaterThan(3.5);
    expect(prepared.doc.canvas.width_mm).toBeCloseTo(60 - 2 * prepared.split.croppedFeedMm, 3);
    expect(prepared.doc.canvas.height_mm).toBe(24);
    const rotatedObj = prepared.doc.objects[0] as UnifiedTextObject;
    expect(rotatedObj.rotation_deg).toBe(-90);
    expect(rotatedObj.mono_shadow_x_mm).toBeCloseTo(0.4, 6);
    expect(rotatedObj.mono_shadow_y_mm).toBeCloseTo(0.2, 6);
  });

  it("prepares monochrome data-merge batch with frozen jobNow, copies_column dedupe, and /api/images/monochrome", async () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 20,
      dpi: 180,
    });
    const doc: UnifiedDocument = {
      ...base,
      mirror_output: true,
      objects: [makeMonoText("t1", "{{item}}-{{seq}}"), makeDateTime("dt1")],
      sequence: {
        ...base.sequence,
        enabled: true,
        field: "seq",
        start: 10,
        step: 2,
        digits: 3,
        reset_after_print: false,
      },
    };
    const dataView = {
      allRows: [
        {
          sourceIndex: 0,
          row: { item: "A", qty: "2" },
          values: ["A", "2"],
          marked: false,
          visible: true,
          hidden: false,
        },
        {
          sourceIndex: 1,
          row: { item: "B", qty: "3" },
          values: ["B", "3"],
          marked: false,
          visible: true,
          hidden: false,
        },
      ],
      visibleRows: [
        {
          sourceIndex: 0,
          row: { item: "A", qty: "2" },
          values: ["A", "2"],
          marked: false,
          visible: true,
          hidden: false,
        },
        {
          sourceIndex: 1,
          row: { item: "B", qty: "3" },
          values: ["B", "3"],
          marked: false,
          visible: true,
          hidden: false,
        },
      ],
      hiddenCount: 0,
      markedCount: 0,
      markedVisibleCount: 0,
      activeFilters: [],
      activeSorts: [],
    };

    const convertSpy = vi.fn(async (_b64: string, settings?: Record<string, unknown>) => {
      expect(settings?.target_width).toBeNull();
      expect(settings?.target_height).toBeNull();
      return {
        png_base64: TINY_PNG_BASE64,
        width: Math.round((50 * 180) / 25.4),
        height: Math.round((20 * 180) / 25.4),
        black_ratio: 0.12,
        warnings: [],
      };
    });

    const frozenNow = new Date("2026-06-01T12:00:00Z");
    const result = await prepareUnifiedMonoPages(
      doc,
      {
        dataView,
        rangeOptions: { range_mode: "all", copies_column: "qty" },
        now: frozenNow,
      },
      {},
      { convertMonochromeImage: convertSpy },
    );

    expect(result.jobNow).toBe(frozenNow);
    // 2 unique entries rendered once each, expanded to 2 + 3 = 5 output slots
    expect(convertSpy).toHaveBeenCalledTimes(2);
    expect(result.pages).toHaveLength(5);
    expect(result.pages.map((p) => p.copyNumber)).toEqual([1, 2, 1, 2, 3]);
    expect(result.nextSequence?.continue_offset).toBe(2);
  });

  it("handles monochrome tiling and 1-based selected tile filtering", async () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 40,
      dpi: 180,
    });
    const doc: UnifiedDocument = {
      ...base,
      objects: [
        {
          ...makeMonoText("t1", "POSTER"),
          x_mm: 2,
          y_mm: 2,
          width_mm: 76,
          height_mm: 36,
        },
      ],
    };

    const seenSizes: Array<[number, number]> = [];
    const convertSpy = vi.fn(async () => {
      // Return dimensions matching the tile piece dynamically via a clean mock
      return {
        png_base64: TINY_PNG_BASE64,
        width: 0,
        height: 0,
        black_ratio: 0.05,
        warnings: [],
      };
    });
    // Use rasterizeMonochrome: false to inspect tile geometry without dimension stubbing
    const tiled = await prepareUnifiedMonoPages(
      doc,
      {},
      {
        rasterizeMonochrome: false,
        tiling: {
          enabled: true,
          width_mm: 50,
          height_mm: 24,
          overlap_mm: 2,
          selected_tiles: [2, 4],
        },
      },
      { convertMonochromeImage: convertSpy },
    );

    expect(convertSpy).not.toHaveBeenCalled();
    expect(tiled.pages).toHaveLength(2);
    expect(tiled.pages.map((p) => p.tileNumber)).toEqual([2, 4]);
    expect(tiled.pages[0]?.totalTiles).toBe(4);
    expect(seenSizes).toEqual([]);
  });

  it("exports monochrome, bicolor, and full_color PDFs with the matching backend color_mode", async () => {
    const monoDoc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 40,
        heightMm: 20,
        dpi: 180,
      }),
      objects: [makeMonoText("t1", "MONO")],
    };
    const monoExportPdf = vi.fn(async (req) => ({
      pdf_base64: btoa("%PDF-1.4\n"),
      pages: req.pages.length,
    }));
    const monoConvert = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: Math.round((40 * 180) / 25.4),
      height: Math.round((20 * 180) / 25.4),
      black_ratio: 0.1,
      warnings: [],
    }));

    const monoPdf = await exportUnifiedPdf(monoDoc, {
      title: "仓库标签",
      services: { convertMonochromeImage: monoConvert, exportPdf: monoExportPdf },
    });
    expect(monoPdf.pdfColorMode).toBe("monochrome");
    expect(monoPdf.filename).toBe("仓库标签.pdf");
    expect(monoConvert).toHaveBeenCalledTimes(1);
    expect(monoExportPdf).toHaveBeenCalledWith(
      expect.objectContaining({ color_mode: "monochrome", title: "仓库标签" }),
    );

    const colorDoc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 60,
        heightMm: 25,
        dpi: 320,
      }),
      objects: [makeMonoText("t-color", "Color")],
    };
    const colorExportPdf = vi.fn(async (req) => ({
      pdf_base64: btoa("%PDF-1.4\n"),
      pages: req.pages.length,
    }));
    const colorPdf = await exportUnifiedPdf(colorDoc, {
      title: "color-card",
      services: { exportPdf: colorExportPdf },
    });
    expect(colorPdf.pdfColorMode).toBe("full_color");
    expect(colorExportPdf).toHaveBeenCalledWith(
      expect.objectContaining({ color_mode: "full_color" }),
    );
    expect(pdfColorModeForDocument("bicolor_black_red")).toBe("bicolor_black_red");
  });

  it("omits shape parameters on PDF export when neither device profile nor document defines a label_shape (F4-1)", async () => {
    const plainDoc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 60,
        heightMm: 25,
        dpi: 320,
      }),
      objects: [makeMonoText("t-plain", "Plain")],
    };
    const exportPdf = vi.fn(async (req) => ({
      pdf_base64: btoa("%PDF-1.4\n"),
      pages: req.pages.length,
    }));

    await exportUnifiedPdf(plainDoc, {
      title: "plain-pdf",
      clipToShape: true,
      drawOutline: true,
      services: { exportPdf },
    });

    expect(exportPdf).toHaveBeenCalledTimes(1);
    const req = exportPdf.mock.calls[0]?.[0] as Record<string, unknown>;
    expect(Object.keys(req).sort()).toEqual(["color_mode", "pages", "title"]);
    expect(req.label_shape).toBeUndefined();
    expect(req.orientation).toBeUndefined();
    expect(req.upright_bitmap).toBeUndefined();
    expect(req.clip_to_shape).toBeUndefined();
    expect(req.draw_outline).toBeUndefined();
  });

  it("forwards effective label_shape (device over document), orientation, upright_bitmap, clip_to_shape, and draw_outline on PDF export (F4-1)", async () => {
    const docWithRoundShape: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 25.4,
        heightMm: 25.4,
        dpi: 300,
        orientation: "portrait",
        labelShape: { kind: "round" },
      }),
      objects: [makeMonoText("t-round", "CD")],
    };
    const monoConvert = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: 300,
      height: 300,
      black_ratio: 0.1,
      warnings: [],
    }));
    const exportPdf = vi.fn(async (req) => ({
      pdf_base64: btoa("%PDF-1.4\n"),
      pages: req.pages.length,
    }));

    // 1. Offline document shape fallback with portrait orientation + explicit clip/outline switches
    await exportUnifiedPdf(docWithRoundShape, {
      title: "round-offline",
      clipToShape: true,
      drawOutline: true,
      services: { convertMonochromeImage: monoConvert, exportPdf },
    });
    expect(exportPdf).toHaveBeenLastCalledWith(
      expect.objectContaining({
        title: "round-offline",
        color_mode: "monochrome",
        label_shape: { kind: "round" },
        orientation: "portrait",
        upright_bitmap: false,
        clip_to_shape: true,
        draw_outline: true,
      }),
    );

    // 2. Device profile shape wins over document shape; native monochrome portrait rotates to landscape
    const cdDoc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 52.32,
        heightMm: 52.32,
        dpi: 300,
        orientation: "portrait",
        labelShape: { kind: "round" },
      }),
      objects: [makeMonoText("t-cd", "CD")],
    };
    const cdConvert = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: 618,
      height: 618,
      black_ratio: 0.1,
      warnings: [],
    }));
    const cdProfile = {
      id: "standard",
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 618,
      min_length_dots: 618,
      max_length_dots: 618,
      upright_bitmap: false,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    } as unknown as PrintModeProfile;
    const qlCaps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [cdProfile],
    } as unknown as PrintCapabilities;

    await exportUnifiedPdf(cdDoc, {
      title: "cd-device",
      useDeviceResolution: true,
      clipToShape: false,
      drawOutline: true,
      targetSpec: { capabilities: qlCaps, profile: cdProfile },
      services: { convertMonochromeImage: cdConvert, exportPdf },
    });
    expect(exportPdf).toHaveBeenLastCalledWith(
      expect.objectContaining({
        title: "cd-device",
        color_mode: "monochrome",
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        orientation: "landscape",
        upright_bitmap: false,
        clip_to_shape: false,
        draw_outline: true,
      }),
    );

    // 3. Upright bitmap device (FBPL) forwards upright_bitmap: true
    const uprightProfile = {
      id: "standard",
      feed_dpi: 203,
      head_dpi: 203,
      printable_height_points: 400,
      min_length_dots: 200,
      max_length_dots: 2000,
      upright_bitmap: true,
      label_shape: { kind: "oval" },
    } as unknown as PrintModeProfile;
    const fbplCaps = {
      adapter: "brother_fbpl",
      model: "TD-4420TN",
      native: true,
      modes: [uprightProfile],
    } as unknown as PrintCapabilities;
    const fbplConvert = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: Math.round((25.4 * 203) / 25.4),
      height: Math.round((25.4 * 203) / 25.4),
      black_ratio: 0.1,
      warnings: [],
    }));

    await exportUnifiedPdf(docWithRoundShape, {
      title: "fbpl-oval",
      useDeviceResolution: true,
      targetSpec: { capabilities: fbplCaps, profile: uprightProfile },
      services: { convertMonochromeImage: fbplConvert, exportPdf },
    });
    expect(exportPdf).toHaveBeenLastCalledWith(
      expect.objectContaining({
        title: "fbpl-oval",
        label_shape: { kind: "oval" },
        upright_bitmap: true,
        clip_to_shape: true,
        draw_outline: false,
      }),
    );
  });

  it("exports monochrome PNG via /api/images/monochrome and validates JSON export", async () => {
    const monoDoc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 40,
        heightMm: 20,
        dpi: 180,
      }),
      objects: [makeMonoText("t1", "PNG")],
    };
    const monoConvert = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: Math.round((40 * 180) / 25.4),
      height: Math.round((20 * 180) / 25.4),
      black_ratio: 0.1,
      warnings: [],
    }));

    const png = await exportUnifiedPng(monoDoc, {
      title: "test/label:1",
      services: { convertMonochromeImage: monoConvert },
    });
    expect(png.filename).toBe("test_label_1.png");
    expect(png.blob.type).toBe("image/png");
    expect(monoConvert).toHaveBeenCalledTimes(1);

    const jsonRes = exportUnifiedJson(monoDoc, { title: "v3-doc" });
    expect(jsonRes.filename).toBe("v3-doc.json");
    expect(JSON.parse(jsonRes.json).schema_version).toBe(3);

    const broken = { ...monoDoc, schema_version: 2 } as unknown as UnifiedDocument;
    expect(() => exportUnifiedJson(broken)).toThrow("EXPORT_DOCUMENT_INVALID");
    expect(sanitizeExportFilename("  ", ".png")).toBe("label.png");
  });

  it("uses explicit legacy_star_stroke flag identically on stage and export, without implicit star_ratio 44 magic", async () => {
    const createRecordingCtx = () => {
      const points: Array<[number, number]> = [];
      let strokeLineJoin = "";
      const noop = () => {};
      const ctxObj = {
        save: noop,
        restore: noop,
        beginPath: noop,
        closePath: noop,
        moveTo: (x: number, y: number) => points.push([x, y]),
        lineTo: (x: number, y: number) => points.push([x, y]),
        fill: noop,
        stroke: () => {
          strokeLineJoin = ctxObj.lineJoin;
        },
        setLineDash: noop,
        fillStyle: "#000000",
        strokeStyle: "#000000",
        lineWidth: 1,
        lineJoin: "miter",
        lineCap: "butt",
        miterLimit: 10,
      };
      return {
        ctx: ctxObj as unknown as CanvasRenderingContext2D,
        read: () => ({ points, strokeLineJoin }),
      };
    };

    const makeStar = (starRatio: number, legacyStarStroke?: boolean): UnifiedShapeObject => ({
      id: `star-${String(starRatio)}-${String(Boolean(legacyStarStroke))}`,
      type: "shape",
      name: "star",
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
      shape_kind: "polygon",
      radius_mm: 0,
      sides: 5,
      star: true,
      star_ratio: starRatio,
      ...(legacyStarStroke !== undefined ? { legacy_star_stroke: legacyStarStroke } : {}),
      arc_kind: "pie",
      start_angle: 0,
      end_angle: 270,
      fill_color: "#F1C40F",
      fill_pattern: "solid",
      stroke_color: "#000000",
      stroke_width_mm: 0.4,
      line_style: "solid",
      dash: [],
    });

    const renderBoth = async (star: UnifiedShapeObject) => {
      const exportRec = createRecordingCtx();
      await drawColorObjectLocal(exportRec.ctx, star, {
        colorMode: "full_color",
        pxPerMm: 10,
        baseDpi: 254,
        wPx: 100,
        hPx: 100,
        assets: EMPTY_ASSET_REGISTRY,
        assetsById: new Map(),
        inlineBySource: new Map(),
        symbolLib: null,
        simulateBicolor: false,
        row: {},
        sequence: null,
        index: 0,
        now: new Date("2026-06-01T00:00:00Z"),
        draft: false,
        services: {},
        warnings: [],
      });
      const stageRec = createRecordingCtx();
      drawUnifiedShapeOrLineOnContext(stageRec.ctx, star, "full_color", 100, 100, 10);
      return { exportOut: exportRec.read(), stageOut: stageRec.read() };
    };

    // Explicit legacy_star_stroke=true -> no stroke inset (top vertex y === 0) + round line joins on both stage & export
    const legacyStar44 = await renderBoth(makeStar(44, true));
    expect(legacyStar44.exportOut.strokeLineJoin).toBe("round");
    expect(legacyStar44.stageOut.strokeLineJoin).toBe("round");
    expect(legacyStar44.exportOut.points[0]?.[1]).toBeCloseTo(0, 6);
    expect(legacyStar44.stageOut.points[0]?.[1]).toBeCloseTo(0, 6);
    expect(legacyStar44.stageOut.points).toEqual(legacyStar44.exportOut.points);

    // Without legacy_star_stroke (even when star_ratio === 44!) -> unified inset stroke (y === 2) + miter joins on both stage & export
    const unifiedStar44 = await renderBoth(makeStar(44));
    expect(unifiedStar44.exportOut.strokeLineJoin).toBe("miter");
    expect(unifiedStar44.stageOut.strokeLineJoin).toBe("miter");
    expect(unifiedStar44.exportOut.points[0]?.[1]).toBeCloseTo(2, 6);
    expect(unifiedStar44.stageOut.points[0]?.[1]).toBeCloseTo(2, 6);
    expect(unifiedStar44.stageOut.points).toEqual(unifiedStar44.exportOut.points);

    const unifiedStar45 = await renderBoth(makeStar(45, false));
    expect(unifiedStar45.exportOut.strokeLineJoin).toBe("miter");
    expect(unifiedStar45.stageOut.strokeLineJoin).toBe("miter");
    expect(unifiedStar45.exportOut.points[0]?.[1]).toBeCloseTo(2, 6);
    expect(unifiedStar45.stageOut.points[0]?.[1]).toBeCloseTo(2, 6);
  });

  it("B-4: reports concise empty-label error without row prefix when no dataset is loaded", async () => {
    const emptyDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
      dpi: 300,
    });

    await expect(prepareUnifiedMonoPages(emptyDoc, {})).rejects.toThrow(/^标签没有内容$/);

    const rowItem = {
      sourceIndex: 0,
      row: { 名称: "A" },
      values: ["A"],
      marked: false,
      visible: true,
      hidden: false,
    };
    await expect(
      prepareUnifiedMonoPages(emptyDoc, {
        dataView: {
          allRows: [rowItem],
          visibleRows: [rowItem],
        } as unknown as NonNullable<Parameters<typeof prepareUnifiedMonoPages>[1]>["dataView"],
      }),
    ).rejects.toThrow("第 1 行：标签没有内容");
  });
});
