/**
 * Unified print preview & job preparation engine.
 *
 * Strictly delegates all raster/PNG/PDF/JSON output to `../../canvas/export/index.ts` (P5-1)
 * so monochrome documents keep 0-diff pixel parity with the legacy monochrome editor,
 * while bicolor and full-color documents share the exact unified color pipeline.
 */
import {
  base64ToBlob,
  blobToBase64,
  computeNextSequenceAfterPrint,
  exportUnifiedPages,
  pdfColorModeForDocument,
  resolveUnifiedPrintPlan,
  rotatePngBlob90Ccw,
  rotatePngBlob90Cw,
  type UnifiedBatchPlanInput,
  type UnifiedExportServices,
  type UnifiedExportTargetSpec,
} from "../../canvas/export/index.ts";
import { extractVc500wResolution } from "../../host/printer-sync.ts";
import type {
  BatchJobItemRequest,
  BatchPrintJobRequest,
  UnifiedNativePrintJobRequest,
  UnifiedPrintPreviewRequest,
  UnifiedPrintSettingsPayload,
  UnifiedVariantInput,
} from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import {
  type OutputPlanLimits,
  type PrintModeProfile,
  printPoolVariants,
} from "../../shared-mono/index.ts";
import {
  clampEffectiveFieldMarginMm,
  cloneUnifiedDocWithCrossHeight,
} from "./unified-effective-print-settings.ts";
import {
  asRecord,
  frozenCandidateTargetsSafe,
  groupPoolCandidatesSafe,
  isNativePrinter,
  MAX_IPP_BATCH_BYTES,
  MAX_IPP_BATCH_JOBS,
  MAX_IPP_JOB_BYTES,
  resolveEffectiveHalfCut,
  supportsPrintPool,
  toMonoCapabilities,
  verifyNativePreviewSafe,
} from "./unified-mono-adapters.ts";
import {
  type PrintMediaMismatchResult,
  prepareLocalMismatchPreview,
} from "./unified-print-media-check.ts";
import { mapVariantDynamicMetadata } from "./unified-print-preview-helpers.ts";
import {
  buildUnifiedSourceRef,
  isBicolorPrintActive,
  isVc500wAdapter,
  resolveActiveProfile,
  resolveEffectivePrintSettings,
  serializeSettingsForBackend,
} from "./unified-print-settings.ts";
import { buildExportServicesBridge, generateIdempotencyKey } from "./unified-print-submit.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPoolState,
  UnifiedPreparedPreview,
  UnifiedPreviewPageView,
  UnifiedPreviewVariantView,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedPrintSequenceInput,
  UnifiedTilingState,
} from "./unified-print-types.ts";

function estimateBase64Bytes(base64: string): number {
  const trimmed = base64.trim();
  if (!trimmed) return 0;
  const padding = trimmed.endsWith("==") ? 2 : trimmed.endsWith("=") ? 1 : 0;
  return Math.max(0, Math.floor((trimmed.length * 3) / 4) - padding);
}

export function buildUnifiedPlanInput(params: {
  readonly doc: UnifiedDocument;
  readonly range: UnifiedPrintRangeState;
  readonly tilingEnabled: boolean;
  readonly dataInput?: UnifiedPrintDataInput | null;
  readonly sequenceInput?: UnifiedPrintSequenceInput | null;
  readonly resumeState?: UnifiedActiveResumeState | null;
  readonly limits?: OutputPlanLimits;
}): UnifiedBatchPlanInput {
  const { doc, range, tilingEnabled, dataInput, sequenceInput, resumeState, limits } = params;
  const seq = sequenceInput?.sequence ?? doc.sequence ?? null;
  if (resumeState?.kind === "exact_slice" && resumeState.exactPlan) {
    return {
      plan: resumeState.exactPlan,
      dataView: dataInput?.dataView ?? null,
      sequence: seq,
      limits,
      currentRow: dataInput?.currentRow,
      currentIndex: dataInput?.previewRow ?? 0,
    };
  }
  return {
    dataView: dataInput?.dataView ?? null,
    rangeOptions: {
      range_mode: range.range_mode,
      row_start: range.row_start,
      row_end: range.row_end,
      range_every: range.range_every,
      include_hidden: range.include_hidden,
      preview_row: dataInput?.previewRow ?? 0,
      copies: range.copies,
      copies_column: range.copies_column || "",
      serial_count: range.serial_count,
      reset_after_print: range.reset_after_print,
      reset_per_record: range.reset_per_record,
      tiled: tilingEnabled,
    },
    limits,
    sequence: seq,
    currentRow: dataInput?.currentRow,
    currentIndex: dataInput?.previewRow ?? 0,
  };
}

