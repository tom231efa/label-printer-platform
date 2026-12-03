import { colord } from "colord";
import type { BicolorImageMode } from "./schema.ts";

export const BICOLOR_BLACK = "#000000" as const;
export const BICOLOR_RED = "#D62828" as const;
export const BICOLOR_WHITE = "#FFFFFF" as const;

export const BICOLOR_PALETTE = [BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE] as const;
export type BicolorHex = (typeof BICOLOR_PALETTE)[number];

export const BICOLOR_RGB = {
  white: [255, 255, 255] as const,
  black: [0, 0, 0] as const,
  red: [214, 40, 40] as const,
};

export const FULL_COLOR_SWATCHES = [
  "#000000",
  "#333333",
  "#666666",
  "#999999",
  "#CCCCCC",
  "#FFFFFF",
  "#D62828",
  "#E67E22",
  "#F1C40F",
  "#27AE60",
  "#16A085",
  "#2980B9",
  "#8E44AD",
  "#E84393",
  "#FFF6E5",
  "#EAF4FC",
] as const;

export type BicolorInk = "white" | "black" | "red";

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  /** Alpha channel in 0..255 integer range. */
  a: number;
}

export interface TwoColorPixelClassification {
  black: boolean;
  red: boolean;
  ink: BicolorInk;
}

export interface BicolorSeparationResult {
  width: number;
  height: number;
  /** Preview RGBA buffer containing only #FFFFFF, #000000, or #D62828 with alpha 255. */
  rgba: Uint8ClampedArray;
  /** 1 byte per pixel (0 or 1); mutually exclusive with redPlane. */
  blackPlane: Uint8Array;
  /** 1 byte per pixel (0 or 1); mutually exclusive with blackPlane. */
  redPlane: Uint8Array;
}

const HEX_COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;
const RGB_COLOR_RE = /^rgb\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*\)$/i;
const RGBA_COLOR_RE =
  /^rgba\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(0|1|0?\.\d+|1\.0+)\s*\)$/i;

const NEUTRAL_GRAY_CHROMA_THRESHOLD = 28;
const DITHER_ERROR_CLAMP = 128;

function clampByte(value: number): number {
  if (!Number.isFinite(value)) return 0;
  if (value <= 0) return 0;
  if (value >= 255) return 255;
  return Math.round(value);
}

function clampNumber(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function byteToHex(value: number): string {
  return clampByte(value).toString(16).padStart(2, "0").toUpperCase();
}

/**
 * Parses a strict CSS hex (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`) or `rgb(...)`/`rgba(...)`
 * color string into 8-bit RGBA components. Returns `null` for malformed or out-of-range strings.
 */
export function parseColorRgba(value: string): RgbaColor | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  if (trimmed.length === 0) return null;

  if (HEX_COLOR_RE.test(trimmed)) {
    const hex = trimmed.slice(1);
    if (hex.length === 3 || hex.length === 4) {
      const r = Number.parseInt(hex.charAt(0).repeat(2), 16);
      const g = Number.parseInt(hex.charAt(1).repeat(2), 16);
      const b = Number.parseInt(hex.charAt(2).repeat(2), 16);
      const a = hex.length === 4 ? Number.parseInt(hex.charAt(3).repeat(2), 16) : 255;
      return { r, g, b, a };
    }
    const r = Number.parseInt(hex.slice(0, 2), 16);
    const g = Number.parseInt(hex.slice(2, 4), 16);
    const b = Number.parseInt(hex.slice(4, 6), 16);
    const a = hex.length === 8 ? Number.parseInt(hex.slice(6, 8), 16) : 255;
    return { r, g, b, a };
  }

  const rgbMatch = RGB_COLOR_RE.exec(trimmed);
  if (rgbMatch) {
    const r = Number(rgbMatch[1]);
    const g = Number(rgbMatch[2]);
    const b = Number(rgbMatch[3]);
    if (r > 255 || g > 255 || b > 255) return null;
    return { r, g, b, a: 255 };
  }

  const rgbaMatch = RGBA_COLOR_RE.exec(trimmed);
  if (rgbaMatch) {
    const r = Number(rgbaMatch[1]);
    const g = Number(rgbaMatch[2]);
    const b = Number(rgbaMatch[3]);
    const alphaFloat = Number(rgbaMatch[4]);
    if (r > 255 || g > 255 || b > 255 || !Number.isFinite(alphaFloat)) return null;
    if (alphaFloat < 0 || alphaFloat > 1) return null;
    return { r, g, b, a: Math.round(alphaFloat * 255) };
  }

  return null;
}

export function isValidColorString(value: string): boolean {
  return parseColorRgba(value) !== null;
}

/**
 * Normalizes a valid color string to uppercase `#RRGGBB` (opaque) or `#RRGGBBAA` (translucent).
 */
export function normalizeHexColor(value: string): string | null {
  const rgba = parseColorRgba(value);
  if (!rgba) return null;
  const base = `#${byteToHex(rgba.r)}${byteToHex(rgba.g)}${byteToHex(rgba.b)}`;
  return rgba.a === 255 ? base : `${base}${byteToHex(rgba.a)}`;
}

