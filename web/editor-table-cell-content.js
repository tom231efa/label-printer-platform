// Rich table cell content helpers: full 27-symbology barcode (reusing renderBarcodePropertiesHtml),
// image, and date/time cells — normalization, validation, object sync/generation, and editor HTML.
import {
  BARCODE_OPTION_KEYS, applyBarcodePropertyEdit, formatBarcodeQuantText,
  renderBarcodePropertiesHtml, validateBarcodeObject,
} from './editor-barcode.js';
import { applyBarcodePartialSequence, bindBarcodeSequenceControl } from './editor-barcode-sequence.js';
import {
  DATETIME_FORMATS, DATETIME_OFFSET_UNITS, datetimeUpdateModesForAdapter,
  defaultDateTimeOffset, resolveDateTimeText, toLocalIsoString, validateDateTimeObject,
} from './editor-datetime.js';
import { icon } from './icons.js';
import { noticeSource } from './notice-timer.js';

export const TABLE_CELL_KINDS = [
  { id: 'text', label: '文字' },
  { id: 'barcode', label: '条码' },
  { id: 'image', label: '图片' },
  { id: 'datetime', label: '日期时间' },
];
const TABLE_CELL_KIND_IDS = new Set(TABLE_CELL_KINDS.map((k) => k.id));
const IMAGE_DATA_URL_RE = /^data:image\/(png|jpeg|webp);base64,/;
const IMAGE_FITS = new Set(['contain', 'cover', 'stretch']);

const escHtml = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[c]));
const tipAttr = (text) => (text ? ` data-tip="${escHtml(text)}"` : '');
const infoBtn = (text) => `<button type="button" class="info"${tipAttr(text)} aria-label="说明">${icon('info')}</button>`;

export function defaultCellBarcode(defaultSymbology = 'CODE_128') {
  return { symbology: defaultSymbology, scale: 2, height: 60, bar_height: 60, include_text: false };
}

export function defaultCellImage() {
  return {
    source: '',
    fit: 'contain',
    mirror_x: false,
    mirror_y: false,
    transparent_bg: false,
    crop: { x: 0, y: 0, width: 1, height: 1 },
  };
}

export function defaultCellDateTime(now = new Date()) {
  return {
    dt_format: 'YYYY-MM-DD',
    dt_update_mode: 'at_print',
    dt_fixed_value: toLocalIsoString(now),
    dt_half_width: true,
    dt_offset: defaultDateTimeOffset(),
    dt_offset_field: '',
    dt_offset_field_unit: 'days',
    dt_offset_field_sign: 1,
  };
}

/** Normalizes a cell's barcode config into a full barcode object shape compatible with `renderBarcodePropertiesHtml`. */
export function cellBarcodeToObjectProps(cell, fallbackSymbology = '') {
  const b = cell?.barcode || {};
  const scale = Number.isInteger(Number(b.scale)) ? Number(b.scale) : 2;
  const barHeight = Number.isInteger(Number(b.bar_height ?? b.height)) ? Number(b.bar_height ?? b.height) : 60;
  const props = {
    symbology: typeof b.symbology === 'string' && b.symbology ? b.symbology : fallbackSymbology,
    scale,
    bar_height: barHeight,
    include_text: Boolean(b.include_text),
  };
  if (b.size_mode === 'mm' || b.size_mode === 'px') props.size_mode = b.size_mode;
  if (b.narrow_bar_mm != null && b.narrow_bar_mm !== '') props.narrow_bar_mm = Number(b.narrow_bar_mm);
  if (b.bar_height_mm != null && b.bar_height_mm !== '') props.bar_height_mm = Number(b.bar_height_mm);
  for (const key of BARCODE_OPTION_KEYS) {
    if (b[key] !== undefined && b[key] !== null && b[key] !== '') props[key] = b[key];
  }
  return props;
}

