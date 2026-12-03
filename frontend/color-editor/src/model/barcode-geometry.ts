import type { UnifiedBarcodeSizeMode, UnifiedCanvasSpec } from "./unified-schema.ts";

export const BARCODE_MM_PER_INCH = 25.4;

export const TWO_D_BARCODE_SYMBOLOGIES: ReadonlySet<string> = new Set([
  "QR_CODE",
  "MICRO_QR_CODE",
  "RMQR_CODE",
  "QR_CODE_MODEL_1",
  "DATA_MATRIX",
  "PDF_417",
  "MICRO_PDF_417",
  "MAXICODE",
  "AZTEC",
]);

export const SQUARE_2D_BARCODE_SYMBOLOGIES: ReadonlySet<string> = new Set([
  "QR_CODE",
  "MICRO_QR_CODE",
  "QR_CODE_MODEL_1",
  "DATA_MATRIX",
  "MAXICODE",
  "AZTEC",
]);

export interface BarcodeSymbologyLike {
  readonly id: string;
  readonly two_dimensional?: boolean;
}

export interface BarcodeBitmapMetrics {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly effectiveScale: number;
  readonly effectiveHeightPx: number;
  readonly headDpi: number;
  readonly feedDpi: number;
}

export type BarcodeResizeAnchor =
  | "center"
  | "top-left"
  | "top-right"
  | "bottom-left"
  | "bottom-right"
  | "middle-left"
  | "middle-right"
  | "top-center"
  | "bottom-center";

export interface BarcodeResizePatch {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly size_mode: UnifiedBarcodeSizeMode;
  readonly scale: number;
  readonly bar_height: number;
  readonly narrow_bar_mm?: number;
  readonly bar_height_mm?: number;
  readonly rotation_deg?: number;
}

export interface BarcodeTightBoxPatch {
  readonly x_mm?: number;
  readonly y_mm?: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly size_mode?: UnifiedBarcodeSizeMode;
  readonly scale?: number;
  readonly bar_height?: number;
  readonly narrow_bar_mm?: number;
  readonly bar_height_mm?: number;
}

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round4 = (v: number): number => Math.round(v * 10000) / 10000;

export function isTwoDimensionalSymbology(
  symbology: string,
  barcodeTypes?: readonly BarcodeSymbologyLike[],
): boolean {
  const spec = barcodeTypes?.find((item) => item.id === symbology);
  if (spec && typeof spec.two_dimensional === "boolean") {
    return spec.two_dimensional;
  }
  return TWO_D_BARCODE_SYMBOLOGIES.has(symbology);
}

export function isSquareTwoDimensionalSymbology(symbology: string, dmShape?: string): boolean {
  if (symbology === "DATA_MATRIX" && dmShape === "rectangle") return false;
  return SQUARE_2D_BARCODE_SYMBOLOGIES.has(symbology);
}

/** Snaps any angle to the nearest 90° step in `{-90, 0, 90, 180}`. */
export function normalizeBarcodeRotation90(deg: number): number {
  if (!Number.isFinite(deg)) return 0;
  const q = (((Math.round(deg / 90) % 4) + 4) % 4) as 0 | 1 | 2 | 3;
  if (q === 0) return 0;
  if (q === 1) return 90;
  if (q === 2) return 180;
  return -90;
}

export function isQuarterTurnRotation(deg: number): boolean {
  const norm = normalizeBarcodeRotation90(deg);
  return norm === 90 || norm === -90;
}

/** Converts integer device pixels into exact 3-decimal ceiling mm so `mm * dpi / 25.4 >= px`. */
export function pxToExactBarcodeBoxMm(px: number, headDpi: number): number {
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const safePx = Math.max(1, Math.round(px));
  return Math.max(0.1, Math.ceil(((safePx * BARCODE_MM_PER_INCH) / safeDpi) * 1000) / 1000);
}

