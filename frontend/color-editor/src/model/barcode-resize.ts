import {
  BARCODE_MM_PER_INCH,
  type BarcodeBitmapMetrics,
  type BarcodeResizeAnchor,
  type BarcodeResizePatch,
  type BarcodeSymbologyLike,
  type BarcodeTightBoxPatch,
  computeOnedVerticalPaddingPx,
  dotsToExactBarcodeMm,
  isQuarterTurnRotation,
  isTwoDimensionalSymbology,
  normalizeBarcodeRotation90,
  pxToExactBarcodeBoxMm,
  resolveMinBarHeightDots,
  resolveMinReadableModuleDots,
  resolveModuleDotStep,
} from "./barcode-geometry.ts";
import type {
  UnifiedBarcodeObject,
  UnifiedBarcodeSizeMode,
  UnifiedCanvasSpec,
} from "./unified-schema.ts";

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

function legacyMultiplierForBox(
  obj: Pick<UnifiedBarcodeObject, "width_mm" | "height_mm" | "size_mode" | "rotation_deg">,
  metrics: BarcodeBitmapMetrics,
): number {
  const scale = metrics.headDpi / BARCODE_MM_PER_INCH;
  const boxW = obj.width_mm * scale;
  const boxH = obj.height_mm * scale;
  let mult =
    obj.size_mode === "mm"
      ? boxW + 1e-4 >= metrics.widthPx && boxH + 1e-4 >= metrics.heightPx
        ? 1
        : 0
      : Math.floor(Math.min((boxW + 1e-4) / metrics.widthPx, (boxH + 1e-4) / metrics.heightPx));
  const ratio = metrics.feedDpi / metrics.headDpi;
  const quarter = isQuarterTurnRotation(obj.rotation_deg);
  const unit = metrics.effectiveScale * ratio;
  const feedSpan = (quarter ? metrics.heightPx : metrics.widthPx) * ratio;
  const isInt = (v: number) => Math.abs(v - Math.round(v)) <= 1e-7;
  while (mult > 0 && (!isInt(unit * mult) || !isInt(feedSpan * mult))) mult--;
  return mult;
}

function buildSizingModePatch(params: {
  readonly obj: UnifiedBarcodeObject;
  readonly is2d: boolean;
  readonly nextModuleDots: number;
  readonly nextBarHeightDots: number;
  readonly headDpi: number;
  readonly preferMmMode?: boolean;
}): Pick<
  BarcodeResizePatch,
  "size_mode" | "scale" | "bar_height" | "narrow_bar_mm" | "bar_height_mm"
> {
  const { obj, is2d, nextModuleDots, nextBarHeightDots, headDpi } = params;
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const isMaxi = obj.symbology === "MAXICODE";
  const pxScaleForMaxi =
    isMaxi && nextModuleDots >= 6 && nextModuleDots <= 20 && nextModuleDots % 2 === 0
      ? (nextModuleDots - 6) / 2 + 1
      : null;
  const fitsPxScale = isMaxi ? pxScaleForMaxi !== null : nextModuleDots >= 1 && nextModuleDots <= 8;
  const fitsPxHeight = is2d || (nextBarHeightDots >= 8 && nextBarHeightDots <= 1000);
  const useMm = params.preferMmMode ?? (obj.size_mode === "mm" || !fitsPxScale || !fitsPxHeight);

  if (!useMm && fitsPxScale && fitsPxHeight) {
    return {
      size_mode: "px",
      scale: isMaxi && pxScaleForMaxi !== null ? pxScaleForMaxi : clamp(nextModuleDots, 1, 8),
      bar_height: is2d ? obj.bar_height : clamp(Math.round(nextBarHeightDots), 8, 1000),
    };
  }

  const minNarrowMm = isMaxi ? 0.5 : 0.1;
  const narrowMm = clamp(dotsToExactBarcodeMm(nextModuleDots, safeDpi), minNarrowMm, 25.0);
  const out: {
    size_mode: UnifiedBarcodeSizeMode;
    scale: number;
    bar_height: number;
    narrow_bar_mm: number;
    bar_height_mm?: number;
  } = {
    size_mode: "mm",
    scale: isMaxi && pxScaleForMaxi !== null ? pxScaleForMaxi : clamp(nextModuleDots, 1, 8),
    bar_height: is2d ? obj.bar_height : clamp(Math.round(nextBarHeightDots), 8, 1000),
    narrow_bar_mm: narrowMm,
  };
  if (!is2d) {
    out.bar_height_mm = clamp(dotsToExactBarcodeMm(nextBarHeightDots, safeDpi), 1.0, 1000.0);
  }
  return out;
}

