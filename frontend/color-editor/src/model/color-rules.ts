import {
  type ColorDowngradeOptions,
  type ColorModeTransformResult,
  compareColorModes,
  type DowngradeAffectedObject,
  type DowngradeImpactCategory,
  type DowngradeImpactReport,
  type DowngradeReasonCode,
  isColorAllowedInMode,
  MONO_BLACK,
  MONO_WHITE,
  mapColorForMode,
  mapColorToBicolor,
  mapColorToMonochrome,
  relativeLuminance,
} from "./color-mode-capabilities.ts";
import { BICOLOR_BLACK, BICOLOR_WHITE, normalizeHexColor, parseColorRgba } from "./color-ops.ts";
import { isIdentityFilter } from "./filters.ts";
import { createDefaultImageFilter } from "./schema.ts";
import { normalizeContiguousZBands, pruneEmptyGroups } from "./unified-groups.ts";
import {
  UNIFIED_MAX_STICKER_PALETTE_SLOTS,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableGroup,
} from "./unified-schema.ts";

export {
  COLOR_MODE_RANK,
  type ColorDowngradeOptions,
  type ColorModeCapabilities,
  type ColorModeTransformResult,
  type ColorModeTransition,
  compareColorModes,
  type DowngradeAffectedObject,
  type DowngradeImpactCategory,
  type DowngradeImpactReport,
  type DowngradeReasonCode,
  getAllowedPaletteForMode,
  getModeCapabilities,
  isColorAllowedInMode,
  MONO_BLACK,
  MONO_PALETTE,
  MONO_WHITE,
  type MonoHex,
  mapColorForMode,
  mapColorToBicolor,
  mapColorToMonochrome,
} from "./color-mode-capabilities.ts";

const cloneUnifiedDoc = (doc: UnifiedDocument): UnifiedDocument =>
  JSON.parse(JSON.stringify(doc)) as UnifiedDocument;

function inspectObjectForTarget(
  obj: UnifiedObject,
  sourceMode: UnifiedColorMode,
  targetMode: UnifiedColorMode,
  options: ColorDowngradeOptions,
): DowngradeReasonCode[] {
  const reasons = new Set<DowngradeReasonCode>();
  if (targetMode !== "full_color" && obj.opacity < 1) reasons.add("opacity_not_opaque");

  switch (obj.type) {
    case "sticker":
      if (targetMode === "monochrome") {
        reasons.add("unsupported_in_mode");
      } else if (targetMode === "bicolor_black_red") {
        const entries = Object.entries(obj.palette_overrides);
        const defaults = options.stickerDefaultPalette?.(obj.sticker_id);
        if (defaults) {
          for (const [slot, defColor] of Object.entries(defaults)) {
            if (!isColorAllowedInMode(obj.palette_overrides[slot] ?? defColor, targetMode)) {
              reasons.add("sticker_palette_color");
            }
          }
        } else if (entries.length === 0 && sourceMode === "full_color") {
          reasons.add("sticker_palette_color");
        }
        if (entries.some(([, c]) => !isColorAllowedInMode(c, targetMode))) {
          reasons.add("sticker_palette_color");
        }
      }
      break;

    case "image":
      if (!isIdentityFilter(obj.filter)) reasons.add("image_filter_active");
      if (
        targetMode === "monochrome" &&
        sourceMode !== "monochrome" &&
        !options.grayscaleImageIds?.has(obj.id)
      ) {
        reasons.add("image_color_content");
      } else if (
        targetMode === "bicolor_black_red" &&
        sourceMode === "full_color" &&
        !options.bicolorSafeImageIds?.has(obj.id)
      ) {
        reasons.add("image_color_content");
      }
      break;

    case "text":
    case "datetime":
      if (!isColorAllowedInMode(obj.color, targetMode)) reasons.add("color_out_of_palette");
      if (
        obj.background_fill === "solid" &&
        !isColorAllowedInMode(obj.background_color, targetMode)
      ) {
        reasons.add("color_out_of_palette");
      }
      if (targetMode === "monochrome" && obj.color_deco.style !== "none") {
        reasons.add("text_deco_unsupported");
      } else if (targetMode === "bicolor_black_red") {
        if (obj.color_deco.style === "shadow" || obj.color_deco.style === "shadow_outline") {
          reasons.add("text_shadow_unsupported");
        }
        if (
          (obj.color_deco.style === "outline" || obj.color_deco.style === "shadow_outline") &&
          !isColorAllowedInMode(obj.color_deco.stroke_color, targetMode)
        ) {
          reasons.add("color_out_of_palette");
        }
      }
      break;

    case "barcode":
      if (!isColorAllowedInMode(obj.color, targetMode, { barcodeOnly: true })) {
        reasons.add("color_out_of_palette");
      }
      break;

    case "shape":
      if (!isColorAllowedInMode(obj.fill_color, targetMode, { allowNone: true }))
        reasons.add("color_out_of_palette");
      if (
        obj.stroke_width_mm > 0 &&
        !isColorAllowedInMode(obj.stroke_color, targetMode, { allowNone: true })
      ) {
        reasons.add("color_out_of_palette");
      }
      if (obj.pattern_color && !isColorAllowedInMode(obj.pattern_color, targetMode))
        reasons.add("color_out_of_palette");
      if (
        obj.pattern_bg &&
        obj.pattern_bg !== "transparent" &&
        obj.pattern_bg !== "none" &&
        !isColorAllowedInMode(obj.pattern_bg, targetMode)
      ) {
        reasons.add("color_out_of_palette");
      }
      break;

    case "line":
      if (!isColorAllowedInMode(obj.stroke_color, targetMode)) reasons.add("color_out_of_palette");
      break;

    case "symbol":
    case "frame":
      if (!isColorAllowedInMode(obj.color, targetMode)) reasons.add("color_out_of_palette");
      break;
  }

  return Array.from(reasons);
}

