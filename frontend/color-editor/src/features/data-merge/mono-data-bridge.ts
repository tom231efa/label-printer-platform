/**
 * Runtime-accurate narrow adapters over `shared-mono/editor-data-model`,
 * `shared-mono/editor-data-ops`, `shared-mono/editor-sequence`, and `shared-mono/editor-model`.
 *
 * All filtering, searching, 3-level sorting, marking, joint fields, append/replace merging,
 * cell/row/column editing, and sequence expansion delegate directly to the `shared-mono`
 * modules without re-implementing those domain engines.
 */
import type { SequenceSpec } from "../../model/index.ts";
import {
  allFieldNames as monoAllFieldNames,
  applyMarkAction as monoApplyMarkAction,
  assertDatasetLimits as monoAssertDatasetLimits,
  CONTROL_CODES as monoControlCodes,
  createEmptyDataset as monoCreateEmptyDataset,
  DATASET_LIMITS as monoDatasetLimits,
  deleteColumn as monoDeleteColumn,
  deleteRows as monoDeleteRows,
  evaluateDataView as monoEvaluateDataView,
  evaluateJointField as monoEvaluateJointField,
  fillColumnWithSequence as monoFillColumnWithSequence,
  FILTER_OPERATORS as monoFilterOperators,
  formatPreviewRecord as monoFormatPreviewRecord,
  insertColumn as monoInsertColumn,
  insertRow as monoInsertRow,
  mergeImportedData as monoMergeImportedData,
  nextDefaultColumnName as monoNextDefaultColumnName,
  normalizeSorts as monoNormalizeSorts,
  renameColumn as monoRenameColumn,
  updateCellValue as monoUpdateCellValue,
  validateColumnName as monoValidateColumnName,
  validateFilter as monoValidateFilter,
  validateJointField as monoValidateJointField,
} from "../../shared-mono/editor-data-model.ts";
import { bindText as monoBindText } from "../../shared-mono/editor-model.ts";
import {
  expandSequence as monoExpandSequence,
  sequenceDefaults as monoSequenceDefaults,
} from "../../shared-mono/editor-sequence.ts";
import type { MonoDataset, MonoSequence } from "../../shared-mono/index.ts";
import type {
  ActiveDatasetState,
  DataCleanKind,
  DataControlCodeId,
  DataFilterCompareMode,
  DataFilterCondition,
  DataFilterOperatorId,
  DataImportMismatchPolicy,
  DataImportMode,
  DataMarkAction,
  DataMergeViewFilterState,
  DataSortLevel,
  DatasetJointField,
  DatasetViewState,
  DataTransformOperation,
  EditableDatasetPayload,
  EvaluatedDataView,
  UnifiedDatasetData,
} from "./types.ts";

export interface DataFilterOperatorMeta {
  readonly id: DataFilterOperatorId;
  readonly label: string;
  readonly supportsCompare: boolean;
}

export interface DataControlCodeMeta {
  readonly label: string;
  readonly text: string;
  readonly badge: string;
}

export const DATA_LIMITS = monoDatasetLimits;

export const FILTER_OPERATOR_LIST: readonly DataFilterOperatorMeta[] = monoFilterOperators;

export const CONTROL_CODE_MAP: Readonly<Record<DataControlCodeId, DataControlCodeMeta>> =
  monoControlCodes;

export const CONTROL_CODE_IDS: readonly DataControlCodeId[] = [
  "lf",
  "crlf",
  "tab",
  "gs",
  "space",
] as const;

export const MAX_IMPORT_FILE_BYTES = 20 * 1024 * 1024;
export const EMPTY_VIEW_FILTER: DataMergeViewFilterState = Object.freeze({
  query: "",
  search_match_case: false,
  search_exact_field: false,
  filters: [],
  sorts: [],
});

const OPERATOR_ID_SET = new Set<string>(FILTER_OPERATOR_LIST.map((o) => o.id));
const COMPARE_SET = new Set<string>(["auto", "text", "number"]);

function asMonoDataset(data: EditableDatasetPayload): MonoDataset {
  return data as unknown as MonoDataset;
}

