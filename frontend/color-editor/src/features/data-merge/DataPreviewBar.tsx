import { type ChangeEvent, useCallback, useEffect, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../ui/index.ts";
import type { PinnedRowPlacement } from "./controller-utils.ts";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import styles from "./DataPreviewBar.module.css";
import {
  DataPreviewSheet,
  type EditingCellState,
  type RenamingColState,
} from "./DataPreviewSheet.tsx";
import type { DataMergeController } from "./use-data-merge-controller.ts";

const BAR_PAGE_SIZE = 50;

export interface DataPreviewBarProps {
  readonly controller: DataMergeController;
  readonly defaultExpanded?: boolean;
  readonly onClose?: () => void;
  readonly className?: string;
}

/**
 * Collapsible bottom data preview bar for `UnifiedEditorShell` (`slots.dataBar`).
 * Supports all 3 color modes (`monochrome`, `bicolor_black_red`, `full_color`):
 * live record stepping, inline cell/header editing, row/column add/insert/delete,
 * one-click `{{field}}` insertion, auto-binding, and navigation to `#data`.
 */
export function DataPreviewBar({
  controller,
  defaultExpanded = true,
  onClose,
  className,
}: DataPreviewBarProps) {
  const [expanded, setExpanded] = useState(defaultExpanded);
  const [page, setPage] = useState(0);
  const [editingCell, setEditingCell] = useState<EditingCellState | null>(null);
  const [renamingCol, setRenamingCol] = useState<RenamingColState | null>(null);
  const [rowDraft, setRowDraft] = useState(String(controller.previewRow + 1));
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const { dataset, dataView, previewRow, totalRecords, previewRecordText, fieldOptions } =
    controller;
  const rows = dataView.visibleRows;
  const columns = dataset?.data.columns ?? [];
  const jointFields = dataset?.data.joint_fields ?? [];
  const hasData = Boolean(dataset && columns.length > 0);
  const filterOrSortCount =
    controller.viewFilter.filters.length +
    controller.viewFilter.sorts.length +
    (controller.viewFilter.query.trim().length > 0 ? 1 : 0);

  const totalPages = Math.max(1, Math.ceil(rows.length / BAR_PAGE_SIZE));
  const clampedPage = Math.min(page, totalPages - 1);

  useEffect(() => {
    setRowDraft(String(previewRow + 1));
  }, [previewRow]);

  useEffect(() => {
    if (rows.length > 0) {
      const targetPage = Math.floor(previewRow / BAR_PAGE_SIZE);
      if (targetPage !== page && page >= totalPages) {
        setPage(targetPage);
      }
    } else if (page !== 0) {
      setPage(0);
    }
  }, [page, previewRow, rows.length, totalPages]);

  useEffect(() => {
    if (!hasData) {
      setEditingCell(null);
      setRenamingCol(null);
    }
  }, [hasData]);

  useEffect(() => {
    if (controller.historyEpoch > 0) {
      setEditingCell(null);
      setRenamingCol(null);
    }
  }, [controller.historyEpoch]);

  const commitRowJump = () => {
    const parsed = Number.parseInt(rowDraft, 10);
    if (Number.isFinite(parsed) && parsed >= 1) {
      controller.setPreviewRow(parsed - 1);
    } else {
      setRowDraft(String(previewRow + 1));
    }
  };

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    void controller.importFile(file, "replace");
  };

  const handleInsertRowAt = useCallback(
    (sourceIndex: number, placement?: PinnedRowPlacement) => {
      setRenamingCol(null);
      setExpanded(true);
      const inserted = controller.insertRow(sourceIndex, placement);
      if (!inserted) return;
      if (inserted.visibleIndex >= 0) {
        setPage(Math.floor(inserted.visibleIndex / BAR_PAGE_SIZE));
        if (columns.length > 0) {
          setEditingCell({ sourceIndex: inserted.sourceIndex, colIndex: 0, value: "" });
        }
      }
    },
    [columns.length, controller],
  );

  const handleAppendRow = useCallback(() => {
    const rowCount = dataset?.data.rows.length ?? 0;
    handleInsertRowAt(rowCount, "append");
  }, [dataset?.data.rows.length, handleInsertRowAt]);

  const handleInsertColumnAt = useCallback(
    (colIndex: number) => {
      setEditingCell(null);
      setExpanded(true);
      const inserted = controller.insertColumn({ index: colIndex });
      if (!inserted) return;
      setRenamingCol({
        colIndex: inserted.columnIndex,
        originalName: inserted.columnName,
        draft: inserted.columnName,
      });
    },
    [controller],
  );

  const handleAppendColumn = useCallback(() => {
    handleInsertColumnAt(columns.length);
  }, [columns.length, handleInsertColumnAt]);

  const pageSlice = rows.slice(clampedPage * BAR_PAGE_SIZE, (clampedPage + 1) * BAR_PAGE_SIZE);
  const autoMatchScoped = controller.isAutoMatchScoped();

  const rootClass = [styles.barRoot, className ?? ""].filter(Boolean).join(" ");

  return (
    <section
      className={rootClass}
      aria-label={t("dataMerge.bar.ariaLabel")}
      data-testid="data-preview-bar"
      data-expanded={String(expanded)}
    >
      <input
        ref={fileInputRef}
        type="file"
        accept=".xlsx,.xlsm,.xls,.xlsb,.ods,.csv,.tsv,.txt"
        className={styles.hiddenInput}
        data-testid="data-bar-file-input"
        onChange={handleFileChange}
      />

      <div className={styles.head}>
        <div className={styles.headLeft}>
          <button
            type="button"
            className={styles.iconBtn}
            title={expanded ? t("dataMerge.bar.collapse") : t("dataMerge.bar.expand")}
            aria-label={expanded ? t("dataMerge.bar.collapse") : t("dataMerge.bar.expand")}
            aria-expanded={expanded}
            data-testid="data-bar-toggle-sheet"
            onClick={() => setExpanded((prev) => !prev)}
          >
            <DataMergeIcon name={expanded ? "chevronDown" : "chevronUp"} size={14} />
          </button>

          <strong className={styles.title}>{t("dataMerge.bar.title")}</strong>

          {hasData && dataset ? (
            <div className={styles.summaryGroup} data-testid="data-bar-summary">
              <span className={styles.datasetName} title={dataset.name}>
                {dataset.name}
              </span>
              <span className={styles.metaChip}>
                {t("dataMerge.bar.summaryShort", { rows: rows.length, cols: columns.length })}
              </span>
              {jointFields.length > 0 && (
                <span className={styles.metaChip}>
                  {t("dataMerge.bar.jointCount", { count: jointFields.length })}
                </span>
              )}
              {dataView.hiddenCount > 0 && (
                <span className={styles.metaChipWarn}>
                  {t("dataMerge.bar.hiddenCount", { count: dataView.hiddenCount })}
                </span>
              )}
              {dataView.markedVisibleCount > 0 && (
                <span className={styles.metaChipAccent}>
                  {t("dataMerge.bar.markedCount", { count: dataView.markedVisibleCount })}
                </span>
              )}
            </div>
          ) : (
            <span className={styles.mutedText} data-testid="data-bar-summary">
              {totalRecords > 1 ? t("dataMerge.bar.seqOnly") : t("dataMerge.bar.unloaded")}
            </span>
          )}

          {(hasData || totalRecords > 1) && (
            <div className={styles.navGroup} data-testid="data-bar-nav">
              <button
                type="button"
                className={styles.iconBtn}
                title={t("dataMerge.bar.prevRow")}
                aria-label={t("dataMerge.bar.prevRow")}
                disabled={previewRow <= 0}
                data-testid="data-bar-prev-row"
                onClick={() => controller.stepPreviewRow(-1)}
              >
                <DataMergeIcon name="chevronLeft" size={14} />
              </button>
              <input
                type="number"
                min={1}
                max={Math.max(1, totalRecords)}
                value={rowDraft}
                aria-label={t("dataMerge.bar.rowInputAria")}
                className={styles.rowInput}
                data-testid="data-bar-row-input"
                onChange={(e) => setRowDraft(e.target.value)}
                onBlur={commitRowJump}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    commitRowJump();
                  }
                }}
              />
              <span className={styles.rowTotal}>/ {Math.max(1, totalRecords)}</span>
              <button
                type="button"
                className={styles.iconBtn}
                title={t("dataMerge.bar.nextRow")}
                aria-label={t("dataMerge.bar.nextRow")}
                disabled={previewRow >= Math.max(0, totalRecords - 1)}
                data-testid="data-bar-next-row"
                onClick={() => controller.stepPreviewRow(1)}
              >
                <DataMergeIcon name="chevronRight" size={14} />
              </button>
              {previewRecordText && (
                <span
                  className={styles.recordSnippet}
                  title={previewRecordText}
                  data-testid="data-bar-record-snippet"
                >
                  {previewRecordText}
                </span>
              )}
            </div>
          )}
        </div>

        <div className={styles.headTools}>
          {hasData && rows.length > BAR_PAGE_SIZE && (
            <div className={styles.pager} data-testid="data-bar-pager">
              <span className={styles.mutedText}>
                {t("dataMerge.bar.pageRange", {
                  start: clampedPage * BAR_PAGE_SIZE + 1,
                  end: Math.min(rows.length, (clampedPage + 1) * BAR_PAGE_SIZE),
                })}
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

          <button
            type="button"
            className={styles.toolBtn}
            title={t("dataMerge.bar.manage")}
            data-testid="data-bar-manage"
            onClick={() => controller.openDialog("dataset")}
          >
            <DataMergeIcon name="database" size={14} />
            <span>{t("dataMerge.tab.dataset")}</span>
          </button>

          <button
            type="button"
            className={styles.toolBtn}
            title={t("dataMerge.bar.filterSort")}
            disabled={!hasData}
            data-testid="data-bar-filter"
            onClick={() => controller.openDialog("filter")}
          >
            <DataMergeIcon name="filter" size={14} />
            <span>{t("dataMerge.bar.filterSort")}</span>
            {filterOrSortCount > 0 && (
              <span className={styles.countBadge}>{filterOrSortCount}</span>
            )}
          </button>

          <PopoverMenu
            trigger={({ toggle, open }) => (
              <button
                type="button"
                className={open ? `${styles.toolBtn} ${styles.toolBtnActive}` : styles.toolBtn}
                title={t("dataMerge.bar.insertField")}
                disabled={fieldOptions.length === 0}
                data-testid="data-bar-insert-field"
                onClick={toggle}
              >
                <DataMergeIcon name="field" size={14} />
                <span>{t("dataMerge.bar.insertField")}</span>
              </button>
            )}
          >
            {(close) =>
              fieldOptions.map((item) => (
                <button
                  key={item.name}
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid={`data-bar-field-opt-${item.name}`}
                  onClick={() => {
                    controller.insertField(item.name);
                    close();
                  }}
                >
                  <DataMergeIcon name="field" size={14} />
                  <span>{`{{${item.name}}}`}</span>
                </button>
              ))
            }
          </PopoverMenu>

          <PopoverMenu
            trigger={({ toggle, open }) => (
              <button
                type="button"
                className={open ? `${styles.iconBtn} ${styles.toolBtnActive}` : styles.iconBtn}
                title={t("dataMerge.bar.autoMatch")}
                aria-label={t("dataMerge.bar.autoMatch")}
                disabled={!hasData}
                data-testid="data-bar-auto-match"
                onClick={toggle}
              >
                <DataMergeIcon name="autoMatch" size={14} />
              </button>
            )}
          >
            {(close) => (
              <>
                <div className={styles.menuScopeHint}>
                  {autoMatchScoped
                    ? t("dataMerge.bar.autoMatchScopeSel")
                    : t("dataMerge.bar.autoMatchScopeAll")}
                </div>
                <button
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid="data-bar-automatch-order"
                  onClick={() => {
                    controller.autoMatch("order");
                    close();
                  }}
                >
                  <DataMergeIcon name="autoMatch" size={14} />
                  <span>{t("dataMerge.bar.autoMatchOrder")}</span>
                </button>
                <button
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid="data-bar-automatch-name"
                  onClick={() => {
                    controller.autoMatch("name");
                    close();
                  }}
                >
                  <DataMergeIcon name="field" size={14} />
                  <span>{t("dataMerge.bar.autoMatchName")}</span>
                </button>
              </>
            )}
          </PopoverMenu>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.ds.undo")}
            aria-label={t("dataMerge.ds.undo")}
            disabled={!controller.canUndoData}
            data-testid="data-bar-undo"
            onClick={() => {
              setEditingCell(null);
              setRenamingCol(null);
              controller.undoData();
            }}
          >
            <DataMergeIcon name="undo" size={14} />
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.ds.redo")}
            aria-label={t("dataMerge.ds.redo")}
            disabled={!controller.canRedoData}
            data-testid="data-bar-redo"
            onClick={() => {
              setEditingCell(null);
              setRenamingCol(null);
              controller.redoData();
            }}
          >
            <DataMergeIcon name="redo" size={14} />
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.bar.addRow")}
            aria-label={t("dataMerge.bar.addRow")}
            disabled={!hasData}
            data-testid="data-bar-add-row"
            onClick={handleAppendRow}
          >
            <DataMergeIcon name="rowAdd" size={14} />
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.bar.addCol")}
            aria-label={t("dataMerge.bar.addCol")}
            disabled={!hasData}
            data-testid="data-bar-add-col"
            onClick={handleAppendColumn}
          >
            <DataMergeIcon name="colAdd" size={14} />
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.bar.seqFill")}
            aria-label={t("dataMerge.bar.seqFill")}
            data-testid="data-bar-seq-fill"
            onClick={() => controller.openDialog("fill")}
          >
            <DataMergeIcon name="seqFill" size={14} />
          </button>

          <button
            type="button"
            className={styles.toolBtn}
            title={t("dataMerge.openDataPageTip")}
            data-testid="data-bar-open-data-page"
            onClick={() => controller.openDataPage()}
          >
            <DataMergeIcon name="table" size={14} />
            <span>{t("dataMerge.openDataPage")}</span>
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={t("dataMerge.bar.closeBar")}
            aria-label={t("dataMerge.bar.closeBar")}
            data-testid="data-bar-close"
            onClick={() => {
              if (onClose) onClose();
              else controller.setDataBarOpen(false);
            }}
          >
            <DataMergeIcon name="close" size={14} />
          </button>
        </div>
      </div>

      {expanded && (
        <div className={styles.body} data-testid="data-bar-body">
          {!hasData ? (
            <div className={styles.emptyActions} data-testid="data-bar-empty">
              <button
                type="button"
                className={`${styles.actionBtn} ${styles.actionBtnPrimary}`}
                data-testid="data-bar-empty-import"
                onClick={() => fileInputRef.current?.click()}
              >
                <DataMergeIcon name="importFile" size={14} />
                <span>{t("dataMerge.bar.importTable")}</span>
              </button>
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="data-bar-empty-new"
                onClick={() => void controller.createEmptyDataset({ columnCount: 3, rowCount: 5 })}
              >
                <DataMergeIcon name="document" size={14} />
                <span>{t("dataMerge.bar.newTable")}</span>
              </button>
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="data-bar-empty-open"
                onClick={() => controller.openDialog("dataset")}
              >
                <DataMergeIcon name="folder" size={14} />
                <span>{t("dataMerge.bar.selectSaved")}</span>
              </button>
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="data-bar-empty-page"
                onClick={() => controller.openDataPage()}
              >
                <DataMergeIcon name="table" size={14} />
                <span>{t("dataMerge.openDataPage")}</span>
              </button>
            </div>
          ) : (
            <DataPreviewSheet
              controller={controller}
              pageSlice={pageSlice}
              clampedPage={clampedPage}
              pageSize={BAR_PAGE_SIZE}
              editingCell={editingCell}
              setEditingCell={setEditingCell}
              renamingCol={renamingCol}
              setRenamingCol={setRenamingCol}
              onAppendRow={handleAppendRow}
              onInsertRowAt={handleInsertRowAt}
              onAppendColumn={handleAppendColumn}
              onInsertColumnAt={handleInsertColumnAt}
            />
          )}
        </div>
      )}
    </section>
  );
}
