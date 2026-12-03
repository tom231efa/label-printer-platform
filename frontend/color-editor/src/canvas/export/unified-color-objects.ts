import { t } from "../../i18n/index.ts";
import type {
  BicolorImageMode,
  BleedEdgesMm,
  StickerObject,
  UnifiedBarcodeObject,
  UnifiedCanvasSpec,
  UnifiedDocument,
  UnifiedImageObject,
  UnifiedObject,
} from "../../model/index.ts";
import {
  editorBarcode,
  editorCanvas,
  editorImageKey,
  editorModel,
  type MonoBarcodeSpec,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { resolveEffectiveBarcodeObject } from "../../store/unified-effective-layout.ts";
import { resolveUnifiedObjectBoundText } from "../../store/unified-text-sizing.ts";
import { type CanvasAssetRegistry, drawVectorPaths } from "../asset-registry.ts";
import { mmToStagePx } from "../coordinates.ts";
import { drawStickerOnContext } from "../draw-primitives.ts";
import type { DecodedImageEntry, DecodedImageSource } from "../image-cache.ts";
import { createOffscreenCanvas, renderProcessedImageCanvas } from "../image-processing.ts";
import {
  drawUnifiedBarcodeInLocalBox,
  drawUnifiedFrameOnContext,
  drawUnifiedShapeOrLineOnContext,
  drawUnifiedSymbolOnContext,
  drawUnifiedTextAtLayoutDpiOnContext,
  projectUnifiedBarcodeToMono,
  resolveEffectiveImageFilter,
} from "../mono-bridge/index.ts";
import { traceTrimShapePath } from "../trim-paths.ts";
import type { UnifiedExportServices } from "./types.ts";

export function drawUnifiedColorBackground(
  ctx: CanvasRenderingContext2D,
  doc: UnifiedDocument,
  bleedMm: BleedEdgesMm,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  bgImageEntry: DecodedImageEntry | undefined,
  options: { readonly applyBicolorToImages: boolean },
): void {
  const bx = -mmToStagePx(bleedMm.left, pxPerMm);
  const by = -mmToStagePx(bleedMm.top, pxPerMm);
  const bw = mmToStagePx(doc.canvas.width_mm + bleedMm.left + bleedMm.right, pxPerMm);
  const bh = mmToStagePx(doc.canvas.height_mm + bleedMm.top + bleedMm.bottom, pxPerMm);

  ctx.save();
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(bx, by, bw, bh);

  const bg = doc.background;
  if (bg.kind === "color") {
    ctx.fillStyle = bg.color;
    ctx.fillRect(bx, by, bw, bh);
  } else if (bg.kind === "pattern") {
    const def = assets.getPattern(bg.pattern_id);
    if (def && def.tile.width > 0 && def.tile.height > 0) {
      const tileWpx = Math.max(4, Math.round(mmToStagePx(def.tileWidthMm * bg.scale, pxPerMm)));
      const tileHpx = Math.max(4, Math.round(tileWpx * (def.tile.height / def.tile.width)));
      const tileCanvas = createOffscreenCanvas(tileWpx, tileHpx);
      const tileCtx = tileCanvas?.getContext("2d");
      if (tileCanvas && tileCtx) {
        tileCtx.scale(tileWpx / def.tile.width, tileHpx / def.tile.height);
        drawVectorPaths(tileCtx, def.paths, {
          primary: bg.primary_color,
          secondary: bg.secondary_color,
        });
        const pattern = ctx.createPattern(tileCanvas, "repeat");
        if (pattern) {
          ctx.beginPath();
          ctx.rect(bx, by, bw, bh);
          ctx.clip();
          ctx.translate(bx + bw / 2, by + bh / 2);
          if (bg.rotation_deg !== 0) {
            ctx.rotate((bg.rotation_deg * Math.PI) / 180);
          }
          const diag = Math.hypot(bw, bh);
          ctx.fillStyle = pattern;
          ctx.fillRect(-diag, -diag, diag * 2, diag * 2);
        }
      }
    }
  } else if (bg.kind === "image" && bgImageEntry) {
    const processed = renderProcessedImageCanvas({
      source: bgImageEntry.source,
      naturalWidth: bgImageEntry.width,
      naturalHeight: bgImageEntry.height,
      cropRect: bg.crop_rect,
      filter: bg.filter,
      targetWidthPx: Math.max(1, Math.round(bw)),
      targetHeightPx: Math.max(1, Math.round(bh)),
      fit: bg.fit,
      applyBicolor: options.applyBicolorToImages,
      bicolorMode: "dither",
    });
    if (processed) {
      ctx.globalAlpha = bg.opacity;
      ctx.drawImage(processed, bx, by, bw, bh);
    }
  }

  ctx.restore();
}

function drawColorImageObject(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedImageObject,
  colorMode: "bicolor_black_red" | "full_color",
  pxPerMm: number,
  entry: DecodedImageEntry | undefined,
  applyPerImageDither: boolean,
): void {
  const wPx = mmToStagePx(obj.width_mm, pxPerMm);
  const hPx = mmToStagePx(obj.height_mm, pxPerMm);
  if (!entry || wPx <= 0 || hPx <= 0) return;

  let effectiveSource: DecodedImageSource = entry.source;
  let naturalWidth = entry.width;
  let naturalHeight = entry.height;
  let cropRect = obj.crop_rect;

  if (obj.transparent_bg) {
    const sx = editorModel.clamp(Number(obj.crop_rect.x) || 0, 0, 0.99) * naturalWidth;
    const sy = editorModel.clamp(Number(obj.crop_rect.y) || 0, 0, 0.99) * naturalHeight;
    const sw = Math.min(
      naturalWidth - sx,
      Math.max(0.01, Number(obj.crop_rect.w) || 1) * naturalWidth,
    );
    const sh = Math.min(
      naturalHeight - sy,
      Math.max(0.01, Number(obj.crop_rect.h) || 1) * naturalHeight,
    );
    const key = obj.asset_id ?? obj.inline_source ?? obj.id;
    const keyed = editorImageKey.getKeyedImageCanvas(entry.source, key, { sx, sy, sw, sh });
    effectiveSource = keyed;
    naturalWidth = keyed.width;
    naturalHeight = keyed.height;
    cropRect = { x: 0, y: 0, w: 1, h: 1 };
  }

  const processed = renderProcessedImageCanvas({
    source: effectiveSource,
    naturalWidth,
    naturalHeight,
    cropRect,
    filter: resolveEffectiveImageFilter(obj.filter, colorMode),
    targetWidthPx: Math.max(1, Math.round(wPx)),
    targetHeightPx: Math.max(1, Math.round(hPx)),
    fit: obj.fit,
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

async function resolveColorBarcodeBitmap(
  obj: UnifiedBarcodeObject,
  boundText: string,
  dpi: number,
  services: UnifiedExportServices,
): Promise<{ image: DecodedImageSource; effectiveScale: number }> {
  if (!boundText.trim()) throw new Error("BARCODE_CONTENT_EMPTY");
  const monoObj = projectUnifiedBarcodeToMono(obj);
  const body = editorBarcode.barcodeApiPayload(monoObj, boundText, {
    dpi,
    barcodeTypes: (services.barcodeTypes ?? []) as MonoBarcodeSpec[],
  });
  let data: Record<string, unknown>;
  if (services.generateBarcode) {
    data = await services.generateBarcode(body as unknown as Record<string, unknown>);
  } else if (services.api) {
    data = await services.api("/api/barcodes", "POST", body);
  } else {
    throw new Error("BARCODE_API_REQUIRED");
  }
  const pngBase64 = typeof data.png_base64 === "string" ? data.png_base64 : "";
  const decodeInline = services.inlineImageLoader ?? editorCanvas.loadImage;
  const image = await decodeInline(`data:image/png;base64,${pngBase64}`);
  return {
    image,
    effectiveScale: Number(data.effective_scale || body.scale || obj.scale || 3),
  };
}

export interface ColorObjectDrawContext {
  readonly colorMode: "bicolor_black_red" | "full_color";
  readonly pxPerMm: number;
  readonly baseDpi: number;
  /** Document layout DPI used for shared glyph measurement before mapping to output pixels. */
  readonly layoutDpi?: number;
  readonly canvasSpec?: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">;
  readonly wPx: number;
  readonly hPx: number;
  readonly assets: CanvasAssetRegistry;
  readonly assetsById: ReadonlyMap<string, DecodedImageEntry>;
  readonly inlineBySource: ReadonlyMap<string, DecodedImageEntry>;
  readonly symbolLib: SymbolLibrary | null;
  readonly simulateBicolor: boolean;
  readonly explicitBicolorMode?: BicolorImageMode;
  readonly row: Record<string, string>;
  readonly sequence: UnifiedDocument["sequence"] | null;
  readonly index: number;
  readonly now: Date;
  readonly draft: boolean;
  readonly services: UnifiedExportServices;
  readonly warnings: string[];
  readonly preloadedBarcodes?: ReadonlyMap<
    string,
    {
      readonly image: DecodedImageSource;
      readonly effectiveScale: number;
      readonly exceedsCanvas?: boolean;
    }
  > | null;
}

export async function drawColorObjectLocal(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedObject,
  ctxArgs: ColorObjectDrawContext,
): Promise<void> {
  const { colorMode, pxPerMm, wPx, hPx } = ctxArgs;
  switch (obj.type) {
    case "text":
    case "datetime": {
      const res = drawUnifiedTextAtLayoutDpiOnContext(
        ctx,
        obj,
        colorMode,
        wPx,
        hPx,
        pxPerMm,
        ctxArgs.layoutDpi ?? ctxArgs.baseDpi,
        {
          row: ctxArgs.row,
          sequence: ctxArgs.sequence,
          index: ctxArgs.index,
          now: ctxArgs.now,
          strict: !ctxArgs.draft,
        },
        { applyClip: true },
      );
      if (res.warning) ctxArgs.warnings.push(res.warning);
      if (!res.fits) {
        if (res.reason) {
          if (!ctxArgs.draft) throw new Error(res.reason);
          ctxArgs.warnings.push(res.reason);
        } else {
          ctxArgs.warnings.push(t("issues.doc.textTruncated"));
        }
      }
      return;
    }
    case "shape":
    case "line": {
      drawUnifiedShapeOrLineOnContext(ctx, obj, colorMode, wPx, hPx, pxPerMm);
      return;
    }
    case "sticker": {
      const v2Sticker: StickerObject = {
        id: obj.id,
        type: "sticker",
        name: obj.name,
        x_mm: obj.x_mm,
        y_mm: obj.y_mm,
        width_mm: obj.width_mm,
        height_mm: obj.height_mm,
        rotation_deg: obj.rotation_deg,
        flip_x: obj.flip_x,
        flip_y: obj.flip_y,
        opacity: colorMode === "bicolor_black_red" ? 1 : obj.opacity,
        visible: obj.visible,
        locked: obj.locked,
        sticker_id: obj.sticker_id,
        palette_overrides: obj.palette_overrides,
      };
      drawStickerOnContext(ctx, v2Sticker, colorMode, pxPerMm, ctxArgs.assets);
      return;
    }
    case "image": {
      const entry = obj.asset_id
        ? ctxArgs.assetsById.get(obj.asset_id)
        : obj.inline_source
          ? ctxArgs.inlineBySource.get(obj.inline_source)
          : undefined;
      drawColorImageObject(
        ctx,
        obj,
        colorMode,
        pxPerMm,
        entry,
        ctxArgs.simulateBicolor &&
          ctxArgs.explicitBicolorMode === undefined &&
          obj.bicolor_mode === "dither",
      );
      return;
    }
    case "barcode": {
      const boundText = resolveUnifiedObjectBoundText(obj, {
        row: ctxArgs.row,
        sequence: ctxArgs.sequence,
        index: ctxArgs.index,
      });
      try {
        const preloaded = ctxArgs.preloadedBarcodes?.get(obj.id);
        const { image, effectiveScale } = preloaded
          ? preloaded
          : await resolveColorBarcodeBitmap(obj, boundText, ctxArgs.baseDpi, ctxArgs.services);
        const imgW = "naturalWidth" in image ? image.naturalWidth || image.width : image.width;
        const imgH = "naturalHeight" in image ? image.naturalHeight || image.height : image.height;
        let renderObj = obj;
        if (preloaded) {
          if (preloaded.exceedsCanvas) {
            throw new Error("条码超出标签，请调小");
          }
        } else if (ctxArgs.canvasSpec) {
          const resolved = resolveEffectiveBarcodeObject(obj, {
            metrics: {
              widthPx: imgW,
              heightPx: imgH,
              effectiveScale,
              headDpi: ctxArgs.baseDpi,
              feedDpi: ctxArgs.baseDpi,
            },
            canvas: ctxArgs.canvasSpec,
            dataContext: {
              row: ctxArgs.row,
              sequence: ctxArgs.sequence,
              index: ctxArgs.index,
            },
            layoutDpi: ctxArgs.baseDpi,
            autoLengthEnabled: false,
          });
          if (resolved.exceedsCanvas) {
            throw new Error("条码超出标签，请调小");
          }
          renderObj = resolved.object;
        }
        const drawW = mmToStagePx(renderObj.width_mm, pxPerMm);
        const drawH = mmToStagePx(renderObj.height_mm, pxPerMm);
        const dx = (wPx - drawW) / 2;
        const dy = (hPx - drawH) / 2;
        ctx.save();
        if (Math.abs(dx) > 1e-4 || Math.abs(dy) > 1e-4) {
          ctx.translate(dx, dy);
        }
        drawUnifiedBarcodeInLocalBox(ctx, renderObj, colorMode, image, drawW, drawH, pxPerMm, {
          effectiveScale,
          feedDpi: ctxArgs.baseDpi,
          headDpi: ctxArgs.baseDpi,
        });
        ctx.restore();
      } catch (error) {
        if (!ctxArgs.draft) throw error;
        ctxArgs.warnings.push(error instanceof Error ? error.message : String(error));
      }
      return;
    }
    case "frame": {
      drawUnifiedFrameOnContext(ctx, obj, colorMode, wPx, hPx, pxPerMm);
      return;
    }
    case "symbol": {
      const drawn = drawUnifiedSymbolOnContext(ctx, obj, colorMode, ctxArgs.symbolLib, wPx, hPx);
      if (!drawn && !ctxArgs.draft) {
        throw new Error(`SYMBOL_NOT_FOUND:${obj.symbol_id}`);
      }
      if (!drawn) {
        ctxArgs.warnings.push(`SYMBOL_NOT_FOUND:${obj.symbol_id}`);
      }
      return;
    }
  }
}