export function cloneEditableDataset(data: EditableDatasetPayload): EditableDatasetPayload {
  return structuredClone(data);
}

export function normalizeEditableDataset(
  raw: UnifiedDatasetData | EditableDatasetPayload | MonoDataset,
): EditableDatasetPayload {
  const columns = Array.isArray(raw.columns) ? raw.columns.map((c) => String(c ?? "")) : [];
  const colLen = columns.length;
  const rows = Array.isArray(raw.rows)
    ? raw.rows.map((r) => Array.from({ length: colLen }, (_, idx) => String(r?.[idx] ?? "")))
    : [];
  const rawMarked = Array.isArray(raw.marked) ? raw.marked : [];
  const marked = Array.from({ length: rows.length }, (_, idx) => rawMarked[idx] === true);
  const rawJoint = Array.isArray(raw.joint_fields) ? raw.joint_fields : [];
  const joint_fields = structuredClone(rawJoint) as DatasetJointField[];
  const rawWarnings = "warnings" in raw && Array.isArray(raw.warnings) ? raw.warnings : [];
  return {
    columns,
    rows,
    marked,
    joint_fields,
    total_rows: rows.length,
    formula_cells:
      "formula_cells" in raw && typeof raw.formula_cells === "number" ? raw.formula_cells : 0,
    warnings: rawWarnings.map(String),
  };
}

export function toHostDatasetData(data: EditableDatasetPayload): UnifiedDatasetData {
  const normalized = normalizeEditableDataset(data);
  return {
    columns: [...normalized.columns],
    rows: normalized.rows.map((row) => [...row]),
    marked: [...normalized.marked],
    joint_fields: structuredClone(normalized.joint_fields),
    formula_cells: normalized.formula_cells,
  };
}

export function getAllDatasetFieldNames(data: EditableDatasetPayload | null | undefined): string[] {
  if (!data) return [];
  return monoAllFieldNames(asMonoDataset(data));
}

export function validateDataFilter(filter: DataFilterCondition): DataFilterCondition {
  return monoValidateFilter(filter);
}

export function normalizeDataSorts(
  sorts: readonly DataSortLevel[],
  availableFields: readonly string[],
): DataSortLevel[] {
  return monoNormalizeSorts({ sorts }, availableFields);
}

export function evaluateDatasetView(
  data: EditableDatasetPayload | null | undefined,
  view: Partial<DataMergeViewFilterState> = {},
): EvaluatedDataView {
  return monoEvaluateDataView(data ? asMonoDataset(data) : null, {
    query: view.query ?? "",
    search_match_case: Boolean(view.search_match_case),
    search_exact_field: Boolean(view.search_exact_field),
    filters: view.filters ?? [],
    sorts: view.sorts ?? [],
  });
}

export function applyDatasetMarkAction(
  data: EditableDatasetPayload,
  action: DataMarkAction,
  options: { readonly visibleIndices?: number[]; readonly selectedIndices?: number[] } = {},
): { readonly marked: boolean[]; readonly changed: number } {
  return monoApplyMarkAction(asMonoDataset(data), action, {
    visibleIndices: options.visibleIndices ? [...options.visibleIndices] : [],
    selectedIndices: options.selectedIndices ? [...options.selectedIndices] : [],
  });
}

export function validateDataJointField(
  field: DatasetJointField,
  columns: readonly string[],
  existingJointFields: readonly DatasetJointField[],
  sequenceField: string | null = null,
  ignoreName: string | null = null,
): DatasetJointField {
  return monoValidateJointField(field, columns, existingJointFields, sequenceField, ignoreName);
}

export function evaluateDataJointField(
  field: Pick<DatasetJointField, "parts">,
  baseRow: Readonly<Record<string, string>>,
): string {
  return monoEvaluateJointField(field, baseRow);
}

export interface MergeImportSummary {
  readonly mode: DataImportMode;
  readonly addedRows: number;
  readonly matchedColumns: readonly string[];
  readonly addedColumns: readonly string[];
  readonly missingColumns: readonly string[];
  readonly ignoredColumns: readonly string[];
  readonly noCommonColumns: boolean;
}

