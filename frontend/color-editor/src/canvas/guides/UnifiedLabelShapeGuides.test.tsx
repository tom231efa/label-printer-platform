// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  LABEL_SHAPE_KINDS,
  type LabelShape,
  type LabelShapeKind,
  MANUAL_CUT_LINE_SHAPES,
  type ManualCutLineItem,
  resolveLabelShapeCanvasGeometry,
} from "../../model/index.ts";
import { overlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import { UnifiedStageCanvas } from "../UnifiedStageCanvas.tsx";
import { drawLabelShapeOverlay } from "./label-shape-drawing.ts";
import {
  getLabelShapeGuideLabels,
  resolveCanvasEffectiveLabelShape,
} from "./UnifiedLabelShapeGuides.tsx";

interface RecordedCall {
  readonly op: string;
  readonly args: readonly unknown[];
  readonly strokeStyle: string;
  readonly fillStyle: string;
  readonly lineDash: readonly number[];
}

function createRecording2dContext(canvas?: HTMLCanvasElement): {
  readonly ctx: CanvasRenderingContext2D;
  readonly calls: RecordedCall[];
} {
  const calls: RecordedCall[] = [];
  let lineDash: number[] = [];
  const state = {
    canvas: canvas ?? (document.createElement("canvas") as HTMLCanvasElement),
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
  };
  const record =
    (op: string) =>
    (...args: unknown[]) => {
      calls.push({
        op,
        args,
        strokeStyle: String(state.strokeStyle),
        fillStyle: String(state.fillStyle),
        lineDash: [...lineDash],
      });
    };

  const ctx = Object.assign(state, {
    save: record("save"),
    restore: record("restore"),
    scale: record("scale"),
    rotate: record("rotate"),
    translate: record("translate"),
    transform: record("transform"),
    setTransform: record("setTransform"),
    resetTransform: record("resetTransform"),
    clearRect: record("clearRect"),
    fillRect: record("fillRect"),
    strokeRect: record("strokeRect"),
    beginPath: record("beginPath"),
    closePath: record("closePath"),
    moveTo: record("moveTo"),
    lineTo: record("lineTo"),
    bezierCurveTo: record("bezierCurveTo"),
    quadraticCurveTo: record("quadraticCurveTo"),
    arc: record("arc"),
    arcTo: record("arcTo"),
    ellipse: record("ellipse"),
    rect: record("rect"),
    fill: record("fill"),
    stroke: record("stroke"),
    clip: record("clip"),
    setLineDash: (segments: number[]) => {
      lineDash = [...segments];
      calls.push({
        op: "setLineDash",
        args: [segments],
        strokeStyle: String(state.strokeStyle),
        fillStyle: String(state.fillStyle),
        lineDash: [...lineDash],
      });
    },
    getLineDash: () => [...lineDash],
    fillText: record("fillText"),
    strokeText: record("strokeText"),
    measureText: (text: string) => ({ width: text.length * 7 }),
    drawImage: record("drawImage"),
    createPattern: () => ({}),
    createImageData: (w: number, h: number) => ({
      width: w,
      height: h,
      data: new Uint8ClampedArray(w * h * 4),
    }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, Math.round(w)),
      height: Math.max(1, Math.round(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
    }),
    putImageData: record("putImageData"),
  }) as unknown as CanvasRenderingContext2D;

  return { ctx, calls };
}

const originalGetContext = HTMLCanvasElement.prototype.getContext;
let lastRenderedCalls: RecordedCall[] = [];

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function getContextStub(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    if (contextId !== "2d") return null;
    const { ctx, calls } = createRecording2dContext(this);
    lastRenderedCalls = calls;
    return ctx;
  } as typeof HTMLCanvasElement.prototype.getContext;
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
});

afterEach(() => {
  cleanup();
});

