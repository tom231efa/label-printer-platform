import * as M from "../model/index.ts";
import { applyTextDisplayTransforms, layoutText } from "../shared-mono/editor-text-layout.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  type EffectiveDocumentLayoutResult,
  resolveEffectiveDocumentLayout,
} from "./unified-effective-layout.ts";
import type { UnifiedSafeAreaBoxMm } from "./unified-media-printable.ts";
import {
  computeRotatedBoxBoundsMm,
  type RotatableObjectGeometry,
} from "./unified-object-bounds.ts";
import {
  type AutoFitCanvasSpec,
  type AutoFitTextOptions,
  resolveEffectiveAutoFitTextObject,
} from "./unified-text-autofit.ts";
import {
  buildMonoLikeTextObject,
  computeEffectiveTextDisplayBoxMm,
  createCanvasTextMeasurer,
  getAutoSizedTextAxes,
  resolveSizingTextContent,
  type TextSizeMeasureOptions,
} from "./unified-text-sizing.ts";

const MARGIN_EPS_MM = 1e-4;

export interface RotatedBoundsMm {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
}

export type UnifiedTextFitIssueCode =
  | "text_truncated"
  | "arc_length_overflow"
  | "arc_multiline_unsupported"
  | "arc_params_invalid";

export interface UnifiedTextFitIssue {
  readonly objectId: string;
  readonly code: UnifiedTextFitIssueCode;
  readonly messageKey: string;
}

export interface DocumentBoundsEvaluation {
  readonly toleranceMm: number;
  readonly paperOverflowObjId: string | undefined;
  readonly paperOverflowIds: ReadonlySet<string>;
  readonly marginOverflowObjId: string | undefined;
  readonly marginOverflowIds: ReadonlySet<string>;
  readonly truncatedTextObjId: string | undefined;
  readonly truncatedTextIds: ReadonlySet<string>;
  readonly textFitIssues: readonly UnifiedTextFitIssue[];
  readonly effectiveVisibleObjects: readonly M.UnifiedObject[];
  readonly effectiveDocument: M.UnifiedDocument;
  readonly autoLengthApplied: boolean;
  readonly trailingFeedRelaxed: boolean;
}

/**
 * Half of one physical device dot in mm (`25.4 / (dpi * 2)`).
 * Boundary deltas smaller than half a device dot are treated as zero-overflow so
 * sub-pixel rounding on boxes aligned to the printable area never triggers false alerts.
 */
export function getHalfDeviceDotMm(dpi: number): number {
  const safeDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 300;
  return 25.4 / (safeDpi * 2);
}

/**
 * Computes the axis-aligned bounding box of a rotated object in mm.
 * Delegates to the single source of truth (`computeRotatedBoxBoundsMm`).
 */
