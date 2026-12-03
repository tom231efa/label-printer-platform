/**
 * Export-side per-record layout resolver backed by `resolveEffectiveDocumentLayout` (Principle 2).
 *
 * Pre-resolves dynamic barcode bitmap dimensions for the active record (with shared caching so
 * drawing never calls `/api/barcodes` twice), then evaluates the canonical per-record layout
 * once using the document's shared layout DPI (`doc.canvas.dpi`) across single-page export,
 * batch export, and selection export.
 */
import {
  isEffectivelyVisible,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
} from "../../model/index.ts";
import { editorBarcode, editorCanvas, type MonoBarcodeSpec } from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  type EffectiveDocumentLayoutResult,
  resolveEffectiveDocumentLayout,
  resolveUnifiedObjectBoundText,
} from "../../store/index.ts";
import type { DecodedImageSource } from "../image-cache.ts";
import { projectUnifiedBarcodeToMono } from "../mono-bridge/index.ts";
import type {
  PreloadedExportBarcode,
  UnifiedExportGeometry,
  UnifiedExportServices,
  UnifiedExportTargetSpec,
  UnifiedPageDataContext,
} from "./types.ts";
import {
  computeUnifiedExportGeometry,
  resolveUnifiedExportRenderContext,
  type UnifiedExportRenderContext,
} from "./unified-geometry.ts";

export type PreparedRecordBarcode = PreloadedExportBarcode;

export interface UnifiedExportTargetContext {
  readonly renderCtx: UnifiedExportRenderContext;
  readonly wholePageRenderCtx: UnifiedExportRenderContext;
  readonly wholePageTarget: UnifiedExportTargetSpec;
  readonly effectiveTarget: UnifiedExportTargetSpec;
  readonly sourceGeom: UnifiedExportGeometry;
  readonly targetHeadDpi: number;
  readonly targetFeedDpi: number;
}

/**
 * Single source of truth for export target resolution shared by `computeUnifiedExportPreviewSummary`,
 * `UnifiedExportDialog`, and `exportUnifiedPng` (R4 B7).
 *
 * Ensures whole-page layout, selection pre-resolution/cropping, summary pixel calculation, and final
 * rendering all resolve barcodes and coordinates at the exact same target DPI.
 */
export function resolveUnifiedExportTargetContext(
  doc: UnifiedDocument,
  options: {
    readonly useDeviceResolution?: boolean;
    readonly selectedOnly?: boolean;
    readonly baseTarget?: UnifiedExportTargetSpec;
  } = {},
): UnifiedExportTargetContext {
  const baseTarget = options.baseTarget ?? {};
  const selectedOnly = Boolean(options.selectedOnly);
  const wholePageRenderCtx = resolveUnifiedExportRenderContext({
    useDeviceResolution: options.useDeviceResolution,
    selectedOnly: false,
    profile: baseTarget.profile ?? null,
    capabilities: baseTarget.capabilities ?? null,
    settingsMarginMm: baseTarget.settingsMarginMm ?? null,
  });
  const renderCtx = resolveUnifiedExportRenderContext({
    useDeviceResolution: options.useDeviceResolution,
    selectedOnly,
    profile: baseTarget.profile ?? null,
    capabilities: baseTarget.capabilities ?? null,
    settingsMarginMm: baseTarget.settingsMarginMm ?? null,
  });
  const wholePageTarget: UnifiedExportTargetSpec = {
    ...baseTarget,
    profile: wholePageRenderCtx.profile,
    capabilities: wholePageRenderCtx.capabilities,
    settingsMarginMm: wholePageRenderCtx.settingsMarginMm,
    boundsProfile: wholePageRenderCtx.boundsContext.profile,
    boundsCapabilities: wholePageRenderCtx.boundsContext.capabilities,
    boundsSettingsMarginMm: wholePageRenderCtx.boundsContext.settingsMarginMm,
    feed_dpi: wholePageRenderCtx.resolutionOverride?.feed_dpi ?? baseTarget.feed_dpi,
    head_dpi: wholePageRenderCtx.resolutionOverride?.head_dpi ?? baseTarget.head_dpi,
    dots_per_mm: wholePageRenderCtx.resolutionOverride?.dots_per_mm ?? baseTarget.dots_per_mm,
  };
  const sourceGeom = computeUnifiedExportGeometry(doc, wholePageTarget);
  const targetHeadDpi = doc.color_mode === "monochrome" ? sourceGeom.headDpi : sourceGeom.baseDpi;
  const targetFeedDpi = doc.color_mode === "monochrome" ? sourceGeom.feedDpi : sourceGeom.baseDpi;
  const effectiveTarget: UnifiedExportTargetSpec = {
    ...baseTarget,
    profile: renderCtx.profile,
    capabilities: renderCtx.capabilities,
    settingsMarginMm: renderCtx.settingsMarginMm,
    boundsProfile: renderCtx.boundsContext.profile,
    boundsCapabilities: renderCtx.boundsContext.capabilities,
    boundsSettingsMarginMm: renderCtx.boundsContext.settingsMarginMm,
    feed_dpi: renderCtx.resolutionOverride?.feed_dpi ?? baseTarget.feed_dpi,
    head_dpi: renderCtx.resolutionOverride?.head_dpi ?? baseTarget.head_dpi,
    dots_per_mm: renderCtx.resolutionOverride?.dots_per_mm ?? baseTarget.dots_per_mm,
    ...(selectedOnly && doc.color_mode !== "monochrome" && baseTarget.dpiOverride === undefined
      ? { dpiOverride: sourceGeom.baseDpi }
      : {}),
    exactCanvasBounds: selectedOnly ? true : baseTarget.exactCanvasBounds,
    allowAutoLength: selectedOnly ? false : baseTarget.allowAutoLength,
    skipAutoFit: selectedOnly ? true : baseTarget.skipAutoFit,
  };
  return {
    renderCtx,
    wholePageRenderCtx,
    wholePageTarget,
    effectiveTarget,
    sourceGeom,
    targetHeadDpi,
    targetFeedDpi,
  };
}

