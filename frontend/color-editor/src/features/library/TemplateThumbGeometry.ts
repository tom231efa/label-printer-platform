import { resolveUnifiedStickerPalette, type StickerDef } from "../../assets/unified-catalog.ts";
import {
  getModeCapabilities,
  isAutoFitActive,
  MONO_BLACK,
  MONO_WHITE,
  mapColorForMode,
  normalizeHexColor,
  type SequenceSpec,
  type TrimShape,
  type UnifiedColorMode,
  type UnifiedDateTimeObject,
  type UnifiedFrameObject,
  type UnifiedLineStyle,
  type UnifiedTextDecoSpec,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { buildFontFamilyStack } from "../../shared-mono/editor-fonts.ts";
import {
  editorDatetime,
  editorFrames,
  editorShapes,
  editorTextLayout,
} from "../../shared-mono/index.ts";
import { resolveUnifiedObjectBoundText } from "../../store/unified-text-sizing.ts";

const EXPANDABLE_TEXT_MODES = new Set(["free_size", "auto_length", "long_text"]);
const FONT_STACK_CACHE = new Map<string, string>();

export type EffectiveThumbTextMode =
  | "clip"
  | "free_size"
  | "auto_length"
  | "fixed_frame"
  | "fixed_frame_wrap"
  | "long_text";

/** Resolves the effective text-box layout mode matching `editor-text-layout.js::layoutText`. */
export function resolveEffectiveThumbTextMode(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
): EffectiveThumbTextMode {
  if (isAutoFitActive(obj)) return "free_size";
  const mode = obj.text_box_mode;
  if (
    obj.fix_frame_size &&
    (mode === "free_size" || mode === "auto_length" || mode === "long_text")
  ) {
    return obj.wrap_text ? "fixed_frame_wrap" : "fixed_frame";
  }
  return mode;
}

/** Resolves the SVG `font-family` stack matching canvas `buildCanvasFont` (cached per family). */
export function resolveThumbTextFontFamily(fontFamily: string | undefined): string {
  const key = fontFamily?.trim() || "sans-serif";
  const cached = FONT_STACK_CACHE.get(key);
  if (cached !== undefined) return cached;
  const resolved = buildFontFamilyStack(key);
  FONT_STACK_CACHE.set(key, resolved);
  return resolved;
}

export function fmtSvg(value: number): string {
  const rounded = Math.round(value * 1000) / 1000;
  return Object.is(rounded, -0) ? "0" : String(rounded);
}

/**
 * Builds the outer-rotation + inner-flip SVG transform around `(cx, cy)` matching Konva's
 * `computeUnifiedNodeBoxTransform` (local flip happens before box rotation).
 */
export function buildThumbBoxTransform(
  x: number,
  y: number,
  w: number,
  h: number,
  rotationDeg: number,
  flipX: boolean,
  flipY: boolean,
): string | undefined {
  const rot = Number.isFinite(rotationDeg) ? rotationDeg : 0;
  const cx = x + w / 2;
  const cy = y + h / 2;
  if (!rot && !flipX && !flipY) return undefined;
  if (!flipX && !flipY) {
    return `rotate(${fmtSvg(rot)} ${fmtSvg(cx)} ${fmtSvg(cy)})`;
  }
  const sx = flipX ? -1 : 1;
  const sy = flipY ? -1 : 1;
  const rotPart = rot ? ` rotate(${fmtSvg(rot)})` : "";
  return `translate(${fmtSvg(cx)} ${fmtSvg(cy)})${rotPart} scale(${String(sx)} ${String(sy)}) translate(${fmtSvg(-cx)} ${fmtSvg(-cy)})`;
}

/** Clips render opacity to `1` outside full-colour mode, matching canvas `resolveOpacityForRender`. */
export function resolveThumbOpacity(opacity: number, colorMode: UnifiedColorMode): number {
  if (!getModeCapabilities(colorMode).supportsOpacity) return 1;
  if (!Number.isFinite(opacity)) return 1;
  return Math.max(0, Math.min(1, opacity));
}

/** Maps a raw colour string into the active colour mode's palette, matching canvas `resolveColorForRender`. */
export function resolveThumbColor(
  rawColor: string | undefined,
  colorMode: UnifiedColorMode,
  options: { allowNone?: boolean; allowWhite?: boolean; fallback?: string } = {},
): string {
  const fallback = options.fallback ?? MONO_BLACK;
  const trimmed = rawColor?.trim() ?? "";
  if (options.allowNone && (trimmed === "none" || trimmed === "transparent")) {
    return "none";
  }
  const candidate = trimmed || fallback;
  return mapColorForMode(candidate, colorMode, {
    allowNone: options.allowNone,
    allowWhite: options.allowWhite,
  });
}

/** Resolves sticker palette matching canvas `resolveEffectiveStickerPalette` (never all-white in mono). */
export function resolveThumbStickerPalette(
  def: StickerDef,
  colorMode: UnifiedColorMode,
  overrides: Readonly<Record<string, string>>,
): Record<string, string> {
  const resolved = resolveUnifiedStickerPalette(def, colorMode, overrides);
  if (colorMode !== "monochrome") return resolved;
  const entries = Object.entries(resolved);
  const hasBlack = entries.some(([, color]) => color === MONO_BLACK);
  if (!hasBlack && entries[0]) {
    return { ...resolved, [entries[0][0]]: MONO_BLACK };
  }
  return resolved;
}

/** Resolves displayed string for `text` / `datetime` objects using the exact shared-mono engines. */
export function resolveThumbTextDisplay(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  sequence: SequenceSpec | null | undefined,
  now: Date,
): string {
  let text: string;
  if (obj.type === "datetime") {
    const resolved = editorDatetime.resolveDateTimeText(
      {
        dt_format: obj.dt_format,
        dt_update_mode: obj.dt_update_mode,
        dt_fixed_value: obj.dt_fixed_value,
        dt_offset: obj.dt_offset,
        dt_offset_field: obj.dt_offset_field,
        dt_offset_field_unit: obj.dt_offset_field_unit,
        dt_offset_field_sign: obj.dt_offset_field_sign,
        dt_half_width: obj.dt_half_width,
      },
      { now, row: {}, strict: false },
    );
    text = resolved.text;
  } else {
    text = resolveUnifiedObjectBoundText(obj, { sequence });
  }
  return editorTextLayout.applyTextDisplayTransforms(text, {
    thousand_sep: obj.thousand_sep,
  });
}

/** Matches `web/editor-text.js::resolveColors` + colour-mode mapping. */
export function resolveThumbTextColors(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  colorMode: UnifiedColorMode,
): { readonly fg: string; readonly bg: string; readonly fillBg: boolean } {
  if (obj.invert_text) {
    const explicitTransparent = obj.background_fill === "transparent";
    const normBg = normalizeHexColor(obj.background_color)?.slice(0, 7);
    const rawBg = normBg && normBg !== MONO_WHITE ? normBg : MONO_BLACK;
    return {
      fg: MONO_WHITE,
      bg: resolveThumbColor(rawBg, colorMode),
      fillBg: !explicitTransparent,
    };
  }
  return {
    fg: resolveThumbColor(obj.color, colorMode, { allowWhite: true }),
    bg: resolveThumbColor(obj.background_color || MONO_WHITE, colorMode, { allowWhite: true }),
    fillBg: obj.background_fill === "solid",
  };
}

/** Matches canvas `isExpandableMonoText` clip exemption. */
export function isThumbExpandableText(obj: UnifiedTextObject | UnifiedDateTimeObject): boolean {
  if (isAutoFitActive(obj)) return true;
  return (
    !obj.fix_frame_size &&
    (EXPANDABLE_TEXT_MODES.has(obj.text_box_mode) || Boolean(obj.drag_box?.variable_length))
  );
}

/** Clips colour text decoration (stroke/shadow) to the active colour mode's capabilities. */
export function resolveThumbTextDeco(
  deco: UnifiedTextDecoSpec,
  colorMode: UnifiedColorMode,
): UnifiedTextDecoSpec {
  const caps = getModeCapabilities(colorMode);
  if (!caps.supportsColorTextStroke && !caps.supportsColorTextShadow) {
    return { ...deco, style: "none" };
  }
  let style = deco.style;
  if (!caps.supportsColorTextShadow) {
    if (style === "shadow") style = "none";
    else if (style === "shadow_outline") style = "outline";
  }
  if (!caps.supportsColorTextStroke) {
    if (style === "outline") style = "none";
    else if (style === "shadow_outline") style = "shadow";
  }
  return {
    ...deco,
    style,
    stroke_color: resolveThumbColor(deco.stroke_color, colorMode),
    shadow_color: resolveThumbColor(deco.shadow_color, colorMode),
    shadow_opacity: caps.supportsOpacity ? Math.max(0, Math.min(1, deco.shadow_opacity)) : 1,
  };
}

/** Estimates character line width in em-units for fast DOM-free thumbnail fitting. */
export function estimateTextEmWidth(line: string): number {
  let em = 0;
  for (const ch of line) {
    const code = ch.codePointAt(0) ?? 32;
    if (code <= 0x20) {
      em += 0.34;
    } else if (code < 0x7f) {
      em += 0.58;
    } else {
      em += 1.02;
    }
  }
  return Math.max(0.5, em);
}

/**
 * Computes the SVG font size in mm matching `editor-text-layout.js`:
 * - `clip`, `free_size` (without max width cap), and `long_text` preserve the requested font size.
 * - `auto_length` only shrinks when text height exceeds `boxH` (width expands freely).
 * - `fixed_frame` and `fixed_frame_wrap` shrink to fit within `boxW` and `boxH`.
 */
export function computeThumbFontSizeMm(
  lines: readonly string[],
  boxW: number,
  boxH: number,
  requestedMm: number,
  lineHeight: number,
  letterSpacingMm: number,
  scaleX: number,
  mode: EffectiveThumbTextMode,
  options: {
    readonly maxTextWidthMm?: number | null;
    readonly wrapText?: boolean;
    readonly scaleY?: number;
  } = {},
): number {
  const lineCount = Math.max(1, lines.length);
  const safeLh = Number.isFinite(lineHeight) && lineHeight > 0.6 ? lineHeight : 1.15;
  const safeScaleY =
    typeof options.scaleY === "number" &&
    Number.isFinite(options.scaleY) &&
    options.scaleY >= 0.1 &&
    options.scaleY <= 4
      ? options.scaleY
      : 1;
  const base = Number.isFinite(requestedMm) && requestedMm > 0 ? requestedMm : boxH * 0.55;

  if (mode === "clip" || mode === "long_text") {
    return base;
  }

  const shrinkToWidth = (currentFont: number, limitW: number): number => {
    const safeScaleX = Number.isFinite(scaleX) && scaleX > 0.1 ? scaleX : 1;
    const safeSpacing = Number.isFinite(letterSpacingMm) ? letterSpacingMm : 0;
    let maxRatio = 1;
    for (const line of lines) {
      const charCount = [...line].length;
      const spacingW = Math.max(0, charCount - 1) * safeSpacing;
      const availW = Math.max(0.5, limitW * 0.96 - spacingW);
      const estW = estimateTextEmWidth(line) * currentFont * safeScaleX;
      if (estW > availW) {
        maxRatio = Math.max(maxRatio, estW / availW);
      }
    }
    return maxRatio > 1
      ? Math.max(editorTextLayout.MIN_SHRINK_FONT_MM, currentFont / maxRatio)
      : currentFont;
  };

  const widthCap =
    typeof options.maxTextWidthMm === "number" &&
    Number.isFinite(options.maxTextWidthMm) &&
    options.maxTextWidthMm > 0
      ? options.maxTextWidthMm
      : null;

  if (mode === "free_size") {
    if (widthCap !== null && !options.wrapText) {
      return shrinkToWidth(base, widthCap);
    }
    return base;
  }

  const heightLimit = boxH / ((lineCount === 1 ? 1.05 : 1 + (lineCount - 1) * safeLh) * safeScaleY);
  let fontSize = Math.min(base, heightLimit);

  if (mode === "auto_length") {
    if (widthCap !== null) {
      fontSize = shrinkToWidth(fontSize, widthCap);
    }
    return Math.max(editorTextLayout.MIN_SHRINK_FONT_MM, fontSize);
  }

  // `fixed_frame` and `fixed_frame_wrap`: explicit auto-shrink modes.
  const effectiveW = widthCap !== null ? Math.min(boxW, widthCap) : boxW;
  fontSize = shrinkToWidth(fontSize, effectiveW);
  return Math.max(editorTextLayout.MIN_SHRINK_FONT_MM, fontSize);
}

/**
 * Computes the SVG font size in mm for vertical text matching `editor-text-layout.js`:
 * preserves exact size for `clip` / `free_size` / `long_text`, shrinks cross-axis for
 * `auto_length`, and shrinks both axes only for `fixed_frame` / `fixed_frame_wrap`.
 */
export function computeThumbVerticalFontSizeMm(
  lines: readonly string[],
  boxW: number,
  boxH: number,
  requestedMm: number,
  lineHeight: number,
  mode: EffectiveThumbTextMode,
  scaleX = 1,
  scaleY = 1,
): number {
  const lineCount = Math.max(1, lines.length);
  const safeLh = Number.isFinite(lineHeight) && lineHeight > 0.6 ? lineHeight : 1.15;
  const safeScaleX = Number.isFinite(scaleX) && scaleX >= 0.1 && scaleX <= 4 ? scaleX : 1;
  const safeScaleY = Number.isFinite(scaleY) && scaleY >= 0.1 && scaleY <= 4 ? scaleY : 1;
  const base = Number.isFinite(requestedMm) && requestedMm > 0 ? requestedMm : boxW * 0.55;

  if (mode === "clip" || mode === "free_size" || mode === "long_text") {
    return base;
  }

  const widthLimit = boxW / Math.max(1, lineCount * safeLh * safeScaleX);
  if (mode === "auto_length") {
    return Math.max(editorTextLayout.MIN_SHRINK_FONT_MM, Math.min(base, widthLimit));
  }

  const maxChars = Math.max(...lines.map((l) => [...l].length), 1);
  const heightLimit = boxH / Math.max(1, maxChars * 1.05 * safeScaleY);
  return Math.max(editorTextLayout.MIN_SHRINK_FONT_MM, Math.min(base, widthLimit, heightLimit));
}

/** Builds an SVG path for a rectangle with independent horizontal/vertical corner radii. */
export function buildRoundedRectSvgPath(
  x: number,
  y: number,
  w: number,
  h: number,
  rxRaw: number,
  ryRaw: number,
): string {
  const rw = Math.max(0.05, w);
  const rh = Math.max(0.05, h);
  const rx = Math.max(0, Math.min(rxRaw, rw / 2));
  const ry = Math.max(0, Math.min(ryRaw, rh / 2));
  if (rx <= 0 && ry <= 0) {
    return `M${fmtSvg(x)} ${fmtSvg(y)}H${fmtSvg(x + rw)}V${fmtSvg(y + rh)}H${fmtSvg(x)}Z`;
  }
  const RX = fmtSvg(rx);
  const RY = fmtSvg(ry);
  return (
    `M${fmtSvg(x + rx)} ${fmtSvg(y)}` +
    `H${fmtSvg(x + rw - rx)}` +
    `A${RX} ${RY} 0 0 1 ${fmtSvg(x + rw)} ${fmtSvg(y + ry)}` +
    `V${fmtSvg(y + rh - ry)}` +
    `A${RX} ${RY} 0 0 1 ${fmtSvg(x + rw - rx)} ${fmtSvg(y + rh)}` +
    `H${fmtSvg(x + rx)}` +
    `A${RX} ${RY} 0 0 1 ${fmtSvg(x)} ${fmtSvg(y + rh - ry)}` +
    `V${fmtSvg(y + ry)}` +
    `A${RX} ${RY} 0 0 1 ${fmtSvg(x + rx)} ${fmtSvg(y)}Z`
  );
}

/** Builds an SVG path for a pie/chord/open arc matching `editorShapes.arcGeometry`. */
export function buildArcSvgPath(
  x: number,
  y: number,
  w: number,
  h: number,
  inset: number,
  arcKind: "pie" | "chord" | "open",
  startAngle: number,
  endAngle: number,
): string {
  const g = editorShapes.arcGeometry(w, h, inset, arcKind, startAngle, endAngle);
  const cx = x + g.cx;
  const cy = y + g.cy;
  const x0 = cx + Math.cos(g.startRad) * g.rx;
  const y0 = cy + Math.sin(g.startRad) * g.ry;
  const sweepSpan = (((g.endRad - g.startRad) % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2);
  const effectiveSpan = sweepSpan < 1e-6 ? Math.PI * 1.5 : sweepSpan;
  const endRad = g.startRad + effectiveSpan;
  const x1 = cx + Math.cos(endRad) * g.rx;
  const y1 = cy + Math.sin(endRad) * g.ry;
  const large = effectiveSpan > Math.PI ? 1 : 0;

  let d =
    g.kind === "pie"
      ? `M${fmtSvg(cx)} ${fmtSvg(cy)}L${fmtSvg(x0)} ${fmtSvg(y0)}`
      : `M${fmtSvg(x0)} ${fmtSvg(y0)}`;
  d += `A${fmtSvg(g.rx)} ${fmtSvg(g.ry)} 0 ${String(large)} 1 ${fmtSvg(x1)} ${fmtSvg(y1)}`;
  if (g.closed) d += "Z";
  return d;
}

/** Converts an image `TrimShape` into an SVG clip path matching `canvas/trim-paths.ts`. */
export function buildTrimShapeSvgPath(
  shape: TrimShape,
  x: number,
  y: number,
  w: number,
  h: number,
): string {
  if (shape === "rectangle") {
    return `M${fmtSvg(x)} ${fmtSvg(y)}H${fmtSvg(x + w)}V${fmtSvg(y + h)}H${fmtSvg(x)}Z`;
  }
  if (shape === "ellipse") {
    const cx = x + w / 2;
    const cy = y + h / 2;
    const rx = w / 2;
    const ry = h / 2;
    return `M${fmtSvg(cx - rx)} ${fmtSvg(cy)}A${fmtSvg(rx)} ${fmtSvg(ry)} 0 1 0 ${fmtSvg(cx + rx)} ${fmtSvg(cy)}A${fmtSvg(rx)} ${fmtSvg(ry)} 0 1 0 ${fmtSvg(cx - rx)} ${fmtSvg(cy)}Z`;
  }
  if (shape === "heart") {
    return (
      `M${fmtSvg(x + w * 0.5)} ${fmtSvg(y + h * 0.96)}` +
      `C${fmtSvg(x + w * 0.04)} ${fmtSvg(y + h * 0.68)} ${fmtSvg(x)} ${fmtSvg(y + h * 0.28)} ${fmtSvg(x + w * 0.24)} ${fmtSvg(y + h * 0.1)}` +
      `C${fmtSvg(x + w * 0.38)} ${fmtSvg(y)} ${fmtSvg(x + w * 0.5)} ${fmtSvg(y + h * 0.14)} ${fmtSvg(x + w * 0.5)} ${fmtSvg(y + h * 0.26)}` +
      `C${fmtSvg(x + w * 0.5)} ${fmtSvg(y + h * 0.14)} ${fmtSvg(x + w * 0.62)} ${fmtSvg(y)} ${fmtSvg(x + w * 0.76)} ${fmtSvg(y + h * 0.1)}` +
      `C${fmtSvg(x + w)} ${fmtSvg(y + h * 0.28)} ${fmtSvg(x + w * 0.96)} ${fmtSvg(y + h * 0.68)} ${fmtSvg(x + w * 0.5)} ${fmtSvg(y + h * 0.96)}Z`
    );
  }
  if (shape === "star" || shape === "explosion") {
    const spikes = shape === "star" ? 5 : 12;
    const ratio = shape === "star" ? 44 : 68;
    const verts = editorShapes.polygonVertices(
      x + w / 2,
      y + h / 2,
      w / 2,
      h / 2,
      spikes,
      true,
      ratio,
    );
    return `M${verts.map((v) => `${fmtSvg(v.x)} ${fmtSvg(v.y)}`).join("L")}Z`;
  }
  if (shape === "banner") {
    const notch = Math.min(w * 0.16, h * 0.45);
    const pts: readonly [number, number][] = [
      [x, y],
      [x + w, y],
      [x + w - notch, y + h / 2],
      [x + w, y + h],
      [x, y + h],
      [x + notch, y + h / 2],
    ];
    return `M${pts.map(([px, py]) => `${fmtSvg(px)} ${fmtSvg(py)}`).join("L")}Z`;
  }
  if (shape === "scalloped") {
    const lobes = 12;
    const cx = x + w / 2;
    const cy = y + h / 2;
    const step = (Math.PI * 2) / lobes;
    let d = `M${fmtSvg(cx + w * 0.41)} ${fmtSvg(cy)}`;
    for (let i = 0; i < lobes; i += 1) {
      const mid = (i + 0.5) * step;
      const end = (i + 1) * step;
      d += `Q${fmtSvg(cx + Math.cos(mid) * w * 0.56)} ${fmtSvg(cy + Math.sin(mid) * h * 0.56)} ${fmtSvg(cx + Math.cos(end) * w * 0.41)} ${fmtSvg(cy + Math.sin(end) * h * 0.41)}`;
    }
    return `${d}Z`;
  }
  // zigzagged
  const tooth = Math.max(0.4, Math.min(w, h) * 0.08);
  const stepsX = Math.max(4, Math.round(w / (tooth * 2)));
  const stepsY = Math.max(4, Math.round(h / (tooth * 2)));
  const dx = w / stepsX;
  const dy = h / stepsY;
  const pts: [number, number][] = [];
  for (let i = 0; i < stepsX; i += 1) {
    pts.push([x + i * dx, y], [x + (i + 0.5) * dx, y + tooth]);
  }
  for (let i = 0; i < stepsY; i += 1) {
    pts.push([x + w, y + i * dy], [x + w - tooth, y + (i + 0.5) * dy]);
  }
  for (let i = stepsX; i > 0; i -= 1) {
    pts.push([x + i * dx, y + h], [x + (i - 0.5) * dx, y + h - tooth]);
  }
  for (let i = stepsY; i > 0; i -= 1) {
    pts.push([x, y + i * dy], [x + tooth, y + (i - 0.5) * dy]);
  }
  return `M${pts.map(([px, py]) => `${fmtSvg(px)} ${fmtSvg(py)}`).join("L")}Z`;
}

/** Resolves SVG `strokeDasharray` and `double` flag matching `editorShapes.lineDashSegments`. */
export function resolveSvgDashStyle(
  lineStyle: UnifiedLineStyle,
  customDash: readonly number[],
  strokeMm: number,
): { readonly dashArray: string | undefined; readonly isDouble: boolean } {
  if (customDash.length > 0) {
    const clean = customDash.filter((v) => Number.isFinite(v) && v > 0);
    if (clean.length > 0) {
      return { dashArray: clean.map(fmtSvg).join(" "), isDouble: false };
    }
  }
  const gridScale = 10;
  const spec = editorShapes.lineDashSegments(lineStyle, Math.max(0.1, strokeMm) * gridScale);
  if (spec.isDouble) {
    return { dashArray: undefined, isDouble: true };
  }
  if (spec.segments.length > 0) {
    return {
      dashArray: spec.segments.map((seg) => fmtSvg(seg / gridScale)).join(" "),
      isDouble: false,
    };
  }
  return { dashArray: undefined, isDouble: false };
}

/**
 * Generates exact outlines for an object-level `frame` via `editorFrames.framePaths`,
 * returning high-resolution paths and their inverse mm scale (avoiding path string rewriting).
 */
export function buildObjectFrameThumbPaths(
  obj: UnifiedFrameObject,
  w: number,
  h: number,
): { readonly paths: readonly string[]; readonly invScale: number } | null {
  const style = editorFrames.frameStyle(obj.frame_id);
  if (!style) return null;
  const minSide = Math.max(0.5, Math.min(w, h));
  const gridScale = Math.max(10, Math.ceil(24 / minSide));
  const W = w * gridScale;
  const H = h * gridScale;
  const strokeMm = Number.isFinite(obj.stroke_mm)
    ? obj.stroke_mm
    : editorFrames.DEFAULT_FRAME_STROKE_MM;
  const cornerMm = Number.isFinite(obj.corner_mm) ? (obj.corner_mm ?? 2) : (style.corner_mm ?? 2);
  const s = Math.max(1, Math.round(strokeMm * gridScale));
  const c = Math.max(s, Math.round(cornerMm * gridScale));
  try {
    const paths = editorFrames.framePaths(obj.frame_id, W, H, s, c);
    return { paths, invScale: 1 / gridScale };
  } catch {
    return null;
  }
}
