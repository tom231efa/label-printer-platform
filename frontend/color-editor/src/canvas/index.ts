export {
  type AssetRegistryEntries,
  type CanvasAssetRegistry,
  createAssetRegistry,
  drawVectorPaths,
  EMPTY_ASSET_REGISTRY,
  resolvePaintRef,
  resolveStickerPalette,
} from "./asset-registry.ts";
export {
  computeDocumentExportGeometry,
  computeFitViewport,
  computeRulerTicks,
  DEFAULT_SCREEN_PX_PER_MM,
  type DocumentExportGeometry,
  type FitViewportResult,
  getEffectiveBleedMm,
  mmToStagePx,
  ptToStagePx,
  type RulerTick,
  type RulerTickResult,
  stagePxToMm,
} from "./coordinates.ts";
export {
  type ExportCanvasResult,
  type ExportRenderOptions,
  renderDocumentToCanvas,
} from "./export-renderer.ts";
export {
  type AssetImageLoader,
  type AssetImageSource,
  type DecodedImageEntry,
  type DecodedImageSource,
  ImageCache,
  type ImageCacheOptions,
  type ImageCacheStats,
} from "./image-cache.ts";
export {
  applyBicolorSimulationToCanvas,
  computeCroppedSourceRect,
  computeImageFitDrawMapping,
  type ImageDrawMapping,
  renderProcessedImageCanvas,
} from "./image-processing.ts";
export {
  computeSnapForBox,
  type SnapBoxMm,
  type SnapContext,
  type SnapGuide,
  type SnapResult,
  type SnapSource,
  snapRotationDeg,
} from "./snapping.ts";
export {
  type ClipPathContext,
  getBannerPolygonPoints,
  getStarPolygonPoints,
  getZigzagPolygonPoints,
  type Point2D,
  sampleTrimShapeOutline,
  traceTrimShapePath,
} from "./trim-paths.ts";
export { type UseAssetImageResult, useAssetImage } from "./use-asset-image.ts";
