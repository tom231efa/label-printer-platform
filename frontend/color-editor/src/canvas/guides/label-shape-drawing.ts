/**
 * Pure Canvas 2D drawing routines for all 15 `LabelShapeKind` variants, every contract
 * shape element (outline, center_hole, tails, folds, keepout_zones, laminate_zone, tab,
 * multi_column, tube creases, manual_cut_lines safe inset), and user-defined manual cut lines.
 */

import type {
  CanvasRectMm,
  KeepoutZoneKind,
  ManualCutLineItem,
  ResolvedLabelShapeGeometry,
} from "../../model/index.ts";
import type { OverlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import { mmToStagePx } from "../coordinates.ts";
import {
  drawClippedDiagonalHatch,
  drawManualCutLines,
  traceFolderTabPath,
  traceRoundedRectSubpath,
} from "./label-shape-paths.ts";

export { traceRoundedRectSubpath } from "./label-shape-paths.ts";

export interface LabelShapeGuideLabels {
  readonly centerNoPrint: string;
  readonly noPrint: string;
  readonly cutout: string;
  readonly rfidInlay: string;
  readonly expiringOverlay: string;
  readonly clasp: string;
  readonly sensorMark: string;
  readonly laminateZone: string;
  readonly nonPrintTail: string;
  readonly foldLine: string;
  readonly perforation: string;
  readonly invertBack: string;
  readonly tab: string;
  readonly cutLine: string;
}

export interface DrawLabelShapeOverlayOptions {
  readonly ctx: CanvasRenderingContext2D;
  readonly geometry: ResolvedLabelShapeGeometry | null;
  readonly canvasWidthMm: number;
  readonly canvasHeightMm: number;
  readonly orientation: "landscape" | "portrait";
  readonly uprightBitmap?: boolean;
  readonly pxPerMm: number;
  readonly invZoom: number;
  readonly palette: OverlayPalette;
  readonly darkSurface: boolean;
  readonly cutLines?: readonly ManualCutLineItem[];
  readonly mirrorOutput?: boolean;
  readonly labels: LabelShapeGuideLabels;
}

interface ShapeColorTheme {
  readonly maskFill: string;
  readonly maskHatch: string;
  readonly outlineStroke: string;
  readonly tailFill: string;
  readonly tailStroke: string;
  readonly tailHatch: string;
  readonly tailText: string;
  readonly tabFill: string;
  readonly tabStroke: string;
  readonly tabText: string;
  readonly keepoutMaskFill: string;
  readonly keepoutMaskHatch: string;
  readonly keepoutMaskStroke: string;
  readonly keepoutMaskText: string;
  readonly keepoutWarnFill: string;
  readonly keepoutWarnStroke: string;
  readonly keepoutWarnText: string;
  readonly laminateFill: string;
  readonly laminateSheen: string;
  readonly laminateStroke: string;
  readonly laminateText: string;
  readonly foldStroke: string;
  readonly foldText: string;
  readonly perfStroke: string;
  readonly perfText: string;
  readonly tubeCreaseStroke: string;
  readonly cutInsetStroke: string;
  readonly cutLineStroke: string;
}

function getShapeColorTheme(palette: OverlayPalette, darkSurface: boolean): ShapeColorTheme {
  if (darkSurface) {
    return {
      maskFill: "rgba(255, 255, 255, 0.11)",
      maskHatch: "rgba(255, 255, 255, 0.16)",
      outlineStroke: palette.marginStroke,
      tailFill: "rgba(203, 213, 225, 0.14)",
      tailStroke: "rgba(203, 213, 225, 0.65)",
      tailHatch: "rgba(203, 213, 225, 0.18)",
      tailText: "rgba(241, 245, 249, 0.88)",
      tabFill: "rgba(255, 255, 255, 0.08)",
      tabStroke: "rgba(226, 232, 240, 0.62)",
      tabText: "rgba(241, 245, 249, 0.85)",
      keepoutMaskFill: "rgba(251, 191, 36, 0.16)",
      keepoutMaskHatch: "rgba(251, 191, 36, 0.24)",
      keepoutMaskStroke: "rgba(251, 191, 36, 0.86)",
      keepoutMaskText: "#fde68a",
      keepoutWarnFill: "rgba(252, 211, 77, 0.12)",
      keepoutWarnStroke: "rgba(252, 211, 77, 0.82)",
      keepoutWarnText: "#fef08a",
      laminateFill: "rgba(56, 189, 248, 0.14)",
      laminateSheen: "rgba(186, 230, 253, 0.24)",
      laminateStroke: "rgba(125, 211, 252, 0.85)",
      laminateText: "#bae6fd",
      foldStroke: "#7dd3fc",
      foldText: "#bae6fd",
      perfStroke: "rgba(226, 232, 240, 0.78)",
      perfText: "rgba(241, 245, 249, 0.85)",
      tubeCreaseStroke: "rgba(186, 230, 253, 0.55)",
      cutInsetStroke: "rgba(74, 222, 128, 0.52)",
      cutLineStroke: "#4ade80",
    };
  }
  return {
    maskFill: "rgba(15, 23, 42, 0.075)",
    maskHatch: "rgba(15, 23, 42, 0.10)",
    outlineStroke: palette.marginStroke,
    tailFill: "rgba(100, 116, 139, 0.09)",
    tailStroke: "rgba(71, 85, 105, 0.62)",
    tailHatch: "rgba(71, 85, 105, 0.14)",
    tailText: "#475569",
    tabFill: "rgba(248, 250, 252, 0.88)",
    tabStroke: "rgba(15, 23, 42, 0.42)",
    tabText: "#475569",
    keepoutMaskFill: "rgba(180, 83, 9, 0.10)",
    keepoutMaskHatch: "rgba(180, 83, 9, 0.16)",
    keepoutMaskStroke: "rgba(180, 83, 9, 0.72)",
    keepoutMaskText: "#92400e",
    keepoutWarnFill: "rgba(138, 83, 0, 0.08)",
    keepoutWarnStroke: "rgba(138, 83, 0, 0.72)",
    keepoutWarnText: "#8a5300",
    laminateFill: "rgba(14, 165, 233, 0.10)",
    laminateSheen: "rgba(14, 165, 233, 0.18)",
    laminateStroke: "rgba(2, 132, 199, 0.72)",
    laminateText: "#0369a1",
    foldStroke: "#0f6cbd",
    foldText: "#0f6cbd",
    perfStroke: "#616161",
    perfText: "#4b5563",
    tubeCreaseStroke: "rgba(15, 108, 189, 0.45)",
    cutInsetStroke: "rgba(16, 124, 16, 0.45)",
    cutLineStroke: "#107c10",
  };
}

const px = (mm: number, pxPerMm: number): number => mmToStagePx(mm, pxPerMm);
const rectToPx = (r: CanvasRectMm, pxPerMm: number) => ({
  x: px(r.xMm, pxPerMm),
  y: px(r.yMm, pxPerMm),
  w: px(r.widthMm, pxPerMm),
  h: px(r.heightMm, pxPerMm),
});

function drawCenteredLabel(
  ctx: CanvasRenderingContext2D,
  text: string,
  cx: number,
  cy: number,
  maxW: number,
  maxH: number,
  invZoom: number,
  color: string,
  fontPx = 9,
): void {
  if (!text || maxW < 18 * invZoom || maxH < 10 * invZoom) return;
  ctx.save();
  ctx.fillStyle = color;
  ctx.font = `${fontPx * invZoom}px sans-serif`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(text, cx, cy);
  ctx.restore();
}

function keepoutLabel(kind: KeepoutZoneKind, labels: LabelShapeGuideLabels): string {
  switch (kind) {
    case "no_print":
      return labels.noPrint;
    case "cutout":
      return labels.cutout;
    case "rfid_inlay":
      return labels.rfidInlay;
    case "expiring_overlay":
      return labels.expiringOverlay;
    case "clasp":
      return labels.clasp;
    case "sensor_mark":
      return labels.sensorMark;
  }
}

function drawSingleOutlineInRect(
  ctx: CanvasRenderingContext2D,
  outline: ResolvedLabelShapeGeometry["outline"],
  rect: { readonly x: number; readonly y: number; readonly w: number; readonly h: number },
  pxPerMm: number,
  invZoom: number,
  theme: ShapeColorTheme,
  strokeRectIfPlain: boolean,
): void {
  const cx = rect.x + rect.w / 2;
  const cy = rect.y + rect.h / 2;
  const dash = [4 * invZoom, 3 * invZoom];

  if (outline.kind === "round") {
    const r = Math.min(rect.w, rect.h) / 2;
    ctx.fillStyle = theme.maskFill;
    ctx.beginPath();
    ctx.rect(rect.x, rect.y, rect.w, rect.h);
    ctx.arc(cx, cy, r, 0, Math.PI * 2, true);
    ctx.fill("evenodd");
    ctx.setLineDash(dash);
    ctx.strokeStyle = theme.outlineStroke;
    ctx.lineWidth = invZoom;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.stroke();
    return;
  }

  if (outline.kind === "oval") {
    const rx = rect.w / 2;
    const ry = rect.h / 2;
    ctx.fillStyle = theme.maskFill;
    ctx.beginPath();
    ctx.rect(rect.x, rect.y, rect.w, rect.h);
    ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2, true);
    ctx.fill("evenodd");
    ctx.setLineDash(dash);
    ctx.strokeStyle = theme.outlineStroke;
    ctx.lineWidth = invZoom;
    ctx.beginPath();
    ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2);
    ctx.stroke();
    return;
  }

  if (outline.kind === "rounded_rect") {
    const r = Math.min(px(outline.cornerRadiusMm, pxPerMm), rect.w / 2, rect.h / 2);
    ctx.fillStyle = theme.maskFill;
    ctx.beginPath();
    ctx.rect(rect.x, rect.y, rect.w, rect.h);
    traceRoundedRectSubpath(ctx, rect.x, rect.y, rect.w, rect.h, r);
    ctx.fill("evenodd");
    ctx.setLineDash(dash);
    ctx.strokeStyle = theme.outlineStroke;
    ctx.lineWidth = invZoom;
    ctx.beginPath();
    traceRoundedRectSubpath(ctx, rect.x, rect.y, rect.w, rect.h, r);
    ctx.stroke();
    return;
  }

  if (strokeRectIfPlain) {
    ctx.setLineDash(dash);
    ctx.strokeStyle = theme.outlineStroke;
    ctx.lineWidth = invZoom;
    ctx.beginPath();
    ctx.rect(rect.x, rect.y, rect.w, rect.h);
    ctx.stroke();
  }
}

