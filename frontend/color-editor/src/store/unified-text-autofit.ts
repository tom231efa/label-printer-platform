import * as M from "../model/index.ts";
import { layoutText, MAX_FONT_MM, MIN_SHRINK_FONT_MM } from "../shared-mono/editor-text-layout.ts";
import { editorPage, type PrintCapabilities, type PrintModeProfile } from "../shared-mono/index.ts";
import {
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedEdgeInsetsMm,
} from "./unified-media-printable.ts";
import {
  computeTextOccupiedExtentsFromLayout,
  type TextOccupiedExtentsMm,
} from "./unified-text-effects-bounds.ts";
import {
  buildMonoLikeTextObject,
  createCanvasTextMeasurer,
  resolveSizingTextContent,
  TEXT_METRICS_AFFECTING_KEYS,
  type TextSizeMeasureOptions,
} from "./unified-text-sizing.ts";

const MIN_AUTOFIT_BOX_MM = 0.2;
const MAX_AUTOFIT_BOX_MM = 1000;
const FIT_EPS_MM = 1e-6;
const FONT_STEP_MM = 0.001;
const BINARY_SEARCH_ITERATIONS = 28;

const AUTO_FIT_EXTRA_AFFECTING_KEYS: ReadonlySet<string> = new Set([
  "auto_fit",
  "auto_fit_anchor",
  "x_mm",
  "y_mm",
  "rotation_deg",
  "flip_x",
  "flip_y",
  "align",
  "valign",
  "baseline",
  "strike",
  "double_strike",
  "background_fill",
  "invert_text",
  "mono_shadow",
  "mono_shadow_x_mm",
  "mono_shadow_y_mm",
  "color_deco",
]);

export type AutoFitCanvasSpec = Pick<
  M.UnifiedCanvasSpec,
  "width_mm" | "height_mm" | "margins_mm" | "length_mode" | "orientation" | "dpi"
>;

export interface AutoFitTextOptions extends TextSizeMeasureOptions {
  readonly requireRealMetrics?: boolean;
  /** Effective printable safe-area insets from `resolveUnifiedSafeAreaBoxMm().guide`. */
  readonly safeAreaMarginsMm?: UnifiedEdgeInsetsMm | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly printablePins?: number;
  readonly colorMode?: M.UnifiedColorMode;
}

export interface AutoFitTextLayoutResult {
  readonly font_size_mm: number;
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly text_box_mode: "free_size";
  readonly fix_frame_size: false;
  readonly wrap_text: false;
  readonly filledX: boolean;
  readonly filledY: boolean;
  readonly hasRealMetrics: boolean;
  readonly occupiedExtents: TextOccupiedExtentsMm;
}

interface MeasuredCandidate {
  readonly rawW: number;
  readonly rawH: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly extLeft: number;
  readonly extRight: number;
  readonly extTop: number;
  readonly extBottom: number;
  readonly rotW: number;
  readonly rotH: number;
  readonly rawRotW: number;
  readonly rawRotH: number;
}

const clampBoxMm = (v: number): number =>
  Math.max(MIN_AUTOFIT_BOX_MM, Math.min(MAX_AUTOFIT_BOX_MM, v));
const clampNum = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round2 = (v: number): number => Math.round(v * 100) / 100;
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

/**
 * Strips `max_text_width_mm` and `variable_length` from `drag_box` while auto-fit is active,
 * preserving `max_font_size_mm` and `max_char_spacing_mm`. Returns `undefined` when unchanged.
 */
export function sanitizeAutoFitDragBox(
  dragBox: M.UnifiedTextDragBoxSpec | null | undefined,
): M.UnifiedTextDragBoxSpec | null | undefined {
  if (!dragBox) return undefined;
  if (dragBox.max_text_width_mm === undefined && !dragBox.variable_length) return undefined;
  const { max_text_width_mm: _dropW, variable_length: _dropV, ...rest } = dragBox;
  return Object.keys(rest).length > 0 ? rest : null;
}

