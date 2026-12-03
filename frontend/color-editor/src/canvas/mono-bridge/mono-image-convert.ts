import {
  createDefaultMonoImageSettings,
  isEffectivelyVisible,
  type MonoImageSettings,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedMonoImageAlgorithm,
} from "../../model/index.ts";
import type { DecodedImageSource } from "../image-cache.ts";
import { createOffscreenCanvas } from "../image-processing.ts";

export interface ResolvedMonoImageSettings {
  readonly algorithm: UnifiedMonoImageAlgorithm;
  readonly threshold: number;
  readonly brightness: number;
  readonly contrast: number;
  readonly gamma: number;
  readonly invert: boolean;
  readonly auto_contrast: boolean;
  readonly sharpen: number;
  readonly adaptive_window: number;
  readonly adaptive_k: number;
}

export const NEUTRAL_MONO_IMAGE_SETTINGS: MonoImageSettings = Object.freeze({
  ...createDefaultMonoImageSettings(),
  algorithm: "threshold",
  threshold: 128,
  brightness: 0,
  contrast: 1,
  gamma: 1,
  invert: false,
  auto_contrast: false,
  sharpen: 0,
  target_width: null,
  target_height: null,
});

const VALID_ALGORITHMS = new Set<UnifiedMonoImageAlgorithm>([
  "threshold",
  "otsu",
  "sauvola",
  "floyd_steinberg",
  "bayer",
]);

const BAYER_4X4: readonly (readonly [number, number, number, number])[] = [
  [0, 8, 2, 10],
  [12, 4, 14, 6],
  [3, 11, 1, 9],
  [15, 7, 13, 5],
];

const MAX_CACHE_ENTRIES_PER_SOURCE = 8;
const MAX_LOCAL_CONVERT_PIXELS = 16_000_000;
const processedImageCache = new WeakMap<object, Map<string, HTMLCanvasElement>>();

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/** Matches Rust `f32::round()` (half away from zero). */
function roundHalfAwayFromZero(value: number): number {
  return value >= 0 ? Math.floor(value + 0.5) : Math.ceil(value - 0.5);
}

/** Normalizes partial monochrome settings into bounded values matching backend `imaging::convert`. */
export function normalizeMonoImageSettingsForConvert(
  settings: Partial<MonoImageSettings> | null | undefined,
): ResolvedMonoImageSettings {
  const defaults = createDefaultMonoImageSettings();
  const rawAlg = settings?.algorithm ?? defaults.algorithm ?? "threshold";
  const algorithm: UnifiedMonoImageAlgorithm = VALID_ALGORITHMS.has(rawAlg) ? rawAlg : "threshold";

  const rawThresh = Number(settings?.threshold ?? defaults.threshold ?? 128);
  const threshold = Number.isFinite(rawThresh) ? Math.round(clampNumber(rawThresh, 0, 255)) : 128;

  const rawBrightness = Number(settings?.brightness ?? defaults.brightness ?? 0);
  const brightness = Number.isFinite(rawBrightness) ? clampNumber(rawBrightness, -1, 1) : 0;

  const rawContrast = Number(settings?.contrast ?? defaults.contrast ?? 1);
  const contrast = Number.isFinite(rawContrast) ? clampNumber(rawContrast, 0.1, 3) : 1;

  const rawGamma = Number(settings?.gamma ?? defaults.gamma ?? 1);
  const gamma = Number.isFinite(rawGamma) ? clampNumber(rawGamma, 0.2, 4) : 1;

  const rawSharpen = Number(settings?.sharpen ?? defaults.sharpen ?? 0);
  const sharpen = Number.isFinite(rawSharpen) ? clampNumber(rawSharpen, 0, 2) : 0;

  const rawWindow = Number(settings?.adaptive_window ?? defaults.adaptive_window ?? 25);
  const clampedWindow = Number.isFinite(rawWindow)
    ? Math.round(clampNumber(rawWindow, 3, 101))
    : 25;
  const adaptive_window =
    clampedWindow % 2 === 1 ? clampedWindow : clampedWindow === 101 ? 101 : clampedWindow + 1;

  const rawK = Number(settings?.adaptive_k ?? defaults.adaptive_k ?? 0.2);
  const adaptive_k = Number.isFinite(rawK) ? clampNumber(rawK, 0, 1) : 0.2;

  return {
    algorithm,
    threshold,
    brightness,
    contrast,
    gamma,
    invert: Boolean(settings?.invert ?? defaults.invert ?? false),
    auto_contrast: Boolean(settings?.auto_contrast ?? defaults.auto_contrast ?? false),
    sharpen,
    adaptive_window,
    adaptive_k,
  };
}

