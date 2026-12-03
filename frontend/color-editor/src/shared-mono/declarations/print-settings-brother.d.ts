import type { MonoDocument } from "../types/document.ts";
import type {
  BrotherExtraAdapter,
  CutModeId,
  FbplBitmapDimensions,
  FbplQualityId,
  MediaSenseId,
  NativePrintSettings,
  OptionalSettingKey,
  ParsedTdrjMediaBlock,
  PostPrintId,
  PrintCapabilities,
  PrintModeProfile,
  QlMediaCatalogItem,
  TdrjCustomGeometry,
  TdrjPaperCatalogItem,
  ThermalModeId,
} from "../types/print.ts";

export declare const BROTHER_EXTRA_ADAPTERS: readonly BrotherExtraAdapter[];
export declare function isBrotherExtraAdapter(
  adapter: string | null | undefined,
): adapter is BrotherExtraAdapter;

export declare const OPTIONAL_SETTING_KEYS: readonly OptionalSettingKey[];
export declare const EXTRA_FIELD_LABELS: Readonly<Record<OptionalSettingKey, string>>;
export declare const MEDIA_SENSE_LABELS: Readonly<Record<MediaSenseId, string>>;
export declare const THERMAL_MODE_LABELS: Readonly<Record<ThermalModeId, string>>;
export declare const POST_PRINT_LABELS: Readonly<Record<PostPrintId, string>>;
export declare const FBPL_QUALITY_LABELS: Readonly<Record<FbplQualityId, string>>;

export declare function isOptionalSettingKey(key: string): key is OptionalSettingKey;
/** Validates and normalizes Brother optional settings on `settings` in place; throws an Error when invalid. */
export declare function normalizeOptionalSettings(settings: Record<string, unknown>): void;

export declare function fbplBitmapDimensions(
  widthMm: number,
  lengthMm: number,
  profile?: Partial<PrintModeProfile> | null,
): FbplBitmapDimensions;

export declare function tdrjCustomGeometry(options: {
  widthMm: number;
  lengthMm?: number;
  sensorMode?: "continuous" | "die_cut" | "black_mark";
  dpi?: number;
  headPins?: number;
}): TdrjCustomGeometry;

export declare function parseTdrjMediaBlockBase64(
  b64: string | null | undefined,
): ParsedTdrjMediaBlock | null;
export declare function readTdrjMediaFile(file: Blob | File): Promise<string>;

export declare function activeQlMedia(
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): QlMediaCatalogItem | null;

export declare function qlContinuousMarginRangeMm(
  capabilities: PrintCapabilities | null | undefined,
): { min: number; max: number } | null;

export declare function renderQlMarginControl(options: Record<string, unknown>): string;

export declare function activeTdrjPaper(
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): TdrjPaperCatalogItem | null;

export declare function qlEffectiveProfile(
  baseProfile: PrintModeProfile,
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

export declare function fbplEffectiveProfile(
  baseProfile: PrintModeProfile,
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

export declare function tdrjEffectiveProfile(
  baseProfile: PrintModeProfile,
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

export declare function effectiveBrotherProfile(
  baseProfile: PrintModeProfile,
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

/** Syncs `settings.label_width_mm` and `label_length_mm` in place from `doc` when supported. */
export declare function syncPaperSizeFromEditor(
  settings: NativePrintSettings | null | undefined,
  capabilities: PrintCapabilities | null | undefined,
  doc: MonoDocument | null | undefined,
  profile: PrintModeProfile | null | undefined,
): boolean;

/** Mutates `next` via `set` in place to adapt Brother extra settings. */
export declare function adaptBrotherSettings(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  set: (field: string, value: unknown) => void,
): void;

/** Mutates `next` via `helpers.set` / `helpers.cut` in place when a Brother setting changes. */
export declare function coordinateBrotherSettings(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  changed: string,
  helpers: {
    set: (field: string, value: unknown) => void;
    cut: (mode: CutModeId) => void;
  },
): void;

/** Appends validation errors to `errors` in place. */
export declare function validateBrotherSettings(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  errors: string[],
): void;

export declare function displayBrotherValue(
  value: unknown,
  key: string,
  capabilities?: PrintCapabilities | null,
): string | null;

export declare function summarizeBrotherSettings(
  value: Partial<NativePrintSettings> | null | undefined,
  capabilities?: PrintCapabilities | null,
): string | null;

export declare function renderQlMediaControl(options: Record<string, unknown>): string;
export declare function renderFbplControls(options: Record<string, unknown>): string;
export declare function renderTdrjControls(options: Record<string, unknown>): string;
export declare function renderQl2MediaControl(options: Record<string, unknown>): string;
export declare function renderQl2CustomRecordControl(options: Record<string, unknown>): string;
