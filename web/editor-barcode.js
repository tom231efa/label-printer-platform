/**
 * Barcode symbology option helpers driven strictly by backend `GET /api/barcodes` catalog metadata.
 * Keeps legacy barcode objects (without new option keys) 100% backward compatible.
 */
import {
  barcodeSequencePreviewSummary, renderBarcodePartialSeqButtonHtml,
} from './editor-barcode-sequence.js';

export const BARCODE_OPTION_KEYS = [
  'check_digit',
  'wide_ratio',
  'nw7_start_code',
  'nw7_stop_code',
  'prepend_ai01',
  'stacked_segments',
  'qr_ec_level',
  'qr_version',
  'charset',
  'rmqr_size',
  'dm_shape',
  'pdf417_cols',
  'pdf417_rows',
  'pdf417_ec_level',
  'pdf417_compact',
  'maxicode_mode',
  'maxicode_postal',
  'maxicode_country',
  'maxicode_service',
];

const NUMERIC_SELECT_KEYS = new Set(['wide_ratio', 'stacked_segments', 'pdf417_ec_level', 'maxicode_mode']);
const OPTIONAL_INT_KEYS = new Set(['qr_version', 'pdf417_cols', 'pdf417_rows']);
const NW7_GUARDS = new Set(['A', 'B', 'C', 'D', 'T', 'N', '*', 'E']);

function isOptionVisible(opt, object, options = []) {
  const cond = opt?.visible_when;
  if (!cond) return true;
  let current = object?.[cond.key];
  if (current === undefined || current === null || current === '') {
    current = options.find((item) => item.key === cond.key)?.default;
  }
  return Array.isArray(cond.values) && cond.values.includes(String(current ?? ''));
}

export function findBarcodeSpec(symbology, barcodeTypes = []) {
  return (barcodeTypes || []).find((item) => item.id === symbology) || null;
}

export function barcodeOptionsFor(symbology, barcodeTypes = []) {
  const spec = findBarcodeSpec(symbology, barcodeTypes);
  if (!spec) {
    return {
      spec: null,
      twoDimensional: false,
      supportsBarHeight: true,
      supportsIncludeText: true,
      narrowRange: [0.1, 25.0],
      heightRange: [1.0, 1000.0],
      barHeightTip: '仅适用于一维条码与 GS1 DataBar',
      options: [],
    };
  }
  return {
    spec,
    twoDimensional: !!spec.two_dimensional,
    supportsBarHeight: spec.supports_bar_height ?? !spec.two_dimensional,
    supportsIncludeText: spec.supports_include_text ?? !spec.two_dimensional,
    narrowRange: spec.narrow_bar_mm_range || [0.1, 25.0],
    heightRange: spec.bar_height_mm_range || (spec.two_dimensional ? null : [1.0, 1000.0]),
    barHeightTip: spec.bar_height_tip || '仅适用于一维条码与 GS1 DataBar',
    options: Array.isArray(spec.options) ? spec.options : [],
  };
}

/**
 * Returns the exact list of property keys that should be rendered for `object` under `barcodeTypes`.
 */
export function visibleBarcodeFields(object, barcodeTypes = []) {
  const meta = barcodeOptionsFor(object?.symbology, barcodeTypes);
  const fields = ['symbology', 'text', 'size_mode'];
  if (object?.size_mode === 'mm') {
    fields.push('narrow_bar_mm');
    if (meta.supportsBarHeight) fields.push('bar_height_mm');
  } else {
    fields.push('scale');
    if (meta.supportsBarHeight) fields.push('bar_height');
  }
  if (meta.supportsIncludeText) fields.push('include_text');
  for (const opt of meta.options) {
    if (isOptionVisible(opt, object, meta.options)) fields.push(opt.key);
  }
  return fields;
}

/**
 * Quantizes mm or pixel barcode sizing against a print resolution DPI.
 */
