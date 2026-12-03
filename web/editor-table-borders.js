// Pure table regional border presets, size-lock helpers, validation and shared panel HTML.
// Keeps DOM-free logic testable in Node while sharing one UI builder between inspector & dialog.
import { TABLE_LINE_STYLES, normalizeTableLineStyle } from './editor-table-grid.js';
import { formatLength, mmToUnit, unitDecimals, unitInputStep, unitSuffix, unitToMm } from './editor-page.js';
import { icon } from './icons.js';

export const TABLE_BORDER_REGIONS = [
  { id: 'outer', label: '外框' },
  { id: 'inner_h', label: '内横' },
  { id: 'inner_v', label: '内竖' },
];

export const TABLE_BORDER_STYLES = [
  { id: 'none', label: '无' },
  ...TABLE_LINE_STYLES,
];

const BORDER_STYLE_IDS = new Set(TABLE_BORDER_STYLES.map((s) => s.id));
const BORDER_REGION_IDS = new Set(TABLE_BORDER_REGIONS.map((r) => r.id));
const WIDTH_EPS = 1e-4;

const escHtml = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[c]));

export const TABLE_BORDER_PRESETS = [
  {
    id: 'all',
    label: '全框线',
    borders: {
      outer: { style: 'solid', width_mm: 0.2 },
      inner_h: { style: 'solid', width_mm: 0.2 },
      inner_v: { style: 'solid', width_mm: 0.2 },
    },
  },
  {
    id: 'outer_thick',
    label: '外粗内细',
    borders: {
      outer: { style: 'solid', width_mm: 0.5 },
      inner_h: { style: 'solid', width_mm: 0.2 },
      inner_v: { style: 'solid', width_mm: 0.2 },
    },
  },
  {
    id: 'outer_solid_inner_dash',
    label: '外实内虚',
    borders: {
      outer: { style: 'solid', width_mm: 0.3 },
      inner_h: { style: 'dash', width_mm: 0.2 },
      inner_v: { style: 'dash', width_mm: 0.2 },
    },
  },
  {
    id: 'horizontal_only',
    label: '仅横线',
    borders: {
      outer: { style: 'none', width_mm: 0.2 },
      inner_h: { style: 'solid', width_mm: 0.2 },
      inner_v: { style: 'none', width_mm: 0.2 },
    },
  },
  {
    id: 'outer_only',
    label: '仅外框',
    borders: {
      outer: { style: 'solid', width_mm: 0.25 },
      inner_h: { style: 'none', width_mm: 0.2 },
      inner_v: { style: 'none', width_mm: 0.2 },
    },
  },
  {
    id: 'none',
    label: '无框线',
    borders: {
      outer: { style: 'none', width_mm: 0.2 },
      inner_h: { style: 'none', width_mm: 0.2 },
      inner_v: { style: 'none', width_mm: 0.2 },
    },
  },
];

const PRESET_BY_ID = new Map(TABLE_BORDER_PRESETS.map((p) => [p.id, p]));

export function normalizeBorderStyle(style, fallback = 'solid') {
  if (BORDER_STYLE_IDS.has(style)) return style;
  return BORDER_STYLE_IDS.has(fallback) ? fallback : 'solid';
}

function normalizeWidthMm(value, fallback = 0.2) {
  const n = Number(value);
  return Number.isFinite(n) && n >= 0.05 && n <= 10 ? n : fallback;
}

/**
 * Resolves effective regional borders `{ outer, inner_h, inner_v }` from a `table_groups` entry.
 * Legacy tables without `borders` map all three regions to `(table.line_style, table.line_width_mm)`.
 */
export function resolveTableBorders(table) {
  const baseWidth = normalizeWidthMm(table?.line_width_mm, 0.2);
  const baseStyle = normalizeTableLineStyle(table?.line_style);
  const src = table?.borders;
  const pick = (key) => {
    const raw = src && typeof src === 'object' ? src[key] : null;
    if (!raw || typeof raw !== 'object') return { style: baseStyle, width_mm: baseWidth };
    return {
      style: normalizeBorderStyle(raw.style, baseStyle),
      width_mm: normalizeWidthMm(raw.width_mm, baseWidth),
    };
  };
  return { outer: pick('outer'), inner_h: pick('inner_h'), inner_v: pick('inner_v') };
}

