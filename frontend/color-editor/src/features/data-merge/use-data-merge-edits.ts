import { useCallback } from "react";
import { t } from "../../i18n/index.ts";
import type { ControllerCoreBridge } from "./controller-types.ts";
import {
  computeColumnTransformPreview,
  evaluateDatasetViewWithPinnedRow,
  formatDataMergeError,
  type PinnedInsertedRow,
  type PinnedRowPlacement,
} from "./controller-utils.ts";
import {
  applyDatasetMarkAction,
  assertEditableDatasetLimits,
  cleanDatasetData,
  cloneEditableDataset,
  deleteDatasetColumn,
  deleteDatasetRows,
  evaluateDatasetView,
  fillDatasetColumnWithSequence,
  getAllDatasetFieldNames,
  insertDatasetColumn,
  insertDatasetRow,
  normalizeDataSorts,
  renameDatasetColumn,
  updateDatasetCell,
  validateDataFilter,
  validateDataJointField,
} from "./mono-data-bridge.ts";
import type {
  ActiveDatasetState,
  DataCleanKind,
  DataFilterCondition,
  DataMarkAction,
  DataMergeViewFilterState,
  DataSequenceFillInput,
  DatasetJointField,
  DataTransformOperation,
  DataTransformPreview,
} from "./types.ts";
import { countV3FieldReferences, syncV3RenamedColumn } from "./v3-document-binding.ts";

export interface DataMergeEditActions {
  readonly setQuery: (query: string) => void;
  readonly setSearchMatchCase: (enabled: boolean) => void;
  readonly setSearchExactField: (enabled: boolean) => void;
  readonly setFilters: (filters: readonly DataFilterCondition[]) => void;
  readonly addFilter: () => void;
  readonly updateFilter: (index: number, next: DataFilterCondition) => string | null;
  readonly removeFilter: (index: number) => void;
  readonly clearFilters: () => void;
  readonly setSortColumn: (level: number, column: string) => void;
  readonly toggleSortDirection: (level: number) => void;
  readonly applyMark: (action: DataMarkAction) => void;
  readonly toggleRowMark: (sourceIndex: number, marked: boolean) => void;
  readonly insertRow: (
    index?: number | null,
    placement?: PinnedRowPlacement,
  ) => { readonly sourceIndex: number; readonly visibleIndex: number } | null;
  readonly deleteSelectedRows: (indices?: readonly number[]) => number;
  readonly insertColumn: (options?: {
    readonly index?: number | null;
    readonly name?: string | null;
  }) => { readonly columnIndex: number; readonly columnName: string } | null;
  readonly deleteColumn: (colIndex: number) => boolean;
  readonly renameColumn: (colIndex: number, rawNewName: string) => boolean;
  readonly updateCell: (sourceIndex: number, colIndex: number, value: string) => void;
  readonly applyClean: (kind: DataCleanKind) => void;
  readonly previewTransform: (
    columnName: string,
    operation: DataTransformOperation,
    first: string,
    second: string,
  ) => DataTransformPreview | null;
  readonly applyTransform: (preview: DataTransformPreview) => void;
  readonly applySequenceFill: (input: DataSequenceFillInput) => void;
  readonly saveJointField: (field: DatasetJointField, previousName?: string | null) => void;
  readonly deleteJointField: (name: string) => void;
}

/**
 * Dataset editing, view filtering/sorting, marking, cleaning, batch transforms,
 * sequence column fill, and joint-field mutations sub-hook.
 */
