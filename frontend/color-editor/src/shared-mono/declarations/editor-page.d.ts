import type {
  LengthMode,
  LengthUnit,
  MonoAxisMargins,
  MonoBounds,
  MonoDocument,
  MonoMargins,
  MonoObject,
  MonoRectBox,
  MonoStorageLike,
  PageOrientation,
} from "../types/document.ts";
import type {
  ContentBox,
  DeviceMarginSpec,
  MarginSplit,
  PreparedOutputDocument,
  RulerTick,
  SnapMarginResult,
} from "../types/layout.ts";
import type { PrintCapabilities, PrintModeProfile } from "../types/print.ts";

export declare const MM_PER_INCH: 25.4;
export declare const UNIT_STORAGE_KEY: "lp.editor.unit";
export declare const DEFAULT_MARGINS: Readonly<MonoMargins>;
export declare const ZERO_MARGINS: Readonly<MonoMargins>;

export declare function getUnitPreference(storage?: MonoStorageLike | null): LengthUnit;
export declare function setUnitPreference(
  unit: LengthUnit | string,
  storage?: MonoStorageLike | null,
): LengthUnit;

export declare function mmToUnit(mm: number, unit?: LengthUnit): number;
export declare function unitToMm(value: number, unit?: LengthUnit): number;
export declare function unitSuffix(unit?: LengthUnit): LengthUnit;
export declare function unitDecimals(unit?: LengthUnit): number;
export declare function unitInputStep(unit?: LengthUnit, fine?: boolean): number;

export declare function formatLength(mm: number, unit?: LengthUnit, decimals?: number): string;
export declare function formatLengthWithUnit(
  mm: number,
  unit?: LengthUnit,
  decimals?: number,
): string;
export declare function formatLabelLength(mm: number, unit?: LengthUnit): string;
export declare function formatLabelLengthCeil(mm: number, unit?: LengthUnit): string;
export declare function formatLabelLengthWithUnit(mm: number, unit?: LengthUnit): string;
export declare function formatLabelLengthWithUnitCeil(mm: number, unit?: LengthUnit): string;
export declare function displayLabelLengthMm(doc: MonoDocument, split?: MarginSplit | null): number;

export declare function rulerTicks(maxMm: number, unit?: LengthUnit, zoom?: number): RulerTick[];

export declare function documentOrientation(
  doc: Partial<MonoDocument> | null | undefined,
): PageOrientation;
export declare function documentLengthMode(
  doc: Partial<MonoDocument> | null | undefined,
): LengthMode;
export declare function hasExplicitMargins(doc: Partial<MonoDocument> | null | undefined): boolean;
export declare function documentMargins(doc: Partial<MonoDocument> | null | undefined): MonoMargins;
export declare function feedLengthMm(
  doc: Pick<MonoDocument, "width_mm" | "height_mm" | "orientation">,
): number;
export declare function crossHeightMm(
  doc: Pick<MonoDocument, "width_mm" | "height_mm" | "orientation">,
): number;
/** Sets feed-axis length on `doc` in place (`width_mm` in landscape, `height_mm` in portrait). */
export declare function setFeedLengthMm(doc: MonoDocument, value: number): void;
/** Sets cross-axis height on `doc` in place (`height_mm` in landscape, `width_mm` in portrait). */
export declare function setCrossHeightMm(doc: MonoDocument, value: number): void;
export declare function feedMargins(doc: Partial<MonoDocument> | null | undefined): MonoAxisMargins;
export declare function crossMargins(
  doc: Partial<MonoDocument> | null | undefined,
): MonoAxisMargins;
export declare function documentMarginUniform(
  doc: Partial<MonoDocument> | null | undefined,
): boolean;

/** Sets feed-axis margins on `doc` in place and preserves or sets cross margins. */
export declare function applyUniformFeedMargin(
  doc: MonoDocument,
  valueMm: number,
  crossMinMm?: number | null,
): void;

/** Syncs `doc.margins_mm` in place when device feed margin changes. */
export declare function updateMarginsFromDeviceFeed(
  doc: MonoDocument,
  deviceMarginMm: number,
  crossMinMm?: number,
): void;

export declare function setOrientation(
  document: MonoDocument,
  nextOrientation: PageOrientation,
): MonoDocument;

export declare function marginLabelForAdapter(adapter?: string): string;
export declare function orientationLabelsForAdapter(
  adapter?: string,
): Record<PageOrientation, string>;
export declare function lengthModeLabelsForAdapter(adapter?: string): Record<LengthMode, string>;

export declare function deviceMarginSpec(
  capabilities: PrintCapabilities | null | undefined,
  profile: PrintModeProfile | null | undefined,
): DeviceMarginSpec;

export declare function splitMargins(
  doc: MonoDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  options?: {
    deviceMarginDotsOverride?: number | null;
    settingsMarginMm?: number | null;
  },
): MarginSplit;

export declare function contentBox(
  doc: MonoDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
): ContentBox;

export declare function snapToMarginBox(
  rect: MonoRectBox,
  box: MonoRectBox | null | undefined,
  thresholdMm: number,
): SnapMarginResult;

export declare function prepareOutputDocument(
  document: MonoDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  options?: {
    tiling?: boolean;
    deviceMarginDotsOverride?: number | null;
    settingsMarginMm?: number | null;
  },
): PreparedOutputDocument;

export declare function defaultMarginsForDevice(
  capabilities: PrintCapabilities | null | undefined,
  profile: PrintModeProfile | null | undefined,
  orientation?: PageOrientation,
): MonoMargins;

/** Applies device paper geometry to `doc` in place and returns `doc`. */
export declare function applyDevicePaper(
  doc: MonoDocument,
  capabilities: PrintCapabilities | null | undefined,
  profile: PrintModeProfile,
  mediaWidthMm?: number | null,
): MonoDocument;

export declare function hasPaperOverflow(
  doc: MonoDocument,
  boundsOf?: ((object: MonoObject) => MonoBounds) | null,
): boolean;

export declare function pageLayoutWarnings(
  doc: MonoDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  boundsOf?: ((object: MonoObject) => MonoBounds) | null,
): string[];
