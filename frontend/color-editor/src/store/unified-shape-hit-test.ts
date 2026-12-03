import {
  type BoxGeometryMm,
  type CanvasPointMm,
  type CanvasRectMm,
  doesBoxIntersectCircleMm,
  doesBoxIntersectRectMm,
  getRotatedObjectCornersMm,
  type ResolvedCircleMm,
  sampleRotatedEllipsePerimeterMm,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedShapeKind,
} from "../model/index.ts";
import { editorShapes } from "../shared-mono/index.ts";
import { resolveObjectOccupiedGeometryForShapeChecks } from "./unified-object-bounds.ts";
import type { TextSizeMeasureOptions } from "./unified-text-sizing.ts";

export interface EffectiveObjectShapeTarget {
  readonly kind: "box" | UnifiedShapeKind | "line";
  readonly box: BoxGeometryMm;
  readonly isEllipse: boolean;
  readonly isHollowEllipse: boolean;
  readonly hollow: boolean;
  readonly strokeWidthMm: number;
  readonly radiusMm: number;
  readonly radiusYMm: number;
  readonly sides: number;
  readonly star: boolean;
  readonly starRatio: number;
  readonly flipX: boolean;
  readonly flipY: boolean;
}

function toLocalCoords(
  ptX: number,
  ptY: number,
  box: BoxGeometryMm,
): { readonly lx: number; readonly ly: number } {
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const rad = -((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dx = ptX - cx;
  const dy = ptY - cy;
  return { lx: dx * cos - dy * sin, ly: dx * sin + dy * cos };
}

function toWorldPoint(lx: number, ly: number, box: BoxGeometryMm): CanvasPointMm {
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const rad = ((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  return { xMm: cx + lx * cos - ly * sin, yMm: cy + lx * sin + ly * cos };
}

/**
 * Exact shortest Euclidean distance from `(lx, ly)` to the solid ellipse `(x/rx)^2 + (y/ry)^2 <= 1`
 * (0 if inside or on the boundary; Eberly's unique monotonic 1D root when outside).
 */
export function pointToSolidEllipseDistanceMm(
  lx: number,
  ly: number,
  rx: number,
  ry: number,
): number {
  if (rx <= 0 || ry <= 0) return Math.hypot(lx, ly);
  let px = Math.abs(lx);
  let py = Math.abs(ly);
  let a = rx;
  let b = ry;
  if (a < b) {
    [a, b] = [b, a];
    [px, py] = [py, px];
  }
  const norm = (px / a) * (px / a) + (py / b) * (py / b);
  if (norm <= 1) return 0;
  if (Math.abs(a - b) <= 1e-9) {
    return Math.max(0, Math.hypot(px, py) - a);
  }
  if (py <= 1e-12) {
    const a2 = a * a;
    const b2 = b * b;
    const crit = (a2 - b2) / a;
    if (px >= crit) return Math.max(0, px - a);
    const x = (a2 * px) / (a2 - b2);
    const y = b * Math.sqrt(Math.max(0, 1 - (x * x) / a2));
    return Math.hypot(px - x, y);
  }
  const a2 = a * a;
  const b2 = b * b;
  let lo = 0;
  let hi = Math.hypot(a * px, b * py) - b2;
  if (hi < 0) hi = 0;
  for (let i = 0; i < 48; i++) {
    const mid = (lo + hi) * 0.5;
    const tx = (a * px) / (mid + a2);
    const ty = (b * py) / (mid + b2);
    if (tx * tx + ty * ty > 1) lo = mid;
    else hi = mid;
  }
  const t = (lo + hi) * 0.5;
  const qx = (a2 * px) / (t + a2);
  const qy = (b2 * py) / (t + b2);
  return Math.hypot(px - qx, py - qy);
}

/**
 * Exact shortest distance from an interior point `(lx, ly)` to the boundary of ellipse `(rx, ry)`.
 */
function interiorPointToEllipseBoundaryDistanceMm(
  lx: number,
  ly: number,
  rx: number,
  ry: number,
): number {
  const px = Math.abs(lx);
  const py = Math.abs(ly);
  if (Math.abs(rx - ry) <= 1e-9) {
    return Math.max(0, rx - Math.hypot(px, py));
  }
  const distSqAt = (theta: number): number => {
    const dx = rx * Math.cos(theta) - px;
    const dy = ry * Math.sin(theta) - py;
    return dx * dx + dy * dy;
  };
  const steps = 64;
  let bestIdx = 0;
  let bestVal = Number.POSITIVE_INFINITY;
  for (let i = 0; i <= steps; i++) {
    const th = (i / steps) * (Math.PI * 0.5);
    const v = distSqAt(th);
    if (v < bestVal) {
      bestVal = v;
      bestIdx = i;
    }
  }
  const step = (Math.PI * 0.5) / steps;
  let a = Math.max(0, (bestIdx - 1) * step);
  let b = Math.min(Math.PI * 0.5, (bestIdx + 1) * step);
  const invPhi = (Math.sqrt(5) - 1) * 0.5;
  for (let i = 0; i < 32; i++) {
    const c = b - invPhi * (b - a);
    const d = a + invPhi * (b - a);
    if (distSqAt(c) < distSqAt(d)) b = d;
    else a = c;
  }
  return Math.sqrt(Math.max(0, distSqAt((a + b) * 0.5)));
}

function signedDistanceToRoundedRectMm(
  lx: number,
  ly: number,
  hx: number,
  hy: number,
  cr: number,
): number {
  const qx = Math.abs(lx) - (hx - cr);
  const qy = Math.abs(ly) - (hy - cr);
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - cr;
}

function pointToSegmentDistanceMm(
  px: number,
  py: number,
  ax: number,
  ay: number,
  bx: number,
  by: number,
): number {
  const vx = bx - ax;
  const vy = by - ay;
  const lenSq = vx * vx + vy * vy;
  if (lenSq <= 1e-12) return Math.hypot(px - ax, py - ay);
  const u = Math.max(0, Math.min(1, ((px - ax) * vx + (py - ay) * vy) / lenSq));
  return Math.hypot(px - (ax + u * vx), py - (ay + u * vy));
}

function isPointInPolygon(
  px: number,
  py: number,
  verts: ReadonlyArray<{ readonly x: number; readonly y: number }>,
): boolean {
  let inside = false;
  for (let i = 0, j = verts.length - 1; i < verts.length; j = i++) {
    const xi = verts[i]!.x;
    const yi = verts[i]!.y;
    const xj = verts[j]!.x;
    const yj = verts[j]!.y;
    const intersect = yi > py !== yj > py && px < ((xj - xi) * (py - yi)) / (yj - yi) + xi;
    if (intersect) inside = !inside;
  }
  return inside;
}

function localPolygonVerticesMm(
  target: EffectiveObjectShapeTarget,
): ReadonlyArray<{ readonly x: number; readonly y: number }> {
  const sx = target.flipX ? -1 : 1;
  const sy = target.flipY ? -1 : 1;
  return editorShapes
    .polygonVertices(
      0,
      0,
      Math.max(0.05, target.box.width_mm / 2),
      Math.max(0.05, target.box.height_mm / 2),
      target.sides,
      target.star,
      target.starRatio,
    )
    .map((v) => ({ x: v.x * sx, y: v.y * sy }));
}

export function resolveObjectTrueShapeTarget(
  obj: UnifiedObject,
  doc: UnifiedDocument,
  dataContext?: TextSizeMeasureOptions,
): EffectiveObjectShapeTarget {
  const occupied = resolveObjectOccupiedGeometryForShapeChecks(obj, {
    ...(dataContext ?? {}),
    dpi: doc.canvas.dpi,
    colorMode: doc.color_mode,
  });
  const baseDefault: EffectiveObjectShapeTarget = {
    kind: "box",
    box: occupied.boxForRegionCheck,
    isEllipse: false,
    isHollowEllipse: false,
    hollow: false,
    strokeWidthMm: 0,
    radiusMm: 0,
    radiusYMm: 0,
    sides: 5,
    star: false,
    starRatio: 0.5,
    flipX: Boolean(obj.flip_x),
    flipY: Boolean(obj.flip_y),
  };
  if (occupied.hasExpandedEffects) return baseDefault;

  if (obj.type === "shape") {
    const hasFill =
      obj.fill_pattern !== "none" && obj.fill_color !== "none" && obj.fill_color !== "transparent";
    const hasStroke =
      obj.stroke_width_mm > 0 && obj.stroke_color !== "none" && obj.stroke_color !== "transparent";
    const hollow = !hasFill && hasStroke;
    const isEllipse = obj.shape_kind === "ellipse";
    return {
      ...baseDefault,
      kind: obj.shape_kind,
      isEllipse,
      isHollowEllipse: isEllipse && hollow,
      hollow,
      strokeWidthMm: hasStroke ? obj.stroke_width_mm : 0,
      radiusMm: Math.max(0, Number(obj.radius_mm) || 0),
      radiusYMm: Math.max(0, Number(obj.radius_y_mm ?? obj.radius_mm) || 0),
      sides: obj.sides,
      star: obj.star,
      starRatio: obj.star_ratio,
    };
  }

  if (obj.type === "line") {
    return {
      ...baseDefault,
      kind: "line",
      strokeWidthMm: Math.max(0, Number(obj.stroke_width_mm) || 0),
    };
  }

  return baseDefault;
}

export function trueShapeHitsCircleMm(
  target: EffectiveObjectShapeTarget,
  circle: ResolvedCircleMm,
  epsMm: number,
): boolean {
  const rEff = Math.max(0, circle.radiusMm - epsMm);
  if (rEff <= 0) return false;

  if (target.kind === "ellipse") {
    const { lx, ly } = toLocalCoords(circle.cxMm, circle.cyMm, target.box);
    const rx = target.box.width_mm / 2;
    const ry = target.box.height_mm / 2;
    const dOuter = pointToSolidEllipseDistanceMm(lx, ly, rx, ry);
    if (dOuter >= rEff) return false;
    if (!target.hollow) return true;
    const irx = rx - target.strokeWidthMm;
    const iry = ry - target.strokeWidthMm;
    if (irx <= 1e-6 || iry <= 1e-6) return true;
    const normIn = (lx / irx) * (lx / irx) + (ly / iry) * (ly / iry);
    if (normIn >= 1) return true;
    return interiorPointToEllipseBoundaryDistanceMm(lx, ly, irx, iry) < rEff;
  }

  if (target.kind === "rect") {
    const { lx, ly } = toLocalCoords(circle.cxMm, circle.cyMm, target.box);
    const hx = target.box.width_mm / 2;
    const hy = target.box.height_mm / 2;
    const cr = Math.max(0, Math.min(target.radiusMm, target.radiusYMm, hx, hy));
    const dOuter = signedDistanceToRoundedRectMm(lx, ly, hx, hy, cr);
    if (dOuter >= rEff) return false;
    if (!target.hollow) return true;
    const ihx = hx - target.strokeWidthMm;
    const ihy = hy - target.strokeWidthMm;
    if (ihx <= 1e-6 || ihy <= 1e-6) return true;
    const icr = Math.max(0, Math.min(cr - target.strokeWidthMm, ihx, ihy));
    const dInner = signedDistanceToRoundedRectMm(lx, ly, ihx, ihy, icr);
    return dInner > -rEff;
  }

  if (target.kind === "polygon") {
    const { lx, ly } = toLocalCoords(circle.cxMm, circle.cyMm, target.box);
    const verts = localPolygonVerticesMm(target);
    if (verts.length < 3) return doesBoxIntersectCircleMm(target.box, circle, epsMm);
    let minEdge = Number.POSITIVE_INFINITY;
    for (let i = 0; i < verts.length; i++) {
      const a = verts[i]!;
      const b = verts[(i + 1) % verts.length]!;
      const d = pointToSegmentDistanceMm(lx, ly, a.x, a.y, b.x, b.y);
      if (d < minEdge) minEdge = d;
    }
    const inside = isPointInPolygon(lx, ly, verts);
    if (!target.hollow) return inside || minEdge < rEff;
    if (!inside) return minEdge < rEff;
    return minEdge < rEff + target.strokeWidthMm;
  }

  if (target.kind === "line") {
    const { lx, ly } = toLocalCoords(circle.cxMm, circle.cyMm, target.box);
    const hw = target.box.width_mm / 2;
    const d = pointToSegmentDistanceMm(lx, ly, -hw, 0, hw, 0);
    return d < rEff + target.strokeWidthMm / 2;
  }

  return doesBoxIntersectCircleMm(target.box, circle, epsMm);
}

export function trueShapeHitsRectMm(
  target: EffectiveObjectShapeTarget,
  rect: CanvasRectMm,
  epsMm: number,
): boolean {
  if (rect.widthMm <= 0 || rect.heightMm <= 0) return false;
  if (target.isHollowEllipse) {
    return sampleRotatedEllipsePerimeterMm(target.box, 36).some(
      (pt) =>
        pt.xMm > rect.xMm + epsMm &&
        pt.xMm < rect.xMm + rect.widthMm - epsMm &&
        pt.yMm > rect.yMm + epsMm &&
        pt.yMm < rect.yMm + rect.heightMm - epsMm,
    );
  }
  if (target.kind === "ellipse") {
    if (!doesBoxIntersectRectMm(target.box, rect, epsMm)) return false;
    const rx = target.box.width_mm / 2;
    const ry = target.box.height_mm / 2;
    if (rx <= 0 || ry <= 0) return false;
    const ex = target.box.x_mm + rx;
    const ey = target.box.y_mm + ry;
    if (
      ex > rect.xMm + epsMm &&
      ex < rect.xMm + rect.widthMm - epsMm &&
      ey > rect.yMm + epsMm &&
      ey < rect.yMm + rect.heightMm - epsMm
    ) {
      return true;
    }
    const corners: CanvasPointMm[] = [
      { xMm: rect.xMm + epsMm, yMm: rect.yMm + epsMm },
      { xMm: rect.xMm + rect.widthMm - epsMm, yMm: rect.yMm + epsMm },
      { xMm: rect.xMm + rect.widthMm - epsMm, yMm: rect.yMm + rect.heightMm - epsMm },
      { xMm: rect.xMm + epsMm, yMm: rect.yMm + rect.heightMm - epsMm },
    ];
    for (const c of corners) {
      const { lx, ly } = toLocalCoords(c.xMm, c.yMm, target.box);
      if ((lx / rx) * (lx / rx) + (ly / ry) * (ly / ry) < 1) return true;
    }
    return sampleRotatedEllipsePerimeterMm(target.box, 48).some(
      (pt) =>
        pt.xMm > rect.xMm + epsMm &&
        pt.xMm < rect.xMm + rect.widthMm - epsMm &&
        pt.yMm > rect.yMm + epsMm &&
        pt.yMm < rect.yMm + rect.heightMm - epsMm,
    );
  }
  return doesBoxIntersectRectMm(target.box, rect, epsMm);
}

export function sampleTrueShapeOutlinePointsMm(
  target: EffectiveObjectShapeTarget,
): readonly CanvasPointMm[] {
  if (target.isEllipse) {
    return sampleRotatedEllipsePerimeterMm(target.box, 36);
  }
  if (target.kind === "polygon") {
    return localPolygonVerticesMm(target).map((v) => toWorldPoint(v.x, v.y, target.box));
  }
  return getRotatedObjectCornersMm(target.box);
}
