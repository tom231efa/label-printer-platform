/**
 * Print preview, native job submission, IPP batch submission, pool/split planning,
 * and manual job recovery request/response contracts for the unified editor host client.
 *
 * Every request struct matches Rust's `#[serde(deny_unknown_fields)]` inputs verbatim:
 * - `src/native_preview.rs::PreviewInput`
 * - `src/native_api.rs::NativeInput`
 * - `src/native_pool.rs::VariantInput`
 * - `src/scheduling.rs::Target`
 * - `src/print_settings.rs::PrintSettings`, `JobSourceRef`, `NativeJob`, `JobRecovery`, `BatchSegment`
 * - `src/store_recovery.rs::RecoveryOptions`, `RecoverRequest`, `RecoverOutcome`
 * - `src/api.rs::Resolution`
 * - `src/editor_api.rs::BatchInput` & `src/model.rs::CreateJob`, `Job`
 */
import type { LabelShape } from "../model/index.ts";
import type { ColorCapabilityKind, RollMediaKind } from "../store/index.ts";

export type UnifiedExportPdfOrientation = "landscape" | "portrait";

export interface ExportPdfPageInput {
  readonly png_base64: string;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly label_shape?: LabelShape;
  readonly orientation?: UnifiedExportPdfOrientation;
  readonly upright_bitmap?: boolean;
  readonly clip_to_shape?: boolean;
  readonly draw_outline?: boolean;
}

export interface ExportPdfResponse {
  readonly pdf_base64: string;
  readonly pages: number;
}

export interface PrintModeProfile {
  readonly adapter: string;
  readonly model: string;
  readonly id: string;
  readonly label: string;
  readonly feed_dpi: number;
  readonly head_dpi: number;
  readonly printable_height_points: number;
  readonly min_length_dots: number;
  readonly max_length_dots: number;
  readonly total_max_length_dots: number;
  readonly margin_dots: number;
  readonly min_margin_dots?: number;
  readonly max_margin_dots?: number;
  readonly actual_margin_mm: number;
  readonly tape_width_mm: number;
  readonly cross_min_margin_mm: number;
  readonly limitations?: readonly string[];
  readonly color_capability?: ColorCapabilityKind;
  readonly dynamic_geometry?: boolean;
  readonly label_shape?: LabelShape;
  readonly [key: string]: unknown;
}

export interface CapabilityField {
  readonly supported?: boolean;
  readonly values?: readonly unknown[];
  readonly min?: number;
  readonly max?: number;
  readonly step?: number | null;
  readonly reason?: string;
  readonly note?: string;
  readonly locked?: boolean;
}

export interface PrinterPrintCapabilities {
  readonly adapter: string;
  readonly model: string;
  readonly native: boolean;
  readonly color_capability?: ColorCapabilityKind;
  readonly roll_media_kind?: RollMediaKind;
  readonly roll_media_confirmable?: boolean;
  readonly default_settings: Readonly<Record<string, unknown>>;
  readonly last_used_settings?: Readonly<Record<string, unknown>> | null;
  readonly modes: readonly PrintModeProfile[];
  readonly loaded_media?: Readonly<Record<string, unknown>> | null;
  readonly warnings?: readonly string[];
  readonly fields: Readonly<Record<string, CapabilityField | undefined>>;
  readonly copies?: {
    readonly min: number;
    readonly max: number;
    readonly max_output_pages?: number;
  };
  readonly limits?: {
    readonly max_source_pages?: number;
    readonly max_png_bytes?: number;
    readonly max_source_bytes?: number;
    readonly max_encoded_bytes?: number;
  };
}

export interface PrintSettingsPayload {
  mode: string;
  cut_mode?: string;
  cut_every_n?: number;
  half_cut?: boolean;
  cut_at_end?: boolean;
  pre_print_cut?: boolean;
  margin_mm?: number | null;
  mirror?: boolean;
  reverse_order?: boolean;
  collate?: boolean;
  media_code?: string;
  two_color?: boolean;
  brightness?: number;
  color_balance?: [number, number, number];
  bicolor_dither?: boolean;
}

export interface PrintPreviewPage {
  readonly png_base64: string;
  readonly width: number;
  readonly height: number;
}

