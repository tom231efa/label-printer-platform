import type { StorageLike } from "../../host/unified-host-types.ts";
import { mapColorForMode, type UnifiedColorMode, type UnifiedObject } from "../../model/index.ts";
import {
  DATETIME_UPDATE_MODE_IDS,
  defaultDateTimeOffset,
  type MonoDateTimeOffset,
} from "../../shared-mono/editor-datetime.ts";
import {
  type FontPlatform,
  fontCategory,
  getAvailablePresetFonts,
  isFontAvailable,
  normalizeFontName,
} from "../../shared-mono/editor-fonts.ts";
import { FILL_PATTERNS, LINE_ENDPOINTS, LINE_STYLES } from "../../shared-mono/editor-shapes.ts";
import {
  TEXT_ALIGN_IDS,
  TEXT_BASELINE_IDS,
  TEXT_BG_FILL_IDS,
  TEXT_BOX_MODE_IDS,
  TEXT_EFFECT_IDS,
  TEXT_VALIGN_IDS,
  textBoxPresetFlags,
} from "../../shared-mono/editor-text-layout.ts";
import { DEFAULT_UNIFIED_FONT_FAMILY } from "../../store/index.ts";

/** Browser localStorage key for persisted per-category new-object user defaults. */
export const USER_DEFAULTS_STORAGE_KEY = "lp.editor.user_defaults";

export type UserDefaultCategory = "text" | "shape" | "datetime";

export interface UserTextDefaults {
  readonly font_family: string;
  readonly font_size_mm: number;
  readonly bold: boolean;
  readonly italic: boolean;
  readonly underline: boolean;
  readonly double_underline: boolean;
  readonly strike: boolean;
  readonly double_strike: boolean;
  readonly color: string;
  readonly align: string;
  readonly valign: string;
  readonly baseline: string;
  readonly vertical: boolean;
  readonly letter_spacing_mm: number;
  readonly line_height: number;
  readonly text_scale_x: number;
  readonly text_scale_y: number;
  readonly text_box_mode: string;
  readonly wrap_text: boolean;
  readonly fix_frame_size: boolean;
  readonly keep_aspect: boolean;
  readonly text_effect: string;
  readonly outline_width_mm: number;
  readonly shadow: boolean;
  readonly shadow_x_mm: number;
  readonly shadow_y_mm: number;
  readonly invert_text: boolean;
  readonly background_fill: string;
  readonly background_color: string;
  readonly thousand_sep: boolean;
}

export interface UserShapeDefaults {
  readonly stroke: string;
  readonly stroke_mm: number;
  readonly line_style: string;
  readonly line_start_cap: string;
  readonly line_end_cap: string;
  readonly cap_angle: number;
  readonly cap_length_mm: number;
  readonly fill: string;
  readonly fill_pattern: string;
  readonly pattern_color: string;
  readonly pattern_bg: string;
  readonly pattern_spacing_mm: number;
  readonly radius_mm: number;
  readonly sides: number;
  readonly star: boolean;
  readonly star_ratio: number;
}

export interface UserDateTimeDefaults {
  readonly font_family: string;
  readonly font_size_mm: number;
  readonly bold: boolean;
  readonly italic: boolean;
  readonly underline: boolean;
  readonly double_underline: boolean;
  readonly strike: boolean;
  readonly double_strike: boolean;
  readonly color: string;
  readonly align: string;
  readonly valign: string;
  readonly baseline: string;
  readonly vertical: boolean;
  readonly letter_spacing_mm: number;
  readonly line_height: number;
  readonly text_box_mode: string;
  readonly wrap_text: boolean;
  readonly fix_frame_size: boolean;
  readonly keep_aspect: boolean;
  readonly text_effect: string;
  readonly outline_width_mm: number;
  readonly shadow: boolean;
  readonly invert_text: boolean;
  readonly background_fill: string;
  readonly background_color: string;
  readonly dt_format: string;
  readonly dt_update_mode: string;
  readonly dt_half_width: boolean;
  readonly dt_offset: MonoDateTimeOffset;
}

