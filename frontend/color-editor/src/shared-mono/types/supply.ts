export interface SupplyColourEntry {
  code?: number;
  name: string;
  rgb?: string;
  finish?: string;
  [key: string]: unknown;
}

export interface SupplyLook {
  kind: string;
  kindName?: string | null;
  widthMm: number;
  tape?: SupplyColourEntry | null;
  text?: SupplyColourEntry | null;
  [key: string]: unknown;
}

export interface SupplyCatalogItem {
  value: string;
  label: string;
  triggerLabel?: string;
  hint?: string;
  art?: string;
  group?: string;
  pinned?: boolean;
  disabled?: boolean;
  tip?: string;
  isAuto?: boolean;
  isLoaded?: boolean;
  anyColour?: boolean;
  matchedId?: string | null;
  expectedMediaType?: number | null;
  widthMm?: number | null;
  lengthMm?: number | null;
  widthCode?: number | null;
  kind?: string;
  look?: SupplyLook | null;
  spec?: Record<string, unknown> | null;
  filterKey?: string;
  [key: string]: unknown;
}

export interface SupplyCatalog {
  adapter: string;
  model?: string;
  hasCatalogue: boolean;
  loadedWidthMm: number | null;
  filters: Array<{ value: string; label: string }> | null;
  options: SupplyCatalogItem[];
  [key: string]: unknown;
}

export interface SupplyMismatchStatus {
  blockingError: string;
  colourWarning: string;
}

export interface TapePreviewState {
  active: boolean;
  isClear: boolean;
  darkSurface: boolean;
  tapeRgb: string;
  inkRgb: string;
  finish: string;
  checkerLight: readonly [number, number, number];
  checkerDark: readonly [number, number, number];
  label: string;
  [key: string]: unknown;
}

export interface OverlayPalette {
  grid: string;
  marginMask: string;
  marginStroke: string;
  guideStroke: string;
  guideText: string;
  rulerGuide: string;
  rulerGuideActive: string;
  rulerGuidePreview: string;
  rulerGuideLocked: string;
  selection: string;
  locked: string;
  marqueeFill: string;
  inlineBg: string;
  inlineFg: string;
  inlineBorder: string;
  inlineShadow: string;
}

export type ColorCapability = "full_color_rgb24" | "bicolor_black_red" | "monochrome_1bit";

export type ColorMode = "full_color" | "bicolor_black_red";

export type EditorKind = "mono" | "color";

export interface EditorRouteTarget {
  editor: EditorKind;
  colorCapability?: ColorCapability;
  hash: string;
  printerId: string | null;
  colorMode?: ColorMode | null;
  [key: string]: unknown;
}

export interface EditorHashParams {
  printerId?: string | null;
  colorMode?: ColorMode | null;
  draftId?: string | null;
  templateId?: string | null;
  startNew?: boolean;
  [key: string]: unknown;
}

export interface MonoPrinterSupport {
  canPrint: boolean;
  switchRequired?: boolean;
  suggestColorEditor?: boolean;
  targetEditor?: EditorKind;
  colorMode?: ColorMode | null;
  targetHash?: string | null;
  optionTag?: string;
  message?: string;
  actionLabel?: string;
  [key: string]: unknown;
}

export interface LabelStylePalette {
  face: string;
  faceShade: string;
  edge: string;
  ink: string;
  liner: string;
  cable: string;
  cableLight: string;
  cableDark: string;
  cable2: string;
  cable2Light: string;
  cable2Dark: string;
  body: string;
  shade: string;
  hole: string;
  accent: string;
}