/**
 * Returns true when monochrome settings are strictly neutral (identity on pure 0/255 pixels
 * with midpoint 128 anti-alias sharpening).
 */
export function isNeutralMonoImageSettings(
  settings: Partial<MonoImageSettings> | null | undefined,
): boolean {
  const s = normalizeMonoImageSettingsForConvert(settings);
  return (
    s.algorithm === "threshold" &&
    s.threshold === 128 &&
    s.brightness === 0 &&
    s.contrast === 1 &&
    s.gamma === 1 &&
    s.sharpen === 0 &&
    !s.invert &&
    !s.auto_contrast
  );
}

/** Deterministic cache signature for normalized per-image monochrome conversion parameters. */
export function serializeMonoImageSettingsKey(
  settings: Partial<MonoImageSettings> | null | undefined,
): string {
  const s = normalizeMonoImageSettingsForConvert(settings);
  return [
    s.algorithm,
    s.threshold,
    s.brightness,
    s.contrast,
    s.gamma,
    s.sharpen,
    s.adaptive_window,
    s.adaptive_k,
    s.invert ? 1 : 0,
    s.auto_contrast ? 1 : 0,
  ].join(":");
}

/**
 * Legacy v1 documents baked per-image conversion into `source` while preserving the original
 * image in `source_original`. When such a migrated image still carries `inline_original` distinct
 * from `inline_source` and has `image_settings`, convert from `inline_original` to match legacy
 * single-image preview and avoid double-applying settings (e.g. double inversion).
 */
export function shouldUseInlineOriginalForMonoImage(
  obj: UnifiedImageObject,
  colorMode: UnifiedColorMode,
): boolean {
  return (
    colorMode === "monochrome" &&
    obj.image_settings != null &&
    !obj.asset_id &&
    Boolean(obj.inline_original) &&
    obj.inline_original !== obj.inline_source
  );
}

/** Returns true when a monochrome document contains at least one visible image with independent settings. */
export function hasVisibleImageWithMonoSettings(doc: UnifiedDocument): boolean {
  if (doc.color_mode !== "monochrome") return false;
  return doc.objects.some(
    (obj) => obj.type === "image" && obj.image_settings != null && isEffectivelyVisible(doc, obj),
  );
}

function buildHistogram(pixels: Uint8Array): Uint32Array {
  const counts = new Uint32Array(256);
  for (let i = 0; i < pixels.length; i += 1) {
    const idx = pixels[i] ?? 0;
    counts[idx] = (counts[idx] ?? 0) + 1;
  }
  return counts;
}

function adjustGray(gray: Uint8Array, s: ResolvedMonoImageSettings): void {
  if (!s.auto_contrast && s.brightness === 0 && s.contrast === 1 && s.gamma === 1) {
    return;
  }
  let low = 0;
  let high = 255;
  if (s.auto_contrast) {
    const hist = buildHistogram(gray);
    const clip = Math.trunc(gray.length / 200);
    let cumulative = 0;
    for (let i = 0; i < 256; i += 1) {
      cumulative += hist[i] ?? 0;
      if (cumulative > clip) {
        low = i;
        break;
      }
    }
    cumulative = 0;
    for (let i = 255; i >= 0; i -= 1) {
      cumulative += hist[i] ?? 0;
      if (cumulative > clip) {
        high = i;
        break;
      }
    }
    if (high <= low) {
      low = 0;
      high = 255;
    }
  }

  const lookup = new Uint8Array(256);
  const fLow = Math.fround(low);
  const fSpan = Math.fround(high - low);
  const fContrast = Math.fround(s.contrast);
  const fBrightness = Math.fround(s.brightness);
  const invGamma = Math.fround(1 / Math.fround(s.gamma));

  for (let value = 0; value < 256; value += 1) {
    const normalized = Math.fround(
      clampNumber(Math.fround(Math.fround(value - fLow) / fSpan), 0, 1),
    );
    const adjusted = Math.fround(
      clampNumber(
        Math.fround(Math.fround(Math.fround(normalized - 0.5) * fContrast) + 0.5) + fBrightness,
        0,
        1,
      ),
    );
    const powered = Math.fround(adjusted ** invGamma);
    const scaled = Math.fround(255 * powered);
    lookup[value] = clampNumber(roundHalfAwayFromZero(scaled), 0, 255);
  }

  for (let i = 0; i < gray.length; i += 1) {
    gray[i] = lookup[gray[i] ?? 0] ?? 0;
  }
}