function resolveMaxFontMm(obj: M.UnifiedTextObject | M.UnifiedDateTimeObject): number {
  const dragMax = obj.drag_box?.max_font_size_mm;
  if (typeof dragMax === "number" && Number.isFinite(dragMax) && dragMax > 0) {
    return clampNum(dragMax, MIN_SHRINK_FONT_MM, MAX_FONT_MM);
  }
  return MAX_FONT_MM;
}

/**
 * Resolves the stable user-intended center anchor for an auto-fit text/datetime object.
 * Falls back to the object's stored geometric center when `auto_fit_anchor` is absent.
 */
export function resolveAutoFitAnchorMm(
  obj: Pick<
    M.UnifiedTextObject | M.UnifiedDateTimeObject,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "auto_fit_anchor"
  >,
): M.UnifiedAutoFitAnchor {
  const anchor = obj.auto_fit_anchor;
  if (anchor && Number.isFinite(anchor.x_mm) && Number.isFinite(anchor.y_mm)) {
    return { x_mm: anchor.x_mm, y_mm: anchor.y_mm };
  }
  return {
    x_mm: round3(obj.x_mm + obj.width_mm / 2),
    y_mm: round3(obj.y_mm + obj.height_mm / 2),
  };
}

/**
 * Ensures an active auto-fit object has an explicit `auto_fit_anchor`. Never overwrites an
 * existing anchor so dynamic content changes cannot drift the user's placement.
 */
export function ensureAutoFitAnchorInDraft(obj: M.UnifiedObject): boolean {
  if (!M.isAutoFitActive(obj)) return false;
  const anchor = obj.auto_fit_anchor;
  if (anchor && Number.isFinite(anchor.x_mm) && Number.isFinite(anchor.y_mm)) return false;
  obj.auto_fit_anchor = {
    x_mm: round3(obj.x_mm + obj.width_mm / 2),
    y_mm: round3(obj.y_mm + obj.height_mm / 2),
  };
  return true;
}

/** Shifts an active auto-fit object's stored anchor by `(dx, dy)` when moved as part of a layout shift. */
export function shiftAutoFitAnchorInDraft(obj: M.UnifiedObject, dx: number, dy: number): void {
  if (!M.isAutoFitActive(obj)) return;
  if (Math.abs(dx) < 1e-6 && Math.abs(dy) < 1e-6) return;
  const cur = resolveAutoFitAnchorMm(obj);
  obj.auto_fit_anchor = {
    x_mm: round3(cur.x_mm + dx),
    y_mm: round3(cur.y_mm + dy),
  };
}

/**
 * Updates `target.auto_fit_anchor` from a user drag or explicit coordinate edit while leaving
 * any currently filled axis anchored at its prior user intent.
 */
