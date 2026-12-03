import {
  type BicolorImageMode,
  type BleedEdgesMm,
  type ColorDocument,
  type ColorObject,
  extractAssetReferences,
  type ImageObject,
  type LabelShape,
  type Vc500wDeviceResolution,
  validateDocument,
} from "../model/index.ts";
import { type CanvasAssetRegistry, EMPTY_ASSET_REGISTRY } from "./asset-registry.ts";
import {
  computeDocumentExportGeometry,
  type DocumentExportGeometry,
  mmToStagePx,
} from "./coordinates.ts";
import {
  drawBackgroundOnContext,
  drawFrameOnContext,
  drawLineOnContext,
  drawShapeOnContext,
  drawStickerOnContext,
  drawTextOnContext,
} from "./draw-primitives.ts";
import {
  applyLabelShapeToExportCanvas,
  hasRenderableLabelShape,
  type UnifiedExportShapeMode,
} from "./export/label-shape-export.ts";
import { type AssetImageLoader, type DecodedImageEntry, ImageCache } from "./image-cache.ts";
import {
  applyBicolorSimulationToCanvas,
  createOffscreenCanvas,
  renderProcessedImageCanvas,
} from "./image-processing.ts";
import { traceTrimShapePath } from "./trim-paths.ts";

export { computeDocumentExportGeometry, type DocumentExportGeometry } from "./coordinates.ts";

export interface ExportRenderOptions {
  readonly assets?: CanvasAssetRegistry;
  readonly imageCache?: ImageCache;
  readonly imageLoader?: AssetImageLoader;
  readonly resolution?: Vc500wDeviceResolution;
  readonly feedMarginDots?: number;
  readonly printablePins?: number;
  readonly simulateBicolor?: boolean;
  readonly bicolorMode?: BicolorImageMode;
  readonly labelShape?: LabelShape | null;
  readonly shapeMode?: UnifiedExportShapeMode;
  readonly signal?: AbortSignal;
}

export interface ExportCanvasResult {
  readonly canvas: HTMLCanvasElement;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly geometry: DocumentExportGeometry;
}

async function resolveDocumentImages(
  doc: ColorDocument,
  imageCache?: ImageCache,
  imageLoader?: AssetImageLoader,
  signal?: AbortSignal,
): Promise<Map<string, DecodedImageEntry>> {
  const refs = extractAssetReferences(doc);
  const resolved = new Map<string, DecodedImageEntry>();
  if (refs.length === 0) return resolved;

  const cache = imageCache ?? new ImageCache();
  await Promise.all(
    refs.map(async (assetId) => {
      const cached = cache.get(assetId);
      if (cached) {
        resolved.set(assetId, cached);
        return;
      }
      if (!imageLoader) return;
      try {
        const entry = await cache.load(assetId, imageLoader, signal);
        resolved.set(assetId, entry);
      } catch {
        // Missing/unloaded asset leaves placeholder blank rather than aborting export
      }
    }),
  );
  return resolved;
}

function drawImageObjectOnContext(
  ctx: CanvasRenderingContext2D,
  obj: ImageObject,
  pxPerMm: number,
  entry: DecodedImageEntry | undefined,
  applyPerImageDither: boolean,
): void {
  const wPx = mmToStagePx(obj.width_mm, pxPerMm);
  const hPx = mmToStagePx(obj.height_mm, pxPerMm);
  if (!entry || wPx <= 0 || hPx <= 0) return;

  const processed = renderProcessedImageCanvas({
    source: entry.source,
    naturalWidth: entry.width,
    naturalHeight: entry.height,
    cropRect: obj.crop_rect,
    filter: obj.filter,
    targetWidthPx: Math.max(1, Math.round(wPx)),
    targetHeightPx: Math.max(1, Math.round(hPx)),
    fit: "stretch",
    applyBicolor: applyPerImageDither,
    bicolorMode: obj.bicolor_mode,
  });
  if (!processed) return;

  ctx.save();
  traceTrimShapePath(ctx, obj.trim_shape, wPx, hPx);
  ctx.clip();
  ctx.drawImage(processed, 0, 0, wPx, hPx);
  ctx.restore();
}