/**
 * Computes the tight-box sync patch for a loaded standalone barcode bitmap.
 * - When `foldLegacyMultiplier` is true (initial open of an old draft/template), folds any
 *   hidden `multiplier > 1` into `scale`/`bar_height` (or `mm`) so the visual size & center stay
 *   unchanged with zero visual jump while snapping the bounding box tight around the symbol.
 * - Returns `null` when the box already matches within `0.02 mm` and no fold is needed.
 */
export function computeBarcodeTightBoxPatch(
  obj: UnifiedBarcodeObject,
  metrics: BarcodeBitmapMetrics,
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  options: {
    readonly foldLegacyMultiplier?: boolean;
    readonly clampIntoCanvas?: boolean;
    readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  } = {},
): BarcodeTightBoxPatch | null {
  if (obj.table_group) return null;
  if (metrics.widthPx <= 0 || metrics.heightPx <= 0 || metrics.headDpi <= 0) return null;

  const is2d = isTwoDimensionalSymbology(obj.symbology, options.barcodeTypes);
  const legacyMult =
    options.foldLegacyMultiplier && obj.size_mode === "px"
      ? legacyMultiplierForBox(obj, metrics)
      : 1;
  const effectiveMult = Math.max(legacyMult, 1);

  const targetWpx = metrics.widthPx * effectiveMult;
  const targetHpx = metrics.heightPx * effectiveMult;
  const nextW = pxToExactBarcodeBoxMm(targetWpx, metrics.headDpi);
  const nextH = pxToExactBarcodeBoxMm(targetHpx, metrics.headDpi);

  const sizeMatches =
    Math.abs(nextW - obj.width_mm) <= 0.02 && Math.abs(nextH - obj.height_mm) <= 0.02;
  if (sizeMatches && effectiveMult === 1) return null;

  const cx = obj.x_mm + obj.width_mm / 2;
  const cy = obj.y_mm + obj.height_mm / 2;
  let nextX = round3(cx - nextW / 2);
  let nextY = round3(cy - nextH / 2);

  if (options.clampIntoCanvas) {
    const quarter = isQuarterTurnRotation(obj.rotation_deg);
    const halfSpanX = (quarter ? nextH : nextW) / 2;
    const halfSpanY = (quarter ? nextW : nextH) / 2;
    const clampedCx =
      halfSpanX * 2 <= canvas.width_mm
        ? clamp(cx, halfSpanX, canvas.width_mm - halfSpanX)
        : canvas.width_mm / 2;
    const clampedCy =
      halfSpanY * 2 <= canvas.height_mm
        ? clamp(cy, halfSpanY, canvas.height_mm - halfSpanY)
        : canvas.height_mm / 2;
    nextX = round3(clampedCx - nextW / 2);
    nextY = round3(clampedCy - nextH / 2);
  }

  if (effectiveMult > 1) {
    const nextModuleDots = Math.min(128, Math.max(1, metrics.effectiveScale * effectiveMult));
    const nextBarH = Math.max(
      8,
      Math.round((metrics.effectiveHeightPx || obj.bar_height || 60) * effectiveMult),
    );
    const modePatch = buildSizingModePatch({
      obj,
      is2d,
      nextModuleDots,
      nextBarHeightDots: nextBarH,
      headDpi: metrics.headDpi,
    });
    return {
      x_mm: nextX,
      y_mm: nextY,
      width_mm: nextW,
      height_mm: nextH,
      ...modePatch,
    };
  }

  return {
    x_mm: nextX,
    y_mm: nextY,
    width_mm: nextW,
    height_mm: nextH,
  };
}