/** Extracts full barcode fields (keeping legacy `height` synced with `bar_height`) from a canvas barcode object. */
export function extractCellBarcodeFromObject(barcode) {
  const barHeight = Number.isInteger(Number(barcode.bar_height ?? barcode.height))
    ? Number(barcode.bar_height ?? barcode.height)
    : 60;
  const scale = Number.isInteger(Number(barcode.scale)) ? Number(barcode.scale) : 2;
  const out = {
    symbology: barcode.symbology || '',
    scale,
    height: barHeight,
    bar_height: barHeight,
  };
  if (barcode.include_text) out.include_text = true;
  if (barcode.size_mode === 'mm' || barcode.size_mode === 'px') out.size_mode = barcode.size_mode;
  if (barcode.narrow_bar_mm != null && barcode.narrow_bar_mm !== '') out.narrow_bar_mm = Number(barcode.narrow_bar_mm);
  if (barcode.bar_height_mm != null && barcode.bar_height_mm !== '') out.bar_height_mm = Number(barcode.bar_height_mm);
  for (const key of BARCODE_OPTION_KEYS) {
    if (barcode[key] !== undefined && barcode[key] !== null && barcode[key] !== '') out[key] = barcode[key];
  }
  return out;
}

/** Extracts normalized image fields from a cell or canvas image object. */
export function normalizeCellImage(src = {}) {
  const crop = src?.crop || {};
  const out = {
    source: typeof src?.source === 'string' ? src.source : '',
    fit: IMAGE_FITS.has(src?.fit) ? src.fit : 'contain',
    mirror_x: Boolean(src?.mirror_x),
    mirror_y: Boolean(src?.mirror_y),
    transparent_bg: Boolean(src?.transparent_bg),
    crop: {
      x: Number.isFinite(Number(crop.x)) ? Number(crop.x) : 0,
      y: Number.isFinite(Number(crop.y)) ? Number(crop.y) : 0,
      width: Number.isFinite(Number(crop.width)) && Number(crop.width) > 0 ? Number(crop.width) : 1,
      height: Number.isFinite(Number(crop.height)) && Number(crop.height) > 0 ? Number(crop.height) : 1,
    },
  };
  if (typeof src?.source_original === 'string' && src.source_original) {
    out.source_original = src.source_original;
  }
  return out;
}

/** Extracts normalized date/time fields from a cell or canvas datetime object. */
export function normalizeCellDateTime(src = {}, now = new Date()) {
  const base = defaultCellDateTime(now);
  const dt = src && typeof src === 'object' ? src : {};
  const offset = { ...base.dt_offset, ...(dt.dt_offset && typeof dt.dt_offset === 'object' ? dt.dt_offset : {}) };
  for (const { id } of DATETIME_OFFSET_UNITS) offset[id] = Math.trunc(Number(offset[id] || 0));
  return {
    dt_format: typeof dt.dt_format === 'string' && dt.dt_format ? dt.dt_format : base.dt_format,
    dt_update_mode: dt.dt_update_mode || base.dt_update_mode,
    dt_fixed_value: typeof dt.dt_fixed_value === 'string' && dt.dt_fixed_value ? dt.dt_fixed_value : base.dt_fixed_value,
    dt_half_width: dt.dt_half_width !== false,
    dt_offset: offset,
    dt_offset_field: typeof dt.dt_offset_field === 'string' ? dt.dt_offset_field : '',
    dt_offset_field_unit: dt.dt_offset_field_unit || 'days',
    dt_offset_field_sign: Number(dt.dt_offset_field_sign) === -1 ? -1 : 1,
  };
}

