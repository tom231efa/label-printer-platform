import type {
  LabelShapeKind,
  ManualCutLineItem,
  UnifiedCanvasSpec,
  UnifiedColorMode,
} from "../../../model/index.ts";
import type { PrintModeProfile } from "../../../shared-mono/index.ts";

export const DEFAULT_REGULAR_CUT_INTERVAL_MM = 25.4;

const CONTINUOUS_SHAPE_KINDS: ReadonlySet<string> = new Set([
  "continuous",
  "tube",
  "self_laminating",
]);

export function isContinuousCutLineEligible(params: {
  readonly colorMode: UnifiedColorMode;
  readonly profile?: PrintModeProfile | null;
  readonly effectiveShapeKind: LabelShapeKind | null;
  readonly fixedLength: boolean;
}): boolean {
  const { colorMode, profile, effectiveShapeKind, fixedLength } = params;
  if (colorMode === "full_color") return false;
  if (effectiveShapeKind !== null && !CONTINUOUS_SHAPE_KINDS.has(effectiveShapeKind)) {
    return false;
  }
  if (!profile) {
    return true;
  }
  if (profile.upright_bitmap) {
    return profile.media_shape === "continuous";
  }
  if (fixedLength) return false;
  if (profile.media_shape != null && !CONTINUOUS_SHAPE_KINDS.has(profile.media_shape)) {
    return false;
  }
  return true;
}

export function isContinuousFeedAxisY(
  canvas: Pick<UnifiedCanvasSpec, "orientation">,
  uprightBitmap: boolean,
): boolean {
  return uprightBitmap || canvas.orientation === "portrait";
}

export function getContinuousFeedSpanMm(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  feedAxisY: boolean,
): number {
  return feedAxisY ? canvas.height_mm : canvas.width_mm;
}

export function getContinuousCrossSpanMm(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  feedAxisY: boolean,
): number {
  return feedAxisY ? canvas.width_mm : canvas.height_mm;
}

export function getContinuousMinSpacingMm(
  canvas: Pick<UnifiedCanvasSpec, "margins_mm">,
  feedAxisY: boolean,
): number {
  const lead = feedAxisY ? canvas.margins_mm.top : canvas.margins_mm.left;
  const trail = feedAxisY ? canvas.margins_mm.bottom : canvas.margins_mm.right;
  return Math.max(1, Number((lead + trail + 1).toFixed(1)));
}

export function getDefaultCustomCutPositionMm(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  feedAxisY: boolean,
): number {
  const feedSpan = getContinuousFeedSpanMm(canvas, feedAxisY);
  const crossSpan = getContinuousCrossSpanMm(canvas, feedAxisY);
  const raw = Math.min(feedSpan / 2, crossSpan * 3);
  return Math.max(1, Number(raw.toFixed(1)));
}

export function makeCrossWebCutLine(
  id: string,
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  posMm: number,
  feedAxisY: boolean,
): ManualCutLineItem {
  const pos = Number(posMm.toFixed(3));
  if (feedAxisY) {
    return {
      id,
      shape: "line",
      x_mm: 0,
      y_mm: pos,
      width_mm: Number(canvas.width_mm.toFixed(3)),
      height_mm: 0,
    };
  }
  return {
    id,
    shape: "line",
    x_mm: pos,
    y_mm: 0,
    width_mm: 0,
    height_mm: Number(canvas.height_mm.toFixed(3)),
  };
}

export function buildRegularCutLines(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm" | "margins_mm">,
  intervalMm: number,
  feedAxisY: boolean,
): { readonly ok: true; readonly items: ManualCutLineItem[] } | { readonly ok: false } {
  const feedSpan = getContinuousFeedSpanMm(canvas, feedAxisY);
  const minSpacing = getContinuousMinSpacingMm(canvas, feedAxisY);
  if (!Number.isFinite(intervalMm) || intervalMm < minSpacing || intervalMm >= feedSpan - 0.5) {
    return { ok: false };
  }
  const items: ManualCutLineItem[] = [];
  const maxSteps = 200;
  for (let step = 1; step <= maxSteps; step += 1) {
    const pos = Number((intervalMm * step).toFixed(3));
    if (pos >= feedSpan - 0.5) break;
    items.push(makeCrossWebCutLine(`cut_${String(step)}`, canvas, pos, feedAxisY));
  }
  if (items.length === 0) return { ok: false };
  return { ok: true, items };
}

export function buildCustomCutLine(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm" | "margins_mm">,
  positionMm: number,
  feedAxisY: boolean,
  existing: readonly ManualCutLineItem[],
): { readonly ok: true; readonly item: Omit<ManualCutLineItem, "id"> } | { readonly ok: false } {
  const feedSpan = getContinuousFeedSpanMm(canvas, feedAxisY);
  if (!Number.isFinite(positionMm) || positionMm < 1 || positionMm > feedSpan - 1) {
    return { ok: false };
  }
  const duplicate = existing.some(
    (c) => Math.abs(getContinuousCutLinePositionMm(c, feedAxisY) - positionMm) < 0.5,
  );
  if (duplicate) return { ok: false };
  const built = makeCrossWebCutLine("tmp", canvas, positionMm, feedAxisY);
  const { id: _ignored, ...rest } = built;
  return { ok: true, item: rest };
}

export function getContinuousCutLinePositionMm(
  item: Pick<ManualCutLineItem, "x_mm" | "y_mm">,
  feedAxisY: boolean,
): number {
  return feedAxisY ? item.y_mm : item.x_mm;
}

export function buildContinuousCutLinePositionPatch(
  canvas: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm">,
  positionMm: number,
  feedAxisY: boolean,
): Partial<Omit<ManualCutLineItem, "id">> {
  const feedSpan = getContinuousFeedSpanMm(canvas, feedAxisY);
  const clamped = Math.max(0.5, Math.min(feedSpan - 0.5, Number(positionMm.toFixed(3))));
  return feedAxisY
    ? { x_mm: 0, y_mm: clamped, width_mm: Number(canvas.width_mm.toFixed(3)), height_mm: 0 }
    : { x_mm: clamped, y_mm: 0, width_mm: 0, height_mm: Number(canvas.height_mm.toFixed(3)) };
}
