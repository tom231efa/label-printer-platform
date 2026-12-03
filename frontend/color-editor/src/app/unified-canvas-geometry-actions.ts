import { getSticker } from "../assets/catalog.ts";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import { t, translateUnifiedStoreError } from "../i18n/index.ts";
import {
  type BarcodeSymbologyLike,
  computeBarcodeTightBoxPatch,
  isAutoFitActive,
  isEffectivelyLocked,
  isEffectivelyVisible,
  isSquareTwoDimensionalSymbology,
  solveBarcodeFitToBox,
  type UnifiedDateTimeObject,
  type UnifiedImageObject,
  type UnifiedObject,
  type UnifiedTextObject,
} from "../model/index.ts";
import { buildCanvasFont } from "../shared-mono/editor-fonts.ts";
import { splitMargins } from "../shared-mono/editor-page.ts";
import { fitTextFontSizeForBox } from "../shared-mono/editor-text-layout.ts";
import {
  editorDatetime,
  type MonoObject,
  type PrintCapabilities as MonoPrintCapabilities,
  type PrintModeProfile,
} from "../shared-mono/index.ts";
import {
  computeRotatedBoxBoundsMm,
  getAllBarcodeBitmapMetrics,
  getAutoSizedTextAxes,
  getBarcodeBitmapMetrics,
  getTextMeasureContext,
  measureUnifiedTextBoxMm,
  projectUnifiedCanvasToMonoDoc,
  type RotatableObjectGeometry,
  resolveAutoFitAnchorMm,
  resolveEffectiveDocumentLayout,
  resolveSizingTextContent,
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedEditorStoreApi,
  type UnifiedMutationResult,
  type UnifiedObjectBatchUpdate,
} from "../store/index.ts";

export interface AutoLengthDeviceContext {
  readonly capabilities?: PrinterPrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly settingsMarginMm?: number | null;
}

export interface RotatedBoundsMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

export type AutoLengthResult =
  | { readonly ok: true; readonly lengthMm: number }
  | { readonly ok: false; readonly errorMessage: string };

