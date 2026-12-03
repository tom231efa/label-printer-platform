/**
 * Thin compatibility facade for automatic feed-axis label length (`length_mode === "auto"`).
 *
 * Delegates directly to the single source of truth `resolveEffectiveDocumentLayout`
 * (`store/unified-effective-layout.ts`) with no `onlyWhenDynamic` exception.
 */
import type { SequenceSpec, UnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  resolveEffectiveDocumentLayout,
  resolveUnifiedAutoLengthBoundsMm,
  type UnifiedAutoLengthBoundsMm,
  type UnifiedAutoLengthResult,
} from "./unified-effective-layout.ts";
import {
  computeRotatedBoxBoundsMm,
  getObjectOccupiedExtentOnAxisMm,
  type RotatableObjectGeometry,
} from "./unified-object-bounds.ts";

export {
  resolveUnifiedAutoLengthBoundsMm,
  type UnifiedAutoLengthBoundsMm,
  type UnifiedAutoLengthResult,
};

export interface UnifiedAutoLengthOptions {
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly settingsMarginMm?: number | null;
  readonly printablePins?: number;
  readonly minLengthMm?: number;
  readonly maxLengthMm?: number;
  readonly row?: Record<string, string>;
  readonly sequence?: SequenceSpec | null;
  readonly index?: number;
  readonly now?: Date;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly skipAutoFit?: boolean;
  readonly layoutDpi?: number;
}

/** Rotated feed-axis extent (`x` in landscape, `y` in portrait) of a single object in mm. */
export function objectFeedAxisExtentMm(
  obj: RotatableObjectGeometry,
  portrait: boolean,
): { readonly start: number; readonly end: number } {
  const b = computeRotatedBoxBoundsMm(obj);
  const ext = getObjectOccupiedExtentOnAxisMm(b, portrait ? "y" : "x");
  return { start: ext.min, end: ext.max };
}

/**
 * Computes the canonical automatic feed-axis length for `doc` via `resolveEffectiveDocumentLayout`
 * without shifting objects or mutating the document.
 */
export function computeUnifiedAutoLengthMm(
  doc: UnifiedDocument,
  options: UnifiedAutoLengthOptions = {},
): UnifiedAutoLengthResult {
  const resolved = resolveEffectiveDocumentLayout(doc, {
    capabilities: options.capabilities ?? null,
    profile: options.profile ?? null,
    settingsMarginMm: options.settingsMarginMm ?? null,
    printablePins: options.printablePins,
    minLengthMm: options.minLengthMm,
    maxLengthMm: options.maxLengthMm,
    row: options.row,
    sequence: options.sequence,
    index: options.index,
    now: options.now,
    barcodeMetricsById: options.barcodeMetricsById,
    skipAutoFit: options.skipAutoFit,
    layoutDpi: options.layoutDpi,
    allowAutoLength: true,
    forceAutoLength: true,
  });
  if (resolved.autoLength) {
    return resolved.autoLength;
  }
  const portrait = doc.canvas.orientation === "portrait";
  const currentLen = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;
  const bounds = resolveUnifiedAutoLengthBoundsMm(doc, options);
  const leadMm = portrait ? resolved.safeArea.guide.top : resolved.safeArea.guide.left;
  const trailMm = portrait ? resolved.safeArea.guide.bottom : resolved.safeArea.guide.right;
  const lengthMm = Math.min(bounds.maxLengthMm, Math.max(bounds.minLengthMm, currentLen));
  return {
    lengthMm,
    rawLengthMm: currentLen,
    leadMm,
    trailMm,
    minLengthMm: bounds.minLengthMm,
    maxLengthMm: bounds.maxLengthMm,
    outOfUpperBound: currentLen > bounds.maxLengthMm + 1e-9,
  };
}

/**
 * Resolves the effective display/export canvas feed-axis length for an auto-length document
 * via `resolveEffectiveDocumentLayout` without mutating `doc`.
 */
export function resolveEffectiveAutoLengthDocument(
  doc: UnifiedDocument,
  options: UnifiedAutoLengthOptions & {
    readonly allowAutoLength?: boolean;
  } = {},
): UnifiedDocument {
  if (options.allowAutoLength === false || doc.canvas.length_mode !== "auto") return doc;
  const resolved = resolveEffectiveDocumentLayout(doc, {
    ...options,
    allowAutoLength: true,
  });
  if (!resolved.autoLengthApplied) return doc;
  const portrait = doc.canvas.orientation === "portrait";
  const curLen = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;
  const nextLen = portrait
    ? resolved.effectiveDocument.canvas.height_mm
    : resolved.effectiveDocument.canvas.width_mm;
  if (Math.abs(curLen - nextLen) <= 1e-4) return doc;
  return {
    ...doc,
    canvas: resolved.effectiveDocument.canvas,
  };
}