export function quantizeBarcodeMetrics(object, dpi = 360, barcodeTypes = []) {
  const meta = barcodeOptionsFor(object?.symbology, barcodeTypes);
  const safeDpi = Number.isFinite(Number(dpi)) && Number(dpi) > 0 ? Number(dpi) : 360;
  if (object?.size_mode === 'mm') {
    const narrowMm = Number(object.narrow_bar_mm ?? Math.max(0.25, meta.narrowRange[0]));
    const modulePx = Math.round(narrowMm * safeDpi / 25.4);
    const heightMm = meta.supportsBarHeight ? Number(object.bar_height_mm ?? 10) : null;
    const heightPx = heightMm != null ? Math.round(heightMm * safeDpi / 25.4) : null;
    return {
      mode: 'mm',
      dpi: safeDpi,
      modulePx,
      heightPx,
      narrowMm,
      heightMm,
      actualNarrowMm: modulePx / safeDpi * 25.4,
      actualHeightMm: heightPx != null ? heightPx / safeDpi * 25.4 : null,
    };
  }
  const rawScale = Number(object?.scale || 3);
  const modulePx = object?.symbology === 'MAXICODE' ? 6 + (rawScale - 1) * 2 : rawScale;
  const heightPx = meta.supportsBarHeight ? Number(object?.bar_height || 60) : null;
  return {
    mode: 'px',
    dpi: safeDpi,
    modulePx,
    heightPx,
    narrowMm: modulePx / safeDpi * 25.4,
    heightMm: heightPx != null ? heightPx / safeDpi * 25.4 : null,
    actualNarrowMm: modulePx / safeDpi * 25.4,
    actualHeightMm: heightPx != null ? heightPx / safeDpi * 25.4 : null,
  };
}

/**
 * Builds the strict `/api/barcodes` JSON body for `object`.
 * Legacy objects (no `size_mode`, no new options) produce the exact legacy payload shape.
 */
export function barcodeApiPayload(object, text, { dpi = null, barcodeTypes = [] } = {}) {
  const meta = barcodeOptionsFor(object?.symbology, barcodeTypes);
  const body = {
    symbology: object.symbology,
    text,
    include_text: meta.supportsIncludeText ? !!object.include_text : false,
  };

  if (object.size_mode === 'mm') {
    if (!Number.isSafeInteger(Number(dpi)) || Number(dpi) <= 0) {
      throw new Error('请先设置有效分辨率');
    }
    body.dpi = Number(dpi);
    body.narrow_bar_mm = Number(object.narrow_bar_mm);
    if (meta.supportsBarHeight && object.bar_height_mm != null && object.bar_height_mm !== '') {
      body.bar_height_mm = Number(object.bar_height_mm);
    }
  } else {
    body.scale = Number(object.scale || 3);
    if (meta.supportsBarHeight || !meta.spec) {
      body.height = Number(object.bar_height || 60);
    }
  }

  for (const opt of meta.options) {
    if (!isOptionVisible(opt, object, meta.options)) continue;
    const raw = object[opt.key];
    if (raw === undefined || raw === null || raw === '') continue;
    if (opt.kind === 'boolean') {
      body[opt.key] = !!raw;
    } else if (NUMERIC_SELECT_KEYS.has(opt.key) || OPTIONAL_INT_KEYS.has(opt.key) || opt.kind === 'number') {
      const n = Number(raw);
      if (Number.isFinite(n)) body[opt.key] = n;
    } else {
      body[opt.key] = String(raw);
    }
  }

  return body;
}

/**
 * Computes the integer render multiplier that preserves exact integer module pixels and quiet zones.
 * When rotated ±90° (e.g. Portrait output), verifies feed-axis pixel alignment for both modules and
 * total image height under non-square DPI (`feedDpi !== headDpi`).
 * Returns `0` when the barcode does not fit or cannot align to integer pixels (blocking print).
 */
export function barcodeRenderMultiplier(boxW, boxH, imgW, imgH, { sizeMode = 'px', effectiveScale = 3, feedDpi = 360, headDpi = 360, rotation = 0 } = {}) {
  let multiplier = sizeMode === 'mm'
    ? (boxW + 1e-4 >= imgW && boxH + 1e-4 >= imgH ? 1 : 0)
    : Math.floor(Math.min((boxW + 1e-4) / imgW, (boxH + 1e-4) / imgH));
  const ratio = feedDpi / headDpi;
  const q = ((Math.round((Number(rotation) || 0) / 90) % 4) + 4) % 4;
  const quarter = q === 1 || q === 3;
  const unit = Number(effectiveScale || 3) * ratio;
  const feedSpan = (quarter ? imgH : imgW) * ratio;
  const isInt = (v) => Math.abs(v - Math.round(v)) <= 1e-7;
  while (multiplier > 0 && (!isInt(unit * multiplier) || !isInt(feedSpan * multiplier))) multiplier--;
  return multiplier;
}

