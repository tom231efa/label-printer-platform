import type {
  UnifiedExportPdfRequest,
  UnifiedExportServices,
  UnifiedTilingConfig,
} from "../../canvas/export/index.ts";
import type { HostToastDetailItem, HostToastKind } from "../../host/bridge.ts";
import type {
  BatchPrintJobRequest,
  BatchPrintJobResponse,
  ExportPdfResponse,
  JobRecoveryOptionsResponse,
  MatchDesignRequest,
  MatchDesignResponse,
  MonochromeConvertRequest,
  MonochromeConvertResponse,
  NativePrintJobResponse,
  PrintConfigurationProposal,
  PrintConfigurationRequest,
  PrinterPrintCapabilities,
  PrinterSummary,
  PrintPreviewResponse,
  RecoverJobRequest,
  RecoverJobResponse,
  ResolveJobRequest,
  RollMediaKindInput,
  SupplyCatalogResponse,
  UnifiedBatchProgressSummary,
  UnifiedJobBatchSegment,
  UnifiedJobRecord,
  UnifiedNativePrintJobRequest,
  UnifiedNativePrintJobResponse,
  UnifiedPrintPreviewRequest,
  UnifiedPrintPreviewResponse,
  UnifiedPrintSettingsPayload,
  UnifiedSplitPlan,
} from "../../host/unified-host-types.ts";
import type {
  LabelShape,
  MonoImageSettings,
  SequenceSpec,
  UnifiedColorMode,
  UnifiedDocument,
} from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type {
  MonoDataView,
  PrintCapabilities,
  PrintModeProfile,
  PrintPlan,
  RangeModeId,
  ResumeJobSettings,
} from "../../shared-mono/index.ts";

export type UnifiedColorCapability =
  | "monochrome_1bit"
  | "bicolor_black_red"
  | "full_color_rgb24"
  | "unknown";

export type UnifiedPrintAdapter =
  | "brother_raster"
  | "brother_ql"
  | "brother_ql2"
  | "brother_tdrj"
  | "brother_fbpl"
  | "brother_vc500w"
  | "epson_labelworks"
  | "ipp"
  | "raw_tcp"
  | string;

export type SchedulingStrategyId = "model_and_media" | "width_and_color";

/**
 * Printer summary shape accepted by `UnifiedPrintDialog`.
 * Structurally compatible with `PrinterSummary` from `host/bridge.ts`.
 */
export interface UnifiedPrintPrinter extends Omit<PrinterSummary, "roll_media_kind"> {
  readonly id: string;
  readonly name: string;
  readonly adapter?: UnifiedPrintAdapter;
  readonly model?: string;
  readonly status?: string;
  readonly enabled?: boolean;
  readonly media_width_mm?: number | null;
  readonly tape_width_mm?: number | null;
  readonly color_capability?: UnifiedColorCapability | string;
  readonly roll_media_kind?: "dk_2251_bicolor" | "dk_2205_mono" | "unknown" | string | null;
  readonly roll_media_confirmable?: boolean;
  readonly media_signature?: string | null;
  readonly pool_ready?: boolean;
  readonly pool_reason?: string | null;
  readonly unsettled_jobs?: number;
  readonly last_seen?: number | null;
  readonly last_error?: string | null;
  readonly supply?: Readonly<Record<string, unknown>> | null;
  readonly capabilities?: Readonly<Record<string, unknown>> | null;
}

export interface UnifiedPrintFieldSpec {
  readonly supported?: boolean;
  readonly adjustable?: boolean;
  readonly locked?: boolean;
  readonly fixed?: number;
  readonly min?: number;
  readonly max?: number;
  readonly step?: number;
  readonly default?: number | boolean;
  readonly head_to_cutter_mm?: number;
  readonly head_to_cutter_dots?: number;
  readonly group?: string;
  readonly label?: string;
  readonly continuous_min?: number;
  readonly continuous_max?: number;
  readonly max_bytes?: number;
  readonly cross_min_mm?: number;
  readonly allow_custom?: boolean;
  readonly allow_raw?: boolean;
  readonly synthesis_supported?: boolean;
  readonly confirmed?: boolean;
  readonly disallowed_media_sense?: readonly string[];
  readonly disallowed_post_print?: readonly string[];
  readonly label_shapes?: readonly {
    readonly min_label_length_mm_exclusive: number | null;
    readonly label_shape: LabelShape;
  }[];
  readonly note?: string;
  readonly reason?: string;
  readonly values?: readonly unknown[];
  readonly [key: string]: unknown;
}

