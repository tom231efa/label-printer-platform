import type { StickerDef } from "../../assets/types.ts";
import {
  BICOLOR_BLACK,
  createDefaultImageFilter,
  getModeCapabilities,
  type ImageFilterSpec,
  isAutoFitActive,
  isEffectivelyVisible,
  MONO_BLACK,
  MONO_WHITE,
  mapColorForMode,
  mapColorToBicolor,
  mapColorToMonochrome,
  normalizeHexColor,
  type SequenceSpec,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedDocument,
  type UnifiedFillPattern,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedMonoTextEffect,
  type UnifiedObject,
  type UnifiedShapeObject,
  type UnifiedSymbolObject,
  type UnifiedTableGroup,
  type UnifiedTextDecoSpec,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  editorDatetime,
  type MonoDocument,
  type MonoObject,
  type MonoSequence,
  type MonoTableGroup,
} from "../../shared-mono/index.ts";
import { sanitizeAutoFitDragBox } from "../../store/unified-text-autofit.ts";
import { isExpandableTextForEffects } from "../../store/unified-text-effects-bounds.ts";
import { resolveUnifiedObjectBoundText } from "../../store/unified-text-sizing.ts";

export interface UnifiedDataRenderContext {
  readonly row?: Record<string, string>;
  readonly sequence?: SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
  readonly strict?: boolean;
}

export interface ResolvedTextContent {
  readonly text: string;
  readonly warning: string;
}

export interface EffectiveShapeStyle {
  readonly fillColor: string;
  readonly fillPattern: UnifiedFillPattern;
  readonly patternColor: string;
  readonly patternBg: string;
  readonly strokeColor: string;
  readonly hasStroke: boolean;
}

/** Clips object opacity according to the active color mode (`1` for mono and bicolor). */
export function resolveOpacityForRender(opacity: number, colorMode: UnifiedColorMode): number {
  const caps = getModeCapabilities(colorMode);
  if (!caps.supportsOpacity) return 1;
  if (!Number.isFinite(opacity)) return 1;
  return Math.max(0, Math.min(1, opacity));
}

/** Maps a color string into the active color mode's legal palette. */
export function resolveColorForRender(
  color: string,
  colorMode: UnifiedColorMode,
  options: { allowNone?: boolean; allowWhite?: boolean; backgroundHex?: string } = {},
): string {
  if (options.allowNone && (color === "none" || color === "transparent")) {
    return "none";
  }
  return mapColorForMode(color, colorMode, options);
}

/** Clips barcode foreground color (`#000000` in mono and bicolor, arbitrary hex in full color). */
export function resolveEffectiveBarcodeColor(color: string, colorMode: UnifiedColorMode): string {
  const caps = getModeCapabilities(colorMode);
  if (caps.barcodeColorLocked) return MONO_BLACK;
  const normalized = normalizeHexColor(color);
  return normalized ? normalized.slice(0, 7) : MONO_BLACK;
}

/** Clips 1-bit monochrome text effects to `none` outside monochrome mode. */
export function resolveEffectiveMonoEffect(
  effect: UnifiedMonoTextEffect,
  colorMode: UnifiedColorMode,
): UnifiedMonoTextEffect {
  return getModeCapabilities(colorMode).supportsMonoTextEffects ? effect : "none";
}

/** Clips color text decoration (stroke/shadow) to what the active color mode permits. */
export function resolveEffectiveTextDeco(
  deco: UnifiedTextDecoSpec,
  colorMode: UnifiedColorMode,
): UnifiedTextDecoSpec {
  const caps = getModeCapabilities(colorMode);
  if (!caps.supportsColorTextStroke && !caps.supportsColorTextShadow) {
    return { ...deco, style: "none" };
  }
  let style = deco.style;
  if (!caps.supportsColorTextShadow) {
    if (style === "shadow") style = "none";
    else if (style === "shadow_outline") style = "outline";
  }
  if (!caps.supportsColorTextStroke) {
    if (style === "outline") style = "none";
    else if (style === "shadow_outline") style = "shadow";
  }
  return {
    ...deco,
    style,
    stroke_color: resolveColorForRender(deco.stroke_color, colorMode),
    shadow_color: resolveColorForRender(deco.shadow_color, colorMode),
    shadow_opacity: caps.supportsOpacity ? Math.max(0, Math.min(1, deco.shadow_opacity)) : 1,
  };
}

/** Clips image filter spec to identity when color mode does not support color filters. */
export function resolveEffectiveImageFilter(
  filter: ImageFilterSpec,
  colorMode: UnifiedColorMode,
): ImageFilterSpec {
  return getModeCapabilities(colorMode).supportsImageFilters ? filter : createDefaultImageFilter();
}

