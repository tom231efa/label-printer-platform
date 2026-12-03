/**
 * Single source of truth for per-record effective layout resolution (Principles 1 & 2).
 *
 * Given a design document, an active record/sequence/clock context, optional runtime barcode
 * bitmap dimensions, and device/media constraints, this pure function computes:
 * - each object's effective render/layout box (`effectiveObject`),
 * - each object's exact occupied world bounds (`occupiedBounds`, via Principle 4),
 * - the effective feed-axis auto-length (`effectiveDocument.canvas`, without `onlyWhenDynamic`),
 * without ever mutating the persisted design document.
 *
 * Shared by canvas rendering, status bar dimensions & issue checks, single-page export,
 * batch export, selected-only export, print preview, and layout-aware edit actions.
 */
import * as M from "../model/index.ts";
import { editorPage, type PrintCapabilities, type PrintModeProfile } from "../shared-mono/index.ts";
import {
  projectUnifiedCanvasToMonoDoc,
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedSafeAreaBoxMm,
} from "./unified-media-printable.ts";
import {
  computeObjectOccupiedBoundsMm,
  getObjectOccupiedExtentOnAxisMm,
  type ObjectOccupiedBoundsMm,
} from "./unified-object-bounds.ts";
import {
  type AutoFitCanvasSpec,
  type AutoFitTextOptions,
  computeAutoFitTextLayout,
  sanitizeAutoFitDragBox,
} from "./unified-text-autofit.ts";
import type { TextOccupiedExtentsMm } from "./unified-text-effects-bounds.ts";
import {
  computeAnchoredTextBoxRect,
  computeEffectiveTextDisplayBoxMm,
  getAutoSizedTextAxes,
  hasDynamicTextContent,
  hasRealCanvasMeasureMetrics,
  measureUnifiedTextBoxMm,
  resolveSizingTextContent,
  resolveUnifiedObjectBoundText,
  type TextSizeMeasureOptions,
} from "./unified-text-sizing.ts";

const PLACEHOLDER_RE = /\{\{[^{}]+\}\}/;
const MIN_CONTENT_SPAN_MM = 1;
const ABSOLUTE_MIN_LENGTH_MM = 1;
const ABSOLUTE_MAX_LENGTH_MM = 1000;
const CEIL_EPS = 1e-9;

const clamp = (v: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, v));
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

export interface UnifiedAutoLengthBoundsMm {
  readonly minLengthMm: number;
  readonly maxLengthMm: number;
}

export interface UnifiedAutoLengthResult {
  readonly lengthMm: number;
  readonly rawLengthMm: number;
  readonly leadMm: number;
  readonly trailMm: number;
  readonly minLengthMm: number;
  readonly maxLengthMm: number;
  readonly outOfUpperBound: boolean;
}

/** Resolves effective `[minLengthMm, maxLengthMm]` bounds for auto-length across devices & color modes. */
export function resolveUnifiedAutoLengthBoundsMm(
  doc: M.UnifiedDocument,
  options: {
    readonly capabilities?: PrintCapabilities | null;
    readonly profile?: PrintModeProfile | null;
    readonly settingsMarginMm?: number | null;
    readonly minLengthMm?: number;
    readonly maxLengthMm?: number;
  } = {},
): UnifiedAutoLengthBoundsMm {
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const spec = editorPage.splitMargins(
    monoDoc,
    options.capabilities ?? null,
    options.profile ?? null,
    { settingsMarginMm: options.settingsMarginMm ?? null },
  ).spec;

  const modeMin = doc.color_mode === "bicolor_black_red" ? M.QL_BICOLOR_MIN_LENGTH_MM : 1;
  const modeMax =
    doc.color_mode === "bicolor_black_red"
      ? M.QL_BICOLOR_MAX_LENGTH_MM
      : doc.color_mode === "full_color"
        ? M.VC500W_MAX_LENGTH_MM
        : ABSOLUTE_MAX_LENGTH_MM;

  const specMin = Number.isFinite(spec.minFinalMm) ? spec.minFinalMm : 1;
  const specMax = Number.isFinite(spec.maxFinalMm) ? spec.maxFinalMm : modeMax;

  const defaultLower = Math.max(ABSOLUTE_MIN_LENGTH_MM, modeMin, specMin);
  const defaultUpper = Math.min(ABSOLUTE_MAX_LENGTH_MM, modeMax, specMax);

  const lower =
    options.minLengthMm !== undefined && Number.isFinite(options.minLengthMm)
      ? Math.max(ABSOLUTE_MIN_LENGTH_MM, options.minLengthMm)
      : defaultLower;
  const upper =
    options.maxLengthMm !== undefined && Number.isFinite(options.maxLengthMm)
      ? Math.min(ABSOLUTE_MAX_LENGTH_MM, options.maxLengthMm)
      : defaultUpper;

  return {
    minLengthMm: Math.min(lower, upper),
    maxLengthMm: Math.max(lower, upper),
  };
}

