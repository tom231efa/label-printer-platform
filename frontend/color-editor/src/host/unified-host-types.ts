/**
 * Shared types, backend payload contracts, and shell/data event bus for the unified editor host layer.
 * Mirrors Rust routes (`src/editor_api.rs`, `src/editor_store*.rs`, `src/drafts.rs`, `src/native_api.rs`,
 * `src/barcodes.rs`, `src/label_types.rs`, `src/data_import.rs`, `src/data_export.rs`, `src/label_import.rs`,
 * `src/pdf_export.rs`, `src/print_configuration.rs`, `src/design_match.rs`, `src/job_recovery.rs`).
 */
import type { StaticAssetTextFetcher } from "../assets/unified-templates/types.ts";
import type {
  LabelShape,
  LabelShapeKind,
  MonoImageSettings,
  UnifiedBarcodeOptions,
  UnifiedColorMode,
  UnifiedDocument,
} from "../model/index.ts";
import type { ColorEditorHostBridge } from "./bridge.ts";
import type { UnifiedHostEventBus } from "./unified-host-event-bus.ts";
import type {
  ExportPdfPageInput,
  UnifiedExportPdfOrientation,
} from "./unified-print-host-types.ts";

export type {
  ColorEditorHostBridge,
  DraftSyncState,
  DraftSyncStatusKind,
  HostToastDetailItem,
  HostToastKind,
  HostToastOptions,
  PrinterSummary,
  StorageLike,
  UploadedAssetSummary,
} from "./bridge.ts";
export type { StaticAssetTextFetcher };

export type EditorKind = "mono" | "color" | "unified";
export type EditorKindFilter = EditorKind | "all";
export type RollMediaKindInput = "dk_2251_bicolor" | "dk_2205_mono" | null;

export interface UnifiedDocumentSummary {
  readonly schema_version?: number;
  readonly color_mode?: UnifiedColorMode;
  readonly type_id?: string;
  readonly width_mm?: number;
  readonly height_mm?: number;
  readonly length_mm?: number;
  readonly orientation?: string;
  readonly objects?: number;
  readonly groups?: number;
  readonly rows?: number;
}

export interface UnifiedTemplateListItem {
  readonly id: string;
  readonly name: string;
  readonly editor_kind?: EditorKind;
  readonly schema_version?: number;
  readonly summary: UnifiedDocumentSummary;
  readonly revision: number;
  readonly updated_at: number;
}

export interface UnifiedTemplateRecord<TDoc = unknown> {
  readonly id: string;
  readonly name: string;
  readonly document: TDoc;
  readonly editor_kind?: EditorKind;
  readonly schema_version?: number;
  readonly revision: number;
  readonly updated_at: number;
}

export interface UnifiedActiveTemplateRef {
  readonly id: string;
  readonly name: string;
  readonly revision: number;
  readonly editorKind: EditorKind;
  readonly schemaVersion?: 1 | 2 | 3;
}

export type DatasetJointFieldPart =
  | { readonly kind: "column"; readonly column: string }
  | { readonly kind: "text"; readonly value: string }
  | { readonly kind: "control"; readonly code: "lf" | "crlf" | "tab" | "gs" | "space" };

export interface DatasetJointField {
  readonly name: string;
  readonly parts: readonly DatasetJointFieldPart[];
}

export interface UnifiedDatasetData {
  readonly columns: readonly string[];
  readonly rows: readonly (readonly string[])[];
  readonly marked?: readonly boolean[];
  readonly joint_fields?: readonly DatasetJointField[];
  readonly formula_cells?: number;
}

export interface UnifiedDatasetSummary {
  readonly columns: number;
  readonly rows: number;
}

export interface UnifiedDatasetListItem {
  readonly id: string;
  readonly name: string;
  readonly summary: UnifiedDatasetSummary;
  readonly revision: number;
  readonly updated_at: number;
}

export interface UnifiedDatasetRecord {
  readonly id: string;
  readonly name: string;
  readonly data: UnifiedDatasetData;
  readonly revision: number;
  readonly updated_at: number;
}

export interface ActiveDatasetSnapshot {
  readonly id: string | null;
  readonly revision: number | null;
  readonly name: string;
  readonly data: UnifiedDatasetData;
  readonly dirty?: boolean;
}

export interface DatasetViewState {
  readonly query?: string;
  readonly search_match_case?: boolean;
  readonly search_exact_field?: boolean;
  readonly filters?: readonly Record<string, unknown>[];
  readonly sorts?: readonly Record<string, unknown>[];
  readonly preview_row?: number;
}

