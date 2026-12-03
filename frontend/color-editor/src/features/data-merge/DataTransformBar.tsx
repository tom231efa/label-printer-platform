import { useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import { NoticeBanner } from "../../ui/index.ts";
import styles from "./DataMergeDialog.module.css";
import type { DataTransformOperation } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface DataTransformBarProps {
  readonly controller: DataMergeController;
}

const TRANSFORM_OPS: readonly DataTransformOperation[] = [
  "date",
  "pad",
  "affix",
  "replace",
  "upper",
  "lower",
];

/**
 * Collapsible batch column transform section matching `web/editor-data-ui.js::mountTransformPanel`
 * (extract date, left-pad, affix, replace, upper, lower on current filtered rows with 5-row preview).
 */
export function DataTransformBar({ controller }: DataTransformBarProps) {
  const columns = controller.dataset?.data.columns ?? [];
  const [column, setColumn] = useState("");
  const [operation, setOperation] = useState<DataTransformOperation>("date");
  const [first, setFirst] = useState("");
  const [second, setSecond] = useState("");

  const activeColumn = columns.includes(column) ? column : "";
  const showFirst = operation === "pad" || operation === "affix" || operation === "replace";
  const showSecond = operation === "affix" || operation === "replace";
  const firstLabel =
    operation === "pad"
      ? t("dataMerge.transform.digits")
      : operation === "replace"
        ? t("dataMerge.transform.find")
        : t("dataMerge.transform.prefix");
  const secondLabel =
    operation === "replace"
      ? t("dataMerge.transform.replaceWith")
      : t("dataMerge.transform.suffix");

  const previewOutcome = useMemo(() => {
    if (!activeColumn) return { ok: true as const, preview: null };
    try {
      const res = controller.previewTransform(activeColumn, operation, first, second);
      return { ok: true as const, preview: res };
    } catch (err) {
      const code = err instanceof Error ? err.message : "";
      const msg =
        code === "INVALID_PAD_WIDTH"
          ? t("dataMerge.error.invalidPad")
          : code === "FIND_REQUIRED"
            ? t("dataMerge.error.findRequired")
            : code || t("dataMerge.error.actionFailed");
      return { ok: false as const, error: msg };
    }
  }, [activeColumn, controller, first, operation, second]);

  if (columns.length === 0) return null;

  return (
    <details className={styles.foldBox} data-testid="data-transform-fold">
      <summary className={styles.foldSummary}>{t("dataMerge.transform.title")}</summary>
      <div className={styles.foldBody}>
        <div className={styles.inlineRow}>
          <label className={styles.compactLabel}>
            <span>{t("dataMerge.transform.column")}</span>
            <select
              className={styles.select}
              value={activeColumn}
              data-testid="data-transform-col"
              onChange={(e) => setColumn(e.target.value)}
            >
              <option value="">{t("dataMerge.transform.choose")}</option>
              {columns.map((col) => (
                <option key={col} value={col}>
                  {col}
                </option>
              ))}
            </select>
          </label>

          <label className={styles.compactLabel}>
            <span>{t("dataMerge.transform.op")}</span>
            <select
              className={styles.select}
              value={operation}
              data-testid="data-transform-op"
              onChange={(e) => setOperation(e.target.value as DataTransformOperation)}
            >
              {TRANSFORM_OPS.map((op) => (
                <option key={op} value={op}>
                  {t(`dataMerge.transform.op.${op}`)}
                </option>
              ))}
            </select>
          </label>

          {showFirst && (
            <label className={styles.compactLabel}>
              <span>{firstLabel}</span>
              <input
                type="text"
                className={styles.input}
                value={first}
                data-testid="data-transform-first"
                onChange={(e) => setFirst(e.target.value)}
              />
            </label>
          )}

          {showSecond && (
            <label className={styles.compactLabel}>
              <span>{secondLabel}</span>
              <input
                type="text"
                className={styles.input}
                value={second}
                data-testid="data-transform-second"
                onChange={(e) => setSecond(e.target.value)}
              />
            </label>
          )}

          <button
            type="button"
            className={styles.primaryBtn}
            disabled={
              !previewOutcome.ok ||
              !previewOutcome.preview ||
              previewOutcome.preview.changes.length === 0
            }
            data-testid="data-transform-apply"
            onClick={() => {
              if (previewOutcome.ok && previewOutcome.preview) {
                controller.applyTransform(previewOutcome.preview);
              }
            }}
          >
            {t("dataMerge.transform.apply")}
          </button>
        </div>

        {!previewOutcome.ok ? (
          <NoticeBanner compact tone="error" message={previewOutcome.error} />
        ) : previewOutcome.preview ? (
          <div className={styles.transformPreview} data-testid="data-transform-preview">
            <div className={styles.mutedText}>
              {t("dataMerge.transform.previewCount", {
                count: previewOutcome.preview.changes.length,
              })}
              {previewOutcome.preview.failedCount > 0
                ? ` · ${t("dataMerge.transform.previewSkip", { count: previewOutcome.preview.failedCount })}`
                : ""}
            </div>
            {previewOutcome.preview.changes.length > 0 && (
              <table className={styles.miniTable}>
                <tbody>
                  {previewOutcome.preview.changes.slice(0, 5).map((item) => (
                    <tr key={item.index}>
                      <td>{item.before}</td>
                      <td>{`→ ${item.after}`}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        ) : null}
      </div>
    </details>
  );
}
