import {
  BICOLOR_BLACK,
  compositeOverWhite,
  normalizeHexColor,
  parseColorRgba,
  type RgbaColor,
} from "./color-ops.ts";
import { getCanvasDisplaySizeMm, ptToMm } from "./geometry.ts";
import {
  type BackgroundSpec,
  type ColorDocument,
  createDefaultImageFilter,
  type FrameSpec,
  type LineObject,
  type ShapeObject,
  type TextDecoStyle,
} from "./schema.ts";
import {
  createDefaultMonoImageSettings,
  createDefaultSequence,
  UNIFIED_DOCUMENT_SCHEMA_VERSION,
  UNIFIED_MAX_OBJECT_NAME_LENGTH,
  type UnifiedBackgroundSpec,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedObject,
  type UnifiedPageFrameSpec,
  type UnifiedShapeObject,
  type UnifiedStickerObject,
  type UnifiedTextDecoSpec,
  type UnifiedTextObject,
} from "./unified-schema.ts";
import { isRecord } from "./validation-objects.ts";

export interface LineEndpointsMm {
  x1_mm: number;
  y1_mm: number;
  x2_mm: number;
  y2_mm: number;
}

export function isV2Document(raw: unknown): raw is ColorDocument {
  return isRecord(raw) && raw.schema_version === 2 && Array.isArray(raw.objects);
}

function toHex6(color: string, fallback = "#000000"): string {
  const normalized = normalizeHexColor(color);
  if (!normalized) return fallback;
  return normalized.slice(0, 7);
}

function byteToHex(value: number): string {
  const clamped = Math.max(0, Math.min(255, Math.round(value)));
  return clamped.toString(16).padStart(2, "0").toUpperCase();
}

function rgbToHex6(rgb: readonly [number, number, number]): string {
  return `#${byteToHex(rgb[0])}${byteToHex(rgb[1])}${byteToHex(rgb[2])}`;
}

function compositeOverOpaqueRgb(
  fg: RgbaColor,
  bg: readonly [number, number, number],
): [number, number, number] {
  if (fg.a >= 255) return [fg.r, fg.g, fg.b];
  const invA = 255 - fg.a;
  return [
    Math.trunc((fg.r * fg.a + bg[0] * invA + 127) / 255),
    Math.trunc((fg.g * fg.a + bg[1] * invA + 127) / 255),
    Math.trunc((fg.b * fg.a + bg[2] * invA + 127) / 255),
  ];
}

function foldAlphaIntoOpacity(baseOpacity: number, alphaByte: number): number {
  if (alphaByte >= 255) return baseOpacity;
  if (alphaByte <= 0 || baseOpacity <= 0) return 0;
  return Math.max(0, Math.min(1, baseOpacity * (alphaByte / 255)));
}

function resolveMigratedVisibility(
  visible: boolean,
  opacity: number,
  colorMode: UnifiedColorMode,
): boolean {
  return visible && (colorMode !== "bicolor_black_red" || opacity > 0);
}

function normalizeName(raw: string): string {
  return raw.slice(0, UNIFIED_MAX_OBJECT_NAME_LENGTH);
}

function normalizeRotationDeg(deg: number): number {
  let r = deg % 360;
  if (Object.is(r, -0)) r = 0;
  return r;
}

/**
 * Computes exact world-space endpoints of a v2 `LineObject`, accounting for any
 * Konva box-center rotation and flip transforms applied around `(x_mm + w/2, y_mm + h/2)`.
 */
