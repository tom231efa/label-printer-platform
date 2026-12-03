import { t } from "../i18n/index.ts";
import {
  type CanvasPointMm,
  type CanvasRectMm,
  doesBoxCrossSegmentMm,
  getRotatedObjectCornersMm,
  isCurvedLabelShape,
  isPointInsideResolvedOutline,
  type LabelShape,
  type PageFrameBoxMm,
  type PageFrameMarginsMm,
  parseLabelShape,
  type ResolvedCircleMm,
  type ResolvedLabelShapeGeometry,
  type ResolvedOutlineGeometry,
  resolveLabelShapeCanvasGeometry,
  resolvePageFrameBoxMm,
  supportsContourPageFrame,
  transformBoxForOutputSpace,
  transformPointForOutputSpace,
  type UnifiedDocument,
  type UnifiedObject,
} from "../model/index.ts";
import type { UnifiedSafeAreaBoxMm } from "./unified-media-printable.ts";
import { computeObjectOccupiedBoundsMm } from "./unified-object-bounds.ts";
import {
  type EffectiveObjectShapeTarget,
  resolveObjectTrueShapeTarget,
  sampleTrueShapeOutlinePointsMm,
  trueShapeHitsCircleMm,
  trueShapeHitsRectMm,
} from "./unified-shape-hit-test.ts";
import type { TextSizeMeasureOptions } from "./unified-text-sizing.ts";

export interface ShapeRegionIssue {
  readonly id: string;
  readonly code?: string;
  readonly severity: "error" | "warning";
  readonly source: "document";
  readonly message: string;
  readonly targetObjectId?: string;
}

const OVERFLOW_EPS_MM = 0.01;
const MARGIN_EPS_MM = 0.001;

export interface ShapeAndRegionCheckOptions {
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  /** Safe-area guide margins (mm) used by page-frame placement when available. */
  readonly safeAreaMarginsMm?: PageFrameMarginsMm | null;
  /** Active data-merge/sequence context used to compute effect-expanded text bounds. */
  readonly dataContext?: TextSizeMeasureOptions;
}

function targetHitsCircle(target: EffectiveObjectShapeTarget, circle: ResolvedCircleMm): boolean {
  return trueShapeHitsCircleMm(target, circle, OVERFLOW_EPS_MM);
}

function targetHitsRect(target: EffectiveObjectShapeTarget, rect: CanvasRectMm): boolean {
  return trueShapeHitsRectMm(target, rect, OVERFLOW_EPS_MM);
}

/**
 * Filters `marginOverflowIds` when special-media strip trimming (`laminate_zone` or edge-aligned
 * `no_print` keepout) tightened `safeArea.guide` beyond regular `safeArea.marginGuide`, so objects
 * that only cross a special-media strip are reported once under the specific special-media issue
 * instead of duplicating `margin_overflow`.
 */
