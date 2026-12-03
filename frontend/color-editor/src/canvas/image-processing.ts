import {
  applyImageFilter,
  type BicolorImageMode,
  type CropRect,
  type ImageFilterSpec,
  type ImageFitMode,
  isIdentityFilter,
  separateBicolorImage,
} from "../model/index.ts";
import { applyCanvasFontLocale } from "../store/canvas-locale.ts";
import type { DecodedImageSource } from "./image-cache.ts";

export interface ImageDrawMapping {
  readonly sx: number;
  readonly sy: number;
  readonly sw: number;
  readonly sh: number;
  readonly dx: number;
  readonly dy: number;
  readonly dw: number;
  readonly dh: number;
}

export function computeCroppedSourceRect(
  naturalWidth: number,
  naturalHeight: number,
  crop: CropRect,
): { sx: number; sy: number; sw: number; sh: number } {
  const nw = Math.max(1, naturalWidth);
  const nh = Math.max(1, naturalHeight);
  const sx = Math.max(0, Math.min(nw - 1, crop.x * nw));
  const sy = Math.max(0, Math.min(nh - 1, crop.y * nh));
  const sw = Math.max(1, Math.min(nw - sx, crop.w * nw));
  const sh = Math.max(1, Math.min(nh - sy, crop.h * nh));
  return { sx, sy, sw, sh };
}

export function computeImageFitDrawMapping(
  naturalWidth: number,
  naturalHeight: number,
  crop: CropRect,
  targetWidth: number,
  targetHeight: number,
  fit: ImageFitMode,
): ImageDrawMapping {
  const base = computeCroppedSourceRect(naturalWidth, naturalHeight, crop);
  const tw = Math.max(1, targetWidth);
  const th = Math.max(1, targetHeight);

  if (fit === "stretch") {
    return { ...base, dx: 0, dy: 0, dw: tw, dh: th };
  }

  const srcAspect = base.sw / base.sh;
  const dstAspect = tw / th;

  if (fit === "cover") {
    if (srcAspect > dstAspect) {
      const nextSw = base.sh * dstAspect;
      return {
        sx: base.sx + (base.sw - nextSw) / 2,
        sy: base.sy,
        sw: nextSw,
        sh: base.sh,
        dx: 0,
        dy: 0,
        dw: tw,
        dh: th,
      };
    }
    const nextSh = base.sw / dstAspect;
    return {
      sx: base.sx,
      sy: base.sy + (base.sh - nextSh) / 2,
      sw: base.sw,
      sh: nextSh,
      dx: 0,
      dy: 0,
      dw: tw,
      dh: th,
    };
  }

  // contain
  if (srcAspect > dstAspect) {
    const dh = tw / srcAspect;
    return { ...base, dx: 0, dy: (th - dh) / 2, dw: tw, dh };
  }
  const dw = th * srcAspect;
  return { ...base, dx: (tw - dw) / 2, dy: 0, dw, dh: th };
}

export function createOffscreenCanvas(width: number, height: number): HTMLCanvasElement | null {
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  applyCanvasFontLocale(canvas);
  canvas.width = Math.max(1, Math.round(width));
  canvas.height = Math.max(1, Math.round(height));
  return canvas;
}

export function renderProcessedImageCanvas(params: {
  source: DecodedImageSource;
  naturalWidth: number;
  naturalHeight: number;
  cropRect: CropRect;
  filter: ImageFilterSpec;
  targetWidthPx: number;
  targetHeightPx: number;
  fit?: ImageFitMode;
  applyBicolor?: boolean;
  bicolorMode?: BicolorImageMode;
}): HTMLCanvasElement | null {
  const width = Math.max(1, Math.round(params.targetWidthPx));
  const height = Math.max(1, Math.round(params.targetHeightPx));
  const canvas = createOffscreenCanvas(width, height);
  if (!canvas) return null;

  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) return null;

  const mapping = computeImageFitDrawMapping(
    params.naturalWidth,
    params.naturalHeight,
    params.cropRect,
    width,
    height,
    params.fit ?? "stretch",
  );

  ctx.clearRect(0, 0, width, height);
  ctx.imageSmoothingEnabled = true;
  ctx.drawImage(
    params.source,
    mapping.sx,
    mapping.sy,
    mapping.sw,
    mapping.sh,
    mapping.dx,
    mapping.dy,
    mapping.dw,
    mapping.dh,
  );

  const needsFilter = !isIdentityFilter(params.filter);
  const needsBicolor = params.applyBicolor === true;

  if (needsFilter || needsBicolor) {
    const imgData = ctx.getImageData(0, 0, width, height);
    let pixels: Uint8ClampedArray = imgData.data;
    if (needsFilter) {
      pixels = applyImageFilter(pixels, params.filter);
    }
    if (needsBicolor) {
      const separated = separateBicolorImage(
        pixels,
        width,
        height,
        params.bicolorMode ?? "threshold",
      );
      pixels = separated.rgba;
    }
    imgData.data.set(pixels);
    ctx.putImageData(imgData, 0, 0);
  }

  return canvas;
}

export function applyBicolorSimulationToCanvas(
  canvas: HTMLCanvasElement,
  mode: BicolorImageMode = "threshold",
): HTMLCanvasElement {
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx || canvas.width <= 0 || canvas.height <= 0) {
    return canvas;
  }
  const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
  const separated = separateBicolorImage(imgData.data, canvas.width, canvas.height, mode);
  imgData.data.set(separated.rgba);
  ctx.putImageData(imgData, 0, 0);
  return canvas;
}