/** Resolves effective shape fill/stroke/pattern colors & flags for the active color mode. */
export function resolveEffectiveShapeStyle(
  obj: UnifiedShapeObject,
  colorMode: UnifiedColorMode,
): EffectiveShapeStyle {
  const caps = getModeCapabilities(colorMode);
  const fillColor = resolveColorForRender(obj.fill_color, colorMode, { allowNone: true });
  const rawStrokeColor = resolveColorForRender(obj.stroke_color, colorMode, { allowNone: true });
  const hasStroke = obj.stroke_width_mm > 0 && rawStrokeColor !== "none";
  const strokeColor = hasStroke ? rawStrokeColor : "none";

  let fillPattern: UnifiedFillPattern = obj.fill_pattern;
  if (obj.shape_kind === "arc" && obj.arc_kind === "open") {
    fillPattern = "none";
  } else if (!caps.supportsFillPattern) {
    fillPattern = fillColor !== "none" ? "solid" : "none";
  } else if (fillPattern === "solid" && fillColor === "none") {
    fillPattern = "none";
  }

  const patternColor = resolveColorForRender(obj.pattern_color ?? MONO_BLACK, colorMode);
  const rawPatternBg = obj.pattern_bg ?? MONO_WHITE;
  const patternBg =
    rawPatternBg === "transparent" || rawPatternBg === "none"
      ? rawPatternBg
      : resolveColorForRender(rawPatternBg, colorMode);

  return {
    fillColor,
    fillPattern,
    patternColor,
    patternBg,
    strokeColor,
    hasStroke,
  };
}

/** Resolves sticker slot colors clipped to the active color mode. */
export function resolveEffectiveStickerPalette(
  def: StickerDef,
  colorMode: UnifiedColorMode,
  overrides: Readonly<Record<string, string>>,
): Record<string, string> {
  const base = colorMode === "bicolor_black_red" ? def.bicolorPalette : def.palette;
  const merged = { ...base, ...overrides };
  if (colorMode === "full_color") return merged;

  if (colorMode === "bicolor_black_red") {
    const out: Record<string, string> = {};
    for (const [slot, value] of Object.entries(merged)) {
      out[slot] = mapColorToBicolor(value);
    }
    return out;
  }

  const out: Record<string, string> = {};
  const entries = Object.entries(merged);
  let hasBlack = false;
  for (const [slot, value] of entries) {
    const mapped = mapColorToMonochrome(value);
    if (mapped === MONO_BLACK) hasBlack = true;
    out[slot] = mapped;
  }
  if (!hasBlack && entries[0]) {
    out[entries[0][0]] = MONO_BLACK;
  }
  return out;
}

/** Resolves table border color for a given region (`outer`, `inner_h`, `inner_v`). */
export function resolveTableRegionColor(
  tableGroup: UnifiedTableGroup | null | undefined,
  region: "outer" | "inner_h" | "inner_v",
  fallbackColor: string,
  colorMode: UnifiedColorMode,
): string {
  const raw = tableGroup?.borders?.[region]?.color ?? tableGroup?.line_color ?? fallbackColor;
  return resolveColorForRender(raw, colorMode, { allowWhite: colorMode !== "monochrome" });
}

/** Matches expandable-text clip exemption; fixed frames, tables, and arc text always clip to box. */
export function isExpandableMonoText(obj: UnifiedTextObject | UnifiedDateTimeObject): boolean {
  return isExpandableTextForEffects(obj);
}

/** Resolves displayed string for `text` / `datetime` objects using `shared-mono` engines. */
export function resolveUnifiedTextContent(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  context: UnifiedDataRenderContext = {},
): ResolvedTextContent {
  const row = context.row ?? {};
  const now = context.now ?? new Date();
  if (obj.type === "datetime") {
    const monoDt = projectUnifiedDateTimeToMono(obj, "monochrome");
    const resolved = editorDatetime.resolveDateTimeText(monoDt, {
      now,
      row,
      strict: Boolean(context.strict),
    });
    return { text: resolved.text, warning: resolved.warning || "" };
  }
  const bound = resolveUnifiedObjectBoundText(obj, context);
  return { text: bound, warning: "" };
}

interface MonoBaseProjection {
  id: string;
  name: string;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  rotation: number;
  mirror_x: boolean;
  mirror_y: boolean;
  hidden: boolean;
  locked: boolean;
  edit_locked?: boolean;
  link_id?: string | null;
  table_group?: string | null;
  table_cell?: string | null;
  [key: string]: unknown;
}