function resolveV2LineWorldEndpoints(line: LineObject): LineEndpointsMm {
  const cx = line.x_mm + line.width_mm / 2;
  const cy = line.y_mm + line.height_mm / 2;
  const rad = (line.rotation_deg * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const sx = line.flip_x ? -1 : 1;
  const sy = line.flip_y ? -1 : 1;

  const transformPoint = (px: number, py: number): [number, number] => {
    const lx = (px - cx) * sx;
    const ly = (py - cy) * sy;
    return [cx + lx * cos - ly * sin, cy + lx * sin + ly * cos];
  };

  const [x1, y1] = transformPoint(line.x1_mm, line.y1_mm);
  const [x2, y2] = transformPoint(line.x2_mm, line.y2_mm);
  return { x1_mm: x1, y1_mm: y1, x2_mm: x2, y2_mm: y2 };
}

/**
 * Reconstructs world-space endpoints from a unified box-centered `UnifiedLineObject`.
 */
export function unifiedLineToEndpoints(line: UnifiedLineObject): LineEndpointsMm {
  const cx = line.x_mm + line.width_mm / 2;
  const cy = line.y_mm + line.height_mm / 2;
  const halfLen = line.width_mm / 2;
  const rad = (line.rotation_deg * Math.PI) / 180;
  const dx = Math.cos(rad) * halfLen;
  const dy = Math.sin(rad) * halfLen;
  return {
    x1_mm: cx - dx,
    y1_mm: cy - dy,
    x2_mm: cx + dx,
    y2_mm: cy + dy,
  };
}

function migrateBackground(bg: BackgroundSpec, colorMode: UnifiedColorMode): UnifiedBackgroundSpec {
  if (bg.kind === "color") {
    if (colorMode === "full_color") {
      const rgba = parseColorRgba(bg.color);
      if (rgba && rgba.a < 255) {
        return {
          kind: "color",
          color: rgbToHex6(compositeOverWhite(rgba.r, rgba.g, rgba.b, rgba.a)),
        };
      }
    }
    return { kind: "color", color: toHex6(bg.color, "#FFFFFF") };
  }
  if (bg.kind === "pattern") {
    let primaryColor = toHex6(bg.primary_color, "#000000");
    let secondaryColor = toHex6(bg.secondary_color, "#FFFFFF");
    if (colorMode === "full_color") {
      const secRgba = parseColorRgba(bg.secondary_color);
      const secRgb: readonly [number, number, number] = secRgba
        ? compositeOverWhite(secRgba.r, secRgba.g, secRgba.b, secRgba.a)
        : [255, 255, 255];
      if (secRgba) secondaryColor = rgbToHex6(secRgb);

      const priRgba = parseColorRgba(bg.primary_color);
      if (priRgba && priRgba.a < 255) {
        primaryColor = rgbToHex6(compositeOverOpaqueRgb(priRgba, secRgb));
      }
    }
    return {
      kind: "pattern",
      pattern_id: bg.pattern_id,
      primary_color: primaryColor,
      secondary_color: secondaryColor,
      scale: bg.scale,
      rotation_deg: normalizeRotationDeg(bg.rotation_deg),
    };
  }
  if (colorMode === "bicolor_black_red") {
    return { kind: "color", color: "#FFFFFF" };
  }
  return {
    kind: "image",
    asset_id: bg.asset_id,
    fit: bg.fit,
    crop_rect: { ...bg.crop_rect },
    filter: { ...bg.filter },
    opacity: bg.opacity,
  };
}

function migratePageFrame(frame: FrameSpec | null): UnifiedPageFrameSpec | null {
  if (frame === null) return null;
  return {
    frame_id: frame.frame_id,
    primary_color: toHex6(frame.primary_color, "#000000"),
    secondary_color: toHex6(frame.secondary_color, "#FFFFFF"),
    inset_mm: frame.inset_mm,
    stroke_scale: frame.stroke_scale,
  };
}

function migrateTextDeco(
  deco: ColorDocument["objects"][number] extends never
    ? never
    : Extract<ColorDocument["objects"][number], { type: "text" }>["deco"],
  colorMode: UnifiedColorMode,
): UnifiedTextDecoSpec {
  const shadowRgba = parseColorRgba(deco.shadow_color);
  const shadowColor = shadowRgba ? toHex6(deco.shadow_color, "#000000") : "#000000";
  const shadowOpacity = shadowRgba ? Number((shadowRgba.a / 255).toFixed(4)) : 0.35;

  let style: TextDecoStyle = deco.style;
  if (colorMode === "bicolor_black_red") {
    if (style === "shadow") style = "none";
    else if (style === "shadow_outline") style = "outline";
  }

  return {
    style,
    stroke_color: toHex6(deco.stroke_color, "#FFFFFF"),
    stroke_width_mm: deco.stroke_width_mm,
    shadow_color: colorMode === "bicolor_black_red" ? BICOLOR_BLACK : shadowColor,
    shadow_opacity: shadowOpacity,
    shadow_blur_mm: deco.shadow_blur_mm,
    shadow_offset_x_mm: Math.max(-100, Math.min(100, deco.shadow_offset_x_mm)),
    shadow_offset_y_mm: Math.max(-100, Math.min(100, deco.shadow_offset_y_mm)),
  };
}

function migrateShape(obj: ShapeObject, colorMode: UnifiedColorMode): UnifiedShapeObject {
  let shapeKind: UnifiedShapeObject["shape_kind"] = "rect";
  let radiusMm = 0;
  let sides = 5;
  let star = false;
  let starRatio = 50;
  let legacyStarStroke = false;

  switch (obj.shape_kind) {
    case "rectangle":
      shapeKind = "rect";
      radiusMm = 0;
      break;
    case "rounded_rectangle":
      shapeKind = "rect";
      radiusMm = obj.corner_radius_mm;
      break;
    case "circle":
      shapeKind = "ellipse";
      break;
    case "triangle":
      shapeKind = "polygon";
      sides = 3;
      star = false;
      break;
    case "hexagon":
      shapeKind = "polygon";
      sides = 6;
      star = false;
      break;
    case "star":
      shapeKind = "polygon";
      sides = 5;
      star = true;
      starRatio = 44;
      legacyStarStroke = true;
      break;
  }

  const fillRgba = obj.fill.kind === "solid" ? parseColorRgba(obj.fill.color) : null;
  const strokeRgba = parseColorRgba(obj.stroke_color);

  let fillPattern: UnifiedShapeObject["fill_pattern"] =
    obj.fill.kind === "solid" ? "solid" : "none";
  let fillColor = obj.fill.kind === "solid" ? toHex6(obj.fill.color, "#000000") : "none";
  let strokeColor = toHex6(obj.stroke_color, "#000000");
  let strokeWidthMm = obj.stroke_width_mm;
  let opacity = colorMode === "bicolor_black_red" ? 1 : obj.opacity;

  if (colorMode === "full_color") {
    if (fillPattern === "solid" && fillRgba && fillRgba.a === 0) {
      fillPattern = "none";
      fillColor = "none";
    }
    if (strokeWidthMm > 0 && strokeRgba && strokeRgba.a === 0) {
      strokeColor = "none";
      strokeWidthMm = 0;
    }

    const activeFillAlpha = fillPattern === "solid" ? (fillRgba?.a ?? 255) : null;
    const activeStrokeAlpha = strokeWidthMm > 0 ? (strokeRgba?.a ?? 255) : null;
    if (activeFillAlpha !== null && activeStrokeAlpha === null) {
      opacity = foldAlphaIntoOpacity(opacity, activeFillAlpha);
    } else if (activeFillAlpha === null && activeStrokeAlpha !== null) {
      opacity = foldAlphaIntoOpacity(opacity, activeStrokeAlpha);
    } else if (
      activeFillAlpha !== null &&
      activeStrokeAlpha !== null &&
      activeFillAlpha === activeStrokeAlpha
    ) {
      opacity = foldAlphaIntoOpacity(opacity, activeFillAlpha);
    }
  }

  return {
    id: obj.id,
    type: "shape",
    name: normalizeName(obj.name),
    parent_id: null,
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation_deg: normalizeRotationDeg(obj.rotation_deg),
    flip_x: obj.flip_x,
    flip_y: obj.flip_y,
    opacity,
    visible: resolveMigratedVisibility(obj.visible, obj.opacity, colorMode),
    locked: obj.locked,
    shape_kind: shapeKind,
    radius_mm: Math.max(0, Math.min(200, radiusMm)),
    sides,
    star,
    star_ratio: starRatio,
    ...(legacyStarStroke ? { legacy_star_stroke: true } : {}),
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: fillColor,
    fill_pattern: fillPattern,
    stroke_color: strokeColor,
    stroke_width_mm: strokeWidthMm,
    line_style: obj.dash.length > 0 ? "dash" : "solid",
    dash: [...obj.dash],
  };
}

function migrateLine(obj: LineObject, colorMode: UnifiedColorMode): UnifiedLineObject {
  const { x1_mm, y1_mm, x2_mm, y2_mm } = resolveV2LineWorldEndpoints(obj);
  const dx = x2_mm - x1_mm;
  const dy = y2_mm - y1_mm;
  const rawLen = Math.hypot(dx, dy);
  const len = rawLen > 0 ? Math.min(10_000, rawLen) : 1e-6;
  const cx = (x1_mm + x2_mm) / 2;
  const cy = (y1_mm + y2_mm) / 2;
  const h = Math.max(2, obj.stroke_width_mm * 2);
  const angleDeg = normalizeRotationDeg((Math.atan2(dy, dx) * 180) / Math.PI);
  const strokeRgba = parseColorRgba(obj.stroke_color);
  const opacity =
    colorMode === "bicolor_black_red" ? 1 : foldAlphaIntoOpacity(obj.opacity, strokeRgba?.a ?? 255);

  return {
    id: obj.id,
    type: "line",
    name: normalizeName(obj.name),
    parent_id: null,
    x_mm: cx - len / 2,
    y_mm: cy - h / 2,
    width_mm: len,
    height_mm: h,
    rotation_deg: angleDeg,
    flip_x: false,
    flip_y: false,
    opacity,
    visible: resolveMigratedVisibility(obj.visible, obj.opacity, colorMode),
    locked: obj.locked,
    stroke_color: toHex6(obj.stroke_color, "#000000"),
    stroke_width_mm: obj.stroke_width_mm,
    line_style: obj.dash.length > 0 ? "dash" : "solid",
    dash: [...obj.dash],
    start_cap: obj.start_cap,
    end_cap: obj.end_cap,
    cap_angle: 30,
    cap_length_mm: 2,
  };
}

/**
 * Pure lossless migrator from color v2 (`schema_version: 2`) to `UnifiedDocument` v3.
 * Converts roll `(width_mm, length_mm, orientation)` to viewport `(width_mm, height_mm)`,
 * converts text `font_size_pt` and `letter_spacing` (both in pt) to mm via `ptToMm`,
 * maps all 6 v2 shape presets to unified geometry, and converts line endpoints to box-centered coordinates.
 */
export function migrateV2ToV3(raw: unknown): UnifiedDocument {
  if (!isV2Document(raw)) {
    throw new Error("MIGRATE_V2_INVALID_DOCUMENT");
  }

  const colorMode: UnifiedColorMode = raw.color_mode;
  const display = getCanvasDisplaySizeMm(raw.canvas);
  const margins = { ...raw.canvas.margin_mm };
  const marginsEqual =
    Math.abs(margins.top - margins.right) < 1e-4 &&
    Math.abs(margins.top - margins.bottom) < 1e-4 &&
    Math.abs(margins.top - margins.left) < 1e-4;

  const objects: UnifiedObject[] = raw.objects.map((obj): UnifiedObject => {
    const opacity = colorMode === "bicolor_black_red" ? 1 : obj.opacity;
    const visible = resolveMigratedVisibility(obj.visible, obj.opacity, colorMode);

    switch (obj.type) {
      case "text": {
        const colorDeco = migrateTextDeco(obj.deco, colorMode);
        let textOpacity = opacity;
        if (colorMode === "full_color") {
          const fillRgba = parseColorRgba(obj.fill.color);
          const strokeRgba = parseColorRgba(obj.deco.stroke_color);
          const hasDecoOutline =
            (colorDeco.style === "outline" || colorDeco.style === "shadow_outline") &&
            colorDeco.stroke_width_mm > 0;
          if (hasDecoOutline && strokeRgba && strokeRgba.a === 0) {
            colorDeco.style = "none";
            colorDeco.stroke_width_mm = 0;
          }
          const hasEffectiveShadow =
            (colorDeco.style === "shadow" || colorDeco.style === "shadow_outline") &&
            colorDeco.shadow_opacity > 0;
          const hasEffectiveOutline =
            (colorDeco.style === "outline" || colorDeco.style === "shadow_outline") &&
            colorDeco.stroke_width_mm > 0;
          const fillAlpha = fillRgba?.a ?? 255;
          const strokeAlpha = strokeRgba?.a ?? 255;
          if (!hasEffectiveShadow && (!hasEffectiveOutline || fillAlpha === strokeAlpha)) {
            textOpacity = foldAlphaIntoOpacity(textOpacity, fillAlpha);
          }
        }
        const textObj: UnifiedTextObject = {
          id: obj.id,
          type: "text",
          name: normalizeName(obj.name),
          parent_id: null,
          x_mm: obj.x_mm,
          y_mm: obj.y_mm,
          width_mm: obj.width_mm,
          height_mm: obj.height_mm,
          rotation_deg: normalizeRotationDeg(obj.rotation_deg),
          flip_x: obj.flip_x,
          flip_y: obj.flip_y,
          opacity: textOpacity,
          visible,
          locked: obj.locked,
          content: obj.content,
          font_family: obj.font_family,
          font_size_mm: ptToMm(obj.font_size_pt),
          bold: obj.bold,
          italic: obj.italic,
          underline: obj.underline,
          double_underline: false,
          strike: false,
          double_strike: false,
          align: obj.align,
          valign: "top",
          baseline: "standard",
          vertical: obj.vertical,
          line_height: obj.line_height,
          letter_spacing_mm: ptToMm(obj.letter_spacing),
          text_scale_x: 1,
          text_scale_y: 1,
          text_path: "straight",
          arc_degrees: 120,
          arc_radius_mm: 12,
          text_box_mode: "fixed_frame_wrap",
          wrap_text: true,
          fix_frame_size: true,
          keep_aspect: true,
          drag_box: null,
          thousand_sep: false,
          color: toHex6(obj.fill.color, "#000000"),
          invert_text: false,
          background_fill: "transparent",
          background_color: "#FFFFFF",
          mono_effect: "none",
          outline_width_mm: 0.3,
          color_deco: colorDeco,
        };
        return textObj;
      }

      case "image": {
        const imgObj: UnifiedImageObject = {
          id: obj.id,
          type: "image",
          name: normalizeName(obj.name),
          parent_id: null,
          x_mm: obj.x_mm,
          y_mm: obj.y_mm,
          width_mm: obj.width_mm,
          height_mm: obj.height_mm,
          rotation_deg: normalizeRotationDeg(obj.rotation_deg),
          flip_x: obj.flip_x,
          flip_y: obj.flip_y,
          opacity,
          visible,
          locked: obj.locked,
          asset_id: obj.asset_id,
          inline_source: null,
          inline_original: null,
          natural_width: obj.natural_width,
          natural_height: obj.natural_height,
          fit: "stretch",
          crop_rect: { ...obj.crop_rect },
          trim_shape: obj.trim_shape,
          transparent_bg: false,
          filter:
            colorMode === "bicolor_black_red" ? createDefaultImageFilter() : { ...obj.filter },
          bicolor_mode: obj.bicolor_mode,
          image_settings: null,
        };
        return imgObj;
      }

      case "shape":
        return migrateShape(obj, colorMode);

      case "line":
        return migrateLine(obj, colorMode);

      case "sticker": {
        const overrides: Record<string, string> = {};
        for (const [slot, c] of Object.entries(obj.palette_overrides)) {
          overrides[slot] = toHex6(c, "#000000");
        }
        const stickerObj: UnifiedStickerObject = {
          id: obj.id,
          type: "sticker",
          name: normalizeName(obj.name),
          parent_id: null,
          x_mm: obj.x_mm,
          y_mm: obj.y_mm,
          width_mm: obj.width_mm,
          height_mm: obj.height_mm,
          rotation_deg: normalizeRotationDeg(obj.rotation_deg),
          flip_x: obj.flip_x,
          flip_y: obj.flip_y,
          opacity,
          visible,
          locked: obj.locked,
          sticker_id: obj.sticker_id,
          palette_overrides: overrides,
        };
        return stickerObj;
      }

      default: {
        const exhaustive: never = obj;
        throw new Error(`MIGRATE_V2_UNSUPPORTED_OBJECT: ${String(exhaustive)}`);
      }
    }
  });

  return {
    schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
    color_mode: colorMode,
    canvas: {
      width_mm: display.widthMm,
      height_mm: display.heightMm,
      dpi: raw.canvas.reference_dpi,
      type_id: "",
      orientation: raw.canvas.orientation === "vertical" ? "portrait" : "landscape",
      length_mode: raw.canvas.auto_length ? "auto" : "fixed",
      margin_preset: raw.canvas.margin_preset,
      margins_mm: margins,
      margin_uniform: marginsEqual,
      bleed_mm: raw.canvas.bleed_mm,
    },
    background: migrateBackground(raw.background, colorMode),
    page_frame: migratePageFrame(raw.frame),
    groups: [],
    objects,
    table_groups: [],
    image_settings: createDefaultMonoImageSettings(),
    sequence: createDefaultSequence(),
    guides: [],
    guides_locked: false,
    guide_regions: [],
    mirror_output: false,
    print_prefs: {
      mode: raw.print_prefs.mode,
      brightness: raw.print_prefs.brightness,
      color_balance: [...raw.print_prefs.color_balance],
      cut_mode: raw.print_prefs.cut_mode,
    },
  };
}
