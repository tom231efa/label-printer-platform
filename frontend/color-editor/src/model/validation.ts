import {
  findVc500wRollByWidth,
  getCanvasDisplaySizeMm,
  QL_BICOLOR_MAX_LENGTH_MM,
  QL_BICOLOR_MIN_LENGTH_MM,
  QL_BICOLOR_WIDTH_MM,
} from "./geometry.ts";
import {
  CANVAS_ORIENTATIONS,
  COLOR_DOCUMENT_SCHEMA_VERSION,
  COLOR_MODES,
  type ColorDocument,
  type ColorMode,
  IMAGE_FIT_MODES,
  MARGIN_PRESETS,
  VC500W_PRINT_MODES,
} from "./schema.ts";
import {
  IDENTIFIER_RE,
  isFiniteNumber,
  isOneOf,
  isRecord,
  pushIssue,
  validateColor,
  validateCropRect,
  validateImageFilter,
  validateObjects,
} from "./validation-objects.ts";

export type ValidationErrorCode =
  | "DOC_NOT_OBJECT"
  | "SCHEMA_VERSION_UNSUPPORTED"
  | "COLOR_MODE_INVALID"
  | "CANVAS_INVALID"
  | "CANVAS_WIDTH_UNSUPPORTED"
  | "CANVAS_LENGTH_OUT_OF_RANGE"
  | "CANVAS_ORIENTATION_INVALID"
  | "CANVAS_MARGIN_PRESET_INVALID"
  | "CANVAS_MARGIN_INVALID"
  | "CANVAS_MARGIN_EXCEEDS_SIZE"
  | "CANVAS_BLEED_INVALID"
  | "CANVAS_DPI_INVALID"
  | "BACKGROUND_INVALID"
  | "BACKGROUND_KIND_UNSUPPORTED"
  | "FRAME_INVALID"
  | "OBJECTS_NOT_ARRAY"
  | "OBJECTS_COUNT_EXCEEDED"
  | "OBJECT_NOT_OBJECT"
  | "OBJECT_ID_INVALID"
  | "OBJECT_ID_DUPLICATE"
  | "OBJECT_TYPE_UNKNOWN"
  | "OBJECT_TYPE_UNSUPPORTED"
  | "OBJECT_NAME_INVALID"
  | "OBJECT_GEOMETRY_INVALID"
  | "OBJECT_ROTATION_OUT_OF_RANGE"
  | "OBJECT_OPACITY_OUT_OF_RANGE"
  | "OBJECT_FLAG_INVALID"
  | "TEXT_CONTENT_INVALID"
  | "TEXT_CONTENT_TOO_LONG"
  | "TEXT_FONT_INVALID"
  | "TEXT_ALIGN_INVALID"
  | "TEXT_METRICS_INVALID"
  | "TEXT_FILL_INVALID"
  | "TEXT_DECO_INVALID"
  | "IMAGE_ASSET_ID_INVALID"
  | "IMAGE_DIMENSIONS_INVALID"
  | "IMAGE_CROP_RECT_INVALID"
  | "IMAGE_TRIM_SHAPE_INVALID"
  | "IMAGE_FILTER_INVALID"
  | "IMAGE_BICOLOR_MODE_INVALID"
  | "SHAPE_KIND_INVALID"
  | "SHAPE_CORNER_RADIUS_INVALID"
  | "SHAPE_FILL_INVALID"
  | "STROKE_INVALID"
  | "DASH_INVALID"
  | "LINE_COORDS_INVALID"
  | "LINE_CAP_UNSUPPORTED"
  | "STICKER_ID_INVALID"
  | "STICKER_PALETTE_EXCEEDED"
  | "COLOR_INVALID"
  | "COLOR_NOT_IN_BICOLOR_PALETTE"
  | "PRINT_PREFS_INVALID"
  | "PRINT_MODE_INVALID"
  | "PRINT_BRIGHTNESS_OUT_OF_RANGE"
  | "PRINT_COLOR_BALANCE_INVALID"
  | "PRINT_CUT_MODE_INVALID";

export interface ValidationIssue {
  code: ValidationErrorCode;
  path: string;
  params?: Record<string, string | number | boolean>;
}

export interface ValidationResult {
  valid: boolean;
  issues: ValidationIssue[];
}

const MAX_BLEED_MM = 5;
const MIN_REFERENCE_DPI = 72;
const MAX_REFERENCE_DPI = 1200;

