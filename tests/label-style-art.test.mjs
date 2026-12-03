import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { LABEL_STYLE_ART_IDS, LABEL_STYLE_PALETTE, labelStyleArt } from '../web/label-style-art.js';

const EXPECTED = [
  'general', 'vertical_text', 'mix_length', 'ribbon_repeat', 'import_horizontal', 'import_vertical', 'asset', 'address',
  'barcode', 'die_cut', 'faceplate', 'patch_panel', 'punchdown_block', 'block_66', 'terminal_block',
  'breaker_box', 'cable_wrap', 'cable_flag', 'diecut_flag', 'self_laminating', 'heat_shrink', 'pvc_tube',
];
const SPECIAL_SHAPE_IDS = [
  'round_label', 'cd_dvd_label', 'oval_label', 'wristband',
  'price_tag', 'glasses_tag', 'self_expiring', 'folder_index',
];

/** Reads the exact id list from Rust catalog source so backend and SVG art cannot drift. */
function backendCatalogIds() {
  const src = fs.readFileSync(new URL('../src/label_types/catalog.rs', import.meta.url), 'utf8');
  return [...src.matchAll(/id:\s*"([^"]+)"/g)].map((m) => m[1]);
}

/** Checks the markup is one well-formed <svg> element and returns the element names used. */
function parse(svg) {
  const names = [], stack = [];
  let roots = 0;
  const body = svg.replace(/>[^<]*</g, '><');
  for (const [, close, name, attrs, selfClose] of body.matchAll(/<(\/?)([a-zA-Z][\w:-]*)([^>]*?)(\/?)>/g)) {
    assert.doesNotMatch(attrs, /<|>/, `attribute text of <${name}> is escaped`);
    if (close) { assert.equal(stack.pop(), name, `</${name}> closes the open element`); continue; }
    if (stack.length === 0) roots += 1;
    names.push(name);
    if (!selfClose) stack.push(name);
  }
  assert.equal(stack.length, 0, 'every element is closed');
  assert.equal(roots, 1, 'a single root element');
  assert.equal(body.replace(/<[^>]*>/g, ''), '', 'nothing outside the root element');
  return names;
}

test('每种版式都有一张插画，清单与目录 id 一致', () => {
  const rustIds = backendCatalogIds();
  assert.equal(rustIds.length, 30);
  assert.deepEqual([...rustIds].sort(), [...EXPECTED, ...SPECIAL_SHAPE_IDS].sort());
  assert.deepEqual([...LABEL_STYLE_ART_IDS].sort(), [...EXPECTED].sort());
  assert.equal(LABEL_STYLE_ART_IDS.length, 22);
});