export function filterRegularMarginOverflowIds(
  doc: UnifiedDocument,
  marginOverflowIds: ReadonlySet<string>,
  effectiveVisibleObjects: readonly UnifiedObject[],
  safeArea: UnifiedSafeAreaBoxMm,
  toleranceMm: number,
  dataContext?: TextSizeMeasureOptions,
  relaxTrailingFeed?: boolean,
): Set<string> {
  const g = safeArea.guide;
  const mg = safeArea.marginGuide;
  const trimmed =
    Math.abs(g.top - mg.top) > 1e-4 ||
    Math.abs(g.right - mg.right) > 1e-4 ||
    Math.abs(g.bottom - mg.bottom) > 1e-4 ||
    Math.abs(g.left - mg.left) > 1e-4;
  if (!trimmed || marginOverflowIds.size === 0) {
    return new Set(marginOverflowIds);
  }

  const { width_mm: paperW, height_mm: paperH, length_mode, orientation, dpi } = doc.canvas;
  const canRelaxTrailingFeed =
    relaxTrailingFeed !== undefined ? relaxTrailingFeed : length_mode === "auto";
  const portrait = orientation === "portrait";
  const checkRightEnd = !(canRelaxTrailingFeed && !portrait);
  const checkBottomEnd = !(canRelaxTrailingFeed && portrait);
  const hasMarginLeft = mg.left > MARGIN_EPS_MM;
  const hasMarginRight = checkRightEnd && mg.right > MARGIN_EPS_MM;
  const hasMarginTop = mg.top > MARGIN_EPS_MM;
  const hasMarginBottom = checkBottomEnd && mg.bottom > MARGIN_EPS_MM;

  const kept = new Set<string>();
  if (!hasMarginLeft && !hasMarginRight && !hasMarginTop && !hasMarginBottom) return kept;

  const byId = new Map(effectiveVisibleObjects.map((o) => [o.id, o]));
  for (const id of marginOverflowIds) {
    const obj = byId.get(id);
    if (!obj) continue;
    const b = computeObjectOccupiedBoundsMm(obj, {
      ...(dataContext ?? {}),
      dpi,
      colorMode: doc.color_mode,
    });
    const physLeft = doc.mirror_output ? paperW - b.right : b.left;
    const physRight = doc.mirror_output ? paperW - b.left : b.right;
    const outsideX =
      (hasMarginLeft && physLeft < mg.left - toleranceMm) ||
      (hasMarginRight && physRight > paperW - mg.right + toleranceMm);
    const outsideY =
      (hasMarginTop && b.top < mg.top - toleranceMm) ||
      (hasMarginBottom && b.bottom > paperH - mg.bottom + toleranceMm);
    if (outsideX || outsideY) {
      kept.add(id);
    }
  }
  return kept;
}

function columnOutlineGeometry(
  outline: ResolvedOutlineGeometry,
  col: CanvasRectMm,
): ResolvedOutlineGeometry {
  if (outline.kind === "round") {
    return {
      kind: "round",
      cxMm: col.xMm + col.widthMm / 2,
      cyMm: col.yMm + col.heightMm / 2,
      radiusMm: Math.min(col.widthMm, col.heightMm) / 2,
    };
  }
  if (outline.kind === "oval") {
    return {
      kind: "oval",
      cxMm: col.xMm + col.widthMm / 2,
      cyMm: col.yMm + col.heightMm / 2,
      rxMm: col.widthMm / 2,
      ryMm: col.heightMm / 2,
    };
  }
  if (outline.kind === "rounded_rect") {
    return {
      kind: "rounded_rect",
      xMm: col.xMm,
      yMm: col.yMm,
      widthMm: col.widthMm,
      heightMm: col.heightMm,
      cornerRadiusMm: Math.min(outline.cornerRadiusMm, Math.min(col.widthMm, col.heightMm) / 2),
      explicitCornerRadius: outline.explicitCornerRadius,
    };
  }
  return { kind: "rect", ...col };
}

function pointsOutsideShapeOutline(
  pts: readonly CanvasPointMm[],
  geometry: ResolvedLabelShapeGeometry,
): boolean {
  const { outline } = geometry;
  if (outline.kind === "rect") return false;
  if (outline.kind === "rounded_rect" && !outline.explicitCornerRadius) return false;

  if (geometry.multiColumn) {
    for (const col of geometry.multiColumn.columnRectsMm) {
      const inColBox = pts.every(
        (p) =>
          p.xMm >= col.xMm - OVERFLOW_EPS_MM &&
          p.xMm <= col.xMm + col.widthMm + OVERFLOW_EPS_MM &&
          p.yMm >= col.yMm - OVERFLOW_EPS_MM &&
          p.yMm <= col.yMm + col.heightMm + OVERFLOW_EPS_MM,
      );
      if (inColBox) {
        const colOutline = columnOutlineGeometry(outline, col);
        return !pts.every((pt) => isPointInsideResolvedOutline(pt, colOutline, OVERFLOW_EPS_MM));
      }
    }
    return false;
  }

  return !pts.every((pt) => isPointInsideResolvedOutline(pt, outline, OVERFLOW_EPS_MM));
}

