import type {
  NativePrintSettings,
  PrintCapabilities,
  PrintModeProfile,
  SchedulingStrategyId,
} from "./print.ts";

export type NativeApiFn = (path: string, method?: string, body?: unknown) => Promise<unknown>;

export interface NativePreviewPage {
  index?: number;
  source_index?: number;
  physical_index?: number;
  width?: number;
  height?: number;
  width_px?: number;
  height_px?: number;
  png_base64?: string;
  cut_after?: boolean;
  cut_after_uncertain?: boolean;
  half_cut_after?: boolean | null;
  half_cut_after_uncertain?: boolean;
  pre_print_cut_uncertain?: boolean | null;
  chain_after?: boolean;
  physical_length_mm?: number | null;
  length_estimated?: boolean;
  profile?: PrintModeProfile;
  settings?: NativePrintSettings;
  [key: string]: unknown;
}

export interface PageCutStatus {
  label: string;
  tone: "good" | "busy" | "off" | "pending";
  tip: string;
}

export interface FrozenCandidateTarget {
  printer_id: string;
  target_fingerprint: string;
  media_signature: string;
  variant_id?: string;
}

export interface PoolVariantGroup {
  variant_id: string;
  representative: PoolPrinterSummary;
  capabilities: PrintCapabilities;
  settings: NativePrintSettings;
  profile: PrintModeProfile;
  profile_key: string;
  printer_ids: string[];
}

export interface PreparedPoolVariant {
  variant_id: string;
  representative_printer_id: string;
  settings: NativePrintSettings;
  pages_base64: string[];
  warnings: string[];
}

export interface NativePreviewResponse {
  pages?: NativePreviewPage[];
  source_pages?: NativePreviewPage[];
  output_order?: number[];
  cut_after_uncertain?: boolean[];
  half_cut_after_uncertain?: boolean[];
  pre_print_cut_uncertain?: boolean[];
  page_lengths_mm?: number[];
  total_length_mm?: number;
  length_estimated?: boolean;
  effective_settings?: NativePrintSettings;
  selected_profile?: PrintModeProfile;
  selected_settings?: NativePrintSettings;
  variants?: Array<{
    variant_id?: string;
    id?: string;
    pages?: NativePreviewPage[];
    [key: string]: unknown;
  }>;
  scheduling?: Record<string, unknown>;
  media_signature?: string | null;
  target_fingerprint?: string | null;
  plan_fingerprint?: string | null;
  [key: string]: unknown;
}

export interface PreparedNativeJob {
  request: Record<string, unknown>;
  preview: NativePreviewResponse;
  scheduling?: Record<string, unknown>;
  variants?: unknown[];
  groupRejections?: Record<string, string> | null;
  [key: string]: unknown;
}

export interface NativeSubmissionController {
  hasPending: () => boolean;
  discard: () => void;
  send: (request: Record<string, unknown>) => Promise<Record<string, unknown>>;
}

export interface SchedulingStrategyOption {
  value: SchedulingStrategyId;
  label: string;
}

export interface PoolPrinterSummary {
  id: string;
  name?: string;
  adapter?: string;
  model?: string;
  enabled?: boolean;
  color_capability?: string;
  capabilities?: PrintCapabilities;
  status?: string | Record<string, unknown>;
  supply?: Record<string, unknown> | null;
  tape_width_mm?: number;
  media_width_mm?: number;
  [key: string]: unknown;
}

export interface NativePieceGeometry {
  width: number;
  height: number;
  bottomPadding: number;
}
