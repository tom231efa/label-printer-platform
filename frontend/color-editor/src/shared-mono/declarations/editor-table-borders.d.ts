import type {
  LengthUnit,
  MonoDocument,
  MonoObject,
  MonoTableBorderRegion,
  MonoTableBorderRegionSpec,
  MonoTableBorderStyle,
  MonoTableBorders,
  MonoTableGroup,
} from "../types/document.ts";
import type { LabeledItem, TableBorderPreset } from "../types/layout.ts";

export declare const TABLE_BORDER_REGIONS: readonly LabeledItem<MonoTableBorderRegion>[];
export declare const TABLE_BORDER_STYLES: readonly LabeledItem<MonoTableBorderStyle>[];
export declare const TABLE_BORDER_PRESETS: readonly TableBorderPreset[];

export declare function normalizeBorderStyle(
  style: unknown,
  fallback?: MonoTableBorderStyle,
): MonoTableBorderStyle;

export declare function resolveTableBorders(
  table: Partial<MonoTableGroup> | null | undefined,
): MonoTableBorders;
export declare function areBordersUniform(borders: MonoTableBorders): boolean;
export declare function matchingBorderPresetId(
  borders: MonoTableBorders | Partial<MonoTableGroup> | null | undefined,
): string | null;

/** Mutates `table.line_width_mm`, `table.line_style`, and optional cell `rects` in place. */
export declare function syncLegacyLineFieldsFromBorders(
  table: MonoTableGroup,
  rects?: MonoObject[],
): void;

/** Applies a border preset to `table` (and optional `rects`) in place; throws an Error when `presetId` is unknown. */
export declare function applyBorderPreset(
  table: MonoTableGroup,
  presetId: string,
  rects?: MonoObject[],
): MonoTableBorders;

/** Updates one border region on `table` (and optional `rects`) in place; throws an Error when `region` or width/style is invalid. */
export declare function setTableBorderRegion(
  table: MonoTableGroup,
  region: MonoTableBorderRegion,
  patch?: Partial<MonoTableBorderRegionSpec>,
  rects?: MonoObject[],
): MonoTableBorders;

/** Validates `table.borders` and lock flags; throws an Error when invalid. */
export declare function validateTableBordersAndLocks(table: Partial<MonoTableGroup>): void;
export declare function findTableGroup(
  doc: MonoDocument | null | undefined,
  tableId: string | null | undefined,
): MonoTableGroup | null;

export declare function isTableSizeLocked(
  doc: MonoDocument | null | undefined,
  tableOrId: MonoTableGroup | string | null | undefined,
): boolean;
export declare function isCellSizeLocked(
  doc: MonoDocument | null | undefined,
  tableOrId: MonoTableGroup | string | null | undefined,
): boolean;
export declare function isObjectSizeLocked(
  doc: MonoDocument | null | undefined,
  object: MonoObject | null | undefined,
): boolean;
export declare function isSelectionSizeLocked(
  doc: MonoDocument | null | undefined,
  objects: MonoObject[],
): boolean;

export declare function computeTableDimensionsForGridChange(
  table: MonoTableGroup,
  nextRows: number,
  nextCols: number,
): { width_mm: number; height_mm: number };

export declare function borderPresetIconSvg(preset: TableBorderPreset): string;

export declare function applyRegionalBorderEdit(
  table: MonoTableGroup,
  propKey: string,
  value: unknown,
  options?: { unit?: LengthUnit; isNumber?: boolean; rects?: MonoObject[] },
): boolean;

export declare function renderTableBordersPanelHtml(
  table: MonoTableGroup,
  options?: {
    unit?: LengthUnit;
    attrPrefix?: string;
    includeLocks?: boolean;
    compact?: boolean;
  },
): string;
