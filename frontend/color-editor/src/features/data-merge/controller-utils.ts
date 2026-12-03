import { t } from "../../i18n/index.ts";
import {
  cloneEditableDataset,
  evaluateDatasetView,
  normalizeEditableDataset,
  parseDatasetViewState,
  toHostDatasetData,
  transformCellValue,
} from "./mono-data-bridge.ts";
import type {
  ActiveDatasetSnapshot,
  ActiveDatasetState,
  DataImportOptions,
  DataMergeViewFilterState,
  DatasetViewState,
  DataTransformChangeItem,
  DataTransformOperation,
  DataTransformPreview,
  EditableDatasetPayload,
  EvaluatedDataView,
  EvaluatedDataViewRow,
} from "./types.ts";

export type PinnedRowPlacement = "above" | "below" | "append";

export interface PinnedInsertedRow {
  readonly sourceIndex: number;
  readonly placement: PinnedRowPlacement;
}

/**
 * Evaluates the filtered/sorted view while keeping a freshly inserted row temporarily visible
 * even if its blank/in-progress cells do not match the active search/filter rules yet.
 */
export function evaluateDatasetViewWithPinnedRow(
  data: EditableDatasetPayload | null | undefined,
  viewFilter: Partial<DataMergeViewFilterState>,
  pinnedRow: PinnedInsertedRow | null,
): EvaluatedDataView {
  const base = evaluateDatasetView(data, viewFilter);
  if (!pinnedRow || !data) return base;
  const target = base.allRows.find((entry) => entry.sourceIndex === pinnedRow.sourceIndex);
  if (!target || target.visible) return base;

  const promoted: EvaluatedDataViewRow = {
    ...target,
    visible: true,
    hidden: false,
  };

  let insertPos = base.visibleRows.length;
  if (pinnedRow.placement === "above") {
    const anchorIdx = base.visibleRows.findIndex(
      (entry) => entry.sourceIndex === pinnedRow.sourceIndex + 1,
    );
    if (anchorIdx >= 0) {
      insertPos = anchorIdx;
    } else if (base.activeSorts.length === 0) {
      const nextIdx = base.visibleRows.findIndex(
        (entry) => entry.sourceIndex > pinnedRow.sourceIndex,
      );
      insertPos = nextIdx >= 0 ? nextIdx : base.visibleRows.length;
    }
  } else if (pinnedRow.placement === "below") {
    const anchorIdx = base.visibleRows.findIndex(
      (entry) => entry.sourceIndex === pinnedRow.sourceIndex - 1,
    );
    if (anchorIdx >= 0) {
      insertPos = anchorIdx + 1;
    } else if (base.activeSorts.length === 0) {
      const nextIdx = base.visibleRows.findIndex(
        (entry) => entry.sourceIndex > pinnedRow.sourceIndex,
      );
      insertPos = nextIdx >= 0 ? nextIdx : base.visibleRows.length;
    }
  }

  const visibleRows = [
    ...base.visibleRows.slice(0, insertPos),
    promoted,
    ...base.visibleRows.slice(insertPos),
  ];
  const allRows = base.allRows.map((entry) =>
    entry.sourceIndex === pinnedRow.sourceIndex ? promoted : entry,
  );
  return {
    ...base,
    allRows,
    visibleRows,
    hiddenCount: Math.max(0, base.hiddenCount - 1),
    markedVisibleCount: base.markedVisibleCount + (promoted.marked ? 1 : 0),
  };
}

export const DATA_MERGE_HISTORY_CHANNEL = "data-merge" as const;

export interface DataHistoryColumnRenameMeta {
  readonly oldName: string;
  readonly newName: string;
}

export interface DataHistorySnapshot {
  readonly dataset: ActiveDatasetState | null;
  readonly dirty: boolean;
  readonly viewFilter: DataMergeViewFilterState;
  readonly previewRow: number;
  readonly columnRename?: DataHistoryColumnRenameMeta | null;
}

