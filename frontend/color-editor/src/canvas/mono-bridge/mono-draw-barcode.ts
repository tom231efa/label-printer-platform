import { MONO_BLACK, type UnifiedBarcodeObject, type UnifiedColorMode } from "../../model/index.ts";
import { type BarcodeRenderPlacement, editorBarcode } from "../../shared-mono/index.ts";
import type { DecodedImageSource } from "../image-cache.ts";
import { createOffscreenCanvas } from "../image-processing.ts";
import { projectUnifiedBarcodeToMono, resolveEffectiveBarcodeColor } from "./mono-projection.ts";

export interface UnifiedBarcodeDrawOptions {
  readonly effectiveScale?: number;
  readonly feedDpi?: number;
  readonly headDpi?: number;
  readonly isScaledView?: boolean;
  readonly viewScaleX?: number;
  readonly viewScaleY?: number;
}

function sourceDimensions(
  source: DecodedImageSource,
  fallbackW?: number,
  fallbackH?: number,
): { width: number; height: number } {
  if ("naturalWidth" in source) {
    return {
      width: source.naturalWidth || source.width || fallbackW || 1,
      height: source.naturalHeight || source.height || fallbackH || 1,
    };
  }
  return {
    width: source.width || fallbackW || 1,
    height: source.height || fallbackH || 1,
  };
}

function tintBarcodeImage(image: DecodedImageSource, hexColor: string): DecodedImageSource {
  const dims = sourceDimensions(image);
  const off = createOffscreenCanvas(dims.width, dims.height);
  const offCtx = off?.getContext("2d", { willReadFrequently: true });
  if (!off || !offCtx) return image;
  offCtx.drawImage(image, 0, 0, dims.width, dims.height);
  const imgData = offCtx.getImageData(0, 0, dims.width, dims.height);
  const tr = Number.parseInt(hexColor.slice(1, 3), 16);
  const tg = Number.parseInt(hexColor.slice(3, 5), 16);
  const tb = Number.parseInt(hexColor.slice(5, 7), 16);
  const data = imgData.data;
  for (let i = 0; i < data.length; i += 4) {
    const r = data[i] ?? 255;
    const g = data[i + 1] ?? 255;
    const b = data[i + 2] ?? 255;
    if (r < 128 && g < 128 && b < 128) {
      data[i] = tr;
      data[i + 1] = tg;
      data[i + 2] = tb;
    }
  }
  offCtx.putImageData(imgData, 0, 0);
  return off;
}

/** Exact quarter-turn integer-pixel barcode draw matching `web/editor-canvas.js::drawBarcodeImage`. */
export function drawBarcodeBitmapRotated(
  ctx: CanvasRenderingContext2D,
  image: DecodedImageSource,
  q: number,
  left: number,
  top: number,
  spanX: number,
  spanY: number,
): void {
  ctx.imageSmoothingEnabled = false;
  if (q === 0) {
    ctx.drawImage(image, left, top, spanX, spanY);
  } else if (q === 1) {
    ctx.translate(left + spanX, top);
    ctx.rotate(Math.PI / 2);
    ctx.drawImage(image, 0, 0, spanY, spanX);
  } else if (q === 2) {
    ctx.translate(left + spanX, top + spanY);
    ctx.rotate(Math.PI);
    ctx.drawImage(image, 0, 0, spanX, spanY);
  } else {
    ctx.translate(left, top + spanY);
    ctx.rotate(-Math.PI / 2);
    ctx.drawImage(image, 0, 0, spanY, spanX);
  }
}

/**
 * Draws a `UnifiedBarcodeObject` in document device-pixel space via `editorBarcode.barcodeRenderPlacement`.
 * Matches `web/editor-canvas.js` bit-for-bit in monochrome mode and supports custom foreground tinting in full color.
 */
