import type {
  MonoBarcodeSpec,
  MonoCellBarcode,
  MonoCellImage,
  MonoDateTimeField,
  MonoObject,
  MonoSequence,
  MonoTableCell,
  MonoTableCellKind,
} from "../types/document.ts";
import type { LabeledItem } from "../types/layout.ts";

export declare const TABLE_CELL_KINDS: readonly LabeledItem<MonoTableCellKind>[];

export declare function defaultCellBarcode(defaultSymbology?: string): MonoCellBarcode;
export declare function defaultCellImage(): MonoCellImage;
export declare function defaultCellDateTime(now?: Date): MonoDateTimeField;

export declare function cellBarcodeToObjectProps(
  cell: MonoTableCell,
  fallbackSymbology?: string,
): MonoCellBarcode;

export declare function extractCellBarcodeFromObject(barcode: Partial<MonoObject>): MonoCellBarcode;
export declare function normalizeCellImage(src?: Partial<MonoCellImage>): MonoCellImage;
export declare function normalizeCellDateTime(
  src?: Partial<MonoDateTimeField>,
  now?: Date,
): MonoDateTimeField;

/** Validates a table cell's `kind` and content payload; throws an Error when invalid. */
export declare function validateTableCellContent(cell: MonoTableCell): void;

/** Applies a single date/time cell property edit to `dt` in place. */
export declare function applyDateTimeCellEdit(
  dt: MonoDateTimeField,
  key: string,
  value: unknown,
): { rerenderPanel: boolean };

/** Applies a single barcode property edit to `cell` in place. */
export declare function applyCellBarcodeEdit(
  cell: MonoTableCell,
  key: string,
  value: unknown,
  options?: { barcodeTypes?: readonly MonoBarcodeSpec[]; dpi?: number },
): { rerenderPanel: boolean; quantUpdated: boolean };

/** Switches `cell.kind` in place and initializes its payload; throws an Error when invalid or barcodeTypes is empty. */
export declare function setCellKind(
  cell: MonoTableCell,
  nextKind: MonoTableCellKind,
  options?: { barcodeTypes?: readonly MonoBarcodeSpec[]; now?: Date },
): MonoTableCell;

export declare function renderDateTimeCoreHtml(
  object: MonoDateTimeField | Partial<MonoObject>,
  options?: {
    adapter?: string;
    fields?: string[];
    row?: Record<string, unknown>;
    now?: Date;
    attrName?: string;
    refreshAttr?: string;
    disabled?: boolean;
  },
): string;

export declare function renderCellGridPreviewHtml(
  cell: MonoTableCell,
  options?: {
    barcodeTypes?: readonly MonoBarcodeSpec[];
    row?: Record<string, unknown>;
    now?: Date;
  },
): string;

export declare function renderCellContentEditorHtml(
  cell: MonoTableCell | null | undefined,
  options?: {
    barcodeTypes?: readonly MonoBarcodeSpec[];
    dpi?: number;
    adapter?: string;
    fields?: string[];
    row?: Record<string, unknown>;
    sequence?: MonoSequence | null;
    now?: Date;
  },
): string;

export declare function bindTableCellEditorControls(options: Record<string, unknown>): void;