function drawObjectWithTransform(
  ctx: CanvasRenderingContext2D,
  obj: ColorObject,
  doc: ColorDocument,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  images: ReadonlyMap<string, DecodedImageEntry>,
  simulateBicolor: boolean,
  explicitBicolorMode?: BicolorImageMode,
): void {
  if (!obj.visible || obj.opacity <= 0) return;

  const wPx = mmToStagePx(obj.width_mm, pxPerMm);
  const hPx = mmToStagePx(obj.height_mm, pxPerMm);
  const centerX = mmToStagePx(obj.x_mm, pxPerMm) + wPx / 2;
  const centerY = mmToStagePx(obj.y_mm, pxPerMm) + hPx / 2;

  ctx.save();
  ctx.globalAlpha = obj.opacity;
  ctx.translate(centerX, centerY);
  if (obj.rotation_deg !== 0) {
    ctx.rotate((obj.rotation_deg * Math.PI) / 180);
  }
  ctx.scale(obj.flip_x ? -1 : 1, obj.flip_y ? -1 : 1);
  ctx.translate(-wPx / 2, -hPx / 2);

  switch (obj.type) {
    case "text":
      drawTextOnContext(ctx, obj, pxPerMm, doc.color_mode);
      break;
    case "shape":
      drawShapeOnContext(ctx, obj, pxPerMm);
      break;
    case "line":
      drawLineOnContext(ctx, obj, pxPerMm);
      break;
    case "sticker":
      drawStickerOnContext(ctx, obj, doc.color_mode, pxPerMm, assets);
      break;
    case "image":
      drawImageObjectOnContext(
        ctx,
        obj,
        pxPerMm,
        images.get(obj.asset_id),
        simulateBicolor && explicitBicolorMode === undefined && obj.bicolor_mode === "dither",
      );
      break;
  }

  ctx.restore();
}

function renderDocumentIntoCanvas(params: {
  doc: ColorDocument;
  canvas: HTMLCanvasElement;
  pxPerMm: number;
  offsetXpx: number;
  offsetYpx: number;
  canvasWidthMm: number;
  canvasHeightMm: number;
  bleedMm: BleedEdgesMm;
  assets: CanvasAssetRegistry;
  images: ReadonlyMap<string, DecodedImageEntry>;
  simulateBicolor: boolean;
  bicolorMode?: BicolorImageMode;
  labelShape?: LabelShape | null;
}): void {
  const { canvas, doc, pxPerMm, offsetXpx, offsetYpx, assets, images, simulateBicolor } = params;
  const ctx = canvas.getContext("2d", { willReadFrequently: simulateBicolor });
  if (!ctx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }

  ctx.save();
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  ctx.translate(offsetXpx, offsetYpx);

  const padLeftMm = Math.max(params.bleedMm.left, offsetXpx > 0 ? offsetXpx / pxPerMm + 0.5 : 0);
  const padTopMm = Math.max(params.bleedMm.top, offsetYpx > 0 ? offsetYpx / pxPerMm + 0.5 : 0);
  const rightGapPx = canvas.width - (offsetXpx + mmToStagePx(params.canvasWidthMm, pxPerMm));
  const bottomGapPx = canvas.height - (offsetYpx + mmToStagePx(params.canvasHeightMm, pxPerMm));
  const padRightMm = Math.max(
    params.bleedMm.right,
    rightGapPx > 0 ? rightGapPx / pxPerMm + 0.5 : 0,
  );
  const padBottomMm = Math.max(
    params.bleedMm.bottom,
    bottomGapPx > 0 ? bottomGapPx / pxPerMm + 0.5 : 0,
  );
  const coverBleed: BleedEdgesMm = {
    top: padTopMm,
    right: padRightMm,
    bottom: padBottomMm,
    left: padLeftMm,
  };

  const bgImageEntry =
    doc.background.kind === "image" ? images.get(doc.background.asset_id) : undefined;
  drawBackgroundOnContext(ctx, doc, coverBleed, pxPerMm, assets, bgImageEntry, {
    applyBicolorToImages: simulateBicolor && params.bicolorMode === undefined,
  });

  if (doc.frame) {
    drawFrameOnContext(
      ctx,
      doc.frame,
      params.canvasWidthMm,
      params.canvasHeightMm,
      pxPerMm,
      assets,
      {
        marginsMm: doc.canvas.margin_mm,
        labelShape: params.labelShape ?? null,
        orientation: doc.canvas.orientation === "vertical" ? "portrait" : "landscape",
      },
    );
  }

  for (const obj of doc.objects) {
    drawObjectWithTransform(
      ctx,
      obj,
      doc,
      pxPerMm,
      assets,
      images,
      simulateBicolor,
      params.bicolorMode,
    );
  }

  ctx.restore();

  if (simulateBicolor) {
    applyBicolorSimulationToCanvas(canvas, params.bicolorMode ?? "threshold");
  }
}