export interface PrintPreviewResponse {
  readonly effective_settings: PrintSettingsPayload;
  readonly source_pages: readonly PrintPreviewPage[];
  readonly output_order: readonly number[];
  readonly cut_after: readonly boolean[];
  readonly cut_after_uncertain?: readonly boolean[];
  readonly half_cut_after: readonly (boolean | null)[];
  readonly half_cut_requested: boolean;
  readonly leading_pad_dots?: readonly number[];
  readonly leading_pad_mm?: readonly number[];
  readonly pre_print_cut_before?: readonly boolean[];
  readonly pre_print_cut_estimated?: boolean;
  readonly page_lengths_mm?: readonly number[];
  readonly total_length_mm?: number;
  readonly length_estimated?: boolean;
  readonly encoded_bytes: number;
  readonly warnings: readonly string[];
  readonly profile: PrintModeProfile;
  readonly selected_profile?: PrintModeProfile | null;
  readonly selected_settings?: PrintSettingsPayload | null;
  readonly media_signature: string | null;
  readonly target_fingerprint: string;
  readonly plan_fingerprint?: string | null;
  readonly dispatch_mode: "fixed" | "pool";
  readonly scheduling_strategy: string;
  readonly scheduling: Readonly<Record<string, unknown>>;
  readonly priority: number;
}

export interface JobSourceRefPayload {
  readonly template_id?: string;
  readonly draft_id?: string;
  readonly source_kind?: string;
}

export interface NativePrintJobRecord {
  readonly id: string;
  readonly printer_id: string;
  readonly name: string;
  readonly status: string;
  readonly copies: number;
  readonly created_at: number;
}

export interface NativePrintJobResponse {
  readonly job: NativePrintJobRecord;
  readonly created: boolean;
  readonly scheduling?: unknown;
}

export type UnifiedSchedulingStrategy = "model_and_media" | "width_and_color";

/**
 * Full wire representation of `src/print_settings.rs::PrintSettings` (`#[serde(default, deny_unknown_fields)]`).
 */
export interface UnifiedPrintSettingsPayload {
  readonly mode?: string;
  readonly density?: number | null;
  readonly cut_mode?: string;
  readonly cut_every_n?: number | null;
  readonly cut_first_group_n?: number | null;
  readonly half_cut?: boolean;
  readonly half_cut_continuous?: boolean;
  readonly half_cut_error_detection?: boolean;
  readonly drop_stop?: boolean;
  readonly chain_print?: boolean;
  readonly special_tape_no_cut?: boolean;
  readonly margin_mm?: number | null;
  readonly mirror?: boolean;
  readonly reverse_order?: boolean;
  readonly collate?: boolean;
  readonly expected_media_type?: number | null;
  readonly acknowledge_media_recommendations?: boolean;
  readonly media_code?: string | null;
  readonly cut_at_end?: boolean | null;
  readonly label_width_mm?: number | null;
  readonly label_length_mm?: number | null;
  readonly media_sense?: string | null;
  readonly gap_mm?: number | null;
  readonly gap_offset_mm?: number | null;
  readonly speed_ips?: string | null;
  readonly rotate_180?: boolean | null;
  readonly thermal_mode?: string | null;
  readonly post_print?: string | null;
  readonly backfeed_after_cut?: boolean | null;
  readonly fbpl_quality?: string | null;
  readonly rfid_media?: boolean | null;
  readonly peeler?: boolean | null;
  readonly wait_sec?: number | null;
  readonly media_block_base64?: string | null;
  readonly two_color?: boolean | null;
  readonly brightness?: number | null;
  readonly color_balance?: readonly [number, number, number] | null;
  readonly bicolor_dither?: boolean | null;
  readonly custom_record?: string | null;
  readonly die_cut_width_offset?: number | null;
  readonly die_cut_length_offset?: number | null;
  readonly pre_print_cut?: boolean | null;
}

/** Matches `src/native_pool.rs::VariantInput` (`#[serde(deny_unknown_fields)]`). */
export interface UnifiedVariantInput {
  readonly variant_id: string;
  readonly representative_printer_id: string;
  readonly settings: UnifiedPrintSettingsPayload;
  readonly pages_base64: readonly string[];
  readonly warnings?: readonly string[];
}

/** Matches `src/scheduling.rs::Target` (`#[serde(deny_unknown_fields)]`). */
export interface UnifiedCandidateTarget {
  readonly printer_id: string;
  readonly target_fingerprint: string;
  readonly media_signature: string;
  readonly variant_id?: string;
}

/** Matches `src/scheduling.rs::Candidate`. */
export interface UnifiedSchedulingCandidate {
  readonly printer_id: string;
  readonly name: string;
  readonly status?: string;
  readonly eligible: boolean;
  readonly reasons: readonly string[];
  readonly queue_pages: number | null;
  readonly queued_jobs?: number;
  readonly unsettled_jobs?: number;
  readonly oldest_queued_at?: number | null;
  readonly last_seen?: number | null;
  readonly status_age_seconds?: number | null;
  readonly feed_dpi?: number | null;
  readonly head_dpi?: number | null;
  readonly printable_height_points?: number | null;
  readonly variant_id?: string | null;
  readonly rank?: number | null;
}