/** Computes the axis-aligned bounding box (mm) of a possibly rotated object. */
export function getRotatedObjectBoundsMm(obj: RotatableObjectGeometry): RotatedBoundsMm {
  const b = computeRotatedBoxBoundsMm(obj);
  return { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
}

/**
 * Fits feed-axis length (width in landscape, height in portrait) to visible objects using
 * rotated bounding boxes, canvas/device margins, and device min/max bounds, shifting objects
 * and guide regions inside a single undoable transaction.
 */
export function applyAutoLengthToStore(
  store: UnifiedEditorStoreApi,
  deviceCtx: AutoLengthDeviceContext = {},
): AutoLengthResult {
  const doc = store.getState().document;
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const monoCaps = (deviceCtx.capabilities ?? null) as unknown as MonoPrintCapabilities | null;
  const split = splitMargins(monoDoc, monoCaps, deviceCtx.profile ?? null, {
    settingsMarginMm: deviceCtx.settingsMarginMm ?? null,
  });
  const spec = split.spec;
  if (spec.fixedLength) {
    return { ok: false, errorMessage: t("uApp.error.fixedLengthNoAutoLength") };
  }

  const visible = doc.objects.filter((o) => isEffectivelyVisible(doc, o));
  if (visible.length === 0) {
    return { ok: false, errorMessage: t("uApp.error.autoLengthNoObjects") };
  }

  const portrait = doc.canvas.orientation === "portrait";
  const textCtx = store.getState().textMeasureContext;
  const effLayout = resolveEffectiveDocumentLayout(doc, {
    capabilities: monoCaps,
    profile: deviceCtx.profile ?? null,
    settingsMarginMm: deviceCtx.settingsMarginMm ?? null,
    row: textCtx?.row ?? {},
    sequence: textCtx?.sequence ?? doc.sequence,
    index: textCtx?.index ?? 0,
    ...(textCtx?.now ? { now: textCtx.now } : {}),
    barcodeMetricsById: getAllBarcodeBitmapMetrics(),
    allowAutoLength: false,
    layoutDpi: doc.canvas.dpi,
  });
  const safeArea = effLayout.safeArea;
  const feedStart = portrait ? safeArea.guide.top : safeArea.guide.left;
  const feedEnd = portrait ? safeArea.guide.bottom : safeArea.guide.right;

  let minPos = Number.POSITIVE_INFINITY;
  let maxPos = Number.NEGATIVE_INFINITY;
  for (let i = 0; i < doc.objects.length; i += 1) {
    const obj = doc.objects[i];
    if (!obj || !isEffectivelyVisible(doc, obj)) continue;
    const b = effLayout.entries[i]?.occupiedBounds ?? getRotatedObjectBoundsMm(obj);
    minPos = Math.min(minPos, portrait ? b.top : b.left);
    maxPos = Math.max(maxPos, portrait ? b.bottom : b.right);
  }

  const shift = feedStart - minPos;
  const rawLength = Math.ceil((maxPos - minPos + feedStart + feedEnd) * 1000) / 1000;
  const upper = Math.min(1000, Number.isFinite(spec.maxFinalMm) ? spec.maxFinalMm : 1000);
  const lower = Math.max(1, Number.isFinite(spec.minFinalMm) ? spec.minFinalMm : 1);
  const nextLength = Number(Math.max(lower, rawLength).toFixed(3));
  if (nextLength < 1 || nextLength > upper) {
    return { ok: false, errorMessage: t("uApp.error.autoLengthOutOfRange") };
  }

  const state = store.getState();
  state.beginTransaction("auto-length");
  try {
    const canvasRes = store
      .getState()
      .updateCanvas(portrait ? { height_mm: nextLength } : { width_mm: nextLength });
    if (!canvasRes.ok) {
      return { ok: false, errorMessage: translateUnifiedStoreError(canvasRes.code) };
    }
    if (Math.abs(shift) > 1e-4) {
      const currentDoc = store.getState().document;
      if (currentDoc.objects.length > 0) {
        const updates: UnifiedObjectBatchUpdate[] = currentDoc.objects.map((o) => ({
          id: o.id,
          patch: portrait
            ? { y_mm: Number((o.y_mm + shift).toFixed(3)) }
            : { x_mm: Number((o.x_mm + shift).toFixed(3)) },
        }));
        const shiftRes = store.getState().updateObjects(updates, { allowLocked: true });
        if (!shiftRes.ok) {
          return { ok: false, errorMessage: translateUnifiedStoreError(shiftRes.code) };
        }
      }
      if (currentDoc.guide_regions.length > 0) {
        const shiftedRegions = currentDoc.guide_regions.map((r) => ({
          ...r,
          ...(portrait
            ? { y_mm: Number((r.y_mm + shift).toFixed(3)) }
            : { x_mm: Number((r.x_mm + shift).toFixed(3)) }),
        }));
        const regRes = store.getState().setGuideRegions(shiftedRegions);
        if (!regRes.ok) {
          return { ok: false, errorMessage: translateUnifiedStoreError(regRes.code) };
        }
      }
    }
    return { ok: true, lengthMm: nextLength };
  } finally {
    store.getState().commitTransaction();
  }
}

/** Aligns selected objects inside the printable safe area or tape feed edges (orientation-aware). */
export function alignToAreaOrTape(
  store: UnifiedEditorStoreApi,
  kind: "align-area-center" | "align-area-middle" | "align-tape-start" | "align-tape-end",
  ids: readonly string[],
  options?: {
    readonly capabilities?: MonoPrintCapabilities | null;
    readonly profile?: PrintModeProfile | null;
  },
): UnifiedMutationResult {
  const state = store.getState();
  const doc = state.document;
  const targets = doc.objects.filter((o) => ids.includes(o.id) && !isEffectivelyLocked(doc, o));
  if (targets.length === 0) return { ok: true, value: undefined };

  const textCtx = state.textMeasureContext;
  const effLayout = resolveEffectiveDocumentLayout(doc, {
    capabilities: options?.capabilities ?? state.editingMediaContext?.capabilities ?? null,
    profile: options?.profile ?? state.editingMediaContext?.profile ?? null,
    row: textCtx?.row ?? {},
    sequence: textCtx?.sequence ?? doc.sequence,
    index: textCtx?.index ?? 0,
    ...(textCtx?.now ? { now: textCtx.now } : {}),
    barcodeMetricsById: getAllBarcodeBitmapMetrics(),
    layoutDpi: doc.canvas.dpi,
  });

  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const obj of targets) {
    const b = effLayout.objectsById.get(obj.id)?.occupiedBounds ?? getRotatedObjectBoundsMm(obj);
    minX = Math.min(minX, b.left);
    minY = Math.min(minY, b.top);
    maxX = Math.max(maxX, b.right);
    maxY = Math.max(maxY, b.bottom);
  }
  const boxW = maxX - minX;
  const boxH = maxY - minY;
  const safeBox = effLayout.safeArea;
  const safe = {
    xMm: safeBox.x_mm,
    yMm: safeBox.y_mm,
    widthMm: safeBox.width_mm,
    heightMm: safeBox.height_mm,
  };
  const portrait = doc.canvas.orientation === "portrait";

  let dx = 0;
  let dy = 0;
  if (kind === "align-area-center") {
    dx = safe.xMm + (safe.widthMm - boxW) / 2 - minX;
  } else if (kind === "align-area-middle") {
    dy = safe.yMm + (safe.heightMm - boxH) / 2 - minY;
  } else if (kind === "align-tape-start") {
    if (portrait) dy = safe.yMm - minY;
    else dx = safe.xMm - minX;
  } else {
    if (portrait) dy = safe.yMm + safe.heightMm - maxY;
    else dx = safe.xMm + safe.widthMm - maxX;
  }

  const updates: UnifiedObjectBatchUpdate[] = targets.map((obj) => {
    if (isAutoFitActive(obj)) {
      const eff = effLayout.objectsById.get(obj.id)?.effectiveObject;
      const prevAnchor = resolveAutoFitAnchorMm(obj);
      const effCx = eff ? eff.x_mm + eff.width_mm / 2 : prevAnchor.x_mm;
      const effCy = eff ? eff.y_mm + eff.height_mm / 2 : prevAnchor.y_mm;
      const nextAnchor = {
        x_mm: Math.abs(dx) > 1e-6 ? Number((effCx + dx).toFixed(3)) : prevAnchor.x_mm,
        y_mm: Math.abs(dy) > 1e-6 ? Number((effCy + dy).toFixed(3)) : prevAnchor.y_mm,
      };
      return {
        id: obj.id,
        patch: {
          auto_fit_anchor: nextAnchor,
          x_mm: Number((nextAnchor.x_mm - obj.width_mm / 2).toFixed(3)),
          y_mm: Number((nextAnchor.y_mm - obj.height_mm / 2).toFixed(3)),
        },
      };
    }
    return {
      id: obj.id,
      patch: {
        x_mm: Number((obj.x_mm + dx).toFixed(3)),
        y_mm: Number((obj.y_mm + dy).toFixed(3)),
      },
    };
  });
  return store.getState().updateObjects(updates);
}