/**
 * Renders a `ColorDocument` onto an offscreen canvas at exact target print pixel dimensions
 * computed from the model geometry layer, with zero grids, rulers, or selection handles.
 */
export async function renderDocumentToCanvas(
  doc: ColorDocument,
  options: ExportRenderOptions = {},
): Promise<ExportCanvasResult> {
  const validation = validateDocument(doc);
  if (!validation.valid) {
    const first = validation.issues[0]?.code ?? "VALIDATION_FAILED";
    throw new Error(`EXPORT_DOCUMENT_INVALID:${first}`);
  }

  const geometry = computeDocumentExportGeometry(doc, {
    resolution: options.resolution,
    feedMarginDots: options.feedMarginDots,
    printablePins: options.printablePins,
  });
  const canvas = createOffscreenCanvas(geometry.exportWidthPx, geometry.exportHeightPx);
  if (!canvas) {
    throw new Error("CANVAS_UNAVAILABLE");
  }

  const images = await resolveDocumentImages(
    doc,
    options.imageCache,
    options.imageLoader,
    options.signal,
  );

  renderDocumentIntoCanvas({
    doc,
    canvas,
    pxPerMm: geometry.pxPerMm,
    offsetXpx: geometry.offsetXpx,
    offsetYpx: geometry.offsetYpx,
    canvasWidthMm: geometry.canvasWidthMm,
    canvasHeightMm: geometry.canvasHeightMm,
    bleedMm: geometry.bleedMm,
    assets: options.assets ?? EMPTY_ASSET_REGISTRY,
    images,
    simulateBicolor: options.simulateBicolor === true,
    bicolorMode: options.bicolorMode,
    labelShape: options.labelShape ?? null,
  });

  const finalCanvas =
    options.shapeMode &&
    options.shapeMode !== "none" &&
    options.labelShape &&
    hasRenderableLabelShape(options.labelShape)
      ? applyLabelShapeToExportCanvas(canvas, {
          shape: options.labelShape,
          shapeMode: options.shapeMode,
          widthMm: geometry.canvasWidthMm,
          heightMm: geometry.canvasHeightMm,
          orientation: doc.canvas.orientation === "vertical" ? "portrait" : "landscape",
          offsetXpx: geometry.offsetXpx,
          offsetYpx: geometry.offsetYpx,
          printableWidthPx: mmToStagePx(geometry.canvasWidthMm, geometry.pxPerMm),
          printableHeightPx: mmToStagePx(geometry.canvasHeightMm, geometry.pxPerMm),
        })
      : canvas;

  return {
    canvas: finalCanvas,
    widthPx: geometry.exportWidthPx,
    heightPx: geometry.exportHeightPx,
    geometry,
  };
}
