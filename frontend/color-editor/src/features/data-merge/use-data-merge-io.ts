import { useCallback, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { ControllerCoreBridge } from "./controller-types.ts";
import {
  cloneActiveDataset,
  DEFAULT_IMPORT_OPTIONS,
  isSpreadsheetFilename,
} from "./controller-utils.ts";
import {
  assertEditableDatasetLimits,
  createEmptyEditableDataset,
  EMPTY_VIEW_FILTER,
  evaluateDatasetView,
  MAX_IMPORT_FILE_BYTES,
  mergeDatasetImport,
  normalizeEditableDataset,
  readFileToBase64,
  sanitizeExportFilename,
  toHostDatasetData,
  triggerBase64Download,
} from "./mono-data-bridge.ts";
import type {
  ActiveDatasetState,
  DataImportMode,
  DataImportOptions,
  DataImportUploadSession,
  UnifiedDatasetListItem,
} from "./types.ts";

export interface UseDataMergeIoOptions {
  readonly core: ControllerCoreBridge;
  readonly onDownloadFile?: (base64: string, mimeType: string, filename: string) => void;
}

export interface DataMergeIoActions {
  readonly savedDatasets: readonly UnifiedDatasetListItem[];
  readonly loadingSaved: boolean;
  readonly importOptions: DataImportOptions;
  readonly uploadSession: DataImportUploadSession | null;
  readonly clearUploadSession: () => void;
  readonly refreshSavedDatasets: () => Promise<UnifiedDatasetListItem[]>;
  readonly openSavedDataset: (id: string) => Promise<boolean>;
  readonly saveDataset: (asCopy?: boolean) => Promise<boolean>;
  readonly deleteSavedDataset: (item: UnifiedDatasetListItem) => Promise<boolean>;
  readonly createEmptyDataset: (options: {
    readonly name?: string;
    readonly columns?: string[] | null;
    readonly columnCount?: number;
    readonly rowCount?: number;
  }) => Promise<boolean>;
  readonly clearDataset: () => Promise<boolean>;
  readonly setDatasetName: (name: string) => void;
  readonly importFile: (file: File, mode?: DataImportMode) => Promise<boolean>;
  readonly updateImportOptions: (patch: Partial<DataImportOptions>) => Promise<void>;
  readonly exportXlsx: () => Promise<boolean>;
  readonly exportCsv: (safe: boolean) => Promise<boolean>;
}

/**
 * Host I/O sub-hook for saved dataset CRUD, Excel/CSV import with hot-reparse,
 * and XLSX/CSV export via the outer-injected `DataMergeHostApi`.
 */
export function useDataMergeIo({
  core,
  onDownloadFile,
}: UseDataMergeIoOptions): DataMergeIoActions {
  const [savedDatasets, setSavedDatasets] = useState<readonly UnifiedDatasetListItem[]>([]);
  const [loadingSaved, setLoadingSaved] = useState(false);
  const [importOptions, setImportOptions] = useState<DataImportOptions>(DEFAULT_IMPORT_OPTIONS);
  const [uploadSession, setUploadSession] = useState<DataImportUploadSession | null>(null);

  const uploadSessionRef = useRef(uploadSession);
  uploadSessionRef.current = uploadSession;
  const importOptionsRef = useRef(importOptions);
  importOptionsRef.current = importOptions;

  const clearUploadSession = useCallback(() => setUploadSession(null), []);

  const refreshSavedDatasets = useCallback(async (): Promise<UnifiedDatasetListItem[]> => {
    if (!core.hostApi) {
      core.reportError(t("dataMerge.error.noHostApi"));
      return [];
    }
    setLoadingSaved(true);
    core.setErrorMessage(null);
    try {
      const list = await core.hostApi.listDatasets();
      setSavedDatasets(list);
      return list;
    } catch (err) {
      core.reportError(err);
      return [];
    } finally {
      setLoadingSaved(false);
    }
  }, [core]);

  const openSavedDataset = useCallback(
    async (id: string): Promise<boolean> => {
      if (!core.hostApi) {
        core.reportError(t("dataMerge.error.noHostApi"));
        return false;
      }
      if (!(await core.confirmReplaceIfDirty())) return false;
      core.setBusy(true);
      core.setErrorMessage(null);
      try {
        const rec = await core.hostApi.getDataset(id);
        const next: ActiveDatasetState = {
          id: rec.id,
          revision: rec.revision,
          name: rec.name,
          data: normalizeEditableDataset(rec.data),
        };
        const before = core.captureDataSnapshot();
        setUploadSession(null);
        core.setPreviewRowSync(0);
        core.commitDatasetUpdate(next, {
          nextDirty: false,
          nextView: EMPTY_VIEW_FILTER,
          clearSelection: true,
          clearUpload: true,
        });
        core.recordDataHistory(before, core.captureDataSnapshot());
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      } finally {
        core.setBusy(false);
      }
    },
    [core],
  );

  const saveDataset = useCallback(
    async (asCopy = false): Promise<boolean> => {
      if (!core.hostApi) {
        core.reportError(t("dataMerge.error.noHostApi"));
        return false;
      }
      const current = core.datasetRef.current;
      if (!current) {
        core.reportError(t("dataMerge.error.noDataset"));
        return false;
      }
      const trimmedName = current.name.trim();
      if (!trimmedName) {
        core.reportError(t("dataMerge.error.nameRequired"));
        return false;
      }
      core.setBusy(true);
      core.setErrorMessage(null);
      try {
        assertEditableDatasetLimits(current.data);
        const payload = toHostDatasetData(current.data);
        const saved =
          current.id && !asCopy && current.revision !== null
            ? await core.hostApi.updateDataset(current.id, trimmedName, payload, current.revision)
            : await core.hostApi.createDataset(trimmedName, payload);
        const next: ActiveDatasetState = {
          id: saved.id,
          revision: saved.revision,
          name: saved.name,
          data: normalizeEditableDataset(saved.data),
        };
        core.commitDatasetUpdate(next, { nextDirty: false });
        void refreshSavedDatasets();
        core.notify(t("dataMerge.toast.saved"));
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      } finally {
        core.setBusy(false);
      }
    },
    [core, refreshSavedDatasets],
  );

  const deleteSavedDataset = useCallback(
    async (item: UnifiedDatasetListItem): Promise<boolean> => {
      if (!core.hostApi) {
        core.reportError(t("dataMerge.error.noHostApi"));
        return false;
      }
      const ok = await core.askConfirm({
        title: t("dataMerge.confirm.deleteTitle"),
        message: t("dataMerge.confirm.deleteMsg"),
        confirmLabel: t("dataMerge.confirm.delete"),
        danger: true,
      });
      if (!ok) return false;
      core.setBusy(true);
      core.setErrorMessage(null);
      try {
        await core.hostApi.deleteDataset(item.id, item.revision);
        const current = core.datasetRef.current;
        if (current && current.id === item.id) {
          core.commitDatasetUpdate({ ...current, id: null, revision: null }, { nextDirty: true });
        }
        await refreshSavedDatasets();
        core.notify(t("dataMerge.toast.deleted"));
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      } finally {
        core.setBusy(false);
      }
    },
    [core, refreshSavedDatasets],
  );

  const createEmptyDataset = useCallback(
    async (options: {
      readonly name?: string;
      readonly columns?: string[] | null;
      readonly columnCount?: number;
      readonly rowCount?: number;
    }): Promise<boolean> => {
      if (!(await core.confirmReplaceIfDirty())) return false;
      try {
        const created = createEmptyEditableDataset({
          ...options,
          name: options.name?.trim() || t("dataMerge.ds.defaultName"),
          sequenceField: core.activeSequenceFieldRef.current,
        });
        const before = core.captureDataSnapshot();
        setUploadSession(null);
        core.setPreviewRowSync(0);
        core.commitDatasetUpdate(created, {
          nextDirty: true,
          nextView: EMPTY_VIEW_FILTER,
          clearSelection: true,
          clearUpload: true,
        });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(
          t("dataMerge.toast.created", {
            cols: created.data.columns.length,
            rows: created.data.rows.length,
          }),
        );
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      }
    },
    [core],
  );

  const clearDataset = useCallback(async (): Promise<boolean> => {
    if (!(await core.confirmReplaceIfDirty())) return false;
    const hadDataset = core.datasetRef.current !== null;
    const before = hadDataset ? core.captureDataSnapshot() : null;
    setUploadSession(null);
    core.setPreviewRowSync(0);
    core.commitDatasetUpdate(null, {
      nextDirty: false,
      nextView: EMPTY_VIEW_FILTER,
      clearSelection: true,
      clearUpload: true,
    });
    if (before) {
      core.recordDataHistory(before, core.captureDataSnapshot());
    }
    return true;
  }, [core]);

  const setDatasetName = useCallback(
    (name: string) => {
      const current = core.datasetRef.current;
      if (!current) return;
      core.commitDatasetUpdate({ ...current, name: name.slice(0, 100) }, { nextDirty: true });
    },
    [core],
  );

  const runImportParse = useCallback(
    async (session: DataImportUploadSession, opts: DataImportOptions): Promise<boolean> => {
      if (!core.hostApi) {
        core.reportError(t("dataMerge.error.noHostApi"));
        return false;
      }
      core.setBusy(true);
      core.setErrorMessage(null);
      try {
        const delimiterVal = opts.delimiter === "tab" ? "\t" : opts.delimiter || undefined;
        const result = await core.hostApi.importDataFile({
          filename: session.filename,
          payload_base64: session.payloadBase64,
          ...(opts.sheet ? { sheet: opts.sheet } : {}),
          header_row: Math.max(1, Math.trunc(opts.headerRow || 1)),
          ...(delimiterVal ? { delimiter: delimiterVal } : {}),
          encoding: opts.encoding || "utf-8",
        });

        setUploadSession({
          ...session,
          sheets: result.sheets,
          selectedSheet: result.selected_sheet,
        });
        setImportOptions({ ...opts, sheet: result.selected_sheet });

        const incoming = normalizeEditableDataset({
          columns: result.columns,
          rows: result.rows,
          formula_cells: result.formula_cells,
          warnings: [...result.warnings],
        });

        const appendBase = opts.mode === "append" ? cloneActiveDataset(session.appendBase) : null;
        if (appendBase) {
          const merged = mergeDatasetImport(appendBase.data, incoming, {
            mode: "append",
            mismatch: opts.mismatch,
            sequenceField: core.activeSequenceFieldRef.current,
          });
          if (merged.summary.noCommonColumns) {
            const proceed = await core.askConfirm({
              title: t("dataMerge.confirm.noCommonTitle"),
              message: t("dataMerge.confirm.noCommonMsg"),
              confirmLabel: t("dataMerge.confirm.continue"),
            });
            if (!proceed) return false;
          }
          const before = core.captureDataSnapshot();
          core.commitDatasetUpdate({ ...appendBase, data: merged.data }, { nextDirty: true });
          core.recordDataHistory(before, core.captureDataSnapshot());
          core.notify(t("dataMerge.toast.appended", { rows: merged.summary.addedRows }));
          return true;
        }

        const stem = session.filename.replace(/\.[^.]+$/, "") || t("dataMerge.ds.defaultName");
        const before = core.captureDataSnapshot();
        core.setPreviewRowSync(0);
        core.commitDatasetUpdate(
          { id: null, revision: null, name: stem, data: incoming },
          {
            nextDirty: true,
            nextView: EMPTY_VIEW_FILTER,
            clearSelection: true,
          },
        );
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.imported", { rows: incoming.rows.length }));
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      } finally {
        core.setBusy(false);
      }
    },
    [core],
  );

  const importFile = useCallback(
    async (file: File, mode: DataImportMode = "replace"): Promise<boolean> => {
      if (!file || file.size <= 0) {
        core.reportError(t("dataMerge.error.fileEmpty"));
        return false;
      }
      if (file.size > MAX_IMPORT_FILE_BYTES) {
        core.reportError(t("dataMerge.error.fileTooLarge"));
        return false;
      }
      const effectiveMode: DataImportMode =
        mode === "append" && core.datasetRef.current ? "append" : "replace";
      if (effectiveMode === "replace" && !(await core.confirmReplaceIfDirty())) {
        return false;
      }
      try {
        const payloadBase64 = await readFileToBase64(file);
        const session: DataImportUploadSession = {
          filename: file.name,
          payloadBase64,
          isSheetFile: isSpreadsheetFilename(file.name),
          sheets: [],
          selectedSheet: "",
          appendBase:
            effectiveMode === "append" ? cloneActiveDataset(core.datasetRef.current) : null,
        };
        const nextOpts: DataImportOptions = {
          ...importOptionsRef.current,
          mode: effectiveMode,
          sheet: "",
          headerRow: 1,
        };
        setImportOptions(nextOpts);
        return await runImportParse(session, nextOpts);
      } catch (err) {
        core.reportError(err);
        return false;
      }
    },
    [core, runImportParse],
  );

  const updateImportOptions = useCallback(
    async (patch: Partial<DataImportOptions>): Promise<void> => {
      const prevSession = uploadSessionRef.current;
      const nextOpts: DataImportOptions = { ...importOptionsRef.current, ...patch };
      setImportOptions(nextOpts);
      if (!prevSession) return;
      const nextSession: DataImportUploadSession =
        patch.mode === "append" && !prevSession.appendBase && core.datasetRef.current
          ? { ...prevSession, appendBase: cloneActiveDataset(core.datasetRef.current) }
          : prevSession;
      await runImportParse(nextSession, nextOpts);
    },
    [core, runImportParse],
  );

  const doDownload = useCallback(
    (base64: string, mime: string, filename: string) => {
      if (onDownloadFile) onDownloadFile(base64, mime, filename);
      else triggerBase64Download(base64, mime, filename);
    },
    [onDownloadFile],
  );

  const exportXlsx = useCallback(async (): Promise<boolean> => {
    if (!core.hostApi) {
      core.reportError(t("dataMerge.error.noHostApi"));
      return false;
    }
    const current = core.datasetRef.current;
    if (!current) {
      core.reportError(t("dataMerge.error.noDataset"));
      return false;
    }
    core.setBusy(true);
    core.setErrorMessage(null);
    try {
      const view = evaluateDatasetView(current.data, core.viewFilterRef.current);
      const res = await core.hostApi.exportDatasetXlsx({
        columns: [...current.data.columns],
        rows: view.visibleRows.map((item) => [...item.values]),
      });
      doDownload(
        res.xlsx_base64,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        sanitizeExportFilename(current.name, ".xlsx"),
      );
      core.notify(t("dataMerge.toast.exported"));
      return true;
    } catch (err) {
      core.reportError(err);
      return false;
    } finally {
      core.setBusy(false);
    }
  }, [core, doDownload]);

  const exportCsv = useCallback(
    async (safe: boolean): Promise<boolean> => {
      if (!core.hostApi) {
        core.reportError(t("dataMerge.error.noHostApi"));
        return false;
      }
      const current = core.datasetRef.current;
      if (!current) {
        core.reportError(t("dataMerge.error.noDataset"));
        return false;
      }
      if (!safe) {
        const ok = await core.askConfirm({
          title: t("dataMerge.confirm.rawCsvTitle"),
          message: t("dataMerge.confirm.rawCsvMsg"),
          confirmLabel: t("dataMerge.confirm.export"),
        });
        if (!ok) return false;
      }
      core.setBusy(true);
      core.setErrorMessage(null);
      try {
        const view = evaluateDatasetView(current.data, core.viewFilterRef.current);
        const res = await core.hostApi.exportDatasetCsv({
          columns: [...current.data.columns],
          rows: view.visibleRows.map((item) => [...item.values]),
          safe,
        });
        doDownload(
          res.csv_base64,
          "text/csv;charset=utf-8",
          sanitizeExportFilename(current.name, ".csv"),
        );
        core.notify(t("dataMerge.toast.exported"));
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      } finally {
        core.setBusy(false);
      }
    },
    [core, doDownload],
  );

  return {
    savedDatasets,
    loadingSaved,
    importOptions,
    uploadSession,
    clearUploadSession,
    refreshSavedDatasets,
    openSavedDataset,
    saveDataset,
    deleteSavedDataset,
    createEmptyDataset,
    clearDataset,
    setDatasetName,
    importFile,
    updateImportOptions,
    exportXlsx,
    exportCsv,
  };
}
