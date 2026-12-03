/**
 * Unified built-in asset catalog facade for the merged monochrome + black/red + full-colour editor:
 * - 47 original built-in templates (35 monochrome loaded on demand from static JSON + 12 colour/bicolour)
 * - 160 original monochrome vector symbols (10 packs loaded on demand from static JSON)
 * - 32 original frames (20 monochrome geometric + 12 two-tone adaptive)
 * - 40 original vector stickers (5 categories, available in black/red and full-colour)
 * - 12 original seamless background patterns (available in black/red and full-colour)
 * - Reusable snippets storage (`lp.editor.snippets`) and template favourites/recent history
 */
import {
  getModeCapabilities,
  isColorAllowedInMode,
  mapColorForMode,
  normalizeHexColor,
  type UnifiedColorMode,
} from "../model/index.ts";
import { PATTERNS } from "./backgrounds/pattern-generators.ts";
import { STICKERS } from "./stickers/index.ts";
import {
  type FrameDef,
  type PatternDef,
  STICKER_CATEGORIES,
  type StickerCategory,
  type StickerDef,
  type TwoToneDefaults,
} from "./types.ts";
import {
  getUnifiedFrame,
  listUnifiedFrames,
  UNIFIED_COLOR_FRAMES,
  UNIFIED_FRAMES,
  UNIFIED_MONO_FRAMES,
  type UnifiedFrameEntry,
} from "./unified-frames.ts";
import {
  UNIFIED_SYMBOL_TOTAL_COUNT,
  type UnifiedSymbolLibrary,
  type UnifiedSymbolRecord,
} from "./unified-symbols.ts";
import { listUnifiedTemplates, UNIFIED_BUILTIN_TEMPLATES } from "./unified-templates/index.ts";

export * from "./unified-frames.ts";
export * from "./unified-symbols.ts";
export * from "./unified-templates/index.ts";
export { type PatternDef, STICKER_CATEGORIES, type StickerCategory, type StickerDef };

/** All 40 original vector stickers. */
export const UNIFIED_STICKERS: readonly StickerDef[] = STICKERS;

/** All 12 original seamless background patterns. */
export const UNIFIED_PATTERNS: readonly PatternDef[] = PATTERNS;

const STICKER_INDEX: ReadonlyMap<string, StickerDef> = new Map(
  UNIFIED_STICKERS.map((s) => [s.id, s]),
);
const PATTERN_INDEX: ReadonlyMap<string, PatternDef> = new Map(
  UNIFIED_PATTERNS.map((p) => [p.id, p]),
);

export function getUnifiedSticker(id: string): StickerDef | undefined {
  return STICKER_INDEX.get(id);
}

export function getUnifiedPattern(id: string): PatternDef | undefined {
  return PATTERN_INDEX.get(id);
}

/** Stickers are hidden in monochrome mode and available in black/red and full-colour modes. */
export function isStickerAvailableInMode(colorMode: UnifiedColorMode): boolean {
  return getModeCapabilities(colorMode).supportsStickers;
}

/** Background patterns are hidden in monochrome mode and available in black/red and full-colour modes. */
export function isPatternAvailableInMode(colorMode: UnifiedColorMode): boolean {
  return getModeCapabilities(colorMode).supportsPatternBackground;
}

export interface UnifiedStickerFilter {
  readonly colorMode?: UnifiedColorMode;
  readonly category?: StickerCategory | "";
  readonly query?: string;
  readonly resolveLabel?: (labelKey: string) => string;
}

/** Lists and searches the 40 original stickers, returning empty in monochrome mode. */
export function listUnifiedStickers(filter: UnifiedStickerFilter = {}): readonly StickerDef[] {
  if (filter.colorMode !== undefined && !isStickerAvailableInMode(filter.colorMode)) {
    return [];
  }
  const terms = (filter.query ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);
  return UNIFIED_STICKERS.filter((sticker) => {
    if (filter.category && sticker.category !== filter.category) return false;
    if (terms.length > 0) {
      const label = filter.resolveLabel ? filter.resolveLabel(sticker.labelKey) : "";
      const categoryLabel = filter.resolveLabel
        ? filter.resolveLabel(`assets.category.${sticker.category}`)
        : "";
      const haystack = [sticker.id, sticker.category, label, categoryLabel].join(" ").toLowerCase();
      if (!terms.every((term) => haystack.includes(term))) return false;
    }
    return true;
  });
}

/**
 * Resolves palette slot colours for a sticker in any `UnifiedColorMode`, enforcing
 * mode colour constraints on any per-object overrides.
 */