export function useDataMergeEdits(core: ControllerCoreBridge): DataMergeEditActions {
  const updateViewFilter = useCallback(
    (updater: (prev: DataMergeViewFilterState) => DataMergeViewFilterState) => {
      core.setViewFilter((prev) => {
        const next = updater(prev);
        core.emitBusDataset(core.datasetRef.current, core.dirtyRef.current, next);
        return next;
      });
    },
    [core],
  );

  const setQuery = useCallback(
    (query: string) => updateViewFilter((prev) => ({ ...prev, query })),
    [updateViewFilter],
  );

  const setSearchMatchCase = useCallback(
    (search_match_case: boolean) => updateViewFilter((prev) => ({ ...prev, search_match_case })),
    [updateViewFilter],
  );

  const setSearchExactField = useCallback(
    (search_exact_field: boolean) => updateViewFilter((prev) => ({ ...prev, search_exact_field })),
    [updateViewFilter],
  );

  const setFilters = useCallback(
    (filters: readonly DataFilterCondition[]) =>
      updateViewFilter((prev) => ({ ...prev, filters: [...filters] })),
    [updateViewFilter],
  );

  const addFilter = useCallback(() => {
    const fields = getAllDatasetFieldNames(core.datasetRef.current?.data ?? null);
    if (fields.length === 0) return;
    const nextRule: DataFilterCondition = {
      field: fields[0] ?? "",
      operator: "contains",
      value: "",
      compare: "auto",
      case_sensitive: false,
    };
    updateViewFilter((prev) => ({ ...prev, filters: [...prev.filters, nextRule] }));
  }, [core, updateViewFilter]);

  const updateFilter = useCallback(
    (index: number, next: DataFilterCondition): string | null => {
      try {
        const normalized = validateDataFilter(next);
        updateViewFilter((prev) => ({
          ...prev,
          filters: prev.filters.map((item, idx) => (idx === index ? normalized : item)),
        }));
        return null;
      } catch (err) {
        return formatDataMergeError(err);
      }
    },
    [updateViewFilter],
  );

  const removeFilter = useCallback(
    (index: number) =>
      updateViewFilter((prev) => ({
        ...prev,
        filters: prev.filters.filter((_, idx) => idx !== index),
      })),
    [updateViewFilter],
  );

  const clearFilters = useCallback(
    () => updateViewFilter((prev) => ({ ...prev, filters: [] })),
    [updateViewFilter],
  );

  const setSortColumn = useCallback(
    (level: number, column: string) => {
      const fields = getAllDatasetFieldNames(core.datasetRef.current?.data ?? null);
      updateViewFilter((prev) => {
        const next = [...prev.sorts];
        if (!column) next.splice(level, 1);
        else next[level] = { column, descending: Boolean(next[level]?.descending) };
        return { ...prev, sorts: normalizeDataSorts(next, fields) };
      });
    },
    [core, updateViewFilter],
  );

  const toggleSortDirection = useCallback(
    (level: number) => {
      updateViewFilter((prev) => ({
        ...prev,
        sorts: prev.sorts.map((item, idx) =>
          idx === level ? { ...item, descending: !item.descending } : item,
        ),
      }));
    },
    [updateViewFilter],
  );

  const applyMark = useCallback(
    (action: DataMarkAction) => {
      const current = core.datasetRef.current;
      if (!current) return;
      try {
        const view = evaluateDatasetView(current.data, core.viewFilterRef.current);
        const res = applyDatasetMarkAction(current.data, action, {
          visibleIndices: view.visibleRows.map((entry) => entry.sourceIndex),
          selectedIndices: [...core.selectedSourceRows],
        });
        if (res.changed === 0) {
          core.notify(t("dataMerge.toast.markUnchanged"));
          return;
        }
        const before = core.captureDataSnapshot();
        const nextData = cloneEditableDataset(current.data);
        nextData.marked = res.marked;
        core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.markUpdated", { count: res.changed }));
      } catch (err) {
        core.reportError(err);
      }
    },
    [core],
  );

  const toggleRowMark = useCallback(
    (sourceIndex: number, marked: boolean) => {
      const current = core.datasetRef.current;
      if (!current || sourceIndex < 0 || sourceIndex >= current.data.rows.length) return;
      const before = core.captureDataSnapshot();
      const nextData = cloneEditableDataset(current.data);
      nextData.marked[sourceIndex] = marked;
      core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true });
      core.recordDataHistory(before, core.captureDataSnapshot());
    },
    [core],
  );

  const insertRow = useCallback(
    (
      index: number | null = null,
      placement?: PinnedRowPlacement,
    ): { readonly sourceIndex: number; readonly visibleIndex: number } | null => {
      const current = core.datasetRef.current;
      if (!current) return null;
      try {
        let targetIdx = index;
        if (targetIdx == null && core.selectedSourceRows.size > 0) {
          targetIdx = Math.max(...core.selectedSourceRows) + 1;
        }
        const effectivePlacement: PinnedRowPlacement =
          placement ??
          (targetIdx == null || targetIdx >= current.data.rows.length ? "append" : "above");
        const res = insertDatasetRow(current.data, { index: targetIdx });
        const insertedSourceIndex = res.insertedIndices[0] ?? res.data.rows.length - 1;
        const pinned: PinnedInsertedRow = {
          sourceIndex: insertedSourceIndex,
          placement: effectivePlacement,
        };
        const nextView = evaluateDatasetViewWithPinnedRow(
          res.data,
          core.viewFilterRef.current,
          pinned,
        );
        const visibleIndex = nextView.visibleRows.findIndex(
          (entry) => entry.sourceIndex === insertedSourceIndex,
        );
        const before = core.captureDataSnapshot();
        core.setPinnedRow(pinned);
        if (visibleIndex >= 0) {
          core.setPreviewRowSync(visibleIndex);
        }
        core.commitDatasetUpdate({ ...current, data: res.data }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.rowInserted"));
        return { sourceIndex: insertedSourceIndex, visibleIndex };
      } catch (err) {
        core.reportError(err);
        return null;
      }
    },
    [core],
  );

  const deleteSelectedRows = useCallback(
    (indices?: readonly number[]): number => {
      const current = core.datasetRef.current;
      if (!current) return 0;
      const targets = indices ? [...indices] : [...core.selectedSourceRows];
      try {
        const res = deleteDatasetRows(current.data, targets);
        const nextVisibleLen = evaluateDatasetView(res.data, core.viewFilterRef.current).visibleRows
          .length;
        const before = core.captureDataSnapshot();
        const clampedPreview =
          nextVisibleLen <= 0 ? 0 : Math.min(core.previewRowRef.current, nextVisibleLen - 1);
        if (clampedPreview !== core.previewRowRef.current) {
          core.setPreviewRowSync(clampedPreview);
        }
        core.commitDatasetUpdate(
          { ...current, data: res.data },
          { nextDirty: true, clearSelection: true },
        );
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.rowsDeleted", { count: res.deletedCount }));
        return res.deletedCount;
      } catch (err) {
        core.reportError(err);
        return 0;
      }
    },
    [core],
  );

  const insertColumn = useCallback(
    (options?: {
      readonly index?: number | null;
      readonly name?: string | null;
    }): { readonly columnIndex: number; readonly columnName: string } | null => {
      const current = core.datasetRef.current;
      if (!current) return null;
      try {
        const res = insertDatasetColumn(current.data, {
          index: options?.index ?? null,
          name: options?.name ?? null,
          sequenceField: core.activeSequenceFieldRef.current,
        });
        const before = core.captureDataSnapshot();
        core.commitDatasetUpdate({ ...current, data: res.data }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.colAdded", { name: res.columnName }));
        return { columnIndex: res.columnIndex, columnName: res.columnName };
      } catch (err) {
        core.reportError(err);
        return null;
      }
    },
    [core],
  );

  const deleteColumn = useCallback(
    (colIndex: number): boolean => {
      const current = core.datasetRef.current;
      if (!current) return false;
      try {
        const targetName = current.data.columns[colIndex] ?? "";
        const affected = targetName
          ? countV3FieldReferences(core.store.getState().document, targetName)
          : 0;
        const res = deleteDatasetColumn(current.data, colIndex);
        const before = core.captureDataSnapshot();
        core.commitDatasetUpdate({ ...current, data: res.data }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(
          affected > 0
            ? t("dataMerge.toast.colDeletedRefs", { count: affected })
            : t("dataMerge.toast.colDeleted", { name: res.deletedName }),
        );
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      }
    },
    [core],
  );

  const renameColumn = useCallback(
    (colIndex: number, rawNewName: string): boolean => {
      const current = core.datasetRef.current;
      if (!current) return false;
      try {
        const res = renameDatasetColumn(
          current.data,
          colIndex,
          rawNewName,
          core.activeSequenceFieldRef.current,
        );
        if (!res.changed) return true;
        const before = core.captureDataSnapshot();
        const nextDataset: ActiveDatasetState = { ...current, data: res.data };
        const nextView: DataMergeViewFilterState = {
          ...core.viewFilterRef.current,
          filters: core.viewFilterRef.current.filters.map((f) =>
            f.field === res.oldName ? { ...f, field: res.newName } : f,
          ),
          sorts: core.viewFilterRef.current.sorts.map((s) =>
            s.column === res.oldName ? { ...s, column: res.newName } : s,
          ),
        };
        const after = core.captureDataSnapshot({
          dataset: nextDataset,
          dirty: true,
          viewFilter: nextView,
        });

        const startedTx = core.store.getState().beginTransaction("data-merge:rename-column");
        let syncRes: ReturnType<typeof syncV3RenamedColumn>;
        try {
          syncRes = syncV3RenamedColumn(core.store, res.oldName, res.newName);
          if (startedTx.ok) {
            core.attachDataHistoryToTransaction(before, after, {
              oldName: res.oldName,
              newName: res.newName,
            });
            core.store.getState().commitTransaction();
          } else {
            core.recordDataHistory(before, after, {
              oldName: res.oldName,
              newName: res.newName,
            });
          }
        } catch (txErr) {
          if (startedTx.ok) {
            core.store.getState().cancelTransaction();
          }
          throw txErr;
        }
        core.commitDatasetUpdate(nextDataset, { nextDirty: true, nextView });
        core.eventBus?.notifyColumnRenamed(res.oldName, res.newName, {
          datasetId: current.id,
          source: "editor",
        });
        const syncedCount = syncRes.updatedObjects + syncRes.updatedTableCells;
        if (syncRes.warnings.length > 0 && syncRes.warnings[0]) {
          core.notify(syncRes.warnings[0]);
        } else if (syncedCount > 0) {
          core.notify(t("dataMerge.toast.colRenamedSync", { count: syncedCount }));
        } else {
          core.notify(t("dataMerge.toast.colRenamed"));
        }
        return true;
      } catch (err) {
        core.reportError(err);
        return false;
      }
    },
    [core],
  );

  const updateCell = useCallback(
    (sourceIndex: number, colIndex: number, value: string) => {
      const current = core.datasetRef.current;
      if (!current) return;
      try {
        const before = core.captureDataSnapshot();
        const nextData = updateDatasetCell(current.data, sourceIndex, colIndex, value);
        core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
      } catch (err) {
        core.reportError(err);
      }
    },
    [core],
  );

  const applyClean = useCallback(
    (kind: DataCleanKind) => {
      const current = core.datasetRef.current;
      if (!current) {
        core.reportError(t("dataMerge.error.noDataset"));
        return;
      }
      const before = core.captureDataSnapshot();
      const res = cleanDatasetData(current.data, kind);
      core.commitDatasetUpdate(
        { ...current, data: res.data },
        { nextDirty: true, clearSelection: kind !== "trim" },
      );
      core.recordDataHistory(before, core.captureDataSnapshot());
      core.notify(
        kind === "trim"
          ? t("dataMerge.toast.cleanTrim")
          : t("dataMerge.toast.cleanRows", { count: res.removedCount }),
      );
    },
    [core],
  );

  const previewTransform = useCallback(
    (
      columnName: string,
      operation: DataTransformOperation,
      first: string,
      second: string,
    ): DataTransformPreview | null => {
      return computeColumnTransformPreview(
        core.datasetRef.current?.data ?? null,
        core.dataView.visibleRows,
        columnName,
        operation,
        first,
        second,
      );
    },
    [core],
  );

  const applyTransform = useCallback(
    (preview: DataTransformPreview) => {
      const current = core.datasetRef.current;
      if (!current || preview.changes.length === 0) return;
      try {
        const nextData = cloneEditableDataset(current.data);
        for (const item of preview.changes) {
          const row = nextData.rows[item.index];
          if (row) row[preview.column] = item.after;
        }
        assertEditableDatasetLimits(nextData);
        const before = core.captureDataSnapshot();
        core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.transformed", { count: preview.changes.length }));
      } catch (err) {
        core.reportError(err);
      }
    },
    [core],
  );

  const applySequenceFill = useCallback(
    (input: DataSequenceFillInput) => {
      try {
        const current = core.datasetRef.current;
        const res = fillDatasetColumnWithSequence(current?.data ?? null, {
          ...input,
          sequenceField: core.activeSequenceFieldRef.current,
        });
        const before = core.captureDataSnapshot();
        const nextDs: ActiveDatasetState = current
          ? { ...current, data: res.data }
          : {
              id: null,
              revision: null,
              name: t("dataMerge.ds.defaultName"),
              data: res.data,
            };
        core.commitDatasetUpdate(nextDs, { nextDirty: true, clearUpload: true });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.filled", { count: res.filledCount }));
      } catch (err) {
        core.reportError(err);
      }
    },
    [core],
  );

  const saveJointField = useCallback(
    (field: DatasetJointField, previousName: string | null = null) => {
      const current = core.datasetRef.current;
      if (!current) return;
      try {
        const validated = validateDataJointField(
          field,
          current.data.columns,
          current.data.joint_fields,
          core.activeSequenceFieldRef.current,
          previousName,
        );
        const before = core.captureDataSnapshot();
        const nextData = cloneEditableDataset(current.data);
        const idx = previousName
          ? nextData.joint_fields.findIndex((item) => item.name === previousName)
          : -1;
        if (idx >= 0) nextData.joint_fields[idx] = validated;
        else nextData.joint_fields.push(validated);
        const nextView: DataMergeViewFilterState =
          previousName && previousName !== validated.name
            ? {
                ...core.viewFilterRef.current,
                filters: core.viewFilterRef.current.filters.map((f) =>
                  f.field === previousName ? { ...f, field: validated.name } : f,
                ),
                sorts: core.viewFilterRef.current.sorts.map((s) =>
                  s.column === previousName ? { ...s, column: validated.name } : s,
                ),
              }
            : core.viewFilterRef.current;
        core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true, nextView });
        core.recordDataHistory(before, core.captureDataSnapshot());
        core.notify(t("dataMerge.toast.jointSaved"));
      } catch (err) {
        core.reportError(err);
      }
    },
    [core],
  );

  const deleteJointField = useCallback(
    (name: string) => {
      const current = core.datasetRef.current;
      if (!current) return;
      const before = core.captureDataSnapshot();
      const nextData = cloneEditableDataset(current.data);
      nextData.joint_fields = nextData.joint_fields.filter((item) => item.name !== name);
      core.commitDatasetUpdate({ ...current, data: nextData }, { nextDirty: true });
      core.recordDataHistory(before, core.captureDataSnapshot());
      core.notify(t("dataMerge.toast.jointDeleted"));
    },
    [core],
  );

  return {
    setQuery,
    setSearchMatchCase,
    setSearchExactField,
    setFilters,
    addFilter,
    updateFilter,
    removeFilter,
    clearFilters,
    setSortColumn,
    toggleSortDirection,
    applyMark,
    toggleRowMark,
    insertRow,
    deleteSelectedRows,
    insertColumn,
    deleteColumn,
    renameColumn,
    updateCell,
    applyClean,
    previewTransform,
    applyTransform,
    applySequenceFill,
    saveJointField,
    deleteJointField,
  };
}
