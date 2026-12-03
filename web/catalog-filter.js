// Pure helpers for printer/model/supply table search & filtering, compact width formatting,
// readable device formats, and shared printer issue summaries. Touches no DOM.
import { isAgentSupportedModel } from './agent-helpers.js';
import { isNative, printerDeviceIssues } from './app-common.js';

const FAMILY_LABELS = Object.freeze({
  Premium: '高级标签带',
  'Flexible ID': '柔性标识带',
  Stencil: '模板带',
});

const NOT_A_COLOUR_RE = /^(其他|不兼容|模板带|清洁带)/;

const IPP_FORMAT_LABELS = Object.freeze({
  'application/pdf': 'PDF',
  'image/png': 'PNG',
  'image/jpeg': 'JPEG',
  'image/pwg-raster': '打印图像',
  'image/urf': '打印图像',
  'application/octet-stream': '打印文件',
});

function tokensOf(query) {
  return String(query || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
}

/** Filters the manual-add printer kind map by space-separated keywords. */
export function filterPrinterKinds(kinds, query) {
  const tokens = tokensOf(query);
  if (!tokens.length) return kinds;
  const matched = Object.entries(kinds || {}).filter(([key, item]) => {
    const text = [key, item?.label, item?.manufacturer, item?.model, item?.short, item?.adapter]
      .map((v) => String(v || '').toLowerCase())
      .join('\n');
    return tokens.every((tok) => text.includes(tok));
  });
  return Object.fromEntries(matched);
}

/** Normalized support status bucket for the model table. */
export function modelStatusInfo(m) {
  if (!m?.native) return { code: 'unsupported', text: '暂不支持', tone: 'off', note: m?.note || '' };
  if (m.requires_local_agent) {
    return isAgentSupportedModel(m)
      ? { code: 'local_agent', text: '代理', tone: 'good', note: '经代理接入' }
      : { code: 'unsupported', text: '暂不支持', tone: 'off', note: m.note || '暂不支持接入' };
  }
  return { code: 'supported', text: '支持', tone: 'good', note: '' };
}

/** Compact width summary for the model table, avoiding multi-line parenthetical text walls. */
export function formatModelWidths(m, tapeWidthTextFn) {
  if (!m?.native) return { text: '—', note: '', tip: '' };
  if (m.size_bounds) return { text: `自由尺寸（最宽 ${m.size_bounds.max_width_mm} mm）`, note: '', tip: '' };
  if (m.tdrj_hardware) {
    return {
      text: `最宽 ${m.tdrj_hardware.max_width_mm} mm`,
      note: m.tdrj_hardware.linerless ? '无底纸' : '标准 / 自定义',
      tip: '',
    };
  }
  const widths = Array.isArray(m.widths) ? m.widths : [];
  if (!widths.length) return { text: '—', note: '', tip: '' };
  const labels = Array.isArray(m.width_labels) ? m.width_labels : [];
  const plain = [];
  const specialFull = [];
  const specialTags = [];
  widths.forEach((w, idx) => {
    const customLabel = typeof labels[idx] === 'string' && labels[idx] ? labels[idx] : '';
    if (customLabel) {
      specialFull.push(customLabel);
      const match = customLabel.match(/（([^）]+)）/);
      if (match) {
        for (const tag of match[1].split('/').map((s) => s.trim()).filter(Boolean)) {
          if (!specialTags.includes(tag)) specialTags.push(tag);
        }
      }
    } else {
      plain.push(tapeWidthTextFn(m, w));
    }
  });
  const baseText = plain.length ? `${plain.join(' / ')} mm` : `${widths.map((w) => tapeWidthTextFn(m, w)).join(' / ')} mm`;
  let note = '';
  if (specialTags.length) note = `另含 ${specialTags.join('、')}`;
  else if (m.media_model === 'ql_dk' || m.media_model === 'dk_roll' || m.media_model === 'ql2_roll') note = '含模切';
  else if (m.media_model === 'cz_roll') note = '彩色连续卷';
  const fullTip = specialFull.length ? `特殊规格：${specialFull.join(' / ')} mm` : '';
  return { text: baseText, note, tip: fullTip };
}

/** Filters models in the Model Table dialog by manufacturer, support status, and search keywords. */
export function filterModelTable(list, { query = '', maker = '', status = '' } = {}, tapeWidthTextFn = null) {
  const tokens = tokensOf(query);
  return (Array.isArray(list) ? list : []).filter((m) => {
    if (maker && m.manufacturer !== maker) return false;
    const info = modelStatusInfo(m);
    if (status && info.code !== status) return false;
    if (!tokens.length) return true;
    const widthInfo = tapeWidthTextFn ? formatModelWidths(m, tapeWidthTextFn) : { text: '', note: '', tip: '' };
    const haystack = [m.manufacturer, m.model, m.series, m.family, info.text, widthInfo.text, widthInfo.note, widthInfo.tip]
      .map((v) => String(v || '').toLowerCase())
      .join('\n');
    return tokens.every((tok) => haystack.includes(tok));
  });
}

/** Cleans catalogue family headers (Premium -> 高级色带, Flexible ID -> 柔性标识带). */
export function cleanSupplyFamily(family) {
  const raw = String(family || '').trim();
  return Object.hasOwn(FAMILY_LABELS, raw) ? FAMILY_LABELS[raw] : raw;
}

/** Cleans opaque code suffixes like (D)/(F)/(S) and English qualifiers from supply colour names. */
export function cleanSupplyName(name) {
  return String(name || '')
    .replace(/（Premium）/g, '（高级）')
    .replace(/（Flexible ID）/g, '（柔性）')
    .replace(/[（(][DFS][）)]/g, '')
    .trim();
}

/** Formats a text-colour caption without appending "字" to non-colour entries such as 模板带 or 清洁带. */
export function formatTextColorCaption(name) {
  const cleaned = cleanSupplyName(name);
  if (!cleaned) return '';
  return NOT_A_COLOUR_RE.test(cleaned) ? cleaned : `${cleaned}字`;
}

/** Filters the supply catalogue manufacturers/combinations/colours/media for the Supply Table dialog. */
export function filterSupplyCatalogue(manufacturers, { query = '', maker = '', kind = '' } = {}, kindTextMap = {}) {
  const tokens = tokensOf(query);
  const matchesTokens = (...fields) => {
    if (!tokens.length) return true;
    const hay = fields.map((v) => String(v || '').toLowerCase()).join('\n');
    return tokens.every((tok) => hay.includes(tok));
  };
  const out = [];
  for (const m of Array.isArray(manufacturers) ? manufacturers : []) {
    if (maker && m.manufacturer !== maker) continue;
    const tapeByCode = new Map((m.tape_colors || []).map((c) => [c.code, c]));
    const textByCode = new Map((m.text_colors || []).map((c) => [c.code, c]));
    const combinations = (m.combinations || []).filter((c) => {
      if (kind && c.kind !== kind) return false;
      const tape = tapeByCode.get(c.tape);
      const text = textByCode.get(c.text);
      return matchesTokens(
        m.manufacturer,
        cleanSupplyFamily(c.family),
        c.family,
        kindTextMap[c.kind] || c.kind,
        cleanSupplyName(tape?.name),
        cleanSupplyName(text?.name),
      );
    });
    const showStandaloneColors = !m.combinations?.length && (!kind || kind === 'tape');
    const tapeColors = showStandaloneColors
      ? (m.tape_colors || []).filter((c) => matchesTokens(m.manufacturer, cleanSupplyName(c.name), '带色'))
      : [];
    const textColors = showStandaloneColors
      ? (m.text_colors || []).filter((c) => matchesTokens(m.manufacturer, formatTextColorCaption(c.name), '字色'))
      : [];
    const media = (m.media || []).filter((item) => {
      if (kind && item.kind !== kind) return false;
      return matchesTokens(
        m.manufacturer,
        item.name,
        kindTextMap[item.kind] || item.kind,
        ...(item.models || []),
      );
    });
    if (combinations.length || tapeColors.length || textColors.length || media.length) {
      out.push({ ...m, combinations, tape_colors_filtered: tapeColors, text_colors_filtered: textColors, media });
    }
  }
  return out;
}

/**
 * Formats supported document formats for the printer detail drawer.
 * Returns `null` for native label printers so internal `image/png` MIME details are hidden.
 */
export function formatDeviceFormats(printer) {
  if (!printer || isNative(printer)) return null;
  if (printer.adapter === 'raw_tcp') return '打印文件';
  const raw = Array.isArray(printer.capabilities?.document_formats) ? printer.capabilities.document_formats : [];
  const labels = [];
  for (const mime of raw) {
    const key = String(mime || '').toLowerCase();
    const mapped = IPP_FORMAT_LABELS[key] || '';
    if (mapped && !labels.includes(mapped)) labels.push(mapped);
  }
  return labels.length ? labels.join(' / ') : '未知';
}

/** Extracts unified row-level issues (last_error + device_state + raw warnings) for overview and devices list. */
export function printerIssuesList(printer) {
  if (!printer) return [];
  const issues = [];
  const deviceName = printer.name || '';
  const deviceState = printer.capabilities?.device_state?.label || '';
  if (printer.last_error) issues.push({ text: printer.last_error, severity: 'error', deviceName, deviceState });
  issues.push(...printerDeviceIssues(printer));
  if (printer.adapter === 'raw_tcp' && Array.isArray(printer.capabilities?.warnings)) {
    for (const warning of printer.capabilities.warnings) issues.push({ text: warning, severity: 'warn', deviceName, deviceState });
  }
  return issues;
}
