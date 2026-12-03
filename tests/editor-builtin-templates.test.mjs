// Built-in template data: catalog coverage, document validity, fit inside the printable area on
// every supported head, no squeezed text and scannable barcode settings.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import {
  DIE_CUT, TEMPLATE_CATEGORIES, TEMPLATE_TAPES, filterTemplates, loadBuiltinTemplates, matchesQuery,
  prepareBuiltinDocument, readTemplatePack, scaleTapeDocument, tapeGroup,
} from '../web/editor-builtin-templates.js';
import { validateDocument } from '../web/editor-model.js';
import { layoutText } from '../web/editor-text-layout.js';
import { resolveDateTimeText } from '../web/editor-datetime.js';
import { sequenceValue } from '../web/editor-sequence.js';

const templates = TEMPLATE_CATEGORIES.flatMap((c) => readTemplatePack(JSON.parse(fs.readFileSync(`web/templates-${c.id}.json`, 'utf8'))));

// Printable dots across the tape for each head family the platform drives (feed = head dpi).
const HEADS = [
  { dpi: 360, dots: { 6: 64, 9: 106, 12: 150, 18: 234, 24: 320, 36: 454 } },
  { dpi: 180, dots: { 6: 32, 9: 50, 12: 70, 18: 112, 24: 128 } },
  { dpi: 360, dots: { 6: 72, 9: 108, 12: 144, 18: 216, 24: 288, 36: 384 } },
  { dpi: 360, dots: { 24: 256 } },
  { dpi: 180, dots: { 6: 36, 9: 54, 12: 72, 18: 108, 24: 128 } },
  { dpi: 180, dots: { 18: 96 } },
  { dpi: 300, dots: { 6: 60, 9: 90, 12: 120, 18: 180, 24: 240, 36: 361 } },
  { dpi: 270, dots: { 6: 54, 9: 81, 12: 108, 18: 162, 24: 192 } },
];
/** Every way a template is opened: design size, and scaled to each matching tape. */
function variants(entry) {
  const out = [{ label: 'design', doc: prepareBuiltinDocument(entry) }];
  if (!entry.tape_mm) return out;
  for (const head of HEADS) {
    const dots = head.dots[entry.tape_mm];
    if (!dots) continue;
    const cross = dots * 25.4 / head.dpi;
    out.push({ label: `${head.dpi}dpi/${dots}`, doc: prepareBuiltinDocument(entry, { printableCrossMm: cross, loadedTape: entry.tape_mm }) });
  }
  return out;
}

// Conservative glyph advance in em for a sans-serif CJK UI font (real fonts are narrower for Latin).
function advanceEm(ch, bold) {
  let em;
  if (/[⺀-鿿＀-￯　-〿℃—]/.test(ch)) em = 1;
  else if (/[A-Z]/.test(ch)) em = 0.7;
  else if (/[a-z]/.test(ch)) em = 0.58;
  else if (/[0-9]/.test(ch)) em = 0.6;
  else if (ch === ' ') em = 0.3;
  else em = 0.45;
  return em * (bold ? 1.05 : 1);
}

test('the catalog covers every scene and width with original, well-described entries', () => {
  assert.ok(templates.length >= 24 && templates.length <= 64, `${templates.length} templates`);
  assert.equal(new Set(templates.map((t) => t.id)).size, templates.length, 'ids are unique');
  assert.equal(new Set(templates.map((t) => t.name)).size, templates.length, 'names are unique');
  for (const category of TEMPLATE_CATEGORIES) {
    const count = templates.filter((t) => t.category === category.id).length;
    assert.ok(count >= 3 && count <= 10, `${category.name}: ${count}`);
    assert.ok(category.name.length <= 2, 'category names are two characters');
  }
  for (const tape of [12, 18, 24, 36]) assert.ok(templates.filter((t) => t.tape_mm === tape).length >= 3, `${tape} mm`);
  for (const tape of [6, 9]) assert.ok(templates.filter((t) => t.tape_mm === tape).length >= 2, `${tape} mm`);
  assert.ok(templates.filter((t) => tapeGroup(t) === DIE_CUT).length >= 2, 'die-cut sizes');
  for (const t of templates) {
    assert.ok(t.name.length >= 2 && t.name.length <= 12, t.id);
    assert.ok(t.keywords.length >= 4 && t.keywords.every((k) => typeof k === 'string' && k.trim()), t.id);
    assert.ok(t.id.startsWith(`${t.category}-`), t.id);
  }
});

