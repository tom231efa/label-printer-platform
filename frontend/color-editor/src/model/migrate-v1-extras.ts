import { normalizeHexColor } from "./color-ops.ts";
import { mapColorToMonochrome } from "./color-rules.ts";
import { type CropRect, IMAGE_FIT_MODES, type ImageFitMode } from "./schema.ts";
import {
  createDefaultDateTimeOffset,
  createDefaultMonoImageSettings,
  createDefaultSequence,
  createDefaultSequenceSegment,
  type GuideLineSpec,
  type GuideRegionSpec,
  type MonoImageSettings,
  type SequenceSegmentSpec,
  type SequenceSpec,
  UNIFIED_DATETIME_OFFSET_UNITS,
  UNIFIED_DATETIME_UPDATE_MODES,
  UNIFIED_LINE_STYLES,
  UNIFIED_MAX_OBJECT_NAME_LENGTH,
  UNIFIED_MONO_IMAGE_ALGORITHMS,
  UNIFIED_SEQUENCE_MODES,
  UNIFIED_SEQUENCE_SUBSTRING_KINDS,
  UNIFIED_TABLE_BORDER_STYLES,
  UNIFIED_TABLE_CELL_KINDS,
  type UnifiedBarcodeOptions,
  type UnifiedDateTimeOffset,
  type UnifiedLineStyle,
  type UnifiedTableBorderStyle,
  type UnifiedTableBorders,
  type UnifiedTableCell,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
  type UnifiedTextBoxMode,
} from "./unified-schema.ts";
import { IDENTIFIER_RE, isFiniteNumber, isOneOf, isRecord } from "./validation-objects.ts";

const NUM_BC_KEYS = new Set([
  "wide_ratio",
  "stacked_segments",
  "qr_version",
  "pdf417_cols",
  "pdf417_rows",
  "pdf417_ec_level",
  "maxicode_mode",
]);
const BOOL_BC_KEYS = new Set(["check_digit", "prepend_ai01", "pdf417_compact"]);
const STR_BC_KEYS = [
  "nw7_start_code",
  "nw7_stop_code",
  "qr_ec_level",
  "charset",
  "rmqr_size",
  "dm_shape",
  "maxicode_postal",
  "maxicode_country",
  "maxicode_service",
] as const;

const TABLE_LINE_STYLE_IDS = new Set<UnifiedTableBorderStyle>([
  "solid",
  "dash",
  "dot",
  "dash_dot",
  "dash_dot_dot",
]);

export const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));

export const numVal = (v: unknown, def: number, lo = -Infinity, hi = Infinity): number =>
  isFiniteNumber(v) ? clamp(v, lo, hi) : def;

export const intVal = (v: unknown, def: number, lo = -Infinity, hi = Infinity): number =>
  Number.isSafeInteger(v) ? clamp(v as number, lo, hi) : def;

export const strVal = (v: unknown, def = "", maxLen?: number): string =>
  typeof v === "string" ? (maxLen !== undefined ? v.slice(0, maxLen) : v) : def;

export const boolVal = (v: unknown, def: boolean): boolean => (typeof v === "boolean" ? v : def);

export const pickEnum = <T extends string>(list: readonly T[], v: unknown, def: T): T =>
  isOneOf(list, v) ? v : def;

export function normalizeRotationDeg(raw: unknown): number {
  if (!isFiniteNumber(raw)) return 0;
  const deg = raw % 360;
  return Object.is(deg, -0) ? 0 : deg;
}

export function sanitizeId(raw: unknown, fallback: string): string {
  if (typeof raw === "string" && IDENTIFIER_RE.test(raw)) return raw;
  if (typeof raw === "string" && raw.trim().length > 0) {
    const cleaned = raw
      .trim()
      .replace(/[^a-zA-Z0-9._-]/g, "_")
      .slice(0, 128);
    if (cleaned.length > 0 && IDENTIFIER_RE.test(cleaned)) return cleaned;
  }
  return fallback;
}