export interface EffectiveBarcodeMetricInput {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly effectiveScale?: number;
  readonly headDpi?: number;
  readonly feedDpi?: number;
}

export interface EffectiveDocumentLayoutOptions {
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly settingsMarginMm?: number | null;
  readonly printablePins?: number;
  readonly safeArea?: UnifiedSafeAreaBoxMm | null;
  readonly row?: Record<string, string>;
  readonly sequence?: M.SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
  /**
   * Runtime bitmap dimensions for barcode objects under the current record, supplied by the
   * canvas metrics registry or export pre-resolution so dynamic barcodes participate in
   * effective bounds and auto-length calculation.
   */
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  /** Whether auto-length documents resolve feed-axis length from content (defaults to `true`). */
  readonly allowAutoLength?: boolean;
  /** Forces auto-length even when `doc.canvas.length_mode === "fixed"` (e.g. batch auto-row). */
  readonly forceAutoLength?: boolean;
  /** Optional explicit min/max length overrides (mm). */
  readonly minLengthMm?: number;
  readonly maxLengthMm?: number;
  /**
   * Shared layout DPI for measuring text/auto-fit boxes (defaults to `doc.canvas.dpi`).
   * Keeping this identical across canvas, single-page, and batch guarantees pixel parity even
   * when device output DPI differs from document DPI.
   */
  readonly layoutDpi?: number;
  /** Skips auto-fit solving when objects are already frozen (e.g. cropped selection export). */
  readonly skipAutoFit?: boolean;
}

export interface EffectiveObjectLayout {
  readonly designObject: M.UnifiedObject;
  readonly effectiveObject: M.UnifiedObject;
  readonly occupiedBounds: ObjectOccupiedBoundsMm;
  readonly textOccupiedExtents: TextOccupiedExtentsMm | null;
  readonly barcodeExceedsCanvas: boolean;
}

export interface EffectiveDocumentLayoutResult {
  readonly designDocument: M.UnifiedDocument;
  readonly effectiveDocument: M.UnifiedDocument;
  readonly safeArea: UnifiedSafeAreaBoxMm;
  /** 1:1 index-aligned resolved object layouts matching `designDocument.objects`. */
  readonly entries: readonly EffectiveObjectLayout[];
  readonly objectsById: ReadonlyMap<string, EffectiveObjectLayout>;
  readonly autoLengthApplied: boolean;
  readonly autoLength: UnifiedAutoLengthResult | null;
  readonly layoutDpi: number;
}

/** True when a barcode object contains merge/sequence placeholders that vary across records. */
export function hasDynamicBarcodeContent(obj: M.UnifiedObject): boolean {
  return obj.type === "barcode" && !obj.content_literal && PLACEHOLDER_RE.test(obj.content);
}

/** True when a document has any visible object whose effective layout depends on record/clock/sequence. */
export function hasDynamicDocumentLayoutContent(doc: M.UnifiedDocument): boolean {
  return doc.objects.some((obj) => {
    if (!M.isEffectivelyVisible(doc, obj)) return false;
    if (M.isAutoFitActive(obj)) return true;
    if ((obj.type === "text" || obj.type === "datetime") && hasDynamicTextContent(obj)) {
      return true;
    }
    return hasDynamicBarcodeContent(obj);
  });
}

export interface ResolveEffectiveBarcodeOptions {
  readonly metrics?: EffectiveBarcodeMetricInput | null;
  readonly canvas: Pick<M.UnifiedCanvasSpec, "width_mm" | "height_mm"> &
    Partial<Pick<M.UnifiedCanvasSpec, "orientation" | "dpi">>;
  readonly dataContext?: TextSizeMeasureOptions;
  readonly layoutDpi?: number;
  readonly autoLengthEnabled?: boolean;
  readonly maxLengthMm?: number;
}

