export const UNIFIED_DOCUMENT_SCHEMA_VERSION = 3 as const;
export const UNIFIED_MAX_OBJECT_COUNT = 200;
export const UNIFIED_MAX_GROUP_COUNT = 100;
export const UNIFIED_MAX_GROUP_DEPTH = 8;
export const UNIFIED_MAX_TABLE_GROUP_COUNT = 100;
export const UNIFIED_MAX_GUIDES_COUNT = 100;
export const UNIFIED_MAX_GUIDE_REGIONS_COUNT = 100;
export const UNIFIED_MAX_TEXT_CONTENT_LENGTH = 10_000;
export const UNIFIED_MAX_OBJECT_NAME_LENGTH = 100;
export const UNIFIED_MAX_STICKER_PALETTE_SLOTS = 8;
export const UNIFIED_MAX_DASH_SEGMENTS = 16;

export const UNIFIED_COLOR_MODES = ["monochrome", "bicolor_black_red", "full_color"] as const;
export type UnifiedColorMode = (typeof UNIFIED_COLOR_MODES)[number];
export const UNIFIED_ORIENTATIONS = ["landscape", "portrait"] as const;
export type UnifiedOrientation = (typeof UNIFIED_ORIENTATIONS)[number];
export const UNIFIED_LENGTH_MODES = ["fixed", "auto"] as const;
export type UnifiedLengthMode = (typeof UNIFIED_LENGTH_MODES)[number];
export const UNIFIED_MEDIA_SELECTION_MODES = ["follow_loaded", "manual"] as const;
export type UnifiedMediaSelectionMode = (typeof UNIFIED_MEDIA_SELECTION_MODES)[number];
export const UNIFIED_STANDARD_DPIS = [180, 203, 300, 320, 360, 600] as const;
export type UnifiedStandardDpi = (typeof UNIFIED_STANDARD_DPIS)[number];
export const UNIFIED_MARGIN_PRESET_MM: Readonly<
  Record<"none" | "small" | "medium" | "large", number>
> = Object.freeze({
  none: 0,
  small: 1,
  medium: 4,
  large: 8,
});

export const UNIFIED_OBJECT_TYPES = [
  "text",
  "datetime",
  "barcode",
  "image",
  "shape",
  "line",
  "symbol",
  "sticker",
  "frame",
] as const;
export type UnifiedObjectType = (typeof UNIFIED_OBJECT_TYPES)[number];

export const UNIFIED_OBJECT_DEFAULT_NAMES: Readonly<Record<UnifiedObjectType, string>> = {
  text: "文字",
  datetime: "日期/时间",
  barcode: "条码",
  image: "图片",
  shape: "形状",
  line: "直线",
  symbol: "符号",
  sticker: "贴纸",
  frame: "边框",
};

export const UNIFIED_TEXT_ALIGNS = ["left", "center", "right", "justify"] as const;
export type UnifiedTextAlign = (typeof UNIFIED_TEXT_ALIGNS)[number];
export const UNIFIED_TEXT_VALIGNS = ["top", "middle", "bottom"] as const;
export type UnifiedTextValign = (typeof UNIFIED_TEXT_VALIGNS)[number];
export const UNIFIED_TEXT_BASELINES = ["standard", "center"] as const;
export type UnifiedTextBaseline = (typeof UNIFIED_TEXT_BASELINES)[number];
export const UNIFIED_TEXT_PATHS = ["straight", "arc"] as const;
export type UnifiedTextPath = (typeof UNIFIED_TEXT_PATHS)[number];
export const UNIFIED_TEXT_BOX_MODES = [
  "clip",
  "free_size",
  "auto_length",
  "fixed_frame",
  "fixed_frame_wrap",
  "long_text",
] as const;
export type UnifiedTextBoxMode = (typeof UNIFIED_TEXT_BOX_MODES)[number];
export const UNIFIED_TEXT_BG_FILLS = ["transparent", "solid"] as const;
export type UnifiedTextBgFill = (typeof UNIFIED_TEXT_BG_FILLS)[number];
export const UNIFIED_MONO_TEXT_EFFECTS = [
  "none",
  "shadow",
  "shadow_light",
  "outline",
  "surround",
  "horizontal_stripe",
  "frame",
  "frame_highlight",
  "faded",
] as const;
export type UnifiedMonoTextEffect = (typeof UNIFIED_MONO_TEXT_EFFECTS)[number];

