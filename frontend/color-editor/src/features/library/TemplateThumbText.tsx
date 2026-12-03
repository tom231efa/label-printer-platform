import type { ReactNode } from "react";
import {
  getModeCapabilities,
  type SequenceSpec,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  buildThumbBoxTransform,
  computeThumbFontSizeMm,
  computeThumbVerticalFontSizeMm,
  fmtSvg,
  isThumbExpandableText,
  resolveEffectiveThumbTextMode,
  resolveThumbOpacity,
  resolveThumbTextColors,
  resolveThumbTextDeco,
  resolveThumbTextDisplay,
  resolveThumbTextFontFamily,
} from "./TemplateThumbGeometry.ts";

export interface ThumbTextContext {
  readonly colorMode: UnifiedColorMode;
  readonly sequence: SequenceSpec | null | undefined;
  readonly now: Date;
  readonly uidPrefix: string;
}

function buildTextDecoration(obj: UnifiedTextObject | UnifiedDateTimeObject): string | undefined {
  const parts: string[] = [];
  if (obj.underline || obj.double_underline) parts.push("underline");
  if (obj.strike || obj.double_strike) parts.push("line-through");
  return parts.length > 0 ? parts.join(" ") : undefined;
}

function renderMonoTextFrame(
  effect: string,
  x: number,
  y: number,
  w: number,
  h: number,
  strokeMm: number,
  fg: string,
): ReactNode {
  if (effect !== "frame" && effect !== "frame_highlight") return null;
  const sw = Math.max(0.25, strokeMm);
  const inset = sw / 2;
  if (effect === "frame") {
    return (
      <rect
        x={x + inset}
        y={y + inset}
        width={Math.max(0.2, w - sw)}
        height={Math.max(0.2, h - sw)}
        fill="none"
        stroke={fg}
        strokeWidth={sw}
      />
    );
  }
  const extra = Math.max(0.45, sw * 1.6);
  return (
    <>
      <rect
        x={x + inset}
        y={y + inset}
        width={Math.max(0.2, w - extra - sw)}
        height={Math.max(0.2, h - extra - sw)}
        fill="none"
        stroke={fg}
        strokeWidth={sw}
      />
      <rect
        x={x + extra}
        y={y + h - extra}
        width={Math.max(0.2, w - extra)}
        height={extra}
        fill={fg}
      />
      <rect
        x={x + w - extra}
        y={y + extra}
        width={extra}
        height={Math.max(0.2, h - extra)}
        fill={fg}
      />
    </>
  );
}

