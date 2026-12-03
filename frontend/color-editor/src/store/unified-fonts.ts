import {
  detectPlatform,
  type FontCategoryId,
  type FontPlatform,
  fontDisplayName,
  getAvailablePresetFonts,
  normalizeFontName,
} from "../shared-mono/editor-fonts.ts";

/**
 * Cross-platform generic default font for newly created text and datetime objects.
 * Always passes `isFontAvailable` on Linux, macOS, and Windows, classifies as `sans`
 * in `shared-mono/editor-fonts`, and expands via `buildFontFamilyStack` to each OS's
 * preferred CJK + Latin sans-serif fallback stack at render time.
 */
export const DEFAULT_UNIFIED_FONT_FAMILY = "system-ui";

export type UnifiedFontSource = "generic" | "preset" | "local" | "custom";

export interface UnifiedFontCatalogEntry {
  readonly family: string;
  readonly label: string;
  readonly category: FontCategoryId;
  readonly source: UnifiedFontSource;
}

export interface UnifiedFontChoice {
  readonly family: string;
  readonly label: string;
}

export interface UnifiedFontCatalogOptions {
  readonly platform?: FontPlatform;
  readonly isAvailable?: ((family: string) => boolean) | null;
}

export const UNIFIED_GENERIC_FONT_CATALOG: readonly UnifiedFontCatalogEntry[] = Object.freeze([
  Object.freeze({
    family: "system-ui",
    label: "系统默认",
    category: "sans",
    source: "generic",
  }),
  Object.freeze({
    family: "sans-serif",
    label: "系统无衬线",
    category: "sans",
    source: "generic",
  }),
  Object.freeze({
    family: "serif",
    label: "系统衬线",
    category: "serif",
    source: "generic",
  }),
  Object.freeze({
    family: "monospace",
    label: "系统等宽",
    category: "mono",
    source: "generic",
  }),
]);

const GENERIC_LABEL_BY_LOWER: Readonly<Record<string, string>> = Object.freeze({
  "system-ui": "系统默认",
  "sans-serif": "系统无衬线",
  serif: "系统衬线",
  monospace: "系统等宽",
});

/** Sanitizes a user-typed custom font family name for storage and Canvas CSS font strings. */
export function normalizeUnifiedFontFamilyInput(raw: string): string {
  return normalizeFontName(raw);
}

/** Returns a concise Chinese display label for generic or known font families. */
export function getUnifiedFontDisplayLabel(family: string): string {
  const clean = normalizeFontName(family);
  if (!clean) return "";
  return GENERIC_LABEL_BY_LOWER[clean.toLowerCase()] ?? fontDisplayName(clean);
}

/**
 * Single cross-platform font catalog shared by Ribbon, Inspector, and Font Manager:
 * always leads with the 3 cross-platform generic families followed by deduplicated
 * platform-available presets from `shared-mono/editor-fonts`.
 */
export function getUnifiedBuiltinFontCatalog(
  options: UnifiedFontCatalogOptions = {},
): readonly UnifiedFontCatalogEntry[] {
  const platform = options.platform ?? detectPlatform();
  const presets = getAvailablePresetFonts({
    platform,
    isAvailable: options.isAvailable ?? null,
  });
  const seen = new Set<string>();
  const out: UnifiedFontCatalogEntry[] = [];

  for (const item of UNIFIED_GENERIC_FONT_CATALOG) {
    seen.add(item.family.toLowerCase());
    out.push(item);
  }
  for (const preset of presets) {
    const key = preset.family.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({
      family: preset.family,
      label: preset.label,
      category: preset.category,
      source: "preset",
    });
  }
  return out;
}

/** Returns `{ family, label }` choices derived directly from the unified font catalog. */
export function getUnifiedBuiltinFontOptions(
  options: UnifiedFontCatalogOptions = {},
): readonly UnifiedFontChoice[] {
  return getUnifiedBuiltinFontCatalog(options).map((item) => ({
    family: item.family,
    label: item.label,
  }));
}

/** Merges base font choices with custom uploaded fonts, deduplicating case-insensitively. */
export function mergeUnifiedFontOptions(
  base: readonly UnifiedFontChoice[],
  customFonts: readonly UnifiedFontChoice[],
): readonly UnifiedFontChoice[] {
  const seen = new Set<string>();
  const merged: UnifiedFontChoice[] = [];
  for (const item of [...base, ...customFonts]) {
    const clean = normalizeFontName(item.family);
    if (!clean) continue;
    const key = clean.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    merged.push({
      family: clean,
      label: item.label || getUnifiedFontDisplayLabel(clean),
    });
  }
  return merged;
}