/** Matches `src/scheduling.rs::PoolPlan` (and fixed-target scheduling summary). */
export interface UnifiedPoolPlan {
  readonly strategy: UnifiedSchedulingStrategy | string;
  readonly selected_printer_id: string | null;
  readonly reason: string;
  readonly candidates: readonly UnifiedSchedulingCandidate[];
  readonly targets: readonly UnifiedCandidateTarget[];
  readonly max_status_age_seconds?: number;
  readonly warnings?: readonly string[];
}

/** Matches `src/scheduling_split.rs::SplitSegment` flattened with `SplitPreviewSegment`. */
export interface UnifiedSplitSegment {
  readonly segment_index: number;
  readonly printer_id: string;
  readonly name: string;
  readonly variant_id: string;
  readonly page_start: number;
  readonly page_end: number;
  readonly page_count: number;
  readonly queue_pages_before: number;
  readonly queue_pages_after: number;
  readonly cut_after?: readonly boolean[];
  readonly half_cut_after?: readonly (boolean | null)[];
  readonly leading_pad_dots?: readonly number[];
  readonly leading_pad_mm?: readonly number[];
  readonly page_lengths_mm?: readonly number[];
  readonly pre_print_cut_before?: readonly boolean[];
  readonly effective_settings?: UnifiedPrintSettingsPayload;
  readonly profile?: PrintModeProfile | null;
}

/** Matches `src/scheduling_split.rs::SplitPlan` / `src/native_pool.rs::SplitPreviewPlan`. */
export interface UnifiedSplitPlan {
  readonly total_pages: number;
  readonly split_active: boolean;
  readonly segments: readonly UnifiedSplitSegment[];
}

/** Matches `src/native_pool.rs::build_variant_previews` response entries. */
export interface UnifiedPreviewVariantResponse {
  readonly variant_id: string;
  readonly representative_printer_id: string;
  readonly adapter?: string;
  readonly model?: string;
  readonly profile_key?: string;
  readonly eligible: boolean;
  readonly error: string | null;
  readonly effective_settings?: UnifiedPrintSettingsPayload;
  readonly profile?: PrintModeProfile | null;
  readonly use_primary_pages?: boolean;
  readonly page_dimensions?: readonly { readonly width: number; readonly height: number }[];
  readonly source_pages?: readonly PrintPreviewPage[];
  readonly output_order?: readonly number[];
  readonly cut_after?: readonly boolean[];
  readonly cut_after_uncertain?: readonly boolean[];
  readonly half_cut_after?: readonly (boolean | null)[];
  readonly half_cut_after_uncertain?: readonly boolean[];
  readonly half_cut_requested?: boolean;
  readonly leading_pad_dots?: readonly number[];
  readonly leading_pad_mm?: readonly number[];
  readonly pre_print_cut_before?: readonly boolean[];
  readonly pre_print_cut_uncertain?: readonly boolean[];
  readonly pre_print_cut_estimated?: boolean;
  readonly page_lengths_mm?: readonly number[];
  readonly total_length_mm?: number;
  readonly length_estimated?: boolean;
  readonly encoded_bytes?: number;
  readonly warnings?: readonly string[];
  readonly printer_ids: readonly string[];
}

/**
 * Matches `src/native_preview.rs::PreviewInput` (`#[serde(deny_unknown_fields)]`).
 * Notably uses `candidate_printer_ids` and `group_rejections` (NOT `dispatch_mode` / `candidate_targets`).
 */
export interface UnifiedPrintPreviewRequest {
  readonly printer_id: string;
  readonly pages_base64: readonly string[];
  readonly copies?: number;
  readonly settings?: UnifiedPrintSettingsPayload | null;
  readonly candidate_printer_ids?: readonly string[];
  readonly priority?: number;
  readonly scheduling_strategy?: UnifiedSchedulingStrategy | string;
  readonly variants?: readonly UnifiedVariantInput[];
  readonly split?: boolean;
  readonly group_rejections?: Readonly<Record<string, string>>;
  readonly tiled?: boolean;
}

/** Matches `POST /api/print/preview` response in `src/native_preview.rs::build_preview`. */
export interface UnifiedPrintPreviewResponse
  extends Omit<PrintPreviewResponse, "effective_settings" | "selected_settings" | "scheduling"> {
  readonly effective_settings: UnifiedPrintSettingsPayload;
  readonly selected_settings?: UnifiedPrintSettingsPayload | null;
  readonly scheduling: UnifiedPoolPlan;
  readonly variants?: readonly UnifiedPreviewVariantResponse[];
  readonly auto_distribute?: boolean;
  readonly split_plan?: UnifiedSplitPlan | null;
  readonly split?: boolean;
}

