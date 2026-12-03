import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import {
  SYMBOL_GRID, SYMBOL_ID_PATTERN, SYMBOL_PACKS, buildSymbolLibrary, compileSymbol, loadSymbolLibrary, searchSymbols, symbolSvg,
} from '../web/editor-symbols.js';
import { DEFAULT_FRAME_STROKE_MM, FRAME_IDS, FRAME_STYLES, drawFrameObject, framePaths, frameSvg, repeatCount } from '../web/editor-frames.js';
import { validateDocument } from '../web/editor-model.js';

const packs = SYMBOL_PACKS.map((name) => JSON.parse(fs.readFileSync(`web/symbols-${name}.json`, 'utf8')));
const library = buildSymbolLibrary(packs);

/** Parses SVG path data strictly and returns sample points of every segment, arcs included. */
function pathPoints(d) {
  const tokens = d.match(/[MmLlHhVvCcSsQqTtAaZz]|-?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?/g) || [];
  assert.equal(tokens.join('').length, d.replace(/[\s,]/g, '').length, `path has only commands and numbers: ${d}`);
  const out = [];
  let i = 0, cmd = null, x = 0, y = 0, sx = 0, sy = 0;
  const num = () => { const v = Number(tokens[i++]); assert.ok(Number.isFinite(v), `number expected in ${d}`); return v; };
  const isNum = () => i < tokens.length && !/^[A-Za-z]$/.test(tokens[i]);
  while (i < tokens.length) {
    if (/^[A-Za-z]$/.test(tokens[i])) cmd = tokens[i++];
    else assert.ok(cmd && !/[Zz]/.test(cmd), `command expected in ${d}`);
    const rel = cmd === cmd.toLowerCase(), C = cmd.toUpperCase(), bx = rel ? x : 0, by = rel ? y : 0;
    if (C === 'Z') { x = sx; y = sy; out.push([x, y]); continue; }
    if (C === 'M' || C === 'L' || C === 'T') { x = bx + num(); y = by + num(); if (C === 'M') { sx = x; sy = y; cmd = rel ? 'l' : 'L'; } out.push([x, y]); }
    else if (C === 'H') { x = bx + num(); out.push([x, y]); }
    else if (C === 'V') { y = by + num(); out.push([x, y]); }
    else if (C === 'C' || C === 'S' || C === 'Q') {
      const n = C === 'C' ? 3 : 2;
      for (let k = 0; k < n; k += 1) { const px = bx + num(), py = by + num(); out.push([px, py]); if (k === n - 1) { x = px; y = py; } }
    } else if (C === 'A') {
      let rx = Math.abs(num()), ry = Math.abs(num()); const phi = num() * Math.PI / 180, large = num(), sweep = num(), x2 = bx + num(), y2 = by + num();
      assert.ok([0, 1].includes(large) && [0, 1].includes(sweep), 'arc flags are 0 or 1');
      const cos = Math.cos(phi), sin = Math.sin(phi), dx = (x - x2) / 2, dy = (y - y2) / 2;
      const x1p = cos * dx + sin * dy, y1p = -sin * dx + cos * dy, lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
      if (lam > 1) { rx *= Math.sqrt(lam); ry *= Math.sqrt(lam); }
      const sign = large === sweep ? -1 : 1, numr = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
      const co = sign * Math.sqrt(Math.max(0, numr / (rx * rx * y1p * y1p + ry * ry * x1p * x1p)));
      const cxp = co * rx * y1p / ry, cyp = -co * ry * x1p / rx, cx = cos * cxp - sin * cyp + (x + x2) / 2, cy = sin * cxp + cos * cyp + (y + y2) / 2;
      const ang = (ux, uy) => Math.atan2(uy, ux), t1 = ang((x1p - cxp) / rx, (y1p - cyp) / ry);
      let dt = ang((-x1p - cxp) / rx, (-y1p - cyp) / ry) - t1;
      if (sweep && dt < 0) dt += 2 * Math.PI; else if (!sweep && dt > 0) dt -= 2 * Math.PI;
      for (let k = 1; k <= 16; k += 1) { const t = t1 + dt * k / 16; out.push([cx + rx * Math.cos(t) * cos - ry * Math.sin(t) * sin, cy + rx * Math.cos(t) * sin + ry * Math.sin(t) * cos]); }
      x = x2; y = y2;
    }
    if (!isNum() && i < tokens.length && !/^[A-Za-z]$/.test(tokens[i])) assert.fail(`dangling number in ${d}`);
  }
  assert.ok(out.length >= 3, `path draws an area: ${d}`);
  return out;
}