/**
 * Computes exact integer device-pixel placement for a barcode object at any 90° multiple rotation
 * (including -90° CCW portrait-to-feed output rotation) and any feed/head DPI pair.
 */
export function barcodeRenderPlacement(object, imgW, imgH, { sizeMode = 'px', effectiveScale = 3, feedDpi = 360, headDpi = 360 } = {}) {
  const rotation = Number(object.rotation) || 0;
  if (Math.abs(rotation / 90 - Math.round(rotation / 90)) > 0.001) {
    throw new Error('条码旋转须为 90° 整数倍');
  }
  const scale = headDpi / 25.4;
  const ratioX = feedDpi / headDpi;
  const x = object.x_mm * scale;
  const y = object.y_mm * scale;
  const w = object.width_mm * scale;
  const h = object.height_mm * scale;
  const multiplier = barcodeRenderMultiplier(w, h, imgW, imgH, {
    sizeMode,
    effectiveScale,
    feedDpi,
    headDpi,
    rotation,
  });
  if (multiplier < 1) {
    throw new Error('条码尺寸不足，请放大或调细');
  }
  const q = ((Math.round(rotation / 90) % 4) + 4) % 4;
  const quarter = q === 1 || q === 3;
  const dw = imgW * multiplier;
  const dh = imgH * multiplier;
  const spanX = Math.round((quarter ? dh : dw) * ratioX);
  const spanY = quarter ? dw : dh;
  const cxDev = (x + w / 2) * ratioX;
  const cyDev = y + h / 2;
  const leftDev = Math.round(cxDev - spanX / 2);
  const topDev = Math.round(cyDev - spanY / 2);
  return {
    q,
    quarter,
    multiplier,
    spanX,
    spanY,
    leftDev,
    topDev,
    cxDev,
    cyDev,
    boxSpanX: (quarter ? h : w) * ratioX,
    boxSpanY: quarter ? w : h,
  };
}

/**
 * Updates `object.symbology` and strips options unsupported by the new symbology so
 * switching symbologies never leaves behind stale invalid fields.
 */
export function applySymbologySwitch(object, nextSymbology, barcodeTypes = []) {
  object.symbology = nextSymbology;
  const meta = barcodeOptionsFor(nextSymbology, barcodeTypes);
  const optionMap = new Map(meta.options.map((opt) => [opt.key, opt]));
  for (const key of BARCODE_OPTION_KEYS) {
    const opt = optionMap.get(key);
    if (!opt) {
      delete object[key];
      continue;
    }
    const raw = object[key];
    if (raw === undefined || raw === null || raw === '') continue;
    if (opt.kind === 'select' && Array.isArray(opt.choices)) {
      if (!opt.choices.some((c) => String(c.value) === String(raw))) delete object[key];
    } else if (opt.kind === 'optional_number' || opt.kind === 'number') {
      const n = Number(raw);
      const min = opt.min ?? -Infinity;
      const max = opt.max ?? Infinity;
      if (!Number.isFinite(n) || n < min || n > max) delete object[key];
    }
  }
  if (nextSymbology === 'MICRO_QR_CODE') {
    if (Number(object.qr_version) === 1) delete object.qr_ec_level;
    else if (object.qr_version != null && object.qr_version !== '' && Number(object.qr_version) < 4 && object.qr_ec_level === 'Q') {
      delete object.qr_ec_level;
    }
  }
  if (!meta.supportsIncludeText) object.include_text = false;
  if (!meta.supportsBarHeight) delete object.bar_height_mm;
  else if (object.size_mode === 'mm' && (object.bar_height_mm == null || object.bar_height_mm === '')) {
    object.bar_height_mm = 10;
  }
  if (object.size_mode === 'mm' && object.narrow_bar_mm != null && object.narrow_bar_mm !== '') {
    const [minMm, maxMm] = meta.narrowRange;
    const n = Number(object.narrow_bar_mm);
    if (!Number.isFinite(n) || n < minMm) object.narrow_bar_mm = minMm;
    else if (n > maxMm) object.narrow_bar_mm = maxMm;
  }
  return object;
}

/**
 * Validates optional extended barcode fields on a template/draft object while keeping
 * legacy objects (lacking any new fields) completely valid.
 */
