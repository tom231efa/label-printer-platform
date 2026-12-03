// @vitest-environment happy-dom
import { cleanup, render, waitFor } from "@testing-library/react";
import type Konva from "konva";
import { Layer, Stage } from "react-konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n/zh-CN.ts";
import {
  createDefaultCropRect,
  createDefaultUnifiedTextDeco,
  type UnifiedBarcodeObject,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
  type UnifiedTableGroup,
  type UnifiedTextObject,
} from "../../model/index.ts";
import type { SymbolLibrary } from "../../shared-mono/index.ts";
import { createAssetRegistry } from "../asset-registry.ts";
import { ImageCache } from "../image-cache.ts";
import { type CanvasRenderIssue, safeCanvasSceneDraw } from "./node-render-fallback.ts";
import { UnifiedBarcodeNode } from "./UnifiedBarcodeNode.tsx";
import { UnifiedImageNode } from "./UnifiedImageNode.tsx";
import { UnifiedObjectNode } from "./UnifiedObjectNode.tsx";
import { UnifiedShapeLineNode } from "./UnifiedShapeLineNode.tsx";
import { UnifiedStickerNode } from "./UnifiedStickerNode.tsx";
import { UnifiedSymbolFrameNode } from "./UnifiedSymbolFrameNode.tsx";
import { UnifiedTableNode } from "./UnifiedTableNode.tsx";
import { UnifiedTextNode } from "./UnifiedTextNode.tsx";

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
    clip: noop,
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    bezierCurveTo: noop,
    quadraticCurveTo: noop,
    arc: noop,
    arcTo: noop,
    ellipse: (
      _x: number,
      _y: number,
      rx: number,
      ry: number,
      _rot: number,
      _s: number,
      _e: number,
    ) => {
      if (rx < 0 || ry < 0) throw new RangeError("ellipse radius must be non-negative");
    },
    rect: noop,
    roundRect: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    fillText: noop,
    strokeText: noop,
    measureText: (text: string) => ({ width: text.length * 8 }),
    drawImage: noop,
    setLineDash: noop,
    getLineDash: () => [],
    createPattern: () => ({}),
    createLinearGradient: () => ({ addColorStop: noop }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, Math.trunc(w)),
      height: Math.max(1, Math.trunc(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.trunc(w)) * Math.max(1, Math.trunc(h)) * 4),
    }),
    putImageData: noop,
    createImageData: (w: number, h: number) => ({
      width: Math.max(1, Math.trunc(w)),
      height: Math.max(1, Math.trunc(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.trunc(w)) * Math.max(1, Math.trunc(h)) * 4),
    }),
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

class MockPath2D {
  readonly d: string;
  constructor(d = "") {
    this.d = d;
  }
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function mockGetContext(this: HTMLCanvasElement) {
    return createMock2dContext(this);
  } as unknown as typeof HTMLCanvasElement.prototype.getContext;
  if (typeof globalThis.Path2D === "undefined") {
    globalThis.Path2D = MockPath2D as unknown as typeof Path2D;
  }
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
  globalThis.Path2D = originalPath2D;
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeCanvas(width: number, height: number): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = width;
  c.height = height;
  return c;
}

function makeCallbacks() {
  const refs = new Map<string, Konva.Group>();
  return {
    refs,
    onSelect: vi.fn(),
    onDragStart: vi.fn(),
    onDragMove: vi.fn(),
    onDragEnd: vi.fn(),
    registerNodeRef: (id: string, node: Konva.Group | null) => {
      if (node) refs.set(id, node);
      else refs.delete(id);
    },
  };
}

function runGroupSceneFuncs(group: Konva.Group): void {
  const shapes = group.find("Shape") as Konva.Shape[];
  const canvas = makeCanvas(400, 200);
  const ctx2d = createMock2dContext(canvas);
  const fakeKonvaCtx = { _context: ctx2d } as unknown as Konva.Context;
  for (const shape of shapes) {
    if (shape.getClassName() !== "Shape") continue;
    const fn = shape.sceneFunc();
    if (typeof fn === "function") {
      fn.call(shape, fakeKonvaCtx, shape);
    }
  }
  group.getLayer()?.drawScene();
}