export interface DataImportRequest {
  readonly filename: string;
  readonly payload_base64: string;
  readonly sheet?: string;
  readonly header_row?: number;
  readonly delimiter?: string;
  readonly encoding?: string;
}

export interface DataImportColumnMapping {
  readonly index: number;
  readonly original: string;
  readonly normalized: string;
}

export interface DataImportDiagnostic {
  readonly code: string;
  readonly count: number;
  readonly message: string;
}

export interface DataImportResponse {
  readonly filename: string;
  readonly format: string;
  readonly sheets: readonly string[];
  readonly selected_sheet: string;
  readonly columns: readonly string[];
  readonly rows: readonly (readonly string[])[];
  readonly warnings: readonly string[];
  readonly total_rows: number;
  readonly formula_cells: number;
  readonly column_mappings: readonly DataImportColumnMapping[];
  readonly column_types: readonly (readonly string[])[];
  readonly diagnostics: readonly DataImportDiagnostic[];
}

export interface ExportXlsxRequest {
  readonly columns: readonly string[];
  readonly rows: readonly (readonly string[])[];
}

export interface ExportXlsxResponse {
  readonly xlsx_base64: string;
  readonly rows: number;
  readonly columns: number;
}

export interface ExportCsvRequest {
  readonly columns: readonly string[];
  readonly rows: readonly (readonly string[])[];
  readonly safe?: boolean;
}

export interface ExportCsvResponse {
  readonly csv_base64: string;
  readonly rows: number;
  readonly columns: number;
}

export interface UnifiedDraftDatasetSnapshot {
  readonly id?: string | null;
  readonly revision?: number | null;
  readonly name?: string;
  readonly data: UnifiedDatasetData;
}

export interface UnifiedDraftSnapshot<TDoc = UnifiedDocument> {
  readonly document: TDoc;
  readonly name?: string;
  readonly template?: {
    readonly id: string;
    readonly revision: number;
    readonly editor_kind?: EditorKind;
  } | null;
  readonly dataset?: UnifiedDraftDatasetSnapshot | null;
  readonly data_view?: DatasetViewState | null;
  readonly preview_row?: number;
  readonly printer_id?: string | null;
  readonly print_options?: Readonly<Record<string, unknown>>;
  readonly output_settings?: Readonly<Record<string, unknown>>;
}

export type RawUnifiedDraftSnapshot = UnifiedDraftSnapshot<unknown>;

export interface UnifiedDraftListItem {
  readonly id: string;
  readonly name: string;
  readonly editor_kind?: EditorKind;
  readonly schema_version?: number;
  readonly summary: UnifiedDocumentSummary;
  readonly revision: number;
  readonly updated_at: number;
}

export interface UnifiedDraftRecord<TSnapshot = UnifiedDraftSnapshot> {
  readonly id: string;
  readonly name: string;
  readonly snapshot: TSnapshot;
  readonly editor_kind?: EditorKind;
  readonly schema_version?: number;
  readonly revision: number;
  readonly updated_at: number;
}

export interface UnifiedLocalRecoveryPayload {
  readonly version: 2;
  readonly savedAt: number;
  readonly name: string;
  readonly document: UnifiedDocument;
  readonly draftId: string | null;
  readonly draftRevision: number;
  readonly template: {
    readonly id: string;
    readonly revision: number;
    readonly editorKind?: EditorKind;
  } | null;
  readonly printerId: string | null;
  readonly dataset?: ActiveDatasetSnapshot | null;
  readonly dataView?: DatasetViewState | null;
  readonly previewRow?: number;
}

export interface BarcodeOptionChoice {
  readonly value: string;
  readonly label: string;
}

export interface BarcodeOptionDescriptor {
  readonly key: string;
  readonly label: string;
  readonly kind: string;
  readonly default?: unknown;
  readonly choices?: readonly BarcodeOptionChoice[];
  readonly min?: number;
  readonly max?: number;
  readonly step?: number;
  readonly placeholder?: string;
  readonly visible_when?: Readonly<Record<string, unknown>>;
  readonly tip?: string;
}

export interface BarcodeSymbologySpec {
  readonly id: string;
  readonly name: string;
  readonly group: string;
  readonly group_label: string;
  readonly two_dimensional: boolean;
  readonly supports_bar_height: boolean;
  readonly supports_include_text: boolean;
  readonly supports_mm_size: boolean;
  readonly narrow_bar_mm_range: readonly [number, number];
  readonly bar_height_mm_range: readonly [number, number] | null;
  readonly bar_height_tip?: string;
  readonly input_syntax?: string | null;
  readonly validation_note?: string | null;
  readonly options: readonly BarcodeOptionDescriptor[];
}