function projectBaseMonoFields(obj: UnifiedObject, hidden: boolean): MonoBaseProjection {
  return {
    id: obj.id,
    name: obj.name,
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation: obj.rotation_deg,
    mirror_x: obj.flip_x,
    mirror_y: obj.flip_y,
    hidden,
    locked: obj.locked,
    ...(obj.edit_locked !== undefined ? { edit_locked: obj.edit_locked } : {}),
    ...(obj.link_id != null ? { link_id: obj.link_id } : {}),
    ...(obj.table_group != null ? { table_group: obj.table_group } : {}),
    ...(obj.table_cell != null
      ? { table_cell: `${String(obj.table_cell.row)}:${String(obj.table_cell.col)}` }
      : {}),
  };
}

function projectTextCommonFields(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  colorMode: UnifiedColorMode,
): Record<string, unknown> {
  const effColor = resolveColorForRender(obj.color, colorMode);
  const effBg = resolveColorForRender(obj.background_color, colorMode);
  const effMonoEffect = resolveEffectiveMonoEffect(obj.mono_effect, colorMode);
  const allowMonoShadow = getModeCapabilities(colorMode).supportsMonoTextEffects;
  const autoFit = isAutoFitActive(obj);
  const cleanedDrag = autoFit ? sanitizeAutoFitDragBox(obj.drag_box) : undefined;
  const effectiveDrag = cleanedDrag !== undefined ? cleanedDrag : obj.drag_box;
  return {
    font_family: obj.font_family,
    font_size_mm: obj.font_size_mm,
    bold: obj.bold,
    italic: obj.italic,
    underline: obj.underline,
    double_underline: obj.double_underline,
    strike: obj.strike,
    double_strike: obj.double_strike,
    align: obj.align,
    valign: obj.valign,
    baseline: obj.baseline,
    vertical: obj.vertical,
    line_height: obj.line_height,
    letter_spacing_mm: obj.letter_spacing_mm,
    text_scale_x: obj.text_scale_x,
    text_scale_y: obj.text_scale_y,
    text_path: obj.text_path,
    arc_degrees: obj.arc_degrees,
    arc_radius_mm: obj.arc_radius_mm,
    text_box_mode: autoFit ? "free_size" : obj.text_box_mode,
    wrap_text: autoFit ? false : obj.wrap_text,
    fix_frame_size: autoFit ? false : obj.fix_frame_size,
    keep_aspect: obj.keep_aspect,
    ...(effectiveDrag != null ? { drag_box: effectiveDrag } : {}),
    thousand_sep: obj.thousand_sep,
    color: effColor,
    invert_text: obj.invert_text,
    background_fill: obj.background_fill,
    background_color: effBg,
    text_effect: effMonoEffect,
    outline_width_mm: obj.outline_width_mm,
    shadow: allowMonoShadow ? Boolean(obj.mono_shadow) : false,
    ...(allowMonoShadow && obj.mono_shadow_x_mm !== undefined
      ? { shadow_x_mm: obj.mono_shadow_x_mm }
      : {}),
    ...(allowMonoShadow && obj.mono_shadow_y_mm !== undefined
      ? { shadow_y_mm: obj.mono_shadow_y_mm }
      : {}),
  };
}

export function projectUnifiedTextToMono(
  obj: UnifiedTextObject,
  colorMode: UnifiedColorMode,
  hidden = !obj.visible,
): MonoObject {
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "text",
    text: obj.content,
    ...(obj.content_literal ? { content_literal: true } : {}),
    ...projectTextCommonFields(obj, colorMode),
  };
}

export function projectUnifiedDateTimeToMono(
  obj: UnifiedDateTimeObject,
  colorMode: UnifiedColorMode,
  hidden = !obj.visible,
): MonoObject {
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "datetime",
    ...projectTextCommonFields(obj, colorMode),
    dt_format: obj.dt_format,
    dt_update_mode: obj.dt_update_mode,
    dt_fixed_value: obj.dt_fixed_value,
    dt_offset: obj.dt_offset,
    dt_offset_field: obj.dt_offset_field,
    dt_offset_field_unit: obj.dt_offset_field_unit,
    dt_offset_field_sign: obj.dt_offset_field_sign,
    dt_half_width: obj.dt_half_width,
  };
}

