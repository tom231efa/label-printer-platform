import type {
  NativeApiFn,
  NativePreviewPage,
  NativePreviewResponse,
  NativePrintSettings,
  NativeSubmissionController,
  PageCutStatus,
  PreparedNativeJob,
  PrintCapabilities,
  SchedulingStrategyId,
} from "../types/print.ts";

/** Validates and normalizes a native print request; throws an Error when any field is invalid. */
export declare function nativeRequest(options: {
  printer_id: string;
  name: string;
  pages_base64: string[];
  copies: number;
  settings: NativePrintSettings;
  idempotency_key: string;
  media_signature?: string | null;
  target_fingerprint?: string | null;
  plan_fingerprint?: string | null;
  dispatch_mode?: string;
  candidate_targets?: unknown[];
  priority?: number;
  scheduling_strategy?: SchedulingStrategyId | null;
  variants?: unknown[];
  split?: boolean;
  source_ref?: unknown;
  tiled?: boolean;
}): Record<string, unknown>;

/** Validates a server preview response and returns a verified clone; throws an Error on mismatch. */
export declare function verifyNativePreview(
  preview: NativePreviewResponse,
  sourceCount: number,
  copies: number,
  selection?: Record<string, unknown> | null,
): NativePreviewResponse & {
  effective_settings: NativePrintSettings;
  scheduling: Record<string, unknown>;
};

/** Requests and verifies a native print preview; throws an Error on invalid input or preview failure. */
export declare function prepareNativeJob(options: {
  api: NativeApiFn;
  printer_id: string;
  name: string;
  pages_base64: string[];
  copies: number;
  settings: NativePrintSettings;
  candidate_printer_ids?: string[];
  priority?: number;
  scheduling_strategy?: SchedulingStrategyId | null;
  variants?: unknown[];
  split?: boolean | null;
  group_rejections?: Record<string, string> | null;
  source_ref?: unknown;
  tiled?: boolean;
  idFactory?: () => string;
}): Promise<PreparedNativeJob>;

/** Resolves the preview page at `physicalIndex`; throws an Error if `prepared` or `physicalIndex` is out of range. */
export declare function nativeDisplayPage(
  prepared: PreparedNativeJob,
  physicalIndex: number,
  variantId?: string,
): NativePreviewPage;

export declare function nativePreviewUsageSummary(
  prepared: PreparedNativeJob,
  variantId?: string,
): {
  totalMm: number;
  estimated: boolean;
  pageLengthsMm: number[];
} | null;

export declare function resolveEffectiveHalfCut(
  raw: boolean | null | undefined,
  options?: {
    settings?: Partial<NativePrintSettings> | null;
    adapter?: string | null;
    capabilities?: PrintCapabilities | null;
    halfCutRequested?: boolean;
  },
): boolean | null;

export declare function pageCutStatus(
  page: NativePreviewPage | null | undefined,
  options?: {
    settings?: Partial<NativePrintSettings> | null;
    isLast?: boolean;
    adapter?: string | null;
    capabilities?: PrintCapabilities | null;
  },
): PageCutStatus;

export declare function cutStatusBadge(status: PageCutStatus | null | undefined): string;

export declare function createNativeSubmission(api: NativeApiFn): NativeSubmissionController;
