import { useEffect, useId, useMemo, useRef, useState } from "react";
import { resolveStructuredDeviceState } from "../../host/printer-status.ts";
import { t } from "../../i18n/index.ts";
import { getAllBarcodeBitmapMetrics, resolveEffectiveDocumentLayout } from "../../store/index.ts";
import { IconButton, NoticeBanner, type NoticeDetailContext } from "../../ui/index.ts";
import { PoolSplitPanel } from "./PoolSplitPanel.tsx";
import { ResumeCutModal } from "./ResumeCutModal.tsx";
import { TileSelectModal } from "./TileSelectModal.tsx";
import styles from "./UnifiedPrintDialog.module.css";
import { PrintIcon, WarnIcon } from "./UnifiedPrintIcons.tsx";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { UnifiedPrintRangeSection } from "./UnifiedPrintRangeSection.tsx";
import { supportsPrintPool, toMonoCapabilities } from "./unified-mono-adapters.ts";
import { useUnifiedPrintDialogController } from "./unified-print-dialog-hooks.ts";
import type { UnifiedPrintDialogProps } from "./unified-print-types.ts";
import { usePrintDialogFocus } from "./usePrintDialogFocus.ts";
import { VendorOptionsPanel } from "./VendorOptionsPanel.tsx";

export function UnifiedPrintDialog(props: UnifiedPrintDialogProps) {
  const {
    open,
    document: doc,
    unit = "mm",
    printers,
    selectedPrinterId,
    onSelectPrinter,
    host,
    exportServices,
    dataInput = null,
    sequenceInput = null,
    initialRecoveryJobId = null,
    initialRecoveryOptions = null,
    autoOpenRecovery = false,
    onSyncPaperFromDevice,
    onMonoImageSettingsChange,
    onRecoveryDone,
    onClose,
  } = props;

  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const [tileModalOpen, setTileModalOpen] = useState(false);
  const [resumeModalOpen, setResumeModalOpen] = useState(false);
  const ctrl = useUnifiedPrintDialogController(props);

  useEffect(() => {
    if (!open) {
      setTileModalOpen(false);
      setResumeModalOpen(false);
      return;
    }
    if (autoOpenRecovery && (initialRecoveryJobId || initialRecoveryOptions)) {
      setResumeModalOpen(true);
    }
  }, [open, autoOpenRecovery, initialRecoveryJobId, initialRecoveryOptions]);

  usePrintDialogFocus({
    open,
    containerRef: dialogRef,
    suspended: tileModalOpen || resumeModalOpen,
    disableEscape: ctrl.busy,
    onClose,
  });

  const effectivePreviewCanvas = useMemo(() => {
    if (!open || doc.canvas.length_mode !== "auto") return doc.canvas;
    return resolveEffectiveDocumentLayout(doc, {
      capabilities: ctrl.capabilities ? toMonoCapabilities(ctrl.capabilities) : null,
      profile: ctrl.activeProfile,
      settingsMarginMm: ctrl.settings.margin_mm,
      row: dataInput?.currentRow ?? {},
      sequence: sequenceInput?.sequence ?? doc.sequence,
      index: dataInput?.previewRow ?? 0,
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    }).effectiveDocument.canvas;
  }, [
    open,
    doc,
    ctrl.capabilities,
    ctrl.activeProfile,
    ctrl.settings.margin_mm,
    dataInput?.currentRow,
    dataInput?.previewRow,
    sequenceInput?.sequence,
  ]);

  if (!open) return null;

  const canOpenResume = Boolean(
    initialRecoveryJobId || initialRecoveryOptions || ctrl.activeResume,
  );
  const canSubmit =
    Boolean(ctrl.selectedPrinter) &&
    Boolean(ctrl.preview) &&
    !ctrl.previewLoading &&
    !ctrl.loadingCaps &&
    !ctrl.busy &&
    !ctrl.mediaMismatch.mismatch &&
    ctrl.validationErrors.length === 0;

  const structuredDeviceState = resolveStructuredDeviceState(
    ctrl.selectedPrinter,
    ctrl.capabilities,
  );
  const printerNoticeContext: NoticeDetailContext | undefined = ctrl.selectedPrinter
    ? {
        deviceName: ctrl.selectedPrinter.name,
        deviceState: structuredDeviceState?.label,
        deviceIssues: structuredDeviceState?.issues,
      }
    : undefined;
  const previewNoticeContext: NoticeDetailContext | undefined =
    printerNoticeContext || ctrl.previewErrorDetail
      ? {
          ...printerNoticeContext,
          errorMeta: ctrl.previewErrorDetail,
        }
      : undefined;

  return (
    <div className={styles.backdrop} data-testid="unified-print-dialog">
      <button
        type="button"
        tabIndex={-1}
        className={styles.backdropDismiss}
        aria-label={t("uPrint.close")}
        disabled={ctrl.busy}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={styles.dialog}
      >
        <header className={styles.header}>
          <div className={styles.headerLeft}>
            <PrintIcon size={16} />
            <h2 id={titleId} className={styles.title}>
              {t("uPrint.title")}
            </h2>
            <span className={styles.modeBadge}>{t(`uPrint.colorMode.${doc.color_mode}`)}</span>
          </div>
          <div className={styles.headerActions}>
            <IconButton
              icon="close"
              label={t("uPrint.close")}
              size="compact"
              disabled={ctrl.busy}
              data-dialog-close=""
              data-testid="unified-print-close-btn"
              onClick={onClose}
            />
          </div>
        </header>

        <div className={styles.body}>
          <UnifiedPrintPreviewPane
            doc={doc}
            effectiveCanvas={effectivePreviewCanvas}
            unit={unit}
            preview={ctrl.preview}
            loading={ctrl.previewLoading}
            error={ctrl.previewError}
            errorRetryable={ctrl.validationErrors.length === 0}
            downgradeBlocked={Boolean(ctrl.downgradeTargetMode)}
            dualConflict={ctrl.dualColorWidthConflict}
            settings={ctrl.settings}
            tiling={ctrl.tiling}
            tilingSupported={ctrl.tilingSupport.supported}
            activeResume={ctrl.activeResume}
            canOpenResume={canOpenResume}
            canMatchDevice={Boolean(host.matchDesign)}
            matchingDevice={ctrl.matchingDevice}
            syncing={ctrl.syncing}
            busy={ctrl.busy}
            diagnostics={ctrl.diagnostics}
            noticeContext={previewNoticeContext}
            monoComparePair={ctrl.monoComparePair}
            onRetryPreview={ctrl.refreshPreview}
            onSyncDevice={host.syncPrinters ? () => void ctrl.handleSync() : undefined}
            onOpenTiling={() => setTileModalOpen(true)}
            onOpenResume={() => setResumeModalOpen(true)}
            onMatchDevice={() => void ctrl.handleMatchDevice()}
            onToggleMonoCompare={ctrl.setMonoCompareEnabled}
          />

          <aside className={styles.settingsColumn} data-testid="unified-print-settings">
            {ctrl.mediaMismatch.mismatch && (
              <NoticeBanner
                tone="error"
                icon={<WarnIcon />}
                message={ctrl.mediaMismatch.prompt}
                messageTestId="uprint-media-mismatch-prompt"
                context={{
                  ...printerNoticeContext,
                  category:
                    ctrl.mediaMismatch.reason === "no_media" ? "no_media" : "media_mismatch",
                }}
                testId="uprint-media-mismatch-banner"
                actions={
                  onSyncPaperFromDevice && ctrl.mediaMismatch.reason !== "no_media" ? (
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnSmall}`}
                      disabled={ctrl.busy}
                      data-testid="uprint-match-loaded-media"
                      onClick={onSyncPaperFromDevice}
                    >
                      {t("uPrint.media.matchLoaded")}
                    </button>
                  ) : undefined
                }
                extraContent={
                  <div className={styles.metaChips}>
                    <span className={styles.chip} data-testid="uprint-media-doc-chip">
                      {t("uPrint.media.docLabel", { media: ctrl.mediaMismatch.selectedLabel })}
                    </span>
                    <span
                      className={`${styles.chip} ${styles.chipWarn}`}
                      data-testid="uprint-media-loaded-chip"
                    >
                      {t("uPrint.media.loadedLabel", { media: ctrl.mediaMismatch.loadedLabel })}
                    </span>
                  </div>
                }
              />
            )}

            <UnifiedPrintRangeSection
              doc={doc}
              printers={printers}
              selectedPrinterId={selectedPrinterId}
              capabilities={ctrl.capabilities}
              unit={unit}
              syncing={ctrl.syncing}
              busy={ctrl.busy}
              maxCopies={ctrl.maxCopies}
              downgradeTargetMode={ctrl.downgradeTargetMode}
              dualConflict={ctrl.dualColorWidthConflict}
              hasPendingSubmission={ctrl.hasPending}
              range={ctrl.range}
              dataInput={dataInput}
              sequenceInput={sequenceInput}
              activeResume={ctrl.activeResume}
              onSelectPrinter={(id) => {
                ctrl.setActionError(null);
                ctrl.setPool((prev) => ({ ...prev, candidateIds: [], split: false }));
                onSelectPrinter(id);
              }}
              onSyncPrinters={host.syncPrinters ? () => void ctrl.handleSync() : undefined}
              onRetryPending={ctrl.hasPending ? () => void ctrl.handleRetryPending() : undefined}
              onDiscardPending={ctrl.hasPending ? ctrl.handleDiscardPending : undefined}
              onRangeChange={(patch) => {
                ctrl.setRange((prev) => ({ ...prev, ...patch }));
                if (
                  (patch.reset_after_print !== undefined || patch.reset_per_record !== undefined) &&
                  sequenceInput?.onUpdateSequence
                ) {
                  const baseSeq = sequenceInput.sequence ?? doc.sequence;
                  if (baseSeq) {
                    sequenceInput.onUpdateSequence({
                      ...baseSeq,
                      ...(patch.reset_after_print !== undefined
                        ? { reset_after_print: patch.reset_after_print }
                        : {}),
                      ...(patch.reset_per_record !== undefined
                        ? { reset_per_record: patch.reset_per_record }
                        : {}),
                    });
                  }
                }
              }}
              onClearResume={ctrl.clearResume}
            />

            <VendorOptionsPanel
              doc={doc}
              printer={ctrl.selectedPrinter}
              capabilities={ctrl.capabilities}
              loadingCapabilities={ctrl.loadingCaps}
              capabilitiesError={ctrl.capsError}
              supplyCatalog={ctrl.supplyCatalog}
              settings={ctrl.settings}
              busy={ctrl.busy}
              savingRollKind={ctrl.savingRollKind}
              canUndoConfig={ctrl.canUndoConfig}
              onChange={ctrl.handleSettingsPatch}
              onConfirmRollKind={
                host.setPrinterRollMediaKind
                  ? (kind) => void ctrl.handleConfirmRollKind(kind)
                  : undefined
              }
              onAutoConfigure={
                host.proposePrintConfiguration
                  ? (source) => void ctrl.handleAutoConfigure(source)
                  : undefined
              }
              onUndoConfig={ctrl.canUndoConfig ? ctrl.undoAutoConfig : undefined}
              onRetryCapabilities={ctrl.reloadCapabilities}
              onMonoImageSettingsChange={onMonoImageSettingsChange}
            />

            {supportsPrintPool(ctrl.selectedPrinter, ctrl.capabilities) && (
              <PoolSplitPanel
                primary={ctrl.selectedPrinter}
                printers={printers}
                capabilities={ctrl.capabilities}
                pool={ctrl.pool}
                preview={ctrl.preview}
                busy={ctrl.busy}
                onChange={(patch) => ctrl.setPool((prev) => ({ ...prev, ...patch }))}
              />
            )}
          </aside>
        </div>

        {ctrl.actionError && (
          <NoticeBanner
            tone="error"
            message={ctrl.actionError.message}
            context={{
              ...printerNoticeContext,
              category: ctrl.actionError.category,
              http: ctrl.actionError.http,
              occurredAt: ctrl.actionError.occurredAt,
            }}
            testId="unified-print-action-error"
          />
        )}

        <footer className={styles.footer}>
          <div className={styles.footerGroup}>
            <button
              type="button"
              className={styles.btn}
              disabled={ctrl.busy}
              data-testid="uprint-export-png"
              onClick={() => void ctrl.handleExport("png")}
            >
              {ctrl.exporting ? t("uPrint.exporting") : t("uPrint.exportPng")}
            </button>
            <button
              type="button"
              className={styles.btn}
              disabled={ctrl.busy || (!host.exportPdf && !exportServices?.exportPdf)}
              data-testid="uprint-export-pdf"
              onClick={() => void ctrl.handleExport("pdf")}
            >
              {t("uPrint.exportPdf")}
            </button>
            <button
              type="button"
              className={styles.btn}
              disabled={ctrl.busy}
              data-testid="uprint-export-json"
              onClick={() => void ctrl.handleExport("json")}
            >
              {t("uPrint.exportJson")}
            </button>
          </div>

          <div className={styles.footerGroup}>
            <button
              type="button"
              className={styles.btn}
              disabled={ctrl.busy || !ctrl.selectedPrinter}
              data-testid="uprint-refresh-preview"
              onClick={ctrl.refreshPreview}
            >
              {t("uPrint.refresh")}
            </button>
            <button type="button" className={styles.btn} disabled={ctrl.busy} onClick={onClose}>
              {t("uPrint.cancel")}
            </button>
            <button
              type="button"
              className={
                ctrl.dualColorWidthConflict && host.matchDesign
                  ? styles.btn
                  : `${styles.btn} ${styles.primaryBtn}`
              }
              disabled={ctrl.downgradeTargetMode ? ctrl.busy : !canSubmit}
              data-testid="uprint-submit-btn"
              onClick={ctrl.handlePrintClick}
            >
              <PrintIcon size={14} />
              <span>
                {ctrl.submitting
                  ? t("uPrint.printing")
                  : ctrl.dualColorWidthConflict
                    ? t("uPrint.downgradeOnly")
                    : ctrl.downgradeTargetMode
                      ? t("uPrint.downgradeAction")
                      : t("uPrint.print")}
              </span>
            </button>
          </div>
        </footer>
      </div>

      <TileSelectModal
        open={tileModalOpen}
        doc={doc}
        capabilities={ctrl.capabilities}
        profile={ctrl.activeProfile}
        value={ctrl.tiling}
        onApply={ctrl.setTiling}
        onClose={() => setTileModalOpen(false)}
      />

      <ResumeCutModal
        open={resumeModalOpen}
        jobId={initialRecoveryJobId}
        initialOptions={initialRecoveryOptions}
        host={host}
        onApplyEditorResume={ctrl.applyEditorResumeRequest}
        onRecovered={onRecoveryDone}
        onClose={() => setResumeModalOpen(false)}
      />
    </div>
  );
}
