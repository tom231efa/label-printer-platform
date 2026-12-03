// @vitest-environment happy-dom
import { cleanup, render, waitFor } from "@testing-library/react";
import type Konva from "konva";
import { Layer, Stage } from "react-konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { StickerDef } from "../../assets/types.ts";
import {
  createDefaultDateTimeOffset,
  createDefaultUnifiedTextDeco,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedFrameObject,
  type UnifiedGroupNode,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedObject,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  editorFrames,
  editorShapes,
  editorSymbols,
  editorText,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { createAssetRegistry } from "../asset-registry.ts";
import { ImageCache } from "../image-cache.ts";
import { UnifiedObjectNode } from "./UnifiedObjectNode.tsx";
import { UnifiedShapeLineNode } from "./UnifiedShapeLineNode.tsx";
import { UnifiedStickerNode } from "./UnifiedStickerNode.tsx";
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

const SAMPLE_STICKER: StickerDef = {
  id: "badge-demo",
  category: "symbols",
  labelKey: "demo.badge",
  box: { width: 100, height: 100 },
  paths: [
    {
      d: "M 10 10 H 90 V 90 H 10 Z",
      fill: { slot: "primary" },
      stroke: { slot: "accent" },
      strokeWidth: 4,
    },
  ],
  palette: { primary: "#1D4ED8", accent: "#F59E0B" },
  bicolorPalette: { primary: "#D62828", accent: "#000000" },
};

const SAMPLE_ASSETS = createAssetRegistry({
  stickers: [SAMPLE_STICKER],
  patterns: [],
  frames: [],
});

const SAMPLE_SYMBOL_LIBRARY: SymbolLibrary = editorSymbols.buildSymbolLibrary([
  {
    category: "marks",
    name: "Marks",
    symbols: [{ id: "check-mark", name: "Check", zh: ["勾"], en: ["check"], d: "c 24 24 16" }],
  },
]);

function makeTextObject(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id: "u_text_1",
    type: "text",
    name: "Text",
    parent_id: null,
    x_mm: 4,
    y_mm: 3,
    width_mm: 24,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.4,
    visible: true,
    locked: false,
    content: "Item {{code}}",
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
    wrap_text: true,
    fix_frame_size: true,
    keep_aspect: false,
    thousand_sep: false,
    color: "#E11D48",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "outline",
    outline_width_mm: 0.3,
    color_deco: {
      ...createDefaultUnifiedTextDeco(),
      style: "shadow_outline",
      stroke_color: "#2563EB",
    },
    ...overrides,
  };
}

function makeDateTimeObject(overrides: Partial<UnifiedDateTimeObject> = {}): UnifiedDateTimeObject {
  const base = makeTextObject();
  const { type: _t, content: _c, ...rest } = base;
  return {
    ...rest,
    id: "u_dt_1",
    type: "datetime",
    name: "DateTime",
    dt_format: "YYYY-MM-DD",
    dt_update_mode: "at_print",
    dt_fixed_value: "",
    dt_offset: createDefaultDateTimeOffset(),
    dt_offset_field: "",
    dt_offset_field_unit: "days",
    dt_offset_field_sign: 1,
    dt_half_width: false,
    ...overrides,
  };
}

function makeBarcodeObject(overrides: Partial<UnifiedBarcodeObject> = {}): UnifiedBarcodeObject {
  return {
    id: "u_bc_1",
    type: "barcode",
    name: "Barcode",
    parent_id: null,
    x_mm: 4,
    y_mm: 12,
    width_mm: 24,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: true,
    flip_y: true,
    opacity: 0.5,
    visible: true,
    locked: false,
    content: "ABC-123",
    symbology: "code128",
    size_mode: "px",
    scale: 2,
    bar_height: 40,
    include_text: true,
    color: "#2563EB",
    options: {},
    ...overrides,
  };
}

function makeImageObject(overrides: Partial<UnifiedImageObject> = {}): UnifiedImageObject {
  return {
    id: "u_img_1",
    type: "image",
    name: "Image",
    parent_id: null,
    x_mm: 30,
    y_mm: 3,
    width_mm: 14,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.7,
    visible: true,
    locked: false,
    asset_id: "asset_1",
    natural_width: 40,
    natural_height: 40,
    fit: "contain",
    crop_rect: { x: 0, y: 0, w: 1, h: 1 },
    trim_shape: "rectangle",
    transparent_bg: false,
    filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
    bicolor_mode: "dither",
    ...overrides,
  };
}

