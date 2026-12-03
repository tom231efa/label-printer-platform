import { resolveSymbolInkColor, resolveUnifiedSymbolGraphic } from "../../assets/symbol-vector.ts";
import {
  isIdentityFilter,
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedPageFrameSpec,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
} from "../../model/index.ts";
import {
  editorFrames,
  editorImageKey,
  editorModel,
  editorSymbols,
  type SymbolLayer,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { type CanvasAssetRegistry, drawVectorPaths } from "../asset-registry.ts";
import { type DrawFrameOptions, drawFrameOnContext } from "../draw-primitives.ts";
import type { DecodedImageSource } from "../image-cache.ts";
import { createOffscreenCanvas, renderProcessedImageCanvas } from "../image-processing.ts";
import { traceTrimShapePath } from "../trim-paths.ts";
import {
  getMonochromeProcessedImageCanvas,
  serializeMonoImageSettingsKey,
} from "./mono-image-convert.ts";
import {
  projectUnifiedFrameToMono,
  resolveColorForRender,
  resolveEffectiveImageFilter,
  resolveEffectiveStickerPalette,
} from "./mono-projection.ts";

export interface UnifiedImageDrawOptions {
  readonly sourceWidth?: number;
  readonly sourceHeight?: number;
  readonly bicolorSimulation?: boolean;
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

/**
 * Draws an object-level decorative `frame` using `shared-mono`'s `editorFrames.drawFrameObject`
 * (or colored `editorFrames.framePaths` in bicolor/full-color modes when color != black).
 */
export function drawUnifiedFrameOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedFrameObject,
  colorMode: UnifiedColorMode,
  width: number,
  height: number,
  scale: number,
): void {
  const effectiveColor =
    colorMode === "monochrome"
      ? MONO_BLACK
      : resolveColorForRender(obj.color, colorMode, { allowWhite: true });

  if (colorMode === "monochrome" || effectiveColor === MONO_BLACK) {
    const monoFrame = projectUnifiedFrameToMono(obj);
    editorFrames.drawFrameObject(ctx, monoFrame, width, height, scale);
    return;
  }

  const strokeMm = Number(obj.stroke_mm ?? editorFrames.DEFAULT_FRAME_STROKE_MM);
  const cornerMm = Number(obj.corner_mm ?? editorFrames.frameStyle(obj.frame_id)?.corner_mm ?? 2);
  let W = width;
  let H = height;
  let unit = scale;
  ctx.save();
  const m = typeof ctx.getTransform === "function" ? ctx.getTransform() : null;
  if (m) {
    const kx = Math.hypot(m.a, m.b);
    const ky = Math.hypot(m.c, m.d);
    const eps = 1e-6;
    const axis = Math.abs(m.b) < eps * kx && Math.abs(m.c) < eps * ky;
    const quarter = Math.abs(m.a) < eps * kx && Math.abs(m.d) < eps * ky;
    if ((axis || quarter) && Math.abs(kx - ky) < 0.01 * kx && kx > 0 && ky > 0) {
      const xs = [m.e, m.e + m.a * width + m.c * height];
      const ys = [m.f, m.f + m.b * width + m.d * height];
      const x0 = Math.ceil(Math.min(...xs) - eps);
      const x1 = Math.floor(Math.max(...xs) + eps);
      const y0 = Math.ceil(Math.min(...ys) - eps);
      const y1 = Math.floor(Math.max(...ys) + eps);
      if (x1 > x0 && y1 > y0) {
        W = axis ? x1 - x0 : y1 - y0;
        H = axis ? y1 - y0 : x1 - x0;
        ctx.setTransform(
          m.a / kx,
          m.b / kx,
          m.c / ky,
          m.d / ky,
          m.e <= Math.min(...xs) + eps ? x0 : x1,
          m.f <= Math.min(...ys) + eps ? y0 : y1,
        );
        unit = kx * scale;
      }
    }
  }
  const s = Math.max(1, Math.round(strokeMm * unit));
  const c = Math.max(s, Math.round(cornerMm * unit));
  ctx.fillStyle = effectiveColor;
  if (typeof Path2D !== "undefined") {
    for (const d of editorFrames.framePaths(obj.frame_id, W, H, s, c)) {
      ctx.fill(new Path2D(d));
    }
  }
  ctx.restore();
}

/**
 * Draws a monochrome or tinted 48x48 `symbol` using the shared symbol vector resolver
 * and `shared-mono`'s `editorSymbols.drawSymbolLayers`.
 */
export function drawUnifiedSymbolOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedSymbolObject,
  colorMode: UnifiedColorMode,
  symbolLibrary: SymbolLibrary | null | undefined,
  width: number,
  height: number,
): boolean {
  const graphic = resolveUnifiedSymbolGraphic(obj, colorMode, symbolLibrary);
  if (!graphic) return false;
  return drawUnifiedSymbolLayersOnContext(
    ctx,
    graphic.rawLayers as SymbolLayer[],
    graphic.color,
    colorMode,
    width,
    height,
  );
}