function fitRatioInsideBox(
  obj: Pick<UnifiedObject, "x_mm" | "y_mm" | "width_mm" | "height_mm">,
  ratio: number,
): { x_mm: number; y_mm: number; width_mm: number; height_mm: number } | null {
  if (!Number.isFinite(ratio) || ratio <= 0) return null;
  const curW = obj.width_mm;
  const curH = obj.height_mm;
  let newW = curW;
  let newH = curH;
  if (curW / curH > ratio) newW = Math.max(0.3, curH * ratio);
  else newH = Math.max(0.3, curW / ratio);
  if (Math.abs(newW - curW) < 1e-4 && Math.abs(newH - curH) < 1e-4) return null;
  const cx = obj.x_mm + curW / 2;
  const cy = obj.y_mm + curH / 2;
  const width_mm = Math.round(newW * 1000) / 1000;
  const height_mm = Math.round(newH * 1000) / 1000;
  return {
    width_mm,
    height_mm,
    x_mm: Number((cx - width_mm / 2).toFixed(3)),
    y_mm: Number((cy - height_mm / 2).toFixed(3)),
  };
}

function measureNaturalTextBoxMm(
  obj: UnifiedTextObject | UnifiedDateTimeObject,
  content: string,
  dpi: number,
): { widthMm: number; heightMm: number } | null {
  const axes = getAutoSizedTextAxes(obj);
  if (!axes.width && !axes.height) return null;
  const resetObj = { ...obj, text_scale_x: 1, text_scale_y: 1 } as
    | UnifiedTextObject
    | UnifiedDateTimeObject;
  const measured = measureUnifiedTextBoxMm(resetObj, dpi, {
    contentOverride: content || "Abc",
  });
  return {
    widthMm: axes.width ? measured.widthMm : obj.width_mm,
    heightMm: axes.height ? measured.heightMm : obj.height_mm,
  };
}

