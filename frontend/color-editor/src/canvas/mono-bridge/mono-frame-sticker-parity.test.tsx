// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import Konva from "konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  createUnifiedAssetRegistry,
  UNIFIED_FRAMES,
  UNIFIED_STICKERS,
} from "../../assets/unified-catalog.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedDocument,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
} from "../../model/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import { renderUnifiedMonoPage } from "../export/unified-mono-pipeline.ts";
import { UnifiedStageCanvas } from "../UnifiedStageCanvas.tsx";
import { renderUnifiedMonoDocument } from "./mono-document-renderer.ts";
import { drawUnifiedPageFrameOnContext, drawUnifiedStickerOnContext } from "./mono-draw-media.ts";

const originalPath2D = globalThis.Path2D;

beforeAll(() => {
  if (typeof globalThis.Path2D === "undefined") {
    (globalThis as unknown as { Path2D: unknown }).Path2D = class MockPath2D {
      readonly d: string;
      constructor(d = "") {
        this.d = d;
      }
    };
  }
});

afterAll(() => {
  (globalThis as unknown as { Path2D: unknown }).Path2D = originalPath2D;
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeMonoDocWithFrameAndSticker(mirrorOutput = false): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 60,
    heightMm: 24,
    dpi: 360,
  });
  doc.mirror_output = mirrorOutput;
  const monoFrame = UNIFIED_FRAMES.find((f) => f.kind === "mono") ?? UNIFIED_FRAMES[0];
  const stickerDef = UNIFIED_STICKERS[0];
  doc.page_frame = {
    frame_id: monoFrame?.id ?? "single",
    primary_color: "#000000",
    secondary_color: "#FFFFFF",
    inset_mm: 1,
    stroke_scale: 1,
  };

  const downgradedSticker: UnifiedStickerObject = {
    id: "stk-below",
    type: "sticker",
    name: "Downgraded Sticker",
    parent_id: null,
    x_mm: 10,
    y_mm: 4,
    width_mm: 14,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    sticker_id: stickerDef?.id ?? "star-01",
    palette_overrides: { primary: "#000000", secondary: "#FFFFFF" },
  };

  const coveringWhiteRect: UnifiedShapeObject = {
    id: "rect-above",
    type: "shape",
    name: "Covering Rect",
    parent_id: null,
    x_mm: 14,
    y_mm: 6,
    width_mm: 12,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 0,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "#FFFFFF",
    fill_pattern: "solid",
    stroke_color: "#000000",
    stroke_width_mm: 0.3,
    line_style: "solid",
    dash: [],
  };

  doc.objects = [downgradedSticker, coveringWhiteRect];
  return doc;
}

interface Spy2dResult {
  readonly drawEvents: string[];
  readonly scaleCalls: Array<[number, number]>;
  readonly fillStyles: string[];
  readonly strokeStyles: string[];
}

