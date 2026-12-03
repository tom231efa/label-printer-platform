import { clone, createObject, change, esc, fitDefaultObject, selected, uuid, bindText, mmToPx } from './editor-model.js';
import { barcodeOptionsFor } from './editor-barcode.js';
import { resolveDateTimeText } from './editor-datetime.js';
import { documentOrientation, feedMargins, hasExplicitMargins, setFeedLengthMm } from './editor-page.js';
import { normalizeTableLineStyle } from './editor-shapes.js';
import {
  applyBorderPreset, applyRegionalBorderEdit, computeTableDimensionsForGridChange,
  renderTableBordersPanelHtml, resolveTableBorders,
} from './editor-table-borders.js';
import {
  TABLE_CELL_KINDS, bindTableCellEditorControls, cellBarcodeToObjectProps,
  extractCellBarcodeFromObject, normalizeCellDateTime, normalizeCellImage,
  renderCellContentEditorHtml, renderCellGridPreviewHtml, setCellKind, validateTableCellContent,
} from './editor-table-cell-content.js';
import { buildCanvasFont } from './editor-fonts.js';
import { noticeSource } from './notice-timer.js';
import { effectiveTextBoxMode, layoutText } from './editor-text-layout.js';
import {
  BROTHER_AWG_PRESETS,
  BROTHER_CABLE_PRESETS,
  EPSON_WIRE_PRESETS,
  FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS,
  PANEL_SEPARATORS,
  PUNCHDOWN_BLOCK_TYPES,
  PUNCHDOWN_SEQUENCES,
  SELF_LAMINATING_PRESETS,
  TEXT_DIRECTIONS,
  WIRE_GAUGE_PRESETS,
  cableLayout,
  findSelfLamPreset,
  findTubePreset,
  findWirePreset,
  layoutContentBox,
  orientGeneratedLayoutToPortrait,
  parseBlockRatios,
  sanitizeLayoutMargins,
} from './editor-layouts-cable.js';
import { EQUIPMENT_TEMPLATES, RIBBON_DEFAULTS } from './label-style-params.js';
import { command, confirmBox, info, setFormError } from './ui.js';

export {
  BROTHER_AWG_PRESETS,
  BROTHER_CABLE_PRESETS,
  EPSON_WIRE_PRESETS,
  EQUIPMENT_TEMPLATES,
  FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS,
  PANEL_SEPARATORS,
  PUNCHDOWN_BLOCK_TYPES,
  PUNCHDOWN_SEQUENCES,
  RIBBON_DEFAULTS,
  SELF_LAMINATING_PRESETS,
  TEXT_DIRECTIONS,
  WIRE_GAUGE_PRESETS,
  cableLayout,
  findSelfLamPreset,
  findTubePreset,
  findWirePreset,
  layoutContentBox,
  parseBlockRatios,
  sanitizeLayoutMargins,
};

function estimateTextWidthMm(text, fontSizeMm) {
  let units = 0;
  for (const ch of String(text || '')) {
    const code = ch.codePointAt(0) || 0;
    if (ch === ' ') units += 0.35;
    else if (code > 0x2e7f) units += 1.02;
    else units += 0.62;
  }
  return Math.max(fontSizeMm, units * fontSizeMm + 0.8);
}

/**
 * Generates an Epson-style Repeat Text Print ribbon layout: tiles editable text objects across a
 * fixed tape length with the requested gap interval between repetitions.
 */
export function ribbonRepeatLayout(document, type, {
  text = '标签文字',
  totalLengthMm = RIBBON_DEFAULTS.defaultLengthMm,
  intervalMm = RIBBON_DEFAULTS.defaultIntervalMm,
  fontSizeMm = null,
  context = null,
} = {}) {
  const content = String(text ?? '').trim();
  if (!content) throw new Error('请输入要重复的文字');
  const len = Number(totalLengthMm);
  const gap = Number(intervalMm);
  if (!Number.isFinite(len) || len < RIBBON_DEFAULTS.minLengthMm || len > RIBBON_DEFAULTS.maxLengthMm) {
    throw new Error(`总长度须为 ${RIBBON_DEFAULTS.minLengthMm}–${RIBBON_DEFAULTS.maxLengthMm} mm`);
  }
  if (!Number.isFinite(gap) || gap < RIBBON_DEFAULTS.minIntervalMm || gap > RIBBON_DEFAULTS.maxIntervalMm || gap >= len) {
    throw new Error('文字间隔超出范围');
  }
  const wasPortrait = documentOrientation(document) === 'portrait';
  const doc = clone(document);
  doc.orientation = 'landscape';
  doc.length_mode = 'fixed';
  doc.width_mm = len;
  doc.height_mm = type?.height_mm || 12;
  doc.type_id = type?.id || 'ribbon_repeat';
  doc.objects = [];
  doc.table_groups = [];
  doc.guide_regions = [];

  if (wasPortrait && doc.margins_mm) {
    const m = doc.margins_mm;
    doc.margins_mm = { left: m.top, right: m.bottom, top: m.right, bottom: m.left };
  }
  sanitizeLayoutMargins(doc);
  const box = layoutContentBox(doc, context);
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm;
  const th = Math.max(0.6, Math.min(bh, Math.max(2, bh * 0.85)));
  const rawFont = fontSizeMm != null && fontSizeMm !== '' ? Number(fontSizeMm) : Math.max(1.4, Math.min(6, th * 0.68));
  if (!Number.isFinite(rawFont) || rawFont < 0.5 || rawFont > 30) throw new Error('字号须为 0.5–30 mm');
  const fontSize = Math.min(rawFont, th / 1.15);
  const blockW = Math.max(2, Math.min(bw, estimateTextWidthMm(content, fontSize)));
  const step = blockW + gap;
  const repeatCount = Math.max(1, Math.min(200, Math.floor((bw + gap + 1e-6) / step)));
  const totalSpan = repeatCount * blockW + (repeatCount - 1) * gap;
  const startX = bx + Math.max(0, (bw - totalSpan) / 2);
  const ty = by + (bh - th) / 2;

  for (let i = 0; i < repeatCount; i += 1) {
    const x = startX + i * step;
    const w = Math.max(0.4, Math.min(blockW, bx + bw - x));
    doc.objects.push(createObject('text', doc, {
      x_mm: x, y_mm: ty, width_mm: w, height_mm: th,
      text: content, font_size_mm: fontSize, align: 'center', valign: 'middle',
      name: `重复文本 ${i + 1}`,
    }));
  }

  if (wasPortrait) {
    orientGeneratedLayoutToPortrait(doc);
    if (doc.margins_mm) {
      const m = doc.margins_mm;
      doc.margins_mm = { top: m.left, bottom: m.right, left: m.bottom, right: m.top };
    }
    sanitizeLayoutMargins(doc);
  }
  doc.layout_parameters = { text: content, totalLengthMm: len, intervalMm: gap, fontSizeMm: fontSize, repeatCount };
  return doc;
}