/** Restores natural/original aspect ratio for unlocked selected objects while keeping center fixed. */
export function resetSelectionAspectRatio(
  store: UnifiedEditorStoreApi,
  ids: readonly string[],
): UnifiedMutationResult<boolean> {
  const state = store.getState();
  const doc = state.document;
  const ctx = state.textMeasureContext;
  const media = state.editingMediaContext;
  const effLayout = resolveEffectiveDocumentLayout(doc, {
    capabilities: media?.capabilities ?? null,
    profile: media?.profile ?? null,
    row: ctx?.row ?? {},
    sequence: ctx?.sequence ?? doc.sequence,
    index: ctx?.index ?? 0,
    ...(ctx?.now ? { now: ctx.now } : {}),
    barcodeMetricsById: getAllBarcodeBitmapMetrics(),
    layoutDpi: doc.canvas.dpi,
  });
  const updates: UnifiedObjectBatchUpdate[] = [];
  for (const obj of doc.objects) {
    if (!ids.includes(obj.id) || isEffectivelyLocked(doc, obj)) continue;
    const eff = effLayout.objectsById.get(obj.id)?.effectiveObject ?? obj;
    if (obj.type === "text" || obj.type === "datetime") {
      const sx = Number(obj.text_scale_x ?? 1);
      const sy = Number(obj.text_scale_y ?? 1);
      const scaleChanged = Math.abs(sx - 1) >= 1e-6 || Math.abs(sy - 1) >= 1e-6;
      const content =
        obj.type === "datetime"
          ? editorDatetime.resolveDateTimeText(obj, { strict: false }).text || obj.dt_format
          : obj.content;
      const naturalBox = measureNaturalTextBoxMm(obj, content, doc.canvas.dpi);
      const sizeChanged =
        naturalBox !== null &&
        (Math.abs(naturalBox.widthMm - eff.width_mm) >= 0.05 ||
          Math.abs(naturalBox.heightMm - eff.height_mm) >= 0.05);
      if (!scaleChanged && !sizeChanged) continue;
      const patch: Record<string, unknown> = {};
      if (scaleChanged) {
        patch.text_scale_x = 1;
        patch.text_scale_y = 1;
      }
      if (naturalBox && (scaleChanged || sizeChanged)) {
        const cx = eff.x_mm + eff.width_mm / 2;
        const cy = eff.y_mm + eff.height_mm / 2;
        patch.width_mm = naturalBox.widthMm;
        patch.height_mm = naturalBox.heightMm;
        patch.x_mm = Number((cx - naturalBox.widthMm / 2).toFixed(3));
        patch.y_mm = Number((cy - naturalBox.heightMm / 2).toFixed(3));
      }
      updates.push({ id: obj.id, patch });
      continue;
    }
    if (obj.type === "image") {
      const img: UnifiedImageObject = obj;
      if (img.natural_width <= 0 || img.natural_height <= 0) continue;
      const cw = Math.max(0.01, Math.min(1, Number(img.crop_rect?.w) || 1));
      const ch = Math.max(0.01, Math.min(1, Number(img.crop_rect?.h) || 1));
      const ratio = (img.natural_width * cw) / (img.natural_height * ch);
      const fitted = fitRatioInsideBox(img, ratio);
      const fitChanged = img.fit === "stretch";
      if (!fitted && !fitChanged) continue;
      updates.push({
        id: img.id,
        patch: {
          ...(fitted ?? {}),
          ...(fitChanged ? { fit: "contain" } : {}),
        },
      });
      continue;
    }
    if (obj.type === "sticker") {
      const def = getSticker(obj.sticker_id);
      const ratio =
        def && def.box.width > 0 && def.box.height > 0 ? def.box.width / def.box.height : 1;
      const fitted = fitRatioInsideBox(obj, ratio);
      if (fitted) updates.push({ id: obj.id, patch: fitted });
      continue;
    }
    if (obj.type === "barcode" && !obj.table_group) {
      const metrics = getBarcodeBitmapMetrics(obj.id);
      if (metrics) {
        const tight = computeBarcodeTightBoxPatch(obj, metrics, doc.canvas, {
          foldLegacyMultiplier: false,
          clampIntoCanvas: false,
        });
        if (tight) {
          updates.push({ id: obj.id, patch: { ...tight } });
        }
      } else if (isSquareTwoDimensionalSymbology(obj.symbology)) {
        const fitted = fitRatioInsideBox(obj, 1);
        if (fitted) updates.push({ id: obj.id, patch: fitted });
      }
      continue;
    }
    const isSquare =
      obj.type === "symbol" ||
      (obj.type === "shape" &&
        (obj.shape_kind === "ellipse" || obj.shape_kind === "polygon" || obj.shape_kind === "arc"));
    if (isSquare) {
      const fitted = fitRatioInsideBox(obj, 1);
      if (fitted) updates.push({ id: obj.id, patch: fitted });
    }
  }
  if (updates.length === 0) return { ok: true, value: false };
  const res = store.getState().updateObjects(updates);
  return res.ok ? { ok: true, value: true } : res;
}

