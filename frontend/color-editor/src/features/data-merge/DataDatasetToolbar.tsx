import { t } from "../../i18n/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../ui/index.ts";
import styles from "./DataMergeDialog.module.css";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import type { DataImportMode } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface DataDatasetToolbarProps {
  readonly controller: DataMergeController;
  readonly hasData: boolean;
  readonly safeActiveCol: number;
  readonly onToggleNewForm: () => void;
  readonly onStartFilePick: (mode: DataImportMode) => void;
  readonly onOpenRenameCol: (colIdx: number) => void;
}

export function SavedDatasetsMenu({ controller }: { readonly controller: DataMergeController }) {
  const { dataset, savedDatasets, loadingSaved, busy } = controller;
  const currentSavedItem = dataset?.id
    ? (savedDatasets.find((item) => item.id === dataset.id) ?? null)
    : null;

  return (
    <PopoverMenu
      trigger={({ toggle }) => (
        <button
          type="button"
          className={styles.btn}
          title={t("dataMerge.ds.openTip")}
          disabled={busy}
          data-testid="data-btn-open"
          onClick={() => {
            void controller.refreshSavedDatasets();
            toggle();
          }}
        >
          <DataMergeIcon name="folder" size={14} />
          <span>{t("dataMerge.ds.open")}</span>
        </button>
      )}
    >
      {(close) =>
        loadingSaved ? (
          <div className={styles.menuNote}>{t("dataMerge.ds.loading")}</div>
        ) : savedDatasets.length === 0 ? (
          <div className={styles.menuNote}>{t("dataMerge.ds.noSaved")}</div>
        ) : (
          <>
            {savedDatasets.map((item) => (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`data-saved-item-${item.id}`}
                onClick={() => {
                  close();
                  void controller.openSavedDataset(item.id);
                }}
              >
                <DataMergeIcon name="database" size={14} />
                <span>{item.name}</span>
                <span className={styles.menuHint}>
                  {t("dataMerge.ds.version", { rev: item.revision })}
                </span>
              </button>
            ))}
            {currentSavedItem && (
              <>
                <div className={styles.menuDivider} />
                <button
                  type="button"
                  role="menuitem"
                  className={`${popoverMenuStyles.menuItem} ${styles.dangerMenuItem}`}
                  data-testid="data-delete-saved"
                  onClick={() => {
                    close();
                    void controller.deleteSavedDataset(currentSavedItem);
                  }}
                >
                  <DataMergeIcon name="trash" size={14} />
                  <span>{t("dataMerge.ds.deleteSaved")}</span>
                </button>
              </>
            )}
          </>
        )
      }
    </PopoverMenu>
  );
}

/**
 * Top command toolbar of `DataDatasetPanel`:
 * New, Import (replace/append), Open saved (with delete saved), Save / Save As,
 * Undo / Redo, Grid ops, Mark, Clean, and Export.
 */
