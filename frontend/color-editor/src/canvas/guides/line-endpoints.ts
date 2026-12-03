import type { UnifiedLineObject } from "../../model/index.ts";

export interface PointMm {
  readonly x_mm: number;
  readonly y_mm: number;
}

export interface LineEndpointsMm {
  readonly start: PointMm;
  readonly end: PointMm;
}

export interface LineBoxPatch {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly rotation_deg: number;
  readonly flip_x: boolean;
  readonly flip_y: boolean;
}

const MIN_LINE_LENGTH_MM = 0.5;
const MIN_LINE_BOX_HEIGHT_MM = 2;

function normalizeLineRotationDeg(deg: number): number {
  if (!Number.isFinite(deg)) return 0;
  let angle = ((((deg + 180) % 360) + 360) % 360) - 180;
  if (angle <= -180) angle += 360;
  return Number(angle.toFixed(4));
}

/**
 * Computes world-space start and end points (mm) of a `UnifiedLineObject` stored in v1/v3
 * box-center format `(x_mm, y_mm, width_mm, height_mm, rotation_deg, flip_x)`.
 */
export function getLineWorldEndpoints(
  line: Pick<
    UnifiedLineObject,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg" | "flip_x" | "flip_y"
  >,
): LineEndpointsMm {
  const cx = line.x_mm + line.width_mm / 2;
  const cy = line.y_mm + line.height_mm / 2;
  const halfLen = line.width_mm / 2;
  const rad = (line.rotation_deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dir = line.flip_x ? -1 : 1;

  return {
    start: {
      x_mm: cx - dir * halfLen * cos,
      y_mm: cy - dir * halfLen * sin,
    },
    end: {
      x_mm: cx + dir * halfLen * cos,
      y_mm: cy + dir * halfLen * sin,
    },
  };
}

/**
 * Converts world-space `(start, end)` endpoints back into the canonical v3 box-center
 * geometry so pixel-exact v1 rendering is preserved when users drag line endpoints.
 */
export function lineBoxFromWorldEndpoints(
  start: PointMm,
  end: PointMm,
  baseLine: Pick<UnifiedLineObject, "stroke_width_mm" | "height_mm">,
): LineBoxPatch {
  const dx = end.x_mm - start.x_mm;
  const dy = end.y_mm - start.y_mm;
  const dist = Math.hypot(dx, dy);
  const widthMm = Math.max(MIN_LINE_LENGTH_MM, dist);
  const heightMm = Math.max(
    MIN_LINE_BOX_HEIGHT_MM,
    baseLine.height_mm,
    baseLine.stroke_width_mm * 2,
  );
  const cx = (start.x_mm + end.x_mm) / 2;
  const cy = (start.y_mm + end.y_mm) / 2;
  const rotationDeg =
    dist > 1e-6 ? normalizeLineRotationDeg((Math.atan2(dy, dx) * 180) / Math.PI) : 0;

  return {
    x_mm: cx - widthMm / 2,
    y_mm: cy - heightMm / 2,
    width_mm: widthMm,
    height_mm: heightMm,
    rotation_deg: rotationDeg,
    flip_x: false,
    flip_y: false,
  };
}

/** Constrains a dragged endpoint relative to the opposite anchor to discrete angular increments. */
export function constrainEndpointAngle(anchor: PointMm, target: PointMm, stepDeg = 15): PointMm {
  const dx = target.x_mm - anchor.x_mm;
  const dy = target.y_mm - anchor.y_mm;
  const dist = Math.hypot(dx, dy);
  if (dist < 1e-6 || stepDeg <= 0) return target;
  const rawDeg = (Math.atan2(dy, dx) * 180) / Math.PI;
  const snappedDeg = Math.round(rawDeg / stepDeg) * stepDeg;
  const rad = (snappedDeg * Math.PI) / 180;
  return {
    x_mm: anchor.x_mm + Math.cos(rad) * dist,
    y_mm: anchor.y_mm + Math.sin(rad) * dist,
  };
}