/** Validates a table cell's `kind` and corresponding `barcode` / `image` / `datetime` payload. */
export function validateTableCellContent(cell) {
  if (cell.kind != null && !TABLE_CELL_KIND_IDS.has(cell.kind)) {
    throw new Error('表格单元格类型无效');
  }
  if (cell.kind === 'barcode') {
    const b = cell.barcode;
    if (!b || typeof b !== 'object' || Array.isArray(b) || typeof b.symbology !== 'string' || !b.symbology) {
      throw new Error('请完善条码格的制式、粗细和高度');
    }
    const isMm = b.size_mode === 'mm';
    const scale = b.scale;
    const height = b.bar_height ?? b.height;
    if (isMm) {
      if (b.narrow_bar_mm == null) throw new Error('请完善条码格的窄条宽度');
      if (scale != null && (!Number.isInteger(scale) || scale < 1 || scale > 8)) throw new Error('请完善条码格的制式、粗细和高度');
      if (height != null && (!Number.isInteger(height) || height < 8 || height > 1000)) throw new Error('请完善条码格的制式、粗细和高度');
    } else {
      if (!Number.isInteger(scale) || scale < 1 || scale > 8 || !Number.isInteger(height) || height < 8 || height > 1000) {
        throw new Error('请完善条码格的制式、粗细和高度');
      }
    }
    validateBarcodeObject({ ...b, bar_height: height });
    return;
  }
  if (cell.kind === 'image') {
    const img = cell.image;
    if (!img || typeof img !== 'object' || Array.isArray(img) || !IMAGE_DATA_URL_RE.test(img.source || '')) {
      throw new Error('请为图片格选择有效图片');
    }
    if (img.source_original != null && img.source_original !== '' && !IMAGE_DATA_URL_RE.test(img.source_original)) {
      throw new Error('仅支持本地内嵌原图');
    }
    if (img.fit != null && !IMAGE_FITS.has(img.fit)) throw new Error('图片适配方式无效');
    for (const flag of ['mirror_x', 'mirror_y', 'transparent_bg']) {
      if (img[flag] != null && typeof img[flag] !== 'boolean') throw new Error('图片单元格设置无效');
    }
    if (img.crop != null) {
      const c = img.crop;
      if (!c || typeof c !== 'object' || Array.isArray(c)
        || ![c.x, c.y, c.width, c.height].every(Number.isFinite)
        || c.x < 0 || c.y < 0 || c.width <= 0 || c.height <= 0 || c.x + c.width > 1.001 || c.y + c.height > 1.001) {
        throw new Error('图片裁剪参数无效');
      }
    }
    return;
  }
  if (cell.kind === 'datetime') {
    const dt = cell.datetime;
    if (!dt || typeof dt !== 'object' || Array.isArray(dt)) {
      throw new Error('日期时间单元格参数无效');
    }
    validateDateTimeObject(dt);
  }
}

