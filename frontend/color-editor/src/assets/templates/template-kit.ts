/** Helpers that assemble template documents from the model factories and the asset library. */
import {
  type BackgroundSpec,
  BICOLOR_BLACK,
  BICOLOR_WHITE,
  type ColorDocument,
  type ColorMode,
  createDefaultDocument,
  createDefaultLineObject,
  createDefaultShapeObject,
  createDefaultStickerObject,
  createDefaultTextDeco,
  createDefaultTextObject,
  type FrameSpec,
  type LineObject,
  type ShapeKind,
  type ShapeObject,
  type StickerObject,
  type TextAlign,
  type TextObject,
} from "../../model/index.ts";
import { PATTERNS } from "../backgrounds/pattern-generators.ts";
import { FRAMES } from "../frames/frame-generators.ts";
import type { TemplateDef } from "../types.ts";

export type NewId = () => string;

export function template(
  name: string,
  colorMode: ColorMode,
  rollWidthMm: number,
  build: (newId: NewId) => ColorDocument,
): TemplateDef {
  const id = `template-${name}`;
  return { id, labelKey: `assets.template.${id}`, colorMode, rollWidthMm, build };
}

/** A horizontal label: the roll width is the height on screen and `lengthMm` the width. */
export function baseDocument(colorMode: ColorMode, rollWidthMm: number, lengthMm: number) {
  return createDefaultDocument({
    colorMode,
    widthMm: rollWidthMm,
    lengthMm,
    marginPreset: "small",
  });
}

export function patternBackground(patternId: string, mode: ColorMode, scale = 1): BackgroundSpec {
  const pattern = PATTERNS.find((p) => p.id === patternId);
  if (!pattern) throw new Error(`Unknown pattern ${patternId}`);
  const colors = mode === "bicolor_black_red" ? pattern.bicolorDefaults : pattern.defaults;
  return {
    kind: "pattern",
    pattern_id: patternId,
    primary_color: colors.primary,
    secondary_color: colors.secondary,
    scale,
    rotation_deg: 0,
  };
}

export function frame(
  frameId: string,
  mode: ColorMode,
  insetMm: number,
  strokeScale = 1,
): FrameSpec {
  const def = FRAMES.find((f) => f.id === frameId);
  if (!def) throw new Error(`Unknown frame ${frameId}`);
  const colors = mode === "bicolor_black_red" ? def.bicolorDefaults : def.defaults;
  return {
    frame_id: frameId,
    primary_color: colors.primary,
    secondary_color: colors.secondary,
    inset_mm: insetMm,
    stroke_scale: strokeScale,
  };
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface TextStyle {
  sizePt: number;
  color: string;
  bold?: boolean;
  align?: TextAlign;
  lineHeight?: number;
}

export function text(
  newId: NewId,
  mode: ColorMode,
  content: string,
  box: Box,
  style: TextStyle,
): TextObject {
  const deco = createDefaultTextDeco();
  // Keep the inactive decoration colours printable too, so switching them on stays in palette.
  const bicolorDeco =
    mode === "bicolor_black_red"
      ? { ...deco, stroke_color: BICOLOR_WHITE, shadow_color: BICOLOR_BLACK }
      : deco;
  return createDefaultTextObject(newId(), {
    x_mm: box.x,
    y_mm: box.y,
    width_mm: box.w,
    height_mm: box.h,
    content,
    font_size_pt: style.sizePt,
    bold: style.bold ?? false,
    align: style.align ?? "left",
    line_height: style.lineHeight ?? 1.25,
    fill: { kind: "solid", color: style.color },
    deco: bicolorDeco,
  });
}

export function sticker(
  newId: NewId,
  stickerId: string,
  x: number,
  y: number,
  size: number,
  overrides: Record<string, string> = {},
): StickerObject {
  return createDefaultStickerObject(newId(), stickerId, {
    x_mm: x,
    y_mm: y,
    width_mm: size,
    height_mm: size,
    palette_overrides: overrides,
  });
}

export function block(
  newId: NewId,
  kind: ShapeKind,
  box: Box,
  color: string,
  cornerRadiusMm = 0,
): ShapeObject {
  return createDefaultShapeObject(newId(), kind, {
    x_mm: box.x,
    y_mm: box.y,
    width_mm: box.w,
    height_mm: box.h,
    corner_radius_mm: cornerRadiusMm,
    fill: { kind: "solid", color },
    stroke_color: color,
    stroke_width_mm: 0,
  });
}

export function rule(
  newId: NewId,
  x1: number,
  x2: number,
  y: number,
  color: string,
  widthMm = 0.3,
  dash: number[] = [],
): LineObject {
  return createDefaultLineObject(newId(), {
    x1_mm: x1,
    y1_mm: y,
    x2_mm: x2,
    y2_mm: y,
    stroke_color: color,
    stroke_width_mm: widthMm,
    dash,
  });
}
