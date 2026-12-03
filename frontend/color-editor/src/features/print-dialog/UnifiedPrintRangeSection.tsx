import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type { RangeModeId } from "../../shared-mono/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import { PrintDeviceSelect } from "./PrintDeviceSelect.tsx";
import styles from "./UnifiedPrintDialog.module.css";
import { SyncIcon, WarnIcon } from "./UnifiedPrintIcons.tsx";
import { extractSupplyRemainingInfo, sortPrintablePrinters } from "./unified-print-devices.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPrintCapabilities,
  UnifiedPrintDataInput,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedPrintSequenceInput,
} from "./unified-print-types.ts";

export interface UnifiedPrintRangeSectionProps {
  readonly doc: UnifiedDocument;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly selectedPrinterId: string | null;
  readonly capabilities?: UnifiedPrintCapabilities | null;
  readonly unit?: LengthUnit;
  readonly syncing: boolean;
  readonly busy: boolean;
  readonly maxCopies: number;
  readonly downgradeTargetMode: UnifiedColorMode | null;
  readonly dualConflict?: boolean;
  readonly hasPendingSubmission: boolean;
  readonly range: UnifiedPrintRangeState;
  readonly dataInput?: UnifiedPrintDataInput | null;
  readonly sequenceInput?: UnifiedPrintSequenceInput | null;
  readonly activeResume: UnifiedActiveResumeState | null;
  readonly onSelectPrinter: (printerId: string | null) => void;
  readonly onSyncPrinters?: () => void;
  readonly onRetryPending?: () => void;
  readonly onDiscardPending?: () => void;
  readonly onRangeChange: (patch: Partial<UnifiedPrintRangeState>) => void;
  readonly onClearResume: () => void;
}

const RANGE_MODES: readonly { readonly id: RangeModeId; readonly labelKey: string }[] = [
  { id: "all", labelKey: "uPrint.range.all" },
  { id: "current", labelKey: "uPrint.range.current" },
  { id: "marked", labelKey: "uPrint.range.marked" },
  { id: "range", labelKey: "uPrint.range.range" },
];

