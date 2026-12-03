// Original monochrome symbol library: lazy pack loading, keyword search, shape compiler and drawing.
// Every symbol is drawn for this project from basic geometry on one 48 × 48 grid; the packs are
// `symbols-<category>.json` beside this module and are fetched only when the library is first used.
//
// A symbol's `d` is a list of shape operations separated by `;`. Coordinates are grid units.
//   c cx cy r              disc                  o cx cy r t           ring (outer radius r, width t)
//   e cx cy rx ry          ellipse               E cx cy rx ry t       elliptic ring
//   r x y w h [rad]        rectangle             f x y w h t [rad]     rectangle outline
//   l x1 y1 x2 y2 t        line, round ends      b x1 y1 x2 y2 t       line, square ends
//   s t x1 y1 x2 y2 …      polyline, round joins S t x1 y1 x2 y2 …     closed polyline, round joins
//   g x1 y1 x2 y2 …        polygon               G t x1 y1 x2 y2 …     convex polygon outline
//   a cx cy r a0 a1 t      arc stroke, round ends (degrees, 0 = up, clockwise)
//   w cx cy r a0 a1        pie slice             n cx cy r k rot       regular k-gon
//   x cx cy R r k rot      k-pointed star        p <path>              raw path data (absolute or relative)
//   -  following operations knock out what was drawn before them;  +  back to drawing.
export const SYMBOL_GRID = 48;
export const SYMBOL_PACKS = Object.freeze(['electric', 'warning', 'chemical', 'logistics', 'cable', 'office', 'device', 'arrows', 'marks', 'life']);
export const SYMBOL_ID_PATTERN = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const RAW_PATH = /^[MmLlHhVvCcSsQqTtAaZz0-9.,\s-]+$/;

const fmt = (v) => { const r = Math.round(v * 100) / 100; return Object.is(r, -0) ? '0' : String(r); };
const pt = (x, y) => `${fmt(x)} ${fmt(y)}`;
const polar = (cx, cy, r, deg) => { const a = deg * Math.PI / 180; return [cx + r * Math.sin(a), cy - r * Math.cos(a)]; };
const signedArea = (pts) => pts.reduce((sum, [x, y], i) => { const [nx, ny] = pts[(i + 1) % pts.length]; return sum + x * ny - nx * y; }, 0);
const pairs = (nums) => { const out = []; for (let i = 0; i + 1 < nums.length; i += 2) out.push([nums[i], nums[i + 1]]); return out; };

