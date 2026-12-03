/**
 * Shared Canvas 2D label-shape rendering helpers for Print Preview and PNG Export (S-08).
 *
 * Strictly reuses `model/label-shape-geometry.ts` (`resolveLabelShapeCanvasGeometry`) and
 * `canvas/guides/label-shape-drawing.ts` (`drawLabelShapeOverlay`) so interactive canvas guides,
 * print preview, and shaped PNG exports stay geometrically identical.
 */

import { t } from "../../i18n/index.ts";
import {
  type CanvasRectMm,
  type LabelShape,
  type ManualCutLineItem,
  type ResolvedLabelShapeGeometry,
  type ResolvedOutlineGeometry,
  resolveLabelShapeCanvasGeometry,
} from "../../model/index.ts";
import { overlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import {
  drawLabelShapeOverlay,
  type LabelShapeGuideLabels,
  traceRoundedRectSubpath,
} from "../guides/label-shape-drawing.ts";
import { createOffscreenCanvas } from "../image-processing.ts";
import { isCutLinePrintable } from "./cut-line-render.ts";
import type { UnifiedExportShapeMode } from "./types.ts";

export type { UnifiedExportShapeMode } from "./types.ts";

export interface LabelShapeExportOptions {
  readonly shape: LabelShape;
  readonly shapeMode?: UnifiedExportShapeMode;
  readonly clipToShape?: boolean;
  readonly drawOutline?: boolean;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly orientation: "landscape" | "portrait";
  readonly uprightBitmap?: boolean;
  readonly rotationDeg?: number;
  readonly mirrorOutput?: boolean;
  /** Printable area X offset inside `sourceCanvas` in px (e.g. full-color bleed). Defaults to 0. */
  readonly offsetXpx?: number;
  /** Printable area Y offset inside `sourceCanvas` in px (e.g. full-color bleed). Defaults to 0. */
  readonly offsetYpx?: number;
  /** Printable area width inside `sourceCanvas` in px. Defaults to `sourceCanvas.width`. */
  readonly printableWidthPx?: number;
  /** Printable area height inside `sourceCanvas` in px. Defaults to `sourceCanvas.height`. */
  readonly printableHeightPx?: number;
}

export function resolveExportShapeFlags(input: {
  readonly shapeMode?: UnifiedExportShapeMode;
  readonly clipToShape?: boolean;
  readonly drawOutline?: boolean;
}): { readonly clipToShape: boolean; readonly drawOutline: boolean } {
  return {
    clipToShape: input.clipToShape ?? input.shapeMode === "clip",
    drawOutline: input.drawOutline ?? input.shapeMode === "outline",
  };
}

export interface ShapePrintPreviewOptions {
  readonly shape: LabelShape | null;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly orientation: "landscape" | "portrait";
  readonly uprightBitmap?: boolean;
  readonly rotationDeg?: number;
  readonly mirrorOutput?: boolean;
  readonly cutLines?: readonly ManualCutLineItem[];
  readonly isMono?: boolean;
}

/**
 * Returns `true` when `shape` defines any non-plain outline or physical feature
 * (round/oval/rounded corners, center hole, tails, folds, keepout zones, laminate zone,
 * folder tab, tube creases, or multi-column gaps) beyond a plain continuous/rectangular label.
 */
export function hasRenderableLabelShape(shape: LabelShape | null | undefined): boolean {
  if (!shape) return false;
  if (shape.kind !== "continuous" && shape.kind !== "rectangular") return true;
  if ((shape.corner_radius_mm ?? 0) > 0) return true;
  if (shape.center_hole && shape.center_hole.diameter_mm > 0) return true;
  if ((shape.tails?.leading_mm ?? 0) > 0 || (shape.tails?.trailing_mm ?? 0) > 0) return true;
  if ((shape.folds?.length ?? 0) > 0) return true;
  if ((shape.keepout_zones?.length ?? 0) > 0) return true;
  if (shape.laminate_zone != null) return true;
  if (shape.tab != null) return true;
  if (shape.multi_column && shape.multi_column.columns >= 2) return true;
  return false;
}

function getPreviewShapeLabels(): LabelShapeGuideLabels {
  return {
    centerNoPrint: t("canvas.guide.centerNoPrint"),
    noPrint: t("canvas.shape.noPrint"),
    cutout: t("canvas.shape.cutout"),
    rfidInlay: t("canvas.shape.rfidInlay"),
    expiringOverlay: t("canvas.shape.expiringOverlay"),
    clasp: t("canvas.shape.clasp"),
    sensorMark: t("canvas.shape.sensorMark"),
    laminateZone: t("canvas.shape.laminateZone"),
    nonPrintTail: t("canvas.shape.nonPrintTail"),
    foldLine: t("canvas.shape.foldLine"),
    perforation: t("canvas.shape.perforation"),
    invertBack: t("canvas.shape.invertBack"),
    tab: t("canvas.shape.tab"),
    cutLine: t("canvas.shape.cutLine"),
  };
}

function columnOutlineForRect(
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

function traceSingleOutlineSubpathMm(
  ctx: CanvasRenderingContext2D,
  outline: ResolvedOutlineGeometry,
): void {
  if (outline.kind === "round") {
    ctx.moveTo(outline.cxMm + outline.radiusMm, outline.cyMm);
    ctx.arc(outline.cxMm, outline.cyMm, outline.radiusMm, 0, Math.PI * 2);
    ctx.closePath();
    return;
  }
  if (outline.kind === "oval") {
    ctx.moveTo(outline.cxMm + outline.rxMm, outline.cyMm);
    ctx.ellipse(outline.cxMm, outline.cyMm, outline.rxMm, outline.ryMm, 0, 0, Math.PI * 2);
    ctx.closePath();
    return;
  }
  if (outline.kind === "rounded_rect") {
    traceRoundedRectSubpath(
      ctx,
      outline.xMm,
      outline.yMm,
      outline.widthMm,
      outline.heightMm,
      outline.cornerRadiusMm,
    );
    return;
  }
  ctx.rect(outline.xMm, outline.yMm, outline.widthMm, outline.heightMm);
}

function tracePrintableClipPathMm(
  ctx: CanvasRenderingContext2D,
  geometry: ResolvedLabelShapeGeometry,
): void {
  ctx.beginPath();
  if (geometry.multiColumn) {
    for (const col of geometry.multiColumn.columnRectsMm) {
      traceSingleOutlineSubpathMm(ctx, columnOutlineForRect(geometry.outline, col));
    }
  } else {
    traceSingleOutlineSubpathMm(ctx, geometry.outline);
  }
}

function punchNonPrintableZonesMm(
  ctx: CanvasRenderingContext2D,
  geometry: ResolvedLabelShapeGeometry,
  originX: number,
  originY: number,
  pxPerMmX: number,
  pxPerMmY: number,
): void {
  const hasHole = geometry.centerHole != null;
  const maskZones = geometry.keepoutZones.filter((z) => z.enforcement === "mask");
  if (!hasHole && maskZones.length === 0) return;

  ctx.save();
  ctx.translate(originX, originY);
  ctx.scale(pxPerMmX, pxPerMmY);
  ctx.globalCompositeOperation = "destination-out";
  ctx.fillStyle = "#000000";

  if (geometry.centerHole) {
    const { cxMm, cyMm, radiusMm } = geometry.centerHole;
    ctx.beginPath();
    ctx.arc(cxMm, cyMm, radiusMm, 0, Math.PI * 2);
    ctx.fill();
  }

  for (const zone of maskZones) {
    ctx.beginPath();
    if (zone.geometry.kind === "rect") {
      traceRoundedRectSubpath(
        ctx,
        zone.geometry.xMm,
        zone.geometry.yMm,
        zone.geometry.widthMm,
        zone.geometry.heightMm,
        zone.geometry.cornerRadiusMm,
      );
    } else {
      ctx.arc(zone.geometry.cxMm, zone.geometry.cyMm, zone.geometry.radiusMm, 0, Math.PI * 2);
    }
    ctx.fill();
  }

  ctx.restore();
}

function strokeOutlineInPixels(
  ctx: CanvasRenderingContext2D,
  outline: ResolvedOutlineGeometry,
  originX: number,
  originY: number,
  sx: number,
  sy: number,
): void {
  ctx.beginPath();
  if (outline.kind === "round") {
    ctx.ellipse(
      originX + outline.cxMm * sx,
      originY + outline.cyMm * sy,
      outline.radiusMm * sx,
      outline.radiusMm * sy,
      0,
      0,
      Math.PI * 2,
    );
  } else if (outline.kind === "oval") {
    ctx.ellipse(
      originX + outline.cxMm * sx,
      originY + outline.cyMm * sy,
      outline.rxMm * sx,
      outline.ryMm * sy,
      0,
      0,
      Math.PI * 2,
    );
  } else if (outline.kind === "rounded_rect") {
    const r = outline.cornerRadiusMm * Math.min(sx, sy);
    traceRoundedRectSubpath(
      ctx,
      originX + outline.xMm * sx,
      originY + outline.yMm * sy,
      outline.widthMm * sx,
      outline.heightMm * sy,
      r,
    );
  } else {
    ctx.rect(
      originX + outline.xMm * sx,
      originY + outline.yMm * sy,
      outline.widthMm * sx,
      outline.heightMm * sy,
    );
  }
  ctx.stroke();
}

function drawExportOutlineOverlay(
  ctx: CanvasRenderingContext2D,
  geometry: ResolvedLabelShapeGeometry,
  originX: number,
  originY: number,
  sx: number,
  sy: number,
  widthMm: number,
  heightMm: number,
  orientation: "landscape" | "portrait",
  uprightBitmap: boolean,
): void {
  const unitPx = Math.max(1.25, Math.min(widthMm * sx, heightMm * sy) * 0.004);
  ctx.save();
  ctx.lineWidth = unitPx;

  // 1. Outer die-cut contour (or per-column outlines)
  ctx.strokeStyle = "#475569";
  ctx.setLineDash([unitPx * 4, unitPx * 2.5]);
  if (geometry.multiColumn) {
    for (const col of geometry.multiColumn.columnRectsMm) {
      strokeOutlineInPixels(
        ctx,
        columnOutlineForRect(geometry.outline, col),
        originX,
        originY,
        sx,
        sy,
      );
    }
  } else {
    strokeOutlineInPixels(ctx, geometry.outline, originX, originY, sx, sy);
  }

  // 2. Center hole
  if (geometry.centerHole) {
    ctx.strokeStyle = "#b45309";
    ctx.setLineDash([unitPx * 3.5, unitPx * 2.5]);
    ctx.beginPath();
    ctx.ellipse(
      originX + geometry.centerHole.cxMm * sx,
      originY + geometry.centerHole.cyMm * sy,
      geometry.centerHole.radiusMm * sx,
      geometry.centerHole.radiusMm * sy,
      0,
      0,
      Math.PI * 2,
    );
    ctx.stroke();
  }

  // 3. Keepout zones
  for (const zone of geometry.keepoutZones) {
    const isMask = zone.enforcement === "mask";
    ctx.strokeStyle = isMask ? "#b45309" : "#8a5300";
    ctx.setLineDash(isMask ? [unitPx * 3.5, unitPx * 2.5] : [unitPx * 2, unitPx * 2]);
    ctx.beginPath();
    if (zone.geometry.kind === "rect") {
      traceRoundedRectSubpath(
        ctx,
        originX + zone.geometry.xMm * sx,
        originY + zone.geometry.yMm * sy,
        zone.geometry.widthMm * sx,
        zone.geometry.heightMm * sy,
        zone.geometry.cornerRadiusMm * Math.min(sx, sy),
      );
    } else {
      ctx.ellipse(
        originX + zone.geometry.cxMm * sx,
        originY + zone.geometry.cyMm * sy,
        zone.geometry.radiusMm * sx,
        zone.geometry.radiusMm * sy,
        0,
        0,
        Math.PI * 2,
      );
    }
    ctx.stroke();
  }

  // 4. In-printable laminate zone
  if (geometry.laminateZone && !geometry.laminateZone.outsidePrintable) {
    const lr = geometry.laminateZone.rect;
    ctx.strokeStyle = "#0284c7";
    ctx.setLineDash([unitPx * 4, unitPx * 2.5]);
    ctx.strokeRect(originX + lr.xMm * sx, originY + lr.yMm * sy, lr.widthMm * sx, lr.heightMm * sy);
  }

  // 5. Folds & perforations
  for (const fold of geometry.folds) {
    const isPerf = fold.style === "perforation";
    ctx.strokeStyle = isPerf ? "#616161" : "#0f6cbd";
    ctx.setLineDash(
      isPerf ? [unitPx * 2, unitPx * 2.5] : [unitPx * 5, unitPx * 2.5, unitPx * 1.5, unitPx * 2.5],
    );
    ctx.beginPath();
    ctx.moveTo(originX + fold.x1Mm * sx, originY + fold.y1Mm * sy);
    ctx.lineTo(originX + fold.x2Mm * sx, originY + fold.y2Mm * sy);
    ctx.stroke();
  }

  // 6. Heat-shrink tube fold creases
  if (geometry.tubeFoldEdges) {
    const crossVert = !uprightBitmap && orientation === "landscape";
    ctx.strokeStyle = "rgba(15, 108, 189, 0.55)";
    ctx.setLineDash([unitPx * 4, unitPx * 3]);
    ctx.beginPath();
    if (crossVert) {
      const inset = Math.min(sy, heightMm * sy * 0.12);
      ctx.moveTo(originX, originY + inset);
      ctx.lineTo(originX + widthMm * sx, originY + inset);
      ctx.moveTo(originX, originY + heightMm * sy - inset);
      ctx.lineTo(originX + widthMm * sx, originY + heightMm * sy - inset);
    } else {
      const inset = Math.min(sx, widthMm * sx * 0.12);
      ctx.moveTo(originX + inset, originY);
      ctx.lineTo(originX + inset, originY + heightMm * sy);
      ctx.moveTo(originX + widthMm * sx - inset, originY);
      ctx.lineTo(originX + widthMm * sx - inset, originY + heightMm * sy);
    }
    ctx.stroke();
  }

  ctx.restore();
}

/**
 * Applies optional `LabelShape` export presentation (`clipToShape` / `drawOutline` or legacy
 * `shapeMode`) onto a rendered PNG canvas. When both flags are off, returns `sourceCanvas`
 * untouched (preserving 0-diff parity).
 */
export function applyLabelShapeToExportCanvas(
  sourceCanvas: HTMLCanvasElement,
  options: LabelShapeExportOptions,
): HTMLCanvasElement {
  const { clipToShape, drawOutline } = resolveExportShapeFlags(options);
  if (!clipToShape && !drawOutline) return sourceCanvas;
  if (options.widthMm <= 0 || options.heightMm <= 0) return sourceCanvas;

  const outCanvas = createOffscreenCanvas(sourceCanvas.width, sourceCanvas.height);
  const ctx = outCanvas?.getContext("2d");
  if (!outCanvas || !ctx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }

  const originX = options.offsetXpx ?? 0;
  const originY = options.offsetYpx ?? 0;
  const printableW = options.printableWidthPx ?? sourceCanvas.width;
  const printableH = options.printableHeightPx ?? sourceCanvas.height;
  const sx = printableW / options.widthMm;
  const sy = printableH / options.heightMm;

  const geometry = resolveLabelShapeCanvasGeometry(options.shape, {
    widthMm: options.widthMm,
    heightMm: options.heightMm,
    orientation: options.orientation,
    uprightBitmap: options.uprightBitmap,
    rotationDeg: options.rotationDeg,
    mirrorOutput: options.mirrorOutput,
  });

  if (clipToShape) {
    ctx.save();
    ctx.translate(originX, originY);
    ctx.scale(sx, sy);
    tracePrintableClipPathMm(ctx, geometry);
    ctx.clip();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(sourceCanvas, 0, 0);
    ctx.restore();
    punchNonPrintableZonesMm(ctx, geometry, originX, originY, sx, sy);
  } else {
    ctx.drawImage(sourceCanvas, 0, 0);
  }

  if (drawOutline) {
    drawExportOutlineOverlay(
      ctx,
      geometry,
      originX,
      originY,
      sx,
      sy,
      options.widthMm,
      options.heightMm,
      options.orientation,
      Boolean(options.uprightBitmap),
    );
  }
  return outCanvas;
}

function expandBoundsMm(
  bounds: { minX: number; minY: number; maxX: number; maxY: number },
  rect: CanvasRectMm,
): void {
  bounds.minX = Math.min(bounds.minX, rect.xMm);
  bounds.minY = Math.min(bounds.minY, rect.yMm);
  bounds.maxX = Math.max(bounds.maxX, rect.xMm + rect.widthMm);
  bounds.maxY = Math.max(bounds.maxY, rect.yMm + rect.heightMm);
}

/**
 * Composites a print preview image with physical `LabelShape` presentation:
 * - Clips outer die-cut outline and punches out center holes & `mask` keepout zones so
 *   non-printing regions show as transparent against the preview stage backdrop;
 * - Expands preview bounds for leading/trailing tails, protruding tabs, and external laminate zones;
 * - Draws F1's canonical `drawLabelShapeOverlay` annotations (hatches, folds, laminate, cut lines).
 */
export function composeShapePrintPreviewCanvas(
  sourceImage: CanvasImageSource & { readonly width: number; readonly height: number },
  options: ShapePrintPreviewOptions,
): HTMLCanvasElement {
  const {
    shape,
    widthMm,
    heightMm,
    orientation,
    uprightBitmap = false,
    rotationDeg = 0,
    mirrorOutput = false,
    cutLines = [],
    isMono = false,
  } = options;
  const safeW = Math.max(0.1, widthMm);
  const safeH = Math.max(0.1, heightMm);

  const geometry = shape
    ? resolveLabelShapeCanvasGeometry(shape, {
        widthMm: safeW,
        heightMm: safeH,
        orientation,
        uprightBitmap,
        rotationDeg,
        mirrorOutput,
      })
    : null;

  const bounds = { minX: 0, minY: 0, maxX: safeW, maxY: safeH };
  if (geometry) {
    for (const tail of geometry.tails) expandBoundsMm(bounds, tail);
    if (geometry.tab) expandBoundsMm(bounds, geometry.tab.rect);
    if (geometry.laminateZone) expandBoundsMm(bounds, geometry.laminateZone.rect);
  }

  const totalWmm = Math.max(0.1, bounds.maxX - bounds.minX);
  const totalHmm = Math.max(0.1, bounds.maxY - bounds.minY);
  const srcW =
    "naturalWidth" in sourceImage
      ? (sourceImage as HTMLImageElement).naturalWidth || sourceImage.width || 1
      : sourceImage.width || 1;
  const srcH =
    "naturalHeight" in sourceImage
      ? (sourceImage as HTMLImageElement).naturalHeight || sourceImage.height || 1
      : sourceImage.height || 1;

  const rawDensity = Math.max(srcW / safeW, srcH / safeH);
  const baseDensity = Math.max(8, Math.min(20, rawDensity));
  const pxPerMm = Math.min(baseDensity, 1280 / Math.max(totalWmm, totalHmm, 1));
  const rawTotalW = totalWmm * pxPerMm;
  const rawTotalH = totalHmm * pxPerMm;
  const displayScale = Math.min(1, 560 / Math.max(rawTotalW, 1), 340 / Math.max(rawTotalH, 1));
  const invZoom = Math.max(1, Math.min(3.5, 1 / Math.max(0.25, displayScale)));
  const padPx = Math.max(4, Math.ceil(3 * invZoom));

  const outW = Math.max(1, Math.ceil(rawTotalW + padPx * 2));
  const outH = Math.max(1, Math.ceil(rawTotalH + padPx * 2));
  const originX = padPx - bounds.minX * pxPerMm;
  const originY = padPx - bounds.minY * pxPerMm;
  const printableW = safeW * pxPerMm;
  const printableH = safeH * pxPerMm;

  const outCanvas = createOffscreenCanvas(outW, outH);
  const ctx = outCanvas?.getContext("2d");
  if (!outCanvas || !ctx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }

  // 1. Draw print image clipped to physical outline, then punch out non-printing cutouts
  ctx.save();
  if (geometry) {
    ctx.translate(originX, originY);
    ctx.scale(pxPerMm, pxPerMm);
    tracePrintableClipPathMm(ctx, geometry);
    ctx.clip();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }
  ctx.imageSmoothingEnabled = !isMono;
  ctx.drawImage(sourceImage, originX, originY, printableW, printableH);
  ctx.restore();

  if (geometry) {
    punchNonPrintableZonesMm(ctx, geometry, originX, originY, pxPerMm, pxPerMm);
  }

  // 2. Render F1 canonical shape guide overlay onto a scratch layer
  const palette = overlayPalette({
    active: false,
    isClear: false,
    darkSurface: false,
    tapeRgb: "#FFFFFF",
    inkRgb: "#000000",
    finish: "",
    checkerLight: [248, 250, 252],
    checkerDark: [226, 232, 240],
    label: "",
  });
  const overlayCanvas = createOffscreenCanvas(outW, outH);
  const oCtx = overlayCanvas?.getContext("2d");
  if (overlayCanvas && oCtx) {
    oCtx.save();
    oCtx.translate(originX, originY);
    drawLabelShapeOverlay({
      ctx: oCtx,
      geometry,
      canvasWidthMm: safeW,
      canvasHeightMm: safeH,
      orientation,
      uprightBitmap,
      pxPerMm,
      invZoom,
      palette,
      darkSurface: false,
      // Printable cut lines are already rasterized into `sourceImage` via `drawCutLines`.
      cutLines: cutLines.filter((item) => !isCutLinePrintable(item)),
      mirrorOutput,
      labels: getPreviewShapeLabels(),
    });
    oCtx.restore();

    // Keep outer corners outside round/oval/rounded_rect outlines genuinely transparent
    if (geometry && !geometry.multiColumn && geometry.outline.kind !== "rect") {
      oCtx.save();
      oCtx.translate(originX, originY);
      oCtx.scale(pxPerMm, pxPerMm);
      oCtx.globalCompositeOperation = "destination-out";
      oCtx.fillStyle = "#000000";
      oCtx.beginPath();
      oCtx.rect(0, 0, safeW, safeH);
      traceSingleOutlineSubpathMm(oCtx, geometry.outline);
      oCtx.fill("evenodd");
      oCtx.restore();

      oCtx.save();
      oCtx.strokeStyle = palette.marginStroke;
      oCtx.lineWidth = invZoom;
      oCtx.setLineDash([4 * invZoom, 3 * invZoom]);
      strokeOutlineInPixels(oCtx, geometry.outline, originX, originY, pxPerMm, pxPerMm);
      oCtx.restore();
    } else if (geometry && !geometry.multiColumn && geometry.outline.kind === "rect") {
      oCtx.save();
      oCtx.strokeStyle = "rgba(15, 23, 42, 0.28)";
      oCtx.lineWidth = invZoom;
      oCtx.strokeRect(originX, originY, printableW, printableH);
      oCtx.restore();
    }

    ctx.drawImage(overlayCanvas, 0, 0);
  }

  return outCanvas;
}

/** Decodes a base64 PNG string into an `HTMLImageElement` in the browser. */
export function decodePngBase64ToImage(pngBase64: string): Promise<HTMLImageElement> {
  return new Promise<HTMLImageElement>((resolve, reject) => {
    if (typeof Image === "undefined") {
      reject(new Error("IMAGE_DECODER_UNAVAILABLE"));
      return;
    }
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error("PNG_DECODE_FAILED"));
    img.src = `data:image/png;base64,${pngBase64}`;
  });
}

/** Applies `LabelShape` export presentation onto a base64 PNG and returns a new PNG canvas. */
export async function applyLabelShapeToPngBase64Canvas(
  pngBase64: string,
  options: LabelShapeExportOptions,
): Promise<HTMLCanvasElement> {
  const img = await decodePngBase64ToImage(pngBase64);
  const w = img.naturalWidth || img.width || 1;
  const h = img.naturalHeight || img.height || 1;
  const srcCanvas = createOffscreenCanvas(w, h);
  const ctx = srcCanvas?.getContext("2d");
  if (!srcCanvas || !ctx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }
  ctx.drawImage(img, 0, 0);
  return applyLabelShapeToExportCanvas(srcCanvas, options);
}