export type UnifiedPrintConfigurationSource =
  | string
  | {
      readonly id: string;
      readonly label?: string;
      readonly available?: boolean;
      readonly reason?: string;
    };

export interface UnifiedPrintCapabilities
  extends Omit<PrintCapabilities, "fields" | "modes" | "default_settings"> {
  readonly native: boolean;
  readonly adapter: UnifiedPrintAdapter;
  readonly model?: string;
  readonly color_capability?: UnifiedColorCapability | string;
  readonly roll_media_kind?: "dk_2251_bicolor" | "dk_2205_mono" | string | null;
  readonly roll_media_confirmable?: boolean;
  readonly modes: readonly PrintModeProfile[];
  readonly default_settings: Record<string, unknown>;
  readonly fields: Readonly<Record<string, UnifiedPrintFieldSpec | undefined>>;
  readonly loaded_media?: Readonly<Record<string, unknown>> | null;
  readonly loaded_roll?: Readonly<Record<string, unknown>> | null;
  readonly recommendations?: {
    readonly settings?: Readonly<Record<string, unknown>>;
    readonly requires_ack_if_overridden?: boolean;
    readonly reasons?: readonly string[];
    readonly [key: string]: unknown;
  } | null;
  readonly material_constraints?: Readonly<Record<string, unknown>> | null;
  readonly configuration_sources?: readonly UnifiedPrintConfigurationSource[];
  readonly last_used_settings?: Readonly<Record<string, unknown>> | null;
  readonly last_used_at?: number | null;
  readonly copies?: {
    readonly min?: number;
    readonly max?: number;
  };
  readonly limits?: {
    readonly max_source_pages?: number;
    readonly max_output_pages?: number;
    readonly max_copies?: number;
  };
  readonly size_bounds?: {
    readonly min_width_mm?: number;
    readonly max_width_mm?: number;
    readonly min_length_mm?: number;
    readonly max_length_mm?: number;
  };
  readonly ql2_hardware?: Readonly<Record<string, unknown>> | null;
  readonly device_maintenance?: Readonly<Record<string, unknown>> | null;
  readonly persistent_settings_note?: string | null;
  readonly warnings?: readonly string[];
  readonly document_formats?: readonly string[];
  readonly remain_inches?: number | null;
  readonly low_media_warning?: boolean;
}

/**
 * Full adapter-union draft print settings maintained inside `UnifiedPrintDialog`.
 * Serialized payloads strip unsupported/foreign fields strictly per adapter capabilities.
 */
export interface UnifiedPrintDraftSettings {
  mode: string;
  density: number | null;
  cut_mode: string;
  cut_every_n: number | null;
  cut_first_group_n: number | null;
  cut_at_end: boolean | null;
  half_cut: boolean;
  half_cut_continuous: boolean;
  half_cut_error_detection: boolean;
  drop_stop: boolean;
  chain_print: boolean;
  special_tape_no_cut: boolean;
  margin_mm: number | null;
  mirror: boolean;
  reverse_order: boolean;
  collate: boolean;
  expected_media_type: number | null;
  acknowledge_media_recommendations: boolean;
  media_code: string | null;
  media_sense: string | null;
  label_width_mm: number | null;
  label_length_mm: number | null;
  gap_mm: number | null;
  gap_offset_mm: number | null;
  media_block_base64: string | null;
  custom_record: string | null;
  speed_ips: string | null;
  thermal_mode: string | null;
  fbpl_quality: string | null;
  post_print: string | null;
  backfeed_after_cut: boolean;
  rfid_media: boolean;
  peeler: boolean;
  wait_sec: number | null;
  rotate_180: boolean;
  two_color: boolean;
  bicolor_dither: boolean;
  brightness: number;
  color_balance: readonly [number, number, number];
  die_cut_width_offset: number | null;
  die_cut_length_offset: number | null;
  pre_print_cut: boolean;
}