export function updateAutoFitAnchorFromMoveInDraft(
  target: M.UnifiedObject,
  before: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  patch: Record<string, unknown>,
  canvas: AutoFitCanvasSpec,
  options: AutoFitTextOptions = {},
): void {
  if (!M.isAutoFitActive(target)) return;
  if (Object.hasOwn(patch, "auto_fit_anchor") && patch.auto_fit_anchor !== undefined) {
    ensureAutoFitAnchorInDraft(target);
    return;
  }
  const hasX =
    Object.hasOwn(patch, "x_mm") && typeof patch.x_mm === "number" && Number.isFinite(patch.x_mm);
  const hasY =
    Object.hasOwn(patch, "y_mm") && typeof patch.y_mm === "number" && Number.isFinite(patch.y_mm);
  if (!hasX && !hasY) {
    ensureAutoFitAnchorInDraft(target);
    return;
  }

  const prevAnchor = resolveAutoFitAnchorMm(before);
  const prevFitted = computeAutoFitTextLayout(before, canvas, options);
  const prevEffCx = prevFitted ? prevFitted.x_mm + prevFitted.width_mm / 2 : prevAnchor.x_mm;
  const prevEffCy = prevFitted ? prevFitted.y_mm + prevFitted.height_mm / 2 : prevAnchor.y_mm;
  const dx = hasX ? (patch.x_mm as number) - before.x_mm : 0;
  const dy = hasY ? (patch.y_mm as number) - before.y_mm : 0;

  const candX = hasX && !prevFitted?.filledX ? prevEffCx + dx : prevAnchor.x_mm;
  const candY = hasY && !prevFitted?.filledY ? prevEffCy + dy : prevAnchor.y_mm;
  target.auto_fit_anchor = { x_mm: round3(candX), y_mm: round3(candY) };

  const nextFitted = computeAutoFitTextLayout(target, canvas, options);
  if (nextFitted) {
    target.auto_fit_anchor = {
      x_mm:
        hasX && !prevFitted?.filledX
          ? round3(nextFitted.x_mm + nextFitted.width_mm / 2)
          : prevAnchor.x_mm,
      y_mm:
        hasY && !prevFitted?.filledY
          ? round3(nextFitted.y_mm + nextFitted.height_mm / 2)
          : prevAnchor.y_mm,
    };
  }
  if (target.type === "text" || target.type === "datetime") {
    target.x_mm = round3(target.auto_fit_anchor.x_mm - target.width_mm / 2);
    target.y_mm = round3(target.auto_fit_anchor.y_mm - target.height_mm / 2);
  }
}

/**
 * Bakes the currently resolved auto-fit font size and box into `target` for any fields not
 * explicitly overridden by `patch`, then clears `auto_fit_anchor` on manual takeover / disable.
 */
export function bakeAutoFitBeforeDisableInDraft(
  target: M.UnifiedObject,
  before: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  patch: Record<string, unknown>,
  canvas: AutoFitCanvasSpec,
  options: AutoFitTextOptions = {},
): void {
  if (target.type !== "text" && target.type !== "datetime") return;
  const prevFitted = computeAutoFitTextLayout(before, canvas, options);
  if (prevFitted) {
    if (!Object.hasOwn(patch, "font_size_mm") || patch.font_size_mm === undefined) {
      target.font_size_mm = prevFitted.font_size_mm;
    }
    if (!Object.hasOwn(patch, "x_mm") || patch.x_mm === undefined) {
      target.x_mm = prevFitted.x_mm;
    }
    if (!Object.hasOwn(patch, "y_mm") || patch.y_mm === undefined) {
      target.y_mm = prevFitted.y_mm;
    }
    if (!Object.hasOwn(patch, "width_mm") || patch.width_mm === undefined) {
      target.width_mm = prevFitted.width_mm;
    }
    if (!Object.hasOwn(patch, "height_mm") || patch.height_mm === undefined) {
      target.height_mm = prevFitted.height_mm;
    }
  }
  delete target.auto_fit_anchor;
}

/**
 * Solves proportional font scaling and placement for an eligible text/datetime object so its
 * rotated occupied box fills either X or Y of the label printable area (choosing the smaller
 * multiplier so the other axis never overflows).
 */
