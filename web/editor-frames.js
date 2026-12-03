// Decorative label frames generated in code. Every style is drawn for this project from rectangles,
// arcs and polygons; corners keep their size at any aspect ratio and repeated edge patterns are spread
// over a whole number of repeats per edge. Geometry is computed in device pixels so lines stay even
// after the 1-bit conversion.
import { circlePath, insetPolygon, polygonPath, rectPath } from './editor-symbols.js';

export const FRAME_STROKE_RANGE = Object.freeze([0.1, 3]);
export const FRAME_CORNER_RANGE = Object.freeze([0.5, 20]);

const f2 = (v) => Math.round(v * 100) / 100;
const ring = (x, y, w, h, t, r = 0) => rectPath(x, y, w, h, r) + rectPath(x + t, y + t, w - 2 * t, h - 2 * t, Math.max(0, r - t), true);
const polyRing = (points, t) => { const { outer, inner } = insetPolygon(points, t); return polygonPath(outer) + polygonPath([...inner].reverse()); };
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
/** Splits `length` into `count` equal repeats nearest to `pitch`, never fewer than `min`. */
export const repeatCount = (length, pitch, min = 1) => Math.max(min, Math.round(length / Math.max(1e-6, pitch)));

/** Applies `fn(x, y)` for the four corners, mirroring local corner geometry. */
function corners(W, H, build) {
  return [[0, 0, 1, 1], [W, 0, -1, 1], [W, H, -1, -1], [0, H, 1, -1]].flatMap(([ox, oy, sx, sy]) => build((x, y) => [ox + sx * x, oy + sy * y]));
}

function notched(W, H, s, c) {
  const r = clamp(c, s, Math.min(W, H) / 2 - 2 * s), R = f2(r), ri = r + s, Ri = f2(ri), e = Math.sqrt(ri * ri - s * s);
  const outer = `M${R} 0H${f2(W - r)}A${R} ${R} 0 0 0 ${W} ${R}V${f2(H - r)}A${R} ${R} 0 0 0 ${f2(W - r)} ${H}H${R}A${R} ${R} 0 0 0 0 ${f2(H - r)}V${R}A${R} ${R} 0 0 0 ${R} 0Z`;
  const inner = `M${f2(e)} ${s}A${Ri} ${Ri} 0 0 1 ${s} ${f2(e)}V${f2(H - e)}A${Ri} ${Ri} 0 0 1 ${f2(e)} ${H - s}H${f2(W - e)}A${Ri} ${Ri} 0 0 1 ${W - s} ${f2(H - e)}V${f2(e)}A${Ri} ${Ri} 0 0 1 ${f2(W - e)} ${s}Z`;
  return [outer + inner];
}

function stamp(W, H, s, c) {
  const b = clamp(c, 2 * s, Math.min(W, H) / 4);
  let d = `M0 0`;
  const edge = (len, at) => {
    const n = repeatCount(len - 2 * b, b * 1.25), pitch = (len - 2 * b) / n, r = Math.min(b * 0.45, pitch * 0.34);
    for (let i = 0; i < n; i += 1) { const m = b + pitch * (i + 0.5); d += `L${at(m - r)}A${f2(r)} ${f2(r)} 0 0 0 ${at(m + r)}`; }
  };
  edge(W, (x) => `${f2(x)} 0`); d += `L${W} 0`;
  edge(H, (y) => `${W} ${f2(y)}`); d += `L${W} ${H}`;
  edge(W, (x) => `${f2(W - x)} ${H}`); d += `L0 ${H}`;
  edge(H, (y) => `0 ${f2(H - y)}`); d += 'Z';
  return [d + rectPath(b, b, W - 2 * b, H - 2 * b, 0, true)];
}