export interface UnifiedPrintRangeState {
  readonly copies: number;
  readonly range_mode: RangeModeId;
  readonly row_start: number;
  readonly row_end: number | null;
  readonly range_every: number;
  readonly include_hidden: boolean;
  readonly copies_column: string;
  readonly serial_count: number;
  readonly reset_after_print: boolean;
  readonly reset_per_record: boolean;
  readonly auto_row_length: boolean;
  readonly job_title: string;
}

export interface UnifiedTilingState extends UnifiedTilingConfig {
  readonly enabled: boolean;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly overlap_mm: number;
  readonly selected_tiles: readonly number[] | null;
}

export interface UnifiedPoolState {
  readonly strategy: SchedulingStrategyId;
  readonly candidateIds: readonly string[];
  readonly priority: number;
  readonly split: boolean;
}

export interface UnifiedResumeRequest {
  readonly jobId?: string | null;
  readonly sourceKind?: string;
  readonly editorKind?: string;
  readonly printerId?: string | null;
  readonly draftId?: string | null;
  readonly templateId?: string | null;
  readonly startPage: number;
  readonly endPage?: number | null;
  readonly totalPages?: number | null;
  readonly isBatchSegment?: boolean;
  readonly isContinuation?: boolean;
  readonly jobCopies?: number | null;
  readonly jobSourcePages?: number | null;
  readonly jobOutputPages?: number | null;
  readonly jobSettings?: ResumeJobSettings | null;
}

export interface UnifiedActiveResumeState {
  readonly kind: "range" | "exact_slice";
  readonly summaryText: string;
  readonly totalOutputPages: number;
  readonly cutEveryN: number | null;
  readonly cutFirstGroupN: number | null;
  readonly exactPlan: PrintPlan | null;
}

export type UnifiedRecoverRequest = RecoverJobRequest;

export interface UnifiedRecoveryCutComparison {
  readonly identical: boolean;
  readonly extra_cuts?: readonly number[];
  readonly missing_cuts?: readonly number[];
  readonly extra_pre_print_cuts?: readonly number[];
  readonly missing_pre_print_cuts?: readonly number[];
}

export interface UnifiedOriginalPrinterRecovery {
  readonly printer_id: string;
  readonly name: string;
  readonly status: string;
  readonly can_retry: boolean;
  readonly reasons: readonly string[];
  readonly target_fingerprint?: string | null;
  readonly media_signature?: string | null;
  readonly requires_cut_confirmation?: boolean;
  readonly cut_comparison?: UnifiedRecoveryCutComparison | null;
}

export interface UnifiedSwitchCandidate {
  readonly printer_id: string;
  readonly name: string;
  readonly model: string;
  readonly adapter: string;
  readonly status: string;
  readonly eligible: boolean;
  readonly reasons: readonly string[];
  readonly queue_pages: number;
  readonly queued_jobs: number;
  readonly oldest_queued_at?: number | null;
  readonly reuse_mode: "same_payload" | "batch_variant" | "needs_rerender" | "ineligible" | string;
  readonly variant_id?: string | null;
  readonly needs_rerender: boolean;
  readonly target_fingerprint: string;
  readonly media_signature?: string | null;
  readonly requires_cut_confirmation?: boolean;
  readonly cut_comparison?: UnifiedRecoveryCutComparison | null;
}

