import { isAutoFitActive, solveBarcodeResize, type UnifiedObject } from "../../model/index.ts";
import {
  getAllBarcodeBitmapMetrics,
  getBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  type UnifiedEditorStore,
  type UnifiedObjectBatchUpdate,
} from "../../store/index.ts";

/**
 * Computes step-scale (`Ctrl+Shift+>` / `Ctrl+Shift+<`) updates for unlocked non-table objects
 * using the canonical effective per-record layout as geometry input.
 */
export function computeStepScaleUpdates(
  state: UnifiedEditorStore,
  objects: readonly UnifiedObject[],
  factor: number,
): UnifiedObjectBatchUpdate[] {
  const scalable = objects.filter((obj) => !obj.table_group);
  if (scalable.length === 0) return [];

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

  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const obj of scalable) {
    const eff = effLayout.objectsById.get(obj.id)?.effectiveObject ?? obj;
    minX = Math.min(minX, eff.x_mm);
    minY = Math.min(minY, eff.y_mm);
    maxX = Math.max(maxX, eff.x_mm + eff.width_mm);
    maxY = Math.max(maxY, eff.y_mm + eff.height_mm);
  }
  const boxW = maxX - minX;
  const boxH = maxY - minY;
  if (boxW <= 0 || boxH <= 0) return [];

  const nextW = Math.max(0.5, Math.min(1000, boxW * factor));
  const nextH = Math.max(0.5, Math.min(1000, boxH * factor));
  const ratio = Math.min(nextW / boxW, nextH / boxH);
  const cx = minX + boxW / 2;
  const cy = minY + boxH / 2;

  return scalable.map((obj) => {
    const eff = effLayout.objectsById.get(obj.id)?.effectiveObject ?? obj;
    if (obj.type === "barcode") {
      const effBarcode = eff.type === "barcode" ? eff : obj;
      const metrics = getBarcodeBitmapMetrics(obj.id);
      const effCx = effBarcode.x_mm + effBarcode.width_mm / 2;
      const effCy = effBarcode.y_mm + effBarcode.height_mm / 2;
      const solved = solveBarcodeResize(
        effBarcode,
        metrics,
        {
          widthMm: Math.max(0.5, effBarcode.width_mm * ratio),
          heightMm: Math.max(0.5, effBarcode.height_mm * ratio),
          changeWidth: true,
          changeHeight: true,
          centerMm: { x_mm: cx + (effCx - cx) * ratio, y_mm: cy + (effCy - cy) * ratio },
        },
        {
          canvas: doc.canvas,
          headDpi: metrics?.headDpi ?? doc.canvas.dpi,
          feedDpi: metrics?.feedDpi ?? doc.canvas.dpi,
        },
      );
      return { id: obj.id, patch: { ...solved } };
    }
    if (isAutoFitActive(obj)) {
      const effCx = eff.x_mm + eff.width_mm / 2;
      const effCy = eff.y_mm + eff.height_mm / 2;
      return {
        id: obj.id,
        patch: {
          x_mm: Number((obj.x_mm + (cx + (effCx - cx) * ratio - effCx)).toFixed(3)),
          y_mm: Number((obj.y_mm + (cy + (effCy - cy) * ratio - effCy)).toFixed(3)),
        },
      };
    }
    const patch: Record<string, unknown> = {
      x_mm: Number((cx + (eff.x_mm - cx) * ratio).toFixed(3)),
      y_mm: Number((cy + (eff.y_mm - cy) * ratio).toFixed(3)),
      width_mm: Math.max(0.5, Math.min(1000, Number((eff.width_mm * ratio).toFixed(3)))),
      height_mm: Math.max(0.5, Math.min(1000, Number((eff.height_mm * ratio).toFixed(3)))),
    };
    if (obj.type === "text" || obj.type === "datetime") {
      patch.font_size_mm = Math.max(
        0.5,
        Math.min(200, Number((obj.font_size_mm * ratio).toFixed(2))),
      );
    }
    return { id: obj.id, patch };
  });
}