function hazard(W, H, s, c) {
  const b = clamp(c, 2 * s, Math.min(W, H) / 4), out = [ring(0, 0, W, H, s)];
  out.push(...corners(W, H, (at) => [polygonPath([at(0, 0), at(b, 0), at(b, b), at(0, b)])]));
  const stripes = (len, at) => {
    const n = repeatCount(len - 2 * b, b * 1.4), pitch = (len - 2 * b) / n, half = pitch / 2;
    for (let i = 0; i < n; i += 1) { const u = b + pitch * i; out.push(polygonPath([at(u, 0), at(u + half, 0), at(u + half - b, b), at(u - b, b)])); }
  };
  stripes(W, (u, v) => [u, v]);
  stripes(W, (u, v) => [W - u, H - v]);
  stripes(H, (u, v) => [v, H - u]);
  stripes(H, (u, v) => [W - v, u]);
  return out;
}

function dashed(W, H, s, c) {
  const arm = clamp(c, 2 * s, Math.min(W, H) / 2), dash = Math.max(2 * s, arm * 0.6), out = [];
  out.push(...corners(W, H, (at) => [polygonPath([at(0, 0), at(arm, 0), at(arm, s), at(s, s), at(s, arm), at(0, arm)])]));
  const edge = (len, at) => {
    const free = len - 2 * arm;
    let n = Math.max(0, Math.round((free - dash * 0.8) / (dash * 1.8)));
    while (n > 0 && (free - n * dash) / (n + 1) < s) n -= 1;
    const gap = (free - n * dash) / (n + 1);
    for (let i = 0; i < n; i += 1) { const u = arm + gap + i * (dash + gap); out.push(polygonPath([at(u, 0), at(u + dash, 0), at(u + dash, s), at(u, s)])); }
  };
  edge(W, (u, v) => [u, v]); edge(W, (u, v) => [u, H - v]);
  edge(H, (u, v) => [v, u]); edge(H, (u, v) => [W - v, u]);
  return out;
}

function dotted(W, H, s, c) {
  const r = Math.max(1, s), pitch = Math.max(3 * r, c), out = [];
  const line = (x1, y1, x2, y2, skipEnd) => {
    const len = Math.hypot(x2 - x1, y2 - y1), n = repeatCount(len, pitch);
    for (let i = 0; i < n + (skipEnd ? 0 : 1); i += 1) out.push(circlePath(f2(x1 + (x2 - x1) * i / n), f2(y1 + (y2 - y1) * i / n), r));
  };
  line(r, r, W - r, r, true); line(W - r, r, W - r, H - r, true); line(W - r, H - r, r, H - r, true); line(r, H - r, r, r, true);
  return out;
}

function scallop(W, H, s, c) {
  const r = clamp(c / 2, s, Math.min(W, H) / 6), out = [ring(r, r, W - 2 * r, H - 2 * r, s)];
  out.push(...corners(W, H, (at) => [circlePath(...at(r, r), r)]));
  const bumps = (len, at, dir) => {
    const n = repeatCount(len - 2 * r, 2.2 * r), pitch = (len - 2 * r) / n, q = Math.min(r, pitch * 0.45);
    for (let i = 0; i < n; i += 1) {
      const u = r + pitch * (i + 0.5), [ax, ay] = at(u - q), [bx, by] = at(u + q);
      out.push(`M${f2(ax)} ${f2(ay)}A${f2(q)} ${f2(q)} 0 0 ${dir} ${f2(bx)} ${f2(by)}Z`);
    }
  };
  bumps(W, (u) => [u, r], 1); bumps(W, (u) => [W - u, H - r], 1);
  bumps(H, (u) => [W - r, u], 1); bumps(H, (u) => [r, H - u], 1);
  return out;
}

function ornate(W, H, s, c) {
  const k = clamp(c, 3 * s, Math.min(W, H) / 3), d = k / 2;
  return [ring(0, 0, W, H, s), ring(d - s / 2, d - s / 2, W - 2 * d + s, H - 2 * d + s, s),
    ...corners(W, H, (at) => [polygonPath([at(d, 0), at(k, d), at(d, k), at(0, d)])])];
}

function tag(W, H, s) {
  const p = clamp(H * 0.4, 2 * s, W / 3), r = clamp(H * 0.12, s, p * 0.4);
  return [polyRing([[p, 0], [W, 0], [W, H], [p, H], [0, H / 2]], s), circlePath(f2(p * 0.8), H / 2, r + s) + circlePath(f2(p * 0.8), H / 2, r, true)];
}

