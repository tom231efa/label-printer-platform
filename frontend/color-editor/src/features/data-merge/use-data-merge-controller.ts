import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  selectUnifiedCanRedo,
  selectUnifiedCanUndo,
  selectUnifiedDocument,
  selectUnifiedSelectedIds,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import type {
  CommitDatasetOptions,
  ConfirmPromptOptions,
  ControllerCoreBridge,
  DataMergeController,
  UseDataMergeControllerOptions,
} from "./controller-types.ts";
import {
  cloneActiveDataset,
  DATA_MERGE_HISTORY_CHANNEL,
  type DataHistoryColumnRenameMeta,
  type DataHistorySnapshot,
  evaluateDatasetViewWithPinnedRow,
  formatDataMergeError,
  fromActiveDatasetSnapshot,
  historyLimitForDataset,
  type PinnedInsertedRow,
  parseInitialViewState,
  toActiveDatasetSnapshot,
  toHostViewState,
} from "./controller-utils.ts";
import {
  EMPTY_VIEW_FILTER,
  evaluateDatasetView,
  getAllDatasetFieldNames,
  normalizeDataSorts,
  normalizeEditableDataset,
  parseDatasetViewState,
  toHostDatasetData,
} from "./mono-data-bridge.ts";
import type {
  ActiveDatasetState,
  AutoMatchMode,
  DataMergeConfirmState,
  DataMergeDialogTab,
  DataMergeDraftSnapshot,
  DataMergeFieldOption,
  DataMergeViewFilterState,
} from "./types.ts";
import { useDataMergeEdits } from "./use-data-merge-edits.ts";
import { useDataMergeIo } from "./use-data-merge-io.ts";
import {
  applyV3AutoMatch,
  buildCanvasDataContext,
  insertFieldPlaceholderInStore,
  resolveV3AutoMatchScope,
  syncV3RenamedColumn,
} from "./v3-document-binding.ts";

export type { DataMergeController, UseDataMergeControllerOptions } from "./controller-types.ts";

