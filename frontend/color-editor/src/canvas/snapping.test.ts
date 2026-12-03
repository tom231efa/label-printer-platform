import { describe, expect, it } from "vitest";
import { computeSnapForBox, snapRotationDeg } from "./snapping.ts";

const BASE_CONTEXT = {
  canvasWidthMm: 80,
  canvasHeightMm: 50,
  safeArea: { xMm: 2, yMm: 2, widthMm: 76, heightMm: 46 },
  otherBoxes: [{ xMm: 10, yMm: 8, widthMm: 20, heightMm: 10 }],
  thresholdMm: 1.5,
};

describe("canvas snapping", () => {
  it("snaps to canvas center and emits x/y guides", () => {
    // Object 20x10 near center (center should be 40, 25 -> x=30, y=20)
    const res = computeSnapForBox(
      { xMm: 30.8, yMm: 19.2, widthMm: 20, heightMm: 10 },
      BASE_CONTEXT,
    );
    expect(res.snappedXMm).toBeCloseTo(30, 5);
    expect(res.snappedYMm).toBeCloseTo(20, 5);
    expect(res.guides).toHaveLength(2);
    expect(res.guides.some((g) => g.axis === "x" && g.positionMm === 40)).toBe(true);
    expect(res.guides.some((g) => g.axis === "y" && g.positionMm === 25)).toBe(true);
  });

  it("snaps to safe area and sibling object edges", () => {
    // Left edge near safe area x=2, top edge near sibling bottom y=18
    const res = computeSnapForBox({ xMm: 2.6, yMm: 17.5, widthMm: 12, heightMm: 8 }, BASE_CONTEXT);
    expect(res.snappedXMm).toBeCloseTo(2, 5);
    expect(res.snappedYMm).toBeCloseTo(18, 5);
    expect(res.guides.find((g) => g.axis === "x")?.source).toBe("safe_area");
    expect(res.guides.find((g) => g.axis === "y")?.source).toBe("object");
  });

  it("does not snap when outside threshold or disabled", () => {
    const far = computeSnapForBox({ xMm: 47, yMm: 33, widthMm: 8, heightMm: 6 }, BASE_CONTEXT);
    expect(far.snappedXMm).toBe(47);
    expect(far.snappedYMm).toBe(33);
    expect(far.guides).toHaveLength(0);

    const disabled = computeSnapForBox(
      { xMm: 30.5, yMm: 20.5, widthMm: 20, heightMm: 10 },
      { ...BASE_CONTEXT, thresholdMm: 0 },
    );
    expect(disabled.snappedXMm).toBe(30.5);
    expect(disabled.guides).toHaveLength(0);
  });

  it("snaps rotation angles near 15-degree increments", () => {
    expect(snapRotationDeg(43)).toBe(45);
    expect(snapRotationDeg(88)).toBe(90);
    expect(snapRotationDeg(-13)).toBe(-15);
    expect(snapRotationDeg(37)).toBe(37);
  });
});