export interface UserDefaultsBundle {
  readonly text: UserTextDefaults;
  readonly shape: UserShapeDefaults;
  readonly datetime: UserDateTimeDefaults;
}

export interface RawUserDefaultOverrides {
  text: Partial<UserTextDefaults>;
  shape: Partial<UserShapeDefaults>;
  datetime: Partial<UserDateTimeDefaults>;
}

export interface ResolveUnifiedNewObjectDefaultsOptions {
  readonly platform?: FontPlatform;
  readonly isFontAvailable?: ((family: string) => boolean) | null;
  readonly customFontFamilies?: ReadonlySet<string>;
}

/** Built-in factory defaults for text, shape, and datetime objects when no overrides are stored. */
export const FACTORY_USER_DEFAULTS: UserDefaultsBundle = Object.freeze({
  text: Object.freeze({
    font_family: "Microsoft YaHei",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    color: "#000000",
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    letter_spacing_mm: 0,
    line_height: 1.2,
    text_scale_x: 1,
    text_scale_y: 1,
    text_box_mode: "free_size",
    wrap_text: false,
    fix_frame_size: false,
    keep_aspect: true,
    text_effect: "none",
    outline_width_mm: 0.3,
    shadow: false,
    shadow_x_mm: 0.3,
    shadow_y_mm: 0.3,
    invert_text: false,
    background_fill: "transparent",
    background_color: "#ffffff",
    thousand_sep: false,
  }),
  shape: Object.freeze({
    stroke: "#000000",
    stroke_mm: 0.25,
    line_style: "solid",
    line_start_cap: "none",
    line_end_cap: "none",
    cap_angle: 30,
    cap_length_mm: 2.0,
    fill: "none",
    fill_pattern: "none",
    pattern_color: "#000000",
    pattern_bg: "#ffffff",
    pattern_spacing_mm: 1.2,
    radius_mm: 0,
    sides: 5,
    star: false,
    star_ratio: 50,
  }),
  datetime: Object.freeze({
    font_family: "Microsoft YaHei",
    font_size_mm: 3.5,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    color: "#000000",
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    letter_spacing_mm: 0,
    line_height: 1.2,
    text_box_mode: "free_size",
    wrap_text: false,
    fix_frame_size: false,
    keep_aspect: true,
    text_effect: "none",
    outline_width_mm: 0.3,
    shadow: false,
    invert_text: false,
    background_fill: "transparent",
    background_color: "#ffffff",
    dt_format: "YYYY-MM-DD",
    dt_update_mode: "at_print",
    dt_half_width: true,
    dt_offset: Object.freeze(defaultDateTimeOffset()),
  }),
});

const ALIGN_SET = new Set<string>(TEXT_ALIGN_IDS);
const VALIGN_SET = new Set<string>(TEXT_VALIGN_IDS);
const BASELINE_SET = new Set<string>(TEXT_BASELINE_IDS);
const BG_FILL_SET = new Set<string>(TEXT_BG_FILL_IDS);
const BOX_MODE_SET = new Set<string>(TEXT_BOX_MODE_IDS);
const EFFECT_SET = new Set<string>(TEXT_EFFECT_IDS);
const DT_UPDATE_SET = new Set<string>(DATETIME_UPDATE_MODE_IDS);
const FILL_PATTERN_SET = new Set<string>(FILL_PATTERNS.map((p) => p.id));
const LINE_STYLE_SET = new Set<string>(LINE_STYLES.map((s) => s.id));
const ENDPOINT_SET = new Set<string>(LINE_ENDPOINTS.map((e) => e.id));

// biome-ignore lint/suspicious/noControlCharactersInRegex: control-char sanitization matches model validation.
const CONTROL_CHAR_RE = /[\u0000-\u001f\u007f]/;
const GENERIC_FONT_SET = new Set(["system-ui", "sans-serif", "serif", "monospace"]);

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

