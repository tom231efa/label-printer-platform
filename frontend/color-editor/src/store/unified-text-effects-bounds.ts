import * as M from "../model/index.ts";
import { layoutText, type TextLayoutResult } from "../shared-mono/editor-text-layout.ts";
import {
  buildMonoLikeTextObject,
  type CanvasTextMeasureFn,
  createCanvasTextMeasurer,
  resolveSizingTextContent,
  type TextSizeMeasureOptions,
} from "./unified-text-sizing.ts";

const EXPANDABLE_TEXT_MODES: ReadonlySet<M.UnifiedTextBoxMode> = new Set([
  "free_size",
  "auto_length",
  "long_text",
]);

interface LocalRectMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

interface WorldRelBoundsMm {
  readonly minX: number;
  readonly minY: number;
  readonly maxX: number;
  readonly maxY: number;
}

export interface TextOccupiedExtentsMm {
  readonly extLeft: number;
  readonly extRight: number;
  readonly extTop: number;
  readonly extBottom: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

export interface TextWorldBoundsMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

interface ActiveTextEffectMetrics {
  readonly hasAny: boolean;
  readonly strokeHalfXMm: number;
  readonly strokeHalfYMm: number;
  readonly hasMonoShadow: boolean;
  readonly monoShadowXMm: number;
  readonly monoShadowYMm: number;
  readonly hasColorShadow: boolean;
  readonly colorShadowXMm: number;
  readonly colorShadowYMm: number;
  readonly colorShadowBlurPadMm: number;
}

/**
 * Matches expandable-text clip exemption (`mono-projection.ts::isExpandableMonoText`):
 * fixed frames, tables, and arc text always clip strictly to their stored box.
 */
export function isExpandableTextForEffects(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
): boolean {
  if (obj.table_group || obj.text_path === "arc") return false;
  if (M.isAutoFitActive(obj)) return true;
  return (
    !obj.fix_frame_size &&
    (EXPANDABLE_TEXT_MODES.has(obj.text_box_mode) || Boolean(obj.drag_box?.variable_length))
  );
}

/** Resolves all stroke/shadow expansions active on `obj` under `colorMode`. */
function resolveActiveTextEffectMetrics(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  colorMode: M.UnifiedColorMode,
  scalePxPerMm: number,
  sx: number,
  sy: number,
  fontPx: number,
): ActiveTextEffectMetrics {
  const caps = M.getModeCapabilities(colorMode);
  const aaPadMm = 0.5 / Math.max(1, scalePxPerMm);

  if (caps.supportsMonoTextEffects) {
    const effect = obj.mono_effect;
    const outlinePx = Math.max(1, Number(obj.outline_width_mm ?? 0.3) * scalePxPerMm);
    let strokeHalfMm = 0;
    if (effect === "outline") {
      strokeHalfMm = outlinePx / scalePxPerMm + aaPadMm;
    } else if (effect === "surround") {
      strokeHalfMm = (outlinePx * 2.25) / scalePxPerMm + aaPadMm;
    }

    const isPrimaryShadow = effect === "shadow" || effect === "shadow_light";
    const hasMonoShadow = isPrimaryShadow || Boolean(obj.mono_shadow);
    const defaultOffset = effect === "shadow_light" ? 0.35 : 0.3;
    const monoShadowXMm = hasMonoShadow ? Number(obj.mono_shadow_x_mm ?? defaultOffset) : 0;
    const monoShadowYMm = hasMonoShadow ? Number(obj.mono_shadow_y_mm ?? defaultOffset) : 0;

    // Inverted monochrome shadow casts a dark knockout halo around the glyph.
    if (hasMonoShadow && obj.invert_text) {
      const haloHalfMm = Math.max(0.6, fontPx / 28) / scalePxPerMm + aaPadMm;
      strokeHalfMm = Math.max(strokeHalfMm, haloHalfMm);
    }

    const hasAny = strokeHalfMm > 0 || hasMonoShadow;
    return {
      hasAny,
      strokeHalfXMm: strokeHalfMm * sx,
      strokeHalfYMm: strokeHalfMm * sy,
      hasMonoShadow,
      monoShadowXMm,
      monoShadowYMm,
      hasColorShadow: false,
      colorShadowXMm: 0,
      colorShadowYMm: 0,
      colorShadowBlurPadMm: 0,
    };
  }

  const deco = obj.color_deco;
  const style = deco?.style ?? "none";
  const hasOutline =
    caps.supportsColorTextStroke &&
    (style === "outline" || style === "shadow_outline") &&
    Number(deco.stroke_width_mm) > 0;
  const strokeHalfMm = hasOutline
    ? Math.max(0.25 / Math.max(1, scalePxPerMm), Number(deco.stroke_width_mm)) + aaPadMm
    : 0;

  const opacity = caps.supportsOpacity
    ? Math.max(0, Math.min(1, Number(deco?.shadow_opacity ?? 0)))
    : 1;
  const hasColorShadow =
    caps.supportsColorTextShadow &&
    (style === "shadow" || style === "shadow_outline") &&
    opacity > 0;
  const colorShadowXMm = hasColorShadow ? Number(deco.shadow_offset_x_mm) || 0 : 0;
  const colorShadowYMm = hasColorShadow ? Number(deco.shadow_offset_y_mm) || 0 : 0;
  const rawBlurMm = hasColorShadow ? Math.max(0, Number(deco.shadow_blur_mm) || 0) : 0;
  // Canvas2D Gaussian shadow uses sigma = blur / 2; ~1.55 * blur covers visible soft tail down to ~2/255 alpha.
  const colorShadowBlurPadMm = rawBlurMm > 0 ? rawBlurMm * 1.55 + aaPadMm : 0;

  const hasAny = hasOutline || hasColorShadow;
  return {
    hasAny,
    strokeHalfXMm: strokeHalfMm * sx,
    strokeHalfYMm: strokeHalfMm * sy,
    hasMonoShadow: false,
    monoShadowXMm: 0,
    monoShadowYMm: 0,
    hasColorShadow,
    colorShadowXMm,
    colorShadowYMm,
    colorShadowBlurPadMm,
  };
}

/** Fast check for whether an expandable text/datetime object has any outward-expanding effect. */
export function hasExpandingTextEffects(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  colorMode: M.UnifiedColorMode,
): boolean {
  if (!isExpandableTextForEffects(obj)) return false;
  const caps = M.getModeCapabilities(colorMode);
  if (caps.supportsMonoTextEffects) {
    return (
      obj.mono_effect === "outline" ||
      obj.mono_effect === "surround" ||
      obj.mono_effect === "shadow" ||
      obj.mono_effect === "shadow_light" ||
      Boolean(obj.mono_shadow)
    );
  }
  const deco = obj.color_deco;
  if (!deco || deco.style === "none") return false;
  const hasOutline =
    caps.supportsColorTextStroke &&
    (deco.style === "outline" || deco.style === "shadow_outline") &&
    Number(deco.stroke_width_mm) > 0;
  const opacity = caps.supportsOpacity
    ? Math.max(0, Math.min(1, Number(deco.shadow_opacity ?? 0)))
    : 1;
  const hasShadow =
    caps.supportsColorTextShadow &&
    (deco.style === "shadow" || deco.style === "shadow_outline") &&
    opacity > 0;
  return hasOutline || hasShadow;
}

type ExtendedLayoutResult = TextLayoutResult & {
  readonly firstBaselineY?: number;
  readonly verticalBaselineOffsetPx?: number;
  readonly visualAscPx?: number;
  readonly visualDescPx?: number;
};

/**
 * Computes the tight un-stroked glyph ink box in object-local mm relative to `(0, 0)` of the
 * drawn box, mirroring `web/editor-text.js` and `mono-draw-text.ts` line-by-line placement.
 */
function computeLocalGlyphInkRectMm(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  layout: ExtendedLayoutResult,
  measureChar: CanvasTextMeasureFn,
  boxWidthMm: number,
  boxHeightMm: number,
  scale: number,
): LocalRectMm {
  const fontPx = layout.fontPx;
  const sx = layout.scaleX;
  const sy = layout.scaleY;
  const pad = layout.pad ?? { padX: 0, padY: 0, extraRight: 0, extraBottom: 0 };
  const spacingPx = layout.spacingPx ?? 0;
  const lineHeightPx = layout.lineHeightPx ?? fontPx * sy * 1.2;
  const align = layout.align ?? "left";
  const valign = layout.valign ?? "top";
  const maxCharSpacingPx = layout.maxCharSpacingPx ?? null;
  const drawW = Math.max(boxWidthMm * scale, layout.targetBoxWidthPx ?? boxWidthMm * scale);
  const drawH = Math.max(boxHeightMm * scale, layout.targetBoxHeightPx ?? boxHeightMm * scale);
  const availW = Math.max(1, drawW - pad.padX * 2 - pad.extraRight);
  const availH = Math.max(1, drawH - pad.padY * 2 - pad.extraBottom);
  const fallbackAsc =
    typeof layout.visualAscPx === "number" && Number.isFinite(layout.visualAscPx)
      ? layout.visualAscPx
      : fontPx * sy * 0.8;
  const fallbackDesc =
    typeof layout.visualDescPx === "number" && Number.isFinite(layout.visualDescPx)
      ? Math.max(layout.visualDescPx, fontPx * sy * 0.15)
      : fontPx * sy * 0.2;

  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;

  const includeChar = (ch: string, x: number, baselineY: number): void => {
    const adv = measureChar(ch, fontPx) * sx;
    const ink = measureChar.measureInkBox(ch, fontPx);
    if (ink) {
      const charLeft = x - ink.left * sx;
      const charRight = x + ink.right * sx;
      const charTop = baselineY - ink.ascent * sy;
      const charBottom = baselineY + ink.descent * sy;
      if (charLeft < minX) minX = charLeft;
      if (charRight > maxX) maxX = charRight;
      if (charTop < minY) minY = charTop;
      if (charBottom > maxY) maxY = charBottom;
    } else {
      if (x < minX) minX = x;
      if (x + adv > maxX) maxX = x + adv;
      if (baselineY - fallbackAsc < minY) minY = baselineY - fallbackAsc;
      if (baselineY + fallbackDesc > maxY) maxY = baselineY + fallbackDesc;
    }

    const lineW = Math.max(1, fontPx / 18);
    const gap = Math.max(2, lineW * 2.2);
    if (obj.double_underline) {
      const ulBottom = baselineY + (fontPx * 0.09 + gap + lineW * 0.5) * sy;
      if (ulBottom > maxY) maxY = ulBottom;
    } else if (obj.underline) {
      const ulBottom = baselineY + (fontPx * 0.12 + lineW * 0.5) * sy;
      if (ulBottom > maxY) maxY = ulBottom;
    }
    if (obj.double_strike) {
      const stTop = baselineY + (-fontPx * 0.24 - gap - lineW * 0.5) * sy;
      if (stTop < minY) minY = stTop;
    } else if (obj.strike) {
      const stTop = baselineY + (-fontPx * 0.3 - lineW * 0.5) * sy;
      if (stTop < minY) minY = stTop;
    }
  };

  if (obj.vertical) {
    const totalW = layout.contentWidthPx ?? 0;
    const startX =
      pad.padX +
      (align === "center"
        ? Math.max(0, (availW - totalW) / 2)
        : align === "right"
          ? Math.max(0, availW - totalW)
          : 0);
    const verticalBaselineOffset =
      typeof layout.verticalBaselineOffsetPx === "number" &&
      Number.isFinite(layout.verticalBaselineOffsetPx)
        ? layout.verticalBaselineOffsetPx
        : fontPx * sy * 0.85;
    layout.lines.forEach((line, col) => {
      const chars = [...line];
      const naturalH = chars.length * fontPx * sy + Math.max(0, chars.length - 1) * spacingPx;
      let charStep = fontPx * sy + spacingPx;
      if (align === "justify" && chars.length > 1) {
        let extra = Math.max(0, availH - naturalH) / (chars.length - 1);
        if (maxCharSpacingPx !== null) {
          extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
        }
        charStep = fontPx * sy + spacingPx + extra;
      }
      const totalH = chars.length ? (chars.length - 1) * charStep + fontPx * sy : 0;
      const startY =
        pad.padY +
        (valign === "middle"
          ? (availH - totalH) / 2
          : valign === "bottom"
            ? Math.max(0, availH - totalH)
            : align === "center"
              ? (availH - totalH) / 2
              : align === "right"
                ? Math.max(0, availH - totalH)
                : 0);
      chars.forEach((ch, row) => {
        const x = startX + col * lineHeightPx + ((fontPx - measureChar(ch, fontPx)) * sx) / 2;
        includeChar(ch, x, startY + verticalBaselineOffset + row * charStep);
      });
    });
  } else {
    const firstY =
      typeof layout.firstBaselineY === "number" && Number.isFinite(layout.firstBaselineY)
        ? layout.firstBaselineY
        : pad.padY + fontPx * sy * 0.85;
    layout.lines.forEach((line, idx) => {
      const chars = [...line];
      if (chars.length === 0) return;
      const naturalW =
        chars.reduce((s, c) => s + measureChar(c, fontPx) * sx, 0) +
        Math.max(0, chars.length - 1) * spacingPx;
      let effectiveSpacing = spacingPx;
      if (align === "justify" && chars.length > 1) {
        let extra = Math.max(0, availW - naturalW) / (chars.length - 1);
        if (maxCharSpacingPx !== null) {
          extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
        }
        effectiveSpacing = spacingPx + extra;
      }
      const lineW =
        chars.reduce((s, c) => s + measureChar(c, fontPx) * sx, 0) +
        Math.max(0, chars.length - 1) * effectiveSpacing;
      let cursor =
        pad.padX +
        (align === "center" ? (availW - lineW) / 2 : align === "right" ? availW - lineW : 0);
      const y = firstY + idx * lineHeightPx;
      for (const ch of chars) {
        includeChar(ch, cursor, y);
        cursor += measureChar(ch, fontPx) * sx + effectiveSpacing;
      }
    });
  }

  if (!Number.isFinite(minX) || !Number.isFinite(minY)) {
    return { left: 0, top: 0, right: boxWidthMm, bottom: boxHeightMm };
  }

  return {
    left: minX / scale,
    top: minY / scale,
    right: maxX / scale,
    bottom: maxY / scale,
  };
}

/** Transforms a box-local rectangle `[left, top, right, bottom]` into center-relative world bounds. */
function transformLocalRectToWorldRel(
  rect: LocalRectMm,
  boxW: number,
  boxH: number,
  flipX: boolean,
  flipY: boolean,
  cos: number,
  sin: number,
): WorldRelBoundsMm {
  const fx = flipX ? -1 : 1;
  const fy = flipY ? -1 : 1;
  const halfW = boxW / 2;
  const halfH = boxH / 2;
  const corners: ReadonlyArray<readonly [number, number]> = [
    [(rect.left - halfW) * fx, (rect.top - halfH) * fy],
    [(rect.right - halfW) * fx, (rect.top - halfH) * fy],
    [(rect.left - halfW) * fx, (rect.bottom - halfH) * fy],
    [(rect.right - halfW) * fx, (rect.bottom - halfH) * fy],
  ];
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const [ux, uy] of corners) {
    const wx = ux * cos - uy * sin;
    const wy = ux * sin + uy * cos;
    if (wx < minX) minX = wx;
    if (wx > maxX) maxX = wx;
    if (wy < minY) minY = wy;
    if (wy > maxY) maxY = wy;
  }
  return { minX, minY, maxX, maxY };
}

