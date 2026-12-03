/**
 * Submission, color-downgrade continuation, pending retry/discard, and export hook
 * extracted from `unified-print-dialog-hooks.ts`.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { noticeSource } from "../../host/bridge.ts";
import { t } from "../../i18n/index.ts";
import type { SequenceSpec, UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import {
  resolvePostPrintSequenceUpdate,
  resolveSubmitToastKey,
  runUnifiedDialogExport,
} from "./unified-print-actions.ts";
import { toPrintNoticeError } from "./unified-print-devices.ts";
import type { PrintMediaMismatchResult } from "./unified-print-media-check.ts";
import type { resolveActiveProfile } from "./unified-print-settings.ts";
import { createPendingPrintController, type SubmitPrintOutcome } from "./unified-print-submit.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintDialogProps,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintNoticeError,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedPrintSequenceInput,
  UnifiedTilingState,
} from "./unified-print-types.ts";

export interface UseUnifiedPrintSubmitParams {
  readonly doc: UnifiedDocument;
  readonly title?: string;
  readonly selectedPrinter: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly activeProfile: ReturnType<typeof resolveActiveProfile>;
  readonly settings: UnifiedPrintDraftSettings;
  readonly range: UnifiedPrintRangeState;
  readonly tiling: UnifiedTilingState;
  readonly tilingSupported: boolean;
  readonly dataInput: UnifiedPrintDataInput | null;
  readonly sequenceInput: UnifiedPrintSequenceInput | null;
  readonly activeSequence: SequenceSpec | null;
  readonly activeResume: UnifiedActiveResumeState | null;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedPrintDialogProps["exportServices"];
  readonly preview: UnifiedPreparedPreview | null;
  readonly previewedDoc: UnifiedDocument | null;
  readonly previewLoading: boolean;
  readonly downgradeTargetMode: UnifiedColorMode | null;
  readonly dualColorWidthConflict: boolean;
  readonly mediaMismatch: PrintMediaMismatchResult;
  readonly submitAfterDowngrade: boolean;
  readonly setSubmitAfterDowngrade: (value: boolean) => void;
  readonly setActionError: (error: UnifiedPrintNoticeError | null) => void;
  readonly onRequestColorDowngrade?: UnifiedPrintDialogProps["onRequestColorDowngrade"];
  readonly onRefreshPreview?: () => void;
  readonly onPendingChange?: (hasPending: boolean) => void;
  readonly onSubmitted?: UnifiedPrintDialogProps["onSubmitted"];
  readonly onClose: () => void;
}

function collectSubmitSources(
  response: SubmitPrintOutcome["response"],
  fallbackPrinterId: string | undefined,
): string[] {
  const ids = new Set<string>();
  const r = response as {
    readonly printer_id?: unknown;
    readonly job?: { readonly printer_id?: unknown };
    readonly jobs?: ReadonlyArray<{ readonly printer_id?: unknown }>;
  };
  if (typeof r.printer_id === "string" && r.printer_id.trim()) ids.add(r.printer_id.trim());
  if (typeof r.job?.printer_id === "string" && r.job.printer_id.trim()) {
    ids.add(r.job.printer_id.trim());
  }
  if (Array.isArray(r.jobs)) {
    for (const item of r.jobs) {
      if (typeof item?.printer_id === "string" && item.printer_id.trim()) {
        ids.add(item.printer_id.trim());
      }
    }
  }
  if (ids.size === 0) ids.add(fallbackPrinterId || "queue");
  return [...ids].map((id) => noticeSource("print-submit", id)).filter(Boolean);
}

export function useUnifiedPrintSubmit(params: UseUnifiedPrintSubmitParams) {
  const {
    doc,
    title,
    selectedPrinter,
    capabilities,
    activeProfile,
    settings,
    range,
    tiling,
    tilingSupported,
    dataInput,
    sequenceInput,
    activeSequence,
    activeResume,
    host,
    exportServices,
    preview,
    previewedDoc,
    previewLoading,
    downgradeTargetMode,
    dualColorWidthConflict,
    mediaMismatch,
    submitAfterDowngrade,
    setSubmitAfterDowngrade,
    setActionError,
    onRequestColorDowngrade,
    onRefreshPreview,
    onPendingChange,
    onSubmitted,
    onClose,
  } = params;

  const pendingCtrlRef = useRef(createPendingPrintController());
  const mountedRef = useRef(true);
  const [hasPending, setHasPending] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [exporting, setExporting] = useState(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    onPendingChange?.(hasPending);
  }, [hasPending, onPendingChange]);

  const runSubmission = useCallback(
    async (
      run: () => ReturnType<typeof pendingCtrlRef.current.submit>,
      toastFor: (result: Awaited<ReturnType<typeof pendingCtrlRef.current.submit>>) => string,
    ) => {
      setSubmitting(true);
      setActionError(null);
      try {
        const result = await run();
        if (result.created) {
          const updatedSeq = resolvePostPrintSequenceUpdate(
            activeSequence,
            range.reset_after_print,
            result.nextSequence,
          );
          if (updatedSeq) sequenceInput?.onAdvanceSequence?.(updatedSeq);
        }
        if (!mountedRef.current) return;
        setHasPending(pendingCtrlRef.current.hasPending());
        const submitSources = collectSubmitSources(result.response, selectedPrinter?.id);
        host.onToast?.(toastFor(result), {
          kind: "ok",
          ...(submitSources.length === 1 ? { source: submitSources[0] } : {}),
          ...(submitSources.length > 0 ? { clearsSources: submitSources } : {}),
        });
        onSubmitted?.(result);
        onClose();
      } catch (err) {
        if (!mountedRef.current) return;
        setHasPending(pendingCtrlRef.current.hasPending());
        const notice = toPrintNoticeError(err, t("uPrint.err.submitFailed"));
        setActionError(notice);
        if (notice.category === "plan_changed") {
          onRefreshPreview?.();
        }
      } finally {
        if (mountedRef.current) setSubmitting(false);
      }
    },
    [
      host,
      selectedPrinter?.id,
      activeSequence,
      range.reset_after_print,
      sequenceInput,
      onRefreshPreview,
      onSubmitted,
      onClose,
      setActionError,
    ],
  );

  const executeSubmit = useCallback(async () => {
    if (mediaMismatch.mismatch) {
      setActionError({
        message: mediaMismatch.prompt,
        category: mediaMismatch.reason === "no_media" ? "no_media" : "media_mismatch",
      });
      return;
    }
    if (!preview || submitting) return;
    await runSubmission(
      () => pendingCtrlRef.current.submit(preview, host),
      (result) => t(resolveSubmitToastKey(result)),
    );
  }, [mediaMismatch, preview, submitting, host, runSubmission, setActionError]);

  const triggerColorDowngrade = useCallback(
    (continueSubmit: boolean) => {
      if (!downgradeTargetMode) return;
      if (!onRequestColorDowngrade) {
        setActionError({ message: t("uPrint.downgradeBlocked"), category: "settings_conflict" });
        return;
      }
      setActionError(null);
      const outcome = onRequestColorDowngrade(
        { maxMode: downgradeTargetMode, label: selectedPrinter?.name },
        {
          trigger: "print",
          onCommitTarget: () => {
            if (continueSubmit) setSubmitAfterDowngrade(true);
          },
          onCancelTarget: () => setSubmitAfterDowngrade(false),
        },
      );
      if (outcome && outcome.status === "unchanged" && continueSubmit) {
        setSubmitAfterDowngrade(true);
      }
    },
    [
      downgradeTargetMode,
      onRequestColorDowngrade,
      selectedPrinter?.name,
      setActionError,
      setSubmitAfterDowngrade,
    ],
  );

  useEffect(() => {
    if (
      !submitAfterDowngrade ||
      downgradeTargetMode !== null ||
      mediaMismatch.mismatch ||
      !preview ||
      previewedDoc !== doc ||
      previewLoading ||
      submitting
    ) {
      return;
    }
    setSubmitAfterDowngrade(false);
    void executeSubmit();
  }, [
    submitAfterDowngrade,
    downgradeTargetMode,
    mediaMismatch.mismatch,
    preview,
    previewedDoc,
    doc,
    previewLoading,
    submitting,
    setSubmitAfterDowngrade,
    executeSubmit,
  ]);

  const handleRetryPending = useCallback(async () => {
    if (mediaMismatch.mismatch) {
      setActionError({
        message: mediaMismatch.prompt,
        category: mediaMismatch.reason === "no_media" ? "no_media" : "media_mismatch",
      });
      return;
    }
    if (submitting) return;
    await runSubmission(
      () => pendingCtrlRef.current.retry(host),
      (result) => (result.created ? t("uPrint.toast.queued") : t("uPrint.toast.alreadyQueued")),
    );
  }, [mediaMismatch, submitting, host, runSubmission, setActionError]);

  const handleDiscardPending = useCallback(() => {
    try {
      pendingCtrlRef.current.discard();
      setHasPending(false);
      setActionError(null);
    } catch (err) {
      setActionError(toPrintNoticeError(err, t("uPrint.err.submitFailed")));
    }
  }, [setActionError]);

  const handleExport = useCallback(
    async (format: "png" | "pdf" | "json") => {
      if (exporting) return;
      setExporting(true);
      setActionError(null);
      try {
        const warnings = await runUnifiedDialogExport({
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
        });
        if (!mountedRef.current) return;
        host.onToast?.(
          warnings.length > 0
            ? `${t("uPrint.toast.exported")}：${warnings[0]}`
            : t("uPrint.toast.exported"),
          {
            kind: warnings.length > 0 ? "warn" : "ok",
            source: noticeSource("print-export", format),
          },
        );
      } catch (err) {
        if (!mountedRef.current) return;
        setActionError(toPrintNoticeError(err, t("uPrint.err.exportFailed")));
      } finally {
        if (mountedRef.current) setExporting(false);
      }
    },
    [
      exporting,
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
      setActionError,
    ],
  );

  const handlePrintClick = useCallback(() => {
    if (dualColorWidthConflict) triggerColorDowngrade(false);
    else if (downgradeTargetMode) triggerColorDowngrade(true);
    else void executeSubmit();
  }, [dualColorWidthConflict, downgradeTargetMode, triggerColorDowngrade, executeSubmit]);

  return {
    hasPending,
    submitting,
    exporting,
    triggerColorDowngrade,
    handlePrintClick,
    handleRetryPending,
    handleDiscardPending,
    handleExport,
  };
}
