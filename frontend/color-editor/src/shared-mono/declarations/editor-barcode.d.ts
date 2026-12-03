import type {
  MonoBarcodeOptionKey,
  MonoBarcodeSizeMode,
  MonoBarcodeSpec,
  MonoObject,
  MonoSequence,
} from "../types/document.ts";
import type {
  BarcodeOptionsMeta,
  BarcodeRenderPlacement,
  QuantizedBarcodeMetrics,
} from "../types/layout.ts";

export declare const BARCODE_OPTION_KEYS: readonly MonoBarcodeOptionKey[];

export declare function findBarcodeSpec(
  symbology: string | null | undefined,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): MonoBarcodeSpec | null;

export declare function barcodeOptionsFor(
  symbology: string | null | undefined,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): BarcodeOptionsMeta;

export declare function visibleBarcodeFields(
  object: Partial<MonoObject> | null | undefined,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): string[];

export declare function quantizeBarcodeMetrics(
  object: Partial<MonoObject> | null | undefined,
  dpi?: number,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): QuantizedBarcodeMetrics;

export declare function barcodeApiPayload(
  object: Partial<MonoObject>,
  text: string,
  options?: { dpi?: number | null; barcodeTypes?: readonly MonoBarcodeSpec[] },
): Record<string, unknown>;

export declare function barcodeRenderMultiplier(
  boxW: number,
  boxH: number,
  imgW: number,
  imgH: number,
  options?: {
    sizeMode?: MonoBarcodeSizeMode;
    effectiveScale?: number;
    feedDpi?: number;
    headDpi?: number;
    rotation?: number;
  },
): number;

export declare function barcodeRenderPlacement(
  object: MonoObject,
  imgW: number,
  imgH: number,
  options?: {
    sizeMode?: MonoBarcodeSizeMode;
    effectiveScale?: number;
    feedDpi?: number;
    headDpi?: number;
  },
): BarcodeRenderPlacement;

/** Mutates `object` in place when switching barcode symbology and returns `object`. */
export declare function applySymbologySwitch<T extends Record<string, unknown>>(
  object: T,
  nextSymbology: string,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): T;

/** Validates barcode object properties; throws an Error when invalid. */
export declare function validateBarcodeObject(o: Partial<MonoObject>): void;

/** Applies one barcode property edit to `object` in place. */
export declare function applyBarcodePropertyEdit(
  object: Record<string, unknown>,
  key: string,
  value: unknown,
  options?: { barcodeTypes?: readonly MonoBarcodeSpec[]; dpi?: number },
): { rerenderPanel: boolean; quantUpdated: boolean };

export declare function formatBarcodeQuantText(
  object: Partial<MonoObject>,
  dpi?: number,
  barcodeTypes?: readonly MonoBarcodeSpec[],
): string;

export declare function groupedBarcodeSelectHtml(
  barcodeTypes: readonly MonoBarcodeSpec[],
  currentSymbology: string,
  esc: (value: unknown) => string,
): string;

export declare function renderBarcodePropertiesHtml(
  object: Partial<MonoObject>,
  options?: {
    barcodeTypes?: readonly MonoBarcodeSpec[];
    dpi?: number;
    esc?: (value: unknown) => string;
    info?: (text: string) => string;
    tip?: (text: string) => string;
    switchRow?: (opts: Record<string, unknown>) => string;
    inCell?: boolean;
    attrName?: string;
    quantId?: string;
    sequence?: MonoSequence | null;
    showHeading?: boolean;
    showCaptionAction?: boolean;
    showPartialSeq?: boolean;
    seqButtonAttr?: string;
  },
): string;
