import type { LabelShape, ManualCutLineItem } from "./label-shape.ts";
import {
  type BackgroundSpec,
  type BicolorImageMode,
  type CanvasMarginsMm,
  type CropRect,
  createDefaultPrintPrefs,
  type FrameSpec,
  type ImageFilterSpec,
  type ImageFitMode,
  type MarginPreset,
  type PrintPrefs,
  type TextDecoStyle,
  type TrimShape,
} from "./schema.ts";

import {
  UNIFIED_DOCUMENT_SCHEMA_VERSION,
  UNIFIED_MARGIN_PRESET_MM,
  type UnifiedArcKind,
  type UnifiedBarcodeSizeMode,
  type UnifiedColorMode,
  type UnifiedDateTimeOffsetUnit,
  type UnifiedDateTimeUpdateMode,
  type UnifiedFillPattern,
  type UnifiedLengthMode,
  type UnifiedLineCap,
  type UnifiedLineStyle,
  type UnifiedMediaSelectionMode,
  type UnifiedMonoFrameId,
  type UnifiedMonoImageAlgorithm,
  type UnifiedMonoTextEffect,
  type UnifiedObjectType,
  type UnifiedOrientation,
  type UnifiedSequenceMode,
  type UnifiedSequenceRadix,
  type UnifiedSequenceSegmentKind,
  type UnifiedSequenceSubstringKind,
  type UnifiedShapeKind,
  type UnifiedTableBorderStyle,
  type UnifiedTableCellKind,
  type UnifiedTextAlign,
  type UnifiedTextBaseline,
  type UnifiedTextBgFill,
  type UnifiedTextBoxMode,
  type UnifiedTextPath,
  type UnifiedTextValign,
} from "./unified-schema-constants.ts";

export * from "./unified-schema-constants.ts";

export type UnifiedBackgroundSpec = BackgroundSpec;
export type UnifiedPageFrameSpec = FrameSpec;
export type UnifiedPrintPrefs = PrintPrefs;
export type UnifiedTableCellRef = { row: number; col: number };
export type UnifiedDateTimeOffset = Record<UnifiedDateTimeOffsetUnit, number>;
export type GuideLineSpec = { id: string; axis: "x" | "y"; pos_mm: number };
export interface GuideRegionSpec {
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  name?: string;
  no_print?: boolean;
}

export interface UnifiedMediaSelection {
  mode: UnifiedMediaSelectionMode;
  adapter?: string;
  media_id?: string;
  label?: string;
  kind?: string;
  width_mm?: number | null;
  length_mm?: number | null;
  media_type?: number | null;
  media_code?: string | null;
  custom?: boolean;
}

export interface UnifiedCanvasSpec {
  width_mm: number;
  height_mm: number;
  dpi: number;
  type_id: string;
  orientation: UnifiedOrientation;
  length_mode: UnifiedLengthMode;
  margin_preset: MarginPreset;
  margins_mm: CanvasMarginsMm;
  margin_uniform: boolean;
  bleed_mm: number;
  label_shape?: LabelShape;
  cut_lines?: ManualCutLineItem[];
  media_selection?: UnifiedMediaSelection;
}

export interface UnifiedGroupNode {
  id: string;
  name: string;
  parent_id: string | null;
  collapsed: boolean;
  visible: boolean;
  locked: boolean;
}

export interface UnifiedObjectBase {
  id: string;
  type: UnifiedObjectType;
  name: string;
  parent_id: string | null;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  rotation_deg: number;
  flip_x: boolean;
  flip_y: boolean;
  opacity: number;
  visible: boolean;
  locked: boolean;
  edit_locked?: boolean;
  link_id?: string | null;
  table_group?: string | null;
  table_cell?: UnifiedTableCellRef | null;
}

export interface UnifiedTextDecoSpec {
  style: TextDecoStyle;
  stroke_color: string;
  stroke_width_mm: number;
  shadow_color: string;
  shadow_opacity: number;
  shadow_blur_mm: number;
  shadow_offset_x_mm: number;
  shadow_offset_y_mm: number;
}