function makeShapeObject(overrides: Partial<UnifiedShapeObject> = {}): UnifiedShapeObject {
  return {
    id: "u_shp_1",
    type: "shape",
    name: "Shape",
    parent_id: null,
    x_mm: 2,
    y_mm: 2,
    width_mm: 12,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.6,
    visible: true,
    locked: false,
    shape_kind: "rect",
    radius_mm: 0,
    sides: 5,
    star: false,
    star_ratio: 0.45,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 90,
    fill_color: "#2563EB",
    fill_pattern: "solid",
    stroke_color: "#E11D48",
    stroke_width_mm: 0.5,
    line_style: "solid",
    dash: [],
    ...overrides,
  };
}

function makeLineObject(overrides: Partial<UnifiedLineObject> = {}): UnifiedLineObject {
  return {
    id: "u_ln_1",
    type: "line",
    name: "Line",
    parent_id: null,
    x_mm: 5,
    y_mm: 18,
    width_mm: 25,
    height_mm: 1,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.8,
    visible: true,
    locked: false,
    stroke_color: "#16A34A",
    stroke_width_mm: 0.4,
    line_style: "solid",
    dash: [],
    start_cap: "none",
    end_cap: "arrow_filled",
    cap_angle: 30,
    cap_length_mm: 2,
    ...overrides,
  };
}

function makeSymbolObject(overrides: Partial<UnifiedSymbolObject> = {}): UnifiedSymbolObject {
  return {
    id: "u_sym_1",
    type: "symbol",
    name: "Symbol",
    parent_id: null,
    x_mm: 16,
    y_mm: 2,
    width_mm: 10,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.5,
    visible: true,
    locked: false,
    symbol_id: "check-mark",
    color: "#DC2626",
    ...overrides,
  };
}

function makeFrameObject(overrides: Partial<UnifiedFrameObject> = {}): UnifiedFrameObject {
  return {
    id: "u_frm_1",
    type: "frame",
    name: "Frame",
    parent_id: null,
    x_mm: 1,
    y_mm: 1,
    width_mm: 50,
    height_mm: 22,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.5,
    visible: true,
    locked: false,
    frame_id: "double",
    stroke_mm: 0.4,
    corner_mm: 2,
    color: "#2563EB",
    ...overrides,
  };
}

function makeStickerObject(overrides: Partial<UnifiedStickerObject> = {}): UnifiedStickerObject {
  return {
    id: "u_stk_1",
    type: "sticker",
    name: "Sticker",
    parent_id: null,
    x_mm: 40,
    y_mm: 4,
    width_mm: 12,
    height_mm: 12,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 0.65,
    visible: true,
    locked: false,
    sticker_id: "badge-demo",
    palette_overrides: { primary: "#10B981" },
    ...overrides,
  };
}