function isTableMetadataAffected(table: UnifiedTableGroup, targetMode: UnifiedColorMode): boolean {
  if (table.line_color && !isColorAllowedInMode(table.line_color, targetMode)) return true;
  if (!table.borders) return false;
  return [table.borders.outer, table.borders.inner_h, table.borders.inner_v].some((spec) =>
    Boolean(spec?.color && !isColorAllowedInMode(spec.color, targetMode)),
  );
}

/** Pure downgrade impact analyzer covering all 3 downgrade directions with zero-impact short-circuit. */
export function analyzeDowngradeImpact(
  doc: UnifiedDocument,
  targetMode: UnifiedColorMode,
  options: ColorDowngradeOptions = {},
): DowngradeImpactReport {
  const transition = compareColorModes(doc.color_mode, targetMode);
  if (transition !== "downgrade") {
    return {
      fromMode: doc.color_mode,
      toMode: targetMode,
      transition,
      isDowngrade: false,
      requiresConfirmation: false,
      totalAffected: 0,
      backgroundAffected: false,
      backgroundCategory: null,
      pageFrameAffected: false,
      affectedObjects: [],
      affectedTableIds: [],
      countsByCategory: {},
    };
  }

  const counts: Partial<Record<DowngradeImpactCategory, number>> = {};
  const inc = (cat: DowngradeImpactCategory): void => {
    counts[cat] = (counts[cat] ?? 0) + 1;
  };

  let backgroundAffected = false;
  let backgroundCategory: DowngradeImpactReport["backgroundCategory"] = null;
  if (doc.background.kind === "image") {
    backgroundAffected = true;
    backgroundCategory = "background_image";
  } else if (
    doc.background.kind === "pattern" &&
    (targetMode === "monochrome" ||
      !isColorAllowedInMode(doc.background.primary_color, targetMode) ||
      !isColorAllowedInMode(doc.background.secondary_color, targetMode))
  ) {
    backgroundAffected = true;
    backgroundCategory = "background_pattern";
  } else if (
    doc.background.kind === "color" &&
    (targetMode === "monochrome"
      ? normalizeHexColor(doc.background.color) !== MONO_WHITE
      : !isColorAllowedInMode(doc.background.color, targetMode))
  ) {
    backgroundAffected = true;
    backgroundCategory = "background_color";
  }
  if (backgroundCategory) inc(backgroundCategory);

  const pageFrameAffected =
    doc.page_frame !== null &&
    (!isColorAllowedInMode(doc.page_frame.primary_color, targetMode) ||
      !isColorAllowedInMode(doc.page_frame.secondary_color, targetMode));
  if (pageFrameAffected) inc("page_frame");

  const affectedObjects: DowngradeAffectedObject[] = [];
  const affectedTableSet = new Set<string>(
    doc.table_groups.filter((t) => isTableMetadataAffected(t, targetMode)).map((t) => t.id),
  );

  for (const obj of doc.objects) {
    const reasons = inspectObjectForTarget(obj, doc.color_mode, targetMode, options);
    if (reasons.length === 0) continue;
    if (obj.table_group) {
      affectedTableSet.add(obj.table_group);
    } else {
      affectedObjects.push({ id: obj.id, type: obj.type, category: obj.type, reasons });
      inc(obj.type);
    }
  }

  const affectedTableIds = Array.from(affectedTableSet);
  if (affectedTableIds.length > 0) counts.table = affectedTableIds.length;

  const totalAffected =
    (backgroundAffected ? 1 : 0) +
    (pageFrameAffected ? 1 : 0) +
    affectedObjects.length +
    affectedTableIds.length;

  return {
    fromMode: doc.color_mode,
    toMode: targetMode,
    transition,
    isDowngrade: true,
    requiresConfirmation: totalAffected > 0,
    totalAffected,
    backgroundAffected,
    backgroundCategory,
    pageFrameAffected,
    affectedObjects,
    affectedTableIds,
    countsByCategory: counts,
  };
}

