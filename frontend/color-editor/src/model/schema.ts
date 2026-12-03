export const COLOR_DOCUMENT_SCHEMA_VERSION = 2 as const;

export const MAX_OBJECT_COUNT = 200;
export const MAX_TEXT_CONTENT_LENGTH = 4000;
export const MAX_STICKER_PALETTE_SLOTS = 8;
export const MAX_DASH_SEGMENTS = 16;

export const COLOR_MODES = ["full_color", "bicolor_black_red"] as const;
export type ColorMode = (typeof COLOR_MODES)[number];

export const CANVAS_ORIENTATIONS = ["horizontal", "vertical"] as const;
export type CanvasOrientation = (typeof CANVAS_ORIENTATIONS)[number];

export const MARGIN_PRESETS = ["none", "small", "medium", "large", "custom"] as const;
export type MarginPreset = (typeof MARGIN_PRESETS)[number];

export const MARGIN_PRESET_MM: Readonly<Record<Exclude<MarginPreset, "custom">, number>> = {
  none: 0,
  small: 2,
  medium: 4,
  large: 8,
};

export const IMAGE_FIT_MODES = ["cover", "contain", "stretch"] as const;
export type ImageFitMode = (typeof IMAGE_FIT_MODES)[number];

export const FILTER_PRESETS = ["none", "mono", "fade", "vivid", "warm_red", "cool_blue"] as const;
export type FilterPreset = (typeof FILTER_PRESETS)[number];

export const TRIM_SHAPES = [
  "rectangle",
  "ellipse",
  "heart",
  "star",
  "explosion",
  "scalloped",
  "zigzagged",
  "banner",
] as const;
export type TrimShape = (typeof TRIM_SHAPES)[number];

export const BICOLOR_IMAGE_MODES = ["threshold", "dither"] as const;
export type BicolorImageMode = (typeof BICOLOR_IMAGE_MODES)[number];

export const TEXT_ALIGNS = ["left", "center", "right"] as const;
export type TextAlign = (typeof TEXT_ALIGNS)[number];

export const TEXT_DECO_STYLES = ["none", "outline", "shadow", "shadow_outline"] as const;
export type TextDecoStyle = (typeof TEXT_DECO_STYLES)[number];

export const SHAPE_KINDS = [
  "rectangle",
  "rounded_rectangle",
  "circle",
  "triangle",
  "hexagon",
  "star",
] as const;
export type ShapeKind = (typeof SHAPE_KINDS)[number];

export const LINE_CAP_STYLES = ["none"] as const;
export type LineCapStyle = (typeof LINE_CAP_STYLES)[number];

export const ACTIVE_OBJECT_TYPES = ["text", "image", "shape", "line", "sticker"] as const;
export type ColorObjectType = (typeof ACTIVE_OBJECT_TYPES)[number];

export const VC500W_PRINT_MODES = ["vivid", "color"] as const;
export type Vc500wPrintMode = (typeof VC500W_PRINT_MODES)[number];

export const COLOR_PRINT_CUT_MODES = ["full", "half", "none"] as const;
export type ColorPrintCutMode = (typeof COLOR_PRINT_CUT_MODES)[number];