export function sanitizeNoCtrl(raw: string, maxLen: number): string {
  let cleaned = "";
  for (let i = 0; i < raw.length; i++) {
    const code = raw.charCodeAt(i);
    if (code >= 0x20 && code !== 0x7f) cleaned += raw[i];
  }
  return cleaned.slice(0, maxLen);
}

export const sanitizeName = (raw: unknown, fallback: string): string =>
  typeof raw === "string" ? sanitizeNoCtrl(raw, UNIFIED_MAX_OBJECT_NAME_LENGTH) : fallback;

export function monoHex(raw: unknown, fallback: "#000000" | "#FFFFFF"): "#000000" | "#FFFFFF" {
  if (typeof raw !== "string" || raw.trim().length === 0) return fallback;
  const hex = normalizeHexColor(raw);
  if (!hex) return fallback;
  return hex === "#000000" || hex === "#FFFFFF" ? hex : mapColorToMonochrome(hex);
}

export function monoColorOrNone(raw: unknown, fallback: string): string {
  if (raw === "none") return "none";
  if (typeof raw !== "string" || raw.trim().length === 0) return fallback;
  const low = raw.trim().toLowerCase();
  if (low === "none" || low === "transparent") return "none";
  return monoHex(raw, "#000000");
}

export function parseTableCellRef(raw: unknown): UnifiedTableCellRef | null {
  if (typeof raw === "string") {
    const m = /^(\d+):(\d+)$/.exec(raw.trim());
    if (m) {
      const [row, col] = [Number(m[1]), Number(m[2])];
      if (row <= 100 && col <= 100) return { row, col };
    }
  } else if (isRecord(raw) && Number.isInteger(raw.row) && Number.isInteger(raw.col)) {
    const [row, col] = [raw.row as number, raw.col as number];
    if (row >= 0 && row <= 100 && col >= 0 && col <= 100) return { row, col };
  }
  return null;
}

export function textBoxPresetFlags(mode: UnifiedTextBoxMode): {
  wrap_text: boolean;
  fix_frame_size: boolean;
} {
  const wrap = mode === "fixed_frame_wrap" || mode === "long_text";
  const fix = mode === "fixed_frame" || mode === "fixed_frame_wrap" || mode === "clip";
  return { wrap_text: wrap, fix_frame_size: fix };
}

export function migrateCropRect(raw: unknown): CropRect {
  if (!isRecord(raw)) return { x: 0, y: 0, w: 1, h: 1 };
  const x = numVal(raw.x, 0, 0, 0.999);
  const y = numVal(raw.y, 0, 0, 0.999);
  const rawW = isFiniteNumber(raw.width) ? raw.width : isFiniteNumber(raw.w) ? raw.w : 1;
  const rawH = isFiniteNumber(raw.height) ? raw.height : isFiniteNumber(raw.h) ? raw.h : 1;
  return {
    x,
    y,
    w: clamp(rawW > 0 ? rawW : 1, 1e-4, Math.max(1e-4, 1 - x)),
    h: clamp(rawH > 0 ? rawH : 1, 1e-4, Math.max(1e-4, 1 - y)),
  };
}

