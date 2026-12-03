import {
  isAutoFitActive,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  computeAnchoredTextBoxRect,
  getAutoSizedTextAxes,
  resolveTextResizeModePatch,
} from "../../store/index.ts";
import type {
  UnifiedObjectBatchUpdate,
  UnifiedObjectTransformPatch,
} from "./unified-stage-helpers.ts";

const MIN_TEXT_RESIZE_MM = 1;
const SCALE_EPS = 1e-4;
const SIZE_DELTA_EPS_MM = 0.005;

const round3 = (v: number): number => Math.round(v * 1000) / 1000;

/**
 * Returns the preview object used during an active Konva Transformer resize so mid-drag
 * rendering immediately matches the post-drag mode without stretching glyphs.
 */
export function resolveLivePreviewTextObject<T extends UnifiedTextObject | UnifiedDateTimeObject>(
  obj: T,
  scale: { readonly absScaleX: number; readonly absScaleY: number },
): T {
  const widthChanged = Math.abs(scale.absScaleX - 1) > SCALE_EPS;
  const heightChanged = Math.abs(scale.absScaleY - 1) > SCALE_EPS;
  if (!widthChanged && !heightChanged) return obj;
  const patch = resolveTextResizeModePatch(obj, { widthChanged, heightChanged });
  if (Object.keys(patch).length === 0) return obj;
  return { ...obj, ...patch };
}

/**
 * Builds the store update patch for a text/datetime object at the end of a Konva Transformer drag.
 * Only mutates box geometry and text-box mode; never alters `font_size_mm`, `text_scale_x`,
 * or `text_scale_y`.
 */
export function buildTextTransformUpdate(params: {
  readonly obj: UnifiedTextObject | UnifiedDateTimeObject;
  readonly baseWidthMm: number;
  readonly baseHeightMm: number;
  readonly scaleX: number;
  readonly scaleY: number;
  readonly centerXMm: number;
  readonly centerYMm: number;
  readonly startCenterXMm?: number;
  readonly startCenterYMm?: number;
  readonly rotationDeg: number;
  readonly isSingleSelection: boolean;
  readonly activeAnchor: string | null;
}): UnifiedObjectBatchUpdate {
  const {
    obj,
    baseWidthMm,
    baseHeightMm,
    scaleX,
    scaleY,
    centerXMm,
    centerYMm,
    startCenterXMm,
    startCenterYMm,
    rotationDeg,
    isSingleSelection,
    activeAnchor,
  } = params;

  const safeScaleX = Math.max(0.01, Math.abs(scaleX));
  const safeScaleY = Math.max(0.01, Math.abs(scaleY));
  const isRotater = activeAnchor === "rotater";

  const candidateW = Math.max(MIN_TEXT_RESIZE_MM, baseWidthMm * safeScaleX);
  const candidateH = Math.max(MIN_TEXT_RESIZE_MM, baseHeightMm * safeScaleY);
  const widthChanged =
    !isRotater &&
    Math.abs(safeScaleX - 1) > SCALE_EPS &&
    Math.abs(candidateW - baseWidthMm) >= SIZE_DELTA_EPS_MM;
  const heightChanged =
    !isRotater &&
    Math.abs(safeScaleY - 1) > SCALE_EPS &&
    Math.abs(candidateH - baseHeightMm) >= SIZE_DELTA_EPS_MM;

  if (!widthChanged && !heightChanged) {
    if (isAutoFitActive(obj)) {
      if (isSingleSelection) {
        return {
          id: obj.id,
          patch: { rotation_deg: rotationDeg },
        };
      }
      // For multi-select pure rotation of auto-fit text, apply only the center displacement so
      // `auto_fit_anchor` tracks the new visible center without baking effective width/height.
      const nextX =
        startCenterXMm !== undefined && Number.isFinite(startCenterXMm)
          ? round3(obj.x_mm + (centerXMm - startCenterXMm))
          : round3(centerXMm - obj.width_mm / 2);
      const nextY =
        startCenterYMm !== undefined && Number.isFinite(startCenterYMm)
          ? round3(obj.y_mm + (centerYMm - startCenterYMm))
          : round3(centerYMm - obj.height_mm / 2);
      return {
        id: obj.id,
        patch: {
          x_mm: nextX,
          y_mm: nextY,
          rotation_deg: rotationDeg,
        },
      };
    }

    // For free-size or anchored text, preserve the effective visible center at `rotationDeg`
    // without mutating stored design width/height or font size (Blocker 6 / Principle 3).
    const anchored = computeAnchoredTextBoxRect(
      { ...obj, rotation_deg: rotationDeg },
      baseWidthMm,
      baseHeightMm,
    );
    const anchoredCx = anchored.x_mm + anchored.width_mm / 2;
    const anchoredCy = anchored.y_mm + anchored.height_mm / 2;
    const dx = centerXMm - anchoredCx;
    const dy = centerYMm - anchoredCy;
    if (isSingleSelection && Math.abs(dx) <= 1e-4 && Math.abs(dy) <= 1e-4) {
      return {
        id: obj.id,
        patch: { rotation_deg: rotationDeg },
      };
    }
    return {
      id: obj.id,
      patch: {
        x_mm: round3(obj.x_mm + dx),
        y_mm: round3(obj.y_mm + dy),
        rotation_deg: rotationDeg,
      },
    };
  }

  const modePatch = resolveTextResizeModePatch(obj, { widthChanged, heightChanged });
  const effectiveAfter = { ...obj, ...modePatch };
  const remainingAutoAxes = getAutoSizedTextAxes(effectiveAfter);

  const commitWidth = widthChanged || !remainingAutoAxes.width;
  const commitHeight = heightChanged || !remainingAutoAxes.height;
  const finalW = commitWidth ? candidateW : baseWidthMm;
  const finalH = commitHeight ? candidateH : baseHeightMm;

  const patch: UnifiedObjectTransformPatch = {
    x_mm: round3(centerXMm - finalW / 2),
    y_mm: round3(centerYMm - finalH / 2),
    rotation_deg: rotationDeg,
    ...modePatch,
    ...(commitWidth ? { width_mm: round3(finalW) } : {}),
    ...(commitHeight ? { height_mm: round3(finalH) } : {}),
  };

  return { id: obj.id, patch };
}