export const UNIFIED_DATETIME_UPDATE_MODES = ["at_print", "manual", "at_open", "at_save"] as const;
export type UnifiedDateTimeUpdateMode = (typeof UNIFIED_DATETIME_UPDATE_MODES)[number];
export const UNIFIED_DATETIME_OFFSET_UNITS = [
  "years",
  "months",
  "weeks",
  "days",
  "hours",
  "minutes",
] as const;
export type UnifiedDateTimeOffsetUnit = (typeof UNIFIED_DATETIME_OFFSET_UNITS)[number];

export const UNIFIED_BARCODE_SIZE_MODES = ["px", "mm"] as const;
export type UnifiedBarcodeSizeMode = (typeof UNIFIED_BARCODE_SIZE_MODES)[number];
export const UNIFIED_SHAPE_KINDS = ["rect", "ellipse", "polygon", "arc"] as const;
export type UnifiedShapeKind = (typeof UNIFIED_SHAPE_KINDS)[number];
export const UNIFIED_ARC_KINDS = ["pie", "chord", "open"] as const;
export type UnifiedArcKind = (typeof UNIFIED_ARC_KINDS)[number];
export const UNIFIED_FILL_PATTERNS = [
  "none",
  "solid",
  "horizontal",
  "vertical",
  "diag_right",
  "diag_left",
  "cross",
  "diag_cross",
  "dots_light",
  "dots_dense",
] as const;
export type UnifiedFillPattern = (typeof UNIFIED_FILL_PATTERNS)[number];
export const UNIFIED_LINE_STYLES = [
  "solid",
  "dash",
  "dot",
  "dash_dot",
  "dash_dot_dot",
  "double",
] as const;
export type UnifiedLineStyle = (typeof UNIFIED_LINE_STYLES)[number];
export const UNIFIED_LINE_CAPS = [
  "none",
  "arrow_filled",
  "arrow_open",
  "circle",
  "diamond",
  "square",
] as const;
export type UnifiedLineCap = (typeof UNIFIED_LINE_CAPS)[number];

export const UNIFIED_MONO_FRAME_IDS = [
  "single",
  "double",
  "bold_thin",
  "rounded",
  "rounded_double",
  "chamfer",
  "notched",
  "folded",
  "brackets",
  "ornate",
  "title_bar",
  "side_tab",
  "capsule",
  "ribbon",
  "tag",
  "dashed",
  "dotted",
  "stamp",
  "scallop",
  "hazard",
] as const;
export type UnifiedMonoFrameId = (typeof UNIFIED_MONO_FRAME_IDS)[number];

export const UNIFIED_TABLE_BORDER_STYLES = [
  "none",
  "solid",
  "dash",
  "dot",
  "dash_dot",
  "dash_dot_dot",
] as const;
export type UnifiedTableBorderStyle = (typeof UNIFIED_TABLE_BORDER_STYLES)[number];
export const UNIFIED_TABLE_CELL_KINDS = ["text", "barcode", "image", "datetime"] as const;
export type UnifiedTableCellKind = (typeof UNIFIED_TABLE_CELL_KINDS)[number];
export const UNIFIED_MONO_IMAGE_ALGORITHMS = [
  "threshold",
  "otsu",
  "sauvola",
  "floyd_steinberg",
  "bayer",
] as const;
export type UnifiedMonoImageAlgorithm = (typeof UNIFIED_MONO_IMAGE_ALGORITHMS)[number];
export const UNIFIED_SEQUENCE_MODES = [
  "numeric",
  "octal",
  "hex",
  "alphabetic",
  "substring",
  "segments",
] as const;
export type UnifiedSequenceMode = (typeof UNIFIED_SEQUENCE_MODES)[number];
export const UNIFIED_SEQUENCE_SUBSTRING_KINDS = ["numeric", "alphabetic"] as const;
export type UnifiedSequenceSubstringKind = (typeof UNIFIED_SEQUENCE_SUBSTRING_KINDS)[number];
export const UNIFIED_SEQUENCE_SEGMENT_KINDS = [
  "numeric",
  "alphabetic",
  "string",
  "newline",
] as const;
export type UnifiedSequenceSegmentKind = (typeof UNIFIED_SEQUENCE_SEGMENT_KINDS)[number];
export const UNIFIED_SEQUENCE_RADICES = [8, 10, 16] as const;
export type UnifiedSequenceRadix = (typeof UNIFIED_SEQUENCE_RADICES)[number];