/**
 * Checks whether a color string belongs strictly to the allowed QL black/red/white palette
 * (`#000000`, `#D62828`, `#FFFFFF`, opaque).
 */
export function isAllowedBicolorColor(value: string): boolean {
  const normalized = normalizeHexColor(value);
  if (!normalized) return false;
  return normalized === BICOLOR_BLACK || normalized === BICOLOR_RED || normalized === BICOLOR_WHITE;
}

/**
 * Composites an RGBA pixel onto pure white using the exact integer rounding formula
 * shared with the Rust Brother QL encoder (`brother_ql_encoding.rs`).
 */
export function compositeOverWhite(
  r: number,
  g: number,
  b: number,
  a = 255,
): [number, number, number] {
  const ri = clampByte(r);
  const gi = clampByte(g);
  const bi = clampByte(b);
  const ai = clampByte(a);
  const invA = 255 - ai;
  const rW = Math.trunc((ri * ai + 255 * invA + 127) / 255);
  const gW = Math.trunc((gi * ai + 255 * invA + 127) / 255);
  const bW = Math.trunc((bi * ai + 255 * invA + 127) / 255);
  return [rW, gW, bW];
}

/**
 * Classifies one RGBA pixel into mutually exclusive black or red ink (or white paper).
 * Uses the exact pure-integer formula from `src/protocol/brother_ql_encoding.rs` so frontend
 * simulation matches backend raster planes pixel-for-pixel.
 * Invariant: `!(black && red)` always holds.
 */
export function classifyTwoColorPixel(
  r: number,
  g: number,
  b: number,
  a = 255,
): TwoColorPixelClassification {
  const [rW, gW, bW] = compositeOverWhite(r, g, b, a);
  const maxGb = Math.max(gW, bW);
  const redMargin = rW > maxGb ? rW - maxGb : 0;

  if (rW >= 128 && gW < 128 && bW < 128 && redMargin >= 64) {
    return { black: false, red: true, ink: "red" };
  }

  const luminance = Math.trunc((299 * rW + 587 * gW + 114 * bW + 500) / 1000);
  const isBlack = luminance < 128;
  return {
    black: isBlack,
    red: false,
    ink: isBlack ? "black" : "white",
  };
}

/**
 * Maps any valid color string onto the nearest allowed QL black/red/white palette swatch
 * using the exact threshold classification rule.
 */
export function mapColorToBicolorPalette(value: string): BicolorHex | null {
  const rgba = parseColorRgba(value);
  if (!rgba) return null;
  const classified = classifyTwoColorPixel(rgba.r, rgba.g, rgba.b, rgba.a);
  if (classified.red) return BICOLOR_RED;
  if (classified.black) return BICOLOR_BLACK;
  return BICOLOR_WHITE;
}

/**
 * Computes WCAG-like contrast ratio between two valid colors via `colord` brightness/luminance.
 * Returns `null` if either color string is invalid.
 */
export function colorContrastRatio(colorA: string, colorB: string): number | null {
  const rgbaA = parseColorRgba(colorA);
  const rgbaB = parseColorRgba(colorB);
  if (!rgbaA || !rgbaB) return null;

  const [rA, gA, bA] = compositeOverWhite(rgbaA.r, rgbaA.g, rgbaA.b, rgbaA.a);
  const [rB, gB, bB] = compositeOverWhite(rgbaB.r, rgbaB.g, rgbaB.b, rgbaB.a);

  const lumA = relativeLuminanceFromRgb(colord({ r: rA, g: gA, b: bA }).toRgb());
  const lumB = relativeLuminanceFromRgb(colord({ r: rB, g: gB, b: bB }).toRgb());
  const lighter = Math.max(lumA, lumB);
  const darker = Math.min(lumA, lumB);
  return (lighter + 0.05) / (darker + 0.05);
}

function relativeLuminanceFromRgb(rgb: { r: number; g: number; b: number }): number {
  const toLinear = (c: number): number => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * toLinear(rgb.r) + 0.7152 * toLinear(rgb.g) + 0.0722 * toLinear(rgb.b);
}

function pickDitherInk(r: number, g: number, b: number, allowRed: boolean): BicolorInk {
  const dwR = r - BICOLOR_RGB.white[0];
  const dwG = g - BICOLOR_RGB.white[1];
  const dwB = b - BICOLOR_RGB.white[2];
  const distWhite = dwR * dwR + dwG * dwG + dwB * dwB;

  const distBlack = r * r + g * g + b * b;

  let bestInk: BicolorInk = distBlack < distWhite ? "black" : "white";
  const bestDist = Math.min(distBlack, distWhite);

  if (allowRed) {
    const drR = r - BICOLOR_RGB.red[0];
    const drG = g - BICOLOR_RGB.red[1];
    const drB = b - BICOLOR_RGB.red[2];
    const distRed = drR * drR + drG * drG + drB * drB;
    if (distRed < bestDist) {
      bestInk = "red";
    }
  }
  return bestInk;
}

