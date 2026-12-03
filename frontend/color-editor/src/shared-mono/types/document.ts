import type {
  MonoArcKind,
  MonoBarcodeSizeMode,
  MonoBarcodeSpec,
  MonoDateTimeOffset,
  MonoDateTimeOffsetUnit,
  MonoDateTimeUpdateMode,
  MonoFillPattern,
  MonoLineEndpoint,
  MonoLineStyle,
  MonoObjectType,
  MonoSequence,
  MonoTableGroup,
  MonoTextAlign,
  MonoTextBaseline,
  MonoTextBgFill,
  MonoTextBoxMode,
  MonoTextDragBox,
  MonoTextEffect,
  MonoTextValign,
} from "./objects.ts";

export type * from "./objects.ts";

export type LengthUnit = "mm" | "in";

export type PageOrientation = "landscape" | "portrait";

export type LengthMode = "fixed" | "auto";

export interface MonoStorageLike {
  getItem?(key: string): string | null;
  setItem?(key: string, value: string): void;
}

export interface MonoMargins {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface MonoAxisMargins {
  start: number;
  end: number;
}

export interface MonoRectBox {
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
}

export interface MonoBounds {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface MonoGuide {
  id: string;
  axis: "x" | "y";
  pos_mm: number;
}

export interface MonoGuideRegion {
  id?: string;
  kind?: string;
  name?: string;
  label?: string;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  [key: string]: unknown;
}

export interface MonoObject {
  id: string;
  type: MonoObjectType;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  rotation?: number;
  name?: string;
  hidden?: boolean;
  locked?: boolean;
  edit_locked?: boolean;
  group_id?: string | null;
  link_id?: string | null;
  table_group?: string | null;
  table_cell?: string | null;
  text?: string;
  content_literal?: boolean;
  font_family?: string;
  font_size_mm?: number;
  line_height?: number;
  letter_spacing_mm?: number;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  double_underline?: boolean;
  strike?: boolean;
  double_strike?: boolean;
  vertical?: boolean;
  align?: MonoTextAlign;
  valign?: MonoTextValign;
  baseline?: MonoTextBaseline;
  text_box_mode?: MonoTextBoxMode;
  wrap_text?: boolean;
  fix_frame_size?: boolean;
  keep_aspect?: boolean;
  text_effect?: MonoTextEffect;
  text_scale_x?: number;
  text_scale_y?: number;
  text_path?: "straight" | "arc" | string;
  arc_degrees?: number;
  arc_radius_mm?: number;
  background_fill?: MonoTextBgFill;
  background_color?: string;
  invert_text?: boolean;
  thousand_sep?: boolean;
  color?: string;
  outline_width_mm?: number;
  shadow?: boolean;
  shadow_x_mm?: number;
  shadow_y_mm?: number;
  drag_box?: MonoTextDragBox | null;
  dt_format?: string;
  dt_update_mode?: MonoDateTimeUpdateMode;
  dt_fixed_value?: string;
  dt_half_width?: boolean;
  dt_offset?: Partial<MonoDateTimeOffset>;
  dt_offset_field?: string;
  dt_offset_field_unit?: MonoDateTimeOffsetUnit;
  dt_offset_field_sign?: 1 | -1;
  stroke_mm?: number;
  stroke?: string;
  fill?: string;
  fill_pattern?: MonoFillPattern;
  pattern_color?: string;
  pattern_bg?: string;
  pattern_spacing_mm?: number;
  line_style?: MonoLineStyle;
  radius_mm?: number;
  radius_y_mm?: number;
  line_start_cap?: MonoLineEndpoint;
  line_end_cap?: MonoLineEndpoint;
  cap_angle?: number;
  cap_length_mm?: number;
  sides?: number;
  star?: boolean;
  star_ratio?: number;
  arc_kind?: MonoArcKind;
  start_angle?: number;
  end_angle?: number;
  mirror_x?: boolean;
  mirror_y?: boolean;
  symbology?: string;
  size_mode?: MonoBarcodeSizeMode;
  scale?: number;
  bar_height?: number;
  narrow_bar_mm?: number;
  bar_height_mm?: number;
  include_text?: boolean;
  symbol_id?: string;
  frame_id?: string;
  corner_mm?: number;
  source?: string;
  source_original?: string | null;
  fit?: "contain" | "cover" | "stretch";
  transparent_bg?: boolean;
  crop?: { x: number; y: number; width: number; height: number } | null;
  [key: string]: unknown;
}

export interface MonoImageSettings {
  dither?: string;
  threshold?: number;
  brightness?: number;
  contrast?: number;
  invert?: boolean;
  [key: string]: unknown;
}

export interface MonoDocument {
  schema_version: number;
  width_mm: number;
  height_mm: number;
  dpi: number;
  type_id?: string;
  orientation?: PageOrientation;
  length_mode?: LengthMode;
  media_width_mm?: number | null;
  margins_mm?: MonoMargins;
  margin_uniform?: boolean;
  image_settings?: MonoImageSettings;
  mirror_output?: boolean;
  sequence?: MonoSequence | null;
  objects: MonoObject[];
  table_groups?: MonoTableGroup[];
  guides?: MonoGuide[];
  guides_locked?: boolean;
  guide_regions?: MonoGuideRegion[];
  layout_parameters?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface MonoEditorHistoryEntry {
  document: MonoDocument;
  name: string;
}

export interface MonoEditorState {
  document: MonoDocument;
  name: string;
  selection: Set<string>;
  history: MonoEditorHistoryEntry[];
  future: MonoEditorHistoryEntry[];
  dirty: boolean;
  template: unknown;
  templates: unknown[];
  labelTypes: unknown[];
  barcodeTypes: MonoBarcodeSpec[];
  zoom: number;
  grid: boolean;
  grid_mm: number;
  rulers: boolean;
  tapePreview: boolean;
  guidesVisible: boolean;
  clipboard: MonoObject[];
  previewRow: number;
  dataset: unknown;
  dataRows: Record<string, string>[];
  sequence: MonoSequence;
  pendingBatch: unknown;
  [key: string]: unknown;
}