export function projectUnifiedBarcodeToMono(
  obj: UnifiedBarcodeObject,
  hidden = !obj.visible,
): MonoObject {
  const flatOptions: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(obj.options)) {
    if (v !== undefined) flatOptions[k] = v;
  }
  return {
    ...projectBaseMonoFields(obj, hidden),
    ...flatOptions,
    type: "barcode",
    text: obj.content,
    ...(obj.content_literal ? { content_literal: true } : {}),
    symbology: obj.symbology,
    size_mode: obj.size_mode,
    scale: obj.scale,
    bar_height: obj.bar_height,
    ...(obj.narrow_bar_mm !== undefined ? { narrow_bar_mm: obj.narrow_bar_mm } : {}),
    ...(obj.bar_height_mm !== undefined ? { bar_height_mm: obj.bar_height_mm } : {}),
    include_text: obj.include_text,
  };
}

export function projectUnifiedImageToMono(
  obj: UnifiedImageObject,
  hidden = !obj.visible,
): MonoObject {
  const crop = {
    x: obj.crop_rect.x,
    y: obj.crop_rect.y,
    width: obj.crop_rect.w,
    height: obj.crop_rect.h,
  };
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "image",
    source: obj.inline_source ?? obj.asset_id ?? "",
    fit: obj.fit,
    transparent_bg: obj.transparent_bg,
    crop,
  };
}

export function projectUnifiedShapeToMono(
  obj: UnifiedShapeObject,
  colorMode: UnifiedColorMode,
  hidden = !obj.visible,
): MonoObject {
  const style = resolveEffectiveShapeStyle(obj, colorMode);
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: obj.shape_kind,
    radius_mm: obj.radius_mm,
    ...(obj.radius_y_mm !== undefined ? { radius_y_mm: obj.radius_y_mm } : {}),
    sides: obj.sides,
    star: obj.star,
    star_ratio: obj.star_ratio,
    arc_kind: obj.arc_kind,
    start_angle: obj.start_angle,
    end_angle: obj.end_angle,
    fill: style.fillColor,
    fill_pattern: style.fillPattern,
    pattern_color: style.patternColor,
    pattern_bg: style.patternBg,
    ...(obj.pattern_spacing_mm !== undefined ? { pattern_spacing_mm: obj.pattern_spacing_mm } : {}),
    stroke: style.hasStroke ? style.strokeColor : "none",
    stroke_mm: obj.stroke_width_mm,
    line_style: obj.line_style,
  };
}

export function projectUnifiedLineToMono(
  obj: UnifiedLineObject,
  colorMode: UnifiedColorMode,
  hidden = !obj.visible,
): MonoObject {
  const strokeColor = resolveColorForRender(obj.stroke_color, colorMode);
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "line",
    stroke: strokeColor,
    fill: "none",
    stroke_mm: obj.stroke_width_mm,
    line_style: obj.line_style,
    line_start_cap: obj.start_cap,
    line_end_cap: obj.end_cap,
    cap_angle: obj.cap_angle,
    cap_length_mm: obj.cap_length_mm,
  };
}

export function projectUnifiedSymbolToMono(
  obj: UnifiedSymbolObject,
  hidden = !obj.visible,
): MonoObject {
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "symbol",
    symbol_id: obj.symbol_id,
  };
}

export function projectUnifiedFrameToMono(
  obj: UnifiedFrameObject,
  hidden = !obj.visible,
): MonoObject {
  return {
    ...projectBaseMonoFields(obj, hidden),
    type: "frame",
    frame_id: obj.frame_id,
    stroke_mm: obj.stroke_mm,
    ...(obj.corner_mm !== undefined ? { corner_mm: obj.corner_mm } : {}),
  };
}

/**
 * Projects any v3 `UnifiedObject` (except `sticker`, which has no monochrome v1 equivalent)
 * into the exact `MonoObject` representation expected by `shared-mono` drawing routines.
 */
export function projectUnifiedObjectToMono(
  obj: UnifiedObject,
  colorMode: UnifiedColorMode,
  options: { hidden?: boolean } = {},
): MonoObject | null {
  const hidden = options.hidden ?? !obj.visible;
  switch (obj.type) {
    case "text":
      return projectUnifiedTextToMono(obj, colorMode, hidden);
    case "datetime":
      return projectUnifiedDateTimeToMono(obj, colorMode, hidden);
    case "barcode":
      return projectUnifiedBarcodeToMono(obj, hidden);
    case "image":
      return projectUnifiedImageToMono(obj, hidden);
    case "shape":
      return projectUnifiedShapeToMono(obj, colorMode, hidden);
    case "line":
      return projectUnifiedLineToMono(obj, colorMode, hidden);
    case "symbol":
      return projectUnifiedSymbolToMono(obj, hidden);
    case "frame":
      return projectUnifiedFrameToMono(obj, hidden);
    case "sticker":
      return null;
  }
}

