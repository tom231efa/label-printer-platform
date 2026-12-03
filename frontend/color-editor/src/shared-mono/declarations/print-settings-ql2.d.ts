import type {
  NativePrintSettings,
  PrintCapabilities,
  PrintModeProfile,
  QlMediaCatalogItem,
} from "../types/print.ts";

export declare function utf8ByteLength(text: string): number;

export declare function activeQl2Media(
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): QlMediaCatalogItem | null;

export declare function qlContinuousMarginRangeMm(
  capabilities: PrintCapabilities | null | undefined,
): { min: number; max: number } | null;

export declare function qlDieCutFixedMargin(
  capabilities: PrintCapabilities | null | undefined,
  media: QlMediaCatalogItem | null | undefined,
  feedDpi?: number,
): { dots: number; mm: number } | null;

export declare function qlDieCutFixedMarginMm(
  capabilities: PrintCapabilities | null | undefined,
  media: QlMediaCatalogItem | null | undefined,
): number | null;

export declare function adaptQlMargin(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  media: QlMediaCatalogItem | null | undefined,
  set: (field: string, value: unknown) => void,
): void;

export declare function coordinateQlMargin(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  media: QlMediaCatalogItem | null | undefined,
  set: (field: string, value: unknown) => void,
): void;

export declare function validateQlMargin(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  media: QlMediaCatalogItem | null | undefined,
  errors: string[],
): void;

export declare function renderQlMarginControl(options: Record<string, unknown>): string;

export declare function ql2EffectiveProfile(
  baseProfile: PrintModeProfile,
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

/** Mutates `next` via `set` in place to adapt QL2 settings. */
export declare function adaptQl2Settings(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  set: (field: string, value: unknown) => void,
): void;

/** Mutates `next` via `helpers.set` in place when a QL2 setting changes. */
export declare function coordinateQl2Settings(
  next: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  changed: string,
  helpers: { set: (field: string, value: unknown) => void },
): void;

/** Appends QL2 validation errors to `errors` in place. */
export declare function validateQl2Settings(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  errors: string[],
): void;

export declare function renderQl2MediaControl(options: Record<string, unknown>): string;
export declare function renderQl2CustomRecordControl(options: Record<string, unknown>): string;