/** Returns whether all 3 regions share the exact same visible style and stroke width. */
export function areBordersUniform(borders) {
  if (!borders) return true;
  const { outer, inner_h: ih, inner_v: iv } = borders;
  if (!outer || !ih || !iv || outer.style === 'none') return false;
  return outer.style === ih.style && outer.style === iv.style
    && Math.abs(outer.width_mm - ih.width_mm) <= WIDTH_EPS
    && Math.abs(outer.width_mm - iv.width_mm) <= WIDTH_EPS;
}

/** Returns the matching preset id for `borders`, or `null` when customized. */
export function matchingBorderPresetId(borders) {
  const b = borders?.outer ? borders : resolveTableBorders(borders);
  for (const preset of TABLE_BORDER_PRESETS) {
    let ok = true;
    for (const { id } of TABLE_BORDER_REGIONS) {
      const a = b[id];
      const p = preset.borders[id];
      if (a.style !== p.style) { ok = false; break; }
      if (p.style !== 'none' && Math.abs(a.width_mm - p.width_mm) > WIDTH_EPS) { ok = false; break; }
    }
    if (ok) return preset.id;
  }
  return null;
}

/** Keeps legacy `line_width_mm`, `line_style` and cell rect strokes synchronized with `table.borders`. */
export function syncLegacyLineFieldsFromBorders(table, rects = []) {
  const borders = resolveTableBorders(table);
  const rep = [borders.outer, borders.inner_h, borders.inner_v].find((r) => r.style !== 'none') || null;
  const style = rep ? normalizeTableLineStyle(rep.style) : normalizeTableLineStyle(table.line_style);
  const width = rep ? rep.width_mm : normalizeWidthMm(table.line_width_mm, 0.2);
  table.line_style = style;
  table.line_width_mm = width;
  for (const r of rects) {
    r.stroke_mm = width;
    r.line_style = style;
  }
}

/** Applies a named border preset to `table` (and optional canvas cell rects) in place. */
export function applyBorderPreset(table, presetId, rects = []) {
  const preset = PRESET_BY_ID.get(presetId);
  if (!preset) throw new Error('未知框线预设');
  table.borders = {
    outer: { ...preset.borders.outer },
    inner_h: { ...preset.borders.inner_h },
    inner_v: { ...preset.borders.inner_v },
  };
  syncLegacyLineFieldsFromBorders(table, rects);
  return table.borders;
}

/** Updates one region (`outer`, `inner_h`, `inner_v`) of `table.borders` in place. */
export function setTableBorderRegion(table, region, patch = {}, rects = []) {
  if (!BORDER_REGION_IDS.has(region)) throw new Error('无效的表格框线区域');
  const resolved = resolveTableBorders(table);
  const next = { ...resolved[region] };
  if (patch.style !== undefined) {
    if (!BORDER_STYLE_IDS.has(patch.style)) throw new Error('不支持该表格线型');
    next.style = patch.style;
  }
  if (patch.width_mm !== undefined) {
    const w = Number(patch.width_mm);
    if (!Number.isFinite(w) || w < 0.05 || w > 10) throw new Error('表格线宽须为 0.05–10 mm');
    next.width_mm = w;
  }
  table.borders = { ...resolved, [region]: next };
  syncLegacyLineFieldsFromBorders(table, rects);
  return table.borders;
}

/** Validates optional `table.borders`, `lock_table_size` and `lock_cell_size`. */
export function validateTableBordersAndLocks(table) {
  if (table.lock_table_size != null && typeof table.lock_table_size !== 'boolean') {
    throw new Error('表格尺寸锁定设置无效');
  }
  if (table.lock_cell_size != null && typeof table.lock_cell_size !== 'boolean') {
    throw new Error('单元格尺寸锁定设置无效');
  }
  if (table.borders == null) return;
  if (typeof table.borders !== 'object' || Array.isArray(table.borders)) {
    throw new Error('表格框线设置无效');
  }
  for (const key of Object.keys(table.borders)) {
    if (!BORDER_REGION_IDS.has(key)) throw new Error('表格框线区域无效');
  }
  for (const { id } of TABLE_BORDER_REGIONS) {
    const spec = table.borders[id];
    if (spec == null) continue;
    if (typeof spec !== 'object' || Array.isArray(spec)) throw new Error('表格框线设置无效');
    if (spec.style != null && !BORDER_STYLE_IDS.has(spec.style)) {
      throw new Error('不支持该表格线型');
    }
    if (spec.width_mm != null) {
      const w = Number(spec.width_mm);
      if (!Number.isFinite(w) || w < 0.05 || w > 10) throw new Error('表格线宽须为 0.05–10 mm');
    }
  }
}