function validateCanvas(canvas: unknown, colorMode: ColorMode, issues: ValidationIssue[]): void {
  if (!isRecord(canvas)) {
    pushIssue(issues, "CANVAS_INVALID", "canvas");
    return;
  }

  const widthMm = canvas.width_mm;
  const lengthMm = canvas.length_mm;
  const orientation = canvas.orientation;

  if (!isFiniteNumber(widthMm)) {
    pushIssue(issues, "CANVAS_WIDTH_UNSUPPORTED", "canvas.width_mm");
  } else if (colorMode === "full_color") {
    const roll = findVc500wRollByWidth(widthMm);
    if (!roll) {
      pushIssue(issues, "CANVAS_WIDTH_UNSUPPORTED", "canvas.width_mm", { width: widthMm });
    } else if (
      !isFiniteNumber(lengthMm) ||
      lengthMm < roll.minLengthMm ||
      lengthMm > roll.maxLengthMm
    ) {
      pushIssue(issues, "CANVAS_LENGTH_OUT_OF_RANGE", "canvas.length_mm", {
        min: roll.minLengthMm,
        max: roll.maxLengthMm,
      });
    }
  } else {
    if (widthMm !== QL_BICOLOR_WIDTH_MM) {
      pushIssue(issues, "CANVAS_WIDTH_UNSUPPORTED", "canvas.width_mm", {
        expected: QL_BICOLOR_WIDTH_MM,
        width: widthMm,
      });
    }
    if (
      !isFiniteNumber(lengthMm) ||
      lengthMm < QL_BICOLOR_MIN_LENGTH_MM ||
      lengthMm > QL_BICOLOR_MAX_LENGTH_MM
    ) {
      pushIssue(issues, "CANVAS_LENGTH_OUT_OF_RANGE", "canvas.length_mm", {
        min: QL_BICOLOR_MIN_LENGTH_MM,
        max: QL_BICOLOR_MAX_LENGTH_MM,
      });
    }
  }

  if (typeof canvas.auto_length !== "boolean") {
    pushIssue(issues, "CANVAS_INVALID", "canvas.auto_length");
  }

  if (!isOneOf(CANVAS_ORIENTATIONS, orientation)) {
    pushIssue(issues, "CANVAS_ORIENTATION_INVALID", "canvas.orientation");
  }

  if (!isOneOf(MARGIN_PRESETS, canvas.margin_preset)) {
    pushIssue(issues, "CANVAS_MARGIN_PRESET_INVALID", "canvas.margin_preset");
  }

  const margins = canvas.margin_mm;
  if (!isRecord(margins)) {
    pushIssue(issues, "CANVAS_MARGIN_INVALID", "canvas.margin_mm");
  } else {
    const { top, right, bottom, left } = margins;
    const allValid =
      isFiniteNumber(top) &&
      top >= 0 &&
      isFiniteNumber(right) &&
      right >= 0 &&
      isFiniteNumber(bottom) &&
      bottom >= 0 &&
      isFiniteNumber(left) &&
      left >= 0;
    if (!allValid) {
      pushIssue(issues, "CANVAS_MARGIN_INVALID", "canvas.margin_mm");
    } else if (
      isFiniteNumber(widthMm) &&
      isFiniteNumber(lengthMm) &&
      isOneOf(CANVAS_ORIENTATIONS, orientation)
    ) {
      const display = getCanvasDisplaySizeMm({
        width_mm: widthMm,
        length_mm: lengthMm,
        orientation,
      });
      if (left + right >= display.widthMm || top + bottom >= display.heightMm) {
        pushIssue(issues, "CANVAS_MARGIN_EXCEEDS_SIZE", "canvas.margin_mm");
      }
    }
  }

  if (!isFiniteNumber(canvas.bleed_mm) || canvas.bleed_mm < 0 || canvas.bleed_mm > MAX_BLEED_MM) {
    pushIssue(issues, "CANVAS_BLEED_INVALID", "canvas.bleed_mm", { max: MAX_BLEED_MM });
  }

  if (
    !isFiniteNumber(canvas.reference_dpi) ||
    canvas.reference_dpi < MIN_REFERENCE_DPI ||
    canvas.reference_dpi > MAX_REFERENCE_DPI
  ) {
    pushIssue(issues, "CANVAS_DPI_INVALID", "canvas.reference_dpi", {
      min: MIN_REFERENCE_DPI,
      max: MAX_REFERENCE_DPI,
    });
  }
}

function validateBackground(
  background: unknown,
  colorMode: ColorMode,
  issues: ValidationIssue[],
): void {
  if (!isRecord(background)) {
    pushIssue(issues, "BACKGROUND_INVALID", "background");
    return;
  }

  const kind = background.kind;
  if (kind === "color") {
    validateColor(background.color, "background.color", colorMode, issues);
    return;
  }

  if (kind === "pattern") {
    if (typeof background.pattern_id !== "string" || !IDENTIFIER_RE.test(background.pattern_id)) {
      pushIssue(issues, "BACKGROUND_INVALID", "background.pattern_id");
    }
    validateColor(background.primary_color, "background.primary_color", colorMode, issues);
    validateColor(background.secondary_color, "background.secondary_color", colorMode, issues);
    if (!isFiniteNumber(background.scale) || background.scale < 0.1 || background.scale > 10) {
      pushIssue(issues, "BACKGROUND_INVALID", "background.scale");
    }
    if (
      !isFiniteNumber(background.rotation_deg) ||
      background.rotation_deg < -360 ||
      background.rotation_deg > 360
    ) {
      pushIssue(issues, "BACKGROUND_INVALID", "background.rotation_deg");
    }
    return;
  }

  if (kind === "image") {
    if (typeof background.asset_id !== "string" || !IDENTIFIER_RE.test(background.asset_id)) {
      pushIssue(issues, "IMAGE_ASSET_ID_INVALID", "background.asset_id");
    }
    if (!isOneOf(IMAGE_FIT_MODES, background.fit)) {
      pushIssue(issues, "BACKGROUND_INVALID", "background.fit");
    }
    validateCropRect(background.crop_rect, "background.crop_rect", issues);
    validateImageFilter(background.filter, "background.filter", issues);
    if (!isFiniteNumber(background.opacity) || background.opacity < 0 || background.opacity > 1) {
      pushIssue(issues, "OBJECT_OPACITY_OUT_OF_RANGE", "background.opacity");
    }
    return;
  }

  pushIssue(issues, "BACKGROUND_KIND_UNSUPPORTED", "background.kind");
}

