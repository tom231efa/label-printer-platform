export type * from "./print-pool.ts";

export type PrintModeId =
  | "default"
  | "standard"
  | "high_resolution"
  | "fast"
  | "medium"
  | "slow"
  | "high_quality"
  | "vivid";

export type CutModeId = "each_label" | "after_job" | "every_n" | "none";

export type CutStyleId = "full" | "interval" | "half" | "none";

export type BrotherExtraAdapter = "brother_ql" | "brother_ql2" | "brother_fbpl" | "brother_tdrj";

export type OptionalSettingKey =
  | "media_code"
  | "cut_at_end"
  | "custom_record"
  | "label_width_mm"
  | "label_length_mm"
  | "media_sense"
  | "gap_mm"
  | "gap_offset_mm"
  | "speed_ips"
  | "rotate_180"
  | "thermal_mode"
  | "post_print"
  | "backfeed_after_cut"
  | "fbpl_quality"
  | "rfid_media"
  | "peeler"
  | "wait_sec"
  | "media_block_base64"
  | "die_cut_width_offset"
  | "die_cut_length_offset"
  | "pre_print_cut";

export type MediaSenseId = "continuous" | "gap" | "black_mark";

export type ThermalModeId = "direct_thermal" | "thermal_transfer";

export type PostPrintId = "tear_on" | "tear_off" | "peel" | "full_cutter" | "partial_cutter";

export type FbplQualityId = "draft" | "standard" | "optimum";

export type ConfigurationSourceId = "device" | "driver_default" | "last_used" | "current";

export type SchedulingStrategyId = "model_and_media" | "width_and_color";

export interface NativePrintSettings {
  mode: PrintModeId;
  density: number | null;
  cut_mode: CutModeId;
  cut_every_n: number | null;
  cut_first_group_n?: number | null;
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
  acknowledge_media_recommendations: boolean;
  expected_media_type: number | null;
  media_code?: string;
  cut_at_end?: boolean;
  custom_record?: string;
  label_width_mm?: number;
  label_length_mm?: number;
  media_sense?: MediaSenseId;
  gap_mm?: number;
  gap_offset_mm?: number;
  speed_ips?: string;
  rotate_180?: boolean;
  thermal_mode?: ThermalModeId;
  post_print?: PostPrintId;
  backfeed_after_cut?: boolean;
  fbpl_quality?: FbplQualityId;
  rfid_media?: boolean;
  peeler?: boolean;
  wait_sec?: number;
  media_block_base64?: string;
  die_cut_width_offset?: number;
  die_cut_length_offset?: number;
  pre_print_cut?: boolean;
  [key: string]: unknown;
}

export interface PrintModeProfile {
  id?: string;
  mode?: string;
  feed_dpi: number;
  head_dpi: number;
  printable_height_points: number;
  min_length_dots: number;
  max_length_dots: number;
  total_max_length_dots?: number;
  margin_dots?: number;
  min_margin_dots?: number;
  max_margin_dots?: number;
  actual_margin_mm?: number;
  tape_width_mm?: number;
  cross_min_margin_mm?: number;
  media_code?: string;
  media_shape?: string;
  length_offset_mm?: number | null;
  center_hole_no_print_mm?: number | null;
  label_shape?: unknown;
  upright_bitmap?: boolean;
  dots_per_mm?: number;
  label_width_mm?: number;
  label_length_mm?: number | null;
  max_bitmap_width_dots?: number;
  max_bitmap_height_dots?: number;
  custom_size?: boolean;
  custom_side_margin_mm?: number | null;
  [key: string]: unknown;
}

export interface QlMediaCatalogItem {
  code: string;
  name?: string;
  kind: "continuous" | "die_cut" | string;
  width_mm: number;
  length_mm?: number | null;
  printable_pins: number;
  printable_length_dots_300?: number | null;
  length_offset_dots?: number;
  fixed_margin_dots_300?: number | null;
  fixed_margin_mm?: number | null;
  shape?: string;
  label_shape?: unknown;
  center_hole_no_print_mm?: number | null;
  two_color?: boolean;
  [key: string]: unknown;
}

export interface FbplRfidLabelShapeRule {
  min_label_length_mm_exclusive: number | null;
  label_shape: unknown;
}

export interface TdrjPaperCatalogItem {
  code: string;
  name?: string;
  sensor_mode: "continuous" | "die_cut" | "black_mark" | string;
  width_mm: number;
  length_mm?: number | null;
  printable_pins: number;
  printable_length_dots?: number | null;
  [key: string]: unknown;
}

export interface PrintFieldCapability {
  supported?: boolean;
  adjustable?: boolean;
  locked?: boolean;
  synthesis_supported?: boolean;
  fixed?: number | null;
  min?: number;
  max?: number;
  continuous_min?: number;
  continuous_max?: number;
  step?: number;
  values?: unknown[];
  label_shapes?: readonly FbplRfidLabelShapeRule[];
  reason?: string;
  [key: string]: unknown;
}

