/**
 * Pure `(feed, cross)` <-> canvas coordinate mapping, contract shape geometry resolution,
 * and exact rotated-box / circle / rect / segment hit-testing helpers.
 *
 * Pure module (no React or canvas library dependencies); re-exported from `./label-shape.ts`
 * and `./index.ts`.
 */

import type {
  FolderTabSpec,
  FoldLineStyle,
  KeepoutEnforcement,
  KeepoutZone,
  KeepoutZoneKind,
  LabelShape,
  LabelShapeKind,
  ManualCutLinesSpec,
  ShapeAxis,
  ShapeEdge,
  ShapeRect,
} from "./label-shape.ts";

export interface ShapeCanvasContext {
  readonly widthMm: number;
  readonly heightMm: number;
  readonly orientation: "landscape" | "portrait";
  readonly uprightBitmap?: boolean;
  /** Optional clockwise rotation of the canvas view in degrees (default `0`). */
  readonly rotationDeg?: number;
  /** True when horizontal mirror display is active (`x -> widthMm - x`). */
  readonly mirrorOutput?: boolean;
}

export interface CanvasPointMm {
  readonly xMm: number;
  readonly yMm: number;
}

export interface CanvasRectMm {
  readonly xMm: number;
  readonly yMm: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

export interface ResolvedCircleMm {
  readonly cxMm: number;
  readonly cyMm: number;
  readonly radiusMm: number;
}

export type CanvasEdgeSide = "top" | "bottom" | "left" | "right";

export type ResolvedOutlineGeometry =
  | {
      readonly kind: "round";
      readonly cxMm: number;
      readonly cyMm: number;
      readonly radiusMm: number;
    }
  | {
      readonly kind: "oval";
      readonly cxMm: number;
      readonly cyMm: number;
      readonly rxMm: number;
      readonly ryMm: number;
    }
  | ({
      readonly kind: "rounded_rect";
      readonly cornerRadiusMm: number;
      readonly explicitCornerRadius: boolean;
    } & CanvasRectMm)
  | ({ readonly kind: "rect" } & CanvasRectMm);

export interface ResolvedTailRectMm extends CanvasRectMm {
  readonly side: "leading" | "trailing";
  readonly lengthMm: number;
}

export interface ResolvedFoldLineMm {
  readonly x1Mm: number;
  readonly y1Mm: number;
  readonly x2Mm: number;
  readonly y2Mm: number;
  readonly style: FoldLineStyle;
  readonly invertBackPanel: boolean;
  readonly positionAxis: ShapeAxis;
  readonly positionMm: number;
  readonly backPanelRectMm: CanvasRectMm;
}

export interface ResolvedKeepoutZoneMm {
  readonly kind: KeepoutZoneKind;
  readonly enforcement: KeepoutEnforcement;
  readonly geometry:
    | ({ readonly kind: "rect"; readonly cornerRadiusMm: number } & CanvasRectMm)
    | ({ readonly kind: "circle" } & ResolvedCircleMm);
}

export interface ResolvedLaminateZoneMm {
  readonly rect: CanvasRectMm;
  readonly outsidePrintable: boolean;
}

export interface ResolvedFolderTabMm {
  readonly edge: ShapeEdge;
  readonly canvasSide: CanvasEdgeSide;
  readonly rect: CanvasRectMm;
  readonly cornerRadiusMm: number;
}

export interface ResolvedMultiColumnMm {
  readonly columns: number;
  readonly crossGapMm: number;
  readonly columnCrossWidthMm: number;
  readonly columnRectsMm: readonly CanvasRectMm[];
  readonly gapRectsMm: readonly CanvasRectMm[];
}

export interface ResolvedLabelShapeGeometry {
  readonly kind: LabelShapeKind;
  readonly outline: ResolvedOutlineGeometry;
  readonly centerHole: ResolvedCircleMm | null;
  readonly tails: readonly ResolvedTailRectMm[];
  readonly folds: readonly ResolvedFoldLineMm[];
  readonly keepoutZones: readonly ResolvedKeepoutZoneMm[];
  readonly laminateZone: ResolvedLaminateZoneMm | null;
  readonly tab: ResolvedFolderTabMm | null;
  readonly manualCutLinesSpec: ManualCutLinesSpec | null;
  readonly manualCutSafeInsetRectMm: CanvasRectMm | null;
  readonly multiColumn: ResolvedMultiColumnMm | null;
  readonly tubeFoldEdges: boolean;
}

export interface BoxGeometryMm {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly rotation_deg?: number;
}

const isPos = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v) && v > 0;

