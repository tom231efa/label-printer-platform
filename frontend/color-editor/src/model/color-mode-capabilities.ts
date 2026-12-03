import {
  BICOLOR_BLACK,
  BICOLOR_PALETTE,
  BICOLOR_WHITE,
  type BicolorHex,
  isAllowedBicolorColor,
  mapColorToBicolorPalette,
  normalizeHexColor,
  parseColorRgba,
} from "./color-ops.ts";
import type { UnifiedColorMode, UnifiedDocument, UnifiedObject } from "./unified-schema.ts";

export const MONO_BLACK = BICOLOR_BLACK;
export const MONO_WHITE = BICOLOR_WHITE;
export const MONO_PALETTE = [MONO_BLACK, MONO_WHITE] as const;
export type MonoHex = (typeof MONO_PALETTE)[number];

export const COLOR_MODE_RANK: Readonly<Record<UnifiedColorMode, number>> = {
  monochrome: 0,
  bicolor_black_red: 1,
  full_color: 2,
};

export type ColorModeTransition = "same" | "upgrade" | "downgrade";

export interface ColorModeCapabilities {
  readonly mode: UnifiedColorMode;
  readonly allowedPalette: readonly string[] | null;
  readonly supportsOpacity: boolean;
  readonly supportsSolidBackground: boolean;
  readonly supportsPatternBackground: boolean;
  readonly supportsImageBackground: boolean;
  readonly supportsColorPageFrame: boolean;
  readonly supportsMonoTextEffects: boolean;
  readonly supportsColorTextStroke: boolean;
  readonly supportsColorTextShadow: boolean;
  readonly supportsFillPattern: boolean;
  readonly supportsStickers: boolean;
  readonly supportsImageFilters: boolean;
  readonly supportsBicolorImageMode: boolean;
  readonly supportsMonoImageSettings: boolean;
  readonly supportsColorPrintPrefs: boolean;
  readonly barcodeColorLocked: boolean;
}

export type DowngradeImpactCategory =
  | "background_image"
  | "background_pattern"
  | "background_color"
  | "page_frame"
  | "sticker"
  | "image"
  | "text"
  | "datetime"
  | "barcode"
  | "shape"
  | "line"
  | "symbol"
  | "frame"
  | "table";

export type DowngradeReasonCode =
  | "unsupported_in_mode"
  | "color_out_of_palette"
  | "opacity_not_opaque"
  | "text_shadow_unsupported"
  | "text_deco_unsupported"
  | "image_filter_active"
  | "image_color_content"
  | "sticker_palette_color"
  | "table_color_out_of_palette";

export interface DowngradeAffectedObject {
  id: string;
  type: UnifiedObject["type"];
  category: DowngradeImpactCategory;
  reasons: DowngradeReasonCode[];
}

export interface DowngradeImpactReport {
  fromMode: UnifiedColorMode;
  toMode: UnifiedColorMode;
  transition: ColorModeTransition;
  isDowngrade: boolean;
  requiresConfirmation: boolean;
  totalAffected: number;
  backgroundAffected: boolean;
  backgroundCategory: "background_image" | "background_pattern" | "background_color" | null;
  pageFrameAffected: boolean;
  affectedObjects: DowngradeAffectedObject[];
  affectedTableIds: string[];
  countsByCategory: Partial<Record<DowngradeImpactCategory, number>>;
}

export interface ColorDowngradeOptions {
  grayscaleImageIds?: ReadonlySet<string>;
  bicolorSafeImageIds?: ReadonlySet<string>;
  stickerDefaultPalette?: (stickerId: string) => Readonly<Record<string, string>> | undefined;
}

export interface ColorModeTransformResult {
  document: UnifiedDocument;
  impact: DowngradeImpactReport;
  removedObjectIds: string[];
  convertedObjectIds: string[];
  prunedGroupIds: string[];
}

const WHITE_LUMINANCE_THRESHOLD = 0.85;

