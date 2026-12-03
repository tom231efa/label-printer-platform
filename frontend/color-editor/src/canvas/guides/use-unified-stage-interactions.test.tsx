// @vitest-environment happy-dom
import { act, cleanup, render } from "@testing-library/react";
import type Konva from "konva";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedDocument,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import {
  type UseUnifiedStageInteractionsParams,
  useUnifiedStageInteractions,
} from "./use-unified-stage-interactions.ts";

afterEach(() => {
  cleanup();
});

const PX_PER_MM = 4;

function makeText(id: string, xMm: number, yMm: number): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: xMm,
    y_mm: yMm,
    width_mm: 10,
    height_mm: 6,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Hello",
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
    arc_radius_mm: 20,
    text_box_mode: "free_size",
    wrap_text: true,
    fix_frame_size: false,
    keep_aspect: false,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
  };
}

function makeFakeNode(xPx: number, yPx: number) {
  let curX = xPx;
  let curY = yPx;
  return {
    x(next?: number) {
      if (next !== undefined) curX = next;
      return curX;
    },
    y(next?: number) {
      if (next !== undefined) curY = next;
      return curY;
    },
  } as unknown as Konva.Node;
}

function makeFakeStageEvent(opts: {
  button?: number;
  altKey?: boolean;
  clientX?: number;
  clientY?: number;
  targetIsStage?: boolean;
}) {
  const stageObj = {
    getPointerPosition: () => ({ x: opts.clientX ?? 100, y: opts.clientY ?? 80 }),
  };
  const nonStageTarget = { getStage: () => stageObj };
  return {
    target:
      opts.targetIsStage === false ? nonStageTarget : { ...stageObj, getStage: () => stageObj },
    evt: {
      button: opts.button ?? 0,
      altKey: Boolean(opts.altKey),
      clientX: opts.clientX ?? 100,
      clientY: opts.clientY ?? 80,
    },
  } as unknown as Konva.KonvaEventObject<MouseEvent>;
}

function InteractionsHarness({
  doc,
  onViewportChange,
  onSelectIds,
  onApi,
}: {
  readonly doc: UnifiedDocument;
  readonly onViewportChange: UseUnifiedStageInteractionsParams["onViewportChange"];
  readonly onSelectIds: UseUnifiedStageInteractionsParams["onSelectIds"];
  readonly onApi: (api: ReturnType<typeof useUnifiedStageInteractions>) => void;
}) {
  const nodeMapRef = useRef<Map<string, Konva.Group>>(new Map());
  const api = useUnifiedStageInteractions({
    document: doc,
    selectedIds: ["t1"],
    editingGroupId: null,
    viewport: { zoom: 1, panX: 0, panY: 0 },
    pxPerMm: PX_PER_MM,
    snapEnabled: true,
    snapToGrid: true,
    gridStepMm: 5,
    showGuides: true,
    inlineEditingActive: false,
    contextMenuOpen: false,
    nodeMapRef,
    onViewportChange,
    onSelectIds,
    onEditingGroupChange: vi.fn(),
    onOpenInlineTextByObjectId: vi.fn(),
    onOpenInlineTextForSelection: vi.fn(),
    onCloseContextMenu: vi.fn(),
  } satisfies UseUnifiedStageInteractionsParams);
  onApi(api);
  return null;
}