export interface UnifiedRecoveryOptions {
  readonly job: {
    readonly id: string;
    readonly name: string;
    readonly status: string;
    readonly printer_id?: string;
    readonly copies?: number;
    readonly detail?: string | null;
    readonly batch_id?: string | null;
    readonly already_handled?: boolean;
    readonly native?: {
      readonly source_pages?: number;
      readonly output_pages?: number;
      readonly settings?: UnifiedPrintSettingsPayload | Readonly<Record<string, unknown>>;
      readonly batch?: UnifiedJobBatchSegment | Readonly<Record<string, unknown>> | null;
      readonly recovery?: {
        readonly resumed_from_job_id?: string;
        readonly resumed_from_page?: number;
        readonly mode?: string;
        readonly handled_action?: string;
      } | null;
    } | null;
    readonly recovery?: {
      readonly resumed_from_job_id?: string;
      readonly resumed_from_page?: number;
      readonly mode?: string;
      readonly handled_action?: string;
    } | null;
  };
  readonly can_recover: boolean;
  readonly already_handled: boolean;
  readonly is_native: boolean;
  readonly total_pages: number;
  readonly confirmed_pages: number;
  readonly confirmed_known: boolean;
  readonly default_resume_page: number;
  readonly page_start_global: number;
  readonly page_end_global: number;
  readonly strategy: SchedulingStrategyId | string;
  readonly batch?:
    | UnifiedBatchProgressSummary
    | {
        readonly batch_id?: string;
        readonly name?: string;
        readonly strategy?: string;
        readonly total_pages: number;
        readonly completed_pages: number;
        readonly unassigned_pages?: number;
        readonly dynamic?: boolean;
        readonly canceled?: boolean;
      }
    | null;
  readonly source_ref?: {
    readonly template_id?: string | null;
    readonly draft_id?: string | null;
    readonly source_kind?: string | null;
    readonly editor_kind?: string | null;
  } | null;
  readonly original_printer: UnifiedOriginalPrinterRecovery;
  readonly candidates: readonly UnifiedSwitchCandidate[];
}

export interface UnifiedRecoverOutcome {
  readonly original_job?: UnifiedJobRecord | Readonly<Record<string, unknown>>;
  readonly continuation_job?: UnifiedJobRecord | Readonly<Record<string, unknown>> | null;
  readonly target_printer_name?: string | null;
  readonly created: boolean;
  readonly batch?: UnifiedBatchProgressSummary | Readonly<Record<string, unknown>> | null;
}

/**
 * Host API & shell capabilities injected into `UnifiedPrintDialog`.
 * Structurally compatible with `UnifiedHostApiClient` (`src/host/unified-api-client.ts`).
 */
export interface UnifiedPrintToastOptions {
  readonly kind?: HostToastKind;
  readonly source?: string;
  readonly sources?: readonly string[];
  readonly clearsSources?: readonly string[];
  readonly details?: readonly HostToastDetailItem[];
}

export interface UnifiedPrintHostServices {
  readonly getPrintCapabilities: (
    printerId: string,
  ) => Promise<PrinterPrintCapabilities | UnifiedPrintCapabilities>;
  readonly previewPrint: (
    input: UnifiedPrintPreviewRequest,
  ) => Promise<UnifiedPrintPreviewResponse | PrintPreviewResponse>;
  readonly submitNativeJob: (
    input: UnifiedNativePrintJobRequest,
  ) => Promise<UnifiedNativePrintJobResponse | NativePrintJobResponse>;
  readonly submitBatchJobs?: (input: BatchPrintJobRequest) => Promise<BatchPrintJobResponse>;
  readonly setPrinterRollMediaKind?: (
    printerId: string,
    rollMediaKind: RollMediaKindInput,
  ) => Promise<PrinterSummary>;
  readonly getSupplyCatalog?: (options?: {
    readonly force?: boolean;
  }) => Promise<SupplyCatalogResponse>;
  readonly proposePrintConfiguration?: (
    printerId: string,
    input: PrintConfigurationRequest,
  ) => Promise<PrintConfigurationProposal>;
  readonly matchDesign?: (input: MatchDesignRequest) => Promise<MatchDesignResponse>;
  readonly getJobRecoveryOptions?: (
    jobId: string,
    resumeFromPage?: number,
  ) => Promise<JobRecoveryOptionsResponse | UnifiedRecoveryOptions>;
  readonly recoverJob?: (
    jobId: string,
    input: RecoverJobRequest,
  ) => Promise<RecoverJobResponse | UnifiedRecoverOutcome>;
  readonly resolveJob?: (
    jobId: string,
    input: ResolveJobRequest,
  ) => Promise<UnifiedJobRecord | Readonly<Record<string, unknown>>>;
  readonly convertMonochromeImage?: (
    input: MonochromeConvertRequest,
    options?: { readonly signal?: AbortSignal },
  ) => Promise<MonochromeConvertResponse>;
  readonly exportPdf?: (input: UnifiedExportPdfRequest) => Promise<ExportPdfResponse>;
  readonly listPrinters?: () => Promise<PrinterSummary[]>;
  readonly syncPrinters?: (
    printerId?: string | null,
    options?: { readonly silent?: boolean; readonly signal?: AbortSignal },
  ) => Promise<void>;
  readonly getDefaultStrategy?: () => SchedulingStrategyId;
  readonly onToast?: (message: string, options?: UnifiedPrintToastOptions) => void;
}