const SAMPLE_SHAPES_BY_KIND: Record<LabelShapeKind, LabelShape> = {
  continuous: {
    kind: "continuous",
    manual_cut_lines: {
      supported: true,
      shapes: [...MANUAL_CUT_LINE_SHAPES],
      min_edge_inset_mm: 2,
    },
  },
  rectangular: {
    kind: "rectangular",
    multi_column: { columns: 2, cross_gap_mm: 2 },
  },
  rounded_rectangle: {
    kind: "rounded_rectangle",
    corner_radius_mm: 3,
  },
  round: {
    kind: "round",
    center_hole: { diameter_mm: 22 },
  },
  oval: {
    kind: "oval",
  },
  wristband: {
    kind: "wristband",
    corner_radius_mm: 2,
    tails: { leading_mm: 18, trailing_mm: 24, trailing_width_mm: 16 },
    keepout_zones: [{ kind: "clasp", rect: { feed_start_mm: 0, feed_end_mm: 10 } }],
  },
  price_tag: {
    kind: "price_tag",
    corner_radius_mm: 1.5,
    tails: { trailing_mm: 15, trailing_width_mm: 6 },
    keepout_zones: [{ kind: "cutout", circle: { feed_mm: 5, cross_mm: 12, diameter_mm: 4 } }],
  },
  glasses: {
    kind: "glasses",
    folds: [{ position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true }],
    keepout_zones: [{ kind: "no_print", rect: { feed_start_mm: 26, feed_end_mm: 34 } }],
  },
  self_expiring: {
    kind: "self_expiring",
    corner_radius_mm: 2,
    keepout_zones: [
      {
        kind: "expiring_overlay",
        rect: { feed_start_mm: 2, feed_end_mm: 18, cross_start_mm: 2, cross_end_mm: 10 },
      },
    ],
  },
  flag: {
    kind: "flag",
    folds: [{ position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true }],
    keepout_zones: [{ kind: "no_print", rect: { feed_start_mm: 28, feed_end_mm: 32 } }],
  },
  folder: {
    kind: "folder",
    tab: { edge: "cross_start", span_mm: 26, depth_mm: 6, corner_radius_mm: 2 },
  },
  tube: {
    kind: "tube",
  },
  self_laminating: {
    kind: "self_laminating",
    laminate_zone: {
      region: { feed_start_mm: 0, feed_end_mm: 60, cross_start_mm: 24, cross_end_mm: 48 },
      outside_printable: true,
    },
  },
  hang_tag: {
    kind: "hang_tag",
    corner_radius_mm: 2,
    keepout_zones: [
      { kind: "cutout", circle: { feed_mm: 6, cross_mm: 12, diameter_mm: 5 } },
      {
        kind: "rfid_inlay",
        rect: { feed_start_mm: 40, feed_end_mm: 54, cross_start_mm: 4, cross_end_mm: 20 },
      },
    ],
    folds: [{ position_axis: "feed", position_mm: 14, style: "perforation" }],
  },
  notched: {
    kind: "notched",
    keepout_zones: [
      {
        kind: "sensor_mark",
        rect: { feed_start_mm: 0, feed_end_mm: 4, cross_start_mm: 10, cross_end_mm: 14 },
      },
      {
        kind: "cutout",
        rect: { feed_start_mm: 56, feed_end_mm: 60, cross_start_mm: 9, cross_end_mm: 15 },
      },
    ],
  },
};