export function validateBarcodeObject(o) {
  const sym = o.symbology;
  if (o.size_mode != null && !['px', 'mm'].includes(o.size_mode)) {
    throw new Error('条码尺寸模式无效');
  }
  const minNarrow = sym === 'MAXICODE' ? 0.5 : 0.1;
  if (o.narrow_bar_mm != null && (!Number.isFinite(Number(o.narrow_bar_mm)) || Number(o.narrow_bar_mm) < minNarrow || Number(o.narrow_bar_mm) > 25.0)) {
    throw new Error(`窄条宽度须为 ${minNarrow}–25.0 mm`);
  }
  if (o.bar_height_mm != null && (!Number.isFinite(Number(o.bar_height_mm)) || Number(o.bar_height_mm) < 1.0 || Number(o.bar_height_mm) > 1000.0)) {
    throw new Error('条码高度须为 1.0–1000.0 mm');
  }
  for (const flag of ['include_text', 'check_digit', 'prepend_ai01', 'pdf417_compact']) {
    if (o[flag] != null && typeof o[flag] !== 'boolean') {
      throw new Error('条码选项格式无效');
    }
  }
  if (o.wide_ratio != null && o.wide_ratio !== '') {
    const r = Number(o.wide_ratio);
    if (![2, 2.5, 3].some((v) => Math.abs(r - v) < 1e-9)) throw new Error('宽窄比须为 2.0、2.5 或 3.0');
  }
  for (const guardKey of ['nw7_start_code', 'nw7_stop_code']) {
    if (o[guardKey] != null && o[guardKey] !== '') {
      const s = String(o[guardKey]).toUpperCase();
      if (s.length !== 1 || !NW7_GUARDS.has(s)) throw new Error('起止码须为 A/B/C/D/T/N/*/E');
    }
  }
  if (o.stacked_segments != null && o.stacked_segments !== '') {
    const seg = Number(o.stacked_segments);
    if (!Number.isInteger(seg) || seg < 2 || seg > 20 || seg % 2 !== 0) {
      throw new Error('水平符号数须为 2–20 的偶数');
    }
  }
  if (o.qr_ec_level != null && o.qr_ec_level !== '') {
    const allowedEc = sym === 'RMQR_CODE' ? ['M', 'H']
      : sym === 'MICRO_QR_CODE' ? ['L', 'M', 'Q']
      : ['L', 'M', 'Q', 'H'];
    if (!allowedEc.includes(String(o.qr_ec_level))) {
      throw new Error(`纠错级别须为 ${allowedEc.join('/')}`);
    }
  }
  if (o.qr_version != null && o.qr_version !== '') {
    const v = Number(o.qr_version);
    const maxV = sym === 'MICRO_QR_CODE' ? 4 : sym === 'QR_CODE_MODEL_1' ? 14 : 40;
    if (!Number.isInteger(v) || v < 1 || v > maxV) throw new Error(`版本须为 1–${maxV}`);
    if (sym === 'MICRO_QR_CODE' && o.qr_ec_level != null && o.qr_ec_level !== '') {
      if (v === 1) throw new Error('M1 版本不支持纠错级别');
      if (v < 4 && String(o.qr_ec_level) === 'Q') throw new Error('纠错级别 Q 仅支持 M4 版本');
    }
  }
  if (o.rmqr_size != null && o.rmqr_size !== '' && !/^R((11|13)x27|(7|9|11|13|15|17)x(43|59|77|99|139))$/.test(String(o.rmqr_size))) {
    throw new Error('rMQR 尺寸格式无效');
  }
  if (o.dm_shape != null && o.dm_shape !== '' && !['auto', 'square', 'rectangle'].includes(String(o.dm_shape))) {
    throw new Error('Data Matrix 外形无效');
  }
  if (o.pdf417_cols != null && o.pdf417_cols !== '') {
    const c = Number(o.pdf417_cols);
    const maxC = sym === 'MICRO_PDF_417' ? 4 : 30;
    if (!Number.isInteger(c) || c < 1 || c > maxC) throw new Error(`列数须为 1–${maxC}`);
  }
  if (o.pdf417_rows != null && o.pdf417_rows !== '') {
    const r = Number(o.pdf417_rows);
    const [minR, maxR] = sym === 'MICRO_PDF_417' ? [4, 44] : [3, 90];
    if (!Number.isInteger(r) || r < minR || r > maxR) throw new Error(`行数须为 ${minR}–${maxR}`);
  }
  if (sym !== 'MICRO_PDF_417' && o.pdf417_cols != null && o.pdf417_rows != null && Number(o.pdf417_cols) * Number(o.pdf417_rows) > 928) {
    throw new Error('PDF417 行列乘积不能超过 928');
  }
  if (o.pdf417_ec_level != null && o.pdf417_ec_level !== '') {
    const ec = Number(o.pdf417_ec_level);
    if (!Number.isInteger(ec) || ec < 0 || ec > 8) throw new Error('PDF417 纠错级别须为 0–8');
  }
  if (o.maxicode_mode != null && o.maxicode_mode !== '') {
    const m = Number(o.maxicode_mode);
    if (!Number.isInteger(m) || m < 2 || m > 5) throw new Error('MaxiCode 模式须为 2–5');
  }
  for (const textKey of ['maxicode_postal', 'maxicode_country', 'maxicode_service']) {
    if (o[textKey] != null && (typeof o[textKey] !== 'string' || o[textKey].length > 16)) {
      throw new Error('MaxiCode 物流字段格式无效');
    }
  }
}