export interface UnifiedPrintDataInput {
  readonly dataView: MonoDataView | null;
  readonly columns?: readonly string[];
  readonly previewRow?: number;
  readonly currentRow?: Record<string, string>;
  readonly onOpenDataPage?: () => void;
}

export interface UnifiedPrintSequenceInput {
  readonly sequence?: SequenceSpec | null;
  readonly onAdvanceSequence?: (nextSequence: SequenceSpec) => void;
  readonly onUpdateSequence?: (nextSequence: SequenceSpec) => void;
}

export interface UnifiedColorDowngradeTarget {
  readonly maxMode: UnifiedColorMode;
  readonly label?: string;
}

export interface UnifiedColorDowngradeOptions {
  readonly trigger: "device" | "supply" | "print";
  readonly onCommitTarget?: () => void;
  readonly onCancelTarget?: () => void;
}

export type UnifiedColorDowngradeCallback = (
  target: UnifiedColorDowngradeTarget,
  options?: UnifiedColorDowngradeOptions,
) => { readonly status: "unchanged" | "upgraded" | "pending_downgrade" } | undefined;

export interface UnifiedPreviewVariantView {
  readonly variantId: string;
  readonly label: string;
  readonly printerIds: readonly string[];
  readonly eligible: boolean;
  readonly error?: string | null;
  readonly pages: readonly UnifiedPreviewPageView[];
  readonly outputOrder: readonly number[];
  readonly cutAfter: readonly boolean[];
  readonly cutAfterUncertain?: readonly boolean[];
  readonly halfCutAfter: readonly (boolean | null)[];
  readonly halfCutAfterUncertain?: readonly boolean[];
  readonly leadingPadDots?: readonly number[];
  readonly leadingPadMm?: readonly number[];
  readonly prePrintCutBefore?: readonly boolean[];
  readonly prePrintCutUncertain?: readonly boolean[];
  readonly prePrintCutEstimated?: boolean;
  readonly pageLengthsMm?: readonly number[];
  readonly totalLengthMm?: number;
  readonly lengthEstimated?: boolean;
  readonly profile: PrintModeProfile | null;
  readonly effectiveSettings?: UnifiedPrintSettingsPayload | null;
}

export interface UnifiedPreviewPageView {
  readonly pngBase64: string;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly widthMm?: number;
  readonly heightMm?: number;
  readonly finalLengthMm?: number;
  readonly deviceMarginMm?: number;
  readonly hasDeviceMargin?: boolean;
  readonly sourceIndex: number;
  readonly cutAfter: boolean;
  readonly halfCutAfter: boolean | null;
}