test('符号库：10 类 120–160 枚，标识唯一，名称与中英文关键词齐全', () => {
  assert.ok(library.categories.length >= 8 && library.categories.length <= 10);
  assert.ok(library.all.length >= 120 && library.all.length <= 160, `count ${library.all.length}`);
  assert.equal(new Set(library.all.map((s) => s.id)).size, library.all.length);
  for (const pack of packs) assert.ok(SYMBOL_PACKS.includes(pack.category) && pack.name && pack.symbols.length >= 8, pack.category);
  for (const s of library.all) {
    assert.match(s.id, SYMBOL_ID_PATTERN);
    assert.ok(typeof s.name === 'string' && s.name.length >= 1 && s.name.length <= 12, s.id);
    assert.ok(Array.isArray(s.zh) && s.zh.length >= 2 && s.zh.every((k) => typeof k === 'string' && k.trim()), `${s.id} zh`);
    assert.ok(Array.isArray(s.en) && s.en.length >= 1 && s.en.every((k) => typeof k === 'string' && k.trim()), `${s.id} en`);
    assert.deepEqual(Object.keys(s).filter((k) => !['category', 'categoryName', 'layers'].includes(k)).sort(), ['d', 'en', 'id', 'name', 'zh']);
  }
  const files = fs.readdirSync('web').filter((f) => /^symbols-.+\.json$/.test(f)).map((f) => f.slice(8, -5)).sort();
  assert.deepEqual(files, [...SYMBOL_PACKS].sort(), 'every pack file is listed');
});

test('每个符号的路径数据都可解析，图形落在 48 网格内', () => {
  for (const s of library.all) {
    const layers = s.layers;
    assert.ok(layers.some((l) => !l.cut), s.id);
    for (const layer of layers) for (const d of layer.paths) {
      const points = pathPoints(d);
      if (layer.cut) continue; // knockouts may reach past the grid; they only clear what is drawn
      for (const [x, y] of points) {
        assert.ok(x >= -0.05 && x <= SYMBOL_GRID + 0.05 && y >= -0.05 && y <= SYMBOL_GRID + 0.05, `${s.id} point ${x},${y}`);
      }
    }
    const svg = symbolSvg(s);
    assert.match(svg, /^<svg [^>]*viewBox="0 0 48 48"[^>]*>.*<\/svg>$/);
    assert.equal((svg.match(/<mask /g) || []).length, layers.filter((l, i) => !l.cut && layers.slice(i + 1).some((m) => m.cut)).length);
  }
});

test('图形指令出错时给出明确错误', () => {
  for (const bad of ['', 'c 1 2', 'q 1 2 3', 'p alert(1)', 'g 1 2 3 4', '-;c 24 24 4', 'c 1 x 3']) assert.throws(() => compileSymbol(bad), bad);
  assert.equal(compileSymbol('c 24 24 4;-;c 24 24 2;+;r 0 0 4 4').length, 3);
});

test('中文关键词即时检索命中', () => {
  const top = (q, n = 3) => searchSymbols(library, q).slice(0, n).map((s) => s.id);
  assert.ok(top('高压').includes('high-voltage'));
  assert.ok(top('禁止', 20).includes('prohibited') && searchSymbols(library, '禁止').length >= 5);
  assert.ok(top('易碎').includes('fragile'));
  assert.ok(top('网口').includes('ethernet-port'));
  assert.ok(top('接地').includes('ground'));
  assert.ok(top('wifi').includes('wifi'));
  assert.deepEqual(top('禁止 吸烟', 1), ['no-smoking']);
  assert.equal(searchSymbols(library, '不存在的词语').length, 0);
  assert.equal(searchSymbols(library, '  ').length, library.all.length);
});

test('符号包按需加载一次，失败后可重试', async () => {
  let calls = 0;
  const fetchText = async (url) => { calls += 1; return fs.readFileSync(`web/${String(url).split('/').pop()}`, 'utf8'); };
  const first = await loadSymbolLibrary(fetchText);
  const again = await loadSymbolLibrary(fetchText);
  assert.equal(first, again);
  assert.equal(calls, SYMBOL_PACKS.length);
  assert.equal(first.all.length, library.all.length);
});

