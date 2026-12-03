import type { MonoDocument } from "../types/document.ts";
import type {
  AsyncGuard,
  AutoConfigTracker,
  ConfigurationSourceId,
  CutModeId,
  NativeApiFn,
  NativePrintSettings,
  PoolPrinterSummary,
  PrintConfigurationController,
  PrintConfigurationStatus,
  PrintContentHints,
  PrintModeId,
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

export declare function createPrintConfiguration(options: {
  api: NativeApiFn;
  getPrinter: () => PoolPrinterSummary | null | undefined;
  getSettings: () => NativePrintSettings | null | undefined;
  getContext?: () => string;
  getContentHints?: () => Partial<PrintContentHints>;
  setSettings: (settings: NativePrintSettings) => void;
  onUpdate?: (status: PrintConfigurationStatus) => void;
}): PrintConfigurationController;

export declare function createAutoConfigTracker<
  TSnapshot extends { readonly printerId: string },
>(): AutoConfigTracker<TSnapshot>;
export declare function createAsyncGuard(): AsyncGuard;