function spyCanvasContextWithOrderLog(): Spy2dResult {
  const drawEvents: string[] = [];
  const scaleCalls: Array<[number, number]> = [];
  const fillStyles: string[] = [];
  const strokeStyles: string[] = [];
  const noop = () => {};
  let currentFill = "#000000";
  let currentStroke = "#000000";

  const makeCtx = (canvas: HTMLCanvasElement): CanvasRenderingContext2D =>
    ({
      canvas,
      save: noop,
      restore: noop,
      scale: (sx: number, sy: number) => {
        scaleCalls.push([sx, sy]);
      },
      translate: noop,
      rotate: noop,
      transform: noop,
      setTransform: noop,
      resetTransform: noop,
      beginPath: noop,
      closePath: noop,
      rect: (x: number, y: number, w: number, h: number) => {
        if (x > 0 && y > 0 && w > 0 && h > 0) {
          drawEvents.push(`rect:${currentFill || "unset"}`);
        }
      },
      clip: noop,
      moveTo: noop,
      lineTo: noop,
      quadraticCurveTo: noop,
      bezierCurveTo: noop,
      arcTo: noop,
      ellipse: noop,
      arc: noop,
      fill: () => {
        drawEvents.push(`fill:${currentFill}`);
        fillStyles.push(currentFill);
      },
      stroke: () => {
        drawEvents.push(`stroke:${currentStroke}`);
        strokeStyles.push(currentStroke);
      },
      fillRect: (_x: number, _y: number, _w: number, _h: number) => {
        drawEvents.push(`fillRect:${currentFill}`);
      },
      strokeRect: noop,
      clearRect: noop,
      drawImage: noop,
      setLineDash: noop,
      getLineDash: () => [],
      measureText: () => ({ width: 20 }),
      fillText: noop,
      strokeText: noop,
      createPattern: () => ({}),
      createImageData: (w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4),
      }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: Math.max(1, Math.round(w)),
        height: Math.max(1, Math.round(h)),
        data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
      }),
      putImageData: noop,
      get fillStyle() {
        return currentFill;
      },
      set fillStyle(val: string) {
        currentFill = String(val);
      },
      get strokeStyle() {
        return currentStroke;
      },
      set strokeStyle(val: string) {
        currentStroke = String(val);
      },
      lineWidth: 1,
      lineCap: "butt",
      lineJoin: "miter",
      miterLimit: 10,
      font: "12px sans-serif",
      textAlign: "left",
      textBaseline: "top",
      globalAlpha: 1,
      globalCompositeOperation: "source-over",
      shadowColor: "transparent",
      shadowBlur: 0,
      shadowOffsetX: 0,
      shadowOffsetY: 0,
      imageSmoothingEnabled: true,
    }) as unknown as CanvasRenderingContext2D;

  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(function (
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    return contextId === "2d" ? makeCtx(this) : null;
  } as typeof HTMLCanvasElement.prototype.getContext);
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  );

  return { drawEvents, scaleCalls, fillStyles, strokeStyles };
}