export interface MergeImportResult {
  readonly data: EditableDatasetPayload;
  readonly summary: MergeImportSummary;
  readonly warnings: readonly string[];
}

export function mergeDatasetImport(
  existingData: EditableDatasetPayload | null,
  incomingData: EditableDatasetPayload,
  options: {
    readonly mode: DataImportMode;
    readonly mismatch: DataImportMismatchPolicy;
    readonly sequenceField?: string | null;
  },
): MergeImportResult {
  const result = monoMergeImportedData(
    existingData ? asMonoDataset(existingData) : null,
    asMonoDataset(incomingData),
    {
      mode: options.mode,
      mismatch: options.mismatch,
      sequenceField: options.sequenceField ?? null,
    },
  );
  return {
    data: normalizeEditableDataset(result.data),
    summary: result.summary,
    warnings: result.warnings,
  };
}

export function createEmptyEditableDataset(options: {
  readonly name?: string;
  readonly columns?: string[] | null;
  readonly columnCount?: number;
  readonly rowCount?: number;
  readonly sequenceField?: string | null;
}): ActiveDatasetState {
  const created = monoCreateEmptyDataset(options);
  return {
    id: created.id,
    revision: created.revision,
    name: created.name,
    data: normalizeEditableDataset(created.data),
  };
}

export function insertDatasetRow(
  data: EditableDatasetPayload,
  options?: {
    readonly index?: number | null;
    readonly values?: string[] | null;
    readonly count?: number;
  },
): { readonly data: EditableDatasetPayload; readonly insertedIndices: readonly number[] } {
  const res = monoInsertRow(asMonoDataset(data), options);
  return {
    data: normalizeEditableDataset(res.data),
    insertedIndices: res.insertedIndices,
  };
}

export function deleteDatasetRows(
  data: EditableDatasetPayload,
  indices: readonly number[],
): { readonly data: EditableDatasetPayload; readonly deletedCount: number } {
  const res = monoDeleteRows(asMonoDataset(data), [...indices]);
  return {
    data: normalizeEditableDataset(res.data),
    deletedCount: res.deletedCount,
  };
}

export function insertDatasetColumn(
  data: EditableDatasetPayload,
  options?: {
    readonly name?: string | null;
    readonly index?: number | null;
    readonly defaultValue?: string;
    readonly sequenceField?: string | null;
  },
): {
  readonly data: EditableDatasetPayload;
  readonly columnIndex: number;
  readonly columnName: string;
} {
  const res = monoInsertColumn(asMonoDataset(data), options);
  return {
    data: normalizeEditableDataset(res.data),
    columnIndex: res.columnIndex,
    columnName: res.columnName,
  };
}

export function deleteDatasetColumn(
  data: EditableDatasetPayload,
  columnIndex: number,
): { readonly data: EditableDatasetPayload; readonly deletedName: string } {
  const res = monoDeleteColumn(asMonoDataset(data), columnIndex, { document: null });
  return {
    data: normalizeEditableDataset(res.data),
    deletedName: res.deletedName,
  };
}

export function renameDatasetColumn(
  data: EditableDatasetPayload,
  columnIndex: number,
  rawNewName: string,
  sequenceField: string | null = null,
): {
  readonly data: EditableDatasetPayload;
  readonly oldName: string;
  readonly newName: string;
  readonly changed: boolean;
  readonly updatedJointFields: number;
} {
  const res = monoRenameColumn(asMonoDataset(data), columnIndex, rawNewName, { sequenceField });
  return {
    data: normalizeEditableDataset(res.data),
    oldName: res.oldName,
    newName: res.newName,
    changed: res.changed,
    updatedJointFields: res.updatedJointFields,
  };
}

export function updateDatasetCell(
  data: EditableDatasetPayload,
  rowIndex: number,
  colIndex: number,
  rawValue: string,
): EditableDatasetPayload {
  return normalizeEditableDataset(
    monoUpdateCellValue(asMonoDataset(data), rowIndex, colIndex, rawValue),
  );
}

export function assertEditableDatasetLimits(
  data: EditableDatasetPayload,
  options?: { readonly checkJsonSize?: boolean },
): number {
  return monoAssertDatasetLimits(asMonoDataset(data), options);
}

