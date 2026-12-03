// Border-connected solid background removal for image objects (single source for canvas, preview, print, export).
// Pure pixel helper touches no DOM so it is directly testable under Node.

export const DEFAULT_BG_TOLERANCE = 36;
const OPAQUE_ALPHA_MIN = 16;
const MIN_BORDER_COVERAGE = 0.2;
const MAX_CACHE_ENTRIES = 32;

const colorDistSq = (r1, g1, b1, r2, g2, b2) => {
  const dr = r1 - r2;
  const dg = g1 - g2;
  const db = b1 - b2;
  return dr * dr + dg * dg + db * db;
};

const luminance = (r, g, b) => 0.299 * r + 0.587 * g + 0.114 * b;

function collectBorderIndices(width, height) {
  const indices = [];
  for (let x = 0; x < width; x++) indices.push(x);
  if (height > 1) {
    const bottomOffset = (height - 1) * width;
    for (let x = 0; x < width; x++) indices.push(bottomOffset + x);
  }
  for (let y = 1; y < height - 1; y++) {
    indices.push(y * width);
    if (width > 1) indices.push(y * width + (width - 1));
  }
  return indices;
}

function detectBorderBackground(rgba, width, height, borderIndices, tolSq) {
  const opaque = [];
  const buckets = new Map();
  for (const idx of borderIndices) {
    const o = idx * 4;
    if (rgba[o + 3] < OPAQUE_ALPHA_MIN) continue;
    const r = rgba[o], g = rgba[o + 1], b = rgba[o + 2];
    opaque.push([r, g, b]);
    const key = ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4);
    const bucket = buckets.get(key);
    if (bucket) {
      bucket.r += r; bucket.g += g; bucket.b += b; bucket.count++;
    } else {
      buckets.set(key, { r, g, b, count: 1 });
    }
  }
  if (!opaque.length) return null;

  // Evaluate top quantized border clusters plus opaque corner pixels to avoid bin-edge splits.
  const candidates = [...buckets.values()]
    .sort((a, b) => b.count - a.count)
    .slice(0, 6)
    .map((b) => [Math.round(b.r / b.count), Math.round(b.g / b.count), Math.round(b.b / b.count)]);
  const corners = [0, width - 1, (height - 1) * width, height * width - 1];
  for (const idx of corners) {
    const o = idx * 4;
    if (rgba[o + 3] >= OPAQUE_ALPHA_MIN) candidates.push([rgba[o], rgba[o + 1], rgba[o + 2]]);
  }

  let best = null;
  let bestCount = 0;
  let bestLuma = -1;
  for (const [cr, cg, cb] of candidates) {
    let count = 0;
    let sumR = 0, sumG = 0, sumB = 0;
    for (const [r, g, b] of opaque) {
      if (colorDistSq(r, g, b, cr, cg, cb) <= tolSq) {
        count++; sumR += r; sumG += g; sumB += b;
      }
    }
    if (!count) continue;
    const meanR = Math.round(sumR / count);
    const meanG = Math.round(sumG / count);
    const meanB = Math.round(sumB / count);
    const luma = luminance(meanR, meanG, meanB);
    if (count > bestCount || (count === bestCount && luma > bestLuma)) {
      bestCount = count;
      bestLuma = luma;
      best = [meanR, meanG, meanB];
    }
  }

  if (!best || bestCount / opaque.length < MIN_BORDER_COVERAGE) return null;
  return best;
}

/**
 * Removes the dominant border-connected solid background from an RGBA pixel buffer by setting
 * matching connected pixels' alpha to 0. Does not mutate the input buffer.
 */
export function removeBorderBackground(rgba, width, height, { tolerance = DEFAULT_BG_TOLERANCE } = {}) {
  const w = Math.trunc(Number(width));
  const h = Math.trunc(Number(height));
  if (!rgba || w < 1 || h < 1 || rgba.length !== w * h * 4) {
    throw new Error('图像数据无效');
  }
  const out = new Uint8ClampedArray(rgba);
  const tol = Number.isFinite(tolerance) && tolerance >= 0 ? tolerance : DEFAULT_BG_TOLERANCE;
  const tolSq = tol * tol;
  const borderIndices = collectBorderIndices(w, h);
  const bg = detectBorderBackground(out, w, h, borderIndices, tolSq);
  if (!bg) return { data: out, removed: 0, background: null };

  const [bgR, bgG, bgB] = bg;
  const total = w * h;
  const visited = new Uint8Array(total);
  const queue = new Int32Array(total);
  let head = 0;
  let tail = 0;

  const tryEnqueue = (idx) => {
    if (visited[idx]) return;
    const o = idx * 4;
    if (out[o + 3] < OPAQUE_ALPHA_MIN) return;
    if (colorDistSq(out[o], out[o + 1], out[o + 2], bgR, bgG, bgB) > tolSq) return;
    visited[idx] = 1;
    queue[tail++] = idx;
  };

  for (const idx of borderIndices) tryEnqueue(idx);

  let removed = 0;
  while (head < tail) {
    const idx = queue[head++];
    out[idx * 4 + 3] = 0;
    removed++;
    const x = idx % w;
    const y = (idx - x) / w;
    if (x > 0) tryEnqueue(idx - 1);
    if (x + 1 < w) tryEnqueue(idx + 1);
    if (y > 0) tryEnqueue(idx - w);
    if (y + 1 < h) tryEnqueue(idx + w);
  }
  return { data: out, removed, background: bg };
}

const keyedCache = new Map();

/**
 * Returns a cached offscreen canvas containing the cropped region of `image` with its
 * border-connected background keyed to transparent.
 */
export function getKeyedImageCanvas(image, sourceKey, { sx = 0, sy = 0, sw = image.width, sh = image.height } = {}) {
  const imgW = Math.max(1, image.naturalWidth || image.width || 1);
  const imgH = Math.max(1, image.naturalHeight || image.height || 1);
  const rx = Math.min(imgW - 1, Math.max(0, Math.round(sx)));
  const ry = Math.min(imgH - 1, Math.max(0, Math.round(sy)));
  const rw = Math.min(imgW - rx, Math.max(1, Math.round(sw)));
  const rh = Math.min(imgH - ry, Math.max(1, Math.round(sh)));
  const cacheKey = `${sourceKey || ''}|${rx},${ry},${rw},${rh}`;
  if (keyedCache.has(cacheKey)) {
    const hit = keyedCache.get(cacheKey);
    keyedCache.delete(cacheKey);
    keyedCache.set(cacheKey, hit);
    return hit;
  }
  const canvas = document.createElement('canvas');
  canvas.width = rw;
  canvas.height = rh;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  ctx.drawImage(image, rx, ry, rw, rh, 0, 0, rw, rh);
  const imageData = ctx.getImageData(0, 0, rw, rh);
  const keyed = removeBorderBackground(imageData.data, rw, rh);
  if (keyed.removed > 0) {
    imageData.data.set(keyed.data);
    ctx.putImageData(imageData, 0, 0);
  }
  keyedCache.set(cacheKey, canvas);
  if (keyedCache.size > MAX_CACHE_ENTRIES) {
    keyedCache.delete(keyedCache.keys().next().value);
  }
  return canvas;
}
