import { useMemo, useRef, useState } from "react";
import { t } from "../../../i18n/index.ts";
import type {
  SequenceSpec,
  UnifiedBarcodeOptionKey,
  UnifiedBarcodePartialSequence,
} from "../../../model/index.ts";
import {
  applyBarcodePartialSequence,
  barcodeSequencePreviewSummary,
  inspectBarcodeNumberSelection,
} from "../../../shared-mono/editor-barcode-sequence.ts";
import { selectionFromOffsets } from "../../../shared-mono/editor-sequence.ts";
import type { MonoSequence } from "../../../shared-mono/index.ts";
import { NumberField, ToggleSwitch } from "../../../ui/index.ts";
import {
  CoreIcon,
  type CoreLengthUnit,
  displayLength,
  InspectorInfoPopover,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  coreInspectorStyles as styles,
} from "../core/index.ts";
import {
  type BarcodeFieldValues,
  computeOptionChangeValues,
  computeSizeModeSwitchValues,
  computeSymbologySwitchValues,
  formatBarcodeMetricsLabel,
  groupBarcodeCatalog,
  resolveBarcodeInspectorMeta,
} from "./barcode-helpers.ts";
import type { BarcodeCatalogItem, BarcodeCatalogOption } from "./extended-types.ts";
import { OptionalIntField } from "./OptionalIntField.tsx";

export interface BarcodeFieldsFormProps {
  readonly values: BarcodeFieldValues;
  readonly dpi: number;
  readonly unit?: CoreLengthUnit;
  readonly barcodeTypes: readonly BarcodeCatalogItem[];
  readonly sequence?: SequenceSpec | null;
  readonly partialSequence?: UnifiedBarcodePartialSequence | null;
  readonly fields?: readonly string[];
  readonly disabled?: boolean;
  readonly contentDisabled?: boolean;
  readonly testIdPrefix?: string;
  readonly onChangeValues: (next: BarcodeFieldValues) => void;
  readonly onApplyPartialSequence?: (result: {
    readonly boundText: string;
    readonly sequencePatch: Partial<SequenceSpec>;
    readonly partialSequence: UnifiedBarcodePartialSequence;
  }) => void;
  readonly onClearPartialSequence?: () => void;
  readonly onOpenPartialSequenceDialog?: (selection?: {
    readonly start: number;
    readonly end: number;
  }) => void;
  readonly onError?: (message: string) => void;
}

/**
 * Shared dynamic barcode form driven by `/api/barcodes` metadata.
 * Reused by both `UnifiedBarcodeInspector` and table-cell barcode editing.
 */