describe("drawLabelShapeOverlay", () => {
  it("draws every one of the 15 contract LabelShapeKind variants without error and emits expected primitives", () => {
    const palette = overlayPalette(null);
    const labels = getLabelShapeGuideLabels();

    for (const kind of LABEL_SHAPE_KINDS) {
      const shape = SAMPLE_SHAPES_BY_KIND[kind];
      const widthMm = kind === "round" ? 58 : 60;
      const heightMm = kind === "round" ? 58 : 24;
      const geometry = resolveLabelShapeCanvasGeometry(shape, {
        widthMm,
        heightMm,
        orientation: "landscape",
      });

      const { ctx, calls } = createRecording2dContext();
      drawLabelShapeOverlay({
        ctx,
        geometry,
        canvasWidthMm: widthMm,
        canvasHeightMm: heightMm,
        orientation: "landscape",
        pxPerMm: 4,
        invZoom: 1,
        palette,
        darkSurface: false,
        labels,
      });

      const ops = new Set(calls.map((c) => c.op));
      const drawnTexts = calls.filter((c) => c.op === "fillText").map((c) => String(c.args[0]));

      expect(ops.has("save")).toBe(true);
      expect(ops.has("restore")).toBe(true);

      if (kind === "round") {
        expect(ops.has("arc")).toBe(true);
        expect(calls.some((c) => c.op === "fill" && c.args[0] === "evenodd")).toBe(true);
        expect(drawnTexts).toContain(labels.centerNoPrint);
      } else if (kind === "oval") {
        expect(ops.has("ellipse")).toBe(true);
        expect(calls.some((c) => c.op === "fill" && c.args[0] === "evenodd")).toBe(true);
      } else if (kind === "rounded_rectangle") {
        expect(ops.has("arcTo")).toBe(true);
        expect(calls.some((c) => c.op === "fill" && c.args[0] === "evenodd")).toBe(true);
      } else if (kind === "continuous") {
        expect(ops.has("strokeRect")).toBe(true); // manual_cut_lines safe inset
      } else if (kind === "rectangular") {
        expect(ops.has("clip")).toBe(true); // multi_column gap hatch
      } else if (kind === "wristband") {
        expect(drawnTexts).toContain(labels.nonPrintTail);
        expect(drawnTexts).toContain(labels.clasp);
      } else if (kind === "price_tag") {
        expect(drawnTexts).toContain(labels.nonPrintTail);
        expect(ops.has("arc")).toBe(true);
      } else if (kind === "glasses" || kind === "flag") {
        expect(drawnTexts).toContain(labels.foldLine);
        expect(drawnTexts).toContain(labels.invertBack);
      } else if (kind === "self_expiring") {
        expect(drawnTexts).toContain(labels.expiringOverlay);
      } else if (kind === "folder") {
        expect(drawnTexts).toContain(labels.tab);
        expect(ops.has("arcTo")).toBe(true);
      } else if (kind === "tube") {
        expect(ops.has("moveTo")).toBe(true);
        expect(ops.has("lineTo")).toBe(true);
      } else if (kind === "self_laminating") {
        expect(drawnTexts).toContain(labels.laminateZone);
        expect(ops.has("clip")).toBe(true);
      } else if (kind === "hang_tag") {
        expect(drawnTexts).toContain(labels.perforation);
        expect(drawnTexts).toContain(labels.rfidInlay);
      } else if (kind === "notched") {
        expect(ops.has("clip")).toBe(true); // cutout mask hatch
      }
    }
  });

  it("switches to high-contrast light colors on dark surfaces and draws all 7 manual cut line shapes", () => {
    const darkPalette = overlayPalette({
      active: true,
      isClear: false,
      darkSurface: true,
      tapeRgb: "#141414",
      inkRgb: "#ffffff",
      finish: "plain",
      checkerLight: [255, 255, 255],
      checkerDark: [230, 230, 230],
      label: "黑底白字",
    });
    const labels = getLabelShapeGuideLabels();
    const cutLines: ManualCutLineItem[] = MANUAL_CUT_LINE_SHAPES.map((shape, idx) => ({
      id: `cut-${String(idx)}`,
      shape,
      x_mm: 4 + idx * 8,
      y_mm: 4,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: shape === "star" ? 15 : 0,
      ...(shape === "rounded_rectangle" ? { corner_radius_mm: 2 } : {}),
    }));
    const geometry = resolveLabelShapeCanvasGeometry(SAMPLE_SHAPES_BY_KIND.round, {
      widthMm: 58,
      heightMm: 58,
      orientation: "landscape",
      mirrorOutput: true,
    });

    const { ctx, calls } = createRecording2dContext();
    drawLabelShapeOverlay({
      ctx,
      geometry,
      canvasWidthMm: 58,
      canvasHeightMm: 58,
      orientation: "landscape",
      pxPerMm: 4,
      invZoom: 1,
      palette: darkPalette,
      darkSurface: true,
      cutLines,
      mirrorOutput: true,
      labels,
    });

    const whiteUnderlayStrokes = calls.filter(
      (c) => c.op === "stroke" && c.strokeStyle === "#FFFFFF",
    );
    const blackDashStrokes = calls.filter((c) => c.op === "stroke" && c.strokeStyle === "#000000");
    expect(whiteUnderlayStrokes).toHaveLength(MANUAL_CUT_LINE_SHAPES.length);
    expect(blackDashStrokes).toHaveLength(MANUAL_CUT_LINE_SHAPES.length);
    expect(calls.some((c) => c.op === "fillText" && c.fillStyle === "#fde68a")).toBe(true);
    expect(calls.some((c) => c.op === "rotate")).toBe(true);
  });

  it("handles portrait and uprightBitmap orientations for tube edge creases", () => {
    const palette = overlayPalette(null);
    const labels = getLabelShapeGuideLabels();
    const geometry = resolveLabelShapeCanvasGeometry(
      { kind: "tube" },
      {
        widthMm: 24,
        heightMm: 60,
        orientation: "portrait",
        uprightBitmap: true,
      },
    );
    const { ctx, calls } = createRecording2dContext();
    drawLabelShapeOverlay({
      ctx,
      geometry,
      canvasWidthMm: 24,
      canvasHeightMm: 60,
      orientation: "portrait",
      uprightBitmap: true,
      pxPerMm: 4,
      invZoom: 1,
      palette,
      darkSurface: false,
      labels,
    });
    const moves = calls.filter((c) => c.op === "moveTo");
    const lines = calls.filter((c) => c.op === "lineTo");
    expect(moves).toHaveLength(2);
    expect(lines).toHaveLength(2);
    // Vertical crease lines run from y=0 to y=canvasH (240px)
    expect(moves[0]?.args[1]).toBe(0);
    expect(lines[0]?.args[1]).toBe(240);
  });
});