export function resolveEffectiveKeepoutEnforcement(zone: KeepoutZone): KeepoutEnforcement {
  if (zone.enforcement === "mask" || zone.enforcement === "warn") return zone.enforcement;
  return zone.kind === "no_print" || zone.kind === "cutout" ? "mask" : "warn";
}

export function getShapeSpansMm(ctx: ShapeCanvasContext): {
  readonly feedSpanMm: number;
  readonly crossSpanMm: number;
} {
  return ctx.uprightBitmap || ctx.orientation === "portrait"
    ? { feedSpanMm: ctx.heightMm, crossSpanMm: ctx.widthMm }
    : { feedSpanMm: ctx.widthMm, crossSpanMm: ctx.heightMm };
}

function rotatePointAround(
  xMm: number,
  yMm: number,
  cxMm: number,
  cyMm: number,
  deg: number,
): CanvasPointMm {
  if (!deg || Math.abs(deg % 360) < 1e-9) return { xMm, yMm };
  const rad = (deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dx = xMm - cxMm;
  const dy = yMm - cyMm;
  return { xMm: cxMm + dx * cos - dy * sin, yMm: cyMm + dx * sin + dy * cos };
}

/** Maps canonical printable `(feed, cross)` (mm) to canvas `(x, y)` (mm). */
export function mapShapePointToCanvas(
  feedMm: number,
  crossMm: number,
  ctx: ShapeCanvasContext,
): CanvasPointMm {
  let xMm = ctx.uprightBitmap
    ? crossMm
    : ctx.orientation === "portrait"
      ? ctx.widthMm - crossMm
      : feedMm;
  let yMm = ctx.uprightBitmap || ctx.orientation === "portrait" ? feedMm : crossMm;
  if (ctx.rotationDeg) {
    const rot = rotatePointAround(xMm, yMm, ctx.widthMm / 2, ctx.heightMm / 2, ctx.rotationDeg);
    xMm = rot.xMm;
    yMm = rot.yMm;
  }
  if (ctx.mirrorOutput) xMm = ctx.widthMm - xMm;
  return { xMm, yMm };
}

/** Exact inverse of `mapShapePointToCanvas`: maps canvas `(x, y)` (mm) back to `(feed, cross)` (mm). */
export function mapCanvasPointToShape(
  xInputMm: number,
  yInputMm: number,
  ctx: ShapeCanvasContext,
): { readonly feedMm: number; readonly crossMm: number } {
  let xMm = ctx.mirrorOutput ? ctx.widthMm - xInputMm : xInputMm;
  let yMm = yInputMm;
  if (ctx.rotationDeg) {
    const rot = rotatePointAround(xMm, yMm, ctx.widthMm / 2, ctx.heightMm / 2, -ctx.rotationDeg);
    xMm = rot.xMm;
    yMm = rot.yMm;
  }
  if (ctx.uprightBitmap) return { feedMm: yMm, crossMm: xMm };
  if (ctx.orientation === "portrait") return { feedMm: yMm, crossMm: ctx.widthMm - xMm };
  return { feedMm: xMm, crossMm: yMm };
}

/** Maps a canonical `ShapeRect` `[f0, f1] x [c0, c1]` to its canvas rect `(x, y, w, h)` in mm. */
export function mapShapeRectToCanvas(rect: ShapeRect, ctx: ShapeCanvasContext): CanvasRectMm {
  const { feedSpanMm, crossSpanMm } = getShapeSpansMm(ctx);
  const f0 = rect.feed_start_mm ?? 0;
  const f1 = rect.feed_end_mm ?? feedSpanMm;
  const c0 = rect.cross_start_mm ?? 0;
  const c1 = rect.cross_end_mm ?? crossSpanMm;
  const pts = [
    mapShapePointToCanvas(f0, c0, ctx),
    mapShapePointToCanvas(f1, c0, ctx),
    mapShapePointToCanvas(f0, c1, ctx),
    mapShapePointToCanvas(f1, c1, ctx),
  ];
  const minX = Math.min(...pts.map((p) => p.xMm));
  const maxX = Math.max(...pts.map((p) => p.xMm));
  const minY = Math.min(...pts.map((p) => p.yMm));
  const maxY = Math.max(...pts.map((p) => p.yMm));
  return {
    xMm: minX,
    yMm: minY,
    widthMm: Math.max(0, maxX - minX),
    heightMm: Math.max(0, maxY - minY),
  };
}

function mapShapeEdgeToCanvasSide(edge: ShapeEdge, ctx: ShapeCanvasContext): CanvasEdgeSide {
  const { feedSpanMm, crossSpanMm } = getShapeSpansMm(ctx);
  const mid =
    edge === "feed_start"
      ? mapShapePointToCanvas(0, crossSpanMm / 2, ctx)
      : edge === "feed_end"
        ? mapShapePointToCanvas(feedSpanMm, crossSpanMm / 2, ctx)
        : edge === "cross_start"
          ? mapShapePointToCanvas(feedSpanMm / 2, 0, ctx)
          : mapShapePointToCanvas(feedSpanMm / 2, crossSpanMm, ctx);
  const dx = mid.xMm - ctx.widthMm / 2;
  const dy = mid.yMm - ctx.heightMm / 2;
  if (Math.abs(dx) / Math.max(1e-6, ctx.widthMm) >= Math.abs(dy) / Math.max(1e-6, ctx.heightMm)) {
    return dx < 0 ? "left" : "right";
  }
  return dy < 0 ? "top" : "bottom";
}

function resolveTabGeometry(
  tab: FolderTabSpec,
  ctx: ShapeCanvasContext,
): ResolvedFolderTabMm | null {
  const { feedSpanMm, crossSpanMm } = getShapeSpansMm(ctx);
  const alongFeed = tab.edge === "cross_start" || tab.edge === "cross_end";
  const edgeSpan = alongFeed ? feedSpanMm : crossSpanMm;
  const perpSpan = alongFeed ? crossSpanMm : feedSpanMm;
  const span = Math.min(edgeSpan, tab.span_mm ?? edgeSpan);
  const depth = tab.depth_mm ?? Math.min(6, Math.max(2, perpSpan * 0.25));
  if (span <= 0 || depth <= 0) return null;
  const start = Math.max(0, Math.min(edgeSpan - span, tab.offset_mm ?? (edgeSpan - span) / 2));
  const end = start + span;
  const shapeRect: ShapeRect =
    tab.edge === "cross_start"
      ? { feed_start_mm: start, feed_end_mm: end, cross_start_mm: -depth, cross_end_mm: 0 }
      : tab.edge === "cross_end"
        ? {
            feed_start_mm: start,
            feed_end_mm: end,
            cross_start_mm: crossSpanMm,
            cross_end_mm: crossSpanMm + depth,
          }
        : tab.edge === "feed_start"
          ? { feed_start_mm: -depth, feed_end_mm: 0, cross_start_mm: start, cross_end_mm: end }
          : {
              feed_start_mm: feedSpanMm,
              feed_end_mm: feedSpanMm + depth,
              cross_start_mm: start,
              cross_end_mm: end,
            };
  return {
    edge: tab.edge,
    canvasSide: mapShapeEdgeToCanvasSide(tab.edge, ctx),
    rect: mapShapeRectToCanvas(shapeRect, ctx),
    cornerRadiusMm: Math.min(tab.corner_radius_mm ?? 0, span / 2, depth),
  };
}

/** Resolves all contract primitives of a `LabelShape` into canvas-mm geometry. */
export function resolveLabelShapeCanvasGeometry(
  shape: LabelShape,
  ctx: ShapeCanvasContext,
): ResolvedLabelShapeGeometry {
  const { feedSpanMm, crossSpanMm } = getShapeSpansMm(ctx);
  const minSpan = Math.min(ctx.widthMm, ctx.heightMm);

  const outline: ResolvedOutlineGeometry =
    shape.kind === "round"
      ? { kind: "round", cxMm: ctx.widthMm / 2, cyMm: ctx.heightMm / 2, radiusMm: minSpan / 2 }
      : shape.kind === "oval"
        ? {
            kind: "oval",
            cxMm: ctx.widthMm / 2,
            cyMm: ctx.heightMm / 2,
            rxMm: ctx.widthMm / 2,
            ryMm: ctx.heightMm / 2,
          }
        : isPos(shape.corner_radius_mm)
          ? {
              kind: "rounded_rect",
              xMm: 0,
              yMm: 0,
              widthMm: ctx.widthMm,
              heightMm: ctx.heightMm,
              cornerRadiusMm: Math.min(shape.corner_radius_mm, minSpan / 2),
              explicitCornerRadius: true,
            }
          : shape.kind === "rounded_rectangle"
            ? {
                kind: "rounded_rect",
                xMm: 0,
                yMm: 0,
                widthMm: ctx.widthMm,
                heightMm: ctx.heightMm,
                cornerRadiusMm: Math.min(1.5, minSpan * 0.12),
                explicitCornerRadius: false,
              }
            : { kind: "rect", xMm: 0, yMm: 0, widthMm: ctx.widthMm, heightMm: ctx.heightMm };

  let centerHole: ResolvedCircleMm | null = null;
  if (shape.center_hole && isPos(shape.center_hole.diameter_mm)) {
    const p = mapShapePointToCanvas(
      feedSpanMm / 2 + (shape.center_hole.feed_offset_mm ?? 0),
      crossSpanMm / 2 + (shape.center_hole.cross_offset_mm ?? 0),
      ctx,
    );
    centerHole = { cxMm: p.xMm, cyMm: p.yMm, radiusMm: shape.center_hole.diameter_mm / 2 };
  }

  const tails: ResolvedTailRectMm[] = [];
  if (shape.tails?.leading_mm && shape.tails.leading_mm > 0) {
    const w = shape.tails.leading_width_mm ?? crossSpanMm;
    const c0 = (crossSpanMm - w) / 2;
    tails.push({
      side: "leading",
      lengthMm: shape.tails.leading_mm,
      ...mapShapeRectToCanvas(
        {
          feed_start_mm: -shape.tails.leading_mm,
          feed_end_mm: 0,
          cross_start_mm: c0,
          cross_end_mm: c0 + w,
        },
        ctx,
      ),
    });
  }
  if (shape.tails?.trailing_mm && shape.tails.trailing_mm > 0) {
    const w = shape.tails.trailing_width_mm ?? crossSpanMm;
    const c0 = (crossSpanMm - w) / 2;
    tails.push({
      side: "trailing",
      lengthMm: shape.tails.trailing_mm,
      ...mapShapeRectToCanvas(
        {
          feed_start_mm: feedSpanMm,
          feed_end_mm: feedSpanMm + shape.tails.trailing_mm,
          cross_start_mm: c0,
          cross_end_mm: c0 + w,
        },
        ctx,
      ),
    });
  }

  const folds: ResolvedFoldLineMm[] = [];
  for (const fold of shape.folds ?? []) {
    const span = fold.position_axis === "feed" ? feedSpanMm : crossSpanMm;
    const pos =
      fold.position_mm ??
      (fold.position_ratio !== undefined ? fold.position_ratio * span : Number.NaN);
    if (!Number.isFinite(pos) || pos <= 0 || pos >= span) continue;
    const p1 =
      fold.position_axis === "feed"
        ? mapShapePointToCanvas(pos, 0, ctx)
        : mapShapePointToCanvas(0, pos, ctx);
    const p2 =
      fold.position_axis === "feed"
        ? mapShapePointToCanvas(pos, crossSpanMm, ctx)
        : mapShapePointToCanvas(feedSpanMm, pos, ctx);
    const backPanelRectMm =
      fold.position_axis === "feed"
        ? mapShapeRectToCanvas({ feed_start_mm: pos, feed_end_mm: feedSpanMm }, ctx)
        : mapShapeRectToCanvas({ cross_start_mm: pos, cross_end_mm: crossSpanMm }, ctx);
    folds.push({
      x1Mm: p1.xMm,
      y1Mm: p1.yMm,
      x2Mm: p2.xMm,
      y2Mm: p2.yMm,
      style: fold.style ?? "fold",
      invertBackPanel: Boolean(fold.invert_back_panel),
      positionAxis: fold.position_axis,
      positionMm: pos,
      backPanelRectMm,
    });
  }

  const keepoutZones: ResolvedKeepoutZoneMm[] = [];
  for (const zone of shape.keepout_zones ?? []) {
    const enforcement = resolveEffectiveKeepoutEnforcement(zone);
    if (zone.rect) {
      const m = mapShapeRectToCanvas(zone.rect, ctx);
      if (m.widthMm > 0 && m.heightMm > 0) {
        keepoutZones.push({
          kind: zone.kind,
          enforcement,
          geometry: {
            kind: "rect",
            ...m,
            cornerRadiusMm: Math.min(
              zone.corner_radius_mm ?? 0,
              Math.min(m.widthMm, m.heightMm) / 2,
            ),
          },
        });
      }
    } else if (zone.circle && isPos(zone.circle.diameter_mm)) {
      const p = mapShapePointToCanvas(
        zone.circle.feed_mm ?? feedSpanMm / 2,
        zone.circle.cross_mm ?? crossSpanMm / 2,
        ctx,
      );
      keepoutZones.push({
        kind: zone.kind,
        enforcement,
        geometry: {
          kind: "circle",
          cxMm: p.xMm,
          cyMm: p.yMm,
          radiusMm: zone.circle.diameter_mm / 2,
        },
      });
    }
  }

  const laminateZone: ResolvedLaminateZoneMm | null = shape.laminate_zone
    ? {
        rect: mapShapeRectToCanvas(shape.laminate_zone.region, ctx),
        outsidePrintable: Boolean(shape.laminate_zone.outside_printable),
      }
    : null;

  const manualCutLinesSpec = shape.manual_cut_lines ?? null;
  const insetMm =
    manualCutLinesSpec?.supported && isPos(manualCutLinesSpec.min_edge_inset_mm)
      ? manualCutLinesSpec.min_edge_inset_mm
      : 0;
  const manualCutSafeInsetRectMm: CanvasRectMm | null =
    insetMm > 0 && ctx.widthMm > insetMm * 2 && ctx.heightMm > insetMm * 2
      ? {
          xMm: insetMm,
          yMm: insetMm,
          widthMm: ctx.widthMm - insetMm * 2,
          heightMm: ctx.heightMm - insetMm * 2,
        }
      : null;

  let multiColumn: ResolvedMultiColumnMm | null = null;
  if (shape.multi_column && shape.multi_column.columns >= 2) {
    const cols = Math.trunc(shape.multi_column.columns);
    const gap = Math.max(0, shape.multi_column.cross_gap_mm);
    const colW = (crossSpanMm - (cols - 1) * gap) / cols;
    if (colW > 0) {
      const columnRectsMm: CanvasRectMm[] = [];
      const gapRectsMm: CanvasRectMm[] = [];
      for (let i = 0; i < cols; i += 1) {
        const c0 = i * (colW + gap);
        const c1 = c0 + colW;
        columnRectsMm.push(mapShapeRectToCanvas({ cross_start_mm: c0, cross_end_mm: c1 }, ctx));
        if (i < cols - 1 && gap > 0) {
          gapRectsMm.push(
            mapShapeRectToCanvas({ cross_start_mm: c1, cross_end_mm: c1 + gap }, ctx),
          );
        }
      }
      multiColumn = {
        columns: cols,
        crossGapMm: gap,
        columnCrossWidthMm: colW,
        columnRectsMm,
        gapRectsMm,
      };
    }
  }

  return {
    kind: shape.kind,
    outline,
    centerHole,
    tails,
    folds,
    keepoutZones,
    laminateZone,
    tab: shape.tab ? resolveTabGeometry(shape.tab, ctx) : null,
    manualCutLinesSpec,
    manualCutSafeInsetRectMm,
    multiColumn,
    tubeFoldEdges: shape.kind === "tube",
  };
}

// --- Pure geometry hit/containment helpers for status-issues, preview, and export ---

export function getRotatedObjectCornersMm(box: BoxGeometryMm): readonly CanvasPointMm[] {
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const hw = box.width_mm / 2;
  const hh = box.height_mm / 2;
  const rad = ((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  return [
    { xMm: cx - hw * cos + hh * sin, yMm: cy - hw * sin - hh * cos },
    { xMm: cx + hw * cos + hh * sin, yMm: cy + hw * sin - hh * cos },
    { xMm: cx + hw * cos - hh * sin, yMm: cy + hw * sin + hh * cos },
    { xMm: cx - hw * cos - hh * sin, yMm: cy - hw * sin + hh * cos },
  ];
}

export function sampleRotatedEllipsePerimeterMm(
  box: BoxGeometryMm,
  samples = 16,
): readonly CanvasPointMm[] {
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const rx = box.width_mm / 2;
  const ry = box.height_mm / 2;
  const rad = ((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const pts: CanvasPointMm[] = [];
  for (let i = 0; i < samples; i += 1) {
    const a = (i / samples) * Math.PI * 2;
    const lx = Math.cos(a) * rx;
    const ly = Math.sin(a) * ry;
    pts.push({ xMm: cx + lx * cos - ly * sin, yMm: cy + lx * sin + ly * cos });
  }
  return pts;
}

export function isPointInsideResolvedOutline(
  pt: CanvasPointMm,
  outline: ResolvedOutlineGeometry,
  epsMm = 0.02,
): boolean {
  if (outline.kind === "round") {
    return Math.hypot(pt.xMm - outline.cxMm, pt.yMm - outline.cyMm) <= outline.radiusMm + epsMm;
  }
  if (outline.kind === "oval") {
    const rx = outline.rxMm + epsMm;
    const ry = outline.ryMm + epsMm;
    if (rx <= 0 || ry <= 0) return false;
    const nx = (pt.xMm - outline.cxMm) / rx;
    const ny = (pt.yMm - outline.cyMm) / ry;
    return nx * nx + ny * ny <= 1 + 1e-6;
  }
  const inBox =
    pt.xMm >= outline.xMm - epsMm &&
    pt.xMm <= outline.xMm + outline.widthMm + epsMm &&
    pt.yMm >= outline.yMm - epsMm &&
    pt.yMm <= outline.yMm + outline.heightMm + epsMm;
  if (
    !inBox ||
    outline.kind === "rect" ||
    !outline.explicitCornerRadius ||
    outline.cornerRadiusMm <= 0
  ) {
    return inBox;
  }
  const r = outline.cornerRadiusMm;
  const cx = Math.max(outline.xMm + r, Math.min(outline.xMm + outline.widthMm - r, pt.xMm));
  const cy = Math.max(outline.yMm + r, Math.min(outline.yMm + outline.heightMm - r, pt.yMm));
  return Math.hypot(pt.xMm - cx, pt.yMm - cy) <= r + epsMm;
}

export function doesBoxIntersectCircleMm(
  box: BoxGeometryMm,
  circle: ResolvedCircleMm,
  epsMm = 0.02,
): boolean {
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const rad = -((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dx = circle.cxMm - cx;
  const dy = circle.cyMm - cy;
  const lx = dx * cos - dy * sin;
  const ly = dx * sin + dy * cos;
  const clampedX = Math.max(-box.width_mm / 2, Math.min(box.width_mm / 2, lx));
  const clampedY = Math.max(-box.height_mm / 2, Math.min(box.height_mm / 2, ly));
  return Math.hypot(lx - clampedX, ly - clampedY) < Math.max(0, circle.radiusMm - epsMm);
}

export function doesBoxIntersectRectMm(
  box: BoxGeometryMm,
  rect: CanvasRectMm,
  epsMm = 0.02,
): boolean {
  if (rect.widthMm <= 0 || rect.heightMm <= 0 || box.width_mm <= 0 || box.height_mm <= 0) {
    return false;
  }
  const boxCorners = getRotatedObjectCornersMm(box);
  const rectCorners: CanvasPointMm[] = [
    { xMm: rect.xMm, yMm: rect.yMm },
    { xMm: rect.xMm + rect.widthMm, yMm: rect.yMm },
    { xMm: rect.xMm + rect.widthMm, yMm: rect.yMm + rect.heightMm },
    { xMm: rect.xMm, yMm: rect.yMm + rect.heightMm },
  ];
  const rad = ((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  for (const axis of [
    { xMm: 1, yMm: 0 },
    { xMm: 0, yMm: 1 },
    { xMm: cos, yMm: sin },
    { xMm: -sin, yMm: cos },
  ]) {
    const projA = boxCorners.map((p) => p.xMm * axis.xMm + p.yMm * axis.yMm);
    const projB = rectCorners.map((p) => p.xMm * axis.xMm + p.yMm * axis.yMm);
    if (
      Math.max(...projA) <= Math.min(...projB) + epsMm ||
      Math.max(...projB) <= Math.min(...projA) + epsMm
    ) {
      return false;
    }
  }
  return true;
}

export function doesBoxCrossSegmentMm(
  box: BoxGeometryMm,
  seg: {
    readonly x1Mm: number;
    readonly y1Mm: number;
    readonly x2Mm: number;
    readonly y2Mm: number;
  },
  epsMm = 0.05,
): boolean {
  const dx = seg.x2Mm - seg.x1Mm;
  const dy = seg.y2Mm - seg.y1Mm;
  const len = Math.hypot(dx, dy);
  if (len <= 1e-6) return false;
  const nx = -dy / len;
  const ny = dx / len;
  const tx = dx / len;
  const ty = dy / len;
  const corners = getRotatedObjectCornersMm(box);
  const sides = corners.map((c) => (c.xMm - seg.x1Mm) * nx + (c.yMm - seg.y1Mm) * ny);
  const along = corners.map((c) => (c.xMm - seg.x1Mm) * tx + (c.yMm - seg.y1Mm) * ty);
  return (
    Math.min(...sides) < -epsMm &&
    Math.max(...sides) > epsMm &&
    Math.max(...along) > epsMm &&
    Math.min(...along) < len - epsMm
  );
}