function sharpenGray(gray: Uint8Array, width: number, height: number, amount: number): void {
  const src = new Uint8Array(gray);
  const fAmount = Math.fround(amount);
  const lastX = width - 1;
  const lastY = height - 1;

  const applySample = (orig: number, blurred: number): number => {
    const fOrig = Math.fround(orig);
    const detail = Math.fround(fOrig - Math.fround(blurred / 16));
    const correction =
      Math.abs(detail) < 2 ? 0 : Math.fround(clampNumber(Math.fround(detail * fAmount), -48, 48));
    return clampNumber(roundHalfAwayFromZero(Math.fround(fOrig + correction)), 0, 255);
  };

  for (let y = 0; y < height; y += 1) {
    const topOff = (y > 0 ? y - 1 : 0) * width;
    const midOff = y * width;
    const botOff = (y < lastY ? y + 1 : lastY) * width;

    const sampleBorder = (x: number): number => {
      const xl = x > 0 ? x - 1 : 0;
      const xr = x < lastX ? x + 1 : lastX;
      const blurred =
        (src[topOff + xl] ?? 0) +
        2 * (src[topOff + x] ?? 0) +
        (src[topOff + xr] ?? 0) +
        2 * (src[midOff + xl] ?? 0) +
        4 * (src[midOff + x] ?? 0) +
        2 * (src[midOff + xr] ?? 0) +
        (src[botOff + xl] ?? 0) +
        2 * (src[botOff + x] ?? 0) +
        (src[botOff + xr] ?? 0);
      return applySample(src[midOff + x] ?? 0, blurred);
    };

    gray[midOff] = sampleBorder(0);
    if (width > 1) {
      for (let x = 1; x < lastX; x += 1) {
        const blurred =
          (src[topOff + x - 1] ?? 0) +
          2 * (src[topOff + x] ?? 0) +
          (src[topOff + x + 1] ?? 0) +
          2 * (src[midOff + x - 1] ?? 0) +
          4 * (src[midOff + x] ?? 0) +
          2 * (src[midOff + x + 1] ?? 0) +
          (src[botOff + x - 1] ?? 0) +
          2 * (src[botOff + x] ?? 0) +
          (src[botOff + x + 1] ?? 0);
        gray[midOff + x] = applySample(src[midOff + x] ?? 0, blurred);
      }
      gray[midOff + lastX] = sampleBorder(lastX);
    }
  }
}

function applyThreshold(gray: Uint8Array, thresh: number): void {
  for (let i = 0; i < gray.length; i += 1) {
    gray[i] = (gray[i] ?? 0) < thresh ? 0 : 255;
  }
}

function computeOtsuThreshold(gray: Uint8Array): number {
  const hist = buildHistogram(gray);
  let nonZeroBins = 0;
  let sum = 0;
  for (let i = 0; i < 256; i += 1) {
    const n = hist[i] ?? 0;
    if (n !== 0) nonZeroBins += 1;
    sum += i * n;
  }
  if (nonZeroBins <= 1) return 128;

  const total = gray.length;
  let count = 0;
  let partial = 0;
  let best = -1;
  let value = 128;
  for (let i = 0; i < 255; i += 1) {
    const n = hist[i] ?? 0;
    count += n;
    partial += i * n;
    const other = total - count;
    if (count === 0 || other === 0) continue;
    const delta = partial / count - (sum - partial) / other;
    const variance = count * other * delta * delta;
    if (variance > best) {
      best = variance;
      value = i + 1;
    }
  }
  return value;
}