function createCallbacks() {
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

function runSceneFuncs(group: Konva.Group) {
  const shapes = group.find("Shape") as Konva.Shape[];
  const canvas = document.createElement("canvas");
  canvas.width = 400;
  canvas.height = 300;
  const ctx = createMock2dContext(canvas);
  const konvaCtx = { _context: ctx } as unknown as Konva.Context;
  for (const shape of shapes) {
    const fn = shape.sceneFunc();
    if (typeof fn === "function") fn(konvaCtx, shape);
  }
}

describe("UnifiedObjectNode and core unified Konva nodes", () => {
  it.each<UnifiedColorMode>(["monochrome", "bicolor_black_red", "full_color"])(
    "mounts all 9 object types in %s mode with mode-clipped opacity and non-flipped barcode",
    async (colorMode) => {
      const cache = new ImageCache();
      const imgCanvas = document.createElement("canvas");
      imgCanvas.width = 40;
      imgCanvas.height = 40;
      cache.put("asset_1", imgCanvas);

      const allObjects: UnifiedObject[] = [
        makeTextObject(),
        makeDateTimeObject(),
        makeBarcodeObject(),
        makeImageObject(),
        makeShapeObject(),
        makeLineObject(),
        makeSymbolObject(),
        makeStickerObject(),
        makeFrameObject(),
      ];
      const cbs = createCallbacks();

      render(
        <Stage width={400} height={240}>
          <Layer>
            {allObjects.map((obj) => (
              <UnifiedObjectNode
                key={obj.id}
                object={obj}
                colorMode={colorMode}
                pxPerMm={4}
                interactive={true}
                assets={SAMPLE_ASSETS}
                imageCache={cache}
                symbolLibrary={SAMPLE_SYMBOL_LIBRARY}
                dataContext={{ row: { code: "A1" }, now: new Date(2026, 3, 15, 9, 30, 0) }}
                {...cbs}
              />
            ))}
          </Layer>
        </Stage>,
      );

      await waitFor(() => {
        expect(cbs.refs.size).toBe(9);
      });
      const textGroup = cbs.refs.get("u_text_1");
      expect(textGroup).toBeDefined();
      expect(textGroup?.opacity()).toBe(colorMode === "full_color" ? 0.4 : 1);

      // Barcode never flips even when flip_x/flip_y are true
      const bcGroup = cbs.refs.get("u_bc_1");
      expect(bcGroup).toBeDefined();
      expect(bcGroup?.scaleX()).toBe(1);
      expect(bcGroup?.scaleY()).toBe(1);
      expect(bcGroup?.find("Group")).toHaveLength(0);
    },
  );

  it("delegates directly to shared-mono draw functions in monochrome mode", () => {
    const drawTextSpy = vi.spyOn(editorText, "drawText");
    const drawShapeSpy = vi.spyOn(editorShapes, "drawShape");
    const drawFrameSpy = vi.spyOn(editorFrames, "drawFrameObject");
    const drawSymbolSpy = vi.spyOn(editorSymbols, "drawSymbolLayers");

    const cache = new ImageCache();
    const objects: UnifiedObject[] = [
      makeTextObject(),
      makeDateTimeObject(),
      makeShapeObject(),
      makeLineObject(),
      makeSymbolObject(),
      makeFrameObject(),
    ];
    const cbs = createCallbacks();

    render(
      <Stage width={400} height={240}>
        <Layer>
          {objects.map((obj) => (
            <UnifiedObjectNode
              key={obj.id}
              object={obj}
              colorMode="monochrome"
              pxPerMm={4}
              interactive={true}
              assets={SAMPLE_ASSETS}
              imageCache={cache}
              symbolLibrary={SAMPLE_SYMBOL_LIBRARY}
              dataContext={{ row: { code: "007" }, now: new Date(2026, 3, 15, 9, 30, 0) }}
              {...cbs}
            />
          ))}
        </Layer>
      </Stage>,
    );

    drawTextSpy.mockClear();
    drawShapeSpy.mockClear();
    drawFrameSpy.mockClear();
    drawSymbolSpy.mockClear();
    for (const group of cbs.refs.values()) {
      runSceneFuncs(group);
    }

    // Both text and datetime delegate to editorText.drawText (dt_half_width: false => full-width digits)
    expect(drawTextSpy).toHaveBeenCalledTimes(2);
    expect(drawTextSpy.mock.calls[0]?.[2]).toBe("Item 007");
    expect(drawTextSpy.mock.calls[1]?.[2]).toBe("２０２６-０４-１５");
    // Both shape and line delegate to editorShapes.drawShape
    expect(drawShapeSpy).toHaveBeenCalledTimes(2);
    expect(drawFrameSpy).toHaveBeenCalledTimes(1);
    expect(drawSymbolSpy).toHaveBeenCalledTimes(1);
  });

  it("allows double-click editing on position-locked text when content is unlocked, blocks edit_locked, and enforces group visibility/drag lock (P-06)", () => {
    const groups: UnifiedGroupNode[] = [
      {
        id: "grp_hidden",
        name: "Hidden",
        parent_id: null,
        collapsed: false,
        visible: false,
        locked: false,
      },
      {
        id: "grp_locked",
        name: "Locked",
        parent_id: null,
        collapsed: false,
        visible: true,
        locked: true,
      },
    ];

    const editableText = makeTextObject({ id: "t_edit", edit_locked: false });
    const posLockedText = makeTextObject({ id: "t_pos_locked", locked: true, edit_locked: false });
    const editLockedText = makeTextObject({ id: "t_edit_locked", edit_locked: true });
    const groupHiddenText = makeTextObject({ id: "t_hidden", parent_id: "grp_hidden" });
    const groupLockedText = makeTextObject({ id: "t_grp_locked", parent_id: "grp_locked" });

    const cbs = createCallbacks();

    render(
      <Stage width={300} height={200}>
        <Layer>
          <UnifiedTextNode
            object={editableText}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            groups={groups}
            {...cbs}
          />
          <UnifiedTextNode
            object={posLockedText}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            groups={groups}
            {...cbs}
          />
          <UnifiedTextNode
            object={editLockedText}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            groups={groups}
            {...cbs}
          />
          <UnifiedTextNode
            object={groupHiddenText}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            groups={groups}
            {...cbs}
          />
          <UnifiedTextNode
            object={groupLockedText}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            groups={groups}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    expect(cbs.refs.has("t_hidden")).toBe(false);
    expect(cbs.refs.get("t_edit")?.draggable()).toBe(true);
    expect(cbs.refs.get("t_edit_locked")?.draggable()).toBe(true);
    expect(cbs.refs.get("t_pos_locked")?.draggable()).toBe(false);
    expect(cbs.refs.get("t_grp_locked")?.draggable()).toBe(false);

    cbs.refs.get("t_edit")?.fire("dblclick", { evt: new MouseEvent("dblclick") });
    cbs.refs.get("t_pos_locked")?.fire("dblclick", { evt: new MouseEvent("dblclick") });
    cbs.refs.get("t_edit_locked")?.fire("dblclick", { evt: new MouseEvent("dblclick") });
    cbs.refs.get("t_grp_locked")?.fire("dblclick", { evt: new MouseEvent("dblclick") });

    expect(cbs.onDoubleClick).toHaveBeenCalledTimes(3);
    expect(cbs.onDoubleClick).toHaveBeenNthCalledWith(1, "t_edit");
    expect(cbs.onDoubleClick).toHaveBeenNthCalledWith(2, "t_pos_locked");
    expect(cbs.onDoubleClick).toHaveBeenNthCalledWith(3, "t_grp_locked");
  });

  it("renders shapes, dashed lines with caps, generous line hit area, and stickers across all modes", () => {
    const cbs = createCallbacks();
    const starShape = makeShapeObject({
      id: "shp_star",
      shape_kind: "polygon",
      sides: 5,
      star: true,
      fill_pattern: "diag_right",
      dash: [2, 1],
    });
    const arcShape = makeShapeObject({
      id: "shp_arc",
      shape_kind: "arc",
      arc_kind: "chord",
      start_angle: 15,
      end_angle: 220,
    });
    const dashedLine = makeLineObject({
      id: "ln_dash",
      dash: [3, 1.5],
      start_cap: "circle",
      end_cap: "diamond",
    });
    const knownSticker = makeStickerObject({ id: "stk_known" });
    const missingSticker = makeStickerObject({ id: "stk_unknown", sticker_id: "does-not-exist" });

    render(
      <Stage width={400} height={240}>
        <Layer>
          <UnifiedShapeLineNode
            object={starShape}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedShapeLineNode
            object={arcShape}
            colorMode="bicolor_black_red"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedShapeLineNode
            object={dashedLine}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          <UnifiedStickerNode
            object={knownSticker}
            colorMode="monochrome"
            pxPerMm={4}
            interactive={true}
            assets={SAMPLE_ASSETS}
            {...cbs}
          />
          <UnifiedStickerNode
            object={missingSticker}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            assets={SAMPLE_ASSETS}
            {...cbs}
          />
        </Layer>
      </Stage>,
    );

    for (const group of cbs.refs.values()) {
      runSceneFuncs(group);
    }

    // Verify line hitFunc creates >= 12px tall hit target
    const lineShape = cbs.refs.get("ln_dash")?.findOne("Shape") as Konva.Shape | null;
    expect(lineShape).not.toBeNull();
    const hitRectSpy = vi.fn();
    const hitCtx = {
      beginPath: vi.fn(),
      rect: hitRectSpy,
      closePath: vi.fn(),
      fillStrokeShape: vi.fn(),
    } as unknown as Konva.Context;
    lineShape?.hitFunc()?.(hitCtx, lineShape);
    expect(hitRectSpy).toHaveBeenCalledTimes(1);
    expect(hitRectSpy.mock.calls[0]?.[3]).toBeGreaterThanOrEqual(12);
  });
});