function parseFiniteNumber(val: unknown): number | null {
  if (typeof val === "number") return Number.isFinite(val) ? val : null;
  if (typeof val === "string") {
    const trimmed = val.trim();
    if (!trimmed) return null;
    const parsed = Number(trimmed);
    return Number.isFinite(parsed) ? parsed : null;
  }
  return null;
}

function isValidStringField(key: string, val: string): boolean {
  if (val.length > 120 || CONTROL_CHAR_RE.test(val)) return false;
  switch (key) {
    case "align":
      return ALIGN_SET.has(val);
    case "valign":
      return VALIGN_SET.has(val);
    case "baseline":
      return BASELINE_SET.has(val);
    case "background_fill":
      return BG_FILL_SET.has(val);
    case "text_box_mode":
      return BOX_MODE_SET.has(val);
    case "text_effect":
      return EFFECT_SET.has(val);
    case "dt_update_mode":
      return DT_UPDATE_SET.has(val);
    case "fill_pattern":
      return FILL_PATTERN_SET.has(val);
    case "line_style":
      return LINE_STYLE_SET.has(val);
    case "line_start_cap":
    case "line_end_cap":
      return ENDPOINT_SET.has(val);
    case "font_family":
    case "dt_format":
      return val.trim().length > 0;
    default:
      return true;
  }
}

function resolveAvailableDefaultFont(
  rawFamily: string,
  fontOptions?: ResolveUnifiedNewObjectDefaultsOptions,
): string | undefined {
  const clean = normalizeFontName(rawFamily);
  if (!clean || clean.length > 200 || CONTROL_CHAR_RE.test(clean)) return undefined;
  if (fontOptions?.customFontFamilies?.has(clean.toLowerCase())) return clean;

  const check =
    typeof fontOptions?.isFontAvailable === "function"
      ? fontOptions.isFontAvailable
      : (fam: string) => isFontAvailable(fam);
  if (check(clean)) return clean;

  const cat = fontCategory(clean);
  const presets = getAvailablePresetFonts({
    platform: fontOptions?.platform,
    isAvailable: check,
  }).filter((p) => !GENERIC_FONT_SET.has(p.family.toLowerCase()));
  const sameCatCjk = presets.find((p) => p.category === cat && p.script === "cjk");
  if (sameCatCjk) return sameCatCjk.family;
  const sameCat = presets.find((p) => p.category === cat);
  if (sameCat) return sameCat.family;
  if (cat === "serif") return "serif";
  if (cat === "mono") return "monospace";
  return DEFAULT_UNIFIED_FONT_FAMILY;
}

function defaultStorage(): StorageLike | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

export function categoryForUnifiedObjectType(type: string | undefined): UserDefaultCategory | null {
  if (type === "text") return "text";
  if (type === "datetime") return "datetime";
  if (type === "shape" || type === "line") return "shape";
  return null;
}

function sanitizeCategory<K extends UserDefaultCategory>(
  category: K,
  raw: unknown,
): Partial<UserDefaultsBundle[K]> {
  const factory = FACTORY_USER_DEFAULTS[category] as unknown as Record<string, unknown>;
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
  const input = raw as Record<string, unknown>;
  const clean: Record<string, unknown> = {};

  for (const [key, fallback] of Object.entries(factory)) {
    if (!Object.hasOwn(input, key) || input[key] == null) continue;
    const val = input[key];
    if (key === "dt_offset") {
      if (typeof val === "object" && !Array.isArray(val)) {
        const off = defaultDateTimeOffset();
        const rawOff = val as Record<string, unknown>;
        let hasValidUnit = false;
        for (const unit of Object.keys(off) as (keyof MonoDateTimeOffset)[]) {
          const n = parseFiniteNumber(rawOff[unit]);
          if (n !== null && Number.isInteger(n) && Math.abs(n) <= 9999) {
            off[unit] = n;
            hasValidUnit = true;
          }
        }
        if (hasValidUnit) clean.dt_offset = off;
      }
      continue;
    }
    if (typeof fallback === "boolean" && typeof val === "boolean") {
      clean[key] = val;
    } else if (typeof fallback === "number") {
      const parsedNum = parseFiniteNumber(val);
      if (parsedNum !== null) clean[key] = parsedNum;
    } else if (
      typeof fallback === "string" &&
      typeof val === "string" &&
      isValidStringField(key, val)
    ) {
      clean[key] = val;
    }
  }
  return clean as Partial<UserDefaultsBundle[K]>;
}

