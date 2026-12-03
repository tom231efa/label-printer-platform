import { sequenceDefaults, sequenceValue, validateSequence } from './editor-sequence.js';
import { validateBarcodeObject } from './editor-barcode.js';
import { DEFAULT_MARGINS, contentBox, pageLayoutWarnings, snapToMarginBox } from './editor-page.js';
import { defaultDateTimeOffset, resolveDateTimeText, toLocalIsoString, validateDateTimeObject } from './editor-datetime.js';
import { LINE_STYLE_IDS, SHAPE_TYPES, validateShapeObject } from './editor-shapes.js';
import { validateTextFields } from './editor-text-layout.js';
import { validateFrameObject } from './editor-frames.js';
import { validateSymbolObject } from './editor-symbols.js';
import { snapRectToGuides, snapResizeDeltaToGuides, validateDocumentGuides } from './editor-canvas-guides.js';
import { isObjectSizeLocked, isSelectionSizeLocked, validateTableBordersAndLocks } from './editor-table-borders.js';
import { validateTableCellContent } from './editor-table-cell-content.js';

export const PRINTABLE_DOTS = { 6: 64, 9: 106, 12: 150, 18: 234, 24: 320, 36: 454 };
export const OBJECT_NAMES = {
  text: '文字', datetime: '日期/时间', image: '图片',
  rect: '矩形', ellipse: '椭圆', line: '直线', polygon: '多边形', arc: '圆弧', barcode: '条码',
  symbol: '符号', frame: '边框',
};
export const OBJECT_DEFAULT_SIZES = Object.freeze({
  text: Object.freeze({ width_mm: 30, height_mm: 8, font_size_mm: 4, keepAspect: false }),
  datetime: Object.freeze({ width_mm: 30, height_mm: 8, font_size_mm: 3.5, keepAspect: false }),
  symbol: Object.freeze({ width_mm: 12, height_mm: 10, font_size_mm: 6, keepAspect: true }),
  rect: Object.freeze({ width_mm: 30, height_mm: 8, keepAspect: false }),
  ellipse: Object.freeze({ width_mm: 30, height_mm: 8, keepAspect: false }),
  line: Object.freeze({ width_mm: 30, height_mm: 2, keepAspect: false }),
  polygon: Object.freeze({ width_mm: 16, height_mm: 16, keepAspect: true }),
  arc: Object.freeze({ width_mm: 16, height_mm: 16, keepAspect: true }),
  barcode: Object.freeze({ width_mm: 32, height_mm: 16, keepAspect: false }),
  qrcode: Object.freeze({ width_mm: 16, height_mm: 16, keepAspect: true }),
  image: Object.freeze({ width_mm: 45, height_mm: 30, keepAspect: true }),
  table: Object.freeze({ width_mm: 60, height_mm: 24, font_size_mm: 2.5, padding_mm: 0.5, keepAspect: false }),
});
const SQUARE_2D_SYMBOLOGIES = new Set([
  'QR_CODE', 'MICRO_QR_CODE', 'QR_CODE_MODEL_1', 'DATA_MATRIX', 'MAXICODE', 'AZTEC',
]);

function estimateTextEms(text) {
  const firstLine = String(text ?? '').split(/\r?\n/)[0] || '';
  let ems = 0;
  for (const ch of [...firstLine]) ems += /[\u2e80-\uffff]/.test(ch) ? 1 : 0.6;
  return ems;
}

const floorFontMm = (value) => Math.max(0.5, Math.floor(value * 10 + 1e-9) / 10);
const round2 = (value) => Math.round(value * 100) / 100;

/**
 * Resolves a staggered insertion position inside `box` when the default `(x_mm, y_mm)` is already
 * occupied by a visible object. Prefers clean non-overlapping space to the right or below; falls
 * back to a clamped diagonal cascade so newly inserted objects remain clearly visible.
 */
export function resolveStaggeredPosition(
  document,
  { x_mm, y_mm, width_mm, height_mm },
  box,
  { stepX = 4, stepY = 2.5, thresholdMm = 1.5 } = {},
) {
  const existing = (document?.objects || []).filter((o) => !o.hidden);
  const minX = box.x_mm;
  const minY = box.y_mm;
  const maxX = box.x_mm + Math.max(0, box.width_mm - width_mm);
  const maxY = box.y_mm + Math.max(0, box.height_mm - height_mm);
  const startX = clamp(Number.isFinite(x_mm) ? x_mm : minX, minX, maxX);
  const startY = clamp(Number.isFinite(y_mm) ? y_mm : minY, minY, maxY);
  if (!existing.length) return { x_mm: startX, y_mm: startY };

  const minOriginDist = (cx, cy) => existing.reduce(
    (best, o) => Math.min(best, Math.hypot((Number(o.x_mm) || 0) - cx, (Number(o.y_mm) || 0) - cy)),
    Infinity,
  );
  const isOccupied = (cx, cy) => minOriginDist(cx, cy) < thresholdMm;
  const overlapsAny = (cx, cy) => existing.some((o) => (
    cx < o.x_mm + o.width_mm - 0.1
    && cx + width_mm > o.x_mm + 0.1
    && cy < o.y_mm + o.height_mm - 0.1
    && cy + height_mm > o.y_mm + 0.1
  ));

  if (!isOccupied(startX, startY) && !overlapsAny(startX, startY)) return { x_mm: startX, y_mm: startY };
  const spanX = Math.max(0, maxX - minX);
  const spanY = Math.max(0, maxY - minY);
  if (spanX <= 0.05 && spanY <= 0.05) return { x_mm: startX, y_mm: startY };

  // 1. Try clean right placement on the same row band.
  const sameRow = existing.filter((o) => o.y_mm < startY + height_mm - 0.1 && o.y_mm + o.height_mm > startY + 0.1);
  if (sameRow.length) {
    const rightX = round2(Math.max(...sameRow.map((o) => o.x_mm + o.width_mm)) + 2);
    if (rightX <= maxX + 1e-6 && !isOccupied(rightX, startY) && !overlapsAny(rightX, startY)) {
      return { x_mm: clamp(rightX, minX, maxX), y_mm: startY };
    }
  }
  // 2. Try clean placement below objects occupying the start column band.
  const sameCol = existing.filter((o) => o.x_mm < startX + width_mm - 0.1 && o.x_mm + o.width_mm > startX + 0.1);
  if (sameCol.length) {
    const belowY = round2(Math.max(...sameCol.map((o) => o.y_mm + o.height_mm)) + 1.5);
    if (belowY <= maxY + 1e-6 && !isOccupied(startX, belowY) && !overlapsAny(startX, belowY)) {
      return { x_mm: startX, y_mm: clamp(belowY, minY, maxY) };
    }
  }
  // 3. Fallback: clamped diagonal cascade inside `box`, preferring non-overlapping then staggered origins.
  let best = { x_mm: startX, y_mm: startY, dist: minOriginDist(startX, startY) };
  let firstUnoccupied = null;
  for (let k = 1; k <= 24; k++) {
    const rawX = startX + k * stepX;
    const rawY = startY + k * stepY;
    const cx = spanX > 0.05
      ? round2(clamp(rawX <= maxX ? rawX : minX + ((rawX - minX) % Math.max(stepX, spanX)), minX, maxX))
      : startX;
    const cy = spanY > 0.05
      ? round2(clamp(rawY <= maxY ? rawY : minY + ((rawY - minY) % Math.max(stepY, spanY)), minY, maxY))
      : startY;
    const dist = minOriginDist(cx, cy);
    if (dist >= thresholdMm && !overlapsAny(cx, cy)) return { x_mm: cx, y_mm: cy };
    if (dist >= thresholdMm && !firstUnoccupied) firstUnoccupied = { x_mm: cx, y_mm: cy };
    if (dist > best.dist) best = { x_mm: cx, y_mm: cy, dist };
  }
  return firstUnoccupied || { x_mm: best.x_mm, y_mm: best.y_mm };
}