function isTargetOutsideShapeOutline(
  target: EffectiveObjectShapeTarget,
  geometry: ResolvedLabelShapeGeometry,
): boolean {
  return pointsOutsideShapeOutline(sampleTrueShapeOutlinePointsMm(target), geometry);
}

function samplePageFramePerimeterMm(box: PageFrameBoxMm): CanvasPointMm[] {
  const pts: CanvasPointMm[] = [];
  if (box.contour === "round" || box.contour === "oval") {
    const cx = box.xMm + box.widthMm / 2;
    const cy = box.yMm + box.heightMm / 2;
    const rx = box.widthMm / 2;
    const ry = box.heightMm / 2;
    const samples = 72;
    for (let i = 0; i < samples; i++) {
      const a = (i / samples) * Math.PI * 2;
      pts.push({ xMm: cx + rx * Math.cos(a), yMm: cy + ry * Math.sin(a) });
    }
    return pts;
  }

  const segs = 16;
  const x0 = box.xMm;
  const y0 = box.yMm;
  const x1 = box.xMm + box.widthMm;
  const y1 = box.yMm + box.heightMm;
  for (let i = 0; i <= segs; i++) {
    const tFrac = i / segs;
    pts.push({ xMm: x0 + (x1 - x0) * tFrac, yMm: y0 });
    pts.push({ xMm: x0 + (x1 - x0) * tFrac, yMm: y1 });
    pts.push({ xMm: x0, yMm: y0 + (y1 - y0) * tFrac });
    pts.push({ xMm: x1, yMm: y0 + (y1 - y0) * tFrac });
  }
  return pts;
}

function pointStrictlyInsideRect(pt: CanvasPointMm, rect: CanvasRectMm): boolean {
  return (
    rect.widthMm > 0 &&
    rect.heightMm > 0 &&
    pt.xMm > rect.xMm + OVERFLOW_EPS_MM &&
    pt.xMm < rect.xMm + rect.widthMm - OVERFLOW_EPS_MM &&
    pt.yMm > rect.yMm + OVERFLOW_EPS_MM &&
    pt.yMm < rect.yMm + rect.heightMm - OVERFLOW_EPS_MM
  );
}

function pointStrictlyInsideCircle(pt: CanvasPointMm, circle: ResolvedCircleMm): boolean {
  const r = Math.max(0, circle.radiusMm - OVERFLOW_EPS_MM);
  return Math.hypot(pt.xMm - circle.cxMm, pt.yMm - circle.cyMm) < r;
}