export function findTableGroup(doc, tableId) {
  if (!doc || !tableId || !Array.isArray(doc.table_groups)) return null;
  return doc.table_groups.find((t) => t.id === tableId) || null;
}

export function isTableSizeLocked(doc, tableOrId) {
  const table = typeof tableOrId === 'string' ? findTableGroup(doc, tableOrId) : tableOrId;
  return Boolean(table?.lock_table_size);
}

export function isCellSizeLocked(doc, tableOrId) {
  const table = typeof tableOrId === 'string' ? findTableGroup(doc, tableOrId) : tableOrId;
  return Boolean(table?.lock_cell_size);
}

/** Returns true when `object` belongs to a table whose table size or cell size is locked. */
export function isObjectSizeLocked(doc, object) {
  if (!doc || !object?.table_group) return false;
  const table = findTableGroup(doc, object.table_group);
  return Boolean(table && (table.lock_table_size || table.lock_cell_size));
}

/** Returns true when any object in `objects` belongs to a size-locked table. */
export function isSelectionSizeLocked(doc, objects) {
  if (!doc || !Array.isArray(objects) || !objects.length) return false;
  return objects.some((o) => isObjectSizeLocked(doc, o));
}

/**
 * Computes the next table `(width_mm, height_mm)` when changing row/column count under size locks:
 * - Both locked -> throws (cannot alter row/col count while locking both overall and cell size).
 * - `lock_cell_size` -> preserves exact per-cell width/height and grows/shrinks total table size.
 * - `lock_table_size` or unlocked -> preserves overall table `width_mm`/`height_mm`.
 */
export function computeTableDimensionsForGridChange(table, nextRows, nextCols) {
  const lockTable = Boolean(table.lock_table_size);
  const lockCell = Boolean(table.lock_cell_size);
  if (lockTable && lockCell && (nextRows !== table.rows || nextCols !== table.columns)) {
    throw new Error('表格与单元格尺寸均已锁定');
  }
  if (lockCell) {
    const cellW = table.width_mm / Math.max(1, table.columns);
    const cellH = table.height_mm / Math.max(1, table.rows);
    const nextW = Math.round(cellW * nextCols * 1000) / 1000;
    const nextH = Math.round(cellH * nextRows * 1000) / 1000;
    if (!Number.isFinite(nextW) || !Number.isFinite(nextH) || nextW < 1 || nextW > 1000 || nextH < 1 || nextH > 1000) {
      throw new Error('锁定单元格尺寸后表格超出范围');
    }
    return { width_mm: nextW, height_mm: nextH };
  }
  return { width_mm: table.width_mm, height_mm: table.height_mm };
}

/**
 * Original 24×18 miniature SVG diagram for a border preset button (no text labels).
 * Inactive edges show faint guide hairlines so the grid shape stays legible even for `none`.
 */
export function borderPresetIconSvg(preset) {
  const b = preset.borders;
  const strokeFor = (spec, fallbackWidth = 1.1) => {
    if (spec.style === 'none') return 'stroke="currentColor" stroke-opacity="0.18" stroke-width="0.7" stroke-dasharray="1.5 1.5"';
    const w = spec.width_mm >= 0.4 ? 2.1 : spec.width_mm >= 0.25 ? 1.45 : fallbackWidth;
    const dash = spec.style === 'dash' ? ' stroke-dasharray="3 1.8"'
      : spec.style === 'dot' ? ' stroke-dasharray="1.1 1.6"'
        : spec.style === 'dash_dot' ? ' stroke-dasharray="3.2 1.4 1 1.4"'
          : spec.style === 'dash_dot_dot' ? ' stroke-dasharray="3 1.2 1 1.2 1 1.2"' : '';
    return `stroke="currentColor" stroke-width="${w}"${dash}`;
  };
  return `<svg class="border-preset-art" viewBox="0 0 24 18" aria-hidden="true" focusable="false">`
    + `<line x1="2.5" y1="6.5" x2="21.5" y2="6.5" ${strokeFor(b.inner_h)}/>`
    + `<line x1="2.5" y1="11.5" x2="21.5" y2="11.5" ${strokeFor(b.inner_h)}/>`
    + `<line x1="9" y1="2.5" x2="9" y2="15.5" ${strokeFor(b.inner_v)}/>`
    + `<line x1="15" y1="2.5" x2="15" y2="15.5" ${strokeFor(b.inner_v)}/>`
    + `<rect x="2.5" y="2.5" width="19" height="13" fill="none" ${strokeFor(b.outer, 1.2)}/>`
    + `</svg>`;
}