test('插画是同一网格上的单根内联 SVG，不含脚本、外部引用和禁用元素', () => {
  for (const id of [...EXPECTED, 'no_such_style']) {
    const svg = labelStyleArt(id, { title: id });
    assert.match(svg, /^<svg [^>]*\bviewBox="0 0 96 60"/, id);
    assert.match(svg, /^<svg [^>]*\brole="img"/, id);
    assert.match(svg, /^<svg [^>]*\bfocusable="false"/, id);
    assert.match(svg, new RegExp(`^<svg [^>]*\\baria-label="${id}"`), id);
    assert.ok(svg.endsWith('</svg>'), id);
    const names = parse(svg);
    assert.equal(names[0], 'svg');
    assert.equal(names.filter((name) => name === 'svg').length, 1, id);
    for (const banned of ['image', 'script', 'foreignObject', 'style', 'use', 'iframe', 'a', 'filter', 'mask', 'pattern']) assert.ok(!names.includes(banned), `${id} has no <${banned}>`);
    // The only paint server allowed is a plain linear gradient.
    for (const name of names.filter((name) => /gradient/i.test(name))) assert.equal(name, 'linearGradient', `${id} uses <${name}>`);
    assert.doesNotMatch(svg, /href|@import|javascript:|\bon[a-z]+=|filter=|mask=|clip-path=/i, id);
    // The namespace declaration is the only URL; any url() points inside the drawing.
    assert.equal(svg.replace('xmlns="http://www.w3.org/2000/svg"', '').match(/https?:/), null, id);
    for (const [, ref] of svg.matchAll(/url\(([^)]*)\)/g)) assert.match(ref, /^#[\w-]+$/, id);
    for (const [, family] of svg.matchAll(/font-family="([^"]*)"/g)) assert.equal(family, 'sans-serif', id);
    // Colours come from the palette only.
    const palette = new Set(Object.values(LABEL_STYLE_PALETTE));
    for (const [, colour] of svg.matchAll(/(?:fill|stroke|stop-color)="(#[0-9a-fA-F]{3,8})"/g)) assert.ok(palette.has(colour), `${id} uses ${colour}`);
    assert.doesNotMatch(svg, /(?:fill|stroke|stop-color)="(?!#|none"|url\(#)/, `${id} names colours only from the palette`);
  }
});

test('插画互不相同，与占位图也不同；合并到同一页时 id 不冲突，引用都在本图内', () => {
  const drawings = EXPECTED.map((id) => labelStyleArt(id, { title: 'x' }));
  const placeholder = labelStyleArt('no_such_style', { title: 'x' });
  assert.equal(new Set([...drawings, placeholder]).size, drawings.length + 1);
  assert.doesNotMatch(placeholder, /\sid="/);
  const ids = drawings.flatMap((svg) => [...svg.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
  assert.equal(new Set(ids).size, ids.length, 'no id repeats across the 21 drawings');
  EXPECTED.forEach((style, i) => {
    const own = new Set([...drawings[i].matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]));
    for (const id of own) assert.ok(id.startsWith(`${style}-`), `${id} carries the style prefix`);
    for (const [, ref] of drawings[i].matchAll(/url\(#([^)]+)\)/g)) assert.ok(own.has(ref), `${style} defines #${ref}`);
  });
});

test('有立体关系的 6 种版式画成带明暗的 2.5D，其余保持平面', () => {
  const solid = ['cable_wrap', 'cable_flag', 'diecut_flag', 'self_laminating', 'heat_shrink', 'pvc_tube'];
  for (const id of EXPECTED) {
    const svg = labelStyleArt(id, { title: id });
    if (solid.includes(id)) {
      assert.match(svg, /<linearGradient /, `${id} is shaded`);
      assert.match(svg, /<ellipse /, `${id} shows round end faces`);
    } else {
      assert.doesNotMatch(svg, /<linearGradient|<ellipse/, `${id} stays flat`);
    }
  }
});

test('未知 id 返回占位图，不抛异常；标题经过转义', () => {
  assert.equal(labelStyleArt('nope'), labelStyleArt(undefined));
  assert.equal(labelStyleArt('nope', { title: 'a' }), labelStyleArt('__proto__', { title: 'a' }));
  assert.match(labelStyleArt('nope'), /aria-label="[^"]+"/);
  const svg = labelStyleArt('general', { title: '<b>"通用" & \'x\'</b>' });
  assert.match(svg, /aria-label="&lt;b&gt;&quot;通用&quot; &amp; &#39;x&#39;&lt;\/b&gt;"/);
  assert.doesNotMatch(svg, /<b>/);
  parse(svg);
});

/** End points of the absolute commands in a path, in order. */
function pathPoints(d) {
  const arity = { M: 2, L: 2, H: 1, V: 1, Q: 4, C: 6, A: 7, Z: 0 };
  const points = [];
  let x = 0, y = 0;
  for (const [, cmd, args] of d.matchAll(/([MLHVQCAZ])([^MLHVQCAZ]*)/g)) {
    const nums = (args.match(/-?\d*\.?\d+/g) ?? []).map(Number);
    for (let i = 0; i + arity[cmd] <= nums.length && arity[cmd] > 0; i += arity[cmd]) {
      const p = nums.slice(i, i + arity[cmd]);
      if (cmd === 'H') x = p[0];
      else if (cmd === 'V') y = p[0];
      else [x, y] = p.slice(-2);
      points.push([x, y]);
    }
  }
  return points;
}

test('模切旗帜：旗面有水平折线、背面倒置，走纸后缘伸出窄绕线尾', () => {
  const svg = labelStyleArt('diecut_flag', { title: 'x' });
  const folds = [...svg.matchAll(/<line x1="([\d.]+)" y1="([\d.]+)" x2="([\d.]+)" y2="([\d.]+)"[^>]*stroke-dasharray=/g)]
    .map((m) => m.slice(1).map(Number));
  assert.equal(folds.length, 1, 'one fold line');
  const [x1, y1, x2, y2] = folds[0];
  assert.equal(y1, y2, 'the fold line is horizontal');
  assert.ok(x2 - x1 > 40, 'the fold runs across the face');
  assert.match(svg, /<text [^>]*transform="rotate\(180 /, 'the back panel is printed upside down');

  const outline = svg.match(new RegExp(`<path d="([^"]+)" fill="none" stroke="${LABEL_STYLE_PALETTE.accent}" stroke-width="1.3"/>`));
  assert.ok(outline, 'the label has one outline');
  const points = pathPoints(outline[1]);
  const face = points.filter(([x]) => x >= x1 - 2), tail = points.filter(([x]) => x < x1 - 2);
  const span = (pts) => Math.max(...pts.map(([, y]) => y)) - Math.min(...pts.map(([, y]) => y));
  const faceTop = Math.min(...face.map(([, y]) => y)), faceBottom = Math.max(...face.map(([, y]) => y));
  assert.ok(Math.abs(y1 - (faceTop + faceBottom) / 2) < 0.5, 'the fold splits the face in half');
  assert.ok(Math.min(...tail.map(([x]) => x)) < x1 - 15, 'the tail runs out from the face');
  assert.ok(span(tail) < span(face) * 0.5, 'the tail is much narrower than the face');
});