const GENERATORS = {
  single: (W, H, s) => [ring(0, 0, W, H, s)],
  double: (W, H, s) => [ring(0, 0, W, H, s), ring(2 * s, 2 * s, W - 4 * s, H - 4 * s, s)],
  bold_thin: (W, H, s) => [ring(0, 0, W, H, 2 * s), ring(3 * s, 3 * s, W - 6 * s, H - 6 * s, s)],
  rounded: (W, H, s, c) => [ring(0, 0, W, H, s, clamp(c, s, Math.min(W, H) / 2))],
  rounded_double: (W, H, s, c) => { const r = clamp(c, 3 * s, Math.min(W, H) / 2); return [ring(0, 0, W, H, s, r), ring(2 * s, 2 * s, W - 4 * s, H - 4 * s, s, r - 2 * s)]; },
  chamfer: (W, H, s, c) => { const k = clamp(c, 2 * s, Math.min(W, H) / 2 - s); return [polyRing([[k, 0], [W - k, 0], [W, k], [W, H - k], [W - k, H], [k, H], [0, H - k], [0, k]], s)]; },
  notched,
  folded: (W, H, s, c) => { const k = clamp(c, 3 * s, Math.min(W, H) / 2); return [polyRing([[0, 0], [W - k, 0], [W, k], [W, H], [0, H]], s), polygonPath([[W - k, 0], [W - k, k], [W, k]])]; },
  brackets: (W, H, s, c) => { const k = clamp(c, 2 * s, Math.min(W, H) / 2 - s); return corners(W, H, (at) => [polygonPath([at(0, 0), at(k, 0), at(k, s), at(s, s), at(s, k), at(0, k)])]); },
  title_bar: (W, H, s, c) => [ring(0, 0, W, H, s), rectPath(0, 0, W, clamp(c, 2 * s, H / 3))],
  side_tab: (W, H, s, c) => [ring(0, 0, W, H, s), rectPath(0, 0, clamp(c, 2 * s, W / 3), H)],
  capsule: (W, H, s) => [ring(0, 0, W, H, s, Math.min(W, H) / 2)],
  ribbon: (W, H, s) => { const k = clamp(H * 0.3, 2 * s, W / 4); return [polyRing([[0, 0], [W, 0], [W - k, H / 2], [W, H], [0, H], [k, H / 2]], s)]; },
  tag,
  ornate,
  dashed,
  dotted,
  stamp,
  scallop,
  hazard,
};

/**
 * Styles in gallery order. `corner_mm` is the default size of corners, bands or repeats; styles
 * without `fixedCorner` shape their ends from the frame height instead.
 */
export const FRAME_STYLES = Object.freeze([
  ['single', '单线', 1.5, true], ['double', '双线', 1.5, true], ['bold_thin', '粗细线', 1.5, true],
  ['rounded', '圆角', 2, true], ['rounded_double', '圆角双线', 2.5, true], ['chamfer', '切角', 2, true],
  ['notched', '内凹角', 2, true], ['folded', '折角', 3, true], ['brackets', '角括', 3, true],
  ['ornate', '角花', 3.5, true], ['title_bar', '标题栏', 3, true], ['side_tab', '侧栏', 5, true],
  ['capsule', '胶囊', 2, false], ['ribbon', '缎带', 3, false], ['tag', '吊牌', 5, false],
  ['dashed', '虚线', 2.5, true], ['dotted', '圆点', 1.2, true], ['stamp', '邮票', 2, true],
  ['scallop', '花边', 1.6, true], ['hazard', '警示斜纹', 2, true],
].map(([id, name, corner_mm, fixedCorner]) => Object.freeze({ id, name, corner_mm, fixedCorner })));
export const FRAME_IDS = new Set(FRAME_STYLES.map((style) => style.id));
export const DEFAULT_FRAME_STROKE_MM = 0.4;
export const frameStyle = (id) => FRAME_STYLES.find((style) => style.id === id) || null;