test('every template is a valid document as stored and as opened on every head', () => {
  for (const t of templates) {
    validateDocument(t.document);
    for (const { label, doc } of variants(t)) {
      assert.doesNotThrow(() => validateDocument({ ...doc, dpi: 360 }), `${t.id} ${label}`);
      assert.equal(new Set(doc.objects.map((o) => o.id)).size, doc.objects.length);
      assert.ok(doc.objects.every((o) => !t.document.objects.some((s) => s.id === o.id)), 'opened copies get fresh ids');
    }
  }
});

test('objects stay inside the printable area, scaled or not', () => {
  for (const t of templates) {
    for (const { label, doc } of variants(t)) {
      const m = doc.margins_mm, top = t.tape_mm ? 0 : m.top, bottom = doc.height_mm - (t.tape_mm ? 0 : m.bottom);
      for (const o of doc.objects) {
        assert.ok(o.rotation === 0 || o.rotation === 180, `${t.id}: layouts stay axis-aligned (0 or 180 deg)`);
        const where = `${t.id} ${label} ${o.name || o.type}`;
        assert.ok(o.x_mm >= m.left - 0.01 && o.x_mm + o.width_mm <= doc.width_mm - m.right + 0.01, `${where} feed axis`);
        assert.ok(o.y_mm >= top - 0.01 && o.y_mm + o.height_mm <= bottom + 0.01, `${where} cross axis`);
      }
    }
  }
});

test('text keeps its design size: no squeezing at the design width', () => {
  for (const t of templates) {
    const doc = prepareBuiltinDocument(t), scale = doc.dpi / 25.4;
    const seq = doc.sequence?.enabled ? doc.sequence : null;
    for (const o of doc.objects.filter((x) => x.type === 'text' || x.type === 'datetime')) {
      const content = o.type === 'datetime'
        ? resolveDateTimeText(o, { now: new Date(2026, 11, 28, 23, 59) }).text
        : String(o.text).replace(/\{\{打印序号\}\}/g, seq ? sequenceValue(seq, 999) : '').replace(/\{\{([^{}]+)\}\}/g, (_, k) => (k === '档号' ? '2026-WS-0001' : k));
      const measure = (ch, px) => advanceEm(ch, o.bold) * px;
      const r = layoutText(measure, o, content, o.width_mm * scale, o.height_mm * scale, scale);
      assert.ok(r.fits, `${t.id}: ${content}`);
      assert.ok(r.scaleX >= 0.999 && r.fontMm >= o.font_size_mm * 0.999, `${t.id}: "${content}" squeezed (x${r.scaleX.toFixed(2)}, font ${r.fontMm.toFixed(2)})`);
      assert.ok(o.font_size_mm >= 2 || t.tape_mm === 6 || t.tape_mm === 9 || t.tape_mm === 12, `${t.id}: smallest text on wide tapes is 2 mm`);
      assert.ok(o.font_size_mm >= 1.8, `${t.id}: text is at least 1.8 mm`);
    }
  }
});

