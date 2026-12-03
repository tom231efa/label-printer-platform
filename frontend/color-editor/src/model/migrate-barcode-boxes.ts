import type { UnifiedDocument } from "./unified-schema.ts";

/**
 * Legacy v1/v2 barcode field sanitizer applied only when migrating pre-v3 documents.
 * Valid v3 documents are never mutated on open; device-DPI bitmap dimensions live strictly
 * in runtime effective layout (`resolveEffectiveDocumentLayout`).
 */
export function normalizeBarcodeObjectsInDocument(doc: UnifiedDocument): {
  readonly document: UnifiedDocument;
  readonly changed: boolean;
} {
  let changed = false;
  const nextObjects = doc.objects.map((obj) => {
    if (obj.type !== "barcode") return obj;
    const needsFlipFix = obj.flip_x || obj.flip_y;
    const clampedScale = Number.isFinite(obj.scale)
      ? Math.max(1, Math.min(8, Math.round(obj.scale)))
      : 3;
    const clampedHeight = Number.isFinite(obj.bar_height)
      ? Math.max(8, Math.min(1000, Math.round(obj.bar_height)))
      : 60;
    const needsMetricFix = clampedScale !== obj.scale || clampedHeight !== obj.bar_height;
    if (!needsFlipFix && !needsMetricFix) return obj;
    changed = true;
    return {
      ...obj,
      flip_x: false,
      flip_y: false,
      scale: clampedScale,
      bar_height: clampedHeight,
    };
  });
  if (!changed) return { document: doc, changed: false };
  return {
    document: { ...doc, objects: nextObjects },
    changed: true,
  };
}
