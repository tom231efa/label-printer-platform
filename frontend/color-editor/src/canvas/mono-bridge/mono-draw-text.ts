import {
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedTextDecoSpec,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  editorFonts,
  editorText,
  editorTextLayout,
  type MonoObject,
} from "../../shared-mono/index.ts";
import { applyCanvasFontLocale } from "../../store/canvas-locale.ts";
import {
  hexWithOpacity,
  isExpandableMonoText,
  projectUnifiedDateTimeToMono,
  projectUnifiedTextToMono,
  resolveEffectiveTextDeco,
  resolveUnifiedTextContent,
  type UnifiedDataRenderContext,
} from "./mono-projection.ts";

export interface UnifiedTextDrawResult {
  readonly fits: boolean;
  readonly reason?: string;
  readonly warning: string;
}

export interface UnifiedTextDrawOptions {
  /**
   * Uniform backing-pixel scale per mm for non-CTM-scaled Canvas2D shadow metrics
   * (`shadowBlur`, `shadowOffsetX`, `shadowOffsetY`). Defaults to `scale` when omitted.
   */
  readonly shadowScale?: number;
  /** Signed backing-pixel scale per mm along canvas X (accounts for zoom, DPR, and mirror). */
  readonly shadowScaleX?: number;
  /** Signed backing-pixel scale per mm along canvas Y (accounts for zoom and DPR). */
  readonly shadowScaleY?: number;
  /** Backing-pixel scale per mm for `shadowBlur` (accounts for zoom and DPR). */
  readonly shadowBlurScale?: number;
}

export interface CanvasShadowScaleMetrics {
  readonly scaleX: number;
  readonly scaleY: number;
  readonly blurScale: number;
}

/**
 * Single source of truth resolving backing-pixel-per-mm multipliers for Canvas2D shadow
 * properties (`shadowOffsetX`, `shadowOffsetY`, `shadowBlur`), which are NOT scaled by the CTM.
 */
export function resolveCanvasShadowScaleMetrics(
  options: UnifiedTextDrawOptions,
  fallbackScale: number,
): CanvasShadowScaleMetrics {
  const base =
    typeof options.shadowScale === "number" &&
    Number.isFinite(options.shadowScale) &&
    options.shadowScale > 0
      ? options.shadowScale
      : fallbackScale;
  const scaleX =
    typeof options.shadowScaleX === "number" &&
    Number.isFinite(options.shadowScaleX) &&
    Math.abs(options.shadowScaleX) > 1e-6
      ? options.shadowScaleX
      : base;
  const scaleY =
    typeof options.shadowScaleY === "number" &&
    Number.isFinite(options.shadowScaleY) &&
    Math.abs(options.shadowScaleY) > 1e-6
      ? options.shadowScaleY
      : base;
  const blurScale =
    typeof options.shadowBlurScale === "number" &&
    Number.isFinite(options.shadowBlurScale) &&
    options.shadowBlurScale > 0
      ? options.shadowBlurScale
      : (Math.abs(scaleX) + Math.abs(scaleY)) / 2;
  return { scaleX, scaleY, blurScale };
}

/**
 * Applies the strict clip rectangle for non-expandable text boxes (`fixed_frame`,
 * `fixed_frame_wrap`, `clip`, arc, table cell) so glyphs and effects never paint outside their box.
 */
export function applyNonExpandableTextClip(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  _colorMode: UnifiedColorMode,
  width: number,
  height: number,
  _scale: number,
): boolean {
  if (isExpandableMonoText(obj)) return false;

  ctx.beginPath();
  ctx.rect(0, 0, Math.max(0, width), Math.max(0, height));
  ctx.clip();
  return true;
}

