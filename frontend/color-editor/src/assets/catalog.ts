/**
 * Index of the built-in asset library: lookup by identifier, listing by category, and template
 * filtering by colour mode and roll width. Display names live in the interface dictionary under
 * each asset's `labelKey`.
 */
import type { ColorMode } from "../model/index.ts";
import { PATTERNS } from "./backgrounds/pattern-generators.ts";
import { FRAME_WEIGHT_RANGE, FRAMES } from "./frames/frame-generators.ts";
import { STICKERS } from "./stickers/index.ts";
import { BICOLOR_TEMPLATES } from "./templates/bicolor.ts";
import { FULL_COLOR_TEMPLATES } from "./templates/full-color.ts";
import type { FrameDef, PatternDef, StickerCategory, StickerDef, TemplateDef } from "./types.ts";

export { FRAME_WEIGHT_RANGE, FRAMES, PATTERNS, STICKERS };

export const TEMPLATES: readonly TemplateDef[] = [...FULL_COLOR_TEMPLATES, ...BICOLOR_TEMPLATES];

function indexById<T extends { readonly id: string }>(items: readonly T[]): ReadonlyMap<string, T> {
  return new Map(items.map((item) => [item.id, item]));
}

const STICKER_INDEX = indexById(STICKERS);
const PATTERN_INDEX = indexById(PATTERNS);
const FRAME_INDEX = indexById(FRAMES);
const TEMPLATE_INDEX = indexById(TEMPLATES);

export function getSticker(id: string): StickerDef | undefined {
  return STICKER_INDEX.get(id);
}

export function getPattern(id: string): PatternDef | undefined {
  return PATTERN_INDEX.get(id);
}

export function getFrame(id: string): FrameDef | undefined {
  return FRAME_INDEX.get(id);
}

export function getTemplate(id: string): TemplateDef | undefined {
  return TEMPLATE_INDEX.get(id);
}

export function listStickers(category?: StickerCategory): readonly StickerDef[] {
  return category ? STICKERS.filter((s) => s.category === category) : STICKERS;
}

export interface TemplateFilter {
  readonly colorMode?: ColorMode;
  readonly rollWidthMm?: number;
}

export function listTemplates(filter: TemplateFilter = {}): readonly TemplateDef[] {
  return TEMPLATES.filter(
    (t) =>
      (filter.colorMode === undefined || t.colorMode === filter.colorMode) &&
      (filter.rollWidthMm === undefined || t.rollWidthMm === filter.rollWidthMm),
  );
}

/** Default colours for a sticker in the given mode, with any per-object overrides applied. */
export function resolveStickerPalette(
  sticker: StickerDef,
  colorMode: ColorMode,
  overrides: Readonly<Record<string, string>> = {},
): Record<string, string> {
  const base = colorMode === "bicolor_black_red" ? sticker.bicolorPalette : sticker.palette;
  const out: Record<string, string> = { ...base };
  for (const slot of Object.keys(base)) {
    const value = overrides[slot];
    if (value !== undefined) out[slot] = value;
  }
  return out;
}