export function migrateMonoImageSettings(raw: unknown): MonoImageSettings {
  const next = createDefaultMonoImageSettings();
  if (!isRecord(raw)) return next;
  if (isOneOf(UNIFIED_MONO_IMAGE_ALGORITHMS, raw.algorithm)) next.algorithm = raw.algorithm;
  if (isFiniteNumber(raw.threshold)) next.threshold = Math.round(clamp(raw.threshold, 0, 255));
  if (isFiniteNumber(raw.brightness)) next.brightness = clamp(raw.brightness, -1, 1);
  if (isFiniteNumber(raw.contrast)) next.contrast = clamp(raw.contrast, 0.1, 3);
  if (isFiniteNumber(raw.gamma)) next.gamma = clamp(raw.gamma, 0.2, 4);
  if (isFiniteNumber(raw.sharpen)) next.sharpen = clamp(raw.sharpen, 0, 2);
  if (isFiniteNumber(raw.adaptive_window)) {
    const r = Math.round(clamp(raw.adaptive_window, 3, 101));
    next.adaptive_window = r % 2 === 1 ? r : r === 101 ? 101 : r + 1;
  }
  if (isFiniteNumber(raw.adaptive_k)) next.adaptive_k = clamp(raw.adaptive_k, 0, 1);
  if (typeof raw.invert === "boolean") next.invert = raw.invert;
  if (typeof raw.auto_contrast === "boolean") next.auto_contrast = raw.auto_contrast;
  for (const dim of ["target_width", "target_height"] as const) {
    if (raw[dim] === null) next[dim] = null;
    else if (isFiniteNumber(raw[dim]) && raw[dim] >= 1)
      next[dim] = Math.round(clamp(raw[dim], 1, 20_000));
  }
  if (next.target_width && next.target_height && next.target_width * next.target_height > 16e6) {
    next.target_width = null;
    next.target_height = null;
  }
  if (isOneOf(IMAGE_FIT_MODES, raw.fit)) next.fit = raw.fit;
  return next;
}

export function migrateSequence(raw: unknown): SequenceSpec {
  const def = createDefaultSequence();
  if (!isRecord(raw)) return def;

  const segments: SequenceSegmentSpec[] = [];
  if (Array.isArray(raw.segments) && raw.segments.length >= 1 && raw.segments.length <= 4) {
    for (const seg of raw.segments) {
      if (!isRecord(seg)) continue;
      if (seg.kind === "string") segments.push({ kind: "string", text: strVal(seg.text, "", 255) });
      else if (seg.kind === "newline") segments.push({ kind: "newline" });
      else if (seg.kind === "alphabetic") {
        segments.push({
          kind: "alphabetic",
          alpha_start: strVal(seg.alpha_start, "A", 32),
          step: intVal(seg.step, 1, -999_999, 999_999),
          repeat: intVal(seg.repeat, 1, 1, 10_000),
          limit: strVal(seg.limit, "", 32),
        });
      } else if (seg.kind === "numeric") {
        const nd = createDefaultSequenceSegment("numeric");
        if (nd.kind === "numeric") {
          segments.push({
            kind: "numeric",
            radix: seg.radix === 8 || seg.radix === 10 || seg.radix === 16 ? seg.radix : 10,
            start: intVal(seg.start, nd.start, -999_999_999, 999_999_999),
            start_text: strVal(seg.start_text, nd.start_text, 18),
            step: intVal(seg.step, nd.step, -999_999, 999_999),
            repeat: intVal(seg.repeat, nd.repeat, 1, 10_000),
            // Legacy `web/editor-sequence.js:237` evaluates omitted `digits` as 0 (no zero-padding).
            digits: intVal(seg.digits, 0, 0, 16),
            zero_fill: boolVal(seg.zero_fill, nd.zero_fill),
            thousand_sep: boolVal(seg.thousand_sep, nd.thousand_sep),
            limit: strVal(seg.limit, "", 32),
            format: strVal(seg.format, "", 255),
          });
        }
      }
    }
  }

  return {
    enabled: boolVal(raw.enabled, def.enabled),
    field: strVal(raw.field, def.field, 50),
    mode: pickEnum(UNIFIED_SEQUENCE_MODES, raw.mode, def.mode),
    radix: raw.radix === 8 || raw.radix === 10 || raw.radix === 16 ? raw.radix : def.radix,
    start: intVal(raw.start, def.start, -999_999_999, 999_999_999),
    start_text: strVal(raw.start_text, def.start_text, 18),
    step: intVal(raw.step, def.step, -999_999, 999_999),
    // Legacy `web/editor-sequence.js:237` evaluates omitted `digits` on an explicit sequence as 0.
    digits: intVal(raw.digits, 0, 0, 16),
    zero_fill: boolVal(raw.zero_fill, def.zero_fill),
    thousand_sep: boolVal(raw.thousand_sep, def.thousand_sep),
    limit: strVal(raw.limit, def.limit, 32),
    format: strVal(raw.format, def.format, 255),
    prefix: strVal(raw.prefix, def.prefix, 500),
    suffix: strVal(raw.suffix, def.suffix, 500),
    repeat: intVal(raw.repeat, def.repeat, 1, 10_000),
    alpha_start: strVal(raw.alpha_start, def.alpha_start, 32),
    substring_template: strVal(raw.substring_template, def.substring_template, 500),
    substring_start: intVal(raw.substring_start, def.substring_start, 0, 500),
    substring_length: intVal(raw.substring_length, def.substring_length, 1, 500),
    substring_kind: pickEnum(
      UNIFIED_SEQUENCE_SUBSTRING_KINDS,
      raw.substring_kind,
      def.substring_kind,
    ),
    segments: segments.length > 0 ? segments : def.segments,
    continue_offset: intVal(raw.continue_offset, def.continue_offset, 0, Number.MAX_SAFE_INTEGER),
    reset_after_print: boolVal(raw.reset_after_print, def.reset_after_print),
    reset_per_record: boolVal(raw.reset_per_record, def.reset_per_record),
  };
}

