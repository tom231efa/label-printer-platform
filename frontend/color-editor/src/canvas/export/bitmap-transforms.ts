/**
 * Pure Canvas2D bitmap orientation & mirror transforms shared across monochrome and color export
 * pipelines so portrait-rotated labels remain 1:1 pixel-aligned with the editor canvas regardless
 * of whether mirroring runs in the frontend bitmap or in the printer protocol backend.
 */
import { createOffscreenCanvas } from "../image-processing.ts";

/** Flips a Canvas2D bitmap vertically in place (`(x, y) -> (x, height - 1 - y)`). */
export function flipCanvasVerticalInPlace(canvas: HTMLCanvasElement): void {
  const { width, height } = canvas;
  if (width <= 0 || height <= 0) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const buffer = createOffscreenCanvas(width, height);
  if (!buffer) return;
  buffer.getContext("2d")?.drawImage(canvas, 0, 0);
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, width, height);
  ctx.translate(0, height);
  ctx.scale(1, -1);
  ctx.drawImage(buffer, 0, 0);
  ctx.restore();
}

/** Rotates a Canvas2D bitmap 180° in place (`(x, y) -> (width - 1 - x, height - 1 - y)`). */
export function rotateCanvas180InPlace(canvas: HTMLCanvasElement): void {
  const { width, height } = canvas;
  if (width <= 0 || height <= 0) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const buffer = createOffscreenCanvas(width, height);
  if (!buffer) return;
  buffer.getContext("2d")?.drawImage(canvas, 0, 0);
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, width, height);
  ctx.translate(width, height);
  ctx.rotate(Math.PI);
  ctx.drawImage(buffer, 0, 0);
  ctx.restore();
}

/** Flips a flat `width * height` mask array vertically (`(x, y) -> (x, height - 1 - y)`). */
export function flipMaskVertical(mask: Uint8Array, width: number, height: number): Uint8Array {
  const out = new Uint8Array(mask.length);
  for (let py = 0; py < height; py += 1) {
    const srcOff = py * width;
    const dstOff = (height - 1 - py) * width;
    for (let px = 0; px < width; px += 1) {
      out[dstOff + px] = mask[srcOff + px] ?? 0;
    }
  }
  return out;
}

/** Rotates a flat `width * height` mask array 180° (`(x, y) -> (width - 1 - x, height - 1 - y)`). */
export function rotateMask180(mask: Uint8Array, width: number, height: number): Uint8Array {
  const out = new Uint8Array(mask.length);
  for (let py = 0; py < height; py += 1) {
    const srcOff = py * width;
    const dstOff = (height - 1 - py) * width;
    for (let px = 0; px < width; px += 1) {
      out[dstOff + (width - 1 - px)] = mask[srcOff + px] ?? 0;
    }
  }
  return out;
}

/**
 * Rotates a PNG `Blob` 90° counter-clockwise (used for portrait bicolor pages when the backend
 * applies horizontal mirroring, so `FlipX(R_-90(canvas)) == R_+90(FlipX(canvas))`).
 */
export async function rotatePngBlob90Ccw(
  blob: Blob,
  canvasToBlob: (canvas: HTMLCanvasElement) => Promise<Blob>,
): Promise<Blob> {
  const url = URL.createObjectURL(blob);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error("PNG_ROTATE_LOAD_FAILED"));
      el.src = url;
    });
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalHeight || img.height;
    canvas.height = img.naturalWidth || img.width;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
    ctx.translate(0, canvas.height);
    ctx.rotate(-Math.PI / 2);
    ctx.drawImage(img, 0, 0);
    return await canvasToBlob(canvas);
  } finally {
    URL.revokeObjectURL(url);
  }
}
