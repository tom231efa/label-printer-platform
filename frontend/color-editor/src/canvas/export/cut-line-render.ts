/**
 * Single shared Canvas 2D cut-line renderer used across interactive canvas, print preview,
 * color/bicolor print & export pipelines, and monochrome continuous cut-line output.
 *
 * Printable cut lines use a dual-stroke style (solid white underlay + flat-cap black dashed
 * overlay at 0.50 pt / [2w, 2w]) so they remain crisp on both light and dark label surfaces.
 */

import type { ManualCutLineItem } from "../../model/index.ts";
import { mmToStagePx } from "../coordinates.ts";

/** Canonical printable cut-line stroke width in typographic points (0.50 pt). */
export const CUT_LINE_WIDTH_PT = 0.5;
/** Canonical printable cut-line stroke width in millimetres (~0.1764 mm). */
export const CUT_LINE_WIDTH_MM = (CUT_LINE_WIDTH_PT * 25.4) / 72;

export interface DrawCutLinesOptions {
  readonly canvasWidthMm: number;
  readonly mirrorOutput?: boolean;
  readonly pxPerMm: number;
  readonly invZoom?: number;
  /** True when rasterizing for print or file export (uses exact physical stroke width). */
  readonly forOutput?: boolean;
  /** True to skip non-printable (`printable === false`) guide-only cut lines. */
  readonly printableOnly?: boolean;
  /** Surface luminance hint used only for non-printable guide-only strokes on screen. */
  readonly darkSurface?: boolean;
  /**
   * True when the caller's transform (e.g. a Konva Group) already positions and rotates
   * the item at local `(0, 0)` with size `(w, h)`.
   */
  readonly localOrigin?: boolean;
}

export function isCutLinePrintable(item: ManualCutLineItem): boolean {
  return item.printable !== false;
}

export function isValidCutLineGeometry(item: ManualCutLineItem): boolean {
  return (
    [item.x_mm, item.y_mm, item.width_mm, item.height_mm].every(Number.isFinite) &&
    item.width_mm >= 0 &&
    item.height_mm >= 0
  );
}

export function resolveCutLineStrokeWidthPx(
  pxPerMm: number,
  invZoom = 1,
  forOutput = false,
): number {
  const physical = CUT_LINE_WIDTH_MM * Math.max(0.1, pxPerMm);
  if (forOutput) {
    return Math.max(1, physical);
  }
  return Math.max(1.25 * Math.max(0.05, invZoom), physical);
}

export function resolveCutLineDashPx(strokeWidthPx: number): [number, number] {
  const dash = strokeWidthPx * 2;
  return [dash, dash];
}

export function traceRoundedRectSubpath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  const r = Math.max(0, Math.min(radius, w / 2, h / 2));
  if (r <= 1e-4) {
    ctx.rect(x, y, w, h);
    return;
  }
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.arcTo(x + w, y, x + w, y + r, r);
  ctx.lineTo(x + w, y + h - r);
  ctx.arcTo(x + w, y + h, x + w - r, y + h, r);
  ctx.lineTo(x + r, y + h);
  ctx.arcTo(x, y + h, x, y + h - r, r);
  ctx.lineTo(x, y + r);
  ctx.arcTo(x, y, x + r, y, r);
  ctx.closePath();
}

function tracePolygonPath(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  sides: number,
): void {
  for (let i = 0; i < sides; i += 1) {
    const a = (i / sides) * Math.PI * 2;
    const vx = cx + Math.cos(a) * rx;
    const vy = cy + Math.sin(a) * ry;
    if (i === 0) ctx.moveTo(vx, vy);
    else ctx.lineTo(vx, vy);
  }
  ctx.closePath();
}

function traceStarPath(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  points = 5,
): void {
  const total = points * 2;
  for (let i = 0; i < total; i += 1) {
    const a = -Math.PI / 2 + (i / total) * Math.PI * 2;
    const scale = i % 2 === 0 ? 1 : 0.44;
    const vx = cx + Math.cos(a) * rx * scale;
    const vy = cy + Math.sin(a) * ry * scale;
    if (i === 0) ctx.moveTo(vx, vy);
    else ctx.lineTo(vx, vy);
  }
  ctx.closePath();
}