test('barcodes use scannable sizes and their quiet zones never cover other content', () => {
  const intersects = (a, b) => a.x_mm < b.x_mm + b.width_mm - 0.01 && b.x_mm < a.x_mm + a.width_mm - 0.01 && a.y_mm < b.y_mm + b.height_mm - 0.01 && b.y_mm < a.y_mm + a.height_mm - 0.01;
  let count = 0;
  for (const t of templates) {
    for (const o of t.document.objects.filter((x) => x.type === 'barcode')) {
      count += 1;
      assert.equal(o.size_mode, 'mm', t.id);
      if (o.symbology === 'CODE_128') {
        assert.ok(o.narrow_bar_mm >= 0.25 && o.bar_height_mm >= 5, `${t.id}: 1D bars`);
      } else {
        assert.equal(o.symbology, 'QR_CODE', t.id);
        assert.ok(o.narrow_bar_mm >= 0.28 && o.width_mm === o.height_mm, `${t.id}: 2D modules`);
      }
      for (const other of t.document.objects.filter((x) => x !== o && x.type !== 'rect')) assert.ok(!intersects(o, other), `${t.id}: ${other.name || other.type} under a barcode`);
    }
  }
  assert.ok(count >= 8, 'barcodes and QR codes are used across the catalog');
});

test('linked fields, sequences and data placeholders are consistent', () => {
  for (const t of templates) {
    const links = new Map();
    for (const o of t.document.objects.filter((x) => x.link_id)) links.set(o.link_id, [...(links.get(o.link_id) || []), o]);
    for (const [id, members] of links) {
      assert.ok(members.length >= 2, `${t.id}: link ${id} pairs objects`);
      assert.equal(new Set(members.map((o) => o.text)).size, 1, `${t.id}: linked objects share their text`);
    }
    const used = new Set(t.document.objects.flatMap((o) => [...String(o.text || '').matchAll(/\{\{([^{}]+)\}\}/g)].map((m) => m[1])));
    assert.deepEqual([...used].sort(), [...(t.fields || [])].sort(), `${t.id}: declared fields`);
    if (used.has('打印序号')) assert.equal(t.document.sequence?.enabled, true, `${t.id}: sequence on`);
  }
});

test('opening on a matching tape scales layout, fonts and bar heights to the printable height', () => {
  const entry = templates.find((t) => t.id === 'asset-tag-24');
  const doc = prepareBuiltinDocument(entry, { printableCrossMm: 320 * 25.4 / 360, loadedTape: 24 });
  const k = (320 * 25.4 / 360) / entry.document.height_mm;
  assert.ok(Math.abs(doc.height_mm - 320 * 25.4 / 360) < 1e-9);
  assert.ok(Math.abs(doc.width_mm - (2 + 72 * k + 2)) < 0.01, 'length grows with the content, end margins stay');
  const name = doc.objects.find((o) => o.name === '设备名称'), source = entry.document.objects.find((o) => o.name === '设备名称');
  assert.ok(Math.abs(name.font_size_mm - Math.round(source.font_size_mm * k * 100) / 100) < 1e-9);
  const bc = doc.objects.find((o) => o.type === 'barcode');
  assert.equal(bc.narrow_bar_mm, 0.25, 'modules keep their width');
  assert.equal(bc.bar_height_mm, Math.round(6 * k * 10) / 10);
  const other = prepareBuiltinDocument(entry, { printableCrossMm: 10.58, loadedTape: 12 });
  assert.equal(other.height_mm, entry.document.height_mm, 'another tape width opens unscaled');
  const die = templates.find((t) => !t.tape_mm);
  assert.equal(prepareBuiltinDocument(die, { printableCrossMm: 20, loadedTape: 24 }).height_mm, die.document.height_mm, 'die-cut labels never scale');
  const withSettings = prepareBuiltinDocument(entry, { imageSettings: { algorithm: 'threshold' } });
  assert.deepEqual(withSettings.image_settings, { algorithm: 'threshold' });
});