export function extractBarcodeOptions(raw: Record<string, unknown>): UnifiedBarcodeOptions {
  const nested = isRecord(raw.options) ? raw.options : null;
  const out: Record<string, unknown> = {};
  for (const key of [...BOOL_BC_KEYS, ...NUM_BC_KEYS, ...STR_BC_KEYS]) {
    const val = raw[key] !== undefined ? raw[key] : nested?.[key];
    if (val === undefined || val === null || val === "") continue;
    if (BOOL_BC_KEYS.has(key)) out[key] = Boolean(val);
    else if (NUM_BC_KEYS.has(key) && Number.isFinite(Number(val))) out[key] = Number(val);
    else if (typeof val === "string") out[key] = val;
  }
  return out as UnifiedBarcodeOptions;
}

export function migrateDateTimeOffset(raw: unknown): UnifiedDateTimeOffset {
  const next = createDefaultDateTimeOffset();
  if (!isRecord(raw)) return next;
  for (const u of UNIFIED_DATETIME_OFFSET_UNITS) {
    const n = Number(raw[u]);
    if (Number.isFinite(n)) next[u] = clamp(Math.trunc(n), -9999, 9999);
  }
  return next;
}

function findFirstTableRect(
  rawObjects: readonly unknown[],
  rawTableId: string,
  sanitizedTableId: string,
): Record<string, unknown> | null {
  let hiddenFallback: Record<string, unknown> | null = null;
  for (const item of rawObjects) {
    if (!isRecord(item) || item.type !== "rect" || typeof item.table_group !== "string") continue;
    if (
      item.table_group !== rawTableId &&
      sanitizeId(item.table_group, item.table_group) !== sanitizedTableId
    ) {
      continue;
    }
    if (!item.hidden) return item;
    if (!hiddenFallback) hiddenFallback = item;
  }
  return hiddenFallback;
}

function toTableBorderStyle(
  raw: unknown,
  fallback: UnifiedTableBorderStyle,
): UnifiedTableBorderStyle {
  return typeof raw === "string" && TABLE_LINE_STYLE_IDS.has(raw as UnifiedTableBorderStyle)
    ? (raw as UnifiedTableBorderStyle)
    : fallback;
}

