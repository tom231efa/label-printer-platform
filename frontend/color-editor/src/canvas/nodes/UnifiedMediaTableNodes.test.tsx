// @vitest-environment happy-dom
import { act, cleanup, render, waitFor } from "@testing-library/react";
import type Konva from "konva";
import { Layer, Stage } from "react-konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n/zh-CN.ts";
import {
  FILTER_PRESETS,
  TRIM_SHAPES,
  type UnifiedBarcodeObject,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedSymbolObject,
} from "../../model/index.ts";
import {
  editorBarcode,
  editorFrames,
  editorImageKey,
  editorSymbols,
  type MonoBarcodeSpec,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { ImageCache } from "../image-cache.ts";
import * as imageProcessing from "../image-processing.ts";
import { UnifiedBarcodeNode } from "./UnifiedBarcodeNode.tsx";
import { computeInlineImageCacheKey, UnifiedImageNode } from "./UnifiedImageNode.tsx";
import { UnifiedSymbolFrameNode } from "./UnifiedSymbolFrameNode.tsx";

const originalGetContext = HTMLCanvasElement.prototype.getContext;
const originalPath2D = globalThis.Path2D;

function createMock2dContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  const ctx = {
    canvas,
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
    transform: noop,
    setTransform: noop,
    resetTransform: noop,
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
    arcTo: noop,
    ellipse: noop,
    rect: noop,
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
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

class StubPath2D {
  readonly d: string;
  constructor(d = "") {
    this.d = d;
  }
  rect() {}
  addPath() {}
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function getContextStub(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    if (contextId === "2d") return createMock2dContext(this);
    return null;
  } as typeof HTMLCanvasElement.prototype.getContext;
  if (typeof globalThis.Path2D === "undefined") {
    (globalThis as unknown as { Path2D: typeof StubPath2D }).Path2D = StubPath2D;
  }
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
  if (originalPath2D) {
    globalThis.Path2D = originalPath2D;
  } else {
    delete (globalThis as unknown as { Path2D?: unknown }).Path2D;
  }
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const SYMBOL_LIB: SymbolLibrary = editorSymbols.buildSymbolLibrary([
  {
    category: "warning",
    name: "Warning",
    symbols: [{ id: "warn-tri", name: "Warn", zh: ["警告"], en: ["warn"], d: "c 24 24 14" }],
  },
]);

function makeCallbacks() {
  const refs = new Map<string, Konva.Group>();
  return {
    refs,
    onSelect: vi.fn(),
    onCellSelect: vi.fn(),
    onDragStart: vi.fn(),
    onDragMove: vi.fn(),
    onDragEnd: vi.fn(),
    onDoubleClick: vi.fn(),
    registerNodeRef: (id: string, node: Konva.Group | null) => {
      if (node) refs.set(id, node);
      else refs.delete(id);
    },
  };
}

function makeCanvas(width = 64, height = 48): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c;
}

function runGroupSceneFunc(group: Konva.Group, ctx?: CanvasRenderingContext2D) {
  const targetCtx = ctx ?? createMock2dContext(makeCanvas(400, 300));
  const konvaCtx = { _context: targetCtx } as unknown as Konva.Context;
  for (const shape of group.find("Shape") as Konva.Shape[]) {
    const fn = shape.sceneFunc();
    if (typeof fn === "function") fn(konvaCtx, shape);
  }
  return targetCtx;
}

function makeImageObject(overrides: Partial<UnifiedImageObject> = {}): UnifiedImageObject {
  return {
    id: "img_1",
    type: "image",
    name: "Image",
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 20,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    asset_id: "asset_pic",
    natural_width: 64,
    natural_height: 48,
    fit: "contain",
    crop_rect: { x: 0, y: 0, w: 1, h: 1 },
    trim_shape: "rectangle",
    transparent_bg: false,
    filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
    bicolor_mode: "dither",
    ...overrides,
  };
}

describe("UnifiedImageNode", () => {
  it("supports both asset_id loading and legacy v1 inline_source decoding plus cache clear reload", async () => {
    const cache = new ImageCache();
    const assetLoader = vi.fn(async () => makeCanvas(80, 60));
    const inlineDecoder = vi.fn(async () => makeCanvas(40, 40));
    const onImageLoaded = vi.fn();
    const cbs = makeCallbacks();

    const assetImg = makeImageObject({ id: "img_asset", asset_id: "asset_demo" });
    const inlineDataUrl = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
    const inlineImg = makeImageObject({
      id: "img_inline",
      asset_id: null,
      inline_source: inlineDataUrl,
    });

    render(
      <Stage width={300} height={200}>
        <Layer>
          <UnifiedImageNode
            object={assetImg}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            imageCache={cache}
            imageLoader={assetLoader}
            onImageLoaded={onImageLoaded}
            {...cbs}
          />
          <UnifiedImageNode
            object={inlineImg}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            imageCache={cache}
            imageLoader={assetLoader}
            inlineDecoder={inlineDecoder}
            onImageLoaded={onImageLoaded}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    await waitFor(() => {
      expect(assetLoader).toHaveBeenCalledTimes(1);
      expect(inlineDecoder).toHaveBeenCalledTimes(1);
    });
    expect(assetLoader).toHaveBeenCalledWith("asset_demo", expect.any(AbortSignal));
    expect(inlineDecoder).toHaveBeenCalledWith(inlineDataUrl, expect.any(AbortSignal));
    expect(cache.peek(computeInlineImageCacheKey(inlineDataUrl))).toBeDefined();

    // Clearing ImageCache reloads both asset_id and inline_source cleanly
    act(() => {
      cache.clear();
    });

    await waitFor(() => {
      expect(assetLoader).toHaveBeenCalledTimes(2);
      expect(inlineDecoder).toHaveBeenCalledTimes(2);
    });
  });

  it("applies all 8 trim masks, border-connected transparent_bg keying, 6 filters in full_color only, and bicolor simulation", () => {
    const cache = new ImageCache();
    cache.put("asset_pic", makeCanvas(64, 48));

    const keySpy = vi.spyOn(editorImageKey, "getKeyedImageCanvas");
    const procSpy = vi.spyOn(imageProcessing, "renderProcessedImageCanvas");

    // 1. All 8 trim_shape masks + transparent_bg in monochrome (filter clipped)
    for (const trimShape of TRIM_SHAPES) {
      const cbs = makeCallbacks();
      const obj = makeImageObject({
        id: `img_trim_${trimShape}`,
        trim_shape: trimShape,
        transparent_bg: trimShape === "heart",
        filter: { preset: "vivid", brightness: 20, contrast: 15, saturation: 25 },
      });
      render(
        <Stage width={200} height={120}>
          <Layer>
            <UnifiedImageNode
              object={obj}
              colorMode="monochrome"
              pxPerMm={4}
              interactive={true}
              imageCache={cache}
              bicolorSimulation={true}
              {...cbs}
            />
          </Layer>
        </Stage>,
      );

      const mockCtx = createMock2dContext(makeCanvas(200, 120));
      const clipSpy = vi.spyOn(mockCtx, "clip");
      const group = cbs.refs.get(obj.id);
      expect(group).toBeDefined();
      if (trimShape === "heart") keySpy.mockClear();
      if (group) runGroupSceneFunc(group, mockCtx);
      expect(clipSpy).toHaveBeenCalledTimes(trimShape === "rectangle" ? 0 : 1);
      cleanup();
    }

    // transparent_bg triggered editorImageKey.getKeyedImageCanvas
    expect(keySpy).toHaveBeenCalledTimes(1);
    // In monochrome, filter + bicolorSimulation are clipped -> renderProcessedImageCanvas not called
    expect(procSpy).not.toHaveBeenCalled();

    // 2. All 6 filter presets run through renderProcessedImageCanvas in full_color
    for (const preset of FILTER_PRESETS) {
      const cbs = makeCallbacks();
      const obj = makeImageObject({
        id: `img_flt_${preset}`,
        filter: { preset, brightness: preset === "none" ? 15 : 0, contrast: 0, saturation: 0 },
      });
      render(
        <Stage width={200} height={120}>
          <Layer>
            <UnifiedImageNode
              object={obj}
              colorMode="full_color"
              pxPerMm={4}
              interactive={true}
              imageCache={cache}
              {...cbs}
            />
          </Layer>
        </Stage>,
      );
      cleanup();
    }
    expect(procSpy).toHaveBeenCalledTimes(FILTER_PRESETS.length);

    // 3. bicolor_black_red with bicolorSimulation=true invokes renderProcessedImageCanvas with applyBicolor=true
    procSpy.mockClear();
    const cbsBi = makeCallbacks();
    render(
      <Stage width={200} height={120}>
        <Layer>
          <UnifiedImageNode
            object={makeImageObject({
              id: "img_bicolor",
              bicolor_mode: "threshold",
              filter: { preset: "vivid", brightness: 10, contrast: 10, saturation: 20 },
            })}
            colorMode="bicolor_black_red"
            pxPerMm={4}
            interactive={true}
            imageCache={cache}
            bicolorSimulation={true}
            {...cbsBi}
          />
        </Layer>
      </Stage>,
    );
    expect(procSpy).toHaveBeenCalledTimes(1);
    expect(procSpy.mock.calls[0]?.[0].applyBicolor).toBe(true);
    expect(procSpy.mock.calls[0]?.[0].bicolorMode).toBe("threshold");
    // Color filter is clipped to identity in bicolor mode
    expect(procSpy.mock.calls[0]?.[0].filter.preset).toBe("none");
  });
});

describe("UnifiedBarcodeNode and UnifiedSymbolFrameNode", () => {
  it("loads barcode bitmap via injected loader, delegates placement, and shows i18n placeholder when pending", async () => {
    const placementSpy = vi.spyOn(editorBarcode, "barcodeRenderPlacement");
    const barcodeImg = makeCanvas(96, 48);
    const barcodeLoader = vi.fn(
      async (_payload: Record<string, unknown>, _signal?: AbortSignal) => ({
        image: barcodeImg,
        width: 96,
        height: 48,
        effectiveScale: 2,
      }),
    );
    const onImageLoaded = vi.fn();
    const cbs = makeCallbacks();

    const emptyBc: UnifiedBarcodeObject = {
      id: "bc_empty",
      type: "barcode",
      name: "Empty",
      parent_id: null,
      x_mm: 2,
      y_mm: 2,
      width_mm: 20,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      content: "   ",
      symbology: "qr",
      size_mode: "px",
      scale: 3,
      bar_height: 40,
      include_text: false,
      color: "#000000",
      options: { qr_ec_level: "H" },
    };
    const activeBc: UnifiedBarcodeObject = {
      ...emptyBc,
      id: "bc_qr",
      content: "HELLO-QR",
    };

    const qrBarcodeTypes: MonoBarcodeSpec[] = [
      {
        id: "qr",
        name: "QR",
        two_dimensional: true,
        supports_include_text: false,
        options: [{ key: "qr_ec_level", label: "EC", kind: "select", default: "M" }],
      },
    ];

    render(
      <Stage width={300} height={150}>
        <Layer>
          <UnifiedBarcodeNode
            object={emptyBc}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            barcodeLoader={barcodeLoader}
            barcodeTypes={qrBarcodeTypes}
            {...cbs}
          />
          <UnifiedBarcodeNode
            object={activeBc}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            barcodeLoader={barcodeLoader}
            barcodeTypes={qrBarcodeTypes}
            onImageLoaded={onImageLoaded}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    await waitFor(() => {
      expect(barcodeLoader).toHaveBeenCalledTimes(1);
      expect(onImageLoaded).toHaveBeenCalledWith("bc_qr");
    });

    // Flattened option qr_ec_level passed into barcodeApiPayload
    expect(barcodeLoader.mock.calls[0]?.[0]).toMatchObject({
      symbology: "qr",
      text: "HELLO-QR",
      qr_ec_level: "H",
    });

    // Pending/empty barcode displays i18n placeholder text
    const emptyTextNode = cbs.refs.get("bc_empty")?.findOne("Text") as Konva.Text | null;
    expect(emptyTextNode?.text()).toBe(t("unified.canvas.barcodePending"));

    // Loaded barcode draws via editorBarcode.barcodeRenderPlacement
    placementSpy.mockClear();
    const activeGroup = cbs.refs.get("bc_qr");
    expect(activeGroup).toBeDefined();
    if (activeGroup) runGroupSceneFunc(activeGroup);
    expect(placementSpy).toHaveBeenCalledTimes(1);
  });

  it("renders frames and symbols via shared-mono and shows i18n fallback for missing symbol", () => {
    const frameSpy = vi.spyOn(editorFrames, "drawFrameObject");
    const framePathsSpy = vi.spyOn(editorFrames, "framePaths");
    const symSpy = vi.spyOn(editorSymbols, "drawSymbolLayers");
    const cbs = makeCallbacks();

    const monoFrame: UnifiedFrameObject = {
      id: "frm_mono",
      type: "frame",
      name: "Frame",
      parent_id: null,
      x_mm: 1,
      y_mm: 1,
      width_mm: 30,
      height_mm: 14,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      frame_id: "single",
      stroke_mm: 0.4,
      color: "#E11D48",
    };
    const colorFrame: UnifiedFrameObject = { ...monoFrame, id: "frm_color" };
    const knownSym: UnifiedSymbolObject = {
      id: "sym_ok",
      type: "symbol",
      name: "Symbol",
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
      symbol_id: "warn-tri",
      color: "#000000",
    };
    const missingSym: UnifiedSymbolObject = {
      ...knownSym,
      id: "sym_missing",
      symbol_id: "nonexistent-sym",
    };

    render(
      <Stage width={300} height={150}>
        <Layer>
          <UnifiedSymbolFrameNode
            object={monoFrame}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedSymbolFrameNode
            object={colorFrame}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedSymbolFrameNode
            object={knownSym}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            symbolLibrary={SYMBOL_LIB}
            {...cbs}
          />
          <UnifiedSymbolFrameNode
            object={missingSym}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            symbolLibrary={SYMBOL_LIB}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    frameSpy.mockClear();
    framePathsSpy.mockClear();
    symSpy.mockClear();
    const monoGroup = cbs.refs.get("frm_mono");
    const colorGroup = cbs.refs.get("frm_color");
    const symGroup = cbs.refs.get("sym_ok");
    if (monoGroup) runGroupSceneFunc(monoGroup);
    if (colorGroup) runGroupSceneFunc(colorGroup);
    if (symGroup) runGroupSceneFunc(symGroup);

    expect(frameSpy).toHaveBeenCalledTimes(1);
    expect(framePathsSpy).toHaveBeenCalled();
    expect(symSpy).toHaveBeenCalledTimes(1);

    const missingText = cbs.refs.get("sym_missing")?.findOne("Text") as Konva.Text | null;
    expect(missingText?.text()).toBe(t("unified.canvas.symbolMissing"));
  });
});