function collectPageFrameShapeIssues(
  doc: UnifiedDocument,
  effectiveShape: LabelShape | null,
  geometry: ResolvedLabelShapeGeometry | null,
  marginsMm: PageFrameMarginsMm,
  uprightBitmap: boolean,
): ShapeRegionIssue[] {
  const frame = doc.page_frame;
  if (!frame) return [];

  const box = resolvePageFrameBoxMm({
    widthMm: doc.canvas.width_mm,
    heightMm: doc.canvas.height_mm,
    marginsMm,
    labelShape: effectiveShape,
    orientation: doc.canvas.orientation,
    uprightBitmap,
    insetMm: frame.inset_mm,
    frameId: frame.frame_id,
  });
  if (!box) {
    return [
      {
        id: "doc:page_frame_no_feasible_contour",
        code: "page_frame_no_feasible_contour",
        severity: "warning",
        source: "document",
        message: t("issues.doc.pageFrameNoFeasibleContour"),
      },
    ];
  }

  const items: ShapeRegionIssue[] = [];
  const push = (code: string, messageKey: string) => {
    items.push({
      id: `doc:${code}`,
      code,
      severity: "warning",
      source: "document",
      message: t(messageKey),
    });
  };

  const rawPerimeter = samplePageFramePerimeterMm(box);
  const perimeter = doc.mirror_output
    ? rawPerimeter.map((pt) =>
        transformPointForOutputSpace(pt, doc.canvas.width_mm, doc.canvas.height_mm, "flip_x"),
      )
    : rawPerimeter;
  let outlineClipped = false;

  if (geometry) {
    if (pointsOutsideShapeOutline(perimeter, geometry)) {
      outlineClipped = true;
      push("page_frame_outline_overflow", "issues.doc.pageFrameOutlineOverflow");
    }
    const centerHole = geometry.centerHole;
    if (centerHole && perimeter.some((pt) => pointStrictlyInsideCircle(pt, centerHole))) {
      push("page_frame_center_hole_overflow", "issues.doc.pageFrameCenterHoleOverflow");
    }
    let keepoutHit = false;
    for (const zone of geometry.keepoutZones) {
      if (zone.enforcement !== "mask") continue;
      const geom = zone.geometry;
      const hit =
        geom.kind === "rect"
          ? perimeter.some((pt) => pointStrictlyInsideRect(pt, geom))
          : perimeter.some((pt) => pointStrictlyInsideCircle(pt, geom));
      if (hit) {
        keepoutHit = true;
        break;
      }
    }
    if (keepoutHit) {
      push("page_frame_keepout_overflow", "issues.doc.pageFrameKeepoutOverflow");
    }
    const lamZone = geometry.laminateZone;
    if (
      lamZone &&
      !lamZone.outsidePrintable &&
      perimeter.some((pt) => pointStrictlyInsideRect(pt, lamZone.rect))
    ) {
      push("page_frame_laminate_overflow", "issues.doc.pageFrameLaminateOverflow");
    }
    if (
      geometry.multiColumn?.gapRectsMm.some((gap) =>
        perimeter.some((pt) => pointStrictlyInsideRect(pt, gap)),
      )
    ) {
      push("page_frame_gap_overflow", "issues.doc.pageFrameGapOverflow");
    }
  }

  if (
    !outlineClipped &&
    isCurvedLabelShape(effectiveShape) &&
    !supportsContourPageFrame(frame.frame_id)
  ) {
    push("page_frame_shape_unsupported", "issues.doc.pageFrameShapeUnsupported");
  }

  // Also check explicit no_print / legacy transparent laminate guide regions
  if (doc.guide_regions.length > 0) {
    let regLaminateHit = false;
    let regKeepoutHit = false;
    for (const region of doc.guide_regions) {
      if (![region.x_mm, region.y_mm, region.width_mm, region.height_mm].every(Number.isFinite)) {
        continue;
      }
      const isLaminateRegion =
        region.name === "透明覆膜区" || Boolean(region.name?.includes("透明覆膜"));
      const isNonPrintRegion =
        region.no_print === true ||
        region.name === "非打印绕线尾" ||
        (isLaminateRegion && !geometry?.laminateZone);
      if (!isNonPrintRegion) continue;
      const regRect: CanvasRectMm = {
        xMm: region.x_mm,
        yMm: region.y_mm,
        widthMm: region.width_mm,
        heightMm: region.height_mm,
      };
      if (!perimeter.some((pt) => pointStrictlyInsideRect(pt, regRect))) continue;
      if (isLaminateRegion) regLaminateHit = true;
      else regKeepoutHit = true;
    }
    if (regLaminateHit && !items.some((i) => i.code === "page_frame_laminate_overflow")) {
      push("page_frame_laminate_overflow", "issues.doc.pageFrameLaminateOverflow");
    }
    if (regKeepoutHit && !items.some((i) => i.code === "page_frame_keepout_overflow")) {
      push("page_frame_keepout_overflow", "issues.doc.pageFrameKeepoutOverflow");
    }
  }

  return items;
}

/**
 * Evaluates special-media shape outlines, center holes, keepout zones, laminate strips,
 * fold lines, multi-column gaps, guide regions, page-frame contour fit, and manual cut lines.
 * Shared by status-bar issue aggregation and export bounds warnings.
 */