export function useDataMergeController({
  store = unifiedEditorStore,
  hostApi = null,
  eventBus = null,
  initialDataset = null,
  initialView = null,
  initialPreviewRow = 0,
  defaultDataBarOpen = false,
  documentSessionKey,
  onOpenDataPage,
  onDownloadFile,
  onNotify,
  onError,
}: UseDataMergeControllerOptions = {}): DataMergeController {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const canUndoUnified = useUnifiedEditorStore(selectUnifiedCanUndo, store);
  const canRedoUnified = useUnifiedEditorStore(selectUnifiedCanRedo, store);

  const resolvedSeedDataset = useMemo(
    () => fromActiveDatasetSnapshot(initialDataset ?? eventBus?.getActiveDataset() ?? null),
    [eventBus, initialDataset],
  );

  const [dataset, setDatasetState] = useState<ActiveDatasetState | null>(() => resolvedSeedDataset);
  const [dirty, setDirty] = useState<boolean>(() => Boolean(initialDataset?.dirty));
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [viewFilter, setViewFilterRaw] = useState<DataMergeViewFilterState>(() =>
    parseInitialViewState(initialView ?? eventBus?.getDatasetView(), resolvedSeedDataset),
  );
  const [previewRow, setPreviewRowState] = useState<number>(() =>
    Math.max(0, Math.trunc(initialPreviewRow ?? eventBus?.getPreviewRow() ?? 0)),
  );
  const [selectedSourceRows, setSelectedSourceRows] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [pinnedRow, setPinnedRowState] = useState<PinnedInsertedRow | null>(null);
  const [historyEpoch, setHistoryEpoch] = useState(0);
  const [dataBarOpen, setDataBarOpen] = useState(
    () =>
      defaultDataBarOpen || (initialDataset === undefined && Boolean(eventBus?.getActiveDataset())),
  );
  const [dialogOpen, setDialogOpen] = useState(false);
  const [dialogTab, setDialogTab] = useState<DataMergeDialogTab>("dataset");
  const [confirmState, setConfirmState] = useState<DataMergeConfirmState | null>(null);

  const datasetRef = useRef(dataset);
  datasetRef.current = dataset;
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;
  const viewFilterRef = useRef(viewFilter);
  viewFilterRef.current = viewFilter;
  const previewRowRef = useRef(previewRow);
  previewRowRef.current = previewRow;
  const pinnedRowRef = useRef(pinnedRow);
  pinnedRowRef.current = pinnedRow;
  const onNotifyRef = useRef(onNotify);
  onNotifyRef.current = onNotify;
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;
  const clearUploadRef = useRef<() => void>(() => {});
  const historyTruncationNotifiedRef = useRef(false);
  const hadHistoryEntriesRef = useRef(
    store.getState().past.length > 0 || store.getState().future.length > 0,
  );

  useEffect(() => {
    void documentSessionKey;
    historyTruncationNotifiedRef.current = false;
  }, [documentSessionKey]);

  useEffect(() => {
    return store.subscribe((state) => {
      const hasEntries = state.past.length > 0 || state.future.length > 0;
      if (hadHistoryEntriesRef.current && !hasEntries) {
        historyTruncationNotifiedRef.current = false;
      }
      hadHistoryEntriesRef.current = hasEntries;
    });
  }, [store]);

  const activeSequenceField = doc.sequence.enabled ? doc.sequence.field : null;
  const activeSequenceFieldRef = useRef(activeSequenceField);
  activeSequenceFieldRef.current = activeSequenceField;

  const reportError = useCallback((err: unknown) => {
    const msg = typeof err === "string" ? err : formatDataMergeError(err);
    setErrorMessage(msg);
    onErrorRef.current?.(msg);
  }, []);

  const notify = useCallback((msg: string, kind?: "ok" | "info" | "warn") => {
    setErrorMessage(null);
    if (kind === undefined) {
      onNotifyRef.current?.(msg);
    } else {
      onNotifyRef.current?.(msg, kind);
    }
  }, []);

  const clearError = useCallback(() => setErrorMessage(null), []);

  const setPinnedRow = useCallback((next: PinnedInsertedRow | null) => {
    pinnedRowRef.current = next;
    setPinnedRowState(next);
  }, []);

  const setViewFilter = useCallback(
    (updater: (prev: DataMergeViewFilterState) => DataMergeViewFilterState) => {
      const next = updater(viewFilterRef.current);
      viewFilterRef.current = next;
      pinnedRowRef.current = null;
      setPinnedRowState(null);
      setViewFilterRaw(next);
    },
    [],
  );

  const emitBusDataset = useCallback(
    (nextDs: ActiveDatasetState | null, nextDirty: boolean, nextView: DataMergeViewFilterState) => {
      eventBus?.setActiveDataset(toActiveDatasetSnapshot(nextDs, nextDirty), {
        view: toHostViewState(nextView, previewRowRef.current),
        source: "editor",
      });
    },
    [eventBus],
  );

  // Sync inbound changes from `#data` or shell via the host event bus.
  useEffect(() => {
    if (!eventBus) return;
    const offDataset = eventBus.on("dataset:changed", (payload) => {
      if (payload.source === "editor") return;
      const nextDs = fromActiveDatasetSnapshot(payload.dataset);
      const nextDirty = Boolean(payload.dataset?.dirty);
      datasetRef.current = nextDs;
      dirtyRef.current = nextDirty;
      setDatasetState(nextDs);
      if (payload.source === "data-view" && nextDs !== null) {
        setDataBarOpen(true);
      }
      setDirty(nextDirty);
      setSelectedSourceRows(new Set());
      setPinnedRow(null);
      store.getState().pruneCompanionHistory(DATA_MERGE_HISTORY_CHANNEL);
      clearUploadRef.current();
      if (payload.view !== undefined) {
        const fields = nextDs ? getAllDatasetFieldNames(nextDs.data) : [];
        const parsedView = parseDatasetViewState(payload.view, fields);
        viewFilterRef.current = parsedView;
        setViewFilterRaw(parsedView);
        if (typeof payload.view?.preview_row === "number") {
          const nextRow = Math.max(0, Math.trunc(payload.view.preview_row));
          previewRowRef.current = nextRow;
          setPreviewRowState(nextRow);
        }
      } else if (!nextDs) {
        viewFilterRef.current = EMPTY_VIEW_FILTER;
        previewRowRef.current = 0;
        setViewFilterRaw(EMPTY_VIEW_FILTER);
        setPreviewRowState(0);
      }
    });
    const offRow = eventBus.on("dataset:preview-row", (payload) => {
      if (payload.source === "editor") return;
      const nextRow = Math.max(0, Math.trunc(payload.rowIndex));
      previewRowRef.current = nextRow;
      setPreviewRowState(nextRow);
    });
    const offRename = eventBus.on("dataset:column-renamed", (payload) => {
      if (payload.source === "editor") return;
      syncV3RenamedColumn(store, payload.oldName, payload.newName);
    });
    return () => {
      offDataset();
      offRow();
      offRename();
    };
  }, [eventBus, setPinnedRow, store]);

  const dataView = useMemo(
    () => evaluateDatasetViewWithPinnedRow(dataset?.data ?? null, viewFilter, pinnedRow),
    [dataset, pinnedRow, viewFilter],
  );

  const allFields = useMemo(() => getAllDatasetFieldNames(dataset?.data ?? null), [dataset]);

  const bindingFields = useMemo(() => {
    const list = [...allFields];
    if (activeSequenceField && !list.includes(activeSequenceField)) {
      list.push(activeSequenceField);
    }
    return list;
  }, [allFields, activeSequenceField]);

  const previewInfo = useMemo(
    () => buildCanvasDataContext(doc, dataView.visibleRows, previewRow, dataset !== null),
    [doc, dataView.visibleRows, previewRow, dataset],
  );

  const fieldOptions = useMemo<readonly DataMergeFieldOption[]>(() => {
    const sampleRow = previewInfo.context.row;
    const cols = dataset?.data.columns ?? [];
    const joints = dataset?.data.joint_fields ?? [];
    const options: DataMergeFieldOption[] = cols.map((name) => ({
      name,
      kind: "column",
      ...(sampleRow[name] ? { sample: sampleRow[name] } : {}),
    }));
    for (const jf of joints) {
      if (!cols.includes(jf.name)) {
        options.push({
          name: jf.name,
          kind: "joint",
          ...(sampleRow[jf.name] ? { sample: sampleRow[jf.name] } : {}),
        });
      }
    }
    if (activeSequenceField && !options.some((item) => item.name === activeSequenceField)) {
      options.push({ name: activeSequenceField, kind: "sequence" });
    }
    return options;
  }, [dataset, previewInfo.context.row, activeSequenceField]);

  const setPreviewRowSync = useCallback(
    (index: number) => {
      const next = Math.max(0, Math.trunc(index));
      previewRowRef.current = next;
      setPreviewRowState(next);
      eventBus?.setPreviewRow(next, "editor");
    },
    [eventBus],
  );

  const captureDataSnapshot = useCallback(
    (overrides?: Partial<DataHistorySnapshot>): DataHistorySnapshot => ({
      dataset:
        overrides && "dataset" in overrides
          ? cloneActiveDataset(overrides.dataset ?? null)
          : cloneActiveDataset(datasetRef.current),
      dirty: overrides?.dirty ?? dirtyRef.current,
      viewFilter: structuredClone(overrides?.viewFilter ?? viewFilterRef.current),
      previewRow: overrides?.previewRow ?? previewRowRef.current,
      ...(overrides?.columnRename !== undefined ? { columnRename: overrides.columnRename } : {}),
    }),
    [],
  );

  const buildCompanionPayload = useCallback(
    (
      before: DataHistorySnapshot,
      after: DataHistorySnapshot,
      columnRename: DataHistoryColumnRenameMeta | null = null,
    ) => {
      const limitBefore = historyLimitForDataset(before.dataset?.data);
      const limitAfter = historyLimitForDataset(after.dataset?.data);
      const maxChannelEntries =
        limitBefore !== undefined && limitAfter !== undefined
          ? Math.min(limitBefore, limitAfter)
          : (limitBefore ?? limitAfter);
      const nextAfter: DataHistorySnapshot = columnRename ? { ...after, columnRename } : after;
      return {
        channel: DATA_MERGE_HISTORY_CHANNEL,
        before,
        after: nextAfter,
        ...(maxChannelEntries !== undefined ? { maxChannelEntries } : {}),
      };
    },
    [],
  );

  const recordDataHistory = useCallback(
    (
      before: DataHistorySnapshot,
      after: DataHistorySnapshot,
      columnRename: DataHistoryColumnRenameMeta | null = null,
    ) => {
      store.getState().pushCompanionHistory(buildCompanionPayload(before, after, columnRename));
    },
    [buildCompanionPayload, store],
  );

  const attachDataHistoryToTransaction = useCallback(
    (
      before: DataHistorySnapshot,
      after: DataHistorySnapshot,
      columnRename: DataHistoryColumnRenameMeta | null = null,
    ) => {
      store
        .getState()
        .attachTransactionCompanion(buildCompanionPayload(before, after, columnRename));
    },
    [buildCompanionPayload, store],
  );

  const askConfirm = useCallback(
    (opts: ConfirmPromptOptions): Promise<boolean> =>
      new Promise((resolve) => {
        setConfirmState({
          title: opts.title,
          message: opts.message,
          confirmLabel: opts.confirmLabel,
          danger: opts.danger,
          onConfirm: () => {
            setConfirmState(null);
            resolve(true);
          },
          onCancel: () => {
            setConfirmState(null);
            resolve(false);
          },
        });
      }),
    [],
  );

  const confirmReplaceIfDirty = useCallback(async (): Promise<boolean> => {
    if (!dirtyRef.current) return true;
    return askConfirm({
      title: t("dataMerge.confirm.unsavedTitle"),
      message: t("dataMerge.confirm.unsavedMsg"),
      confirmLabel: t("dataMerge.confirm.continue"),
      danger: true,
    });
  }, [askConfirm]);

  const commitDatasetUpdate = useCallback(
    (nextDataset: ActiveDatasetState | null, options: CommitDatasetOptions = {}) => {
      const nextDirty = options.nextDirty ?? Boolean(nextDataset);
      const nextFields = nextDataset ? getAllDatasetFieldNames(nextDataset.data) : [];
      const rawView = options.nextView ?? viewFilterRef.current;
      const cleanedView: DataMergeViewFilterState = nextDataset
        ? {
            ...rawView,
            filters: rawView.filters.filter((f) => nextFields.includes(f.field)),
            sorts: normalizeDataSorts(rawView.sorts, nextFields),
          }
        : EMPTY_VIEW_FILTER;

      datasetRef.current = nextDataset;
      dirtyRef.current = nextDirty;
      viewFilterRef.current = cleanedView;
      if (!nextDataset) {
        previewRowRef.current = 0;
      }

      setDatasetState(nextDataset);
      setDirty(nextDirty);
      setViewFilterRaw(cleanedView);
      if (options.pruneHistory) {
        store.getState().pruneCompanionHistory(DATA_MERGE_HISTORY_CHANNEL);
      }
      if (options.clearSelection || options.pruneHistory || !nextDataset) {
        setPinnedRow(null);
      }
      if (options.clearSelection) setSelectedSourceRows(new Set());
      if (options.clearUpload) clearUploadRef.current();
      if (!nextDataset) setPreviewRowState(0);
      emitBusDataset(nextDataset, nextDirty, cleanedView);
    },
    [emitBusDataset, setPinnedRow, store],
  );

  const applyHistorySnapshotRef = useRef<
    (
      snapshot: DataHistorySnapshot,
      direction: "undo" | "redo",
      columnRename: DataHistoryColumnRenameMeta | null,
    ) => void
  >(() => {});
  applyHistorySnapshotRef.current = (snapshot, direction, columnRename) => {
    const nextDs = cloneActiveDataset(snapshot.dataset);
    const nextView = structuredClone(snapshot.viewFilter);
    const evaluated = evaluateDatasetView(nextDs?.data ?? null, nextView);
    const restoredRow =
      evaluated.visibleRows.length <= 0
        ? 0
        : Math.max(0, Math.min(evaluated.visibleRows.length - 1, Math.trunc(snapshot.previewRow)));

    previewRowRef.current = restoredRow;
    setPreviewRowState(restoredRow);
    eventBus?.setPreviewRow(restoredRow, "editor");

    commitDatasetUpdate(nextDs, {
      nextDirty: snapshot.dirty,
      nextView,
      clearSelection: true,
      clearUpload: true,
    });

    const activeRow = evaluated.visibleRows[restoredRow]?.row;
    store.getState().setTextMeasureContext({
      row: activeRow ? { ...activeRow } : {},
      sequence: store.getState().document.sequence,
      index: restoredRow,
    });

    if (columnRename) {
      const [src, dst] =
        direction === "undo"
          ? [columnRename.newName, columnRename.oldName]
          : [columnRename.oldName, columnRename.newName];
      eventBus?.notifyColumnRenamed(src, dst, {
        datasetId: nextDs?.id ?? null,
        source: "editor",
      });
    }
    setHistoryEpoch((prev) => prev + 1);
  };

  useEffect(() => {
    return store
      .getState()
      .registerHistoryChannel<DataHistorySnapshot>(DATA_MERGE_HISTORY_CHANNEL, {
        applySnapshot(snapshot, direction, payload) {
          applyHistorySnapshotRef.current(snapshot, direction, payload.after.columnRename ?? null);
        },
        onTruncated(info) {
          if (historyTruncationNotifiedRef.current) return;
          historyTruncationNotifiedRef.current = true;
          onNotifyRef.current?.(
            t("dataMerge.toast.historyTruncated", { count: info.retainedEntries }),
            "info",
          );
        },
      });
  }, [store]);

  const coreBridge = useMemo<ControllerCoreBridge>(
    () => ({
      store,
      hostApi,
      eventBus,
      datasetRef,
      dirtyRef,
      viewFilterRef,
      previewRowRef,
      activeSequenceFieldRef,
      selectedSourceRows,
      dataView,
      setBusy,
      setErrorMessage,
      setPreviewRowState,
      setPreviewRowSync,
      setPinnedRow,
      setViewFilter,
      emitBusDataset,
      commitDatasetUpdate,
      captureDataSnapshot,
      recordDataHistory,
      attachDataHistoryToTransaction,
      askConfirm,
      confirmReplaceIfDirty,
      reportError,
      notify,
    }),
    [
      askConfirm,
      attachDataHistoryToTransaction,
      captureDataSnapshot,
      commitDatasetUpdate,
      confirmReplaceIfDirty,
      dataView,
      emitBusDataset,
      eventBus,
      hostApi,
      notify,
      recordDataHistory,
      reportError,
      selectedSourceRows,
      setPinnedRow,
      setPreviewRowSync,
      setViewFilter,
      store,
    ],
  );

  const io = useDataMergeIo({ core: coreBridge, onDownloadFile });
  clearUploadRef.current = io.clearUploadSession;
  const edits = useDataMergeEdits(coreBridge);

  const releasePinnedRow = useCallback(
    (focusSourceIndex?: number | null) => {
      const prevPinned = pinnedRowRef.current;
      if (!prevPinned) return;
      pinnedRowRef.current = null;
      setPinnedRowState(null);
      const ds = datasetRef.current;
      const evaluated = evaluateDatasetView(ds?.data ?? null, viewFilterRef.current);
      const count = evaluated.visibleRows.length;
      if (count <= 0) {
        setPreviewRowSync(0);
        return;
      }
      if (typeof focusSourceIndex === "number") {
        const targetIdx = evaluated.visibleRows.findIndex(
          (entry) => entry.sourceIndex === focusSourceIndex,
        );
        if (targetIdx >= 0) {
          setPreviewRowSync(targetIdx);
          return;
        }
      }
      const pinnedIdx = evaluated.visibleRows.findIndex(
        (entry) => entry.sourceIndex === prevPinned.sourceIndex,
      );
      if (pinnedIdx >= 0) {
        setPreviewRowSync(pinnedIdx);
      } else {
        setPreviewRowSync(Math.max(0, Math.min(count - 1, previewRowRef.current)));
      }
    },
    [setPreviewRowSync],
  );

  const setPreviewRow = useCallback(
    (index: number) => {
      const activePinned = pinnedRowRef.current;
      if (activePinned) {
        const currentView = evaluateDatasetViewWithPinnedRow(
          datasetRef.current?.data ?? null,
          viewFilterRef.current,
          activePinned,
        );
        const clampedCurrent =
          currentView.visibleRows.length <= 0
            ? 0
            : Math.max(0, Math.min(currentView.visibleRows.length - 1, Math.trunc(index)));
        const targetEntry = currentView.visibleRows[clampedCurrent];
        if (targetEntry && targetEntry.sourceIndex !== activePinned.sourceIndex) {
          releasePinnedRow(targetEntry.sourceIndex);
          return;
        }
      }
      const clamped =
        previewInfo.totalRecords <= 0
          ? 0
          : Math.max(0, Math.min(previewInfo.totalRecords - 1, Math.trunc(index)));
      previewRowRef.current = clamped;
      setPreviewRowState(clamped);
      eventBus?.setPreviewRow(clamped, "editor");
    },
    [eventBus, previewInfo.totalRecords, releasePinnedRow],
  );

  const stepPreviewRow = useCallback(
    (delta: number) => {
      setPreviewRow(previewInfo.clampedRow + delta);
    },
    [previewInfo.clampedRow, setPreviewRow],
  );

  const undoData = useCallback(() => {
    store.getState().undo();
  }, [store]);

  const redoData = useCallback(() => {
    store.getState().redo();
  }, [store]);

  const insertField = useCallback(
    (fieldName: string): boolean => {
      const res = insertFieldPlaceholderInStore(store, fieldName);
      if (!res.ok) {
        reportError(t("dataMerge.error.actionFailed"));
        return false;
      }
      notify(t("dataMerge.toast.fieldInserted"));
      return true;
    },
    [notify, reportError, store],
  );

  const autoMatch = useCallback(
    (mode: AutoMatchMode): boolean => {
      if (allFields.length === 0) {
        reportError(t("dataMerge.error.noFields"));
        return false;
      }
      try {
        const res = applyV3AutoMatch(store, allFields, mode);
        if (res.matchedCount === 0) {
          notify(t("dataMerge.toast.autoMatchNone"));
          return false;
        }
        notify(t("dataMerge.toast.autoMatched", { count: res.matchedCount }));
        return true;
      } catch (err) {
        reportError(err);
        return false;
      }
    },
    [allFields, notify, reportError, store],
  );

  const isAutoMatchScoped = useCallback(
    () => resolveV3AutoMatchScope(doc, selectedIds).scoped,
    [doc, selectedIds],
  );

  const getDraftSnapshot = useCallback((): DataMergeDraftSnapshot => {
    const current = datasetRef.current;
    return {
      dataset: current
        ? {
            id: current.id,
            revision: current.revision,
            name: current.name,
            data: toHostDatasetData(current.data),
          }
        : null,
      data_view: toHostViewState(viewFilterRef.current, previewRowRef.current),
      preview_row: previewRowRef.current,
    };
  }, []);

  const restoreDraftSnapshot = useCallback(
    (snapshot: Partial<DataMergeDraftSnapshot> | null) => {
      historyTruncationNotifiedRef.current = false;
      const nextDs = snapshot?.dataset
        ? {
            id: snapshot.dataset.id ?? null,
            revision: snapshot.dataset.revision ?? null,
            name: snapshot.dataset.name || t("dataMerge.ds.defaultName"),
            data: normalizeEditableDataset(snapshot.dataset.data),
          }
        : null;
      const fields = nextDs ? getAllDatasetFieldNames(nextDs.data) : [];
      const nextView = nextDs
        ? parseDatasetViewState(snapshot?.data_view, fields)
        : EMPTY_VIEW_FILTER;
      const nextRow =
        typeof snapshot?.preview_row === "number" && Number.isInteger(snapshot.preview_row)
          ? Math.max(0, snapshot.preview_row)
          : 0;
      previewRowRef.current = nextRow;
      commitDatasetUpdate(nextDs, {
        nextDirty: Boolean(nextDs),
        nextView,
        pruneHistory: true,
        clearSelection: true,
        clearUpload: true,
      });
      setPreviewRowState(nextRow);
    },
    [commitDatasetUpdate],
  );

  const openDialog = useCallback(
    (tab: DataMergeDialogTab = "dataset") => {
      setDialogTab(tab);
      setDialogOpen(true);
      if (hostApi) void io.refreshSavedDatasets();
    },
    [hostApi, io],
  );

  const closeDialog = useCallback(() => setDialogOpen(false), []);
  const toggleDataBar = useCallback(() => setDataBarOpen((prev) => !prev), []);
  const openDataPage = useCallback(() => {
    onOpenDataPage?.();
  }, [onOpenDataPage]);

  return {
    dataset,
    dirty,
    savedDatasets: io.savedDatasets,
    loadingSaved: io.loadingSaved,
    busy,
    errorMessage,
    viewFilter,
    dataView,
    allFields,
    bindingFields,
    fieldOptions,
    previewRow: previewInfo.clampedRow,
    totalRecords: previewInfo.totalRecords,
    previewRecordText: previewInfo.summaryText,
    canvasDataContext: previewInfo.context,
    selectedSourceRows,
    pinnedSourceRow: pinnedRow?.sourceIndex ?? null,
    canUndoData: canUndoUnified,
    canRedoData: canRedoUnified,
    historyEpoch,
    importOptions: io.importOptions,
    uploadSession: io.uploadSession,
    dataBarOpen,
    dialogOpen,
    dialogTab,
    confirmState,
    clearError,
    setDataBarOpen,
    toggleDataBar,
    openDialog,
    closeDialog,
    setDialogTab,
    openDataPage,
    refreshSavedDatasets: io.refreshSavedDatasets,
    openSavedDataset: io.openSavedDataset,
    saveDataset: io.saveDataset,
    deleteSavedDataset: io.deleteSavedDataset,
    createEmptyDataset: io.createEmptyDataset,
    clearDataset: io.clearDataset,
    setDatasetName: io.setDatasetName,
    importFile: io.importFile,
    updateImportOptions: io.updateImportOptions,
    exportXlsx: io.exportXlsx,
    exportCsv: io.exportCsv,
    setPreviewRow,
    stepPreviewRow,
    setSelectedSourceRows,
    ...edits,
    releasePinnedRow,
    undoData,
    redoData,
    insertField,
    autoMatch,
    isAutoMatchScoped,
    getDraftSnapshot,
    restoreDraftSnapshot,
  };
}