function drawColoredArcDecoPass(
  ctx: CanvasRenderingContext2D,
  monoObj: MonoObject,
  displayText: string,
  width: number,
  height: number,
  scale: number,
  sx: number,
  sy: number,
  align: string,
  paintChar: (ch: string, x: number, y: number) => void,
): void {
  const chars = [...displayText];
  const radius = Number(monoObj.arc_radius_mm ?? 12) * scale;
  const degrees = Number(monoObj.arc_degrees ?? 120);
  if (
    chars.length === 0 ||
    displayText.includes("\n") ||
    monoObj.vertical ||
    !Number.isFinite(radius) ||
    radius <= 0 ||
    Math.abs(degrees) < 1 ||
    Math.abs(degrees) > 330
  ) {
    return;
  }

  const arcFont = Math.max(1, Number(monoObj.font_size_mm ?? 4) * scale);
  const arcSpacing = Number(monoObj.letter_spacing_mm ?? 0) * scale;
  ctx.font = editorFonts.buildCanvasFont(monoObj, arcFont);
  const span = (Math.abs(degrees) * Math.PI) / 180;
  const sign = Math.sign(degrees);
  const advances = chars.map((c) => ctx.measureText(c).width * sx);
  const needed = advances.reduce((a, b) => a + b, 0) + Math.max(0, chars.length - 1) * arcSpacing;
  const length = radius * span;
  if (needed > length + 0.5) return;

  const gap = chars.length > 1 ? arcSpacing + (length - needed) / (chars.length - 1) : 0;
  let cursor = chars.length === 1 ? length / 2 - (advances[0] ?? 0) / 2 : 0;
  const positions = chars.map((c, idx) => {
    const adv = advances[idx] ?? 0;
    const angle = -span / 2 + (cursor + adv / 2) / radius;
    cursor += adv + gap;
    return {
      char: c,
      adv,
      x: radius * Math.sin(angle),
      y: sign * radius * (1 - Math.cos(angle)),
      angle: sign * angle,
    };
  });
  const corners = positions.flatMap((p) =>
    [
      [-p.adv / 2, -arcFont * sy * 0.9],
      [p.adv / 2, -arcFont * sy * 0.9],
      [-p.adv / 2, arcFont * sy * 0.25],
      [p.adv / 2, arcFont * sy * 0.25],
    ].map(([cx, cy]) => ({
      x: p.x + (cx ?? 0) * Math.cos(p.angle) - (cy ?? 0) * Math.sin(p.angle),
      y: p.y + (cx ?? 0) * Math.sin(p.angle) + (cy ?? 0) * Math.cos(p.angle),
    })),
  );
  const minX = Math.min(...corners.map((p) => p.x));
  const maxX = Math.max(...corners.map((p) => p.x));
  const minY = Math.min(...corners.map((p) => p.y));
  const maxY = Math.max(...corners.map((p) => p.y));
  const offsetX =
    (align === "left" ? 0 : align === "right" ? width - (maxX - minX) : (width - maxX + minX) / 2) -
    minX;
  const offsetY = (height - maxY + minY) / 2 - minY;
  for (const p of positions) {
    ctx.save();
    ctx.translate(offsetX + p.x, offsetY + p.y);
    ctx.rotate(p.angle);
    paintChar(p.char, -ctx.measureText(p.char).width * 0.5 * sx, 0);
    ctx.restore();
  }
}

