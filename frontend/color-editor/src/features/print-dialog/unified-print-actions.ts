/**
 * Export & cut-phase resume application helpers extracted from `unified-print-dialog-hooks.ts`
 * to keep each module focused and well within the 800-line ceiling.
 */
import {
  exportUnifiedJson,
  exportUnifiedPdf,
  exportUnifiedPng,
  type UnifiedExportServices,
} from "../../canvas/export/index.ts";
import type { SequenceSpec, UnifiedDocument } from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { createAsyncGuard } from "../../shared-mono/print-configuration.ts";
import {
  needsColorDowngrade,
  planResumeFromPhysicalRangeSafe,
  resolvePrinterMaxColorMode,
  toMonoCapabilities,
  toMonoSequence,
} from "./unified-mono-adapters.ts";
import { buildUnifiedPlanInput } from "./unified-print-engine.ts";
import { buildExportServicesBridge } from "./unified-print-submit.ts";
import { computeDefaultTileDimensions } from "./unified-print-tiling.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedPrintSequenceInput,
  UnifiedResumeRequest,
  UnifiedTilingState,
} from "./unified-print-types.ts";

const CUT_PHASE_INVALIDATING_FIELDS = new Set([
  "cut_mode",
  "cut_every_n",
  "reverse_order",
  "collate",
]);

export function invalidatesResumeCutPhase(changedField: string | undefined): boolean {
  return changedField !== undefined && CUT_PHASE_INVALIDATING_FIELDS.has(changedField);
}

export function mergeResumeSeedSettings(
  initialSettings: Partial<UnifiedPrintDraftSettings> | null | undefined,
  resumeCut: UnifiedActiveResumeState | null,
): Partial<UnifiedPrintDraftSettings> | null | undefined {
  if (resumeCut?.cutEveryN == null) return initialSettings;
  return {
    ...(initialSettings ?? {}),
    cut_mode: "every_n",
    cut_every_n: resumeCut.cutEveryN,
    cut_first_group_n: resumeCut.cutFirstGroupN,
  };
}

export function resolveSubmitToastKey(result: {
  readonly kind: string;
  readonly created: boolean;
}): "uPrint.toast.batchQueued" | "uPrint.toast.queued" | "uPrint.toast.alreadyQueued" {
  if (result.kind === "ipp") return "uPrint.toast.batchQueued";
  return result.created ? "uPrint.toast.queued" : "uPrint.toast.alreadyQueued";
}

export function resolvePostPrintSequenceUpdate(
  activeSequence: SequenceSpec | null | undefined,
  resetAfterPrint: boolean,
  nextSeq: SequenceSpec | null,
): SequenceSpec | null {
  if (!activeSequence?.enabled) return null;
  if (resetAfterPrint) {
    if (activeSequence.continue_offset !== 0 || activeSequence.reset_after_print !== true) {
      return { ...activeSequence, continue_offset: 0, reset_after_print: true };
    }
    return null;
  }
  return nextSeq;
}

export function buildDefaultRange(
  title: string | undefined,
  initial?: Partial<UnifiedPrintRangeState> | null,
  sequence?: { readonly reset_after_print?: boolean; readonly reset_per_record?: boolean } | null,
): UnifiedPrintRangeState {
  return {
    copies: initial?.copies ?? 1,
    range_mode: initial?.range_mode ?? "all",
    row_start: initial?.row_start ?? 1,
    row_end: initial?.row_end ?? null,
    range_every: initial?.range_every ?? 1,
    include_hidden: initial?.include_hidden ?? false,
    copies_column: initial?.copies_column ?? "",
    serial_count: initial?.serial_count ?? 1,
    reset_after_print: initial?.reset_after_print ?? sequence?.reset_after_print !== false,
    reset_per_record: initial?.reset_per_record ?? Boolean(sequence?.reset_per_record),
    auto_row_length: initial?.auto_row_length ?? false,
    job_title: initial?.job_title ?? title ?? "",
  };
}