/** Shared date/time core form HTML used by both the right-pane inspector and table-cell datetime editor. */
export function renderDateTimeCoreHtml(object, {
  adapter = '',
  fields = [],
  row = {},
  now = new Date(),
  attrName = 'data-ed-prop',
  refreshAttr = 'data-ed="dt-refresh-now"',
  disabled = false,
} = {}) {
  const resolved = resolveDateTimeText(object, { now, row, strict: false });
  const modes = datetimeUpdateModesForAdapter(adapter);
  const mode = object.dt_update_mode || 'at_print';
  const offset = { ...defaultDateTimeOffset(), ...(object.dt_offset || {}) };
  const hasOffset = Object.values(offset).some((v) => Number(v) !== 0) || !!object.dt_offset_field;
  const fixedVal = (object.dt_fixed_value || toLocalIsoString(now)).slice(0, 19);
  const fieldOpts = [['', '不使用'], ...fields.map((f) => [f, f])];
  if (object.dt_offset_field && !fields.includes(object.dt_offset_field)) {
    fieldOpts.push([object.dt_offset_field, `${object.dt_offset_field}（未加载）`]);
  }
  const currentPattern = object.dt_format || 'YYYY-MM-DD';
  const groups = new Map();
  let matched = false;
  for (const item of DATETIME_FORMATS) {
    if (item.pattern === currentPattern) matched = true;
    if (!groups.has(item.group)) groups.set(item.group, []);
    groups.get(item.group).push(item);
  }
  const presetOpts = [...groups.entries()]
    .map(([label, items]) => `<optgroup label="${escHtml(label)}">${items.map((item) => `<option value="${escHtml(item.pattern)}" ${item.pattern === currentPattern ? 'selected' : ''}>${escHtml(item.label)}</option>`).join('')}</optgroup>`)
    .join('')
    + `<option value="__custom__" ${matched ? '' : 'selected'}>自定义格式…</option>`;

  const sel = (label, key, entries, value, tipText = '') => `<label${tipAttr(tipText)}>${label}<select ${attrName}="${escHtml(key)}">${entries.map(([k, t]) => `<option value="${escHtml(k)}" ${String(k) === String(value) ? 'selected' : ''}>${escHtml(t)}</option>`).join('')}</select></label>`;
  const intIn = (label, key, value) => `<label${tipAttr('正数为加，负数为减')}>${label}<input type="number" ${attrName}="${escHtml(key)}" value="${escHtml(Math.trunc(Number(value || 0)))}" min="-9999" max="9999" step="1"></label>`;

  let html = `<div class="dt-preview${resolved.warning ? ' warn' : ''}">${escHtml(resolved.text)}${resolved.warning ? `<small>${escHtml(resolved.warning)}</small>` : ''}</div>`
    + `<label>格式预设<select ${attrName}="dt_format_preset"${disabled ? ' disabled' : ''}>${presetOpts}</select></label>`
    + `<label${tipAttr('支持 YYYY/MM/DD/HH/mm/ss 等占位符，方括号内为固定文字')}>格式串<input type="text" ${attrName}="dt_format" value="${escHtml(currentPattern)}" maxlength="120"${disabled ? ' disabled' : ''}></label>`
    + sel('更新方式', 'dt_update_mode', modes.map((m) => [m.id, m.label]), mode, '设置何时自动刷新日期与时间');

  if (mode !== 'at_print') {
    html += `<label>固定时间<input type="datetime-local" step="1" ${attrName}="dt_fixed_value" value="${escHtml(fixedVal)}"${disabled ? ' disabled' : ''}></label>`
      + `<div class="pane-actions"><button type="button" ${refreshAttr}${disabled ? ' disabled' : ''}>设为当前时间</button></div>`;
  }

  const halfChecked = object.dt_half_width !== false;
  html += `<div class="pane-checks compact"><label class="switch-row"${tipAttr('勾选使用半角数字，取消使用全角数字')}><span class="switch-row-label">半角数字</span><input type="checkbox" role="switch" aria-checked="${halfChecked ? 'true' : 'false'}" ${attrName}="dt_half_width"${halfChecked ? ' checked' : ''}></label></div>`
    + `<details class="fold"${hasOffset ? ' open' : ''}><summary>加 / 减与有效期计算</summary>`
    + `<div class="pane-grid">${DATETIME_OFFSET_UNITS.map((u) => intIn(u.label, `dt_offset.${u.id}`, offset[u.id])).join('')}</div>`
    + sel('按数据库字段加减', 'dt_offset_field', fieldOpts, object.dt_offset_field || '', '按数据列中的整数（如保质期天数）自动加减')
    + (object.dt_offset_field ? `<div class="pane-grid">${sel('方向', 'dt_offset_field_sign', [['1', '加 (+)'], ['-1', '减 (-)']], String(object.dt_offset_field_sign === -1 ? -1 : 1))}${sel('单位', 'dt_offset_field_unit', DATETIME_OFFSET_UNITS.map((u) => [u.id, u.label]), object.dt_offset_field_unit || 'days')}</div>` : '')
    + `</details>`;
  return html;
}

/** Applies a single date/time core property edit in place; returns `{ rerenderPanel }`. */
export function applyDateTimeCellEdit(dt, key, value) {
  if (key.startsWith('dt_offset.')) {
    const unitKey = key.split('.')[1];
    dt.dt_offset = { ...defaultDateTimeOffset(), ...(dt.dt_offset || {}), [unitKey]: Math.trunc(Number(value || 0)) };
    return { rerenderPanel: true };
  }
  if (key === 'dt_format_preset') {
    if (value !== '__custom__') { dt.dt_format = value; return { rerenderPanel: true }; }
    return { rerenderPanel: false };
  }
  if (key === 'dt_format') { dt.dt_format = value; return { rerenderPanel: false }; }
  if (key === 'dt_update_mode' || key === 'dt_offset_field') {
    dt[key] = value;
    if (key === 'dt_update_mode' && value !== 'at_print' && !dt.dt_fixed_value) dt.dt_fixed_value = toLocalIsoString(new Date());
    return { rerenderPanel: true };
  }
  if (key === 'dt_offset_field_sign') { dt.dt_offset_field_sign = Number(value) === -1 ? -1 : 1; return { rerenderPanel: true }; }
  if (key === 'dt_fixed_value') {
    if (!value) return { rerenderPanel: false };
    dt.dt_fixed_value = value.length === 16 ? `${value}:00` : value;
    return { rerenderPanel: true };
  }
  if (key === 'dt_offset_field_unit' || key === 'dt_half_width') {
    dt[key] = value;
    return { rerenderPanel: true };
  }
  return { rerenderPanel: false };
}

