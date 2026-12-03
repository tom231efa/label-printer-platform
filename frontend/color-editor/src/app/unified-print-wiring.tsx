/**
 * Default P5-2 `UnifiedPrintDialog` slot renderer wired into `UnifiedEditorApp`.
 *
 * Adapts `UnifiedPrintDialogSlotContext` to `UnifiedPrintDialogProps` using memoized host,
 * data, sequence, and downgrade adapters so re-renders never trigger spurious capability or
 * preview reloads.
 */
import { useCallback, useMemo, useRef } from "react";
import {
  type UnifiedColorDowngradeCallback,
  type UnifiedPrintDataInput,
  UnifiedPrintDialog,
  type UnifiedPrintDialogProps,
  type UnifiedPrintHostServices,
  type UnifiedPrintRangeState,
  type UnifiedPrintSequenceInput,
} from "../features/print-dialog/index.ts";
import { type HostToastOptions, noticeSource } from "../host/bridge.ts";
import { translateUnifiedStoreError } from "../i18n/index.ts";
import type { MonoImageSettings } from "../model/index.ts";
import type { MonoDataView } from "../shared-mono/index.ts";
import {
  attachUnifiedDraftToNativeJobRequest,
  ensureDraftForPrintForStore,
} from "./unified-host-draft-bridge.ts";
import { resolveUnifiedCanvasShape } from "./unified-label-shape.ts";
import type { UnifiedPrintDialogSlotContext } from "./unified-print-slot.ts";

