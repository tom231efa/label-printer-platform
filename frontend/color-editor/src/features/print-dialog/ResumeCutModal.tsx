import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { noticeSource } from "../../host/bridge.ts";
import { t } from "../../i18n/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import modalStyles from "./UnifiedPrintModals.module.css";
import { buildEditorResumeRequest, validateResumeStartPage } from "./unified-mono-adapters.ts";
import {
  dedupeRecoveryReasons,
  formatOriginalPrinterRecoveryNote,
  toPrintNoticeError,
} from "./unified-print-devices.ts";
import type {
  UnifiedPrintHostServices,
  UnifiedPrintNoticeError,
  UnifiedRecoverRequest,
  UnifiedRecoveryCutComparison,
  UnifiedRecoveryOptions,
  UnifiedResumeRequest,
} from "./unified-print-types.ts";
import { usePrintDialogFocus } from "./usePrintDialogFocus.ts";

const AUTO_ASSIGN_TARGET = "__auto__";

export interface ResumeCutModalProps {
  readonly open: boolean;
  readonly jobId?: string | null;
  readonly initialOptions?: UnifiedRecoveryOptions | null;
  readonly host: UnifiedPrintHostServices;
  readonly onApplyEditorResume?: (request: UnifiedResumeRequest) => void;
  readonly onRecovered?: () => void;
  readonly onClose: () => void;
}