/** Renders the cell preview label shown inside each cell button of the table editor grid. */
export function renderCellGridPreviewHtml(cell, { barcodeTypes = [], row = {}, now = new Date() } = {}) {
  if (cell.kind === 'barcode') {
    const name = barcodeTypes.find((item) => item.id === cell.barcode?.symbology)?.name || cell.barcode?.symbology || '未配置';
    return `<small>条码 · ${escHtml(name)}</small>${escHtml(cell.text || `${cell.row + 1}, ${cell.col + 1}`)}`;
  }
  if (cell.kind === 'image') {
    const src = cell.image?.source;
    return `<small>图片</small>${src ? `<img class="ed-cell-thumb" src="${escHtml(src)}" alt="">` : '<span class="muted">未选图片</span>'}`;
  }
  if (cell.kind === 'datetime') {
    const text = resolveDateTimeText(normalizeCellDateTime(cell.datetime, now), { now, row, strict: false }).text;
    return `<small>日期</small>${escHtml(text)}`;
  }
  return escHtml(cell.text || `${cell.row + 1}, ${cell.col + 1}`);
}

/**
 * Renders the cell-content settings block inside the table editor dialog.
 * Barcode cells reuse `renderBarcodePropertiesHtml` directly; datetime cells reuse `renderDateTimeCoreHtml`.
 */
export function renderCellContentEditorHtml(cell, {
  barcodeTypes = [],
  dpi = 360,
  adapter = '',
  fields = [],
  row = {},
  sequence = null,
  now = new Date(),
} = {}) {
  if (!cell) return '<p class="sub">请选择单个单元格进行编辑</p>';
  const kind = cell.kind || 'text';
  if (kind === 'text') {
    return `<label>内容 ${infoBtn('支持 {{列名}} 或流水号，打印时替换')}<textarea id="ed-table-text" data-cell-text="1" rows="2">${escHtml(cell.text || '')}</textarea></label>`;
  }
  if (kind === 'barcode') {
    const viewObj = { ...cellBarcodeToObjectProps(cell, barcodeTypes[0]?.id || ''), text: cell.text || '' };
    return `<div class="cell-barcode-panel">${renderBarcodePropertiesHtml(viewObj, {
      barcodeTypes,
      dpi,
      esc: escHtml,
      info: infoBtn,
      tip: tipAttr,
      inCell: true,
      attrName: 'data-cell-bc-prop',
      quantId: 'ed-cell-barcode-quant',
      sequence,
      showHeading: false,
      showCaptionAction: false,
      showPartialSeq: true,
      seqButtonAttr: 'data-cell-barcode-seq="1"',
    })}</div>`;
  }
  if (kind === 'image') {
    const img = normalizeCellImage(cell.image);
    const hasImg = Boolean(img.source);
    const fitOpts = [['contain', '完整显示'], ['cover', '裁切铺满'], ['stretch', '拉伸']]
      .map(([v, label]) => `<option value="${v}" ${v === img.fit ? 'selected' : ''}>${label}</option>`).join('');
    return `<div class="cell-image-panel">`
      + `<div class="cell-image-bar">`
      + `<div class="cell-image-preview">${hasImg ? `<img src="${escHtml(img.source)}" alt="单元格图片">` : '<span class="muted">未选图片</span>'}</div>`
      + `<div class="pane-actions">`
      + `<button type="button" data-cell-img-act="pick">选择图片</button>`
      + `<button type="button" data-cell-img-act="crop"${hasImg ? '' : ' disabled'}>裁剪</button>`
      + `<button type="button" data-cell-img-act="reset-crop"${hasImg ? '' : ' disabled'}>重置裁剪</button>`
      + `<button type="button" data-cell-img-act="clear"${hasImg ? '' : ' disabled'}>清除</button>`
      + `</div></div>`
      + `<div class="pane-grid">`
      + `<label>适配<select data-cell-img-prop="fit">${fitOpts}</select></label>`
      + `<div class="pane-toggles">`
      + `<label class="icon-check" data-tip="水平翻转"><input type="checkbox" aria-label="水平翻转" data-cell-img-prop="mirror_x"${img.mirror_x ? ' checked' : ''}>${icon('flipH')}</label>`
      + `<label class="icon-check" data-tip="垂直翻转"><input type="checkbox" aria-label="垂直翻转" data-cell-img-prop="mirror_y"${img.mirror_y ? ' checked' : ''}>${icon('flipV')}</label>`
      + `<label class="icon-check" data-tip="去白底"><input type="checkbox" aria-label="去白底" data-cell-img-prop="transparent_bg"${img.transparent_bg ? ' checked' : ''}>${icon('transparentBg')}</label>`
      + `</div></div></div>`;
  }
  if (kind === 'datetime') {
    const dt = normalizeCellDateTime(cell.datetime, now);
    return `<div class="cell-datetime-panel">${renderDateTimeCoreHtml(dt, {
      adapter,
      fields,
      row,
      now,
      attrName: 'data-cell-dt-prop',
      refreshAttr: 'data-cell-dt-refresh="1"',
    })}</div>`;
  }
  return '';
}

