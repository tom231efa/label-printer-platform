import { isAllowedBicolorColor, isValidColorString } from "./color-ops.ts";
import { FILTER_ADJUSTMENT_MAX, FILTER_ADJUSTMENT_MIN } from "./filters.ts";
import {
  ACTIVE_OBJECT_TYPES,
  BICOLOR_IMAGE_MODES,
  type ColorMode,
  FILTER_PRESETS,
  LINE_CAP_STYLES,
  MAX_DASH_SEGMENTS,
  MAX_OBJECT_COUNT,
  MAX_STICKER_PALETTE_SLOTS,
  MAX_TEXT_CONTENT_LENGTH,
  SHAPE_KINDS,
  TEXT_ALIGNS,
  TEXT_DECO_STYLES,
  TRIM_SHAPES,
} from "./schema.ts";
import type { ValidationErrorCode, ValidationIssue } from "./validation.ts";

export const IDENTIFIER_RE = /^[a-zA-Z0-9._-]{1,128}$/;
const MAX_ASSET_PIXEL_DIMENSION = 16_384;
const MAX_STROKE_WIDTH_MM = 50;
const CROP_EPSILON = 1e-6;

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isFiniteNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

export function hasControlChars(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

export function isOneOf<T extends string>(list: readonly T[], value: unknown): value is T {
  return typeof value === "string" && (list as readonly string[]).includes(value);
}

export function pushIssue(
  issues: ValidationIssue[],
  code: ValidationErrorCode,
  path: string,
  params?: Record<string, string | number | boolean>,
): void {
  issues.push(params ? { code, path, params } : { code, path });
}

export function validateColor(
  value: unknown,
  path: string,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (typeof value !== "string" || !isValidColorString(value)) {
    pushIssue(issues, "COLOR_INVALID", path);
    return;
  }
  if (colorMode === "bicolor_black_red" && !isAllowedBicolorColor(value)) {
    pushIssue(issues, "COLOR_NOT_IN_BICOLOR_PALETTE", path, { color: value });
  }
}

export function validateCropRect(value: unknown, path: string, issues: ValidationIssue[]): void {
  if (!isRecord(value)) {
    pushIssue(issues, "IMAGE_CROP_RECT_INVALID", path);
    return;
  }
  const { x, y, w, h } = value;
  if (
    !isFiniteNumber(x) ||
    !isFiniteNumber(y) ||
    !isFiniteNumber(w) ||
    !isFiniteNumber(h) ||
    x < 0 ||
    x > 1 ||
    y < 0 ||
    y > 1 ||
    w <= 0 ||
    w > 1 ||
    h <= 0 ||
    h > 1 ||
    x + w > 1 + CROP_EPSILON ||
    y + h > 1 + CROP_EPSILON
  ) {
    pushIssue(issues, "IMAGE_CROP_RECT_INVALID", path);
  }
}

export function validateImageFilter(value: unknown, path: string, issues: ValidationIssue[]): void {
  if (!isRecord(value)) {
    pushIssue(issues, "IMAGE_FILTER_INVALID", path);
    return;
  }
  const { preset, brightness, contrast, saturation } = value;
  if (!isOneOf(FILTER_PRESETS, preset)) {
    pushIssue(issues, "IMAGE_FILTER_INVALID", `${path}.preset`);
  }
  for (const [key, num] of [
    ["brightness", brightness],
    ["contrast", contrast],
    ["saturation", saturation],
  ] as const) {
    if (!isFiniteNumber(num) || num < FILTER_ADJUSTMENT_MIN || num > FILTER_ADJUSTMENT_MAX) {
      pushIssue(issues, "IMAGE_FILTER_INVALID", `${path}.${key}`, {
        min: FILTER_ADJUSTMENT_MIN,
        max: FILTER_ADJUSTMENT_MAX,
      });
    }
  }
}

function validateDash(value: unknown, path: string, issues: ValidationIssue[]): void {
  if (!Array.isArray(value) || value.length > MAX_DASH_SEGMENTS) {
    pushIssue(issues, "DASH_INVALID", path, { max: MAX_DASH_SEGMENTS });
    return;
  }
  for (let i = 0; i < value.length; i++) {
    const seg = value[i];
    if (!isFiniteNumber(seg) || seg < 0) {
      pushIssue(issues, "DASH_INVALID", `${path}[${String(i)}]`);
    }
  }
}

function validateTextObject(
  obj: Record<string, unknown>,
  path: string,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (typeof obj.content !== "string") {
    pushIssue(issues, "TEXT_CONTENT_INVALID", `${path}.content`);
  } else if (obj.content.length > MAX_TEXT_CONTENT_LENGTH) {
    pushIssue(issues, "TEXT_CONTENT_TOO_LONG", `${path}.content`, {
      max: MAX_TEXT_CONTENT_LENGTH,
      actual: obj.content.length,
    });
  }

  if (
    typeof obj.font_family !== "string" ||
    obj.font_family.trim().length === 0 ||
    obj.font_family.length > 200 ||
    hasControlChars(obj.font_family)
  ) {
    pushIssue(issues, "TEXT_FONT_INVALID", `${path}.font_family`);
  }

  if (!isFiniteNumber(obj.font_size_pt) || obj.font_size_pt < 1 || obj.font_size_pt > 500) {
    pushIssue(issues, "TEXT_METRICS_INVALID", `${path}.font_size_pt`);
  }

  for (const flag of ["bold", "italic", "underline", "vertical"] as const) {
    if (typeof obj[flag] !== "boolean") {
      pushIssue(issues, "OBJECT_FLAG_INVALID", `${path}.${flag}`);
    }
  }

  if (!isOneOf(TEXT_ALIGNS, obj.align)) {
    pushIssue(issues, "TEXT_ALIGN_INVALID", `${path}.align`);
  }

  if (!isFiniteNumber(obj.line_height) || obj.line_height < 0.5 || obj.line_height > 5) {
    pushIssue(issues, "TEXT_METRICS_INVALID", `${path}.line_height`);
  }

  if (!isFiniteNumber(obj.letter_spacing) || obj.letter_spacing < -50 || obj.letter_spacing > 200) {
    pushIssue(issues, "TEXT_METRICS_INVALID", `${path}.letter_spacing`);
  }

  if (!isRecord(obj.fill) || obj.fill.kind !== "solid") {
    pushIssue(issues, "TEXT_FILL_INVALID", `${path}.fill`);
  } else {
    validateColor(obj.fill.color, `${path}.fill.color`, colorMode, issues);
  }

  if (!isRecord(obj.deco) || !isOneOf(TEXT_DECO_STYLES, obj.deco.style)) {
    pushIssue(issues, "TEXT_DECO_INVALID", `${path}.deco`);
    return;
  }

  const style = obj.deco.style;
  const hasOutline = style === "outline" || style === "shadow_outline";
  const hasShadow = style === "shadow" || style === "shadow_outline";

  if (
    !isFiniteNumber(obj.deco.stroke_width_mm) ||
    obj.deco.stroke_width_mm < 0 ||
    obj.deco.stroke_width_mm > 20
  ) {
    pushIssue(issues, "TEXT_DECO_INVALID", `${path}.deco.stroke_width_mm`);
  }
  if (typeof obj.deco.stroke_color !== "string" || !isValidColorString(obj.deco.stroke_color)) {
    pushIssue(issues, "COLOR_INVALID", `${path}.deco.stroke_color`);
  } else if (hasOutline) {
    validateColor(obj.deco.stroke_color, `${path}.deco.stroke_color`, colorMode, issues);
  }

  if (typeof obj.deco.shadow_color !== "string" || !isValidColorString(obj.deco.shadow_color)) {
    pushIssue(issues, "COLOR_INVALID", `${path}.deco.shadow_color`);
  } else if (hasShadow) {
    validateColor(obj.deco.shadow_color, `${path}.deco.shadow_color`, colorMode, issues);
  }

  if (
    !isFiniteNumber(obj.deco.shadow_blur_mm) ||
    obj.deco.shadow_blur_mm < 0 ||
    obj.deco.shadow_blur_mm > 20 ||
    !isFiniteNumber(obj.deco.shadow_offset_x_mm) ||
    !isFiniteNumber(obj.deco.shadow_offset_y_mm)
  ) {
    pushIssue(issues, "TEXT_DECO_INVALID", `${path}.deco`);
  }
}

function validateImageObject(
  obj: Record<string, unknown>,
  path: string,
  issues: ValidationIssue[],
): void {
  if (typeof obj.asset_id !== "string" || !IDENTIFIER_RE.test(obj.asset_id)) {
    pushIssue(issues, "IMAGE_ASSET_ID_INVALID", `${path}.asset_id`);
  }
  if (
    !Number.isInteger(obj.natural_width) ||
    (obj.natural_width as number) <= 0 ||
    (obj.natural_width as number) > MAX_ASSET_PIXEL_DIMENSION ||
    !Number.isInteger(obj.natural_height) ||
    (obj.natural_height as number) <= 0 ||
    (obj.natural_height as number) > MAX_ASSET_PIXEL_DIMENSION
  ) {
    pushIssue(issues, "IMAGE_DIMENSIONS_INVALID", `${path}.natural_width`);
  }
  validateCropRect(obj.crop_rect, `${path}.crop_rect`, issues);
  if (!isOneOf(TRIM_SHAPES, obj.trim_shape)) {
    pushIssue(issues, "IMAGE_TRIM_SHAPE_INVALID", `${path}.trim_shape`);
  }
  validateImageFilter(obj.filter, `${path}.filter`, issues);
  if (!isOneOf(BICOLOR_IMAGE_MODES, obj.bicolor_mode)) {
    pushIssue(issues, "IMAGE_BICOLOR_MODE_INVALID", `${path}.bicolor_mode`);
  }
}

function validateShapeObject(
  obj: Record<string, unknown>,
  path: string,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (!isOneOf(SHAPE_KINDS, obj.shape_kind)) {
    pushIssue(issues, "SHAPE_KIND_INVALID", `${path}.shape_kind`);
  }
  if (!isFiniteNumber(obj.corner_radius_mm) || obj.corner_radius_mm < 0) {
    pushIssue(issues, "SHAPE_CORNER_RADIUS_INVALID", `${path}.corner_radius_mm`);
  }

  if (!isRecord(obj.fill)) {
    pushIssue(issues, "SHAPE_FILL_INVALID", `${path}.fill`);
  } else if (obj.fill.kind === "solid") {
    validateColor(obj.fill.color, `${path}.fill.color`, colorMode, issues);
  } else if (obj.fill.kind !== "none") {
    pushIssue(issues, "SHAPE_FILL_INVALID", `${path}.fill.kind`);
  }

  if (
    !isFiniteNumber(obj.stroke_width_mm) ||
    obj.stroke_width_mm < 0 ||
    obj.stroke_width_mm > MAX_STROKE_WIDTH_MM
  ) {
    pushIssue(issues, "STROKE_INVALID", `${path}.stroke_width_mm`);
  } else if (obj.stroke_width_mm > 0) {
    validateColor(obj.stroke_color, `${path}.stroke_color`, colorMode, issues);
  } else if (typeof obj.stroke_color !== "string" || !isValidColorString(obj.stroke_color)) {
    pushIssue(issues, "COLOR_INVALID", `${path}.stroke_color`);
  }

  validateDash(obj.dash, `${path}.dash`, issues);
}

function validateLineObject(
  obj: Record<string, unknown>,
  path: string,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  for (const coord of ["x1_mm", "y1_mm", "x2_mm", "y2_mm"] as const) {
    if (!isFiniteNumber(obj[coord])) {
      pushIssue(issues, "LINE_COORDS_INVALID", `${path}.${coord}`);
    }
  }
  if (
    !isFiniteNumber(obj.stroke_width_mm) ||
    obj.stroke_width_mm <= 0 ||
    obj.stroke_width_mm > MAX_STROKE_WIDTH_MM
  ) {
    pushIssue(issues, "STROKE_INVALID", `${path}.stroke_width_mm`);
  }
  validateColor(obj.stroke_color, `${path}.stroke_color`, colorMode, issues);
  validateDash(obj.dash, `${path}.dash`, issues);

  if (!isOneOf(LINE_CAP_STYLES, obj.start_cap)) {
    pushIssue(issues, "LINE_CAP_UNSUPPORTED", `${path}.start_cap`);
  }
  if (!isOneOf(LINE_CAP_STYLES, obj.end_cap)) {
    pushIssue(issues, "LINE_CAP_UNSUPPORTED", `${path}.end_cap`);
  }
}

function validateStickerObject(
  obj: Record<string, unknown>,
  path: string,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (typeof obj.sticker_id !== "string" || !IDENTIFIER_RE.test(obj.sticker_id)) {
    pushIssue(issues, "STICKER_ID_INVALID", `${path}.sticker_id`);
  }
  if (!isRecord(obj.palette_overrides)) {
    pushIssue(issues, "STICKER_PALETTE_EXCEEDED", `${path}.palette_overrides`);
    return;
  }
  const entries = Object.entries(obj.palette_overrides);
  if (entries.length > MAX_STICKER_PALETTE_SLOTS) {
    pushIssue(issues, "STICKER_PALETTE_EXCEEDED", `${path}.palette_overrides`, {
      max: MAX_STICKER_PALETTE_SLOTS,
      actual: entries.length,
    });
  }
  for (const [slot, color] of entries) {
    if (slot.trim().length === 0 || hasControlChars(slot)) {
      pushIssue(issues, "STICKER_PALETTE_EXCEEDED", `${path}.palette_overrides.${slot}`);
      continue;
    }
    validateColor(color, `${path}.palette_overrides.${slot}`, colorMode, issues);
  }
}

export function validateObjects(
  objects: unknown,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (!Array.isArray(objects)) {
    pushIssue(issues, "OBJECTS_NOT_ARRAY", "objects");
    return;
  }
  if (objects.length > MAX_OBJECT_COUNT) {
    pushIssue(issues, "OBJECTS_COUNT_EXCEEDED", "objects", {
      max: MAX_OBJECT_COUNT,
      actual: objects.length,
    });
  }

  const seenIds = new Set<string>();

  for (let i = 0; i < objects.length; i++) {
    const item = objects[i];
    const path = `objects[${String(i)}]`;
    if (!isRecord(item)) {
      pushIssue(issues, "OBJECT_NOT_OBJECT", path);
      continue;
    }

    if (typeof item.id !== "string" || !IDENTIFIER_RE.test(item.id)) {
      pushIssue(issues, "OBJECT_ID_INVALID", `${path}.id`);
    } else if (seenIds.has(item.id)) {
      pushIssue(issues, "OBJECT_ID_DUPLICATE", `${path}.id`, { id: item.id });
    } else {
      seenIds.add(item.id);
    }

    if (typeof item.name !== "string" || item.name.length > 200 || hasControlChars(item.name)) {
      pushIssue(issues, "OBJECT_NAME_INVALID", `${path}.name`);
    }

    const isLine = item.type === "line";
    if (
      !isFiniteNumber(item.x_mm) ||
      !isFiniteNumber(item.y_mm) ||
      !isFiniteNumber(item.width_mm) ||
      !isFiniteNumber(item.height_mm) ||
      (isLine ? item.width_mm < 0 || item.height_mm < 0 : item.width_mm <= 0 || item.height_mm <= 0)
    ) {
      pushIssue(issues, "OBJECT_GEOMETRY_INVALID", path);
    }

    if (!isFiniteNumber(item.rotation_deg) || item.rotation_deg < -360 || item.rotation_deg > 360) {
      pushIssue(issues, "OBJECT_ROTATION_OUT_OF_RANGE", `${path}.rotation_deg`);
    }

    if (!isFiniteNumber(item.opacity) || item.opacity < 0 || item.opacity > 1) {
      pushIssue(issues, "OBJECT_OPACITY_OUT_OF_RANGE", `${path}.opacity`);
    }

    for (const flag of ["flip_x", "flip_y", "visible", "locked"] as const) {
      if (typeof item[flag] !== "boolean") {
        pushIssue(issues, "OBJECT_FLAG_INVALID", `${path}.${flag}`);
      }
    }

    if (item.type === "cutline") {
      pushIssue(issues, "OBJECT_TYPE_UNSUPPORTED", `${path}.type`, { type: "cutline" });
      continue;
    }

    if (!isOneOf(ACTIVE_OBJECT_TYPES, item.type)) {
      pushIssue(issues, "OBJECT_TYPE_UNKNOWN", `${path}.type`, {
        type: String(item.type),
      });
      continue;
    }

    switch (item.type) {
      case "text":
        validateTextObject(item, path, colorMode, issues);
        break;
      case "image":
        validateImageObject(item, path, issues);
        break;
      case "shape":
        validateShapeObject(item, path, colorMode, issues);
        break;
      case "line":
        validateLineObject(item, path, colorMode, issues);
        break;
      case "sticker":
        validateStickerObject(item, path, colorMode, issues);
        break;
    }
  }
}