export function circlePath(cx, cy, r, reverse = false) {
  const s = reverse ? 1 : 0, R = fmt(r);
  return `M${pt(cx - r, cy)}A${R} ${R} 0 1 ${s} ${pt(cx + r, cy)}A${R} ${R} 0 1 ${s} ${pt(cx - r, cy)}Z`;
}
function ellipsePath(cx, cy, rx, ry, reverse = false) {
  const s = reverse ? 1 : 0, a = `${fmt(rx)} ${fmt(ry)}`;
  return `M${pt(cx - rx, cy)}A${a} 0 1 ${s} ${pt(cx + rx, cy)}A${a} 0 1 ${s} ${pt(cx - rx, cy)}Z`;
}
/** Rectangle, clockwise on screen unless `reverse`; `r` rounds every corner. */
export function rectPath(x, y, w, h, r = 0, reverse = false) {
  r = Math.max(0, Math.min(r, w / 2, h / 2));
  const R = fmt(r), arc = (tx, ty) => (r > 0 ? `A${R} ${R} 0 0 ${reverse ? 0 : 1} ${pt(tx, ty)}` : '');
  if (!reverse) return `M${pt(x + r, y)}H${fmt(x + w - r)}${arc(x + w, y + r)}V${fmt(y + h - r)}${arc(x + w - r, y + h)}H${fmt(x + r)}${arc(x, y + h - r)}V${fmt(y + r)}${arc(x + r, y)}Z`;
  return `M${pt(x + r, y)}${arc(x, y + r)}V${fmt(y + h - r)}${arc(x + r, y + h)}H${fmt(x + w - r)}${arc(x + w, y + h - r)}V${fmt(y + r)}${arc(x + w - r, y)}H${fmt(x + r)}Z`;
}
export function polygonPath(points) { return `M${points.map(([x, y]) => pt(x, y)).join('L')}Z`; }
/** A thick segment with round ends (or square ends with `square`), as one closed outline. */
function capsulePath(x1, y1, x2, y2, t, square = false) {
  const h = t / 2, len = Math.hypot(x2 - x1, y2 - y1);
  if (len < 1e-6) return square ? rectPath(x1 - h, y1 - h, t, t) : circlePath(x1, y1, h);
  const ux = (x2 - x1) / len, uy = (y2 - y1) / len, nx = uy * h, ny = -ux * h;
  if (square) {
    const ex = ux * h, ey = uy * h;
    return polygonPath([[x1 + nx - ex, y1 + ny - ey], [x2 + nx + ex, y2 + ny + ey], [x2 - nx + ex, y2 - ny + ey], [x1 - nx - ex, y1 - ny - ey]]);
  }
  const H = fmt(h);
  return `M${pt(x1 + nx, y1 + ny)}L${pt(x2 + nx, y2 + ny)}A${H} ${H} 0 0 1 ${pt(x2 - nx, y2 - ny)}L${pt(x1 - nx, y1 - ny)}A${H} ${H} 0 0 1 ${pt(x1 + nx, y1 + ny)}Z`;
}
function arcStrokePath(cx, cy, r, a0, a1, t) {
  const ro = r + t / 2, ri = Math.max(0.01, r - t / 2), large = Math.abs(a1 - a0) > 180 ? 1 : 0, h = fmt(t / 2);
  const [ox0, oy0] = polar(cx, cy, ro, a0), [ox1, oy1] = polar(cx, cy, ro, a1), [ix0, iy0] = polar(cx, cy, ri, a0), [ix1, iy1] = polar(cx, cy, ri, a1);
  return `M${pt(ox0, oy0)}A${fmt(ro)} ${fmt(ro)} 0 ${large} 1 ${pt(ox1, oy1)}A${h} ${h} 0 0 1 ${pt(ix1, iy1)}A${fmt(ri)} ${fmt(ri)} 0 ${large} 0 ${pt(ix0, iy0)}A${h} ${h} 0 0 1 ${pt(ox0, oy0)}Z`;
}
function piePath(cx, cy, r, a0, a1) {
  const [x0, y0] = polar(cx, cy, r, a0), [x1, y1] = polar(cx, cy, r, a1), R = fmt(r);
  return `M${pt(cx, cy)}L${pt(x0, y0)}A${R} ${R} 0 ${Math.abs(a1 - a0) > 180 ? 1 : 0} 1 ${pt(x1, y1)}Z`;
}
function intersect([ax, ay], [bx, by], [cx, cy], [dx, dy]) {
  const den = (ax - bx) * (cy - dy) - (ay - by) * (cx - dx);
  if (Math.abs(den) < 1e-9) return [bx, by];
  const u = ((ax - cx) * (cy - dy) - (ay - cy) * (cx - dx)) / den;
  return [ax + u * (bx - ax), ay + u * (by - ay)];
}
/** Inner outline of a convex polygon moved inward by `t` (input any winding; output clockwise). */
export function insetPolygon(points, t) {
  const pts = signedArea(points) < 0 ? [...points].reverse() : points;
  const lines = pts.map((a, i) => {
    const b = pts[(i + 1) % pts.length], len = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
    const nx = -(b[1] - a[1]) / len * t, ny = (b[0] - a[0]) / len * t;
    return [[a[0] + nx, a[1] + ny], [b[0] + nx, b[1] + ny]];
  });
  return { outer: pts, inner: lines.map((line, i) => { const prev = lines[(i + lines.length - 1) % lines.length]; return intersect(prev[0], prev[1], line[0], line[1]); }) };
}
function regular(cx, cy, r, k, rot = 0, inner = null) {
  const count = inner == null ? k : k * 2, out = [];
  for (let i = 0; i < count; i += 1) out.push(polar(cx, cy, inner != null && i % 2 ? inner : r, rot + i * 360 / count));
  return out;
}

