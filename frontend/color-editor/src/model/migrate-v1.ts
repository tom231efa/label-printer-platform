import { parseLabelShape } from "./label-shape.ts";
import {
  boolVal,
  clamp,
  extractBarcodeOptions,
  intVal,
  migrateCropRect,
  migrateDateTimeOffset,
  migrateGuideRegions,
  migrateGuides,
  migrateMonoImageSettings,
  migrateSequence,
  migrateTableGroups,
  monoColorOrNone,
  monoHex,
  normalizeRotationDeg,
  numVal,
  parseTableCellRef,
  pickEnum,
  sanitizeId,
  sanitizeName,
  sanitizeNoCtrl,
  strVal,
  textBoxPresetFlags,
} from "./migrate-v1-extras.ts";
import {
  createDefaultImageFilter,
  createDefaultPrintPrefs,
  IMAGE_FIT_MODES,
  type ImageFitMode,
} from "./schema.ts";
import { normalizeContiguousZBands, pruneEmptyGroups } from "./unified-groups.ts";
import {
  createDefaultUnifiedTextDeco,
  inferMarginPreset,
  UNIFIED_ARC_KINDS,
  UNIFIED_DATETIME_OFFSET_UNITS,
  UNIFIED_DATETIME_UPDATE_MODES,
  UNIFIED_DOCUMENT_SCHEMA_VERSION,
  UNIFIED_FILL_PATTERNS,
  UNIFIED_LINE_CAPS,
  UNIFIED_LINE_STYLES,
  UNIFIED_MONO_FRAME_IDS,
  UNIFIED_MONO_TEXT_EFFECTS,
  UNIFIED_OBJECT_DEFAULT_NAMES,
  UNIFIED_TEXT_ALIGNS,
  UNIFIED_TEXT_BASELINES,
  UNIFIED_TEXT_BG_FILLS,
  UNIFIED_TEXT_BOX_MODES,
  UNIFIED_TEXT_PATHS,
  UNIFIED_TEXT_VALIGNS,
  type UnifiedDocument,
  type UnifiedFillPattern,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedObjectBase,
  type UnifiedObjectType,
  type UnifiedShapeKind,
  type UnifiedTextBoxMode,
  type UnifiedTextCommonFields,
  type UnifiedTextDragBoxSpec,
} from "./unified-schema.ts";
import { isFiniteNumber, isRecord } from "./validation-objects.ts";

const V1_SHAPE_TYPES = new Set(["rect", "ellipse", "polygon", "arc"]);
const MM_PER_INCH = 25.4;

export function isV1Document(raw: unknown): raw is Record<string, unknown> {
  return isRecord(raw) && raw.schema_version === 1 && Array.isArray(raw.objects);
}

function isQuarterTurnAngle(deg: number): boolean {
  const nearest = Math.round(deg / 90) * 90;
  return Math.abs(deg - nearest) < 1e-4;
}