export function computeAutoFitTextLayout(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  canvas: AutoFitCanvasSpec,
  options: AutoFitTextOptions = {},
): AutoFitTextLayoutResult | null {
  if (!M.isAutoFitEligibleTextObject(obj)) return null;

  const safeDpi = Number.isFinite(canvas.dpi) && canvas.dpi > 0 ? canvas.dpi : 300;
  const scale = Math.max(72, safeDpi) / 25.4;

  const effectiveMargins = options.safeAreaMarginsMm ?? canvas.margins_mm;
  const safeLeft = Math.max(0, Number(effectiveMargins?.left) || 0);
  const safeTop = Math.max(0, Number(effectiveMargins?.top) || 0);
  const safeRight = Math.max(
    safeLeft + MIN_AUTOFIT_BOX_MM,
    canvas.width_mm - (Number(effectiveMargins?.right) || 0),
  );
  const safeBottom = Math.max(
    safeTop + MIN_AUTOFIT_BOX_MM,
    canvas.height_mm - (Number(effectiveMargins?.bottom) || 0),
  );
  const safeWidth = safeRight - safeLeft;
  const safeHeight = safeBottom - safeTop;

  const effectiveColorMode: M.UnifiedColorMode =
    options.colorMode ??
    (obj.color_deco && obj.color_deco.style !== "none" ? "full_color" : "monochrome");

  const devSpec =
    options.capabilities || options.profile
      ? editorPage.deviceMarginSpec(options.capabilities ?? null, options.profile ?? null)
      : null;
  const isAutoLength =
    canvas.length_mode === "auto" &&
    !devSpec?.fixedLength &&
    !(effectiveColorMode === "monochrome" && devSpec?.upright);
  const portrait = canvas.orientation === "portrait";
  const constrainedX = !(isAutoLength && !portrait);
  const constrainedY = !(isAutoLength && portrait);

  const rawText = resolveSizingTextContent(obj, options);
  const effectiveText = rawText.length > 0 ? rawText : " ";

  const cleanedDrag = sanitizeAutoFitDragBox(obj.drag_box);
  const effectiveDrag = cleanedDrag !== undefined ? cleanedDrag : (obj.drag_box ?? null);

  const monoLikeBase = buildMonoLikeTextObject(obj, {
    text_box_mode: "free_size",
    wrap_text: false,
    fix_frame_size: false,
    drag_box: effectiveDrag ?? undefined,
  });

  const { measureChar, hasRealMetrics } = createCanvasTextMeasurer(monoLikeBase);
  if (options.requireRealMetrics && !hasRealMetrics) return null;

  const probeBoxPx = 1;
  const measureAtFont = (fontSizeMm: number): MeasuredCandidate => {
    const layout = layoutText(
      measureChar,
      { ...monoLikeBase, font_size_mm: fontSizeMm },
      effectiveText,
      probeBoxPx,
      probeBoxPx,
      scale,
    );
    const rawW =
      typeof layout.targetBoxWidthPx === "number" && Number.isFinite(layout.targetBoxWidthPx)
        ? layout.targetBoxWidthPx / scale
        : typeof layout.contentWidthPx === "number" && Number.isFinite(layout.contentWidthPx)
          ? layout.contentWidthPx / scale
          : obj.width_mm;
    const rawH =
      typeof layout.targetBoxHeightPx === "number" && Number.isFinite(layout.targetBoxHeightPx)
        ? layout.targetBoxHeightPx / scale
        : typeof layout.contentHeightPx === "number" && Number.isFinite(layout.contentHeightPx)
          ? layout.contentHeightPx / scale
          : obj.height_mm;
    const widthMm = round2(clampBoxMm(rawW));
    const heightMm = round2(clampBoxMm(rawH));
    const occRounded = computeTextOccupiedExtentsFromLayout(
      obj,
      layout,
      measureChar,
      widthMm,
      heightMm,
      scale,
      effectiveColorMode,
    );
    const occRaw = computeTextOccupiedExtentsFromLayout(
      obj,
      layout,
      measureChar,
      rawW,
      rawH,
      scale,
      effectiveColorMode,
    );
    const extLeft = Math.max(occRounded.extLeft, occRaw.extLeft);
    const extRight = Math.max(occRounded.extRight, occRaw.extRight);
    const extTop = Math.max(occRounded.extTop, occRaw.extTop);
    const extBottom = Math.max(occRounded.extBottom, occRaw.extBottom);
    return {
      rawW,
      rawH,
      widthMm,
      heightMm,
      extLeft,
      extRight,
      extTop,
      extBottom,
      rotW: extLeft + extRight,
      rotH: extTop + extBottom,
      rawRotW: occRaw.widthMm,
      rawRotH: occRaw.heightMm,
    };
  };

  const fitsX = (m: MeasuredCandidate): boolean =>
    !constrainedX || (m.rotW <= safeWidth + FIT_EPS_MM && m.rawRotW <= safeWidth + FIT_EPS_MM);
  const fitsY = (m: MeasuredCandidate): boolean =>
    !constrainedY || (m.rotH <= safeHeight + FIT_EPS_MM && m.rawRotH <= safeHeight + FIT_EPS_MM);
  const fits = (m: MeasuredCandidate): boolean => fitsX(m) && fitsY(m);

  const minFontMm = MIN_SHRINK_FONT_MM;
  const maxFontMm = resolveMaxFontMm(obj);

  const minM = measureAtFont(minFontMm);
  let finalFontMm = minFontMm;
  let finalM = minM;
  let clampedAtMin = false;
  let clampedAtMax = false;

  if (!fits(minM)) {
    clampedAtMin = true;
  } else {
    const maxM = measureAtFont(maxFontMm);
    if (fits(maxM)) {
      finalFontMm = round3(maxFontMm);
      finalM = measureAtFont(finalFontMm);
      clampedAtMax = true;
    } else {
      let lo = minFontMm;
      let hi = maxFontMm;
      for (let i = 0; i < BINARY_SEARCH_ITERATIONS; i += 1) {
        const mid = (lo + hi) / 2;
        if (fits(measureAtFont(mid))) {
          lo = mid;
        } else {
          hi = mid;
        }
      }
      finalFontMm = clampNum(Math.floor(lo * 1000 + 1e-9) / 1000, minFontMm, maxFontMm);
      finalM = measureAtFont(finalFontMm);

      const steppedUp = round3(finalFontMm + FONT_STEP_MM);
      if (steppedUp <= maxFontMm) {
        const upM = measureAtFont(steppedUp);
        if (fits(upM)) {
          finalFontMm = steppedUp;
          finalM = upM;
        }
      }

      let guard = 0;
      while (!fits(finalM) && finalFontMm > minFontMm && guard < 20) {
        finalFontMm = Math.max(minFontMm, round3(finalFontMm - FONT_STEP_MM));
        finalM = measureAtFont(finalFontMm);
        guard += 1;
      }
    }
  }

  let filledX = false;
  let filledY = false;
  if (clampedAtMin) {
    filledX = constrainedX && !fitsX(finalM);
    filledY = constrainedY && !fitsY(finalM);
  } else if (clampedAtMax) {
    filledX = constrainedX && finalM.rotW >= safeWidth - 0.05;
    filledY = constrainedY && finalM.rotH >= safeHeight - 0.05;
  } else {
    const probeFont = Math.min(maxFontMm + FONT_STEP_MM, round3(finalFontMm + FONT_STEP_MM));
    const nextM = measureAtFont(probeFont);
    filledX = constrainedX && !fitsX(nextM);
    filledY = constrainedY && !fitsY(nextM);
    if (!filledX && !filledY) {
      const gapX = constrainedX ? (safeWidth - finalM.rotW) / safeWidth : Number.POSITIVE_INFINITY;
      const gapY = constrainedY
        ? (safeHeight - finalM.rotH) / safeHeight
        : Number.POSITIVE_INFINITY;
      if (Math.abs(gapX - gapY) <= 0.01) {
        filledX = constrainedX;
        filledY = constrainedY;
      } else if (gapX < gapY) {
        filledX = constrainedX;
      } else {
        filledY = constrainedY;
      }
    }
  }

  const anchor = resolveAutoFitAnchorMm(obj);
  const origCx = anchor.x_mm;
  const origCy = anchor.y_mm;
  const { extLeft, extRight, extTop, extBottom } = finalM;

  let nextCx: number;
  if (constrainedX) {
    nextCx =
      filledX || finalM.rotW >= safeWidth - FIT_EPS_MM
        ? safeLeft + safeWidth / 2 + (extLeft - extRight) / 2
        : clampNum(origCx, safeLeft + extLeft, safeRight - extRight);
  } else {
    nextCx = Math.max(origCx, safeLeft + extLeft);
  }

  let nextCy: number;
  if (constrainedY) {
    nextCy =
      filledY || finalM.rotH >= safeHeight - FIT_EPS_MM
        ? safeTop + safeHeight / 2 + (extTop - extBottom) / 2
        : clampNum(origCy, safeTop + extTop, safeBottom - extBottom);
  } else {
    nextCy = Math.max(origCy, safeTop + extTop);
  }

  return {
    font_size_mm: finalFontMm,
    x_mm: round3(nextCx - finalM.widthMm / 2),
    y_mm: round3(nextCy - finalM.heightMm / 2),
    width_mm: finalM.widthMm,
    height_mm: finalM.heightMm,
    text_box_mode: "free_size",
    fix_frame_size: false,
    wrap_text: false,
    filledX,
    filledY,
    hasRealMetrics,
    occupiedExtents: {
      extLeft,
      extRight,
      extTop,
      extBottom,
      widthMm: finalM.rotW,
      heightMm: finalM.rotH,
    },
  };
}