/**
 * Adapts cached live-canvas barcode bitmap metrics to an export target DPI.
 *
 * For `size_mode !== "mm"` (`px` mode), `/api/barcodes` payloads omit `dpi`, so pixel dimensions
 * `(widthPx, heightPx)` are invariant across target DPIs — only the physical mm conversion divisor
 * (`headDpi`/`feedDpi`) changes to the target resolution. For `size_mode === "mm"`, pixel dimensions
 * depend on `dpi` so mismatched entries keep their source DPI until target-DPI metrics arrive.
 */
export function adaptBarcodeMetricsForTargetDpi(
  doc: UnifiedDocument,
  rawMetrics: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null | undefined,
  targetHeadDpi: number,
  targetFeedDpi: number,
): ReadonlyMap<string, EffectiveBarcodeMetricInput> | null {
  if (!rawMetrics || rawMetrics.size === 0) return rawMetrics ?? null;
  const adapted = new Map<string, EffectiveBarcodeMetricInput>();
  const barcodeById = new Map<string, UnifiedBarcodeObject>();
  for (const obj of doc.objects) {
    if (obj.type === "barcode") barcodeById.set(obj.id, obj);
  }
  for (const [id, metrics] of rawMetrics) {
    const obj = barcodeById.get(id);
    if (obj && obj.size_mode !== "mm") {
      adapted.set(id, {
        ...metrics,
        headDpi: targetHeadDpi,
        feedDpi: targetFeedDpi,
      });
    } else {
      adapted.set(id, metrics);
    }
  }
  return adapted;
}

export interface ExportRecordLayoutOptions {
  readonly allowAutoLength?: boolean;
  readonly forceAutoLength?: boolean;
  readonly minLengthMm?: number;
  readonly maxLengthMm?: number;
  readonly skipAutoFit?: boolean;
  readonly preloadedBarcodes?: ReadonlyMap<string, PreparedRecordBarcode> | null;
}

export interface ResolvedExportRecordLayout {
  readonly layout: EffectiveDocumentLayoutResult;
  readonly preloadedBarcodes: ReadonlyMap<string, PreparedRecordBarcode>;
  readonly barcodeWarnings: readonly string[];
}

interface BarcodeResponseCacheEntry {
  readonly src: string;
  readonly effectiveScale: number;
}

const exportBarcodeResponseCache = new Map<string, BarcodeResponseCacheEntry>();

function readSourceDimensions(source: DecodedImageSource): { width: number; height: number } {
  if ("naturalWidth" in source) {
    return {
      width: source.naturalWidth || source.width || 0,
      height: source.naturalHeight || source.height || 0,
    };
  }
  return {
    width: source.width || 0,
    height: source.height || 0,
  };
}

async function fetchDynamicBarcodeBitmap(
  obj: UnifiedBarcodeObject,
  boundText: string,
  headDpi: number,
  feedDpi: number,
  services: UnifiedExportServices,
): Promise<PreparedRecordBarcode | null> {
  if (!boundText.trim() || !obj.symbology) return null;
  if (!services.generateBarcode && !services.api) return null;

  const monoObj = projectUnifiedBarcodeToMono(obj);
  const body = editorBarcode.barcodeApiPayload(monoObj, boundText, {
    dpi: headDpi,
    barcodeTypes: (services.barcodeTypes ?? []) as MonoBarcodeSpec[],
  });
  const key = JSON.stringify(body);
  let cached = exportBarcodeResponseCache.get(key);
  if (!cached) {
    const data = services.generateBarcode
      ? await services.generateBarcode(body as unknown as Record<string, unknown>)
      : await services.api?.("/api/barcodes", "POST", body);
    if (!data) return null;
    const pngBase64 = typeof data.png_base64 === "string" ? data.png_base64 : "";
    cached = {
      src: `data:image/png;base64,${pngBase64}`,
      effectiveScale: Number(data.effective_scale || body.scale || obj.scale || 3),
    };
    exportBarcodeResponseCache.set(key, cached);
    if (exportBarcodeResponseCache.size > 200) {
      const oldest = exportBarcodeResponseCache.keys().next().value;
      if (oldest !== undefined) exportBarcodeResponseCache.delete(oldest);
    }
  }

  const decodeInline = services.inlineImageLoader ?? editorCanvas.loadImage;
  const image = await decodeInline(cached.src);
  const dims = readSourceDimensions(image);
  if (dims.width <= 0 || dims.height <= 0) return null;
  return {
    image,
    effectiveScale: cached.effectiveScale,
    widthPx: dims.width,
    heightPx: dims.height,
    headDpi,
    feedDpi,
  };
}

