import {
  type BarcodeSymbologyLike,
  getGroupAncestors,
  isAutoFitActive,
  normalizeBarcodeRotation90,
  solveBarcodeResize,
  type UnifiedCanvasSpec,
  type UnifiedDocument,
  type UnifiedObject,
} from "../../../model/index.ts";
import {
  computeAnchoredTextBoxRect,
  computeRotatedBoxBoundsMm,
  getBarcodeBitmapMetrics,
  normalizeRotationDeg,
  resolveTextResizeModePatch,
  type UnifiedObjectBatchUpdate,
} from "../../../store/index.ts";

export interface GroupBarcodeTransformContext {
  readonly canvas?: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm" | "dpi">;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
}

export interface SelectionBoundsMm {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
}

const MIN_OBJ_SIZE_MM = 0.2;
const round3 = (v: number): number => Math.round(v * 1000) / 1000;

export function computeObjectsBounds(
  objects: readonly UnifiedObject[],
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): SelectionBoundsMm | null {
  if (objects.length === 0) return null;
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const obj of objects) {
    const eff = effectiveObjectsById?.get(obj.id) ?? obj;
    const b = computeRotatedBoxBoundsMm(eff);
    minX = Math.min(minX, b.left);
    minY = Math.min(minY, b.top);
    maxX = Math.max(maxX, b.right);
    maxY = Math.max(maxY, b.bottom);
  }
  return {
    x_mm: minX,
    y_mm: minY,
    width_mm: Math.max(MIN_OBJ_SIZE_MM, maxX - minX),
    height_mm: Math.max(MIN_OBJ_SIZE_MM, maxY - minY),
  };
}

export function buildTranslateUpdates(
  objects: readonly UnifiedObject[],
  dx: number,
  dy: number,
): UnifiedObjectBatchUpdate[] {
  return objects.map((obj) => ({
    id: obj.id,
    patch: {
      x_mm: obj.x_mm + dx,
      y_mm: obj.y_mm + dy,
    },
  }));
}

export function buildScaleBoundsUpdates(
  objects: readonly UnifiedObject[],
  bounds: SelectionBoundsMm,
  nextWidthMm: number,
  nextHeightMm: number,
  barcodeCtx?: GroupBarcodeTransformContext,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): UnifiedObjectBatchUpdate[] {
  const safeW = Math.max(MIN_OBJ_SIZE_MM, nextWidthMm);
  const safeH = Math.max(MIN_OBJ_SIZE_MM, nextHeightMm);
  const sx = bounds.width_mm > 0 ? safeW / bounds.width_mm : 1;
  const sy = bounds.height_mm > 0 ? safeH / bounds.height_mm : 1;
  return objects.map((obj) => {
    const eff = effectiveObjectsById?.get(obj.id) ?? obj;
    if (obj.type === "barcode" && !obj.table_group) {
      const effBarcode = eff.type === "barcode" ? eff : obj;
      const metrics = getBarcodeBitmapMetrics(obj.id);
      const canvas = barcodeCtx?.canvas ?? {
        width_mm: Math.max(safeW + bounds.x_mm, 200),
        height_mm: Math.max(safeH + bounds.y_mm, 200),
        dpi: metrics?.headDpi ?? 360,
      };
      const headDpi = barcodeCtx?.headDpi ?? metrics?.headDpi ?? Math.max(72, canvas.dpi || 360);
      const feedDpi = barcodeCtx?.feedDpi ?? metrics?.feedDpi ?? headDpi;
      const cx = bounds.x_mm + (effBarcode.x_mm + effBarcode.width_mm / 2 - bounds.x_mm) * sx;
      const cy = bounds.y_mm + (effBarcode.y_mm + effBarcode.height_mm / 2 - bounds.y_mm) * sy;
      const solved = solveBarcodeResize(
        effBarcode,
        metrics,
        {
          widthMm: Math.max(MIN_OBJ_SIZE_MM, effBarcode.width_mm * sx),
          heightMm: Math.max(MIN_OBJ_SIZE_MM, effBarcode.height_mm * sy),
          changeWidth: Math.abs(sx - 1) > 1e-4,
          changeHeight: Math.abs(sy - 1) > 1e-4,
          centerMm: { x_mm: cx, y_mm: cy },
        },
        {
          canvas,
          headDpi,
          feedDpi,
          barcodeTypes: barcodeCtx?.barcodeTypes,
        },
      );
      return { id: obj.id, patch: { ...solved } };
    }
    const nextW = Math.max(MIN_OBJ_SIZE_MM, eff.width_mm * sx);
    const nextH = Math.max(MIN_OBJ_SIZE_MM, eff.height_mm * sy);
    const textModePatch =
      obj.type === "text" || obj.type === "datetime"
        ? resolveTextResizeModePatch(obj, {
            widthChanged: Math.abs(sx - 1) > 1e-4 && Math.abs(nextW - eff.width_mm) >= 0.005,
            heightChanged: Math.abs(sy - 1) > 1e-4 && Math.abs(nextH - eff.height_mm) >= 0.005,
          })
        : {};
    return {
      id: obj.id,
      patch: {
        x_mm: bounds.x_mm + (eff.x_mm - bounds.x_mm) * sx,
        y_mm: bounds.y_mm + (eff.y_mm - bounds.y_mm) * sy,
        width_mm: nextW,
        height_mm: nextH,
        ...textModePatch,
      },
    };
  });
}