/** Converts integer device dots into exact 4-decimal mm so `Math.round(mm * dpi / 25.4) === dots`. */
export function dotsToExactBarcodeMm(dots: number, headDpi: number): number {
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const safeDots = Math.max(1, Math.round(dots));
  return round4((safeDots * BARCODE_MM_PER_INCH) / safeDpi);
}

function gcd(a: number, b: number): number {
  let x = Math.abs(a);
  let y = Math.abs(b);
  while (y !== 0) {
    const t = x % y;
    x = y;
    y = t;
  }
  return x || 1;
}

function lcm(a: number, b: number): number {
  return Math.max(1, Math.round((a * b) / gcd(a, b)));
}

/**
 * Computes the smallest integer dot increment for a module/narrow bar that satisfies:
 * - Harmonic feed/head DPI alignment (e.g. `180/360 = 0.5` -> step `2`);
 * - `wide_ratio === 2.5` even narrow-bar requirement (`src/barcodes/oned.rs`);
 * - MaxiCode even cell-width requirement in `mm` mode.
 */
export function resolveModuleDotStep(params: {
  readonly headDpi: number;
  readonly feedDpi?: number;
  readonly wideRatio?: number;
  readonly symbology?: string;
  readonly sizeMode?: UnifiedBarcodeSizeMode;
}): number {
  const head = Number.isFinite(params.headDpi) && params.headDpi > 0 ? params.headDpi : 360;
  const feed =
    Number.isFinite(params.feedDpi) && params.feedDpi && params.feedDpi > 0 ? params.feedDpi : head;
  let step = 1;
  const ratio = feed / head;
  if (Math.abs(ratio - 1) > 1e-6 && Math.abs(ratio * 2 - Math.round(ratio * 2)) <= 1e-6) {
    const twice = Math.round(ratio * 2);
    if (twice % 2 !== 0) step = lcm(step, 2);
  }
  if (params.wideRatio !== undefined && Math.abs(params.wideRatio - 2.5) < 1e-9) {
    step = lcm(step, 2);
  }
  if (params.symbology === "MAXICODE") {
    step = lcm(step, 2);
  }
  return step;
}

/** Minimum scannable module/narrow-bar width in device dots. */
export function resolveMinReadableModuleDots(params: {
  readonly symbology: string;
  readonly headDpi: number;
  readonly step: number;
  readonly sizeMode: UnifiedBarcodeSizeMode;
  readonly maxFittingDots?: number;
}): number {
  const safeDpi = Number.isFinite(params.headDpi) && params.headDpi > 0 ? params.headDpi : 360;
  const step = Math.max(1, Math.round(params.step));
  if (params.symbology === "MAXICODE") {
    const minPx = Math.max(6, Math.ceil((0.5 * safeDpi) / BARCODE_MM_PER_INCH));
    return Math.ceil(minPx / step) * step;
  }
  const readableMm = params.sizeMode === "mm" ? 0.12 : 0.12;
  const minFromMm = Math.max(1, Math.ceil((readableMm * safeDpi) / BARCODE_MM_PER_INCH));
  let minDots = Math.ceil(minFromMm / step) * step;
  if (
    params.maxFittingDots !== undefined &&
    params.maxFittingDots >= step &&
    minDots > params.maxFittingDots
  ) {
    // Allow narrowing down to 1 step on ultra-narrow tapes (e.g. 6 mm) when 0.12 mm cannot fit.
    const floorDots =
      params.sizeMode === "mm"
        ? Math.ceil(Math.ceil((0.1 * safeDpi) / BARCODE_MM_PER_INCH) / step) * step
        : step;
    minDots = Math.max(floorDots, Math.floor(params.maxFittingDots / step) * step);
  }
  return Math.max(step, minDots);
}