/**
 * Resolves the canonical per-record effective layout for offline export (single-page, batch,
 * or selection export), pre-fetching dynamic barcode bitmap sizes so they participate in
 * effective boxes, bounds checks, and auto-length calculation without duplicating API calls.
 */
export async function resolveExportRecordLayout(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
  dataContext: UnifiedPageDataContext = {},
  services: UnifiedExportServices = {},
  options: ExportRecordLayoutOptions = {},
): Promise<ResolvedExportRecordLayout> {
  const row = dataContext.row ?? {};
  const sequence = dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence;
  const index = dataContext.index ?? 0;
  const now = dataContext.now;

  const preloadedBarcodes = new Map<string, PreparedRecordBarcode>();
  const barcodeMetricsById = new Map<string, EffectiveBarcodeMetricInput>();
  const barcodeWarnings: string[] = [];

  const preloadedSource = options.preloadedBarcodes ?? targetSpec.preloadedBarcodes ?? null;
  const hasBarcodeService = Boolean(services.generateBarcode || services.api);
  const standaloneBarcodes =
    hasBarcodeService || (preloadedSource != null && preloadedSource.size > 0)
      ? doc.objects.filter(
          (obj): obj is UnifiedBarcodeObject =>
            obj.type === "barcode" && !obj.table_group && isEffectivelyVisible(doc, obj),
        )
      : [];

  if (standaloneBarcodes.length > 0) {
    const geom = computeUnifiedExportGeometry(doc, targetSpec);
    const headDpi = doc.color_mode === "monochrome" ? geom.headDpi : geom.baseDpi;
    const feedDpi = doc.color_mode === "monochrome" ? geom.feedDpi : geom.baseDpi;

    await Promise.all(
      standaloneBarcodes.map(async (obj) => {
        const reused = preloadedSource?.get(obj.id);
        if (reused && reused.headDpi === headDpi && reused.feedDpi === feedDpi) {
          preloadedBarcodes.set(obj.id, { ...reused, exceedsCanvas: undefined });
          barcodeMetricsById.set(obj.id, {
            widthPx: reused.widthPx,
            heightPx: reused.heightPx,
            effectiveScale: reused.effectiveScale,
            headDpi: reused.headDpi,
            feedDpi: reused.feedDpi,
          });
          return;
        }
        const boundText = resolveUnifiedObjectBoundText(obj, { row, sequence, index });
        if (!boundText.trim()) return;
        try {
          const loaded = await fetchDynamicBarcodeBitmap(
            obj,
            boundText,
            headDpi,
            feedDpi,
            services,
          );
          if (loaded) {
            preloadedBarcodes.set(obj.id, loaded);
            barcodeMetricsById.set(obj.id, {
              widthPx: loaded.widthPx,
              heightPx: loaded.heightPx,
              effectiveScale: loaded.effectiveScale,
              headDpi: loaded.headDpi,
              feedDpi: loaded.feedDpi,
            });
          }
        } catch (error) {
          if (targetSpec.draft) {
            barcodeWarnings.push(error instanceof Error ? error.message : String(error));
          }
          // Non-draft errors are surfaced identically during the draw phase.
        }
      }),
    );
  }

  const allowAutoLength =
    options.allowAutoLength !== undefined
      ? options.allowAutoLength
      : !targetSpec.exactCanvasBounds && targetSpec.allowAutoLength !== false;

  const layout = resolveEffectiveDocumentLayout(doc, {
    capabilities: targetSpec.capabilities ?? null,
    profile: targetSpec.profile ?? null,
    settingsMarginMm: targetSpec.settingsMarginMm ?? null,
    printablePins: targetSpec.printablePins,
    row,
    sequence,
    index,
    ...(now ? { now } : {}),
    barcodeMetricsById: barcodeMetricsById.size > 0 ? barcodeMetricsById : null,
    allowAutoLength,
    forceAutoLength: options.forceAutoLength,
    minLengthMm: options.minLengthMm,
    maxLengthMm: options.maxLengthMm,
    layoutDpi: doc.canvas.dpi,
    skipAutoFit: options.skipAutoFit ?? targetSpec.skipAutoFit,
  });

  for (const [id, entry] of preloadedBarcodes) {
    const resolvedEntry = layout.objectsById.get(id);
    if (resolvedEntry?.barcodeExceedsCanvas) {
      preloadedBarcodes.set(id, { ...entry, exceedsCanvas: true });
    }
  }

  return { layout, preloadedBarcodes, barcodeWarnings };
}