/** Traces one cut-line shape path inside pixel box `(x, y, w, h)`. */
export function traceCutLineShapePath(
  ctx: CanvasRenderingContext2D,
  item: Pick<ManualCutLineItem, "shape" | "width_mm" | "height_mm" | "corner_radius_mm">,
  x: number,
  y: number,
  w: number,
  h: number,
  pxPerMm: number,
): void {
  const cx = x + w / 2;
  const cy = y + h / 2;
  switch (item.shape) {
    case "rectangle":
      ctx.rect(x, y, w, h);
      break;
    case "rounded_rectangle": {
      const r = mmToStagePx(
        item.corner_radius_mm ?? Math.min(item.width_mm, item.height_mm) * 0.15,
        pxPerMm,
      );
      traceRoundedRectSubpath(ctx, x, y, w, h, r);
      break;
    }
    case "circle":
      ctx.ellipse(cx, cy, Math.max(0.5, w / 2), Math.max(0.5, h / 2), 0, 0, Math.PI * 2);
      break;
    case "triangle":
      ctx.moveTo(cx, y);
      ctx.lineTo(x + w, y + h);
      ctx.lineTo(x, y + h);
      ctx.closePath();
      break;
    case "hexagon":
      tracePolygonPath(ctx, cx, cy, w / 2, h / 2, 6);
      break;
    case "star":
      traceStarPath(ctx, cx, cy, w / 2, h / 2, 5);
      break;
    case "line":
      if (w >= h) {
        ctx.moveTo(x, cy);
        ctx.lineTo(x + w, cy);
      } else {
        ctx.moveTo(cx, y);
        ctx.lineTo(cx, y + h);
      }
      break;
  }
}

/** Draws a single cut-line item onto a 2D context using the shared rendering contract. */
export function drawCutLineItem(
  ctx: CanvasRenderingContext2D,
  item: ManualCutLineItem,
  options: DrawCutLinesOptions,
): void {
  if (!isValidCutLineGeometry(item)) return;
  const printable = isCutLinePrintable(item);
  if (options.printableOnly && !printable) return;

  const {
    canvasWidthMm,
    mirrorOutput = false,
    pxPerMm,
    invZoom = 1,
    forOutput = false,
    darkSurface = false,
    localOrigin = false,
  } = options;

  const w = mmToStagePx(item.width_mm, pxPerMm);
  const h = mmToStagePx(item.height_mm, pxPerMm);
  const visXMm = mirrorOutput ? canvasWidthMm - (item.x_mm + item.width_mm) : item.x_mm;
  const x = localOrigin ? 0 : mmToStagePx(visXMm, pxPerMm);
  const y = localOrigin ? 0 : mmToStagePx(item.y_mm, pxPerMm);
  const cx = x + w / 2;
  const cy = y + h / 2;
  const rotDeg = Number.isFinite(item.rotation_deg) ? Number(item.rotation_deg) : 0;
  const effRot = mirrorOutput ? -rotDeg : rotDeg;

  ctx.save();
  if (!localOrigin && Math.abs(effRot) > 1e-6) {
    ctx.translate(cx, cy);
    ctx.rotate((effRot * Math.PI) / 180);
    ctx.translate(-cx, -cy);
  }

  ctx.lineCap = "butt";
  ctx.lineJoin = "miter";

  if (printable) {
    const strokeW = resolveCutLineStrokeWidthPx(pxPerMm, invZoom, forOutput);
    ctx.lineWidth = strokeW;

    // Pass 1: solid white underlay for visibility on dark full-color backgrounds
    ctx.strokeStyle = "#FFFFFF";
    ctx.setLineDash([]);
    ctx.beginPath();
    traceCutLineShapePath(ctx, item, x, y, w, h, pxPerMm);
    ctx.stroke();

    // Pass 2: black dashed overlay with flat-cap [2w, 2w] rhythm
    ctx.strokeStyle = "#000000";
    ctx.setLineDash(resolveCutLineDashPx(strokeW));
    ctx.beginPath();
    traceCutLineShapePath(ctx, item, x, y, w, h, pxPerMm);
    ctx.stroke();
  } else {
    ctx.lineWidth = 1.25 * Math.max(0.05, invZoom);
    ctx.strokeStyle = darkSurface ? "#4ade80" : "#107c10";
    ctx.setLineDash([4 * Math.max(0.05, invZoom), 3 * Math.max(0.05, invZoom)]);
    ctx.beginPath();
    traceCutLineShapePath(ctx, item, x, y, w, h, pxPerMm);
    ctx.stroke();
  }

  ctx.restore();
}

/** Draws a list of cut-line items onto a 2D context. No-ops when empty. */
export function drawCutLines(
  ctx: CanvasRenderingContext2D,
  cutLines: readonly ManualCutLineItem[],
  options: DrawCutLinesOptions,
): void {
  if (cutLines.length === 0) return;
  for (const item of cutLines) {
    drawCutLineItem(ctx, item, options);
  }
}