export interface UnifiedJobSourceRef extends JobSourceRefPayload {
  readonly editor_kind?: "mono" | "color" | "unified";
}

/** Matches `src/native_api.rs::NativeInput` (`#[serde(deny_unknown_fields)]`). */
export interface UnifiedNativePrintJobRequest {
  readonly printer_id: string;
  readonly name: string;
  readonly pages_base64: readonly string[];
  readonly copies: number;
  readonly settings: UnifiedPrintSettingsPayload;
  readonly media_signature: string | null;
  readonly target_fingerprint: string | null;
  readonly plan_fingerprint?: string;
  readonly idempotency_key: string;
  readonly dispatch_mode: "fixed" | "pool";
  readonly candidate_targets: readonly UnifiedCandidateTarget[];
  readonly priority: number;
  readonly scheduling_strategy?: UnifiedSchedulingStrategy | string;
  readonly variants?: readonly UnifiedVariantInput[];
  readonly split?: boolean;
  readonly source_ref?: UnifiedJobSourceRef;
  readonly tiled?: boolean;
}

/** Matches `src/print_settings.rs::BatchSegment`. */
export interface UnifiedJobBatchSegment {
  readonly batch_id: string;
  readonly segment_index: number;
  readonly total_segments: number;
  readonly page_start: number;
  readonly page_end: number;
  readonly batch_total_pages: number;
}

/** Matches `src/print_settings.rs::JobRecovery`. */
export interface UnifiedJobRecoveryMeta {
  readonly resumed_from_job_id?: string;
  readonly resumed_from_page?: number;
  readonly mode?: string;
  readonly handled_action?: string;
  readonly handled_at?: number;
  readonly continuation_job_id?: string;
  readonly continuation_job_ids?: readonly string[];
  readonly confirmed_completed_pages?: number;
  readonly handled_idempotency_key?: string;
}

/** Matches `src/print_settings.rs::NativeJob`. */
export interface UnifiedNativeJobMeta {
  readonly settings: UnifiedPrintSettingsPayload;
  readonly source_pages: number;
  readonly output_pages: number;
  readonly codec_version: number;
  readonly media_signature: string | null;
  readonly assignment?: Readonly<Record<string, unknown>> | null;
  readonly batch?: UnifiedJobBatchSegment | null;
  readonly confirmed_pages?: number | null;
  readonly recovery?: UnifiedJobRecoveryMeta | null;
  readonly source_ref?: UnifiedJobSourceRef | null;
  readonly tiled?: boolean;
}

/** Matches `src/model.rs::Job`. */
export interface UnifiedJobRecord {
  readonly id: string;
  readonly printer_id: string;
  readonly name: string;
  readonly document_format: string;
  readonly copies: number;
  readonly status: string;
  readonly created_at: number;
  readonly updated_at: number;
  readonly remote_job_id?: number | null;
  readonly detail?: string | null;
  readonly payload_sha256: string;
  readonly payload_bytes: number;
  readonly target_fingerprint?: string;
  readonly native?: UnifiedNativeJobMeta | null;
  readonly recovery?: UnifiedJobRecoveryMeta | null;
  readonly priority?: number;
  readonly queue_order?: number;
  readonly batch_id?: string | null;
}

/** Matches `src/native_pool.rs::BatchSegmentView`. */
export interface UnifiedBatchSegmentView {
  readonly job_id: string;
  readonly printer_id: string;
  readonly printer_name: string;
  readonly page_start: number;
  readonly page_end: number;
  readonly output_pages: number;
  readonly confirmed_pages: number;
  readonly status: string;
  readonly handled_action?: string;
  readonly resumed_from_job_id?: string;
  readonly continuation_job_id?: string;
  readonly created_at: number;
}

/** Matches `src/native_pool.rs::BatchProgressSummary`. */
export interface UnifiedBatchProgressSummary {
  readonly batch_id: string;
  readonly name: string;
  readonly strategy: UnifiedSchedulingStrategy | string;
  readonly total_pages: number;
  readonly completed_pages: number;
  readonly created_at: number;
  readonly dynamic?: boolean;
  readonly unassigned_pages?: number;
  readonly unassigned_ranges?: readonly { readonly start: number; readonly end: number }[];
  readonly canceled?: boolean;
  readonly canceled_pages?: number;
  readonly segments: readonly UnifiedBatchSegmentView[];
}