/** Minimum 1D / GS1 DataBar bar height in device dots matching backend symbology rules. */
export function resolveMinBarHeightDots(
  symbology: string,
  moduleDots: number,
  headDpi: number,
  maxFittingDots?: number,
): number {
  const m = Math.max(1, Math.round(moduleDots));
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  let minH: number;
  switch (symbology) {
    case "GS1_DATABAR_OMNIDIRECTIONAL":
      minH = 33 * m;
      break;
    case "GS1_DATABAR_TRUNCATED":
    case "GS1_DATABAR_STACKED":
      minH = 13 * m;
      break;
    case "GS1_DATABAR_STACKED_OMNIDIRECTIONAL":
      minH = 69 * m;
      break;
    case "GS1_DATABAR_LIMITED":
      minH = 10 * m;
      break;
    case "GS1_DATABAR_EXPANDED":
    case "GS1_DATABAR_EXPANDED_STACKED":
      minH = 34 * m;
      break;
    default: {
      const twoMmDots = Math.ceil((2.0 * safeDpi) / BARCODE_MM_PER_INCH);
      minH = Math.max(12, twoMmDots);
      if (maxFittingDots !== undefined && maxFittingDots >= 8 && minH > maxFittingDots) {
        minH = Math.max(8, Math.floor(maxFittingDots));
      }
      break;
    }
  }
  return Math.max(8, minH);
}

/** Mirrors `src/barcodes.rs::oned_quiet_y` + `src/barcodes/oned.rs::append_hri_caption`. */
export function computeOnedVerticalPaddingPx(
  moduleDots: number,
  includeText: boolean,
  textLen = 8,
  barsWidthPx = 0,
): number {
  const m = Math.max(1, Math.round(moduleDots));
  const quietY = clamp(m * 2, 2, 6);
  if (!includeText || textLen <= 0) {
    return quietY * 2;
  }
  const maxFontScale = clamp(m, 1, 3);
  let fontScale = 1;
  if (barsWidthPx > 0) {
    for (let cand = maxFontScale; cand >= 1; cand--) {
      if (textLen * 6 * cand + 4 <= barsWidthPx) {
        fontScale = cand;
        break;
      }
    }
  } else {
    fontScale = maxFontScale;
  }
  const textH = 7 * fontScale;
  return quietY + quietY + textH + quietY;
}

/** Checks whether the rotated symbol's physical dimensions exceed the label canvas. */
export function doesBarcodeExceedCanvas(
  widthPx: number,
  heightPx: number,
  rotationDeg: number,
  headDpi: number,
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
): boolean {
  const safeDpi = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const wMm = (widthPx * BARCODE_MM_PER_INCH) / safeDpi;
  const hMm = (heightPx * BARCODE_MM_PER_INCH) / safeDpi;
  const quarter = isQuarterTurnRotation(rotationDeg);
  const rotW = quarter ? hMm : wMm;
  const rotH = quarter ? wMm : hMm;
  return rotW > canvas.width_mm + 0.05 || rotH > canvas.height_mm + 0.05;
}

/**
 * Estimates initial barcode parameters and exact tight box dimensions for fresh insertion
 * so the newly created barcode sits comfortably inside `contentBoxMm` with `multiplier === 1`.
 */