export function resolveUnifiedStickerPalette(
  sticker: StickerDef,
  colorMode: UnifiedColorMode,
  overrides: Readonly<Record<string, string>> = {},
): Record<string, string> {
  const base = colorMode === "bicolor_black_red" ? sticker.bicolorPalette : sticker.palette;
  const out: Record<string, string> = {};
  for (const [slot, defaultColor] of Object.entries(base)) {
    const raw = overrides[slot] ?? defaultColor;
    if (colorMode === "full_color") {
      out[slot] = normalizeHexColor(raw)?.slice(0, 7) ?? defaultColor;
    } else if (isColorAllowedInMode(raw, colorMode)) {
      out[slot] = normalizeHexColor(raw)?.slice(0, 7) ?? defaultColor;
    } else {
      out[slot] = mapColorForMode(raw, colorMode);
    }
  }
  return out;
}

export interface UnifiedPatternFilter {
  readonly colorMode?: UnifiedColorMode;
  readonly query?: string;
  readonly resolveLabel?: (labelKey: string) => string;
}

/** Lists and searches the 12 original seamless patterns, returning empty in monochrome mode. */
export function listUnifiedPatterns(filter: UnifiedPatternFilter = {}): readonly PatternDef[] {
  if (filter.colorMode !== undefined && !isPatternAvailableInMode(filter.colorMode)) {
    return [];
  }
  const terms = (filter.query ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);
  return UNIFIED_PATTERNS.filter((pattern) => {
    if (terms.length === 0) return true;
    const label = filter.resolveLabel ? filter.resolveLabel(pattern.labelKey) : "";
    const haystack = [pattern.id, label].join(" ").toLowerCase();
    return terms.every((term) => haystack.includes(term));
  });
}

/** Default primary/secondary colours for a background pattern in `colorMode`, or `null` in monochrome. */
export function resolveUnifiedPatternDefaults(
  pattern: PatternDef,
  colorMode: UnifiedColorMode,
): TwoToneDefaults | null {
  if (!isPatternAvailableInMode(colorMode)) return null;
  return colorMode === "bicolor_black_red" ? pattern.bicolorDefaults : pattern.defaults;
}

/**
 * Runtime asset registry structurally compatible with `CanvasAssetRegistry`,
 * extended with all 32 frames and optional loaded symbol library lookup.
 */
export interface UnifiedAssetRegistry {
  getSticker(id: string): StickerDef | undefined;
  getPattern(id: string): PatternDef | undefined;
  getFrame(id: string): FrameDef | undefined;
  getUnifiedFrame(id: string): UnifiedFrameEntry | undefined;
  getSymbol(id: string): UnifiedSymbolRecord | undefined;
}

export function createUnifiedAssetRegistry(
  symbolLibrary: UnifiedSymbolLibrary | null = null,
): UnifiedAssetRegistry {
  return {
    getSticker: getUnifiedSticker,
    getPattern: getUnifiedPattern,
    getFrame: getUnifiedFrame,
    getUnifiedFrame,
    getSymbol: (id: string) => symbolLibrary?.byId.get(id),
  };
}

export interface AssetModeSummary {
  readonly colorMode: UnifiedColorMode;
  readonly totalTemplates: number;
  readonly modeTemplates: number;
  readonly compatibleTemplates: number;
  readonly symbols: number;
  readonly pageFrames: number;
  readonly objectFrames: number;
  readonly stickers: number;
  readonly patterns: number;
  readonly supportsStickers: boolean;
  readonly supportsPatterns: boolean;
  readonly supportsColorFrames: boolean;
}

/** Returns exact asset availability and counts for the active `UnifiedColorMode`. */
export function getAssetModeSummary(colorMode: UnifiedColorMode): AssetModeSummary {
  const caps = getModeCapabilities(colorMode);
  return {
    colorMode,
    totalTemplates: UNIFIED_BUILTIN_TEMPLATES.length,
    modeTemplates: listUnifiedTemplates({ colorMode }).length,
    compatibleTemplates: listUnifiedTemplates({ maxColorMode: colorMode }).length,
    symbols: UNIFIED_SYMBOL_TOTAL_COUNT,
    pageFrames: listUnifiedFrames({ colorMode, scope: "page" }).length,
    objectFrames: listUnifiedFrames({ colorMode, scope: "object" }).length,
    stickers: listUnifiedStickers({ colorMode }).length,
    patterns: listUnifiedPatterns({ colorMode }).length,
    supportsStickers: caps.supportsStickers,
    supportsPatterns: caps.supportsPatternBackground,
    supportsColorFrames: caps.supportsColorPageFrame,
  };
}

/** Static totals across the entire original built-in asset catalog. */
export const UNIFIED_CATALOG_COUNTS = Object.freeze({
  templates: UNIFIED_BUILTIN_TEMPLATES.length,
  symbols: UNIFIED_SYMBOL_TOTAL_COUNT,
  frames: UNIFIED_FRAMES.length,
  monoFrames: UNIFIED_MONO_FRAMES.length,
  colorFrames: UNIFIED_COLOR_FRAMES.length,
  stickers: UNIFIED_STICKERS.length,
  patterns: UNIFIED_PATTERNS.length,
});