export function migrateTableGroups(
  rawTables: unknown,
  rawObjects: readonly unknown[] = [],
): UnifiedTableGroup[] {
  if (!Array.isArray(rawTables)) return [];
  const out: UnifiedTableGroup[] = [];

  rawTables.forEach((t, idx) => {
    if (!isRecord(t)) return;
    const tableId = sanitizeId(t.id, `table_${String(idx + 1)}`);
    const rawTableId = typeof t.id === "string" && t.id ? t.id : tableId;
    const firstRect = findFirstTableRect(rawObjects, rawTableId, tableId);
    const rectStrokeMm =
      firstRect && isFiniteNumber(firstRect.stroke_mm) && firstRect.stroke_mm > 0
        ? clamp(firstRect.stroke_mm, 0.05, 10)
        : 0.2;
    const rectLineStyle: UnifiedLineStyle = firstRect
      ? pickEnum(UNIFIED_LINE_STYLES, firstRect.line_style, "solid")
      : "solid";

    const lineWidthMm =
      isFiniteNumber(t.line_width_mm) && t.line_width_mm >= 0.05
        ? clamp(t.line_width_mm, 0.05, 10)
        : rectStrokeMm;
    const lineStyle = pickEnum(UNIFIED_LINE_STYLES, t.line_style, rectLineStyle);

    // Legacy `web/editor-table-grid.js:341-376` falls back omitted border regions / properties
    // to the first visible table cell rect (`stroke_mm || 0.2`, `line_style || 'solid'`).
    const borderFallbackWidth = firstRect ? rectStrokeMm : lineWidthMm;
    const borderFallbackStyle = firstRect
      ? toTableBorderStyle(firstRect.line_style, "solid")
      : toTableBorderStyle(lineStyle, "solid");

    let borders: UnifiedTableBorders | undefined;
    if (isRecord(t.borders)) {
      borders = {};
      for (const reg of ["outer", "inner_h", "inner_v"] as const) {
        const spec = t.borders[reg];
        if (!isRecord(spec)) {
          borders[reg] = { style: borderFallbackStyle, width_mm: borderFallbackWidth };
          continue;
        }
        const rawW = spec.width_mm;
        const widthMm =
          isFiniteNumber(rawW) && rawW >= 0.05 ? clamp(rawW, 0.05, 10) : borderFallbackWidth;
        borders[reg] = {
          style: pickEnum(UNIFIED_TABLE_BORDER_STYLES, spec.style, borderFallbackStyle),
          width_mm: widthMm,
        };
      }
    }

    const cells: UnifiedTableCell[] = [];
    if (Array.isArray(t.cells)) {
      for (const c of t.cells) {
        if (!isRecord(c)) continue;
        const kind = pickEnum(UNIFIED_TABLE_CELL_KINDS, c.kind, "text");
        const cell: UnifiedTableCell = {
          row: intVal(c.row, 0, 0),
          col: intVal(c.col, 0, 0),
          rowspan: intVal(c.rowspan, 1, 1),
          colspan: intVal(c.colspan, 1, 1),
          text: strVal(c.text),
          kind,
        };
        if (kind === "barcode" && isRecord(c.barcode)) {
          const bcH = Number(c.barcode.bar_height ?? c.barcode.height);
          cell.barcode = {
            symbology: strVal(c.barcode.symbology, "CODE_128"),
            size_mode: c.barcode.size_mode === "mm" ? "mm" : "px",
            scale: intVal(Number(c.barcode.scale), 2, 1, 8),
            bar_height: intVal(bcH, 60, 8, 1000),
            include_text: Boolean(c.barcode.include_text),
            options: extractBarcodeOptions(c.barcode),
            ...(isFiniteNumber(c.barcode.narrow_bar_mm)
              ? { narrow_bar_mm: c.barcode.narrow_bar_mm }
              : {}),
            ...(isFiniteNumber(c.barcode.bar_height_mm)
              ? { bar_height_mm: c.barcode.bar_height_mm }
              : {}),
          };
        } else if (kind === "image" && isRecord(c.image)) {
          cell.image = {
            asset_id: null,
            inline_source:
              typeof c.image.source === "string" && c.image.source ? c.image.source : null,
            inline_original:
              typeof c.image.source_original === "string" && c.image.source_original
                ? c.image.source_original
                : null,
            fit: pickEnum(IMAGE_FIT_MODES, c.image.fit, "contain") as ImageFitMode,
            flip_x: Boolean(c.image.mirror_x),
            flip_y: Boolean(c.image.mirror_y),
            transparent_bg: Boolean(c.image.transparent_bg),
            crop_rect: migrateCropRect(c.image.crop),
          };
        } else if (kind === "datetime") {
          const dt = isRecord(c.datetime) ? c.datetime : {};
          cell.datetime = {
            dt_format: strVal(dt.dt_format) || "YYYY-MM-DD",
            dt_update_mode: pickEnum(UNIFIED_DATETIME_UPDATE_MODES, dt.dt_update_mode, "at_print"),
            dt_fixed_value: strVal(dt.dt_fixed_value),
            dt_half_width: dt.dt_half_width !== false,
            dt_offset: migrateDateTimeOffset(dt.dt_offset),
            dt_offset_field: strVal(dt.dt_offset_field),
            dt_offset_field_unit: pickEnum(
              UNIFIED_DATETIME_OFFSET_UNITS,
              dt.dt_offset_field_unit,
              "days",
            ),
            dt_offset_field_sign: dt.dt_offset_field_sign === -1 ? -1 : 1,
          };
        }
        cells.push(cell);
      }
    }

    const table: UnifiedTableGroup = {
      id: tableId,
      rows: intVal(t.rows, 1, 1, 20),
      columns: intVal(t.columns, 1, 1, 20),
      x_mm: numVal(t.x_mm, 0),
      y_mm: numVal(t.y_mm, 0),
      width_mm: isFiniteNumber(t.width_mm) && t.width_mm > 0 ? t.width_mm : 30,
      height_mm: isFiniteNumber(t.height_mm) && t.height_mm > 0 ? t.height_mm : 12,
      font_size_mm: numVal(t.font_size_mm, 2.5, 0.5, 200),
      line_width_mm: lineWidthMm,
      line_style: lineStyle,
      padding_mm: numVal(t.padding_mm, 0.5, 0, 50),
      cells,
      ...(borders ? { borders } : {}),
      ...(typeof t.lock_table_size === "boolean" ? { lock_table_size: t.lock_table_size } : {}),
      ...(typeof t.lock_cell_size === "boolean" ? { lock_cell_size: t.lock_cell_size } : {}),
    };
    out.push(table);
  });

  return out;
}