export interface UnifiedTextDragBoxSpec {
  max_font_size_mm?: number;
  max_text_width_mm?: number;
  max_char_spacing_mm?: number;
  variable_length?: boolean;
}

export interface UnifiedAutoFitAnchor {
  x_mm: number;
  y_mm: number;
}

export interface UnifiedTextCommonFields {
  font_family: string;
  font_size_mm: number;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  double_underline: boolean;
  strike: boolean;
  double_strike: boolean;
  align: UnifiedTextAlign;
  valign: UnifiedTextValign;
  baseline: UnifiedTextBaseline;
  vertical: boolean;
  line_height: number;
  letter_spacing_mm: number;
  text_scale_x: number;
  text_scale_y: number;
  text_path: UnifiedTextPath;
  arc_degrees: number;
  arc_radius_mm: number;
  text_box_mode: UnifiedTextBoxMode;
  wrap_text: boolean;
  fix_frame_size: boolean;
  keep_aspect: boolean;
  auto_fit?: boolean;
  auto_fit_anchor?: UnifiedAutoFitAnchor | null;
  drag_box?: UnifiedTextDragBoxSpec | null;
  thousand_sep: boolean;
  color: string;
  invert_text: boolean;
  background_fill: UnifiedTextBgFill;
  background_color: string;
  mono_effect: UnifiedMonoTextEffect;
  mono_shadow?: boolean;
  mono_shadow_x_mm?: number;
  mono_shadow_y_mm?: number;
  outline_width_mm: number;
  color_deco: UnifiedTextDecoSpec;
}

export interface UnifiedTextObject extends UnifiedObjectBase, UnifiedTextCommonFields {
  type: "text";
  content: string;
  /** Runtime-only marker set on frozen single-record copies so renderers never re-bind `content`. */
  content_literal?: boolean;
}

export interface UnifiedDateTimeFields {
  dt_format: string;
  dt_update_mode: UnifiedDateTimeUpdateMode;
  dt_fixed_value: string;
  dt_offset: UnifiedDateTimeOffset;
  dt_offset_field: string;
  dt_offset_field_unit: UnifiedDateTimeOffsetUnit;
  dt_offset_field_sign: 1 | -1;
  dt_half_width: boolean;
}

export interface UnifiedDateTimeObject
  extends UnifiedObjectBase,
    UnifiedTextCommonFields,
    UnifiedDateTimeFields {
  type: "datetime";
}

export interface UnifiedBarcodeOptions {
  check_digit?: boolean;
  wide_ratio?: number;
  nw7_start_code?: string;
  nw7_stop_code?: string;
  prepend_ai01?: boolean;
  stacked_segments?: number;
  qr_ec_level?: string;
  qr_version?: number;
  charset?: string;
  rmqr_size?: string;
  dm_shape?: "auto" | "square" | "rectangle";
  pdf417_cols?: number;
  pdf417_rows?: number;
  pdf417_ec_level?: number;
  pdf417_compact?: boolean;
  maxicode_mode?: number;
  maxicode_postal?: string;
  maxicode_country?: string;
  maxicode_service?: string;
}
export type UnifiedBarcodeOptionKey = keyof UnifiedBarcodeOptions;

export type UnifiedBarcodePartialSequence = {
  enabled: boolean;
  start: number;
  length: number;
  field: string;
};

export interface UnifiedBarcodeObject extends UnifiedObjectBase {
  type: "barcode";
  content: string;
  /** Runtime-only marker set on frozen single-record copies so renderers never re-bind `content`. */
  content_literal?: boolean;
  symbology: string;
  size_mode: UnifiedBarcodeSizeMode;
  scale: number;
  bar_height: number;
  narrow_bar_mm?: number;
  bar_height_mm?: number;
  include_text: boolean;
  color: string;
  options: UnifiedBarcodeOptions;
  partial_sequence?: UnifiedBarcodePartialSequence | null;
}

export interface MonoImageSettings {
  algorithm?: UnifiedMonoImageAlgorithm;
  threshold?: number;
  brightness?: number;
  contrast?: number;
  gamma?: number;
  invert?: boolean;
  auto_contrast?: boolean;
  sharpen?: number;
  adaptive_window?: number;
  adaptive_k?: number;
  target_width?: number | null;
  target_height?: number | null;
  fit?: ImageFitMode;
}

