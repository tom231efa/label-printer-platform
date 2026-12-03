// @vitest-environment happy-dom
import fs from "node:fs";
import path from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type LabelShape,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { editorModel, type MonoSequence } from "../../shared-mono/index.ts";
import {
  projectUnifiedDocumentToMono,
  resolveUnifiedTextContent,
} from "../mono-bridge/mono-projection.ts";
import { compileFinalOutputMask } from "./final-output-mask.ts";
import { collectExportBoundsWarnings } from "./unified-bounds-warnings.ts";
import { exportUnifiedPages, exportUnifiedPng } from "./unified-exporter.ts";
import { freezeObjectForSingleRecord } from "./unified-record-plan.ts";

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

function makeText(id: string, content: string): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 40,
    height_mm: 12,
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
      stroke_color: "#000000",
      stroke_width_mm: 0.3,
      shadow_color: "#000000",
      shadow_opacity: 0.35,
      shadow_offset_x_mm: 0.5,
      shadow_offset_y_mm: 0.5,
      shadow_blur_mm: 0.5,
    },
  };
}

function makeTextDoc(colorMode: UnifiedColorMode, content: string) {
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 50,
    heightMm: 24,
    dpi: 300,
    marginPreset: "none",
    bleedMm: 0,
  });
  const text = makeText("txt_1", content);
  doc.objects.push(text);
  return { doc, text };
}

function makeBarcodeDoc(colorMode: UnifiedColorMode, content: string) {
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 50,
    heightMm: 24,
    dpi: 300,
    marginPreset: "none",
    bleedMm: 0,
  });
  const bc: UnifiedBarcodeObject = {
    id: "bc_1",
    type: "barcode",
    name: "条码",
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 30,
    height_mm: 12,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content,
    symbology: "CODE_128",
    size_mode: "px",
    scale: 2,
    bar_height: 40,
    include_text: false,
    color: "#000000",
    options: {},
  };
  doc.objects.push(bc);
  return { doc, bc };
}

beforeEach(() => {
  vi.restoreAllMocks();
  mockCanvas2dForHappyDom();
});

describe("R4 B5 (item 2): frozen literal text/barcode values are never re-evaluated", () => {
  it("keeps literal {{other}}, date format tokens, and {{seq}} intact after freezing", () => {
    const row = {
      v: "{{other}}",
      other: "WRONG",
      dtVal: "YYYY-MM-DD HH:mm:ss",
      seqVal: "{{seq}}",
    };
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const sequence = {
      ...baseDoc.sequence,
      enabled: true,
      field: "seq",
      start: 1,
      step: 1,
      prefix: "S-",
      suffix: "",
    };
    const ctx = { row, sequence, index: 5, now: new Date(2026, 11, 3, 12, 34, 56) };

    for (const [tmpl, expected] of [
      ["{{v}}", "{{other}}"],
      ["{{dtVal}}", "YYYY-MM-DD HH:mm:ss"],
      ["{{seqVal}}", "{{seq}}"],
    ] as const) {
      const { text } = makeTextDoc("full_color", tmpl);
      const frozen = freezeObjectForSingleRecord(text, ctx);
      expect(frozen.type).toBe("text");
      if (frozen.type !== "text") continue;
      expect(frozen.content).toBe(expected);
      expect(frozen.content_literal).toBe(true);
      const rendered = resolveUnifiedTextContent(frozen, ctx);
      expect(rendered.text).toBe(expected);
    }
  });

  it("does not report unbound field warning when a bound row value literally contains {{other}}", () => {
    const { doc } = makeTextDoc("monochrome", "{{v}}");
    const mono = projectUnifiedDocumentToMono(doc);
    const warnings = editorModel.documentWarnings(
      mono,
      { v: "{{other}}", other: "WRONG" },
      doc.sequence as unknown as MonoSequence,
      0,
    );
    expect(warnings.some((w) => w.includes("未绑定"))).toBe(false);

    // Genuine unbound placeholder MUST still warn
    const { doc: badDoc } = makeTextDoc("monochrome", "{{missing}}");
    const badWarnings = editorModel.documentWarnings(
      projectUnifiedDocumentToMono(badDoc),
      { v: "ok" },
      badDoc.sequence as unknown as MonoSequence,
      0,
    );
    expect(badWarnings.some((w) => w.includes("未绑定"))).toBe(true);
  });

  it("exports monochrome whole-page and selection without throwing unbound-field error when row.v is {{other}}", async () => {
    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
    const row = { v: "{{other}}", other: "WRONG" };

    for (const mode of modes) {
      const { doc, text } = makeTextDoc(mode, "{{v}}");
      const fullRes = await exportUnifiedPng(doc, {
        dataContext: { row, index: 0 },
        services: {
          convertMonochromeImage: async (_b64, _s) => ({
            png_base64: TINY_PNG_BASE64,
            width: Math.round((doc.canvas.width_mm * 300) / 25.4),
            height: Math.round((doc.canvas.height_mm * 300) / 25.4),
            black_ratio: 0.2,
          }),
        },
      });
      expect(fullRes.widthPx, mode).toBeGreaterThan(0);

      const selRes = await exportUnifiedPng(doc, {
        selectedOnly: true,
        selectedIds: [text.id],
        dataContext: { row, index: 0 },
        services: {
          convertMonochromeImage: async () => ({
            png_base64: TINY_PNG_BASE64,
            width: Math.round((text.width_mm * 300) / 25.4),
            height: Math.round((text.height_mm * 300) / 25.4),
            black_ratio: 0.2,
          }),
        },
      });
      expect(selRes.widthPx, mode).toBeGreaterThan(0);
    }
  });

  it("passes literal {{other}} (not WRONG) to barcode generation during selected-only export across all 3 modes", async () => {
    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

    for (const mode of modes) {
      const literalVal = `{{other_${mode}}}`;
      const { doc, bc } = makeBarcodeDoc(mode, "{{v}}");
      const seenTexts: string[] = [];
      const generateBarcode = vi.fn(async (body: Record<string, unknown>) => {
        seenTexts.push(String(body.text ?? ""));
        return { png_base64: TINY_PNG_BASE64, width: 100, height: 40, effective_scale: 2 };
      });
      const inlineImageLoader = vi.fn(
        async () =>
          ({
            width: 100,
            height: 40,
            naturalWidth: 100,
            naturalHeight: 40,
          }) as unknown as HTMLImageElement,
      );

      await exportUnifiedPng(doc, {
        selectedOnly: true,
        selectedIds: [bc.id],
        dataContext: {
          row: { v: literalVal, [`other_${mode}`]: "WRONG" },
          index: 0,
        },
        services: {
          generateBarcode,
          inlineImageLoader,
          convertMonochromeImage: async () => ({
            png_base64: TINY_PNG_BASE64,
            width: Math.round((bc.width_mm * 300) / 25.4),
            height: Math.round((bc.height_mm * 300) / 25.4),
            black_ratio: 0.5,
          }),
        },
      });

      expect(seenTexts.length, mode).toBeGreaterThan(0);
      expect(seenTexts, mode).toEqual(seenTexts.map(() => literalVal));
    }
  });
});

