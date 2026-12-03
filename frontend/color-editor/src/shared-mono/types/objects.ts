export type MonoObjectType =
  | "text"
  | "datetime"
  | "image"
  | "rect"
  | "ellipse"
  | "line"
  | "polygon"
  | "arc"
  | "barcode"
  | "symbol"
  | "frame";

export type MonoTextBoxMode =
  | "clip"
  | "free_size"
  | "auto_length"
  | "long_text"
  | "fixed_frame"
  | "fixed_frame_wrap";

export type MonoTextEffect =
  | "none"
  | "shadow"
  | "shadow_light"
  | "outline"
  | "surround"
  | "horizontal_stripe"
  | "frame"
  | "frame_highlight"
  | "faded";

export type MonoTextAlign = "left" | "center" | "right" | "justify";

export type MonoTextValign = "top" | "middle" | "bottom";

export type MonoTextBaseline = "standard" | "center";

export type MonoTextBgFill = "transparent" | "solid";

export type MonoShapeType = "rect" | "ellipse" | "line" | "polygon" | "arc";

export type MonoLineStyle = "solid" | "dash" | "dot" | "dash_dot" | "dash_dot_dot" | "double";

export type MonoLineEndpoint =
  | "none"
  | "arrow_filled"
  | "arrow_open"
  | "diamond"
  | "circle"
  | "square";

export type MonoFillPattern =
  | "none"
  | "solid"
  | "horizontal"
  | "vertical"
  | "diag_right"
  | "diag_left"
  | "cross"
  | "diag_cross"
  | "dots_light"
  | "dots_dense";

export type MonoArcKind = "pie" | "chord" | "open";

export type MonoTableLineStyle = "solid" | "dash" | "dot" | "dash_dot" | "dash_dot_dot";

export type MonoTableBorderRegion = "outer" | "inner_h" | "inner_v";

export type MonoTableBorderStyle = "none" | MonoTableLineStyle;

export interface MonoTableBorderRegionSpec {
  style: MonoTableBorderStyle;
  width_mm: number;
}

export interface MonoTableBorders {
  outer: MonoTableBorderRegionSpec;
  inner_h: MonoTableBorderRegionSpec;
  inner_v: MonoTableBorderRegionSpec;
}

export type MonoTableCellKind = "text" | "barcode" | "image" | "datetime";

export type MonoDateTimeUpdateMode = "at_print" | "manual" | "at_open" | "at_save";

export type MonoDateTimeOffsetUnit = "years" | "months" | "weeks" | "days" | "hours" | "minutes";

export interface MonoDateTimeOffset {
  years: number;
  months: number;
  weeks: number;
  days: number;
  hours: number;
  minutes: number;
}

export interface MonoDateTimeField {
  dt_format?: string;
  dt_update_mode?: MonoDateTimeUpdateMode;
  dt_fixed_value?: string;
  dt_half_width?: boolean;
  dt_offset?: Partial<MonoDateTimeOffset>;
  dt_offset_field?: string;
  dt_offset_field_unit?: MonoDateTimeOffsetUnit;
  dt_offset_field_sign?: 1 | -1;
}

export type MonoBarcodeSizeMode = "px" | "mm";

export type MonoBarcodeOptionKey =
  | "check_digit"
  | "wide_ratio"
  | "nw7_start_code"
  | "nw7_stop_code"
  | "prepend_ai01"
  | "stacked_segments"
  | "qr_ec_level"
  | "qr_version"
  | "charset"
  | "rmqr_size"
  | "dm_shape"
  | "pdf417_cols"
  | "pdf417_rows"
  | "pdf417_ec_level"
  | "pdf417_compact"
  | "maxicode_mode"
  | "maxicode_postal"
  | "maxicode_country"
  | "maxicode_service";

export interface MonoBarcodeOptionChoice {
  value: string | number;
  label: string;
}