export interface UnifiedImageObject extends UnifiedObjectBase {
  type: "image";
  asset_id: string | null;
  inline_source?: string | null;
  inline_original?: string | null;
  natural_width: number;
  natural_height: number;
  fit: ImageFitMode;
  crop_rect: CropRect;
  trim_shape: TrimShape;
  transparent_bg: boolean;
  filter: ImageFilterSpec;
  bicolor_mode: BicolorImageMode;
  image_settings?: MonoImageSettings | null;
}

export interface UnifiedShapeObject extends UnifiedObjectBase {
  type: "shape";
  shape_kind: UnifiedShapeKind;
  radius_mm: number;
  radius_y_mm?: number;
  sides: number;
  star: boolean;
  star_ratio: number;
  /** Explicit legacy v2 star stroke compatibility (no stroke inset, round line joins). */
  legacy_star_stroke?: boolean;
  arc_kind: UnifiedArcKind;
  start_angle: number;
  end_angle: number;
  fill_color: string;
  fill_pattern: UnifiedFillPattern;
  pattern_color?: string;
  pattern_bg?: string;
  pattern_spacing_mm?: number;
  stroke_color: string;
  stroke_width_mm: number;
  line_style: UnifiedLineStyle;
  dash: number[];
}

export interface UnifiedLineObject extends UnifiedObjectBase {
  type: "line";
  stroke_color: string;
  stroke_width_mm: number;
  line_style: UnifiedLineStyle;
  dash: number[];
  start_cap: UnifiedLineCap;
  end_cap: UnifiedLineCap;
  cap_angle: number;
  cap_length_mm: number;
}

export interface UnifiedSymbolObject extends UnifiedObjectBase {
  type: "symbol";
  symbol_id: string;
  color: string;
}

export interface UnifiedStickerObject extends UnifiedObjectBase {
  type: "sticker";
  sticker_id: string;
  palette_overrides: Record<string, string>;
}

export interface UnifiedFrameObject extends UnifiedObjectBase {
  type: "frame";
  frame_id: UnifiedMonoFrameId;
  stroke_mm: number;
  corner_mm?: number;
  color: string;
}

export type UnifiedObject =
  | UnifiedTextObject
  | UnifiedDateTimeObject
  | UnifiedBarcodeObject
  | UnifiedImageObject
  | UnifiedShapeObject
  | UnifiedLineObject
  | UnifiedSymbolObject
  | UnifiedStickerObject
  | UnifiedFrameObject;

/**
 * Shared eligibility check for text auto-fit: standalone (non-table-cell), straight-path
 * `text` and `datetime` objects.
 */
export function isAutoFitEligibleTextObject(
  obj: UnifiedObject,
): obj is UnifiedTextObject | UnifiedDateTimeObject {
  return (
    (obj.type === "text" || obj.type === "datetime") && !obj.table_group && obj.text_path !== "arc"
  );
}

/** True when `obj` is an eligible text/datetime object with auto-fit enabled. */
export function isAutoFitActive(
  obj: UnifiedObject,
): obj is (UnifiedTextObject | UnifiedDateTimeObject) & { auto_fit: true } {
  return isAutoFitEligibleTextObject(obj) && obj.auto_fit === true;
}

export type UnifiedTableBorderSpec = {
  style: UnifiedTableBorderStyle;
  width_mm: number;
  color?: string;
};
export type UnifiedTableBorders = Partial<
  Record<"outer" | "inner_h" | "inner_v", UnifiedTableBorderSpec>
>;
export type UnifiedTableCellBarcode = Pick<UnifiedBarcodeObject, "symbology"> &
  Partial<
    Omit<
      UnifiedBarcodeObject,
      keyof UnifiedObjectBase | "content" | "symbology" | "color" | "partial_sequence"
    >
  >;
export type UnifiedTableCellImage = Partial<
  Pick<UnifiedImageObject, "asset_id" | "inline_source" | "inline_original">
> &
  Pick<UnifiedImageObject, "fit" | "flip_x" | "flip_y" | "transparent_bg" | "crop_rect">;