export function DefaultUnifiedPrintDialog({
  ctx,
}: {
  readonly ctx: UnifiedPrintDialogSlotContext;
}) {
  const ctxRef = useRef(ctx);
  ctxRef.current = ctx;
  const resolvedDraftByKeyRef = useRef<Map<string, string | null>>(new Map());

  const host = useMemo<UnifiedPrintHostServices>(() => {
    const apiClient = ctx.apiClient;
    return {
      getPrintCapabilities: (printerId) => apiClient.getPrintCapabilities(printerId),
      previewPrint: (input) => apiClient.previewPrint(input),
      submitNativeJob: async (input) => {
        const key = input.idempotency_key;
        const cache = resolvedDraftByKeyRef.current;
        let draftId: string | null;
        if (key && cache.has(key)) {
          draftId = cache.get(key) ?? null;
        } else {
          draftId = await ensureDraftForPrintForStore(
            ctxRef.current.store,
            input.source_ref?.draft_id ?? ctxRef.current.draftId,
          );
          if (key) {
            if (cache.size >= 20) {
              const firstKey = cache.keys().next().value;
              if (firstKey !== undefined) cache.delete(firstKey);
            }
            cache.set(key, draftId);
          }
        }
        return apiClient.submitNativeJob(attachUnifiedDraftToNativeJobRequest(input, draftId));
      },
      submitBatchJobs: async (input) => {
        await ensureDraftForPrintForStore(ctxRef.current.store, ctxRef.current.draftId).catch(
          () => null,
        );
        return apiClient.submitBatchJobs(input);
      },
      setPrinterRollMediaKind: async (printerId, rollMediaKind) => {
        const updated = await ctxRef.current.onConfirmRollMediaKind(printerId, rollMediaKind);
        if (updated) return updated;
        const fallback = ctxRef.current.printers.find((p) => p.id === printerId);
        return fallback ?? { id: printerId, name: printerId };
      },
      getSupplyCatalog: (options) => apiClient.getSupplyCatalog(options),
      proposePrintConfiguration: (printerId, input) =>
        apiClient.proposePrintConfiguration(printerId, input),
      matchDesign: (input) => apiClient.matchDesign(input),
      getJobRecoveryOptions: (jobId, resumeFromPage) =>
        apiClient.getJobRecoveryOptions(jobId, resumeFromPage),
      recoverJob: (jobId, input) => apiClient.recoverJob(jobId, input),
      resolveJob: (jobId, input) => apiClient.resolveJob(jobId, input),
      convertMonochromeImage: (input, options) => apiClient.convertMonochromeImage(input, options),
      exportPdf: (input) => apiClient.exportPdf(input),
      listPrinters: () => apiClient.listPrinters(),
      syncPrinters: (printerId, options) => ctxRef.current.onSyncPrinters(printerId, options),
      getDefaultStrategy: () =>
        ctxRef.current.defaultStrategy === "width_and_color"
          ? "width_and_color"
          : "model_and_media",
      onToast: (message, options) => {
        const rawKind = options?.kind ?? "info";
        const kind: "info" | "ok" | "error" | "warn" =
          rawKind === "success" || rawKind === "ok"
            ? "ok"
            : rawKind === "warning" || rawKind === "warn"
              ? "warn"
              : rawKind === "error"
                ? "error"
                : "info";
        const hostOptions: HostToastOptions | undefined =
          options &&
          (options.source ||
            options.sources?.length ||
            options.clearsSources?.length ||
            options.details?.length)
            ? {
                ...(options.source ? { source: options.source } : {}),
                ...(options.sources?.length ? { sources: options.sources } : {}),
                ...(options.clearsSources?.length ? { clearsSources: options.clearsSources } : {}),
                ...(options.details?.length ? { details: options.details } : {}),
              }
            : undefined;
        ctxRef.current.onNotify(message, kind, hostOptions);
      },
    };
  }, [ctx.apiClient]);

  const hasDataset = Boolean(ctx.dataMerge.dataset);
  const dataInput = useMemo<UnifiedPrintDataInput>(
    () => ({
      dataView: hasDataset ? (ctx.dataMerge.dataView as unknown as MonoDataView) : null,
      columns: hasDataset ? ctx.dataMerge.allFields : [],
      previewRow: ctx.dataMerge.previewRow,
      currentRow: ctx.dataMerge.canvasDataContext.row,
      onOpenDataPage: ctx.dataMerge.openDataPage,
    }),
    [
      hasDataset,
      ctx.dataMerge.dataView,
      ctx.dataMerge.allFields,
      ctx.dataMerge.previewRow,
      ctx.dataMerge.canvasDataContext.row,
      ctx.dataMerge.openDataPage,
    ],
  );

  const sequenceInput = useMemo<UnifiedPrintSequenceInput>(() => {
    const updateSequence = (next: typeof ctx.sequence) => {
      const res = ctxRef.current.store.getState().updateSequence(next);
      if (!res.ok) {
        ctxRef.current.onError(translateUnifiedStoreError(res.code), {
          source: noticeSource("sequence", "print-dialog"),
        });
      }
    };
    return {
      sequence: ctx.sequence,
      onAdvanceSequence: updateSequence,
      onUpdateSequence: updateSequence,
    };
  }, [ctx.sequence]);

  const initialRange = useMemo<Partial<UnifiedPrintRangeState>>(
    () => ({
      auto_row_length: ctx.autoRowLength,
      job_title: ctx.documentName,
      reset_after_print: ctx.sequence.reset_after_print,
      reset_per_record: ctx.sequence.reset_per_record,
    }),
    [
      ctx.autoRowLength,
      ctx.documentName,
      ctx.sequence.reset_after_print,
      ctx.sequence.reset_per_record,
    ],
  );

  const onRequestColorDowngrade = useCallback<UnifiedColorDowngradeCallback>((target, options) => {
    const outcome = ctxRef.current.colorModeController.requestDeviceOrSupplyChange(
      { colorMode: target.maxMode, name: target.label },
      {
        trigger: options?.trigger ?? "print",
        onCommitTarget: options?.onCommitTarget,
        onCancelTarget: options?.onCancelTarget,
      },
    );
    if (outcome.status === "confirmation_required") {
      return { status: "pending_downgrade" };
    }
    if (outcome.status === "compatible" || outcome.status === "applied") {
      return { status: "unchanged" };
    }
    options?.onCancelTarget?.();
    return undefined;
  }, []);

  const handleSelectPrinter = useCallback((printerId: string | null) => {
    void ctxRef.current.onSelectPrinter(printerId);
  }, []);

  const handleMonoImageSettingsChange = useCallback((next: MonoImageSettings) => {
    const res = ctxRef.current.store.getState().updateImageSettings(next);
    if (!res.ok) {
      ctxRef.current.onError(translateUnifiedStoreError(res.code), {
        source: noticeSource("mono-settings", "print-dialog"),
      });
    }
  }, []);

  const handleSubmitted = useCallback<NonNullable<UnifiedPrintDialogProps["onSubmitted"]>>(
    (result) => {
      const jobId =
        "job" in result.response
          ? (result.response.job?.id ?? "")
          : (result.response.jobs?.[0]?.id ?? "");
      ctxRef.current.onClearRecovery();
      ctxRef.current.onSubmitted(jobId);
    },
    [],
  );

  const handleClose = useCallback(() => {
    ctxRef.current.onClearRecovery();
    ctxRef.current.onClose();
  }, []);

  const documentLabelShape = useMemo(
    () => resolveUnifiedCanvasShape({ profile: null, document: ctx.document }).labelShape,
    [ctx.document],
  );

  return (
    <UnifiedPrintDialog
      open={ctx.open}
      document={ctx.document}
      labelShape={documentLabelShape}
      title={ctx.documentName}
      unit={ctx.unit}
      printers={ctx.printers}
      selectedPrinterId={ctx.selectedPrinterId}
      onSelectPrinter={handleSelectPrinter}
      host={host}
      exportServices={ctx.exportServices}
      dataInput={dataInput}
      sequenceInput={sequenceInput}
      templateId={ctx.activeTemplate?.id ?? null}
      draftId={ctx.draftId}
      initialSettings={ctx.printDraft}
      initialRange={initialRange}
      tiling={ctx.tiling}
      onTilingChange={ctx.onTilingChange}
      initialRecoveryJobId={ctx.pendingRecovery?.jobId ?? null}
      initialRecoveryOptions={ctx.pendingRecovery?.options ?? null}
      autoOpenRecovery={Boolean(ctx.pendingRecovery)}
      onRequestColorDowngrade={onRequestColorDowngrade}
      onSyncPaperFromDevice={ctx.onSyncPaperFromDevice}
      onMonoImageSettingsChange={handleMonoImageSettingsChange}
      onSettingsChange={ctx.onPrintDraftChange}
      onPendingChange={ctx.onPendingPrintChange}
      onSubmitted={handleSubmitted}
      onRecoveryDone={ctx.onRecoveryDone}
      onClose={handleClose}
    />
  );
}
