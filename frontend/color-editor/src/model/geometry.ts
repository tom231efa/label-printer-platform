import type { CanvasOrientation, CanvasSpec, Vc500wPrintMode } from "./schema.ts";

export const MM_PER_INCH = 25.4;
export const PT_PER_INCH = 72;

export const VC500W_MAX_LENGTH_INCHES = 17.0;
export const VC500W_MAX_LENGTH_MM = VC500W_MAX_LENGTH_INCHES * MM_PER_INCH; // 431.8 mm
export const VC500W_DEFAULT_CROSSWEB_DPI = 320;
export const VC500W_DEFAULT_VIVID_LPI = 317;
export const VC500W_DEFAULT_COLOR_LPI = 264;
export const VC500W_OVERPRINT_MARGIN_PER_SIDE_INCHES = 0.02;
export const VC500W_MAX_EFFECTIVE_WIDTH_INCHES = 2.0;

export const VC500W_ROLL_WIDTHS_MM = [9, 12, 19, 25, 50] as const;
export type Vc500wRollWidthMm = (typeof VC500W_ROLL_WIDTHS_MM)[number];

export interface Vc500wRollSpec {
  readonly nominalWidthMm: Vc500wRollWidthMm;
  readonly cassetteType: "3/8" | "1/2" | "3/4" | "1" | "2";
  readonly inchValue: number;
  readonly minLengthMm: number;
  readonly maxLengthMm: number;
  readonly overprintMarginPerSideInches: number;
}

/**
 * VC-500W CZ roll specifications derived from official application behavior.
 * Rolls 9-25 mm add 0.02" overprint margin on each side (+0.04" total);
 * the 50 mm roll is clamped to 2.0" effective width with zero extra margin.
 */
export const VC500W_ROLL_SPECS: readonly Vc500wRollSpec[] = [
  {
    nominalWidthMm: 9,
    cassetteType: "3/8",
    inchValue: 0.375,
    minLengthMm: 16.0,
    maxLengthMm: VC500W_MAX_LENGTH_MM,
    overprintMarginPerSideInches: VC500W_OVERPRINT_MARGIN_PER_SIDE_INCHES,
  },
  {
    nominalWidthMm: 12,
    cassetteType: "1/2",
    inchValue: 0.5,
    minLengthMm: 16.0,
    maxLengthMm: VC500W_MAX_LENGTH_MM,
    overprintMarginPerSideInches: VC500W_OVERPRINT_MARGIN_PER_SIDE_INCHES,
  },
  {
    nominalWidthMm: 19,
    cassetteType: "3/4",
    inchValue: 0.75,
    minLengthMm: 19.0,
    maxLengthMm: VC500W_MAX_LENGTH_MM,
    overprintMarginPerSideInches: VC500W_OVERPRINT_MARGIN_PER_SIDE_INCHES,
  },
  {
    nominalWidthMm: 25,
    cassetteType: "1",
    inchValue: 1.0,
    minLengthMm: 25.4,
    maxLengthMm: VC500W_MAX_LENGTH_MM,
    overprintMarginPerSideInches: VC500W_OVERPRINT_MARGIN_PER_SIDE_INCHES,
  },
  {
    nominalWidthMm: 50,
    cassetteType: "2",
    inchValue: 50 / MM_PER_INCH,
    minLengthMm: 50.0,
    maxLengthMm: VC500W_MAX_LENGTH_MM,
    overprintMarginPerSideInches: 0,
  },
];

export const QL_BICOLOR_WIDTH_MM = 62;
export const QL_BICOLOR_DPI = 300;
export const QL_BICOLOR_HEAD_PINS = 720;
export const QL_BICOLOR_PRINTABLE_PINS = 696;
export const QL_BICOLOR_LEFT_MARGIN_PINS = 12;
export const QL_BICOLOR_RIGHT_MARGIN_PINS = 12;
export const QL_BICOLOR_DEFAULT_FEED_MARGIN_DOTS = 35;
export const QL_BICOLOR_MIN_LENGTH_DOTS = 150;
export const QL_BICOLOR_MAX_LENGTH_DOTS = 11_811;
export const QL_BICOLOR_MIN_LENGTH_MM = 12.7; // 150 / 300 * 25.4
export const QL_BICOLOR_MAX_LENGTH_MM = 1000.0; // 11811 / 300 * 25.4 = 1000.00 mm

export interface Vc500wDeviceResolution {
  crosswebDpi: number;
  lpi: number;
}

export interface Vc500wGeometryInput {
  rollWidthMm: Vc500wRollWidthMm;
  lengthMm: number;
  orientation: CanvasOrientation;
  resolution?: Vc500wDeviceResolution;
  /** Installed cassette roll width; defaults to rollWidthMm when omitted. */
  cassetteWidthMm?: Vc500wRollWidthMm;
}