export interface BarcodeCatalogResponse {
  readonly items: readonly BarcodeSymbologySpec[];
  readonly unsupported_official: readonly unknown[];
  readonly note?: string;
}

export interface BarcodeGenerateRequest extends Partial<UnifiedBarcodeOptions> {
  readonly symbology: string;
  readonly text: string;
  readonly scale?: number;
  readonly height?: number;
  readonly include_text?: boolean;
  readonly dpi?: number;
  readonly narrow_bar_mm?: number;
  readonly bar_height_mm?: number;
}

export interface BarcodeGenerateResponse {
  readonly png_base64: string;
  readonly width: number;
  readonly height: number;
  readonly effective_scale: number;
  readonly effective_height: number;
  readonly hri_text: string | null;
  readonly warnings: readonly string[];
}

export interface BarcodeDecodeEntry {
  readonly symbology: string;
  readonly text: string;
}

export interface BarcodeDecodeResponse {
  readonly results?: readonly BarcodeDecodeEntry[];
  readonly warnings?: readonly string[];
  readonly [key: string]: unknown;
}

export interface LabelTypeSpec {
  readonly id: string;
  readonly name: string;
  readonly category: string;
  readonly description: string;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly layout: string;
  readonly origin?: string;
  readonly requires?: string | null;
  readonly compatibility?: Readonly<Record<string, unknown>>;
  readonly [key: string]: unknown;
}

export interface LabelTypeCatalogResponse {
  readonly items: readonly LabelTypeSpec[];
  readonly detection_note?: string;
}

export type SupplyCatalogResponse = Readonly<Record<string, unknown>>;

export interface PrinterMediaResponse {
  readonly source: string;
  readonly recognized: boolean;
  readonly model_name?: string | null;
  readonly media_type?: number | string | null;
  readonly media_name?: string | null;
  readonly width_mm?: number | null;
  readonly length_mm?: number | null;
  readonly two_color_detected?: boolean;
  readonly two_color_capable?: boolean;
  readonly roll_media_kind?: string | null;
  readonly roll_media_confirmable?: boolean;
  readonly appearance?: Readonly<Record<string, unknown>>;
  readonly warnings?: readonly string[];
  readonly [key: string]: unknown;
}

export interface LabelIdentifyRequest {
  readonly filename: string;
  readonly payload_base64: string;
}

export interface LabelIdentifyResponse {
  readonly format: string;
  readonly identification?: string;
  readonly editable: boolean;
  readonly supported: boolean;
  readonly document: unknown | null;
  readonly warnings: readonly string[];
  readonly width_px?: number;
  readonly height_px?: number;
}

export interface MonochromeConvertRequest {
  readonly payload_base64: string;
  readonly settings?: Partial<MonoImageSettings>;
}

export interface MonochromeConvertResponse {
  readonly png_base64: string;
  readonly width: number;
  readonly height: number;
  readonly threshold_used: number;
  readonly black_ratio: number;
  readonly elapsed_ms: number;
  readonly warnings: readonly string[];
}

export interface UnifiedExportPdfRequest {
  readonly pages: readonly ExportPdfPageInput[];
  readonly title?: string;
  readonly color_mode?: "monochrome" | "color" | "full_color" | "bicolor_black_red";
  readonly label_shape?: LabelShape;
  readonly orientation?: UnifiedExportPdfOrientation;
  readonly upright_bitmap?: boolean;
  readonly clip_to_shape?: boolean;
  readonly draw_outline?: boolean;
}

export interface PrintContentHints {
  readonly bitmap_images?: number;
  readonly solid_fills?: number;
  readonly limited_barcodes?: number;
}

export interface PrintConfigurationRequest {
  readonly source: string;
  readonly settings?: Readonly<Record<string, unknown>> | null;
  readonly content?: PrintContentHints;
}

export interface PrintConfigurationProposal {
  readonly apply_allowed: boolean;
  readonly proposed_settings: Readonly<Record<string, unknown>>;
  readonly changes: readonly Record<string, unknown>[];
  readonly warnings: readonly string[];
  readonly [key: string]: unknown;
}

export type MatchDesignFamily =
  | "any"
  | "ordinary"
  | "ribbon"
  | "iron_on"
  | "tube"
  | "flag"
  | "self_laminating"
  | "folder"
  | "die_cut"
  | "transfer"
  | "magnetic"
  | "color_zink";

