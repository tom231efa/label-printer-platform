import { t } from "../../i18n/index.ts";
import {
  isAutoFitActive,
  isEffectivelyVisible,
  type LabelShape,
  type SequenceSpec,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  editorBarcode,
  editorCanvas,
  editorShapes,
  editorSymbols,
  type MonoBarcodeSpec,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { applyCanvasFontLocale } from "../../store/canvas-locale.ts";
import { resolveEffectiveBarcodeObject } from "../../store/unified-effective-layout.ts";
import { resolveEffectiveAutoFitTextObject } from "../../store/unified-text-autofit.ts";
import {
  computeEffectiveTextDisplayBoxMm,
  hasDynamicTextContent,
  resolveUnifiedObjectBoundText,
} from "../../store/unified-text-sizing.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import type { DecodedImageSource } from "../image-cache.ts";
import {
  drawUnifiedBarcodeInDocumentSpace,
  drawUnifiedFrameOnContext,
  drawUnifiedImageOnContext,
  drawUnifiedPageFrameOnContext,
  drawUnifiedShapeOrLineOnContext,
  drawUnifiedStickerOnContext,
  drawUnifiedSymbolOnContext,
  drawUnifiedTableCellFallbackOnContext,
  drawUnifiedTableGridOnContext,
  drawUnifiedTextAtLayoutDpiOnContext,
} from "./mono-draw-objects.ts";
import {
  hasVisibleImageWithMonoSettings,
  shouldUseInlineOriginalForMonoImage,
} from "./mono-image-convert.ts";
import {
  isExpandableMonoText,
  projectUnifiedBarcodeToMono,
  projectUnifiedDocumentToMono,
  projectUnifiedObjectToMono,
  resolveUnifiedTextContent,
} from "./mono-projection.ts";

export type MonoBridgeApiFn = (
  url: string,
  method?: string,
  body?: unknown,
) => Promise<Record<string, unknown>>;

export interface PerImageMonoLayers {
  /** Monochrome canvas rendered without per-image override images (for document-level binarization). */
  readonly baseCanvas: HTMLCanvasElement;
  /** Per-pixel flag (`1` = visible pixel owned by a per-image monochrome override, `0` = document-level). */
  readonly overrideMask: Uint8Array;
}

export interface UnifiedMonoRenderOptions {
  readonly api?: MonoBridgeApiFn;
  readonly row?: Record<string, string>;
  readonly sequence?: SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
  readonly draft?: boolean;
  readonly feed_dpi?: number;
  readonly head_dpi?: number;
  readonly dots_per_mm?: number | null;
  readonly mirror_output?: boolean;
  readonly barcodeTypes?: MonoBarcodeSpec[];
  readonly viewScale?: number;
  readonly encodePng?: boolean;
  readonly symbolLibrary?: SymbolLibrary | null;
  readonly loadSymbolLibrary?: () => Promise<SymbolLibrary>;
  readonly loadAssetImage?: (assetId: string) => Promise<DecodedImageSource>;
  readonly loadInlineImage?: (source: string) => Promise<DecodedImageSource>;
  readonly assets?: CanvasAssetRegistry;
  /** Optional effective device/document label shape for page-frame placement. */
  readonly labelShape?: LabelShape | null;
  /** Whether the active bitmap uses upright cross/feed axes. */
  readonly uprightBitmap?: boolean;
  /** Optional page-frame rotation (e.g. -90 when portrait mono doc was rotated for native print). */
  readonly pageFrameRotationDeg?: number;
  /** Effective safe-area margins (`resolveUnifiedSafeAreaBoxMm().guide`) for page-frame & auto-fit. */
  readonly safeAreaMarginsMm?: {
    readonly top: number;
    readonly right: number;
    readonly bottom: number;
    readonly left: number;
  } | null;
  /** When true and the document contains visible images with independent `image_settings`, tracks base canvas and pixel mask. */
  readonly trackPerImageMonoLayers?: boolean;
  /** Skip re-running auto-fit (used when `prepareUnifiedMonoPages` already resolved auto-fit before native rotation/cropping). */
  readonly skipAutoFit?: boolean;
  /** True when `doc` already holds effective per-record boxes from `resolveEffectiveDocumentLayout`. */
  readonly layoutResolved?: boolean;
  /** Optional pre-fetched dynamic barcode bitmaps keyed by object ID (avoids duplicate `/api/barcodes` calls). */
  readonly preloadedBarcodes?: ReadonlyMap<
    string,
    {
      readonly image: DecodedImageSource;
      readonly effectiveScale: number;
      readonly exceedsCanvas?: boolean;
    }
  > | null;
}

export interface UnifiedMonoRenderResult {
  readonly canvas: HTMLCanvasElement;
  readonly png_base64: string | null;
  readonly width: number;
  readonly height: number;
  readonly feed_dpi: number;
  readonly head_dpi: number;
  readonly warnings: string[];
  readonly perImageMonoLayers?: PerImageMonoLayers | null;
}

interface BarcodeCacheEntry {
  readonly src: string;
  readonly effectiveScale: number;
}

const barcodeCache = new Map<string, BarcodeCacheEntry>();

async function resolveBarcodeBitmap(
  obj: UnifiedBarcodeObject,
  text: string,
  api: MonoBridgeApiFn | undefined,
  options: {
    dpi: number;
    barcodeTypes: MonoBarcodeSpec[];
    loadInlineImage: (source: string) => Promise<DecodedImageSource>;
  },
): Promise<{ image: DecodedImageSource; effectiveScale: number }> {
  if (!text.trim()) throw new Error("BARCODE_CONTENT_EMPTY");
  if (!obj.symbology) throw new Error("BARCODE_SYMBOLOGY_REQUIRED");
  if (!api) throw new Error("BARCODE_API_REQUIRED");

  const monoObj = projectUnifiedBarcodeToMono(obj);
  const body = editorBarcode.barcodeApiPayload(monoObj, text, {
    dpi: options.dpi,
    barcodeTypes: options.barcodeTypes,
  });
  const key = JSON.stringify(body);
  let cached = barcodeCache.get(key);
  if (!cached) {
    const data = await api("/api/barcodes", "POST", body);
    const pngBase64 = typeof data.png_base64 === "string" ? data.png_base64 : "";
    cached = {
      src: `data:image/png;base64,${pngBase64}`,
      effectiveScale: Number(data.effective_scale || body.scale || obj.scale || 3),
    };
    barcodeCache.set(key, cached);
    if (barcodeCache.size > 200) {
      const oldest = barcodeCache.keys().next().value;
      if (oldest !== undefined) barcodeCache.delete(oldest);
    }
  }
  return {
    image: await options.loadInlineImage(cached.src),
    effectiveScale: cached.effectiveScale,
  };
}

/**
 * Renders a v3 `UnifiedDocument` via the unified monochrome Canvas2D bridge (`mono-draw-objects.ts`)
 * backed by `shared-mono`'s original drawing functions.
 * Guarantees pixel-for-pixel (0 diff) parity with legacy `web/editor-canvas.js::renderDocument`
 * for all monochrome documents migrated from v1.
 */
export async function renderUnifiedMonoDocument(
  doc: UnifiedDocument,
  options: UnifiedMonoRenderOptions = {},
): Promise<UnifiedMonoRenderResult> {
  const feedDpi = options.feed_dpi ?? doc.canvas.dpi;
  const headDpi = options.head_dpi ?? doc.canvas.dpi;
  const dotsPerMm = options.dots_per_mm ?? null;
  const mirrorOutput = options.mirror_output ?? doc.mirror_output;
  const draft = options.draft ?? false;
  const row = options.row ?? {};
  const sequence = options.sequence ?? null;
  const index = options.index ?? 0;
  const now = options.now ?? new Date();
  const barcodeTypes = options.barcodeTypes ?? [];
  const encodePng = options.encodePng ?? true;
  const loadInline = options.loadInlineImage ?? editorCanvas.loadImage;

  const base = editorCanvas.rasterGeometry(
    { width_mm: doc.canvas.width_mm, height_mm: doc.canvas.height_mm, dpi: doc.canvas.dpi },
    { feed_dpi: feedDpi, head_dpi: headDpi, dots_per_mm: dotsPerMm },
  );

  const scaleFactor = options.viewScale == null ? 1 : Number(options.viewScale);
  if (!Number.isFinite(scaleFactor) || scaleFactor < 1) {
    throw new Error("viewScale must be a finite number >= 1");
  }
  const isScaledView = scaleFactor > 1;
  const width = isScaledView ? Math.max(1, Math.round(base.width * scaleFactor)) : base.width;
  const height = isScaledView ? Math.max(1, Math.round(base.height * scaleFactor)) : base.height;
  if (isScaledView && (width > 20_000 || height > 20_000 || width * height > 16_000_000)) {
    throw new Error("viewScale exceeds canvas pixel budget");
  }
  const viewScaleX = isScaledView ? width / base.width : 1;
  const viewScaleY = isScaledView ? height / base.height : 1;

  const canvas = document.createElement("canvas");
  applyCanvasFontLocale(canvas);
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  applyCanvasFontLocale(canvas, ctx);

  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, width, height);

  const resolvedDotsPerMm = (base as { dots_per_mm?: number | null }).dots_per_mm ?? null;
  const effectiveDpi = resolvedDotsPerMm ? resolvedDotsPerMm * 25.4 : headDpi;
  const scale = resolvedDotsPerMm || headDpi / 25.4;
  const warnings: string[] = [];

  const hasVisibleSymbol = doc.objects.some(
    (o) => o.type === "symbol" && isEffectivelyVisible(doc, o),
  );
  let symbols: SymbolLibrary | null = options.symbolLibrary ?? null;
  if (hasVisibleSymbol && !symbols) {
    const loader = options.loadSymbolLibrary ?? (() => editorSymbols.loadSymbolLibrary());
    symbols = await loader().catch((error: unknown) => {
      if (!draft) throw error;
      warnings.push(error instanceof Error ? error.message : String(error));
      return null;
    });
  }

  const monoDoc = projectUnifiedDocumentToMono(doc);
  const tableGrids = editorShapes.tableGridGeometryMap(monoDoc.objects, {
    feedDpi: resolvedDotsPerMm ? effectiveDpi : feedDpi,
    headDpi: effectiveDpi,
    tableGroups: monoDoc.table_groups,
  });
  const tableGroupById = new Map<string, UnifiedTableGroup>(doc.table_groups.map((t) => [t.id, t]));
  const drawnTables = new Set<string>();
  const tableBounds = editorShapes.tableGroupBoundsMap(monoDoc.objects);

  const trackLayers = Boolean(
    options.trackPerImageMonoLayers && hasVisibleImageWithMonoSettings(doc),
  );
  let baseCanvas: HTMLCanvasElement | null = null;
  let baseCtx: CanvasRenderingContext2D | null = null;
  let scratchCanvas: HTMLCanvasElement | null = null;
  let scratchCtx: CanvasRenderingContext2D | null = null;
  let overrideMask: Uint8Array | null = null;
  let hasOverridePixels = false;
  if (trackLayers) {
    baseCanvas = document.createElement("canvas");
    applyCanvasFontLocale(baseCanvas);
    baseCanvas.width = width;
    baseCanvas.height = height;
    baseCtx = baseCanvas.getContext("2d", { willReadFrequently: true });
    if (baseCtx) applyCanvasFontLocale(baseCanvas, baseCtx);
    scratchCanvas = document.createElement("canvas");
    applyCanvasFontLocale(scratchCanvas);
    scratchCanvas.width = width;
    scratchCanvas.height = height;
    scratchCtx = scratchCanvas.getContext("2d", { willReadFrequently: true });
    if (scratchCtx) applyCanvasFontLocale(scratchCanvas, scratchCtx);
    if (baseCtx && scratchCtx) {
      baseCtx.fillStyle = "#fff";
      baseCtx.fillRect(0, 0, width, height);
      overrideMask = new Uint8Array(width * height);
    } else {
      baseCanvas = null;
      baseCtx = null;
      scratchCanvas = null;
      scratchCtx = null;
    }
  }

  const axisRatio = resolvedDotsPerMm ? 1 : feedDpi / headDpi;
  const outerScaleX = isScaledView ? axisRatio * viewScaleX : axisRatio;
  const outerScaleY = isScaledView ? viewScaleY : 1;

  const paintOnMask = (
    targetValue: 0 | 1,
    drawOnScratch: (targetCtx: CanvasRenderingContext2D) => void,
  ): void => {
    if (!scratchCtx || !overrideMask) return;
    if (targetValue === 0 && !hasOverridePixels) return;
    scratchCtx.clearRect(0, 0, width, height);
    scratchCtx.save();
    scratchCtx.scale(outerScaleX, outerScaleY);
    try {
      drawOnScratch(scratchCtx);
    } finally {
      scratchCtx.restore();
    }
    const data = scratchCtx.getImageData(0, 0, width, height).data;
    for (let p = 0, off = 3; p < overrideMask.length; p += 1, off += 4) {
      if ((data[off] ?? 0) >= 128) {
        overrideMask[p] = targetValue;
        if (targetValue === 1) hasOverridePixels = true;
      }
    }
  };

  ctx.save();
  ctx.scale(outerScaleX, outerScaleY);
  if (baseCtx) {
    baseCtx.save();
    baseCtx.scale(outerScaleX, outerScaleY);
  }

  const effectiveMargins = options.safeAreaMarginsMm ?? doc.canvas.margins_mm;
  if (doc.page_frame && options.assets) {
    const pageFrameOptions = {
      marginsMm: effectiveMargins,
      labelShape: options.labelShape ?? doc.canvas.label_shape ?? null,
      orientation: doc.canvas.orientation,
      uprightBitmap: options.uprightBitmap,
      rotationDeg: options.pageFrameRotationDeg,
    };
    drawUnifiedPageFrameOnContext(
      ctx,
      doc.page_frame,
      doc.color_mode,
      doc.canvas.width_mm,
      doc.canvas.height_mm,
      scale,
      options.assets,
      pageFrameOptions,
    );
    if (baseCtx) {
      drawUnifiedPageFrameOnContext(
        baseCtx,
        doc.page_frame,
        doc.color_mode,
        doc.canvas.width_mm,
        doc.canvas.height_mm,
        scale,
        options.assets,
        pageFrameOptions,
      );
    }
  }

  for (const obj of doc.objects) {
    if (!isEffectivelyVisible(doc, obj)) continue;

    if (obj.type === "shape" && obj.shape_kind === "rect" && obj.table_group) {
      const grid = tableGrids.get(obj.table_group);
      if (grid) {
        if (!drawnTables.has(obj.table_group)) {
          drawnTables.add(obj.table_group);
          const tableSpec = tableGroupById.get(obj.table_group);
          const paintTable = (targetCtx: CanvasRenderingContext2D): void => {
            targetCtx.save();
            if (feedDpi !== headDpi) targetCtx.scale(headDpi / feedDpi, 1);
            if (isScaledView) targetCtx.imageSmoothingEnabled = false;
            drawUnifiedTableGridOnContext(targetCtx, grid, tableSpec, doc.color_mode);
            targetCtx.restore();
          };
          paintTable(ctx);
          if (baseCtx) paintTable(baseCtx);
          paintOnMask(0, paintTable);
        }
        continue;
      }
      const bounds = tableBounds.get(obj.table_group);
      if (bounds) {
        const monoCell = projectUnifiedObjectToMono(obj, doc.color_mode);
        if (monoCell) {
          let drawn = false;
          const paintFallback = (targetCtx: CanvasRenderingContext2D): void => {
            targetCtx.save();
            if (feedDpi !== headDpi) targetCtx.scale(headDpi / feedDpi, 1);
            const ok = drawUnifiedTableCellFallbackOnContext(targetCtx, monoCell, bounds, {
              feedDpi,
              headDpi,
            });
            targetCtx.restore();
            if (targetCtx === ctx) drawn = ok;
          };
          paintFallback(ctx);
          if (drawn) {
            if (baseCtx) paintFallback(baseCtx);
            paintOnMask(0, paintFallback);
            continue;
          }
        }
      }
    }

    let renderObj = obj;
    if (!options.layoutResolved && !options.skipAutoFit && isAutoFitActive(obj)) {
      renderObj = resolveEffectiveAutoFitTextObject(
        obj,
        { ...doc.canvas, dpi: doc.canvas.dpi, margins_mm: { ...effectiveMargins } },
        {
          row,
          sequence,
          index,
          now,
          colorMode: doc.color_mode,
          safeAreaMarginsMm: effectiveMargins,
        },
      );
    }
    let effXMm = renderObj.x_mm;
    let effYMm = renderObj.y_mm;
    let effWMm = renderObj.width_mm;
    let effHMm = renderObj.height_mm;
    if (
      !options.layoutResolved &&
      (renderObj.type === "text" || renderObj.type === "datetime") &&
      !isAutoFitActive(renderObj) &&
      isExpandableMonoText(renderObj)
    ) {
      const boundText = resolveUnifiedTextContent(renderObj, {
        row,
        sequence,
        index,
        now,
        strict: false,
      }).text;
      if (
        hasDynamicTextContent(renderObj) ||
        (renderObj.type === "text" && boundText !== renderObj.content)
      ) {
        const effBox = computeEffectiveTextDisplayBoxMm(renderObj, boundText, doc.canvas.dpi, {
          allowSameContent: hasDynamicTextContent(renderObj),
        });
        if (effBox) {
          effXMm = effBox.x_mm;
          effYMm = effBox.y_mm;
          effWMm = effBox.width_mm;
          effHMm = effBox.height_mm;
        }
      }
    }
    const w = effWMm * scale;
    const h = effHMm * scale;
    const x = effXMm * scale;
    const y = effYMm * scale;

    if (obj.type === "barcode") {
      ctx.save();
      try {
        const boundText = resolveUnifiedObjectBoundText(obj, { row, sequence, index });
        const preloaded = options.preloadedBarcodes?.get(obj.id);
        const { image, effectiveScale } = preloaded
          ? preloaded
          : await resolveBarcodeBitmap(obj, boundText, options.api, {
              dpi: headDpi,
              barcodeTypes,
              loadInlineImage: loadInline,
            });
        const imgW = "naturalWidth" in image ? image.naturalWidth || image.width : image.width;
        const imgH = "naturalHeight" in image ? image.naturalHeight || image.height : image.height;
        let renderBarcodeObj = obj;
        if (options.layoutResolved && preloaded) {
          if (preloaded.exceedsCanvas) {
            throw new Error("条码超出标签，请调小");
          }
        } else {
          const resolved = resolveEffectiveBarcodeObject(obj, {
            metrics: { widthPx: imgW, heightPx: imgH, effectiveScale, headDpi, feedDpi },
            canvas: doc.canvas,
            dataContext: { row, sequence, index },
            layoutDpi: doc.canvas.dpi,
            autoLengthEnabled: false,
          });
          if (resolved.exceedsCanvas) {
            throw new Error("条码超出标签，请调小");
          }
          renderBarcodeObj = resolved.object;
        }
        const paintBarcode = (targetCtx: CanvasRenderingContext2D): void => {
          drawUnifiedBarcodeInDocumentSpace(targetCtx, renderBarcodeObj, doc.color_mode, image, {
            effectiveScale,
            feedDpi,
            headDpi,
            isScaledView,
            viewScaleX,
            viewScaleY,
          });
        };
        paintBarcode(ctx);
        if (baseCtx) {
          baseCtx.save();
          paintBarcode(baseCtx);
          baseCtx.restore();
        }
        paintOnMask(0, paintBarcode);
      } catch (error) {
        if (!draft) throw error;
        warnings.push(error instanceof Error ? error.message : String(error));
        const paintBarcodePlaceholder = (targetCtx: CanvasRenderingContext2D): void => {
          targetCtx.translate(x + w / 2, y + h / 2);
          targetCtx.rotate((obj.rotation_deg * Math.PI) / 180);
          targetCtx.translate(-w / 2, -h / 2);
          targetCtx.beginPath();
          targetCtx.rect(0, 0, w, h);
          targetCtx.clip();
          targetCtx.strokeStyle = "#777";
          targetCtx.lineWidth = 1;
          targetCtx.strokeRect(1, 1, Math.max(1, w - 2), Math.max(1, h - 2));
          targetCtx.font = `${String(Math.max(10, 2.5 * scale))}px sans-serif`;
          targetCtx.fillStyle = "#777";
          targetCtx.fillText("条码待配置", 3, h / 2);
        };
        paintBarcodePlaceholder(ctx);
        if (baseCtx) {
          baseCtx.save();
          paintBarcodePlaceholder(baseCtx);
          baseCtx.restore();
        }
        paintOnMask(0, paintBarcodePlaceholder);
      } finally {
        ctx.restore();
      }
      continue;
    }

    const expandableText =
      (obj.type === "text" || obj.type === "datetime") && isExpandableMonoText(obj);
    const legacyStarStroke =
      obj.type === "shape" &&
      obj.shape_kind === "polygon" &&
      obj.star &&
      Boolean(obj.legacy_star_stroke);
    const skipBoxClip = expandableText || legacyStarStroke;
    const isPerImageMonoOverride =
      obj.type === "image" && doc.color_mode === "monochrome" && obj.image_settings != null;

    let resolvedImage: { readonly source: DecodedImageSource; readonly sourceKey: string } | null =
      null;
    if (obj.type === "image") {
      let imgSource: DecodedImageSource | null = null;
      let sourceKey = obj.asset_id ?? obj.inline_source ?? obj.id;
      if (obj.asset_id && options.loadAssetImage) {
        imgSource = await options.loadAssetImage(obj.asset_id);
        sourceKey = obj.asset_id;
      } else {
        const rawInline = shouldUseInlineOriginalForMonoImage(obj, doc.color_mode)
          ? (obj.inline_original ?? obj.inline_source)
          : obj.inline_source;
        if (rawInline) {
          imgSource = await loadInline(rawInline);
          sourceKey = rawInline;
        }
      }
      if (imgSource) {
        resolvedImage = { source: imgSource, sourceKey };
      }
    }

    const drawTransformed = (
      targetCtx: CanvasRenderingContext2D,
      collectDiagnostics: boolean,
    ): void => {
      targetCtx.save();
      targetCtx.translate(x + w / 2, y + h / 2);
      targetCtx.rotate((obj.rotation_deg * Math.PI) / 180);
      targetCtx.translate(-w / 2, -h / 2);

      try {
        if (!skipBoxClip) {
          targetCtx.beginPath();
          targetCtx.rect(0, 0, w, h);
          targetCtx.clip();
        }
        if (obj.flip_x || obj.flip_y) {
          targetCtx.translate(obj.flip_x ? w : 0, obj.flip_y ? h : 0);
          targetCtx.scale(obj.flip_x ? -1 : 1, obj.flip_y ? -1 : 1);
        }
        if (isScaledView && obj.type !== "image") {
          targetCtx.imageSmoothingEnabled = false;
        }

        if (renderObj.type === "text" || renderObj.type === "datetime") {
          const textResult = drawUnifiedTextAtLayoutDpiOnContext(
            targetCtx,
            renderObj,
            doc.color_mode,
            w,
            h,
            scale,
            doc.canvas.dpi,
            {
              row,
              sequence,
              index,
              now,
              strict: !draft,
            },
            {
              shadowScaleX: scale * outerScaleX,
              shadowScaleY: scale * outerScaleY,
              shadowBlurScale: scale * ((outerScaleX + outerScaleY) / 2),
              applyClip: false,
            },
          );
          if (collectDiagnostics) {
            if (textResult.warning) warnings.push(textResult.warning);
            if (!textResult.fits) {
              if (textResult.reason) {
                if (!draft) throw new Error(textResult.reason);
                warnings.push(textResult.reason);
              } else {
                warnings.push(t("issues.doc.textTruncated"));
              }
            }
          }
        } else if (obj.type === "image") {
          if (resolvedImage) {
            drawUnifiedImageOnContext(
              targetCtx,
              obj,
              doc.color_mode,
              resolvedImage.source,
              resolvedImage.sourceKey,
              w,
              h,
              {
                sourceWidth: obj.natural_width,
                sourceHeight: obj.natural_height,
              },
            );
          }
        } else if (obj.type === "shape" || obj.type === "line") {
          drawUnifiedShapeOrLineOnContext(targetCtx, obj, doc.color_mode, w, h, scale, {
            alreadyClipped: !skipBoxClip,
          });
        } else if (obj.type === "frame") {
          drawUnifiedFrameOnContext(targetCtx, obj, doc.color_mode, w, h, scale);
        } else if (obj.type === "symbol") {
          const drawn = drawUnifiedSymbolOnContext(targetCtx, obj, doc.color_mode, symbols, w, h);
          if (collectDiagnostics && !drawn) {
            if (!draft) throw new Error("符号不存在");
            warnings.push("符号不存在");
          }
        } else if (obj.type === "sticker" && options.assets) {
          drawUnifiedStickerOnContext(targetCtx, obj, doc.color_mode, w, h, options.assets);
        }
      } finally {
        targetCtx.restore();
      }
    };

    drawTransformed(ctx, true);
    if (isPerImageMonoOverride) {
      paintOnMask(1, (targetCtx) => drawTransformed(targetCtx, false));
    } else {
      if (baseCtx) drawTransformed(baseCtx, false);
      paintOnMask(0, (targetCtx) => drawTransformed(targetCtx, false));
    }
  }

  ctx.restore();
  if (baseCtx) baseCtx.restore();

  if (mirrorOutput) {
    const mirrorCanvasHorizontal = (
      target: HTMLCanvasElement,
      targetCtx: CanvasRenderingContext2D,
    ): void => {
      const buffer = document.createElement("canvas");
      buffer.width = width;
      buffer.height = height;
      buffer.getContext("2d")?.drawImage(target, 0, 0);
      targetCtx.save();
      targetCtx.translate(width, 0);
      targetCtx.scale(-1, 1);
      targetCtx.drawImage(buffer, 0, 0);
      targetCtx.restore();
    };
    mirrorCanvasHorizontal(canvas, ctx);
    if (baseCanvas && baseCtx) {
      mirrorCanvasHorizontal(baseCanvas, baseCtx);
    }
    if (overrideMask) {
      const flipped = new Uint8Array(overrideMask.length);
      for (let py = 0; py < height; py += 1) {
        const rowOff = py * width;
        for (let px = 0; px < width; px += 1) {
          flipped[rowOff + (width - 1 - px)] = overrideMask[rowOff + px] ?? 0;
        }
      }
      overrideMask = flipped;
    }
  }

  return {
    canvas,
    png_base64: encodePng ? (canvas.toDataURL("image/png").split(",")[1] ?? null) : null,
    width,
    height,
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    warnings,
    ...(baseCanvas && overrideMask ? { perImageMonoLayers: { baseCanvas, overrideMask } } : {}),
  };
}