function makeBarcode(overrides: Partial<UnifiedBarcodeObject> = {}): UnifiedBarcodeObject {
  return {
    id: "bc_1",
    type: "barcode",
    name: "条码 1",
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 32,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "12345678",
    symbology: "CODE_128",
    size_mode: "px",
    scale: 2,
    bar_height: 50,
    include_text: true,
    color: "#000000",
    options: {},
    ...overrides,
  };
}

describe("Canvas node fault tolerance (V-03)", () => {
  it("renders VC-500W default barcode without throwing despite non-integer feed_dpi/head_dpi (317/320)", () => {
    const cbs = makeCallbacks();
    const onRenderIssue = vi.fn<(id: string, issue: CanvasRenderIssue | null) => void>();
    const bc = makeBarcode({ id: "bc_vc500w" });
    const barcodeResult = {
      image: makeCanvas(218, 92),
      width: 218,
      height: 92,
      effectiveScale: 2,
    };

    render(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedBarcodeNode
            object={bc}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            dpi={320}
            headDpi={320}
            feedDpi={317}
            barcodeResult={barcodeResult}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    const group = cbs.refs.get("bc_vc500w");
    expect(group).toBeDefined();
    expect(() => {
      if (group) runGroupSceneFuncs(group);
    }).not.toThrow();
    // Should render actual barcode shape, not placeholder or error issue.
    expect(group?.find("Shape").length).toBe(1);
    expect(onRenderIssue).toHaveBeenLastCalledWith("bc_vc500w", null);
  });

  it("catches too-small barcode, renders placeholder without throwing, reports concise issue, and clears when resized", () => {
    const cbs = makeCallbacks();
    const onRenderIssue = vi.fn<(id: string, issue: CanvasRenderIssue | null) => void>();
    const tinyBc = makeBarcode({ id: "bc_tiny", width_mm: 5, height_mm: 3 });
    const barcodeResult = {
      image: makeCanvas(218, 92),
      width: 218,
      height: 92,
      effectiveScale: 2,
    };

    const { rerender } = render(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedBarcodeNode
            object={tinyBc}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            dpi={360}
            headDpi={360}
            feedDpi={360}
            barcodeResult={barcodeResult}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    const group = cbs.refs.get("bc_tiny");
    expect(group).toBeDefined();
    expect(() => {
      if (group) runGroupSceneFuncs(group);
    }).not.toThrow();

    const placeholder = group?.findOne("Text") as Konva.Text | null;
    expect(placeholder?.text()).toBe(t("unified.canvas.barcodeTooSmall"));
    expect(onRenderIssue).toHaveBeenLastCalledWith(
      "bc_tiny",
      expect.objectContaining({
        code: "barcode_too_small",
        severity: "error",
        message: "条码尺寸不足，请放大或调细",
        targetObjectId: "bc_tiny",
      }),
    );

    // Resizing back to a valid box restores barcode rendering and clears the issue.
    rerender(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedBarcodeNode
            object={makeBarcode({ id: "bc_tiny", width_mm: 32, height_mm: 16 })}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            dpi={360}
            headDpi={360}
            feedDpi={360}
            barcodeResult={barcodeResult}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );
    expect(onRenderIssue).toHaveBeenLastCalledWith("bc_tiny", null);
  });

  it("handles non-90° barcode rotation and barcodeLoader failure without throwing", async () => {
    const cbs = makeCallbacks();
    const onRenderIssue = vi.fn<(id: string, issue: CanvasRenderIssue | null) => void>();
    const rotatedBc = makeBarcode({ id: "bc_rot", rotation_deg: 17 });
    const failingLoader = vi.fn(async () => {
      throw new Error("条码内容不符合当前码制要求");
    });

    render(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedBarcodeNode
            object={rotatedBc}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            barcodeResult={{
              image: makeCanvas(218, 92),
              width: 218,
              height: 92,
              effectiveScale: 2,
            }}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
          <UnifiedBarcodeNode
            object={makeBarcode({ id: "bc_api_err", symbology: "EAN_13", content: "bad" })}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            barcodeLoader={failingLoader}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    expect(() => {
      const g = cbs.refs.get("bc_rot");
      if (g) runGroupSceneFuncs(g);
    }).not.toThrow();

    expect(onRenderIssue).toHaveBeenCalledWith(
      "bc_rot",
      expect.objectContaining({
        code: "barcode_rotation_invalid",
        message: "条码旋转须为 90° 整数倍",
      }),
    );

    await waitFor(() => {
      expect(onRenderIssue).toHaveBeenCalledWith(
        "bc_api_err",
        expect.objectContaining({
          code: "barcode_format_invalid",
          message: "内容不符合当前码制",
          targetObjectId: "bc_api_err",
        }),
      );
    });
  });

  it("shows concise error without rendering broken symbol on capacity or label overflow", async () => {
    const cbs = makeCallbacks();
    const onRenderIssue = vi.fn<(id: string, issue: CanvasRenderIssue | null) => void>();
    const overflowLoader = vi.fn(async () => {
      throw new Error("QR 版本容量不足，请调大版本或改自动");
    });

    render(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedBarcodeNode
            object={makeBarcode({ id: "bc_cap", symbology: "QR_CODE", content: "A".repeat(80) })}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            barcodeLoader={overflowLoader}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
          <UnifiedBarcodeNode
            object={makeBarcode({
              id: "bc_oversize",
              symbology: "QR_CODE",
              width_mm: 10,
              height_mm: 10,
            })}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            dpi={360}
            headDpi={360}
            feedDpi={360}
            canvasSpec={{ width_mm: 60, height_mm: 10 }}
            barcodeResult={{
              image: makeCanvas(232, 232),
              width: 232,
              height: 232,
              effectiveScale: 8,
            }}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    await waitFor(() => {
      expect(onRenderIssue).toHaveBeenCalledWith(
        "bc_cap",
        expect.objectContaining({
          code: "barcode_capacity_overflow",
          message: "内容超出码制容量",
          targetObjectId: "bc_cap",
        }),
      );
    });

    expect(onRenderIssue).toHaveBeenCalledWith(
      "bc_oversize",
      expect.objectContaining({
        code: "barcode_exceeds_label",
        message: "条码超出标签，请调小",
        targetObjectId: "bc_oversize",
      }),
    );
    const oversizeGroup = cbs.refs.get("bc_oversize");
    expect((oversizeGroup?.findOne("Text") as Konva.Text | null)?.text()).toBe(
      "条码超出标签，请调小",
    );
  });

  it("never throws when drawing degenerate or invalid frame, symbol, image, shape, line, text, sticker, or table nodes", () => {
    const cbs = makeCallbacks();
    const onRenderIssue = vi.fn<(id: string, issue: CanvasRenderIssue | null) => void>();
    const assets = createAssetRegistry();
    const cache = new ImageCache();
    const emptyLib: SymbolLibrary = { categories: [], all: [], byId: new Map() };

    const invalidFrame: UnifiedFrameObject = {
      id: "frm_bad",
      type: "frame",
      name: "坏边框",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 20,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      frame_id: "nonexistent_frame_xyz" as unknown as UnifiedFrameObject["frame_id"],
      stroke_mm: 0.5,
      corner_mm: 1,
      color: "#D62828",
    };

    const missingSymbol: UnifiedSymbolObject = {
      id: "sym_missing",
      type: "symbol",
      name: "缺符号",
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
      symbol_id: "missing_sym_999",
      color: "#000000",
    };

    const tinyShape: UnifiedShapeObject = {
      id: "shp_tiny",
      type: "shape",
      name: "极小椭圆",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 0.05,
      height_mm: 0.05,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: "ellipse",
      radius_mm: 5,
      sides: 5,
      star: false,
      star_ratio: 0.5,
      arc_kind: "open",
      start_angle: 0,
      end_angle: 180,
      fill_color: "#000000",
      stroke_color: "#000000",
      stroke_width_mm: 4,
      line_style: "solid",
      dash: [2, 1],
      fill_pattern: "solid",
      pattern_color: "#000000",
      pattern_bg: "#FFFFFF",
      pattern_spacing_mm: 1,
    };

    const tinyLine: UnifiedLineObject = {
      id: "line_tiny",
      type: "line",
      name: "极小线",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 0.01,
      height_mm: 0.01,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      stroke_color: "#000000",
      stroke_width_mm: 3,
      line_style: "solid",
      dash: [],
      start_cap: "none",
      end_cap: "arrow_filled",
      cap_angle: 30,
      cap_length_mm: 2,
    };

    const tinyText: UnifiedTextObject = {
      id: "txt_tiny",
      type: "text",
      name: "极小文字",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 0.01,
      height_mm: 0.01,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      content: "测试",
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
      color_deco: createDefaultUnifiedTextDeco(),
    };

    const brokenImage: UnifiedImageObject = {
      id: "img_bad",
      type: "image",
      name: "坏图片",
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
      asset_id: "asset_zero",
      inline_source: null,
      inline_original: null,
      natural_width: 0,
      natural_height: 0,
      fit: "contain",
      crop_rect: createDefaultCropRect(),
      trim_shape: "rectangle",
      transparent_bg: false,
      filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
      bicolor_mode: "dither",
      image_settings: null,
    };
    cache.put("asset_zero", makeCanvas(0, 0));

    const missingSticker: UnifiedStickerObject = {
      id: "stk_bad",
      type: "sticker",
      name: "坏贴纸",
      parent_id: null,
      x_mm: 0,
      y_mm: 0,
      width_mm: 0,
      height_mm: 0,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: "nonexistent_sticker",
      palette_overrides: {},
    };

    const tableGroup: UnifiedTableGroup = {
      id: "tbl_1",
      rows: 1,
      columns: 1,
      x_mm: 0,
      y_mm: 0,
      width_mm: 0.1,
      height_mm: 0.1,
      font_size_mm: 2,
      line_width_mm: 0.25,
      line_style: "solid",
      padding_mm: 0,
      cells: [],
    };

    render(
      <Stage width={400} height={200}>
        <Layer>
          <UnifiedSymbolFrameNode
            object={invalidFrame}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            symbolLibrary={emptyLib}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
          <UnifiedSymbolFrameNode
            object={missingSymbol}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            symbolLibrary={emptyLib}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
          <UnifiedShapeLineNode
            object={tinyShape}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedShapeLineNode
            object={tinyLine}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedTextNode
            object={tinyText}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedImageNode
            object={brokenImage}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            imageCache={cache}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
          <UnifiedStickerNode
            object={missingSticker}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            assets={assets}
            {...cbs}
          />
          <UnifiedTableNode
            tableGroup={tableGroup}
            objects={[]}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedObjectNode
            object={invalidFrame}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            assets={assets}
            imageCache={cache}
            symbolLibrary={emptyLib}
            onRenderIssue={onRenderIssue}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    for (const group of cbs.refs.values()) {
      expect(() => runGroupSceneFuncs(group)).not.toThrow();
    }
    expect(onRenderIssue).toHaveBeenCalledWith(
      "frm_bad",
      expect.objectContaining({ code: "frame_invalid", targetObjectId: "frm_bad" }),
    );
    expect(onRenderIssue).toHaveBeenCalledWith(
      "sym_missing",
      expect.objectContaining({ code: "symbol_missing", targetObjectId: "sym_missing" }),
    );
  });

  it("safeCanvasSceneDraw catches arbitrary draw throws, paints fallback label, and keeps save/restore balanced", () => {
    const canvas = makeCanvas(120, 60);
    const ctx = createMock2dContext(canvas);
    let balance = 0;
    const fillTextSpy = vi.fn();
    ctx.save = () => {
      balance += 1;
    };
    ctx.restore = () => {
      balance -= 1;
    };
    ctx.fillText = fillTextSpy;
    const onError = vi.fn();

    const ok = safeCanvasSceneDraw(
      ctx,
      100,
      40,
      () => {
        throw new Error("boom");
      },
      { fallbackLabel: t("unified.canvas.barcodePending"), onError },
    );

    expect(ok).toBe(false);
    expect(balance).toBe(0);
    expect(onError).toHaveBeenCalledTimes(1);
    expect(fillTextSpy).toHaveBeenCalledWith(
      t("unified.canvas.barcodePending"),
      expect.any(Number),
      expect.any(Number),
      expect.any(Number),
    );
  });
});