export interface MatchDesignRequest {
  readonly length_mm: number;
  readonly height_mm: number;
  readonly feed_margin_mm?: number | null;
  readonly tape_width_mm?: number | null;
  readonly family?: MatchDesignFamily | null;
  readonly media_shape?: LabelShapeKind | null;
  readonly label_shape?: LabelShape | null;
  readonly color_mode?: UnifiedColorMode | null;
  readonly require_rfid?: boolean;
  readonly mode?: string | null;
  readonly cut_mode?: string | null;
  readonly cut_every_n?: number | null;
  readonly require_half_cut?: boolean;
  readonly content?: PrintContentHints;
}

export interface MatchDesignResponse {
  readonly selected_printer_id: string | null;
  readonly candidates: readonly Record<string, unknown>[];
}

export type * from "./unified-print-host-types.ts";

export type PlatformFontFormat = "ttf" | "otf" | "woff" | "woff2";

export interface PlatformFontSummary {
  readonly id: string;
  readonly family: string;
  readonly file_name: string;
  readonly format: PlatformFontFormat;
  readonly mime_type: string;
  readonly byte_len: number;
  readonly created_at: number;
  readonly updated_at: number;
}

export interface PlatformFontQuotaStatus {
  readonly used_count: number;
  readonly max_count: number;
  readonly used_bytes: number;
  readonly max_bytes: number;
}

export interface PlatformFontListResponse {
  readonly fonts: readonly PlatformFontSummary[];
  readonly quota: PlatformFontQuotaStatus;
}

export interface PlatformFontUploadResponse {
  readonly font: PlatformFontSummary;
  readonly deduplicated: boolean;
}

export interface PlatformFontsApi {
  listPlatformFonts(options?: { readonly signal?: AbortSignal }): Promise<PlatformFontListResponse>;
  uploadPlatformFont(
    bytes: ArrayBuffer | Uint8Array | Blob,
    options?: {
      readonly fileName?: string;
      readonly family?: string;
      readonly signal?: AbortSignal;
    },
  ): Promise<PlatformFontUploadResponse>;
  fetchPlatformFontBytes(fontId: string, signal?: AbortSignal): Promise<ArrayBuffer>;
  renamePlatformFont(fontId: string, family: string): Promise<PlatformFontSummary>;
  deletePlatformFont(fontId: string): Promise<void>;
}

export interface UnifiedFontDescriptor {
  readonly family: string;
  readonly label: string;
  readonly category: "sans" | "serif" | "mono" | "custom";
  readonly source: "preset" | "platform" | "local" | "custom";
}

export interface UnifiedFontCatalog {
  readonly presets: readonly UnifiedFontDescriptor[];
  readonly recent: readonly string[];
  readonly custom: readonly UnifiedFontDescriptor[];
  readonly localFontAccessSupported: boolean;
}

export {
  createUnifiedHostEventBus,
  type UnifiedEventSource,
  type UnifiedHostEventBus,
  type UnifiedHostEventBusOptions,
  type UnifiedHostEventListener,
  type UnifiedHostEventMap,
  type UnifiedHostEventType,
} from "./unified-host-event-bus.ts";

export interface UnifiedConfirmOptions {
  readonly title: string;
  readonly message?: string;
  readonly confirm?: string;
  readonly cancel?: string;
  readonly danger?: boolean;
}

/** Extended bridge provided by the native shell; every new capability is optional. */
export interface UnifiedEditorHostBridge extends ColorEditorHostBridge {
  readonly staticAssetBasePath?: string;
  readonly fetchStaticText?: StaticAssetTextFetcher;
  readonly eventBus?: UnifiedHostEventBus;
  readonly getActiveDataset?: () => ActiveDatasetSnapshot | null;
  readonly getSequence?: () => Record<string, unknown> | null;
  readonly setSequence?: (sequence: Record<string, unknown> | null) => void;
  readonly registerDocumentProvider?: (getter: () => unknown) => () => void;
  readonly getCustomFonts?: () => readonly UnifiedFontDescriptor[];
  readonly confirm?: (options: UnifiedConfirmOptions) => Promise<boolean>;
}

export interface UnifiedEditorActivateParams {
  readonly printerId?: string;
  readonly draftId?: string;
  readonly templateId?: string;
  readonly recoveryJobId?: string;
  readonly recoveryStartPage?: number;
  readonly colorMode?: UnifiedColorMode;
  readonly preferColorMode?: boolean;
  readonly startNew?: boolean;
}
