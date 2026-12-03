import type { TrimShape } from "../model/index.ts";

export interface Point2D {
  readonly x: number;
  readonly y: number;
}

export interface ClipPathContext {
  beginPath(): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  bezierCurveTo(cp1x: number, cp1y: number, cp2x: number, cp2y: number, x: number, y: number): void;
  quadraticCurveTo(cpx: number, cpy: number, x: number, y: number): void;
  ellipse(
    x: number,
    y: number,
    radiusX: number,
    radiusY: number,
    rotation: number,
    startAngle: number,
    endAngle: number,
  ): void;
  rect(x: number, y: number, w: number, h: number): void;
  closePath(): void;
}

export function getStarPolygonPoints(
  width: number,
  height: number,
  spikes: number,
  innerRatio: number,
): Point2D[] {
  const cx = width / 2;
  const cy = height / 2;
  const rx = width / 2;
  const ry = height / 2;
  const count = spikes * 2;
  const points: Point2D[] = [];
  for (let i = 0; i < count; i++) {
    const angle = -Math.PI / 2 + (i * Math.PI) / spikes;
    const scale = i % 2 === 0 ? 1 : innerRatio;
    points.push({
      x: cx + Math.cos(angle) * rx * scale,
      y: cy + Math.sin(angle) * ry * scale,
    });
  }
  return points;
}

export function getZigzagPolygonPoints(width: number, height: number): Point2D[] {
  const tooth = Math.max(2, Math.min(width, height) * 0.08);
  const stepsX = Math.max(4, Math.round(width / (tooth * 2)));
  const stepsY = Math.max(4, Math.round(height / (tooth * 2)));
  const dx = width / stepsX;
  const dy = height / stepsY;
  const pts: Point2D[] = [];

  // Top edge (left to right)
  for (let i = 0; i < stepsX; i++) {
    pts.push({ x: i * dx, y: 0 });
    pts.push({ x: (i + 0.5) * dx, y: tooth });
  }
  // Right edge (top to bottom)
  for (let i = 0; i < stepsY; i++) {
    pts.push({ x: width, y: i * dy });
    pts.push({ x: width - tooth, y: (i + 0.5) * dy });
  }
  // Bottom edge (right to left)
  for (let i = stepsX; i > 0; i--) {
    pts.push({ x: i * dx, y: height });
    pts.push({ x: (i - 0.5) * dx, y: height - tooth });
  }
  // Left edge (bottom to top)
  for (let i = stepsY; i > 0; i--) {
    pts.push({ x: 0, y: i * dy });
    pts.push({ x: tooth, y: (i - 0.5) * dy });
  }
  return pts;
}

export function getBannerPolygonPoints(width: number, height: number): Point2D[] {
  const notch = Math.min(width * 0.16, height * 0.45);
  return [
    { x: 0, y: 0 },
    { x: width, y: 0 },
    { x: width - notch, y: height / 2 },
    { x: width, y: height },
    { x: 0, y: height },
    { x: notch, y: height / 2 },
  ];
}

function tracePolygon(ctx: ClipPathContext, points: readonly Point2D[]): void {
  const first = points[0];
  if (!first) return;
  ctx.moveTo(first.x, first.y);
  for (let i = 1; i < points.length; i++) {
    const pt = points[i];
    if (pt) ctx.lineTo(pt.x, pt.y);
  }
  ctx.closePath();
}

function traceScalloped(ctx: ClipPathContext, width: number, height: number, lobes = 12): void {
  const cx = width / 2;
  const cy = height / 2;
  const innerRx = width * 0.41;
  const innerRy = height * 0.41;
  const outerRx = width * 0.5;
  const outerRy = height * 0.5;
  const step = (Math.PI * 2) / lobes;

  ctx.moveTo(cx + innerRx, cy);
  for (let i = 0; i < lobes; i++) {
    const midAngle = (i + 0.5) * step;
    const endAngle = (i + 1) * step;
    const ctrlX = cx + Math.cos(midAngle) * outerRx * 1.12;
    const ctrlY = cy + Math.sin(midAngle) * outerRy * 1.12;
    const endX = cx + Math.cos(endAngle) * innerRx;
    const endY = cy + Math.sin(endAngle) * innerRy;
    ctx.quadraticCurveTo(ctrlX, ctrlY, endX, endY);
  }
  ctx.closePath();
}

