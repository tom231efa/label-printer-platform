// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LabelShape } from "../../model/index.ts";
import {
  applyLabelShapeToExportCanvas,
  composeShapePrintPreviewCanvas,
  hasRenderableLabelShape,
} from "./label-shape-export.ts";

interface RecordedOp {
  readonly op: string;
  readonly args: unknown[];
  readonly composite?: string;
}

function makeMockCanvas(width = 300, height = 300) {
  const ops: RecordedOp[] = [];
  let composite = "source-over";
  const ctx: Record<string, unknown> = {
    get globalCompositeOperation() {
      return composite;
    },
    set globalCompositeOperation(v: string) {
      composite = v;
      ops.push({ op: "globalCompositeOperation", args: [v], composite: v });
    },
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    font: "",
    textAlign: "left",
    textBaseline: "alphabetic",
    imageSmoothingEnabled: true,
    save: vi.fn(() => ops.push({ op: "save", args: [], composite })),
    restore: vi.fn(() => {
      composite = "source-over";
      ops.push({ op: "restore", args: [], composite });
    }),
    beginPath: vi.fn(() => ops.push({ op: "beginPath", args: [], composite })),
    closePath: vi.fn(() => ops.push({ op: "closePath", args: [], composite })),
    moveTo: vi.fn((...args: unknown[]) => ops.push({ op: "moveTo", args, composite })),
    lineTo: vi.fn((...args: unknown[]) => ops.push({ op: "lineTo", args, composite })),
    rect: vi.fn((...args: unknown[]) => ops.push({ op: "rect", args, composite })),
    arc: vi.fn((...args: unknown[]) => ops.push({ op: "arc", args, composite })),
    arcTo: vi.fn((...args: unknown[]) => ops.push({ op: "arcTo", args, composite })),
    ellipse: vi.fn((...args: unknown[]) => ops.push({ op: "ellipse", args, composite })),
    clip: vi.fn((...args: unknown[]) => ops.push({ op: "clip", args, composite })),
    fill: vi.fn((...args: unknown[]) => ops.push({ op: "fill", args, composite })),
    fillRect: vi.fn((...args: unknown[]) => ops.push({ op: "fillRect", args, composite })),
    stroke: vi.fn((...args: unknown[]) => ops.push({ op: "stroke", args, composite })),
    strokeRect: vi.fn((...args: unknown[]) => ops.push({ op: "strokeRect", args, composite })),
    setLineDash: vi.fn((...args: unknown[]) => ops.push({ op: "setLineDash", args, composite })),
    translate: vi.fn((...args: unknown[]) => ops.push({ op: "translate", args, composite })),
    scale: vi.fn((...args: unknown[]) => ops.push({ op: "scale", args, composite })),
    rotate: vi.fn((...args: unknown[]) => ops.push({ op: "rotate", args, composite })),
    setTransform: vi.fn((...args: unknown[]) => ops.push({ op: "setTransform", args, composite })),
    drawImage: vi.fn((...args: unknown[]) => ops.push({ op: "drawImage", args, composite })),
    fillText: vi.fn((...args: unknown[]) => ops.push({ op: "fillText", args, composite })),
  };
  const canvas = {
    width,
    height,
    getContext: vi.fn(() => ctx as unknown as CanvasRenderingContext2D),
    toDataURL: vi.fn(() => "data:image/png;base64,AAAA"),
  };
  return { canvas: canvas as unknown as HTMLCanvasElement, ops };
}

function installCanvasFactory() {
  const created: Array<{ canvas: HTMLCanvasElement; ops: RecordedOp[] }> = [];
  const origCreateElement = document.createElement.bind(document);
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tag: string) => {
    if (tag === "canvas") {
      const mock = makeMockCanvas(1, 1);
      created.push(mock);
      return mock.canvas;
    }
    return origCreateElement(tag);
  }) as typeof document.createElement);
  return { created, restore: () => spy.mockRestore() };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("hasRenderableLabelShape", () => {
  it("returns false for null and plain continuous/rectangular shapes without extras", () => {
    expect(hasRenderableLabelShape(null)).toBe(false);
    expect(hasRenderableLabelShape(undefined)).toBe(false);
    expect(hasRenderableLabelShape({ kind: "continuous" })).toBe(false);
    expect(hasRenderableLabelShape({ kind: "rectangular" })).toBe(false);
  });

  it("returns true for specialty kinds and rectangular/continuous shapes with physical features", () => {
    const shapes: LabelShape[] = [
      { kind: "round" },
      { kind: "oval" },
      { kind: "rounded_rectangle" },
      { kind: "wristband", tails: { leading_mm: 80, trailing_mm: 36 } },
      { kind: "price_tag", folds: [{ position_axis: "feed", position_ratio: 0.5 }] },
      { kind: "tube" },
      { kind: "rectangular", corner_radius_mm: 2 },
      { kind: "rectangular", multi_column: { columns: 2, cross_gap_mm: 2 } },
      {
        kind: "continuous",
        laminate_zone: { region: { cross_start_mm: 10, cross_end_mm: 24 } },
      },
    ];
    for (const s of shapes) {
      expect(hasRenderableLabelShape(s)).toBe(true);
    }
  });
});