function normalizePrintPrefsForMode(doc: UnifiedDocument, targetMode: UnifiedColorMode): void {
  if (targetMode === "bicolor_black_red" && doc.print_prefs.cut_mode === "half") {
    doc.print_prefs.cut_mode = "full";
  } else if (targetMode === "full_color" && doc.print_prefs.cut_mode === "none") {
    doc.print_prefs.cut_mode = "full";
  }
}

function colorLuminance(color: string): number {
  const rgba = parseColorRgba(color);
  return rgba ? relativeLuminance(rgba.r, rgba.g, rgba.b) : 0;
}

const STICKER_MONO_CONTRAST_EPSILON = 0.08;
const STICKER_MONO_MIN_HIGHLIGHT_LUM = 0.15;
const STICKER_MONO_TOP_BAND_EPSILON = 0.02;

function mapStickerPaletteToMonochrome(
  entries: ReadonlyArray<readonly [string, string]>,
): Record<string, string> {
  const nextOverrides: Record<string, string> = {};
  if (entries.length === 0) {
    nextOverrides.primary = MONO_BLACK;
    return nextOverrides;
  }

  let hasBlack = false;
  let hasWhite = false;
  const scored: Array<{ readonly slot: string; readonly lum: number }> = [];
  for (const [slot, color] of entries) {
    const mapped = mapColorToMonochrome(color);
    if (mapped === MONO_BLACK) hasBlack = true;
    else hasWhite = true;
    nextOverrides[slot] = mapped;
    scored.push({ slot, lum: colorLuminance(color) });
  }

  if (!hasBlack && scored[0]) {
    let darkest = scored[0];
    for (const item of scored) {
      if (item.lum < darkest.lum) darkest = item;
    }
    nextOverrides[darkest.slot] = MONO_BLACK;
  } else if (!hasWhite && scored.length >= 2) {
    const minLum = Math.min(...scored.map((s) => s.lum));
    const nonOutline = scored.filter((s) => s.slot !== "outline");
    const candidates = nonOutline.length > 0 ? nonOutline : scored;
    const maxLum = Math.max(...candidates.map((s) => s.lum));
    if (
      maxLum - minLum >= STICKER_MONO_CONTRAST_EPSILON &&
      maxLum > STICKER_MONO_MIN_HIGHLIGHT_LUM
    ) {
      const toWhite = candidates.filter((s) => maxLum - s.lum <= STICKER_MONO_TOP_BAND_EPSILON);
      if (toWhite.length < scored.length) {
        for (const item of toWhite) {
          nextOverrides[item.slot] = MONO_WHITE;
        }
      }
    }
  }
  return nextOverrides;
}