export function readRawUserDefaultOverrides(
  storage: StorageLike | null = defaultStorage(),
): RawUserDefaultOverrides {
  try {
    const text = storage?.getItem?.(USER_DEFAULTS_STORAGE_KEY);
    if (!text) return { text: {}, shape: {}, datetime: {} };
    const parsed: unknown = JSON.parse(text);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { text: {}, shape: {}, datetime: {} };
    }
    const rec = parsed as Record<string, unknown>;
    return {
      text: sanitizeCategory("text", rec.text),
      shape: sanitizeCategory("shape", rec.shape),
      datetime: sanitizeCategory("datetime", rec.datetime),
    };
  } catch {
    return { text: {}, shape: {}, datetime: {} };
  }
}

export function writeRawUserDefaultOverrides(
  overrides: Partial<RawUserDefaultOverrides>,
  storage: StorageLike | null = defaultStorage(),
): void {
  try {
    const clean: RawUserDefaultOverrides = {
      text: sanitizeCategory("text", overrides?.text),
      shape: sanitizeCategory("shape", overrides?.shape),
      datetime: sanitizeCategory("datetime", overrides?.datetime),
    };
    const hasAny =
      Object.keys(clean.text).length > 0 ||
      Object.keys(clean.shape).length > 0 ||
      Object.keys(clean.datetime).length > 0;
    if (!hasAny) {
      storage?.removeItem?.(USER_DEFAULTS_STORAGE_KEY);
    } else {
      storage?.setItem?.(USER_DEFAULTS_STORAGE_KEY, JSON.stringify(clean));
    }
  } catch {
    // Ignore storage quota or private-mode errors safely.
  }
}

export function getUserDefaults(
  storage: StorageLike | null = defaultStorage(),
): UserDefaultsBundle {
  const overrides = readRawUserDefaultOverrides(storage);
  return {
    text: { ...FACTORY_USER_DEFAULTS.text, ...overrides.text },
    shape: { ...FACTORY_USER_DEFAULTS.shape, ...overrides.shape },
    datetime: {
      ...FACTORY_USER_DEFAULTS.datetime,
      ...overrides.datetime,
      dt_offset: { ...defaultDateTimeOffset(), ...(overrides.datetime.dt_offset ?? {}) },
    },
  };
}

export function hasCustomUserDefaults(
  category: UserDefaultCategory | null = null,
  storage: StorageLike | null = defaultStorage(),
): boolean {
  const overrides = readRawUserDefaultOverrides(storage);
  if (category) return Object.keys(overrides[category]).length > 0;
  return (
    Object.keys(overrides.text).length > 0 ||
    Object.keys(overrides.shape).length > 0 ||
    Object.keys(overrides.datetime).length > 0
  );
}

