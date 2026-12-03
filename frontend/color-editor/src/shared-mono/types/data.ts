import type { MonoDocument, MonoObjectType, MonoSequence } from "./document.ts";

export type FilterOperatorId =
  | "eq"
  | "neq"
  | "contains"
  | "not_contains"
  | "starts_with"
  | "not_starts_with"
  | "ends_with"
  | "not_ends_with"
  | "gt"
  | "gte"
  | "lt"
  | "lte";

export interface FilterOperatorSpec {
  id: FilterOperatorId;
  label: string;
  supportsCompare: boolean;
}

export type ControlCodeId = "lf" | "crlf" | "tab" | "gs" | "space";

export interface ControlCodeSpec {
  label: string;
  text: string;
  badge: string;
}

export interface ParsedDecimal {
  sign: 1 | -1;
  intPart: string;
  fracPart: string;
}

export interface DatasetLimits {
  MAX_ROWS: number;
  MAX_COLS: number;
  MAX_CELL_CHARS: number;
  MAX_COL_NAME_BYTES: number;
  MAX_DATASET_BYTES: number;
  MAX_JSON_BYTES: number;
  MAX_DOCUMENT_OBJECTS: number;
  MAX_FILL_ROWS: number;
}

export type FilterCompareMode = "auto" | "text" | "number";

export interface MonoDataFilter {
  field: string;
  operator: FilterOperatorId;
  value?: string;
  compare?: FilterCompareMode;
  case_sensitive?: boolean;
}

export interface NormalizedDataFilter {
  field: string;
  operator: FilterOperatorId;
  value: string;
  compare: FilterCompareMode;
  case_sensitive: boolean;
}

export type MonoJointFieldPart =
  | { kind: "column"; column: string }
  | { kind: "text"; value: string }
  | { kind: "control"; code: ControlCodeId };

export interface MonoJointField {
  name: string;
  parts: readonly MonoJointFieldPart[];
}

export interface MonoSortRule {
  column: string;
  descending: boolean;
}

export interface MonoDataset {
  name?: string;
  columns: string[];
  rows: string[][];
  marked?: boolean[];
  joint_fields?: MonoJointField[];
  total_rows?: number;
  formula_cells?: number;
  warnings?: string[];
  [key: string]: unknown;
}

export interface MonoDatasetRecord {
  id: string | null;
  revision: number | null;
  name: string;
  data: MonoDataset;
}

export interface MonoDataViewRow {
  values: string[];
  sourceIndex: number;
  row: Record<string, string>;
  marked: boolean;
  visible: boolean;
  hidden: boolean;
}

export interface MonoDataView {
  allRows: MonoDataViewRow[];
  visibleRows: MonoDataViewRow[];
  hiddenCount: number;
  markedCount: number;
  markedVisibleCount: number;
  activeFilters: NormalizedDataFilter[];
  activeSorts: MonoSortRule[];
}

export interface MonoDataViewSpec {
  filters?: readonly MonoDataFilter[];
  query?: string;
  search_match_case?: boolean;
  search_exact_field?: boolean;
  sorts?: ReadonlyArray<{ column: string; descending?: boolean }>;
  sort_column?: string;
  descending?: boolean;
}

export type MarkAction = "all" | "none" | "selected" | "unselect" | "none_all";

export interface MarkActionResult {
  marked: boolean[];
  changed: number;
}

export interface MergeImportedDataSummary {
  mode: "replace" | "append";
  addedRows: number;
  matchedColumns: string[];
  addedColumns: string[];
  missingColumns: string[];
  ignoredColumns: string[];
  noCommonColumns: boolean;
}

export interface MergeImportedDataResult {
  data: MonoDataset;
  summary: MergeImportedDataSummary;
  warnings: string[];
}

export interface FillColumnWithSequenceResult {
  data: MonoDataset;
  columnIndex: number;
  columnName: string;
  filledCount: number;
  addedRows: number;
  startRow: number;
}