function estimateFallbackMetrics(
  obj: UnifiedBarcodeObject,
  headDpi: number,
  feedDpi: number,
  is2d: boolean,
): BarcodeBitmapMetrics {
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const effectiveScale =
    obj.size_mode === "mm" && obj.narrow_bar_mm
      ? Math.max(1, Math.round((obj.narrow_bar_mm * safeDpi) / BARCODE_MM_PER_INCH))
      : obj.symbology === "MAXICODE"
        ? 6 + (Math.max(1, obj.scale) - 1) * 2
        : Math.max(1, Math.round(obj.scale || 3));
  const widthPx = Math.max(
    effectiveScale,
    Math.round((obj.width_mm * safeDpi) / BARCODE_MM_PER_INCH),
  );
  const heightPx = Math.max(
    effectiveScale,
    Math.round((obj.height_mm * safeDpi) / BARCODE_MM_PER_INCH),
  );
  const effectiveHeightPx = is2d
    ? heightPx
    : obj.size_mode === "mm" && obj.bar_height_mm
      ? Math.max(8, Math.round((obj.bar_height_mm * safeDpi) / BARCODE_MM_PER_INCH))
      : Math.max(8, Math.round(obj.bar_height || 60));
  return { widthPx, heightPx, effectiveScale, effectiveHeightPx, headDpi: safeDpi, feedDpi };
}