function traceHeart(ctx: ClipPathContext, w: number, h: number): void {
  ctx.moveTo(w * 0.5, h * 0.96);
  ctx.bezierCurveTo(w * 0.04, h * 0.68, w * 0.0, h * 0.28, w * 0.24, h * 0.1);
  ctx.bezierCurveTo(w * 0.38, h * 0.0, w * 0.5, h * 0.14, w * 0.5, h * 0.26);
  ctx.bezierCurveTo(w * 0.5, h * 0.14, w * 0.62, h * 0.0, w * 0.76, h * 0.1);
  ctx.bezierCurveTo(w * 1.0, h * 0.28, w * 0.96, h * 0.68, w * 0.5, h * 0.96);
  ctx.closePath();
}

/**
 * Traces one of the 8 image trim mask silhouettes onto a Canvas 2D or Konva clip context.
 */
export function traceTrimShapePath(
  ctx: ClipPathContext,
  shape: TrimShape,
  width: number,
  height: number,
): void {
  const w = Math.max(0, width);
  const h = Math.max(0, height);
  ctx.beginPath();
  if (w === 0 || h === 0) return;

  switch (shape) {
    case "rectangle":
      ctx.rect(0, 0, w, h);
      return;
    case "ellipse":
      ctx.ellipse(w / 2, h / 2, w / 2, h / 2, 0, 0, Math.PI * 2);
      ctx.closePath();
      return;
    case "heart":
      traceHeart(ctx, w, h);
      return;
    case "star":
      tracePolygon(ctx, getStarPolygonPoints(w, h, 5, 0.44));
      return;
    case "explosion":
      tracePolygon(ctx, getStarPolygonPoints(w, h, 12, 0.68));
      return;
    case "scalloped":
      traceScalloped(ctx, w, h, 12);
      return;
    case "zigzagged":
      tracePolygon(ctx, getZigzagPolygonPoints(w, h));
      return;
    case "banner":
      tracePolygon(ctx, getBannerPolygonPoints(w, h));
      return;
  }
}

/**
 * Samples representative outline points for a trim shape inside [0, width] x [0, height].
 * Useful for hit/bounds verification and pure-Node tests.
 */
export function sampleTrimShapeOutline(shape: TrimShape, width: number, height: number): Point2D[] {
  const w = Math.max(0, width);
  const h = Math.max(0, height);
  if (w === 0 || h === 0) return [];

  switch (shape) {
    case "rectangle":
      return [
        { x: 0, y: 0 },
        { x: w, y: 0 },
        { x: w, y: h },
        { x: 0, y: h },
      ];
    case "ellipse": {
      const pts: Point2D[] = [];
      for (let i = 0; i < 32; i++) {
        const a = (i / 32) * Math.PI * 2;
        pts.push({ x: w / 2 + Math.cos(a) * (w / 2), y: h / 2 + Math.sin(a) * (h / 2) });
      }
      return pts;
    }
    case "heart":
      return [
        { x: w * 0.5, y: h * 0.96 },
        { x: w * 0.04, y: h * 0.4 },
        { x: w * 0.24, y: h * 0.1 },
        { x: w * 0.5, y: h * 0.26 },
        { x: w * 0.76, y: h * 0.1 },
        { x: w * 0.96, y: h * 0.4 },
      ];
    case "star":
      return getStarPolygonPoints(w, h, 5, 0.44);
    case "explosion":
      return getStarPolygonPoints(w, h, 12, 0.68);
    case "scalloped":
      return getStarPolygonPoints(w, h, 12, 0.82);
    case "zigzagged":
      return getZigzagPolygonPoints(w, h);
    case "banner":
      return getBannerPolygonPoints(w, h);
  }
}