/** Applies a single edit from `[data-cell-bc-prop]` to `cell`, delegating to `applyBarcodePropertyEdit`. */
export function applyCellBarcodeEdit(cell, key, value, { barcodeTypes = [], dpi = 360 } = {}) {
  if (key === 'text') {
    cell.text = String(value ?? '');
    return { rerenderPanel: false, quantUpdated: false };
  }
  const viewObj = cellBarcodeToObjectProps(cell, barcodeTypes[0]?.id || '');
  const hint = applyBarcodePropertyEdit(viewObj, key, value, { barcodeTypes, dpi });
  cell.barcode = extractCellBarcodeFromObject(viewObj);
  return hint;
}

/** Ensures a cell has valid default sub-payload when switching its `kind`. */
export function setCellKind(cell, nextKind, { barcodeTypes = [], now = new Date() } = {}) {
  if (!TABLE_CELL_KIND_IDS.has(nextKind)) throw new Error('表格单元格类型无效');
  if (nextKind === 'barcode' && !barcodeTypes.length) throw new Error('条码制式未加载，请重试');
  cell.kind = nextKind;
  if (nextKind === 'barcode') {
    cell.barcode = cell.barcode ? extractCellBarcodeFromObject(cellBarcodeToObjectProps(cell, barcodeTypes[0].id)) : defaultCellBarcode(barcodeTypes[0].id);
  } else if (nextKind === 'image') {
    cell.image = normalizeCellImage(cell.image);
  } else if (nextKind === 'datetime') {
    cell.datetime = normalizeCellDateTime(cell.datetime, now);
  }
  return cell;
}

/**
 * Binds input, change, click, image-file upload, crop, datetime refresh, and barcode partial-sequence
 * interactions on the table editor's cell-content host element.
 */