function pickEquipmentBarcode(barcodeTypes, preferKind = '2d', { checkDigit = false } = {}) {
  const list = Array.isArray(barcodeTypes) ? barcodeTypes : [];
  if (!list.length) return null;
  if (preferKind === '1d') {
    if (checkDigit) {
      const withCheck = list.find((item) => !item.two_dimensional && (item.options?.includes('check_digit') || item.supports_check_digit));
      if (withCheck) return withCheck;
    }
    return list.find((item) => item.id === 'CODE_128')
      || list.find((item) => !item.two_dimensional)
      || list[0];
  }
  return list.find((item) => item.id === 'QR_CODE')
    || list.find((item) => item.two_dimensional)
    || list[0];
}

function pushKeyValueRows(doc, x, y, w, h, rows, { labelRatio = 0.38 } = {}) {
  const rowH = h / rows.length;
  const labelW = w * labelRatio;
  const valW = w - labelW;
  const padX = Math.min(0.6, Math.max(0.15, Math.min(labelW, valW) * 0.06));
  const padY = Math.min(0.3, Math.max(0.08, rowH * 0.1));
  const fontSize = Math.max(0.5, Math.min(2.8, (rowH - padY * 2) * 0.65));

  rows.forEach(([heading, field], idx) => {
    const ry = y + idx * rowH;
    doc.objects.push(createObject('rect', doc, {
      x_mm: x, y_mm: ry, width_mm: labelW, height_mm: rowH,
      stroke_mm: 0.2, line_style: 'solid', fill: 'none', name: `框·${heading}`,
    }));
    doc.objects.push(createObject('rect', doc, {
      x_mm: x + labelW, y_mm: ry, width_mm: valW, height_mm: rowH,
      stroke_mm: 0.2, line_style: 'solid', fill: 'none', name: `值框·${field}`,
    }));
    doc.objects.push(createObject('text', doc, {
      x_mm: x + padX, y_mm: ry + padY,
      width_mm: Math.max(0.2, labelW - padX * 2), height_mm: Math.max(0.2, rowH - padY * 2),
      text: heading, font_size_mm: fontSize, bold: true, align: 'center', valign: 'middle',
      name: `标题·${heading}`,
    }));
    doc.objects.push(createObject('text', doc, {
      x_mm: x + labelW + padX, y_mm: ry + padY,
      width_mm: Math.max(0.2, valW - padX * 2), height_mm: Math.max(0.2, rowH - padY * 2),
      text: `{{${field}}}`, font_size_mm: fontSize, bold: false, align: 'left', valign: 'middle',
      name: `字段·${field}`,
    }));
  });
}

function pushEquipmentBarcode(doc, x, y, w, h, sym, { barcodeTypes = [], checkDigit = false } = {}) {
  const meta = barcodeOptionsFor(sym.id, barcodeTypes);
  const supportsCheckDigit = meta.options.includes('check_digit') || Boolean(meta.spec?.supports_check_digit);
  doc.objects.push(createObject('barcode', doc, {
    x_mm: x, y_mm: y, width_mm: Math.max(0.5, w), height_mm: Math.max(0.5, h),
    text: '{{管理编号}}', symbology: sym.id, scale: 2, include_text: false,
    ...(checkDigit && supportsCheckDigit ? { check_digit: true } : {}),
    name: '资产条码',
  }));
}

/**
 * Generates one of the 6 original Equipment Management templates (`em_01`..`em_06`).
 * Static headings (`标题·...`) and bindable fields (`{{...}}`, `字段·...`) are strictly separated.
 */