/** Captures style properties from a unified v3 object into the `lp.editor.user_defaults` store. */
export function updateUserDefaultsFromUnifiedObject(
  object: UnifiedObject,
  storage: StorageLike | null = defaultStorage(),
): {
  readonly category: UserDefaultCategory;
  readonly defaults: UserDefaultsBundle[UserDefaultCategory];
} {
  const category = categoryForUnifiedObjectType(object.type);
  if (!category) {
    throw new Error("Unsupported object type for user defaults");
  }
  const overrides = readRawUserDefaultOverrides(storage);

  if (object.type === "text") {
    const raw: Record<string, unknown> = {
      ...object,
      text_effect: object.mono_effect,
      shadow: Boolean(object.mono_shadow),
      ...(object.mono_shadow_x_mm !== undefined ? { shadow_x_mm: object.mono_shadow_x_mm } : {}),
      ...(object.mono_shadow_y_mm !== undefined ? { shadow_y_mm: object.mono_shadow_y_mm } : {}),
    };
    overrides.text = sanitizeCategory("text", raw);
  } else if (object.type === "datetime") {
    const raw: Record<string, unknown> = {
      ...object,
      text_effect: object.mono_effect,
      shadow: Boolean(object.mono_shadow),
    };
    overrides.datetime = sanitizeCategory("datetime", raw);
  } else if (object.type === "shape") {
    const raw: Record<string, unknown> = {
      ...overrides.shape,
      stroke: object.stroke_color,
      stroke_mm: object.stroke_width_mm,
      line_style: object.line_style,
      fill: object.fill_color,
      fill_pattern: object.fill_pattern,
      ...(object.pattern_color ? { pattern_color: object.pattern_color } : {}),
      ...(object.pattern_bg ? { pattern_bg: object.pattern_bg } : {}),
      ...(object.pattern_spacing_mm !== undefined
        ? { pattern_spacing_mm: object.pattern_spacing_mm }
        : {}),
      ...(object.shape_kind === "rect" ? { radius_mm: object.radius_mm } : {}),
      ...(object.shape_kind === "polygon"
        ? { sides: object.sides, star: object.star, star_ratio: object.star_ratio }
        : {}),
    };
    overrides.shape = sanitizeCategory("shape", raw);
  } else if (object.type === "line") {
    const raw: Record<string, unknown> = {
      ...overrides.shape,
      stroke: object.stroke_color,
      stroke_mm: object.stroke_width_mm,
      line_style: object.line_style,
      line_start_cap: object.start_cap,
      line_end_cap: object.end_cap,
      cap_angle: object.cap_angle,
      cap_length_mm: object.cap_length_mm,
    };
    overrides.shape = sanitizeCategory("shape", raw);
  }

  writeRawUserDefaultOverrides(overrides, storage);
  const next = getUserDefaults(storage);
  return { category, defaults: next[category] };
}

export function resetUserDefaults(
  category: UserDefaultCategory | null = null,
  storage: StorageLike | null = defaultStorage(),
): UserDefaultsBundle {
  if (!category) {
    writeRawUserDefaultOverrides({ text: {}, shape: {}, datetime: {} }, storage);
    return getUserDefaults(storage);
  }
  const overrides = readRawUserDefaultOverrides(storage);
  overrides[category] = {};
  writeRawUserDefaultOverrides(overrides, storage);
  return getUserDefaults(storage);
}