/** Projects v3 `UnifiedTableGroup[]` into `MonoTableGroup[]` for `tableGridGeometryMap`. */
export function projectUnifiedTableGroupsToMono(
  tableGroups: readonly UnifiedTableGroup[],
): MonoTableGroup[] {
  return tableGroups.map((t) => {
    const fallbackStyle = (t.line_style === "double" ? "solid" : t.line_style) as NonNullable<
      MonoTableGroup["line_style"]
    >;
    const fallbackSpec = { style: fallbackStyle, width_mm: t.line_width_mm };
    return {
      id: t.id,
      rows: t.rows,
      columns: t.columns,
      x_mm: t.x_mm,
      y_mm: t.y_mm,
      width_mm: t.width_mm,
      height_mm: t.height_mm,
      font_size_mm: t.font_size_mm,
      line_width_mm: t.line_width_mm,
      line_style: fallbackStyle,
      padding_mm: t.padding_mm,
      ...(t.lock_table_size !== undefined ? { lock_table_size: t.lock_table_size } : {}),
      ...(t.lock_cell_size !== undefined ? { lock_cell_size: t.lock_cell_size } : {}),
      ...(t.borders
        ? {
            borders: {
              outer: t.borders.outer
                ? { style: t.borders.outer.style, width_mm: t.borders.outer.width_mm }
                : fallbackSpec,
              inner_h: t.borders.inner_h
                ? { style: t.borders.inner_h.style, width_mm: t.borders.inner_h.width_mm }
                : fallbackSpec,
              inner_v: t.borders.inner_v
                ? { style: t.borders.inner_v.style, width_mm: t.borders.inner_v.width_mm }
                : fallbackSpec,
            },
          }
        : {}),
      cells: t.cells.map((c) => ({
        row: c.row,
        col: c.col,
        rowspan: c.rowspan,
        colspan: c.colspan,
        text: c.text,
        kind: c.kind,
      })),
    };
  });
}

/** Projects visible v3 document objects & table groups into `MonoDocument` view. */
export function projectUnifiedDocumentToMono(doc: UnifiedDocument): MonoDocument {
  const tableColorById = new Map<string, string>();
  for (const t of doc.table_groups) {
    if (t.line_color) {
      tableColorById.set(
        t.id,
        resolveColorForRender(t.line_color, doc.color_mode, {
          allowWhite: doc.color_mode !== "monochrome",
        }),
      );
    }
  }

  const monoObjects: MonoObject[] = [];
  for (const obj of doc.objects) {
    const visible = isEffectivelyVisible(doc, obj);
    const projected = projectUnifiedObjectToMono(obj, doc.color_mode, { hidden: !visible });
    if (!projected) continue;
    if (obj.type === "shape" && obj.shape_kind === "rect" && obj.table_group) {
      const overrideColor = tableColorById.get(obj.table_group);
      if (overrideColor) projected.stroke = overrideColor;
    }
    monoObjects.push(projected);
  }

  return {
    schema_version: 1,
    width_mm: doc.canvas.width_mm,
    height_mm: doc.canvas.height_mm,
    dpi: doc.canvas.dpi,
    type_id: doc.canvas.type_id,
    orientation: doc.canvas.orientation,
    length_mode: doc.canvas.length_mode,
    margins_mm: { ...doc.canvas.margins_mm },
    margin_uniform: doc.canvas.margin_uniform,
    mirror_output: doc.mirror_output,
    sequence: doc.sequence as unknown as MonoSequence,
    objects: monoObjects,
    table_groups: projectUnifiedTableGroupsToMono(doc.table_groups),
    guides: doc.guides.map((g) => ({ ...g })),
    guide_regions: doc.guide_regions.map((r) => ({ ...r })),
  };
}

/** Formats `#RRGGBB` + opacity `0..1` into a CSS `rgba(...)` string for Canvas2D shadowColor. */
export function hexWithOpacity(hex: string, opacity: number): string {
  const norm = normalizeHexColor(hex) ?? BICOLOR_BLACK;
  const clamped = Math.max(0, Math.min(1, Number.isFinite(opacity) ? opacity : 1));
  if (clamped >= 1) return norm.slice(0, 7);
  const r = Number.parseInt(norm.slice(1, 3), 16);
  const g = Number.parseInt(norm.slice(3, 5), 16);
  const b = Number.parseInt(norm.slice(5, 7), 16);
  return `rgba(${String(r)},${String(g)},${String(b)},${clamped.toFixed(3)})`;
}