/** Draws compiled `SymbolLayer[]` directly in monochrome/black or offscreen-tinted for color/bicolor. */
export function drawUnifiedSymbolLayersOnContext(
  ctx: CanvasRenderingContext2D,
  layers: SymbolLayer[],
  color: string,
  colorMode: UnifiedColorMode,
  width: number,
  height: number,
): boolean {
  const effectiveColor = resolveSymbolInkColor(color, colorMode);

  if (colorMode === "monochrome" || effectiveColor === MONO_BLACK) {
    editorSymbols.drawSymbolLayers(ctx, layers, width, height);
    return true;
  }

  const m = typeof ctx.getTransform === "function" ? ctx.getTransform() : null;
  const zoomScale = m ? Math.max(1, Math.min(4, Math.hypot(m.a, m.b))) : 1;
  const offW = Math.max(1, Math.ceil(width * zoomScale));
  const offH = Math.max(1, Math.ceil(height * zoomScale));
  const off = createOffscreenCanvas(offW, offH);
  const offCtx = off?.getContext("2d");
  if (!off || !offCtx) {
    editorSymbols.drawSymbolLayers(ctx, layers, width, height);
    return true;
  }

  offCtx.save();
  offCtx.scale(offW / Math.max(1e-4, width), offH / Math.max(1e-4, height));
  editorSymbols.drawSymbolLayers(offCtx, layers, width, height);
  offCtx.restore();
  offCtx.save();
  offCtx.globalCompositeOperation = "source-in";
  offCtx.fillStyle = effectiveColor;
  offCtx.fillRect(0, 0, offW, offH);
  offCtx.restore();

  ctx.drawImage(off, 0, 0, width, height);
  return true;
}

/**
 * Draws a `UnifiedImageObject` onto `ctx`:
 * - In monochrome (or without color filters / bicolor separation), executes the exact `drawPicture`
 *   crop/fit/key math + `editorImageKey.getKeyedImageCanvas` directly for 0-pixel parity;
 * - Applies 8-shape `trim_shape` masks, border-connected background keying, 6 color filters
 *   (full_color only), and bicolor simulation (bicolor_black_red only).
 */