function convertObjectForMode(
  obj: UnifiedObject,
  targetMode: UnifiedColorMode,
  options: ColorDowngradeOptions,
): void {
  if (targetMode !== "full_color") obj.opacity = 1;

  switch (obj.type) {
    case "sticker": {
      const sourceSlots = {
        ...(options.stickerDefaultPalette?.(obj.sticker_id) ?? {}),
        ...obj.palette_overrides,
      };
      const entries = Object.entries(sourceSlots).slice(0, UNIFIED_MAX_STICKER_PALETTE_SLOTS);
      if (targetMode === "monochrome") {
        obj.palette_overrides = mapStickerPaletteToMonochrome(entries);
      } else if (targetMode === "bicolor_black_red") {
        const nextOverrides: Record<string, string> = {};
        for (const [slot, color] of entries) nextOverrides[slot] = mapColorToBicolor(color);
        if (entries.length === 0) nextOverrides.primary = BICOLOR_BLACK;
        obj.palette_overrides = nextOverrides;
      } else {
        obj.palette_overrides = {};
      }
      break;
    }

    case "image":
      obj.filter = createDefaultImageFilter();
      if (targetMode === "bicolor_black_red") obj.bicolor_mode = "dither";
      break;

    case "text":
    case "datetime": {
      obj.background_color =
        obj.background_fill === "solid"
          ? mapColorForMode(obj.background_color, targetMode)
          : MONO_WHITE;
      const bgContext = obj.invert_text
        ? MONO_BLACK
        : obj.background_fill === "solid"
          ? obj.background_color
          : MONO_WHITE;
      obj.color = mapColorForMode(obj.color, targetMode, {
        backgroundHex: bgContext,
        allowWhite: bgContext !== MONO_WHITE || obj.invert_text,
      });
      if (targetMode === "monochrome") {
        if (
          (obj.color_deco.style === "outline" || obj.color_deco.style === "shadow_outline") &&
          obj.mono_effect === "none"
        ) {
          obj.mono_effect = "outline";
        }
        obj.color_deco.style = "none";
        obj.color_deco.stroke_color = MONO_BLACK;
        obj.color_deco.shadow_color = MONO_BLACK;
      } else if (targetMode === "bicolor_black_red") {
        if (obj.color_deco.style === "shadow") obj.color_deco.style = "none";
        else if (obj.color_deco.style === "shadow_outline") obj.color_deco.style = "outline";
        obj.color_deco.stroke_color = mapColorToBicolor(obj.color_deco.stroke_color);
        obj.color_deco.shadow_color = BICOLOR_BLACK;
      }
      break;
    }

    case "barcode":
      if (targetMode !== "full_color") obj.color = MONO_BLACK;
      break;

    case "shape":
      obj.fill_color = mapColorForMode(obj.fill_color, targetMode, { allowNone: true });
      obj.stroke_color =
        obj.stroke_width_mm > 0
          ? mapColorForMode(obj.stroke_color, targetMode, {
              allowNone: true,
              allowWhite: obj.fill_color === MONO_BLACK,
            })
          : obj.stroke_color !== "none"
            ? mapColorForMode(obj.stroke_color, targetMode)
            : "none";
      if (obj.pattern_color)
        obj.pattern_color = mapColorForMode(obj.pattern_color, targetMode, { allowWhite: false });
      if (obj.pattern_bg && obj.pattern_bg !== "transparent" && obj.pattern_bg !== "none") {
        obj.pattern_bg = mapColorForMode(obj.pattern_bg, targetMode);
      }
      break;

    case "line":
      obj.stroke_color = mapColorForMode(obj.stroke_color, targetMode, { allowWhite: false });
      break;

    case "symbol":
    case "frame":
      obj.color = mapColorForMode(obj.color, targetMode, { allowWhite: false });
      break;
  }
}

function convertTableForMode(table: UnifiedTableGroup, targetMode: UnifiedColorMode): void {
  if (table.line_color)
    table.line_color = mapColorForMode(table.line_color, targetMode, { allowWhite: false });
  if (!table.borders) return;
  for (const spec of [table.borders.outer, table.borders.inner_h, table.borders.inner_v]) {
    if (spec?.color) spec.color = mapColorForMode(spec.color, targetMode, { allowWhite: false });
  }
}