/**
 * Computes ready-to-render default properties for a newly inserted barcode so it renders cleanly
 * with zero initial warnings across tape widths (6–36 mm) and printer DPIs (180–600).
 */
export function defaultNewBarcode(document, { width_mm = 32, height_mm = 16, barcodeTypes = [], symbology = null } = {}) {
  const list = Array.isArray(barcodeTypes) ? barcodeTypes : [];
  const picked = (symbology ? list.find((b) => b.id === symbology) : null)
    || list.find((b) => b.id === 'CODE_128')
    || list[0]
    || null;
  const resolvedSymbology = picked?.id || symbology || 'CODE_128';
  const twoDimensional = Boolean(picked?.two_dimensional || SQUARE_2D_SYMBOLOGIES.has(resolvedSymbology));
  const dpi = Number.isFinite(Number(document?.dpi)) && Number(document.dpi) > 0 ? Number(document.dpi) : 360;
  const boxWPx = Math.floor(Math.max(1, Number(width_mm) || 32) * dpi / 25.4);
  const boxHPx = Math.floor(Math.max(1, Number(height_mm) || 16) * dpi / 25.4);

  if (twoDimensional) {
    return {
      text: '12345678',
      symbology: resolvedSymbology,
      scale: boxHPx < 90 || boxWPx < 90 ? 2 : 3,
      bar_height: 50,
      include_text: false,
    };
  }
  const scale = boxWPx < 220 || boxHPx < 44 ? 1 : 2;
  const fontScale = Math.min(scale, 3);
  const hriExtra = clamp(scale * 2, 2, 8) + 7 * fontScale + clamp(scale * 2, 4, 12);
  const includeText = boxHPx >= 24 + hriExtra;
  const barHeight = includeText
    ? clamp(Math.floor((boxHPx - hriExtra) * 0.85), 16, 50)
    : clamp(Math.floor(boxHPx * 0.8), 8, 50);
  return {
    text: '12345678',
    symbology: resolvedSymbology,
    scale,
    bar_height: barHeight,
    include_text: includeText,
  };
}

/**
 * Fits a new object's default size, position and (for text-bearing items) font size into the
 * document's inside-margin content box without ever enlarging beyond the natural default size.
 */