export type UnifiedTableCellDateTime = UnifiedDateTimeFields;

export interface UnifiedTableCell {
  row: number;
  col: number;
  rowspan: number;
  colspan: number;
  text: string;
  kind?: UnifiedTableCellKind;
  barcode?: UnifiedTableCellBarcode;
  image?: UnifiedTableCellImage;
  datetime?: UnifiedTableCellDateTime;
}

export interface UnifiedTableGroup {
  id: string;
  name?: string;
  rows: number;
  columns: number;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  font_size_mm: number;
  line_width_mm: number;
  line_style: UnifiedLineStyle;
  line_color?: string;
  padding_mm: number;
  borders?: UnifiedTableBorders;
  lock_table_size?: boolean;
  lock_cell_size?: boolean;
  collapsed?: boolean;
  cells: UnifiedTableCell[];
}

export type SequenceSegmentSpec =
  | { kind: "string"; text: string }
  | { kind: "newline" }
  | { kind: "alphabetic"; alpha_start: string; step: number; repeat: number; limit: string }
  | {
      kind: "numeric";
      radix: UnifiedSequenceRadix;
      start: number;
      start_text: string;
      step: number;
      repeat: number;
      digits: number;
      zero_fill: boolean;
      thousand_sep: boolean;
      limit: string;
      format: string;
    };

export interface SequenceSpec {
  enabled: boolean;
  field: string;
  mode: UnifiedSequenceMode;
  radix: UnifiedSequenceRadix;
  start: number;
  start_text: string;
  step: number;
  digits: number;
  zero_fill: boolean;
  thousand_sep: boolean;
  limit: string;
  format: string;
  prefix: string;
  suffix: string;
  repeat: number;
  alpha_start: string;
  substring_template: string;
  substring_start: number;
  substring_length: number;
  substring_kind: UnifiedSequenceSubstringKind;
  segments: SequenceSegmentSpec[];
  continue_offset: number;
  reset_after_print: boolean;
  reset_per_record: boolean;
}

export interface UnifiedDocument {
  schema_version: typeof UNIFIED_DOCUMENT_SCHEMA_VERSION;
  color_mode: UnifiedColorMode;
  canvas: UnifiedCanvasSpec;
  background: UnifiedBackgroundSpec;
  page_frame: UnifiedPageFrameSpec | null;
  groups: UnifiedGroupNode[];
  objects: UnifiedObject[];
  table_groups: UnifiedTableGroup[];
  image_settings: MonoImageSettings;
  sequence: SequenceSpec;
  guides: GuideLineSpec[];
  guides_locked: boolean;
  guide_regions: GuideRegionSpec[];
  mirror_output: boolean;
  print_prefs: UnifiedPrintPrefs;
}

export interface CreateDefaultUnifiedDocumentOptions {
  colorMode?: UnifiedColorMode;
  widthMm?: number;
  heightMm?: number;
  dpi?: number;
  orientation?: UnifiedOrientation;
  marginPreset?: Exclude<MarginPreset, "custom">;
  bleedMm?: number;
  labelShape?: LabelShape;
}

const DEFAULT_BLEED_PER_SIDE_MM = 0.508;

export const createDefaultDateTimeOffset = (): UnifiedDateTimeOffset => ({
  years: 0,
  months: 0,
  weeks: 0,
  days: 0,
  hours: 0,
  minutes: 0,
});

export const createDefaultUnifiedTextDeco = (): UnifiedTextDecoSpec => ({
  style: "none",
  stroke_color: "#FFFFFF",
  stroke_width_mm: 0.4,
  shadow_color: "#000000",
  shadow_opacity: 0.35,
  shadow_blur_mm: 0.8,
  shadow_offset_x_mm: 0.4,
  shadow_offset_y_mm: 0.4,
});

export const createDefaultMonoImageSettings = (): MonoImageSettings => ({
  algorithm: "threshold",
  threshold: 128,
  brightness: 0,
  contrast: 1,
  gamma: 1,
  invert: false,
  auto_contrast: false,
  sharpen: 0,
  adaptive_window: 25,
  adaptive_k: 0.2,
  target_width: null,
  target_height: null,
  fit: "contain",
});