export function buildDefaultTiling(
  docWidthMm: number,
  docHeightMm: number,
  initial?: Partial<UnifiedTilingState> | null,
  profile?: PrintModeProfile | null,
): UnifiedTilingState {
  const defaults = computeDefaultTileDimensions(docWidthMm, docHeightMm, profile);
  return {
    enabled: initial?.enabled ?? false,
    width_mm: initial?.width_mm ?? defaults.width_mm,
    height_mm: initial?.height_mm ?? defaults.height_mm,
    overlap_mm: initial?.overlap_mm ?? 0,
    selected_tiles: initial?.selected_tiles ?? null,
  };
}

export interface AppliedEditorResumeResult {
  readonly ok: true;
  readonly rangePatch: Partial<UnifiedPrintRangeState>;
  readonly settingsPatch: Partial<UnifiedPrintDraftSettings>;
  readonly activeResume: UnifiedActiveResumeState;
}

export interface AppliedEditorResumeError {
  readonly ok: false;
  readonly message: string;
}

export function computeEditorResumePatch(params: {
  readonly req: UnifiedResumeRequest;
  readonly doc: UnifiedDocument;
  readonly dataInput: UnifiedPrintDataInput | null;
  readonly sequenceInput: UnifiedPrintSequenceInput | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly maxCopies: number;
}): AppliedEditorResumeResult | AppliedEditorResumeError {
  const { req, doc, dataInput, sequenceInput, capabilities, maxCopies } = params;
  const hasDataset = Boolean(dataInput?.dataView && dataInput.dataView.allRows.length > 0);
  const planResult = planResumeFromPhysicalRangeSafe({
    fromDraft: Boolean(req.draftId),
    hasDataset,
    dataView: dataInput?.dataView ?? null,
    sequence: toMonoSequence(sequenceInput?.sequence ?? doc.sequence ?? null),
    resume: {
      startPage: req.startPage,
      endPage: req.endPage ?? null,
      isBatchSegment: req.isBatchSegment,
      isContinuation: req.isContinuation,
      jobCopies: req.jobCopies ?? 1,
      jobSourcePages: req.jobSourcePages ?? 1,
      jobOutputPages: req.jobOutputPages ?? undefined,
      jobSettings: req.jobSettings ?? { reverse_order: false, collate: false },
    },
    limits: capabilities?.limits,
  });

  if (!planResult.ok) {
    return { ok: false, message: planResult.message };
  }

  const cutPatch: Partial<UnifiedPrintDraftSettings> =
    planResult.cutEveryN != null
      ? {
          cut_mode: "every_n",
          cut_every_n: planResult.cutEveryN,
          cut_first_group_n: planResult.cutFirstGroupN,
        }
      : {};

  if (planResult.kind === "range") {
    return {
      ok: true,
      rangePatch: {
        range_mode: "range",
        row_start: planResult.rowStart,
        row_end: planResult.rowEnd,
        range_every: planResult.rangeEvery,
        include_hidden: planResult.includeHidden,
        copies: Math.min(maxCopies, planResult.copies),
      },
      settingsPatch: {
        reverse_order: planResult.reverseOrder,
        collate: planResult.collate,
        ...cutPatch,
      },
      activeResume: {
        kind: "range",
        summaryText: planResult.summaryText,
        totalOutputPages: planResult.totalOutputPages,
        cutEveryN: planResult.cutEveryN,
        cutFirstGroupN: planResult.cutFirstGroupN,
        exactPlan: null,
      },
    };
  }

  return {
    ok: true,
    rangePatch: { copies: 1, include_hidden: planResult.includeHidden },
    settingsPatch: { reverse_order: false, collate: false, ...cutPatch },
    activeResume: {
      kind: "exact_slice",
      summaryText: planResult.summaryText,
      totalOutputPages: planResult.totalOutputPages,
      cutEveryN: planResult.cutEveryN,
      cutFirstGroupN: planResult.cutFirstGroupN,
      exactPlan: planResult.plan,
    },
  };
}

