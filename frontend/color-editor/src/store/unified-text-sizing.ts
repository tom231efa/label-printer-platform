import type * as M from "../model/index.ts";
import { isAutoFitActive } from "../model/index.ts";
import { resolveDateTimeText } from "../shared-mono/editor-datetime.ts";
import { buildCanvasFont } from "../shared-mono/editor-fonts.ts";
import { bindText, type MonoObject } from "../shared-mono/editor-model.ts";
import { layoutText, type MeasureCharFn } from "../shared-mono/editor-text-layout.ts";
import type { MonoSequence } from "../shared-mono/types/document.ts";
import { applyCanvasFontLocale } from "./canvas-locale.ts";

export const LP_FONTS_CHANGED_EVENT = "lp:fonts-changed";

const MIN_TEXT_BOX_MM = 1;
const MAX_TEXT_BOX_MM = 1000;
const SIZE_EPSILON_MM = 0.01;
const PLACEHOLDER_RE = /\{\{[^{}]+\}\}/;

/** True when a text/datetime object's rendered string depends on live record, sequence, or clock values. */
export function hasDynamicTextContent(obj: M.UnifiedTextObject | M.UnifiedDateTimeObject): boolean {
  if (obj.type === "text" && obj.content_literal) return false;
  return obj.type === "datetime" || PLACEHOLDER_RE.test(obj.content);
}

/**
 * Single source of truth for resolving text/barcode `content`: returns `obj.content` verbatim
 * when marked `content_literal` (frozen single-record copies), otherwise performs one-pass binding.
 */
export function resolveUnifiedObjectBoundText(
  obj: Pick<M.UnifiedTextObject | M.UnifiedBarcodeObject, "content" | "content_literal">,
  context: {
    readonly row?: Record<string, string>;
    readonly sequence?: M.SequenceSpec | null;
    readonly index?: number;
  } = {},
): string {
  if (obj.content_literal) return obj.content;
  return bindText(
    obj.content,
    context.row ?? {},
    (context.sequence ?? null) as MonoSequence | null,
    context.index ?? 0,
  );
}

export const TEXT_METRICS_AFFECTING_KEYS: ReadonlySet<string> = new Set([
  "content",
  "font_family",
  "font_size_mm",
  "bold",
  "italic",
  "underline",
  "double_underline",
  "line_height",
  "letter_spacing_mm",
  "text_scale_x",
  "text_scale_y",
  "vertical",
  "text_path",
  "text_box_mode",
  "wrap_text",
  "fix_frame_size",
  "keep_aspect",
  "drag_box",
  "thousand_sep",
  "mono_effect",
  "outline_width_mm",
  "dt_format",
  "dt_update_mode",
  "dt_fixed_value",
  "dt_offset",
  "dt_offset_field",
  "dt_offset_field_unit",
  "dt_offset_field_sign",
  "dt_half_width",
]);

export interface AutoSizedTextAxes {
  readonly width: boolean;
  readonly height: boolean;
}

export interface TextResizeModePatch {
  text_box_mode?: M.UnifiedTextBoxMode;
  fix_frame_size?: boolean;
  wrap_text?: boolean;
  auto_fit?: boolean;
  drag_box?: M.UnifiedTextDragBoxSpec | null;
}

function stripVariableLengthFromDragBox(
  dragBox: M.UnifiedTextDragBoxSpec | null | undefined,
): M.UnifiedTextDragBoxSpec | null | undefined {
  if (!dragBox?.variable_length) return undefined;
  const { variable_length: _drop, ...rest } = dragBox;
  return Object.keys(rest).length > 0 ? rest : null;
}

/**
 * Resolves the text-box mode patch applied when a user manually resizes a text/datetime frame.
 * Never mutates `font_size_mm`, `text_scale_x`, or `text_scale_y`.
 */