describe("Monochrome page_frame and downgraded sticker stage/export parity", () => {
  it("renders page_frame first and downgraded stickers in exact z-order inside mono bridge and export pipeline", async () => {
    const baseRegistry = createUnifiedAssetRegistry();
    const order: string[] = [];
    const trackedAssets: CanvasAssetRegistry = {
      getPattern: (id) => baseRegistry.getPattern(id),
      getFrame: (id) => {
        order.push(`frame:${id}`);
        return baseRegistry.getFrame(id);
      },
      getSticker: (id) => {
        order.push(`sticker:${id}`);
        return baseRegistry.getSticker(id);
      },
    };

    const bridgeLog = spyCanvasContextWithOrderLog();
    const doc = makeMonoDocWithFrameAndSticker(false);

    // 1. Mono bridge draws page_frame -> sticker (index 0) -> covering white rect (index 1).
    await renderUnifiedMonoDocument(doc, { assets: trackedAssets, encodePng: false });
    expect(order[0]).toMatch(/^frame:/);
    expect(order[1]).toMatch(/^sticker:/);
    // Covering white rect must be filled AFTER sticker rather than sticker forced on top.
    const lastWhiteRectFillIdx = bridgeLog.drawEvents.lastIndexOf("fill:#FFFFFF");
    const lastStrokeIdx = bridgeLog.drawEvents.lastIndexOf("stroke:#000000");
    expect(lastWhiteRectFillIdx).toBeGreaterThan(0);
    expect(lastStrokeIdx).toBeGreaterThan(lastWhiteRectFillIdx);

    // 2. Monochrome export pipeline produces the exact same draw sequence via mono bridge.
    order.length = 0;
    const exportLog = spyCanvasContextWithOrderLog();
    await renderUnifiedMonoPage(doc, { encodePng: false }, {}, { assets: trackedAssets });
    expect(order[0]).toMatch(/^frame:/);
    expect(order[1]).toMatch(/^sticker:/);
    expect(exportLog.drawEvents).toEqual(bridgeLog.drawEvents);
  });

  it("normalizes non-mono page_frame and sticker colors in monochrome mode and mirrors both with mirror_output", async () => {
    const assets = createUnifiedAssetRegistry();
    const spy = spyCanvasContextWithOrderLog();
    const canvas = document.createElement("canvas");
    const ctx = canvas.getContext("2d");
    expect(ctx).not.toBeNull();

    // Even a bright-yellow primary_color on page_frame must map to black in monochrome mode.
    const frameDef = UNIFIED_FRAMES[0];
    if (ctx && frameDef) {
      drawUnifiedPageFrameOnContext(
        ctx,
        {
          frame_id: frameDef.id,
          primary_color: "#FFFF00",
          secondary_color: "#3366FF",
          inset_mm: 1,
          stroke_scale: 1,
        },
        "monochrome",
        60,
        24,
        10,
        assets,
      );
      const usedColors = [...spy.fillStyles, ...spy.strokeStyles];
      expect(usedColors.length).toBeGreaterThan(0);
      for (const c of usedColors) {
        expect(["#000000", "#FFFFFF"]).toContain(c.toUpperCase());
      }
    }

    // Downgraded sticker with bright colors must also map strictly to monochrome palette with at least one black channel.
    const stickerSpy = spyCanvasContextWithOrderLog();
    const doc = makeMonoDocWithFrameAndSticker(true);
    const stickerObj = doc.objects[0] as UnifiedStickerObject;
    stickerObj.palette_overrides = { primary: "#FF2200", secondary: "#0099FF" };
    const stickerCtx = document.createElement("canvas").getContext("2d");
    if (stickerCtx) {
      const drawn = drawUnifiedStickerOnContext(
        stickerCtx,
        stickerObj,
        "monochrome",
        80,
        80,
        assets,
      );
      expect(drawn).toBe(true);
      const stickerColors = [...stickerSpy.fillStyles, ...stickerSpy.strokeStyles];
      expect(stickerColors.length).toBeGreaterThan(0);
      for (const c of stickerColors) {
        expect(["#000000", "#FFFFFF"]).toContain(c.toUpperCase());
      }
      expect(stickerColors.some((c) => c.toUpperCase() === "#000000")).toBe(true);
    }

    // Rendering with mirror_output: true flips the whole canvas (including page_frame and sticker).
    const mirrorLog = spyCanvasContextWithOrderLog();
    await renderUnifiedMonoDocument(doc, { assets, encodePng: false });
    expect(mirrorLog.scaleCalls.some(([sx, sy]) => sx === -1 && sy === 1)).toBe(true);
  });

  it("places unified-page-frame inside the mirrored content layer on UnifiedStageCanvas before objects", () => {
    spyCanvasContextWithOrderLog();
    const assets = createUnifiedAssetRegistry();
    const doc = makeMonoDocWithFrameAndSticker(true);

    const stagesBefore = Konva.stages.length;
    const { container } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={[]}
        width={600}
        height={300}
        assets={assets}
        autoFitOnMount={false}
      />,
    );

    const stageRoot = container.querySelector('[data-testid="unified-stage-root"]');
    expect(stageRoot).toBeTruthy();

    const stage = Konva.stages[stagesBefore];
    expect(stage).toBeDefined();

    const bgLayer = stage?.findOne(".unified-background-layer") as Konva.Layer | undefined;
    const contentLayer = stage?.findOne(".unified-content-layer") as Konva.Layer | undefined;
    expect(bgLayer).toBeDefined();
    expect(contentLayer).toBeDefined();

    // Must NOT live in background layer (which is excluded from mirror_output and tape preview).
    expect(bgLayer?.findOne(".unified-page-frame")).toBeUndefined();

    const pageFrameNode = contentLayer?.findOne(".unified-page-frame");
    expect(pageFrameNode).toBeDefined();

    // Parent group inside contentLayer must carry the mirror transform (scaleX = -1).
    const mirrorGroup = pageFrameNode?.getParent();
    expect(mirrorGroup).toBeDefined();
    expect(mirrorGroup?.scaleX()).toBe(-1);

    // Page frame must be the very first child inside mirrorGroup (behind all objects).
    const groupChildren = mirrorGroup?.getChildren() ?? [];
    expect(groupChildren[0]).toBe(pageFrameNode);
    expect(groupChildren.length).toBeGreaterThanOrEqual(3); // page_frame + sticker + rect
  });
});
