import type { MonoDocument } from "../types/document.ts";
import type {
  AutoConfigTracker,
  ConfigurationSourceId,
  CutModeId,
  NativeApiFn,
  NativePrintSettings,
  PoolPrinterSummary,
  PrintCapabilities,
  PrintConfigurationController,
  PrintConfigurationStatus,
  PrintContentHints,
  PrintModeId,
  PrintModeProfile,
} from "../types/print.ts";

export declare const PRINT_MODES: readonly PrintModeId[];
export declare const CUT_MODES: readonly CutModeId[];
export declare const CONFIGURATION_SOURCES: Readonly<Record<ConfigurationSourceId, string>>;

export declare function defaultPrintSettings(): NativePrintSettings;
/** Normalizes and validates print settings; throws an Error when any field is invalid. */
export declare function normalizePrintSettings(
  input?: Partial<NativePrintSettings>,
): NativePrintSettings;
export declare function base64Bytes(value: string): number;
export declare function jobName(title: string, suffix?: string): string;
export declare function printContentHints(value?: Partial<PrintContentHints>): PrintContentHints;
export declare function documentContentHints(document: MonoDocument): PrintContentHints;
export declare function createAutoConfigTracker<
  TSnapshot extends { readonly printerId: string },
>(): AutoConfigTracker<TSnapshot>;

export declare function createPrintConfiguration(options: {
  api: NativeApiFn;
  getPrinter: () => PoolPrinterSummary | null | undefined;
  getSettings: () => NativePrintSettings | null | undefined;
  getContext?: () => string;
  getContentHints?: () => Partial<PrintContentHints>;
  setSettings: (settings: NativePrintSettings) => void;
  onUpdate?: (status: PrintConfigurationStatus) => void;
}): PrintConfigurationController;

export declare function printSettingConflicts(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
): string[];

/** Resolves the effective mode profile for `capabilities` and `settings`; throws an Error if missing or invalid. */
export declare function printProfile(
  capabilities: PrintCapabilities | null | undefined,
  settings: Partial<NativePrintSettings> | null | undefined,
): PrintModeProfile;

export declare function recommendationDifferences(
  settings: NativePrintSettings,
  capabilities: PrintCapabilities | null | undefined,
): Array<{ key: string; label: string; recommended: unknown; current: unknown }>;

/** Validates and returns normalized settings; throws an Error when invalid or conflicts exist. */
export declare function validatePrintSettings(
  input: Partial<NativePrintSettings>,
  capabilities: PrintCapabilities | null | undefined,
  options?: { requireAcknowledgement?: boolean },
): NativePrintSettings;

export declare function jobCutStatus(
  settings: Partial<NativePrintSettings> | null | undefined,
): string;

export declare function printSettingsSummary(
  settings: Partial<NativePrintSettings> | null | undefined,
  capabilities: PrintCapabilities | null | undefined,
): string;

export declare function mountPrintSettings(options: Record<string, unknown>): unknown;