export function resolveTextResizeModePatch(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  changes: { readonly widthChanged: boolean; readonly heightChanged: boolean },
): TextResizeModePatch {
  const { widthChanged, heightChanged } = changes;
  if (!widthChanged && !heightChanged) return {};
  if (obj.table_group || obj.text_path === "arc") return {};

  const clearedDragBox = stripVariableLengthFromDragBox(obj.drag_box);
  const clearDrag = clearedDragBox !== undefined ? { drag_box: clearedDragBox } : {};
  const clearAutoFit = obj.auto_fit ? { auto_fit: false } : {};

  switch (obj.text_box_mode) {
    case "free_size":
      return {
        text_box_mode: "clip",
        fix_frame_size: true,
        ...clearDrag,
        ...clearAutoFit,
      };
    case "clip":
    case "fixed_frame":
    case "fixed_frame_wrap":
      return {
        ...(obj.fix_frame_size ? {} : { fix_frame_size: true }),
        ...clearDrag,
        ...clearAutoFit,
      };
    case "auto_length": {
      const autoAxisChanged = obj.vertical ? heightChanged : widthChanged;
      if (!autoAxisChanged) return { ...clearAutoFit };
      return {
        text_box_mode: "clip",
        fix_frame_size: true,
        ...clearDrag,
        ...clearAutoFit,
      };
    }
    case "long_text": {
      const autoAxisChanged = obj.vertical ? widthChanged : heightChanged;
      if (!autoAxisChanged) return { ...clearAutoFit };
      return {
        text_box_mode: "clip",
        fix_frame_size: true,
        wrap_text: true,
        ...clearDrag,
        ...clearAutoFit,
      };
    }
  }
}

export interface TextSizeMeasureOptions {
  readonly contentOverride?: string;
  readonly row?: Record<string, string>;
  readonly sequence?: M.SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
}

export interface MeasuredTextBoxResult {
  readonly widthMm: number;
  readonly heightMm: number;
  readonly hasRealMetrics: boolean;
}

export interface AnchoredBoxRect {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
}

export interface SyncAutoTextOptions {
  readonly skipWidth?: boolean;
  readonly skipHeight?: boolean;
  readonly requireRealMetrics?: boolean;
}

const clampMm = (v: number): number => Math.max(MIN_TEXT_BOX_MM, Math.min(MAX_TEXT_BOX_MM, v));
const round2 = (v: number): number => Math.round(v * 100) / 100;
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

let cachedCreateElement: unknown;
let cachedMeasureCtx: CanvasRenderingContext2D | null = null;
let cachedMeasureChecked = false;

/** Returns a reusable browser Canvas2D measurement context, refreshing if `document.createElement` changes. */
export function getTextMeasureContext(): CanvasRenderingContext2D | null {
  const createEl = globalThis.document?.createElement;
  if (typeof createEl !== "function") {
    return null;
  }
  if (cachedMeasureChecked && cachedCreateElement === createEl) {
    if (cachedMeasureCtx) {
      applyCanvasFontLocale(cachedMeasureCtx.canvas, cachedMeasureCtx);
    }
    return cachedMeasureCtx;
  }
  cachedCreateElement = createEl;
  cachedMeasureChecked = true;
  cachedMeasureCtx = null;
  try {
    const canvas = globalThis.document.createElement("canvas");
    applyCanvasFontLocale(canvas);
    const ctx = canvas?.getContext?.("2d") ?? null;
    if (!ctx) return null;
    applyCanvasFontLocale(canvas, ctx);
    ctx.font = "400 24px sans-serif";
    const probeW = ctx.measureText("永").width;
    if (Number.isFinite(probeW) && probeW > 0) {
      cachedMeasureCtx = ctx;
    }
  } catch {
    cachedMeasureCtx = null;
  }
  return cachedMeasureCtx;
}

/** True when real browser Canvas2D glyph metrics (or an installed test mock) are available. */
export function hasRealCanvasMeasureMetrics(): boolean {
  return getTextMeasureContext() !== null;
}

/** Returns which axes (`width` / `height`) automatically track rendered text extent. */
export function getAutoSizedTextAxes(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
): AutoSizedTextAxes {
  if (obj.table_group || obj.text_path === "arc") {
    return { width: false, height: false };
  }
  const variableLen = Boolean(obj.drag_box?.variable_length) && !obj.vertical;
  if (obj.fix_frame_size) {
    return { width: variableLen, height: false };
  }
  switch (obj.text_box_mode) {
    case "free_size": {
      if (obj.wrap_text && !obj.drag_box?.max_text_width_mm && !obj.vertical) {
        return { width: false, height: true };
      }
      return { width: true, height: true };
    }
    case "auto_length":
      return obj.vertical ? { width: false, height: true } : { width: true, height: false };
    case "long_text":
      return obj.vertical ? { width: true, height: false } : { width: false, height: true };
    case "fixed_frame":
    case "fixed_frame_wrap":
    case "clip":
      return { width: variableLen, height: false };
  }
}