export interface CanvasMarginsMm {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export interface CanvasSpec {
  width_mm: number;
  length_mm: number;
  auto_length: boolean;
  orientation: CanvasOrientation;
  margin_preset: MarginPreset;
  margin_mm: CanvasMarginsMm;
  bleed_mm: number;
  reference_dpi: number;
}

export interface CropRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ImageFilterSpec {
  preset: FilterPreset;
  brightness: number;
  contrast: number;
  saturation: number;
}

export interface SolidBackground {
  kind: "color";
  color: string;
}

export interface PatternBackground {
  kind: "pattern";
  pattern_id: string;
  primary_color: string;
  secondary_color: string;
  scale: number;
  rotation_deg: number;
}

export interface ImageBackground {
  kind: "image";
  asset_id: string;
  fit: ImageFitMode;
  crop_rect: CropRect;
  filter: ImageFilterSpec;
  opacity: number;
}

export type BackgroundSpec = SolidBackground | PatternBackground | ImageBackground;

export interface FrameSpec {
  frame_id: string;
  primary_color: string;
  secondary_color: string;
  inset_mm: number;
  stroke_scale: number;
}

export interface SolidFill {
  kind: "solid";
  color: string;
}

export interface NoFill {
  kind: "none";
}

export type TextFill = SolidFill;
export type ShapeFill = NoFill | SolidFill;

export interface TextDecoSpec {
  style: TextDecoStyle;
  stroke_color: string;
  stroke_width_mm: number;
  shadow_color: string;
  shadow_blur_mm: number;
  shadow_offset_x_mm: number;
  shadow_offset_y_mm: number;
}

export interface BaseColorObject {
  id: string;
  type: ColorObjectType;
  name: string;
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
}

export interface TextObject extends BaseColorObject {
  type: "text";
  content: string;
  font_family: string;
  font_size_pt: number;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  align: TextAlign;
  vertical: boolean;
  line_height: number;
  letter_spacing: number;
  fill: TextFill;
  deco: TextDecoSpec;
}

export interface ImageObject extends BaseColorObject {
  type: "image";
  asset_id: string;
  natural_width: number;
  natural_height: number;
  crop_rect: CropRect;
  trim_shape: TrimShape;
  filter: ImageFilterSpec;
  bicolor_mode: BicolorImageMode;
}

export interface ShapeObject extends BaseColorObject {
  type: "shape";
  shape_kind: ShapeKind;
  corner_radius_mm: number;
  fill: ShapeFill;
  stroke_color: string;
  stroke_width_mm: number;
  dash: number[];
}

export interface LineObject extends BaseColorObject {
  type: "line";
  x1_mm: number;
  y1_mm: number;
  x2_mm: number;
  y2_mm: number;
  stroke_color: string;
  stroke_width_mm: number;
  dash: number[];
  start_cap: LineCapStyle;
  end_cap: LineCapStyle;
}

export interface StickerObject extends BaseColorObject {
  type: "sticker";
  sticker_id: string;
  palette_overrides: Record<string, string>;
}

export type ColorObject = TextObject | ImageObject | ShapeObject | LineObject | StickerObject;

export interface PrintPrefs {
  mode: Vc500wPrintMode;
  brightness: number;
  color_balance: [number, number, number];
  cut_mode: ColorPrintCutMode;
}

export interface ColorDocument {
  schema_version: typeof COLOR_DOCUMENT_SCHEMA_VERSION;
  color_mode: ColorMode;
  canvas: CanvasSpec;
  background: BackgroundSpec;
  frame: FrameSpec | null;
  objects: ColorObject[];
  print_prefs: PrintPrefs;
}

export interface CreateDefaultDocumentOptions {
  colorMode?: ColorMode;
  widthMm?: number;
  lengthMm?: number;
  orientation?: CanvasOrientation;
  marginPreset?: Exclude<MarginPreset, "custom">;
}

const DEFAULT_VC500W_LENGTH_BY_WIDTH_MM: Readonly<Record<number, number>> = {
  9: 50,
  12: 50,
  19: 60,
  25: 70,
  50: 85,
};

const OVERPRINT_BLEED_PER_SIDE_MM = 0.508; // 0.02 inches per side for 9-25 mm CZ rolls

export function createDefaultCropRect(): CropRect {
  return { x: 0, y: 0, w: 1, h: 1 };
}

export function createDefaultImageFilter(): ImageFilterSpec {
  return {
    preset: "none",
    brightness: 0,
    contrast: 0,
    saturation: 0,
  };
}

export function createDefaultTextDeco(): TextDecoSpec {
  return {
    style: "none",
    stroke_color: "#FFFFFF",
    stroke_width_mm: 0.4,
    shadow_color: "rgba(0,0,0,0.35)",
    shadow_blur_mm: 0.8,
    shadow_offset_x_mm: 0.4,
    shadow_offset_y_mm: 0.4,
  };
}

export function createDefaultPrintPrefs(colorMode: ColorMode = "full_color"): PrintPrefs {
  return {
    mode: "vivid",
    brightness: 0,
    color_balance: [0, 0, 0],
    cut_mode: colorMode === "bicolor_black_red" ? "full" : "full",
  };
}

export function createDefaultDocument(options: CreateDefaultDocumentOptions = {}): ColorDocument {
  const colorMode: ColorMode = options.colorMode ?? "full_color";
  const orientation: CanvasOrientation = options.orientation ?? "horizontal";
  const marginPreset: Exclude<MarginPreset, "custom"> = options.marginPreset ?? "small";

  const widthMm =
    colorMode === "bicolor_black_red" ? (options.widthMm ?? 62) : (options.widthMm ?? 50);

  const defaultLength =
    colorMode === "bicolor_black_red"
      ? 100
      : (DEFAULT_VC500W_LENGTH_BY_WIDTH_MM[widthMm] ?? Math.max(50, widthMm));
  const lengthMm = options.lengthMm ?? defaultLength;

  const requestedMargin = MARGIN_PRESET_MM[marginPreset];
  const maxSafeMargin = Math.max(0, Math.min(widthMm, lengthMm) / 2 - 0.5);
  const appliedMargin = Math.min(requestedMargin, maxSafeMargin);
  const effectivePreset: MarginPreset = appliedMargin === requestedMargin ? marginPreset : "custom";

  const bleedMm = colorMode === "full_color" && widthMm !== 50 ? OVERPRINT_BLEED_PER_SIDE_MM : 0;

  return {
    schema_version: COLOR_DOCUMENT_SCHEMA_VERSION,
    color_mode: colorMode,
    canvas: {
      width_mm: widthMm,
      length_mm: lengthMm,
      auto_length: false,
      orientation,
      margin_preset: effectivePreset,
      margin_mm: {
        top: appliedMargin,
        right: appliedMargin,
        bottom: appliedMargin,
        left: appliedMargin,
      },
      bleed_mm: bleedMm,
      reference_dpi: colorMode === "bicolor_black_red" ? 300 : 320,
    },
    background: {
      kind: "color",
      color: "#FFFFFF",
    },
    frame: null,
    objects: [],
    print_prefs: createDefaultPrintPrefs(colorMode),
  };
}

export function createDefaultTextObject(
  id: string,
  overrides: Partial<Omit<TextObject, "id" | "type">> = {},
): TextObject {
  return {
    id,
    type: "text",
    name: "Text",
    x_mm: 4,
    y_mm: 4,
    width_mm: 36,
    height_mm: 12,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "",
    font_family: "sans-serif",
    font_size_pt: 14,
    bold: false,
    italic: false,
    underline: false,
    align: "left",
    vertical: false,
    line_height: 1.25,
    letter_spacing: 0,
    fill: { kind: "solid", color: "#000000" },
    deco: createDefaultTextDeco(),
    ...overrides,
  };
}

export function createDefaultImageObject(
  id: string,
  assetId: string,
  naturalWidth: number,
  naturalHeight: number,
  overrides: Partial<Omit<ImageObject, "id" | "type" | "asset_id">> = {},
): ImageObject {
  return {
    id,
    type: "image",
    name: "Image",
    x_mm: 4,
    y_mm: 4,
    width_mm: 24,
    height_mm: 24,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    asset_id: assetId,
    natural_width: naturalWidth,
    natural_height: naturalHeight,
    crop_rect: createDefaultCropRect(),
    trim_shape: "rectangle",
    filter: createDefaultImageFilter(),
    bicolor_mode: "dither",
    ...overrides,
  };
}

export function createDefaultShapeObject(
  id: string,
  shapeKind: ShapeKind = "rectangle",
  overrides: Partial<Omit<ShapeObject, "id" | "type">> = {},
): ShapeObject {
  return {
    id,
    type: "shape",
    name: "Shape",
    x_mm: 4,
    y_mm: 4,
    width_mm: 20,
    height_mm: 14,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    shape_kind: shapeKind,
    corner_radius_mm: shapeKind === "rounded_rectangle" ? 2 : 0,
    fill: { kind: "solid", color: "#FFFFFF" },
    stroke_color: "#000000",
    stroke_width_mm: 0.4,
    dash: [],
    ...overrides,
  };
}

export function createDefaultLineObject(
  id: string,
  overrides: Partial<Omit<LineObject, "id" | "type">> = {},
): LineObject {
  const x1 = overrides.x1_mm ?? 4;
  const y1 = overrides.y1_mm ?? 10;
  const x2 = overrides.x2_mm ?? 34;
  const y2 = overrides.y2_mm ?? 10;
  const minX = Math.min(x1, x2);
  const minY = Math.min(y1, y2);
  const widthMm = Math.abs(x2 - x1);
  const heightMm = Math.abs(y2 - y1);

  return {
    id,
    type: "line",
    name: "Line",
    x_mm: minX,
    y_mm: minY,
    width_mm: widthMm,
    height_mm: heightMm,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    x1_mm: x1,
    y1_mm: y1,
    x2_mm: x2,
    y2_mm: y2,
    stroke_color: "#000000",
    stroke_width_mm: 0.5,
    dash: [],
    start_cap: "none",
    end_cap: "none",
    ...overrides,
  };
}

export function createDefaultStickerObject(
  id: string,
  stickerId: string,
  overrides: Partial<Omit<StickerObject, "id" | "type" | "sticker_id">> = {},
): StickerObject {
  return {
    id,
    type: "sticker",
    name: "Sticker",
    x_mm: 4,
    y_mm: 4,
    width_mm: 16,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    sticker_id: stickerId,
    palette_overrides: {},
    ...overrides,
  };
}