export function UnifiedPrintRangeSection({
  doc,
  printers,
  selectedPrinterId,
  capabilities = null,
  unit = "mm",
  syncing,
  busy,
  maxCopies,
  downgradeTargetMode,
  dualConflict = false,
  hasPendingSubmission,
  range,
  dataInput,
  sequenceInput,
  activeResume,
  onSelectPrinter,
  onSyncPrinters,
  onRetryPending,
  onDiscardPending,
  onRangeChange,
  onClearResume,
}: UnifiedPrintRangeSectionProps) {
  const enabledPrinters = sortPrintablePrinters(printers);
  const selectedPrinter = enabledPrinters.find((p) => p.id === selectedPrinterId) ?? null;
  const supplyRemain = extractSupplyRemainingInfo(selectedPrinter, capabilities, unit);
  const hasDataset = Boolean(dataInput?.dataView && dataInput.dataView.allRows.length > 0);
  const columns = dataInput?.columns ?? [];
  const sequence = sequenceInput?.sequence ?? doc.sequence ?? null;
  const sequenceEnabled = Boolean(sequence?.enabled);
  const usesCopiesColumn = Boolean(hasDataset && range.copies_column);

  const clampCopies = (value: number) => Math.max(1, Math.min(maxCopies, Math.round(value || 1)));

  return (
    <div className={styles.sectionCard} data-testid="unified-print-range-section">
      {/* Printer selection — empty list renders only action button (no empty-state copy) */}
      <div className={styles.fieldRow}>
        <div className={styles.fieldLabelRow}>
          <label
            id="uprint-device-select-label"
            className={styles.fieldLabel}
            htmlFor="uprint-device-select"
          >
            {t("uPrint.device")}
          </label>
        </div>

        {enabledPrinters.length === 0 ? (
          <div className={styles.emptyActionRow} data-testid="empty-printers-actions">
            {onSyncPrinters && (
              <button
                type="button"
                className={`${styles.btn} ${styles.btnSmall}`}
                disabled={syncing || busy}
                onClick={onSyncPrinters}
              >
                <SyncIcon />
                <span>{syncing ? t("uPrint.syncing") : t("uPrint.sync")}</span>
              </button>
            )}
          </div>
        ) : (
          <PrintDeviceSelect
            id="uprint-device-select"
            labelId="uprint-device-select-label"
            printers={enabledPrinters}
            selectedPrinterId={selectedPrinterId}
            disabled={busy}
            onSelectPrinter={onSelectPrinter}
          />
        )}
        {supplyRemain && (
          <div className={styles.metaChips}>
            <span
              className={`${styles.chip} ${supplyRemain.low ? styles.chipWarn : ""}`}
              data-testid="uprint-supply-remain"
            >
              {supplyRemain.summary}
            </span>
          </div>
        )}
      </div>

      {/* Color downgrade notice banner (single primary action lives in dialog footer) */}
      {downgradeTargetMode && (
        <NoticeBanner
          tone="warning"
          icon={<WarnIcon />}
          message={t(dualConflict ? "uPrint.dualConflict" : "uPrint.downgradeNeeded")}
          context={{ category: "settings_conflict" }}
          testId="color-downgrade-banner"
        />
      )}

      {/* Pending idempotent submission banner */}
      {hasPendingSubmission && (
        <NoticeBanner
          tone="warning"
          message={t("uPrint.pendingNotice")}
          context={{ category: "print_interrupted" }}
          testId="pending-submission-banner"
          actions={
            <div className={styles.inlineRow}>
              {onRetryPending && (
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnSmall} ${styles.primaryBtn}`}
                  disabled={busy}
                  data-testid="pending-retry-btn"
                  onClick={onRetryPending}
                >
                  {t("uPrint.retrySubmit")}
                </button>
              )}
              {onDiscardPending && (
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnSmall} ${styles.dangerBtn}`}
                  disabled={busy}
                  data-testid="pending-discard-btn"
                  onClick={onDiscardPending}
                >
                  {t("uPrint.discardPending")}
                </button>
              )}
            </div>
          }
        />
      )}

      {/* Active resume / cut-phase indicator */}
      {activeResume && (
        <div className={styles.resumeBar} data-testid="active-resume-banner">
          <span>
            {activeResume.summaryText}
            {activeResume.cutFirstGroupN != null
              ? ` · ${t("uPrint.cut.firstGroup", { n: activeResume.cutFirstGroupN })}`
              : ""}
          </span>
          <button
            type="button"
            className={styles.linkBtn}
            disabled={busy}
            data-testid="clear-resume-btn"
            onClick={onClearResume}
          >
            {t("uPrint.resume.clearOverride")}
          </button>
        </div>
      )}

      {/* Job title + copies */}
      <div className={styles.fieldGrid2}>
        <div className={styles.fieldRow}>
          <label className={styles.fieldLabel} htmlFor="uprint-job-title">
            {t("uPrint.jobTitle")}
          </label>
          <input
            id="uprint-job-title"
            type="text"
            className={styles.textInput}
            value={range.job_title}
            maxLength={120}
            disabled={busy}
            placeholder={t("uPrint.jobTitlePlaceholder")}
            onChange={(e) => onRangeChange({ job_title: e.target.value })}
          />
        </div>

        <div className={styles.fieldRow}>
          <div className={styles.fieldLabelRow}>
            <label className={styles.fieldLabel} htmlFor="uprint-copies-input">
              {t("uPrint.copies")}
            </label>
            <span className={styles.hintText}>{t("uPrint.copiesMax", { max: maxCopies })}</span>
          </div>
          <div className={styles.copiesBar}>
            <button
              type="button"
              className={styles.stepBtn}
              title={t("uPrint.copiesDec")}
              aria-label={t("uPrint.copiesDec")}
              disabled={busy || usesCopiesColumn || Boolean(activeResume) || range.copies <= 1}
              onClick={() => onRangeChange({ copies: clampCopies(range.copies - 1) })}
            >
              −
            </button>
            <input
              id="uprint-copies-input"
              data-testid="uprint-copies-input"
              type="number"
              className={styles.copiesField}
              min={1}
              max={maxCopies}
              step={1}
              value={range.copies}
              disabled={busy || usesCopiesColumn || Boolean(activeResume)}
              onChange={(e) => onRangeChange({ copies: clampCopies(Number(e.target.value)) })}
            />
            <button
              type="button"
              className={styles.stepBtn}
              title={t("uPrint.copiesInc")}
              aria-label={t("uPrint.copiesInc")}
              disabled={
                busy || usesCopiesColumn || Boolean(activeResume) || range.copies >= maxCopies
              }
              onClick={() => onRangeChange({ copies: clampCopies(range.copies + 1) })}
            >
              +
            </button>
          </div>
        </div>
      </div>

      {/* Data merge print range */}
      {hasDataset && (
        <div className={styles.fieldRow} data-testid="data-range-controls">
          <div className={styles.fieldLabelRow}>
            <span className={styles.fieldLabel}>{t("uPrint.range.section")}</span>
            {dataInput?.onOpenDataPage && (
              <button type="button" className={styles.linkBtn} onClick={dataInput.onOpenDataPage}>
                {t("uPrint.range.openData")}
              </button>
            )}
          </div>

          <div className={styles.segmented}>
            {RANGE_MODES.map((item) => {
              const disabledMode =
                busy ||
                Boolean(activeResume) ||
                (item.id === "marked" && (dataInput?.dataView?.markedCount ?? 0) === 0);
              return (
                <button
                  key={item.id}
                  type="button"
                  data-testid={`range-mode-${item.id}`}
                  className={`${styles.segBtn} ${range.range_mode === item.id ? styles.segBtnActive : ""}`}
                  disabled={disabledMode}
                  onClick={() => onRangeChange({ range_mode: item.id })}
                >
                  {t(item.labelKey)}
                </button>
              );
            })}
          </div>

          {range.range_mode === "range" && (
            <div className={styles.fieldGrid3}>
              <div className={styles.fieldRow}>
                <label className={styles.fieldLabel} htmlFor="uprint-row-start">
                  {t("uPrint.range.start")}
                </label>
                <input
                  id="uprint-row-start"
                  type="number"
                  className={styles.numberInput}
                  min={1}
                  value={range.row_start}
                  disabled={busy || Boolean(activeResume)}
                  onChange={(e) =>
                    onRangeChange({
                      row_start: Math.max(1, Math.round(Number(e.target.value) || 1)),
                    })
                  }
                />
              </div>
              <div className={styles.fieldRow}>
                <label className={styles.fieldLabel} htmlFor="uprint-row-end">
                  {t("uPrint.range.end")}
                </label>
                <input
                  id="uprint-row-end"
                  type="number"
                  className={styles.numberInput}
                  min={1}
                  value={range.row_end ?? ""}
                  disabled={busy || Boolean(activeResume)}
                  onChange={(e) => {
                    const raw = e.target.value.trim();
                    onRangeChange({
                      row_end: raw ? Math.max(1, Math.round(Number(raw) || 1)) : null,
                    });
                  }}
                />
              </div>
              <div className={styles.fieldRow}>
                <label className={styles.fieldLabel} htmlFor="uprint-row-every">
                  {t("uPrint.range.every")}
                </label>
                <input
                  id="uprint-row-every"
                  type="number"
                  className={styles.numberInput}
                  min={1}
                  value={range.range_every}
                  disabled={busy || Boolean(activeResume)}
                  onChange={(e) =>
                    onRangeChange({
                      range_every: Math.max(1, Math.round(Number(e.target.value) || 1)),
                    })
                  }
                />
              </div>
            </div>
          )}

          {columns.length > 0 && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-copies-col">
                {t("uPrint.range.copiesCol")}
              </label>
              <select
                id="uprint-copies-col"
                data-testid="uprint-copies-col"
                className={styles.selectInput}
                value={range.copies_column}
                disabled={busy || Boolean(activeResume)}
                onChange={(e) => onRangeChange({ copies_column: e.target.value })}
              >
                <option value="">{t("uPrint.range.copiesColNone")}</option>
                {columns.map((col) => (
                  <option key={col} value={col}>
                    {col}
                  </option>
                ))}
              </select>
            </div>
          )}

          {(dataInput?.dataView?.hiddenCount ?? 0) > 0 && (
            <ToggleSwitch
              label={t("uPrint.range.includeHidden")}
              checked={range.include_hidden}
              disabled={busy || Boolean(activeResume)}
              testId="toggle-include-hidden"
              onChange={(checked) => onRangeChange({ include_hidden: checked })}
            />
          )}

          <ToggleSwitch
            label={t("uPrint.autoRowLength")}
            checked={range.auto_row_length}
            disabled={busy}
            testId="toggle-auto-row-length"
            onChange={(checked) => onRangeChange({ auto_row_length: checked })}
          />
        </div>
      )}

      {/* Serial numbering controls */}
      {sequenceEnabled && (
        <div className={styles.fieldRow} data-testid="sequence-print-controls">
          {!hasDataset && (
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-serial-count">
                {t("uPrint.seq.count")}
              </label>
              <input
                id="uprint-serial-count"
                data-testid="uprint-serial-count"
                type="number"
                className={styles.numberInput}
                min={1}
                max={100}
                value={range.serial_count}
                disabled={busy || Boolean(activeResume)}
                onChange={(e) =>
                  onRangeChange({
                    serial_count: Math.max(
                      1,
                      Math.min(100, Math.round(Number(e.target.value) || 1)),
                    ),
                  })
                }
              />
            </div>
          )}
          <ToggleSwitch
            label={t("uPrint.seq.resetAfter")}
            checked={range.reset_after_print}
            disabled={busy}
            testId="toggle-seq-reset-after"
            onChange={(checked) => onRangeChange({ reset_after_print: checked })}
          />
          {hasDataset && (
            <ToggleSwitch
              label={t("uPrint.seq.resetPerRow")}
              checked={range.reset_per_record}
              disabled={busy}
              testId="toggle-seq-reset-per-row"
              onChange={(checked) => onRangeChange({ reset_per_record: checked })}
            />
          )}
        </div>
      )}
    </div>
  );
}