const ARITY = { c: [3], o: [4], e: [4], E: [5], r: [4, 5], f: [5, 6], l: [5], b: [5], a: [6], w: [5], n: [4, 5], x: [5, 6] };
/** Compiles one operation into closed outlines, each drawn on its own with the nonzero rule. */
function compileOp(op) {
  const code = op[0], rest = op.slice(1).trim();
  if (code === 'p') {
    if (!rest || !RAW_PATH.test(rest) || !/^[Mm]/.test(rest)) throw new Error(`路径数据无效：${op}`);
    return [rest.replace(/\s+/g, ' ')];
  }
  const v = rest ? rest.split(/[\s,]+/).map(Number) : [];
  if (v.some((n) => !Number.isFinite(n))) throw new Error(`数值无效：${op}`);
  if (ARITY[code] && !ARITY[code].includes(v.length)) throw new Error(`参数个数不符：${op}`);
  switch (code) {
    case 'c': return [circlePath(v[0], v[1], v[2])];
    case 'o': return [circlePath(v[0], v[1], v[2]) + circlePath(v[0], v[1], v[2] - v[3], true)];
    case 'e': return [ellipsePath(v[0], v[1], v[2], v[3])];
    case 'E': return [ellipsePath(v[0], v[1], v[2], v[3]) + ellipsePath(v[0], v[1], v[2] - v[4], v[3] - v[4], true)];
    case 'r': return [rectPath(v[0], v[1], v[2], v[3], v[4] || 0)];
    case 'f': { const [x, y, w, h, t, rad = 0] = v; return [rectPath(x, y, w, h, rad) + rectPath(x + t, y + t, w - 2 * t, h - 2 * t, Math.max(0, rad - t), true)]; }
    case 'l': return [capsulePath(...v)];
    case 'b': return [capsulePath(v[0], v[1], v[2], v[3], v[4], true)];
    case 'a': return [arcStrokePath(...v)];
    case 'w': return [piePath(...v)];
    case 'n': return [polygonPath(regular(v[0], v[1], v[2], v[3], v[4] || 0))];
    case 'x': return [polygonPath(regular(v[0], v[1], v[2], v[4], v[5] || 0, v[3]))];
    case 'g': {
      if (v.length < 6 || v.length % 2) throw new Error(`参数个数不符：${op}`);
      return [polygonPath(pairs(v))];
    }
    case 'G': {
      if (v.length < 7 || v.length % 2 === 0) throw new Error(`参数个数不符：${op}`);
      const { outer, inner } = insetPolygon(pairs(v.slice(1)), v[0]);
      return [polygonPath(outer) + polygonPath([...inner].reverse())];
    }
    case 's': case 'S': {
      if (v.length < 5 || v.length % 2 === 0) throw new Error(`参数个数不符：${op}`);
      const t = v[0], pts = pairs(v.slice(1));
      if (code === 'S') pts.push(pts[0]);
      return pts.slice(1).map(([x, y], i) => capsulePath(pts[i][0], pts[i][1], x, y, t));
    }
    default: throw new Error(`未知图形：${op}`);
  }
}

/** Compiles a symbol's shape list into layers of outlines; a knockout layer clears earlier layers. */
export function compileSymbol(d) {
  const layers = [];
  let cut = false;
  for (const raw of String(d || '').split(';')) {
    const op = raw.trim();
    if (!op) continue;
    if (op === '-' || op === '+') { cut = op === '-'; continue; }
    const paths = compileOp(op);
    const last = layers.at(-1);
    if (last && last.cut === cut) last.paths.push(...paths);
    else layers.push({ cut, paths });
  }
  if (!layers.some((layer) => !layer.cut)) throw new Error('符号没有可见图形');
  return layers;
}

/** Builds the searchable library from parsed packs (`{ category, name, symbols: [...] }`). */
export function buildSymbolLibrary(packs) {
  const byId = new Map();
  const categories = packs.map((pack) => {
    const symbols = pack.symbols.map((entry) => {
      if (!SYMBOL_ID_PATTERN.test(entry.id) || byId.has(entry.id)) throw new Error(`符号标识无效或重复：${entry.id}`);
      let layers = null;
      const symbol = {
        ...entry, category: pack.category, categoryName: pack.name,
        get layers() { layers ||= compileSymbol(entry.d); return layers; },
      };
      byId.set(entry.id, symbol);
      return symbol;
    });
    return { id: pack.category, name: pack.name, symbols };
  });
  return { categories, byId, all: categories.flatMap((category) => category.symbols) };
}