export interface AutoMatchScope {
  scoped: boolean;
  selectedIds: Set<string> | null;
}

export interface AutoMatchBinding {
  field: string;
  slotIndex: number;
  kind: "table-cell" | "objects";
  cellKey: string | null;
}

export interface AutoMatchResult {
  document: MonoDocument;
  changed: boolean;
  scoped: boolean;
  matchedCount: number;
  totalTargets: number;
  totalFields: number;
  skippedLocked: number;
  truncatedByObjectLimit: boolean;
  bindings: AutoMatchBinding[];
}

export interface BarcodeSelectionInfo {
  valid: boolean;
  digits?: string;
  start?: number;
  end?: number;
  reason?: string;
}

export interface BarcodeSequenceApplyResult {
  sequence: MonoSequence;
  boundText: string;
  field: string;
  selectedDigits: string;
  preview: string[];
}

export type RangeModeId = "all" | "current" | "marked" | "range";

export interface OutputRangeOptions {
  range_mode?: RangeModeId;
  row_start?: number;
  row_end?: number | null;
  range_every?: number;
  include_hidden?: boolean;
  preview_row?: number;
  copies?: number;
  copies_column?: string;
  serial_count?: number;
  reset_per_record?: boolean;
  reset_after_print?: boolean;
  tiled?: boolean;
}

export interface OutputPlanLimits {
  max_source_pages?: number;
  max_copies?: number;
  max_output_pages?: number;
}

export interface PrintPlanUniqueEntry {
  uniqueIndex: number;
  row: Record<string, string>;
  sourceIndex: number;
  displayRowNumber: number;
  serialIndex: number;
  copies: number;
}

export interface PrintPlanSlot {
  uniqueIndex: number;
  row: Record<string, string>;
  sourceIndex: number;
  displayRowNumber: number;
  serialIndex: number;
  copyNumber: number;
  totalRecordCopies: number;
}

export interface PrintPlan {
  usesCopiesColumn: boolean;
  copiesColumn: string;
  uniformCopies: number;
  recordCount: number;
  uniqueEntries: PrintPlanUniqueEntry[];
  sourceSlots: PrintPlanSlot[];
  totalSourcePages: number;
  totalOutputPages: number;
  serialStepsConsumed: number;
  resetAfterPrint: boolean;
  resetPerRecord: boolean;
}

export interface ResolvedPlanObject {
  id: string;
  type: MonoObjectType;
  text: string;
}

export interface ResolvedPlanPage {
  displayRowNumber: number;
  sourceIndex: number;
  serialIndex: number;
  copyNumber: number;
  totalRecordCopies: number;
  objects: ResolvedPlanObject[];
}

export interface ResumeJobSettings {
  reverse_order: boolean;
  collate: boolean;
  cut_mode?: string;
  cut_every_n?: number | null;
  cut_first_group_n?: number | null;
}

export interface ResumeRangeInput {
  startPage: number;
  endPage?: number | null;
  isBatchSegment?: boolean;
  isContinuation?: boolean;
  jobCopies: number;
  jobSourcePages: number;
  jobOutputPages?: number;
  jobSettings: ResumeJobSettings;
}

export type ResumePlanResult =
  | {
      ok: false;
      reason: string;
      message: string;
    }
  | {
      ok: true;
      kind: "range";
      includeHidden: boolean;
      totalOutputPages: number;
      cutEveryN: number | null;
      cutFirstGroupN: number | null;
      rowStart: number;
      rowEnd: number;
      rangeEvery: number;
      copies: number;
      reverseOrder: boolean;
      collate: boolean;
      summaryText: string;
    }
  | {
      ok: true;
      kind: "exact_slice";
      includeHidden: boolean;
      minDisplayRow: number;
      maxDisplayRow: number;
      copies: 1;
      reverseOrder: false;
      collate: false;
      totalOutputPages: number;
      summaryText: string;
      cutEveryN: number | null;
      cutFirstGroupN: number | null;
      plan: PrintPlan;
    };
