import type { MutableRefObject } from "react";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import type {
  DataHistoryColumnRenameMeta,
  DataHistorySnapshot,
  PinnedInsertedRow,
  PinnedRowPlacement,
} from "./controller-utils.ts";
import type {
  ActiveDatasetSnapshot,
  ActiveDatasetState,
  AutoMatchMode,
  DataCleanKind,
  DataFilterCondition,
  DataImportMode,
  DataImportOptions,
  DataImportUploadSession,
  DataMarkAction,
  DataMergeCanvasRenderContext,
  DataMergeConfirmState,
  DataMergeDialogTab,
  DataMergeDraftSnapshot,
  DataMergeFieldOption,
  DataMergeHostApi,
  DataMergeViewFilterState,
  DataSequenceFillInput,
  DatasetJointField,
  DatasetViewState,
  DataTransformOperation,
  DataTransformPreview,
  EvaluatedDataView,
  UnifiedDatasetListItem,
  UnifiedHostEventBus,
} from "./types.ts";

export interface UseDataMergeControllerOptions {
  readonly store?: UnifiedEditorStoreApi;
  readonly hostApi?: DataMergeHostApi | null;
  readonly eventBus?: UnifiedHostEventBus | null;
  readonly initialDataset?: ActiveDatasetSnapshot | null;
  readonly initialView?: DatasetViewState | null;
  readonly initialPreviewRow?: number;
  readonly defaultDataBarOpen?: boolean;
  readonly documentSessionKey?: number | string;
  readonly onOpenDataPage?: () => void;
  readonly onDownloadFile?: (base64: string, mimeType: string, filename: string) => void;
  readonly onNotify?: (message: string, kind?: "ok" | "info" | "warn") => void;
  readonly onError?: (message: string) => void;
}

export interface DataMergeController {
  readonly dataset: ActiveDatasetState | null;
  readonly dirty: boolean;
  readonly savedDatasets: readonly UnifiedDatasetListItem[];
  readonly loadingSaved: boolean;
  readonly busy: boolean;
  readonly errorMessage: string | null;
  readonly viewFilter: DataMergeViewFilterState;
  readonly dataView: EvaluatedDataView;
  readonly allFields: readonly string[];
  readonly bindingFields: readonly string[];
  readonly fieldOptions: readonly DataMergeFieldOption[];
  readonly previewRow: number;
  readonly totalRecords: number;
  readonly previewRecordText: string;
  readonly canvasDataContext: DataMergeCanvasRenderContext;
  readonly selectedSourceRows: ReadonlySet<number>;
  readonly pinnedSourceRow: number | null;
  readonly canUndoData: boolean;
  readonly canRedoData: boolean;
  readonly historyEpoch: number;
  readonly importOptions: DataImportOptions;
  readonly uploadSession: DataImportUploadSession | null;
  readonly dataBarOpen: boolean;
  readonly dialogOpen: boolean;
  readonly dialogTab: DataMergeDialogTab;
  readonly confirmState: DataMergeConfirmState | null;
  readonly clearError: () => void;
  readonly setDataBarOpen: (open: boolean) => void;
  readonly toggleDataBar: () => void;
  readonly openDialog: (tab?: DataMergeDialogTab) => void;
  readonly closeDialog: () => void;
  readonly setDialogTab: (tab: DataMergeDialogTab) => void;
  readonly openDataPage: () => void;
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
  readonly setPreviewRow: (index: number) => void;
  readonly stepPreviewRow: (delta: number) => void;
  readonly setSelectedSourceRows: (rows: ReadonlySet<number>) => void;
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
  readonly releasePinnedRow: (focusSourceIndex?: number | null) => void;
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
  readonly undoData: () => void;
  readonly redoData: () => void;
  readonly insertField: (fieldName: string) => boolean;
  readonly autoMatch: (mode: AutoMatchMode) => boolean;
  readonly isAutoMatchScoped: () => boolean;
  readonly getDraftSnapshot: () => DataMergeDraftSnapshot;
  readonly restoreDraftSnapshot: (snapshot: Partial<DataMergeDraftSnapshot> | null) => void;
}

export interface CommitDatasetOptions {
  readonly nextDirty?: boolean;
  readonly nextView?: DataMergeViewFilterState;
  readonly pruneHistory?: boolean;
  readonly clearSelection?: boolean;
  readonly clearUpload?: boolean;
}

export interface ConfirmPromptOptions {
  readonly title: string;
  readonly message: string;
  readonly confirmLabel: string;
  readonly danger?: boolean;
}

export interface ControllerCoreBridge {
  readonly store: UnifiedEditorStoreApi;
  readonly hostApi: DataMergeHostApi | null;
  readonly eventBus: UnifiedHostEventBus | null;
  readonly datasetRef: MutableRefObject<ActiveDatasetState | null>;
  readonly dirtyRef: MutableRefObject<boolean>;
  readonly viewFilterRef: MutableRefObject<DataMergeViewFilterState>;
  readonly previewRowRef: MutableRefObject<number>;
  readonly activeSequenceFieldRef: MutableRefObject<string | null>;
  readonly selectedSourceRows: ReadonlySet<number>;
  readonly dataView: EvaluatedDataView;
  readonly setBusy: (busy: boolean) => void;
  readonly setErrorMessage: (msg: string | null) => void;
  readonly setPreviewRowState: (row: number) => void;
  readonly setPreviewRowSync: (row: number) => void;
  readonly setPinnedRow: (pinned: PinnedInsertedRow | null) => void;
  readonly setViewFilter: (
    updater: (prev: DataMergeViewFilterState) => DataMergeViewFilterState,
  ) => void;
  readonly emitBusDataset: (
    nextDs: ActiveDatasetState | null,
    nextDirty: boolean,
    nextView: DataMergeViewFilterState,
  ) => void;
  readonly commitDatasetUpdate: (
    nextDataset: ActiveDatasetState | null,
    options?: CommitDatasetOptions,
  ) => void;
  readonly captureDataSnapshot: (overrides?: Partial<DataHistorySnapshot>) => DataHistorySnapshot;
  readonly recordDataHistory: (
    before: DataHistorySnapshot,
    after: DataHistorySnapshot,
    columnRename?: DataHistoryColumnRenameMeta | null,
  ) => void;
  readonly attachDataHistoryToTransaction: (
    before: DataHistorySnapshot,
    after: DataHistorySnapshot,
    columnRename?: DataHistoryColumnRenameMeta | null,
  ) => void;
  readonly askConfirm: (opts: ConfirmPromptOptions) => Promise<boolean>;
  readonly confirmReplaceIfDirty: () => Promise<boolean>;
  readonly reportError: (err: unknown) => void;
  readonly notify: (msg: string) => void;
}
