import {
  BARCODE_MM_PER_INCH,
  type BarcodeBitmapMetrics,
  type BarcodeResizeAnchor,
  type BarcodeSymbologyLike,
  computeOnedVerticalPaddingPx,
  isQuarterTurnRotation,
  isTwoDimensionalSymbology,
  normalizeBarcodeRotation90,
  pxToExactBarcodeBoxMm,
  resolveMinBarHeightDots,
  resolveMinReadableModuleDots,
  resolveModuleDotStep,
  solveBarcodeResize,
  type UnifiedBarcodeObject,
  type UnifiedCanvasSpec,
} from "../../model/index.ts";
import { getBarcodeBitmapMetrics } from "../../store/index.ts";
import type { UnifiedObjectBatchUpdate } from "./unified-stage-helpers.ts";

export interface KonvaBoundBox {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly rotation: number;
}

export interface BarcodeBoundBoxLimitsPx {
  readonly minWidthPx: number;
  readonly minHeightPx: number;
  readonly maxWidthPx: number;
  readonly maxHeightPx: number;
}

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

export function isBarcodeSelectionAnchorEdge(anchor: string | null): {
  readonly changeWidth: boolean;
  readonly changeHeight: boolean;
} {
  if (anchor === "middle-left" || anchor === "middle-right") {
    return { changeWidth: true, changeHeight: false };
  }
  if (anchor === "top-center" || anchor === "bottom-center") {
    return { changeWidth: false, changeHeight: true };
  }
  if (anchor === "rotater") {
    return { changeWidth: false, changeHeight: false };
  }
  return { changeWidth: true, changeHeight: true };
}

function oppositeAnchorFallback(anchor: string | null): BarcodeResizeAnchor {
  switch (anchor) {
    case "top-left":
      return "bottom-right";
    case "top-right":
      return "bottom-left";
    case "bottom-left":
      return "top-right";
    case "bottom-right":
      return "top-left";
    case "middle-left":
      return "middle-right";
    case "middle-right":
      return "middle-left";
    case "top-center":
      return "bottom-center";
    case "bottom-center":
      return "top-center";
    default:
      return "center";
  }
}

/**
 * Infers which local edge/corner stayed pinned during a Konva transform by comparing the
 * local-frame center displacement against half the raw size delta. Immune to `mirror_output`,
 * 90° rotations, and Alt-centered scaling.
 */