/** Pure color-mode transition ("转换" action on downgrade, lossless switch on upgrade). */
export function convertDocumentToColorMode(
  doc: UnifiedDocument,
  targetMode: UnifiedColorMode,
  options: ColorDowngradeOptions = {},
): ColorModeTransformResult {
  const impact = analyzeDowngradeImpact(doc, targetMode, options);
  const next = cloneUnifiedDoc(doc);
  next.color_mode = targetMode;
  normalizePrintPrefsForMode(next, targetMode);

  if (impact.transition !== "downgrade") {
    return {
      document: next,
      impact,
      removedObjectIds: [],
      convertedObjectIds: [],
      prunedGroupIds: [],
    };
  }

  if (targetMode === "monochrome") {
    next.background = { kind: "color", color: MONO_WHITE };
  } else if (targetMode === "bicolor_black_red") {
    if (next.background.kind === "image") next.background = { kind: "color", color: BICOLOR_WHITE };
    else if (next.background.kind === "pattern") {
      next.background.primary_color = mapColorToBicolor(next.background.primary_color);
      next.background.secondary_color = mapColorToBicolor(next.background.secondary_color);
    } else {
      next.background.color = mapColorToBicolor(next.background.color);
    }
  }

  if (next.page_frame !== null) {
    if (targetMode === "monochrome") {
      next.page_frame.primary_color = mapColorToMonochrome(next.page_frame.primary_color, {
        allowWhite: false,
      });
      next.page_frame.secondary_color = mapColorToMonochrome(next.page_frame.secondary_color);
    } else if (targetMode === "bicolor_black_red") {
      next.page_frame.primary_color = mapColorToBicolor(next.page_frame.primary_color);
      next.page_frame.secondary_color = mapColorToBicolor(next.page_frame.secondary_color);
    }
  }

  const affectedIds = new Set(impact.affectedObjects.map((o) => o.id));
  const affectedTables = new Set(impact.affectedTableIds);
  const convertedObjectIds: string[] = [];

  for (const table of next.table_groups) {
    if (affectedTables.has(table.id)) convertTableForMode(table, targetMode);
  }
  for (const obj of next.objects) {
    if (affectedIds.has(obj.id) || (obj.table_group && affectedTables.has(obj.table_group))) {
      convertObjectForMode(obj, targetMode, options);
      convertedObjectIds.push(obj.id);
    }
  }

  return { document: next, impact, removedObjectIds: [], convertedObjectIds, prunedGroupIds: [] };
}

/** Pure color-mode downgrade ("删除彩色元素" action, strict Option A semantics). */
export function removeColorElementsForMode(
  doc: UnifiedDocument,
  targetMode: UnifiedColorMode,
  options: ColorDowngradeOptions = {},
): ColorModeTransformResult {
  const impact = analyzeDowngradeImpact(doc, targetMode, options);
  const next = cloneUnifiedDoc(doc);
  next.color_mode = targetMode;
  normalizePrintPrefsForMode(next, targetMode);

  if (impact.transition !== "downgrade") {
    return {
      document: next,
      impact,
      removedObjectIds: [],
      convertedObjectIds: [],
      prunedGroupIds: [],
    };
  }

  if (impact.backgroundAffected) next.background = { kind: "color", color: MONO_WHITE };
  if (impact.pageFrameAffected) next.page_frame = null;

  const toDelete = new Set(impact.affectedObjects.map((o) => o.id));
  const affectedTables = new Set(impact.affectedTableIds);
  const removedObjectIds: string[] = [];
  const convertedObjectIds: string[] = [];

  for (const table of next.table_groups) {
    if (affectedTables.has(table.id)) convertTableForMode(table, targetMode);
  }

  const keptObjects: UnifiedObject[] = [];
  for (const obj of next.objects) {
    if (toDelete.has(obj.id)) {
      removedObjectIds.push(obj.id);
      continue;
    }
    if (obj.table_group && affectedTables.has(obj.table_group)) {
      convertObjectForMode(obj, targetMode, options);
      convertedObjectIds.push(obj.id);
    }
    keptObjects.push(obj);
  }

  const prevIds = new Set(next.groups.map((g) => g.id));
  const prunedGroups = pruneEmptyGroups(next.groups, keptObjects);
  const keptIds = new Set(prunedGroups.map((g) => g.id));
  next.groups = prunedGroups;
  next.objects = normalizeContiguousZBands(prunedGroups, keptObjects);

  return {
    document: next,
    impact,
    removedObjectIds,
    convertedObjectIds,
    prunedGroupIds: Array.from(prevIds).filter((id) => !keptIds.has(id)),
  };
}
