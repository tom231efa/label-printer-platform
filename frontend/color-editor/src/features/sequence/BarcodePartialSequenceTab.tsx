import { useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { SequenceSpec } from "../../model/index.ts";
import { NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./SequenceDialog.module.css";
import { SequenceIcon } from "./SequenceIcons.tsx";
import { SequenceIntInput } from "./SequenceIntInput.tsx";
import {
  buildBarcodePartialSequencePlan,
  codepointSelectionFromUtf16,
  findBarcodeDigitSpans,
  getBarcodeSequenceSummary,
  normalizeSequenceDraft,
  suggestSequenceFieldName,
  utf16RangeFromCodepoints,
} from "./sequence-helpers.ts";
import type {
  BarcodePartialSequencePlan,
  BarcodeTargetOption,
  BarcodeTextSelection,
} from "./sequence-types.ts";

export interface BarcodePartialSequenceTabProps {
  readonly targets: readonly BarcodeTargetOption[];
  readonly selectedTargetId: string | null;
  readonly onSelectTargetId: (id: string) => void;
  readonly currentSequence: SequenceSpec;
  readonly initialSelection?: BarcodeTextSelection | null;
  readonly existingFields: readonly string[];
  readonly onInsertBarcode: () => void;
  readonly onClearBinding: (target: BarcodeTargetOption) => void;
  readonly onPlanChange: (
    plan: BarcodePartialSequencePlan | null,
    target: BarcodeTargetOption | null,
  ) => void;
}

function resolveInitialSourceAndRange(
  target: BarcodeTargetOption,
  currentSequence: SequenceSpec,
  initialSelection: BarcodeTextSelection | null | undefined,
): { sourceText: string; start: number; end: number; fromBoundTemplate: boolean } {
  const token = `{{${currentSequence.field}}}`;
  if (
    currentSequence.enabled &&
    currentSequence.mode === "substring" &&
    currentSequence.substring_template.length > 0 &&
    target.content === token &&
    !initialSelection
  ) {
    const mapped = utf16RangeFromCodepoints(
      currentSequence.substring_template,
      currentSequence.substring_start,
      currentSequence.substring_length,
    );
    return {
      sourceText: currentSequence.substring_template,
      start: mapped.start,
      end: mapped.end,
      fromBoundTemplate: true,
    };
  }

  const text = target.content;
  if (
    initialSelection &&
    Number.isInteger(initialSelection.start) &&
    Number.isInteger(initialSelection.end) &&
    initialSelection.start >= 0 &&
    initialSelection.end > initialSelection.start &&
    initialSelection.end <= text.length
  ) {
    return {
      sourceText: text,
      start: initialSelection.start,
      end: initialSelection.end,
      fromBoundTemplate: false,
    };
  }

  const spans = findBarcodeDigitSpans(text);
  const lastSpan = spans[spans.length - 1];
  if (lastSpan) {
    return {
      sourceText: text,
      start: lastSpan.start,
      end: lastSpan.end,
      fromBoundTemplate: false,
    };
  }
  return { sourceText: text, start: 0, end: 0, fromBoundTemplate: false };
}

export function BarcodePartialSequenceTab({
  targets,
  selectedTargetId,
  onSelectTargetId,
  currentSequence,
  initialSelection,
  existingFields,
  onInsertBarcode,
  onClearBinding,
  onPlanChange,
}: BarcodePartialSequenceTabProps) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const target = useMemo(
    () => targets.find((item) => item.id === selectedTargetId) ?? targets[0] ?? null,
    [targets, selectedTargetId],
  );

  const [sourceText, setSourceText] = useState("");
  const [selStart, setSelStart] = useState(0);
  const [selEnd, setSelEnd] = useState(0);
  const [fieldName, setFieldName] = useState("");
  const [step, setStep] = useState(1);
  const [repeat, setRepeat] = useState(1);
  const [limit, setLimit] = useState("");
  const [thousandSep, setThousandSep] = useState(false);
  const [resetAfterPrint, setResetAfterPrint] = useState(currentSequence.reset_after_print);
  const [resetPerRecord, setResetPerRecord] = useState(currentSequence.reset_per_record);

  const targetId = target?.id ?? null;
  const targetContent = target?.content ?? "";
  const initSelStart = initialSelection?.start ?? null;
  const initSelEnd = initialSelection?.end ?? null;
  const seqEnabled = currentSequence.enabled;
  const seqMode = currentSequence.mode;
  const seqField = currentSequence.field;
  const seqSubTemplate = currentSequence.substring_template;
  const seqSubStart = currentSequence.substring_start;
  const seqSubLength = currentSequence.substring_length;
  const seqStep = currentSequence.step;
  const seqRepeat = currentSequence.repeat;
  const seqLimit = currentSequence.limit;
  const seqThousandSep = currentSequence.thousand_sep;
  const seqResetAfter = currentSequence.reset_after_print;
  const seqResetRecord = currentSequence.reset_per_record;
  const existingFieldsKey = existingFields.join("\0");

  useEffect(() => {
    if (!targetId) return;
    const seedSeq = normalizeSequenceDraft({
      enabled: seqEnabled,
      mode: seqMode,
      field: seqField,
      substring_template: seqSubTemplate,
      substring_start: seqSubStart,
      substring_length: seqSubLength,
      step: seqStep,
      repeat: seqRepeat,
      limit: seqLimit,
      thousand_sep: seqThousandSep,
      reset_after_print: seqResetAfter,
      reset_per_record: seqResetRecord,
    });
    const fakeTarget = { content: targetContent } as BarcodeTargetOption;
    const init = resolveInitialSourceAndRange(
      fakeTarget,
      seedSeq,
      initSelStart !== null && initSelEnd !== null
        ? { start: initSelStart, end: initSelEnd }
        : null,
    );
    const fieldsList = existingFieldsKey ? existingFieldsKey.split("\0") : [];
    setSourceText(init.sourceText);
    setSelStart(init.start);
    setSelEnd(init.end);
    if (init.fromBoundTemplate) {
      setFieldName(seqField);
      setStep(seqStep);
      setRepeat(seqRepeat);
      setLimit(seqLimit);
      setThousandSep(seqThousandSep);
    } else {
      setFieldName(suggestSequenceFieldName(seedSeq, fieldsList));
      setStep(1);
      setRepeat(1);
      setLimit("");
      setThousandSep(false);
    }
    setResetAfterPrint(seqResetAfter);
    setResetPerRecord(seqResetRecord);
  }, [
    targetId,
    targetContent,
    initSelStart,
    initSelEnd,
    seqEnabled,
    seqMode,
    seqField,
    seqSubTemplate,
    seqSubStart,
    seqSubLength,
    seqStep,
    seqRepeat,
    seqLimit,
    seqThousandSep,
    seqResetAfter,
    seqResetRecord,
    existingFieldsKey,
  ]);

  const detectedSpans = useMemo(() => findBarcodeDigitSpans(sourceText), [sourceText]);

  const cpRange = useMemo(() => {
    if (selEnd <= selStart) return { substring_start: 0, substring_length: 1 };
    try {
      return codepointSelectionFromUtf16(sourceText, selStart, selEnd);
    } catch {
      return { substring_start: 0, substring_length: 1 };
    }
  }, [sourceText, selStart, selEnd]);

  const plan = useMemo<BarcodePartialSequencePlan | null>(() => {
    if (!target) return null;
    return buildBarcodePartialSequencePlan({
      text: sourceText,
      selectionStart: selStart,
      selectionEnd: selEnd,
      currentSequence,
      existingFields,
      preferredField: fieldName.trim() || undefined,
      step,
      repeat,
      limit: limit.trim(),
      thousandSep,
      resetAfterPrint,
      resetPerRecord,
    });
  }, [
    target,
    sourceText,
    selStart,
    selEnd,
    currentSequence,
    existingFields,
    fieldName,
    step,
    repeat,
    limit,
    thousandSep,
    resetAfterPrint,
    resetPerRecord,
  ]);

  const blocked = Boolean(target && (target.locked || target.editLocked));

  useEffect(() => {
    onPlanChange(blocked ? null : plan, target);
  }, [blocked, plan, target, onPlanChange]);

  const activeSummary = useMemo(() => {
    if (!target) return "";
    return getBarcodeSequenceSummary(target.content, currentSequence);
  }, [target, currentSequence]);

  if (!target) {
    return (
      <div className={styles.emptyState} data-testid="bc-seq-empty">
        <button
          type="button"
          className={`${styles.btn} ${styles.primaryBtn}`}
          data-testid="bc-seq-insert-barcode"
          onClick={onInsertBarcode}
        >
          <SequenceIcon name="add" size={14} />
          <span>{t("uSeq.bcInsertBarcode")}</span>
        </button>
      </div>
    );
  }

  const syncSelectionFromTextarea = () => {
    const el = textareaRef.current;
    if (!el) return;
    if (el.selectionEnd > el.selectionStart) {
      setSelStart(el.selectionStart);
      setSelEnd(el.selectionEnd);
    }
  };

  const applyCodepointRange = (nextCpStart: number, nextCpLength: number) => {
    const mapped = utf16RangeFromCodepoints(sourceText, nextCpStart, nextCpLength);
    setSelStart(mapped.start);
    setSelEnd(mapped.end);
  };

  const safeStart = Math.max(0, Math.min(sourceText.length, selStart));
  const safeEnd = Math.max(safeStart, Math.min(sourceText.length, selEnd));
  const beforeSlice = sourceText.slice(0, safeStart);
  const activeSlice = sourceText.slice(safeStart, safeEnd);
  const afterSlice = sourceText.slice(safeEnd);

  return (
    <>
      <div className={styles.section}>
        <div className={styles.grid2}>
          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.bcTarget")}</span>
            <select
              className={styles.select}
              data-testid="bc-seq-target"
              value={target.id}
              onChange={(e) => onSelectTargetId(e.target.value)}
            >
              {targets.map((item) => (
                <option key={item.id} value={item.id}>
                  {`${item.label} · ${item.symbology}`}
                </option>
              ))}
            </select>
          </label>

          <label className={styles.field}>
            <span className={styles.fieldLabel}>{t("uSeq.field")}</span>
            <input
              type="text"
              className={styles.input}
              maxLength={50}
              placeholder={t("uSeq.fieldPlaceholder")}
              disabled={blocked}
              data-testid="bc-seq-field"
              value={fieldName}
              onChange={(e) => setFieldName(e.target.value)}
            />
          </label>
        </div>

        {target.locked && (
          <div className={styles.warnBanner} data-testid="bc-seq-locked-banner">
            {t("uSeq.bcLocked")}
          </div>
        )}
        {!target.locked && target.editLocked && (
          <div className={styles.warnBanner} data-testid="bc-seq-edit-locked-banner">
            {t("uSeq.bcEditLocked")}
          </div>
        )}

        {(activeSummary || target.partialSequence?.enabled) && (
          <div className={styles.progressRow} data-testid="bc-seq-active-binding">
            <span>{activeSummary || t("uSeq.bcActiveBinding")}</span>
            {target.kind === "object" && target.partialSequence?.enabled && !target.locked && (
              <button
                type="button"
                className={`${styles.btn} ${styles.compactBtn}`}
                data-testid="bc-seq-clear-binding"
                onClick={() => onClearBinding(target)}
              >
                {t("uSeq.bcClearBinding")}
              </button>
            )}
          </div>
        )}
      </div>

      <div className={styles.section}>
        <label className={styles.field} title={t("uSeq.bcContentTip")}>
          <span className={styles.fieldLabel}>{t("uSeq.bcContent")}</span>
          <textarea
            ref={textareaRef}
            className={styles.textarea}
            rows={2}
            maxLength={500}
            disabled={blocked}
            data-testid="bc-seq-content"
            value={sourceText}
            onChange={(e) => {
              const next = e.target.value;
              setSourceText(next);
              const spans = findBarcodeDigitSpans(next);
              const last = spans[spans.length - 1];
              if (last) {
                setSelStart(last.start);
                setSelEnd(last.end);
              } else {
                setSelStart(0);
                setSelEnd(0);
              }
            }}
            onSelect={syncSelectionFromTextarea}
            onMouseUp={syncSelectionFromTextarea}
            onKeyUp={syncSelectionFromTextarea}
          />
        </label>

        <div className={styles.digitSpanRow} data-testid="bc-seq-digit-spans">
          <span className={styles.fieldLabel}>{t("uSeq.bcDetectedDigits")}</span>
          {detectedSpans.length === 0 ? (
            <span className={styles.mutedText} data-testid="bc-seq-no-digits">
              {t("uSeq.bcNoDigits")}
            </span>
          ) : (
            detectedSpans.map((span) => {
              const isSelected = span.start === safeStart && span.end === safeEnd;
              return (
                <button
                  key={`${String(span.start)}-${String(span.end)}`}
                  type="button"
                  disabled={blocked}
                  className={
                    isSelected ? `${styles.digitChip} ${styles.digitChipActive}` : styles.digitChip
                  }
                  data-testid={`bc-seq-span-${String(span.start)}-${String(span.end)}`}
                  onClick={() => {
                    setSelStart(span.start);
                    setSelEnd(span.end);
                  }}
                >
                  {span.digits}
                </button>
              );
            })
          )}
        </div>

        <div className={styles.sliceBar} data-testid="bc-seq-slice-bar">
          <span className={styles.fieldLabel}>{t("uSeq.subSelected")}</span>
          <span>
            <span className={styles.slicePlain}>{beforeSlice}</span>
            {activeSlice.length > 0 && (
              <span className={styles.sliceHighlight} data-testid="bc-seq-selected-digits">
                {activeSlice}
              </span>
            )}
            <span className={styles.slicePlain}>{afterSlice}</span>
          </span>
        </div>

        <div className={styles.grid4}>
          <SequenceIntInput
            label={t("uSeq.bcSliceStart")}
            value={cpRange.substring_start + 1}
            min={1}
            max={501}
            disabled={blocked}
            testId="bc-seq-start"
            onChange={(oneBased) =>
              applyCodepointRange(Math.max(0, oneBased - 1), cpRange.substring_length)
            }
          />
          <SequenceIntInput
            label={t("uSeq.bcSliceLength")}
            value={cpRange.substring_length}
            min={1}
            max={128}
            disabled={blocked}
            testId="bc-seq-length"
            onChange={(len) => applyCodepointRange(cpRange.substring_start, len)}
          />
          <SequenceIntInput
            label={t("uSeq.step")}
            value={step}
            min={-999_999}
            max={999_999}
            disabled={blocked}
            testId="bc-seq-step"
            onChange={setStep}
          />
          <SequenceIntInput
            label={t("uSeq.repeat")}
            value={repeat}
            min={1}
            max={10_000}
            tooltip={t("uSeq.repeatTip")}
            disabled={blocked}
            testId="bc-seq-repeat"
            onChange={setRepeat}
          />
        </div>

        <label className={styles.field} title={t("uSeq.limitTip")}>
          <span className={styles.fieldLabel}>{t("uSeq.limit")}</span>
          <input
            type="text"
            className={`${styles.input} ${styles.monoInput}`}
            maxLength={32}
            placeholder={t("uSeq.limitPlaceholder")}
            spellCheck={false}
            disabled={blocked}
            data-testid="bc-seq-limit"
            value={limit}
            onChange={(e) => setLimit(e.target.value)}
          />
        </label>

        <div className={styles.switchGrid}>
          <ToggleSwitch
            label={t("uSeq.thousandSep")}
            checked={thousandSep}
            tooltip={t("uSeq.thousandSepTip")}
            disabled={blocked}
            testId="bc-seq-thousand-sep"
            onChange={setThousandSep}
          />
          <ToggleSwitch
            label={t("uSeq.resetAfterPrint")}
            checked={resetAfterPrint}
            tooltip={t("uSeq.resetAfterPrintTip")}
            disabled={blocked}
            testId="bc-seq-reset-after-print"
            onChange={setResetAfterPrint}
          />
          <ToggleSwitch
            label={t("uSeq.resetPerRecord")}
            checked={resetPerRecord}
            tooltip={t("uSeq.resetPerRecordTip")}
            disabled={blocked}
            testId="bc-seq-reset-per-record"
            onChange={setResetPerRecord}
          />
        </div>
      </div>

      <div className={styles.previewBox} data-testid="bc-seq-preview-box">
        <div className={styles.inlineRow}>
          <span className={styles.sectionTitle}>{t("uSeq.previewTitle")}</span>
          {plan?.ok && plan.boundText && (
            <span className={styles.previewFieldTag} data-testid="bc-seq-bound-text">
              {`${t("uSeq.bcBoundPreview")}: ${plan.boundText}`}
            </span>
          )}
        </div>

        {plan && !plan.ok && plan.error && (
          <NoticeBanner compact tone="error" message={plan.error} testId="bc-seq-error" />
        )}

        {plan?.ok && plan.preview.length > 0 && (
          <div className={styles.previewChips} data-testid="bc-seq-preview-list">
            {plan.preview.map((val, idx) => (
              <span
                key={`${String(idx)}-${val}`}
                className={styles.previewChip}
                data-testid={`bc-seq-preview-item-${String(idx)}`}
              >
                {val}
              </span>
            ))}
          </div>
        )}
      </div>
    </>
  );
}