function drawColoredTextDecoPass(
  ctx: CanvasRenderingContext2D,
  monoObj: MonoObject,
  content: string,
  width: number,
  height: number,
  scale: number,
  deco: UnifiedTextDecoSpec,
  shadowMetrics: CanvasShadowScaleMetrics,
): void {
  const hasOutline = deco.style === "outline" || deco.style === "shadow_outline";
  const hasShadow = deco.style === "shadow" || deco.style === "shadow_outline";
  if (!hasOutline && !hasShadow) return;

  const displayText = editorTextLayout.applyTextDisplayTransforms(content, monoObj);
  ctx.save();
  ctx.textAlign = "left";
  ctx.textBaseline = "alphabetic";
  ctx.lineJoin = "round";
  ctx.miterLimit = 2;

  const measureCache = new Map<string, number>();
  const boxCache = new Map<string, { ascent: number; descent: number } | null>();
  let lastFont = -1;
  const ensureFont = (fontPx: number): void => {
    if (fontPx !== lastFont) {
      ctx.font = editorFonts.buildCanvasFont(monoObj, fontPx);
      lastFont = fontPx;
    }
  };
  const measureChar = Object.assign(
    (ch: string, fontPx: number): number => {
      const key = `${String(Math.round(fontPx * 4))}:${ch}`;
      const hit = measureCache.get(key);
      if (hit !== undefined) return hit;
      ensureFont(fontPx);
      const w = ctx.measureText(ch).width;
      measureCache.set(key, w);
      return w;
    },
    {
      measureBox(sample: string, fontPx: number): { ascent: number; descent: number } | null {
        const key = `${String(Math.round(fontPx * 4))}:${sample}`;
        const hit = boxCache.get(key);
        if (hit !== undefined) return hit;
        ensureFont(fontPx);
        const m = ctx.measureText(sample);
        const asc = Number(m?.actualBoundingBoxAscent);
        const desc = Number(m?.actualBoundingBoxDescent);
        const res =
          Number.isFinite(asc) && Number.isFinite(desc) ? { ascent: asc, descent: desc } : null;
        boxCache.set(key, res);
        return res;
      },
    },
  );

  const layout = editorTextLayout.layoutText(
    measureChar,
    monoObj,
    content,
    width,
    height,
    scale,
  ) as ReturnType<typeof editorTextLayout.layoutText> & {
    readonly firstBaselineY?: number;
    readonly verticalBaselineOffsetPx?: number;
  };
  const fontPx = layout.fontPx;
  const sx = layout.scaleX;
  const sy = layout.scaleY;
  const pad = layout.pad ?? { padX: 0, padY: 0, extraRight: 0, extraBottom: 0 };
  const spacingPx = layout.spacingPx ?? 0;
  const lineHeightPx = layout.lineHeightPx ?? fontPx * sy * 1.2;
  const align = layout.align ?? "left";
  const valign = layout.valign ?? "top";
  const maxCharSpacingPx = layout.maxCharSpacingPx ?? null;
  const drawW = Math.max(width, layout.targetBoxWidthPx ?? width);
  const drawH = Math.max(height, layout.targetBoxHeightPx ?? height);
  const availW = Math.max(1, drawW - pad.padX * 2 - pad.extraRight);
  const availH = Math.max(1, drawH - pad.padY * 2 - pad.extraBottom);
  const verticalBaselineOffset =
    typeof layout.verticalBaselineOffsetPx === "number" &&
    Number.isFinite(layout.verticalBaselineOffsetPx)
      ? layout.verticalBaselineOffsetPx
      : fontPx * sy * 0.85;

  ctx.font = editorFonts.buildCanvasFont(monoObj, fontPx);

  const paintChar = (ch: string, x: number, y: number): void => {
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(sx, sy);
    if (hasShadow) {
      ctx.shadowColor = hexWithOpacity(deco.shadow_color, deco.shadow_opacity);
      ctx.shadowBlur = Math.max(0, deco.shadow_blur_mm * shadowMetrics.blurScale);
      ctx.shadowOffsetX = deco.shadow_offset_x_mm * shadowMetrics.scaleX;
      ctx.shadowOffsetY = deco.shadow_offset_y_mm * shadowMetrics.scaleY;
    }
    if (hasOutline && deco.stroke_width_mm > 0) {
      ctx.strokeStyle = deco.stroke_color;
      ctx.lineWidth = Math.max(0.5, deco.stroke_width_mm * scale * 2);
      ctx.strokeText(ch, 0, 0);
    } else if (hasShadow) {
      ctx.fillStyle = monoObj.color || MONO_BLACK;
      ctx.fillText(ch, 0, 0);
    }
    ctx.restore();
  };

  if (monoObj.text_path === "arc") {
    drawColoredArcDecoPass(
      ctx,
      monoObj,
      displayText,
      width,
      height,
      scale,
      sx,
      sy,
      align,
      paintChar,
    );
    ctx.restore();
    return;
  }

  if (monoObj.vertical) {
    const totalW = layout.contentWidthPx ?? 0;
    const startX =
      pad.padX +
      (align === "center"
        ? Math.max(0, (availW - totalW) / 2)
        : align === "right"
          ? Math.max(0, availW - totalW)
          : 0);
    layout.lines.forEach((line, col) => {
      const chars = [...line];
      const naturalH = chars.length * fontPx * sy + Math.max(0, chars.length - 1) * spacingPx;
      let charStep = fontPx * sy + spacingPx;
      if (align === "justify" && chars.length > 1) {
        let extra = Math.max(0, availH - naturalH) / (chars.length - 1);
        if (maxCharSpacingPx !== null)
          extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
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
        const x = startX + col * lineHeightPx + ((fontPx - ctx.measureText(ch).width) * sx) / 2;
        paintChar(ch, x, startY + verticalBaselineOffset + row * charStep);
      });
    });
  } else {
    const firstY =
      typeof layout.firstBaselineY === "number" && Number.isFinite(layout.firstBaselineY)
        ? layout.firstBaselineY
        : pad.padY + fontPx * sy * 0.85;
    layout.lines.forEach((line, idx) => {
      const chars = [...line];
      const naturalW =
        chars.reduce((s, c) => s + ctx.measureText(c).width * sx, 0) +
        Math.max(0, chars.length - 1) * spacingPx;
      let effectiveSpacing = spacingPx;
      if (align === "justify" && chars.length > 1) {
        let extra = Math.max(0, availW - naturalW) / (chars.length - 1);
        if (maxCharSpacingPx !== null)
          extra = Math.min(extra, Math.max(0, maxCharSpacingPx - spacingPx));
        effectiveSpacing = spacingPx + extra;
      }
      const lineW =
        chars.reduce((s, c) => s + ctx.measureText(c).width * sx, 0) +
        Math.max(0, chars.length - 1) * effectiveSpacing;
      let cursor =
        pad.padX +
        (align === "center" ? (availW - lineW) / 2 : align === "right" ? availW - lineW : 0);
      const y = firstY + idx * lineHeightPx;
      for (const ch of chars) {
        paintChar(ch, cursor, y);
        cursor += ctx.measureText(ch).width * sx + effectiveSpacing;
      }
    });
  }

  ctx.restore();
}