function mapTextLikeOverrides(
  raw: Partial<UserTextDefaults & UserDateTimeDefaults>,
  colorMode: UnifiedColorMode,
  isDateTime: boolean,
  fontOptions?: ResolveUnifiedNewObjectDefaultsOptions,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};

  if (typeof raw.font_family === "string") {
    const resolvedFont = resolveAvailableDefaultFont(raw.font_family, fontOptions);
    if (resolvedFont) {
      out.font_family = resolvedFont;
    }
  }
  if (typeof raw.font_size_mm === "number" && Number.isFinite(raw.font_size_mm)) {
    out.font_size_mm = clamp(raw.font_size_mm, 0.5, 200);
  }

  for (const key of [
    "bold",
    "italic",
    "underline",
    "double_underline",
    "strike",
    "double_strike",
    "vertical",
    "wrap_text",
    "fix_frame_size",
    "keep_aspect",
    "invert_text",
  ] as const) {
    if (typeof raw[key] === "boolean") out[key] = raw[key];
  }
  if (!isDateTime && typeof raw.thousand_sep === "boolean") {
    out.thousand_sep = raw.thousand_sep;
  }

  if (typeof raw.align === "string" && ALIGN_SET.has(raw.align)) out.align = raw.align;
  if (typeof raw.valign === "string" && VALIGN_SET.has(raw.valign)) out.valign = raw.valign;
  if (typeof raw.baseline === "string" && BASELINE_SET.has(raw.baseline)) {
    out.baseline = raw.baseline;
  }
  if (typeof raw.line_height === "number" && Number.isFinite(raw.line_height)) {
    out.line_height = clamp(raw.line_height, 0.5, 5);
  }
  if (typeof raw.letter_spacing_mm === "number" && Number.isFinite(raw.letter_spacing_mm)) {
    out.letter_spacing_mm = clamp(raw.letter_spacing_mm, -50, 200);
  }
  if (!isDateTime) {
    if (typeof raw.text_scale_x === "number" && Number.isFinite(raw.text_scale_x)) {
      out.text_scale_x = clamp(raw.text_scale_x, 0.1, 4);
    }
    if (typeof raw.text_scale_y === "number" && Number.isFinite(raw.text_scale_y)) {
      out.text_scale_y = clamp(raw.text_scale_y, 0.1, 4);
    }
  }

  if (typeof raw.text_box_mode === "string" && BOX_MODE_SET.has(raw.text_box_mode)) {
    out.text_box_mode = raw.text_box_mode;
    const preset = textBoxPresetFlags(raw.text_box_mode as never);
    if (out.wrap_text === undefined) out.wrap_text = preset.wrap_text;
    if (out.fix_frame_size === undefined) out.fix_frame_size = preset.fix_frame_size;
  }
  if (typeof raw.text_effect === "string" && EFFECT_SET.has(raw.text_effect)) {
    out.mono_effect = raw.text_effect;
  }
  if (typeof raw.outline_width_mm === "number" && Number.isFinite(raw.outline_width_mm)) {
    out.outline_width_mm = clamp(raw.outline_width_mm, 0.1, 2);
  }
  if (typeof raw.shadow === "boolean") out.mono_shadow = raw.shadow;
  if (!isDateTime) {
    if (typeof raw.shadow_x_mm === "number" && Number.isFinite(raw.shadow_x_mm)) {
      out.mono_shadow_x_mm = clamp(raw.shadow_x_mm, -20, 20);
    }
    if (typeof raw.shadow_y_mm === "number" && Number.isFinite(raw.shadow_y_mm)) {
      out.mono_shadow_y_mm = clamp(raw.shadow_y_mm, -20, 20);
    }
  }

  if (typeof raw.color === "string") {
    const allowWhite =
      colorMode !== "monochrome" || (Boolean(raw.invert_text) && raw.background_fill === "solid");
    out.color = mapColorForMode(raw.color, colorMode, { allowWhite });
  }
  if (typeof raw.background_fill === "string" && BG_FILL_SET.has(raw.background_fill)) {
    out.background_fill = raw.background_fill;
  }
  if (typeof raw.background_color === "string") {
    out.background_color = mapColorForMode(raw.background_color, colorMode);
  }

  if (isDateTime) {
    if (typeof raw.dt_format === "string") {
      const fmt = raw.dt_format.trim();
      if (fmt.length > 0 && fmt.length <= 120 && !CONTROL_CHAR_RE.test(fmt)) {
        out.dt_format = fmt;
      }
    }
    if (typeof raw.dt_update_mode === "string" && DT_UPDATE_SET.has(raw.dt_update_mode)) {
      out.dt_update_mode = raw.dt_update_mode;
    }
    if (typeof raw.dt_half_width === "boolean") {
      out.dt_half_width = raw.dt_half_width;
    }
    if (raw.dt_offset) {
      out.dt_offset = { ...defaultDateTimeOffset(), ...raw.dt_offset };
    }
  }
  return out;
}

/**
 * Resolves customized user defaults from `lp.editor.user_defaults` into v3 object overrides
 * valid for `colorMode`. Returns `{}` when the category has no user customization so uncustomized
 * object creation keeps factory behavior untouched.
 */