export function BarcodeFieldsForm({
  values,
  dpi,
  unit = "mm",
  barcodeTypes,
  sequence = null,
  partialSequence = null,
  fields = [],
  disabled = false,
  contentDisabled = false,
  testIdPrefix = "ext-barcode",
  onChangeValues,
  onApplyPartialSequence,
  onClearPartialSequence,
  onOpenPartialSequenceDialog,
  onError,
}: BarcodeFieldsFormProps) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const [selectionRange, setSelectionRange] = useState<{ start: number; end: number } | null>(null);

  const groups = useMemo(
    () => groupBarcodeCatalog(barcodeTypes, values.symbology),
    [barcodeTypes, values.symbology],
  );
  const meta = useMemo(
    () => resolveBarcodeInspectorMeta(values, barcodeTypes),
    [values, barcodeTypes],
  );
  const metricsText = useMemo(
    () => formatBarcodeMetricsLabel(values, dpi, barcodeTypes, unit),
    [values, dpi, barcodeTypes, unit],
  );
  const seqPreview = useMemo(() => {
    if (!sequence) return "";
    return barcodeSequencePreviewSummary(values.content, sequence as unknown as MonoSequence);
  }, [values.content, sequence]);

  const digitCheck = useMemo(() => {
    if (!selectionRange) return { valid: false };
    return inspectBarcodeNumberSelection(values.content, selectionRange.start, selectionRange.end);
  }, [values.content, selectionRange]);

  const syncSelection = () => {
    const el = textareaRef.current;
    if (!el) return;
    const start = el.selectionStart ?? 0;
    const end = el.selectionEnd ?? 0;
    setSelectionRange(end > start ? { start, end } : null);
  };

  const handlePartialSequenceClick = () => {
    if (contentDisabled) return;
    const sel = selectionRange;
    if (onOpenPartialSequenceDialog && (!sel || !digitCheck.valid)) {
      onOpenPartialSequenceDialog(sel ?? undefined);
      return;
    }
    if (sel && digitCheck.valid) {
      if (onApplyPartialSequence) {
        try {
          const applied = applyBarcodePartialSequence({
            text: values.content,
            selectionStart: sel.start,
            selectionEnd: sel.end,
            currentSequence: (sequence as unknown as MonoSequence | null) ?? null,
            existingFields: [...fields],
          });
          // The stored range counts Unicode code points, not UTF-16 units.
          const range = selectionFromOffsets(values.content, sel.start, sel.end);
          onApplyPartialSequence({
            boundText: applied.boundText,
            sequencePatch: applied.sequence as unknown as Partial<SequenceSpec>,
            partialSequence: {
              enabled: true,
              start: range.substring_start,
              length: range.substring_length,
              field: applied.field,
            },
          });
          setSelectionRange(null);
          return;
        } catch (err) {
          onError?.(err instanceof Error ? err.message : t("inspector.ext.error.barcodeInvalid"));
          return;
        }
      }
      onOpenPartialSequenceDialog?.(sel);
      return;
    }
    onError?.(t("inspector.barcode.partialSeqSelectDigits"));
  };

  const insertPlaceholder = (fieldName: string) => {
    if (!fieldName || contentDisabled) return;
    const token = `{{${fieldName}}}`;
    const el = textareaRef.current;
    const start = el?.selectionStart ?? values.content.length;
    const end = el?.selectionEnd ?? values.content.length;
    const nextContent = `${values.content.slice(0, start)}${token}${values.content.slice(end)}`;
    onChangeValues({ ...values, content: nextContent });
  };

  const renderDynamicOption = (opt: BarcodeCatalogOption) => {
    const key = opt.key as UnifiedBarcodeOptionKey;
    const current = values.options[key] !== undefined ? values.options[key] : opt.default;
    const optTestId = `${testIdPrefix}-opt-${opt.key}`;

    if (opt.kind === "boolean") {
      return (
        <ToggleSwitch
          key={opt.key}
          label={opt.label}
          checked={Boolean(current)}
          tooltip={opt.tip}
          disabled={disabled}
          testId={optTestId}
          onChange={(checked) => {
            onChangeValues(computeOptionChangeValues(values, opt, checked, dpi, barcodeTypes));
          }}
        />
      );
    }

    if (opt.kind === "select") {
      const choices = opt.choices ?? [];
      const rawStr = current === undefined || current === null ? "" : String(current);
      const matchedChoice =
        choices.find((c) => String(c.value) === rawStr) ??
        (rawStr !== "" && Number.isFinite(Number(rawStr))
          ? choices.find((c) => String(c.value) !== "" && Number(c.value) === Number(rawStr))
          : undefined);
      const stringVal = matchedChoice ? String(matchedChoice.value) : rawStr;
      return (
        <div key={opt.key} className={styles.field} title={opt.tip}>
          <span className={styles.fieldLabel}>{opt.label}</span>
          <select
            className={styles.select}
            aria-label={opt.label}
            data-testid={optTestId}
            value={stringVal}
            disabled={disabled}
            onChange={(e) => {
              onChangeValues(
                computeOptionChangeValues(values, opt, e.target.value, dpi, barcodeTypes),
              );
            }}
          >
            {choices.map((choice) => (
              <option key={String(choice.value)} value={String(choice.value)}>
                {choice.label}
              </option>
            ))}
          </select>
        </div>
      );
    }

    if (opt.kind === "optional_number") {
      const numVal =
        values.options[key] !== undefined && Number.isFinite(Number(values.options[key]))
          ? Number(values.options[key])
          : undefined;
      return (
        <OptionalIntField
          key={opt.key}
          label={opt.label}
          value={numVal}
          min={opt.min}
          max={opt.max}
          placeholder={opt.placeholder}
          tooltip={opt.tip}
          disabled={disabled}
          testId={optTestId}
          onCommit={(nextVal) => {
            onChangeValues(computeOptionChangeValues(values, opt, nextVal, dpi, barcodeTypes));
          }}
        />
      );
    }

    if (opt.kind === "number") {
      const numVal = Number.isFinite(Number(current)) ? Number(current) : (opt.min ?? 0);
      return (
        <NumberField
          key={opt.key}
          label={opt.label}
          value={numVal}
          min={opt.min}
          max={opt.max}
          step={opt.step ?? 1}
          decimals={opt.step && !Number.isInteger(opt.step) ? 2 : 0}
          disabled={disabled}
          testId={optTestId}
          onCommit={(nextVal) => {
            onChangeValues(computeOptionChangeValues(values, opt, nextVal, dpi, barcodeTypes));
          }}
        />
      );
    }

    return (
      <div key={opt.key} className={styles.field} title={opt.tip}>
        <span className={styles.fieldLabel}>{opt.label}</span>
        <input
          type="text"
          className={styles.input}
          aria-label={opt.label}
          data-testid={optTestId}
          maxLength={16}
          placeholder={opt.placeholder}
          value={String(current ?? "")}
          disabled={disabled}
          onChange={(e) => {
            onChangeValues(
              computeOptionChangeValues(values, opt, e.target.value, dpi, barcodeTypes),
            );
          }}
        />
      </div>
    );
  };

  const booleanOptions = meta.visibleOptions.filter((opt) => opt.kind === "boolean");
  const valueOptions = meta.visibleOptions.filter((opt) => opt.kind !== "boolean");
  const [narrowMin, narrowMax] = meta.narrowRange;
  const heightMin = meta.heightRange?.[0] ?? 1;
  const heightMax = meta.heightRange?.[1] ?? 1000;

  const specHintText = [meta.spec?.input_syntax, meta.spec?.validation_note]
    .filter(Boolean)
    .join(" · ");

  return (
    <>
      <div className={styles.field}>
        <div className={styles.labelWithInfo}>
          <span className={styles.fieldLabel}>{t("inspector.barcode.symbology")}</span>
          {specHintText && (
            <InspectorInfoPopover
              label={t("inspector.barcode.specInfoTip")}
              content={specHintText}
              triggerTestId={`${testIdPrefix}-spec-info`}
              popoverTestId={`${testIdPrefix}-spec-hint`}
            />
          )}
        </div>
        <select
          className={styles.select}
          aria-label={t("inspector.barcode.symbology")}
          data-testid={`${testIdPrefix}-symbology`}
          value={values.symbology}
          disabled={disabled}
          onChange={(e) => {
            onChangeValues(computeSymbologySwitchValues(values, e.target.value, barcodeTypes));
          }}
        >
          {groups.map((grp) => (
            <optgroup key={grp.group} label={grp.label}>
              {grp.items.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.name}
                </option>
              ))}
            </optgroup>
          ))}
        </select>
      </div>

      <div className={styles.field}>
        <div className={styles.row}>
          <span className={styles.fieldLabel}>{t("inspector.barcode.content")}</span>
          <div className={styles.btnRow}>
            {fields.length > 0 && (
              <select
                className={styles.select}
                style={{ width: "auto", minHeight: 24, padding: "1px 6px", fontSize: 11 }}
                aria-label={t("inspector.barcode.insertField")}
                data-testid={`${testIdPrefix}-insert-field`}
                value=""
                disabled={contentDisabled}
                onChange={(e) => {
                  if (e.target.value) insertPlaceholder(e.target.value);
                }}
              >
                <option value="">{t("inspector.barcode.insertField")}</option>
                {fields.map((fieldName) => (
                  <option key={fieldName} value={fieldName}>
                    {fieldName}
                  </option>
                ))}
              </select>
            )}
            <button
              type="button"
              className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
              data-testid={`${testIdPrefix}-partial-seq-btn`}
              title={t("inspector.barcode.partialSeqTip")}
              disabled={contentDisabled || (!digitCheck.valid && !onOpenPartialSequenceDialog)}
              onMouseDown={(e) => e.preventDefault()}
              onClick={handlePartialSequenceClick}
            >
              <CoreIcon name="barcodeSeq" size={13} />
              <span>{t("inspector.barcode.partialSeq")}</span>
            </button>
          </div>
        </div>
        <textarea
          ref={textareaRef}
          className={styles.textarea}
          rows={2}
          aria-label={t("inspector.barcode.content")}
          data-testid={`${testIdPrefix}-content`}
          placeholder={t("inspector.barcode.contentPlaceholder")}
          value={values.content}
          disabled={contentDisabled}
          onChange={(e) => onChangeValues({ ...values, content: e.target.value })}
          onSelect={syncSelection}
          onKeyUp={syncSelection}
          onMouseUp={syncSelection}
        />
        {seqPreview && (
          <p className={styles.hintText} data-testid={`${testIdPrefix}-seq-preview`}>
            {seqPreview}
          </p>
        )}
        {partialSequence?.enabled && (
          <div className={styles.row} data-testid={`${testIdPrefix}-partial-seq-active`}>
            <span className={styles.hintText}>
              {t("inspector.barcode.partialSeqRange", {
                start: partialSequence.start + 1,
                length: partialSequence.length,
              })}
            </span>
            {onClearPartialSequence && (
              <button
                type="button"
                className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
                data-testid={`${testIdPrefix}-partial-seq-clear`}
                disabled={contentDisabled}
                onClick={onClearPartialSequence}
              >
                {t("inspector.barcode.partialSeqClear")}
              </button>
            )}
          </div>
        )}
      </div>

      <div className={styles.field}>
        <div className={styles.labelWithInfo}>
          <span className={styles.fieldLabel}>{t("inspector.barcode.sizeMode")}</span>
          <InspectorInfoPopover
            label={t("inspector.barcode.metricsInfoTip")}
            content={metricsText}
            triggerTestId={`${testIdPrefix}-metrics-info`}
            popoverTestId={`${testIdPrefix}-metrics`}
          />
        </div>
        <fieldset className={styles.segGroup} aria-label={t("inspector.barcode.sizeMode")}>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={values.size_mode === "px"}
            disabled={disabled}
            data-testid={`${testIdPrefix}-size-mode-px`}
            onClick={() => {
              onChangeValues(computeSizeModeSwitchValues(values, "px", dpi, barcodeTypes));
            }}
          >
            {t("inspector.barcode.sizeModePx")}
          </button>
          <button
            type="button"
            className={styles.segBtn}
            aria-pressed={values.size_mode === "mm"}
            disabled={disabled}
            data-testid={`${testIdPrefix}-size-mode-mm`}
            onClick={() => {
              onChangeValues(computeSizeModeSwitchValues(values, "mm", dpi, barcodeTypes));
            }}
          >
            {unit === "in" ? t("uInsp.barcode.sizeIn") : t("inspector.barcode.sizeModeMm")}
          </button>
        </fieldset>
      </div>

      {values.size_mode === "mm" ? (
        <div className={styles.grid2}>
          <NumberField
            label={t("inspector.barcode.narrowBarMm")}
            value={displayLength(values.narrow_bar_mm ?? Math.max(0.25, narrowMin), unit)}
            min={displayLength(narrowMin, unit)}
            max={displayLength(narrowMax, unit)}
            step={unit === "in" ? 0.002 : 0.05}
            decimals={lengthDecimals(unit)}
            unit={t(`uInsp.unit.${unit}`)}
            disabled={disabled}
            testId={`${testIdPrefix}-narrow-mm`}
            onCommit={(v) =>
              onChangeValues({
                ...values,
                narrow_bar_mm: Math.max(
                  narrowMin,
                  Math.min(narrowMax, parseDisplayLengthToMm(v, unit)),
                ),
              })
            }
          />
          {meta.supportsBarHeight && (
            <NumberField
              label={t("inspector.barcode.barHeightMm")}
              value={displayLength(values.bar_height_mm ?? 10, unit)}
              min={displayLength(heightMin, unit)}
              max={displayLength(heightMax, unit)}
              step={lengthStep(unit)}
              decimals={lengthDecimals(unit)}
              unit={t(`uInsp.unit.${unit}`)}
              disabled={disabled}
              testId={`${testIdPrefix}-height-mm`}
              onCommit={(v) =>
                onChangeValues({
                  ...values,
                  bar_height_mm: Math.max(
                    heightMin,
                    Math.min(heightMax, parseDisplayLengthToMm(v, unit)),
                  ),
                })
              }
            />
          )}
        </div>
      ) : (
        <div className={styles.grid2}>
          <NumberField
            label={t("inspector.barcode.scale")}
            value={values.scale}
            min={1}
            max={8}
            step={1}
            decimals={0}
            disabled={disabled}
            testId={`${testIdPrefix}-scale`}
            onCommit={(scale) => onChangeValues({ ...values, scale: Math.trunc(scale) })}
          />
          {meta.supportsBarHeight && (
            <NumberField
              label={t("inspector.barcode.barHeightDots")}
              value={values.bar_height}
              min={8}
              max={1000}
              step={1}
              decimals={0}
              disabled={disabled}
              testId={`${testIdPrefix}-bar-height`}
              onCommit={(bar_height) =>
                onChangeValues({ ...values, bar_height: Math.trunc(bar_height) })
              }
            />
          )}
        </div>
      )}

      {meta.supportsIncludeText && (
        <ToggleSwitch
          label={t("inspector.barcode.includeText")}
          checked={values.include_text}
          disabled={disabled}
          testId={`${testIdPrefix}-include-text`}
          onChange={(include_text) => onChangeValues({ ...values, include_text })}
        />
      )}

      {booleanOptions.map(renderDynamicOption)}

      {valueOptions.length > 0 && (
        <div className={styles.grid2} data-testid={`${testIdPrefix}-dynamic-options`}>
          {valueOptions.map(renderDynamicOption)}
        </div>
      )}
    </>
  );
}