export interface MonoBarcodeOptionDef {
  key: MonoBarcodeOptionKey;
  label: string;
  kind: "boolean" | "select" | "number" | "optional_number" | "text";
  default?: unknown;
  min?: number;
  max?: number;
  step?: number;
  placeholder?: string;
  choices?: MonoBarcodeOptionChoice[];
  visible_when?: {
    key: string;
    values: string[];
  };
  tip?: string;
}

export interface MonoBarcodeSpec {
  id: string;
  name: string;
  group?: string;
  group_label?: string;
  two_dimensional?: boolean;
  supports_bar_height?: boolean;
  supports_include_text?: boolean;
  supports_check_digit?: boolean;
  narrow_bar_mm_range?: [number, number];
  bar_height_mm_range?: [number, number] | null;
  bar_height_tip?: string;
  default_text?: string;
  input_syntax?: string | null;
  validation_note?: string | null;
  options?: readonly MonoBarcodeOptionDef[];
}

export interface MonoCellBarcode {
  symbology: string;
  text?: string;
  size_mode?: MonoBarcodeSizeMode;
  scale?: number;
  height?: number;
  bar_height?: number;
  narrow_bar_mm?: number;
  bar_height_mm?: number;
  include_text?: boolean;
  [key: string]: unknown;
}

export interface MonoCellImage {
  source: string;
  source_original?: string;
  fit: "contain" | "cover" | "stretch";
  mirror_x?: boolean;
  mirror_y?: boolean;
  transparent_bg?: boolean;
  crop?: { x: number; y: number; width: number; height: number } | null;
  [key: string]: unknown;
}

export interface MonoTableCell {
  row: number;
  col: number;
  rowspan: number;
  colspan: number;
  text: string;
  kind?: MonoTableCellKind;
  barcode?: MonoCellBarcode;
  image?: MonoCellImage;
  datetime?: MonoDateTimeField;
  [key: string]: unknown;
}

export interface MonoTableGroup {
  id: string;
  rows: number;
  columns: number;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  font_size_mm?: number;
  line_width_mm?: number;
  line_style?: MonoTableLineStyle;
  padding_mm?: number;
  borders?: MonoTableBorders;
  lock_table_size?: boolean;
  lock_cell_size?: boolean;
  cells: MonoTableCell[];
  [key: string]: unknown;
}

export type MonoSequenceSegmentKind = "numeric" | "alphabetic" | "string" | "newline";

export type MonoSequenceMode =
  | "numeric"
  | "octal"
  | "hex"
  | "alphabetic"
  | "substring"
  | "segments";

export interface MonoSequenceSegment {
  kind: MonoSequenceSegmentKind;
  text?: string;
  radix?: 8 | 10 | 16 | number;
  start?: number;
  start_text?: string;
  step?: number;
  digits?: number;
  zero_fill?: boolean;
  thousand_sep?: boolean;
  limit?: string | number;
  format?: string;
  alpha_start?: string;
  repeat?: number;
  prefix?: string;
  suffix?: string;
  [key: string]: unknown;
}

export interface MonoSequence {
  enabled: boolean;
  field: string;
  mode: MonoSequenceMode;
  radix?: 8 | 10 | 16 | number;
  start?: number;
  start_text?: string;
  step?: number;
  digits?: number;
  zero_fill?: boolean;
  thousand_sep?: boolean;
  limit?: string | number;
  format?: string;
  prefix?: string;
  suffix?: string;
  repeat?: number;
  alpha_start?: string;
  substring_template?: string;
  substring_start?: number;
  substring_length?: number;
  substring_kind?: "numeric" | "alphabetic";
  continue_offset?: number;
  reset_after_print?: boolean;
  reset_per_record?: boolean;
  segments?: MonoSequenceSegment[];
  [key: string]: unknown;
}

export interface MonoTextDragBox {
  max_font_size_mm?: number | null;
  max_text_width_mm?: number | null;
  max_char_spacing_mm?: number | null;
  variable_length?: boolean;
}