describe("useUnifiedStageInteractions (P-22)", () => {
  it("temporarily disables snapping while holding Alt during drag and never pans on Alt+left drag", () => {
    const doc: UnifiedDocument = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
    doc.guides = [{ id: "g_x15", axis: "x", pos_mm: 15 }];
    doc.objects = [makeText("t1", 10, 5)];

    const onViewportChange = vi.fn();
    const onSelectIds = vi.fn();
    let api!: ReturnType<typeof useUnifiedStageInteractions>;

    render(
      <InteractionsHarness
        doc={doc}
        onViewportChange={onViewportChange}
        onSelectIds={onSelectIds}
        onApi={(next) => {
          api = next;
        }}
      />,
    );

    const targetRawXMm = 14.6;
    const targetRawYMm = 5.3;

    // 1. Without Alt: dragging near x=15 guide snaps to 15 mm
    const nodeNormal = makeFakeNode(
      mmToStagePx(targetRawXMm + 5, PX_PER_MM),
      mmToStagePx(targetRawYMm + 3, PX_PER_MM),
    );
    act(() => {
      api.handleDragStart("t1", nodeNormal);
      api.handleDragMove("t1", nodeNormal);
    });
    expect(stagePxToMm(nodeNormal.x(), PX_PER_MM) - 5).toBeCloseTo(15, 2);
    expect(api.snapGuides.length).toBeGreaterThan(0);

    // 2. Holding Alt: dragging at the exact same coordinates bypasses both guide and grid snap
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Alt", altKey: true }));
    });
    const nodeAlt = makeFakeNode(
      mmToStagePx(targetRawXMm + 5, PX_PER_MM),
      mmToStagePx(targetRawYMm + 3, PX_PER_MM),
    );
    act(() => {
      api.handleDragMove("t1", nodeAlt);
    });
    expect(stagePxToMm(nodeAlt.x(), PX_PER_MM) - 5).toBeCloseTo(targetRawXMm, 2);
    expect(stagePxToMm(nodeAlt.y(), PX_PER_MM) - 3).toBeCloseTo(targetRawYMm, 2);
    expect(api.snapGuides).toHaveLength(0);

    // 3. Alt+left mousedown on an object/transformer or stage does NOT trigger canvas panning
    act(() => {
      api.handleStageMouseDown(
        makeFakeStageEvent({
          button: 0,
          altKey: true,
          targetIsStage: false,
          clientX: 50,
          clientY: 50,
        }),
      );
      api.handleStageMouseMove(
        makeFakeStageEvent({
          button: 0,
          altKey: true,
          targetIsStage: false,
          clientX: 90,
          clientY: 70,
        }),
      );
    });
    expect(api.isPanning).toBe(false);
    expect(onViewportChange).not.toHaveBeenCalled();

    // 4. Releasing Alt resumes normal snapping
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keyup", { key: "Alt", altKey: false }));
    });
    const nodeResumed = makeFakeNode(
      mmToStagePx(targetRawXMm + 5, PX_PER_MM),
      mmToStagePx(targetRawYMm + 3, PX_PER_MM),
    );
    act(() => {
      api.handleDragMove("t1", nodeResumed);
    });
    expect(stagePxToMm(nodeResumed.x(), PX_PER_MM) - 5).toBeCloseTo(15, 2);
    expect(api.snapGuides.length).toBeGreaterThan(0);

    // 5. Space+left drag and middle-button drag still pan the canvas
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: " ", code: "Space" }));
    });
    act(() => {
      api.handleStageMouseDown(makeFakeStageEvent({ button: 0, clientX: 100, clientY: 100 }));
      api.handleStageMouseMove(makeFakeStageEvent({ button: 0, clientX: 130, clientY: 120 }));
    });
    expect(api.isPanning).toBe(true);
    expect(onViewportChange).toHaveBeenLastCalledWith({ zoom: 1, panX: 30, panY: 20 });

    act(() => {
      api.handleStageMouseUp();
      window.dispatchEvent(new KeyboardEvent("keyup", { key: " ", code: "Space" }));
    });
    expect(api.isPanning).toBe(false);

    act(() => {
      api.handleStageMouseDown(makeFakeStageEvent({ button: 1, clientX: 10, clientY: 10 }));
      api.handleStageMouseMove(makeFakeStageEvent({ button: 1, clientX: 25, clientY: 40 }));
    });
    expect(api.isPanning).toBe(true);
    expect(onViewportChange).toHaveBeenLastCalledWith({ zoom: 1, panX: 15, panY: 30 });
  });
});
