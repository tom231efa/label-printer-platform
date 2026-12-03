/**
 * Single source of truth for object occupied world bounds (Principle 4).
 *
 * Shared by document bounds/overflow validation, media-change cross-axis recentering,
 * auto-length calculation, auto-fit sizing, selection export cropping, and special-media
 * region/shape checks:
 * - Rotated circles and ellipses (`shape_kind === "ellipse"`) use exact analytical extents
 *   rather than 4-corner bounding boxes.
 * - Expandable text/datetime objects include active stroke, shadow, blur, monochrome effects,
 *   flip, and rotation (reusing `precomputedTextExtents` when already evaluated).
 * - All other objects use their rotated box bounds.
 */
import type * as M from "../model/index.ts";
import {
  computeTextOccupiedBoundsMm,
  type TextOccupiedExtentsMm,
} from "./unified-text-effects-bounds.ts";
import type { TextSizeMeasureOptions } from "./unified-text-sizing.ts";

const EFFECT_EXPANSION_EPS_MM = 1e-4;

export interface ObjectOccupiedBoundsMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

export interface ObjectOccupiedAxisExtentMm {
  readonly min: number;
  readonly max: number;
  readonly span: number;
}

export interface ObjectOccupiedBoundsOptions extends TextSizeMeasureOptions {
  /** DPI used when measuring text effect expansions (defaults to 300). */
  readonly dpi?: number;
  /** Active document color mode for mono vs color text effects (defaults to `"full_color"`). */
  readonly colorMode?: M.UnifiedColorMode;
  /**
   * Optional precomputed center-relative text occupied extents (e.g. from `computeAutoFitTextLayout`)
   * so callers avoid laying out the same text object twice.
   */
  readonly precomputedTextExtents?: TextOccupiedExtentsMm | null;
}

export type RotatableObjectGeometry = Pick<
  M.UnifiedObject,
  "x_mm" | "y_mm" | "width_mm" | "height_mm"
> & {
  readonly rotation_deg?: number;
  readonly type?: M.UnifiedObjectType;
  readonly shape_kind?: M.UnifiedShapeKind;
  readonly star?: boolean;
  readonly legacy_star_stroke?: boolean;
  readonly stroke_width_mm?: number;
  readonly stroke_color?: string;
};

export interface OccupiedRegionCheckGeometry {
  readonly bounds: ObjectOccupiedBoundsMm;
  /**
   * Geometry box suitable for special-media region/outline checks (`doesBoxIntersectRectMm`,
   * `doesBoxIntersectCircleMm`, `doesBoxCrossSegmentMm`, `getRotatedObjectCornersMm`):
   * when a text/datetime object has outward-expanding stroke/shadow effects, returns an
   * axis-aligned box matching `bounds` (`rotation_deg: 0`); otherwise returns `obj` verbatim
   * so exact rotated rectangles and rotated ellipses are preserved.
   */
  readonly boxForRegionCheck: M.UnifiedObject;
  readonly hasExpandedEffects: boolean;
}

function makeBounds(
  left: number,
  top: number,
  right: number,
  bottom: number,
): ObjectOccupiedBoundsMm {
  return {
    left,
    top,
    right,
    bottom,
    widthMm: Math.max(0, right - left),
    heightMm: Math.max(0, bottom - top),
  };
}

/**
 * Computes the axis-aligned geometric bounding box of a possibly rotated object in mm.
 * Uses the exact analytical extent for rotated circles/ellipses rather than corner boxes.
 */