export function collectShapeAndRegionIssues(
  doc: UnifiedDocument,
  visibleObjects: readonly UnifiedObject[],
  paperOverflowIds: ReadonlySet<string>,
  options: ShapeAndRegionCheckOptions = {},
): ShapeRegionIssue[] {
  const items: ShapeRegionIssue[] = [];
  const effectiveShape =
    options.labelShape != null
      ? parseLabelShape(options.labelShape)
      : parseLabelShape(doc.canvas.label_shape);
  const uprightBitmap = Boolean(options.uprightBitmap);
  const geometry = effectiveShape
    ? resolveLabelShapeCanvasGeometry(effectiveShape, {
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        orientation: doc.canvas.orientation,
        uprightBitmap,
      })
    : null;

  const shapeOutlineIds = new Set<string>();
  const centerHoleIds = new Set<string>();
  const keepoutMaskIds = new Set<string>();
  const keepoutWarnIds = new Set<string>();
  const laminateIds = new Set<string>();
  const foldIds = new Set<string>();
  const multiColGapIds = new Set<string>();

  const targets = visibleObjects.map((obj) => {
    const baseTarget = resolveObjectTrueShapeTarget(obj, doc, options.dataContext);
    if (!doc.mirror_output) {
      return { obj, target: baseTarget };
    }
    return {
      obj,
      target: {
        ...baseTarget,
        box: transformBoxForOutputSpace(
          baseTarget.box,
          doc.canvas.width_mm,
          doc.canvas.height_mm,
          "flip_x",
        ),
        flipX: !baseTarget.flipX,
      },
    };
  });

  if (geometry) {
    for (const { obj, target } of targets) {
      if (!paperOverflowIds.has(obj.id) && isTargetOutsideShapeOutline(target, geometry)) {
        shapeOutlineIds.add(obj.id);
      }
      if (geometry.centerHole && targetHitsCircle(target, geometry.centerHole)) {
        centerHoleIds.add(obj.id);
      }
      for (const zone of geometry.keepoutZones) {
        const hit =
          zone.geometry.kind === "rect"
            ? targetHitsRect(target, zone.geometry)
            : targetHitsCircle(target, zone.geometry);
        if (!hit) continue;
        if (zone.enforcement === "mask") {
          keepoutMaskIds.add(obj.id);
        } else {
          keepoutWarnIds.add(obj.id);
        }
      }
      if (
        geometry.laminateZone &&
        !geometry.laminateZone.outsidePrintable &&
        targetHitsRect(target, geometry.laminateZone.rect)
      ) {
        laminateIds.add(obj.id);
      }
      if (
        geometry.folds.length > 0 &&
        geometry.folds.some((fold) => doesBoxCrossSegmentMm(target.box, fold))
      ) {
        foldIds.add(obj.id);
      }
      if (geometry.multiColumn?.gapRectsMm.some((gap) => targetHitsRect(target, gap))) {
        multiColGapIds.add(obj.id);
      }
    }
  }

  // Also enforce no_print guide_regions (and legacy layout transparent laminate / non-print tail regions)
  if (doc.guide_regions.length > 0) {
    for (const region of doc.guide_regions) {
      if (![region.x_mm, region.y_mm, region.width_mm, region.height_mm].every(Number.isFinite)) {
        continue;
      }
      const isLaminateRegion =
        region.name === "透明覆膜区" || Boolean(region.name?.includes("透明覆膜"));
      const isNonPrintRegion =
        region.no_print === true ||
        region.name === "非打印绕线尾" ||
        (isLaminateRegion && !geometry?.laminateZone);
      if (!isNonPrintRegion) continue;
      const regRect: CanvasRectMm = {
        xMm: region.x_mm,
        yMm: region.y_mm,
        widthMm: region.width_mm,
        heightMm: region.height_mm,
      };
      for (const { obj, target } of targets) {
        if (!targetHitsRect(target, regRect)) continue;
        if (isLaminateRegion) {
          laminateIds.add(obj.id);
        } else {
          keepoutMaskIds.add(obj.id);
        }
      }
    }
  }

  const pushWarningsForIds = (code: string, messageKey: string, objectIds: ReadonlySet<string>) => {
    let idx = 0;
    for (const targetObjectId of objectIds) {
      items.push({
        id: idx === 0 ? `doc:${code}` : `doc:${code}:${targetObjectId}`,
        code,
        severity: "warning",
        source: "document",
        message: t(messageKey),
        targetObjectId,
      });
      idx += 1;
    }
  };

  pushWarningsForIds("shape_outline_overflow", "issues.doc.shapeOutlineOverflow", shapeOutlineIds);
  pushWarningsForIds("center_hole_overflow", "issues.doc.centerHoleOverflow", centerHoleIds);
  pushWarningsForIds("keepout_mask_overflow", "issues.doc.keepoutMaskOverflow", keepoutMaskIds);
  pushWarningsForIds("keepout_warn_overlap", "issues.doc.keepoutWarnOverlap", keepoutWarnIds);
  pushWarningsForIds("laminate_zone_overflow", "issues.doc.laminateZoneOverflow", laminateIds);
  pushWarningsForIds("fold_line_cross", "issues.doc.foldLineCross", foldIds);
  pushWarningsForIds(
    "multi_column_gap_overflow",
    "issues.doc.multiColumnGapOverflow",
    multiColGapIds,
  );

  // Page frame outline / unprintable zone / unsupported curved-shape checks
  const frameMargins = options.safeAreaMarginsMm ?? doc.canvas.margins_mm;
  items.push(
    ...collectPageFrameShapeIssues(doc, effectiveShape, geometry, frameMargins, uprightBitmap),
  );

  // Cut lines: warn when outside printable area or violating min_edge_inset_mm
  const safeInset = geometry?.manualCutSafeInsetRectMm;
  const cutLines = doc.canvas.cut_lines ?? [];
  if (cutLines.length > 0) {
    const overflowCutLineIds = new Set<string>();
    const insetCutLineIds = new Set<string>();
    for (const item of cutLines) {
      const cutBox = transformBoxForOutputSpace(
        {
          x_mm: item.x_mm,
          y_mm: item.y_mm,
          width_mm: item.width_mm,
          height_mm: item.height_mm,
          rotation_deg: item.rotation_deg ?? 0,
        },
        doc.canvas.width_mm,
        doc.canvas.height_mm,
        doc.mirror_output ? "flip_x" : "none",
      );
      const corners = getRotatedObjectCornersMm(cutBox);
      const outOfBounds = corners.some(
        (pt) =>
          pt.xMm < -OVERFLOW_EPS_MM ||
          pt.xMm > doc.canvas.width_mm + OVERFLOW_EPS_MM ||
          pt.yMm < -OVERFLOW_EPS_MM ||
          pt.yMm > doc.canvas.height_mm + OVERFLOW_EPS_MM,
      );
      if (outOfBounds) {
        overflowCutLineIds.add(item.id);
        continue;
      }
      if (safeInset) {
        const violatesInset = corners.some(
          (pt) =>
            pt.xMm < safeInset.xMm - OVERFLOW_EPS_MM ||
            pt.xMm > safeInset.xMm + safeInset.widthMm + OVERFLOW_EPS_MM ||
            pt.yMm < safeInset.yMm - OVERFLOW_EPS_MM ||
            pt.yMm > safeInset.yMm + safeInset.heightMm + OVERFLOW_EPS_MM,
        );
        if (violatesInset) {
          insetCutLineIds.add(item.id);
        }
      }
    }
    pushWarningsForIds("cut_line_overflow", "issues.doc.cutLineOverflow", overflowCutLineIds);
    pushWarningsForIds("cut_line_edge_inset", "issues.doc.cutLineEdgeInset", insetCutLineIds);
  }

  return items;
}
