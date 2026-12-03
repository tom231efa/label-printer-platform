// @vitest-environment happy-dom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { GuideLineSpec } from "../../model/index.ts";
import { type GuideDragPreview, UnifiedRulers } from "./UnifiedRulers.tsx";

const originalGetContext = HTMLCanvasElement.prototype.getContext;

function createMock2dContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  return {
    canvas,
    fillStyle: "#000",
    strokeStyle: "#000",
    lineWidth: 1,
    font: "10px sans-serif",
    textBaseline: "top",
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    clearRect: noop,
    fillRect: noop,
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    stroke: noop,
    fill: noop,
    fillText: noop,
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

describe("UnifiedRulers", () => {
  it("renders unit toggle button and creates guides when dragging out from top/left rulers", () => {
    const onToggleUnit = vi.fn();
    const onCommitGuides = vi.fn();
    const previews: Array<GuideDragPreview | null> = [];

    const { getByTestId } = render(
      <UnifiedRulers
        width={600}
        height={400}
        canvasWidthMm={60}
        canvasHeightMm={30}
        zoom={1}
        panX={60}
        panY={60}
        pxPerMm={4}
        unit="mm"
        guides={[]}
        previewGuide={null}
        onToggleUnit={onToggleUnit}
        onGuidePreviewChange={(p) => previews.push(p)}
        onCommitGuides={onCommitGuides}
      />,
    );

    const root = getByTestId("unified-canvas-rulers");
    vi.spyOn(root, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 600,
      bottom: 400,
      width: 600,
      height: 400,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    const toggle = getByTestId("ruler-unit-toggle");
    expect(toggle.textContent).toBe("mm");
    fireEvent.click(toggle);
    expect(onToggleUnit).toHaveBeenCalledTimes(1);

    // Drag down from top ruler to y = 100px -> (100 - 60) / 4 = 10 mm horizontal (y) guide
    const topRuler = getByTestId("unified-ruler-horizontal");
    fireEvent.pointerDown(topRuler, { button: 0, clientX: 120, clientY: 12, pointerId: 1 });
    fireEvent.pointerMove(window, { clientX: 120, clientY: 100, pointerId: 1 });
    fireEvent.pointerUp(window, { clientX: 120, clientY: 100, pointerId: 1 });

    expect(
      previews.some((p) => p?.axis === "y" && p.inside && Math.abs(p.pos_mm - 10) < 0.01),
    ).toBe(true);
    expect(onCommitGuides).toHaveBeenCalledTimes(1);
    const committed = onCommitGuides.mock.calls[0]?.[0] as GuideLineSpec[];
    expect(committed).toHaveLength(1);
    expect(committed[0]?.axis).toBe("y");
    expect(committed[0]?.pos_mm).toBeCloseTo(10, 2);

    // Drag right from left ruler to x = 140px -> (140 - 60) / 4 = 20 mm vertical (x) guide
    const leftRuler = getByTestId("unified-ruler-vertical");
    fireEvent.pointerDown(leftRuler, { button: 0, clientX: 12, clientY: 100, pointerId: 2 });
    fireEvent.pointerMove(window, { clientX: 140, clientY: 100, pointerId: 2 });
    fireEvent.pointerUp(window, { clientX: 140, clientY: 100, pointerId: 2 });

    expect(onCommitGuides).toHaveBeenCalledTimes(2);
    const committedX = onCommitGuides.mock.calls[1]?.[0] as GuideLineSpec[];
    expect(committedX[0]?.axis).toBe("x");
    expect(committedX[0]?.pos_mm).toBeCloseTo(20, 2);
  });

  it("blocks dragging when guides are locked and displays coordinate badge for active preview", () => {
    const onLocked = vi.fn();
    const onCommitGuides = vi.fn();
    const { getByTestId } = render(
      <UnifiedRulers
        width={600}
        height={400}
        canvasWidthMm={60}
        canvasHeightMm={30}
        zoom={1}
        panX={60}
        panY={60}
        pxPerMm={4}
        unit="in"
        guides={[{ id: "g1", axis: "x", pos_mm: 25.4 }]}
        guidesLocked
        previewGuide={{ id: null, axis: "x", pos_mm: 25.4, inside: true }}
        onLockedGuideAttempt={onLocked}
        onCommitGuides={onCommitGuides}
      />,
    );

    expect(getByTestId("ruler-guide-coord-badge").textContent).toBe("1 in");
    fireEvent.pointerDown(getByTestId("unified-ruler-horizontal"), {
      button: 0,
      clientX: 100,
      clientY: 10,
    });
    expect(onLocked).toHaveBeenCalledTimes(1);
    expect(onCommitGuides).not.toHaveBeenCalled();
  });
});