export function drawUnifiedBarcodeInDocumentSpace(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedBarcodeObject,
  colorMode: UnifiedColorMode,
  image: DecodedImageSource,
  options: UnifiedBarcodeDrawOptions = {},
): BarcodeRenderPlacement {
  const feedDpi = options.feedDpi ?? 360;
  const headDpi = options.headDpi ?? 360;
  const dims = sourceDimensions(image);
  const monoObj = projectUnifiedBarcodeToMono(obj);
  const place = editorBarcode.barcodeRenderPlacement(monoObj, dims.width, dims.height, {
    sizeMode: obj.size_mode === "mm" ? "mm" : "px",
    effectiveScale: options.effectiveScale || obj.scale || 3,
    feedDpi,
    headDpi,
  });

  const effectiveColor = resolveEffectiveBarcodeColor(obj.color, colorMode);
  const bitmap = effectiveColor !== MONO_BLACK ? tintBarcodeImage(image, effectiveColor) : image;
  const ratioX = feedDpi / headDpi;

  if (options.isScaledView) {
    const vsx = options.viewScaleX ?? 1;
    const vsy = options.viewScaleY ?? 1;
    if (typeof ctx.setTransform === "function") {
      ctx.setTransform(1, 0, 0, 1, 0, 0);
    } else {
      ctx.scale(1 / (ratioX * vsx), 1 / vsy);
    }
    const clipLeft = Math.floor((place.cxDev - place.boxSpanX / 2) * vsx);
    const clipTop = Math.floor((place.cyDev - place.boxSpanY / 2) * vsy);
    const clipRight = Math.ceil((place.cxDev + place.boxSpanX / 2) * vsx);
    const clipBottom = Math.ceil((place.cyDev + place.boxSpanY / 2) * vsy);
    ctx.beginPath();
    ctx.rect(
      clipLeft,
      clipTop,
      Math.max(0, clipRight - clipLeft),
      Math.max(0, clipBottom - clipTop),
    );
    ctx.clip();
    const left = Math.round(place.leftDev * vsx);
    const top = Math.round(place.topDev * vsy);
    const spanX = Math.max(1, Math.round(place.spanX * vsx));
    const spanY = Math.max(1, Math.round(place.spanY * vsy));
    drawBarcodeBitmapRotated(ctx, bitmap, place.q, left, top, spanX, spanY);
  } else {
    if (ratioX !== 1) ctx.scale(1 / ratioX, 1);
    ctx.beginPath();
    ctx.rect(
      place.cxDev - place.boxSpanX / 2,
      place.cyDev - place.boxSpanY / 2,
      place.boxSpanX,
      place.boxSpanY,
    );
    ctx.clip();
    drawBarcodeBitmapRotated(
      ctx,
      bitmap,
      place.q,
      place.leftDev,
      place.topDev,
      place.spanX,
      place.spanY,
    );
  }

  return place;
}

/**
 * Draws a `UnifiedBarcodeObject` inside a Konva node's local unrotated box `(0..width, 0..height)`,
 * computing exact print-DPI placement via `editorBarcode.barcodeRenderPlacement` and scaling cleanly
 * to stage pixels without smoothing.
 */
export function drawUnifiedBarcodeInLocalBox(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedBarcodeObject,
  colorMode: UnifiedColorMode,
  image: DecodedImageSource,
  width: number,
  height: number,
  pxPerMm: number,
  options: { effectiveScale?: number; feedDpi?: number; headDpi?: number } = {},
): BarcodeRenderPlacement {
  const headDpi = options.headDpi ?? 360;
  const feedDpi = options.feedDpi ?? headDpi;
  const dims = sourceDimensions(image);
  const monoObj = projectUnifiedBarcodeToMono(obj);
  const place = editorBarcode.barcodeRenderPlacement(monoObj, dims.width, dims.height, {
    sizeMode: obj.size_mode === "mm" ? "mm" : "px",
    effectiveScale: options.effectiveScale || obj.scale || 3,
    feedDpi,
    headDpi,
  });

  const effectiveColor = resolveEffectiveBarcodeColor(obj.color, colorMode);
  const bitmap = effectiveColor !== MONO_BLACK ? tintBarcodeImage(image, effectiveColor) : image;

  const printScale = headDpi / 25.4;
  const drawW = (dims.width * place.multiplier * pxPerMm) / printScale;
  const drawH = (dims.height * place.multiplier * pxPerMm) / printScale;
  const left = Math.round((width - drawW) / 2);
  const top = Math.round((height - drawH) / 2);

  ctx.save();
  ctx.beginPath();
  ctx.rect(0, 0, width, height);
  ctx.clip();
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(bitmap, left, top, Math.max(1, Math.round(drawW)), Math.max(1, Math.round(drawH)));
  ctx.restore();
  return place;
}