export interface UnifiedPreparedPreview {
  readonly kind: "native" | "ipp";
  readonly printerId: string;
  readonly adapter: UnifiedPrintAdapter;
  readonly totalSourcePages: number;
  readonly totalOutputPages: number;
  readonly pages: readonly UnifiedPreviewPageView[];
  readonly outputOrder: readonly number[];
  readonly cutAfter: readonly boolean[];
  readonly cutAfterUncertain?: readonly boolean[];
  readonly halfCutAfter: readonly (boolean | null)[];
  readonly halfCutAfterUncertain?: readonly boolean[];
  readonly leadingPadDots?: readonly number[];
  readonly leadingPadMm?: readonly number[];
  readonly prePrintCutBefore?: readonly boolean[];
  readonly prePrintCutUncertain?: readonly boolean[];
  readonly prePrintCutEstimated?: boolean;
  readonly pageLengthsMm?: readonly number[];
  readonly totalLengthMm?: number;
  readonly lengthEstimated?: boolean;
  readonly selectedVariantId?: string | null;
  readonly warnings: readonly string[];
  readonly profile: PrintModeProfile | null;
  readonly selectedProfile?: PrintModeProfile | null;
  readonly effectiveSettings: UnifiedPrintSettingsPayload | null;
  readonly selectedSettings?: UnifiedPrintSettingsPayload | null;
  readonly schedulingSummary: string | null;
  readonly dispatchMode: "fixed" | "pool";
  readonly autoDistribute: boolean;
  readonly splitPlan: UnifiedSplitPlan | null;
  readonly variants: readonly UnifiedPreviewVariantView[];
  readonly groupRejections: Readonly<Record<string, string>>;
  readonly nativeRequest: UnifiedNativePrintJobRequest | null;
  readonly batchRequest: BatchPrintJobRequest | null;
  readonly plan: PrintPlan;
  readonly nextSequence: SequenceSpec | null;
  readonly ippFormat?: "application/pdf" | "image/png";
  readonly rotatePreviewForPortrait?: boolean;
  readonly mediaMismatchBlocked?: boolean;
}

export interface UnifiedPrintNoticeError {
  readonly message: string;
  readonly category?: string | null;
  readonly http?: number | null;
  readonly occurredAt?: number | string | Date | null;
}

export interface UnifiedPrintDialogProps {
  readonly open: boolean;
  readonly document: UnifiedDocument;
  /** Document effective label shape resolved via `app/unified-label-shape.ts` (null when absent). */
  readonly labelShape?: LabelShape | null;
  readonly title?: string;
  readonly unit?: LengthUnit;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly selectedPrinterId: string | null;
  readonly onSelectPrinter: (printerId: string | null) => void;
  readonly host: UnifiedPrintHostServices;
  readonly exportServices?: UnifiedExportServices;
  readonly dataInput?: UnifiedPrintDataInput | null;
  readonly sequenceInput?: UnifiedPrintSequenceInput | null;
  readonly templateId?: string | null;
  readonly draftId?: string | null;
  readonly initialSettings?: Partial<UnifiedPrintDraftSettings> | null;
  readonly initialRange?: Partial<UnifiedPrintRangeState> | null;
  readonly initialTiling?: Partial<UnifiedTilingState> | null;
  readonly tiling?: UnifiedTilingState | null;
  readonly onTilingChange?: (next: UnifiedTilingState) => void;
  readonly initialPool?: Partial<UnifiedPoolState> | null;
  readonly initialResumeRequest?: UnifiedResumeRequest | null;
  readonly initialRecoveryJobId?: string | null;
  readonly initialRecoveryOptions?: UnifiedRecoveryOptions | null;
  readonly autoOpenRecovery?: boolean;
  readonly onRequestColorDowngrade?: UnifiedColorDowngradeCallback;
  readonly onSyncPaperFromDevice?: () => void;
  readonly onMonoImageSettingsChange?: (settings: MonoImageSettings) => void;
  readonly onSettingsChange?: (settings: UnifiedPrintDraftSettings) => void;
  readonly onPendingChange?: (pending: boolean) => void;
  readonly onSubmitted?: (result: {
    readonly kind: "native" | "ipp";
    readonly created: boolean;
    readonly response:
      | UnifiedNativePrintJobResponse
      | NativePrintJobResponse
      | BatchPrintJobResponse;
    readonly nextSequence: SequenceSpec | null;
  }) => void;
  readonly onRecoveryDone?: () => void;
  readonly onClose: () => void;
}
