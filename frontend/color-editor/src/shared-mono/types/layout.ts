import type {
  MonoDocument,
  MonoMargins,
  MonoObject,
  MonoTableBorders,
  MonoTableLineStyle,
  MonoTextAlign,
  MonoTextBaseline,
  MonoTextBoxMode,
  MonoTextValign,
  PageOrientation,
} from "./document.ts";

export type * from "./presets.ts";

export interface LabeledItem<T extends string = string> {
  id: T;
  label: string;
}

export interface RulerTick {
  posMm: number;
  major: boolean;
  label: string;
}

export interface DeviceMarginSpec {
  native: boolean;
  upright?: boolean;
  adapter: string;
  hasDeviceMargin: boolean;
  supported: boolean;
  adjustable: boolean;
  fixedLength: boolean;
  customSize?: boolean;
  fixedImageLengthMm: number | null;
  fixedFinalLengthMm: number | null;
  feedDpi: number | null;
  headDpi: number | null;
  minDeviceDots: number;
  maxDeviceDots: number;
  minDeviceMm: number;
  maxDeviceMm: number;
  printableHeightMm: number | null;
  tapeWidthMm: number | null;
  crossMinMm: number;
  minImageDots: number;
  maxImageDots: number;
  totalMaxDots: number;
  minFinalMm: number;
  maxFinalMm: number;
  minWidthMm?: number;
  maxWidthMm?: number;
  reason: string;
}

export interface MarginSplit {
  spec: DeviceMarginSpec;
  orientation: PageOrientation;
  explicit: boolean;
  desired: MonoMargins;
  deviceMarginDots: number;
  deviceMarginMm: number;
  canvasPadStartMm: number;
  canvasPadEndMm: number;
  effectiveFeedStartMm: number;
  effectiveFeedEndMm: number;
  hardwareCrossMm: number;
  canvasCrossStartMm: number;
  canvasCrossEndMm: number;
  effectiveCrossStartMm: number;
  effectiveCrossEndMm: number;
  effectiveSides: MonoMargins;
  canvasGuide: MonoMargins;
  imageLengthMm: number;
  imageLengthDots: number | null;
  finalLengthMm: number;
  finalLengthDots: number | null;
  croppedFeedMm: number;
  startClampedToMin: boolean;
  endClampedToMin: boolean;
  crossStartClampedToMin: boolean;
  crossEndClampedToMin: boolean;
}

export interface ContentBox {
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  guide: MonoMargins;
  split: MarginSplit;
}

export interface SnapMarginResult {
  x: number;
  y: number;
  snappedX: boolean;
  snappedY: boolean;
}

export interface PreparedOutputDocument {
  doc: MonoDocument;
  split: MarginSplit;
  rotated: boolean;
  finalLengthMm: number;
  imageLengthMm: number;
}

export interface MarginGroupInspection {
  explicit: boolean;
  margins: MonoMargins;
  locked: boolean;
  allEqual: boolean;
  verticalEqual: boolean;
  horizontalEqual: boolean;
  verticalMixed: boolean;
  horizontalMixed: boolean;
  vertical: number | null;
  horizontal: number | null;
}

export interface MarginAxisRule {
  isFeed: boolean;
  floor: number;
  minInput: number;
  max: number;
  fixed: boolean;
}

export interface MarginLockedRule {
  floor: number;
  minInput: number;
  max: number;
  canLock: boolean;
  fixed: boolean;
}

export interface MarginAxisLimits {
  split: MarginSplit;
  spec: DeviceMarginSpec;
  vertical: MarginAxisRule;
  horizontal: MarginAxisRule;
  locked: MarginLockedRule;
}

export type MarginEditResult =
  | { ok: false; error: string }
  | {
      ok: true;
      margins: MonoMargins;
      marginUniform: boolean;
      appliedMm: number;
      clampedToMin: boolean;
      notice: string;
      candidate: MonoDocument;
    };