function applyFloydSteinberg(
  gray: Uint8Array,
  width: number,
  height: number,
  thresh: number,
): void {
  let current = new Float32Array(width + 2);
  let next = new Float32Array(width + 2);
  const w7 = Math.fround(7 / 16);
  const w3 = Math.fround(3 / 16);
  const w5 = Math.fround(5 / 16);
  const w1 = Math.fround(1 / 16);
  const fThresh = Math.fround(thresh);

  for (let y = 0; y < height; y += 1) {
    const direction = y % 2 === 0 ? 1 : -1;
    const rowOff = y * width;
    for (let step = 0; step < width; step += 1) {
      const x = direction === 1 ? step : width - step - 1;
      const idx = x + 1;
      const value = clampNumber(Math.fround((gray[rowOff + x] ?? 0) + (current[idx] ?? 0)), 0, 255);
      const quantized = value >= fThresh ? 255 : 0;
      gray[rowOff + x] = quantized;
      const error = Math.fround(value - quantized);
      const nextRight = idx + direction;
      const nextLeft = idx - direction;
      current[nextRight] = Math.fround((current[nextRight] ?? 0) + Math.fround(error * w7));
      next[nextLeft] = Math.fround((next[nextLeft] ?? 0) + Math.fround(error * w3));
      next[idx] = Math.fround((next[idx] ?? 0) + Math.fround(error * w5));
      next[nextRight] = Math.fround((next[nextRight] ?? 0) + Math.fround(error * w1));
    }
    const swapped = current;
    current = next;
    next = swapped;
    next.fill(0);
  }
}

function applyBayer(gray: Uint8Array, width: number, height: number, thresh: number): void {
  const fThresh = Math.fround(thresh);
  for (let y = 0; y < height; y += 1) {
    const row = BAYER_4X4[y & 3] ?? BAYER_4X4[0];
    const rowOff = y * width;
    for (let x = 0; x < width; x += 1) {
      const m = row?.[x & 3] ?? 0;
      const ordered = Math.fround(Math.fround((m + 0.5) * 255) / 16);
      const cutoff = Math.fround(Math.fround(ordered + fThresh) - 128);
      gray[rowOff + x] = (gray[rowOff + x] ?? 0) >= cutoff ? 255 : 0;
    }
  }
}

function applySauvola(
  gray: Uint8Array,
  width: number,
  height: number,
  windowSize: number,
  adaptiveK: number,
): void {
  const src = new Uint8Array(gray);
  const radius = Math.trunc(windowSize / 2);
  const k = Math.fround(adaptiveK);
  const sums = new Float64Array(width);
  const squares = new Float64Array(width);
  const prefix = new Float64Array(width + 1);
  const squaredPrefix = new Float64Array(width + 1);

  for (let y = 0; y < height; y += 1) {
    const start = y === 0 ? 0 : Math.min(height, y + radius);
    const end = Math.min(height, y + radius + 1);
    for (let row = start; row < end; row += 1) {
      const rowOff = row * width;
      for (let x = 0; x < width; x += 1) {
        const v = src[rowOff + x] ?? 0;
        sums[x] = (sums[x] ?? 0) + v;
        squares[x] = (squares[x] ?? 0) + v * v;
      }
    }
    if (y > radius) {
      const oldOff = (y - radius - 1) * width;
      for (let x = 0; x < width; x += 1) {
        const v = src[oldOff + x] ?? 0;
        sums[x] = (sums[x] ?? 0) - v;
        squares[x] = (squares[x] ?? 0) - v * v;
      }
    }
    prefix[0] = 0;
    squaredPrefix[0] = 0;
    for (let x = 0; x < width; x += 1) {
      prefix[x + 1] = (prefix[x] ?? 0) + (sums[x] ?? 0);
      squaredPrefix[x + 1] = (squaredPrefix[x] ?? 0) + (squares[x] ?? 0);
    }

    const topRow = y > radius ? y - radius : 0;
    const rows = Math.min(height, y + radius + 1) - topRow;
    const curOff = y * width;
    for (let x = 0; x < width; x += 1) {
      const left = x > radius ? x - radius : 0;
      const right = Math.min(width, x + radius + 1);
      const count = (right - left) * rows;
      const mean = ((prefix[right] ?? 0) - (prefix[left] ?? 0)) / count;
      const variance = Math.max(
        0,
        ((squaredPrefix[right] ?? 0) - (squaredPrefix[left] ?? 0)) / count - mean * mean,
      );
      const local = clampNumber(mean * (1 + k * (Math.sqrt(variance) / 128 - 1)), 1, 254.999);
      gray[curOff + x] = (src[curOff + x] ?? 0) < local ? 0 : 255;
    }
  }
}

/**
 * Converts RGBA pixel data into a 1-bit grayscale buffer (`0` or `255` per pixel),
 * matching backend `src/imaging.rs::convert` across all 5 algorithms and tone adjustments.
 */