export function equipmentManagementLayout(document, type, {
  variant = 'em_01',
  includeBarcode = undefined,
  checkDigit = false,
  barcodeTypes = [],
  context = null,
} = {}) {
  const tpl = EQUIPMENT_TEMPLATES.find((item) => item.id === variant) || EQUIPMENT_TEMPLATES[0];
  const wasPortrait = documentOrientation(document) === 'portrait';
  const doc = clone(document);
  doc.orientation = 'landscape';
  doc.length_mode = 'fixed';
  doc.width_mm = tpl.widthMm;
  doc.height_mm = type?.height_mm || tpl.heightMm;
  doc.type_id = type?.id || 'asset';
  doc.objects = [];
  doc.table_groups = [];
  doc.guide_regions = [];

  if (wasPortrait && doc.margins_mm) {
    const m = doc.margins_mm;
    doc.margins_mm = { left: m.top, right: m.bottom, top: m.right, bottom: m.left };
  }
  sanitizeLayoutMargins(doc);
  const box = layoutContentBox(doc, context);
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm;
  const gap = Math.min(1.5, Math.max(0.4, bw * 0.025));
  const wantBarcode = includeBarcode !== undefined ? Boolean(includeBarcode) : tpl.defaultBarcode;
  const sym = wantBarcode ? pickEquipmentBarcode(barcodeTypes, tpl.barcodeKind, { checkDigit }) : null;

  if (tpl.id === 'em_01') {
    const rows = [
      ['资产类别', '资产类别'],
      ['设备名称', '设备名称'],
      ['管理编号', '管理编号'],
      ['购置日期', '购置日期'],
      ['使用部门', '使用部门'],
    ];
    const side = sym ? Math.min(bh, bw * 0.28) : 0;
    const hasBc = Boolean(sym && side >= 3 && bw - side - gap >= 12);
    const tableW = hasBc ? bw - side - gap : bw;
    pushKeyValueRows(doc, bx, by, tableW, bh, rows, { labelRatio: 0.38 });
    if (hasBc) pushEquipmentBarcode(doc, bx + tableW + gap, by + (bh - side) / 2, side, side, sym, { barcodeTypes, checkDigit });
  } else if (tpl.id === 'em_02') {
    const side = sym ? Math.min(bh, bw * 0.3) : 0;
    const hasBc = Boolean(sym && side >= 3 && bw - side - gap >= 10);
    if (hasBc) pushEquipmentBarcode(doc, bx, by + (bh - side) / 2, side, side, sym, { barcodeTypes, checkDigit });
    const tx = hasBc ? bx + side + gap : bx;
    pushKeyValueRows(doc, tx, by, Math.max(4, bx + bw - tx), bh, [
      ['名称', '设备名称'],
      ['编号', '管理编号'],
    ], { labelRatio: 0.34 });
  } else if (tpl.id === 'em_03') {
    const hasBc = Boolean(sym && bh >= 5);
    const bcH = hasBc ? Math.max(2.4, bh * 0.32) : 0;
    const tableH = hasBc ? bh - bcH - gap * 0.6 : bh;
    pushKeyValueRows(doc, bx, by, bw, tableH, [
      ['设备名称', '设备名称'],
      ['管理编号', '管理编号'],
      ['使用部门', '使用部门'],
    ], { labelRatio: 0.35 });
    if (hasBc) pushEquipmentBarcode(doc, bx, by + bh - bcH, bw, bcH, sym, { barcodeTypes, checkDigit });
  } else if (tpl.id === 'em_04') {
    const hasBc = Boolean(sym && bh >= 5);
    const topH = hasBc ? Math.max(2.5, bh * 0.42) : bh;
    doc.objects.push(createObject('rect', doc, {
      x_mm: bx, y_mm: by, width_mm: bw, height_mm: topH,
      stroke_mm: 0.2, line_style: 'solid', fill: 'none', name: '框·固定资产',
    }));
    const titleW = bw * 0.36;
    const padX = Math.min(0.6, Math.max(0.15, titleW * 0.06));
    const padY = Math.min(0.3, Math.max(0.08, topH * 0.1));
    const fSize = Math.max(0.5, Math.min(3, (topH - padY * 2) * 0.65));
    doc.objects.push(createObject('text', doc, {
      x_mm: bx + padX, y_mm: by + padY, width_mm: Math.max(0.2, titleW - padX * 2), height_mm: Math.max(0.2, topH - padY * 2),
      text: '固定资产', font_size_mm: fSize, bold: true, align: 'center', valign: 'middle', name: '标题·固定资产',
    }));
    doc.objects.push(createObject('text', doc, {
      x_mm: bx + titleW + padX, y_mm: by + padY, width_mm: Math.max(0.2, bw - titleW - padX * 2), height_mm: Math.max(0.2, topH - padY * 2),
      text: '{{管理编号}}', font_size_mm: fSize, bold: false, align: 'left', valign: 'middle', name: '字段·管理编号',
    }));
    if (hasBc) {
      const bcY = by + topH + gap * 0.5;
      pushEquipmentBarcode(doc, bx, bcY, bw, Math.max(1, by + bh - bcY), sym, { barcodeTypes, checkDigit });
    }
  } else if (tpl.id === 'em_05') {
    const side = sym ? Math.min(bh, bw * 0.3) : 0;
    const hasBc = Boolean(sym && side >= 3 && bw - side - gap >= 12);
    if (hasBc) pushEquipmentBarcode(doc, bx, by + (bh - side) / 2, side, side, sym, { barcodeTypes, checkDigit });
    const tx = hasBc ? bx + side + gap : bx;
    pushKeyValueRows(doc, tx, by, Math.max(6, bx + bw - tx), bh, [
      ['设备名称', '设备名称'],
      ['规格型号', '规格型号'],
      ['管理编号', '管理编号'],
      ['责任人', '责任人'],
    ], { labelRatio: 0.36 });
  } else {
    // em_06: full asset card with top banner, 4-row left table, right QR + purchase date.
    const headH = Math.max(1.8, Math.min(5, bh * 0.2));
    doc.objects.push(createObject('rect', doc, {
      x_mm: bx, y_mm: by, width_mm: bw, height_mm: headH,
      stroke_mm: 0.25, line_style: 'solid', fill: 'none', name: '框·标题栏',
    }));
    doc.objects.push(createObject('text', doc, {
      x_mm: bx + 0.4, y_mm: by + 0.1, width_mm: Math.max(0.4, bw - 0.8), height_mm: Math.max(0.4, headH - 0.2),
      text: '固定资产标识卡', font_size_mm: Math.max(0.5, Math.min(3, headH * 0.62)),
      bold: true, align: 'center', valign: 'middle', name: '标题·固定资产标识卡',
    }));
    const bodyY = by + headH;
    const bodyH = Math.max(2, bh - headH);
    const side = sym ? Math.min(bodyH * 0.72, bw * 0.28) : 0;
    const hasBc = Boolean(sym && side >= 3 && bw - side - gap >= 14);
    const tableW = hasBc ? bw - side - gap : bw;
    pushKeyValueRows(doc, bx, bodyY, tableW, bodyH, [
      ['设备名称', '设备名称'],
      ['管理编号', '管理编号'],
      ['使用部门', '使用部门'],
      ['存放位置', '存放位置'],
    ], { labelRatio: 0.36 });
    if (hasBc) {
      const rx = bx + tableW + gap;
      pushEquipmentBarcode(doc, rx, bodyY + 0.2, side, side, sym, { barcodeTypes, checkDigit });
      const dateY = bodyY + side + 0.4;
      const dateH = Math.max(0.5, by + bh - dateY);
      doc.objects.push(createObject('text', doc, {
        x_mm: rx, y_mm: dateY, width_mm: side, height_mm: dateH,
        text: '{{购置日期}}', font_size_mm: Math.max(0.5, Math.min(2.2, dateH * 0.65)),
        align: 'center', valign: 'middle', name: '字段·购置日期',
      }));
    }
  }

  if (wasPortrait) {
    orientGeneratedLayoutToPortrait(doc);
    if (doc.margins_mm) {
      const m = doc.margins_mm;
      doc.margins_mm = { top: m.left, bottom: m.right, left: m.bottom, right: m.top };
    }
    sanitizeLayoutMargins(doc);
  }
  doc.layout_parameters = { variant: tpl.id, includeBarcode: Boolean(sym), checkDigit: Boolean(checkDigit) };
  return doc;
}

