export {
  applyBarcodePropertyEdit,
  applySymbologySwitch,
  BARCODE_OPTION_KEYS,
  barcodeApiPayload,
  barcodeOptionsFor,
  barcodeRenderMultiplier,
  barcodeRenderPlacement,
  findBarcodeSpec,
  formatBarcodeQuantText,
  quantizeBarcodeMetrics,
  validateBarcodeObject,
  visibleBarcodeFields,
} from "@mono/editor-barcode.js";
export type {
  MonoBarcodeOptionChoice,
  MonoBarcodeOptionDef,
  MonoBarcodeOptionKey,
  MonoBarcodeSizeMode,
  MonoBarcodeSpec,
} from "./types/document.ts";
export type {
  BarcodeOptionsMeta,
  BarcodeRenderPlacement,
  QuantizedBarcodeMetrics,
} from "./types/layout.ts";