export function groupedBarcodeSelectHtml(barcodeTypes, currentSymbology, esc) {
  const groups = new Map();
  for (const item of barcodeTypes || []) {
    const key = item.group || (item.two_dimensional ? '2d' : '1d');
    const label = item.group_label || (item.two_dimensional ? '二维条码' : '一维条码');
    if (!groups.has(key)) groups.set(key, { label, items: [] });
    groups.get(key).items.push(item);
  }
  return [...groups.values()]
    .map(
      ({ label, items }) =>
        `<optgroup label="${esc(label)}">${items
          .map(
            (item) =>
              `<option value="${esc(item.id)}" ${String(item.id) === String(currentSymbology) ? 'selected' : ''}>${esc(item.name)}</option>`,
          )
          .join('')}</optgroup>`,
    )
    .join('');
}

/**
 * Shared property edit handler for standalone and table-cell barcode objects.
 * Returns `{ rerenderPanel, quantUpdated }` hints for the host UI.
 */
export function applyBarcodePropertyEdit(object, key, value, { barcodeTypes = [], dpi = 360 } = {}) {
  if (key === 'symbology') {
    applySymbologySwitch(object, value, barcodeTypes);
    return { rerenderPanel: true, quantUpdated: true };
  }
  if (key === 'size_mode') {
    object.size_mode = value === 'mm' ? 'mm' : 'px';
    if (object.size_mode === 'mm') {
      const meta = barcodeOptionsFor(object.symbology, barcodeTypes);
      const metrics = quantizeBarcodeMetrics({ ...object, size_mode: 'px' }, dpi, barcodeTypes);
      if (object.narrow_bar_mm == null) object.narrow_bar_mm = Math.max(meta.narrowRange[0], Number(metrics.narrowMm.toFixed(2)));
      if (meta.supportsBarHeight && metrics.heightMm != null && object.bar_height_mm == null) {
        object.bar_height_mm = Math.max(1.0, Number(metrics.heightMm.toFixed(2)));
      }
    }
    return { rerenderPanel: true, quantUpdated: true };
  }
  if (key === 'maxicode_mode') {
    object.maxicode_mode = value;
    return { rerenderPanel: true, quantUpdated: false };
  }
  if (OPTIONAL_INT_KEYS.has(key)) {
    if (value === null || value === '') delete object[key];
    else object[key] = Math.trunc(Number(value));
    if (object.symbology === 'MICRO_QR_CODE' && key === 'qr_version') {
      if (Number(object.qr_version) === 1) delete object.qr_ec_level;
      else if (object.qr_version != null && Number(object.qr_version) < 4 && object.qr_ec_level === 'Q') {
        delete object.qr_ec_level;
      }
      return { rerenderPanel: true, quantUpdated: false };
    }
    return { rerenderPanel: false, quantUpdated: false };
  }
  if (key === 'scale' || key === 'bar_height') {
    object[key] = Math.trunc(Number(value));
    return { rerenderPanel: false, quantUpdated: true };
  }
  if (key === 'narrow_bar_mm' || key === 'bar_height_mm') {
    object[key] = Number(value);
    return { rerenderPanel: false, quantUpdated: true };
  }
  object[key] = value;
  return { rerenderPanel: false, quantUpdated: false };
}