export interface EffectiveBarcodeResolution {
  readonly object: M.UnifiedBarcodeObject;
  readonly exceedsCanvas: boolean;
}

/**
 * Single source of truth for resolving a standalone barcode's runtime effective box from its
 * device-DPI bitmap metrics without mutating stored design parameters (Principles 2 & 4).
 *
 * - Keeps stored boxes untouched when they already fit at `>= 1x` (preserving legacy `px`-mode
 *   integer multipliers and pixel parity), except for dynamic barcodes on auto-length labels
 *   whose runtime box tracks the current record's exact bitmap size.
 * - Expands undersized standalone boxes (dynamic records, cross-DPI openings, or post-edit
 *   content/scale growth) into the runtime effective box so canvas, status bar, bounds checks,
 *   auto-length, and monochrome/color export all see the exact same geometry.
 */
export function resolveEffectiveBarcodeObject(
  obj: M.UnifiedBarcodeObject,
  options: ResolveEffectiveBarcodeOptions,
): EffectiveBarcodeResolution {
  const { metrics, canvas, dataContext } = options;
  if (!metrics || obj.table_group || metrics.widthPx <= 0 || metrics.heightPx <= 0) {
    return { object: obj, exceedsCanvas: false };
  }
  const layoutDpi =
    options.layoutDpi && Number.isFinite(options.layoutDpi) && options.layoutDpi > 0
      ? options.layoutDpi
      : canvas.dpi && Number.isFinite(canvas.dpi) && canvas.dpi > 0
        ? canvas.dpi
        : 360;
  const headDpi =
    metrics.headDpi && Number.isFinite(metrics.headDpi) && metrics.headDpi > 0
      ? metrics.headDpi
      : layoutDpi;
  const boundText = resolveUnifiedObjectBoundText(obj, dataContext);
  const isDynamic =
    !obj.content_literal && (hasDynamicBarcodeContent(obj) || boundText !== obj.content);
  const autoLengthEnabled = Boolean(options.autoLengthEnabled);
  const maxLengthMm = options.maxLengthMm ?? 1000;

  const boxWPx = (obj.width_mm * headDpi) / 25.4;
  const boxHPx = (obj.height_mm * headDpi) / 25.4;
  const fitsStoredBox = boxWPx + 1e-4 >= metrics.widthPx && boxHPx + 1e-4 >= metrics.heightPx;

  const portrait = canvas.orientation === "portrait";
  const limitW = autoLengthEnabled && !portrait ? maxLengthMm : canvas.width_mm;
  const limitH = autoLengthEnabled && portrait ? maxLengthMm : canvas.height_mm;

  const quarter = M.isQuarterTurnRotation(obj.rotation_deg);
  const nextW = M.pxToExactBarcodeBoxMm(metrics.widthPx, headDpi);
  const nextH = M.pxToExactBarcodeBoxMm(metrics.heightPx, headDpi);
  const nextSpanX = quarter ? nextH : nextW;
  const nextSpanY = quarter ? nextW : nextH;
  const exceedsCanvas = nextSpanX > limitW + 0.05 || nextSpanY > limitH + 0.05;

  if (fitsStoredBox && !(autoLengthEnabled && isDynamic)) {
    return { object: obj, exceedsCanvas };
  }

  const origSpanX = quarter ? obj.height_mm : obj.width_mm;
  const origSpanY = quarter ? obj.width_mm : obj.height_mm;
  const origCx = obj.x_mm + obj.width_mm / 2;
  const origCy = obj.y_mm + obj.height_mm / 2;
  const origLeft = origCx - origSpanX / 2;
  const origTop = origCy - origSpanY / 2;
  const wasInsideX = origLeft >= -0.05 && origCx + origSpanX / 2 <= limitW + 0.05;
  const wasInsideY = origTop >= -0.05 && origCy + origSpanY / 2 <= limitH + 0.05;

  const halfX = nextSpanX / 2;
  const halfY = nextSpanY / 2;

  let nextCx: number;
  if (autoLengthEnabled && !portrait) {
    // Preserve leading feed edge so longer/shorter barcodes grow/shrink forward into auto-length.
    nextCx = origLeft + halfX;
  } else if (!exceedsCanvas && wasInsideX && nextSpanX <= limitW) {
    nextCx = clamp(origCx, halfX, limitW - halfX);
  } else {
    nextCx = origCx;
  }

  let nextCy: number;
  if (autoLengthEnabled && portrait) {
    nextCy = origTop + halfY;
  } else if (!exceedsCanvas && wasInsideY && nextSpanY <= limitH) {
    nextCy = clamp(origCy, halfY, limitH - halfY);
  } else {
    nextCy = origCy;
  }

  return {
    object: {
      ...obj,
      x_mm: round3(nextCx - nextW / 2),
      y_mm: round3(nextCy - nextH / 2),
      width_mm: nextW,
      height_mm: nextH,
    },
    exceedsCanvas,
  };
}

