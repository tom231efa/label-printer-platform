import { describe, expect, it } from "vitest";
import {
  constrainEndpointAngle,
  getLineWorldEndpoints,
  lineBoxFromWorldEndpoints,
} from "./line-endpoints.ts";

describe("line-endpoints", () => {
  it("computes world endpoints for horizontal, rotated, and flipped lines", () => {
    const horizontal = getLineWorldEndpoints({
      x_mm: 10,
      y_mm: 8,
      width_mm: 20,
      height_mm: 4,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
    });
    expect(horizontal.start.x_mm).toBeCloseTo(10, 5);
    expect(horizontal.start.y_mm).toBeCloseTo(10, 5);
    expect(horizontal.end.x_mm).toBeCloseTo(30, 5);
    expect(horizontal.end.y_mm).toBeCloseTo(10, 5);

    const vertical = getLineWorldEndpoints({
      x_mm: 10,
      y_mm: 8,
      width_mm: 20,
      height_mm: 4,
      rotation_deg: 90,
      flip_x: false,
      flip_y: false,
    });
    expect(vertical.start.x_mm).toBeCloseTo(20, 5);
    expect(vertical.start.y_mm).toBeCloseTo(0, 5);
    expect(vertical.end.x_mm).toBeCloseTo(20, 5);
    expect(vertical.end.y_mm).toBeCloseTo(20, 5);

    const flipped = getLineWorldEndpoints({
      x_mm: 10,
      y_mm: 8,
      width_mm: 20,
      height_mm: 4,
      rotation_deg: 0,
      flip_x: true,
      flip_y: false,
    });
    expect(flipped.start.x_mm).toBeCloseTo(30, 5);
    expect(flipped.end.x_mm).toBeCloseTo(10, 5);
  });

  it("round-trips arbitrary endpoints into box-center geometry cleanly", () => {
    const start = { x_mm: 6, y_mm: 5 };
    const end = { x_mm: 26, y_mm: 25 };
    const box = lineBoxFromWorldEndpoints(start, end, { stroke_width_mm: 0.6, height_mm: 2 });
    expect(box.rotation_deg).toBeCloseTo(45, 3);
    expect(box.width_mm).toBeCloseTo(Math.hypot(20, 20), 4);
    expect(box.height_mm).toBeGreaterThanOrEqual(2);

    const recovered = getLineWorldEndpoints(box);
    expect(recovered.start.x_mm).toBeCloseTo(start.x_mm, 3);
    expect(recovered.start.y_mm).toBeCloseTo(start.y_mm, 3);
    expect(recovered.end.x_mm).toBeCloseTo(end.x_mm, 3);
    expect(recovered.end.y_mm).toBeCloseTo(end.y_mm, 3);
  });

  it("constrains dragged endpoint angles to 15-degree increments", () => {
    const anchor = { x_mm: 10, y_mm: 10 };
    // Angle near 43 deg -> snaps to 45 deg at same radius
    const raw = {
      x_mm: 10 + 10 * Math.cos((43 * Math.PI) / 180),
      y_mm: 10 + 10 * Math.sin((43 * Math.PI) / 180),
    };
    const constrained = constrainEndpointAngle(anchor, raw, 15);
    const angle =
      (Math.atan2(constrained.y_mm - anchor.y_mm, constrained.x_mm - anchor.x_mm) * 180) / Math.PI;
    expect(angle).toBeCloseTo(45, 4);
    expect(Math.hypot(constrained.x_mm - anchor.x_mm, constrained.y_mm - anchor.y_mm)).toBeCloseTo(
      10,
      4,
    );
  });
});
