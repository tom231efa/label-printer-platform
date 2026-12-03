import type { MonoDocument } from "../types/document.ts";
import type {
  NativeApiFn,
  NativePrintSettings,
  PoolPrinterSummary,
  PoolVariantGroup,
  PreparedNativeJob,
  PreparedPoolVariant,
  PrintCapabilities,
  PrintModeProfile,
} from "../types/print.ts";

export declare const MAX_POOL_VARIANTS: number;
export declare const PRIMARY_VARIANT_ID: "primary";
export declare const MAX_SOURCE_BYTES: number;

export declare function printableAreaSignature(
  profile: PrintModeProfile | null | undefined,
): string;

export declare function profileKey(
  profile: PrintModeProfile | null | undefined,
  settings?: Partial<NativePrintSettings> | null,
): string;

export declare function adaptGroupSettings(
  baseSettings: NativePrintSettings,
  baseCapabilities: PrintCapabilities | null | undefined,
  targetCapabilities: PrintCapabilities | null | undefined,
):
  | { ok: true; settings: NativePrintSettings; profile: PrintModeProfile }
  | { ok: false; reason: string };

export declare function groupPoolCandidates(options: {
  primaryPrinter: PoolPrinterSummary;
  primaryCapabilities: PrintCapabilities;
  primarySettings: NativePrintSettings;
  primaryProfile: PrintModeProfile;
  candidates?: PoolPrinterSummary[];
  candidateCapabilities?:
    | Map<string, PrintCapabilities | { error?: string }>
    | Record<string, PrintCapabilities | { error?: string }>;
}): {
  primaryKey: string;
  groups: PoolVariantGroup[];
  groupRejections: Record<string, string>;
};

export declare function prepareGroupDocument(
  doc: MonoDocument,
  profile: PrintModeProfile,
  targetPrinter?: PoolPrinterSummary | null,
): {
  doc: MonoDocument;
  overflow: boolean;
  feed_length_mm: number;
  cross_height_mm: number;
};

export declare function prepareEditorVariants(options: {
  api: NativeApiFn;
  primaryPrinter: PoolPrinterSummary;
  primaryCapabilities: PrintCapabilities;
  primarySettings: NativePrintSettings;
  primaryProfile: PrintModeProfile;
  primaryBytes: number;
  candidatePrinters: PoolPrinterSummary[];
  doc: MonoDocument;
  renderGroupPages: (
    doc: MonoDocument,
    profile: PrintModeProfile,
    capabilities: PrintCapabilities,
    settings: NativePrintSettings,
  ) => Promise<{
    pages: Array<{ png_base64: string; [key: string]: unknown }>;
    deviceMarginMm: number | null;
    warnings?: string[];
  }>;
  clampMargin?: (capabilities: PrintCapabilities, deviceMarginMm: number) => number | null;
}): Promise<{
  variants: PreparedPoolVariant[];
  variantMeta: Record<string, unknown>;
  groupRejections: Record<string, string>;
}>;

export declare function prepareQuickVariants(options: {
  api: NativeApiFn;
  primaryPrinter: PoolPrinterSummary;
  primaryCapabilities: PrintCapabilities;
  primarySettings: NativePrintSettings;
  primaryProfile: PrintModeProfile;
  primaryBytes: number;
  candidatePrinters: PoolPrinterSummary[];
  renderGroupText: (
    profile: PrintModeProfile,
    representative: PoolPrinterSummary,
  ) => { payload: string; overflow?: boolean; requested_length_mm?: number };
  bwSettings?: Record<string, unknown>;
}): Promise<{
  variants: PreparedPoolVariant[];
  variantMeta: Record<string, unknown>;
  groupRejections: Record<string, string>;
}>;

export declare function variantTabsHtml(
  prepared: PreparedNativeJob,
  activeVariantId?: string,
): string;

export declare function splitPlanHtml(
  prepared: PreparedNativeJob,
  options?: { splitEnabled?: boolean; toggleId?: string },
): string;
