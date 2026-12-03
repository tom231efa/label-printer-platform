// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type GuideLineSpec,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
  type UnifiedLineObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { UnifiedStageCanvas } from "../UnifiedStageCanvas.tsx";

const originalGetContext = HTMLCanvasElement.prototype.getContext;

function createMock2dContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  return {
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
      data: new Uint8ClampedArray(w * h * 4),
    }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      width: Math.max(1, Math.round(w)),
      height: Math.max(1, Math.round(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
    }),
    putImageData: noop,
  } as unknown as CanvasRenderingContext2D;
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function getContextStub(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    return contextId === "2d" ? createMock2dContext(this) : null;
  } as typeof HTMLCanvasElement.prototype.getContext;
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
});

afterEach(() => {
  cleanup();
});

function makeText(id: string, overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 6,
    y_mm: 5,
    width_mm: 24,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Label Text",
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
    ...overrides,
  };
}

function makeLine(id: string): UnifiedLineObject {
  return {
    id,
    type: "line",
    name: id,
    parent_id: null,
    x_mm: 8,
    y_mm: 16,
    width_mm: 30,
    height_mm: 3,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    stroke_color: "#000000",
    stroke_width_mm: 0.6,
    line_style: "solid",
    dash: [],
    start_cap: "none",
    end_cap: "arrow_filled",
    cap_angle: 30,
    cap_length_mm: 2,
  };
}

function makeBarcode(id: string): UnifiedBarcodeObject {
  return {
    id,
    type: "barcode",
    name: id,
    parent_id: null,
    x_mm: 36,
    y_mm: 5,
    width_mm: 18,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "A-01",
    symbology: "code128",
    size_mode: "px",
    scale: 2,
    bar_height: 40,
    include_text: true,
    color: "#000000",
    options: {},
  };
}

function makeSampleDoc(): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, colorMode: "monochrome" });
  doc.groups = [
    {
      id: "grp-1",
      name: "Header Group",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
  ];
  doc.guides = [{ id: "g-x1", axis: "x", pos_mm: 30 }];
  doc.guide_regions = [{ x_mm: 2, y_mm: 2, width_mm: 26, height_mm: 20, name: "Print Zone" }];
  doc.objects = [
    makeText("txt-1", { parent_id: "grp-1", content: "Port A-01" }),
    makeText("txt-2", { parent_id: "grp-1", x_mm: 6, y_mm: 14, width_mm: 20, height_mm: 6 }),
    makeBarcode("bc-1"),
    makeLine("ln-1"),
  ];
  return doc;
}

