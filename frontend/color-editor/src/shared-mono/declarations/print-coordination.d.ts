import type {
  CoordinatePrintSettingsResult,
  CutStyleId,
  CutUiCapabilities,
  CutUiEndCutSupport,
  CutUiState,
  NativePrintSettings,
  PrintCapabilities,
} from "../types/print.ts";

export declare const VENDOR_ONLY: Readonly<Record<string, { name: string; fields: string[] }>>;

export declare const CUT_STYLES: readonly CutStyleId[];
export declare const CUT_STYLE_LABELS: Readonly<Record<CutStyleId, string>>;
export declare const CUT_STYLE_HINTS: Readonly<Record<CutStyleId, string>>;

export declare function isEpsonPrePrintCutSupported(
  capabilities: PrintCapabilities | null | undefined,
  settings?: Partial<NativePrintSettings> | null,
): boolean;

export declare function coordinatePrintSettings(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  changed: string,
): CoordinatePrintSettingsResult;

export declare function adaptPrintSettings(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
): CoordinatePrintSettingsResult;

export declare function vendorFields(capabilities: PrintCapabilities | null | undefined): {
  vendor: string;
  only: string[];
};

export declare function cutUiEndCutSupport(
  capabilities: PrintCapabilities | null | undefined,
  style: CutStyleId,
  settings?: Partial<NativePrintSettings> | null,
): CutUiEndCutSupport;

export declare function cutUiCapabilities(
  capabilities: PrintCapabilities | null | undefined,
  settings?: Partial<NativePrintSettings> | null,
): CutUiCapabilities;

export declare function cutUiFromSettings(
  settings: Partial<NativePrintSettings> | null | undefined,
  capabilities?: PrintCapabilities | null,
): CutUiState;

export declare function applyCutUiToSettings(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
  options?: { style?: CutStyleId; endCut?: boolean; everyN?: number | null },
): CoordinatePrintSettingsResult & { ui: { style: CutStyleId; endCut: boolean } };