/**
 * Normalizes design-only fields for an active auto-fit text/datetime object in place without
 * writing any computed font size, box size, or effective coordinates back to the document.
 * Returns `true` when any design field (`auto_fit_anchor`, `text_box_mode`, `fix_frame_size`,
 * `wrap_text`, or `drag_box`) changed.
 */
export function normalizeAutoFitDesignInDraft(obj: M.UnifiedObject): boolean {
  if (!M.isAutoFitActive(obj)) return false;
  let changed = ensureAutoFitAnchorInDraft(obj);
  if (obj.text_box_mode !== "free_size") {
    obj.text_box_mode = "free_size";
    changed = true;
  }
  if (obj.fix_frame_size !== false) {
    obj.fix_frame_size = false;
    changed = true;
  }
  if (obj.wrap_text !== false) {
    obj.wrap_text = false;
    changed = true;
  }
  const cleanedDrag = sanitizeAutoFitDragBox(obj.drag_box);
  if (cleanedDrag !== undefined) {
    obj.drag_box = cleanedDrag;
    changed = true;
  }
  return changed;
}

/** Normalizes design-only auto-fit fields for every active auto-fit object in `doc`. */
export function normalizeDocumentAutoFitDesignsInDraft(doc: M.UnifiedDocument): boolean {
  let changed = false;
  for (const obj of doc.objects) {
    if (normalizeAutoFitDesignInDraft(obj)) {
      changed = true;
    }
  }
  return changed;
}

