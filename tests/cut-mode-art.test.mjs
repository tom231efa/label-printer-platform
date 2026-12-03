import test from 'node:test';
import assert from 'node:assert/strict';
import { CUT_MODE_ART_IDS, cutModeArt } from '../web/cut-mode-art.js';
import { LABEL_STYLE_PALETTE } from '../web/label-style-art-parts.js';

const EXPECTED = ['full', 'interval', 'half', 'none', 'end_cut', 'end_keep'];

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

const ownIds = (svg) => [...svg.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]);

test('切割方式插画正好覆盖 6 种方式', () => {
  assert.deepEqual([...CUT_MODE_ART_IDS], EXPECTED);
  assert.ok(Object.isFrozen(CUT_MODE_ART_IDS));
});

test('插画是同一网格上的单根内联 SVG，不含脚本、外部引用和禁用元素，颜色只取自调色表', () => {
  const palette = new Set(Object.values(LABEL_STYLE_PALETTE));
  for (const id of [...EXPECTED, 'no_such_mode']) {
    const svg = cutModeArt(id, { title: id });
    assert.match(svg, /^<svg [^>]*\bviewBox="0 0 96 40"/, id);
    assert.match(svg, /^<svg [^>]*\bclass="cut-mode-art"/, id);
    assert.match(svg, /^<svg [^>]*\brole="img"/, id);
    assert.match(svg, /^<svg [^>]*\bfocusable="false"/, id);
    assert.match(svg, new RegExp(`^<svg [^>]*\\baria-label="${id}"`), id);
    assert.ok(svg.endsWith('</svg>'), id);
    const names = parse(svg);
    assert.equal(names[0], 'svg');
    assert.equal(names.filter((name) => name === 'svg').length, 1, id);
    for (const banned of ['image', 'script', 'foreignObject', 'style', 'use', 'iframe', 'a', 'filter', 'mask', 'pattern']) assert.ok(!names.includes(banned), `${id} has no <${banned}>`);
    for (const name of names.filter((name) => /gradient/i.test(name))) assert.equal(name, 'linearGradient', `${id} uses <${name}>`);
    assert.doesNotMatch(svg, /href|@import|javascript:|\bon[a-z]+=|filter=|mask=|clip-path=/i, id);
    assert.equal(svg.replace('xmlns="http://www.w3.org/2000/svg"', '').match(/https?:/), null, id);
    for (const [, ref] of svg.matchAll(/url\(([^)]*)\)/g)) assert.match(ref, /^#[\w-]+$/, id);
    for (const [, family] of svg.matchAll(/font-family="([^"]*)"/g)) assert.equal(family, 'sans-serif', id);
    for (const [, colour] of svg.matchAll(/(?:fill|stroke|stop-color)="(#[0-9a-fA-F]{3,8})"/g)) assert.ok(palette.has(colour), `${id} uses ${colour}`);
    assert.doesNotMatch(svg, /(?:fill|stroke|stop-color)="(?!#|none"|url\(#)/, `${id} names colours only from the palette`);
  }
});

test('插画两两不同，与占位图也不同；id 带前缀且合并后不重复，引用都在本图内', () => {
  const drawings = EXPECTED.map((id) => cutModeArt(id, { title: 'x' }));
  const placeholder = cutModeArt('no_such_mode', { title: 'x' });
  assert.equal(new Set([...drawings, placeholder]).size, drawings.length + 1);
  assert.deepEqual(ownIds(placeholder), []);
  const ids = drawings.flatMap(ownIds);
  assert.equal(new Set(ids).size, ids.length, 'no id repeats across the drawings');
  EXPECTED.forEach((mode, i) => {
    const own = new Set(ownIds(drawings[i]));
    for (const id of own) assert.ok(id.startsWith(`cut-${mode}-`), `${id} carries the cut-${mode}- prefix`);
    for (const [, ref] of drawings[i].matchAll(/url\(#([^)]+)\)/g)) assert.ok(own.has(ref), `${mode} defines #${ref}`);
  });
});

test('切刀记号的数量对应各方式的切口：全切与半切 2 处，间隔与结束后切断 1 处，其余没有', () => {
  // The cutter's mark is the only shape filled with the accent colour.
  const marks = (id) => cutModeArt(id).split(`fill="${LABEL_STYLE_PALETTE.accent}"`).length - 1;
  assert.deepEqual(Object.fromEntries(EXPECTED.map((id) => [id, marks(id)])),
    { full: 2, interval: 1, half: 2, none: 0, end_cut: 1, end_keep: 0 });
});

test('半切是平面画法：一条外框连续的带子，半切处是贯穿带子的醒目虚线，上方带 2 个刀刃', () => {
  const svg = cutModeArt('half');
  const { accent } = LABEL_STYLE_PALETTE;
  assert.doesNotMatch(svg, /gradient|url\(/i, 'flat: no gradients');
  assert.doesNotMatch(svg, new RegExp(`fill="${LABEL_STYLE_PALETTE.liner}"`), 'no backing paper drawn in depth');
  assert.equal(svg.split(`fill="${accent}"`).length - 1, 2, 'two blades');
  // One continuous outline: a single closed piece in the accent colour, no gap between labels.
  const outlines = [...svg.matchAll(new RegExp(`<path d="([^"]*)" fill="none" stroke="${accent}"`, 'g'))].map((m) => m[1]);
  assert.equal(outlines.length, 1, 'one piece of strip');
  assert.equal(outlines[0].match(/M/g).length, 1, 'the outline is one unbroken path');
  assert.match(outlines[0], /Z$/, 'and it is closed');
  // The half cuts: bold dashed lines in the accent colour running the full height of the strip.
  const cuts = [...svg.matchAll(/<line [^>]*stroke-dasharray="[^"]*"[^>]*\/>/g)].map((m) => m[0]);
  assert.equal(cuts.length, 2, 'two half cuts');
  for (const cut of cuts) {
    assert.match(cut, new RegExp(`stroke="${accent}"`));
    assert.ok(+cut.match(/stroke-width="([\d.]+)"/)[1] > 1.3, 'bolder than the faint boundaries');
  }
  // Unlike the uncut strip, whose boundaries are faint grey dashes.
  assert.doesNotMatch(cutModeArt('none'), new RegExp(`<line [^>]*stroke="${accent}"`));
});

test('未知 id 返回占位图，不抛异常；标题经过转义，空标题有默认名称', () => {
  assert.equal(cutModeArt('nope'), cutModeArt(undefined));
  assert.equal(cutModeArt('nope', { title: 'a' }), cutModeArt('__proto__', { title: 'a' }));
  assert.equal(cutModeArt('nope', { title: 'a' }), cutModeArt('toString', { title: 'a' }));
  assert.match(cutModeArt('full'), /aria-label="切割方式"/);
  const svg = cutModeArt('full', { title: '<b>"全切" & \'x\'</b>' });
  assert.match(svg, /aria-label="&lt;b&gt;&quot;全切&quot; &amp; &#39;x&#39;&lt;\/b&gt;"/);
  assert.doesNotMatch(svg, /<b>/);
  parse(svg);
});