/**
 * Shared HTML snippet for border presets, per-region style/width controls, and size-lock toggles.
 * Used by both the right-pane inspector (`attrPrefix = 'ed-table'`) and table dialog (`attrPrefix = 'dlg-table'`).
 */
export function renderTableBordersPanelHtml(table, {
  unit = 'mm',
  attrPrefix = 'ed-table',
  includeLocks = true,
  compact = false,
} = {}) {
  const borders = resolveTableBorders(table);
  const activePreset = matchingBorderPresetId(borders);
  const decimals = unitDecimals(unit);
  const fine = unitInputStep(unit, true);
  const suffix = unitSuffix(unit);
  const minWidth = formatLength(0.05, unit, decimals);
  const maxWidth = formatLength(10, unit, decimals);

  const presetsHtml = `<div class="table-border-presets" role="group" aria-label="框线预设">`
    + TABLE_BORDER_PRESETS.map((p) => {
      const pressed = activePreset === p.id;
      return `<button type="button" class="cmd border-preset-btn" data-${attrPrefix}-preset="${escHtml(p.id)}" data-tip="${escHtml(p.label)}" aria-label="${escHtml(p.label)}" aria-pressed="${pressed}">${borderPresetIconSvg(p)}</button>`;
    }).join('')
    + `</div>`;

  const regionRowsHtml = TABLE_BORDER_REGIONS.map(({ id, label }) => {
    const spec = borders[id];
    const isNone = spec.style === 'none';
    const displayW = mmToUnit(spec.width_mm, unit).toFixed(decimals);
    const styleOpts = TABLE_BORDER_STYLES.map((s) =>
      `<option value="${escHtml(s.id)}" ${s.id === spec.style ? 'selected' : ''}>${escHtml(s.label)}</option>`).join('');
    return `<div class="table-border-row">`
      + `<span class="table-border-label">${escHtml(label)}</span>`
      + `<select data-${attrPrefix}-prop="borders.${id}.style" aria-label="${escHtml(label)}线型">${styleOpts}</select>`
      + `<span class="table-border-width"><input type="number" data-${attrPrefix}-prop="borders.${id}.width_mm" value="${escHtml(displayW)}" min="${escHtml(minWidth)}" max="${escHtml(maxWidth)}" step="${escHtml(fine)}" aria-label="${escHtml(label)}线宽"${isNone ? ' disabled' : ''}><span>${escHtml(suffix)}</span></span>`
      + `</div>`;
  }).join('');

  const locksHtml = includeLocks
    ? `<div class="pane-toggles table-size-locks">`
      + `<label class="icon-check" data-tip="锁定表格尺寸"><input type="checkbox" aria-label="锁定表格尺寸" data-${attrPrefix}-prop="lock_table_size"${table.lock_table_size ? ' checked' : ''}>${icon('lockTableSize')}</label>`
      + `<label class="icon-check" data-tip="锁定单元格尺寸"><input type="checkbox" aria-label="锁定单元格尺寸" data-${attrPrefix}-prop="lock_cell_size"${table.lock_cell_size ? ' checked' : ''}>${icon('lockCellSize')}</label>`
      + `</div>`
    : '';

  return `<div class="table-borders-panel${compact ? ' compact' : ''}">${presetsHtml}<div class="table-border-regions">${regionRowsHtml}</div>${locksHtml}</div>`;
}

/** Helper to parse a `borders.<region>.<field>` edit value into `setTableBorderRegion`. */
export function applyRegionalBorderEdit(table, propKey, value, { unit = 'mm', isNumber = false, rects = [] } = {}) {
  const parts = String(propKey || '').split('.');
  if (parts.length !== 3 || parts[0] !== 'borders') return false;
  const [, region, field] = parts;
  if (field === 'style') {
    setTableBorderRegion(table, region, { style: value }, rects);
    return true;
  }
  if (field === 'width_mm') {
    const mm = isNumber ? unitToMm(value, unit) : Number(value);
    setTableBorderRegion(table, region, { width_mm: mm }, rects);
    return true;
  }
  return false;
}
