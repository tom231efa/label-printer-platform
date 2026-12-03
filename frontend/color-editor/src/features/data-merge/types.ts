import type {
  ActiveDatasetSnapshot,
  DataImportRequest,
  DataImportResponse,
  DatasetJointField,
  DatasetJointFieldPart,
  DatasetViewState,
  ExportCsvRequest,
  ExportCsvResponse,
  ExportXlsxRequest,
  ExportXlsxResponse,
  UnifiedDatasetData,
  UnifiedDatasetListItem,
  UnifiedDatasetRecord,
  UnifiedHostEventBus,
} from "../../host/unified-host-types.ts";
import type { SequenceSpec } from "../../model/index.ts";

export type {
  ActiveDatasetSnapshot,
  DataImportRequest,
  DataImportResponse,
  DatasetJointField,
  DatasetJointFieldPart,
  DatasetViewState,
  ExportCsvRequest,
  ExportCsvResponse,
  ExportXlsxRequest,
  ExportXlsxResponse,
  UnifiedDatasetData,
  UnifiedDatasetListItem,
  UnifiedDatasetRecord,
  UnifiedHostEventBus,
};

/** All 12 filter operators implemented by `web/editor-data-model.js`. */
export const DATA_FILTER_OPERATOR_IDS = [
  "eq",
  "neq",
  "contains",
  "not_contains",
  "starts_with",
  "not_starts_with",
  "ends_with",
  "not_ends_with",
  "gt",
  "gte",
  "lt",
  "lte",
] as const;

export type DataFilterOperatorId = (typeof DATA_FILTER_OPERATOR_IDS)[number];

export type DataFilterCompareMode = "auto" | "text" | "number";

export interface DataFilterCondition {
  readonly field: string;
  readonly operator: DataFilterOperatorId;
  readonly value: string;
  readonly compare: DataFilterCompareMode;
  readonly case_sensitive: boolean;
}

export interface DataSortLevel {
  readonly column: string;
  readonly descending: boolean;
}

export type DataControlCodeId = "lf" | "crlf" | "tab" | "gs" | "space";

export interface EditableDatasetPayload {
  columns: string[];
  rows: string[][];
  marked: boolean[];
  joint_fields: DatasetJointField[];
  total_rows: number;
  formula_cells: number;
  warnings: string[];
}

export interface ActiveDatasetState {
  readonly id: string | null;
  readonly revision: number | null;
  readonly name: string;
  readonly data: EditableDatasetPayload;
}

export interface DataMergeViewFilterState {
  readonly query: string;
  readonly search_match_case: boolean;
  readonly search_exact_field: boolean;
  readonly filters: readonly DataFilterCondition[];
  readonly sorts: readonly DataSortLevel[];
}

export interface EvaluatedDataViewRow {
  readonly values: readonly string[];
  readonly sourceIndex: number;
  readonly row: Readonly<Record<string, string>>;
  readonly marked: boolean;
  readonly visible: boolean;
  readonly hidden: boolean;
}

export interface EvaluatedDataView {
  readonly allRows: readonly EvaluatedDataViewRow[];
  readonly visibleRows: readonly EvaluatedDataViewRow[];
  readonly hiddenCount: number;
  readonly markedCount: number;
  readonly markedVisibleCount: number;
  readonly activeFilters: readonly DataFilterCondition[];
  readonly activeSorts: readonly DataSortLevel[];
}

export type DataImportMode = "replace" | "append";
export type DataImportMismatchPolicy = "union" | "existing_only" | "strict";
export type DataImportEncoding = "utf-8" | "gb18030" | "utf-16le" | "shift_jis" | "auto";
export type DataImportDelimiter = "" | "," | ";" | "tab" | "|";

export interface DataImportOptions {
  readonly mode: DataImportMode;
  readonly mismatch: DataImportMismatchPolicy;
  readonly sheet: string;
  readonly headerRow: number;
  readonly encoding: DataImportEncoding;
  readonly delimiter: DataImportDelimiter;
}

export interface DataImportUploadSession {
  readonly filename: string;
  readonly payloadBase64: string;
  readonly isSheetFile: boolean;
  readonly sheets: readonly string[];
  readonly selectedSheet: string;
  readonly appendBase: ActiveDatasetState | null;
}

export type DataMarkAction = "all" | "selected" | "none" | "unselect" | "none_all";
export type DataCleanKind = "trim" | "duplicate" | "empty";
export type DataTransformOperation = "date" | "pad" | "affix" | "replace" | "upper" | "lower";
export type AutoMatchMode = "order" | "name";
export type DataMergeDialogTab = "dataset" | "filter" | "joint" | "fill";

export interface DataTransformChangeItem {
  readonly index: number;
  readonly before: string;
  readonly after: string;
}

export interface DataTransformPreview {
  readonly column: number;
  readonly changes: readonly DataTransformChangeItem[];
  readonly failedCount: number;
}

export interface DataSequenceFillInput {
  readonly sequence: SequenceSpec;
  readonly count: number;
  readonly columnIndex: number | null;
  readonly newColumnName: string | null;
  readonly startRow: number;
  readonly mode: "overwrite" | "append";
}

export interface DataMergeFieldOption {
  readonly name: string;
  readonly kind: "column" | "joint" | "sequence";
  readonly sample?: string;
}

/**
 * Matches `UnifiedDataRenderContext` in `canvas/mono-bridge/mono-projection.ts`
 * so the unified stage & object nodes can consume it directly across all 3 color modes.
 */
export interface DataMergeCanvasRenderContext {
  readonly row: Record<string, string>;
  readonly sequence: SequenceSpec | null;
  readonly index: number;
}

/**
 * Subset of `UnifiedHostApiClient` (`src/host/unified-api-client.ts`) injected by the outer app.
 * No network calls are issued inside `features/data-merge/`.
 */
export interface DataMergeHostApi {
  readonly listDatasets: () => Promise<UnifiedDatasetListItem[]>;
  readonly getDataset: (id: string) => Promise<UnifiedDatasetRecord>;
  readonly createDataset: (name: string, data: UnifiedDatasetData) => Promise<UnifiedDatasetRecord>;
  readonly updateDataset: (
    id: string,
    name: string,
    data: UnifiedDatasetData,
    revision: number,
  ) => Promise<UnifiedDatasetRecord>;
  readonly deleteDataset: (id: string, revision: number) => Promise<void>;
  readonly importDataFile: (
    input: DataImportRequest,
    options?: { readonly signal?: AbortSignal },
  ) => Promise<DataImportResponse>;
  readonly exportDatasetXlsx: (input: ExportXlsxRequest) => Promise<ExportXlsxResponse>;
  readonly exportDatasetCsv: (input: ExportCsvRequest) => Promise<ExportCsvResponse>;
}

export interface DataMergeDraftSnapshot {
  readonly dataset: {
    readonly id: string | null;
    readonly revision: number | null;
    readonly name: string;
    readonly data: UnifiedDatasetData;
  } | null;
  readonly data_view: DatasetViewState;
  readonly preview_row: number;
}

export interface DataMergeConfirmState {
  readonly title: string;
  readonly message: string;
  readonly confirmLabel: string;
  readonly danger?: boolean;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}
