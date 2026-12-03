import type { FilterPreset, ImageFilterSpec } from "./schema.ts";

export const FILTER_ADJUSTMENT_MIN = -100;
export const FILTER_ADJUSTMENT_MAX = 100;

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function clampByte(value: number): number {
  if (value <= 0) return 0;
  if (value >= 255) return 255;
  return Math.round(value);
}

export function isIdentityFilter(filter: ImageFilterSpec): boolean {
  return (
    filter.preset === "none" &&
    filter.brightness === 0 &&
    filter.contrast === 0 &&
    filter.saturation === 0
  );
}

export function clampImageFilter(filter: ImageFilterSpec): ImageFilterSpec {
  return {
    preset: filter.preset,
    brightness: clampNumber(filter.brightness, FILTER_ADJUSTMENT_MIN, FILTER_ADJUSTMENT_MAX),
    contrast: clampNumber(filter.contrast, FILTER_ADJUSTMENT_MIN, FILTER_ADJUSTMENT_MAX),
    saturation: clampNumber(filter.saturation, FILTER_ADJUSTMENT_MIN, FILTER_ADJUSTMENT_MAX),
  };
}

function applyPresetToRgb(
  preset: FilterPreset,
  r: number,
  g: number,
  b: number,
): [number, number, number] {
  switch (preset) {
    case "none":
      return [r, g, b];
    case "mono": {
      const y = 0.299 * r + 0.587 * g + 0.114 * b;
      return [y, y, y];
    }
    case "fade": {
      const y = 0.299 * r + 0.587 * g + 0.114 * b;
      const dR = r + (y - r) * 0.25;
      const dG = g + (y - g) * 0.25;
      const dB = b + (y - b) * 0.25;
      return [dR * 0.85 + 30, dG * 0.85 + 24, dB * 0.85 + 20];
    }
    case "vivid": {
      const cR = (r - 128) * 1.12 + 128;
      const cG = (g - 128) * 1.12 + 128;
      const cB = (b - 128) * 1.12 + 128;
      const y = 0.299 * cR + 0.587 * cG + 0.114 * cB;
      return [y + (cR - y) * 1.3, y + (cG - y) * 1.3, y + (cB - y) * 1.3];
    }
    case "warm_red":
      return [r * 1.15 + 10, g * 0.98, b * 0.85];
    case "cool_blue":
      return [r * 0.85, g * 0.98, b * 1.15 + 10];
  }
}

/**
 * Pure RGBA pixel filter kernel for a single pixel. Alpha is preserved unchanged.
 * Order of operations:
 * 1. Preset transform (`none | mono | fade | vivid | warm_red | cool_blue`)
 * 2. Brightness offset (`delta = (brightness / 100) * 128`)
 * 3. Contrast scale around midpoint 128
 * 4. Saturation mix relative to BT.601 luminance
 * 5. Round & clamp each RGB channel to [0, 255]
 */
export function filterPixelRgba(
  r: number,
  g: number,
  b: number,
  a: number,
  filter: ImageFilterSpec,
): [number, number, number, number] {
  const safe = clampImageFilter(filter);
  if (isIdentityFilter(safe)) {
    return [clampByte(r), clampByte(g), clampByte(b), clampByte(a)];
  }

  let [cr, cg, cb] = applyPresetToRgb(safe.preset, r, g, b);

  if (safe.brightness !== 0) {
    const delta = (safe.brightness / 100) * 128;
    cr += delta;
    cg += delta;
    cb += delta;
  }

  if (safe.contrast !== 0) {
    const factor =
      safe.contrast >= 0 ? 1 + (safe.contrast / 100) * 1.5 : 1 + (safe.contrast / 100) * 0.8;
    cr = (cr - 128) * factor + 128;
    cg = (cg - 128) * factor + 128;
    cb = (cb - 128) * factor + 128;
  }

  if (safe.saturation !== 0) {
    const satFactor = 1 + safe.saturation / 100;
    const luma = 0.299 * cr + 0.587 * cg + 0.114 * cb;
    cr = luma + (cr - luma) * satFactor;
    cg = luma + (cg - luma) * satFactor;
    cb = luma + (cb - luma) * satFactor;
  }

  return [clampByte(cr), clampByte(cg), clampByte(cb), clampByte(a)];
}

/**
 * Applies `filter` to an RGBA pixel buffer without mutating the source buffer.
 */
export function applyImageFilter(
  rgbaInput: Uint8ClampedArray | Uint8Array,
  filter: ImageFilterSpec,
): Uint8ClampedArray {
  if (rgbaInput.length % 4 !== 0) {
    throw new RangeError(
      `RGBA buffer length must be a multiple of 4, got ${String(rgbaInput.length)}`,
    );
  }

  const safe = clampImageFilter(filter);
  const out = new Uint8ClampedArray(rgbaInput.length);
  if (isIdentityFilter(safe)) {
    out.set(rgbaInput);
    return out;
  }

  for (let i = 0; i < rgbaInput.length; i += 4) {
    const [r, g, b, a] = filterPixelRgba(
      rgbaInput[i] ?? 0,
      rgbaInput[i + 1] ?? 0,
      rgbaInput[i + 2] ?? 0,
      rgbaInput[i + 3] ?? 255,
      safe,
    );
    out[i] = r;
    out[i + 1] = g;
    out[i + 2] = b;
    out[i + 3] = a;
  }

  return out;
}