test('边框：16–20 款，路径可解析，任意尺寸坐标都在框内', () => {
  assert.ok(FRAME_STYLES.length >= 16 && FRAME_STYLES.length <= 20);
  assert.equal(FRAME_IDS.size, FRAME_STYLES.length);
  for (const style of FRAME_STYLES) {
    assert.ok(style.name && style.corner_mm > 0, style.id);
    for (const [W, H, s, c] of [[567, 85, 3, 14], [255, 255, 3, 14], [425, 170, 3, 14], [945, 142, 5, 24], [283, 43, 2, 11], [60, 20, 1, 4], [30, 30, 9, 40]]) {
      const paths = framePaths(style.id, W, H, s, c);
      assert.ok(paths.length >= 1, `${style.id} ${W}x${H}`);
      for (const d of paths) for (const [x, y] of pathPoints(d)) {
        assert.ok(x >= -0.01 && x <= W + 0.01 && y >= -0.01 && y <= H + 0.01, `${style.id} ${W}x${H} point ${x},${y}`);
      }
    }
    assert.match(frameSvg(style.id), /^<svg [^>]*>(<path d="[^"]+"\/>)+<\/svg>$/);
  }
  assert.throws(() => framePaths('nope', 10, 10, 1, 2));
});

test('边框角部尺寸不随长宽变化', () => {
  const s = 3, c = 14, region = { dotted: 2 * s, scallop: c / 2, hazard: c / 2 };
  const corner = (id, W, H) => {
    const k = region[id] ?? c;
    return framePaths(id, W, H, s, c).flatMap(pathPoints).filter(([x, y]) => x <= k + 1e-6 && y <= k + 1e-6)
      .map(([x, y]) => `${x.toFixed(3)},${y.toFixed(3)}`).sort().join(' ');
  };
  for (const style of FRAME_STYLES.filter((f) => f.fixedCorner)) {
    const long = corner(style.id, 567, 85);
    assert.ok(long.length > 0, style.id);
    assert.equal(corner(style.id, 255, 255), long, `${style.id} square`);
    assert.equal(corner(style.id, 425, 170), long, `${style.id} 60x24`);
  }
});

test('重复图案按长度取整重复，间距一致', () => {
  assert.equal(repeatCount(100, 10), 10);
  assert.equal(repeatCount(104, 10), 10);
  assert.equal(repeatCount(3, 10), 1);
  for (const W of [567, 255, 431]) {
    const centers = framePaths('dotted', W, 85, 3, 14).map((d) => pathPoints(d)).map((pts) => [Math.min(...pts.map((p) => p[0])) + 3, Math.min(...pts.map((p) => p[1])) + 3]).filter(([, y]) => Math.abs(y - 3) < 0.01).map(([x]) => x).sort((a, b) => a - b);
    const gaps = centers.slice(1).map((x, i) => x - centers[i]);
    assert.ok(Math.max(...gaps) - Math.min(...gaps) < 0.05, `even dots at ${W}: ${gaps}`);
    assert.ok(Math.abs(centers[0] - 3) < 0.01 && Math.abs(centers.at(-1) - (W - 3)) < 0.01, 'dots reach both corners');
  }
});

test('边框在设备像素上对齐：线宽取整，框边落在整像素', () => {
  const calls = [];
  globalThis.Path2D = class { constructor(d) { this.d = d; } };
  const ctx = {
    transform: { a: 2.5, b: 0, c: 0, d: 2.5, e: 10.37, f: 4.6 },
    getTransform() { return this.transform; },
    setTransform(...m) { calls.push(['set', ...m]); },
    fill(path) { calls.push(['fill', path.d]); },
  };
  drawFrameObject(ctx, { frame_id: 'single', stroke_mm: 0.4 }, 100.3, 20.1, 180 / 25.4);
  const [, a, b, c, d, e, f] = calls[0];
  assert.deepEqual([a, b, c, d, e, f], [1, 0, 0, 1, 11, 5]);
  const s = Math.round(0.4 * 2.5 * 180 / 25.4);
  const W = Math.floor(10.37 + 100.3 * 2.5) - 11, H = Math.floor(4.6 + 20.1 * 2.5) - 5;
  assert.equal(calls[1][1], framePaths('single', W, H, s, 0)[0]);
  calls.length = 0;
  ctx.transform = { a: 0, b: 2, c: -2, d: 0, e: 50.5, f: 3.2 };
  drawFrameObject(ctx, { frame_id: 'double', stroke_mm: 0.3 }, 10, 5, 7);
  assert.deepEqual(calls[0].slice(1), [0, 1, -1, 0, 50, 4]);
  delete globalThis.Path2D;
});

test('文档校验：符号与边框对象', () => {
  const doc = (objects) => ({ schema_version: 1, width_mm: 60, height_mm: 12, dpi: 360, objects });
  const base = { x_mm: 1, y_mm: 1, width_mm: 8, height_mm: 8, rotation: 0 };
  validateDocument(doc([{ ...base, id: 'a', type: 'symbol', symbol_id: 'high-voltage' }, { ...base, id: 'b', type: 'frame', frame_id: 'hazard', stroke_mm: 0.4, corner_mm: 2 }]));
  assert.throws(() => validateDocument(doc([{ ...base, id: 'a', type: 'symbol', symbol_id: 'Bad Id' }])));
  assert.throws(() => validateDocument(doc([{ ...base, id: 'a', type: 'symbol' }])));
  assert.throws(() => validateDocument(doc([{ ...base, id: 'b', type: 'frame', frame_id: 'nope' }])));
  assert.throws(() => validateDocument(doc([{ ...base, id: 'b', type: 'frame', frame_id: 'single', stroke_mm: 9 }])));
  assert.ok(DEFAULT_FRAME_STROKE_MM > 0);
});

test('后端清单与前端一致', () => {
  const rust = fs.readFileSync('src/editor_library.rs', 'utf8');
  const packList = [...rust.matchAll(/\("([a-z]+)", include_str!\("\.\.\/web\/symbols-([a-z]+)\.json"\)\)/g)];
  assert.deepEqual(packList.map((m) => m[1]), [...SYMBOL_PACKS]);
  assert.ok(packList.every((m) => m[1] === m[2]));
  const frameBlock = rust.slice(rust.indexOf('pub const FRAME_IDS'), rust.indexOf('];', rust.indexOf('pub const FRAME_IDS')));
  assert.deepEqual([...frameBlock.matchAll(/"([a-z_]+)"/g)].map((m) => m[1]), FRAME_STYLES.map((f) => f.id));
});