export function convertRgbaToMonochromeGray(
  rgba: Uint8ClampedArray,
  width: number,
  height: number,
  settings: Partial<MonoImageSettings> | null | undefined,
): Uint8Array {
  const w = Math.max(1, Math.trunc(width));
  const h = Math.max(1, Math.trunc(height));
  const total = w * h;
  const s = normalizeMonoImageSettingsForConvert(settings);
  const gray = new Uint8Array(total);

  for (let p = 0, off = 0; p < total; p += 1, off += 4) {
    const r = rgba[off] ?? 255;
    const g = rgba[off + 1] ?? 255;
    const b = rgba[off + 2] ?? 255;
    const a = rgba[off + 3] ?? 255;
    const luma = Math.trunc((r * 2126 + g * 7152 + b * 722 + 5000) / 10000);
    gray[p] = a === 255 ? luma : Math.trunc((luma * a + 255 * (255 - a) + 127) / 255);
  }

  adjustGray(gray, s);
  if (s.sharpen > 0) {
    sharpenGray(gray, w, h, s.sharpen);
  }

  switch (s.algorithm) {
    case "threshold":
      applyThreshold(gray, s.threshold);
      break;
    case "otsu":
      applyThreshold(gray, computeOtsuThreshold(gray));
      break;
    case "sauvola":
      applySauvola(gray, w, h, s.adaptive_window, s.adaptive_k);
      break;
    case "floyd_steinberg":
      applyFloydSteinberg(gray, w, h, s.threshold);
      break;
    case "bayer":
      applyBayer(gray, w, h, s.threshold);
      break;
  }

  if (s.invert) {
    for (let i = 0; i < total; i += 1) {
      gray[i] = 255 - (gray[i] ?? 0);
    }
  }

  return gray;
}

/** Converts RGBA pixels to opaque 1-bit RGBA (`#000000` or `#FFFFFF`). */
export function applyMonochromeSettingsToRgba(
  rgba: Uint8ClampedArray,
  width: number,
  height: number,
  settings: Partial<MonoImageSettings> | null | undefined,
): Uint8ClampedArray {
  const gray = convertRgbaToMonochromeGray(rgba, width, height, settings);
  const out = new Uint8ClampedArray(gray.length * 4);
  for (let i = 0, off = 0; i < gray.length; i += 1, off += 4) {
    const v = gray[i] ?? 255;
    out[off] = v;
    out[off + 1] = v;
    out[off + 2] = v;
    out[off + 3] = 255;
  }
  return out;
}

/**
 * Returns a cached offscreen canvas containing `source` converted at native pixel dimensions
 * using `settings`. Matches legacy single-image monochrome conversion (`target_width: null`).
 */
export function getMonochromeProcessedImageCanvas(
  source: DecodedImageSource,
  sourceKey: string,
  settings: Partial<MonoImageSettings>,
  dims: { readonly width: number; readonly height: number },
): HTMLCanvasElement | null {
  const width = Math.max(1, Math.round(dims.width));
  const height = Math.max(1, Math.round(dims.height));
  if (width * height > MAX_LOCAL_CONVERT_PIXELS) return null;

  const settingsKey = serializeMonoImageSettingsKey(settings);
  const entryKey = `${sourceKey}|${String(width)}x${String(height)}|${settingsKey}`;
  const sourceObj = source as unknown as object;
  let perSource = processedImageCache.get(sourceObj);
  if (perSource) {
    const hit = perSource.get(entryKey);
    if (hit) {
      perSource.delete(entryKey);
      perSource.set(entryKey, hit);
      return hit;
    }
  }

  const canvas = createOffscreenCanvas(width, height);
  const ctx = canvas?.getContext("2d", { willReadFrequently: true });
  if (
    !canvas ||
    !ctx ||
    typeof ctx.getImageData !== "function" ||
    typeof ctx.putImageData !== "function"
  ) {
    return null;
  }

  ctx.clearRect(0, 0, width, height);
  ctx.drawImage(source, 0, 0, width, height);
  const imgData = ctx.getImageData(0, 0, width, height);
  if (!imgData?.data || imgData.data.length !== width * height * 4) {
    return null;
  }
  const converted = applyMonochromeSettingsToRgba(imgData.data, width, height, settings);
  imgData.data.set(converted);
  ctx.putImageData(imgData, 0, 0);

  if (!perSource) {
    perSource = new Map<string, HTMLCanvasElement>();
    processedImageCache.set(sourceObj, perSource);
  }
  perSource.set(entryKey, canvas);
  if (perSource.size > MAX_CACHE_ENTRIES_PER_SOURCE) {
    const oldest = perSource.keys().next().value;
    if (oldest !== undefined) perSource.delete(oldest);
  }
  return canvas;
}

