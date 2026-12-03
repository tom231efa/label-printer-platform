import type { Area } from "react-easy-crop";
import type { CropRect } from "../../model/index.ts";

export type CropImageSource = Blob | HTMLImageElement | ImageBitmap | HTMLCanvasElement | ImageData;

export type CropImageLoader = (assetId: string, signal?: AbortSignal) => Promise<CropImageSource>;

const MIN_CROP_SPAN = 0.01;

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, v));
}

function round4(v: number): number {
  return Number(v.toFixed(4));
}

/**
 * Converts react-easy-crop's 0..100 percentage Area into a validated normalized CropRect (0..1).
 */
export function areaPercentToCropRect(area: Area): CropRect {
  const x = clamp(area.x / 100, 0, 1 - MIN_CROP_SPAN);
  const y = clamp(area.y / 100, 0, 1 - MIN_CROP_SPAN);
  const w = clamp(area.width / 100, MIN_CROP_SPAN, 1 - x);
  const h = clamp(area.height / 100, MIN_CROP_SPAN, 1 - y);
  return {
    x: round4(x),
    y: round4(y),
    w: round4(w),
    h: round4(h),
  };
}

/**
 * Converts a normalized CropRect (0..1) into react-easy-crop's 0..100 percentage Area.
 */
export function cropRectToAreaPercent(crop: CropRect): Area {
  return {
    x: crop.x * 100,
    y: crop.y * 100,
    width: crop.w * 100,
    height: crop.h * 100,
  };
}

export interface ResolvedImageUrl {
  readonly url: string;
  readonly revoke: () => void;
}

function canvasToResolvedUrl(canvas: HTMLCanvasElement): Promise<ResolvedImageUrl> {
  return new Promise((resolve) => {
    if (typeof canvas.toBlob === "function" && typeof URL.createObjectURL === "function") {
      canvas.toBlob((blob) => {
        if (blob) {
          const url = URL.createObjectURL(blob);
          resolve({ url, revoke: () => URL.revokeObjectURL(url) });
          return;
        }
        resolve({ url: canvas.toDataURL("image/png"), revoke: () => {} });
      }, "image/png");
      return;
    }
    resolve({ url: canvas.toDataURL("image/png"), revoke: () => {} });
  });
}

/**
 * Resolves any supported loaded asset image source into a temporary URL usable by `<Cropper image={...} />`,
 * returning a `revoke()` cleanup callback to prevent ObjectURL leaks.
 */
export async function resolveCropImageUrl(source: CropImageSource): Promise<ResolvedImageUrl> {
  if (typeof Blob !== "undefined" && source instanceof Blob) {
    const url = URL.createObjectURL(source);
    return { url, revoke: () => URL.revokeObjectURL(url) };
  }
  if (typeof HTMLImageElement !== "undefined" && source instanceof HTMLImageElement) {
    return { url: source.currentSrc || source.src, revoke: () => {} };
  }
  if (typeof HTMLCanvasElement !== "undefined" && source instanceof HTMLCanvasElement) {
    return canvasToResolvedUrl(source);
  }
  if (
    typeof source === "object" &&
    source !== null &&
    "data" in source &&
    (source as ImageData).data instanceof Uint8ClampedArray
  ) {
    const data = source as ImageData;
    const canvas = document.createElement("canvas");
    canvas.width = data.width;
    canvas.height = data.height;
    const ctx = canvas.getContext("2d");
    ctx?.putImageData(data, 0, 0);
    return canvasToResolvedUrl(canvas);
  }
  // ImageBitmap fallback
  const bitmap = source as ImageBitmap;
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width || 1;
  canvas.height = bitmap.height || 1;
  const ctx = canvas.getContext("2d");
  ctx?.drawImage(bitmap, 0, 0);
  return canvasToResolvedUrl(canvas);
}