export function createDefaultSequenceSegment(
  kind: UnifiedSequenceSegmentKind = "numeric",
): SequenceSegmentSpec {
  if (kind === "string") return { kind: "string", text: "" };
  if (kind === "newline") return { kind: "newline" };
  if (kind === "alphabetic")
    return { kind: "alphabetic", alpha_start: "A", step: 1, repeat: 1, limit: "" };
  return {
    kind: "numeric",
    radix: 10,
    start: 1,
    start_text: "1",
    step: 1,
    repeat: 1,
    digits: 3,
    zero_fill: true,
    thousand_sep: false,
    limit: "",
    format: "",
  };
}

export const createDefaultSequence = (): SequenceSpec => ({
  enabled: false,
  field: "打印序号",
  mode: "numeric",
  radix: 10,
  start: 1,
  start_text: "1",
  step: 1,
  digits: 3,
  zero_fill: true,
  thousand_sep: false,
  limit: "",
  format: "",
  prefix: "",
  suffix: "",
  repeat: 1,
  alpha_start: "A",
  substring_template: "设备-001-A",
  substring_start: 3,
  substring_length: 3,
  substring_kind: "numeric",
  segments: [{ kind: "string", text: "A-" }, createDefaultSequenceSegment("numeric")],
  continue_offset: 0,
  reset_after_print: true,
  reset_per_record: false,
});

export function inferMarginPreset(m: CanvasMarginsMm): MarginPreset {
  const same = (a: number, b: number) => Math.abs(a - b) < 1e-4;
  if (!same(m.top, m.right) || !same(m.top, m.bottom) || !same(m.top, m.left)) return "custom";
  for (const preset of ["none", "small", "medium", "large"] as const) {
    if (same(m.top, UNIFIED_MARGIN_PRESET_MM[preset])) return preset;
  }
  return "custom";
}

export function createDefaultUnifiedDocument(
  options: CreateDefaultUnifiedDocumentOptions = {},
): UnifiedDocument {
  const colorMode: UnifiedColorMode = options.colorMode ?? "monochrome";
  const orientation: UnifiedOrientation = options.orientation ?? "landscape";
  const marginPreset: Exclude<MarginPreset, "custom"> = options.marginPreset ?? "small";
  const def =
    colorMode === "full_color"
      ? { w: 85, h: 50, dpi: 320 }
      : colorMode === "bicolor_black_red"
        ? { w: 100, h: 62, dpi: 300 }
        : { w: 60, h: 24, dpi: 360 };
  const widthMm = options.widthMm ?? def.w;
  const heightMm = options.heightMm ?? def.h;
  const req = UNIFIED_MARGIN_PRESET_MM[marginPreset];
  const m = Math.min(req, Math.max(0, Math.min(widthMm, heightMm) / 2 - 0.5));
  const rollCrossMm = orientation === "portrait" ? widthMm : heightMm;
  const bleedMm =
    options.bleedMm ??
    (colorMode === "full_color" && rollCrossMm !== 50 ? DEFAULT_BLEED_PER_SIDE_MM : 0);

  return {
    schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
    color_mode: colorMode,
    canvas: {
      width_mm: widthMm,
      height_mm: heightMm,
      dpi: options.dpi ?? def.dpi,
      type_id: "",
      orientation,
      length_mode: "fixed",
      margin_preset: m === req ? marginPreset : "custom",
      margins_mm: { top: m, right: m, bottom: m, left: m },
      margin_uniform: true,
      bleed_mm: bleedMm,
      ...(options.labelShape ? { label_shape: options.labelShape } : {}),
    },
    background: { kind: "color", color: "#FFFFFF" },
    page_frame: null,
    groups: [],
    objects: [],
    table_groups: [],
    image_settings: createDefaultMonoImageSettings(),
    sequence: createDefaultSequence(),
    guides: [],
    guides_locked: false,
    guide_regions: [],
    mirror_output: false,
    print_prefs: createDefaultPrintPrefs(
      colorMode === "bicolor_black_red" ? "bicolor_black_red" : "full_color",
    ),
  };
}