/**
 * Returns an object resolved with its current auto-fit font size, box, and position for rendering,
 * bounds checking, or per-record batch export. Returns `obj` unchanged when auto-fit is inactive.
 */
export function resolveEffectiveAutoFitTextObject<T extends M.UnifiedObject>(
  obj: T,
  canvas: AutoFitCanvasSpec,
  options: AutoFitTextOptions = {},
): T {
  if (!M.isAutoFitActive(obj)) return obj;
  const fitted = computeAutoFitTextLayout(obj, canvas, options);
  if (!fitted) return obj;
  const cleanedDrag = sanitizeAutoFitDragBox(obj.drag_box);
  return {
    ...obj,
    font_size_mm: fitted.font_size_mm,
    x_mm: fitted.x_mm,
    y_mm: fitted.y_mm,
    width_mm: fitted.width_mm,
    height_mm: fitted.height_mm,
    text_box_mode: fitted.text_box_mode,
    fix_frame_size: fitted.fix_frame_size,
    wrap_text: fitted.wrap_text,
    ...(cleanedDrag !== undefined ? { drag_box: cleanedDrag } : {}),
  } as T;
}

/**
 * Collects unlocked auto-fit-eligible object IDs from a selection (including group members)
 * and resolves the next toggle value (`false` only when every unlocked eligible target is already ON).
 */
