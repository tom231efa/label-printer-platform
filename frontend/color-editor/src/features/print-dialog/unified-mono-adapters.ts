/**
 * Narrow typed adapters over `shared-mono/` runtime exports.
 *
 * Centralizes the structural model bridges between Unified v3 readonly/superset types
 * (`UnifiedPrintCapabilities`, `UnifiedPrintDraftSettings`, `UnifiedPrintPrinter`, `SequenceSpec`)
 * and `shared-mono/` mutable legacy declarations (`PrintCapabilities`, `NativePrintSettings`,
 * `PoolPrinterSummary`, `MonoSequence`), while calling `shared-mono` functions directly.
 */
import type {
  PrintContentHints,
  PrinterPrintCapabilities,
  PrintPreviewResponse,
  UnifiedCandidateTarget,
  UnifiedPrintPreviewResponse,
  UnifiedPrintSettingsPayload,
  UnifiedSplitPlan,
} from "../../host/unified-host-types.ts";
import type { SequenceSpec, UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import {
  editorNativePrint,
  editorOutputRange,
  editorPage,
  type MonoDataView,
  type MonoSequence,
  type NativePreviewResponse,
  type NativePrintSettings,
  type OutputPlanLimits,
  type OutputRangeOptions,
  type PoolPrinterSummary,
  type PoolVariantGroup,
  type PrintCapabilities,
  type PrintModeProfile,
  type PrintPlan,
  printConfiguration,
  printCoordination,
  printPool,
  printPoolVariants,
  printSettings,
  printSettingsBrother,
  printSettingsQl2,
  type ResumePlanResult,
  type ResumeRangeInput,
  type SupplyCatalogItem,
  supplySelect,
} from "../../shared-mono/index.ts";
import type {
  SchedulingStrategyId,
  UnifiedPrintAdapter,
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
  UnifiedRecoveryOptions,
  UnifiedResumeRequest,
} from "./unified-print-types.ts";

export { evaluateTilingSupport, type TilingSupportVerdict } from "./unified-tiling-support.ts";

export const MAX_UNIFIED_COPIES = 1000;
export const MAX_IPP_BATCH_JOBS = 100;
export const MAX_IPP_JOB_BYTES = 10 * 1024 * 1024;
export const MAX_IPP_BATCH_BYTES = 20 * 1024 * 1024;

const NATIVE_ADAPTERS = new Set([
  "brother_raster",
  "brother_ql",
  "brother_ql2",
  "brother_tdrj",
  "brother_fbpl",
  "brother_vc500w",
  "epson_labelworks",
]);

const POOL_ADAPTERS = new Set(["brother_raster", "epson_labelworks"]);

export function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export function isNativePrinter(printer: UnifiedPrintPrinter | null | undefined): boolean {
  if (!printer) return false;
  if (typeof printer.adapter === "string" && NATIVE_ADAPTERS.has(printer.adapter)) {
    return true;
  }
  return asRecord(printer.capabilities)?.native === true;
}

export function supportsPrintPool(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): boolean {
  return POOL_ADAPTERS.has(capabilities?.adapter || printer?.adapter || "");
}

export function resolvePrinterMaxColorMode(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): UnifiedColorMode {
  const cap = capabilities?.color_capability ?? printer?.color_capability;
  if (cap === "full_color_rgb24") return "full_color";
  if (cap === "bicolor_black_red") {
    const rollKind =
      capabilities?.roll_media_kind ??
      printer?.roll_media_kind ??
      asRecord(printer?.capabilities)?.roll_media_kind;
    if (rollKind === "dk_2205_mono") return "monochrome";
    return "bicolor_black_red";
  }
  return "monochrome";
}

const COLOR_RANK: Readonly<Record<UnifiedColorMode, number>> = {
  monochrome: 0,
  bicolor_black_red: 1,
  full_color: 2,
};

export function needsColorDowngrade(
  docMode: UnifiedColorMode,
  targetMaxMode: UnifiedColorMode,
): boolean {
  return COLOR_RANK[docMode] > COLOR_RANK[targetMaxMode];
}

export function resolveMaxCopies(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): number {
  const capMax = capabilities?.copies?.max ?? capabilities?.limits?.max_copies;
  if (typeof capMax === "number" && Number.isFinite(capMax) && capMax >= 1) {
    return Math.min(MAX_UNIFIED_COPIES, Math.floor(capMax));
  }
  if (!isNativePrinter(printer)) {
    const ippMax = asRecord(printer?.capabilities)?.copies_max;
    if (typeof ippMax === "number" && Number.isFinite(ippMax) && ippMax >= 1) {
      return Math.min(MAX_UNIFIED_COPIES, Math.floor(ippMax));
    }
    return 100;
  }
  return MAX_UNIFIED_COPIES;
}

// --- Single-point model bridges between Unified types and `shared-mono/` ---

/**
 * Model bridge: `UnifiedPrintCapabilities` uses readonly arrays/records and unified field specs,
 * whereas `shared-mono::PrintCapabilities` declares mutable collections.
 */
export function toMonoCapabilities(capabilities: UnifiedPrintCapabilities): PrintCapabilities {
  return capabilities as unknown as PrintCapabilities;
}

/**
 * Model bridge: `PrinterPrintCapabilities` (`host/unified-print-host-types.ts`) exposes the
 * minimal typed subset, whereas `GET /api/printers/{id}/print-capabilities` returns the full
 * unified capability payload.
 */
export function toUnifiedCapabilities(
  capabilities: PrinterPrintCapabilities | UnifiedPrintCapabilities,
): UnifiedPrintCapabilities {
  return capabilities as unknown as UnifiedPrintCapabilities;
}

/**
 * Model bridge: `UnifiedPrintDraftSettings` / `UnifiedPrintSettingsPayload` store wide `string`
 * tokens and `null` for optional Brother fields, whereas `shared-mono::NativePrintSettings` uses
 * narrow union literals and `undefined`; `web/print-settings.js` normalizes dynamically at runtime.
 */
export function toMonoSettings(
  settings:
    | UnifiedPrintDraftSettings
    | Partial<UnifiedPrintDraftSettings>
    | UnifiedPrintSettingsPayload
    | Readonly<Record<string, unknown>>,
): NativePrintSettings {
  return settings as unknown as NativePrintSettings;
}

/**
 * Model bridge: `UnifiedPrintPrinter` allows `null` on `media_width_mm` / `capabilities`,
 * whereas `shared-mono::PoolPrinterSummary` expects optional non-null properties.
 */
export function toPoolPrinterSummary(printer: UnifiedPrintPrinter): PoolPrinterSummary {
  return printer as unknown as PoolPrinterSummary;
}

/**
 * Model bridge: `SequenceSpec` (v3 model interface) lacks an index signature required by
 * `shared-mono::MonoSequence`.
 */
export function toMonoSequence(sequence: SequenceSpec | null | undefined): MonoSequence | null {
  return sequence ? ({ ...sequence } as MonoSequence) : null;
}

// --- Direct wrappers over `shared-mono` runtime functions ---

export interface CutStatusBadgeInfo {
  readonly label: string;
  readonly tone: string;
  readonly tip: string;
}

/**
 * Normalizes a backend `half_cut_after` value (`true | false | null | undefined`) before
 * feeding `pageCutStatus`. Delegates directly to `editor-native-print.js::resolveEffectiveHalfCut`
 * so Unified Editor and Quick Print share one implementation.
 */
export function resolveEffectiveHalfCut(
  raw: boolean | null | undefined,
  settings: UnifiedPrintSettingsPayload | Readonly<Record<string, unknown>> | null | undefined,
  adapter?: UnifiedPrintAdapter | string | null,
  capabilities?: UnifiedPrintCapabilities | null,
): boolean | null {
  return editorNativePrint.resolveEffectiveHalfCut(raw, {
    settings: settings ? toMonoSettings(settings) : null,
    adapter: adapter ?? null,
    capabilities: capabilities ? toMonoCapabilities(capabilities) : null,
  });
}

export function pageCutStatusSafe(
  cutAfter: boolean,
  halfCutAfter: boolean | null,
  settings: UnifiedPrintSettingsPayload | Readonly<Record<string, unknown>> | null,
  isLast = false,
  adapter?: UnifiedPrintAdapter | string | null,
  capabilities?: UnifiedPrintCapabilities | null,
  cutAfterUncertain = false,
  halfCutAfterUncertain = false,
): CutStatusBadgeInfo {
  return editorNativePrint.pageCutStatus(
    {
      cut_after: cutAfter,
      cut_after_uncertain: cutAfterUncertain,
      half_cut_after: halfCutAfter,
      half_cut_after_uncertain: halfCutAfterUncertain,
    },
    {
      settings: settings ? toMonoSettings(settings) : null,
      isLast,
      adapter: adapter ?? null,
      capabilities: capabilities ? toMonoCapabilities(capabilities) : null,
    },
  );
}

export interface VerifiedNativePreviewRuntime {
  readonly source_pages: readonly {
    readonly png_base64: string;
    readonly width: number;
    readonly height: number;
  }[];
  readonly output_order: readonly number[];
  readonly cut_after: readonly boolean[];
  readonly cut_after_uncertain?: readonly boolean[];
  readonly half_cut_after: readonly (boolean | null)[];
  readonly half_cut_after_uncertain?: readonly boolean[];
  readonly leading_pad_dots?: readonly number[];
  readonly leading_pad_mm?: readonly number[];
  readonly pre_print_cut_before?: readonly boolean[];
  readonly pre_print_cut_uncertain?: readonly boolean[];
  readonly pre_print_cut_estimated?: boolean;
  readonly page_lengths_mm?: readonly number[];
  readonly total_length_mm?: number;
  readonly length_estimated?: boolean;
  readonly warnings?: readonly string[];
  readonly profile?: PrintModeProfile | null;
  readonly selected_profile?: PrintModeProfile | null;
  readonly effective_settings?: UnifiedPrintSettingsPayload;
  readonly selected_settings?: UnifiedPrintSettingsPayload | null;
  readonly media_signature?: string | null;
  readonly target_fingerprint?: string | null;
  readonly plan_fingerprint?: string | null;
  readonly dispatch_mode?: "fixed" | "pool";
  readonly auto_distribute?: boolean;
  readonly scheduling_strategy?: string;
  readonly split_plan?: UnifiedSplitPlan | null;
  readonly variants?: readonly {
    readonly variant_id: string;
    readonly eligible?: boolean;
    readonly use_primary_pages?: boolean;
    readonly source_pages?: readonly {
      readonly png_base64: string;
      readonly width: number;
      readonly height: number;
    }[];
    readonly output_order?: readonly number[];
    readonly cut_after?: readonly boolean[];
    readonly cut_after_uncertain?: readonly boolean[];
    readonly half_cut_after?: readonly (boolean | null)[];
    readonly half_cut_after_uncertain?: readonly boolean[];
    readonly leading_pad_dots?: readonly number[];
    readonly leading_pad_mm?: readonly number[];
    readonly pre_print_cut_before?: readonly boolean[];
    readonly pre_print_cut_uncertain?: readonly boolean[];
    readonly pre_print_cut_estimated?: boolean;
    readonly page_lengths_mm?: readonly number[];
    readonly total_length_mm?: number;
    readonly length_estimated?: boolean;
    readonly profile?: PrintModeProfile | null;
    readonly effective_settings?: UnifiedPrintSettingsPayload;
    readonly printer_ids?: readonly string[];
    readonly model?: string;
    readonly error?: string | null;
  }[];
  readonly scheduling?: {
    readonly reason?: string;
    readonly strategy?: string;
    readonly selected_printer_id?: string | null;
    readonly targets?: readonly UnifiedCandidateTarget[];
    readonly candidates?: readonly Record<string, unknown>[];
    readonly warnings?: readonly string[];
    readonly [key: string]: unknown;
  } | null;
}

const COLOR_ONLY_SETTING_KEYS = [
  "two_color",
  "bicolor_dither",
  "brightness",
  "color_balance",
] as const;

function stripColorOnlyKeys(src: Record<string, unknown> | null): {
  readonly stripped: Record<string, unknown> | null;
  readonly preserved: Record<string, unknown>;
} {
  if (!src) return { stripped: null, preserved: {} };
  const stripped: Record<string, unknown> = { ...src };
  const preserved: Record<string, unknown> = {};
  for (const k of COLOR_ONLY_SETTING_KEYS) {
    if (k in stripped) {
      preserved[k] = stripped[k];
      delete stripped[k];
    }
  }
  return { stripped, preserved };
}

export function verifyNativePreviewSafe(
  preview: UnifiedPrintPreviewResponse | PrintPreviewResponse,
  sourceCount: number,
  copies: number,
  selection: Record<string, unknown> | null,
): VerifiedNativePreviewRuntime {
  const raw = asRecord(preview);
  const eff = stripColorOnlyKeys(asRecord(raw?.effective_settings));
  const sel = stripColorOnlyKeys(asRecord(raw?.selected_settings));
  const hasEff = Object.keys(eff.preserved).length > 0;
  const hasSel = Object.keys(sel.preserved).length > 0;
  const sanitizedPreview: unknown =
    raw && (hasEff || hasSel)
      ? {
          ...raw,
          ...(hasEff && eff.stripped ? { effective_settings: eff.stripped } : {}),
          ...(hasSel && sel.stripped ? { selected_settings: sel.stripped } : {}),
        }
      : preview;
  // Model bridge: `UnifiedPrintPreviewResponse` uses readonly arrays vs mutable `NativePreviewResponse`.
  const verified = editorNativePrint.verifyNativePreview(
    sanitizedPreview as unknown as NativePreviewResponse,
    sourceCount,
    copies,
    selection,
  ) as unknown as VerifiedNativePreviewRuntime;
  if ((hasEff && verified.effective_settings) || (hasSel && verified.selected_settings)) {
    return {
      ...verified,
      ...(hasEff && verified.effective_settings
        ? { effective_settings: { ...verified.effective_settings, ...eff.preserved } }
        : {}),
      ...(hasSel && verified.selected_settings
        ? { selected_settings: { ...verified.selected_settings, ...sel.preserved } }
        : {}),
    };
  }
  return verified;
}

export function frozenCandidateTargetsSafe(
  targets: readonly UnifiedCandidateTarget[] | undefined,
): readonly UnifiedCandidateTarget[] {
  if (!Array.isArray(targets) || targets.length === 0) return [];
  const res = printPool.frozenCandidateTargets([...targets]);
  return Array.isArray(res) ? res.map((target) => ({ ...target })) : [];
}

export function adaptPrintSettingsSafe(
  settings:
    | UnifiedPrintDraftSettings
    | UnifiedPrintSettingsPayload
    | Readonly<Record<string, unknown>>,
  capabilities: UnifiedPrintCapabilities,
): Partial<UnifiedPrintDraftSettings> {
  const result = printCoordination.adaptPrintSettings(
    toMonoSettings(settings),
    toMonoCapabilities(capabilities),
  );
  return (result?.settings ?? settings) as Partial<UnifiedPrintDraftSettings>;
}

export function coordinatePrintSettingsSafe(
  settings:
    | UnifiedPrintDraftSettings
    | UnifiedPrintSettingsPayload
    | Readonly<Record<string, unknown>>,
  capabilities: UnifiedPrintCapabilities,
  changedField?: string,
): Partial<UnifiedPrintDraftSettings> {
  const result = printCoordination.coordinatePrintSettings(
    toMonoSettings(settings),
    toMonoCapabilities(capabilities),
    changedField ?? "",
  );
  return (result?.settings ?? settings) as Partial<UnifiedPrintDraftSettings>;
}

export function applyCutUiToSettingsSafe(
  settings:
    | UnifiedPrintDraftSettings
    | UnifiedPrintSettingsPayload
    | Readonly<Record<string, unknown>>,
  capabilities: UnifiedPrintCapabilities,
  options: { readonly style: "full" | "interval" | "half" | "none"; readonly endCut: boolean },
): Partial<UnifiedPrintDraftSettings> {
  const result = printCoordination.applyCutUiToSettings(
    toMonoSettings(settings),
    toMonoCapabilities(capabilities),
    options,
  );
  return (result?.settings ?? settings) as Partial<UnifiedPrintDraftSettings>;
}

export interface RuntimeRecommendationDiff {
  readonly key: string;
  readonly label: string;
  readonly recommended: unknown;
  readonly current: unknown;
}

export function recommendationDifferencesSafe(
  settings:
    | UnifiedPrintDraftSettings
    | UnifiedPrintSettingsPayload
    | Readonly<Record<string, unknown>>,
  capabilities: UnifiedPrintCapabilities | null,
): readonly RuntimeRecommendationDiff[] {
  if (!capabilities) return [];
  return printSettings.recommendationDifferences(
    toMonoSettings(settings),
    toMonoCapabilities(capabilities),
  );
}

export type RuntimeSupplyItem = Pick<
  SupplyCatalogItem,
  "value" | "label" | "triggerLabel" | "expectedMediaType"
>;

export function buildSupplyCatalogSafe(
  capabilities: UnifiedPrintCapabilities | null,
  suppliesData: unknown,
  printer: UnifiedPrintPrinter | null = null,
): readonly RuntimeSupplyItem[] {
  if (!capabilities) return [];
  try {
    const catalog = supplySelect.buildSupplyCatalog({
      catalogue: suppliesData ?? null,
      capabilities: toMonoCapabilities(capabilities),
      printer: printer ? toPoolPrinterSummary(printer) : null,
    });
    return Array.isArray(catalog?.options) ? catalog.options : [];
  } catch {
    return [];
  }
}

export interface RuntimeGroupPoolResult {
  readonly primaryKey: string;
  readonly groups: readonly PoolVariantGroup[];
  readonly groupRejections: Readonly<Record<string, string>>;
}

export function groupPoolCandidatesSafe(params: {
  readonly primary: UnifiedPrintPrinter;
  readonly primaryCaps: UnifiedPrintCapabilities;
  readonly primarySettings: UnifiedPrintSettingsPayload;
  readonly primaryProfile: PrintModeProfile;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly candidateIds: readonly string[];
  readonly capabilitiesById: ReadonlyMap<string, UnifiedPrintCapabilities>;
}): RuntimeGroupPoolResult {
  const candidateIdSet = new Set(params.candidateIds);
  const candidates = params.printers
    .filter((p) => candidateIdSet.has(p.id) && p.id !== params.primary.id)
    .map(toPoolPrinterSummary);
  const candidateCapabilities = new Map<string, PrintCapabilities>();
  for (const [id, caps] of params.capabilitiesById.entries()) {
    candidateCapabilities.set(id, toMonoCapabilities(caps));
  }
  return printPoolVariants.groupPoolCandidates({
    primaryPrinter: toPoolPrinterSummary(params.primary),
    primaryCapabilities: toMonoCapabilities(params.primaryCaps),
    primarySettings: toMonoSettings(params.primarySettings),
    primaryProfile: params.primaryProfile,
    candidates,
    candidateCapabilities,
  });
}

export function summarizePoolCandidatesSafe(params: {
  readonly primary: UnifiedPrintPrinter;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly strategy: SchedulingStrategyId;
}): readonly {
  readonly printer: UnifiedPrintPrinter;
  readonly eligible: boolean;
  readonly reason: string;
}[] {
  const result: {
    readonly printer: UnifiedPrintPrinter;
    readonly eligible: boolean;
    readonly reason: string;
  }[] = [];
  const primarySummary = toPoolPrinterSummary(params.primary);
  for (const cand of params.printers) {
    if (cand.id === params.primary.id || cand.enabled === false) continue;
    if (!supportsPrintPool(cand)) continue;
    const reason = printPool.poolPeerReason(
      primarySummary,
      toPoolPrinterSummary(cand),
      params.strategy,
      { allowRerender: true },
    );
    result.push({
      printer: cand,
      eligible: !reason,
      reason: reason || "",
    });
  }
  return result;
}

export function buildPrintPlanSafe(params: {
  readonly hasDataset?: boolean;
  readonly dataView?: MonoDataView | null;
  readonly sequence?: MonoSequence | null;
  readonly options?: OutputRangeOptions;
  readonly limits?: OutputPlanLimits;
}): PrintPlan {
  return editorOutputRange.buildPrintPlan(params);
}

export function planResumeFromPhysicalRangeSafe(params: {
  readonly fromDraft?: boolean;
  readonly hasDataset?: boolean;
  readonly dataView?: MonoDataView | null;
  readonly sequence?: MonoSequence | null;
  readonly draftOptions?: OutputRangeOptions;
  readonly resume: ResumeRangeInput;
  readonly limits?: OutputPlanLimits;
}): ResumePlanResult {
  return editorOutputRange.planResumeFromPhysicalRange(params);
}

export function collectUnifiedContentHints(doc: UnifiedDocument): PrintContentHints {
  let bitmapImages = 0;
  let solidFills = 0;
  let limitedBarcodes = 0;
  for (const obj of doc.objects) {
    if (obj.visible === false) continue;
    if (obj.type === "image") bitmapImages += 1;
    else if (
      obj.type === "shape" &&
      obj.fill_color &&
      obj.fill_color.toLowerCase() !== "transparent"
    ) {
      solidFills += 1;
    } else if (obj.type === "barcode") limitedBarcodes += 1;
  }
  return {
    bitmap_images: bitmapImages,
    solid_fills: solidFills,
    limited_barcodes: limitedBarcodes,
  };
}

export function validateResumeStartPage(
  value: number,
  totalPages: number,
): {
  readonly startPage: number;
  readonly confirmedPages: number;
  readonly remainingPages: number;
} {
  if (!Number.isSafeInteger(totalPages) || totalPages < 1) {
    throw new Error("INVALID_TOTAL_PAGES");
  }
  const start = Number(value);
  if (!Number.isSafeInteger(start) || start < 1 || start > totalPages) {
    throw new Error("INVALID_START_PAGE");
  }
  return {
    startPage: start,
    confirmedPages: start - 1,
    remainingPages: totalPages - start + 1,
  };
}

export function buildEditorResumeRequest(
  opts: UnifiedRecoveryOptions,
  rawStartPage?: number | null,
): UnifiedResumeRequest {
  const startPage =
    typeof rawStartPage === "number" && Number.isSafeInteger(rawStartPage) && rawStartPage >= 1
      ? rawStartPage
      : opts.default_resume_page;
  const globalStart = opts.page_start_global + startPage - 1;
  const nativeMeta = opts.job?.native ?? null;
  const settings = asRecord(nativeMeta?.settings);
  const cutMode = typeof settings?.cut_mode === "string" ? settings.cut_mode : undefined;
  const cutEveryN =
    typeof settings?.cut_every_n === "number" && Number.isSafeInteger(settings.cut_every_n)
      ? settings.cut_every_n
      : undefined;
  const cutFirstGroupN =
    typeof settings?.cut_first_group_n === "number" &&
    Number.isSafeInteger(settings.cut_first_group_n)
      ? settings.cut_first_group_n
      : undefined;

  return {
    jobId: opts.job?.id ?? null,
    ...(opts.source_ref?.source_kind ? { sourceKind: opts.source_ref.source_kind } : {}),
    ...(opts.source_ref?.editor_kind ? { editorKind: opts.source_ref.editor_kind } : {}),
    ...(opts.job?.printer_id ? { printerId: opts.job.printer_id } : {}),
    draftId: opts.source_ref?.draft_id ?? null,
    templateId: opts.source_ref?.template_id ?? null,
    startPage: globalStart,
    endPage: opts.page_end_global,
    totalPages: opts.batch ? opts.batch.total_pages : opts.total_pages,
    isBatchSegment: Boolean(nativeMeta?.batch || opts.batch),
    isContinuation: Boolean(
      (opts.job?.native?.recovery ?? opts.job?.recovery)?.resumed_from_job_id,
    ),
    jobCopies:
      typeof opts.job?.copies === "number" && Number.isSafeInteger(opts.job.copies)
        ? opts.job.copies
        : null,
    jobSourcePages:
      typeof nativeMeta?.source_pages === "number" && Number.isSafeInteger(nativeMeta.source_pages)
        ? nativeMeta.source_pages
        : null,
    jobOutputPages:
      typeof nativeMeta?.output_pages === "number" && Number.isSafeInteger(nativeMeta.output_pages)
        ? nativeMeta.output_pages
        : null,
    jobSettings: settings
      ? {
          reverse_order: Boolean(settings.reverse_order),
          collate: Boolean(settings.collate),
          ...(cutMode === "every_n" && cutEveryN !== undefined
            ? {
                cut_mode: "every_n",
                cut_every_n: cutEveryN,
                ...(cutFirstGroupN !== undefined ? { cut_first_group_n: cutFirstGroupN } : {}),
              }
            : {}),
        }
      : null,
  };
}

export {
  editorPage,
  printConfiguration,
  printCoordination,
  printPool,
  printSettings,
  printSettingsBrother,
  printSettingsQl2,
  supplySelect,
};