export async function runUnifiedDialogExport(params: {
  readonly format: "png" | "pdf" | "json";
  readonly doc: UnifiedDocument;
  readonly title: string | undefined;
  readonly range: UnifiedPrintRangeState;
  readonly settings: UnifiedPrintDraftSettings;
  readonly tiling: UnifiedTilingState;
  readonly tilingSupported: boolean;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly activeProfile: PrintModeProfile | null;
  readonly dataInput: UnifiedPrintDataInput | null;
  readonly sequenceInput: UnifiedPrintSequenceInput | null;
  readonly activeResume: UnifiedActiveResumeState | null;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedExportServices;
}): Promise<readonly string[]> {
  const {
    format,
    doc,
    title,
    range,
    settings,
    tiling,
    tilingSupported,
    capabilities,
    activeProfile,
    dataInput,
    sequenceInput,
    activeResume,
    host,
    exportServices,
  } = params;
  const services = buildExportServicesBridge(host, exportServices);
  const jobTitle = range.job_title.trim() || title;

  if (format === "json") {
    exportUnifiedJson(doc, { title: jobTitle, download: true });
    return [];
  }

  const targetSpec = {
    capabilities: capabilities ? toMonoCapabilities(capabilities) : null,
    profile: activeProfile,
    settingsMarginMm: settings.margin_mm,
    includeBleed: doc.color_mode === "full_color",
    bicolorMode:
      doc.color_mode === "bicolor_black_red"
        ? ((settings.bicolor_dither ? "dither" : "threshold") as "dither" | "threshold")
        : undefined,
  };

  if (format === "png") {
    const res = await exportUnifiedPng(doc, {
      title: jobTitle,
      useDeviceResolution: Boolean(activeProfile),
      targetSpec,
      dataContext: {
        row: dataInput?.currentRow,
        sequence: sequenceInput?.sequence ?? doc.sequence ?? null,
        index: dataInput?.previewRow ?? 0,
      },
      services,
      download: true,
    });
    return res.warnings;
  }

  const res = await exportUnifiedPdf(doc, {
    title: jobTitle,
    useDeviceResolution: Boolean(activeProfile),
    planInput: buildUnifiedPlanInput({
      doc,
      range,
      tilingEnabled: tilingSupported && tiling.enabled,
      dataInput,
      sequenceInput,
      resumeState: activeResume,
      limits: capabilities?.limits,
    }),
    targetSpec,
    services,
    download: true,
  });
  return res.warnings;
}

export interface DialogAsyncGuard {
  readonly isMounted: () => boolean;
  readonly markMounted: () => void;
  readonly markUnmounted: () => void;
  readonly invalidateAll: () => void;
  readonly beginOp: (key: "matchDevice" | "sync" | "rollKind") => () => boolean;
  readonly beginSyncSignal: () => AbortSignal;
}

export function createDialogAsyncGuard(): DialogAsyncGuard {
  const guard = createAsyncGuard();
  return {
    isMounted: guard.isMounted,
    markMounted: guard.markMounted,
    markUnmounted: guard.markUnmounted,
    invalidateAll: guard.invalidateAll,
    beginOp: (key) => guard.begin(key),
    beginSyncSignal: () => guard.beginAbort("sync"),
  };
}

export function resolveMatchDesignSelection(
  result: {
    readonly selected_printer_id?: string | null;
    readonly candidates?: ReadonlyArray<Readonly<Record<string, unknown>>>;
  },
  printers: readonly UnifiedPrintPrinter[],
  doc: UnifiedDocument,
): { readonly matchedId: string | null; readonly targetName: string | null } {
  if (!result.selected_printer_id) return { matchedId: null, targetName: null };
  const backendPrinter = printers.find((p) => p.id === result.selected_printer_id);
  const backendColorOk =
    !backendPrinter ||
    !needsColorDowngrade(doc.color_mode, resolvePrinterMaxColorMode(backendPrinter, null));
  if (!backendColorOk) return { matchedId: null, targetName: null };
  const matchedId = result.selected_printer_id;
  const candidateName = result.candidates?.find((c) => c.printer_id === matchedId)?.name;
  const targetName =
    backendPrinter?.name ??
    (typeof candidateName === "string" && candidateName.trim() ? candidateName : null);
  return { matchedId, targetName };
}