/** Renders a `text` or `datetime` object onto a thumbnail SVG matching canvas rules. */
export function renderTextOrDateTimeThumb(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  ctx: ThumbTextContext,
): ReactNode {
  const { colorMode, sequence, now, uidPrefix } = ctx;
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const cx = x + w / 2;
  const cy = y + h / 2;
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, colorMode);

  const displayText = resolveThumbTextDisplay(obj, sequence, now);
  const rawLines = displayText.split(/\r?\n/);
  const lines = rawLines.slice(0, 6);
  const displayLines = lines.length > 0 ? lines : [""];
  const lineCount = displayLines.length;

  const { fg, bg, fillBg } = resolveThumbTextColors(obj, colorMode);
  const caps = getModeCapabilities(colorMode);
  const monoEffect = caps.supportsMonoTextEffects ? obj.mono_effect : "none";
  const deco = resolveThumbTextDeco(obj.color_deco, colorMode);
  const expandable = isThumbExpandableText(obj);
  const effectiveMode = resolveEffectiveThumbTextMode(obj);
  const fontFamily = resolveThumbTextFontFamily(obj.font_family);
  const safeLh = Number.isFinite(obj.line_height) && obj.line_height > 0.6 ? obj.line_height : 1.15;
  const scaleX =
    Number.isFinite(obj.text_scale_x) && obj.text_scale_x >= 0.1 && obj.text_scale_x <= 4
      ? obj.text_scale_x
      : 1;
  const scaleY =
    Number.isFinite(obj.text_scale_y) && obj.text_scale_y >= 0.1 && obj.text_scale_y <= 4
      ? obj.text_scale_y
      : 1;
  const hasGlyphScale = Math.abs(scaleX - 1) > 1e-4 || Math.abs(scaleY - 1) > 1e-4;

  const fontSize = obj.vertical
    ? computeThumbVerticalFontSizeMm(
        displayLines,
        w,
        h,
        obj.font_size_mm,
        safeLh,
        effectiveMode,
        scaleX,
        scaleY,
      )
    : computeThumbFontSizeMm(
        displayLines,
        w,
        h,
        obj.font_size_mm,
        safeLh,
        obj.letter_spacing_mm,
        scaleX,
        effectiveMode,
        {
          maxTextWidthMm: obj.drag_box?.max_text_width_mm ?? null,
          wrapText: obj.wrap_text,
          scaleY,
        },
      );

  const anchor = obj.align === "center" ? "middle" : obj.align === "right" ? "end" : "start";
  const textX = anchor === "middle" ? cx : anchor === "end" ? x + w : x;
  const scaledFontH = fontSize * scaleY;
  const lineStep = scaledFontH * safeLh;
  const colStep = fontSize * scaleX * safeLh;
  const blockH = scaledFontH + (lineCount - 1) * lineStep;
  const topY =
    obj.valign === "top"
      ? y + scaledFontH * 0.85
      : obj.valign === "bottom"
        ? y + h - blockH + scaledFontH * 0.85
        : cy - blockH / 2 + scaledFontH * 0.85;

  const hasColorOutline =
    colorMode !== "monochrome" &&
    (deco.style === "outline" || deco.style === "shadow_outline") &&
    deco.stroke_width_mm > 0;
  const hasColorShadow =
    colorMode !== "monochrome" && (deco.style === "shadow" || deco.style === "shadow_outline");
  const hasMonoShadow =
    caps.supportsMonoTextEffects &&
    (monoEffect === "shadow" || monoEffect === "shadow_light" || Boolean(obj.mono_shadow));

  let glyphFill = fg;
  let glyphFillOpacity: number | undefined;
  let glyphStroke: string | undefined;
  let glyphStrokeWidth: number | undefined;

  if (monoEffect === "outline") {
    glyphFill = bg;
    glyphStroke = fg;
    glyphStrokeWidth = Math.max(0.2, (obj.outline_width_mm || 0.3) * 1.6);
  } else if (monoEffect === "surround") {
    glyphFill = fg;
    glyphStroke = fg;
    glyphStrokeWidth = Math.max(0.25, (obj.outline_width_mm || 0.3) * 1.8);
  } else if (monoEffect === "faded") {
    glyphFillOpacity = 0.55;
  } else if (hasColorOutline) {
    glyphStroke = deco.stroke_color;
    glyphStrokeWidth = Math.max(0.2, deco.stroke_width_mm * 2);
  }

  const clipId = !expandable ? `${uidPrefix}-tclip-${obj.id}` : undefined;
  const textDecoration = buildTextDecoration(obj);
  const fontStyle = obj.italic ? "italic" : undefined;
  const fontWeight = obj.bold ? 700 : 400;
  const rawLetterSpacing =
    obj.letter_spacing_mm && Math.abs(obj.letter_spacing_mm) > 0.01
      ? obj.letter_spacing_mm
      : undefined;
  // In canvas rendering (`editor-text.js`), letter spacing is added in unscaled mm outside `scale(sx, sy)`.
  const letterSpacing =
    rawLetterSpacing !== undefined
      ? hasGlyphScale
        ? rawLetterSpacing / scaleX
        : rawLetterSpacing
      : undefined;
  const verticalLetterSpacing =
    rawLetterSpacing !== undefined
      ? hasGlyphScale
        ? rawLetterSpacing / scaleY
        : rawLetterSpacing
      : undefined;

  const renderLines = (
    offsetX: number,
    offsetY: number,
    fillOverride?: string,
    opacityOverride?: number,
    omitStroke = false,
  ) =>
    displayLines.map((line, idx) => {
      if (!line) return null;
      if (obj.vertical) {
        const colX = x + w - (idx + 0.5) * colStep + offsetX;
        const startY =
          obj.valign === "middle" ? cy : obj.valign === "bottom" ? y + h : y + scaledFontH * 0.1;
        const vAnchor =
          obj.valign === "middle" ? "middle" : obj.valign === "bottom" ? "end" : "start";
        const ty = startY + offsetY;
        const glyphTransform = hasGlyphScale
          ? `translate(${fmtSvg(colX)} ${fmtSvg(ty)}) scale(${fmtSvg(scaleX)} ${fmtSvg(scaleY)})`
          : undefined;
        return (
          <text
            key={`${obj.id}-v-${String(idx)}-${omitStroke ? "sh" : "fg"}`}
            x={hasGlyphScale ? 0 : colX}
            y={hasGlyphScale ? 0 : ty}
            transform={glyphTransform}
            fill={fillOverride ?? glyphFill}
            fillOpacity={opacityOverride ?? glyphFillOpacity}
            stroke={omitStroke ? undefined : glyphStroke}
            strokeWidth={omitStroke ? undefined : glyphStrokeWidth}
            strokeLinejoin={glyphStroke && !omitStroke ? "round" : undefined}
            paintOrder={glyphStroke && !omitStroke ? "stroke fill" : undefined}
            fontSize={fontSize}
            fontWeight={fontWeight}
            fontStyle={fontStyle}
            textDecoration={omitStroke ? undefined : textDecoration}
            letterSpacing={verticalLetterSpacing}
            textAnchor={vAnchor}
            writingMode="vertical-rl"
            fontFamily={fontFamily}
          >
            {line}
          </text>
        );
      }
      const tx = textX + offsetX;
      const ty = topY + idx * lineStep + offsetY;
      const glyphTransform = hasGlyphScale
        ? `translate(${fmtSvg(tx)} ${fmtSvg(ty)}) scale(${fmtSvg(scaleX)} ${fmtSvg(scaleY)})`
        : undefined;
      return (
        <text
          key={`${obj.id}-l-${String(idx)}-${omitStroke ? "sh" : "fg"}`}
          x={hasGlyphScale ? 0 : tx}
          y={hasGlyphScale ? 0 : ty}
          transform={glyphTransform}
          fill={fillOverride ?? glyphFill}
          fillOpacity={opacityOverride ?? glyphFillOpacity}
          stroke={omitStroke ? undefined : glyphStroke}
          strokeWidth={omitStroke ? undefined : glyphStrokeWidth}
          strokeLinejoin={glyphStroke && !omitStroke ? "round" : undefined}
          paintOrder={glyphStroke && !omitStroke ? "stroke fill" : undefined}
          fontSize={fontSize}
          fontWeight={fontWeight}
          fontStyle={fontStyle}
          textDecoration={omitStroke ? undefined : textDecoration}
          letterSpacing={letterSpacing}
          textAnchor={anchor}
          fontFamily={fontFamily}
        >
          {line}
        </text>
      );
    });

  return (
    <g
      key={obj.id}
      data-thumb-obj={obj.type}
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
    >
      {clipId && (
        <defs>
          <clipPath id={clipId}>
            <rect x={x} y={y} width={w} height={h} />
          </clipPath>
        </defs>
      )}
      <g clipPath={clipId ? `url(#${clipId})` : undefined}>
        {fillBg && <rect x={x} y={y} width={w} height={h} fill={bg} />}
        {hasColorShadow &&
          renderLines(
            deco.shadow_offset_x_mm,
            deco.shadow_offset_y_mm,
            deco.shadow_color,
            deco.shadow_opacity,
            true,
          )}
        {hasMonoShadow &&
          renderLines(
            obj.mono_shadow_x_mm ?? (monoEffect === "shadow_light" ? 0.35 : 0.3),
            obj.mono_shadow_y_mm ?? (monoEffect === "shadow_light" ? 0.35 : 0.3),
            fg,
            monoEffect === "shadow_light" ? 0.45 : 0.85,
            true,
          )}
        {renderLines(0, 0)}
        {renderMonoTextFrame(monoEffect, x, y, w, h, obj.outline_width_mm || 0.3, fg)}
      </g>
    </g>
  );
}