export function fitDefaultObject(document, kind = 'rect', options = {}) {
  const preset = OBJECT_DEFAULT_SIZES[kind] || OBJECT_DEFAULT_SIZES.rect;
  const inner = contentBox(document, options.context?.capabilities, options.context?.profile);
  const box = inner.width_mm > 0 && inner.height_mm > 0
    ? inner
    : { x_mm: 0, y_mm: 0, width_mm: Math.max(0.5, document.width_mm), height_mm: Math.max(0.5, document.height_mm) };

  let reqW = Number.isFinite(options.width_mm) && options.width_mm > 0 ? options.width_mm : preset.width_mm;
  let reqH = Number.isFinite(options.height_mm) && options.height_mm > 0 ? options.height_mm : preset.height_mm;
  let keepAspect = typeof options.keepAspect === 'boolean' ? options.keepAspect : preset.keepAspect;

  if (Number.isFinite(options.aspectRatio) && options.aspectRatio > 0) {
    keepAspect = true;
    const ratio = options.aspectRatio;
    if (reqW / reqH > ratio) reqW = reqH * ratio;
    else reqH = reqW / ratio;
  }

  let width_mm, height_mm, scale = 1;
  if (keepAspect) {
    scale = Math.min(1, box.width_mm / reqW, box.height_mm / reqH);
    width_mm = Math.max(0.2, Math.min(box.width_mm, reqW * scale));
    height_mm = Math.max(0.2, Math.min(box.height_mm, reqH * scale));
  } else {
    width_mm = Math.max(0.2, Math.min(reqW, box.width_mm));
    height_mm = Math.max(0.2, Math.min(reqH, box.height_mm));
  }

  const maxX = box.x_mm + Math.max(0, box.width_mm - width_mm);
  const maxY = box.y_mm + Math.max(0, box.height_mm - height_mm);
  let x_mm, y_mm;
  if (options.center) {
    x_mm = box.x_mm + Math.max(0, (box.width_mm - width_mm) / 2);
    y_mm = box.y_mm + Math.max(0, (box.height_mm - height_mm) / 2);
  } else {
    const baseX = Number.isFinite(options.preferredX) ? options.preferredX : Math.max(box.x_mm, Math.min(3, document.width_mm / 10));
    const baseY = Number.isFinite(options.preferredY) ? options.preferredY : Math.max(box.y_mm, Math.min(3, document.height_mm / 10));
    x_mm = clamp(baseX, box.x_mm, maxX);
    y_mm = clamp(baseY, box.y_mm, maxY);
    if (!Number.isFinite(options.preferredX) && !Number.isFinite(options.preferredY) && options.stagger !== false && kind !== 'table') {
      const staggered = resolveStaggeredPosition(document, { x_mm, y_mm, width_mm, height_mm }, box);
      x_mm = staggered.x_mm;
      y_mm = staggered.y_mm;
    }
  }

  const result = { x_mm, y_mm, width_mm, height_mm, box };
  const reqFont = Number.isFinite(options.font_size_mm) && options.font_size_mm > 0
    ? options.font_size_mm
    : preset.font_size_mm ?? null;

  if (kind === 'table') {
    const rows = Math.max(1, Number(options.rows) || 3);
    const cols = Math.max(1, Number(options.columns) || 3);
    const cellW = width_mm / cols;
    const cellH = height_mm / rows;
    const reqPad = Number.isFinite(options.padding_mm) ? options.padding_mm : (preset.padding_mm ?? 0.5);
    const padding_mm = Math.max(0, Math.round(Math.min(reqPad, Math.max(0, Math.min(cellW, cellH) * 0.25)) * 100) / 100);
    const innerCellH = Math.max(0.2, cellH - padding_mm * 2);
    const maxCellFont = (innerCellH - 0.1) / 1.1;
    result.padding_mm = padding_mm;
    result.font_size_mm = reqFont != null ? Math.min(reqFont, floorFontMm(maxCellFont)) : floorFontMm(maxCellFont);
  } else if (reqFont != null) {
    const lineHeight = Number.isFinite(options.line_height) && options.line_height > 0 ? options.line_height : 1.2;
    const maxByHeight = (height_mm - 0.15) / lineHeight;
    let candidate = keepAspect ? Math.min(reqFont * scale, maxByHeight) : Math.min(reqFont, maxByHeight);
    if (!keepAspect && typeof options.text === 'string' && options.text.trim()) {
      const ems = estimateTextEms(options.text);
      if (ems > 0) candidate = Math.min(candidate, (width_mm - 0.3) / ems);
    }
    result.font_size_mm = Math.min(reqFont, floorFontMm(candidate));
  }
  return result;
}
export function uuid(randomSource = globalThis.crypto) {
  if (typeof randomSource?.randomUUID === 'function') return randomSource.randomUUID();
  if (typeof randomSource?.getRandomValues !== 'function') throw new Error('当前浏览器不支持随机数生成');
  const bytes = new Uint8Array(16); randomSource.getRandomValues(bytes); bytes[6] = (bytes[6] & 0x0f) | 0x40; bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}