export function resolveSizingTextContent(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  options: TextSizeMeasureOptions = {},
): string {
  if (options.contentOverride !== undefined) return options.contentOverride;
  if (obj.type === "datetime") {
    const resolved = resolveDateTimeText(obj as unknown as Partial<MonoObject>, {
      now: options.now ?? new Date(),
      row: options.row ?? {},
      strict: false,
    });
    return resolved.text || obj.dt_format;
  }
  if (obj.content_literal) return obj.content;
  if (options.row || options.sequence) {
    return resolveUnifiedObjectBoundText(obj, options);
  }
  return obj.content;
}

/** Projects a unified text/datetime object into the `Partial<MonoObject>` expected by `layoutText`. */
export function buildMonoLikeTextObject(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  overrides?: Partial<MonoObject>,
): Partial<MonoObject> {
  return {
    type: obj.type,
    font_family: obj.font_family,
    font_size_mm: obj.font_size_mm,
    bold: obj.bold,
    italic: obj.italic,
    underline: obj.underline,
    double_underline: obj.double_underline,
    align: obj.align,
    valign: obj.valign,
    baseline: obj.baseline,
    vertical: obj.vertical,
    line_height: obj.line_height,
    letter_spacing_mm: obj.letter_spacing_mm,
    text_scale_x: obj.text_scale_x,
    text_scale_y: obj.text_scale_y,
    text_path: obj.text_path,
    text_box_mode: obj.text_box_mode,
    wrap_text: obj.wrap_text,
    fix_frame_size: obj.fix_frame_size,
    keep_aspect: obj.keep_aspect,
    drag_box: obj.drag_box ?? undefined,
    thousand_sep: obj.thousand_sep,
    text_effect: obj.mono_effect,
    outline_width_mm: obj.outline_width_mm,
    ...overrides,
  };
}

export interface CanvasGlyphInkBox {
  readonly left: number;
  readonly right: number;
  readonly ascent: number;
  readonly descent: number;
}

export type CanvasTextMeasureFn = MeasureCharFn & {
  measureBox(sample: string, fPx: number): { ascent: number; descent: number } | null;
  measureInkBox(sample: string, fPx: number): CanvasGlyphInkBox | null;
};

