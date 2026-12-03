import {
  type ChangeEvent,
  type MouseEvent as ReactMouseEvent,
  useEffect,
  useRef,
  useState,
} from "react";
import { t } from "../../i18n/index.ts";
import { Checkbox, PopoverMenu, popoverMenuStyles } from "../../ui/index.ts";
import sheetStyles from "./DataDatasetSheet.module.css";
import { DataDatasetToolbar, SavedDatasetsMenu } from "./DataDatasetToolbar.tsx";
import { DataImportOptionsBar, DataNewDatasetForm } from "./DataImportOptionsBar.tsx";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import { DataTransformBar } from "./DataTransformBar.tsx";
import type { DataImportMode } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

const PAGE_SIZE = 20;

export interface DataDatasetPanelProps {
  readonly controller: DataMergeController;
  readonly onOpenFillForCol: (colIndex: number) => void;
}

/**
 * Full dataset management panel inside `DataMergeDialog`:
 * toolbar, new-dataset/rename forms, import re-parse options,
 * metadata bar, paginated editable table, and batch column transforms.
 */
export function DataDatasetPanel({ controller, onOpenFillForCol }: DataDatasetPanelProps) {
  const { dataset, dirty, dataView, selectedSourceRows } = controller;

  const columns = dataset?.data.columns ?? [];
  const jointFields = dataset?.data.joint_fields ?? [];
  const rows = dataView.visibleRows;
  const hasData = Boolean(dataset && columns.length > 0);

  const [page, setPage] = useState(0);
  const [activeCol, setActiveCol] = useState<number>(0);
  const [selectionAnchor, setSelectionAnchor] = useState<number | null>(null);
  const [pendingImportMode, setPendingImportMode] = useState<DataImportMode>("replace");
  const [newFormOpen, setNewFormOpen] = useState(false);
  const [renameTarget, setRenameTarget] = useState<number | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const pinnedFirstCellRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (controller.pinnedSourceRow === null) return;
    const pinnedVisibleIdx = rows.findIndex((r) => r.sourceIndex === controller.pinnedSourceRow);
    if (pinnedVisibleIdx >= 0) {
      const targetPage = Math.floor(pinnedVisibleIdx / PAGE_SIZE);
      if (targetPage !== page) setPage(targetPage);
    }
    pinnedFirstCellRef.current?.focus();
  }, [controller.pinnedSourceRow, page, rows]);

  const totalPages = Math.max(1, Math.ceil(rows.length / PAGE_SIZE));
  const clampedPage = Math.min(page, totalPages - 1);
  const pageSlice = rows.slice(clampedPage * PAGE_SIZE, (clampedPage + 1) * PAGE_SIZE);

  const allMarkedVisible = rows.length > 0 && dataView.markedVisibleCount === rows.length;
  const someMarkedVisible =
    dataView.markedVisibleCount > 0 && dataView.markedVisibleCount < rows.length;

  const startFilePick = (mode: DataImportMode) => {
    setPendingImportMode(mode);
    if (fileInputRef.current) {
      fileInputRef.current.value = "";
      fileInputRef.current.click();
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    void controller.importFile(file, pendingImportMode);
  };

  const openRenameForm = (colIdx: number) => {
    const name = columns[colIdx];
    if (name === undefined) return;
    setRenameTarget(colIdx);
    setRenameDraft(name);
  };

  const submitRename = () => {
    if (renameTarget === null) return;
    controller.renameColumn(renameTarget, renameDraft);
    setRenameTarget(null);
  };

  const handleRowSelect = (sourceIndex: number, e: ReactMouseEvent<HTMLButtonElement>) => {
    if (e.shiftKey && selectionAnchor !== null) {
      const a = rows.findIndex((r) => r.sourceIndex === selectionAnchor);
      const b = rows.findIndex((r) => r.sourceIndex === sourceIndex);
      if (a >= 0 && b >= 0) {
        const [from, to] = a < b ? [a, b] : [b, a];
        controller.setSelectedSourceRows(
          new Set(rows.slice(from, to + 1).map((r) => r.sourceIndex)),
        );
      }
    } else if (e.ctrlKey || e.metaKey) {
      const next = new Set(selectedSourceRows);
      if (next.has(sourceIndex)) next.delete(sourceIndex);
      else next.add(sourceIndex);
      controller.setSelectedSourceRows(next);
      setSelectionAnchor(sourceIndex);
    } else {
      controller.setSelectedSourceRows(new Set([sourceIndex]));
      setSelectionAnchor(sourceIndex);
    }
  };

  const safeActiveCol = activeCol < columns.length ? activeCol : 0;
  const warnings = dataset?.data.warnings ?? [];

  return (
    <div className={styles.panelStack} data-testid="data-dataset-panel">
      <input
        ref={fileInputRef}
        type="file"
        accept=".xlsx,.xlsm,.xls,.xlsb,.ods,.csv,.tsv,.txt"
        className={styles.hiddenInput}
        data-testid="data-panel-file-input"
        onChange={handleFileChange}
      />

      {hasData && (
        <DataDatasetToolbar
          controller={controller}
          hasData={hasData}
          safeActiveCol={safeActiveCol}
          onToggleNewForm={() => setNewFormOpen((prev) => !prev)}
          onStartFilePick={startFilePick}
          onOpenRenameCol={openRenameForm}
        />
      )}

      {newFormOpen && (
        <DataNewDatasetForm
          controller={controller}
          onClose={() => setNewFormOpen(false)}
          onCreated={() => setPage(0)}
        />
      )}

      {renameTarget !== null && columns[renameTarget] !== undefined && (
        <section className={styles.subCard} data-testid="data-rename-col-form">
          <div className={styles.inlineRow}>
            <span className={styles.mutedText}>
              {t("dataMerge.rename.from", { name: columns[renameTarget] ?? "" })}
            </span>
            <input
              type="text"
              maxLength={200}
              className={`${styles.input} ${styles.grow}`}
              aria-label={t("dataMerge.rename.to")}
              value={renameDraft}
              data-testid="data-rename-col-input"
              onChange={(e) => setRenameDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  submitRename();
                } else if (e.key === "Escape") {
                  setRenameTarget(null);
                }
              }}
            />
            <button
              type="button"
              className={styles.primaryBtn}
              data-testid="data-rename-col-ok"
              onClick={submitRename}
            >
              {t("dataMerge.rename.confirm")}
            </button>
            <button type="button" className={styles.btn} onClick={() => setRenameTarget(null)}>
              {t("dataMerge.confirm.cancel")}
            </button>
          </div>
        </section>
      )}

      {hasData && dataset && (
        <div className={styles.metaBar}>
          <input
            type="text"
            maxLength={100}
            className={styles.nameInput}
            placeholder={t("dataMerge.ds.namePlaceholder")}
            aria-label={t("dataMerge.ds.namePlaceholder")}
            value={dataset.name}
            data-testid="data-dataset-name"
            onChange={(e) => controller.setDatasetName(e.target.value)}
          />
          <span
            className={styles.mutedText}
            data-testid="data-dataset-status"
            title={
              dataset.data.formula_cells > 0
                ? t("dataMerge.ds.formulaTip", { count: dataset.data.formula_cells })
                : undefined
            }
          >
            {dataset.id && dataset.revision !== null
              ? `${t("dataMerge.ds.version", { rev: dataset.revision })}${dirty ? ` · ${t("dataMerge.ds.modified")}` : ""}`
              : t("dataMerge.ds.unsaved")}
          </span>
          <span className={styles.mutedText} data-testid="data-dataset-counts">
            {jointFields.length > 0
              ? t("dataMerge.ds.countsJoint", {
                  visible: rows.length,
                  total: dataset.data.rows.length,
                  cols: columns.length,
                  joint: jointFields.length,
                })
              : t("dataMerge.ds.counts", {
                  visible: rows.length,
                  total: dataset.data.rows.length,
                  cols: columns.length,
                })}
          </span>
          {warnings.length > 0 && (
            <span
              className={styles.warnBadge}
              title={warnings.join("\n")}
              data-testid="data-dataset-warnings"
            >
              <DataMergeIcon name="warn" size={12} />
              <span>{t("dataMerge.ds.warningsCount", { count: warnings.length })}</span>
            </span>
          )}
        </div>
      )}

      <DataImportOptionsBar controller={controller} />

      {!hasData ? (
        <div className={styles.emptyPanel} data-testid="data-panel-empty">
          <button
            type="button"
            className={styles.primaryBtn}
            title={t("dataMerge.ds.importTip")}
            disabled={controller.busy}
            data-testid="data-btn-import"
            onClick={() => startFilePick("replace")}
          >
            <DataMergeIcon name="importFile" size={14} />
            <span>{t("dataMerge.ds.import")}</span>
          </button>
          <button
            type="button"
            className={styles.btn}
            title={t("dataMerge.ds.newTip")}
            disabled={controller.busy}
            data-testid="data-btn-new"
            onClick={() => setNewFormOpen((prev) => !prev)}
          >
            <DataMergeIcon name="document" size={14} />
            <span>{t("dataMerge.ds.new")}</span>
          </button>
          <SavedDatasetsMenu controller={controller} />
        </div>
      ) : (
        <>
          <div className={sheetStyles.tableScroll}>
            <table className={sheetStyles.sheet} data-testid="data-panel-table">
              <thead>
                <tr>
                  <th className={sheetStyles.markCol}>
                    <Checkbox
                      aria-label={t("dataMerge.ds.markAllAria")}
                      data-testid="data-panel-mark-all"
                      checked={allMarkedVisible}
                      indeterminate={someMarkedVisible}
                      disabled={rows.length === 0}
                      onChange={() => controller.applyMark(allMarkedVisible ? "none" : "all")}
                    />
                  </th>
                  <th className={sheetStyles.numCol}>#</th>
                  {columns.map((col, colIdx) => (
                    <th key={col} className={sheetStyles.colHeadCell}>
                      <PopoverMenu
                        trigger={({ toggle }) => (
                          <button
                            type="button"
                            className={sheetStyles.colHeadBtn}
                            title={t("dataMerge.ds.colMenuTip")}
                            data-testid={`data-col-menu-${colIdx}`}
                            onClick={() => {
                              setActiveCol(colIdx);
                              toggle();
                            }}
                          >
                            <span>{col}</span>
                            <DataMergeIcon name="chevronDown" size={12} />
                          </button>
                        )}
                      >
                        {(close) => (
                          <>
                            <button
                              type="button"
                              role="menuitem"
                              className={popoverMenuStyles.menuItem}
                              onClick={() => {
                                close();
                                controller.insertField(col);
                              }}
                            >
                              <DataMergeIcon name="field" size={14} />
                              <span>{t("dataMerge.bar.insertField")}</span>
                            </button>
                            <button
                              type="button"
                              role="menuitem"
                              className={popoverMenuStyles.menuItem}
                              data-testid={`data-col-rename-${colIdx}`}
                              onClick={() => {
                                close();
                                openRenameForm(colIdx);
                              }}
                            >
                              <DataMergeIcon name="rename" size={14} />
                              <span>{t("dataMerge.ds.renameCol")}</span>
                            </button>
                            <button
                              type="button"
                              role="menuitem"
                              className={popoverMenuStyles.menuItem}
                              onClick={() => {
                                close();
                                onOpenFillForCol(colIdx);
                              }}
                            >
                              <DataMergeIcon name="seqFill" size={14} />
                              <span>{t("dataMerge.bar.seqFill")}</span>
                            </button>
                            <div className={styles.menuDivider} />
                            <button
                              type="button"
                              role="menuitem"
                              className={popoverMenuStyles.menuItem}
                              onClick={() => {
                                close();
                                controller.insertColumn({ index: colIdx });
                              }}
                            >
                              <DataMergeIcon name="colAdd" size={14} />
                              <span>{t("dataMerge.ds.insertColLeft")}</span>
                            </button>
                            <button
                              type="button"
                              role="menuitem"
                              className={popoverMenuStyles.menuItem}
                              onClick={() => {
                                close();
                                controller.insertColumn({ index: colIdx + 1 });
                              }}
                            >
                              <DataMergeIcon name="colAdd" size={14} />
                              <span>{t("dataMerge.ds.insertColRight")}</span>
                            </button>
                            <button
                              type="button"
                              role="menuitem"
                              className={`${popoverMenuStyles.menuItem} ${styles.dangerMenuItem}`}
                              disabled={columns.length <= 1}
                              onClick={() => {
                                close();
                                controller.deleteColumn(colIdx);
                              }}
                            >
                              <DataMergeIcon name="trash" size={14} />
                              <span>{t("dataMerge.ds.deleteCol")}</span>
                            </button>
                          </>
                        )}
                      </PopoverMenu>
                    </th>
                  ))}
                  {jointFields.map((jf) => (
                    <th
                      key={jf.name}
                      className={sheetStyles.jointHeadCell}
                      title={t("dataMerge.ds.jointReadonly")}
                    >
                      {jf.name}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {pageSlice.map((entry, idx) => {
                  const displayNum = clampedPage * PAGE_SIZE + idx + 1;
                  const isSelected = selectedSourceRows.has(entry.sourceIndex);
                  const isPinnedRow = controller.pinnedSourceRow === entry.sourceIndex;
                  return (
                    <tr
                      key={entry.sourceIndex}
                      className={isSelected ? sheetStyles.selectedRow : undefined}
                      onBlur={(e) => {
                        if (!isPinnedRow) return;
                        if (e.relatedTarget && e.currentTarget.contains(e.relatedTarget as Node)) {
                          return;
                        }
                        controller.releasePinnedRow();
                      }}
                    >
                      <td className={sheetStyles.markCol}>
                        <Checkbox
                          aria-label={t("dataMerge.ds.markRowAria", { row: displayNum })}
                          data-testid={`data-panel-mark-row-${entry.sourceIndex}`}
                          checked={entry.marked}
                          onChange={(e) =>
                            controller.toggleRowMark(entry.sourceIndex, e.target.checked)
                          }
                        />
                      </td>
                      <th className={sheetStyles.numCol}>
                        <button
                          type="button"
                          className={sheetStyles.rowNumBtn}
                          title={t("dataMerge.ds.rowNumTip")}
                          data-testid={`data-select-row-${entry.sourceIndex}`}
                          onClick={(e) => handleRowSelect(entry.sourceIndex, e)}
                        >
                          {displayNum}
                        </button>
                      </th>
                      {columns.map((col, colIdx) => {
                        const val = String(entry.values[colIdx] ?? "");
                        return (
                          <td key={col} className={sheetStyles.cellTd}>
                            <input
                              ref={isPinnedRow && colIdx === 0 ? pinnedFirstCellRef : undefined}
                              type="text"
                              className={sheetStyles.cellInput}
                              data-data-cell-input="true"
                              aria-label={`${displayNum}-${col}`}
                              defaultValue={val}
                              key={`${entry.sourceIndex}-${col}-${val}`}
                              onFocus={() => setActiveCol(colIdx)}
                              onKeyDown={(e) => {
                                if (e.key === "Escape" && e.currentTarget.value !== val) {
                                  e.preventDefault();
                                  e.stopPropagation();
                                  e.currentTarget.value = val;
                                }
                              }}
                              onBlur={(e) => {
                                if (e.target.value !== val) {
                                  controller.updateCell(entry.sourceIndex, colIdx, e.target.value);
                                }
                              }}
                            />
                          </td>
                        );
                      })}
                      {jointFields.map((jf) => (
                        <td key={jf.name} className={sheetStyles.jointTd}>
                          {String(entry.row[jf.name] ?? "")}
                        </td>
                      ))}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {rows.length > PAGE_SIZE && (
            <div className={sheetStyles.pagerRow}>
              <span className={styles.mutedText}>
                {`${clampedPage * PAGE_SIZE + 1}–${Math.min(rows.length, (clampedPage + 1) * PAGE_SIZE)} / ${rows.length}`}
              </span>
              <button
                type="button"
                className={styles.iconBtn}
                title={t("dataMerge.bar.prevPage")}
                aria-label={t("dataMerge.bar.prevPage")}
                disabled={clampedPage === 0}
                onClick={() => setPage((p) => Math.max(0, p - 1))}
              >
                <DataMergeIcon name="chevronLeft" size={14} />
              </button>
              <button
                type="button"
                className={styles.iconBtn}
                title={t("dataMerge.bar.nextPage")}
                aria-label={t("dataMerge.bar.nextPage")}
                disabled={clampedPage >= totalPages - 1}
                onClick={() => setPage((p) => Math.min(totalPages - 1, p + 1))}
              >
                <DataMergeIcon name="chevronRight" size={14} />
              </button>
            </div>
          )}

          <DataTransformBar controller={controller} />
        </>
      )}
    </div>
  );
}