/** Fits an unlocked object to the device-margin-aware printable content box, auto-fitting text font size. */
export function fitObjectToPrintAreaInStore(
  store: UnifiedEditorStoreApi,
  objectId: string,
  options: AutoLengthDeviceContext & {
    readonly previewRow?: Readonly<Record<string, string>>;
    readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  } = {},
): UnifiedMutationResult {
  const doc = store.getState().document;
  const obj = doc.objects.find((o) => o.id === objectId);
  if (!obj) return { ok: false, code: "OBJECT_NOT_FOUND" };
  if (isEffectivelyLocked(doc, obj)) return { ok: false, code: "OBJECT_LOCKED" };

  const monoCaps = (options.capabilities ?? null) as unknown as MonoPrintCapabilities | null;
  const inner = resolveUnifiedSafeAreaBoxMm(doc, monoCaps, options.profile ?? null, {
    settingsMarginMm: options.settingsMarginMm ?? null,
  });
  const box =
    inner.width_mm > 0 && inner.height_mm > 0
      ? { x: inner.x_mm, y: inner.y_mm, w: inner.width_mm, h: inner.height_mm }
      : { x: 0, y: 0, w: doc.canvas.width_mm, h: doc.canvas.height_mm };

  if (obj.type === "barcode" && !obj.table_group) {
    const metrics = getBarcodeBitmapMetrics(obj.id);
    const headDpi =
      options.profile?.head_dpi ?? metrics?.headDpi ?? Math.max(72, doc.canvas.dpi || 360);
    const feedDpi = options.profile?.feed_dpi ?? metrics?.feedDpi ?? headDpi;
    const solved = solveBarcodeFitToBox(
      obj,
      metrics,
      { x_mm: box.x, y_mm: box.y, width_mm: box.w, height_mm: box.h },
      {
        canvas: doc.canvas,
        headDpi,
        feedDpi,
        barcodeTypes: options.barcodeTypes,
      },
    );
    const res = store.getState().updateObject(obj.id, { ...solved });
    return res.ok ? { ok: true, value: undefined } : res;
  }

  const nextPatch: Record<string, unknown> = {
    x_mm: Number(box.x.toFixed(2)),
    y_mm: Number(box.y.toFixed(2)),
    width_mm: Number(Math.max(0.5, box.w).toFixed(2)),
    height_mm: Number(Math.max(0.5, box.h).toFixed(2)),
  };

  if (obj.type === "text" || obj.type === "datetime") {
    const storeCtx = store.getState().textMeasureContext;
    const mergedRow = options.previewRow ?? storeCtx?.row ?? {};
    const resolvedText = resolveSizingTextContent(obj, {
      row: mergedRow,
      sequence: storeCtx?.sequence ?? doc.sequence,
      index: storeCtx?.index ?? 0,
      ...(storeCtx?.now ? { now: storeCtx.now } : {}),
    });
    const rawText =
      resolvedText || (obj.type === "datetime" ? obj.dt_format : obj.content || "Abc");
    const scale = Math.max(1, doc.canvas.dpi) / 25.4;
    const ctx = getTextMeasureContext();
    if (ctx) {
      ctx.textBaseline = "alphabetic";
    }
    let lastFontPx = -1;
    const boxCache = new Map<string, { ascent: number; descent: number } | null>();
    const monoFontObj: Partial<MonoObject> = {
      font_family: obj.font_family,
      bold: obj.bold,
      italic: obj.italic,
    };
    const ensureFont = (fontSizePx: number): void => {
      if (ctx && fontSizePx !== lastFontPx) {
        ctx.font = buildCanvasFont(monoFontObj, fontSizePx);
        lastFontPx = fontSizePx;
      }
    };
    const measureChar = Object.assign(
      (ch: string, fontSizePx: number) => {
        if (ctx) {
          ensureFont(fontSizePx);
          const m = ctx.measureText(ch).width;
          if (Number.isFinite(m) && m > 0) return m;
        }
        return fontSizePx * (/[\u2e80-\uffff]/.test(ch) ? 1 : 0.6);
      },
      {
        measureBox(sample: string, fontSizePx: number): { ascent: number; descent: number } | null {
          if (!ctx) return null;
          const key = `${String(Math.round(fontSizePx * 4))}:${sample}`;
          const hit = boxCache.get(key);
          if (hit !== undefined) return hit;
          ensureFont(fontSizePx);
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
    const monoLike: Partial<MonoObject> = {
      type: obj.type,
      text_scale_x: obj.text_scale_x,
      text_scale_y: obj.text_scale_y,
      line_height: obj.line_height,
      vertical: obj.vertical,
      letter_spacing_mm: obj.letter_spacing_mm,
      text_effect: obj.mono_effect,
      shadow: obj.mono_shadow,
      shadow_x_mm: obj.mono_shadow_x_mm,
      shadow_y_mm: obj.mono_shadow_y_mm,
      outline_width_mm: obj.outline_width_mm,
      drag_box: obj.drag_box ?? undefined,
      thousand_sep: obj.type === "text" ? obj.thousand_sep : false,
    };
    const fitted = fitTextFontSizeForBox(measureChar, monoLike, rawText, box.w, box.h, scale);
    if (Number.isFinite(fitted) && fitted > 0) {
      nextPatch.font_size_mm = Math.floor(Math.max(0.5, Math.min(200, fitted)) * 100) / 100;
    }
  }
  const res = store.getState().updateObject(obj.id, nextPatch);
  return res.ok ? { ok: true, value: undefined } : res;
}