function migrateTextCommon(
  o: Record<string, unknown>,
  defaultMode: UnifiedTextBoxMode,
  defaultFontMm: number,
): UnifiedTextCommonFields {
  const boxMode = pickEnum(UNIFIED_TEXT_BOX_MODES, o.text_box_mode, defaultMode);
  const preset = textBoxPresetFlags(boxMode);
  const effect = pickEnum(
    UNIFIED_MONO_TEXT_EFFECTS,
    o.text_effect,
    o.shadow === true ? "shadow" : "none",
  );
  const textPath = pickEnum(UNIFIED_TEXT_PATHS, o.text_path, "straight");

  let dragBox: UnifiedTextDragBoxSpec | null = null;
  if (isRecord(o.drag_box)) {
    dragBox = {};
    if (isFiniteNumber(o.drag_box.max_font_size_mm))
      dragBox.max_font_size_mm = o.drag_box.max_font_size_mm;
    if (isFiniteNumber(o.drag_box.max_text_width_mm))
      dragBox.max_text_width_mm = o.drag_box.max_text_width_mm;
    if (isFiniteNumber(o.drag_box.max_char_spacing_mm))
      dragBox.max_char_spacing_mm = o.drag_box.max_char_spacing_mm;
    if (typeof o.drag_box.variable_length === "boolean")
      dragBox.variable_length = o.drag_box.variable_length;
  }

  // Legacy `web/editor-text.js:53-70` (`resolveColors`): inverted text defaults to solid black
  // background unless `background_fill === 'transparent'`, and replaces omitted/white background
  // color with `#000000`.
  const invertText = Boolean(o.invert_text);
  const backgroundFill = pickEnum(
    UNIFIED_TEXT_BG_FILLS,
    o.background_fill,
    invertText ? "solid" : "transparent",
  );
  const rawBgColor = monoHex(o.background_color, invertText ? "#000000" : "#FFFFFF");
  const backgroundColor = invertText && rawBgColor === "#FFFFFF" ? "#000000" : rawBgColor;

  const rawArcDeg = numVal(o.arc_degrees, 120);
  const common: UnifiedTextCommonFields = {
    font_family:
      typeof o.font_family === "string" && o.font_family.trim().length > 0
        ? o.font_family.slice(0, 200)
        : "Microsoft YaHei",
    font_size_mm:
      isFiniteNumber(o.font_size_mm) && o.font_size_mm > 0 && o.font_size_mm <= 200
        ? o.font_size_mm
        : defaultFontMm,
    bold: Boolean(o.bold),
    italic: Boolean(o.italic),
    underline: Boolean(o.underline),
    double_underline: Boolean(o.double_underline),
    strike: Boolean(o.strike),
    double_strike: Boolean(o.double_strike),
    // Legacy `web/editor-text.js:233` centers arc text when `align` is omitted.
    align: pickEnum(UNIFIED_TEXT_ALIGNS, o.align, textPath === "arc" ? "center" : "left"),
    valign: pickEnum(UNIFIED_TEXT_VALIGNS, o.valign, "top"),
    baseline: pickEnum(UNIFIED_TEXT_BASELINES, o.baseline, "standard"),
    vertical: Boolean(o.vertical),
    // Legacy `web/editor-text-layout.js:233` treats falsy/0 `line_height` as `1.2`.
    line_height:
      isFiniteNumber(o.line_height) && o.line_height > 0 ? clamp(o.line_height, 0.5, 5) : 1.2,
    letter_spacing_mm: numVal(o.letter_spacing_mm, 0, -50, 200),
    text_scale_x: numVal(o.text_scale_x, 1, 0.1, 4),
    text_scale_y: numVal(o.text_scale_y, 1, 0.1, 4),
    text_path: textPath,
    arc_degrees: Math.abs(rawArcDeg) >= 1 && Math.abs(rawArcDeg) <= 330 ? rawArcDeg : 120,
    arc_radius_mm:
      isFiniteNumber(o.arc_radius_mm) && o.arc_radius_mm > 0 && o.arc_radius_mm <= 1000
        ? o.arc_radius_mm
        : 12,
    text_box_mode: boxMode,
    wrap_text: boolVal(o.wrap_text, preset.wrap_text),
    // Legacy `web/editor-canvas.js:284-287` treats omitted `fix_frame_size` as falsy so
    // `drag_box.variable_length` remains unclipped even on `clip`/`fixed_frame*` modes.
    fix_frame_size: boolVal(
      o.fix_frame_size,
      dragBox?.variable_length ? false : preset.fix_frame_size,
    ),
    keep_aspect: o.keep_aspect !== false,
    drag_box: dragBox,
    thousand_sep: Boolean(o.thousand_sep),
    color: monoHex(o.color, "#000000"),
    invert_text: invertText,
    background_fill: backgroundFill,
    background_color: backgroundColor,
    mono_effect: effect,
    outline_width_mm: numVal(o.outline_width_mm, 0.3, 0.1, 2),
    color_deco: createDefaultUnifiedTextDeco(),
  };

  if (o.shadow === true) common.mono_shadow = true;
  if (isFiniteNumber(o.shadow_x_mm)) common.mono_shadow_x_mm = o.shadow_x_mm;
  if (isFiniteNumber(o.shadow_y_mm)) common.mono_shadow_y_mm = o.shadow_y_mm;
  return common;
}