function buildTargetSpecForDevice(params: {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly settings: UnifiedPrintDraftSettings;
  readonly range: UnifiedPrintRangeState;
  readonly tiling: UnifiedTilingState;
  readonly signal?: AbortSignal;
}): UnifiedExportTargetSpec {
  const { doc, printer, capabilities, profile, settings, range, tiling, signal } = params;
  const isNative = isNativePrinter(printer) && Boolean(capabilities?.native);
  const vc500w = isVc500wAdapter(printer, capabilities);
  const bicolor = isBicolorPrintActive(doc, printer, capabilities);
  const effective = resolveEffectivePrintSettings({
    doc,
    draft: settings,
    printer,
    capabilities,
    profile: isNative ? profile : null,
    tiled: tiling.enabled,
  });
  const resolution =
    vc500w && capabilities
      ? (extractVc500wResolution(capabilities, effective.mode) ?? undefined)
      : undefined;

  return {
    capabilities: isNative && capabilities ? toMonoCapabilities(capabilities) : null,
    profile: isNative ? profile : null,
    settingsMarginMm: effective.marginMm,
    mirrorOutput: effective.bitmapMirror,
    compensatePortraitRotationForBackendMirror:
      effective.compensatePortraitRotationForBackendMirror,
    ...(resolution ? { resolution } : {}),
    ...(bicolor && profile ? { printablePins: profile.printable_height_points } : {}),
    ...(bicolor ? { bicolorMode: effective.bicolorDither ? "dither" : "threshold" } : {}),
    includeBleed: doc.color_mode === "full_color",
    tiling: tiling.enabled
      ? {
          enabled: true,
          width_mm: tiling.width_mm,
          height_mm: tiling.height_mm,
          overlap_mm: tiling.overlap_mm,
          selected_tiles: tiling.selected_tiles,
        }
      : null,
    allowAutoLength: true,
    autoRowLength: range.auto_row_length,
    rasterizeMonochrome: doc.color_mode === "monochrome",
    enforceNativePadding: isNative,
    signal,
  };
}

async function maybeRotatePortraitBicolorPages(
  doc: UnifiedDocument,
  printer: UnifiedPrintPrinter,
  capabilities: UnifiedPrintCapabilities | null,
  pagesBase64: readonly string[],
  compensateForBackendMirror = false,
): Promise<{ readonly pages: readonly string[]; readonly rotated: boolean }> {
  const shouldRotate =
    isBicolorPrintActive(doc, printer, capabilities) && doc.canvas.orientation === "portrait";
  if (!shouldRotate) return { pages: pagesBase64, rotated: false };
  const rotateFn = compensateForBackendMirror ? rotatePngBlob90Ccw : rotatePngBlob90Cw;
  const rotated: string[] = [];
  for (const b64 of pagesBase64) {
    const blob = base64ToBlob(b64, "image/png");
    const rotatedBlob = await rotateFn(blob);
    rotated.push(await blobToBase64(rotatedBlob));
  }
  return { pages: rotated, rotated: true };
}

export interface PrepareUnifiedPreviewParams {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly capabilitiesById: ReadonlyMap<string, UnifiedPrintCapabilities>;
  readonly settings: UnifiedPrintDraftSettings;
  readonly range: UnifiedPrintRangeState;
  readonly tiling: UnifiedTilingState;
  readonly pool: UnifiedPoolState;
  readonly dataInput?: UnifiedPrintDataInput | null;
  readonly sequenceInput?: UnifiedPrintSequenceInput | null;
  readonly resumeState?: UnifiedActiveResumeState | null;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedExportServices;
  readonly templateId?: string | null;
  readonly draftId?: string | null;
  readonly mediaMismatch?: PrintMediaMismatchResult | null;
  readonly signal?: AbortSignal;
}

/**
 * Generates pages via P5-1 (`exportUnifiedPages`), runs backend native preview or prepares
 * an IPP batch payload, and returns a verified `UnifiedPreparedPreview`.
 */
