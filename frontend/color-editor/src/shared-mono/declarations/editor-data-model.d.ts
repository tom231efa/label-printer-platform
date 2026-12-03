import type {
  AutoMatchResult,
  AutoMatchScope,
  ControlCodeId,
  ControlCodeSpec,
  DatasetLimits,
  FillColumnWithSequenceResult,
  FilterOperatorSpec,
  MarkAction,
  MarkActionResult,
  MergeImportedDataResult,
  MonoDataFilter,
  MonoDataset,
  MonoDatasetRecord,
  MonoDataView,
  MonoDataViewSpec,
  MonoJointField,
  MonoJointFieldPart,
  MonoSortRule,
  NormalizedDataFilter,
  ParsedDecimal,
} from "../types/data.ts";
import type { MonoDocument, MonoSequence } from "../types/document.ts";

export declare const FILTER_OPERATORS: readonly FilterOperatorSpec[];
export declare const CONTROL_CODES: Readonly<Record<ControlCodeId, ControlCodeSpec>>;
export declare const DATASET_LIMITS: Readonly<DatasetLimits>;

export declare function parseDecimal(raw: unknown): ParsedDecimal | null;
export declare function compareDecimals(a: ParsedDecimal, b: ParsedDecimal): number;
/** Validates and normalizes a filter rule; throws an Error when invalid. */
export declare function validateFilter(filter: MonoDataFilter): NormalizedDataFilter;
export declare function matchesFilter(cellValue: unknown, filter: MonoDataFilter): boolean;
export declare function matchesSearch(
  values: unknown[],
  options?: { query?: string; match_case?: boolean; exact_field?: boolean },
): boolean;

/** Validates and normalizes a joint field definition; throws an Error when invalid. */
export declare function validateJointField(
  field: MonoJointField,
  columns?: readonly string[],
  existingJointFields?: readonly MonoJointField[],
  sequenceField?: string | null,
  ignoreName?: string | null,
): MonoJointField;

export declare function evaluateJointField(
  field: { readonly parts?: readonly MonoJointFieldPart[] },
  baseRow: Readonly<Record<string, string>>,
): string;

export declare function allFieldNames(data: MonoDataset | null | undefined): string[];
export declare function normalizeMarked(data: MonoDataset): boolean[];

/** Applies a mark action and returns `{ marked, changed }`; throws an Error for an unknown action. */
export declare function applyMarkAction(
  data: MonoDataset,
  action: MarkAction,
  options?: { visibleIndices?: Iterable<number> | null; selectedIndices?: Iterable<number> | null },
): MarkActionResult;

export declare function normalizeSorts(
  view?: MonoDataViewSpec,
  availableFields?: readonly string[],
): MonoSortRule[];

export declare function evaluateDataView(
  data: MonoDataset | null | undefined,
  view?: MonoDataViewSpec,
): MonoDataView;

/** Merges imported rows into an existing dataset; throws an Error on invalid input or strict mismatch. */
export declare function mergeImportedData(
  existingData: MonoDataset | null | undefined,
  incomingData: MonoDataset,
  options?: {
    mode?: "replace" | "append";
    mismatch?: "union" | "existing_only" | "strict";
    sequenceField?: string | null;
  },
): MergeImportedDataResult;

/** Validates a cell value string; throws an Error if it exceeds limits. */
export declare function validateCellValue(raw: unknown): string;
/** Asserts dataset size limits and returns byte estimate; throws an Error on overflow. */
export declare function assertDatasetLimits(
  data: MonoDataset,
  options?: { checkJsonSize?: boolean },
): number;
/** Validates and normalizes a column name; throws an Error when invalid or duplicate. */
export declare function validateColumnName(
  rawName: unknown,
  options?: {
    columns?: readonly string[];
    jointFields?: readonly MonoJointField[];
    sequenceField?: string | null;
    ignoreName?: string | null;
  },
): string;
export declare function nextDefaultColumnName(
  columns?: readonly string[],
  jointFields?: readonly MonoJointField[],
  sequenceField?: string | null,
): string;
/** Creates an empty dataset record; throws an Error on invalid counts or names. */
export declare function createEmptyDataset(options?: {
  name?: string;
  columns?: string[] | null;
  columnCount?: number;
  rowCount?: number;
  sequenceField?: string | null;
}): MonoDatasetRecord;
/** Inserts one or more rows; throws an Error on invalid count or limits. */
export declare function insertRow(
  data: MonoDataset,
  options?: { index?: number | null; values?: string[] | null; count?: number },
): { data: MonoDataset; insertedIndices: number[] };
/** Deletes rows at the specified indices; throws an Error when dataset is invalid. */
export declare function deleteRows(
  data: MonoDataset,
  indices: Iterable<number>,
): { data: MonoDataset; deletedCount: number };
/** Inserts a column; throws an Error on invalid name or limits. */
export declare function insertColumn(
  data: MonoDataset,
  options?: {
    name?: string | null;
    index?: number | null;
    defaultValue?: string;
    sequenceField?: string | null;
  },
): { data: MonoDataset; columnIndex: number; columnName: string };
export declare function countFieldReferences(doc: MonoDocument, fieldName: string): number;
/** Deletes a column by index; throws an Error on invalid index or last column. */
export declare function deleteColumn(
  data: MonoDataset,
  columnIndex: number,
  options?: { document?: MonoDocument | null },
): { data: MonoDataset; deletedName: string; affectedObjects: number };
/** Renames a column; throws an Error on invalid index or conflicting name. */
export declare function renameColumn(
  data: MonoDataset,
  columnIndex: number,
  rawNewName: string,
  options?: { sequenceField?: string | null },
): {
  data: MonoDataset;
  oldName: string;
  newName: string;
  changed: boolean;
  updatedJointFields: number;
};
export declare function syncRenamedColumnInDocument(
  document: MonoDocument,
  oldName: string,
  newName: string,
): {
  document: MonoDocument;
  changed: boolean;
  updatedObjects: number;
  updatedTableCells: number;
  skippedLocked: number;
  skippedMalformed: number;
  warnings: string[];
};
/** Updates one cell and returns a cloned dataset; throws an Error on out-of-range index or cell limit. */
export declare function updateCellValue(
  data: MonoDataset,
  rowIndex: number,
  colIndex: number,
  rawValue: unknown,
): MonoDataset;
/** Fills a column with generated sequence values; throws an Error on invalid options or limits. */
export declare function fillColumnWithSequence(
  data: MonoDataset | null | undefined,
  options: {
    sequence: MonoSequence;
    count: number;
    columnIndex?: number | null;
    newColumnName?: string | null;
    startRow?: number;
    mode?: "overwrite" | "append";
    sequenceField?: string | null;
  },
): FillColumnWithSequenceResult;
export declare function resolveAutoMatchScope(
  document: MonoDocument,
  selectedIds?: ReadonlySet<string> | readonly string[] | null,
): AutoMatchScope;
export declare function formatPreviewRecord(
  row: Record<string, string>,
  options?: { maxCols?: number },
): string;
/** Binds fields to document objects/table cells in a cloned document; throws an Error when fields are empty or mode is invalid. */
export declare function autoMatchColumnsToDocument(
  document: MonoDocument,
  fields: string[],
  options?: {
    mode?: "order" | "name";
    selectedIds?: ReadonlySet<string> | readonly string[] | null;
  },
): AutoMatchResult;
