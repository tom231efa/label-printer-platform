/**
 * Low-level Canvas 2D path tracing, diagonal hatch clipping, and shared cut-line
 * drawing delegation used by `label-shape-drawing.ts`.
 */

import type { ManualCutLineItem, ResolvedFolderTabMm } from "../../model/index.ts";
import { mmToStagePx } from "../coordinates.ts";
import { drawCutLines, traceRoundedRectSubpath } from "../export/cut-line-render.ts";

export { traceRoundedRectSubpath };

export function traceFolderTabPath(
  ctx: CanvasRenderingContext2D,
  tab: ResolvedFolderTabMm,
  pxPerMm: number,
): void {
  const x = mmToStagePx(tab.rect.xMm, pxPerMm);
  const y = mmToStagePx(tab.rect.yMm, pxPerMm);
  const w = mmToStagePx(tab.rect.widthMm, pxPerMm);
  const h = mmToStagePx(tab.rect.heightMm, pxPerMm);
  const r = Math.max(0, Math.min(mmToStagePx(tab.cornerRadiusMm, pxPerMm), w / 2, h / 2));
  const rTL = tab.canvasSide === "top" || tab.canvasSide === "left" ? r : 0;
  const rTR = tab.canvasSide === "top" || tab.canvasSide === "right" ? r : 0;
  const rBR = tab.canvasSide === "bottom" || tab.canvasSide === "right" ? r : 0;
  const rBL = tab.canvasSide === "bottom" || tab.canvasSide === "left" ? r : 0;
  ctx.moveTo(x + rTL, y);
  ctx.lineTo(x + w - rTR, y);
  if (rTR > 0) ctx.arcTo(x + w, y, x + w, y + rTR, rTR);
  ctx.lineTo(x + w, y + h - rBR);
  if (rBR > 0) ctx.arcTo(x + w, y + h, x + w - rBR, y + h, rBR);
  ctx.lineTo(x + rBL, y + h);
  if (rBL > 0) ctx.arcTo(x, y + h, x, y + h - rBL, rBL);
  ctx.lineTo(x, y + rTL);
  if (rTL > 0) ctx.arcTo(x, y, x + rTL, y, rTL);
  ctx.closePath();
}

export function drawClippedDiagonalHatch(
  ctx: CanvasRenderingContext2D,
  traceClip: () => void,
  bounds: { readonly x: number; readonly y: number; readonly w: number; readonly h: number },
  spacingPx: number,
  strokeStyle: string,
  lineWidth: number,
): void {
  if (bounds.w <= 0 || bounds.h <= 0 || spacingPx <= 0) return;
  ctx.save();
  ctx.beginPath();
  traceClip();
  ctx.clip();
  ctx.strokeStyle = strokeStyle;
  ctx.lineWidth = lineWidth;
  ctx.setLineDash([]);
  ctx.beginPath();
  const diag = bounds.w + bounds.h;
  for (let d = -bounds.h; d <= diag; d += spacingPx) {
    ctx.moveTo(bounds.x + d, bounds.y);
    ctx.lineTo(bounds.x + d - bounds.h, bounds.y + bounds.h);
  }
  ctx.stroke();
  ctx.restore();
}

export function drawManualCutLines(
  ctx: CanvasRenderingContext2D,
  cutLines: readonly ManualCutLineItem[],
  canvasWidthMm: number,
  mirrorOutput: boolean,
  pxPerMm: number,
  invZoom: number,
  darkSurface = false,
): void {
  drawCutLines(ctx, cutLines, {
    canvasWidthMm,
    mirrorOutput,
    pxPerMm,
    invZoom,
    darkSurface,
  });
}