function validateFrame(frame: unknown, colorMode: ColorMode, issues: ValidationIssue[]): void {
  if (frame === null) return;
  if (!isRecord(frame)) {
    pushIssue(issues, "FRAME_INVALID", "frame");
    return;
  }
  if (typeof frame.frame_id !== "string" || !IDENTIFIER_RE.test(frame.frame_id)) {
    pushIssue(issues, "FRAME_INVALID", "frame.frame_id");
  }
  validateColor(frame.primary_color, "frame.primary_color", colorMode, issues);
  validateColor(frame.secondary_color, "frame.secondary_color", colorMode, issues);
  if (!isFiniteNumber(frame.inset_mm) || frame.inset_mm < 0 || frame.inset_mm > 50) {
    pushIssue(issues, "FRAME_INVALID", "frame.inset_mm");
  }
  if (!isFiniteNumber(frame.stroke_scale) || frame.stroke_scale < 0.1 || frame.stroke_scale > 10) {
    pushIssue(issues, "FRAME_INVALID", "frame.stroke_scale");
  }
}

function validatePrintPrefs(prefs: unknown, colorMode: ColorMode, issues: ValidationIssue[]): void {
  if (!isRecord(prefs)) {
    pushIssue(issues, "PRINT_PREFS_INVALID", "print_prefs");
    return;
  }

  if (!isOneOf(VC500W_PRINT_MODES, prefs.mode)) {
    pushIssue(issues, "PRINT_MODE_INVALID", "print_prefs.mode");
  }

  if (
    !Number.isInteger(prefs.brightness) ||
    (prefs.brightness as number) < -3 ||
    (prefs.brightness as number) > 3
  ) {
    pushIssue(issues, "PRINT_BRIGHTNESS_OUT_OF_RANGE", "print_prefs.brightness", {
      min: -3,
      max: 3,
    });
  }

  const cb = prefs.color_balance;
  if (
    !Array.isArray(cb) ||
    cb.length !== 3 ||
    !cb.every((v) => Number.isInteger(v) && (v as number) >= -3 && (v as number) <= 3)
  ) {
    pushIssue(issues, "PRINT_COLOR_BALANCE_INVALID", "print_prefs.color_balance", {
      min: -3,
      max: 3,
    });
  }

  const allowedCutModes =
    colorMode === "bicolor_black_red" ? (["full", "none"] as const) : (["full", "half"] as const);
  if (!isOneOf(allowedCutModes, prefs.cut_mode)) {
    pushIssue(issues, "PRINT_CUT_MODE_INVALID", "print_prefs.cut_mode");
  }
}

/**
 * Validates an arbitrary unknown value against the `ColorDocument` v2 schema and hardware bounds.
 * Returns structured error codes only; user-facing text belongs in the UI i18n dictionary.
 */
export function validateDocument(doc: unknown): ValidationResult {
  const issues: ValidationIssue[] = [];

  if (!isRecord(doc)) {
    pushIssue(issues, "DOC_NOT_OBJECT", "");
    return { valid: false, issues };
  }

  if (doc.schema_version !== COLOR_DOCUMENT_SCHEMA_VERSION) {
    pushIssue(issues, "SCHEMA_VERSION_UNSUPPORTED", "schema_version", {
      expected: COLOR_DOCUMENT_SCHEMA_VERSION,
    });
  }

  let colorMode: ColorMode = "full_color";
  if (isOneOf(COLOR_MODES, doc.color_mode)) {
    colorMode = doc.color_mode;
  } else {
    pushIssue(issues, "COLOR_MODE_INVALID", "color_mode");
  }

  validateCanvas(doc.canvas, colorMode, issues);
  validateBackground(doc.background, colorMode, issues);
  validateFrame(doc.frame, colorMode, issues);
  validateObjects(doc.objects, colorMode, issues);
  validatePrintPrefs(doc.print_prefs, colorMode, issues);

  return { valid: issues.length === 0, issues };
}

export function assertValidDocument(doc: unknown): asserts doc is ColorDocument {
  const result = validateDocument(doc);
  if (!result.valid) {
    const summary = result.issues.map((item) => `${item.code}@${item.path}`).join(", ");
    throw new Error(`Invalid ColorDocument: ${summary}`);
  }
}