export type MarginLockToggleResult =
  | { ok: false; error: string }
  | {
      ok: true;
      margins: MonoMargins;
      marginUniform: boolean;
      notice: string;
      candidate?: MonoDocument;
    };

export type LayerDirection = "front" | "forward" | "backward" | "back";

export type PrintAreaAlignDirection = "area-center" | "area-middle" | "tape-start" | "tape-end";

export type FlipAxis = "x" | "y";

export type MeasureCharFn = (ch: string, fontPx: number) => number;

export interface FramePaddingPx {
  padX: number;
  padY: number;
  extraRight: number;
  extraBottom: number;
}

export interface TextBoxPresetFlags {
  wrap_text: boolean;
  fix_frame_size: boolean;
}

export interface TextLayoutResult {
  mode?: MonoTextBoxMode;
  displayText?: string;
  lines: string[];
  fontPx: number;
  fontMm: number;
  scaleX: number;
  scaleY: number;
  spacingPx?: number;
  maxCharSpacingPx?: number | null;
  lineHeightPx?: number;
  contentWidthPx?: number;
  contentHeightPx?: number;
  targetBoxWidthPx?: number;
  targetBoxHeightPx?: number;
  pad?: FramePaddingPx;
  align?: MonoTextAlign;
  valign?: MonoTextValign;
  baseline?: MonoTextBaseline;
  fits: boolean;
  clipped?: boolean;
  reason?: string;
}

export interface TablePixelBand {
  start: number;
  end: number;
}

export interface TablePixelRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TableDashedSpan {
  start: number;
  length: number;
}

export interface TableGroupBounds {
  left: number;
  top: number;
  right: number;
  bottom: number;
  xs: number[];
  ys: number[];
}

export interface TableCellPixelGeometry {
  left: TablePixelBand;
  right: TablePixelBand;
  top: TablePixelBand;
  bottom: TablePixelBand;
  strokeX: number;
  strokeY: number;
  fillRect: TablePixelRect;
  bars: TablePixelRect[];
}

export interface TableGridCellEntry {
  object: MonoObject;
  c0: number;
  c1: number;
  r0: number;
  r1: number;
  left: TablePixelBand;
  right: TablePixelBand;
  top: TablePixelBand;
  bottom: TablePixelBand;
  fillRect: TablePixelRect;
}

export interface TableGridHorizontalLine {
  rowIndex: number;
  colStart: number;
  colEnd: number;
  region: "outer" | "inner_h" | "inner_v";
  style: MonoTableLineStyle;
  x0: number;
  x1: number;
  y: number;
  thickness: number;
  bars: TablePixelRect[];
}

export interface TableGridVerticalLine {
  colIndex: number;
  rowStart: number;
  rowEnd: number;
  region: "outer" | "inner_h" | "inner_v";
  style: MonoTableLineStyle;
  x: number;
  y0: number;
  y1: number;
  thickness: number;
  bars: TablePixelRect[];
}

export interface TableGridPixelGeometry {
  tableId: string;
  style: MonoTableLineStyle | "none";
  strokeMm: number;
  strokeColor: string;
  borders: MonoTableBorders;
  isUniform: boolean;
  quarterRotated: boolean;
  feedDpi: number;
  headDpi: number;
  strokeX: number;
  strokeY: number;
  outerStrokeX: number;
  outerStrokeY: number;
  innerHStrokeY: number;
  innerVStrokeX: number;
  xs: number[];
  ys: number[];
  xBands: TablePixelBand[];
  yBands: TablePixelBand[];
  outerRect: { left: number; right: number; top: number; bottom: number };
  horizPatternPx: number[] | null;
  vertPatternPx: number[] | null;
  innerHPatternPx: number[] | null;
  innerVPatternPx: number[] | null;
  cells: TableGridCellEntry[];
  horizontalLines: TableGridHorizontalLine[];
  verticalLines: TableGridVerticalLine[];
}

export interface TableBorderPreset {
  id: string;
  label: string;
  borders: MonoTableBorders;
}