export function migrateGuides(rawGuides: unknown): GuideLineSpec[] {
  const guides: GuideLineSpec[] = [];
  if (!Array.isArray(rawGuides)) return guides;
  rawGuides.forEach((g, i) => {
    if (isRecord(g) && (g.axis === "x" || g.axis === "y") && isFiniteNumber(g.pos_mm)) {
      guides.push({
        id: sanitizeId(g.id, `guide_${String(i + 1)}`),
        axis: g.axis,
        pos_mm: clamp(g.pos_mm, 0, 1000),
      });
    }
  });
  return guides;
}

export function migrateGuideRegions(rawRegions: unknown): GuideRegionSpec[] {
  const guideRegions: GuideRegionSpec[] = [];
  if (!Array.isArray(rawRegions)) return guideRegions;
  for (const r of rawRegions) {
    if (
      isRecord(r) &&
      isFiniteNumber(r.x_mm) &&
      isFiniteNumber(r.y_mm) &&
      isFiniteNumber(r.width_mm) &&
      isFiniteNumber(r.height_mm) &&
      r.width_mm > 0 &&
      r.height_mm > 0
    ) {
      guideRegions.push({
        x_mm: r.x_mm,
        y_mm: r.y_mm,
        width_mm: r.width_mm,
        height_mm: r.height_mm,
        ...(typeof r.name === "string" && r.name ? { name: r.name } : {}),
        ...(r.no_print === true ? { no_print: true } : {}),
      });
    }
  }
  return guideRegions;
}
