import type {
  LengthUnit,
  MonoBarcodeOptionDef,
  MonoBarcodeSpec,
  MonoDocument,
  MonoGuide,
} from "./document.ts";

export interface BarcodeOptionsMeta {
  spec: MonoBarcodeSpec | null;
  twoDimensional: boolean;
  supportsBarHeight: boolean;
  supportsIncludeText: boolean;
  narrowRange: [number, number];
  heightRange: [number, number] | null;
  barHeightTip: string;
  options: MonoBarcodeOptionDef[];
}

export interface QuantizedBarcodeMetrics {
  mode: "mm" | "px";
  dpi: number;
  modulePx: number;
  heightPx: number | null;
  narrowMm: number;
  heightMm: number | null;
  actualNarrowMm: number;
  actualHeightMm: number | null;
}

export interface BarcodeRenderPlacement {
  q: number;
  quarter: boolean;
  multiplier: number;
  spanX: number;
  spanY: number;
  leftDev: number;
  topDev: number;
  cxDev: number;
  cyDev: number;
  boxSpanX: number;
  boxSpanY: number;
}

export interface WireGaugePreset {
  id: string;
  label: string;
  vendor: "brother" | "epson";
  diameterMm: number;
  circumferenceMm: number;
  overlapMm: number;
}

export interface SelfLamPreset {
  id: string;
  label: string;
  widthMm: number | null;
  heightMm: number | null;
  printableRatio: number;
}

export interface HeatShrinkPreset {
  id: string;
  label: string;
  kind: "all" | "heat_shrink" | "pvc_tube";
  widthMm: number;
  heightMm: number | null;
}

export interface PunchdownBlockTypeSpec {
  id: string;
  label: string;
  pairs: number;
}

export interface EquipmentTemplateSpec {
  id: string;
  name: string;
  widths: readonly number[];
  widthMm: number;
  heightMm: number;
  defaultBarcode: boolean;
  barcodeKind: "1d" | "2d";
  fields: readonly string[];
}

export interface RibbonDefaults {
  minLengthMm: number;
  maxLengthMm: number;
  defaultLengthMm: number;
  minIntervalMm: number;
  maxIntervalMm: number;
  defaultIntervalMm: number;
}

export interface SymbolLayer {
  cut: boolean;
  paths: string[];
}

export interface SymbolRecord {
  id: string;
  name: string;
  category: string;
  categoryName: string;
  zh: string[];
  en: string[];
  d: string;
  layers: SymbolLayer[];
}

export interface SymbolPackJson {
  category: string;
  name: string;
  symbols: Array<{
    id: string;
    name: string;
    zh?: string[];
    en?: string[];
    d: string;
  }>;
}

export interface SymbolLibraryCategory {
  id: string;
  name: string;
  symbols: SymbolRecord[];
}

export interface SymbolLibrary {
  categories: SymbolLibraryCategory[];
  all: SymbolRecord[];
  byId: Map<string, SymbolRecord>;
}

export interface FrameStyleSpec {
  id: string;
  name: string;
  corner_mm: number;
  fixedCorner: boolean;
  [key: string]: unknown;
}

export type FramePathsResult = string[];

export interface GuideSnapResult {
  x: number;
  y: number;
  snappedX: boolean;
  snappedY: boolean;
  distX: number;
  distY: number;
  guideX: MonoGuide | null;
  guideY: MonoGuide | null;
}

export interface GuideResizeSnapResult {
  dx: number;
  dy: number;
  snappedGuides: MonoGuide[];
}

export interface GuideDropResult {
  guides: MonoGuide[];
  action: "add" | "move" | "delete" | "noop";
}

export type FontCategoryId = "sans" | "serif" | "mono";

export type FontPlatform = "windows" | "macos" | "linux" | "other";

export interface FontPreset {
  family: string;
  label: string;
  category: FontCategoryId;
  script: "cjk" | "latin";
}

export interface FontSelectGroup {
  id: string;
  label: string;
  items: Array<{ family: string; label: string; missing: boolean }>;
}

export interface FontAvailabilityProbe {
  isAvailable: (family: string) => boolean;
  addLocalFamilies: (families?: Iterable<string> | null) => void;
  removeLocalFamilies?: (families?: Iterable<string> | null) => void;
  clearCache: () => void;
}

export interface LocalFontFaceLike {
  readonly family?: string;
  readonly fullName?: string;
  readonly postscriptName?: string;
  readonly style?: string;
  blob?: () => Promise<Blob>;
}

export interface LocalFontEntry {
  readonly family: string;
  readonly faces: readonly LocalFontFaceLike[];
}

export interface LocalFontQueryResult {
  readonly status: "unsupported" | "denied" | "granted";
  readonly entries: readonly LocalFontEntry[];
}

export interface CanvasRasterGeometry {
  width: number;
  height: number;
  feed_dpi: number;
  head_dpi: number;
  dots_per_mm?: number;
}

export type EditorViewScaleResult = number;

export interface BuiltinTemplateCategory {
  id: string;
  name: string;
  icon: string;
}

export interface BuiltinTemplateEntry {
  id: string;
  name: string;
  category: string;
  kind?: "builtin";
  tape_mm?: number;
  label_mm?: [number, number];
  keywords?: string[];
  fields?: string[];
  document: MonoDocument;
}

export interface BuiltinTemplatePackJson {
  category: string;
  templates: BuiltinTemplateEntry[];
}

export interface TileGeometryTile {
  x: number;
  y: number;
  width: number;
  height: number;
  width_mm: number;
  height_mm: number;
  columns: number;
  rows: number;
}

export type TileGeometryResult = TileGeometryTile[];

export type MarginUnitFormatter = LengthUnit;