/**
 * Resolves a single object's effective per-record box and occupied bounds using the exact same
 * rules as `resolveEffectiveDocumentLayout`.
 */
export function resolveEffectiveObjectLayout(
  obj: M.UnifiedObject,
  canvas: AutoFitCanvasSpec,
  colorMode: M.UnifiedColorMode,
  options: {
    readonly dataContext?: TextSizeMeasureOptions;
    readonly autoFitOptions?: AutoFitTextOptions;
    readonly skipAutoFit?: boolean;
    readonly layoutDpi?: number;
    readonly barcodeMetrics?: EffectiveBarcodeMetricInput | null;
    readonly autoLengthEnabled?: boolean;
    readonly maxLengthMm?: number;
  } = {},
): EffectiveObjectLayout {
  const layoutDpi =
    options.layoutDpi && Number.isFinite(options.layoutDpi) && options.layoutDpi > 0
      ? options.layoutDpi
      : canvas.dpi && Number.isFinite(canvas.dpi) && canvas.dpi > 0
        ? canvas.dpi
        : 360;
  const dataCtx = options.dataContext;

  if (obj.type === "barcode") {
    const bc = resolveEffectiveBarcodeObject(obj, {
      metrics: options.barcodeMetrics,
      canvas,
      dataContext: dataCtx,
      layoutDpi,
      autoLengthEnabled: options.autoLengthEnabled,
      maxLengthMm: options.maxLengthMm,
    });
    const occupiedBounds = computeObjectOccupiedBoundsMm(bc.object, {
      ...(dataCtx ?? {}),
      dpi: layoutDpi,
      colorMode,
    });
    return {
      designObject: obj,
      effectiveObject: bc.object,
      occupiedBounds,
      textOccupiedExtents: null,
      barcodeExceedsCanvas: bc.exceedsCanvas,
    };
  }

  if (!options.skipAutoFit && M.isAutoFitActive(obj)) {
    const fitted = computeAutoFitTextLayout(
      obj,
      { ...canvas, dpi: layoutDpi },
      {
        ...(dataCtx ?? {}),
        ...(options.autoFitOptions ?? {}),
        colorMode,
      },
    );
    if (fitted) {
      const cleanedDrag = sanitizeAutoFitDragBox(obj.drag_box);
      const effectiveObject: M.UnifiedObject = {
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
      };
      const occupiedBounds = computeObjectOccupiedBoundsMm(effectiveObject, {
        ...(dataCtx ?? {}),
        dpi: layoutDpi,
        colorMode,
        precomputedTextExtents: fitted.occupiedExtents,
      });
      return {
        designObject: obj,
        effectiveObject,
        occupiedBounds,
        textOccupiedExtents: fitted.occupiedExtents,
        barcodeExceedsCanvas: false,
      };
    }
  }

  let effectiveObject: M.UnifiedObject = obj;
  if (!M.isAutoFitActive(obj) && (obj.type === "text" || obj.type === "datetime")) {
    const axes = getAutoSizedTextAxes(obj);
    if (axes.width || axes.height) {
      const resolvedText = resolveSizingTextContent(obj, dataCtx);
      const isDynamic =
        hasDynamicTextContent(obj) || (obj.type === "text" && resolvedText !== obj.content);
      if (isDynamic) {
        const effBox = computeEffectiveTextDisplayBoxMm(obj, resolvedText, layoutDpi, {
          allowSameContent: true,
        });
        if (effBox) {
          effectiveObject = { ...obj, ...effBox };
        }
      } else if (hasRealCanvasMeasureMetrics()) {
        // Static expandable text whose loaded font now exceeds the stored design box expands from
        // its alignment anchor without mutating the document or shrinking intentionally loose boxes.
        const measured = measureUnifiedTextBoxMm(obj, layoutDpi, { contentOverride: resolvedText });
        if (measured.hasRealMetrics) {
          const nextW = axes.width ? Math.max(obj.width_mm, measured.widthMm) : obj.width_mm;
          const nextH = axes.height ? Math.max(obj.height_mm, measured.heightMm) : obj.height_mm;
          if (nextW > obj.width_mm + 0.05 || nextH > obj.height_mm + 0.05) {
            effectiveObject = { ...obj, ...computeAnchoredTextBoxRect(obj, nextW, nextH) };
          }
        }
      }
    }
  }

  const occupiedBounds = computeObjectOccupiedBoundsMm(effectiveObject, {
    ...(dataCtx ?? {}),
    dpi: layoutDpi,
    colorMode,
  });
  return {
    designObject: obj,
    effectiveObject,
    occupiedBounds,
    textOccupiedExtents: null,
    barcodeExceedsCanvas: false,
  };
}