export function validateDataColumnName(
  rawName: string,
  options: {
    readonly columns?: readonly string[];
    readonly jointFields?: readonly DatasetJointField[];
    readonly sequenceField?: string | null;
    readonly ignoreName?: string | null;
  } = {},
): string {
  return monoValidateColumnName(rawName, {
    columns: options.columns ?? [],
    jointFields: options.jointFields ?? [],
    sequenceField: options.sequenceField ?? null,
    ignoreName: options.ignoreName ?? null,
  });
}

export function getNextDefaultColumnName(
  columns: readonly string[] = [],
  jointFields: readonly DatasetJointField[] = [],
  sequenceField: string | null = null,
): string {
  return monoNextDefaultColumnName(columns, jointFields, sequenceField);
}

export interface SequenceFillResult {
  readonly data: EditableDatasetPayload;
  readonly columnIndex: number;
  readonly columnName: string;
  readonly filledCount: number;
  readonly addedRows: number;
  readonly startRow: number;
}

export function fillDatasetColumnWithSequence(
  data: EditableDatasetPayload | null,
  options: {
    readonly sequence: SequenceSpec;
    readonly count: number;
    readonly columnIndex?: number | null;
    readonly newColumnName?: string | null;
    readonly startRow?: number;
    readonly mode?: "overwrite" | "append";
    readonly sequenceField?: string | null;
  },
): SequenceFillResult {
  const res = monoFillColumnWithSequence(data ? asMonoDataset(data) : null, {
    sequence: options.sequence as unknown as MonoSequence,
    count: options.count,
    columnIndex: options.columnIndex ?? null,
    newColumnName: options.newColumnName ?? null,
    startRow: options.startRow ?? 0,
    mode: options.mode ?? "overwrite",
    sequenceField: options.sequenceField ?? null,
  });
  return {
    data: normalizeEditableDataset(res.data),
    columnIndex: res.columnIndex,
    columnName: res.columnName,
    filledCount: res.filledCount,
    addedRows: res.addedRows,
    startRow: res.startRow,
  };
}

export function expandSequenceValues(sequence: SequenceSpec, count: number): string[] {
  return monoExpandSequence(sequence as unknown as MonoSequence, count, 0);
}

export function getDefaultSequenceSpec(): SequenceSpec {
  return monoSequenceDefaults() as unknown as SequenceSpec;
}

export function formatRecordPreviewSummary(
  row: Readonly<Record<string, string>>,
  maxCols = 3,
): string {
  return monoFormatPreviewRecord({ ...row }, { maxCols });
}

export function bindPlaceholderText(
  template: string,
  row: Readonly<Record<string, string>>,
  sequence: SequenceSpec | null,
  index: number,
): string {
  return monoBindText(
    template,
    { ...row },
    (sequence as unknown as MonoSequence | null) ?? null,
    index,
  );
}

/** Matches `web/editor-data.js::transformValue` exactly for all 6 column transforms. */
export function transformCellValue(
  raw: string,
  operation: DataTransformOperation,
  first = "",
  second = "",
): { readonly value: string; readonly warning?: string } {
  const text = String(raw ?? "");
  if (operation === "date") {
    const trimmed = text.trim();
    if (!trimmed) return { value: text };
    const match = trimmed.match(/^(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})(?:$|[T\s])/);
    if (!match) return { value: text, warning: "invalid_date" };
    const y = Number(match[1]);
    const m = Number(match[2]);
    const d = Number(match[3]);
    const dt = new Date(0);
    dt.setUTCFullYear(y, m - 1, d);
    if (dt.getUTCFullYear() !== y || dt.getUTCMonth() !== m - 1 || dt.getUTCDate() !== d) {
      return { value: text, warning: "invalid_date" };
    }
    return {
      value: `${String(y)}-${String(m).padStart(2, "0")}-${String(d).padStart(2, "0")}`,
    };
  }
  if (operation === "pad") {
    const width = Number(first);
    if (!Number.isInteger(width) || width < 1 || width > 100) {
      throw new Error("INVALID_PAD_WIDTH");
    }
    return { value: text.padStart(width, "0") };
  }
  if (operation === "affix") return { value: `${first}${text}${second}` };
  if (operation === "replace") {
    if (!first) throw new Error("FIND_REQUIRED");
    return { value: text.split(first).join(second) };
  }
  if (operation === "upper") return { value: text.toLocaleUpperCase() };
  if (operation === "lower") return { value: text.toLocaleLowerCase() };
  return { value: text };
}