/**
 * Outlines of frame `id` in a `W × H` box, each filled on its own with the nonzero rule.
 * `s` is the line width and `c` the corner size, both in the same units as the box.
 */
export function framePaths(id, W, H, s, c) {
  const generate = GENERATORS[id];
  if (!generate) throw new Error('边框样式无效');
  if (!(W > 0 && H > 0)) return [];
  const line = clamp(s, Math.min(1, Math.min(W, H) / 8), Math.max(1, Math.floor(Math.min(W, H) / 8)));
  if (Math.min(W, H) < 6 * line) return [rectPath(0, 0, W, H)];
  return generate(W, H, line, Math.max(line, c));
}

/** Gallery thumbnail drawn in `currentColor`. */
export function frameSvg(id, { width = 120, height = 48, stroke = 2, className = 'frame-art' } = {}) {
  const style = frameStyle(id), corner = (style?.corner_mm || 2) * 3;
  return `<svg class="${className}" viewBox="0 0 ${width} ${height}" fill="currentColor" aria-hidden="true" focusable="false">${framePaths(id, width, height, stroke, corner).map((d) => `<path d="${d}"/>`).join('')}</svg>`;
}

/**
 * Draws a frame object in its local box. When the canvas maps the box onto device pixels without
 * skew (any multiple of 90°), geometry is laid out in whole device pixels inside the box.
 */
export function drawFrameObject(ctx, object, w, h, scale) {
  const strokeMm = Number(object.stroke_mm ?? DEFAULT_FRAME_STROKE_MM), cornerMm = Number(object.corner_mm ?? frameStyle(object.frame_id)?.corner_mm ?? 2);
  const m = typeof ctx.getTransform === 'function' ? ctx.getTransform() : null;
  let W = w, H = h, unit = scale;
  if (m) {
    const kx = Math.hypot(m.a, m.b), ky = Math.hypot(m.c, m.d), eps = 1e-6;
    const axis = Math.abs(m.b) < eps * kx && Math.abs(m.c) < eps * ky, quarter = Math.abs(m.a) < eps * kx && Math.abs(m.d) < eps * ky;
    if ((axis || quarter) && Math.abs(kx - ky) < 0.01 * kx) {
      const xs = [m.e, m.e + m.a * w + m.c * h], ys = [m.f, m.f + m.b * w + m.d * h];
      const x0 = Math.ceil(Math.min(...xs) - eps), x1 = Math.floor(Math.max(...xs) + eps), y0 = Math.ceil(Math.min(...ys) - eps), y1 = Math.floor(Math.max(...ys) + eps);
      if (x1 > x0 && y1 > y0) {
        W = axis ? x1 - x0 : y1 - y0; H = axis ? y1 - y0 : x1 - x0;
        ctx.setTransform(m.a / kx, m.b / kx, m.c / ky, m.d / ky, m.e <= Math.min(...xs) + eps ? x0 : x1, m.f <= Math.min(...ys) + eps ? y0 : y1);
        unit = kx * scale;
      }
    }
  }
  const s = Math.max(1, Math.round(strokeMm * unit)), c = Math.max(s, Math.round(cornerMm * unit));
  ctx.fillStyle = '#000';
  for (const d of framePaths(object.frame_id, W, H, s, c)) ctx.fill(new Path2D(d));
}

export function validateFrameObject(o) {
  if (!FRAME_IDS.has(o.frame_id)) throw new Error('边框样式无效');
  if (o.stroke_mm != null && !(Number.isFinite(o.stroke_mm) && o.stroke_mm >= FRAME_STROKE_RANGE[0] && o.stroke_mm <= FRAME_STROKE_RANGE[1])) throw new Error('边框线宽须为 0.1–3 mm');
  if (o.corner_mm != null && !(Number.isFinite(o.corner_mm) && o.corner_mm >= FRAME_CORNER_RANGE[0] && o.corner_mm <= FRAME_CORNER_RANGE[1])) throw new Error('边框角部须为 0.5–20 mm');
}