export interface BleedEdgesMm {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface Vc500wGeometryResult {
  roll: Vc500wRollSpec;
  cassetteRoll: Vc500wRollSpec;
  orientation: CanvasOrientation;
  crosswebDpi: number;
  feedLpi: number;
  baseDpi: number;
  inchWidth: number;
  effectiveWidthInches: number;
  overprintMarginPerSideInches: number;
  overprintMarginPerSideMm: number;
  lengthInches: number;
  /** Physical wire-protocol RGB24 width along print head (floored per official app behavior). */
  wireWidthPx: number;
  /** Physical wire-protocol RGB24 height along feed direction (floored per official app behavior). */
  wireHeightPx: number;
  /** Exact rawrgb payload byte length = wireWidthPx * wireHeightPx * 3. */
  rawRgbByteLength: number;
  /** Logical canvas dimensions in mm as displayed in the editor for the active orientation. */
  canvasWidthMm: number;
  canvasHeightMm: number;
  /** Square-pixel canvas export dimensions in px before backend anisotropic scaling/rotation. */
  exportWidthPx: number;
  exportHeightPx: number;
  /** Whether the horizontal canvas must be rotated 90 degrees clockwise before printing. */
  rotateCw90ForPrint: boolean;
  /** Overprint bleed margins mapped to editor canvas edges according to orientation. */
  bleedMm: BleedEdgesMm;
}

export interface Vc500wWireSize {
  baseDpi: number;
  wireWidthPx: number;
  wireHeightPx: number;
  rawRgbByteLength: number;
  rotateCw90ForPrint: boolean;
}

export interface QlBicolorGeometryInput {
  lengthMm: number;
  orientation: CanvasOrientation;
  feedMarginDots?: number;
  /** Override cross-feed printable dots from backend capabilities (696 for QL-8xx, 697 for QL-21xx). */
  printablePins?: number;
}

export interface QlBicolorGeometryResult {
  widthMm: number;
  lengthMm: number;
  orientation: CanvasOrientation;
  dpi: number;
  printableWidthPx: number;
  feedLengthPx: number;
  feedMarginDots: number;
  maxPrintableFeedDots: number;
  canvasWidthMm: number;
  canvasHeightMm: number;
  exportWidthPx: number;
  exportHeightPx: number;
  rotateForPrint: boolean;
}

export function mmToInches(mm: number): number {
  return mm / MM_PER_INCH;
}

export function inchesToMm(inches: number): number {
  return inches * MM_PER_INCH;
}

export function mmToPx(mm: number, dpi: number): number {
  return (mm / MM_PER_INCH) * dpi;
}

export function pxToMm(px: number, dpi: number): number {
  return (px / dpi) * MM_PER_INCH;
}

export function ptToMm(pt: number): number {
  return (pt / PT_PER_INCH) * MM_PER_INCH;
}

export function mmToPt(mm: number): number {
  return (mm / MM_PER_INCH) * PT_PER_INCH;
}

export function ptToPx(pt: number, dpi: number): number {
  return (pt / PT_PER_INCH) * dpi;
}

export function findVc500wRollByWidth(widthMm: number): Vc500wRollSpec | undefined {
  return VC500W_ROLL_SPECS.find((spec) => spec.nominalWidthMm === widthMm);
}

export function findVc500wRollByCassetteType(cassetteType: string): Vc500wRollSpec | undefined {
  return VC500W_ROLL_SPECS.find((spec) => spec.cassetteType === cassetteType.trim());
}

export function isValidVc500wRollWidth(widthMm: number): widthMm is Vc500wRollWidthMm {
  return findVc500wRollByWidth(widthMm) !== undefined;
}

export function defaultVc500wResolution(mode: Vc500wPrintMode = "vivid"): Vc500wDeviceResolution {
  return {
    crosswebDpi: VC500W_DEFAULT_CROSSWEB_DPI,
    lpi: mode === "color" ? VC500W_DEFAULT_COLOR_LPI : VC500W_DEFAULT_VIVID_LPI,
  };
}

/**
 * Returns the logical display width and height of the canvas in mm.
 * In horizontal orientation, length runs along X and roll width along Y.
 * In vertical orientation, roll width runs along X and length along Y.
 */
export function getCanvasDisplaySizeMm(
  canvas: Pick<CanvasSpec, "width_mm" | "length_mm" | "orientation">,
): { widthMm: number; heightMm: number } {
  if (canvas.orientation === "horizontal") {
    return { widthMm: canvas.length_mm, heightMm: canvas.width_mm };
  }
  return { widthMm: canvas.width_mm, heightMm: canvas.length_mm };
}

export function getSafeAreaRectMm(
  canvas: Pick<CanvasSpec, "width_mm" | "length_mm" | "orientation" | "margin_mm">,
): { xMm: number; yMm: number; widthMm: number; heightMm: number } {
  const display = getCanvasDisplaySizeMm(canvas);
  const { top, right, bottom, left } = canvas.margin_mm;
  return {
    xMm: left,
    yMm: top,
    widthMm: Math.max(0, display.widthMm - left - right),
    heightMm: Math.max(0, display.heightMm - top - bottom),
  };
}

/**
 * Computes VC-500W wire-protocol destination pixel dimensions from a concrete source bitmap
 * size using the official application anisotropic scaling and overprint margin formula.
 */
export function computeVc500wWireSizeFromSource(params: {
  srcWidthPx: number;
  srcHeightPx: number;
  rollWidthMm: Vc500wRollWidthMm;
  cassetteWidthMm?: Vc500wRollWidthMm;
  orientation: CanvasOrientation;
  resolution?: Vc500wDeviceResolution;
}): Vc500wWireSize {
  const { srcWidthPx, srcHeightPx, rollWidthMm, orientation } = params;
  if (!Number.isFinite(srcWidthPx) || srcWidthPx <= 0) {
    throw new RangeError("srcWidthPx must be a positive finite number");
  }
  if (!Number.isFinite(srcHeightPx) || srcHeightPx <= 0) {
    throw new RangeError("srcHeightPx must be a positive finite number");
  }

  const roll = findVc500wRollByWidth(rollWidthMm);
  if (!roll) {
    throw new RangeError(`Unsupported VC-500W roll width: ${String(rollWidthMm)}`);
  }
  const cassetteRoll = findVc500wRollByWidth(params.cassetteWidthMm ?? rollWidthMm);
  if (!cassetteRoll) {
    throw new RangeError(`Unsupported VC-500W cassette width: ${String(params.cassetteWidthMm)}`);
  }

  const resolution = params.resolution ?? defaultVc500wResolution("vivid");
  if (!Number.isFinite(resolution.crosswebDpi) || resolution.crosswebDpi <= 0) {
    throw new RangeError("crosswebDpi must be a positive finite number");
  }
  if (!Number.isFinite(resolution.lpi) || resolution.lpi <= 0) {
    throw new RangeError("lpi must be a positive finite number");
  }

  const activeRoll = roll.inchValue <= cassetteRoll.inchValue ? roll : cassetteRoll;
  const inchWidth = activeRoll.inchValue;
  const baseDpi = Math.max(resolution.crosswebDpi, resolution.lpi);
  const contentW = baseDpi * inchWidth;
  const isLandscape = orientation === "horizontal";
  const contentH = isLandscape
    ? (srcWidthPx * contentW) / srcHeightPx
    : (srcHeightPx * contentW) / srcWidthPx;

  const widthMargin = activeRoll.overprintMarginPerSideInches * baseDpi;
  const dstWidthFloat =
    inchWidth > 1.0 ? baseDpi * VC500W_MAX_EFFECTIVE_WIDTH_INCHES : contentW + 2 * widthMargin;
  const dstHeightFloat = (contentH / baseDpi) * resolution.lpi;

  const wireWidthPx = Math.floor(dstWidthFloat);
  const wireHeightPx = Math.floor(dstHeightFloat);

  return {
    baseDpi,
    wireWidthPx,
    wireHeightPx,
    rawRgbByteLength: wireWidthPx * wireHeightPx * 3,
    rotateCw90ForPrint: isLandscape,
  };
}

/**
 * Computes complete VC-500W canvas, overprint bleed, square-pixel export, and wire-protocol
 * dimensions for a roll width, label length, orientation, and dynamic device resolution.
 */
export function computeVc500wGeometry(input: Vc500wGeometryInput): Vc500wGeometryResult {
  const roll = findVc500wRollByWidth(input.rollWidthMm);
  if (!roll) {
    throw new RangeError(`Unsupported VC-500W roll width: ${String(input.rollWidthMm)}`);
  }
  const cassetteRoll = findVc500wRollByWidth(input.cassetteWidthMm ?? input.rollWidthMm);
  if (!cassetteRoll) {
    throw new RangeError(`Unsupported VC-500W cassette width: ${String(input.cassetteWidthMm)}`);
  }
  if (!Number.isFinite(input.lengthMm) || input.lengthMm <= 0) {
    throw new RangeError("lengthMm must be a positive finite number");
  }

  const resolution = input.resolution ?? defaultVc500wResolution("vivid");
  if (!Number.isFinite(resolution.crosswebDpi) || resolution.crosswebDpi <= 0) {
    throw new RangeError("crosswebDpi must be a positive finite number");
  }
  if (!Number.isFinite(resolution.lpi) || resolution.lpi <= 0) {
    throw new RangeError("lpi must be a positive finite number");
  }

  const activeRoll = roll.inchValue <= cassetteRoll.inchValue ? roll : cassetteRoll;
  const inchWidth = activeRoll.inchValue;
  const baseDpi = Math.max(resolution.crosswebDpi, resolution.lpi);
  const overprintMarginPerSideInches = activeRoll.overprintMarginPerSideInches;
  const overprintMarginPerSideMm = inchesToMm(overprintMarginPerSideInches);

  const effectiveWidthInches =
    inchWidth > 1.0
      ? VC500W_MAX_EFFECTIVE_WIDTH_INCHES
      : inchWidth + 2 * overprintMarginPerSideInches;
  const lengthInches = mmToInches(input.lengthMm);

  const wireWidthPx = Math.floor(baseDpi * effectiveWidthInches);
  const wireHeightPx = Math.floor(lengthInches * resolution.lpi);

  const isHorizontal = input.orientation === "horizontal";
  const canvasWidthMm = isHorizontal ? input.lengthMm : roll.nominalWidthMm;
  const canvasHeightMm = isHorizontal ? roll.nominalWidthMm : input.lengthMm;

  // Browser exports square pixels at baseDpi; backend applies anisotropic scaling to wireHeightPx.
  const exportCrosswebPx = wireWidthPx;
  const exportFeedPx = Math.max(1, Math.round(lengthInches * baseDpi));
  const exportWidthPx = isHorizontal ? exportFeedPx : exportCrosswebPx;
  const exportHeightPx = isHorizontal ? exportCrosswebPx : exportFeedPx;

  const bleedMm: BleedEdgesMm = isHorizontal
    ? {
        top: overprintMarginPerSideMm,
        right: 0,
        bottom: overprintMarginPerSideMm,
        left: 0,
      }
    : {
        top: 0,
        right: overprintMarginPerSideMm,
        bottom: 0,
        left: overprintMarginPerSideMm,
      };

  return {
    roll,
    cassetteRoll,
    orientation: input.orientation,
    crosswebDpi: resolution.crosswebDpi,
    feedLpi: resolution.lpi,
    baseDpi,
    inchWidth,
    effectiveWidthInches,
    overprintMarginPerSideInches,
    overprintMarginPerSideMm,
    lengthInches,
    wireWidthPx,
    wireHeightPx,
    rawRgbByteLength: wireWidthPx * wireHeightPx * 3,
    canvasWidthMm,
    canvasHeightMm,
    exportWidthPx,
    exportHeightPx,
    rotateCw90ForPrint: isHorizontal,
    bleedMm,
  };
}

/**
 * Computes Brother QL 62 mm black/red two-color canvas and raster export dimensions (300x300 dpi).
 * Defaults to 696 printable pins and honors backend `printablePins` (e.g. 697 on next-gen QL2).
 */
export function computeQlBicolorGeometry(input: QlBicolorGeometryInput): QlBicolorGeometryResult {
  if (!Number.isFinite(input.lengthMm) || input.lengthMm <= 0) {
    throw new RangeError("lengthMm must be a positive finite number");
  }
  const printablePins =
    typeof input.printablePins === "number" &&
    Number.isInteger(input.printablePins) &&
    input.printablePins > 0
      ? input.printablePins
      : QL_BICOLOR_PRINTABLE_PINS;
  const feedMarginDots = input.feedMarginDots ?? QL_BICOLOR_DEFAULT_FEED_MARGIN_DOTS;
  const feedLengthPx = Math.max(1, Math.round(mmToPx(input.lengthMm, QL_BICOLOR_DPI)));
  const isHorizontal = input.orientation === "horizontal";

  return {
    widthMm: QL_BICOLOR_WIDTH_MM,
    lengthMm: input.lengthMm,
    orientation: input.orientation,
    dpi: QL_BICOLOR_DPI,
    printableWidthPx: printablePins,
    feedLengthPx,
    feedMarginDots,
    maxPrintableFeedDots: Math.max(0, QL_BICOLOR_MAX_LENGTH_DOTS - 2 * feedMarginDots),
    canvasWidthMm: isHorizontal ? input.lengthMm : QL_BICOLOR_WIDTH_MM,
    canvasHeightMm: isHorizontal ? QL_BICOLOR_WIDTH_MM : input.lengthMm,
    exportWidthPx: isHorizontal ? feedLengthPx : printablePins,
    exportHeightPx: isHorizontal ? printablePins : feedLengthPx,
    rotateForPrint: !isHorizontal,
  };
}
