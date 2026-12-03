import { useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  type SequenceSpec,
  UNIFIED_SEQUENCE_MODES,
  UNIFIED_SEQUENCE_SUBSTRING_KINDS,
  type UnifiedSequenceMode,
  type UnifiedSequenceRadix,
  type UnifiedSequenceSubstringKind,
} from "../../model/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./SequenceDialog.module.css";
import { SequenceIcon } from "./SequenceIcons.tsx";
import { SequenceIntInput } from "./SequenceIntInput.tsx";
import { SequenceSegmentsEditor } from "./SequenceSegmentsEditor.tsx";
import {
  codepointSelectionFromUtf16,
  DEFAULT_PREVIEW_COUNT,
  resetSequenceDraftProgress,
  utf16RangeFromCodepoints,
} from "./sequence-helpers.ts";
import type { SequencePreviewOutcome } from "./sequence-types.ts";

export interface SequenceConfigTabProps {
  readonly draft: SequenceSpec;
  readonly preview: SequencePreviewOutcome;
  readonly onChangeDraft: (next: SequenceSpec) => void;
  readonly onInsertField?: () => void;
  readonly onBatchFill?: () => void;
}

export function SequenceConfigTab({
  draft,
  preview,
  onChangeDraft,
  onInsertField,
  onBatchFill,
}: SequenceConfigTabProps) {
  const templateRef = useRef<HTMLTextAreaElement | null>(null);
  const [selectionError, setSelectionError] = useState<string | null>(null);

  const patchRule = (patch: Partial<SequenceSpec>, keepProgress = false) => {
    onChangeDraft({
      ...draft,
      ...patch,
      continue_offset: keepProgress ? draft.continue_offset : 0,
    });
  };

  const handleModeChange = (mode: UnifiedSequenceMode) => {
    const radix: UnifiedSequenceRadix = mode === "octal" ? 8 : mode === "hex" ? 16 : 10;
    patchRule({
      mode,
      radix,
      ...(mode === "octal" || mode === "hex" ? { format: "", thousand_sep: false } : {}),
    });
  };

  const handleTemplateSelect = () => {
    const el = templateRef.current;
    if (!el || el.selectionStart === el.selectionEnd) return;
    try {
      const sel = codepointSelectionFromUtf16(el.value, el.selectionStart, el.selectionEnd);
      setSelectionError(null);
      patchRule({
        substring_start: sel.substring_start,
        substring_length: sel.substring_length,
      });
    } catch (err: unknown) {
      setSelectionError(err instanceof Error ? err.message : String(err));
    }
  };

  const subHighlight = useMemo(
    () =>
      utf16RangeFromCodepoints(
        draft.substring_template,
        draft.substring_start,
        draft.substring_length,
      ),
    [draft.substring_template, draft.substring_start, draft.substring_length],
  );

  const isNumericMode = draft.mode === "numeric";
  const isRadixTextMode = draft.mode === "octal" || draft.mode === "hex";
  const isBaseNumericMode = isNumericMode || isRadixTextMode;
  const isAlphaMode = draft.mode === "alphabetic";
  const isSubstringMode = draft.mode === "substring";
  const isSegmentsMode = draft.mode === "segments";
  const fieldLabel = draft.field.trim() || t("uSeq.fieldPlaceholder");

  return (
    <>
      <div className={styles.section}>
        <ToggleSwitch
          label={t("uSeq.enable")}
          checked={draft.enabled}
          tooltip={t("uSeq.enableTip")}
          testId="seq-enabled"
          onChange={(enabled) => patchRule({ enabled }, true)}
        />

        <div className={styles.fieldModeRow}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.field")}</span>
            <input
              type="text"
              className={styles.input}
              maxLength={50}
              placeholder={t("uSeq.fieldPlaceholder")}
              data-testid="seq-field"
              value={draft.field}
              onChange={(e) => patchRule({ field: e.target.value })}
            />
          </label>

          <div className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.mode")}</span>
            <fieldset className={styles.modeTabs} aria-label={t("uSeq.mode")}>
              {UNIFIED_SEQUENCE_MODES.map((mode) => (
                <button
                  key={mode}
                  type="button"
                  className={
                    draft.mode === mode
                      ? `${styles.modeTabBtn} ${styles.modeTabBtnActive}`
                      : styles.modeTabBtn
                  }
                  aria-pressed={draft.mode === mode}
                  data-testid={`seq-mode-${mode}`}
                  onClick={() => handleModeChange(mode)}
                >
                  {t(`uSeq.mode.${mode}`)}
                </button>
              ))}
            </fieldset>
          </div>
        </div>
      </div>

      {!isSegmentsMode && (
        <div className={styles.section} data-testid="seq-mode-params">
          {isSubstringMode && (
            <>
              <label className={styles.field} title={t("uSeq.subTemplateTip")}>
                <span className={styles.fieldLabel}>{t("uSeq.subTemplate")}</span>
                <textarea
                  ref={templateRef}
                  className={styles.textarea}
                  rows={2}
                  maxLength={500}
                  data-testid="seq-sub-template"
                  value={draft.substring_template}
                  onChange={(e) => {
                    setSelectionError(null);
                    patchRule({ substring_template: e.target.value });
                  }}
                  onSelect={handleTemplateSelect}
                />
              </label>

              <div className={styles.sliceBar} data-testid="seq-sub-highlight">
                <span className={styles.fieldLabel}>{t("uSeq.subSelected")}</span>
                <span>
                  <span className={styles.slicePlain}>{subHighlight.before}</span>
                  <span className={styles.sliceHighlight} data-testid="seq-sub-selected-token">
                    {subHighlight.selected}
                  </span>
                  <span className={styles.slicePlain}>{subHighlight.after}</span>
                </span>
              </div>

              {selectionError && <NoticeBanner compact tone="error" message={selectionError} />}

              <div className={styles.grid3}>
                <SequenceIntInput
                  label={t("uSeq.subStart")}
                  value={draft.substring_start + 1}
                  min={1}
                  max={501}
                  testId="seq-sub-start"
                  onChange={(oneBased) => patchRule({ substring_start: Math.max(0, oneBased - 1) })}
                />
                <SequenceIntInput
                  label={t("uSeq.subLength")}
                  value={draft.substring_length}
                  min={1}
                  max={500}
                  testId="seq-sub-length"
                  onChange={(substring_length) => patchRule({ substring_length })}
                />
                <label className={styles.field}>
                  <span className={styles.fieldLabel}>{t("uSeq.subKind")}</span>
                  <select
                    className={styles.select}
                    data-testid="seq-sub-kind"
                    value={draft.substring_kind}
                    onChange={(e) =>
                      patchRule({
                        substring_kind: e.target.value as UnifiedSequenceSubstringKind,
                      })
                    }
                  >
                    {UNIFIED_SEQUENCE_SUBSTRING_KINDS.map((kind) => (
                      <option key={kind} value={kind}>
                        {t(`uSeq.subKind.${kind}`)}
                      </option>
                    ))}
                  </select>
                </label>
              </div>
            </>
          )}

          <div className={isBaseNumericMode ? styles.grid4 : styles.grid3}>
            {isNumericMode && (
              <SequenceIntInput
                label={t("uSeq.start")}
                value={draft.start}
                min={-999_999_999}
                max={999_999_999}
                testId="seq-start"
                onChange={(start) => patchRule({ start, start_text: String(start) })}
              />
            )}

            {isRadixTextMode && (
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("uSeq.start")}</span>
                <input
                  type="text"
                  className={`${styles.input} ${styles.monoInput}`}
                  maxLength={18}
                  spellCheck={false}
                  data-testid="seq-start-text"
                  value={draft.start_text}
                  onChange={(e) => patchRule({ start_text: e.target.value })}
                />
              </label>
            )}

            {isAlphaMode && (
              <label className={styles.field}>
                <span className={styles.fieldLabel}>{t("uSeq.start")}</span>
                <input
                  type="text"
                  className={`${styles.input} ${styles.monoInput}`}
                  maxLength={32}
                  spellCheck={false}
                  data-testid="seq-alpha-start"
                  value={draft.alpha_start}
                  onChange={(e) => patchRule({ alpha_start: e.target.value })}
                />
              </label>
            )}

            <SequenceIntInput
              label={t("uSeq.step")}
              value={draft.step}
              min={-999_999}
              max={999_999}
              testId="seq-step"
              onChange={(step) => patchRule({ step })}
            />

            {isBaseNumericMode && (
              <SequenceIntInput
                label={t("uSeq.digits")}
                value={draft.digits}
                min={0}
                max={16}
                tooltip={t("uSeq.digitsTip")}
                testId="seq-digits"
                onChange={(digits) => patchRule({ digits })}
              />
            )}

            <SequenceIntInput
              label={t("uSeq.repeat")}
              value={draft.repeat}
              min={1}
              max={10_000}
              tooltip={t("uSeq.repeatTip")}
              testId="seq-repeat"
              onChange={(repeat) => patchRule({ repeat })}
            />
          </div>

          <div className={isNumericMode ? styles.grid2 : styles.field}>
            <label className={styles.field} title={t("uSeq.limitTip")}>
              <span className={styles.fieldLabel}>{t("uSeq.limit")}</span>
              <input
                type="text"
                className={`${styles.input} ${styles.monoInput}`}
                maxLength={32}
                placeholder={t("uSeq.limitPlaceholder")}
                spellCheck={false}
                data-testid="seq-limit"
                value={draft.limit}
                onChange={(e) => patchRule({ limit: e.target.value })}
              />
            </label>

            {isNumericMode && (
              <label className={styles.field} title={t("uSeq.formatTip")}>
                <span className={styles.fieldLabel}>{t("uSeq.format")}</span>
                <input
                  type="text"
                  className={`${styles.input} ${styles.monoInput}`}
                  maxLength={255}
                  placeholder={t("uSeq.formatPlaceholder")}
                  spellCheck={false}
                  data-testid="seq-format"
                  value={draft.format}
                  onChange={(e) => patchRule({ format: e.target.value })}
                />
              </label>
            )}
          </div>

          {(isBaseNumericMode || (isSubstringMode && draft.substring_kind === "numeric")) && (
            <div className={styles.switchGrid}>
              {isBaseNumericMode && (
                <ToggleSwitch
                  label={t("uSeq.zeroFill")}
                  checked={draft.zero_fill}
                  tooltip={t("uSeq.zeroFillTip")}
                  testId="seq-zero-fill"
                  onChange={(zero_fill) => patchRule({ zero_fill })}
                />
              )}
              {(isNumericMode || (isSubstringMode && draft.substring_kind === "numeric")) && (
                <ToggleSwitch
                  label={t("uSeq.thousandSep")}
                  checked={draft.thousand_sep}
                  tooltip={t("uSeq.thousandSepTip")}
                  testId="seq-thousand-sep"
                  onChange={(thousand_sep) => patchRule({ thousand_sep })}
                />
              )}
            </div>
          )}
        </div>
      )}

      {isSegmentsMode && (
        <SequenceSegmentsEditor
          segments={draft.segments}
          onChange={(segments) => patchRule({ segments })}
        />
      )}

      <div className={styles.section}>
        <div className={styles.grid2}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.prefix")}</span>
            <input
              type="text"
              className={styles.input}
              maxLength={500}
              data-testid="seq-prefix"
              value={draft.prefix}
              onChange={(e) => patchRule({ prefix: e.target.value })}
            />
          </label>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.suffix")}</span>
            <input
              type="text"
              className={styles.input}
              maxLength={500}
              data-testid="seq-suffix"
              value={draft.suffix}
              onChange={(e) => patchRule({ suffix: e.target.value })}
            />
          </label>
        </div>

        <div className={styles.switchGrid}>
          <ToggleSwitch
            label={t("uSeq.resetAfterPrint")}
            checked={draft.reset_after_print}
            tooltip={t("uSeq.resetAfterPrintTip")}
            testId="seq-reset-after-print"
            onChange={(reset_after_print) => patchRule({ reset_after_print }, true)}
          />
          <ToggleSwitch
            label={t("uSeq.resetPerRecord")}
            checked={draft.reset_per_record}
            tooltip={t("uSeq.resetPerRecordTip")}
            testId="seq-reset-per-record"
            onChange={(reset_per_record) => patchRule({ reset_per_record }, true)}
          />
        </div>

        {draft.continue_offset > 0 && (
          <div className={styles.progressRow} data-testid="seq-progress-row">
            <span>{t("uSeq.progress", { count: draft.continue_offset })}</span>
            <button
              type="button"
              className={`${styles.btn} ${styles.compactBtn}`}
              data-testid="seq-reset-progress"
              onClick={() => onChangeDraft(resetSequenceDraftProgress(draft))}
            >
              <SequenceIcon name="reset" size={13} />
              <span>{t("uSeq.resetProgress")}</span>
            </button>
          </div>
        )}
      </div>

      <div className={styles.previewBox} data-testid="seq-preview-box">
        <div className={styles.inlineRow}>
          <div className={styles.btnGroup}>
            <span className={styles.sectionTitle}>{t("uSeq.previewTitle")}</span>
            <span className={styles.previewFieldTag} data-testid="seq-field-token">
              {`{{${fieldLabel}}}`}
            </span>
            {draft.enabled && preview.items.length > 0 && (
              <span className={styles.mutedText}>
                {t("uSeq.previewCount", { count: DEFAULT_PREVIEW_COUNT })}
              </span>
            )}
          </div>
          <div className={styles.btnGroup}>
            {onInsertField && (
              <button
                type="button"
                className={`${styles.btn} ${styles.compactBtn}`}
                title={t("uSeq.insertFieldTip")}
                disabled={!preview.ok}
                data-testid="seq-insert-field"
                onClick={onInsertField}
              >
                <SequenceIcon name="insertField" size={13} />
                <span>{t("uSeq.insertField")}</span>
              </button>
            )}
            {onBatchFill && (
              <button
                type="button"
                className={`${styles.btn} ${styles.compactBtn}`}
                title={t("uSeq.batchFillTip")}
                disabled={!preview.ok}
                data-testid="seq-batch-fill"
                onClick={onBatchFill}
              >
                <SequenceIcon name="tableFill" size={13} />
                <span>{t("uSeq.batchFill")}</span>
              </button>
            )}
          </div>
        </div>

        {preview.fieldCollision && (
          <NoticeBanner
            compact
            tone="error"
            message={t("uSeq.fieldConflict")}
            testId="seq-field-collision"
          />
        )}

        {preview.error && (
          <NoticeBanner compact tone="error" message={preview.error} testId="seq-preview-error" />
        )}

        {draft.enabled && !preview.error && preview.items.length > 0 && (
          <div className={styles.previewChips} data-testid="seq-preview-list">
            {preview.items.map((item) => (
              <span
                key={item.index}
                className={styles.previewChip}
                data-testid={`seq-preview-item-${String(item.index)}`}
              >
                {item.value.replace(/\n/g, "↵")}
              </span>
            ))}
          </div>
        )}

        {!draft.enabled && !preview.error && (
          <span className={styles.mutedText} data-testid="seq-disabled-hint">
            {t("uSeq.previewDisabled")}
          </span>
        )}
      </div>
    </>
  );
}