const MODE_CAPABILITIES: Readonly<Record<UnifiedColorMode, ColorModeCapabilities>> = {
  monochrome: {
    mode: "monochrome",
    allowedPalette: MONO_PALETTE,
    supportsOpacity: false,
    supportsSolidBackground: false,
    supportsPatternBackground: false,
    supportsImageBackground: false,
    supportsColorPageFrame: false,
    supportsMonoTextEffects: true,
    supportsColorTextStroke: false,
    supportsColorTextShadow: false,
    supportsFillPattern: true,
    supportsStickers: false,
    supportsImageFilters: false,
    supportsBicolorImageMode: false,
    supportsMonoImageSettings: true,
    supportsColorPrintPrefs: false,
    barcodeColorLocked: true,
  },
  bicolor_black_red: {
    mode: "bicolor_black_red",
    allowedPalette: BICOLOR_PALETTE,
    supportsOpacity: false,
    supportsSolidBackground: true,
    supportsPatternBackground: true,
    supportsImageBackground: false,
    supportsColorPageFrame: true,
    supportsMonoTextEffects: false,
    supportsColorTextStroke: true,
    supportsColorTextShadow: false,
    supportsFillPattern: true,
    supportsStickers: true,
    supportsImageFilters: false,
    supportsBicolorImageMode: true,
    supportsMonoImageSettings: false,
    supportsColorPrintPrefs: false,
    barcodeColorLocked: true,
  },
  full_color: {
    mode: "full_color",
    allowedPalette: null,
    supportsOpacity: true,
    supportsSolidBackground: true,
    supportsPatternBackground: true,
    supportsImageBackground: true,
    supportsColorPageFrame: true,
    supportsMonoTextEffects: false,
    supportsColorTextStroke: true,
    supportsColorTextShadow: true,
    supportsFillPattern: false,
    supportsStickers: true,
    supportsImageFilters: true,
    supportsBicolorImageMode: false,
    supportsMonoImageSettings: false,
    supportsColorPrintPrefs: true,
    barcodeColorLocked: false,
  },
};

export function relativeLuminance(r: number, g: number, b: number): number {
  const lin = (c: number): number => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

export function compareColorModes(
  from: UnifiedColorMode,
  to: UnifiedColorMode,
): ColorModeTransition {
  const diff = COLOR_MODE_RANK[to] - COLOR_MODE_RANK[from];
  return diff === 0 ? "same" : diff > 0 ? "upgrade" : "downgrade";
}

export function getAllowedPaletteForMode(mode: UnifiedColorMode): readonly string[] | null {
  return MODE_CAPABILITIES[mode].allowedPalette;
}

export function getModeCapabilities(mode: UnifiedColorMode): ColorModeCapabilities {
  return MODE_CAPABILITIES[mode];
}

export function isColorAllowedInMode(
  color: string,
  mode: UnifiedColorMode,
  options: { allowNone?: boolean; barcodeOnly?: boolean } = {},
): boolean {
  if (options.allowNone && color === "none") return true;
  const normalized = normalizeHexColor(color);
  if (normalized?.length !== 7) return false;
  if (options.barcodeOnly && mode !== "full_color") return normalized === MONO_BLACK;
  if (mode === "monochrome") return normalized === MONO_BLACK || normalized === MONO_WHITE;
  if (mode === "bicolor_black_red") return isAllowedBicolorColor(normalized);
  return true;
}

/** Maps any valid color to `#000000` or `#FFFFFF` for monochrome output. */
export function mapColorToMonochrome(
  color: string,
  options: { allowWhite?: boolean; backgroundHex?: string } = {},
): MonoHex {
  const rgba = parseColorRgba(color);
  if (!rgba) return MONO_BLACK;
  const normalized = normalizeHexColor(color);
  if (normalized === MONO_BLACK) return MONO_BLACK;
  if (normalized === MONO_WHITE) return options.allowWhite === false ? MONO_BLACK : MONO_WHITE;
  if (relativeLuminance(rgba.r, rgba.g, rgba.b) > WHITE_LUMINANCE_THRESHOLD) {
    if (options.allowWhite === false) return MONO_BLACK;
    if (options.backgroundHex) {
      const bg = parseColorRgba(options.backgroundHex);
      return bg && relativeLuminance(bg.r, bg.g, bg.b) < 0.35 ? MONO_WHITE : MONO_BLACK;
    }
    return MONO_WHITE;
  }
  return MONO_BLACK;
}

export function mapColorToBicolor(color: string): BicolorHex {
  return mapColorToBicolorPalette(color) ?? BICOLOR_BLACK;
}

export function mapColorForMode(
  color: string,
  targetMode: UnifiedColorMode,
  options: { allowNone?: boolean; allowWhite?: boolean; backgroundHex?: string } = {},
): string {
  if (options.allowNone && color === "none") return "none";
  if (targetMode === "monochrome") return mapColorToMonochrome(color, options);
  if (targetMode === "bicolor_black_red") return mapColorToBicolor(color);
  const normalized = normalizeHexColor(color);
  return normalized ? normalized.slice(0, 7) : MONO_BLACK;
}