export function buildRotateAroundBoundsUpdates(
  objects: readonly UnifiedObject[],
  bounds: SelectionBoundsMm,
  deltaDeg: number,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): UnifiedObjectBatchUpdate[] {
  const hasBarcode = objects.some((o) => o.type === "barcode");
  const effectiveDelta = hasBarcode ? Math.round(deltaDeg / 90) * 90 : deltaDeg;
  const rad = (effectiveDelta * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const cx = bounds.x_mm + bounds.width_mm / 2;
  const cy = bounds.y_mm + bounds.height_mm / 2;

  return objects.map((obj) => {
    const eff = effectiveObjectsById?.get(obj.id) ?? obj;
    const effCx = eff.x_mm + eff.width_mm / 2;
    const effCy = eff.y_mm + eff.height_mm / 2;
    const ox = effCx - cx;
    const oy = effCy - cy;
    const targetCx = cx + ox * cos - oy * sin;
    const targetCy = cy + ox * sin + oy * cos;
    const nextRot =
      obj.type === "barcode"
        ? normalizeBarcodeRotation90(obj.rotation_deg + effectiveDelta)
        : normalizeRotationDeg(obj.rotation_deg + effectiveDelta);

    if (isAutoFitActive(obj)) {
      return {
        id: obj.id,
        patch: {
          x_mm: round3(obj.x_mm + (targetCx - effCx)),
          y_mm: round3(obj.y_mm + (targetCy - effCy)),
          rotation_deg: nextRot,
        },
      };
    }

    if (obj.type === "text" || obj.type === "datetime") {
      const anchored = computeAnchoredTextBoxRect(
        { ...obj, rotation_deg: nextRot },
        eff.width_mm,
        eff.height_mm,
      );
      const anchoredCx = anchored.x_mm + anchored.width_mm / 2;
      const anchoredCy = anchored.y_mm + anchored.height_mm / 2;
      return {
        id: obj.id,
        patch: {
          x_mm: round3(obj.x_mm + (targetCx - anchoredCx)),
          y_mm: round3(obj.y_mm + (targetCy - anchoredCy)),
          rotation_deg: nextRot,
        },
      };
    }

    return {
      id: obj.id,
      patch: {
        x_mm: round3(obj.x_mm + (targetCx - effCx)),
        y_mm: round3(obj.y_mm + (targetCy - effCy)),
        rotation_deg: nextRot,
      },
    };
  });
}

export function buildFitToPrintAreaUpdates(
  objects: readonly UnifiedObject[],
  canvas: UnifiedCanvasSpec,
  barcodeCtx?: Omit<GroupBarcodeTransformContext, "canvas">,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): UnifiedObjectBatchUpdate[] {
  const bounds = computeObjectsBounds(objects, effectiveObjectsById);
  if (!bounds) return [];
  const safeX = canvas.margins_mm.left;
  const safeY = canvas.margins_mm.top;
  const safeW = Math.max(
    MIN_OBJ_SIZE_MM,
    canvas.width_mm - canvas.margins_mm.left - canvas.margins_mm.right,
  );
  const safeH = Math.max(
    MIN_OBJ_SIZE_MM,
    canvas.height_mm - canvas.margins_mm.top - canvas.margins_mm.bottom,
  );
  const scale = Math.min(safeW / bounds.width_mm, safeH / bounds.height_mm);
  const targetW = bounds.width_mm * scale;
  const targetH = bounds.height_mm * scale;
  const offsetX = safeX + (safeW - targetW) / 2;
  const offsetY = safeY + (safeH - targetH) / 2;

  return objects.map((obj) => {
    const eff = effectiveObjectsById?.get(obj.id) ?? obj;
    if (obj.type === "barcode" && !obj.table_group) {
      const effBarcode = eff.type === "barcode" ? eff : obj;
      const metrics = getBarcodeBitmapMetrics(obj.id);
      const headDpi = barcodeCtx?.headDpi ?? metrics?.headDpi ?? Math.max(72, canvas.dpi || 360);
      const feedDpi = barcodeCtx?.feedDpi ?? metrics?.feedDpi ?? headDpi;
      const cx = offsetX + (effBarcode.x_mm + effBarcode.width_mm / 2 - bounds.x_mm) * scale;
      const cy = offsetY + (effBarcode.y_mm + effBarcode.height_mm / 2 - bounds.y_mm) * scale;
      const solved = solveBarcodeResize(
        effBarcode,
        metrics,
        {
          widthMm: Math.max(MIN_OBJ_SIZE_MM, effBarcode.width_mm * scale),
          heightMm: Math.max(MIN_OBJ_SIZE_MM, effBarcode.height_mm * scale),
          changeWidth: true,
          changeHeight: true,
          centerMm: { x_mm: cx, y_mm: cy },
        },
        {
          canvas,
          headDpi,
          feedDpi,
          barcodeTypes: barcodeCtx?.barcodeTypes,
          maxBoundsMm: { width_mm: safeW, height_mm: safeH },
        },
      );
      return { id: obj.id, patch: { ...solved } };
    }
    const nextW = Math.max(MIN_OBJ_SIZE_MM, eff.width_mm * scale);
    const nextH = Math.max(MIN_OBJ_SIZE_MM, eff.height_mm * scale);
    const textModePatch =
      obj.type === "text" || obj.type === "datetime"
        ? resolveTextResizeModePatch(obj, {
            widthChanged: Math.abs(scale - 1) > 1e-4 && Math.abs(nextW - eff.width_mm) >= 0.005,
            heightChanged: Math.abs(scale - 1) > 1e-4 && Math.abs(nextH - eff.height_mm) >= 0.005,
          })
        : {};
    return {
      id: obj.id,
      patch: {
        x_mm: offsetX + (eff.x_mm - bounds.x_mm) * scale,
        y_mm: offsetY + (eff.y_mm - bounds.y_mm) * scale,
        width_mm: nextW,
        height_mm: nextH,
        ...textModePatch,
      },
    };
  });
}

export function countRigidSelectionUnits(
  doc: Pick<UnifiedDocument, "groups">,
  objects: readonly UnifiedObject[],
): number {
  const keys = new Set<string>();
  for (const obj of objects) {
    const topGroup = obj.parent_id
      ? (getGroupAncestors(doc.groups, obj.parent_id).at(-1)?.id ?? obj.parent_id)
      : null;
    const key = topGroup
      ? `g:${topGroup}`
      : obj.table_group
        ? `t:${obj.table_group}`
        : `o:${obj.id}`;
    keys.add(key);
  }
  return keys.size;
}