function unionWorldRel(a: WorldRelBoundsMm, b: WorldRelBoundsMm): WorldRelBoundsMm {
  return {
    minX: Math.min(a.minX, b.minX),
    minY: Math.min(a.minY, b.minY),
    maxX: Math.max(a.maxX, b.maxX),
    maxY: Math.max(a.maxY, b.maxY),
  };
}

/**
 * Computes occupied world extents relative to the object's box center `(cx, cy)` given an
 * already-evaluated `layoutText` result. Reused directly by both auto-fit solving and bounds checks.
 */
export function computeTextOccupiedExtentsFromLayout(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  layout: TextLayoutResult,
  measureChar: CanvasTextMeasureFn,
  boxWidthMm: number,
  boxHeightMm: number,
  scalePxPerMm: number,
  colorMode: M.UnifiedColorMode,
): TextOccupiedExtentsMm {
  const rad = ((Number(obj.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const absCos = Math.abs(cos);
  const absSin = Math.abs(sin);

  const baseRotW = boxWidthMm * absCos + boxHeightMm * absSin;
  const baseRotH = boxWidthMm * absSin + boxHeightMm * absCos;

  if (!isExpandableTextForEffects(obj)) {
    return {
      extLeft: baseRotW / 2,
      extRight: baseRotW / 2,
      extTop: baseRotH / 2,
      extBottom: baseRotH / 2,
      widthMm: baseRotW,
      heightMm: baseRotH,
    };
  }

  const effects = resolveActiveTextEffectMetrics(
    obj,
    colorMode,
    scalePxPerMm,
    layout.scaleX,
    layout.scaleY,
    layout.fontPx,
  );
  if (!effects.hasAny) {
    return {
      extLeft: baseRotW / 2,
      extRight: baseRotW / 2,
      extTop: baseRotH / 2,
      extBottom: baseRotH / 2,
      widthMm: baseRotW,
      heightMm: baseRotH,
    };
  }

  const glyphRect = computeLocalGlyphInkRectMm(
    obj,
    layout as ExtendedLayoutResult,
    measureChar,
    boxWidthMm,
    boxHeightMm,
    scalePxPerMm,
  );

  const flipX = Boolean(obj.flip_x);
  const flipY = Boolean(obj.flip_y);

  // Start from the rotated text box itself (preserves background fill / decorative frame / plain bounds).
  let worldRel: WorldRelBoundsMm = {
    minX: -baseRotW / 2,
    minY: -baseRotH / 2,
    maxX: baseRotW / 2,
    maxY: baseRotH / 2,
  };

  // Foreground glyphs (plus local-space outline/stroke when enabled).
  const fgLocal: LocalRectMm = {
    left: glyphRect.left - effects.strokeHalfXMm,
    top: glyphRect.top - effects.strokeHalfYMm,
    right: glyphRect.right + effects.strokeHalfXMm,
    bottom: glyphRect.bottom + effects.strokeHalfYMm,
  };
  const fgWorldRel = transformLocalRectToWorldRel(
    fgLocal,
    boxWidthMm,
    boxHeightMm,
    flipX,
    flipY,
    cos,
    sin,
  );
  worldRel = unionWorldRel(worldRel, fgWorldRel);

  // Monochrome shadow is painted in object-local space (rotates & flips with the object).
  if (effects.hasMonoShadow) {
    const monoShadowLocal: LocalRectMm = {
      left: glyphRect.left + effects.monoShadowXMm,
      top: glyphRect.top + effects.monoShadowYMm,
      right: glyphRect.right + effects.monoShadowXMm,
      bottom: glyphRect.bottom + effects.monoShadowYMm,
    };
    worldRel = unionWorldRel(
      worldRel,
      transformLocalRectToWorldRel(
        monoShadowLocal,
        boxWidthMm,
        boxHeightMm,
        flipX,
        flipY,
        cos,
        sin,
      ),
    );
  }

  // Color Canvas2D shadow offsets & blur apply in canvas world space after rotation/flip.
  if (effects.hasColorShadow) {
    const blur = effects.colorShadowBlurPadMm;
    const colorShadowWorldRel: WorldRelBoundsMm = {
      minX: fgWorldRel.minX + effects.colorShadowXMm - blur,
      minY: fgWorldRel.minY + effects.colorShadowYMm - blur,
      maxX: fgWorldRel.maxX + effects.colorShadowXMm + blur,
      maxY: fgWorldRel.maxY + effects.colorShadowYMm + blur,
    };
    worldRel = unionWorldRel(worldRel, colorShadowWorldRel);
  }

  const extLeft = Math.max(0, -worldRel.minX);
  const extRight = Math.max(0, worldRel.maxX);
  const extTop = Math.max(0, -worldRel.minY);
  const extBottom = Math.max(0, worldRel.maxY);

  return {
    extLeft,
    extRight,
    extTop,
    extBottom,
    widthMm: extLeft + extRight,
    heightMm: extTop + extBottom,
  };
}

/**
 * Computes the true world-space occupied bounding box (in mm) of a text or datetime object,
 * including stroke, shadow, shadow blur, monochrome effects, flip, and rotation.
 */
export function computeTextOccupiedBoundsMm(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  dpi: number,
  colorMode: M.UnifiedColorMode,
  dataContext?: TextSizeMeasureOptions,
): TextWorldBoundsMm {
  const cx = obj.x_mm + obj.width_mm / 2;
  const cy = obj.y_mm + obj.height_mm / 2;
  const rad = ((Number(obj.rotation_deg) || 0) * Math.PI) / 180;
  const absCos = Math.abs(Math.cos(rad));
  const absSin = Math.abs(Math.sin(rad));

  if (!hasExpandingTextEffects(obj, colorMode)) {
    const halfW = (obj.width_mm * absCos + obj.height_mm * absSin) / 2;
    const halfH = (obj.width_mm * absSin + obj.height_mm * absCos) / 2;
    return {
      left: cx - halfW,
      top: cy - halfH,
      right: cx + halfW,
      bottom: cy + halfH,
    };
  }

  const safeDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 300;
  const scale = Math.max(72, safeDpi) / 25.4;
  const rawText = resolveSizingTextContent(obj, dataContext);
  const effectiveText = rawText.length > 0 ? rawText : " ";
  const monoLike = buildMonoLikeTextObject(obj, {
    ...(M.isAutoFitActive(obj)
      ? { text_box_mode: "free_size", wrap_text: false, fix_frame_size: false }
      : {}),
  });
  const { measureChar } = createCanvasTextMeasurer(monoLike);
  const boxWPx = Math.max(1, obj.width_mm) * scale;
  const boxHPx = Math.max(1, obj.height_mm) * scale;
  const layout = layoutText(measureChar, monoLike, effectiveText, boxWPx, boxHPx, scale);

  const extents = computeTextOccupiedExtentsFromLayout(
    obj,
    layout,
    measureChar,
    obj.width_mm,
    obj.height_mm,
    scale,
    colorMode,
  );

  return {
    left: cx - extents.extLeft,
    top: cy - extents.extTop,
    right: cx + extents.extRight,
    bottom: cy + extents.extBottom,
  };
}