export function objectBounds(object) {
  const angle = object.rotation * Math.PI / 180, cx = object.x_mm + object.width_mm / 2, cy = object.y_mm + object.height_mm / 2;
  const corners = [[-1, -1], [1, -1], [-1, 1], [1, 1]].map(([x, y]) => ({ x: cx + x * object.width_mm / 2 * Math.cos(angle) - y * object.height_mm / 2 * Math.sin(angle), y: cy + x * object.width_mm / 2 * Math.sin(angle) + y * object.height_mm / 2 * Math.cos(angle) }));
  return { left: Math.min(...corners.map((p) => p.x)), top: Math.min(...corners.map((p) => p.y)), right: Math.max(...corners.map((p) => p.x)), bottom: Math.max(...corners.map((p) => p.y)) };
}
export function autoLengthDocument(document, { row = {}, sequence = null, index = 0, now = new Date(), fitText = false, margin = null, minLengthMm = 1, maxLengthMm = 1000 } = {}) {
  const doc = clone(document), visible = doc.objects.filter((o) => !o.hidden); if (!visible.length) throw new Error('请先添加可见对象');
  if (fitText && globalThis.document?.createElement) {
    const ctx = globalThis.document.createElement('canvas').getContext('2d'), scale = doc.dpi / 25.4;
    for (const o of visible) {
      if ((o.type !== 'text' && o.type !== 'datetime') || o.vertical || o.text_path === 'arc' || o.rotation % 360 || o.table_group) continue;
      const mode = effectiveTextBoxMode(o);
      if (o.fix_frame_size && !o.drag_box?.variable_length && ['fixed_frame', 'fixed_frame_wrap'].includes(mode)) continue;
      const content = o.type === 'datetime' ? resolveDateTimeText(o, { now, row }).text : bindText(o.text, row, sequence, index);
      ctx.textBaseline = 'alphabetic';
      let lastFont = -1;
      const boxCache = new Map();
      const ensureFont = (fPx) => {
        if (fPx !== lastFont) {
          ctx.font = buildCanvasFont(o, fPx);
          lastFont = fPx;
        }
      };
      const measureChar = (ch, fPx) => {
        ensureFont(fPx);
        return ctx.measureText(ch).width;
      };
      measureChar.measureBox = (sample, fPx) => {
        const key = `${Math.round(fPx * 4)}:${sample}`;
        if (boxCache.has(key)) return boxCache.get(key);
        ensureFont(fPx);
        const m = ctx.measureText(sample);
        const asc = Number(m?.actualBoundingBoxAscent);
        const desc = Number(m?.actualBoundingBoxDescent);
        const res = Number.isFinite(asc) && Number.isFinite(desc) ? { ascent: asc, descent: desc } : null;
        boxCache.set(key, res);
        return res;
      };
      if (mode === 'clip' && !o.drag_box?.variable_length) {
        const width = Math.max(...content.split(/\r?\n/).map((line) => [...line].reduce((sum, char) => sum + measureChar(char, o.font_size_mm * scale) * Number(o.text_scale_x ?? 1), 0) + Math.max(0, [...line].length - 1) * Number(o.letter_spacing_mm || 0) * scale));
        o.width_mm = Math.max(0.5, width / scale + 0.2);
      } else {
        const res = layoutText(measureChar, o, content, o.width_mm * scale, o.height_mm * scale, scale);
        if (['free_size', 'auto_length'].includes(mode) || o.drag_box?.variable_length) o.width_mm = Math.max(0.5, res.targetBoxWidthPx / scale);
        if (['free_size', 'long_text'].includes(mode)) o.height_mm = Math.max(0.5, res.targetBoxHeightPx / scale);
      }
    }
  }
  const portrait = documentOrientation(doc) === 'portrait';
  const feed = Number.isFinite(margin) ? { start: margin, end: margin } : hasExplicitMargins(doc) ? feedMargins(doc) : { start: 2, end: 2 };
  const bounds = visible.map(objectBounds);
  const minPos = Math.min(...bounds.map((b) => (portrait ? b.top : b.left)));
  const maxPos = Math.max(...bounds.map((b) => (portrait ? b.bottom : b.right)));
  const shift = feed.start - minPos;
  const rawLength = Math.ceil((maxPos - minPos + feed.start + feed.end) * 1000) / 1000;
  const upper = Math.min(1000, Number.isFinite(maxLengthMm) ? maxLengthMm : 1000);
  const lower = Math.max(1, Number.isFinite(minLengthMm) ? minLengthMm : 1);
  const length = Math.max(lower, rawLength);
  if (length < 1 || length > upper) throw new Error(`长度超出 ${Number(lower.toFixed(2))}–${Number(upper.toFixed(2))} mm`);
  setFeedLengthMm(doc, length);
  const axis = portrait ? 'y_mm' : 'x_mm';
  doc.objects.forEach((o) => { o[axis] += shift; });
  (doc.table_groups || []).forEach((t) => { t[axis] += shift; });
  (doc.guide_regions || []).forEach((r) => { r[axis] += shift; });
  return doc;
}
export function tableCells(rows, columns, previous = []) {
  return Array.from({ length: rows * columns }, (_, i) => { const row = Math.floor(i / columns), col = i % columns, old = previous.find((cell) => cell.row === row && cell.col === col); return { ...(old ? clone(old) : {}), row, col, rowspan: 1, colspan: 1, text: old?.text || '' }; });
}
export function mergeCells(table, keys) {
  const cells = table.cells.filter((cell) => keys.has(`${cell.row}:${cell.col}`)); if (cells.length < 2) throw new Error('请选择至少两个相邻单元格');
  const top = Math.min(...cells.map((c) => c.row)), left = Math.min(...cells.map((c) => c.col)), bottom = Math.max(...cells.map((c) => c.row + c.rowspan)), right = Math.max(...cells.map((c) => c.col + c.colspan));
  if (cells.reduce((sum, cell) => sum + cell.rowspan * cell.colspan, 0) !== (bottom - top) * (right - left)) throw new Error('仅可合并矩形区域的单元格');
  const richCells = cells.filter((cell) => cell.kind && cell.kind !== 'text');
  if (richCells.length > 1 || (richCells.length === 1 && cells.some((cell) => cell !== richCells[0] && cell.text))) {
    throw new Error(richCells[0]?.kind === 'barcode' ? '条码格仅可与空白格合并' : '非文字格仅可与空白格合并');
  }
  const rich = richCells[0];
  const richExtra = !rich ? {}
    : rich.kind === 'barcode' ? { kind: 'barcode', barcode: clone(rich.barcode) }
      : rich.kind === 'image' ? { kind: 'image', image: clone(rich.image) }
        : { kind: 'datetime', datetime: clone(rich.datetime) };
  const merged = { row: top, col: left, rowspan: bottom - top, colspan: right - left, text: cells.sort((a, b) => a.row - b.row || a.col - b.col).map((c) => c.text).filter(Boolean).join('\n'), ...richExtra };
  table.cells = [...table.cells.filter((cell) => !keys.has(`${cell.row}:${cell.col}`)), merged].sort((a, b) => a.row - b.row || a.col - b.col); return merged;
}
export function splitTableCells(table, keys) {
  const chosen = table.cells.filter((cell) => keys.has(`${cell.row}:${cell.col}`));
  const rest = table.cells.filter((cell) => !keys.has(`${cell.row}:${cell.col}`));
  for (const cell of chosen) for (let row = 0; row < cell.rowspan; row++) for (let col = 0; col < cell.colspan; col++) {
    rest.push({ ...(row === 0 && col === 0 ? clone(cell) : {}), row: cell.row + row, col: cell.col + col, rowspan: 1, colspan: 1, text: row === 0 && col === 0 ? cell.text : '' });
  }
  table.cells = rest.sort((a, b) => a.row - b.row || a.col - b.col);
}
export function cellBarcode(cell) {
  validateTableCellContent({ ...cell, kind: 'barcode' });
  return cellBarcodeToObjectProps(cell);
}
export function defaultTableSpec(doc, { rows = 3, columns = 3, line_width_mm = 0.2, line_style = 'solid', context = null } = {}) {
  const fit = fitDefaultObject(doc, 'table', { rows, columns, padding_mm: 0.5, context, center: true });
  return {
    id: uuid(),
    rows,
    columns,
    x_mm: fit.x_mm,
    y_mm: fit.y_mm,
    width_mm: fit.width_mm,
    height_mm: fit.height_mm,
    font_size_mm: fit.font_size_mm,
    line_width_mm: Number.isFinite(Number(line_width_mm)) ? Number(line_width_mm) : 0.2,
    line_style: normalizeTableLineStyle(line_style),
    padding_mm: fit.padding_mm,
    cells: tableCells(rows, columns),
  };
}