function positionForAnchor(
  obj: Pick<UnifiedBarcodeObject, "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg">,
  nextW: number,
  nextH: number,
  anchor: BarcodeResizeAnchor,
  explicitCenter?: { readonly x_mm: number; readonly y_mm: number },
): { readonly x_mm: number; readonly y_mm: number } {
  if (explicitCenter) {
    return {
      x_mm: round3(explicitCenter.x_mm - nextW / 2),
      y_mm: round3(explicitCenter.y_mm - nextH / 2),
    };
  }
  const oldCx = obj.x_mm + obj.width_mm / 2;
  const oldCy = obj.y_mm + obj.height_mm / 2;
  if (anchor === "center") {
    return { x_mm: round3(oldCx - nextW / 2), y_mm: round3(oldCy - nextH / 2) };
  }
  let fx = 0;
  let fy = 0;
  if (anchor === "top-left") {
    fx = -0.5;
    fy = -0.5;
  } else if (anchor === "top-right") {
    fx = 0.5;
    fy = -0.5;
  } else if (anchor === "bottom-left") {
    fx = -0.5;
    fy = 0.5;
  } else if (anchor === "bottom-right") {
    fx = 0.5;
    fy = 0.5;
  } else if (anchor === "middle-left") {
    fx = -0.5;
  } else if (anchor === "middle-right") {
    fx = 0.5;
  } else if (anchor === "top-center") {
    fy = -0.5;
  } else if (anchor === "bottom-center") {
    fy = 0.5;
  }
  const rad = (normalizeBarcodeRotation90(obj.rotation_deg) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const dw = obj.width_mm - nextW;
  const dh = obj.height_mm - nextH;
  const localDx = fx * dw;
  const localDy = fy * dh;
  const nextCx = oldCx + localDx * cos - localDy * sin;
  const nextCy = oldCy + localDx * sin + localDy * cos;
  return { x_mm: round3(nextCx - nextW / 2), y_mm: round3(nextCy - nextH / 2) };
}

/**
 * Solves barcode scaling (corner/edge handle drag, Inspector W/H edit, group scale, equalize size)
 * with exact integer device-dot module alignment, proportional 2D scaling, free 1D bar height,
 * readable lower bounds, and label upper bounds.
 */
export function solveBarcodeResize(
  obj: UnifiedBarcodeObject,
  metrics: BarcodeBitmapMetrics | null,
  target: {
    readonly widthMm: number;
    readonly heightMm: number;
    readonly changeWidth: boolean;
    readonly changeHeight: boolean;
    readonly anchor?: BarcodeResizeAnchor;
    readonly centerMm?: { readonly x_mm: number; readonly y_mm: number };
    readonly rotationDeg?: number;
  },
  context: {
    readonly canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">;
    readonly headDpi: number;
    readonly feedDpi?: number;
    readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
    readonly maxBoundsMm?: { readonly width_mm: number; readonly height_mm: number };
  },
): BarcodeResizePatch {
  const headDpi = Number.isFinite(context.headDpi) && context.headDpi > 0 ? context.headDpi : 360;
  const feedDpi =
    Number.isFinite(context.feedDpi) && context.feedDpi && context.feedDpi > 0
      ? context.feedDpi
      : headDpi;
  const is2d = isTwoDimensionalSymbology(obj.symbology, context.barcodeTypes);
  const m =
    metrics && metrics.widthPx > 0 && metrics.heightPx > 0
      ? metrics
      : estimateFallbackMetrics(obj, headDpi, feedDpi, is2d);

  const rotationDeg = normalizeBarcodeRotation90(target.rotationDeg ?? obj.rotation_deg);
  const quarter = isQuarterTurnRotation(rotationDeg);
  const maxBounds = context.maxBoundsMm ?? context.canvas;
  const maxLocalWMm = Math.max(1, quarter ? maxBounds.height_mm : maxBounds.width_mm);
  const maxLocalHMm = Math.max(1, quarter ? maxBounds.width_mm : maxBounds.height_mm);
  const maxLocalWPx = Math.floor((maxLocalWMm * headDpi) / BARCODE_MM_PER_INCH);
  const maxLocalHPx = Math.floor((maxLocalHMm * headDpi) / BARCODE_MM_PER_INCH);

  const curScale = Math.max(1, m.effectiveScale);
  const modulesW = Math.max(1, m.widthPx / curScale);
  const modulesH = Math.max(1, m.heightPx / curScale);
  const wideRatio =
    typeof obj.options?.wide_ratio === "number" ? obj.options.wide_ratio : undefined;
  const step = resolveModuleDotStep({
    headDpi,
    feedDpi,
    wideRatio,
    symbology: obj.symbology,
    sizeMode: obj.size_mode,
  });

  if (is2d) {
    const rawTargetWPx = (Math.max(0.5, target.widthMm) * headDpi) / BARCODE_MM_PER_INCH;
    const rawTargetHPx = (Math.max(0.5, target.heightMm) * headDpi) / BARCODE_MM_PER_INCH;
    const rawScale =
      target.changeWidth && !target.changeHeight
        ? rawTargetWPx / modulesW
        : !target.changeWidth && target.changeHeight
          ? rawTargetHPx / modulesH
          : Math.min(rawTargetWPx / modulesW, rawTargetHPx / modulesH);

    const maxFitDots = Math.min(
      128,
      Math.floor(Math.min(maxLocalWPx / modulesW, maxLocalHPx / modulesH) / step) * step,
    );
    const minDots = resolveMinReadableModuleDots({
      symbology: obj.symbology,
      headDpi,
      step,
      sizeMode: obj.size_mode,
      maxFittingDots: maxFitDots,
    });
    const upperDots = Math.max(minDots, maxFitDots);
    const quantized = Math.round(rawScale / step) * step;
    const nextModuleDots = clamp(quantized, minDots, upperDots);

    const nextWpx = Math.max(1, Math.round(modulesW * nextModuleDots));
    const nextHpx = Math.max(1, Math.round(modulesH * nextModuleDots));
    const nextW = pxToExactBarcodeBoxMm(nextWpx, headDpi);
    const nextH = pxToExactBarcodeBoxMm(nextHpx, headDpi);
    const pos = positionForAnchor(
      { ...obj, rotation_deg: rotationDeg },
      nextW,
      nextH,
      target.anchor ?? "center",
      target.centerMm,
    );
    const modePatch = buildSizingModePatch({
      obj,
      is2d: true,
      nextModuleDots,
      nextBarHeightDots: obj.bar_height,
      headDpi,
    });
    return {
      ...pos,
      width_mm: nextW,
      height_mm: nextH,
      rotation_deg: rotationDeg,
      ...modePatch,
    };
  }

  const textLen = Math.max(1, obj.content.length);
  const curBarH = Math.max(
    8,
    m.effectiveHeightPx > 0
      ? m.effectiveHeightPx
      : m.heightPx - computeOnedVerticalPaddingPx(curScale, obj.include_text, textLen, m.widthPx),
  );
  const maxFitScale = Math.min(128, Math.floor(maxLocalWPx / modulesW / step) * step);
  const minDots = resolveMinReadableModuleDots({
    symbology: obj.symbology,
    headDpi,
    step,
    sizeMode: obj.size_mode,
    maxFittingDots: maxFitScale,
  });
  const upperDots = Math.max(minDots, maxFitScale);

  let nextModuleDots = curScale;
  if (target.changeWidth) {
    const rawTargetWPx = (Math.max(0.5, target.widthMm) * headDpi) / BARCODE_MM_PER_INCH;
    const quantized = Math.round(rawTargetWPx / modulesW / step) * step;
    nextModuleDots = clamp(quantized, minDots, upperDots);
  }

  const nextWpx = Math.max(1, Math.round(modulesW * nextModuleDots));
  const nextPadH = computeOnedVerticalPaddingPx(nextModuleDots, obj.include_text, textLen, nextWpx);
  const maxAvailBarH = Math.max(8, maxLocalHPx - nextPadH);
  const minBarH = resolveMinBarHeightDots(obj.symbology, nextModuleDots, headDpi, maxAvailBarH);
  const maxBarH = Math.max(minBarH, Math.min(4000, maxAvailBarH));

  let nextBarH = clamp(curBarH, minBarH, maxBarH);
  if (target.changeHeight) {
    const rawTargetHPx = (Math.max(0.5, target.heightMm) * headDpi) / BARCODE_MM_PER_INCH;
    nextBarH = clamp(Math.round(rawTargetHPx - nextPadH), minBarH, maxBarH);
  }

  const nextHpx = nextBarH + nextPadH;
  const nextW = pxToExactBarcodeBoxMm(nextWpx, headDpi);
  const nextH = pxToExactBarcodeBoxMm(nextHpx, headDpi);
  const pos = positionForAnchor(
    { ...obj, rotation_deg: rotationDeg },
    nextW,
    nextH,
    target.anchor ?? "center",
    target.centerMm,
  );
  const modePatch = buildSizingModePatch({
    obj,
    is2d: false,
    nextModuleDots,
    nextBarHeightDots: nextBarH,
    headDpi,
  });
  return {
    ...pos,
    width_mm: nextW,
    height_mm: nextH,
    rotation_deg: rotationDeg,
    ...modePatch,
  };
}

/** Fits a barcode cleanly inside `boxMm` (e.g. printable safe area) at max integer module dots. */
export function solveBarcodeFitToBox(
  obj: UnifiedBarcodeObject,
  metrics: BarcodeBitmapMetrics | null,
  boxMm: {
    readonly x_mm: number;
    readonly y_mm: number;
    readonly width_mm: number;
    readonly height_mm: number;
  },
  context: {
    readonly canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">;
    readonly headDpi: number;
    readonly feedDpi?: number;
    readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  },
): BarcodeResizePatch {
  const quarter = isQuarterTurnRotation(obj.rotation_deg);
  const targetLocalW = quarter ? boxMm.height_mm : boxMm.width_mm;
  const targetLocalH = quarter ? boxMm.width_mm : boxMm.height_mm;
  return solveBarcodeResize(
    obj,
    metrics,
    {
      widthMm: targetLocalW,
      heightMm: targetLocalH,
      changeWidth: true,
      changeHeight: true,
      centerMm: {
        x_mm: boxMm.x_mm + boxMm.width_mm / 2,
        y_mm: boxMm.y_mm + boxMm.height_mm / 2,
      },
    },
    {
      ...context,
      maxBoundsMm: { width_mm: boxMm.width_mm, height_mm: boxMm.height_mm },
    },
  );
}