/**
 * Separates an RGBA image into mutually exclusive black and red planes plus a 3-color preview.
 * - `threshold`: pixel-exact match with the Rust encoder's `classify_two_color_pixel`.
 * - `dither`: serpentine Floyd-Steinberg 3-color error diffusion with neutral-gray protection
 *   (pixels with `max(r,g,b) - min(r,g,b) < 28` quantize only to black/white to prevent red speckle).
 */
export function separateBicolorImage(
  rgbaInput: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  mode: BicolorImageMode = "threshold",
): BicolorSeparationResult {
  if (!Number.isInteger(width) || width <= 0 || !Number.isInteger(height) || height <= 0) {
    throw new RangeError("width and height must be positive integers");
  }
  const pixelCount = width * height;
  if (rgbaInput.length !== pixelCount * 4) {
    throw new RangeError(
      `Expected RGBA buffer of length ${String(pixelCount * 4)}, got ${String(rgbaInput.length)}`,
    );
  }

  const outRgba = new Uint8ClampedArray(pixelCount * 4);
  const blackPlane = new Uint8Array(pixelCount);
  const redPlane = new Uint8Array(pixelCount);

  if (mode === "threshold") {
    for (let i = 0; i < pixelCount; i++) {
      const base = i * 4;
      const cls = classifyTwoColorPixel(
        rgbaInput[base] ?? 255,
        rgbaInput[base + 1] ?? 255,
        rgbaInput[base + 2] ?? 255,
        rgbaInput[base + 3] ?? 255,
      );
      const rgb = BICOLOR_RGB[cls.ink];
      outRgba[base] = rgb[0];
      outRgba[base + 1] = rgb[1];
      outRgba[base + 2] = rgb[2];
      outRgba[base + 3] = 255;
      blackPlane[i] = cls.black ? 1 : 0;
      redPlane[i] = cls.red ? 1 : 0;
    }
    return { width, height, rgba: outRgba, blackPlane, redPlane };
  }

  // Serpentine Floyd-Steinberg error diffusion in composited sRGB space.
  const workR = new Float64Array(pixelCount);
  const workG = new Float64Array(pixelCount);
  const workB = new Float64Array(pixelCount);
  const allowRedMask = new Uint8Array(pixelCount);

  for (let i = 0; i < pixelCount; i++) {
    const base = i * 4;
    const [rW, gW, bW] = compositeOverWhite(
      rgbaInput[base] ?? 255,
      rgbaInput[base + 1] ?? 255,
      rgbaInput[base + 2] ?? 255,
      rgbaInput[base + 3] ?? 255,
    );
    workR[i] = rW;
    workG[i] = gW;
    workB[i] = bW;
    const maxCh = Math.max(rW, gW, bW);
    const minCh = Math.min(rW, gW, bW);
    allowRedMask[i] = maxCh - minCh >= NEUTRAL_GRAY_CHROMA_THRESHOLD ? 1 : 0;
  }

  const distributeError = (
    nx: number,
    ny: number,
    errR: number,
    errG: number,
    errB: number,
    weight: number,
  ): void => {
    if (nx < 0 || nx >= width || ny < 0 || ny >= height) return;
    const idx = ny * width + nx;
    workR[idx] = clampNumber((workR[idx] ?? 0) + errR * weight, 0, 255);
    workG[idx] = clampNumber((workG[idx] ?? 0) + errG * weight, 0, 255);
    workB[idx] = clampNumber((workB[idx] ?? 0) + errB * weight, 0, 255);
  };

  for (let y = 0; y < height; y++) {
    const leftToRight = y % 2 === 0;
    const startX = leftToRight ? 0 : width - 1;
    const endX = leftToRight ? width : -1;
    const stepX = leftToRight ? 1 : -1;

    for (let x = startX; x !== endX; x += stepX) {
      const idx = y * width + x;
      const r = workR[idx] ?? 255;
      const g = workG[idx] ?? 255;
      const b = workB[idx] ?? 255;
      const allowRed = allowRedMask[idx] === 1;

      const ink = pickDitherInk(r, g, b, allowRed);
      const target = BICOLOR_RGB[ink];
      const base = idx * 4;
      outRgba[base] = target[0];
      outRgba[base + 1] = target[1];
      outRgba[base + 2] = target[2];
      outRgba[base + 3] = 255;
      blackPlane[idx] = ink === "black" ? 1 : 0;
      redPlane[idx] = ink === "red" ? 1 : 0;

      const errR = clampNumber(r - target[0], -DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);
      const errG = clampNumber(g - target[1], -DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);
      const errB = clampNumber(b - target[2], -DITHER_ERROR_CLAMP, DITHER_ERROR_CLAMP);

      distributeError(x + stepX, y, errR, errG, errB, 7 / 16);
      distributeError(x - stepX, y + 1, errR, errG, errB, 3 / 16);
      distributeError(x, y + 1, errR, errG, errB, 5 / 16);
      distributeError(x + stepX, y + 1, errR, errG, errB, 1 / 16);
    }
  }

  return { width, height, rgba: outRgba, blackPlane, redPlane };
}