/** Syncs a cloned `table_groups` entry with live canvas cell bounds, contents, line width and line style. */
export function syncTableFromDocument(doc, existing) {
  const table = clone(existing);
  const objects = (doc.objects || []).filter((o) => o.table_group === existing.id);
  const rects = objects.filter((o) => o.type === 'rect');
  const bounds = rects.map(objectBounds);
  if (bounds.length) {
    table.x_mm = Math.min(...bounds.map((b) => b.left));
    table.y_mm = Math.min(...bounds.map((b) => b.top));
    table.width_mm = Math.max(...bounds.map((b) => b.right)) - table.x_mm;
    table.height_mm = Math.max(...bounds.map((b) => b.bottom)) - table.y_mm;
  }
  if (rects.length && !table.borders) {
    const strokes = new Set(rects.map((r) => Number(r.stroke_mm)).filter((v) => Number.isFinite(v)));
    if (strokes.size === 1) table.line_width_mm = [...strokes][0];
    const styles = new Set(rects.map((r) => normalizeTableLineStyle(r.line_style)));
    if (styles.size === 1) table.line_style = [...styles][0];
  }
  table.line_width_mm = Number.isFinite(Number(table.line_width_mm)) ? Number(table.line_width_mm) : 0.2;
  table.line_style = normalizeTableLineStyle(table.line_style);
  for (const cell of table.cells) {
    const cellKey = `${cell.row}:${cell.col}`;
    const barcode = objects.find((o) => o.type === 'barcode' && o.table_cell === cellKey);
    const image = objects.find((o) => o.type === 'image' && o.table_cell === cellKey);
    const dt = objects.find((o) => o.type === 'datetime' && o.table_cell === cellKey);
    const text = objects.find((o) => o.type === 'text' && o.table_cell === cellKey);
    if (barcode) {
      cell.kind = 'barcode';
      cell.text = barcode.text;
      cell.barcode = extractCellBarcodeFromObject(barcode);
    } else if (image) {
      cell.kind = 'image';
      cell.text = '';
      cell.image = normalizeCellImage(image);
    } else if (dt) {
      cell.kind = 'datetime';
      cell.text = '';
      cell.datetime = normalizeCellDateTime(dt);
    } else if (text) {
      cell.kind = 'text';
      cell.text = text.text;
    }
  }
  return table;
}

