import { useState } from "react";
import { t } from "../../i18n/index.ts";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import { DATA_LIMITS } from "./mono-data-bridge.ts";
import type {
  DataImportDelimiter,
  DataImportEncoding,
  DataImportMismatchPolicy,
  DataImportMode,
} from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface DataNewDatasetFormProps {
  readonly controller: DataMergeController;
  readonly onClose: () => void;
  readonly onCreated: () => void;
}

export function DataNewDatasetForm({ controller, onClose, onCreated }: DataNewDatasetFormProps) {
  const [name, setName] = useState(() => t("dataMerge.ds.defaultName"));
  const [cols, setCols] = useState(3);
  const [rows, setRows] = useState(5);
  const [headers, setHeaders] = useState("");

  const handleSubmit = async () => {
    const rawHeaders = headers.trim();
    const parsedCols = rawHeaders
      ? rawHeaders
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter((s) => s.length > 0)
      : null;
    const ok = await controller.createEmptyDataset({
      name,
      columns: parsedCols,
      columnCount: cols,
      rowCount: rows,
    });
    if (ok) {
      onCreated();
      onClose();
    }
  };

  return (
    <section className={styles.subCard} data-testid="data-new-dataset-form">
      <div className={styles.sectionHead}>
        <span className={styles.sectionTitle}>{t("dataMerge.newForm.title")}</span>
        <button
          type="button"
          className={styles.iconBtn}
          aria-label={t("dataMerge.close")}
          onClick={onClose}
        >
          <DataMergeIcon name="close" size={13} />
        </button>
      </div>
      <div className={styles.fieldGrid}>
        <label className={styles.fieldCell}>
          <span>{t("dataMerge.newForm.name")}</span>
          <input
            type="text"
            maxLength={100}
            className={styles.input}
            value={name}
            data-testid="data-new-name"
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        <label className={styles.fieldCell}>
          <span>{t("dataMerge.newForm.cols")}</span>
          <input
            type="number"
            min={1}
            max={DATA_LIMITS.MAX_COLS}
            className={styles.input}
            value={cols}
            data-testid="data-new-cols"
            onChange={(e) => setCols(Number(e.target.value) || 1)}
          />
        </label>
        <label className={styles.fieldCell}>
          <span>{t("dataMerge.newForm.rows")}</span>
          <input
            type="number"
            min={0}
            max={DATA_LIMITS.MAX_ROWS}
            className={styles.input}
            value={rows}
            data-testid="data-new-rows"
            onChange={(e) => setRows(Math.max(0, Number(e.target.value) || 0))}
          />
        </label>
        <label className={styles.fieldCell}>
          <span>{t("dataMerge.newForm.headers")}</span>
          <input
            type="text"
            maxLength={1000}
            placeholder={t("dataMerge.newForm.headersHint")}
            className={styles.input}
            value={headers}
            data-testid="data-new-headers"
            onChange={(e) => setHeaders(e.target.value)}
          />
        </label>
      </div>
      <div className={styles.formFooter}>
        <button type="button" className={styles.btn} onClick={onClose}>
          {t("dataMerge.confirm.cancel")}
        </button>
        <button
          type="button"
          className={styles.primaryBtn}
          data-testid="data-new-submit"
          onClick={() => void handleSubmit()}
        >
          {t("dataMerge.newForm.create")}
        </button>
      </div>
    </section>
  );
}

export interface DataImportOptionsBarProps {
  readonly controller: DataMergeController;
}

/**
 * Collapsible re-parse options bar shown after uploading a file
 * (replace/append mode, mismatch policy, sheet selector, header row, encoding, delimiter).
 */
