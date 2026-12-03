export {
  CUT_LINE_WIDTH_MM,
  CUT_LINE_WIDTH_PT,
  type DrawCutLinesOptions,
  drawCutLineItem,
  drawCutLines,
  isCutLinePrintable,
  isValidCutLineGeometry,
  resolveCutLineDashPx,
  resolveCutLineStrokeWidthPx,
  traceCutLineShapePath,
  traceRoundedRectSubpath,
} from "./cut-line-render.ts";
export {
  type CompiledFinalOutputMask,
  type CompileFinalOutputMaskInput,
  compileFinalOutputMask,
} from "./final-output-mask.ts";
export {
  countCanvasInkPixels,
  countRgbaInkPixels,
  type FinalOutputJudgmentResult,
  type FinalOutputObjectClipping,
  type FinalOutputPageInkStats,
  type FinalOutputPageInput,
  type FinalOutputPageVerdict,
  judgeFinalOutputPage,
  judgeFinalOutputPages,
  type OutputClipReason,
  type OutputObjectClipStatus,
} from "./final-output-page-judgment.ts";
export {
  applyLabelShapeToExportCanvas,
  applyLabelShapeToPngBase64Canvas,
  composeShapePrintPreviewCanvas,
  decodePngBase64ToImage,
  hasRenderableLabelShape,
  type LabelShapeExportOptions,
  resolveExportShapeFlags,
  type ShapePrintPreviewOptions,
} from "./label-shape-export.ts";
export type {
  UnifiedBatchExportResult,
  UnifiedBatchPlanInput,
  UnifiedExportDialogOptions,
  UnifiedExportFormat,
  UnifiedExportGeometry,
  UnifiedExportPdfPage,
  UnifiedExportPdfRequest,
  UnifiedExportPdfResponse,
  UnifiedExportServices,
  UnifiedExportShapeMode,
  UnifiedExportTargetSpec,
  UnifiedJsonExportResult,
  UnifiedMonochromeImageResult,
  UnifiedPageDataContext,
  UnifiedPageExportResult,
  UnifiedPdfColorMode,
  UnifiedPdfExportResult,
  UnifiedPdfOrientation,
  UnifiedPngExportResult,
  UnifiedPreparedPage,
  UnifiedTilingConfig,
} from "./types.ts";
export {
  UnifiedExportDialog,
  type UnifiedExportDialogProps,
} from "./UnifiedExportDialog.tsx";
export {
  prepareUnifiedColorPages,
  renderUnifiedColorPage,
} from "./unified-color-pipeline.ts";
export {
  computeUnifiedExportPreviewSummary,
  type UnifiedExportPreviewSummary,
  type UnifiedExportPreviewSummaryInput,
} from "./unified-export-summary.ts";
export {
  base64ToBlob,
  blobToBase64,
  canvasToPngBlob,
  exportUnifiedJson,
  exportUnifiedPage,
  exportUnifiedPages,
  exportUnifiedPdf,
  exportUnifiedPng,
  pdfColorModeForDocument,
  rotatePngBlob90Ccw,
  rotatePngBlob90Cw,
  sanitizeExportFilename,
  triggerFileDownload,
  type UnifiedJsonExportOptions,
  type UnifiedPdfExportOptions,
  type UnifiedPngExportOptions,
} from "./unified-exporter.ts";
export {
  buildSelectedObjectsUnifiedDocument,
  buildSingleRecordPrintPlan,
  computeNextSequenceAfterPrint,
  computeUnifiedExportGeometry,
  extractUnifiedAssetReferences,
  filterSelectedTilePieces,
  formatUnifiedDeviceResolutionLabel,
  freezeObjectForSingleRecord,
  type NormalizedSingleRecordContext,
  normalizeSelectedTiles,
  resolveUnifiedExportRenderContext,
  resolveUnifiedPrintPlan,
  type SingleRecordPlanInput,
  type SingleRecordPlanResult,
  type UnifiedExportRenderContext,
  type UnifiedExportRenderContextInput,
  ZERO_BLEED_MM,
} from "./unified-geometry.ts";
export {
  autoLengthUnifiedDocument,
  convertPngToMonochrome,
  hasVisiblePrintableContent,
  normalizeMonoOutputSettings,
  type PreparedUnifiedMonoNativeDoc,
  type PrintableContentCheckOptions,
  prepareUnifiedMonoDocumentForNative,
  prepareUnifiedMonoPages,
  renderUnifiedMonoPage,
} from "./unified-mono-pipeline.ts";

export const loadUnifiedExportDialog = () =>
  import("./UnifiedExportDialog.tsx").then((m) => ({ default: m.UnifiedExportDialog }));
