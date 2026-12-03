import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import {
  computeUnifiedBoxSnap,
  computeUnifiedPointSnap,
  computeUnifiedResizeSnap,
  getUnifiedMarginBoxMm,
  type UnifiedSnapContext,
} from "./unified-snapping.ts";

function makeContext(overrides: Partial<UnifiedSnapContext> = {}): UnifiedSnapContext {
  return {
    canvasWidthMm: 60,
    canvasHeightMm: 24,
    marginBox: { xMm: 2, yMm: 2, widthMm: 56, heightMm: 20 },
    customGuides: [
      { id: "gx-1", axis: "x", pos_mm: 18 },
      { id: "gy-1", axis: "y", pos_mm: 11 },
    ],
    otherBoxes: [{ xMm: 35, yMm: 4, widthMm: 10, heightMm: 8 }],
    gridStepMm: 5,
    snapToGrid: true,
    thresholdMm: 1.2,
    ...overrides,
  };
}

describe("unified-snapping", () => {
  it("derives margin box from UnifiedCanvasSpec", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, marginPreset: "small" });
    const box = getUnifiedMarginBoxMm(doc.canvas);
    expect(box).toEqual({ xMm: 1, yMm: 1, widthMm: 58, heightMm: 22 });
  });

  it("snaps to custom guides, margins, canvas edges, objects, and grid", () => {
    // Snap left edge to custom guide x=18 and top edge to custom guide y=11
    const guideSnap = computeUnifiedBoxSnap(
      { xMm: 17.4, yMm: 11.5, widthMm: 8, heightMm: 6 },
      makeContext(),
    );
    expect(guideSnap.snappedXMm).toBeCloseTo(18, 5);
    expect(guideSnap.snappedYMm).toBeCloseTo(11, 5);
    expect(guideSnap.snappedGuideIds).toEqual(["gx-1", "gy-1"]);
    expect(guideSnap.guides.every((g) => g.source === "guide")).toBe(true);

    // Snap left edge to margin x=2 and top edge to canvas edge y=0
    const edgeMarginSnap = computeUnifiedBoxSnap(
      { xMm: 2.4, yMm: 0.4, widthMm: 6, heightMm: 5 },
      makeContext({ snapToGrid: false }),
    );
    expect(edgeMarginSnap.snappedXMm).toBeCloseTo(2, 5);
    expect(edgeMarginSnap.snappedYMm).toBeCloseTo(0, 5);
    expect(edgeMarginSnap.guides.find((g) => g.axis === "x")?.source).toBe("margin");
    expect(edgeMarginSnap.guides.find((g) => g.axis === "y")?.source).toBe("canvas");

    // Snap to grid step (5 mm) when away from guides/edges/objects
    const gridSnap = computeUnifiedBoxSnap(
      { xMm: 9.6, yMm: 14.7, widthMm: 4, heightMm: 4 },
      makeContext({ customGuides: [], otherBoxes: [] }),
    );
    expect(gridSnap.snappedXMm).toBeCloseTo(10, 5);
    expect(gridSnap.snappedYMm).toBeCloseTo(15, 5);
    expect(gridSnap.guides.every((g) => g.source === "grid")).toBe(true);
  });

  it("prefers custom guides over grid on equal distance", () => {
    const res = computeUnifiedBoxSnap(
      { xMm: 19.6, yMm: 9.6, widthMm: 4, heightMm: 4 },
      makeContext({
        customGuides: [{ id: "g20", axis: "x", pos_mm: 20 }],
        otherBoxes: [],
        gridStepMm: 5,
        snapToGrid: true,
      }),
    );
    expect(res.snappedXMm).toBeCloseTo(20, 5);
    expect(res.guides.find((g) => g.axis === "x")?.source).toBe("guide");
    expect(res.snappedGuideIds).toContain("g20");
  });

  it("snaps single points and corner resize deltas against custom guides", () => {
    const pt = computeUnifiedPointSnap({ xMm: 18.5, yMm: 10.6 }, makeContext());
    expect(pt.xMm).toBeCloseTo(18, 5);
    expect(pt.yMm).toBeCloseTo(11, 5);
    expect(pt.snappedGuideIds).toEqual(["gx-1", "gy-1"]);

    const resize = computeUnifiedResizeSnap(
      { xMm: 8, yMm: 4, widthMm: 9.5, heightMm: 6.4 },
      "se",
      0.8,
      0.9,
      [
        { id: "gx-1", axis: "x", pos_mm: 18 },
        { id: "gy-1", axis: "y", pos_mm: 11 },
      ],
      1.2,
    );
    expect(8 + 9.5 + resize.dx).toBeCloseTo(18, 5);
    expect(4 + 6.4 + resize.dy).toBeCloseTo(11, 5);
    expect(resize.snappedGuideIds).toEqual(["gx-1", "gy-1"]);
  });
});