/** Updates a table's line width and/or line style in place across both `table_groups` and cell rects. */
export function updateTableLineProperties(doc, tableId, { line_width_mm, line_style } = {}) {
  const table = (doc.table_groups || []).find((t) => t.id === tableId);
  if (!table) return false;
  const rects = (doc.objects || []).filter((o) => o.table_group === tableId && o.type === 'rect');
  if (line_width_mm !== undefined) {
    const w = Number(line_width_mm);
    if (!Number.isFinite(w) || w < 0.05 || w > 10) throw new Error('表格线宽须为 0.05–10 mm');
    table.line_width_mm = w;
    if (table.borders) {
      const b = resolveTableBorders(table);
      table.borders = {
        outer: { ...b.outer, width_mm: w },
        inner_h: { ...b.inner_h, width_mm: w },
        inner_v: { ...b.inner_v, width_mm: w },
      };
    }
    for (const r of rects) r.stroke_mm = w;
  }
  if (line_style !== undefined) {
    const style = normalizeTableLineStyle(line_style);
    if (line_style !== style) throw new Error('不支持该表格线型');
    table.line_style = style;
    if (table.borders) {
      const b = resolveTableBorders(table);
      table.borders = {
        outer: { ...b.outer, style },
        inner_h: { ...b.inner_h, style },
        inner_v: { ...b.inner_v, style },
      };
    }
    for (const r of rects) r.line_style = style;
  }
  return true;
}