export function drawUnifiedImageOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedImageObject,
  colorMode: UnifiedColorMode,
  source: DecodedImageSource,
  sourceKey: string,
  width: number,
  height: number,
  options: UnifiedImageDrawOptions = {},
): void {
  const dims = sourceDimensions(source, options.sourceWidth, options.sourceHeight);
  const effectiveFilter = resolveEffectiveImageFilter(obj.filter, colorMode);
  const needsFilter = !isIdentityFilter(effectiveFilter);
  const needsBicolor = colorMode === "bicolor_black_red" && options.bicolorSimulation === true;
  const needsTrimClip = obj.trim_shape !== "rectangle";
  const perImageMonoSettings =
    colorMode === "monochrome" && obj.image_settings != null ? obj.image_settings : null;

  let monoRenderSource: DecodedImageSource = source;
  let monoRenderSourceKey = sourceKey;
  if (perImageMonoSettings) {
    const converted = getMonochromeProcessedImageCanvas(
      source,
      sourceKey,
      perImageMonoSettings,
      dims,
    );
    if (converted) {
      monoRenderSource = converted;
      monoRenderSourceKey = `${sourceKey}|mono:${serializeMonoImageSettingsKey(perImageMonoSettings)}`;
    }
  }

  const drawDirectMono = (): void => {
    let sx = editorModel.clamp(Number(obj.crop_rect.x) || 0, 0, 0.99) * dims.width;
    let sy = editorModel.clamp(Number(obj.crop_rect.y) || 0, 0, 0.99) * dims.height;
    let sw = Math.min(dims.width - sx, Math.max(0.01, Number(obj.crop_rect.w) || 1) * dims.width);
    let sh = Math.min(dims.height - sy, Math.max(0.01, Number(obj.crop_rect.h) || 1) * dims.height);
    let dx = 0;
    let dy = 0;
    let dw = width;
    let dh = height;

    if (obj.fit === "cover") {
      if (sw / sh > width / height) {
        const next = (sh * width) / height;
        sx += (sw - next) / 2;
        sw = next;
      } else {
        const next = (sw * height) / width;
        sy += (sh - next) / 2;
        sh = next;
      }
    } else if (obj.fit !== "stretch") {
      const ratio = Math.min(width / sw, height / sh);
      dw = sw * ratio;
      dh = sh * ratio;
      dx = (width - dw) / 2;
      dy = (height - dh) / 2;
    }

    ctx.imageSmoothingEnabled = true;
    if (obj.transparent_bg) {
      const keyed = editorImageKey.getKeyedImageCanvas(monoRenderSource, monoRenderSourceKey, {
        sx,
        sy,
        sw,
        sh,
      });
      ctx.drawImage(keyed, 0, 0, keyed.width, keyed.height, dx, dy, dw, dh);
    } else {
      ctx.drawImage(monoRenderSource, sx, sy, sw, sh, dx, dy, dw, dh);
    }
  };

  if (!needsFilter && !needsBicolor) {
    if (!needsTrimClip) {
      drawDirectMono();
      return;
    }
    ctx.save();
    traceTrimShapePath(ctx, obj.trim_shape, width, height);
    ctx.clip();
    drawDirectMono();
    ctx.restore();
    return;
  }

  let effectiveSource: DecodedImageSource = source;
  let effectiveNaturalW = dims.width;
  let effectiveNaturalH = dims.height;
  let effectiveCrop = obj.crop_rect;

  if (obj.transparent_bg) {
    const sx = editorModel.clamp(Number(obj.crop_rect.x) || 0, 0, 0.99) * dims.width;
    const sy = editorModel.clamp(Number(obj.crop_rect.y) || 0, 0, 0.99) * dims.height;
    const sw = Math.min(dims.width - sx, Math.max(0.01, Number(obj.crop_rect.w) || 1) * dims.width);
    const sh = Math.min(
      dims.height - sy,
      Math.max(0.01, Number(obj.crop_rect.h) || 1) * dims.height,
    );
    const keyed = editorImageKey.getKeyedImageCanvas(source, sourceKey, { sx, sy, sw, sh });
    effectiveSource = keyed;
    effectiveNaturalW = keyed.width;
    effectiveNaturalH = keyed.height;
    effectiveCrop = { x: 0, y: 0, w: 1, h: 1 };
  }

  const processed = renderProcessedImageCanvas({
    source: effectiveSource,
    naturalWidth: effectiveNaturalW,
    naturalHeight: effectiveNaturalH,
    cropRect: effectiveCrop,
    filter: effectiveFilter,
    targetWidthPx: Math.max(1, Math.round(width)),
    targetHeightPx: Math.max(1, Math.round(height)),
    fit: obj.fit,
    applyBicolor: needsBicolor,
    bicolorMode: obj.bicolor_mode,
  });
  if (!processed) return;

  ctx.save();
  if (needsTrimClip) {
    traceTrimShapePath(ctx, obj.trim_shape, width, height);
    ctx.clip();
  }
  ctx.drawImage(processed, 0, 0, width, height);
  ctx.restore();
}

/**
 * Draws a document-level `page_frame` onto `ctx` with primary/secondary colors normalized
 * for `colorMode`. Shared identically between interactive stage canvas and offline export pipelines.
 */
export function drawUnifiedPageFrameOnContext(
  ctx: CanvasRenderingContext2D,
  pageFrame: UnifiedPageFrameSpec,
  colorMode: UnifiedColorMode,
  canvasWidthMm: number,
  canvasHeightMm: number,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  options?: DrawFrameOptions,
): void {
  const effectiveFrame: UnifiedPageFrameSpec = {
    ...pageFrame,
    primary_color: resolveColorForRender(pageFrame.primary_color, colorMode, {
      allowWhite: colorMode !== "monochrome",
    }),
    secondary_color: resolveColorForRender(pageFrame.secondary_color, colorMode),
  };
  drawFrameOnContext(ctx, effectiveFrame, canvasWidthMm, canvasHeightMm, pxPerMm, assets, options);
}

/**
 * Draws a unified `sticker` object (including monochrome-downgraded stickers) in local box
 * coordinates (`0..width`, `0..height`) using mode-normalized palette overrides.
 * Returns `false` if the sticker definition is missing.
 */
export function drawUnifiedStickerOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedStickerObject,
  colorMode: UnifiedColorMode,
  width: number,
  height: number,
  assets: CanvasAssetRegistry,
): boolean {
  const def = assets.getSticker(obj.sticker_id);
  if (!def || def.box.width <= 0 || def.box.height <= 0 || width <= 0 || height <= 0) {
    return false;
  }
  const palette = resolveEffectiveStickerPalette(def, colorMode, obj.palette_overrides);
  ctx.save();
  ctx.scale(width / def.box.width, height / def.box.height);
  drawVectorPaths(ctx, def.paths, palette);
  ctx.restore();
  return true;
}