export function computeRotatedBoxBoundsMm(obj: RotatableObjectGeometry): ObjectOccupiedBoundsMm {
  const angle = ((Number(obj.rotation_deg) || 0) * Math.PI) / 180;
  const legacyStrokePad =
    obj.type === "shape" &&
    obj.shape_kind === "polygon" &&
    obj.star &&
    obj.legacy_star_stroke &&
    typeof obj.stroke_width_mm === "number" &&
    obj.stroke_width_mm > 0 &&
    obj.stroke_color !== "none" &&
    obj.stroke_color !== "transparent"
      ? obj.stroke_width_mm / 2
      : 0;
  const hw = obj.width_mm / 2 + legacyStrokePad;
  const hh = obj.height_mm / 2 + legacyStrokePad;
  const cx = obj.x_mm + obj.width_mm / 2;
  const cy = obj.y_mm + obj.height_mm / 2;
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);

  if (obj.type === "shape" && obj.shape_kind === "ellipse") {
    const rx = Math.hypot(hw * cos, hh * sin);
    const ry = Math.hypot(hw * sin, hh * cos);
    return makeBounds(cx - rx, cy - ry, cx + rx, cy + ry);
  }

  const rx = Math.abs(hw * cos) + Math.abs(hh * sin);
  const ry = Math.abs(hw * sin) + Math.abs(hh * cos);
  return makeBounds(cx - rx, cy - ry, cx + rx, cy + ry);
}

/**
 * Computes the true world-space occupied bounding box (mm) of `obj`, including:
 * - analytical extents for rotated circles/ellipses,
 * - text stroke, shadow, blur, monochrome outline/surround/shadow, flip, and rotation,
 * - rotated box extents for all other object types.
 *
 * Note: `obj` should already have its effective per-record box resolved (e.g. via
 * `resolveEffectiveDocumentLayout`).
 */
export function computeObjectOccupiedBoundsMm(
  obj: M.UnifiedObject,
  options?: ObjectOccupiedBoundsOptions,
): ObjectOccupiedBoundsMm {
  if (obj.type === "text" || obj.type === "datetime") {
    const pre = options?.precomputedTextExtents;
    if (pre) {
      const cx = obj.x_mm + obj.width_mm / 2;
      const cy = obj.y_mm + obj.height_mm / 2;
      return makeBounds(cx - pre.extLeft, cy - pre.extTop, cx + pre.extRight, cy + pre.extBottom);
    }
    const dpi = options?.dpi ?? 300;
    const colorMode = options?.colorMode ?? "full_color";
    const b = computeTextOccupiedBoundsMm(obj, dpi, colorMode, options);
    return makeBounds(b.left, b.top, b.right, b.bottom);
  }
  return computeRotatedBoxBoundsMm(obj);
}

/** Projects an `ObjectOccupiedBoundsMm` onto the horizontal (`"x"`) or vertical (`"y"`) axis. */
export function getObjectOccupiedExtentOnAxisMm(
  bounds: ObjectOccupiedBoundsMm,
  axis: "x" | "y",
): ObjectOccupiedAxisExtentMm {
  if (axis === "x") {
    return { min: bounds.left, max: bounds.right, span: bounds.widthMm };
  }
  return { min: bounds.top, max: bounds.bottom, span: bounds.heightMm };
}

/**
 * Resolves occupied bounds plus a region-check geometry proxy for special-media checks
 * (die-cut outlines, transparent laminate zones, holes, fold lines).
 */
export function resolveObjectOccupiedGeometryForShapeChecks(
  obj: M.UnifiedObject,
  options?: ObjectOccupiedBoundsOptions,
): OccupiedRegionCheckGeometry {
  const bounds = computeObjectOccupiedBoundsMm(obj, options);
  if (obj.type !== "text" && obj.type !== "datetime") {
    return { bounds, boxForRegionCheck: obj, hasExpandedEffects: false };
  }
  const base = computeRotatedBoxBoundsMm(obj);
  const hasExpandedEffects =
    bounds.left < base.left - EFFECT_EXPANSION_EPS_MM ||
    bounds.top < base.top - EFFECT_EXPANSION_EPS_MM ||
    bounds.right > base.right + EFFECT_EXPANSION_EPS_MM ||
    bounds.bottom > base.bottom + EFFECT_EXPANSION_EPS_MM;
  if (!hasExpandedEffects) {
    return { bounds, boxForRegionCheck: obj, hasExpandedEffects: false };
  }
  return {
    bounds,
    boxForRegionCheck: {
      ...obj,
      x_mm: bounds.left,
      y_mm: bounds.top,
      width_mm: bounds.widthMm,
      height_mm: bounds.heightMm,
      rotation_deg: 0,
    },
    hasExpandedEffects: true,
  };
}