/** Creates a cached Canvas2D character & glyph-box measurer for a given font style. */
export function createCanvasTextMeasurer(monoLike: Partial<MonoObject>): {
  readonly measureChar: CanvasTextMeasureFn;
  readonly hasRealMetrics: boolean;
} {
  const ctx = getTextMeasureContext();
  const hasRealMetrics = ctx !== null;
  const measureCache = new Map<string, number>();
  const boxCache = new Map<string, { ascent: number; descent: number } | null>();
  const inkBoxCache = new Map<string, CanvasGlyphInkBox | null>();
  let lastFontPx = -1;
  if (ctx) {
    ctx.textBaseline = "alphabetic";
  }
  const ensureFont = (fPx: number): void => {
    if (ctx && fPx !== lastFontPx) {
      ctx.font = buildCanvasFont(monoLike, fPx);
      lastFontPx = fPx;
    }
  };
  const measureChar: CanvasTextMeasureFn = Object.assign(
    (ch: string, fPx: number): number => {
      const key = `${String(fPx)}:${ch}`;
      const hit = measureCache.get(key);
      if (hit !== undefined) return hit;
      let w: number;
      if (ctx) {
        ensureFont(fPx);
        const measured = ctx.measureText(ch).width;
        w =
          Number.isFinite(measured) && measured > 0
            ? measured
            : (/[\u2e80-\uffff]/.test(ch) ? 1 : 0.6) * fPx;
      } else {
        w = (/[\u2e80-\uffff]/.test(ch) ? 1 : 0.6) * fPx;
      }
      measureCache.set(key, w);
      return w;
    },
    {
      measureBox(sample: string, fPx: number): { ascent: number; descent: number } | null {
        if (!ctx) return null;
        const key = `${String(fPx)}:${sample}`;
        const hit = boxCache.get(key);
        if (hit !== undefined) return hit;
        ensureFont(fPx);
        const m = ctx.measureText(sample);
        const asc = Number(m?.actualBoundingBoxAscent);
        const desc = Number(m?.actualBoundingBoxDescent);
        const res =
          Number.isFinite(asc) && Number.isFinite(desc) ? { ascent: asc, descent: desc } : null;
        boxCache.set(key, res);
        return res;
      },
      measureInkBox(sample: string, fPx: number): CanvasGlyphInkBox | null {
        if (!ctx) return null;
        const key = `${String(fPx)}:${sample}`;
        const hit = inkBoxCache.get(key);
        if (hit !== undefined) return hit;
        ensureFont(fPx);
        const m = ctx.measureText(sample);
        const left = Number(m?.actualBoundingBoxLeft);
        const right = Number(m?.actualBoundingBoxRight);
        const asc = Number(m?.actualBoundingBoxAscent);
        const desc = Number(m?.actualBoundingBoxDescent);
        const res =
          Number.isFinite(left) &&
          Number.isFinite(right) &&
          Number.isFinite(asc) &&
          Number.isFinite(desc)
            ? { left, right, ascent: asc, descent: desc }
            : null;
        inkBoxCache.set(key, res);
        return res;
      },
    },
  );
  return { measureChar, hasRealMetrics };
}

/**
 * Computes the natural bounding box (in mm) for a text/datetime object using the exact
 * `buildCanvasFont` + `layoutText` path shared with rendering and export.
 */
export function measureUnifiedTextBoxMm(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  dpi: number,
  options: TextSizeMeasureOptions = {},
): MeasuredTextBoxResult {
  const safeDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 300;
  const scale = Math.max(72, safeDpi) / 25.4;
  const rawText = resolveSizingTextContent(obj, options);
  const effectiveText = rawText.length > 0 ? rawText : " ";
  const monoLike = buildMonoLikeTextObject(obj);
  const { measureChar, hasRealMetrics } = createCanvasTextMeasurer(monoLike);

  const boxW = Math.max(1, obj.width_mm) * scale;
  const boxH = Math.max(1, obj.height_mm) * scale;
  const layout = layoutText(measureChar, monoLike, effectiveText, boxW, boxH, scale);
  const rawW = (layout.targetBoxWidthPx ?? layout.contentWidthPx ?? boxW) / scale;
  const rawH = (layout.targetBoxHeightPx ?? layout.contentHeightPx ?? boxH) / scale;

  return {
    widthMm: round2(clampMm(Number.isFinite(rawW) ? rawW : obj.width_mm)),
    heightMm: round2(clampMm(Number.isFinite(rawH) ? rawH : obj.height_mm)),
    hasRealMetrics,
  };
}

/**
 * Computes anchored `(x_mm, y_mm, width_mm, height_mm)` when resizing an object so the visual
 * anchor point determined by `align` and `valign` stays stationary even under rotation.
 */
