import {
  BICOLOR_BLACK,
  normalizeHexColor,
  parseColorRgba,
  ptToMm,
  type TextDecoStyle,
  type TextObject,
  type UnifiedColorMode,
  type UnifiedTextDecoSpec,
  type UnifiedTextObject,
} from "../model/index.ts";
import { buildCanvasFont } from "../shared-mono/editor-fonts.ts";
import { mmToStagePx, ptToStagePx } from "./coordinates.ts";
import {
  applyNonExpandableTextClip,
  drawUnifiedTextOnContext,
} from "./mono-bridge/mono-draw-text.ts";

export function buildCssFont(obj: TextObject, pxPerMm: number): string {
  const sizePx = Math.max(1, ptToStagePx(obj.font_size_pt, pxPerMm));
  return buildCanvasFont(
    {
      font_family: obj.font_family,
      bold: obj.bold,
      italic: obj.italic,
    },
    sizePx,
  );
}

function toHex6(color: string, fallback: string): string {
  const hex = normalizeHexColor(color);
  return hex ? hex.slice(0, 7) : fallback;
}

function projectV2TextToUnified(
  obj: TextObject,
  colorMode: UnifiedColorMode,
): { readonly unified: UnifiedTextObject; readonly alphaMultiplier: number } {
  const shadowRgba = parseColorRgba(obj.deco.shadow_color);
  const shadowColor = shadowRgba ? toHex6(obj.deco.shadow_color, "#000000") : "#000000";
  const shadowOpacity = shadowRgba ? Number((shadowRgba.a / 255).toFixed(4)) : 0.35;

  let decoStyle: TextDecoStyle = obj.deco.style;
  if (colorMode === "bicolor_black_red") {
    if (decoStyle === "shadow") decoStyle = "none";
    else if (decoStyle === "shadow_outline") decoStyle = "outline";
  }

  const colorDeco: UnifiedTextDecoSpec = {
    style: decoStyle,
    stroke_color: toHex6(obj.deco.stroke_color, "#FFFFFF"),
    stroke_width_mm: obj.deco.stroke_width_mm,
    shadow_color: colorMode === "bicolor_black_red" ? BICOLOR_BLACK : shadowColor,
    shadow_opacity: shadowOpacity,
    shadow_blur_mm: obj.deco.shadow_blur_mm,
    shadow_offset_x_mm: Math.max(-100, Math.min(100, obj.deco.shadow_offset_x_mm)),
    shadow_offset_y_mm: Math.max(-100, Math.min(100, obj.deco.shadow_offset_y_mm)),
  };

  let alphaMultiplier = 1;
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
    if (
      !hasEffectiveShadow &&
      (!hasEffectiveOutline || fillAlpha === strokeAlpha) &&
      fillAlpha < 255
    ) {
      alphaMultiplier = Math.max(0, Math.min(1, fillAlpha / 255));
    }
  }

  const unified: UnifiedTextObject = {
    id: obj.id,
    type: "text",
    name: obj.name,
    parent_id: null,
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation_deg: obj.rotation_deg,
    flip_x: obj.flip_x,
    flip_y: obj.flip_y,
    opacity: colorMode === "bicolor_black_red" ? 1 : obj.opacity,
    visible: obj.visible,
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

  return { unified, alphaMultiplier };
}

/**
 * Draws a v2 `TextObject` through the unified text rendering engine (`drawUnifiedTextOnContext`)
 * with shared fixed-box clipping so v2 export, v3 color/bicolor export, mono export, and editor
 * canvas stay pixel-consistent.
 */
export function drawTextOnContext(
  ctx: CanvasRenderingContext2D,
  obj: TextObject,
  pxPerMm: number,
  colorMode: UnifiedColorMode = "full_color",
): void {
  const { unified, alphaMultiplier } = projectV2TextToUnified(obj, colorMode);
  const wPx = mmToStagePx(obj.width_mm, pxPerMm);
  const hPx = mmToStagePx(obj.height_mm, pxPerMm);

  ctx.save();
  if (colorMode === "bicolor_black_red") {
    ctx.globalAlpha = 1;
  } else if (alphaMultiplier < 1) {
    ctx.globalAlpha *= alphaMultiplier;
  }
  applyNonExpandableTextClip(ctx, unified, colorMode, wPx, hPx, pxPerMm);
  drawUnifiedTextOnContext(ctx, unified, colorMode, wPx, hPx, pxPerMm);
  ctx.restore();
}