function migrateV1Object(
  o: Record<string, unknown>,
  index: number,
  docDpi: number,
  ensureGroup: (rawGroupId: string) => string,
): UnifiedObject | null {
  const rawType = typeof o.type === "string" ? o.type : "";
  const mappedType: UnifiedObjectType | null = V1_SHAPE_TYPES.has(rawType)
    ? "shape"
    : rawType === "text" ||
        rawType === "datetime" ||
        rawType === "barcode" ||
        rawType === "image" ||
        rawType === "line" ||
        rawType === "symbol" ||
        rawType === "frame"
      ? rawType
      : null;
  if (!mappedType) return null;

  const tableGroup =
    typeof o.table_group === "string" && o.table_group
      ? sanitizeId(o.table_group, o.table_group)
      : null;
  const tableCell = parseTableCellRef(o.table_cell);
  const rawGroupId =
    typeof o.group_id === "string" && o.group_id && o.group_id !== o.table_group
      ? o.group_id
      : null;

  const linkId = typeof o.link_id === "string" ? sanitizeNoCtrl(o.link_id, 128) : "";
  const rotationDeg = normalizeRotationDeg(o.rotation);
  const base: UnifiedObjectBase = {
    id: sanitizeId(o.id, `obj_${String(index + 1)}`),
    type: mappedType,
    name: sanitizeName(o.name, UNIFIED_OBJECT_DEFAULT_NAMES[mappedType]),
    parent_id: rawGroupId ? ensureGroup(rawGroupId) : null,
    x_mm: numVal(o.x_mm, 0),
    y_mm: numVal(o.y_mm, 0),
    width_mm: isFiniteNumber(o.width_mm) && o.width_mm > 0 ? o.width_mm : 1,
    height_mm: isFiniteNumber(o.height_mm) && o.height_mm > 0 ? o.height_mm : 1,
    rotation_deg: rotationDeg,
    flip_x: mappedType === "barcode" ? false : Boolean(o.mirror_x),
    flip_y: mappedType === "barcode" ? false : Boolean(o.mirror_y),
    opacity: 1,
    visible: !o.hidden,
    locked: Boolean(o.locked),
    ...(typeof o.edit_locked === "boolean" ? { edit_locked: o.edit_locked } : {}),
    ...(linkId.trim().length > 0 ? { link_id: linkId } : {}),
    ...(tableGroup ? { table_group: tableGroup } : {}),
    ...(tableCell ? { table_cell: tableCell } : {}),
  };

  if (rawType === "text") {
    return { ...base, type: "text", content: strVal(o.text), ...migrateTextCommon(o, "clip", 4) };
  }
  if (rawType === "datetime") {
    // Legacy `web/editor-text-layout.js:82-84,247` & `web/editor-canvas.js:284-287` default
    // omitted `text_box_mode` to `clip` and omitted `font_size_mm` to `4` for both text & datetime.
    return {
      ...base,
      type: "datetime",
      ...migrateTextCommon(o, "clip", 4),
      dt_format: strVal(o.dt_format) || "YYYY-MM-DD",
      dt_update_mode: pickEnum(UNIFIED_DATETIME_UPDATE_MODES, o.dt_update_mode, "at_print"),
      dt_fixed_value: strVal(o.dt_fixed_value),
      dt_offset: migrateDateTimeOffset(o.dt_offset),
      dt_offset_field: strVal(o.dt_offset_field),
      dt_offset_field_unit: pickEnum(UNIFIED_DATETIME_OFFSET_UNITS, o.dt_offset_field_unit, "days"),
      dt_offset_field_sign: o.dt_offset_field_sign === -1 ? -1 : 1,
      dt_half_width: o.dt_half_width !== false,
    };
  }
  if (rawType === "barcode") {
    return {
      ...base,
      type: "barcode",
      content: strVal(o.text),
      symbology: strVal(o.symbology) || "CODE_128",
      size_mode: o.size_mode === "mm" ? "mm" : "px",
      scale: intVal(Number(o.scale), 3, 1, 8),
      bar_height: intVal(Number(o.bar_height ?? o.height), 60, 8, 1000),
      include_text: Boolean(o.include_text),
      color: "#000000",
      options: extractBarcodeOptions(o),
      partial_sequence: isRecord(o.partial_sequence)
        ? {
            enabled: Boolean(o.partial_sequence.enabled),
            start: intVal(o.partial_sequence.start, 0, 0, 1000),
            length: intVal(o.partial_sequence.length, 1, 1, 1000),
            field: strVal(o.partial_sequence.field, "", 50),
          }
        : null,
      ...(isFiniteNumber(o.narrow_bar_mm) ? { narrow_bar_mm: o.narrow_bar_mm } : {}),
      ...(isFiniteNumber(o.bar_height_mm) ? { bar_height_mm: o.bar_height_mm } : {}),
    };
  }
  if (rawType === "image") {
    return {
      ...base,
      type: "image",
      asset_id: null,
      inline_source: typeof o.source === "string" && o.source ? o.source : null,
      inline_original:
        typeof o.source_original === "string" && o.source_original ? o.source_original : null,
      natural_width: intVal(o.natural_width, 0, 0),
      natural_height: intVal(o.natural_height, 0, 0),
      fit: pickEnum(IMAGE_FIT_MODES, o.fit, "contain") as ImageFitMode,
      crop_rect: migrateCropRect(o.crop),
      trim_shape: "rectangle",
      transparent_bg: Boolean(o.transparent_bg),
      filter: createDefaultImageFilter(),
      bicolor_mode: "dither",
      image_settings: isRecord(o.image_settings)
        ? migrateMonoImageSettings(o.image_settings)
        : null,
    };
  }
  if (V1_SHAPE_TYPES.has(rawType)) {
    const arcKind = pickEnum(UNIFIED_ARC_KINDS, o.arc_kind, "pie");
    const isOpenArc = rawType === "arc" && arcKind === "open";
    const rawFillColor = monoColorOrNone(o.fill, "none");
    const fillPattern: UnifiedFillPattern = isOpenArc
      ? "none"
      : pickEnum(UNIFIED_FILL_PATTERNS, o.fill_pattern, rawFillColor !== "none" ? "solid" : "none");
    // Legacy `web/editor-shapes.js:403-405` & `web/editor-table-grid.js:580-582` render solid fill
    // with omitted/`"none"` `fill` as `#000000`.
    const fillColor = fillPattern === "solid" && rawFillColor === "none" ? "#000000" : rawFillColor;

    const radiusMm = numVal(o.radius_mm, 0, 0, 200);
    const radiusYMm = isFiniteNumber(o.radius_y_mm) ? clamp(o.radius_y_mm, 0, 200) : undefined;
    const isTableGridRect =
      tableGroup !== null &&
      rawType === "rect" &&
      radiusMm === 0 &&
      (radiusYMm ?? 0) === 0 &&
      isQuarterTurnAngle(rotationDeg);
    // Legacy `web/editor-table-grid.js:298,345,359` defaults table cell rect stroke to 0.2 mm;
    // `web/editor-shapes.js:366` defaults non-table shape stroke to 1 px (`25.4 / dpi` mm).
    const defaultStrokeMm = isTableGridRect ? 0.2 : MM_PER_INCH / docDpi;
    const strokeWidthMm =
      isFiniteNumber(o.stroke_mm) && o.stroke_mm > 0
        ? clamp(o.stroke_mm, isTableGridRect ? 0.05 : 0.001, 50)
        : defaultStrokeMm;

    return {
      ...base,
      type: "shape",
      shape_kind: rawType as UnifiedShapeKind,
      radius_mm: radiusMm,
      ...(radiusYMm !== undefined ? { radius_y_mm: radiusYMm } : {}),
      sides: intVal(o.sides, 5, 3, 60),
      star: Boolean(o.star),
      star_ratio: numVal(o.star_ratio, 50, 0, 100),
      arc_kind: arcKind,
      start_angle: numVal(o.start_angle, 0, -360, 720),
      end_angle: numVal(o.end_angle, 270, -360, 720),
      fill_color: fillColor,
      fill_pattern: fillPattern,
      ...(typeof o.pattern_color === "string" && o.pattern_color
        ? { pattern_color: monoHex(o.pattern_color, "#000000") }
        : {}),
      ...(typeof o.pattern_bg === "string" && o.pattern_bg
        ? {
            pattern_bg:
              o.pattern_bg === "transparent" || o.pattern_bg === "none"
                ? o.pattern_bg
                : monoHex(o.pattern_bg, "#FFFFFF"),
          }
        : {}),
      ...(isFiniteNumber(o.pattern_spacing_mm)
        ? { pattern_spacing_mm: clamp(o.pattern_spacing_mm, 0.4, 20) }
        : {}),
      stroke_color: monoColorOrNone(o.stroke, "#000000"),
      stroke_width_mm: strokeWidthMm,
      line_style: pickEnum(UNIFIED_LINE_STYLES, o.line_style, "solid"),
      dash: [],
    };
  }
  if (rawType === "line") {
    // Legacy `web/editor-shapes.js:366` defaults omitted `stroke_mm` on lines to 1 px (`25.4 / dpi`).
    const strokeWidthMm =
      isFiniteNumber(o.stroke_mm) && o.stroke_mm > 0
        ? clamp(o.stroke_mm, 0.05, 50)
        : MM_PER_INCH / docDpi;
    return {
      ...base,
      type: "line",
      stroke_color: monoHex(o.stroke, "#000000"),
      stroke_width_mm: strokeWidthMm,
      line_style: pickEnum(UNIFIED_LINE_STYLES, o.line_style, "solid"),
      dash: [],
      start_cap: pickEnum(UNIFIED_LINE_CAPS, o.line_start_cap, "none"),
      end_cap: pickEnum(UNIFIED_LINE_CAPS, o.line_end_cap, "none"),
      cap_angle: numVal(o.cap_angle, 30, 1, 80),
      cap_length_mm: numVal(o.cap_length_mm, 2, 0.1, 8),
    };
  }
  if (rawType === "symbol") {
    return { ...base, type: "symbol", symbol_id: strVal(o.symbol_id), color: "#000000" };
  }
  return {
    ...base,
    type: "frame",
    frame_id: pickEnum(UNIFIED_MONO_FRAME_IDS, o.frame_id, "single"),
    stroke_mm: numVal(o.stroke_mm, 0.4, 0.1, 3),
    ...(isFiniteNumber(o.corner_mm) ? { corner_mm: clamp(o.corner_mm, 0.5, 20) } : {}),
    color: "#000000",
  };
}