export function computeAnchoredTextBoxRect(
  obj: Pick<
    M.UnifiedTextObject | M.UnifiedDateTimeObject,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "rotation_deg" | "align" | "valign"
  >,
  nextWidthMm: number,
  nextHeightMm: number,
): AnchoredBoxRect {
  const wOld = obj.width_mm;
  const hOld = obj.height_mm;
  const wNew = round2(clampMm(nextWidthMm));
  const hNew = round2(clampMm(nextHeightMm));

  const ax = obj.align === "right" ? 0.5 : obj.align === "center" ? 0 : -0.5;
  const ay = obj.valign === "bottom" ? 0.5 : obj.valign === "middle" ? 0 : -0.5;

  const dw = ax * (wOld - wNew);
  const dh = ay * (hOld - hNew);
  const rad = ((obj.rotation_deg || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);

  const cxOld = obj.x_mm + wOld / 2;
  const cyOld = obj.y_mm + hOld / 2;
  const cxNew = cxOld + dw * cos - dh * sin;
  const cyNew = cyOld + dw * sin + dh * cos;

  return {
    x_mm: round3(cxNew - wNew / 2),
    y_mm: round3(cyNew - hNew / 2),
    width_mm: wNew,
    height_mm: hNew,
  };
}

/**
 * Re-measures and updates a static, non-auto-fit auto-sized text object's design box in place
 * while preserving its alignment anchor (used only for explicit user creation/edits, never for
 * record-dependent rendering or document loading).
 */
export function syncAutoTextObjectInDraft(
  obj: M.UnifiedObject,
  dpi: number,
  options: SyncAutoTextOptions = {},
): boolean {
  if (obj.type !== "text" && obj.type !== "datetime") return false;
  if (isAutoFitActive(obj) || hasDynamicTextContent(obj)) return false;
  const axes = getAutoSizedTextAxes(obj);
  const updateW = axes.width && !options.skipWidth;
  const updateH = axes.height && !options.skipHeight;
  if (!updateW && !updateH) return false;

  if (options.requireRealMetrics && !hasRealCanvasMeasureMetrics()) {
    return false;
  }

  // Always measure in pure design state (no per-record row/sequence/clock context).
  const measured = measureUnifiedTextBoxMm(obj, dpi);
  if (options.requireRealMetrics && !measured.hasRealMetrics) {
    return false;
  }

  const nextW = updateW ? measured.widthMm : obj.width_mm;
  const nextH = updateH ? measured.heightMm : obj.height_mm;
  if (
    Math.abs(nextW - obj.width_mm) < SIZE_EPSILON_MM &&
    Math.abs(nextH - obj.height_mm) < SIZE_EPSILON_MM
  ) {
    return false;
  }

  const rect = computeAnchoredTextBoxRect(obj, nextW, nextH);
  obj.x_mm = rect.x_mm;
  obj.y_mm = rect.y_mm;
  obj.width_mm = rect.width_mm;
  obj.height_mm = rect.height_mm;
  return true;
}

/** Determines whether an object patch should trigger auto-text re-sizing and which axes to skip. */
export function shouldSyncAutoTextOnPatch(
  obj: M.UnifiedObject,
  patch: Record<string, unknown>,
): { readonly shouldSync: boolean; readonly skipWidth: boolean; readonly skipHeight: boolean } {
  if (obj.type !== "text" && obj.type !== "datetime") {
    return { shouldSync: false, skipWidth: false, skipHeight: false };
  }
  const hasExplicitW = Object.hasOwn(patch, "width_mm") && patch.width_mm !== undefined;
  const hasExplicitH = Object.hasOwn(patch, "height_mm") && patch.height_mm !== undefined;

  let touchedMetrics = false;
  for (const [k, v] of Object.entries(patch)) {
    if (v !== undefined && TEXT_METRICS_AFFECTING_KEYS.has(k)) {
      touchedMetrics = true;
      break;
    }
  }

  const axes = getAutoSizedTextAxes(obj);
  // Resizing the fixed cross-axis of `long_text` (width) or `auto_length` (height) reflows the auto axis.
  const crossAxisReflow =
    (hasExplicitW && !axes.width && axes.height) || (hasExplicitH && axes.width && !axes.height);

  return {
    shouldSync: touchedMetrics || crossAxisReflow,
    skipWidth: hasExplicitW,
    skipHeight: hasExplicitH,
  };
}

export interface TextMetricSnapshot {
  readonly width_mm: number;
  readonly height_mm: number;
  readonly values: Record<string, string>;
}

export function snapshotTextMetricValues(obj: M.UnifiedObject): TextMetricSnapshot | null {
  if (obj.type !== "text" && obj.type !== "datetime") return null;
  const rec = obj as unknown as Record<string, unknown>;
  const values: Record<string, string> = {};
  for (const key of TEXT_METRICS_AFFECTING_KEYS) {
    if (key in rec) {
      values[key] = JSON.stringify(rec[key] ?? null);
    }
  }
  return { width_mm: obj.width_mm, height_mm: obj.height_mm, values };
}

export function resolveCallbackAutoTextSync(
  obj: M.UnifiedObject,
  before: TextMetricSnapshot | null,
): { readonly shouldSync: boolean; readonly skipWidth: boolean; readonly skipHeight: boolean } {
  if (!before || (obj.type !== "text" && obj.type !== "datetime")) {
    return { shouldSync: false, skipWidth: false, skipHeight: false };
  }
  const rec = obj as unknown as Record<string, unknown>;
  let touchedMetrics = false;
  for (const key of TEXT_METRICS_AFFECTING_KEYS) {
    if (key in rec && JSON.stringify(rec[key] ?? null) !== before.values[key]) {
      touchedMetrics = true;
      break;
    }
  }
  const widthChanged = Math.abs(obj.width_mm - before.width_mm) >= 1e-6;
  const heightChanged = Math.abs(obj.height_mm - before.height_mm) >= 1e-6;
  const axes = getAutoSizedTextAxes(obj);
  const crossAxisReflow =
    (widthChanged && !axes.width && axes.height) || (heightChanged && axes.width && !axes.height);

  return {
    shouldSync: touchedMetrics || crossAxisReflow,
    skipWidth: widthChanged,
    skipHeight: heightChanged,
  };
}

/**
 * Computes the effective display box (in mm) for rendering an expandable text/datetime node
 * when live data-merge / sequence / datetime substitution changes the displayed string.
 */
export function computeEffectiveTextDisplayBoxMm(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  resolvedText: string,
  dpi: number,
  options: { readonly allowSameContent?: boolean } = {},
): AnchoredBoxRect | null {
  const axes = getAutoSizedTextAxes(obj);
  if (!axes.width && !axes.height) return null;
  if (
    !options.allowSameContent &&
    obj.type === "text" &&
    resolvedText === obj.content &&
    !PLACEHOLDER_RE.test(obj.content)
  ) {
    return null;
  }

  const measured = measureUnifiedTextBoxMm(obj, dpi, { contentOverride: resolvedText });
  const nextW = axes.width ? measured.widthMm : obj.width_mm;
  const nextH = axes.height ? measured.heightMm : obj.height_mm;
  if (
    Math.abs(nextW - obj.width_mm) < SIZE_EPSILON_MM &&
    Math.abs(nextH - obj.height_mm) < SIZE_EPSILON_MM
  ) {
    return null;
  }
  return computeAnchoredTextBoxRect(obj, nextW, nextH);
}

const fontRevisionListeners = new Set<() => void>();
let fontLoadRevision = 0;
let globalFontListenersAttached = false;
let attachedFontFaceSet: FontFaceSet | null = null;

function notifyFontLoadSync(): void {
  fontLoadRevision += 1;
  for (const listener of fontRevisionListeners) {
    try {
      listener();
    } catch {
      // Ignore individual subscriber errors.
    }
  }
}

export function getFontLoadRevision(): number {
  return fontLoadRevision;
}

export function subscribeFontLoadRevision(listener: () => void): () => void {
  fontRevisionListeners.add(listener);
  ensureGlobalFontListeners();
  return () => {
    fontRevisionListeners.delete(listener);
  };
}

function ensureGlobalFontListeners(): void {
  if (!globalFontListenersAttached && typeof globalThis.addEventListener === "function") {
    globalFontListenersAttached = true;
    globalThis.addEventListener(LP_FONTS_CHANGED_EVENT, notifyFontLoadSync);
  }
  const fontSet = globalThis.document?.fonts ?? null;
  if (fontSet && fontSet !== attachedFontFaceSet) {
    attachedFontFaceSet = fontSet;
    if (typeof fontSet.addEventListener === "function") {
      fontSet.addEventListener("loadingdone", notifyFontLoadSync);
    }
    if (fontSet.ready && typeof fontSet.ready.then === "function") {
      void fontSet.ready.then(notifyFontLoadSync, () => undefined);
    }
  }
}

/**
 * Ensures global font-load listeners are mounted so views re-evaluate effective layouts on font
 * load without mutating persisted documents, history, or dirty state (Principle 1).
 */
export function registerStoreForFontLoadSync(_store?: unknown): void {
  ensureGlobalFontListeners();
}