/**
 * Formats the DPI quantization readout string shown under barcode size controls.
 */
export function formatBarcodeQuantText(object, dpi = 360, barcodeTypes = []) {
  const metrics = quantizeBarcodeMetrics(object, dpi, barcodeTypes);
  return metrics.mode === 'mm'
    ? `${metrics.dpi} dpi：窄条 ${metrics.actualNarrowMm.toFixed(2)} mm${metrics.actualHeightMm != null ? ` · 条高 ${metrics.actualHeightMm.toFixed(1)} mm` : ''}`
    : `${metrics.dpi} dpi：窄条 ${metrics.narrowMm.toFixed(2)} mm${metrics.heightMm != null ? ` · 条高 ${metrics.heightMm.toFixed(1)} mm` : ''}`;
}

/**
 * Renders the barcode property panel dynamically from backend `catalog()` metadata.
 * Reused directly by both the right-pane inspector and the table-cell barcode editor (`inCell: true`).
 */
export function renderBarcodePropertiesHtml(object, {
  barcodeTypes = [],
  dpi = 360,
  esc,
  info,
  tip,
  switchRow = null,
  inCell = false,
  attrName = 'data-ed-prop',
  quantId = 'ed-barcode-quant',
  sequence = null,
  showHeading = !inCell,
  showCaptionAction = !inCell,
  showPartialSeq = true,
  seqButtonAttr = inCell ? 'data-cell-barcode-seq="1"' : 'data-ed-barcode-seq="1"',
} = {}) {
  const meta = barcodeOptionsFor(object.symbology, barcodeTypes);
  const spec = meta.spec;
  const sizeMode = object.size_mode === 'mm' ? 'mm' : 'px';
  const metrics = quantizeBarcodeMetrics(object, dpi, barcodeTypes);

  const hintParts = [];
  if (spec?.input_syntax) hintParts.push(`输入：${spec.input_syntax}`);
  if (spec?.validation_note) hintParts.push(spec.validation_note);
  const specInfo = hintParts.length ? ` ${info(hintParts.join('\n'))}` : '';

  const numInput = (label, key, value, min, max, step, tipText = '', optional = false, placeholder = '') => {
    const display = value == null || value === '' ? '' : Number.isInteger(step) ? String(Math.round(Number(value))) : Number(value).toFixed(2);
    return `<label${tip(tipText)}>${esc(label)}<input type="number" ${attrName}="${esc(key)}"${optional ? ' data-ed-optional="1"' : ''} value="${esc(display)}" min="${esc(min)}" max="${esc(max)}" step="${esc(step)}"${placeholder ? ` placeholder="${esc(placeholder)}"` : ''}></label>`;
  };
  const checkInput = (label, key, checked, tipText = '') => (
    switchRow
      ? switchRow({ label, checked: Boolean(checked), tip: tipText, attrs: `${attrName}="${esc(key)}"` })
      : `<label class="switch-row"${tip(tipText)}><span class="switch-row-label">${esc(label)}</span><input type="checkbox" role="switch" aria-checked="${checked ? 'true' : 'false'}" ${attrName}="${esc(key)}"${checked ? ' checked' : ''}></label>`
  );
  const selectInput = (label, key, choices, current, tipText = '') =>
    `<label${tip(tipText)}>${esc(label)}<select ${attrName}="${esc(key)}">${choices
      .map((c) => `<option value="${esc(c.value)}" ${String(c.value) === String(current ?? '') ? 'selected' : ''}>${esc(c.label)}</option>`)
      .join('')}</select></label>`;
  const textInput = (label, key, value, placeholder = '', tipText = '') =>
    `<label${tip(tipText)}>${esc(label)}<input type="text" ${attrName}="${esc(key)}" value="${esc(value ?? '')}" maxlength="16"${placeholder ? ` placeholder="${esc(placeholder)}"` : ''}></label>`;

  let sizingHtml = '';
  if (sizeMode === 'mm') {
    const [nMin, nMax] = meta.narrowRange;
    const nVal = object.narrow_bar_mm ?? Number(metrics.narrowMm.toFixed(2));
    sizingHtml += numInput('窄条宽 mm', 'narrow_bar_mm', nVal, nMin, nMax, 0.05, `窄条宽度（${nMin}–${nMax} mm）`);
    if (meta.supportsBarHeight && meta.heightRange) {
      const [hMin, hMax] = meta.heightRange;
      const hVal = object.bar_height_mm ?? Number((metrics.heightMm ?? 10).toFixed(2));
      sizingHtml += numInput('条高 mm', 'bar_height_mm', hVal, hMin, hMax, 0.5, `${meta.barHeightTip}（${hMin}–${hMax} mm）`);
    }
  } else {
    sizingHtml += numInput('粗细 px', 'scale', object.scale || 3, 1, 8, 1, '最窄模块宽度（1–8）');
    if (meta.supportsBarHeight) {
      sizingHtml += numInput('条高 px', 'bar_height', object.bar_height || 60, 8, 1000, 1, meta.barHeightTip);
    }
  }

  const quantText = formatBarcodeQuantText(object, dpi, barcodeTypes);
  const seqPreview = showPartialSeq ? barcodeSequencePreviewSummary(object.text, sequence) : '';

  const boolHtml = [];
  const fieldHtml = [];
  if (meta.supportsIncludeText) {
    boolHtml.push(checkInput('显示可读文字', 'include_text', !!object.include_text, '在条码下方显示可读字符'));
  }
  for (const opt of meta.options) {
    if (!isOptionVisible(opt, object, meta.options)) continue;
    const val = object[opt.key] !== undefined ? object[opt.key] : opt.default;
    if (opt.kind === 'boolean') {
      boolHtml.push(checkInput(opt.label, opt.key, !!val, opt.tip || ''));
    } else if (opt.kind === 'select') {
      fieldHtml.push(selectInput(opt.label, opt.key, opt.choices || [], val ?? '', opt.tip || ''));
    } else if (opt.kind === 'optional_number') {
      fieldHtml.push(numInput(opt.label, opt.key, val, opt.min ?? 1, opt.max ?? 999, opt.step ?? 1, opt.tip || '', true, opt.placeholder || '自动'));
    } else if (opt.kind === 'number') {
      fieldHtml.push(numInput(opt.label, opt.key, val ?? opt.default ?? 0, opt.min ?? 0, opt.max ?? 999, opt.step ?? 1, opt.tip || ''));
    } else if (opt.kind === 'text') {
      fieldHtml.push(textInput(opt.label, opt.key, val ?? '', opt.placeholder || '', opt.tip || ''));
    }
  }

  const headingHtml = showHeading
    ? `<h4>条码 ${info('保持留边，仅支持 90° 旋转')}</h4>`
    : '';
  const textAreaHtml = `<div class="barcode-text-field">`
    + `<div class="barcode-text-head"><span class="barcode-text-label">内容</span>${showPartialSeq ? renderBarcodePartialSeqButtonHtml({ attr: seqButtonAttr }) : ''}</div>`
    + `<textarea rows="${inCell ? 2 : 3}" ${attrName}="text" data-ed-barcode-text="1"${object.edit_locked ? ' disabled' : ''}>${esc(object.text)}</textarea>`
    + (seqPreview ? `<p class="sub barcode-seq-preview">${esc(seqPreview)}</p>` : '')
    + `</div>`;

  return headingHtml
    + `<label>码制${specInfo}<select ${attrName}="symbology">${groupedBarcodeSelectHtml(barcodeTypes, object.symbology, esc)}</select></label>`
    + textAreaHtml
    + `<label${tip('按倍率或按毫米设定条码尺寸')}>尺寸模式<select ${attrName}="size_mode"><option value="px" ${sizeMode === 'px' ? 'selected' : ''}>按倍率</option><option value="mm" ${sizeMode === 'mm' ? 'selected' : ''}>按毫米</option></select></label>`
    + `<div class="pane-grid">${sizingHtml}</div>`
    + `<p class="sub" id="${esc(quantId)}">${esc(quantText)}</p>`
    + (boolHtml.length ? `<div class="pane-checks">${boolHtml.join('')}</div>` : '')
    + (fieldHtml.length ? `<div class="pane-grid">${fieldHtml.join('')}</div>` : '')
    + (showCaptionAction ? `<div class="pane-actions"><button data-ed="barcode-caption" type="button"${tip('在条码下方添加独立文字')}>添加独立可读文字</button></div>` : '');
}