describe("UnifiedStageCanvas integration", () => {
  it("mounts rulers, guide regions, tape preview simulation, and toggles mm/in unit", () => {
    const doc = makeSampleDoc();
    const onCommitGuides = vi.fn();
    const { getByTestId, rerender } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={["ln-1"]}
        width={640}
        height={400}
        viewport={{ zoom: 1, panX: 60, panY: 60 }}
        autoFitOnMount={false}
        showRulers
        showGrid
        showGuides
        showGuideRegions
        tapePreview={{ enabled: true, presetId: "black_white" }}
        onCommitGuides={onCommitGuides}
      />,
    );

    const root = getByTestId("unified-stage-root");
    expect(root.getAttribute("data-tape-preview-active")).toBe("true");
    expect(root.getAttribute("data-dark-surface")).toBe("true");
    expect(root.getAttribute("data-tape-rgb")).toBe("#141414");
    expect(root.getAttribute("data-ink-rgb")).toBe("#ffffff");
    expect(getByTestId("tape-preview-badge")).toBeTruthy();

    // Unit toggle switches mm -> in
    const unitBtn = getByTestId("ruler-unit-toggle");
    expect(unitBtn.textContent).toBe("mm");
    fireEvent.click(unitBtn);
    expect(unitBtn.textContent).toBe("in");

    // Drag a new horizontal guide out from the top ruler
    const rulers = getByTestId("unified-canvas-rulers");
    vi.spyOn(rulers, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 640,
      bottom: 400,
      width: 640,
      height: 400,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    fireEvent.pointerDown(getByTestId("unified-ruler-horizontal"), {
      button: 0,
      clientX: 120,
      clientY: 10,
      pointerId: 1,
    });
    fireEvent.pointerMove(window, { clientX: 120, clientY: 108, pointerId: 1 });
    fireEvent.pointerUp(window, { clientX: 120, clientY: 108, pointerId: 1 });
    expect(onCommitGuides).toHaveBeenCalledTimes(1);
    const nextGuides = onCommitGuides.mock.calls[0]?.[0] as GuideLineSpec[];
    expect(nextGuides).toHaveLength(2);
    expect(nextGuides[1]?.axis).toBe("y");
    expect(nextGuides[1]?.pos_mm).toBeCloseTo(12, 2);

    // Switch to yellow-on-black tape preview
    rerender(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={["ln-1"]}
        width={640}
        height={400}
        viewport={{ zoom: 1, panX: 60, panY: 60 }}
        autoFitOnMount={false}
        tapePreview={{ enabled: true, presetId: "yellow_black" }}
      />,
    );
    expect(root.getAttribute("data-tape-rgb")).toBe("#ffd400");
    expect(root.getAttribute("data-ink-rgb")).toBe("#000000");
    expect(root.getAttribute("data-dark-surface")).toBe("false");
  });

  it("opens context menu on right-click, enters/exits group editing with Escape, and opens inline text via F2", () => {
    const doc = makeSampleDoc();
    const onSelectIds = vi.fn();
    const onCommitInlineText = vi.fn();
    const onContextAction = vi.fn();

    const { getByTestId, queryByTestId, rerender } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={["txt-1", "txt-2"]}
        width={640}
        height={400}
        viewport={{ zoom: 1, panX: 60, panY: 60 }}
        autoFitOnMount={false}
        hasClipboard
        canUndo
        onSelectIds={onSelectIds}
        onCommitInlineText={onCommitInlineText}
        onContextAction={onContextAction}
      />,
    );

    const root = getByTestId("unified-stage-root");
    vi.spyOn(root, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 640,
      bottom: 400,
      width: 640,
      height: 400,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    // Right-click over txt-1 at (10mm, 8mm) -> screen (60 + 40, 60 + 32) = (100, 92)
    fireEvent.contextMenu(root, { clientX: 100, clientY: 92 });
    expect(queryByTestId("unified-canvas-context-menu")).not.toBeNull();
    expect(queryByTestId("ctx-item-cut")).not.toBeNull();
    expect(queryByTestId("ctx-item-copy")).not.toBeNull();
    expect(queryByTestId("ctx-item-paste")).not.toBeNull();
    expect(queryByTestId("ctx-item-ungroup")).not.toBeNull();
    expect(queryByTestId("ctx-item-link-content")).not.toBeNull();
    expect(queryByTestId("ctx-item-order")).not.toBeNull();
    expect(queryByTestId("ctx-item-align")).not.toBeNull();
    expect(queryByTestId("ctx-item-lock")).not.toBeNull();
    expect(queryByTestId("ctx-item-delete")).not.toBeNull();

    // Enter group via context menu -> breadcrumb appears
    fireEvent.click(getByTestId("ctx-item-enter-group"));
    expect(queryByTestId("group-editing-breadcrumb")).not.toBeNull();
    expect(root.getAttribute("data-editing-group")).toBe("grp-1");

    // Press Escape to exit group editing mode
    fireEvent.keyDown(window, { key: "Escape" });
    expect(queryByTestId("group-editing-breadcrumb")).toBeNull();
    expect(root.getAttribute("data-editing-group")).toBe("");

    // Select single text object and press F2 to open inline text editor and commit edit
    rerender(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={["txt-1"]}
        width={640}
        height={400}
        viewport={{ zoom: 1, panX: 60, panY: 60 }}
        autoFitOnMount={false}
        onSelectIds={onSelectIds}
        onCommitInlineText={onCommitInlineText}
        onContextAction={onContextAction}
      />,
    );
    fireEvent.keyDown(window, { key: "F2" });
    const inlineEditor = getByTestId("unified-inline-text-editor") as HTMLTextAreaElement;
    expect(inlineEditor.value).toBe("Port A-01");
    fireEvent.change(inlineEditor, { target: { value: "Port B-02" } });
    fireEvent.keyDown(inlineEditor, { key: "Enter", ctrlKey: true });
    expect(onCommitInlineText).toHaveBeenCalledWith(
      { kind: "text", objectId: "txt-1", tableGroupId: null, tableCell: null },
      "Port B-02",
    );

    // Right-click empty area -> shows empty canvas menu and dispatches paste-at
    fireEvent.contextMenu(root, { clientX: 500, clientY: 320 });
    expect(queryByTestId("ctx-item-paste-at")).not.toBeNull();
    expect(queryByTestId("ctx-item-select-all")).not.toBeNull();
    fireEvent.click(getByTestId("ctx-item-select-all"));
    expect(onContextAction).toHaveBeenCalledWith(
      expect.objectContaining({ actionId: "select-all" }),
    );
  });

  it("ignores F2, Escape, and Space when handled elsewhere or originating from layers panel / editable regions, while keeping canvas focus behavior intact", () => {
    const doc = makeSampleDoc();
    const onSelectIds = vi.fn();
    const onEditingGroupChange = vi.fn();
    const onLayerRename = vi.fn();
    const onLayerEscape = vi.fn();

    const { getByTestId, queryByTestId } = render(
      <div>
        <aside data-testid="unified-layers-panel">
          <div role="tree">
            <div
              role="treeitem"
              tabIndex={0}
              aria-selected="true"
              data-testid="mock-layer-row"
              onKeyDown={(e) => {
                if (e.key === "F2") {
                  e.preventDefault();
                  onLayerRename();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  onLayerEscape();
                }
              }}
            >
              txt-1
            </div>
            <div
              role="treeitem"
              tabIndex={-1}
              aria-selected="false"
              data-testid="mock-layer-row-passive"
            >
              passive
            </div>
          </div>
        </aside>
        <input type="text" data-testid="external-input" />
        <UnifiedStageCanvas
          document={doc}
          selectedIds={["txt-1"]}
          editingGroupId="grp-1"
          width={640}
          height={400}
          viewport={{ zoom: 1, panX: 60, panY: 60 }}
          autoFitOnMount={false}
          showRulers
          onSelectIds={onSelectIds}
          onEditingGroupChange={onEditingGroupChange}
        />
      </div>,
    );

    const layerRow = getByTestId("mock-layer-row");
    layerRow.focus();

    // 1. F2 on focused layer row triggers only layer rename, not canvas inline text editor
    fireEvent.keyDown(layerRow, { key: "F2" });
    expect(onLayerRename).toHaveBeenCalledTimes(1);
    expect(queryByTestId("unified-inline-text-editor")).toBeNull();

    // 2. Escape on focused layer row triggers only layer handler, not canvas group exit
    fireEvent.keyDown(layerRow, { key: "Escape" });
    expect(onLayerEscape).toHaveBeenCalledTimes(1);
    expect(onEditingGroupChange).not.toHaveBeenCalled();

    // 3. Even without preventDefault, events inside layers panel or editable inputs are ignored by canvas
    const passiveRow = getByTestId("mock-layer-row-passive");
    fireEvent.keyDown(passiveRow, { key: "F2" });
    fireEvent.keyDown(passiveRow, { key: "Escape" });
    fireEvent.keyDown(passiveRow, { key: " ", code: "Space" });
    expect(queryByTestId("unified-inline-text-editor")).toBeNull();
    expect(onEditingGroupChange).not.toHaveBeenCalled();
    expect(getByTestId("unified-stage-root").className).not.toContain("panReady");

    const externalInput = getByTestId("external-input");
    fireEvent.keyDown(externalInput, { key: "F2" });
    fireEvent.keyDown(externalInput, { key: "Escape" });
    expect(queryByTestId("unified-inline-text-editor")).toBeNull();
    expect(onEditingGroupChange).not.toHaveBeenCalled();

    // 4. Pre-prevented event on window is ignored by canvas
    const preventedF2 = new KeyboardEvent("keydown", {
      key: "F2",
      bubbles: true,
      cancelable: true,
    });
    preventedF2.preventDefault();
    window.dispatchEvent(preventedF2);
    expect(queryByTestId("unified-inline-text-editor")).toBeNull();

    // 5. Escape during active ruler drag cancels only guide drag and does not also exit group edit
    const rulers = getByTestId("unified-canvas-rulers");
    vi.spyOn(rulers, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 640,
      bottom: 400,
      width: 640,
      height: 400,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
    fireEvent.pointerDown(getByTestId("unified-ruler-horizontal"), {
      button: 0,
      clientX: 120,
      clientY: 10,
      pointerId: 9,
    });
    const rulerEsc = new KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
      cancelable: true,
    });
    window.dispatchEvent(rulerEsc);
    expect(rulerEsc.defaultPrevented).toBe(true);
    expect(onEditingGroupChange).not.toHaveBeenCalled();

    // 6. Canvas focused: Escape exits group edit and calls preventDefault; F2 opens inline text editor
    const stageRoot = getByTestId("unified-stage-root");
    const canvasEsc = new KeyboardEvent("keydown", {
      key: "Escape",
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      stageRoot.dispatchEvent(canvasEsc);
    });
    expect(canvasEsc.defaultPrevented).toBe(true);
    expect(onEditingGroupChange).toHaveBeenCalledWith(null);

    const canvasF2 = new KeyboardEvent("keydown", { key: "F2", bubbles: true, cancelable: true });
    act(() => {
      stageRoot.dispatchEvent(canvasF2);
    });
    expect(canvasF2.defaultPrevented).toBe(true);
    expect(queryByTestId("unified-inline-text-editor")).not.toBeNull();
  });

  it("derives canvas safe-area guide bounds from contentBox hardware feed floor when editing profile is active", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 25.91,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };

    const qlProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 306,
      min_length_dots: 150,
      max_length_dots: 11811,
      margin_dots: 35,
      min_margin_dots: 35,
      max_margin_dots: 1500,
      tape_width_mm: 29,
      cross_min_margin_mm: 1.524,
      media_shape: "continuous",
    };
    const qlCaps = {
      native: true,
      adapter: "brother_ql",
      model: "QL-820NWB",
      fields: {
        margin_mm: { supported: true, adjustable: true, min: 2.963, max: 127 },
      },
      modes: [qlProfile],
    };

    const { getByTestId } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={[]}
        width={640}
        height={400}
        autoFitOnMount={false}
        editingCapabilities={qlCaps}
        editingProfile={qlProfile}
      />,
    );

    const root = getByTestId("unified-stage-root");
    expect(root.getAttribute("data-safe-area-visible")).toBe("true");
    expect(Number(root.getAttribute("data-margin-left"))).toBeCloseTo(2.963, 2);
    expect(Number(root.getAttribute("data-margin-right"))).toBeCloseTo(2.963, 2);
    expect(Number(root.getAttribute("data-margin-top"))).toBeCloseTo(1, 2);
    expect(Number(root.getAttribute("data-margin-bottom"))).toBeCloseTo(1, 2);
    expect(Number(root.getAttribute("data-safe-area-x"))).toBeCloseTo(2.963, 2);
    expect(Number(root.getAttribute("data-safe-area-y"))).toBeCloseTo(1, 2);
    expect(Number(root.getAttribute("data-safe-area-h"))).toBeCloseTo(23.91, 2);
  });
});