function makeBlackSquare(id: string, xMm: number, yMm: number, sizeMm: number): UnifiedShapeObject {
  return {
    id,
    type: "shape",
    name: id,
    parent_id: null,
    x_mm: xMm,
    y_mm: yMm,
    width_mm: sizeMm,
    height_mm: sizeMm,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 0,
    sides: 5,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#000000",
    fill_pattern: "solid",
    stroke_color: "none",
    stroke_width_mm: 0,
    line_style: "solid",
    dash: [],
  };
}

describe("R4 B6 (rows 1-2): hard mask matches backend encoders and removes duplicate template aux regions", () => {
  const repoRoot = path.resolve(import.meta.dirname, "../../../../..");
  const readWebTemplates = (fileName: string) => {
    const raw = JSON.parse(fs.readFileSync(path.join(repoRoot, "web", fileName), "utf8")) as {
      templates: Array<{
        id: string;
        document: {
          width_mm: number;
          height_mm: number;
          label_shape?: LabelShape;
          guide_regions?: Array<{
            x_mm: number;
            y_mm: number;
            width_mm: number;
            height_mm: number;
            name?: string;
            no_print?: boolean;
          }>;
        };
      }>;
    };
    return raw.templates;
  };

  it("B6 row 1: QL2 rounded corners (glasses 30x18, price tag 57x26) are hints only, not hard-masked", async () => {
    const cases: ReadonlyArray<{
      readonly name: string;
      readonly widthMm: number;
      readonly heightMm: number;
      readonly shape: LabelShape;
    }> = [
      {
        name: "ql2-glasses-30x18",
        widthMm: 30,
        heightMm: 18,
        shape: { kind: "glasses", corner_radius_mm: 1.2 },
      },
      {
        name: "ql2-pricetag-57x26",
        widthMm: 57,
        heightMm: 26,
        shape: {
          kind: "price_tag",
          corner_radius_mm: 2.2,
          keepout_zones: [
            {
              kind: "cutout",
              enforcement: "warn",
              rect: { feed_start_mm: 5, feed_end_mm: 15, cross_end_mm: 19 },
            },
          ],
        },
      },
    ];

    for (const c of cases) {
      const wPx = Math.round((c.widthMm * 300) / 25.4);
      const hPx = Math.round((c.heightMm * 300) / 25.4);
      const mask = compileFinalOutputMask({
        wireWidthPx: wPx,
        wireHeightPx: hPx,
        widthMm: c.widthMm,
        heightMm: c.heightMm,
        orientation: "landscape",
        feedDpi: 300,
        headDpi: 300,
        labelShape: c.shape,
      });
      // Corner at (0.02, 0.02) mm is NOT cleared by QL2 encoder -> must be allowed
      expect(mask.allowsPixel(0, 0), c.name).toBe(true);
      expect(mask.allowsPointMm(0.02, 0.02), c.name).toBe(true);

      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: c.widthMm,
        heightMm: c.heightMm,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.label_shape = c.shape;
      doc.objects.push(makeBlackSquare("corner-dot", 0.02, 0.02, 0.2));

      // Must NOT reject corner block
      const batch = await exportUnifiedPages(doc, {}, { rasterizeMonochrome: false });
      expect(batch.pages, c.name).toHaveLength(1);
      // But bounds warnings STILL produce an out-of-outline hint
      const warnings = collectExportBoundsWarnings(doc, { labelShape: c.shape });
      expect(
        warnings.some((w) => w.includes("轮廓") || w.includes("超出")),
        c.name,
      ).toBe(true);
    }
  });

  it("B6 row 2: QL 58 mm CD template allows blocks outside the 22 mm circle at (34.5,34.5) and (16.3,16.3) while rejecting inside center hole", async () => {
    const archiveTemplates = readWebTemplates("templates-archive.json");
    const cdTpl = archiveTemplates.find((t) => t.id === "archive-cd-58dia");
    expect(cdTpl).toBeDefined();
    expect(cdTpl?.document.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
    expect(cdTpl?.document.guide_regions ?? []).toEqual([]);

    const cdMask = compileFinalOutputMask({
      wireWidthPx: 618,
      wireHeightPx: 618,
      widthMm: 52.32,
      heightMm: 52.32,
      orientation: "landscape",
      feedDpi: 300,
      headDpi: 300,
      labelShape: cdTpl?.document.label_shape,
    });

    // Review repro positions: both strictly outside the 22 mm circle (center 26.16, r=11 mm),
    // yet inside the old 22x22 mm square [15.16..37.16].
    expect(cdMask.allowsPointMm(35.0, 35.0)).toBe(true);
    expect(cdMask.allowsPointMm(16.8, 16.8)).toBe(true);
    // Inside the 22 mm center hole MUST still be excluded
    expect(cdMask.allowsPointMm(26.16, 26.16)).toBe(false);

    for (const [xMm, yMm] of [
      [34.5, 34.5],
      [16.3, 16.3],
    ] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 52.32,
        heightMm: 52.32,
        dpi: 300,
        marginPreset: "none",
        bleedMm: 0,
      });
      doc.canvas.label_shape = { kind: "round", center_hole: { diameter_mm: 22 } };
      doc.guide_regions = cdTpl?.document.guide_regions ?? [];
      doc.objects.push(makeBlackSquare("outside-hole", xMm, yMm, 1));
      const res = await exportUnifiedPages(doc, {}, { rasterizeMonochrome: false });
      expect(res.pages, `(${xMm},${yMm})`).toHaveLength(1);
    }

    // Control: block strictly inside the 22 mm center hole is rejected
    const holeDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 52.32,
      heightMm: 52.32,
      dpi: 300,
      marginPreset: "none",
      bleedMm: 0,
    });
    holeDoc.canvas.label_shape = { kind: "round", center_hole: { diameter_mm: 22 } };
    holeDoc.objects.push(makeBlackSquare("inside-hole", 25.66, 25.66, 1));
    await expect(exportUnifiedPages(holeDoc, {}, { rasterizeMonochrome: false })).rejects.toThrow(
      "内容全部超出可打印区",
    );
  });

  it("guide_regions and multi_column gaps never enter hard masks in compileFinalOutputMask or export", async () => {
    const mask = compileFinalOutputMask({
      wireWidthPx: 1181,
      wireHeightPx: 591,
      widthMm: 100,
      heightMm: 50,
      orientation: "landscape",
      feedDpi: 300,
      headDpi: 300,
      labelShape: {
        kind: "rectangular",
        keepout_zones: [
          {
            kind: "rfid_inlay",
            enforcement: "warn",
            rect: { feed_start_mm: 70, feed_end_mm: 98, cross_start_mm: 2, cross_end_mm: 48 },
          },
        ],
        multi_column: { columns: 2, cross_gap_mm: 4 },
      },
    });
    expect(mask.hasMask).toBe(false);
    expect(mask.allowsPointMm(80, 25)).toBe(true);
    expect(mask.allowsPointMm(3, 10)).toBe(true);
    expect(mask.allowsPointMm(50, 25)).toBe(true);

    // Even when a document carries a no_print guide_region, export must not hard-block it
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 100,
      heightMm: 50,
      dpi: 300,
      marginPreset: "none",
      bleedMm: 0,
    });
    doc.guide_regions = [
      { x_mm: 70, y_mm: 2, width_mm: 28, height_mm: 46, name: "RFID 芯片禁压区", no_print: true },
    ];
    doc.objects.push(makeBlackSquare("in-guide", 80, 20, 4));
    const res = await exportUnifiedPages(doc, {}, { rasterizeMonochrome: false });
    expect(res.pages).toHaveLength(1);
  });
});