/** Pure lossless migrator from monochrome v1 (`schema_version: 1`) to `UnifiedDocument` v3. */
export function migrateV1ToV3(raw: unknown): UnifiedDocument {
  if (!isV1Document(raw)) throw new Error("MIGRATE_V1_INVALID_DOCUMENT");

  const docDpi = numVal(raw.dpi, 360, 72, 1200);
  const rawM = isRecord(raw.margins_mm) ? raw.margins_mm : null;
  const marginsMm = {
    top: rawM ? numVal(rawM.top, 0, 0, 500) : 0,
    right: rawM ? numVal(rawM.right, 0, 0, 500) : 0,
    bottom: rawM ? numVal(rawM.bottom, 0, 0, 500) : 0,
    left: rawM ? numVal(rawM.left, 0, 0, 500) : 0,
  };
  const marginsEqual =
    Math.abs(marginsMm.top - marginsMm.right) < 1e-4 &&
    Math.abs(marginsMm.top - marginsMm.bottom) < 1e-4 &&
    Math.abs(marginsMm.top - marginsMm.left) < 1e-4;

  const rawObjects = raw.objects as unknown[];
  const usedObjectIds = new Set<string>();
  rawObjects.forEach((item, i) => {
    if (isRecord(item)) usedObjectIds.add(sanitizeId(item.id, `obj_${String(i + 1)}`));
  });

  const groups: UnifiedGroupNode[] = [];
  const groupIdMap = new Map<string, string>();
  const ensureGroup = (rawGroupId: string): string => {
    const existing = groupIdMap.get(rawGroupId);
    if (existing) return existing;
    const seqNum = groups.length + 1;
    const safeId = sanitizeId(rawGroupId, `group_${String(seqNum)}`);
    let uniqueId = safeId;
    let suffix = seqNum;
    while (groups.some((g) => g.id === uniqueId) || usedObjectIds.has(uniqueId)) {
      uniqueId = `${safeId.slice(0, 118)}_g${String(suffix++)}`;
    }
    groupIdMap.set(rawGroupId, uniqueId);
    groups.push({
      id: uniqueId,
      name: `编组 ${String(seqNum)}`,
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    });
    return uniqueId;
  };

  const objects: UnifiedObject[] = [];
  rawObjects.forEach((item, i) => {
    if (!isRecord(item)) return;
    const migrated = migrateV1Object(item, i, docDpi, ensureGroup);
    if (migrated) objects.push(migrated);
  });

  const normalizedObjects =
    groups.length > 0 ? normalizeContiguousZBands(groups, objects) : objects;
  const prunedGroups = groups.length > 0 ? pruneEmptyGroups(groups, normalizedObjects) : groups;

  const labelShape = parseLabelShape(raw.label_shape);

  return {
    schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
    color_mode: "monochrome",
    canvas: {
      width_mm: numVal(raw.width_mm, 60, 1, 1000),
      height_mm: numVal(raw.height_mm, 24, 1, 1000),
      dpi: docDpi,
      type_id: strVal(raw.type_id),
      orientation: raw.orientation === "portrait" ? "portrait" : "landscape",
      length_mode: raw.length_mode === "auto" ? "auto" : "fixed",
      margin_preset: inferMarginPreset(marginsMm),
      margins_mm: marginsMm,
      margin_uniform: boolVal(raw.margin_uniform, marginsEqual),
      bleed_mm: 0,
      ...(labelShape ? { label_shape: labelShape } : {}),
    },
    background: { kind: "color", color: "#FFFFFF" },
    page_frame: null,
    groups: prunedGroups,
    objects: normalizedObjects,
    table_groups: migrateTableGroups(raw.table_groups, rawObjects),
    image_settings: migrateMonoImageSettings(raw.image_settings),
    sequence: migrateSequence(raw.sequence),
    guides: migrateGuides(raw.guides),
    guides_locked: Boolean(raw.guides_locked),
    guide_regions: migrateGuideRegions(raw.guide_regions),
    mirror_output: Boolean(raw.mirror_output),
    print_prefs: createDefaultPrintPrefs("full_color"),
  };
}