export function DataDatasetToolbar({
  controller,
  hasData,
  safeActiveCol,
  onToggleNewForm,
  onStartFilePick,
  onOpenRenameCol,
}: DataDatasetToolbarProps) {
  const { dataset, busy, dataView, selectedSourceRows } = controller;
  const columns = dataset?.data.columns ?? [];

  return (
    <div className={styles.toolbar}>
      <button
        type="button"
        className={styles.btn}
        title={t("dataMerge.ds.newTip")}
        disabled={busy}
        data-testid="data-btn-new"
        onClick={onToggleNewForm}
      >
        <DataMergeIcon name="document" size={14} />
        <span>{t("dataMerge.ds.new")}</span>
      </button>

      {!hasData ? (
        <button
          type="button"
          className={styles.primaryBtn}
          title={t("dataMerge.ds.importTip")}
          disabled={busy}
          data-testid="data-btn-import"
          onClick={() => onStartFilePick("replace")}
        >
          <DataMergeIcon name="importFile" size={14} />
          <span>{t("dataMerge.ds.import")}</span>
        </button>
      ) : (
        <PopoverMenu
          trigger={({ toggle }) => (
            <button
              type="button"
              className={styles.primaryBtn}
              title={t("dataMerge.ds.importTip")}
              disabled={busy}
              data-testid="data-btn-import"
              onClick={toggle}
            >
              <DataMergeIcon name="importFile" size={14} />
              <span>{t("dataMerge.ds.import")}</span>
            </button>
          )}
        >
          {(close) => (
            <>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="data-import-replace"
                onClick={() => {
                  close();
                  onStartFilePick("replace");
                }}
              >
                <DataMergeIcon name="importFile" size={14} />
                <span>{t("dataMerge.ds.importReplace")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="data-import-append"
                onClick={() => {
                  close();
                  onStartFilePick("append");
                }}
              >
                <DataMergeIcon name="plus" size={14} />
                <span>{t("dataMerge.ds.importAppend")}</span>
              </button>
            </>
          )}
        </PopoverMenu>
      )}

      <SavedDatasetsMenu controller={controller} />

      {!dataset?.id ? (
        <button
          type="button"
          className={styles.btn}
          disabled={!hasData || busy}
          data-testid="data-btn-save"
          onClick={() => void controller.saveDataset(false)}
        >
          <DataMergeIcon name="save" size={14} />
          <span>{t("dataMerge.ds.save")}</span>
        </button>
      ) : (
        <PopoverMenu
          trigger={({ toggle }) => (
            <button
              type="button"
              className={styles.btn}
              disabled={!hasData || busy}
              data-testid="data-btn-save"
              onClick={toggle}
            >
              <DataMergeIcon name="save" size={14} />
              <span>{t("dataMerge.ds.save")}</span>
            </button>
          )}
        >
          {(close) => (
            <>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="data-save-overwrite"
                onClick={() => {
                  close();
                  void controller.saveDataset(false);
                }}
              >
                <DataMergeIcon name="save" size={14} />
                <span>{t("dataMerge.ds.save")}</span>
              </button>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="data-save-copy"
                onClick={() => {
                  close();
                  void controller.saveDataset(true);
                }}
              >
                <DataMergeIcon name="saveAs" size={14} />
                <span>{t("dataMerge.ds.saveAs")}</span>
              </button>
            </>
          )}
        </PopoverMenu>
      )}

      <button
        type="button"
        className={styles.iconBtn}
        title={t("dataMerge.ds.undo")}
        aria-label={t("dataMerge.ds.undo")}
        disabled={!controller.canUndoData}
        data-testid="data-btn-undo"
        onClick={controller.undoData}
      >
        <DataMergeIcon name="undo" size={14} />
      </button>

      <button
        type="button"
        className={styles.iconBtn}
        title={t("dataMerge.ds.redo")}
        aria-label={t("dataMerge.ds.redo")}
        disabled={!controller.canRedoData}
        data-testid="data-btn-redo"
        onClick={controller.redoData}
      >
        <DataMergeIcon name="redo" size={14} />
      </button>

      <PopoverMenu
        trigger={({ toggle }) => (
          <button
            type="button"
            className={styles.btn}
            disabled={!hasData}
            data-testid="data-btn-grid-ops"
            onClick={toggle}
          >
            <DataMergeIcon name="grid" size={14} />
            <span>{t("dataMerge.ds.gridOps")}</span>
          </button>
        )}
      >
        {(close) => (
          <>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-grid-insert-row"
              onClick={() => {
                close();
                controller.insertRow();
              }}
            >
              <DataMergeIcon name="rowAdd" size={14} />
              <span>{t("dataMerge.ds.insertRow")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={`${popoverMenuStyles.menuItem} ${styles.dangerMenuItem}`}
              disabled={selectedSourceRows.size === 0}
              data-testid="data-grid-delete-rows"
              onClick={() => {
                close();
                controller.deleteSelectedRows();
              }}
            >
              <DataMergeIcon name="trash" size={14} />
              <span>{t("dataMerge.ds.deleteRows")}</span>
            </button>
            <div className={styles.menuDivider} />
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-grid-insert-col"
              onClick={() => {
                close();
                controller.insertColumn();
              }}
            >
              <DataMergeIcon name="colAdd" size={14} />
              <span>{t("dataMerge.ds.insertCol")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-grid-rename-col"
              onClick={() => {
                close();
                onOpenRenameCol(safeActiveCol);
              }}
            >
              <DataMergeIcon name="rename" size={14} />
              <span>{t("dataMerge.ds.renameCol")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={`${popoverMenuStyles.menuItem} ${styles.dangerMenuItem}`}
              disabled={columns.length <= 1}
              data-testid="data-grid-delete-col"
              onClick={() => {
                close();
                controller.deleteColumn(safeActiveCol);
              }}
            >
              <DataMergeIcon name="trash" size={14} />
              <span>{t("dataMerge.ds.deleteCol")}</span>
            </button>
          </>
        )}
      </PopoverMenu>

      <PopoverMenu
        trigger={({ toggle }) => (
          <button
            type="button"
            className={styles.btn}
            disabled={!hasData || (dataset?.data.rows.length ?? 0) === 0}
            data-testid="data-btn-mark"
            onClick={toggle}
          >
            <DataMergeIcon name="check" size={14} />
            <span>{t("dataMerge.ds.mark")}</span>
          </button>
        )}
      >
        {(close) => (
          <>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-mark-all"
              onClick={() => {
                close();
                controller.applyMark("all");
              }}
            >
              <span>{t("dataMerge.ds.markAll")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={selectedSourceRows.size === 0}
              data-testid="data-mark-selected"
              onClick={() => {
                close();
                controller.applyMark("selected");
              }}
            >
              <span>{t("dataMerge.ds.markSelected")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-mark-none"
              onClick={() => {
                close();
                controller.applyMark("none");
              }}
            >
              <span>{t("dataMerge.ds.unmarkVisible")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              disabled={selectedSourceRows.size === 0}
              data-testid="data-mark-unselect"
              onClick={() => {
                close();
                controller.applyMark("unselect");
              }}
            >
              <span>{t("dataMerge.ds.unmarkSelected")}</span>
            </button>
            {dataView.markedCount > dataView.markedVisibleCount && (
              <>
                <div className={styles.menuDivider} />
                <button
                  type="button"
                  role="menuitem"
                  className={popoverMenuStyles.menuItem}
                  data-testid="data-mark-none-all"
                  onClick={() => {
                    close();
                    controller.applyMark("none_all");
                  }}
                >
                  <span>{t("dataMerge.ds.unmarkAll")}</span>
                </button>
              </>
            )}
          </>
        )}
      </PopoverMenu>

      <PopoverMenu
        trigger={({ toggle }) => (
          <button
            type="button"
            className={styles.btn}
            disabled={!hasData}
            data-testid="data-btn-clean"
            onClick={toggle}
          >
            <DataMergeIcon name="clean" size={14} />
            <span>{t("dataMerge.ds.clean")}</span>
          </button>
        )}
      >
        {(close) => (
          <>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-clean-trim"
              onClick={() => {
                close();
                controller.applyClean("trim");
              }}
            >
              <span>{t("dataMerge.ds.cleanTrim")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-clean-dup"
              onClick={() => {
                close();
                controller.applyClean("duplicate");
              }}
            >
              <span>{t("dataMerge.ds.cleanDuplicate")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-clean-empty"
              onClick={() => {
                close();
                controller.applyClean("empty");
              }}
            >
              <span>{t("dataMerge.ds.cleanEmpty")}</span>
            </button>
          </>
        )}
      </PopoverMenu>

      <PopoverMenu
        trigger={({ toggle }) => (
          <button
            type="button"
            className={styles.btn}
            disabled={!hasData || busy}
            data-testid="data-btn-export"
            onClick={toggle}
          >
            <DataMergeIcon name="exportFile" size={14} />
            <span>{t("dataMerge.ds.export")}</span>
          </button>
        )}
      >
        {(close) => (
          <>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-export-xlsx"
              onClick={() => {
                close();
                void controller.exportXlsx();
              }}
            >
              <span>{t("dataMerge.ds.exportXlsx")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-export-safe-csv"
              onClick={() => {
                close();
                void controller.exportCsv(true);
              }}
            >
              <span>{t("dataMerge.ds.exportSafeCsv")}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              className={popoverMenuStyles.menuItem}
              data-testid="data-export-raw-csv"
              onClick={() => {
                close();
                void controller.exportCsv(false);
              }}
            >
              <span>{t("dataMerge.ds.exportRawCsv")}</span>
            </button>
          </>
        )}
      </PopoverMenu>
    </div>
  );
}