export function bindTableCellEditorControls({
  host,
  fileInput,
  getCell,
  getBarcodeTypes,
  getDpi,
  getRow,
  getSequence,
  setPendingSequence,
  getDatasetFields,
  loadImageFile,
  loadImageSource,
  cropDialog,
  draw,
  drawGrid,
  run,
  toast,
}) {
  function onFieldEvent(event) {
    const cell = getCell();
    if (!cell) return;
    if (event.target.matches('[data-cell-text]')) {
      cell.text = event.target.value;
      if (event.type === 'change') drawGrid();
      return;
    }
    const bcEl = event.target.closest('[data-cell-bc-prop]');
    if (bcEl && cell.kind === 'barcode') {
      const key = bcEl.dataset.cellBcProp;
      const optional = bcEl.dataset.edOptional === '1';
      let val;
      if (bcEl.type === 'checkbox') val = bcEl.checked;
      else if (bcEl.type === 'number') {
        if (optional && bcEl.value === '') val = null;
        else { val = Number(bcEl.value); if (bcEl.value === '' || !Number.isFinite(val)) return; }
      } else val = bcEl.value;
      const types = getBarcodeTypes();
      const dpi = getDpi();
      const hint = applyCellBarcodeEdit(cell, key, val, { barcodeTypes: types, dpi });
      if (hint.rerenderPanel) draw();
      else {
        const quantEl = host.querySelector('#ed-cell-barcode-quant');
        if (hint.quantUpdated && quantEl) quantEl.textContent = formatBarcodeQuantText(cellBarcodeToObjectProps(cell), dpi, types);
        if (event.type === 'change') drawGrid();
      }
      return;
    }
    const imgEl = event.target.closest('[data-cell-img-prop]');
    if (imgEl && cell.kind === 'image') {
      cell.image = normalizeCellImage(cell.image);
      cell.image[imgEl.dataset.cellImgProp] = imgEl.type === 'checkbox' ? imgEl.checked : imgEl.value;
      return;
    }
    const dtEl = event.target.closest('[data-cell-dt-prop]');
    if (dtEl && cell.kind === 'datetime') {
      cell.datetime = normalizeCellDateTime(cell.datetime);
      const val = dtEl.type === 'checkbox' ? dtEl.checked : dtEl.type === 'number' ? Number(dtEl.value) : dtEl.value;
      const hint = applyDateTimeCellEdit(cell.datetime, dtEl.dataset.cellDtProp, val);
      if (hint.rerenderPanel) draw();
      else {
        const preview = host.querySelector('.dt-preview');
        const r = resolveDateTimeText(cell.datetime, { row: getRow() });
        if (preview) {
          preview.className = `dt-preview${r.warning ? ' warn' : ''}`;
          preview.innerHTML = `${escHtml(r.text)}${r.warning ? `<small>${escHtml(r.warning)}</small>` : ''}`;
        }
        if (event.type === 'change') drawGrid();
      }
    }
  }

  host.addEventListener('input', onFieldEvent);
  host.addEventListener('change', onFieldEvent);
  host.addEventListener('click', (event) => {
    const cell = getCell();
    if (!cell) return;
    if (event.target.closest('[data-cell-dt-refresh]') && cell.kind === 'datetime') {
      cell.datetime = { ...normalizeCellDateTime(cell.datetime), dt_fixed_value: toLocalIsoString(new Date()) };
      draw();
      return;
    }
    const imgAct = event.target.closest('[data-cell-img-act]');
    if (!imgAct || cell.kind !== 'image') return;
    const act = imgAct.dataset.cellImgAct;
    if (act === 'pick') { fileInput.value = ''; fileInput.click(); }
    else if (act === 'reset-crop' && cell.image?.source) { cell.image.crop = { x: 0, y: 0, width: 1, height: 1 }; draw(); }
    else if (act === 'clear') { cell.image = normalizeCellImage({}); draw(); }
    else if (act === 'crop' && cell.image?.source && cropDialog && loadImageSource) {
      run(async () => {
        const image = await loadImageSource(cell.image.source);
        const nextCrop = await cropDialog.open({ image, source: cell.image.source, initialCrop: cell.image.crop, title: '裁剪单元格图片' });
        if (nextCrop) { cell.image.crop = nextCrop; draw(); }
      });
    }
  });
  fileInput.onchange = () => run(async () => {
    const file = fileInput.files?.[0];
    const cell = getCell();
    if (!file || !cell || cell.kind !== 'image' || !loadImageFile) return;
    const loaded = await loadImageFile(file);
    cell.image = normalizeCellImage({ ...cell.image, source: loaded.source, crop: { x: 0, y: 0, width: 1, height: 1 } });
    draw();
  });
  bindBarcodeSequenceControl(host, {
    onApply: ({ start, end }) => run(() => {
      const cell = getCell();
      if (!cell || cell.kind !== 'barcode') return;
      const res = applyBarcodePartialSequence({
        text: cell.text,
        selectionStart: start,
        selectionEnd: end,
        currentSequence: getSequence(),
        existingFields: getDatasetFields(),
      });
      cell.text = res.boundText;
      setPendingSequence(res.sequence);
      draw();
      toast(`已设局部流水号：${res.preview.join('、')}…`, { tone: 'success', source: noticeSource('table-seq', `${cell.row ?? 0}:${cell.col ?? 0}`) });
    }),
  });
}