/**
 * Composites a final 1-bit monochrome canvas when a document has BOTH non-neutral document-level
 * `doc.image_settings` and at least one visible image with independent `object.image_settings`:
 * - Non-override regions (`overrideMask === 0`) are binarized from `baseCanvas` using `docSettings`;
 * - Override regions (`overrideMask === 1`) keep their per-image binarized pixels from `fullCanvas`
 *   (sharpened at midpoint 128 without being re-inverted or distorted by `docSettings`).
 */
export function compositeLayeredMonochromeCanvas(
  baseCanvas: HTMLCanvasElement,
  fullCanvas: HTMLCanvasElement,
  overrideMask: Uint8Array,
  docSettings: Partial<MonoImageSettings>,
  piece?: {
    readonly x: number;
    readonly y: number;
    readonly width: number;
    readonly height: number;
  },
): HTMLCanvasElement {
  const fullW = fullCanvas.width;
  const fullH = fullCanvas.height;
  const px = piece ? piece.x : 0;
  const py = piece ? piece.y : 0;
  const outW = piece ? piece.width : fullW;
  const outH = piece ? piece.height : fullH;
  const copyW = Math.min(outW, Math.max(0, fullW - px));
  const copyH = Math.min(outH, Math.max(0, fullH - py));

  const out = createOffscreenCanvas(outW, outH);
  const outCtx = out?.getContext("2d", { willReadFrequently: true });
  if (!out || !outCtx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }

  outCtx.fillStyle = "#fff";
  outCtx.fillRect(0, 0, outW, outH);
  if (copyW <= 0 || copyH <= 0) {
    return out;
  }

  const basePiece = createOffscreenCanvas(outW, outH);
  const fullPiece = createOffscreenCanvas(outW, outH);
  const baseCtx = basePiece?.getContext("2d", { willReadFrequently: true });
  const fullCtx = fullPiece?.getContext("2d", { willReadFrequently: true });
  if (!basePiece || !fullPiece || !baseCtx || !fullCtx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }

  baseCtx.fillStyle = "#fff";
  baseCtx.fillRect(0, 0, outW, outH);
  baseCtx.imageSmoothingEnabled = false;
  baseCtx.drawImage(baseCanvas, px, py, copyW, copyH, 0, 0, copyW, copyH);

  fullCtx.fillStyle = "#fff";
  fullCtx.fillRect(0, 0, outW, outH);
  fullCtx.imageSmoothingEnabled = false;
  fullCtx.drawImage(fullCanvas, px, py, copyW, copyH, 0, 0, copyW, copyH);

  const baseData = baseCtx.getImageData(0, 0, outW, outH).data;
  const fullData = fullCtx.getImageData(0, 0, outW, outH).data;

  const docGray = convertRgbaToMonochromeGray(baseData, outW, outH, docSettings);
  const overrideGray = convertRgbaToMonochromeGray(
    fullData,
    outW,
    outH,
    NEUTRAL_MONO_IMAGE_SETTINGS,
  );

  const merged = outCtx.createImageData(outW, outH);
  for (let y = 0; y < outH; y += 1) {
    const srcY = py + y;
    const inY = srcY >= 0 && srcY < fullH && y < copyH;
    for (let x = 0; x < outW; x += 1) {
      const srcX = px + x;
      const inBounds = inY && srcX >= 0 && srcX < fullW && x < copyW;
      const dstIdx = y * outW + x;
      const isOverride = inBounds && (overrideMask[srcY * fullW + srcX] ?? 0) === 1;
      const v = isOverride ? (overrideGray[dstIdx] ?? 255) : (docGray[dstIdx] ?? 255);
      const off = dstIdx * 4;
      merged.data[off] = v;
      merged.data[off + 1] = v;
      merged.data[off + 2] = v;
      merged.data[off + 3] = 255;
    }
  }

  outCtx.putImageData(merged, 0, 0);
  return out;
}