export function computeRotatedObjectBoundsMm(obj: RotatableObjectGeometry): RotatedBoundsMm {
  const b = computeRotatedBoxBoundsMm(obj);
  return { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
}

/**
 * Resolves the object box that will actually be printed on the label:
 * - Active auto-fit text/datetime: the fitted font size, box, and placement for the current record;
 * - Fixed-box text/datetime (`clip`, `fixed_frame`, `fixed_frame_wrap`, arc, table): the box itself;
 * - Auto-sized text/datetime: the box measured against the currently merged record content;
 * - All other objects: their stored drawn box.
 */
export function resolveEffectiveObjectForBounds<T extends M.UnifiedObject>(
  obj: T,
  dpiOrCanvas: number | AutoFitCanvasSpec,
  dataContext?: AutoFitTextOptions,
): T {
  if (obj.type !== "text" && obj.type !== "datetime") return obj;
  if (M.isAutoFitActive(obj) && typeof dpiOrCanvas !== "number") {
    return resolveEffectiveAutoFitTextObject(obj, dpiOrCanvas, dataContext);
  }
  const dpi = typeof dpiOrCanvas === "number" ? dpiOrCanvas : dpiOrCanvas.dpi;
  const axes = getAutoSizedTextAxes(obj);
  if (!axes.width && !axes.height) return obj;
  if (!dataContext) return obj;
  const hasLiveData =
    dataContext.contentOverride !== undefined ||
    dataContext.row !== undefined ||
    dataContext.sequence !== undefined ||
    dataContext.now !== undefined;
  if (!hasLiveData) return obj;

  const resolvedText = resolveSizingTextContent(obj, dataContext);
  const effBox = computeEffectiveTextDisplayBoxMm(obj, resolvedText, dpi);
  if (!effBox) return obj;
  return { ...obj, ...effBox };
}

/**
 * Evaluates whether a fixed-box or arc text/datetime object cannot fit its content, returning
 * the specific issue code and concise i18n message key (e.g. arc-length overflow vs box truncation).
 */
export function evaluateUnifiedTextFitIssue(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  dpi: number,
  dataContext?: TextSizeMeasureOptions,
): UnifiedTextFitIssue | null {
  if (M.isAutoFitActive(obj)) return null;
  const axes = getAutoSizedTextAxes(obj);
  if (axes.width && axes.height) return null;

  const rawText = resolveSizingTextContent(obj, dataContext);
  if (rawText.length === 0) return null;

  const safeDpi = Number.isFinite(dpi) && dpi > 0 ? dpi : 300;
  const scale = Math.max(72, safeDpi) / 25.4;
  const boxW = Math.max(1, obj.width_mm) * scale;
  const boxH = Math.max(1, obj.height_mm) * scale;

  const monoLike = buildMonoLikeTextObject(obj);
  const { measureChar } = createCanvasTextMeasurer(monoLike);

  if (obj.text_path === "arc") {
    const displayText = applyTextDisplayTransforms(rawText, monoLike);
    if (displayText.includes("\n") || obj.vertical) {
      return {
        objectId: obj.id,
        code: "arc_multiline_unsupported",
        messageKey: "issues.doc.arcMultilineUnsupported",
      };
    }
    const chars = [...displayText];
    if (chars.length === 0) return null;
    const radius = Number(obj.arc_radius_mm || 12) * scale;
    const degrees = Number(obj.arc_degrees ?? 120);
    if (
      !Number.isFinite(radius) ||
      radius <= 0 ||
      !Number.isFinite(degrees) ||
      Math.abs(degrees) < 1 ||
      Math.abs(degrees) > 330
    ) {
      return {
        objectId: obj.id,
        code: "arc_params_invalid",
        messageKey: "issues.doc.arcParamsInvalid",
      };
    }
    const fontPx = Math.max(1, obj.font_size_mm * scale);
    const spacingPx = Number(obj.letter_spacing_mm || 0) * scale;
    const sx = Number(obj.text_scale_x ?? 1);
    const sy = Number(obj.text_scale_y ?? 1);
    const span = (Math.abs(degrees) * Math.PI) / 180;
    const sign = Math.sign(degrees);
    const advances = chars.map((c) => measureChar(c, fontPx) * sx);
    const needed = advances.reduce((a, b) => a + b, 0) + Math.max(0, chars.length - 1) * spacingPx;
    const arcLen = radius * span;
    if (needed > arcLen + 0.5) {
      return {
        objectId: obj.id,
        code: "arc_length_overflow",
        messageKey: "issues.doc.arcLengthOverflow",
      };
    }
    const gap = chars.length > 1 ? spacingPx + (arcLen - needed) / (chars.length - 1) : 0;
    let cursor = chars.length === 1 ? arcLen / 2 - (advances[0] ?? 0) / 2 : 0;
    const corners: Array<{ x: number; y: number }> = [];
    for (let i = 0; i < chars.length; i += 1) {
      const adv = advances[i] ?? 0;
      const angle = -span / 2 + (cursor + adv / 2) / radius;
      cursor += adv + gap;
      const px = radius * Math.sin(angle);
      const py = sign * radius * (1 - Math.cos(angle));
      const rot = sign * angle;
      const cos = Math.cos(rot);
      const sin = Math.sin(rot);
      const localCorners: ReadonlyArray<readonly [number, number]> = [
        [-adv / 2, -fontPx * sy * 0.9],
        [adv / 2, -fontPx * sy * 0.9],
        [-adv / 2, fontPx * sy * 0.25],
        [adv / 2, fontPx * sy * 0.25],
      ];
      for (const [cx, cy] of localCorners) {
        corners.push({ x: px + cx * cos - cy * sin, y: py + cx * sin + cy * cos });
      }
    }
    const minX = Math.min(...corners.map((p) => p.x));
    const maxX = Math.max(...corners.map((p) => p.x));
    const minY = Math.min(...corners.map((p) => p.y));
    const maxY = Math.max(...corners.map((p) => p.y));
    if (maxX - minX > boxW + 0.5 || maxY - minY > boxH + 0.5) {
      return {
        objectId: obj.id,
        code: "text_truncated",
        messageKey: "issues.doc.textTruncated",
      };
    }
    return null;
  }

  const layout = layoutText(measureChar, monoLike, rawText, boxW, boxH, scale);
  if (!layout.fits && !layout.reason) {
    return {
      objectId: obj.id,
      code: "text_truncated",
      messageKey: "issues.doc.textTruncated",
    };
  }
  return null;
}

/**
 * Returns `true` when a fixed-box (non-fully-auto) text or datetime object overflows its own
 * frame or arc path and will be clipped or unrenderable on output.
 */
export function isUnifiedTextTruncated(
  obj: M.UnifiedTextObject | M.UnifiedDateTimeObject,
  dpi: number,
  dataContext?: TextSizeMeasureOptions,
): boolean {
  return evaluateUnifiedTextFitIssue(obj, dpi, dataContext) !== null;
}

/**
 * Unified single source of truth for document bounds & fixed-box truncation detection.
 * Shared across status bar, issue drawer, monochrome export, bicolor export, and full-color export:
 * - Evaluates each visible object's actual printed bounds (effective merged box for auto-sized
 *   text/datetime, box for fixed-frame text, rotated bounds when rotated).
 * - Uses half a device dot (`25.4 / (dpi * 2)` mm) tolerance to avoid rounding false positives.
 * - Enforces two mutually exclusive severity levels per object (`paper_overflow` > `margin_overflow`).
 * - Exempts the length axis when `canvas.length_mode === "auto"`.
 * - Separately reports fixed-box text truncation (`text_truncated`), never for auto-sized text.
 */
export interface DocumentBoundsPrintableContext {
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly safeArea?: UnifiedSafeAreaBoxMm | null;
  readonly printablePins?: number;
  readonly settingsMarginMm?: number | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly resolvedLayout?: EffectiveDocumentLayoutResult | null;
}

export function evaluateDocumentBoundsIssues(
  doc: M.UnifiedDocument,
  dataContext?: TextSizeMeasureOptions,
  printableContext?: DocumentBoundsPrintableContext,
): DocumentBoundsEvaluation {
  const baseDataContext: TextSizeMeasureOptions | undefined = dataContext
    ? {
        row: dataContext.row ?? {},
        sequence: dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence,
        index: dataContext.index ?? 0,
        ...(dataContext.now ? { now: dataContext.now } : {}),
      }
    : doc.sequence.enabled
      ? { row: {}, sequence: doc.sequence, index: 0 }
      : undefined;

  const layout =
    printableContext?.resolvedLayout ??
    resolveEffectiveDocumentLayout(doc, {
      safeArea: printableContext?.safeArea ?? null,
      capabilities: printableContext?.capabilities ?? null,
      profile: printableContext?.profile ?? null,
      printablePins: printableContext?.printablePins,
      settingsMarginMm: printableContext?.settingsMarginMm ?? null,
      barcodeMetricsById: printableContext?.barcodeMetricsById ?? null,
      ...(baseDataContext ?? {}),
    });

  const safeArea = layout.safeArea;
  const m = safeArea.guide;
  const effCanvas = layout.effectiveDocument.canvas;
  const { width_mm: paperW, height_mm: paperH, orientation, dpi } = effCanvas;
  const tol = getHalfDeviceDotMm(dpi);
  const isAutoLength = layout.autoLengthApplied;
  const portrait = orientation === "portrait";
  // Auto-length only relaxes the trailing feed end when effective auto-length actually applied
  // (continuous, non-fixed-length media) and stayed within the device/media upper length bound.
  // Leading paper edge, leading hardware/design margin, cross-axis bounds, fixed die-cut ends,
  // and device max-length caps are always checked so content never silently prints clipped.
  const outOfUpperBound = Boolean(layout.autoLength?.outOfUpperBound);
  const trailingFeedRelaxed = isAutoLength && !outOfUpperBound;
  const checkRightEnd = !(trailingFeedRelaxed && !portrait);
  const checkBottomEnd = !(trailingFeedRelaxed && portrait);

  const effectiveVisibleObjects: M.UnifiedObject[] = [];
  let paperOverflowObjId: string | undefined;
  let marginOverflowObjId: string | undefined;
  let truncatedTextObjId: string | undefined;
  const paperOverflowIds = new Set<string>();
  const marginOverflowIds = new Set<string>();
  const truncatedTextIds = new Set<string>();
  const textFitIssues: UnifiedTextFitIssue[] = [];

  for (let i = 0; i < doc.objects.length; i += 1) {
    const obj = doc.objects[i];
    if (!obj || !M.isEffectivelyVisible(doc, obj)) continue;
    const entry = layout.entries[i];
    const effObj = entry?.effectiveObject ?? obj;
    effectiveVisibleObjects.push(effObj);

    const b = entry?.occupiedBounds ?? computeRotatedBoxBoundsMm(effObj);
    const physLeft = doc.mirror_output ? paperW - b.right : b.left;
    const physRight = doc.mirror_output ? paperW - b.left : b.right;
    const outsidePaperX = physLeft < -tol || (checkRightEnd && physRight > paperW + tol);
    const outsidePaperY = b.top < -tol || (checkBottomEnd && b.bottom > paperH + tol);

    if (outsidePaperX || outsidePaperY) {
      paperOverflowIds.add(obj.id);
      if (!paperOverflowObjId) paperOverflowObjId = obj.id;
    } else {
      const outsideMarginX =
        (m.left > MARGIN_EPS_MM && physLeft < m.left - tol) ||
        (checkRightEnd && m.right > MARGIN_EPS_MM && physRight > paperW - m.right + tol);
      const outsideMarginY =
        (m.top > MARGIN_EPS_MM && b.top < m.top - tol) ||
        (checkBottomEnd && m.bottom > MARGIN_EPS_MM && b.bottom > paperH - m.bottom + tol);
      if (outsideMarginX || outsideMarginY) {
        marginOverflowIds.add(obj.id);
        if (!marginOverflowObjId) marginOverflowObjId = obj.id;
      }
    }

    if (obj.type === "text" || obj.type === "datetime") {
      const fitIssue = evaluateUnifiedTextFitIssue(obj, dpi, baseDataContext);
      if (fitIssue) {
        textFitIssues.push(fitIssue);
        truncatedTextIds.add(obj.id);
        if (!truncatedTextObjId) truncatedTextObjId = obj.id;
      }
    }
  }

  return {
    toleranceMm: tol,
    paperOverflowObjId,
    paperOverflowIds,
    marginOverflowObjId,
    marginOverflowIds,
    truncatedTextObjId,
    truncatedTextIds,
    textFitIssues,
    effectiveVisibleObjects,
    effectiveDocument: layout.effectiveDocument,
    autoLengthApplied: isAutoLength,
    trailingFeedRelaxed,
  };
}