export function estimateInitialBarcodeSetup(
  symbology: string,
  content: string,
  dpi: number,
  contentBoxMm: { readonly width_mm: number; readonly height_mm: number },
): {
  readonly scale: number;
  readonly bar_height: number;
  readonly include_text: boolean;
  readonly width_mm: number;
  readonly height_mm: number;
} {
  const safeDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 360;
  const boxWPx = Math.max(
    16,
    Math.floor((Math.max(1, contentBoxMm.width_mm) * safeDpi) / BARCODE_MM_PER_INCH),
  );
  const boxHPx = Math.max(
    16,
    Math.floor((Math.max(1, contentBoxMm.height_mm) * safeDpi) / BARCODE_MM_PER_INCH),
  );
  const is2d = isTwoDimensionalSymbology(symbology);

  if (is2d) {
    // Default QR "12345678" is V1 (21) + 4X quiet each side (8) = 29 modules.
    const modules =
      symbology === "MICRO_QR_CODE"
        ? 17
        : symbology === "DATA_MATRIX"
          ? 14
          : symbology === "AZTEC"
            ? 17
            : symbology === "MAXICODE"
              ? 35
              : 29;
    const maxSideMm = Math.min(16, contentBoxMm.width_mm * 0.85, contentBoxMm.height_mm * 0.88);
    const targetSidePx = Math.min(
      boxWPx,
      boxHPx,
      Math.max(modules, Math.floor((maxSideMm * safeDpi) / BARCODE_MM_PER_INCH)),
    );
    const maxScale = Math.max(1, Math.min(8, Math.floor(Math.min(boxWPx, boxHPx) / modules)));
    let scale = clamp(Math.floor(targetSidePx / modules), 1, maxScale);
    // Prefer even scale at 360+ dpi when it stays well-proportioned so 180x360 fast mode aligns too.
    if (safeDpi >= 360 && scale >= 4 && scale % 2 === 1 && scale - 1 >= 2) {
      scale -= 1;
    }
    const sidePx = symbology === "MAXICODE" ? modules * (6 + (scale - 1) * 2) : modules * scale;
    const sideMm = pxToExactBarcodeBoxMm(sidePx, safeDpi);
    return {
      scale,
      bar_height: 50,
      include_text: false,
      width_mm: Math.min(contentBoxMm.width_mm, sideMm),
      height_mm: Math.min(contentBoxMm.height_mm, sideMm),
    };
  }

  // Default CODE_128 "12345678" uses Code 128C: 79 bar modules + symmetric 10X quiet zones = 99 modules.
  const digitsOnly = /^\d+$/.test(content) && content.length % 2 === 0;
  const approxDataMods = digitsOnly
    ? 35 + Math.ceil(content.length / 2) * 11
    : 35 + Math.max(4, content.length) * 11;
  const totalMods = approxDataMods + 20;
  const maxWidthMm = Math.min(34, contentBoxMm.width_mm * 0.85);
  const targetWPx = Math.min(boxWPx, Math.floor((maxWidthMm * safeDpi) / BARCODE_MM_PER_INCH));
  const maxScaleW = Math.max(1, Math.min(8, Math.floor(boxWPx / totalMods)));
  let scale = clamp(Math.floor(targetWPx / totalMods), 1, maxScaleW);
  while (scale > 1) {
    const minH = computeOnedVerticalPaddingPx(scale, false) + 12;
    if (minH <= boxHPx) break;
    scale -= 1;
  }

  const widthPx = totalMods * scale;
  const padWithText = computeOnedVerticalPaddingPx(scale, true, content.length, widthPx);
  const padNoText = computeOnedVerticalPaddingPx(scale, false);
  const maxTargetHeightPx = Math.min(
    boxHPx,
    Math.floor((Math.min(14, contentBoxMm.height_mm * 0.82) * safeDpi) / BARCODE_MM_PER_INCH),
  );
  const availWithText = boxHPx - padWithText;
  const includeText = availWithText >= 20 && maxTargetHeightPx - padWithText >= 16;
  const pad = includeText ? padWithText : padNoText;
  const desiredBarH = Math.min(
    Math.floor((Math.min(10, contentBoxMm.height_mm * 0.55) * safeDpi) / BARCODE_MM_PER_INCH),
    maxTargetHeightPx - pad,
  );
  const barHeight = clamp(desiredBarH, 8, Math.max(8, Math.min(1000, boxHPx - pad)));
  const totalHPx = barHeight + pad;

  return {
    scale,
    bar_height: barHeight,
    include_text: includeText,
    width_mm: pxToExactBarcodeBoxMm(widthPx, safeDpi),
    height_mm: pxToExactBarcodeBoxMm(totalHPx, safeDpi),
  };
}