/**
 * Draws a `text` or `datetime` object onto `ctx`.
 * Always delegates glyph layout & foreground drawing to `shared-mono`'s `editorText.drawText`,
 * adding colored stroke/shadow passes only when enabled by `colorMode`.
 */
export function drawUnifiedTextOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  colorMode: UnifiedColorMode,
  width: number,
  height: number,
  scale: number,
  dataContext: UnifiedDataRenderContext = {},
  options: UnifiedTextDrawOptions = {},
): UnifiedTextDrawResult {
  applyCanvasFontLocale(ctx.canvas, ctx);
  const { text, warning } = resolveUnifiedTextContent(obj, dataContext);
  const monoObj =
    obj.type === "datetime"
      ? projectUnifiedDateTimeToMono(obj, colorMode)
      : projectUnifiedTextToMono(obj, colorMode);

  if (colorMode !== "monochrome") {
    const deco = resolveEffectiveTextDeco(obj.color_deco, colorMode);
    if (deco.style !== "none") {
      if (monoObj.background_fill === "solid" || monoObj.invert_text) {
        const bgColor = monoObj.invert_text
          ? monoObj.background_color && String(monoObj.background_color).toLowerCase() !== "#ffffff"
            ? String(monoObj.background_color)
            : MONO_BLACK
          : String(monoObj.background_color || "#FFFFFF");
        if (!monoObj.invert_text || monoObj.background_fill !== "transparent") {
          ctx.save();
          ctx.fillStyle = bgColor;
          ctx.fillRect(0, 0, width, height);
          ctx.restore();
        }
      }
      const shadowMetrics = resolveCanvasShadowScaleMetrics(options, scale);
      drawColoredTextDecoPass(ctx, monoObj, text, width, height, scale, deco, shadowMetrics);
      const res = editorText.drawText(
        ctx,
        { ...monoObj, background_fill: "transparent" },
        text,
        width,
        height,
        scale,
      );
      return { fits: res.fits, reason: res.reason, warning };
    }
  }

  const res = editorText.drawText(ctx, monoObj, text, width, height, scale);
  return { fits: res.fits, reason: res.reason, warning };
}

/**
 * Single source of truth for text/datetime drawing across visible canvas, monochrome export,
 * bicolor export, and full-color export.
 *
 * Always lays out and draws glyphs at `layoutDpi` (normally `doc.canvas.dpi`) and maps into the
 * target pixel coordinate space (`targetWidthPx`, `targetHeightPx`, `targetPxPerMm`) via CTM
 * scaling, keeping Canvas2D shadow metrics in true backing pixels.
 */
export function drawUnifiedTextAtLayoutDpiOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  colorMode: UnifiedColorMode,
  targetWidthPx: number,
  targetHeightPx: number,
  targetPxPerMm: number,
  layoutDpi: number,
  dataContext: UnifiedDataRenderContext = {},
  options: UnifiedTextDrawOptions & { readonly applyClip?: boolean } = {},
): UnifiedTextDrawResult {
  const safeLayoutDpi = Number.isFinite(layoutDpi) && layoutDpi > 0 ? layoutDpi : 300;
  const layoutScale = Math.max(72, safeLayoutDpi) / 25.4;
  const scaleRatio = targetPxPerMm > 0 ? layoutScale / targetPxPerMm : 1;
  const needsScale = Math.abs(scaleRatio - 1) > 1e-4;
  const drawW = needsScale ? targetWidthPx * scaleRatio : targetWidthPx;
  const drawH = needsScale ? targetHeightPx * scaleRatio : targetHeightPx;

  const effectiveShadowOptions: UnifiedTextDrawOptions =
    options.shadowScale === undefined &&
    options.shadowScaleX === undefined &&
    options.shadowScaleY === undefined &&
    options.shadowBlurScale === undefined
      ? { ...options, shadowScale: targetPxPerMm }
      : options;

  ctx.save();
  try {
    if (needsScale) {
      ctx.scale(1 / scaleRatio, 1 / scaleRatio);
    }
    if (options.applyClip) {
      applyNonExpandableTextClip(ctx, obj, colorMode, drawW, drawH, layoutScale);
    }
    return drawUnifiedTextOnContext(
      ctx,
      obj,
      colorMode,
      drawW,
      drawH,
      layoutScale,
      dataContext,
      effectiveShadowOptions,
    );
  } finally {
    ctx.restore();
  }
}