export function resolveUnifiedNewObjectDefaults(
  type: "text" | "datetime" | "shape" | "line",
  colorMode: UnifiedColorMode,
  shapeKind?: string,
  storage: StorageLike | null = defaultStorage(),
  fontOptions?: ResolveUnifiedNewObjectDefaultsOptions,
): Readonly<Record<string, unknown>> {
  const overrides = readRawUserDefaultOverrides(storage);

  if (type === "text") {
    if (Object.keys(overrides.text).length === 0) return {};
    return mapTextLikeOverrides(overrides.text, colorMode, false, fontOptions);
  }

  if (type === "datetime") {
    if (Object.keys(overrides.datetime).length === 0) return {};
    return mapTextLikeOverrides(overrides.datetime, colorMode, true, fontOptions);
  }

  const raw = overrides.shape;
  if (Object.keys(raw).length === 0) return {};

  const out: Record<string, unknown> = {};
  if (typeof raw.line_style === "string" && LINE_STYLE_SET.has(raw.line_style)) {
    out.line_style = raw.line_style;
  }

  if (type === "line") {
    if (typeof raw.stroke === "string") {
      const src = raw.stroke === "none" ? "#000000" : raw.stroke;
      out.stroke_color = mapColorForMode(src, colorMode, { allowNone: false });
    }
    if (typeof raw.stroke_mm === "number" && Number.isFinite(raw.stroke_mm)) {
      out.stroke_width_mm = clamp(raw.stroke_mm, 0.05, 50);
    }
    if (typeof raw.line_start_cap === "string" && ENDPOINT_SET.has(raw.line_start_cap)) {
      out.start_cap = raw.line_start_cap;
    }
    if (typeof raw.line_end_cap === "string" && ENDPOINT_SET.has(raw.line_end_cap)) {
      out.end_cap = raw.line_end_cap;
    }
    if (typeof raw.cap_angle === "number" && Number.isFinite(raw.cap_angle)) {
      out.cap_angle = clamp(raw.cap_angle, 1, 80);
    }
    if (typeof raw.cap_length_mm === "number" && Number.isFinite(raw.cap_length_mm)) {
      out.cap_length_mm = clamp(raw.cap_length_mm, 0.1, 8);
    }
    return out;
  }

  if (typeof raw.stroke === "string") {
    out.stroke_color = mapColorForMode(raw.stroke, colorMode, { allowNone: true });
  }
  if (typeof raw.stroke_mm === "number" && Number.isFinite(raw.stroke_mm)) {
    out.stroke_width_mm = clamp(raw.stroke_mm, 0, 50);
  }
  if (typeof raw.fill_pattern === "string" && FILL_PATTERN_SET.has(raw.fill_pattern)) {
    out.fill_pattern = raw.fill_pattern;
  }
  if (typeof raw.fill === "string") {
    out.fill_color = mapColorForMode(raw.fill, colorMode, { allowNone: true });
  }
  if (out.fill_pattern === "none") {
    out.fill_color = "none";
  } else if (
    out.fill_pattern === "solid" &&
    (out.fill_color === undefined || out.fill_color === "none")
  ) {
    out.fill_color = "#000000";
  }
  if (typeof raw.pattern_color === "string") {
    out.pattern_color = mapColorForMode(raw.pattern_color, colorMode);
  }
  if (typeof raw.pattern_bg === "string") {
    out.pattern_bg =
      raw.pattern_bg === "transparent" || raw.pattern_bg === "none"
        ? raw.pattern_bg
        : mapColorForMode(raw.pattern_bg, colorMode);
  }
  if (typeof raw.pattern_spacing_mm === "number" && Number.isFinite(raw.pattern_spacing_mm)) {
    out.pattern_spacing_mm = clamp(raw.pattern_spacing_mm, 0.4, 20);
  }
  if (shapeKind === "rect" && typeof raw.radius_mm === "number" && Number.isFinite(raw.radius_mm)) {
    out.radius_mm = clamp(raw.radius_mm, 0, 200);
  }
  if (shapeKind === "polygon") {
    if (typeof raw.sides === "number" && Number.isInteger(raw.sides)) {
      out.sides = clamp(raw.sides, 3, 60);
    }
    if (typeof raw.star === "boolean") out.star = raw.star;
    if (typeof raw.star_ratio === "number" && Number.isFinite(raw.star_ratio)) {
      out.star_ratio = clamp(raw.star_ratio, 0, 100);
    }
  }
  return out;
}