export function generateTableObjects(doc, table) {
  const result = [];
  const resolvedBorders = table.borders ? resolveTableBorders(table) : null;
  const repBorder = resolvedBorders ? [resolvedBorders.outer, resolvedBorders.inner_h, resolvedBorders.inner_v].find((b) => b.style !== 'none') : null;
  const lineWidth = repBorder ? repBorder.width_mm : (Number.isFinite(Number(table.line_width_mm)) ? Number(table.line_width_mm) : 0.2);
  const lineStyle = repBorder ? normalizeTableLineStyle(repBorder.style) : normalizeTableLineStyle(table.line_style);
  const sizeLocked = Boolean(table.lock_table_size || table.lock_cell_size);
  const colX = (i) => (i === table.columns ? table.x_mm + table.width_mm : table.x_mm + (table.width_mm * i) / table.columns);
  const rowY = (i) => (i === table.rows ? table.y_mm + table.height_mm : table.y_mm + (table.height_mm * i) / table.rows);
  for (const cell of table.cells) {
    const x0 = colX(cell.col), x1 = colX(cell.col + cell.colspan);
    const y0 = rowY(cell.row), y1 = rowY(cell.row + cell.rowspan);
    const common = {
      table_group: table.id,
      table_cell: `${cell.row}:${cell.col}`,
      group_id: table.id,
      x_mm: x0,
      y_mm: y0,
      width_mm: x1 - x0,
      height_mm: y1 - y0,
    };
    result.push(createObject('rect', doc, { ...common, stroke_mm: lineWidth, line_style: lineStyle, fill: 'none' }));
    const padX = Math.min(table.padding_mm, Math.max(0, (common.width_mm - 0.2) / 2));
    const padY = Math.min(table.padding_mm, Math.max(0, (common.height_mm - 0.2) / 2));
    const innerBox = {
      ...common,
      x_mm: common.x_mm + padX,
      y_mm: common.y_mm + padY,
      width_mm: Math.max(0.2, common.width_mm - padX * 2),
      height_mm: Math.max(0.2, common.height_mm - padY * 2),
    };
    if (cell.kind === 'barcode') {
      const settings = cellBarcode(cell);
      result.push(createObject('barcode', doc, { ...innerBox, text: cell.text, ...settings }));
    } else if (cell.kind === 'image') {
      validateTableCellContent(cell);
      result.push(createObject('image', doc, { ...innerBox, ...normalizeCellImage(cell.image) }));
    } else if (cell.kind === 'datetime') {
      validateTableCellContent(cell);
      result.push(createObject('datetime', doc, {
        ...innerBox,
        font_size_mm: table.font_size_mm,
        line_height: 1.1,
        align: 'center',
        valign: 'middle',
        text_box_mode: 'fixed_frame',
        fix_frame_size: true,
        ...normalizeCellDateTime(cell.datetime),
      }));
    } else if (cell.text) {
      result.push(createObject('text', doc, { ...innerBox, text: cell.text, font_size_mm: table.font_size_mm, line_height: 1.1, align: 'center', valign: 'middle', ...(sizeLocked ? { fix_frame_size: true } : {}) }));
    }
  }
  return result;
}
export function mountTableEditor({
  state, getMarginContext, onChange, toast,
  loadImageFile, loadImageSource, cropDialog, getAdapter, getBindingFields, getDatasetFields, getRow,
}) {
  let table = null, keys = new Set(), anchor = null, pendingSequence = null;
  const kindOpts = TABLE_CELL_KINDS.map((k) => `<option value="${k.id}">${k.label}</option>`).join('');
  const dialog = document.createElement('dialog'); dialog.id = 'ed-table-dialog'; dialog.className = 'ed-table-dialog';
  dialog.innerHTML = `<div class="dialog-head"><h2>表格 ${info('单击选格，Shift/Ctrl 多选')}</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'id="ed-table-close"' })}</div>
    <div class="table-settings"><label>行<input id="ed-table-rows" type="number" min="1" max="20" value="3"></label><label>列<input id="ed-table-cols" type="number" min="1" max="20" value="3"></label><label>宽 mm<input id="ed-table-width" type="number" min="1" max="1000" step="any" value="60"></label><label>高 mm<input id="ed-table-height" type="number" min="1" max="1000" step="any" value="24"></label><label>字号 mm<input id="ed-table-font" type="number" min="0.5" max="30" step="0.1" value="2.5"></label></div>
    <details class="fold table-borders-fold"><summary>框线与尺寸锁定</summary><div id="ed-table-borders"></div></details>
    <div class="command-bar">${command({ icon: 'cellMerge', text: '合并', attrs: 'id="ed-table-merge"' })}${command({ icon: 'cellSplit', text: '拆分', attrs: 'id="ed-table-split"' })}</div>
    <div class="ed-table-grid" id="ed-table-grid"></div>
    <div class="table-settings"><label for="ed-table-kind">单元格类型<select id="ed-table-kind">${kindOpts}</select></label></div>
    <div id="ed-table-cell-editor" class="ed-table-cell-editor"></div>
    <input id="ed-table-image-file" type="file" accept="image/*" hidden>
    <div id="ed-table-error" class="form-message" role="alert"></div><div class="form-actions"><button type="button" id="ed-table-cancel">取消</button><button type="button" class="primary" id="ed-table-apply">应用</button></div>`;
  document.body.append(dialog); const $ = (id) => document.getElementById(id), keyOf = (cell) => `${cell.row}:${cell.col}`;
  const activeCell = () => (keys.size === 1 ? table?.cells.find((c) => keys.has(keyOf(c))) || null : null);
  function drawBorders() {
    $('ed-table-borders').innerHTML = renderTableBordersPanelHtml(table, { unit: 'mm', attrPrefix: 'dlg-table', includeLocks: true, compact: true });
    const sizeLocked = Boolean(table.lock_table_size || table.lock_cell_size), bothLocked = Boolean(table.lock_table_size && table.lock_cell_size);
    $('ed-table-width').disabled = sizeLocked; $('ed-table-height').disabled = sizeLocked;
    $('ed-table-rows').disabled = bothLocked; $('ed-table-cols').disabled = bothLocked;
  }
  function drawGrid() {
    const curRow = getRow?.()?.row || {};
    $('ed-table-grid').innerHTML = `<table><tbody>${Array.from({ length: table.rows }, (_, row) => `<tr>${table.cells.filter((cell) => cell.row === row).map((cell) => `<td rowspan="${esc(cell.rowspan)}" colspan="${esc(cell.colspan)}"><button type="button" class="${keys.has(keyOf(cell)) ? 'selected' : ''}" data-table-cell="${esc(keyOf(cell))}">${renderCellGridPreviewHtml(cell, { barcodeTypes: state.barcodeTypes, row: curRow })}</button></td>`).join('')}</tr>`).join('')}</tbody></table>`;
  }
  function drawCellEditor() {
    const cell = activeCell();
    $('ed-table-kind').disabled = !cell; $('ed-table-kind').value = cell?.kind || 'text';
    $('ed-table-cell-editor').innerHTML = renderCellContentEditorHtml(cell, {
      barcodeTypes: state.barcodeTypes, dpi: state.document.dpi, adapter: getAdapter?.() || '',
      fields: getBindingFields?.() || [], row: getRow?.()?.row || {}, sequence: pendingSequence || state.sequence,
    });
  }
  function draw() { setFormError($('ed-table-error'), ''); drawGrid(); drawCellEditor(); }
  function run(fn) {
    try {
      const res = fn();
      if (res && typeof res.catch === 'function') res.catch((error) => { setFormError($('ed-table-error'), error); });
    } catch (error) { setFormError($('ed-table-error'), error); }
  }
  async function open() {
    const ids = new Set(selected(state).filter((o) => o.table_group).map((o) => o.table_group)), existing = ids.size === 1 ? (state.document.table_groups || []).find((t) => t.id === [...ids][0]) : null;
    if (existing) {
      const objects = state.document.objects.filter((o) => o.table_group === existing.id); if (objects.some((o) => o.locked)) throw new Error('请先解锁表格');
      table = syncTableFromDocument(state.document, existing);
      if (objects.some((o) => o.rotation % 360) && !await confirmBox({ title: '该表格包含旋转角度', message: '编辑后表格将重置为 0°（可撤销）', confirm: '继续' })) return;
    } else table = defaultTableSpec(state.document, { rows: 3, columns: 3, context: getMarginContext?.() || null });
    pendingSequence = null;
    $('ed-table-rows').value = table.rows; $('ed-table-cols').value = table.columns; $('ed-table-width').value = table.width_mm.toFixed(2); $('ed-table-height').value = table.height_mm.toFixed(2); $('ed-table-font').value = table.font_size_mm;
    keys = new Set(['0:0']); anchor = '0:0'; drawBorders(); draw(); dialog.showModal();
  }
  $('ed-table-borders').addEventListener('click', (event) => {
    const btn = event.target.closest('[data-dlg-table-preset]'); if (btn) run(() => { applyBorderPreset(table, btn.dataset.dlgTablePreset); drawBorders(); });
  });
  $('ed-table-borders').addEventListener('change', (event) => {
    const el = event.target.closest('[data-dlg-table-prop]'); if (!el) return;
    run(() => {
      const key = el.dataset.dlgTableProp;
      if (key === 'lock_table_size' || key === 'lock_cell_size') { table[key] = el.checked; drawBorders(); return; }
      const isNum = el.type === 'number', val = isNum ? Number(el.value) : el.value;
      if (isNum && (el.value === '' || !Number.isFinite(val) || val < 0.05 || val > 10)) throw new Error('表格线宽须为 0.05–10 mm');
      applyRegionalBorderEdit(table, key, val, { unit: 'mm', isNumber: isNum }); drawBorders();
    });
  });
  $('ed-table-grid').onclick = (event) => {
    const button = event.target.closest('[data-table-cell]'); if (!button) return; const key = button.dataset.tableCell, cell = table.cells.find((c) => keyOf(c) === key);
    if (event.shiftKey && anchor) { const from = table.cells.find((c) => keyOf(c) === anchor); if (from) { const top = Math.min(from.row, cell.row), left = Math.min(from.col, cell.col), bottom = Math.max(from.row + from.rowspan, cell.row + cell.rowspan), right = Math.max(from.col + from.colspan, cell.col + cell.colspan); keys = new Set(table.cells.filter((c) => c.row >= top && c.col >= left && c.row + c.rowspan <= bottom && c.col + c.colspan <= right).map(keyOf)); } }
    else if (event.ctrlKey || event.metaKey) { if (keys.has(key)) keys.delete(key); else keys.add(key); anchor = key; }
    else { keys = new Set([key]); anchor = key; } draw();
  };
  $('ed-table-kind').onchange = () => run(() => { const cell = activeCell(); if (!cell) return; try { setCellKind(cell, $('ed-table-kind').value, { barcodeTypes: state.barcodeTypes }); } catch (e) { $('ed-table-kind').value = cell.kind || 'text'; throw e; } draw(); });
  bindTableCellEditorControls({
    host: $('ed-table-cell-editor'), fileInput: $('ed-table-image-file'), getCell: activeCell,
    getBarcodeTypes: () => state.barcodeTypes, getDpi: () => state.document.dpi,
    getRow: () => getRow?.()?.row || {}, getSequence: () => pendingSequence || state.sequence,
    setPendingSequence: (seq) => { pendingSequence = seq; }, getDatasetFields: () => getDatasetFields?.() || [],
    loadImageFile, loadImageSource, cropDialog, draw, drawGrid, run, toast,
  });
  async function resize() {
    try {
      const rows = Number($('ed-table-rows').value), columns = Number($('ed-table-cols').value);
      if (!Number.isInteger(rows) || !Number.isInteger(columns) || rows < 1 || columns < 1 || rows > 20 || columns > 20 || rows * columns > 100) throw new Error('行列须为 1–20，总数不超 100');
      if (rows === table.rows && columns === table.columns) return;
      const nextDims = computeTableDimensionsForGridChange(table, rows, columns);
      if (table.cells.some((c) => c.rowspan > 1 || c.colspan > 1) && !await confirmBox({ title: '调整行列将拆分已合并单元格', confirm: '继续' })) { $('ed-table-rows').value = table.rows; $('ed-table-cols').value = table.columns; return; }
      table.width_mm = nextDims.width_mm; table.height_mm = nextDims.height_mm;
      $('ed-table-width').value = table.width_mm.toFixed(2); $('ed-table-height').value = table.height_mm.toFixed(2);
      table.cells = tableCells(rows, columns, table.cells); table.rows = rows; table.columns = columns; keys = new Set(['0:0']); anchor = '0:0'; draw();
    } catch (error) { $('ed-table-rows').value = table.rows; $('ed-table-cols').value = table.columns; setFormError($('ed-table-error'), error); }
  }
  $('ed-table-rows').onchange = resize; $('ed-table-cols').onchange = resize;
  $('ed-table-merge').onclick = () => run(() => { const cell = mergeCells(table, keys); keys = new Set([keyOf(cell)]); anchor = keyOf(cell); draw(); });
  $('ed-table-split').onclick = () => run(() => { splitTableCells(table, keys); keys.clear(); draw(); });
  $('ed-table-close').onclick = $('ed-table-cancel').onclick = () => dialog.close();
  $('ed-table-apply').onclick = () => run(() => {
    const sizeLocked = Boolean(table.lock_table_size || table.lock_cell_size);
    const checks = sizeLocked ? [['ed-table-font', 'font_size_mm', 0.5, 30]] : [['ed-table-width', 'width_mm', 1, 1000], ['ed-table-height', 'height_mm', 1, 1000], ['ed-table-font', 'font_size_mm', 0.5, 30]];
    for (const [id, key, min, max] of checks) {
      const el = $(id), val = Number(el.value);
      if (el.value === '' || el.validity.badInput || !Number.isFinite(val) || val < min || val > max) throw new Error('表格尺寸或字号无效');
      table[key] = val;
    }
    if (Number($('ed-table-rows').value) !== table.rows || Number($('ed-table-cols').value) !== table.columns) throw new Error('行列数无效');
    const existingObjects = state.document.objects.filter((o) => o.table_group === table.id);
    const wasUngrouped = existingObjects.length > 0 && existingObjects.every((o) => !o.group_id);
    const objects = generateTableObjects(state.document, table), rest = state.document.objects.filter((o) => o.table_group !== table.id);
    if (wasUngrouped) objects.forEach((o) => { delete o.group_id; });
    if (rest.length + objects.length > 200) throw new Error('超出 200 个对象上限，请减少单元格');
    change(state, (doc) => {
      doc.objects = [...rest, ...objects];
      doc.table_groups = [...(doc.table_groups || []).filter((t) => t.id !== table.id), clone(table)];
      if (pendingSequence) doc.sequence = clone(pendingSequence);
    });
    if (pendingSequence) {
      state.sequence = clone(pendingSequence);
      const countEl = $('ed-serial-count');
      if (!state.dataset && countEl && Number(countEl.value) <= 1) countEl.value = '5';
      pendingSequence = null;
    }
    state.selection = new Set(objects.map((o) => o.id)); dialog.close(); onChange(); toast('表格已更新', { tone: 'success', source: noticeSource('table-edit', table.id || 'layout') });
  });
  return { open };
}
export function tileGeometry(widthPx, heightPx, dpi, { width_mm, height_mm, overlap_mm = 0 }, headDpi = dpi) {
  const w = mmToPx(width_mm, dpi), h = mmToPx(height_mm, headDpi), overlapX = mmToPx(overlap_mm, dpi), overlapY = mmToPx(overlap_mm, headDpi);
  if (![w, h, overlapX, overlapY].every(Number.isFinite) || w < 1 || h < 1 || overlapX < 0 || overlapY < 0 || overlapX >= w || overlapY >= h) throw new Error('分片尺寸须为正，搭接须小于分片');
  if (w > 20_000 || h > 20_000) { console.debug('tile edge exceeds limit', { w, h }); throw new Error('分片尺寸过大'); }
  if (w * h > 16_000_000) { console.debug('tile pixels exceed limit', w * h); throw new Error('分片尺寸过大'); }
  const columns = Math.max(1, Math.ceil((widthPx - overlapX) / (w - overlapX))), rows = Math.max(1, Math.ceil((heightPx - overlapY) / (h - overlapY)));
  if (columns * rows > 100) throw new Error('分片超过 100 张，请增大尺寸');
  return Array.from({ length: rows * columns }, (_, index) => ({ x: index % columns * (w - overlapX), y: Math.floor(index / columns) * (h - overlapY), width: w, height: h, width_mm: w / dpi * 25.4, height_mm: h / headDpi * 25.4, columns, rows }));
}