export function inferFixedBarcodeAnchor(
  obj: Pick<UnifiedBarcodeObject, "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg">,
  rawNextWidthMm: number,
  rawNextHeightMm: number,
  newCenterXMm: number,
  newCenterYMm: number,
  activeAnchor: string | null,
): BarcodeResizeAnchor {
  const oldCx = obj.x_mm + obj.width_mm / 2;
  const oldCy = obj.y_mm + obj.height_mm / 2;
  const dx = newCenterXMm - oldCx;
  const dy = newCenterYMm - oldCy;
  const rad = (-normalizeBarcodeRotation90(obj.rotation_deg) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const localDx = dx * cos - dy * sin;
  const localDy = dx * sin + dy * cos;

  const dw = rawNextWidthMm - obj.width_mm;
  const dh = rawNextHeightMm - obj.height_mm;
  const fallback = oppositeAnchorFallback(activeAnchor);

  let xSide: "left" | "right" | "center" = fallback.includes("left")
    ? "left"
    : fallback.includes("right")
      ? "right"
      : "center";
  if (Math.abs(dw) > 1e-3) {
    const errLeft = Math.abs(localDx - dw / 2);
    const errRight = Math.abs(localDx + dw / 2);
    const errCenter = Math.abs(localDx);
    if (errLeft <= errRight && errLeft <= errCenter) xSide = "left";
    else if (errRight <= errLeft && errRight <= errCenter) xSide = "right";
    else xSide = "center";
  }

  let ySide: "top" | "bottom" | "center" = fallback.includes("top")
    ? "top"
    : fallback.includes("bottom")
      ? "bottom"
      : "center";
  if (Math.abs(dh) > 1e-3) {
    const errTop = Math.abs(localDy - dh / 2);
    const errBottom = Math.abs(localDy + dh / 2);
    const errCenter = Math.abs(localDy);
    if (errTop <= errBottom && errTop <= errCenter) ySide = "top";
    else if (errBottom <= errTop && errBottom <= errCenter) ySide = "bottom";
    else ySide = "center";
  }

  if (ySide === "top" && xSide === "left") return "top-left";
  if (ySide === "top" && xSide === "right") return "top-right";
  if (ySide === "bottom" && xSide === "left") return "bottom-left";
  if (ySide === "bottom" && xSide === "right") return "bottom-right";
  if (xSide === "left") return "middle-left";
  if (xSide === "right") return "middle-right";
  if (ySide === "top") return "top-center";
  if (ySide === "bottom") return "bottom-center";
  return "center";
}

/** Computes readable min and label max screen-px limits for a single standalone barcode. */
export function computeBarcodeBoundBoxLimitsPx(
  obj: UnifiedBarcodeObject,
  metrics: BarcodeBitmapMetrics | null,
  context: {
    readonly canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm" | "dpi">;
    readonly headDpi?: number;
    readonly feedDpi?: number;
    readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
    readonly pxPerMm: number;
    readonly zoom: number;
  },
): BarcodeBoundBoxLimitsPx {
  const headDpi =
    Number.isFinite(context.headDpi) && context.headDpi && context.headDpi > 0
      ? context.headDpi
      : Math.max(72, context.canvas.dpi || 360);
  const feedDpi =
    Number.isFinite(context.feedDpi) && context.feedDpi && context.feedDpi > 0
      ? context.feedDpi
      : headDpi;
  const is2d = isTwoDimensionalSymbology(obj.symbology, context.barcodeTypes);
  const m = metrics ?? getBarcodeBitmapMetrics(obj.id);
  const quarter = isQuarterTurnRotation(obj.rotation_deg);
  const maxLocalWMm = Math.max(1, quarter ? context.canvas.height_mm : context.canvas.width_mm);
  const maxLocalHMm = Math.max(1, quarter ? context.canvas.width_mm : context.canvas.height_mm);
  const screenScale = Math.max(0.1, context.pxPerMm * Math.max(0.1, context.zoom));

  const wideRatio =
    typeof obj.options?.wide_ratio === "number" ? obj.options.wide_ratio : undefined;
  const step = resolveModuleDotStep({
    headDpi,
    feedDpi,
    wideRatio,
    symbology: obj.symbology,
    sizeMode: obj.size_mode,
  });

  const curScale =
    m && m.effectiveScale > 0
      ? m.effectiveScale
      : obj.symbology === "MAXICODE"
        ? 6 + (Math.max(1, obj.scale) - 1) * 2
        : Math.max(1, Math.round(obj.scale || 2));
  const curWpx =
    m && m.widthPx > 0
      ? m.widthPx
      : Math.max(curScale, Math.round((obj.width_mm * headDpi) / BARCODE_MM_PER_INCH));
  const curHpx =
    m && m.heightPx > 0
      ? m.heightPx
      : Math.max(curScale, Math.round((obj.height_mm * headDpi) / BARCODE_MM_PER_INCH));

  const modulesW = Math.max(1, curWpx / curScale);
  const modulesH = Math.max(1, curHpx / curScale);
  const maxLocalWPx = Math.floor((maxLocalWMm * headDpi) / BARCODE_MM_PER_INCH);
  const maxLocalHPx = Math.floor((maxLocalHMm * headDpi) / BARCODE_MM_PER_INCH);
  const maxFitDots = is2d
    ? Math.floor(Math.min(maxLocalWPx / modulesW, maxLocalHPx / modulesH) / step) * step
    : Math.floor(maxLocalWPx / modulesW / step) * step;

  const minDots = resolveMinReadableModuleDots({
    symbology: obj.symbology,
    headDpi,
    step,
    sizeMode: obj.size_mode,
    maxFittingDots: Math.max(step, maxFitDots),
  });

  const minWmm = Math.min(
    maxLocalWMm,
    pxToExactBarcodeBoxMm(Math.round(modulesW * minDots), headDpi),
  );
  let minHmm: number;
  if (is2d) {
    minHmm = Math.min(maxLocalHMm, pxToExactBarcodeBoxMm(Math.round(modulesH * minDots), headDpi));
  } else {
    const minWpx = Math.max(1, Math.round(modulesW * minDots));
    const padH = computeOnedVerticalPaddingPx(
      minDots,
      obj.include_text,
      Math.max(1, obj.content.length),
      minWpx,
    );
    const minBarH = resolveMinBarHeightDots(
      obj.symbology,
      minDots,
      headDpi,
      Math.max(8, maxLocalHPx - padH),
    );
    minHmm = Math.min(maxLocalHMm, pxToExactBarcodeBoxMm(minBarH + padH, headDpi));
  }

  return {
    minWidthPx: Math.max(4, minWmm * screenScale),
    minHeightPx: Math.max(4, minHmm * screenScale),
    maxWidthPx: Math.max(4, maxLocalWMm * screenScale),
    maxHeightPx: Math.max(4, maxLocalHMm * screenScale),
  };
}

function shiftRotatedBox(
  box: KonvaBoundBox,
  localDx: number,
  localDy: number,
  width: number,
  height: number,
): KonvaBoundBox {
  const cos = Math.cos(box.rotation);
  const sin = Math.sin(box.rotation);
  return {
    ...box,
    x: box.x + localDx * cos - localDy * sin,
    y: box.y + localDx * sin + localDy * cos,
    width,
    height,
  };
}

/**
 * Konva `boundBoxFunc` implementation for selections containing barcodes:
 * - Never blocks rotation (`rotater` anchor).
 * - Blocks negative dimensions (flipping/inversion) when any barcode is selected.
 * - Keeps 2D barcodes proportional on both corner AND edge drags while clamping to readable/label bounds.
 * - Clamps 1D barcodes independently on width and height to readable/label bounds.
 */
export function applyBarcodeBoundBoxFunc(
  oldBox: KonvaBoundBox,
  newBox: KonvaBoundBox,
  params: {
    readonly singleBarcode: UnifiedBarcodeObject | null;
    readonly is2d: boolean;
    readonly activeAnchor: string | null;
    readonly limits: BarcodeBoundBoxLimitsPx | null;
    readonly hasBarcode: boolean;
    readonly fallbackMinBoxPx: number;
  },
): KonvaBoundBox {
  const { singleBarcode, is2d, activeAnchor, limits, hasBarcode, fallbackMinBoxPx } = params;
  if (activeAnchor === "rotater") return newBox;

  if (hasBarcode && (newBox.width <= 0 || newBox.height <= 0)) {
    return oldBox;
  }

  if (!singleBarcode || !limits) {
    if (Math.abs(newBox.width) < fallbackMinBoxPx || Math.abs(newBox.height) < fallbackMinBoxPx) {
      return oldBox;
    }
    return newBox;
  }

  const minW = Math.min(limits.minWidthPx, limits.maxWidthPx);
  const maxW = Math.max(limits.minWidthPx, limits.maxWidthPx);
  const minH = Math.min(limits.minHeightPx, limits.maxHeightPx);
  const maxH = Math.max(limits.minHeightPx, limits.maxHeightPx);

  if (is2d) {
    const aspect = oldBox.width / Math.max(1e-6, oldBox.height);
    if (activeAnchor === "middle-left" || activeAnchor === "middle-right") {
      let nextW = clamp(newBox.width, minW, maxW);
      let nextH = nextW / aspect;
      if (nextH > maxH) {
        nextH = maxH;
        nextW = nextH * aspect;
      } else if (nextH < minH) {
        nextH = minH;
        nextW = nextH * aspect;
      }
      const localDx = activeAnchor === "middle-left" ? newBox.width - nextW : 0;
      const localDy = (oldBox.height - nextH) / 2;
      return shiftRotatedBox(newBox, localDx, localDy, nextW, nextH);
    }
    if (activeAnchor === "top-center" || activeAnchor === "bottom-center") {
      let nextH = clamp(newBox.height, minH, maxH);
      let nextW = nextH * aspect;
      if (nextW > maxW) {
        nextW = maxW;
        nextH = nextW / aspect;
      } else if (nextW < minW) {
        nextW = minW;
        nextH = nextW / aspect;
      }
      const localDx = (oldBox.width - nextW) / 2;
      const localDy = activeAnchor === "top-center" ? newBox.height - nextH : 0;
      return shiftRotatedBox(newBox, localDx, localDy, nextW, nextH);
    }

    if (
      newBox.width < minW ||
      newBox.height < minH ||
      newBox.width > maxW ||
      newBox.height > maxH
    ) {
      const clampedW = clamp(newBox.width, minW, maxW);
      const clampedH = clamp(newBox.height, minH, maxH);
      const fitW = Math.min(clampedW, clampedH * aspect);
      const fitH = fitW / aspect;
      const anchorLeft = Boolean(activeAnchor?.includes("left"));
      const anchorTop = Boolean(activeAnchor?.includes("top"));
      const localDx = anchorLeft ? newBox.width - fitW : 0;
      const localDy = anchorTop ? newBox.height - fitH : 0;
      return shiftRotatedBox(newBox, localDx, localDy, fitW, fitH);
    }
    return newBox;
  }

  const nextW = clamp(newBox.width, minW, maxW);
  const nextH = clamp(newBox.height, minH, maxH);
  if (Math.abs(nextW - newBox.width) < 1e-4 && Math.abs(nextH - newBox.height) < 1e-4) {
    return newBox;
  }
  const anchorLeft = Boolean(activeAnchor?.includes("left"));
  const anchorTop = Boolean(activeAnchor?.includes("top"));
  const localDx = anchorLeft ? newBox.width - nextW : 0;
  const localDy = anchorTop ? newBox.height - nextH : 0;
  return shiftRotatedBox(newBox, localDx, localDy, nextW, nextH);
}

/** Builds the store patch for a barcode object at the end of a Konva Transformer drag. */
export function buildBarcodeTransformUpdate(params: {
  readonly obj: UnifiedBarcodeObject;
  readonly scaleX: number;
  readonly scaleY: number;
  readonly centerXMm: number;
  readonly centerYMm: number;
  readonly rawRotationDeg: number;
  readonly isSingleSelection: boolean;
  readonly activeAnchor: string | null;
  readonly canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm" | "dpi">;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly metrics?: BarcodeBitmapMetrics | null;
}): UnifiedObjectBatchUpdate {
  const {
    obj,
    scaleX,
    scaleY,
    centerXMm,
    centerYMm,
    rawRotationDeg,
    isSingleSelection,
    activeAnchor,
    canvas,
    barcodeTypes,
  } = params;

  const snappedRot = normalizeBarcodeRotation90(rawRotationDeg);
  const safeScaleX = Math.max(0.01, Math.abs(scaleX));
  const safeScaleY = Math.max(0.01, Math.abs(scaleY));

  if (obj.table_group) {
    const nextWidthMm = Math.max(1, obj.width_mm * safeScaleX);
    const nextHeightMm = Math.max(1, obj.height_mm * safeScaleY);
    return {
      id: obj.id,
      patch: {
        x_mm: round3(centerXMm - nextWidthMm / 2),
        y_mm: round3(centerYMm - nextHeightMm / 2),
        width_mm: round3(nextWidthMm),
        height_mm: round3(nextHeightMm),
        rotation_deg: snappedRot,
      },
    };
  }

  const scaleChanged = Math.abs(safeScaleX - 1) > 1e-4 || Math.abs(safeScaleY - 1) > 1e-4;
  if (!scaleChanged || activeAnchor === "rotater") {
    return {
      id: obj.id,
      patch: {
        x_mm: round3(centerXMm - obj.width_mm / 2),
        y_mm: round3(centerYMm - obj.height_mm / 2),
        width_mm: obj.width_mm,
        height_mm: obj.height_mm,
        rotation_deg: snappedRot,
      },
    };
  }

  const metrics = params.metrics !== undefined ? params.metrics : getBarcodeBitmapMetrics(obj.id);
  const headDpi =
    Number.isFinite(params.headDpi) && params.headDpi && params.headDpi > 0
      ? params.headDpi
      : (metrics?.headDpi ?? Math.max(72, canvas.dpi || 360));
  const feedDpi =
    Number.isFinite(params.feedDpi) && params.feedDpi && params.feedDpi > 0
      ? params.feedDpi
      : (metrics?.feedDpi ?? headDpi);

  const rawW = obj.width_mm * safeScaleX;
  const rawH = obj.height_mm * safeScaleY;

  if (isSingleSelection) {
    const edgeFlags = isBarcodeSelectionAnchorEdge(activeAnchor);
    const fixedAnchor = inferFixedBarcodeAnchor(
      obj,
      rawW,
      rawH,
      centerXMm,
      centerYMm,
      activeAnchor,
    );
    const solved = solveBarcodeResize(
      obj,
      metrics,
      {
        widthMm: rawW,
        heightMm: rawH,
        changeWidth: edgeFlags.changeWidth,
        changeHeight: edgeFlags.changeHeight,
        anchor: fixedAnchor,
        rotationDeg: snappedRot,
      },
      { canvas, headDpi, feedDpi, barcodeTypes },
    );
    return { id: obj.id, patch: solved };
  }

  const solved = solveBarcodeResize(
    obj,
    metrics,
    {
      widthMm: rawW,
      heightMm: rawH,
      changeWidth: Math.abs(safeScaleX - 1) > 1e-4,
      changeHeight: Math.abs(safeScaleY - 1) > 1e-4,
      centerMm: { x_mm: centerXMm, y_mm: centerYMm },
      rotationDeg: snappedRot,
    },
    { canvas, headDpi, feedDpi, barcodeTypes },
  );
  return { id: obj.id, patch: solved };
}