export function resolveAutoFitToggleTarget(
  doc: M.UnifiedDocument,
  selectedIds: readonly string[],
  selectedGroupIds: readonly string[] = [],
): { readonly targetIds: readonly string[]; readonly nextEnabled: boolean } {
  const idSet = new Set(selectedIds);
  for (const gid of selectedGroupIds) {
    for (const m of M.getGroupObjects(doc, gid)) {
      idSet.add(m.id);
    }
  }
  const unlockedTargets = doc.objects
    .filter(M.isAutoFitEligibleTextObject)
    .filter((o) => idSet.has(o.id) && !M.isEffectivelyLocked(doc, o));
  return {
    targetIds: unlockedTargets.map((o) => o.id),
    nextEnabled: !unlockedTargets.every((o) => o.auto_fit === true),
  };
}

/**
 * Returns a document copy whose active auto-fit objects are resolved for the given data/record
 * context. Returns `doc` unchanged when no object has auto-fit active.
 */
export function resolveAutoFitObjectsInDocument(
  doc: M.UnifiedDocument,
  options: AutoFitTextOptions = {},
): M.UnifiedDocument {
  if (!doc.objects.some((o) => M.isAutoFitActive(o))) return doc;
  const safeAreaMarginsMm =
    options.safeAreaMarginsMm ??
    resolveUnifiedSafeAreaBoxMm(doc, options.capabilities, options.profile, {
      printablePins: options.printablePins,
    }).guide;
  const resolvedOpts: AutoFitTextOptions = {
    colorMode: doc.color_mode,
    ...options,
    safeAreaMarginsMm,
  };
  return {
    ...doc,
    objects: doc.objects.map((o) => resolveEffectiveAutoFitTextObject(o, doc.canvas, resolvedOpts)),
  };
}

/**
 * True when a patch represents manual takeover of size, font size, or incompatible box/path mode
 * on an object that previously had auto-fit active.
 */
export function shouldDisableAutoFitOnPatch(
  wasAutoFit: boolean,
  patch: Record<string, unknown>,
): boolean {
  if (!wasAutoFit) return false;
  if (patch.auto_fit === true || patch.auto_fit === false) return false;
  if (Object.hasOwn(patch, "font_size_mm") && patch.font_size_mm !== undefined) return true;
  if (Object.hasOwn(patch, "width_mm") && patch.width_mm !== undefined) return true;
  if (Object.hasOwn(patch, "height_mm") && patch.height_mm !== undefined) return true;
  if (patch.text_path === "arc") return true;
  if (patch.fix_frame_size === true) return true;
  if (patch.wrap_text === true) return true;
  if (patch.text_box_mode !== undefined && patch.text_box_mode !== "free_size") return true;
  return false;
}

/** True when a patch touches any field that can alter an active auto-fit text object's layout. */
export function shouldSyncAutoFitOnPatch(
  obj: M.UnifiedObject,
  patch: Record<string, unknown>,
): boolean {
  if (!M.isAutoFitActive(obj)) return false;
  for (const [k, v] of Object.entries(patch)) {
    if (
      v !== undefined &&
      (TEXT_METRICS_AFFECTING_KEYS.has(k) || AUTO_FIT_EXTRA_AFFECTING_KEYS.has(k))
    ) {
      return true;
    }
  }
  return false;
}

export interface AutoFitCallbackSnapshot {
  readonly wasAutoFit: boolean;
  readonly font_size_mm: number;
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly rotation_deg: number;
  readonly values: Record<string, string>;
}