describe("resolveCanvasEffectiveLabelShape & UnifiedStageCanvas integration", () => {
  it("prioritizes live device labelShape over document label_shape and falls back when offline", () => {
    const docShape: LabelShape = { kind: "round", center_hole: { diameter_mm: 22 } };
    const liveRect: LabelShape = { kind: "rectangular" };

    expect(
      resolveCanvasEffectiveLabelShape({ labelShape: liveRect, documentLabelShape: docShape }),
    ).toEqual({ shape: liveRect, source: "device" });

    expect(
      resolveCanvasEffectiveLabelShape({ labelShape: null, documentLabelShape: docShape }),
    ).toEqual({ shape: docShape, source: "document" });

    expect(
      resolveCanvasEffectiveLabelShape({
        mediaShape: "round",
        centerHoleNoPrintMm: 22,
        documentLabelShape: undefined,
      }),
    ).toEqual({ shape: docShape, source: "device" });
  });

  it("exposes shape attributes on UnifiedStageCanvas and falls back to doc.canvas.label_shape offline", () => {
    const doc = createDefaultUnifiedDocument({
      widthMm: 58,
      heightMm: 58,
      colorMode: "monochrome",
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });

    const { getByTestId, rerender } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={[]}
        width={480}
        height={360}
        viewport={{ zoom: 1, panX: 40, panY: 40 }}
        autoFitOnMount={false}
      />,
    );

    const root = getByTestId("unified-stage-root");
    expect(root.getAttribute("data-label-shape-kind")).toBe("round");
    expect(root.getAttribute("data-has-center-hole")).toBe("true");
    expect(lastRenderedCalls.length).toBeGreaterThan(0);

    // Live rectangular supply overrides saved document round shape
    rerender(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={[]}
        labelShape={{ kind: "rectangular" }}
        width={480}
        height={360}
        viewport={{ zoom: 1, panX: 40, panY: 40 }}
        autoFitOnMount={false}
      />,
    );
    expect(root.getAttribute("data-label-shape-kind")).toBe("rectangular");
    expect(root.getAttribute("data-has-center-hole")).toBe("false");
  });
});