let libraryPromise = null, loadedLibrary = null;
/** Fetches every pack once; later calls share the same result. */
export function loadSymbolLibrary(fetchText = async (url) => { const res = await fetch(url); if (!res.ok) throw new Error('符号库加载失败'); return res.text(); }) {
  libraryPromise ||= Promise.all(SYMBOL_PACKS.map((name) => fetchText(new URL(`./symbols-${name}.json`, import.meta.url))))
    .then((texts) => { loadedLibrary = buildSymbolLibrary(texts.map((text) => JSON.parse(text))); return loadedLibrary; })
    .catch((error) => { libraryPromise = null; throw error; });
  return libraryPromise;
}

/** The library once loaded, else null. */
export const loadedSymbolLibrary = () => loadedLibrary;

const normalize = (text) => String(text || '').trim().toLowerCase();
/** Every space-separated term must match the name, a keyword, the id or the category; best matches first. */
export function searchSymbols(library, query) {
  const terms = normalize(query).split(/\s+/).filter(Boolean);
  if (!terms.length) return library.all;
  const scored = [];
  library.all.forEach((symbol, order) => {
    const name = normalize(symbol.name), zh = symbol.zh.map(normalize), en = symbol.en.map(normalize);
    let score = 0;
    for (const term of terms) {
      const s = name === term ? 0 : name.includes(term) ? 1 : zh.includes(term) ? 2 : zh.some((k) => k.includes(term)) ? 3
        : en.some((k) => k === term || k.split(/\s+/).includes(term)) ? 4 : en.some((k) => k.includes(term)) || symbol.id.includes(term) ? 5
          : normalize(symbol.categoryName).includes(term) ? 6 : -1;
      if (s < 0) return;
      score += s;
    }
    scored.push({ symbol, score, order });
  });
  return scored.sort((a, b) => a.score - b.score || a.order - b.order).map((item) => item.symbol);
}

let maskSerial = 0;
/** Inline SVG of a symbol in `currentColor`; knockout layers become masks. */
export function symbolSvg(symbol, { className = 'symbol-art' } = {}) {
  const layers = symbol.layers, defs = [], body = [];
  layers.forEach((layer, i) => {
    if (layer.cut) return;
    const cuts = layers.slice(i + 1).filter((l) => l.cut).flatMap((l) => l.paths);
    const paths = layer.paths.map((d) => `<path d="${d}"/>`).join('');
    if (!cuts.length) { body.push(paths); return; }
    const id = `sym-mask-${(maskSerial += 1)}`;
    defs.push(`<mask id="${id}" maskUnits="userSpaceOnUse" x="0" y="0" width="${SYMBOL_GRID}" height="${SYMBOL_GRID}"><rect width="${SYMBOL_GRID}" height="${SYMBOL_GRID}" fill="#fff"/>${cuts.map((d) => `<path d="${d}" fill="#000"/>`).join('')}</mask>`);
    body.push(`<g mask="url(#${id})">${paths}</g>`);
  });
  return `<svg class="${className}" viewBox="0 0 ${SYMBOL_GRID} ${SYMBOL_GRID}" fill="currentColor" aria-hidden="true" focusable="false">${defs.length ? `<defs>${defs.join('')}</defs>` : ''}${body.join('')}</svg>`;
}

/** Draws a compiled symbol centred in a `w × h` box (canvas units), keeping its proportions. */
export function drawSymbolLayers(ctx, layers, w, h) {
  const k = Math.min(w, h) / SYMBOL_GRID, G = SYMBOL_GRID;
  ctx.save();
  ctx.translate((w - G * k) / 2, (h - G * k) / 2);
  ctx.scale(k, k);
  ctx.fillStyle = '#000';
  layers.forEach((layer, i) => {
    if (layer.cut) return;
    ctx.save();
    for (const later of layers.slice(i + 1)) {
      if (!later.cut) continue;
      for (const d of later.paths) {
        const outside = new Path2D();
        outside.rect(-G, -G, 3 * G, 3 * G);
        outside.addPath(new Path2D(d));
        ctx.clip(outside, 'evenodd');
      }
    }
    for (const d of layer.paths) ctx.fill(new Path2D(d));
    ctx.restore();
  });
  ctx.restore();
}

export function validateSymbolObject(o) {
  if (typeof o.symbol_id !== 'string' || !SYMBOL_ID_PATTERN.test(o.symbol_id) || o.symbol_id.length > 64) throw new Error('符号无效');
}