describe("applyLabelShapeToExportCanvas", () => {
  it("returns sourceCanvas untouched when shapeMode is none", () => {
    const { canvas: src } = makeMockCanvas(618, 618);
    const out = applyLabelShapeToExportCanvas(src, {
      shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      shapeMode: "none",
      widthMm: 52.32,
      heightMm: 52.32,
      orientation: "landscape",
    });
    expect(out).toBe(src);
  });

  it("clips round CD/DVD outline and punches out center_hole and mask keepouts in clip mode", () => {
    const factory = installCanvasFactory();
    const { canvas: src } = makeMockCanvas(618, 618);
    const shape: LabelShape = {
      kind: "round",
      center_hole: { diameter_mm: 22 },
      keepout_zones: [
        {
          kind: "no_print",
          enforcement: "mask",
          rect: { feed_start_mm: 2, feed_end_mm: 8, cross_start_mm: 2, cross_end_mm: 8 },
        },
        {
          kind: "rfid_inlay",
          enforcement: "warn",
          rect: { feed_start_mm: 35, feed_end_mm: 45, cross_start_mm: 35, cross_end_mm: 45 },
        },
      ],
    };

    const out = applyLabelShapeToExportCanvas(src, {
      shape,
      shapeMode: "clip",
      widthMm: 52.32,
      heightMm: 52.32,
      orientation: "landscape",
    });
    expect(out.width).toBe(618);
    expect(out.height).toBe(618);
    expect(factory.created).toHaveLength(1);
    const ops = factory.created[0]?.ops ?? [];
    expect(ops.some((o) => o.op === "clip")).toBe(true);
    expect(ops.some((o) => o.op === "drawImage" && o.args[0] === src)).toBe(true);
    // Destination-out punch for centerHole (arc) + mask keepout (rect), NOT warn keepout
    const destOutFills = ops.filter((o) => o.op === "fill" && o.composite === "destination-out");
    expect(destOutFills).toHaveLength(2);
  });

  it("preserves full image and strokes outline, hole, and fold lines in outline mode", () => {
    const factory = installCanvasFactory();
    const { canvas: src } = makeMockCanvas(400, 200);
    const shape: LabelShape = {
      kind: "rounded_rectangle",
      corner_radius_mm: 3,
      center_hole: { diameter_mm: 10 },
      folds: [{ position_axis: "feed", position_ratio: 0.5, style: "fold" }],
    };

    const out = applyLabelShapeToExportCanvas(src, {
      shape,
      shapeMode: "outline",
      widthMm: 40,
      heightMm: 20,
      orientation: "landscape",
    });
    expect(out.width).toBe(400);
    expect(out.height).toBe(200);
    const ops = factory.created[0]?.ops ?? [];
    expect(ops.some((o) => o.op === "drawImage" && o.args[0] === src)).toBe(true);
    expect(ops.some((o) => o.composite === "destination-out")).toBe(false);
    expect(ops.filter((o) => o.op === "stroke").length).toBeGreaterThanOrEqual(3);
  });

  it("supports simultaneous clipToShape and drawOutline flags", () => {
    const factory = installCanvasFactory();
    const { canvas: src } = makeMockCanvas(618, 618);
    const shape: LabelShape = {
      kind: "round",
      center_hole: { diameter_mm: 22 },
    };

    const out = applyLabelShapeToExportCanvas(src, {
      shape,
      clipToShape: true,
      drawOutline: true,
      widthMm: 52.32,
      heightMm: 52.32,
      orientation: "landscape",
    });
    expect(out.width).toBe(618);
    const ops = factory.created[0]?.ops ?? [];
    expect(ops.some((o) => o.op === "clip")).toBe(true);
    expect(ops.some((o) => o.op === "fill" && o.composite === "destination-out")).toBe(true);
    expect(ops.filter((o) => o.op === "stroke").length).toBeGreaterThanOrEqual(2);
  });
});

describe("composeShapePrintPreviewCanvas", () => {
  it("clips round CD/DVD label, punches center hole, clears square outer corners, and draws labels", () => {
    const factory = installCanvasFactory();
    const { canvas: src } = makeMockCanvas(618, 618);

    const out = composeShapePrintPreviewCanvas(src, {
      shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      widthMm: 52.32,
      heightMm: 52.32,
      orientation: "landscape",
      isMono: true,
    });

    expect(out.width).toBeGreaterThan(0);
    expect(out.height).toBeGreaterThan(0);
    expect(factory.created).toHaveLength(2);
    const mainOps = factory.created[0]?.ops ?? [];
    const overlayOps = factory.created[1]?.ops ?? [];

    expect(mainOps.some((o) => o.op === "clip")).toBe(true);
    expect(mainOps.some((o) => o.op === "fill" && o.composite === "destination-out")).toBe(true);
    // Overlay clears square corners outside circle and draws center-hole text label
    expect(
      overlayOps.some(
        (o) => o.op === "fill" && o.args[0] === "evenodd" && o.composite === "destination-out",
      ),
    ).toBe(true);
    expect(overlayOps.some((o) => o.op === "fillText")).toBe(true);
  });

  it("expands preview dimensions to accommodate wristband non-printing tails and external laminate zone", () => {
    const factory = installCanvasFactory();
    const { canvas: src } = makeMockCanvas(1630, 253);

    const wbOut = composeShapePrintPreviewCanvas(src, {
      shape: {
        kind: "wristband",
        tails: { leading_mm: 80.01, trailing_mm: 35.98 },
      },
      widthMm: 138.01,
      heightMm: 21.42,
      orientation: "landscape",
    });
    // Width with tails (254 mm) is ~11.8x height (21.42 mm)
    expect(wbOut.width / wbOut.height).toBeGreaterThan(7);

    const lamSrc = makeMockCanvas(300, 150).canvas;
    const lamOut = composeShapePrintPreviewCanvas(lamSrc, {
      shape: {
        kind: "self_laminating",
        laminate_zone: {
          region: { cross_start_mm: 12, cross_end_mm: 36 },
          outside_printable: true,
        },
      },
      widthMm: 30,
      heightMm: 12,
      orientation: "landscape",
    });
    // Printable height 12mm + external laminate 24mm = 36mm -> taller than wide (30mm)
    expect(lamOut.height).toBeGreaterThan(lamOut.width);
    expect(factory.created.length).toBe(4);
  });
});