export function DataImportOptionsBar({ controller }: DataImportOptionsBarProps) {
  const { uploadSession, importOptions } = controller;
  if (!uploadSession) return null;

  return (
    <details className={styles.foldBox} open data-testid="data-import-options">
      <summary className={styles.foldSummary}>
        {`${t("dataMerge.import.title")} · ${uploadSession.filename}`}
      </summary>
      <div className={styles.foldBody}>
        <div className={styles.fieldGrid}>
          <label className={styles.fieldCell}>
            <span>{t("dataMerge.import.mode")}</span>
            <select
              className={styles.select}
              value={importOptions.mode}
              data-testid="data-import-opt-mode"
              onChange={(e) =>
                void controller.updateImportOptions({
                  mode: e.target.value as DataImportMode,
                })
              }
            >
              <option value="replace">{t("dataMerge.ds.importReplace")}</option>
              <option value="append">{t("dataMerge.ds.importAppend")}</option>
            </select>
          </label>

          {importOptions.mode === "append" && (
            <label className={styles.fieldCell}>
              <span>{t("dataMerge.import.mismatch")}</span>
              <select
                className={styles.select}
                value={importOptions.mismatch}
                data-testid="data-import-opt-mismatch"
                onChange={(e) =>
                  void controller.updateImportOptions({
                    mismatch: e.target.value as DataImportMismatchPolicy,
                  })
                }
              >
                <option value="union">{t("dataMerge.import.mismatch.union")}</option>
                <option value="existing_only">
                  {t("dataMerge.import.mismatch.existing_only")}
                </option>
                <option value="strict">{t("dataMerge.import.mismatch.strict")}</option>
              </select>
            </label>
          )}

          {uploadSession.isSheetFile && (
            <label className={styles.fieldCell}>
              <span>{t("dataMerge.import.sheet")}</span>
              <select
                className={styles.select}
                value={importOptions.sheet}
                data-testid="data-import-opt-sheet"
                onChange={(e) => void controller.updateImportOptions({ sheet: e.target.value })}
              >
                {uploadSession.sheets.length > 0 ? (
                  uploadSession.sheets.map((name) => (
                    <option key={name} value={name}>
                      {name}
                    </option>
                  ))
                ) : (
                  <option value="">{t("dataMerge.import.firstSheet")}</option>
                )}
              </select>
            </label>
          )}

          <label className={styles.fieldCell}>
            <span>{t("dataMerge.import.headerRow")}</span>
            <input
              type="number"
              min={1}
              max={100000}
              className={styles.input}
              value={importOptions.headerRow}
              data-testid="data-import-opt-header-row"
              onChange={(e) =>
                void controller.updateImportOptions({
                  headerRow: Math.max(1, Number(e.target.value) || 1),
                })
              }
            />
          </label>

          {!uploadSession.isSheetFile && (
            <>
              <label className={styles.fieldCell}>
                <span>{t("dataMerge.import.encoding")}</span>
                <select
                  className={styles.select}
                  value={importOptions.encoding}
                  data-testid="data-import-opt-encoding"
                  onChange={(e) =>
                    void controller.updateImportOptions({
                      encoding: e.target.value as DataImportEncoding,
                    })
                  }
                >
                  <option value="utf-8">{t("dataMerge.import.enc.utf8")}</option>
                  <option value="gb18030">{t("dataMerge.import.enc.gb18030")}</option>
                  <option value="utf-16le">{t("dataMerge.import.enc.utf16le")}</option>
                  <option value="shift_jis">{t("dataMerge.import.enc.shiftJis")}</option>
                  <option value="auto">{t("dataMerge.import.enc.auto")}</option>
                </select>
              </label>
              <label className={styles.fieldCell}>
                <span>{t("dataMerge.import.delimiter")}</span>
                <select
                  className={styles.select}
                  value={importOptions.delimiter}
                  data-testid="data-import-opt-delimiter"
                  onChange={(e) =>
                    void controller.updateImportOptions({
                      delimiter: e.target.value as DataImportDelimiter,
                    })
                  }
                >
                  <option value="">{t("dataMerge.import.delim.auto")}</option>
                  <option value=",">{t("dataMerge.import.delim.comma")}</option>
                  <option value=";">{t("dataMerge.import.delim.semicolon")}</option>
                  <option value="tab">{t("dataMerge.import.delim.tab")}</option>
                  <option value="|">{t("dataMerge.import.delim.pipe")}</option>
                </select>
              </label>
            </>
          )}
        </div>
      </div>
    </details>
  );
}