/** Matches `web/editor-data.js::clean` while preserving `marked` flag alignment. */
export function cleanDatasetData(
  data: EditableDatasetPayload,
  kind: DataCleanKind,
): { readonly data: EditableDatasetPayload; readonly removedCount: number } {
  const next = normalizeEditableDataset(data);
  const before = next.rows.length;
  if (kind === "trim") {
    next.rows = next.rows.map((row) => row.map((v) => String(v).trim()));
    return { data: next, removedCount: 0 };
  }
  const keepRows: string[][] = [];
  const keepMarked: boolean[] = [];
  const seen = new Set<string>();
  next.rows.forEach((row, idx) => {
    let keep = false;
    if (kind === "empty") {
      keep = row.some((v) => String(v).trim().length > 0);
    } else {
      const key = JSON.stringify(row);
      if (!seen.has(key)) {
        seen.add(key);
        keep = true;
      }
    }
    if (keep) {
      keepRows.push(row);
      keepMarked.push(Boolean(next.marked[idx]));
    }
  });
  next.rows = keepRows;
  next.marked = keepMarked;
  next.total_rows = keepRows.length;
  return { data: next, removedCount: before - keepRows.length };
}

export function parseDatasetViewState(
  raw: DatasetViewState | null | undefined,
  availableFields: readonly string[],
): DataMergeViewFilterState {
  if (!raw) return EMPTY_VIEW_FILTER;
  const fieldSet = new Set(availableFields);
  const filters: DataFilterCondition[] = [];
  if (Array.isArray(raw.filters)) {
    for (const item of raw.filters) {
      if (!item || typeof item !== "object") continue;
      const rec = item as Record<string, unknown>;
      const field = typeof rec.field === "string" ? rec.field : "";
      const operator = typeof rec.operator === "string" ? rec.operator : "";
      if (!fieldSet.has(field) || !OPERATOR_ID_SET.has(operator)) continue;
      const compare =
        typeof rec.compare === "string" && COMPARE_SET.has(rec.compare)
          ? (rec.compare as DataFilterCompareMode)
          : "auto";
      filters.push({
        field,
        operator: operator as DataFilterOperatorId,
        value: String(rec.value ?? ""),
        compare,
        case_sensitive: Boolean(rec.case_sensitive),
      });
    }
  }
  const rawSorts: DataSortLevel[] = [];
  if (Array.isArray(raw.sorts)) {
    for (const item of raw.sorts) {
      if (!item || typeof item !== "object") continue;
      const rec = item as Record<string, unknown>;
      if (typeof rec.column === "string") {
        rawSorts.push({ column: rec.column, descending: Boolean(rec.descending) });
      }
    }
  }
  return {
    query: typeof raw.query === "string" ? raw.query : "",
    search_match_case: Boolean(raw.search_match_case),
    search_exact_field: Boolean(raw.search_exact_field),
    filters,
    sorts: normalizeDataSorts(rawSorts, availableFields),
  };
}

export function readFileToBase64(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result ?? "");
      const idx = result.indexOf(",");
      resolve(idx >= 0 ? result.slice(idx + 1) : result);
    };
    reader.onerror = () => reject(new Error("FILE_READ_FAILED"));
    reader.readAsDataURL(file);
  });
}

export function triggerBase64Download(base64: string, mimeType: string, filename: string): void {
  if (typeof document === "undefined" || typeof URL === "undefined") return;
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  const blob = new Blob([bytes], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function sanitizeExportFilename(rawName: string, ext: ".xlsx" | ".csv"): string {
  const safe = rawName.replace(/[<>:"/\\|?*]+/g, "_").trim() || "dataset";
  return safe.toLowerCase().endsWith(ext) ? safe : `${safe}${ext}`;
}