export const clone = (value) => structuredClone(value);
export const esc = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
export const clamp = (value, min, max) => Math.max(min, Math.min(max, value));
export const mmToPx = (mm, dpi) => Math.round(mm / 25.4 * dpi);
export const pxToMm = (px, dpi) => px / dpi * 25.4;
export const defaultSequence = sequenceDefaults;
export function newDocument() {
  return { schema_version: 1, width_mm: 60, height_mm: 24, dpi: 360, type_id: '', orientation: 'landscape', length_mode: 'fixed', margins_mm: { ...DEFAULT_MARGINS }, margin_uniform: true, objects: [], image_settings: {}, sequence: defaultSequence(), mirror_output: false, table_groups: [] };
}
export function createState() {
  return { document: newDocument(), name: '未命名标签', selection: new Set(), history: [], future: [], dirty: false, template: null, templates: [], labelTypes: [], barcodeTypes: [], zoom: 1, grid: true, grid_mm: 1, rulers: true, tapePreview: true, guidesVisible: true, clipboard: [], previewRow: 0, dataset: null, dataRows: [], sequence: defaultSequence(), pendingBatch: null };
}
export function snapshot(state) { return { document: clone(state.document), name: state.name }; }
const historySizes = new WeakMap();
function trimHistory(stack) {
  const size = (item) => { if (!historySizes.has(item)) historySizes.set(item, JSON.stringify(item).length * 2); return historySizes.get(item); };
  let bytes = stack.reduce((sum, item) => sum + size(item), 0);
  while (stack.length > 1 && (stack.length > 40 || bytes > 32 * 1024 * 1024)) bytes -= size(stack.shift());
}
export function remember(state, previous = snapshot(state)) {
  state.history.push(previous); trimHistory(state.history); state.future = []; state.dirty = true;
}
export function change(state, mutate) {
  const before = snapshot(state); mutate(state.document);
  if (JSON.stringify(before) !== JSON.stringify(snapshot(state))) remember(state, before);
}
export function historyStep(state, direction) {
  const from = direction === 'undo' ? state.history : state.future, to = direction === 'undo' ? state.future : state.history;
  if (!from.length) return false;
  to.push(snapshot(state)); trimHistory(to); const next = from.pop(); state.document = next.document; state.name = next.name;
  state.sequence = clone(state.document.sequence || defaultSequence()); state.selection.clear(); state.dirty = true; return true;
}
export function selected(state, unlocked = false) {
  const lockedGroups = unlocked ? new Set(state.document.objects.filter((o) => o.group_id && o.locked).map((o) => o.group_id)) : new Set();
  return state.document.objects.filter((o) => state.selection.has(o.id) && (!unlocked || (!o.locked && !lockedGroups.has(o.group_id))));
}
export function expandGroups(state, ids) {
  const groups = new Set(state.document.objects.filter((o) => ids.has(o.id) && o.group_id).map((o) => o.group_id));
  return new Set(state.document.objects.filter((o) => ids.has(o.id) || (o.group_id && groups.has(o.group_id))).map((o) => o.id));
}
export function groupSelection(state, ungroup = false) {
  const objects = selected(state, true); if (!objects.length || (!ungroup && objects.length < 2)) return;
  const id = uuid(); change(state, () => objects.forEach((o) => { if (ungroup) delete o.group_id; else o.group_id = id; }));
}
export function rotateSelection(state, degrees) {
  const objects = selected(state, true), bounds = selectionBounds(objects); if (!bounds) return;
  const cx = bounds.x_mm + bounds.width_mm / 2, cy = bounds.y_mm + bounds.height_mm / 2, angle = degrees * Math.PI / 180;
  change(state, () => objects.forEach((o) => { const x = o.x_mm + o.width_mm / 2 - cx, y = o.y_mm + o.height_mm / 2 - cy; o.x_mm = cx + x * Math.cos(angle) - y * Math.sin(angle) - o.width_mm / 2; o.y_mm = cy + x * Math.sin(angle) + y * Math.cos(angle) - o.height_mm / 2; o.rotation += degrees; }));
}
export function copiedObjects(document, sources, tableSources = document.table_groups || []) {
  const groups = new Map(), tables = new Map();
  for (const o of sources) { if (o.group_id && !groups.has(o.group_id)) groups.set(o.group_id, uuid()); if (o.table_group && !tables.has(o.table_group)) tables.set(o.table_group, uuid()); }
  const objects = sources.map((o) => {
    const copy = { ...clone(o), id: uuid(), x_mm: o.x_mm + 2, y_mm: o.y_mm + 2, locked: false, ...(o.group_id ? { group_id: groups.get(o.group_id) } : {}), ...(o.table_group ? { table_group: tables.get(o.table_group) } : {}) };
    delete copy.link_id;
    return copy;
  });
  const tableGroups = tableSources.filter((t) => tables.has(t.id)).map((t) => ({ ...clone(t), id: tables.get(t.id), x_mm: t.x_mm + 2, y_mm: t.y_mm + 2 }));
  return { objects, tableGroups };
}
export function createObject(type, document, properties = {}, options = {}) {
  const isSquare2d = type === 'barcode' && (options.twoDimensional || SQUARE_2D_SYMBOLOGIES.has(properties.symbology));
  const fitKind = isSquare2d ? 'qrcode' : type;
  const defaultText = type === 'text'
    ? (typeof properties.text === 'string' ? properties.text : '标签文字')
    : type === 'datetime'
      ? (typeof properties.dt_format === 'string' ? properties.dt_format : 'YYYY-MM-DD')
      : undefined;
  const fit = fitDefaultObject(document, fitKind, {
    context: options.context,
    font_size_mm: properties.font_size_mm,
    line_height: properties.line_height,
    text: defaultText,
  });
  const common = {
    id: uuid(),
    type,
    x_mm: fit.x_mm,
    y_mm: fit.y_mm,
    width_mm: fit.width_mm,
    height_mm: fit.height_mm,
    rotation: 0,
    locked: false,
    hidden: false,
  };
  if (type === 'text') Object.assign(common, { text: '标签文字', font_family: 'Microsoft YaHei', font_size_mm: fit.font_size_mm ?? 4, bold: false, italic: false, underline: false, strike: false, shadow: false, text_scale_x: 1, text_scale_y: 1, text_path: 'straight', arc_degrees: 120, arc_radius_mm: 12, letter_spacing_mm: 0, line_height: 1.2, align: 'left', vertical: false, color: '#000000' });
  if (type === 'datetime') Object.assign(common, { font_family: 'Microsoft YaHei', font_size_mm: fit.font_size_mm ?? 3.5, bold: false, italic: false, underline: false, strike: false, shadow: false, text_scale_x: 1, text_scale_y: 1, text_path: 'straight', letter_spacing_mm: 0, line_height: 1.2, align: 'left', vertical: false, color: '#000000', text_box_mode: 'free_size', dt_format: 'YYYY-MM-DD', dt_update_mode: 'at_print', dt_fixed_value: toLocalIsoString(new Date()), dt_offset: defaultDateTimeOffset(), dt_offset_field: '', dt_offset_field_unit: 'days', dt_offset_field_sign: 1, dt_half_width: true });
  if (type === 'image') Object.assign(common, { source: '', fit: 'contain', mirror_x: false, mirror_y: false, crop: { x: 0, y: 0, width: 1, height: 1 } });
  if (SHAPE_TYPES.has(type)) {
    Object.assign(common, { stroke: '#000000', fill: 'none', stroke_mm: 0.25, line_style: 'solid', fill_pattern: 'none' });
    if (type === 'rect') common.radius_mm = 0;
    if (type === 'line') Object.assign(common, { line_start_cap: 'none', line_end_cap: 'none', cap_angle: 30, cap_length_mm: 2.0 });
    if (type === 'polygon') Object.assign(common, { sides: 5, star: false, star_ratio: 50 });
    if (type === 'arc') Object.assign(common, { arc_kind: 'pie', start_angle: 0, end_angle: 270 });
  }
  if (type === 'barcode') Object.assign(common, { text: '12345678', symbology: 'CODE_128', scale: 3, bar_height: 60, include_text: false });
  return Object.assign(common, properties);
}

/** Keeps table_group outer metadata aligned with its unrotated cell rects after transforms. */
export function syncTableGroups(doc, touchedObjects = null) {
  const groups = doc?.table_groups;
  if (!Array.isArray(groups) || !groups.length) return;
  const filter = touchedObjects ? new Set(touchedObjects.map((o) => o.table_group).filter(Boolean)) : null;
  for (const table of groups) {
    if (filter && !filter.has(table.id)) continue;
    const rects = (doc.objects || []).filter((o) => o.table_group === table.id && o.type === 'rect');
    if (!rects.length || rects.some((o) => (Number(o.rotation) || 0) % 360 !== 0)) continue;
    const bounds = selectionBounds(rects);
    if (bounds) {
      table.x_mm = bounds.x_mm;
      table.y_mm = bounds.y_mm;
      table.width_mm = bounds.width_mm;
      table.height_mm = bounds.height_mm;
    }
  }
}

/** Translates all `objects` by the exact same `(dx, dy)` delta, keeping table grids locked together. */
export function translateObjects(doc, objects, dx, dy) {
  for (const o of objects) {
    o.x_mm += dx;
    o.y_mm += dy;
  }
  syncTableGroups(doc, objects);
}

/**
 * Scales `objects` (using `originals` as reference coordinates) from `fromBounds` into `toBounds`
 * by mapping both left/right and top/bottom edges affinely so shared table edges stay identical.
 */