function makeRecoveryKey(): string {
  if (typeof globalThis.crypto?.randomUUID === "function") {
    return globalThis.crypto.randomUUID();
  }
  return `rec-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

function formatCutChangeSummary(cmp: UnifiedRecoveryCutComparison | null | undefined): string {
  if (!cmp || cmp.identical) return "";
  const pageSep = t("uPrint.resume.pageSep");
  const parts: string[] = [];
  if (cmp.extra_cuts?.length) {
    parts.push(t("uPrint.resume.cutExtra", { pages: cmp.extra_cuts.join(pageSep) }));
  }
  if (cmp.missing_cuts?.length) {
    parts.push(t("uPrint.resume.cutMissing", { pages: cmp.missing_cuts.join(pageSep) }));
  }
  if (cmp.extra_pre_print_cuts?.length) {
    parts.push(t("uPrint.resume.precutExtra", { pages: cmp.extra_pre_print_cuts.join(pageSep) }));
  }
  if (cmp.missing_pre_print_cuts?.length) {
    parts.push(
      t("uPrint.resume.precutMissing", { pages: cmp.missing_pre_print_cuts.join(pageSep) }),
    );
  }
  return parts.join(t("uPrint.resume.partSep"));
}

function reuseModeLabelKey(mode: string): string {
  if (mode === "same_payload" || mode === "batch_variant") return "uPrint.resume.reuseDirect";
  if (mode === "needs_rerender") return "uPrint.resume.reuseRerender";
  return "uPrint.resume.reuseIneligible";
}

export function ResumeCutModal({
  open,
  jobId,
  initialOptions = null,
  host,
  onApplyEditorResume,
  onRecovered,
  onClose,
}: ResumeCutModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const [opts, setOpts] = useState<UnifiedRecoveryOptions | null>(initialOptions);
  const [loading, setLoading] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<UnifiedPrintNoticeError | null>(null);
  const [startPageInput, setStartPageInput] = useState("");
  const [note, setNote] = useState("");
  const [selectedTarget, setSelectedTarget] = useState("");
  const [cutChangeConfirmed, setCutChangeConfirmed] = useState(false);
  const pendingRef = useRef<{ readonly signature: string; readonly key: string } | null>(null);
  const lastQueriedPageRef = useRef<number | null>(null);
  const refreshSeqRef = useRef(0);
  const currentStartPageRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const hydrate = useCallback((data: UnifiedRecoveryOptions) => {
    setOpts(data);
    lastQueriedPageRef.current =
      (data as { readonly evaluated_resume_page?: number }).evaluated_resume_page ??
      data.default_resume_page;
    const allConfirmed =
      data.confirmed_known && data.total_pages >= 1 && data.confirmed_pages >= data.total_pages;
    setStartPageInput(allConfirmed ? "" : String(data.default_resume_page));
    setNote("");
    const hasEligible = data.candidates.some((c) => c.eligible);
    setSelectedTarget(hasEligible ? AUTO_ASSIGN_TARGET : "");
    setCutChangeConfirmed(false);
    pendingRef.current = null;
  }, []);

  useEffect(() => {
    if (!open) return;
    setError(null);
    if (initialOptions) {
      hydrate(initialOptions);
      return;
    }
    if (!jobId || !host.getJobRecoveryOptions) {
      setOpts(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    host
      .getJobRecoveryOptions(jobId)
      .then((res) => {
        if (cancelled) return;
        hydrate(res);
      })
      .catch((err) => {
        if (cancelled) return;
        setError(toPrintNoticeError(err, t("uPrint.resume.loadFailed")));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, jobId, initialOptions, host, hydrate]);

  usePrintDialogFocus({
    open,
    containerRef: dialogRef,
    disableEscape: busy,
    onClose,
  });

  const allConfirmed = Boolean(
    opts?.confirmed_known && opts.total_pages >= 1 && opts.confirmed_pages >= opts.total_pages,
  );
  const handled = Boolean(
    opts &&
      (opts.already_handled ||
        opts.job.already_handled ||
        (opts.job.native?.recovery ?? opts.job.recovery)?.handled_action),
  );
  const canAct = Boolean(opts?.can_recover && !handled);

  const resumeValidation = useMemo(() => {
    if (!opts) return { valid: null, errorKey: null };
    const trimmed = startPageInput.trim();
    if (!trimmed) {
      return { valid: null, errorKey: allConfirmed ? null : "uPrint.resume.invalidPage" };
    }
    try {
      return {
        valid: validateResumeStartPage(Number(trimmed), opts.total_pages),
        errorKey: null,
      };
    } catch {
      return { valid: null, errorKey: "uPrint.resume.invalidPage" };
    }
  }, [opts, startPageInput, allConfirmed]);

  const validStartPage = resumeValidation.valid?.startPage ?? null;
  currentStartPageRef.current = validStartPage;
  const activeJobId = opts?.job.id ?? null;
  useEffect(() => {
    const seq = ++refreshSeqRef.current;
    if (!open || !activeJobId || !host.getJobRecoveryOptions || busy || validStartPage === null) {
      return;
    }
    if (lastQueriedPageRef.current === validStartPage) return;
    let cancelled = false;
    const timer = setTimeout(() => {
      host
        .getJobRecoveryOptions?.(activeJobId, validStartPage)
        .then((next) => {
          if (
            cancelled ||
            !mountedRef.current ||
            seq !== refreshSeqRef.current ||
            currentStartPageRef.current !== validStartPage
          ) {
            return;
          }
          lastQueriedPageRef.current = validStartPage;
          setOpts(next as UnifiedRecoveryOptions);
          setCutChangeConfirmed(false);
          const eligible = next.candidates.filter((c) => c.eligible);
          setSelectedTarget((prev) => {
            if (eligible.length === 0) return "";
            if (prev === AUTO_ASSIGN_TARGET || eligible.some((c) => c.printer_id === prev)) {
              return prev;
            }
            return AUTO_ASSIGN_TARGET;
          });
        })
        .catch(() => {
          // Keep last valid options on transient error; submit validates authoritatively.
        });
    }, 120);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [open, activeJobId, host, busy, validStartPage]);

  if (!open) return null;

  const getKeyForSignature = (signature: string): string => {
    if (pendingRef.current && pendingRef.current.signature === signature) {
      return pendingRef.current.key;
    }
    const key = makeRecoveryKey();
    pendingRef.current = { signature, key };
    return key;
  };

  const handleAction = async (
    action: "retry" | "switch_printer" | "abandon" | "mark_completed",
  ) => {
    if (!opts || busy || !canAct) return;
    setError(null);
    const trimmedNote = note.trim() || undefined;
    const recoveryToastOpts = {
      kind: "ok" as const,
      source: noticeSource("recovery", opts.job.id),
    };
    try {
      if (action === "mark_completed") {
        if (!host.resolveJob) return;
        setBusy(true);
        await host.resolveJob(opts.job.id, {
          outcome: "completed",
          note: trimmedNote || t("uPrint.resume.markDone"),
        });
        if (!mountedRef.current) return;
        host.onToast?.(t("uPrint.resume.doneToast"), recoveryToastOpts);
        onRecovered?.();
        onClose();
        return;
      }

      if (!host.recoverJob) return;

      if (action === "abandon") {
        const confirmed = resumeValidation.valid
          ? resumeValidation.valid.confirmedPages
          : allConfirmed
            ? opts.total_pages
            : Math.max(0, Math.min(opts.total_pages, opts.default_resume_page - 1));
        const sig = JSON.stringify(["abandon", opts.job.id, confirmed, trimmedNote ?? ""]);
        const payload: UnifiedRecoverRequest = {
          action: "abandon",
          confirmed_pages: confirmed,
          ...(trimmedNote ? { note: trimmedNote } : {}),
          idempotency_key: getKeyForSignature(sig),
        };
        setBusy(true);
        await host.recoverJob(opts.job.id, payload);
        pendingRef.current = null;
        if (!mountedRef.current) return;
        host.onToast?.(t("uPrint.resume.doneToast"), recoveryToastOpts);
        onRecovered?.();
        onClose();
        return;
      }

      if (!resumeValidation.valid) {
        setError({ message: t("uPrint.resume.invalidPage", { total: opts.total_pages }) });
        return;
      }
      const { startPage, confirmedPages } = resumeValidation.valid;

      if (action === "retry") {
        const retryCutChanged = Boolean(opts.original_printer.requires_cut_confirmation);
        if (retryCutChanged && !cutChangeConfirmed) return;
        const sig = JSON.stringify([
          "retry",
          opts.job.id,
          startPage,
          confirmedPages,
          retryCutChanged,
          trimmedNote ?? "",
        ]);
        const payload: UnifiedRecoverRequest = {
          action: "retry",
          resume_from_page: startPage,
          confirmed_pages: confirmedPages,
          ...(opts.original_printer.target_fingerprint
            ? { target_fingerprint: opts.original_printer.target_fingerprint }
            : {}),
          ...(retryCutChanged ? { confirm_cut_changes: true } : {}),
          ...(trimmedNote ? { note: trimmedNote } : {}),
          idempotency_key: getKeyForSignature(sig),
        };
        setBusy(true);
        await host.recoverJob(opts.job.id, payload);
        pendingRef.current = null;
        if (!mountedRef.current) return;
        host.onToast?.(t("uPrint.resume.doneToast"), recoveryToastOpts);
        onRecovered?.();
        onClose();
        return;
      }

      // switch_printer
      if (selectedTarget === AUTO_ASSIGN_TARGET) {
        const topCand = opts.candidates.find((c) => c.eligible);
        const switchCutChanged = Boolean(topCand?.requires_cut_confirmation);
        if (switchCutChanged && !cutChangeConfirmed) return;
        const sig = JSON.stringify([
          "switch_printer",
          opts.job.id,
          AUTO_ASSIGN_TARGET,
          startPage,
          confirmedPages,
          switchCutChanged,
          trimmedNote ?? "",
        ]);
        const payload: UnifiedRecoverRequest = {
          action: "switch_printer",
          auto_assign: true,
          resume_from_page: startPage,
          confirmed_pages: confirmedPages,
          ...(switchCutChanged ? { confirm_cut_changes: true } : {}),
          ...(trimmedNote ? { note: trimmedNote } : {}),
          idempotency_key: getKeyForSignature(sig),
        };
        setBusy(true);
        await host.recoverJob(opts.job.id, payload);
        pendingRef.current = null;
        if (!mountedRef.current) return;
        host.onToast?.(t("uPrint.resume.doneToast"), recoveryToastOpts);
        onRecovered?.();
        onClose();
        return;
      }

      const cand = opts.candidates.find((c) => c.printer_id === selectedTarget && c.eligible);
      if (!cand) return;
      const candCutChanged = Boolean(cand.requires_cut_confirmation);
      if (candCutChanged && !cutChangeConfirmed) return;
      const sig = JSON.stringify([
        "switch_printer",
        opts.job.id,
        cand.printer_id,
        startPage,
        confirmedPages,
        candCutChanged,
        trimmedNote ?? "",
      ]);
      const payload: UnifiedRecoverRequest = {
        action: "switch_printer",
        target_printer_id: cand.printer_id,
        target_fingerprint: cand.target_fingerprint,
        ...(cand.media_signature ? { media_signature: cand.media_signature } : {}),
        ...(candCutChanged ? { confirm_cut_changes: true } : {}),
        resume_from_page: startPage,
        confirmed_pages: confirmedPages,
        ...(trimmedNote ? { note: trimmedNote } : {}),
        idempotency_key: getKeyForSignature(sig),
      };
      setBusy(true);
      await host.recoverJob(opts.job.id, payload);
      pendingRef.current = null;
      if (!mountedRef.current) return;
      host.onToast?.(t("uPrint.resume.doneToast"), recoveryToastOpts);
      onRecovered?.();
      onClose();
    } catch (err) {
      if (!mountedRef.current) return;
      setError(toPrintNoticeError(err, t("uPrint.err.submitFailed")));
    } finally {
      if (mountedRef.current) setBusy(false);
    }
  };

  const handleApplyToEditor = () => {
    if (!opts || !onApplyEditorResume) return;
    const rawStart = resumeValidation.valid?.startPage ?? opts.default_resume_page;
    const req = buildEditorResumeRequest(opts, rawStart);
    onApplyEditorResume(req);
    host.onToast?.(t("uPrint.resume.appliedToast"), {
      kind: "ok",
      source: noticeSource("recovery-apply", opts.job.id),
    });
    onClose();
  };

  const eligibleCandidates = opts?.candidates.filter((c) => c.eligible) ?? [];
  const hasEligible = eligibleCandidates.length > 0;
  const activeSwitchCandidate =
    selectedTarget === AUTO_ASSIGN_TARGET
      ? (eligibleCandidates[0] ?? null)
      : (eligibleCandidates.find((c) => c.printer_id === selectedTarget) ?? null);
  const retryNeedsCutConfirm = Boolean(
    opts?.original_printer.can_retry && opts.original_printer.requires_cut_confirmation,
  );
  const switchNeedsCutConfirm = Boolean(activeSwitchCandidate?.requires_cut_confirmation);
  const activeCutSummary = formatCutChangeSummary(
    retryNeedsCutConfirm
      ? opts?.original_printer.cut_comparison
      : switchNeedsCutConfirm
        ? activeSwitchCandidate?.cut_comparison
        : null,
  );
  const showCutConfirmBox = retryNeedsCutConfirm || switchNeedsCutConfirm;
  const canMarkDone = Boolean(
    opts && (opts.job.status === "needs_review" || opts.job.status === "submitted_unconfirmed"),
  );
  const needExplicitStart = allConfirmed && !resumeValidation.valid;
  const canRetry = Boolean(
    opts &&
      canAct &&
      opts.original_printer.can_retry &&
      !needExplicitStart &&
      (!retryNeedsCutConfirm || cutChangeConfirmed),
  );
  const canSwitch = Boolean(
    opts &&
      canAct &&
      selectedTarget &&
      !needExplicitStart &&
      (!switchNeedsCutConfirm || cutChangeConfirmed),
  );
  const primaryAction: "mark_completed" | "retry" | "switch_printer" | "abandon" = allConfirmed
    ? canMarkDone && host.resolveJob
      ? "mark_completed"
      : "abandon"
    : canRetry
      ? "retry"
      : canSwitch
        ? "switch_printer"
        : "retry";
  const origStatus = formatOriginalPrinterRecoveryNote(opts?.original_printer);

  const footerItems: readonly {
    readonly action: "abandon" | "mark_completed" | "retry" | "switch_printer";
    readonly testId: string;
    readonly label: string;
    readonly danger?: boolean;
    readonly disabled: boolean;
    readonly onClick: () => void;
  }[] = opts
    ? [
        ...(host.recoverJob
          ? [
              {
                action: "abandon" as const,
                testId: "resume-abandon-btn",
                label: t("uPrint.resume.abandon"),
                danger: true,
                disabled: busy || !canAct,
                onClick: () => void handleAction("abandon"),
              },
            ]
          : []),
        ...(canMarkDone && host.resolveJob
          ? [
              {
                action: "mark_completed" as const,
                testId: "resume-mark-done-btn",
                label: t("uPrint.resume.markDone"),
                disabled: busy || !canAct,
                onClick: () => void handleAction("mark_completed"),
              },
            ]
          : []),
        ...(host.recoverJob
          ? [
              {
                action: "retry" as const,
                testId: "resume-retry-btn",
                label: t("uPrint.resume.retry"),
                disabled: busy || !canRetry,
                onClick: () => void handleAction("retry"),
              },
              {
                action: "switch_printer" as const,
                testId: "resume-switch-btn",
                label: t("uPrint.resume.switch"),
                disabled: busy || !canSwitch,
                onClick: () => void handleAction("switch_printer"),
              },
            ]
          : []),
      ]
    : [];
  const orderedFooterItems = [
    ...footerItems.filter((item) => item.action !== primaryAction),
    ...footerItems.filter((item) => item.action === primaryAction),
  ];

  return (
    <div className={modalStyles.subBackdrop} data-testid="resume-cut-modal">
      <button
        type="button"
        tabIndex={-1}
        className={styles.backdropDismiss}
        aria-label={t("uPrint.close")}
        disabled={busy}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={modalStyles.subDialog}
      >
        <header className={modalStyles.subHeader}>
          <h3 id={titleId} className={modalStyles.subTitle}>
            {t("uPrint.resume.title")}
          </h3>
          <IconButton
            icon="close"
            label={t("uPrint.close")}
            size="compact"
            disabled={busy}
            data-dialog-close=""
            data-testid="resume-close-btn"
            onClick={onClose}
          />
        </header>

        <div className={modalStyles.subBody}>
          {loading && <div className={styles.hintText}>{t("uPrint.resume.loading")}</div>}

          {opts && (
            <>
              <div className={modalStyles.recoverySummary} data-testid="recovery-summary">
                <div className={modalStyles.recoveryTitleRow}>
                  <strong>{opts.job.name}</strong>
                  <span className={styles.chip}>
                    {t("uPrint.resume.confirmed", {
                      done: opts.confirmed_pages,
                      total: opts.total_pages,
                    })}
                  </span>
                </div>
                {opts.job.detail && <span className={styles.hintText}>{opts.job.detail}</span>}
                {origStatus.note && (
                  <span
                    className={styles.hintText}
                    title={origStatus.tooltip || undefined}
                    data-testid="resume-original-status"
                  >
                    {`${opts.original_printer.name} · ${origStatus.note}`}
                  </span>
                )}
                {handled && <span className={styles.hintText}>{t("uPrint.resume.handled")}</span>}
                {opts.batch && (
                  <span className={styles.hintText}>
                    {t("uPrint.resume.batchProgress", {
                      done: opts.batch.completed_pages,
                      total: opts.batch.total_pages,
                    })}
                  </span>
                )}
              </div>

              <div className={styles.fieldGrid2}>
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-resume-start">
                    {t("uPrint.resume.startPage")}
                  </label>
                  <input
                    id="uprint-resume-start"
                    data-testid="resume-start-page-input"
                    type="number"
                    min={1}
                    max={opts.total_pages}
                    step={1}
                    className={styles.numberInput}
                    value={startPageInput}
                    disabled={busy || !canAct}
                    onChange={(e) => {
                      setStartPageInput(e.target.value);
                      setCutChangeConfirmed(false);
                      pendingRef.current = null;
                    }}
                  />
                </div>
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-resume-note">
                    {t("uPrint.resume.note")}
                  </label>
                  <input
                    id="uprint-resume-note"
                    type="text"
                    maxLength={150}
                    className={styles.textInput}
                    value={note}
                    placeholder={t("uPrint.resume.notePlaceholder")}
                    disabled={busy || !canAct}
                    onChange={(e) => {
                      setNote(e.target.value);
                      pendingRef.current = null;
                    }}
                  />
                </div>
              </div>

              <div className={styles.hintText} data-testid="resume-range-hint">
                {allConfirmed && !startPageInput.trim()
                  ? t("uPrint.resume.allConfirmed")
                  : resumeValidation.valid
                    ? t(allConfirmed ? "uPrint.resume.reprintHint" : "uPrint.resume.rangeHint", {
                        start: resumeValidation.valid.startPage,
                        end: opts.total_pages,
                      })
                    : t("uPrint.resume.invalidPage", { total: opts.total_pages })}
              </div>

              {opts.is_native && opts.candidates.length > 0 && (
                <div className={styles.fieldRow}>
                  <span className={styles.fieldLabel}>{t("uPrint.resume.candidates")}</span>
                  <div className={modalStyles.candidateList} data-testid="recovery-candidates">
                    <label
                      className={`${modalStyles.candidateRow} ${
                        !hasEligible ? modalStyles.candidateRowDisabled : ""
                      }`}
                    >
                      <input
                        type="radio"
                        name="uprint-rec-target"
                        value={AUTO_ASSIGN_TARGET}
                        checked={hasEligible && selectedTarget === AUTO_ASSIGN_TARGET}
                        disabled={busy || !canAct || !hasEligible}
                        onChange={() => {
                          setSelectedTarget(AUTO_ASSIGN_TARGET);
                          setCutChangeConfirmed(false);
                          pendingRef.current = null;
                        }}
                      />
                      <span className={modalStyles.candidateMain}>
                        <strong>{t("uPrint.resume.autoAssign")}</strong>
                        {eligibleCandidates[0] && (
                          <span className={styles.hintText}>{eligibleCandidates[0].name}</span>
                        )}
                      </span>
                    </label>

                    {opts.candidates.map((cand) => {
                      const cleanReasons = dedupeRecoveryReasons(cand.reasons);
                      return (
                        <label
                          key={cand.printer_id}
                          className={`${modalStyles.candidateRow} ${
                            !cand.eligible ? modalStyles.candidateRowDisabled : ""
                          }`}
                        >
                          <input
                            type="radio"
                            name="uprint-rec-target"
                            value={cand.printer_id}
                            checked={cand.eligible && selectedTarget === cand.printer_id}
                            disabled={busy || !canAct || !cand.eligible}
                            onChange={() => {
                              setSelectedTarget(cand.printer_id);
                              setCutChangeConfirmed(false);
                              pendingRef.current = null;
                            }}
                          />
                          <span className={modalStyles.candidateMain}>
                            <strong>{cand.name}</strong>
                            <span className={styles.hintText}>{cand.model}</span>
                          </span>
                          <span
                            className={`${modalStyles.candidateMeta} ${
                              cand.eligible
                                ? modalStyles.candidatePositive
                                : cand.needs_rerender
                                  ? modalStyles.candidateWarn
                                  : ""
                            }`}
                            title={cleanReasons.length > 1 ? cleanReasons.join(" / ") : undefined}
                          >
                            {cand.eligible
                              ? t(reuseModeLabelKey(cand.reuse_mode))
                              : cleanReasons[0] || t(reuseModeLabelKey(cand.reuse_mode))}
                          </span>
                        </label>
                      );
                    })}
                  </div>
                </div>
              )}

              {showCutConfirmBox && (
                <div data-testid="resume-cut-change-warning">
                  <NoticeBanner
                    tone="warning"
                    message={
                      activeCutSummary
                        ? t("uPrint.resume.cutChangedDetail", { detail: activeCutSummary })
                        : t("uPrint.resume.cutChangedFallback")
                    }
                  />
                  <label className={styles.inlineRow}>
                    <input
                      type="checkbox"
                      data-testid="resume-confirm-cut-changes"
                      checked={cutChangeConfirmed}
                      disabled={busy || !canAct}
                      onChange={(e) => {
                        setCutChangeConfirmed(e.target.checked);
                        pendingRef.current = null;
                      }}
                    />
                    <span>{t("uPrint.resume.confirmCutChanges")}</span>
                  </label>
                </div>
              )}

              {onApplyEditorResume && (
                <div className={styles.inlineRow}>
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnSmall}`}
                    disabled={busy || !canAct || needExplicitStart}
                    data-testid="resume-apply-editor-btn"
                    onClick={handleApplyToEditor}
                  >
                    {t("uPrint.resume.backToEditor")}
                  </button>
                </div>
              )}
            </>
          )}

          {error && (
            <NoticeBanner
              tone="error"
              message={error.message}
              context={{
                category: error.category,
                http: error.http,
                occurredAt: error.occurredAt,
              }}
              testId="resume-error"
            />
          )}
        </div>

        <footer className={modalStyles.subFooter} data-testid="resume-footer">
          {orderedFooterItems.map((item) => {
            const isPrimary = item.action === primaryAction;
            const cls = isPrimary
              ? `${styles.btn} ${styles.primaryBtn}`
              : item.danger
                ? `${styles.btn} ${styles.dangerBtn}`
                : styles.btn;
            return (
              <button
                key={item.action}
                type="button"
                className={cls}
                disabled={item.disabled}
                data-testid={item.testId}
                onClick={item.onClick}
              >
                {item.label}
              </button>
            );
          })}
        </footer>
      </div>
    </div>
  );
}