/** Draws all resolved label-shape guides and user manual cut lines on a 2D context. */
export function drawLabelShapeOverlay(options: DrawLabelShapeOverlayOptions): void {
  const {
    ctx,
    geometry,
    canvasWidthMm,
    canvasHeightMm,
    orientation,
    uprightBitmap = false,
    pxPerMm,
    invZoom,
    palette,
    darkSurface,
    cutLines = [],
    mirrorOutput = false,
    labels,
  } = options;

  const theme = getShapeColorTheme(palette, darkSurface);
  const canvasW = px(canvasWidthMm, pxPerMm);
  const canvasH = px(canvasHeightMm, pxPerMm);
  const hatchStep = Math.max(4, 6 * invZoom);

  ctx.save();

  if (geometry) {
    // 1. Non-printable tails (outside the printable boundary)
    for (const tail of geometry.tails) {
      const r = rectToPx(tail, pxPerMm);
      ctx.fillStyle = theme.tailFill;
      ctx.fillRect(r.x, r.y, r.w, r.h);
      drawClippedDiagonalHatch(
        ctx,
        () => ctx.rect(r.x, r.y, r.w, r.h),
        r,
        hatchStep,
        theme.tailHatch,
        0.75 * invZoom,
      );
      ctx.setLineDash([4 * invZoom, 3 * invZoom]);
      ctx.strokeStyle = theme.tailStroke;
      ctx.lineWidth = invZoom;
      ctx.strokeRect(r.x, r.y, r.w, r.h);
      drawCenteredLabel(
        ctx,
        labels.nonPrintTail,
        r.x + r.w / 2,
        r.y + r.h / 2,
        r.w,
        r.h,
        invZoom,
        theme.tailText,
      );
    }

    // 2. Folder protruding tab
    if (geometry.tab) {
      const r = rectToPx(geometry.tab.rect, pxPerMm);
      ctx.fillStyle = theme.tabFill;
      ctx.beginPath();
      traceFolderTabPath(ctx, geometry.tab, pxPerMm);
      ctx.fill();
      ctx.setLineDash([]);
      ctx.strokeStyle = theme.tabStroke;
      ctx.lineWidth = invZoom;
      ctx.beginPath();
      traceFolderTabPath(ctx, geometry.tab, pxPerMm);
      ctx.stroke();
      drawCenteredLabel(
        ctx,
        labels.tab,
        r.x + r.w / 2,
        r.y + r.h / 2,
        r.w,
        r.h,
        invZoom,
        theme.tabText,
      );
    }

    // 3. Outer outline & multi-column die-cut masks
    if (geometry.multiColumn) {
      for (const gap of geometry.multiColumn.gapRectsMm) {
        const gr = rectToPx(gap, pxPerMm);
        ctx.fillStyle = theme.maskFill;
        ctx.fillRect(gr.x, gr.y, gr.w, gr.h);
        drawClippedDiagonalHatch(
          ctx,
          () => ctx.rect(gr.x, gr.y, gr.w, gr.h),
          gr,
          hatchStep,
          theme.maskHatch,
          0.7 * invZoom,
        );
      }
      for (const col of geometry.multiColumn.columnRectsMm) {
        drawSingleOutlineInRect(
          ctx,
          geometry.outline,
          rectToPx(col, pxPerMm),
          pxPerMm,
          invZoom,
          theme,
          true,
        );
      }
    } else {
      drawSingleOutlineInRect(
        ctx,
        geometry.outline,
        { x: 0, y: 0, w: canvasW, h: canvasH },
        pxPerMm,
        invZoom,
        theme,
        false,
      );
    }

    // 4. Heat-shrink tube flattened edge crease guides along cross = 0 and cross = W_print
    if (geometry.tubeFoldEdges) {
      const insetPx = Math.min(px(1, pxPerMm), Math.min(canvasW, canvasH) * 0.12);
      const crossRunsVertically = !uprightBitmap && orientation === "landscape";
      ctx.setLineDash([5 * invZoom, 4 * invZoom]);
      ctx.strokeStyle = theme.tubeCreaseStroke;
      ctx.lineWidth = invZoom;
      ctx.beginPath();
      if (crossRunsVertically) {
        ctx.moveTo(0, insetPx);
        ctx.lineTo(canvasW, insetPx);
        ctx.moveTo(0, canvasH - insetPx);
        ctx.lineTo(canvasW, canvasH - insetPx);
      } else {
        ctx.moveTo(insetPx, 0);
        ctx.lineTo(insetPx, canvasH);
        ctx.moveTo(canvasW - insetPx, 0);
        ctx.lineTo(canvasW - insetPx, canvasH);
      }
      ctx.stroke();
    }

    // 5. Self-laminating transparent laminate zone (inside or outside printable)
    if (geometry.laminateZone) {
      const lr = rectToPx(geometry.laminateZone.rect, pxPerMm);
      ctx.fillStyle = theme.laminateFill;
      ctx.fillRect(lr.x, lr.y, lr.w, lr.h);
      drawClippedDiagonalHatch(
        ctx,
        () => ctx.rect(lr.x, lr.y, lr.w, lr.h),
        lr,
        hatchStep * 1.6,
        theme.laminateSheen,
        0.9 * invZoom,
      );
      ctx.setLineDash([5 * invZoom, 3 * invZoom]);
      ctx.strokeStyle = theme.laminateStroke;
      ctx.lineWidth = invZoom;
      ctx.strokeRect(lr.x, lr.y, lr.w, lr.h);
      drawCenteredLabel(
        ctx,
        labels.laminateZone,
        lr.x + lr.w / 2,
        lr.y + lr.h / 2,
        lr.w,
        lr.h,
        invZoom,
        theme.laminateText,
      );
    }

    // 6. Keepout zones (mask vs warn, rect & circle)
    for (const zone of geometry.keepoutZones) {
      const isMask = zone.enforcement === "mask";
      const fill = isMask ? theme.keepoutMaskFill : theme.keepoutWarnFill;
      const stroke = isMask ? theme.keepoutMaskStroke : theme.keepoutWarnStroke;
      const textColor = isMask ? theme.keepoutMaskText : theme.keepoutWarnText;
      const label = keepoutLabel(zone.kind, labels);

      if (zone.geometry.kind === "rect") {
        const zr = rectToPx(zone.geometry, pxPerMm);
        const r = px(zone.geometry.cornerRadiusMm, pxPerMm);
        ctx.fillStyle = fill;
        ctx.beginPath();
        traceRoundedRectSubpath(ctx, zr.x, zr.y, zr.w, zr.h, r);
        ctx.fill();
        if (isMask) {
          drawClippedDiagonalHatch(
            ctx,
            () => traceRoundedRectSubpath(ctx, zr.x, zr.y, zr.w, zr.h, r),
            zr,
            hatchStep,
            theme.keepoutMaskHatch,
            0.75 * invZoom,
          );
        }
        ctx.setLineDash(isMask ? [4 * invZoom, 3 * invZoom] : [2 * invZoom, 2.5 * invZoom]);
        ctx.strokeStyle = stroke;
        ctx.lineWidth = invZoom;
        ctx.beginPath();
        traceRoundedRectSubpath(ctx, zr.x, zr.y, zr.w, zr.h, r);
        ctx.stroke();
        drawCenteredLabel(
          ctx,
          label,
          zr.x + zr.w / 2,
          zr.y + zr.h / 2,
          zr.w,
          zr.h,
          invZoom,
          textColor,
        );
      } else {
        const cx = px(zone.geometry.cxMm, pxPerMm);
        const cy = px(zone.geometry.cyMm, pxPerMm);
        const cr = px(zone.geometry.radiusMm, pxPerMm);
        ctx.fillStyle = fill;
        ctx.beginPath();
        ctx.arc(cx, cy, cr, 0, Math.PI * 2);
        ctx.fill();
        if (isMask) {
          drawClippedDiagonalHatch(
            ctx,
            () => ctx.arc(cx, cy, cr, 0, Math.PI * 2),
            { x: cx - cr, y: cy - cr, w: cr * 2, h: cr * 2 },
            hatchStep,
            theme.keepoutMaskHatch,
            0.75 * invZoom,
          );
        }
        ctx.setLineDash(isMask ? [4 * invZoom, 3 * invZoom] : [2 * invZoom, 2.5 * invZoom]);
        ctx.strokeStyle = stroke;
        ctx.lineWidth = invZoom;
        ctx.beginPath();
        ctx.arc(cx, cy, cr, 0, Math.PI * 2);
        ctx.stroke();
        drawCenteredLabel(ctx, label, cx, cy, cr * 2, cr * 2, invZoom, textColor);
      }
    }

    // 7. Center hole (CD/DVD spindle or round hole keepout)
    if (geometry.centerHole) {
      const cx = px(geometry.centerHole.cxMm, pxPerMm);
      const cy = px(geometry.centerHole.cyMm, pxPerMm);
      const hr = Math.min(
        Math.min(canvasW, canvasH) * 0.45,
        px(geometry.centerHole.radiusMm, pxPerMm),
      );
      ctx.fillStyle = theme.keepoutMaskFill;
      ctx.beginPath();
      ctx.arc(cx, cy, hr, 0, Math.PI * 2);
      ctx.fill();
      drawClippedDiagonalHatch(
        ctx,
        () => ctx.arc(cx, cy, hr, 0, Math.PI * 2),
        { x: cx - hr, y: cy - hr, w: hr * 2, h: hr * 2 },
        hatchStep,
        theme.keepoutMaskHatch,
        0.75 * invZoom,
      );
      ctx.setLineDash([4 * invZoom, 3 * invZoom]);
      ctx.strokeStyle = theme.keepoutMaskStroke;
      ctx.lineWidth = invZoom;
      ctx.beginPath();
      ctx.arc(cx, cy, hr, 0, Math.PI * 2);
      ctx.stroke();
      drawCenteredLabel(
        ctx,
        labels.centerNoPrint,
        cx,
        cy,
        hr * 2,
        hr * 2,
        invZoom,
        theme.keepoutMaskText,
      );
    }

    // 8. Fold & perforation lines
    for (const fold of geometry.folds) {
      const x1 = px(fold.x1Mm, pxPerMm);
      const y1 = px(fold.y1Mm, pxPerMm);
      const x2 = px(fold.x2Mm, pxPerMm);
      const y2 = px(fold.y2Mm, pxPerMm);
      const isPerf = fold.style === "perforation";
      ctx.setLineDash(
        isPerf
          ? [2 * invZoom, 3 * invZoom]
          : [6 * invZoom, 3 * invZoom, 1.5 * invZoom, 3 * invZoom],
      );
      ctx.strokeStyle = isPerf ? theme.perfStroke : theme.foldStroke;
      ctx.lineWidth = 1.15 * invZoom;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
      ctx.stroke();

      if (Math.hypot(x2 - x1, y2 - y1) >= 24 * invZoom) {
        ctx.save();
        ctx.fillStyle = isPerf ? theme.perfText : theme.foldText;
        ctx.font = `${8.5 * invZoom}px sans-serif`;
        ctx.textAlign = "center";
        ctx.textBaseline = "bottom";
        ctx.fillText(
          isPerf ? labels.perforation : labels.foldLine,
          (x1 + x2) / 2,
          (y1 + y2) / 2 - 2 * invZoom,
        );
        ctx.restore();
      }

      if (fold.invertBackPanel) {
        const bp = rectToPx(fold.backPanelRectMm, pxPerMm);
        drawCenteredLabel(
          ctx,
          labels.invertBack,
          bp.x + bp.w / 2,
          bp.y + Math.min(bp.h - 8 * invZoom, 12 * invZoom),
          bp.w,
          bp.h,
          invZoom,
          theme.foldText,
          8.5,
        );
      }
    }

    // 9. Manual cut-lines safe inset guide (e.g. VC-500W 2mm inset)
    if (geometry.manualCutSafeInsetRectMm) {
      const sr = rectToPx(geometry.manualCutSafeInsetRectMm, pxPerMm);
      ctx.setLineDash([2.5 * invZoom, 3.5 * invZoom]);
      ctx.strokeStyle = theme.cutInsetStroke;
      ctx.lineWidth = 0.9 * invZoom;
      ctx.strokeRect(sr.x, sr.y, sr.w, sr.h);
    }
  }

  // 10. User-defined cut lines (delegated to shared cut-line renderer)
  drawManualCutLines(ctx, cutLines, canvasWidthMm, mirrorOutput, pxPerMm, invZoom, darkSurface);

  ctx.restore();
}