/**
 * Single source of truth for per-record effective layout across canvas, status bar, single-page
 * export, batch export, selection export, and print preview.
 */
export function resolveEffectiveDocumentLayout(
  doc: M.UnifiedDocument,
  options: EffectiveDocumentLayoutOptions = {},
): EffectiveDocumentLayoutResult {
  const layoutDpi =
    options.layoutDpi && Number.isFinite(options.layoutDpi) && options.layoutDpi > 0
      ? options.layoutDpi
      : doc.canvas.dpi;

  const safeArea =
    options.safeArea ??
    resolveUnifiedSafeAreaBoxMm(doc, options.capabilities ?? null, options.profile ?? null, {
      settingsMarginMm: options.settingsMarginMm ?? null,
      printablePins: options.printablePins,
    });

  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const spec = editorPage.splitMargins(
    monoDoc,
    options.capabilities ?? null,
    options.profile ?? null,
    { settingsMarginMm: options.settingsMarginMm ?? null },
  ).spec;

  const wantsAutoLength =
    options.allowAutoLength !== false &&
    (Boolean(options.forceAutoLength) || doc.canvas.length_mode === "auto") &&
    !spec.fixedLength &&
    !(doc.color_mode === "monochrome" && spec.upright);

  const lengthBounds = resolveUnifiedAutoLengthBoundsMm(doc, {
    capabilities: options.capabilities ?? null,
    profile: options.profile ?? null,
    settingsMarginMm: options.settingsMarginMm ?? null,
    minLengthMm: options.minLengthMm,
    maxLengthMm: options.maxLengthMm,
  });

  const dataCtx: TextSizeMeasureOptions = {
    row: options.row ?? {},
    sequence: options.sequence !== undefined ? options.sequence : doc.sequence,
    index: options.index ?? 0,
    ...(options.now ? { now: options.now } : {}),
  };

  const autoFitCanvas: AutoFitCanvasSpec = {
    ...doc.canvas,
    dpi: layoutDpi,
    margins_mm: { ...safeArea.guide },
    length_mode: wantsAutoLength ? "auto" : "fixed",
  };
  const autoFitOptions: AutoFitTextOptions = {
    ...dataCtx,
    colorMode: doc.color_mode,
    safeAreaMarginsMm: safeArea.guide,
    capabilities: options.capabilities ?? null,
    profile: options.profile ?? null,
    printablePins: options.printablePins,
  };

  const entries: EffectiveObjectLayout[] = [];
  const objectsById = new Map<string, EffectiveObjectLayout>();
  const resolvedObjects: M.UnifiedObject[] = [];
  let anyObjectChanged = false;

  for (const obj of doc.objects) {
    const entry = resolveEffectiveObjectLayout(obj, autoFitCanvas, doc.color_mode, {
      dataContext: dataCtx,
      autoFitOptions,
      skipAutoFit: options.skipAutoFit,
      layoutDpi,
      barcodeMetrics: obj.type === "barcode" ? options.barcodeMetricsById?.get(obj.id) : undefined,
      autoLengthEnabled: wantsAutoLength,
      maxLengthMm: lengthBounds.maxLengthMm,
    });
    entries.push(entry);
    objectsById.set(obj.id, entry);
    resolvedObjects.push(entry.effectiveObject);
    if (entry.effectiveObject !== obj) {
      anyObjectChanged = true;
    }
  }

  let autoLength: UnifiedAutoLengthResult | null = null;
  let effectiveCanvas = doc.canvas;
  let canvasLengthChanged = false;

  if (wantsAutoLength) {
    const portrait = doc.canvas.orientation === "portrait";
    const leadMm = portrait ? safeArea.guide.top : safeArea.guide.left;
    const trailMm = portrait ? safeArea.guide.bottom : safeArea.guide.right;
    const minForMargins = leadMm + trailMm + MIN_CONTENT_SPAN_MM;
    const axis: "x" | "y" = portrait ? "y" : "x";

    let maxEndMm = Number.NEGATIVE_INFINITY;
    for (let i = 0; i < doc.objects.length; i += 1) {
      const obj = doc.objects[i];
      const entry = entries[i];
      if (!obj || !entry || !M.isEffectivelyVisible(doc, obj)) continue;
      const ext = getObjectOccupiedExtentOnAxisMm(entry.occupiedBounds, axis);
      if (Number.isFinite(ext.max) && ext.max > maxEndMm) {
        maxEndMm = ext.max;
      }
    }

    const currentLen = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;
    const rawLengthMm =
      Number.isFinite(maxEndMm) && maxEndMm > 0
        ? Math.max(maxEndMm + trailMm, minForMargins, lengthBounds.minLengthMm)
        : Math.max(currentLen, minForMargins, lengthBounds.minLengthMm);
    const roundedMm = Math.ceil(rawLengthMm * 10 - CEIL_EPS) / 10;
    const outOfUpperBound = roundedMm > lengthBounds.maxLengthMm + CEIL_EPS;
    const lengthMm = Math.min(
      lengthBounds.maxLengthMm,
      Math.max(lengthBounds.minLengthMm, roundedMm),
    );

    autoLength = {
      lengthMm,
      rawLengthMm: roundedMm,
      leadMm,
      trailMm,
      minLengthMm: lengthBounds.minLengthMm,
      maxLengthMm: lengthBounds.maxLengthMm,
      outOfUpperBound,
    };

    if (Math.abs(currentLen - lengthMm) > 1e-4) {
      canvasLengthChanged = true;
      effectiveCanvas = {
        ...doc.canvas,
        ...(portrait ? { height_mm: lengthMm } : { width_mm: lengthMm }),
      };
    }
  }

  const effectiveSafeArea: UnifiedSafeAreaBoxMm = canvasLengthChanged
    ? {
        ...safeArea,
        width_mm: Math.max(
          0,
          round3(effectiveCanvas.width_mm - safeArea.guide.left - safeArea.guide.right),
        ),
        height_mm: Math.max(
          0,
          round3(effectiveCanvas.height_mm - safeArea.guide.top - safeArea.guide.bottom),
        ),
        physical: {
          ...safeArea.physical,
          width_mm: Math.max(
            0,
            round3(
              effectiveCanvas.width_mm -
                safeArea.physical.physicalInsetMm.left -
                safeArea.physical.physicalInsetMm.right,
            ),
          ),
          height_mm: Math.max(
            0,
            round3(
              effectiveCanvas.height_mm -
                safeArea.physical.physicalInsetMm.top -
                safeArea.physical.physicalInsetMm.bottom,
            ),
          ),
        },
      }
    : safeArea;

  const effectiveDocument =
    anyObjectChanged || canvasLengthChanged
      ? {
          ...doc,
          canvas: effectiveCanvas,
          objects: anyObjectChanged ? resolvedObjects : doc.objects,
        }
      : doc;

  return {
    designDocument: doc,
    effectiveDocument,
    safeArea: effectiveSafeArea,
    entries,
    objectsById,
    autoLengthApplied: wantsAutoLength,
    autoLength,
    layoutDpi,
  };
}
