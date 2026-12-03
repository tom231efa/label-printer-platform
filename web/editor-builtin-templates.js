// Built-in templates: original layouts shipped as JSON packs, fetched on first use of the library.
// Each entry: { id, name, category, tape_mm | label_mm, keywords, fields?, document }.
import { clone, createObject, scaleObjectsInBounds, uuid } from './editor-model.js';

export const TEMPLATE_CATEGORIES = Object.freeze([
  { id: 'asset', name: '资产', icon: 'label' },
  { id: 'cable', name: '线缆', icon: 'link' },
  { id: 'storage', name: '仓储', icon: 'table' },
  { id: 'archive', name: '档案', icon: 'folder' },
  { id: 'office', name: '铭牌', icon: 'document' },
  { id: 'safety', name: '警示', icon: 'warning' },
  { id: 'expiry', name: '效期', icon: 'calendar' },
  { id: 'home', name: '收纳', icon: 'home' },
]);
/** Tape widths the library filters by; die-cut labels are their own group. */
export const TEMPLATE_TAPES = Object.freeze([6, 9, 12, 18, 24, 36]);
export const DIE_CUT = 'die';

const categoryIds = new Set(TEMPLATE_CATEGORIES.map((c) => c.id));
let packPromise = null;

/** Checks one pack and returns its entries; a malformed pack is rejected as a whole. */
export function readTemplatePack(pack) {
  if (!pack || !categoryIds.has(pack.category) || !Array.isArray(pack.templates)) throw new Error('模板包格式无效');
  return pack.templates.map((entry) => {
    const tape = entry.tape_mm, die = entry.label_mm;
    if (typeof entry.id !== 'string' || typeof entry.name !== 'string' || entry.category !== pack.category
      || !(TEMPLATE_TAPES.includes(tape) || (Array.isArray(die) && die.length === 2))
      || !Array.isArray(entry.keywords) || !entry.document || !Array.isArray(entry.document.objects)) throw new Error('模板包格式无效');
    return Object.freeze({ ...entry, kind: 'builtin' });
  });
}

/** Fetches every pack once; later calls share the result. */
export function loadBuiltinTemplates(fetchText = async (url) => { const res = await fetch(url); if (!res.ok) throw new Error('模板加载失败'); return res.text(); }) {
  packPromise ||= Promise.all(TEMPLATE_CATEGORIES.map((c) => fetchText(new URL(`./templates-${c.id}.json`, import.meta.url))))
    .then((texts) => texts.flatMap((t) => readTemplatePack(JSON.parse(t))))
    .catch((error) => { packPromise = null; throw error; });
  return packPromise;
}

/** Width group of an entry: a tape width in mm, or `DIE_CUT`. */
export const tapeGroup = (entry) => (entry.tape_mm ? entry.tape_mm : DIE_CUT);
export const categoryName = (id) => TEMPLATE_CATEGORIES.find((c) => c.id === id)?.name || '';

const normalize = (value) => String(value || '').trim().toLowerCase();
/** Every space-separated term must appear in the name, a keyword, the category or the width. */
export function matchesQuery(entry, query) {
  const terms = normalize(query).split(/\s+/).filter(Boolean);
  if (!terms.length) return true;
  const hay = [entry.name, categoryName(entry.category), ...(entry.keywords || []), entry.tape_mm ? `${entry.tape_mm}mm` : '模切']
    .map(normalize).join(' ');
  return terms.every((term) => hay.includes(term));
}

/**
 * Filters by category, width group and query, then sorts: entries for the loaded tape first,
 * the rest keep their catalog order.
 */
export function filterTemplates(list, { category = '', tape = '', query = '', loadedTape = null } = {}) {
  const rows = list.filter((entry) => (!category || entry.category === category)
    && (!tape || String(tapeGroup(entry)) === String(tape))
    && matchesQuery(entry, query));
  if (!loadedTape) return rows;
  return rows.map((entry, index) => ({ entry, index, fit: entry.tape_mm === loadedTape ? 0 : 1 }))
    .sort((a, b) => a.fit - b.fit || a.index - b.index).map((row) => row.entry);
}

/** Fresh ids so objects never collide with clipboard or snippet copies. */
function renumber(doc) {
  const groups = new Map();
  const mapped = (id) => { if (!groups.has(id)) groups.set(id, uuid()); return groups.get(id); };
  for (const table of doc.table_groups || []) table.id = mapped(table.id);
  for (const o of doc.objects) {
    o.id = uuid();
    if (o.group_id) o.group_id = mapped(o.group_id);
    if (o.table_group) o.table_group = mapped(o.table_group);
    if (o.link_id) o.link_id = mapped(`link:${o.link_id}`);
  }
}

/**
 * Turns a built-in entry into an ordinary editable document. With a tape template and the
 * printable height of the loaded tape (same width), content is scaled to fill that height.
 */
export function prepareBuiltinDocument(entry, { printableCrossMm = null, loadedTape = null, imageSettings = null } = {}) {
  const doc = clone(entry.document);
  doc.objects = doc.objects.map((o) => createObject(o.type, doc, o));
  renumber(doc);
  if (imageSettings && !Object.keys(doc.image_settings || {}).length) doc.image_settings = clone(imageSettings);
  const k = entry.tape_mm && entry.tape_mm === loadedTape && printableCrossMm > 0 ? printableCrossMm / doc.height_mm : 1;
  if (Math.abs(k - 1) > 0.005) scaleTapeDocument(doc, k, printableCrossMm);
  return doc;
}

/** Uniform scale of a tape layout; feed margins stay, barcode modules stay, bar heights follow. */
export function scaleTapeDocument(doc, k, crossMm) {
  const m = doc.margins_mm || { left: 0, right: 0 };
  const inner = doc.width_mm - m.left - m.right;
  const from = { x_mm: m.left, y_mm: 0, width_mm: inner, height_mm: doc.height_mm };
  const to = { x_mm: m.left, y_mm: 0, width_mm: inner * k, height_mm: crossMm };
  scaleObjectsInBounds(doc, doc.objects, from, to, { scaleFonts: true });
  for (const o of doc.objects) {
    if (o.type === 'barcode' && Number.isFinite(o.bar_height_mm)) o.bar_height_mm = Math.round(o.bar_height_mm * k * 10) / 10;
    if (Number.isFinite(o.letter_spacing_mm) && o.letter_spacing_mm) o.letter_spacing_mm = Math.round(o.letter_spacing_mm * k * 100) / 100;
  }
  // Table bounds were re-synced from the scaled cells; only the default cell font is left.
  for (const table of doc.table_groups || []) {
    if (Number.isFinite(table.font_size_mm)) table.font_size_mm = Math.round(table.font_size_mm * k * 100) / 100;
  }
  doc.width_mm = Math.round((m.left + inner * k + m.right) * 100) / 100;
  doc.height_mm = crossMm;
}