export function scaleObjectsInBounds(doc, objects, fromBounds, toBounds, { originals = null, scaleFonts = false, minSizeMm = 0.2 } = {}) {
  const resizable = (objects || []).filter((o) => !isObjectSizeLocked(doc, o));
  if (!resizable.length || !fromBounds || fromBounds.width_mm <= 0 || fromBounds.height_mm <= 0) return;
  const resizableIds = new Set(resizable.map((o) => o.id));
  const sources = (originals || resizable.map((o) => ({ id: o.id, x_mm: o.x_mm, y_mm: o.y_mm, width_mm: o.width_mm, height_mm: o.height_mm, font_size_mm: o.font_size_mm })))
    .filter((s) => resizableIds.has(s.id));
  if (!sources.length) return;
  const byId = new Map(resizable.map((o) => [o.id, o]));
  const effMinW = Math.min(minSizeMm, ...sources.map((s) => s.width_mm).filter((w) => w > 0));
  const effMinH = Math.min(minSizeMm, ...sources.map((s) => s.height_mm).filter((h) => h > 0));
  const minRatioX = Math.max(0, ...sources.map((s) => (s.width_mm > 0 ? effMinW / s.width_mm : 0)));
  const minRatioY = Math.max(0, ...sources.map((s) => (s.height_mm > 0 ? effMinH / s.height_mm : 0)));
  const ratioX = Math.max(minRatioX, toBounds.width_mm / fromBounds.width_mm);
  const ratioY = Math.max(minRatioY, toBounds.height_mm / fromBounds.height_mm);
  const actualW = fromBounds.width_mm * ratioX;
  const actualH = fromBounds.height_mm * ratioY;
  const originX = toBounds.anchorRight ? toBounds.x_mm + toBounds.width_mm - actualW : toBounds.x_mm;
  const originY = toBounds.anchorBottom ? toBounds.y_mm + toBounds.height_mm - actualH : toBounds.y_mm;
  const fontRatio = Math.min(ratioX, ratioY);
  for (const old of sources) {
    const o = byId.get(old.id);
    if (!o) continue;
    const left = originX + (old.x_mm - fromBounds.x_mm) * ratioX;
    const right = originX + (old.x_mm + old.width_mm - fromBounds.x_mm) * ratioX;
    const top = originY + (old.y_mm - fromBounds.y_mm) * ratioY;
    const bottom = originY + (old.y_mm + old.height_mm - fromBounds.y_mm) * ratioY;
    o.x_mm = left;
    o.y_mm = top;
    o.width_mm = Math.max(effMinW, right - left);
    o.height_mm = Math.max(effMinH, bottom - top);
    if (scaleFonts && (o.type === 'text' || o.type === 'datetime') && Number.isFinite(old.font_size_mm)) {
      o.font_size_mm = clamp(Math.round(old.font_size_mm * fontRatio * 100) / 100, 0.5, 200);
    }
  }
  syncTableGroups(doc, resizable);
}

/**
 * Moves a dragged selection by snapping the group bounding box once (margin snap or grid snap)
 * and applying the single uniform delta to every member so tables and groups never drift apart.
 */
export function moveSelectionWithSnap(doc, originals, bounds, dx, dy, { grid = false, gridMm = 1, marginBox = null, marginThresholdMm = 0, guides = null, guideThresholdMm = 0 } = {}) {
  if (!originals?.length || !bounds) return { moveDx: 0, moveDy: 0, snappedGuides: [] };
  let moveDx = dx, moveDy = dy, snappedX = false, snappedY = false;
  let bestDistX = Infinity, bestDistY = Infinity;
  let guideX = null, guideY = null;
  const candidate = { x_mm: bounds.x_mm + dx, y_mm: bounds.y_mm + dy, width_mm: bounds.width_mm, height_mm: bounds.height_mm };
  if (marginBox && marginThresholdMm > 0) {
    const snapped = snapToMarginBox(candidate, marginBox, marginThresholdMm);
    if (snapped.snappedX) { moveDx = snapped.x - bounds.x_mm; bestDistX = Math.abs(snapped.x - candidate.x_mm); snappedX = true; }
    if (snapped.snappedY) { moveDy = snapped.y - bounds.y_mm; bestDistY = Math.abs(snapped.y - candidate.y_mm); snappedY = true; }
  }
  if (guides?.length && guideThresholdMm > 0) {
    const gSnap = snapRectToGuides(candidate, guides, guideThresholdMm);
    if (gSnap.snappedX && gSnap.distX <= bestDistX) { moveDx = gSnap.x - bounds.x_mm; snappedX = true; guideX = gSnap.guideX; }
    if (gSnap.snappedY && gSnap.distY <= bestDistY) { moveDy = gSnap.y - bounds.y_mm; snappedY = true; guideY = gSnap.guideY; }
  }
  if (grid && gridMm > 0) {
    if (!snappedX) moveDx = Math.round((bounds.x_mm + dx) / gridMm) * gridMm - bounds.x_mm;
    if (!snappedY) moveDy = Math.round((bounds.y_mm + dy) / gridMm) * gridMm - bounds.y_mm;
  }
  const touched = [];
  for (const old of originals) {
    const o = doc.objects.find((item) => item.id === old.id);
    if (!o) continue;
    o.x_mm = old.x_mm + moveDx;
    o.y_mm = old.y_mm + moveDy;
    touched.push(o);
  }
  syncTableGroups(doc, touched);
  return { moveDx, moveDy, snappedGuides: [guideX, guideY].filter(Boolean) };
}

/**
 * Resizes a selection from a bounding-box corner ('nw'|'ne'|'sw'|'se') while preserving shared
 * table grid edges and enforcing a collective minimum scale ratio across all selected objects.
 */
