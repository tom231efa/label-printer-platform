// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import type Konva from "konva";
import { Layer, Stage } from "react-konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { UnifiedShapeObject, UnifiedTableGroup } from "../../model/index.ts";
import { editorTableGrid } from "../../shared-mono/index.ts";
import { createAssetRegistry } from "../asset-registry.ts";
import { ImageCache } from "../image-cache.ts";
import { UnifiedObjectNode } from "./UnifiedObjectNode.tsx";
import { UnifiedTableNode } from "./UnifiedTableNode.tsx";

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

const EMPTY_ASSETS = createAssetRegistry({ stickers: [], patterns: [], frames: [] });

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

function makeTableFixture(): { tableGroup: UnifiedTableGroup; cells: UnifiedShapeObject[] } {
  const tableGroup: UnifiedTableGroup = {
    id: "tbl_1",
    name: "Table 1",
    rows: 2,
    columns: 2,
    x_mm: 4,
    y_mm: 4,
    width_mm: 40,
    height_mm: 20,
    font_size_mm: 3.5,
    line_width_mm: 0.4,
    line_style: "solid",
    line_color: "#000000",
    padding_mm: 1,
    borders: {
      outer: { style: "solid", width_mm: 0.5, color: "#000000" },
      inner_h: { style: "solid", width_mm: 0.3, color: "#D62828" },
      inner_v: { style: "dash", width_mm: 0.3, color: "#2563EB" },
    },
    cells: [],
  };
  const cells: UnifiedShapeObject[] = [];
  for (let r = 0; r < 2; r += 1) {
    for (let c = 0; c < 2; c += 1) {
      cells.push({
        id: `cell_${String(r)}_${String(c)}`,
        type: "shape",
        name: `Cell ${String(r)}-${String(c)}`,
        parent_id: null,
        x_mm: 4 + c * 20,
        y_mm: 4 + r * 10,
        width_mm: 20,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        table_group: "tbl_1",
        table_cell: { row: r, col: c },
        shape_kind: "rect",
        radius_mm: 0,
        sides: 4,
        star: false,
        star_ratio: 0.5,
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 90,
        fill_color: "none",
        fill_pattern: "none",
        stroke_color: "#000000",
        stroke_width_mm: 0.4,
        line_style: "solid",
        dash: [],
      });
    }
  }
  return { tableGroup, cells };
}

describe("UnifiedTableNode and table grid deduplication", () => {
  it("renders a 2x2 table strictly once via editorTableGrid.drawTableGrid in monochrome mode", () => {
    const drawGridSpy = vi.spyOn(editorTableGrid, "drawTableGrid");
    const { tableGroup, cells } = makeTableFixture();
    const cache = new ImageCache();
    const cbs = makeCallbacks();

    render(
      <Stage width={300} height={180}>
        <Layer>
          {cells.map((cell) => (
            <UnifiedObjectNode
              key={cell.id}
              object={cell}
              colorMode="monochrome"
              pxPerMm={4}
              interactive={true}
              assets={EMPTY_ASSETS}
              imageCache={cache}
              documentObjects={cells}
              tableGroups={[tableGroup]}
              {...cbs}
            />
          ))}
        </Layer>
      </Stage>,
    );

    // Only the leader cell mounts the UnifiedTableNode; the other 3 cells fold away
    expect(cbs.refs.size).toBe(1);
    drawGridSpy.mockClear();
    const leaderGroup = cbs.refs.get("cell_0_0");
    expect(leaderGroup).toBeDefined();
    if (leaderGroup) runGroupSceneFunc(leaderGroup);
    expect(drawGridSpy).toHaveBeenCalledTimes(1);
  });

  it("supports handledTableIds suppression, cell hit selection, and regional colors in full_color", () => {
    const { tableGroup, cells } = makeTableFixture();
    const cache = new ImageCache();
    const cbs = makeCallbacks();

    render(
      <Stage width={300} height={180}>
        <Layer>
          <UnifiedTableNode
            tableGroup={tableGroup}
            objects={cells}
            tableGroups={[tableGroup]}
            colorMode="full_color"
            pxPerMm={4}
            interactive={true}
            {...cbs}
          />
          {cells.map((cell) => (
            <UnifiedObjectNode
              key={cell.id}
              object={cell}
              colorMode="full_color"
              pxPerMm={4}
              interactive={true}
              assets={EMPTY_ASSETS}
              imageCache={cache}
              documentObjects={cells}
              tableGroups={[tableGroup]}
              handledTableIds={new Set([tableGroup.id])}
              {...cbs}
            />
          ))}
        </Layer>
      </Stage>,
    );

    // Only UnifiedTableNode mounted; handledTableIds suppressed duplicate cell shapes
    expect(cbs.refs.size).toBe(1);
    const tableNode = cbs.refs.get("cell_0_0");
    expect(tableNode).toBeDefined();

    // Draw regional borders in full_color and verify multiple distinct border colors are used
    const fillStyles: string[] = [];
    const ctx = createMock2dContext(makeCanvas(300, 180));
    const fillRectOrig = ctx.fillRect;
    ctx.fillRect = (...args) => {
      fillStyles.push(String(ctx.fillStyle));
      fillRectOrig.apply(ctx, args);
    };
    if (tableNode) runGroupSceneFunc(tableNode, ctx);
    expect(fillStyles).toContain("#000000");
    expect(fillStyles).toContain("#D62828");
    expect(fillStyles).toContain("#2563EB");

    // Simulate clicking cell (row=1, col=1) inside table local coordinates (width=160px, height=80px)
    if (tableNode) {
      vi.spyOn(tableNode, "getRelativePointerPosition").mockReturnValue({ x: 120, y: 60 });
      tableNode.fire("mousedown", {
        evt: new MouseEvent("mousedown", { shiftKey: true }),
      });
    }
    expect(cbs.onCellSelect).toHaveBeenCalledWith("tbl_1", { row: 1, col: 1 }, true);
    expect(cbs.onSelect).toHaveBeenCalledWith("cell_1_1", true);
  });

  it("falls back to UnifiedShapeLineNode when a table cell cannot form an axis-aligned grid", () => {
    const { tableGroup, cells } = makeTableFixture();
    const rotatedCells = cells.map((cell) => ({ ...cell, rotation_deg: 15 }));
    const cache = new ImageCache();
    const cbs = makeCallbacks();

    render(
      <Stage width={300} height={180}>
        <Layer>
          {rotatedCells.map((cell) => (
            <UnifiedObjectNode
              key={cell.id}
              object={cell}
              colorMode="monochrome"
              pxPerMm={4}
              interactive={true}
              assets={EMPTY_ASSETS}
              imageCache={cache}
              documentObjects={rotatedCells}
              tableGroups={[tableGroup]}
              {...cbs}
            />
          ))}
        </Layer>
      </Stage>,
    );

    // Every rotated cell renders individually as a shape fallback
    expect(cbs.refs.size).toBe(4);
    expect(cbs.refs.get("cell_0_0")?.name()).toBe("node-unified-shape-cell_0_0");
  });
});