export const DEFAULT_IMPORT_OPTIONS: DataImportOptions = Object.freeze({
  mode: "replace",
  mismatch: "union",
  sheet: "",
  headerRow: 1,
  encoding: "utf-8",
  delimiter: "",
});

export function cloneActiveDataset(dataset: ActiveDatasetState | null): ActiveDatasetState | null {
  if (!dataset) return null;
  return {
    id: dataset.id,
    revision: dataset.revision,
    name: dataset.name,
    data: cloneEditableDataset(dataset.data),
  };
}

export function toActiveDatasetSnapshot(
  dataset: ActiveDatasetState | null,
  dirty: boolean,
): ActiveDatasetSnapshot | null {
  if (!dataset) return null;
  return {
    id: dataset.id,
    revision: dataset.revision,
    name: dataset.name,
    data: toHostDatasetData(dataset.data),
    dirty,
  };
}

export function fromActiveDatasetSnapshot(
  snapshot: ActiveDatasetSnapshot | null | undefined,
): ActiveDatasetState | null {
  if (
    !snapshot?.data ||
    !Array.isArray(snapshot.data.columns) ||
    !Array.isArray(snapshot.data.rows)
  ) {
    return null;
  }
  return {
    id: snapshot.id ?? null,
    revision: snapshot.revision ?? null,
    name: snapshot.name || t("dataMerge.ds.defaultName"),
    data: normalizeEditableDataset(snapshot.data),
  };
}

export function toHostViewState(
  view: DataMergeViewFilterState,
  previewRow: number,
): DatasetViewState {
  return {
    query: view.query,
    search_match_case: view.search_match_case,
    search_exact_field: view.search_exact_field,
    filters: view.filters.map((f) => ({ ...f })),
    sorts: view.sorts.map((s) => ({ ...s })),
    preview_row: previewRow,
  };
}

export function parseInitialViewState(
  raw: DatasetViewState | null | undefined,
  dataset: ActiveDatasetState | null,
): DataMergeViewFilterState {
  const fields = dataset
    ? [...dataset.data.columns, ...dataset.data.joint_fields.map((jf) => jf.name)]
    : [];
  return parseDatasetViewState(raw, fields);
}

export function historyLimitForDataset(
  data: EditableDatasetPayload | null | undefined,
): number | undefined {
  const cells = data ? data.rows.length * data.columns.length : 0;
  return cells > 200_000 ? 2 : undefined;
}

export function computeColumnTransformPreview(
  data: EditableDatasetPayload | null,
  visibleRows: readonly EvaluatedDataViewRow[],
  columnName: string,
  operation: DataTransformOperation,
  first: string,
  second: string,
): DataTransformPreview | null {
  if (!data || !columnName) return null;
  const colIdx = data.columns.indexOf(columnName);
  if (colIdx < 0) return null;
  if ((operation === "pad" || operation === "replace") && !first) return null;

  const changes: DataTransformChangeItem[] = [];
  let failedCount = 0;
  for (const item of visibleRows) {
    const before = String(item.values[colIdx] ?? "");
    const res = transformCellValue(before, operation, first, second);
    if (res.warning) failedCount += 1;
    if (res.value !== before) {
      changes.push({ index: item.sourceIndex, before, after: res.value });
    }
  }
  return { column: colIdx, changes, failedCount };
}

export function formatDataMergeError(err: unknown): string {
  if (err instanceof Error) {
    if (err.message === "INVALID_PAD_WIDTH") return t("dataMerge.error.invalidPad");
    if (err.message === "FIND_REQUIRED") return t("dataMerge.error.findRequired");
    if (err.message === "FILE_READ_FAILED") return t("dataMerge.error.fileReadFailed");
    if (err.message.trim().length > 0) return err.message;
  }
  return t("dataMerge.error.actionFailed");
}

export function isSpreadsheetFilename(filename: string): boolean {
  return /\.(xlsx|xlsm|xls|xlsb|ods)$/i.test(filename);
}
