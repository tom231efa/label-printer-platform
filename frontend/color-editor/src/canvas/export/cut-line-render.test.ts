// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  MANUAL_CUT_LINE_SHAPES,
  type ManualCutLineItem,
} from "../../model/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import {
  CUT_LINE_WIDTH_MM,
  composeShapePrintPreviewCanvas,
  drawCutLines,
  exportUnifiedPdf,
  exportUnifiedPng,
  prepareUnifiedMonoDocumentForNative,
  renderUnifiedColorPage,
  renderUnifiedMonoPage,
  resolveCutLineDashPx,
  resolveCutLineStrokeWidthPx,
} from "./index.ts";

interface RecordedStroke {
  readonly strokeStyle: string;
  readonly lineWidth: number;
  readonly dash: readonly number[];
  readonly lineCap: string;
  readonly rectArgs?: readonly number[];
  readonly moveToArgs?: readonly number[];
  readonly lineToArgs?: readonly number[];
}

function installRecordingCanvas2d() {
  const strokes: RecordedStroke[] = [];
  let currentDash: number[] = [];
  let lastRect: number[] | undefined;
  let lastMoveTo: number[] | undefined;
  let lastLineTo: number[] | undefined;
  let scaleStack: Array<{ sx: number; sy: number }> = [{ sx: 1, sy: 1 }];
  const curScale = () => scaleStack[scaleStack.length - 1] ?? { sx: 1, sy: 1 };

  const ctx = {
    strokeStyle: "#000000",
    fillStyle: "#FFFFFF",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    miterLimit: 10,
    globalAlpha: 1,
    globalCompositeOperation: "source-over",
    imageSmoothingEnabled: true,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save: vi.fn(() => {
      scaleStack.push({ ...curScale() });
    }),
    restore: vi.fn(() => {
      if (scaleStack.length > 1) scaleStack.pop();
    }),
    translate: vi.fn(),
    scale: vi.fn((sx: number, sy: number) => {
      const top = curScale();
      top.sx *= sx;
      top.sy *= sy;
    }),
    rotate: vi.fn(),
    setTransform: vi.fn(() => {
      scaleStack = [{ sx: 1, sy: 1 }];
    }),
    beginPath: vi.fn(() => {
      lastRect = undefined;
      lastMoveTo = undefined;
      lastLineTo = undefined;
    }),
    closePath: vi.fn(),
    clip: vi.fn(),
    rect: vi.fn((x: number, y: number, w: number, h: number) => {
      const { sx, sy } = curScale();
      lastRect = [x * sx, y * sy, w * sx, h * sy];
    }),
    moveTo: vi.fn((x: number, y: number) => {
      const { sx, sy } = curScale();
      lastMoveTo = [x * sx, y * sy];
    }),
    lineTo: vi.fn((x: number, y: number) => {
      const { sx, sy } = curScale();
      lastLineTo = [x * sx, y * sy];
    }),
    arc: vi.fn(),
    arcTo: vi.fn(),
    ellipse: vi.fn(),
    quadraticCurveTo: vi.fn(),
    bezierCurveTo: vi.fn(),
    fill: vi.fn(),
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    clearRect: vi.fn(),
    fillText: vi.fn(),
    strokeText: vi.fn(),
    drawImage: vi.fn(),
    setLineDash: vi.fn((dash: number[]) => {
      currentDash = [...dash];
    }),
    stroke: vi.fn(() => {
      strokes.push({
        strokeStyle: String(ctx.strokeStyle),
        lineWidth: ctx.lineWidth,
        dash: [...currentDash],
        lineCap: String(ctx.lineCap),
        rectArgs: lastRect,
        moveToArgs: lastMoveTo,
        lineToArgs: lastLineTo,
      });
    }),
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({ width: text.length * 6 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: w,
      height: h,
      data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
    }),
    putImageData: vi.fn(),
    createPattern: () => ({}),
  };

  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctx as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(
    () =>
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((cb) => {
    cb(new Blob([Uint8Array.from([137, 80, 78, 71])], { type: "image/png" }));
  });

  return { ctx, strokes };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("shared cut-line renderer & full-color output pipelines (F6-1)", () => {
  it("uses 0.50 pt dual-stroke (solid white underlay + [2w, 2w] black dash) for all 7 shapes", () => {
    const { ctx, strokes } = installRecordingCanvas2d();
    const pxPerMm = 313 / 25.4;
    const items: ManualCutLineItem[] = MANUAL_CUT_LINE_SHAPES.map((shape, idx) => ({
      id: `cut-${String(idx)}`,
      shape,
      x_mm: 5 + idx * 6,
      y_mm: 4,
      width_mm: 10,
      height_mm: shape === "line" ? 0 : 10,
      ...(shape === "rounded_rectangle" ? { corner_radius_mm: 2 } : {}),
    }));

    drawCutLines(ctx as unknown as CanvasRenderingContext2D, items, {
      canvasWidthMm: 85,
      pxPerMm,
      forOutput: true,
      printableOnly: true,
    });

    const expectedWidth = resolveCutLineStrokeWidthPx(pxPerMm, 1, true);
    expect(expectedWidth).toBeCloseTo(CUT_LINE_WIDTH_MM * pxPerMm, 4);
    expect(strokes).toHaveLength(MANUAL_CUT_LINE_SHAPES.length * 2);

    for (let i = 0; i < MANUAL_CUT_LINE_SHAPES.length; i += 1) {
      const underlay = strokes[i * 2];
      const overlay = strokes[i * 2 + 1];
      expect(underlay?.strokeStyle).toBe("#FFFFFF");
      expect(underlay?.dash).toEqual([]);
      expect(underlay?.lineCap).toBe("butt");
      expect(underlay?.lineWidth).toBeCloseTo(expectedWidth, 4);

      expect(overlay?.strokeStyle).toBe("#000000");
      expect(overlay?.dash).toEqual(resolveCutLineDashPx(expectedWidth));
      expect(overlay?.lineCap).toBe("butt");
      expect(overlay?.lineWidth).toBeCloseTo(expectedWidth, 4);
    }
  });

  it("rasterizes printable cut lines into renderUnifiedColorPage at exact coordinates matching preview and skips non-printable ones", async () => {
    const { strokes } = installRecordingCanvas2d();
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
      dpi: 320,
      marginPreset: "none",
    });
    doc.canvas.cut_lines = [
      { id: "cut-rect", shape: "rectangle", x_mm: 10, y_mm: 8, width_mm: 25, height_mm: 15 },
      {
        id: "cut-guide-only",
        shape: "circle",
        x_mm: 40,
        y_mm: 10,
        width_mm: 12,
        height_mm: 12,
        printable: false,
      },
    ];

    const res = await renderUnifiedColorPage(doc, { encodePng: false });
    const pxPerMm = res.geometry.pxPerMm;
    expect(strokes).toHaveLength(2);
    expect(strokes[0]?.strokeStyle).toBe("#FFFFFF");
    expect(strokes[1]?.strokeStyle).toBe("#000000");
    expect(strokes[1]?.rectArgs?.[0]).toBeCloseTo(10 * pxPerMm, 2);
    expect(strokes[1]?.rectArgs?.[1]).toBeCloseTo(8 * pxPerMm, 2);
    expect(strokes[1]?.rectArgs?.[2]).toBeCloseTo(25 * pxPerMm, 2);
    expect(strokes[1]?.rectArgs?.[3]).toBeCloseTo(15 * pxPerMm, 2);
  });

  it("performs zero cut-line stroke operations when cut_lines is empty (0-diff golden invariant)", async () => {
    const { strokes } = installRecordingCanvas2d();
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
      dpi: 320,
      marginPreset: "none",
    });

    await renderUnifiedColorPage(doc, { encodePng: false, draft: true });
    expect(strokes).toHaveLength(0);
  });

  it("includes cut lines in both exportUnifiedPng and exportUnifiedPdf outputs", async () => {
    const { strokes } = installRecordingCanvas2d();
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
      dpi: 320,
      marginPreset: "none",
    });
    doc.canvas.cut_lines = [
      { id: "cut-1", shape: "rectangle", x_mm: 12, y_mm: 10, width_mm: 30, height_mm: 20 },
    ];

    await exportUnifiedPng(doc, { title: "vc-cut" });
    expect(strokes.some((s) => s.strokeStyle === "#FFFFFF" && s.rectArgs != null)).toBe(true);
    expect(strokes.some((s) => s.strokeStyle === "#000000" && s.rectArgs != null)).toBe(true);

    strokes.length = 0;
    const exportPdf = vi.fn(async () => ({ pdf_base64: btoa("%PDF-1.4\n"), pages: 1 }));
    await exportUnifiedPdf(doc, {
      title: "vc-cut-pdf",
      services: { exportPdf },
    });
    expect(exportPdf).toHaveBeenCalledTimes(1);
    expect(strokes.some((s) => s.strokeStyle === "#FFFFFF" && s.rectArgs != null)).toBe(true);
    expect(strokes.some((s) => s.strokeStyle === "#000000" && s.rectArgs != null)).toBe(true);
  });

  it("does not double-draw printable cut lines in composeShapePrintPreviewCanvas", () => {
    const { strokes } = installRecordingCanvas2d();
    const src = document.createElement("canvas");
    src.width = 400;
    src.height = 200;

    composeShapePrintPreviewCanvas(src, {
      shape: { kind: "continuous", manual_cut_lines: { supported: true, min_edge_inset_mm: 1 } },
      widthMm: 85,
      heightMm: 50,
      orientation: "landscape",
      cutLines: [
        { id: "cut-print", shape: "rectangle", x_mm: 10, y_mm: 10, width_mm: 20, height_mm: 15 },
        {
          id: "cut-guide",
          shape: "line",
          x_mm: 40,
          y_mm: 10,
          width_mm: 20,
          height_mm: 0,
          printable: false,
        },
      ],
    });

    // Printable cut line must NOT be re-stroked in black/white on preview overlay
    expect(strokes.some((s) => s.strokeStyle === "#000000")).toBe(false);
    expect(strokes.some((s) => s.strokeStyle === "#FFFFFF")).toBe(false);
    // Non-printable guide-only cut line still draws as a green screen guide
    expect(strokes.some((s) => s.strokeStyle === "#107c10")).toBe(true);
  });
});