export function resizeSelectionFromCorner(doc, originals, bounds, corner, dx, dy, { proportional = false, guides = null, guideThresholdMm = 0 } = {}) {
  if (!originals?.length || !bounds || bounds.width_mm <= 0 || bounds.height_mm <= 0) return { snappedGuides: [] };
  const objects = originals.map((old) => doc.objects.find((item) => item.id === old.id)).filter(Boolean);
  if (isSelectionSizeLocked(doc, objects)) return { snappedGuides: [] };
  const snap = guides?.length && guideThresholdMm > 0
    ? snapResizeDeltaToGuides(bounds, corner, dx, dy, guides, guideThresholdMm, { proportional })
    : { dx, dy, snappedGuides: [] };
  const left = corner.includes('w'), top = corner.includes('n');
  const rawW = Math.max(0.5, bounds.width_mm + (left ? -snap.dx : snap.dx));
  const rawH = Math.max(0.5, bounds.height_mm + (top ? -snap.dy : snap.dy));
  const minCell = 0.2;
  const effMinW = Math.min(minCell, ...originals.map((s) => s.width_mm).filter((w) => w > 0));
  const effMinH = Math.min(minCell, ...originals.map((s) => s.height_mm).filter((h) => h > 0));
  const minRatioX = Math.max(0.5 / bounds.width_mm, ...originals.map((s) => (s.width_mm > 0 ? effMinW / s.width_mm : 0)));
  const minRatioY = Math.max(0.5 / bounds.height_mm, ...originals.map((s) => (s.height_mm > 0 ? effMinH / s.height_mm : 0)));
  let ratioX = Math.max(minRatioX, rawW / bounds.width_mm);
  let ratioY = proportional ? Math.max(ratioX, minRatioY) : Math.max(minRatioY, rawH / bounds.height_mm);
  if (proportional) {
    const snappedYOnly = snap.snappedGuides.length === 1 && snap.snappedGuides[0].axis === 'y';
    const synced = snappedYOnly ? Math.max(minRatioX, minRatioY, rawH / bounds.height_mm) : Math.max(ratioX, minRatioY);
    ratioX = synced;
    ratioY = synced;
  }
  const nw = bounds.width_mm * ratioX;
  const nh = bounds.height_mm * ratioY;
  scaleObjectsInBounds(doc, objects, bounds, {
    x_mm: left ? bounds.x_mm + bounds.width_mm - nw : bounds.x_mm,
    y_mm: top ? bounds.y_mm + bounds.height_mm - nh : bounds.y_mm,
    width_mm: nw,
    height_mm: nh,
    anchorRight: left,
    anchorBottom: top,
  }, { originals, minSizeMm: minCell });
  return { snappedGuides: snap.snappedGuides };
}
export function linkSelection(state) {
  const objects = selected(state).filter((o) => o.type === 'text' || o.type === 'barcode');
  if (objects.length < 2) throw new Error('请选择至少两个文字或条码');
  const id = objects.find((o) => o.link_id)?.link_id || uuid();
  const sourceText = objects[0].text;
  change(state, () => objects.forEach((o) => { o.link_id = id; if (!o.edit_locked) o.text = sourceText; }));
  return id;
}
export function unlinkSelection(state) {
  const objects = selected(state).filter((o) => o.link_id);
  if (!objects.length) return;
  change(state, (doc) => {
    objects.forEach((o) => { delete o.link_id; });
    const counts = new Map();
    doc.objects.forEach((o) => { if (o.link_id) counts.set(o.link_id, (counts.get(o.link_id) || 0) + 1); });
    doc.objects.forEach((o) => { if (o.link_id && counts.get(o.link_id) < 2) delete o.link_id; });
  });
}
export function syncLinkedText(doc, source) {
  if (!source?.link_id) return;
  for (const o of doc.objects) {
    if (o.id !== source.id && o.link_id === source.link_id && !o.edit_locked && (o.type === 'text' || o.type === 'barcode')) {
      o.text = source.text;
    }
  }
}
export function fitSelectionToPrintArea(state, context = null, { proportional = false, measureChar = null, row = {}, sequence = null, index = 0, now = new Date(), fitFont = null } = {}) {
  const objects = selected(state, true).filter((o) => !isObjectSizeLocked(state.document, o));
  if (!objects.length) return false;
  const inner = contentBox(state.document, context?.capabilities, context?.profile);
  const box = inner.width_mm > 0 && inner.height_mm > 0 ? inner : { x_mm: 0, y_mm: 0, width_mm: state.document.width_mm, height_mm: state.document.height_mm };
  const bounds = selectionBounds(objects);
  if (!bounds || bounds.width_mm <= 0 || bounds.height_mm <= 0) return false;
  change(state, (doc) => {
    if (proportional) {
      const ratio = Math.min(box.width_mm / bounds.width_mm, box.height_mm / bounds.height_mm);
      const newW = bounds.width_mm * ratio, newH = bounds.height_mm * ratio;
      const offsetX = box.x_mm + (box.width_mm - newW) / 2, offsetY = box.y_mm + (box.height_mm - newH) / 2;
      scaleObjectsInBounds(doc, objects, bounds, { x_mm: offsetX, y_mm: offsetY, width_mm: newW, height_mm: newH }, { scaleFonts: true, minSizeMm: 0.3 });
    } else if (objects.length === 1) {
      const o = objects[0];
      o.x_mm = box.x_mm; o.y_mm = box.y_mm; o.width_mm = box.width_mm; o.height_mm = box.height_mm;
      if ((o.type === 'text' || o.type === 'datetime') && typeof fitFont === 'function') {
        const text = o.type === 'datetime' ? resolveDateTimeText(o, { now, row }).text : bindText(o.text, row, sequence, index);
        o.font_size_mm = fitFont(o, text, box.width_mm, box.height_mm, measureChar);
      }
      syncTableGroups(doc, objects);
    } else {
      scaleObjectsInBounds(doc, objects, bounds, box, { minSizeMm: 0.3 });
    }
  });
  return true;
}
export function addObject(state, type, properties) {
  const object = createObject(type, state.document, properties);
  change(state, (doc) => doc.objects.push(object)); state.selection = new Set([object.id]); return object;
}
export function duplicateSelection(state) {
  const { objects: copies, tableGroups } = copiedObjects(state.document, selected(state));
  if (!copies.length) return;
  change(state, (doc) => { doc.objects.push(...copies); doc.table_groups = [...(doc.table_groups || []), ...tableGroups]; }); state.selection = new Set(copies.map((o) => o.id));
}
export function deleteSelection(state) {
  const ids = new Set(selected(state, true).map((o) => o.id));
  if (!ids.size) return;
  change(state, (doc) => { doc.objects = doc.objects.filter((o) => !ids.has(o.id)); doc.table_groups = (doc.table_groups || []).filter((t) => doc.objects.some((o) => o.table_group === t.id)); }); state.selection.clear();
}
export function layerMove(state, direction) {
  const ids = state.selection;
  if (!ids?.size) return false;
  const current = state.document.objects;
  let next;
  if (direction === 'front') {
    next = [...current.filter((o) => !ids.has(o.id)), ...current.filter((o) => ids.has(o.id))];
  } else if (direction === 'back') {
    next = [...current.filter((o) => ids.has(o.id)), ...current.filter((o) => !ids.has(o.id))];
  } else if (direction === 'forward') {
    next = [...current];
    for (let i = next.length - 2; i >= 0; i -= 1) {
      if (ids.has(next[i].id) && !ids.has(next[i + 1].id)) {
        [next[i], next[i + 1]] = [next[i + 1], next[i]];
      }
    }
  } else if (direction === 'backward') {
    next = [...current];
    for (let i = 1; i < next.length; i += 1) {
      if (ids.has(next[i].id) && !ids.has(next[i - 1].id)) {
        [next[i - 1], next[i]] = [next[i], next[i - 1]];
      }
    }
  } else return false;
  if (next.every((o, i) => o.id === current[i].id)) return false;
  change(state, (doc) => { doc.objects = next; });
  return true;
}
export function alignSelection(state, direction, context = null) {
  const objects = selected(state, true); if (!objects.length) return;
  change(state, (doc) => {
    const map = new Map(); for (const o of objects) { const key = o.group_id || o.id; if (!map.has(key)) map.set(key, []); map.get(key).push(o); }
    const units = [...map.values()].map((members) => ({ members, ...selectionBounds(members) }));
    const inner = contentBox(doc, context?.capabilities, context?.profile);
    const bounds = units.length > 1 ? selectionBounds(objects) : (inner.width_mm > 0 && inner.height_mm > 0 ? inner : { x_mm: 0, y_mm: 0, width_mm: doc.width_mm, height_mm: doc.height_mm });
    const shift = (unit, x, y) => { const dx = x - unit.x_mm, dy = y - unit.y_mm; unit.members.forEach((o) => { o.x_mm += dx; o.y_mm += dy; }); unit.x_mm = x; unit.y_mm = y; };
    for (const unit of units) {
      let x = unit.x_mm, y = unit.y_mm;
      if (direction === 'left') x = bounds.x_mm;
      if (direction === 'center') x = bounds.x_mm + (bounds.width_mm - unit.width_mm) / 2;
      if (direction === 'right') x = bounds.x_mm + bounds.width_mm - unit.width_mm;
      if (direction === 'top') y = bounds.y_mm;
      if (direction === 'middle') y = bounds.y_mm + (bounds.height_mm - unit.height_mm) / 2;
      if (direction === 'bottom') y = bounds.y_mm + bounds.height_mm - unit.height_mm;
      shift(unit, x, y);
    }
    if (['horizontal', 'vertical'].includes(direction) && units.length >= 3) {
      const horizontal = direction === 'horizontal', position = horizontal ? 'x_mm' : 'y_mm', size = horizontal ? 'width_mm' : 'height_mm';
      const ordered = [...units].sort((a, b) => a[position] - b[position]);
      const start = ordered[0][position], last = ordered.at(-1), end = last[position] + last[size];
      const gap = (end - start - ordered.reduce((sum, o) => sum + o[size], 0)) / (ordered.length - 1);
      let cursor = start; ordered.forEach((o) => { shift(o, horizontal ? cursor : o.x_mm, horizontal ? o.y_mm : cursor); cursor += o[size] + gap; });
    }
    syncTableGroups(doc, objects);
  });
}
export function bindText(text, row = {}, sequence = null, index = 0) {
  const data = { ...row };
  if (sequence?.enabled && !Object.hasOwn(data, sequence.field)) {
    Object.defineProperty(data, sequence.field, { value: sequenceValue(sequence, index), enumerable: true, configurable: true, writable: true });
  }
  return String(text || '').replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (all, key) => Object.hasOwn(data, key) ? String(data[key] ?? '') : all);
}
export function hasUnboundPlaceholder(text, row = {}, sequence = null) {
  const data = { ...row };
  if (sequence?.enabled && !Object.hasOwn(data, sequence.field)) {
    Object.defineProperty(data, sequence.field, { value: '', enumerable: true, configurable: true, writable: true });
  }
  for (const m of String(text || '').matchAll(/\{\{\s*([^{}]+?)\s*\}\}/g)) {
    if (!Object.hasOwn(data, m[1])) return true;
  }
  return false;
}
export function bindingKeys(doc) {
  const result = new Set();
  doc.objects.forEach((o) => {
    for (const m of String(o.text || '').matchAll(/\{\{\s*([^{}]+?)\s*\}\}/g)) result.add(m[1]);
    if (o.type === 'datetime' && o.dt_offset_field) result.add(o.dt_offset_field);
  });
  return [...result];
}
export function documentWarnings(doc, row = {}, sequence = null, index = 0, context = null) {
  const warnings = [];
  if (sequence?.enabled && Object.hasOwn(row, sequence.field)) warnings.push(`流水号“${sequence.field}”与数据列冲突，请重命名`);
  if (!doc.objects.some((o) => !o.hidden)) warnings.push('标签没有可见对象');
  const now = context?.now instanceof Date ? context.now : new Date();
  doc.objects.filter((o) => !o.hidden).forEach((o) => {
    if (o.x_mm < 0 || o.y_mm < 0 || o.x_mm + o.width_mm > doc.width_mm + 0.01 || o.y_mm + o.height_mm > doc.height_mm + 0.01) warnings.push(`${o.name || OBJECT_NAMES[o.type] || o.type}超出纸面，将被裁切`);
    if (o.type === 'text' || o.type === 'barcode') {
      if (!o.content_literal && hasUnboundPlaceholder(o.text, row, sequence)) warnings.push('存在未绑定的数据字段');
    }
    if (o.type === 'datetime') {
      const dt = resolveDateTimeText(o, { now, row, strict: false });
      if (dt.warning) warnings.push(dt.warning);
    }
  });
  warnings.push(...pageLayoutWarnings(doc, context?.capabilities, context?.profile));
  return [...new Set(warnings)];
}
export function validateDocument(value) {
  if (!value || value.schema_version !== 1 || !Array.isArray(value.objects)) throw new Error('不支持的标签模板格式');
  if (![value.width_mm, value.height_mm, value.dpi].every(Number.isFinite) || value.width_mm < 1 || value.width_mm > 1000 || value.height_mm < 1 || value.height_mm > 1000 || ![203, 300, 360, 600].includes(value.dpi)) throw new Error('模板尺寸或分辨率无效');
  if (value.orientation != null && !['landscape', 'portrait'].includes(value.orientation)) throw new Error('模板方向无效');
  if (value.length_mode != null && !['fixed', 'auto'].includes(value.length_mode)) throw new Error('模板长度模式无效');
  if (value.margin_uniform != null && typeof value.margin_uniform !== 'boolean') throw new Error('模板边距设置无效');
  if (value.margins_mm != null) {
    const m = value.margins_mm;
    if (!m || typeof m !== 'object' || Array.isArray(m) || ![m.top, m.right, m.bottom, m.left].every((v) => Number.isFinite(v) && v >= 0 && v <= 500)) throw new Error('模板边距须为 0–500 mm');
    if (m.left + m.right >= value.width_mm) throw new Error('左右边距之和须小于标签宽');
    if (m.top + m.bottom >= value.height_mm) throw new Error('上下边距之和须小于标签高');
  }
  if (value.objects.length > 200) throw new Error('单个标签最多 200 个对象');
  if (value.mirror_output != null && typeof value.mirror_output !== 'boolean') throw new Error('镜像设置无效');
  if (value.guide_regions != null && (!Array.isArray(value.guide_regions) || value.guide_regions.length > 100)) throw new Error('辅助区域无效');
  validateDocumentGuides(value);
  const ids = new Set();
  for (const o of value.objects) {
    if (!Object.hasOwn(OBJECT_NAMES, o.type) || typeof o.id !== 'string' || ids.has(o.id)) throw new Error('模板对象格式无效');
    ids.add(o.id);
    if (![o.x_mm, o.y_mm, o.width_mm, o.height_mm, o.rotation].every(Number.isFinite) || o.width_mm <= 0 || o.height_mm <= 0 || o.width_mm > 2000 || o.height_mm > 2000 || Math.abs(o.x_mm) > 2000 || Math.abs(o.y_mm) > 2000) throw new Error('模板对象坐标无效');
    if (o.name != null && (typeof o.name !== 'string' || o.name.length > 100)) throw new Error('对象名称不能超过 100 字');
    if (o.edit_locked != null && typeof o.edit_locked !== 'boolean') throw new Error('锁定设置无效');
    if (o.mirror_x != null && typeof o.mirror_x !== 'boolean') throw new Error('翻转设置无效');
    if (o.mirror_y != null && typeof o.mirror_y !== 'boolean') throw new Error('翻转设置无效');
    if (o.type === 'barcode' && (o.mirror_x || o.mirror_y)) throw new Error('条码不支持翻转');
    if (o.link_id != null && (typeof o.link_id !== 'string' || o.link_id.length > 128)) throw new Error('对象链接设置无效');
    if (o.type === 'image' && !/^data:image\/(png|jpeg|webp);base64,/.test(o.source || '')) throw new Error('仅支持本地 PNG/JPEG/WebP 图片');
    if (o.type === 'image' && o.source_original && !/^data:image\/(png|jpeg|webp);base64,/.test(o.source_original)) throw new Error('仅支持本地内嵌原图');
    if (o.type === 'image' && o.transparent_bg != null && typeof o.transparent_bg !== 'boolean') throw new Error('透明背景设置无效');
    if (o.type === 'text') {
      if (typeof o.text !== 'string' || o.text.length > 10000) throw new Error('文字内容无效');
      validateTextFields(o);
    }
    if (o.type === 'datetime') { validateTextFields(o); validateDateTimeObject(o); }
    if (SHAPE_TYPES.has(o.type)) validateShapeObject(o);
    if (o.type === 'barcode') validateBarcodeObject(o);
    if (o.type === 'symbol') validateSymbolObject(o);
    if (o.type === 'frame') validateFrameObject(o);
  }
  if (value.table_groups != null) {
    if (!Array.isArray(value.table_groups) || value.table_groups.length > 100) throw new Error('表格数据无效');
    for (const table of value.table_groups) {
      if (typeof table.id !== 'string' || ![table.rows, table.columns].every((n) => Number.isInteger(n) && n >= 1 && n <= 20) || table.rows * table.columns > 100 || !Array.isArray(table.cells) || table.cells.length > 100) throw new Error('表格行列或单元格无效');
      if (table.line_width_mm != null && (!Number.isFinite(Number(table.line_width_mm)) || Number(table.line_width_mm) < 0.05 || Number(table.line_width_mm) > 10)) throw new Error('表格线宽须为 0.05–10 mm');
      if (table.line_style != null && !LINE_STYLE_IDS.has(table.line_style)) throw new Error('不支持该表格线型');
      if (table.font_size_mm != null && (!Number.isFinite(Number(table.font_size_mm)) || Number(table.font_size_mm) < 0.5 || Number(table.font_size_mm) > 200)) throw new Error('表格字号须为 0.5–200 mm');
      if (table.padding_mm != null && (!Number.isFinite(Number(table.padding_mm)) || Number(table.padding_mm) < 0 || Number(table.padding_mm) > 50)) throw new Error('表格内边距须为 0–50 mm');
      validateTableBordersAndLocks(table);
      const occupied = new Set();
      for (const cell of table.cells) {
        if (![cell.row, cell.col, cell.rowspan, cell.colspan].every(Number.isInteger) || cell.row < 0 || cell.col < 0 || cell.rowspan < 1 || cell.colspan < 1 || cell.row + cell.rowspan > table.rows || cell.col + cell.colspan > table.columns || typeof cell.text !== 'string') throw new Error('表格合并区域无效');
        validateTableCellContent(cell);
        for (let r = cell.row; r < cell.row + cell.rowspan; r++) for (let c = cell.col; c < cell.col + cell.colspan; c++) { const key = `${r}:${c}`; if (occupied.has(key)) throw new Error('表格单元格重叠'); occupied.add(key); }
      }
      if (occupied.size !== table.rows * table.columns) throw new Error('表格单元格不完整');
    }
  }
  if (value.sequence != null) validateSequence(value.sequence);
  return clone(value);
}
export function loadDocument(state, doc, name, template = null) {
  state.document = validateDocument(doc); state.name = name || '未命名标签'; state.template = template;
  state.sequence = clone(state.document.sequence || defaultSequence());
  state.selection.clear(); state.history = []; state.future = []; state.dirty = false;
}
export function selectionBounds(objects) {
  if (!objects.length) return null;
  const left = Math.min(...objects.map((o) => o.x_mm)), top = Math.min(...objects.map((o) => o.y_mm));
  return { x_mm: left, y_mm: top, width_mm: Math.max(...objects.map((o) => o.x_mm + o.width_mm)) - left, height_mm: Math.max(...objects.map((o) => o.y_mm + o.height_mm)) - top };
}
