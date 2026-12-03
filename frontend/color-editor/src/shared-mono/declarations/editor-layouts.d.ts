import type {
  MonoBarcodeSpec,
  MonoBounds,
  MonoCellBarcode,
  MonoDocument,
  MonoObject,
  MonoRectBox,
  MonoSequence,
  MonoTableCell,
  MonoTableGroup,
  MonoTableLineStyle,
} from "../types/document.ts";
import type {
  EquipmentTemplateSpec,
  HeatShrinkPreset,
  LabeledItem,
  PunchdownBlockTypeSpec,
  RibbonDefaults,
  SelfLamPreset,
  TileGeometryResult,
  WireGaugePreset,
} from "../types/layout.ts";
import type { MarginContextLike } from "./editor-model.d.ts";

export declare const RIBBON_DEFAULTS: Readonly<RibbonDefaults>;
export declare const EQUIPMENT_TEMPLATES: readonly EquipmentTemplateSpec[];
export declare const BROTHER_AWG_PRESETS: readonly WireGaugePreset[];
export declare const BROTHER_CABLE_PRESETS: readonly WireGaugePreset[];
export declare const EPSON_WIRE_PRESETS: readonly WireGaugePreset[];
export declare const WIRE_GAUGE_PRESETS: readonly WireGaugePreset[];
export declare const SELF_LAMINATING_PRESETS: readonly SelfLamPreset[];
export declare const HEAT_SHRINK_PRESETS: readonly HeatShrinkPreset[];
export declare const PANEL_SEPARATORS: readonly LabeledItem[];
export declare const FLAG_LAYOUTS: readonly LabeledItem[];
export declare const PUNCHDOWN_BLOCK_TYPES: readonly PunchdownBlockTypeSpec[];
export declare const PUNCHDOWN_SEQUENCES: readonly LabeledItem[];
export declare const TEXT_DIRECTIONS: readonly LabeledItem[];

export declare function findWirePreset(id: string | null | undefined): WireGaugePreset | null;
export declare function findSelfLamPreset(id: string | null | undefined): SelfLamPreset | null;
export declare function findTubePreset(id: string | null | undefined): HeatShrinkPreset | null;
export declare function parseBlockRatios(raw: unknown, count: number): number[];
/** Mutates `doc.margins_mm` in place so margins remain valid for `doc` dimensions. */
export declare function sanitizeLayoutMargins(doc: MonoDocument): void;
export declare function layoutContentBox(
  doc: MonoDocument,
  context?: MarginContextLike | null,
): MonoRectBox;
export declare function cableLayout(
  document: MonoDocument,
  type: { id: string; layout?: string; width_mm?: number; height_mm?: number },
  rawOptions?: Record<string, unknown>,
): MonoDocument | null;

export declare function ribbonRepeatLayout(
  document: MonoDocument,
  type: { id?: string; height_mm?: number } | null | undefined,
  options?: {
    text?: string;
    totalLengthMm?: number;
    intervalMm?: number;
    fontSizeMm?: number | null;
    context?: MarginContextLike | null;
  },
): MonoDocument;

export declare function equipmentManagementLayout(
  document: MonoDocument,
  type: { id?: string; height_mm?: number } | null | undefined,
  options?: {
    variant?: string;
    includeBarcode?: boolean;
    checkDigit?: boolean;
    barcodeTypes?: readonly MonoBarcodeSpec[];
    context?: MarginContextLike | null;
  },
): MonoDocument;

export declare function objectBounds(object: MonoObject): MonoBounds;

/** Fits document feed length to visible objects in a clone; throws an Error if no visible objects exist or length exceeds bounds. */
export declare function autoLengthDocument(
  document: MonoDocument,
  options?: {
    row?: Record<string, unknown>;
    sequence?: MonoSequence | null;
    index?: number;
    now?: Date;
    fitText?: boolean;
    margin?: number | null;
    minLengthMm?: number;
    maxLengthMm?: number;
  },
): MonoDocument;

export declare function tableCells(
  rows: number,
  columns: number,
  previous?: MonoTableCell[],
): MonoTableCell[];
/** Merges selected cells (`"row:col"` keys) by mutating `table.cells` in place and returns the merged cell; throws an Error when selection is invalid. */
export declare function mergeCells(table: MonoTableGroup, keys: ReadonlySet<string>): MonoTableCell;
/** Splits selected merged cells (`"row:col"` keys) by mutating `table.cells` in place. */
export declare function splitTableCells(table: MonoTableGroup, keys: ReadonlySet<string>): void;
/** Validates a barcode table cell and returns normalized barcode props; throws an Error when invalid. */
export declare function cellBarcode(cell: MonoTableCell): MonoCellBarcode;

export declare function defaultTableSpec(
  doc: MonoDocument,
  options?: {
    rows?: number;
    columns?: number;
    line_width_mm?: number;
    line_style?: MonoTableLineStyle;
    context?: MarginContextLike | null;
  },
): MonoTableGroup;

export declare function syncTableFromDocument(
  doc: MonoDocument,
  existing: MonoTableGroup,
): MonoTableGroup;

/** Mutates `doc.table_groups` and cell rects in place; throws an Error on invalid width or line style. */
export declare function updateTableLineProperties(
  doc: MonoDocument,
  tableId: string,
  options?: { line_width_mm?: number; line_style?: MonoTableLineStyle },
): boolean;

/** Generates canvas objects for `table`; throws an Error when any rich cell payload is invalid. */
export declare function generateTableObjects(
  doc: MonoDocument,
  table: MonoTableGroup,
): MonoObject[];

export declare function tileGeometry(
  widthPx: number,
  heightPx: number,
  dpi: number,
  options: { width_mm: number; height_mm: number; overlap_mm?: number },
  headDpi?: number,
): TileGeometryResult;

export declare function mountTableEditor(options: Record<string, unknown>): {
  open: () => Promise<void>;
};