describe("continuous tape cut lines in monochrome & bicolor output pipelines (F6-2)", () => {
  it("transforms cut lines during portrait -90° rotation and feed-margin cropping in prepareUnifiedMonoDocumentForNative", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 24,
      heightMm: 80,
      orientation: "portrait",
      dpi: 360,
      marginPreset: "medium",
    });
    doc.canvas.cut_lines = [
      { id: "cut_1", shape: "line", x_mm: 0, y_mm: 25.4, width_mm: 24, height_mm: 0 },
      { id: "cut_2", shape: "line", x_mm: 0, y_mm: 50.8, width_mm: 24, height_mm: 0 },
    ];

    const caps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      fields: { margin_mm: { supported: true, adjustable: true, min: 2, max: 50 } },
    };
    const profile = {
      id: "standard",
      label: "标准",
      feed_dpi: 360,
      head_dpi: 360,
      printable_height_points: 340,
      min_length_dots: 200,
      max_length_dots: 14173,
      tape_width_mm: 24,
      margin_dots: 28,
      min_margin_dots: 28,
      max_margin_dots: 708,
      actual_margin_mm: 2,
      upright_bitmap: false,
    };

    const prepared = prepareUnifiedMonoDocumentForNative(doc, caps as never, profile as never);
    expect(prepared.rotated).toBe(true);
    expect(prepared.split.croppedFeedMm).toBeGreaterThan(0);

    const cuts = prepared.doc.canvas.cut_lines ?? [];
    expect(cuts).toHaveLength(2);
    expect(cuts[0]?.x_mm).toBeCloseTo(25.4 - prepared.split.croppedFeedMm, 3);
    expect(cuts[0]?.y_mm).toBeCloseTo(0, 3);
    expect(cuts[0]?.width_mm).toBeCloseTo(0, 3);
    expect(cuts[0]?.height_mm).toBeCloseTo(24, 3);
    expect(cuts[1]?.x_mm).toBeCloseTo(50.8 - prepared.split.croppedFeedMm, 3);
  });

  it("rasterizes continuous cut lines into monochrome render, PNG export, and PDF export while keeping empty docs untouched", async () => {
    const { strokes } = installRecordingCanvas2d();
    const plainMono = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 360,
      marginPreset: "none",
    });

    await renderUnifiedMonoPage(plainMono, { encodePng: false, draft: true });
    expect(strokes).toHaveLength(0);

    const cutMono = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 360,
      marginPreset: "none",
    });
    cutMono.objects.push(
      createUnifiedObject("text", cutMono, {
        content: "A1",
        x_mm: 4,
        y_mm: 6,
        width_mm: 18,
        height_mm: 8,
      }),
    );
    cutMono.canvas.cut_lines = [
      { id: "cut_1", shape: "line", x_mm: 25.4, y_mm: 0, width_mm: 0, height_mm: 24 },
      { id: "cut_2", shape: "line", x_mm: 50.8, y_mm: 0, width_mm: 0, height_mm: 24 },
    ];

    const monoRes = await renderUnifiedMonoPage(cutMono, { encodePng: false });
    const blackStrokes = strokes.filter((s) => s.strokeStyle === "#000000");
    expect(blackStrokes).toHaveLength(2);
    const scaleX = monoRes.widthPx / 80;
    expect(blackStrokes[0]?.moveToArgs?.[0]).toBeCloseTo(25.4 * scaleX, 1);
    expect(blackStrokes[1]?.moveToArgs?.[0]).toBeCloseTo(50.8 * scaleX, 1);

    strokes.length = 0;
    await exportUnifiedPng(cutMono, { title: "mono-cut" });
    expect(strokes.filter((s) => s.strokeStyle === "#000000")).toHaveLength(2);

    strokes.length = 0;
    const exportPdf = vi.fn(async () => ({ pdf_base64: btoa("%PDF-1.4\n"), pages: 1 }));
    const convertMonochromeImage = vi.fn(async (pngBase64: string) => ({
      png_base64: pngBase64,
      width: monoRes.widthPx,
      height: monoRes.heightPx,
      black_ratio: 0.1,
    }));
    await exportUnifiedPdf(cutMono, {
      title: "mono-cut-pdf",
      services: { exportPdf, convertMonochromeImage },
    });
    expect(convertMonochromeImage).toHaveBeenCalledTimes(1);
    expect(exportPdf).toHaveBeenCalledTimes(1);
    expect(strokes.filter((s) => s.strokeStyle === "#000000")).toHaveLength(2);
  });

  it("rasterizes continuous cut lines into bicolor_black_red color pipeline output", async () => {
    const { strokes } = installRecordingCanvas2d();
    const biDoc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 100,
      heightMm: 62,
      dpi: 300,
      marginPreset: "none",
    });
    biDoc.canvas.cut_lines = [
      { id: "cut_1", shape: "line", x_mm: 50, y_mm: 0, width_mm: 0, height_mm: 62 },
    ];

    const res = await renderUnifiedColorPage(biDoc, { encodePng: false });
    const blackStrokes = strokes.filter((s) => s.strokeStyle === "#000000");
    expect(blackStrokes).toHaveLength(1);
    expect(blackStrokes[0]?.moveToArgs?.[0]).toBeCloseTo(50 * res.geometry.pxPerMm, 1);
  });
});