export interface PrintCapabilities {
  native?: boolean;
  adapter: string;
  model?: string;
  color_capability?: string;
  default_settings?: Partial<NativePrintSettings>;
  fields?: Record<string, PrintFieldCapability>;
  modes?: PrintModeProfile[];
  profiles?: Record<string, PrintModeProfile> | PrintModeProfile[];
  loaded_media?: {
    width_mm?: number;
    media_type?: number;
    matched_code?: string;
    appearance?: {
      width_mm?: number;
      [key: string]: unknown;
    };
    [key: string]: unknown;
  } | null;
  recommendations?: {
    settings?: Partial<NativePrintSettings>;
    warnings?: string[];
    [key: string]: unknown;
  } | null;
  size_bounds?: {
    min_width_mm?: number;
    max_width_mm?: number;
    min_length_mm?: number;
    max_length_mm?: number;
  };
  tdrj_hardware?: {
    head_pins?: number;
    min_continuous_margin_dots?: number;
    max_continuous_margin_dots?: number;
    min_raster_lines?: number;
    max_raster_lines?: number;
    min_peeler_lines?: number;
    min_cutter_lines?: number;
    max_width_mm?: number;
    [key: string]: unknown;
  };
  [key: string]: unknown;
}

export interface PrintSettingAdjustment {
  field: string;
  from: unknown;
  to: unknown;
}

export interface CoordinatePrintSettingsResult {
  settings: NativePrintSettings;
  adjusted: PrintSettingAdjustment[];
}

export interface CutUiEndCutSupport {
  canEndCut: boolean;
  canEndKeep: boolean;
  canToggle: boolean;
  defaultEndCut: boolean;
}

export interface CutUiCapabilities {
  styles: CutStyleId[];
  endCutFor: (style: CutStyleId) => CutUiEndCutSupport;
}

export interface CutUiState {
  style: CutStyleId;
  endCut: boolean;
  exact: boolean;
}

export interface PrintContentHints {
  bitmap_images: number;
  solid_fills?: number;
  limited_barcodes?: number;
}

export interface PrintConfigurationChange {
  field: string;
  from: unknown;
  to: unknown;
  reason: string;
}

export interface PrintConfigurationProposal {
  source: ConfigurationSourceId;
  apply_allowed: boolean;
  proposed_settings?: NativePrintSettings;
  changes: PrintConfigurationChange[];
  warnings: string[];
  unresolved: string[];
  [key: string]: unknown;
}

export interface PrintConfigurationStatus {
  source: ConfigurationSourceId;
  proposal: PrintConfigurationProposal | null;
  busy: boolean;
  error: string;
  message: string;
  canUndo: boolean;
}

export interface PrintConfigurationController {
  status: () => PrintConfigurationStatus;
  invalidate: (options?: { clearUndo?: boolean }) => void;
  setSource: (value: ConfigurationSourceId) => void;
  generate: () => Promise<PrintConfigurationProposal | null>;
  apply: () => NativePrintSettings;
  undo: () => NativePrintSettings;
}

export interface AutoConfigMatchToken {
  readonly version: number;
  readonly printerId: string;
  readonly contextKey: string;
}

export interface AutoConfigCommitResult<TSnapshot> {
  readonly applied: boolean;
  readonly stale: boolean;
  readonly undo: TSnapshot | null;
}

export interface AutoConfigTracker<TSnapshot extends { readonly printerId: string }> {
  version: () => number;
  invalidate: () => number;
  begin: (printerId: string | null | undefined, contextKey?: string) => AutoConfigMatchToken;
  isCurrent: (
    token: AutoConfigMatchToken | null | undefined,
    printerId: string | null | undefined,
    contextKey?: string,
  ) => boolean;
  commit: (
    token: AutoConfigMatchToken | null | undefined,
    params: {
      readonly printerId: string | null | undefined;
      readonly contextKey?: string;
      readonly hasChanges: boolean;
      readonly snapshot?: TSnapshot | null;
    },
  ) => AutoConfigCommitResult<TSnapshot>;
  takeUndo: (printerId: string | null | undefined) => TSnapshot | null;
  peekUndo: (printerId: string | null | undefined) => TSnapshot | null;
}

export interface AsyncGuard {
  readonly isMounted: () => boolean;
  readonly markMounted: () => void;
  readonly markUnmounted: () => void;
  readonly invalidateAll: () => void;
  readonly invalidate: (key: string) => void;
  readonly invalidatePrefix: (prefix: string) => void;
  readonly version: (key: string) => number;
  readonly begin: (key: string) => () => boolean;
  readonly beginAbort: (key: string) => AbortSignal;
}

export interface FbplBitmapDimensions {
  width: number;
  height: number;
  dots_per_mm: number;
}

export interface TdrjCustomGeometry {
  printablePins: number;
  printableLengthDots: number;
  physicalLengthDots: number;
  sideMarginMm: number;
}

export interface ParsedTdrjMediaBlock {
  sensorMode: "continuous" | "die_cut" | "black_mark";
  widthMm: number;
  lengthMm: number;
  printablePins: number;
  printableLengthDots: number;
  pinOffsetLeft: number;
}