test('scaleTapeDocument keeps tables, groups and links coherent', () => {
  const entry = templates.find((t) => t.id === 'expiry-sample-24');
  const doc = prepareBuiltinDocument(entry);
  const tableId = doc.table_groups[0].id;
  assert.ok(doc.objects.filter((o) => o.table_group).every((o) => o.table_group === tableId && o.group_id === tableId), 'table ids were renumbered together');
  scaleTapeDocument(doc, 1.25, 22.5);
  const rects = doc.objects.filter((o) => o.table_group && o.type === 'rect');
  const right = Math.max(...rects.map((o) => o.x_mm + o.width_mm));
  assert.ok(Math.abs(doc.table_groups[0].width_mm - (right - doc.table_groups[0].x_mm)) < 1e-6, 'table bounds follow the cells');
  const linked = prepareBuiltinDocument(templates.find((t) => t.id === 'asset-tag-24')).objects.filter((o) => o.link_id);
  assert.equal(new Set(linked.map((o) => o.link_id)).size, 1);
  assert.notEqual(linked[0].link_id, 'asset-no', 'link ids are fresh');
});

test('filters, search and loaded-tape ordering', () => {
  assert.deepEqual(filterTemplates(templates, { category: 'safety', tape: '12' }).map((t) => t.id), ['safety-hot-12']);
  assert.ok(filterTemplates(templates, { tape: DIE_CUT }).every((t) => !t.tape_mm));
  assert.ok(filterTemplates(templates, { query: '资产 二维码' }).every((t) => matchesQuery(t, '资产') && matchesQuery(t, '二维码')));
  assert.deepEqual(filterTemplates(templates, { query: '24mm 警示' }).map((t) => t.id), ['safety-shock-24']);
  assert.equal(filterTemplates(templates, { query: '没有这种模板' }).length, 0);
  const sorted = filterTemplates(templates, { loadedTape: 9 });
  const firstOther = sorted.findIndex((t) => t.tape_mm !== 9);
  assert.ok(firstOther > 0 && sorted.slice(firstOther).every((t) => t.tape_mm !== 9), 'loaded tape first');
  assert.deepEqual(sorted.slice(firstOther).map((t) => t.id), templates.filter((t) => t.tape_mm !== 9).map((t) => t.id), 'others keep catalog order');
  assert.deepEqual(TEMPLATE_TAPES, [6, 9, 12, 18, 24, 36]);
});

test('packs load once on demand and malformed packs are rejected', async () => {
  let calls = 0;
  const fetchText = async (url) => { calls += 1; return fs.readFileSync(url, 'utf8'); };
  const [a, b] = await Promise.all([loadBuiltinTemplates(fetchText), loadBuiltinTemplates(fetchText)]);
  assert.equal(a, b);
  assert.equal(a.length, templates.length);
  assert.equal(calls, TEMPLATE_CATEGORIES.length);
  assert.throws(() => readTemplatePack({ category: 'nope', templates: [] }));
  assert.throws(() => readTemplatePack({ category: 'asset', templates: [{ id: 'x', name: 'x', category: 'asset', tape_mm: 7, keywords: [], document: { objects: [] } }] }));
});

test('R3-9: 原生模板搜索通过改名前旧全称也能命中对应模板', () => {
  const cases = [
    ['热缩套管标', 'cable-hse-tube-12'],
    ['热缩套管', 'cable-hse-tube-12'],
    ['热缩管标', 'cable-hse-tube-12'],
    ['预切旗帜标', 'cable-fle-flag-21x45'],
    ['预切旗帜', 'cable-fle-flag-21x45'],
    ['模切旗帜标', 'cable-fle-flag-21x45'],
    ['周转箱连号', 'storage-crate-24'],
    ['周转箱流水号', 'storage-crate-24'],
    ['眼镜吊牌标', 'storage-glasses-35x21'],
    ['眼镜吊牌', 'storage-glasses-35x21'],
    ['眼镜标签', 'storage-glasses-35x21'],
  ];
  for (const [query, expectedId] of cases) {
    const hits = filterTemplates(templates, { query }).map((t) => t.id);
    assert.ok(hits.includes(expectedId), `native search for "${query}" must match ${expectedId}, got ${JSON.stringify(hits)}`);
  }
});