export async function prepareUnifiedPreview(
  params: PrepareUnifiedPreviewParams,
): Promise<UnifiedPreparedPreview> {
  const {
    doc,
    printer,
    printers,
    capabilities,
    capabilitiesById,
    settings,
    range,
    tiling,
    pool,
    dataInput,
    sequenceInput,
    resumeState,
    host,
    exportServices,
    templateId,
    draftId,
    mediaMismatch,
    signal,
  } = params;

  const services = buildExportServicesBridge(host, exportServices);
  const planInput = buildUnifiedPlanInput({
    doc,
    range,
    tilingEnabled: tiling.enabled,
    dataInput,
    sequenceInput,
    resumeState,
    limits: capabilities?.limits,
  });
  const jobTitle = range.job_title.trim() || t("shell.untitled");
  const isNative = isNativePrinter(printer) && Boolean(capabilities?.native);

  // When edited media differs from loaded media, render a local preview using the selected
  // consumable so preview works cleanly without sending an invalid request to backend.
  if (mediaMismatch?.mismatch) {
    return prepareLocalMismatchPreview({
      doc,
      printer,
      capabilities,
      settings,
      range,
      tiling,
      planInput,
      services,
      mismatch: mediaMismatch,
      signal,
    });
  }

  // --- IPP / Generic printer branch ---
  if (!isNative) {
    const targetSpec = buildTargetSpecForDevice({
      doc,
      printer,
      capabilities: null,
      profile: null,
      settings,
      range,
      tiling,
      signal,
    });
    const batchExport = await exportUnifiedPages(doc, planInput, targetSpec, services);
    const rawCaps = asRecord(printer.capabilities);
    const formats = Array.isArray(rawCaps?.document_formats)
      ? rawCaps.document_formats.filter((f): f is string => typeof f === "string")
      : [];
    const supportsPdf = formats.includes("application/pdf") && Boolean(services.exportPdf);
    const supportsPng = formats.includes("image/png") || formats.length === 0;
    if (!supportsPdf && !supportsPng) throw new Error(t("uPrint.ipp.noFormat"));

    const batchId = generateIdempotencyKey();
    const copies = Math.max(1, batchExport.plan.uniformCopies);
    const jobs: BatchJobItemRequest[] = [];
    let totalBytes = 0;

    if (supportsPdf && services.exportPdf) {
      const pdfResp = await services.exportPdf({
        pages: batchExport.pages.map((p) => ({
          png_base64: p.pngBase64,
          width_mm: p.widthMm,
          height_mm: p.heightMm,
        })),
        title: jobTitle,
        color_mode: pdfColorModeForDocument(doc.color_mode),
      });
      const bytes = estimateBase64Bytes(pdfResp.pdf_base64);
      if (bytes > MAX_IPP_JOB_BYTES) throw new Error(t("uPrint.err.batchTooBig"));
      jobs.push({
        printer_id: printer.id,
        name: jobTitle,
        document_format: "application/pdf",
        copies,
        payload_base64: pdfResp.pdf_base64,
        idempotency_key: `${batchId}-0`,
      });
    } else {
      if (batchExport.pages.length > MAX_IPP_BATCH_JOBS) {
        throw new Error(t("uPrint.err.batchTooMany"));
      }
      for (const [i, page] of batchExport.pages.entries()) {
        const bytes = estimateBase64Bytes(page.pngBase64);
        if (bytes > MAX_IPP_JOB_BYTES) throw new Error(t("uPrint.err.batchTooBig"));
        totalBytes += bytes;
        if (totalBytes > MAX_IPP_BATCH_BYTES) throw new Error(t("uPrint.err.batchTooBig"));
        jobs.push({
          printer_id: printer.id,
          name: batchExport.pages.length > 1 ? `${jobTitle} (${i + 1})` : jobTitle,
          document_format: "image/png",
          copies,
          payload_base64: page.pngBase64,
          idempotency_key: `${batchId}-${i}`,
        });
      }
    }

    const batchRequest: BatchPrintJobRequest = { batch_id: batchId, jobs };
    const previewPages: UnifiedPreviewPageView[] = batchExport.pages.map((p, idx) => ({
      pngBase64: p.pngBase64,
      widthPx: p.widthPx,
      heightPx: p.heightPx,
      widthMm: p.widthMm,
      heightMm: p.heightMm,
      finalLengthMm: p.finalLengthMm,
      deviceMarginMm: p.deviceMarginMm,
      hasDeviceMargin: p.hasDeviceMargin,
      sourceIndex: idx,
      cutAfter: false,
      halfCutAfter: null,
    }));
    const outputOrder: number[] = [];
    for (let copy = 0; copy < copies; copy += 1) {
      for (let idx = 0; idx < previewPages.length; idx += 1) outputOrder.push(idx);
    }

    return {
      kind: "ipp",
      printerId: printer.id,
      adapter: printer.adapter ?? "ipp",
      totalSourcePages: previewPages.length,
      totalOutputPages: outputOrder.length,
      pages: previewPages,
      outputOrder,
      cutAfter: outputOrder.map(() => false),
      halfCutAfter: outputOrder.map(() => null),
      warnings: batchExport.warnings,
      profile: null,
      effectiveSettings: null,
      schedulingSummary: null,
      dispatchMode: "fixed",
      autoDistribute: false,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest,
      plan: batchExport.plan,
      nextSequence: batchExport.nextSequence,
      ippFormat: supportsPdf ? "application/pdf" : "image/png",
    };
  }

  // --- Native printer branch ---
  if (!capabilities) throw new Error(t("uPrint.capsError"));

  const profile = resolveActiveProfile(capabilities, settings);
  const serializedSettings = serializeSettingsForBackend(settings, printer, capabilities, doc, {
    tiled: tiling.enabled,
  });
  const targetSpec = buildTargetSpecForDevice({
    doc,
    printer,
    capabilities,
    profile,
    settings,
    range,
    tiling,
    signal,
  });

  const batchExport = await exportUnifiedPages(doc, planInput, targetSpec, services);
  const syncedMargin = clampEffectiveFieldMarginMm(
    capabilities,
    batchExport.deviceMarginMm,
    profile,
  );
  const effectiveSerializedSettings: UnifiedPrintSettingsPayload =
    syncedMargin !== null ? { ...serializedSettings, margin_mm: syncedMargin } : serializedSettings;
  const { pages: primaryPagesBase64, rotated } = await maybeRotatePortraitBicolorPages(
    doc,
    printer,
    capabilities,
    batchExport.pages.map((p) => p.pngBase64),
    Boolean(targetSpec.compensatePortraitRotationForBackendMirror),
  );
  const copies = Math.max(1, batchExport.plan.uniformCopies);

  const poolAllowed = supportsPrintPool(printer, capabilities);
  const activeCandidateIds = poolAllowed ? pool.candidateIds.filter((id) => id !== printer.id) : [];
  const dispatchMode: "fixed" | "pool" = activeCandidateIds.length > 0 ? "pool" : "fixed";
  const splitEnabled = dispatchMode === "pool" && pool.split;

  const variantsPayload: UnifiedVariantInput[] = [];
  let groupRejections: Readonly<Record<string, string>> = {};
  const variantLabelById = new Map<string, string>();
  const variantExportPagesById = new Map<string, typeof batchExport.pages>();

  if (dispatchMode === "pool" && pool.strategy === "width_and_color" && profile) {
    const grouped = groupPoolCandidatesSafe({
      primary: printer,
      primaryCaps: capabilities,
      primarySettings: effectiveSerializedSettings,
      primaryProfile: profile,
      printers,
      candidateIds: activeCandidateIds,
      capabilitiesById,
    });
    groupRejections = grouped.groupRejections;
    for (const group of grouped.groups) {
      if (group.variant_id === printPoolVariants.PRIMARY_VARIANT_ID) continue;
      const { doc: groupDoc, overflow } = cloneUnifiedDocWithCrossHeight(doc, group.profile);
      if (overflow) {
        groupRejections = {
          ...groupRejections,
          ...Object.fromEntries(
            group.printer_ids.map((pid) => [pid, t("uPrint.warn.widthMismatch")]),
          ),
        };
        continue;
      }
      const groupPrinter = printers.find((p) => p.id === group.representative.id) ?? null;
      const groupCaps = capabilitiesById.get(group.representative.id) ?? null;
      const groupEffective = resolveEffectivePrintSettings({
        doc: groupDoc,
        draft: settings,
        printer: groupPrinter,
        capabilities: groupCaps,
        profile: group.profile,
        tiled: tiling.enabled,
      });
      const groupExport = await exportUnifiedPages(
        groupDoc,
        planInput,
        {
          ...targetSpec,
          capabilities: group.capabilities,
          profile: group.profile,
          mirrorOutput: groupEffective.bitmapMirror,
          compensatePortraitRotationForBackendMirror:
            groupEffective.compensatePortraitRotationForBackendMirror,
        },
        services,
      );
      const groupSyncedMargin = clampEffectiveFieldMarginMm(
        group.capabilities,
        groupExport.deviceMarginMm,
        group.profile,
      );
      const groupSettings: UnifiedPrintSettingsPayload = {
        ...group.settings,
        mirror: groupEffective.backendMirror,
        ...(groupSyncedMargin !== null ? { margin_mm: groupSyncedMargin } : {}),
      };
      variantLabelById.set(
        group.variant_id,
        `${group.representative.model ?? group.representative.name ?? group.representative.id} (${group.profile.head_dpi} dpi)`,
      );
      variantExportPagesById.set(group.variant_id, groupExport.pages);
      variantsPayload.push({
        variant_id: group.variant_id,
        representative_printer_id: group.representative.id,
        settings: groupSettings,
        pages_base64: groupExport.pages.map((p) => p.pngBase64),
        ...(groupExport.warnings.length > 0 ? { warnings: groupExport.warnings } : {}),
      });
    }
  }

  // Matches Rust `src/native_preview.rs::PreviewInput` (`#[serde(deny_unknown_fields)]`).
  const backendPreviewBody: UnifiedPrintPreviewRequest = {
    printer_id: printer.id,
    pages_base64: primaryPagesBase64,
    copies,
    settings: effectiveSerializedSettings,
    ...(activeCandidateIds.length > 0
      ? {
          candidate_printer_ids: activeCandidateIds,
          priority: pool.priority,
          scheduling_strategy: pool.strategy,
          ...(splitEnabled ? { split: true } : {}),
          ...(variantsPayload.length > 0 ? { variants: variantsPayload } : {}),
          ...(Object.keys(groupRejections).length > 0 ? { group_rejections: groupRejections } : {}),
        }
      : {}),
    ...(tiling.enabled ? { tiled: true } : {}),
  };

  const rawPreview = await host.previewPrint(backendPreviewBody);
  const verifiedPreview = verifyNativePreviewSafe(rawPreview, primaryPagesBase64.length, copies, {
    printer_id: printer.id,
    candidate_printer_ids: activeCandidateIds,
    priority: pool.priority,
    ...(activeCandidateIds.length > 0 ? { scheduling_strategy: pool.strategy } : {}),
  });

  const resolvedDispatchMode = verifiedPreview.dispatch_mode ?? dispatchMode;
  const frozenTargets =
    resolvedDispatchMode === "pool"
      ? frozenCandidateTargetsSafe(verifiedPreview.scheduling?.targets)
      : [];
  const usedVariantIds = new Set(
    frozenTargets
      .map((item) => item.variant_id)
      .filter((id): id is string => typeof id === "string" && id !== "" && id !== "primary"),
  );
  const frozenVariants = variantsPayload
    .filter((v) => usedVariantIds.has(v.variant_id))
    .map((v) => {
      const pv = verifiedPreview.variants?.find(
        (item) => item.variant_id === v.variant_id && item.eligible !== false,
      );
      return {
        variant_id: v.variant_id,
        representative_printer_id: v.representative_printer_id,
        settings: pv?.effective_settings ?? v.settings,
        pages_base64: [...v.pages_base64],
      };
    });

  const effectiveSettings =
    verifiedPreview.effective_settings && Object.keys(verifiedPreview.effective_settings).length > 0
      ? verifiedPreview.effective_settings
      : effectiveSerializedSettings;

  const sourceRef = buildUnifiedSourceRef({ templateId, draftId });
  const splitActive =
    !verifiedPreview.auto_distribute &&
    splitEnabled &&
    resolvedDispatchMode === "pool" &&
    (verifiedPreview.split_plan?.segments.length ?? 0) > 1;

  const nativeRequest: UnifiedNativePrintJobRequest = {
    printer_id: printer.id,
    name: jobTitle,
    pages_base64: [...primaryPagesBase64],
    copies,
    settings: effectiveSettings,
    media_signature: verifiedPreview.media_signature ?? null,
    target_fingerprint: verifiedPreview.target_fingerprint ?? null,
    ...(verifiedPreview.plan_fingerprint
      ? { plan_fingerprint: verifiedPreview.plan_fingerprint }
      : {}),
    idempotency_key: generateIdempotencyKey(),
    dispatch_mode: resolvedDispatchMode,
    candidate_targets: frozenTargets,
    priority: pool.priority,
    ...(resolvedDispatchMode === "pool"
      ? { scheduling_strategy: verifiedPreview.scheduling?.strategy ?? pool.strategy }
      : {}),
    ...(frozenVariants.length > 0 ? { variants: frozenVariants } : {}),
    ...(splitActive ? { split: true } : {}),
    source_ref: sourceRef,
    ...(tiling.enabled ? { tiled: true } : {}),
  };

  const normalizedHalfCut: readonly (boolean | null)[] = verifiedPreview.half_cut_after.map((hc) =>
    resolveEffectiveHalfCut(hc, effectiveSettings, capabilities.adapter, capabilities),
  );

  const previewPages: UnifiedPreviewPageView[] = verifiedPreview.source_pages.map((sp, idx) => ({
    pngBase64: sp.png_base64,
    widthPx: sp.width,
    heightPx: sp.height,
    widthMm: batchExport.pages[idx]?.widthMm,
    heightMm: batchExport.pages[idx]?.heightMm,
    finalLengthMm: batchExport.pages[idx]?.finalLengthMm,
    deviceMarginMm: batchExport.pages[idx]?.deviceMarginMm,
    hasDeviceMargin: batchExport.pages[idx]?.hasDeviceMargin,
    sourceIndex: idx,
    cutAfter: Boolean(verifiedPreview.cut_after[idx]),
    halfCutAfter: idx < normalizedHalfCut.length ? (normalizedHalfCut[idx] ?? null) : false,
  }));

  const variants: UnifiedPreviewVariantView[] = (verifiedPreview.variants ?? []).map((v) => {
    const vEffectiveSettings = v.effective_settings ?? effectiveSettings;
    const vRepPrinter = v.printer_ids?.length
      ? printers.find((p) => p.id === v.printer_ids?.[0])
      : null;
    const vAdapter = vRepPrinter?.adapter ?? null;
    const vCaps = vRepPrinter ? (capabilitiesById.get(vRepPrinter.id) ?? null) : null;
    const rawVHalfCut = v.half_cut_after ?? verifiedPreview.half_cut_after;
    const vHalfCut: readonly (boolean | null)[] = rawVHalfCut.map((hc) =>
      resolveEffectiveHalfCut(hc, vEffectiveSettings, vAdapter, vCaps),
    );
    const exportedVPages = v.use_primary_pages
      ? batchExport.pages
      : variantExportPagesById.get(v.variant_id);
    const vFeedDpi = v.profile?.feed_dpi ?? 0;
    const vHeadDpi = v.profile?.head_dpi ?? 0;
    const vPages = (
      v.use_primary_pages ? verifiedPreview.source_pages : (v.source_pages ?? [])
    ).map((sp, idx) => {
      const exp = exportedVPages?.[idx];
      const fallbackW = vFeedDpi > 0 ? (sp.width * 25.4) / vFeedDpi : undefined;
      const fallbackH = vHeadDpi > 0 ? (sp.height * 25.4) / vHeadDpi : undefined;
      return {
        pngBase64: sp.png_base64,
        widthPx: sp.width,
        heightPx: sp.height,
        widthMm: exp?.widthMm ?? fallbackW,
        heightMm: exp?.heightMm ?? fallbackH,
        finalLengthMm: exp?.finalLengthMm ?? fallbackW,
        deviceMarginMm: exp?.deviceMarginMm,
        hasDeviceMargin: exp?.hasDeviceMargin,
        sourceIndex: idx,
        cutAfter: Boolean((v.cut_after ?? verifiedPreview.cut_after)[idx]),
        halfCutAfter: idx < vHalfCut.length ? (vHalfCut[idx] ?? null) : false,
      };
    });
    return {
      variantId: v.variant_id,
      label: variantLabelById.get(v.variant_id) ?? v.model ?? v.variant_id,
      printerIds: v.printer_ids ?? [],
      eligible: v.eligible !== false,
      error: v.error ?? null,
      pages: vPages,
      outputOrder: v.output_order ?? verifiedPreview.output_order,
      cutAfter: v.cut_after ?? verifiedPreview.cut_after,
      halfCutAfter: vHalfCut,
      ...(v.leading_pad_dots ? { leadingPadDots: v.leading_pad_dots } : {}),
      ...(v.leading_pad_mm ? { leadingPadMm: v.leading_pad_mm } : {}),
      ...(v.pre_print_cut_before ? { prePrintCutBefore: v.pre_print_cut_before } : {}),
      ...mapVariantDynamicMetadata(v),
      profile: v.profile ?? null,
      effectiveSettings: vEffectiveSettings,
    };
  });

  const mergedWarnings = Array.from(
    new Set([...batchExport.warnings, ...(verifiedPreview.warnings ?? [])]),
  );

  const selectedPrinterId = verifiedPreview.scheduling?.selected_printer_id ?? null;
  const selectedVariantId =
    selectedPrinterId && Array.isArray(verifiedPreview.scheduling?.candidates)
      ? (verifiedPreview.scheduling.candidates.find((c) => c.printer_id === selectedPrinterId)
          ?.variant_id ?? null)
      : null;

  return {
    kind: "native",
    printerId: printer.id,
    adapter: capabilities.adapter,
    totalSourcePages: previewPages.length,
    totalOutputPages: verifiedPreview.output_order.length,
    pages: previewPages,
    outputOrder: verifiedPreview.output_order,
    cutAfter: verifiedPreview.cut_after,
    ...(verifiedPreview.cut_after_uncertain
      ? { cutAfterUncertain: verifiedPreview.cut_after_uncertain }
      : {}),
    halfCutAfter: normalizedHalfCut,
    ...(verifiedPreview.half_cut_after_uncertain
      ? { halfCutAfterUncertain: verifiedPreview.half_cut_after_uncertain }
      : {}),
    ...(verifiedPreview.leading_pad_dots
      ? { leadingPadDots: verifiedPreview.leading_pad_dots }
      : {}),
    ...(verifiedPreview.leading_pad_mm ? { leadingPadMm: verifiedPreview.leading_pad_mm } : {}),
    ...(verifiedPreview.pre_print_cut_before
      ? { prePrintCutBefore: verifiedPreview.pre_print_cut_before }
      : {}),
    ...(verifiedPreview.pre_print_cut_uncertain
      ? { prePrintCutUncertain: verifiedPreview.pre_print_cut_uncertain }
      : {}),
    ...(typeof verifiedPreview.pre_print_cut_estimated === "boolean"
      ? { prePrintCutEstimated: verifiedPreview.pre_print_cut_estimated }
      : {}),
    ...(verifiedPreview.page_lengths_mm ? { pageLengthsMm: verifiedPreview.page_lengths_mm } : {}),
    ...(typeof verifiedPreview.total_length_mm === "number"
      ? { totalLengthMm: verifiedPreview.total_length_mm }
      : {}),
    ...(typeof verifiedPreview.length_estimated === "boolean"
      ? { lengthEstimated: verifiedPreview.length_estimated }
      : {}),
    ...(selectedVariantId ? { selectedVariantId } : {}),
    warnings: mergedWarnings,
    profile: verifiedPreview.profile ?? profile,
    ...(verifiedPreview.selected_profile
      ? { selectedProfile: verifiedPreview.selected_profile }
      : {}),
    effectiveSettings,
    ...(verifiedPreview.selected_settings
      ? { selectedSettings: verifiedPreview.selected_settings }
      : {}),
    schedulingSummary: verifiedPreview.scheduling?.reason ?? null,
    dispatchMode: resolvedDispatchMode,
    autoDistribute: Boolean(verifiedPreview.auto_distribute),
    splitPlan: verifiedPreview.split_plan ?? null,
    variants,
    groupRejections,
    nativeRequest,
    batchRequest: null,
    plan: batchExport.plan,
    nextSequence: batchExport.nextSequence,
    rotatePreviewForPortrait: rotated,
  };
}

export { computeNextSequenceAfterPrint, resolveUnifiedPrintPlan };