export function snapshotAutoFitState(obj: M.UnifiedObject): AutoFitCallbackSnapshot | null {
  if (obj.type !== "text" && obj.type !== "datetime") return null;
  const rec = obj as unknown as Record<string, unknown>;
  const values: Record<string, string> = {};
  for (const key of TEXT_METRICS_AFFECTING_KEYS) {
    if (key in rec) values[key] = JSON.stringify(rec[key] ?? null);
  }
  for (const key of AUTO_FIT_EXTRA_AFFECTING_KEYS) {
    if (key in rec) values[key] = JSON.stringify(rec[key] ?? null);
  }
  return {
    wasAutoFit: M.isAutoFitActive(obj),
    font_size_mm: obj.font_size_mm,
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation_deg: obj.rotation_deg,
    values,
  };
}

export function resolveCallbackAutoFitAction(
  obj: M.UnifiedObject,
  before: AutoFitCallbackSnapshot | null,
): "disable" | "sync" | "none" {
  if (!before || (obj.type !== "text" && obj.type !== "datetime")) return "none";
  if (!before.wasAutoFit) {
    return M.isAutoFitActive(obj) ? "sync" : "none";
  }
  if (obj.auto_fit === false) return "none";
  if (!M.isAutoFitEligibleTextObject(obj)) return "disable";

  if (
    Math.abs(obj.font_size_mm - before.font_size_mm) >= 1e-6 ||
    Math.abs(obj.width_mm - before.width_mm) >= 1e-6 ||
    Math.abs(obj.height_mm - before.height_mm) >= 1e-6 ||
    obj.fix_frame_size ||
    obj.wrap_text ||
    obj.text_box_mode !== "free_size"
  ) {
    return "disable";
  }

  if (
    Math.abs(obj.x_mm - before.x_mm) >= 1e-6 ||
    Math.abs(obj.y_mm - before.y_mm) >= 1e-6 ||
    Math.abs(obj.rotation_deg - before.rotation_deg) >= 1e-6
  ) {
    return "sync";
  }

  const rec = obj as unknown as Record<string, unknown>;
  for (const key of Object.keys(before.values)) {
    if (key in rec && JSON.stringify(rec[key] ?? null) !== before.values[key]) {
      return "sync";
    }
  }
  return "none";
}

/** Handles post-callback auto-fit disable/bake or anchor-preserving re-sync in `updateObject`. */
export function applyCallbackAutoFitSyncInDraft(
  target: M.UnifiedObject,
  beforeState: AutoFitCallbackSnapshot | null,
  beforeAfObj: (M.UnifiedTextObject | M.UnifiedDateTimeObject) | null,
  canvas: AutoFitCanvasSpec,
  measureOpts: AutoFitTextOptions,
): boolean {
  const afAction = resolveCallbackAutoFitAction(target, beforeState);
  if (afAction === "disable" && (target.type === "text" || target.type === "datetime")) {
    if (beforeAfObj) {
      const explicitPatch: Record<string, unknown> = {};
      for (const k of ["font_size_mm", "x_mm", "y_mm", "width_mm", "height_mm"] as const) {
        if (Math.abs(target[k] - beforeAfObj[k]) >= 1e-6) explicitPatch[k] = target[k];
      }
      bakeAutoFitBeforeDisableInDraft(target, beforeAfObj, explicitPatch, canvas, measureOpts);
    }
    target.auto_fit = false;
    return false;
  }
  if (afAction === "sync") {
    if (beforeAfObj) {
      const movePatch: Record<string, unknown> = {};
      if (Math.abs(target.x_mm - beforeAfObj.x_mm) >= 1e-6) movePatch.x_mm = target.x_mm;
      if (Math.abs(target.y_mm - beforeAfObj.y_mm) >= 1e-6) movePatch.y_mm = target.y_mm;
      updateAutoFitAnchorFromMoveInDraft(target, beforeAfObj, movePatch, canvas, measureOpts);
    }
    normalizeAutoFitDesignInDraft(target);
    return true;
  }
  return false;
}
