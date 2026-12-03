import { useEffect, useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { SequenceSpec } from "../../model/index.ts";
import { NoticeBanner } from "../../ui/index.ts";
import styles from "./DataMergeDialog.module.css";
import {
  DATA_LIMITS,
  expandSequenceValues,
  getDefaultSequenceSpec,
  getNextDefaultColumnName,
  validateDataColumnName,
} from "./mono-data-bridge.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface DataSequenceFillPanelProps {
  readonly controller: DataMergeController;
  readonly initialColIndex?: number | null;
  readonly onApplied?: () => void;
}

type QuickSeqMode = "numeric" | "octal" | "hex" | "alphabetic";
const NEW_COL_SENTINEL = "__new__";

/**
 * Batch sequence-to-column fill panel reusing `shared-mono/editor-sequence::expandSequence`
 * and `shared-mono/editor-data-ops::fillColumnWithSequence`.
 */
export function DataSequenceFillPanel({
  controller,
  initialColIndex = null,
  onApplied,
}: DataSequenceFillPanelProps) {
  const { dataset, canvasDataContext } = controller;
  const columns = dataset?.data.columns ?? [];
  const docSeq = canvasDataContext.sequence;
  const seqField = docSeq?.enabled ? docSeq.field : null;

  const [colChoice, setColChoice] = useState<string>(() => {
    if (
      columns.length > 0 &&
      initialColIndex !== null &&
      initialColIndex >= 0 &&
      initialColIndex < columns.length
    ) {
      return String(initialColIndex);
    }
    return columns.length > 0 ? "0" : NEW_COL_SENTINEL;
  });
  const [newColName, setNewColName] = useState<string>(() =>
    getNextDefaultColumnName(columns, dataset?.data.joint_fields ?? [], seqField),
  );
  const [writeMode, setWriteMode] = useState<"overwrite" | "append">("overwrite");
  const [startRow, setStartRow] = useState(1);
  const [count, setCount] = useState(() =>
    dataset?.data.rows.length ? Math.min(DATA_LIMITS.MAX_FILL_ROWS, dataset.data.rows.length) : 10,
  );
  const [ruleSource, setRuleSource] = useState<"quick" | "current">(() =>
    docSeq && (docSeq.mode === "substring" || docSeq.mode === "segments" || Boolean(docSeq.format))
      ? "current"
      : "quick",
  );
  const [seqMode, setSeqMode] = useState<QuickSeqMode>(() =>
    docSeq && ["numeric", "octal", "hex", "alphabetic"].includes(docSeq.mode)
      ? (docSeq.mode as QuickSeqMode)
      : "numeric",
  );
  const [startNum, setStartNum] = useState(() => docSeq?.start ?? 1);
  const [startText, setStartText] = useState(() =>
    docSeq?.mode === "alphabetic" ? docSeq.alpha_start || "A" : docSeq?.start_text || "1",
  );
  const [step, setStep] = useState(() => docSeq?.step ?? 1);
  const [digits, setDigits] = useState(() => docSeq?.digits ?? 3);
  const [repeat, setRepeat] = useState(() => docSeq?.repeat ?? 1);
  const [limit, setLimit] = useState(() => docSeq?.limit ?? "");
  const [prefix, setPrefix] = useState(() => docSeq?.prefix ?? "");
  const [suffix, setSuffix] = useState(() => docSeq?.suffix ?? "");
  const [submitError, setSubmitError] = useState<string | null>(null);

  useEffect(() => {
    if (columns.length === 0) {
      setColChoice(NEW_COL_SENTINEL);
    } else if (
      colChoice !== NEW_COL_SENTINEL &&
      (Number(colChoice) < 0 || Number(colChoice) >= columns.length)
    ) {
      setColChoice("0");
    }
    setNewColName(getNextDefaultColumnName(columns, dataset?.data.joint_fields ?? [], seqField));
  }, [colChoice, columns, dataset?.data.joint_fields, seqField]);

  const effectiveSequence = useMemo<SequenceSpec>(() => {
    const base = getDefaultSequenceSpec();
    if (ruleSource === "current") {
      return { ...base, ...(docSeq ?? {}), continue_offset: 0 };
    }
    const radix = seqMode === "octal" ? 8 : seqMode === "hex" ? 16 : 10;
    return {
      ...base,
      mode: seqMode,
      radix,
      start: startNum,
      start_text: startText,
      alpha_start: startText,
      step,
      digits,
      zero_fill: digits > 0,
      repeat,
      limit: limit.trim(),
      prefix,
      suffix,
      continue_offset: 0,
    };
  }, [
    digits,
    docSeq,
    limit,
    prefix,
    repeat,
    ruleSource,
    seqMode,
    startNum,
    startText,
    step,
    suffix,
  ]);

  const previewResult = useMemo(() => {
    try {
      const values = expandSequenceValues(effectiveSequence, count);
      const rawShown =
        values.length <= 4 ? values : [...values.slice(0, 3), "…", values[values.length - 1] ?? ""];
      const shown = rawShown.map((text, pos) => ({ id: `${pos}:${text}`, text }));
      return { ok: true as const, count: values.length, shown };
    } catch (err) {
      return {
        ok: false as const,
        error: err instanceof Error ? err.message : t("dataMerge.error.actionFailed"),
      };
    }
  }, [count, effectiveSequence]);

  const handleSubmit = () => {
    setSubmitError(null);
    try {
      const isNew = colChoice === NEW_COL_SENTINEL;
      let validatedNewCol: string | null = null;
      if (isNew) {
        validatedNewCol = validateDataColumnName(newColName, {
          columns,
          jointFields: dataset?.data.joint_fields ?? [],
          sequenceField: seqField,
        });
      }
      const originRow =
        writeMode === "append" ? (dataset?.data.rows.length ?? 0) : Math.max(0, startRow - 1);
      controller.applySequenceFill({
        sequence: effectiveSequence,
        count,
        columnIndex: isNew ? null : Number(colChoice),
        newColumnName: validatedNewCol,
        startRow: originRow,
        mode: writeMode,
      });
      onApplied?.();
    } catch (err) {
      setSubmitError(err instanceof Error ? err.message : t("dataMerge.error.actionFailed"));
    }
  };

  return (
    <div className={styles.panelStack} data-testid="data-seq-fill-panel">
      <div className={styles.fieldGrid}>
        <label className={styles.fieldCell}>
          <span>{t("dataMerge.fill.targetCol")}</span>
          <select
            className={styles.select}
            value={colChoice}
            data-testid="data-fill-col"
            onChange={(e) => setColChoice(e.target.value)}
          >
            {columns.map((col, idx) => (
              <option key={col} value={String(idx)}>
                {col}
              </option>
            ))}
            <option value={NEW_COL_SENTINEL}>{`+ ${t("dataMerge.fill.newColOption")}`}</option>
          </select>
        </label>

        {colChoice === NEW_COL_SENTINEL && (
          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.newColName")}</span>
            <input
              type="text"
              maxLength={200}
              className={styles.input}
              value={newColName}
              data-testid="data-fill-new-col"
              onChange={(e) => setNewColName(e.target.value)}
            />
          </label>
        )}

        <label className={styles.fieldCell}>
          <span>{t("dataMerge.fill.writeMode")}</span>
          <select
            className={styles.select}
            value={writeMode}
            data-testid="data-fill-mode"
            onChange={(e) => setWriteMode(e.target.value as "overwrite" | "append")}
          >
            <option value="overwrite">{t("dataMerge.fill.overwrite")}</option>
            <option value="append">{t("dataMerge.fill.append")}</option>
          </select>
        </label>

        {writeMode === "overwrite" && (
          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.startRow")}</span>
            <input
              type="number"
              min={1}
              max={DATA_LIMITS.MAX_ROWS}
              className={styles.input}
              value={startRow}
              data-testid="data-fill-start-row"
              onChange={(e) => setStartRow(Number(e.target.value) || 1)}
            />
          </label>
        )}

        <label className={styles.fieldCell}>
          <span>{t("dataMerge.fill.count")}</span>
          <input
            type="number"
            min={1}
            max={DATA_LIMITS.MAX_FILL_ROWS}
            className={styles.input}
            value={count}
            data-testid="data-fill-count"
            onChange={(e) => setCount(Number(e.target.value) || 1)}
          />
        </label>

        <label className={styles.fieldCell}>
          <span>{t("dataMerge.fill.source")}</span>
          <select
            className={styles.select}
            value={ruleSource}
            data-testid="data-fill-source"
            onChange={(e) => setRuleSource(e.target.value as "quick" | "current")}
          >
            <option value="quick">{t("dataMerge.fill.sourceQuick")}</option>
            <option value="current">{t("dataMerge.fill.sourceCurrent")}</option>
          </select>
        </label>
      </div>

      {ruleSource === "quick" && (
        <div className={styles.fieldGrid} data-testid="data-fill-quick-grid">
          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.seqMode")}</span>
            <select
              className={styles.select}
              value={seqMode}
              data-testid="data-fill-seq-mode"
              onChange={(e) => {
                const next = e.target.value as QuickSeqMode;
                setSeqMode(next);
                if (next === "alphabetic" && !/^[A-Za-z]+$/.test(startText.trim())) {
                  setStartText("A");
                } else if ((next === "octal" || next === "hex") && startText.trim() === "A") {
                  setStartText("1");
                }
              }}
            >
              <option value="numeric">{t("dataMerge.fill.mode.numeric")}</option>
              <option value="octal">{t("dataMerge.fill.mode.octal")}</option>
              <option value="hex">{t("dataMerge.fill.mode.hex")}</option>
              <option value="alphabetic">{t("dataMerge.fill.mode.alphabetic")}</option>
            </select>
          </label>

          {seqMode === "numeric" ? (
            <label className={styles.fieldCell}>
              <span>{t("dataMerge.fill.start")}</span>
              <input
                type="number"
                className={styles.input}
                value={startNum}
                data-testid="data-fill-start-num"
                onChange={(e) => setStartNum(Number(e.target.value))}
              />
            </label>
          ) : (
            <label className={styles.fieldCell}>
              <span>{t("dataMerge.fill.start")}</span>
              <input
                type="text"
                maxLength={32}
                className={styles.input}
                value={startText}
                data-testid="data-fill-start-text"
                onChange={(e) => setStartText(e.target.value)}
              />
            </label>
          )}

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.step")}</span>
            <input
              type="number"
              className={styles.input}
              value={step}
              data-testid="data-fill-step"
              onChange={(e) => setStep(Number(e.target.value))}
            />
          </label>

          {seqMode !== "alphabetic" && (
            <label className={styles.fieldCell}>
              <span>{t("dataMerge.fill.digits")}</span>
              <input
                type="number"
                min={0}
                max={16}
                className={styles.input}
                value={digits}
                data-testid="data-fill-digits"
                onChange={(e) => setDigits(Number(e.target.value))}
              />
            </label>
          )}

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.repeat")}</span>
            <input
              type="number"
              min={1}
              max={10000}
              className={styles.input}
              value={repeat}
              data-testid="data-fill-repeat"
              onChange={(e) => setRepeat(Number(e.target.value))}
            />
          </label>

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.limit")}</span>
            <input
              type="text"
              maxLength={32}
              placeholder={t("dataMerge.fill.limitPlaceholder")}
              className={styles.input}
              value={limit}
              data-testid="data-fill-limit"
              onChange={(e) => setLimit(e.target.value)}
            />
          </label>

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.prefix")}</span>
            <input
              type="text"
              maxLength={50}
              className={styles.input}
              value={prefix}
              data-testid="data-fill-prefix"
              onChange={(e) => setPrefix(e.target.value)}
            />
          </label>

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.fill.suffix")}</span>
            <input
              type="text"
              maxLength={50}
              className={styles.input}
              value={suffix}
              data-testid="data-fill-suffix"
              onChange={(e) => setSuffix(e.target.value)}
            />
          </label>
        </div>
      )}

      {previewResult.ok ? (
        <div className={styles.previewRow} data-testid="data-fill-preview">
          <span>{t("dataMerge.fill.preview", { count: previewResult.count })}</span>
          <div className={styles.previewChips}>
            {previewResult.shown.map((item) =>
              item.text === "…" ? (
                <span key={item.id}>…</span>
              ) : (
                <code key={item.id} className={styles.previewCode}>
                  {item.text.replaceAll("\n", "↵")}
                </code>
              ),
            )}
          </div>
        </div>
      ) : (
        <NoticeBanner compact tone="error" message={previewResult.error} testId="data-fill-error" />
      )}

      {submitError && <NoticeBanner compact tone="error" message={submitError} />}

      <div className={styles.formFooter}>
        <button
          type="button"
          className={styles.primaryBtn}
          disabled={!previewResult.ok}
          data-testid="data-fill-submit"
          onClick={handleSubmit}
        >
          {t("dataMerge.fill.submit")}
        </button>
      </div>
    </div>
  );
}