/** Matches `POST /api/jobs/native` responses in `src/native_api.rs::create`. */
export interface UnifiedNativePrintJobResponse {
  readonly job: UnifiedJobRecord;
  readonly created: boolean;
  readonly scheduling?: UnifiedPoolPlan | null;
  readonly jobs?: readonly UnifiedJobRecord[];
  readonly batch?: UnifiedBatchProgressSummary | null;
  readonly split_plan?: UnifiedSplitPlan;
}

/** Matches `src/model.rs::CreateJob` (`#[serde(deny_unknown_fields)]`). */
export interface BatchJobItemRequest {
  readonly printer_id: string;
  readonly name: string;
  readonly document_format: string;
  readonly copies: number;
  readonly payload_base64: string;
  readonly idempotency_key: string;
}

/** Matches `src/editor_api.rs::BatchInput` (`#[serde(deny_unknown_fields)]`). */
export interface BatchPrintJobRequest {
  readonly batch_id: string;
  readonly jobs: readonly BatchJobItemRequest[];
}

/** Matches `POST /api/jobs/batch` response in `src/editor_api.rs::create_batch`. */
export interface BatchPrintJobResponse {
  readonly jobs: readonly UnifiedJobRecord[];
  readonly created: boolean;
}

/** Matches `src/protocol/page_record.rs::RecoveryRecordComparison`. */
export interface RecoveryCutComparison {
  readonly identical: boolean;
  readonly page_count_mismatch?: boolean;
  readonly extra_cuts?: readonly number[];
  readonly missing_cuts?: readonly number[];
  readonly extra_pre_print_cuts?: readonly number[];
  readonly missing_pre_print_cuts?: readonly number[];
}

/** Matches `src/store_recovery.rs::OriginalPrinterRecovery`. */
export interface OriginalPrinterRecoveryResponse {
  readonly printer_id: string;
  readonly name: string;
  readonly status: string;
  readonly can_retry: boolean;
  readonly reasons: readonly string[];
  readonly target_fingerprint: string | null;
  readonly media_signature: string | null;
  readonly requires_cut_confirmation?: boolean;
  readonly cut_comparison?: RecoveryCutComparison | null;
}

/** Matches `src/store_recovery.rs::SwitchCandidate`. */
export interface SwitchCandidateResponse {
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
  readonly media_signature: string | null;
  readonly requires_cut_confirmation?: boolean;
  readonly cut_comparison?: RecoveryCutComparison | null;
}

/** Matches `GET /api/jobs/{id}/recovery` (`src/store_recovery.rs::RecoveryOptions`). */
export interface JobRecoveryOptionsResponse {
  readonly job: UnifiedJobRecord;
  readonly can_recover: boolean;
  readonly already_handled: boolean;
  readonly is_native: boolean;
  readonly total_pages: number;
  readonly confirmed_pages: number;
  readonly confirmed_known: boolean;
  readonly default_resume_page: number;
  readonly evaluated_resume_page?: number;
  readonly page_start_global: number;
  readonly page_end_global: number;
  readonly strategy: UnifiedSchedulingStrategy | string;
  readonly batch?: UnifiedBatchProgressSummary | null;
  readonly source_ref?: UnifiedJobSourceRef | null;
  readonly original_printer: OriginalPrinterRecoveryResponse;
  readonly candidates: readonly SwitchCandidateResponse[];
}

/** Matches `POST /api/jobs/{id}/recover` (`src/store_recovery.rs::RecoverRequest`, `deny_unknown_fields`). */
export interface RecoverJobRequest {
  readonly action: "retry" | "switch_printer" | "abandon";
  readonly auto_assign?: boolean;
  readonly resume_from_page?: number;
  readonly confirmed_pages?: number;
  readonly target_printer_id?: string;
  readonly target_fingerprint?: string;
  readonly media_signature?: string;
  readonly note?: string;
  readonly confirm_cut_changes?: boolean;
  readonly idempotency_key: string;
}

/** Matches `POST /api/jobs/{id}/recover` response (`src/store_recovery.rs::RecoverOutcome`). */
export interface RecoverJobResponse {
  readonly original_job: UnifiedJobRecord;
  readonly continuation_job?: UnifiedJobRecord | null;
  readonly continuation_jobs?: readonly UnifiedJobRecord[];
  readonly target_printer_name?: string | null;
  readonly created: boolean;
  readonly batch?: UnifiedBatchProgressSummary | null;
}

/** Matches `POST /api/jobs/{id}/resolve` (`src/api.rs::Resolution`, `deny_unknown_fields`). */
export interface ResolveJobRequest {
  readonly outcome: "completed" | "failed";
  readonly note: string;
}
