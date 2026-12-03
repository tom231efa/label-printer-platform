// Brother next-generation QL2 (`brother_ql2`) print settings helpers:
// per-model exact geometry (720-pin and 1280-pin), option adaptation/validation, and UI controls.
import { esc } from './editor-model.js';
import { info, tip } from './ui.js';

const encoder = new TextEncoder();

export function utf8ByteLength(text) {
  return encoder.encode(String(text || '')).length;
}

export function activeQl2Media(capabilities, settings) {
  const values = capabilities?.fields?.media_code?.values;
  if (!Array.isArray(values) || !values.length) return null;
  const loadedCode = capabilities?.loaded_media?.matched_code;
  if (capabilities?.fields?.media_code?.locked && loadedCode) {
    return values.find((item) => item.code === loadedCode) || null;
  }
  const chosen = settings?.media_code || capabilities?.default_settings?.media_code || loadedCode;
  return values.find((item) => item.code === chosen) || values[0] || null;
}

const normalizeMediaShape = (shape, fallback) => {
  if (typeof shape !== 'string' || !shape.trim()) return fallback;
  const s = shape.trim().toLowerCase();
  return s === 'rectangle' ? 'rectangular' : s;
};
const cloneLabelShape = (shape) => (shape && typeof shape === 'object' ? structuredClone(shape) : null);

/** Returns backend-provided continuous feed margin range `{ min, max }` in mm for QL / QL2. */
export function qlContinuousMarginRangeMm(capabilities) {
  const field = capabilities?.fields?.margin_mm || {};
  if (Number.isFinite(field.continuous_min) && Number.isFinite(field.continuous_max) && field.continuous_max > field.continuous_min) {
    return { min: field.continuous_min, max: field.continuous_max };
  }
  if (field.supported && Number.isFinite(field.min) && Number.isFinite(field.max) && field.max > field.min) {
    return { min: field.min, max: field.max };
  }
  return null;
}

/** Resolves backend-provided per-media fixed die-cut margin `{ dots, mm }` at `feedDpi`. */
export function qlDieCutFixedMargin(capabilities, media, feedDpi = 300) {
  if (media?.kind !== 'die_cut') return null;
  const dpi = Number.isFinite(feedDpi) && feedDpi > 0 ? feedDpi : 300;
  const scale = dpi / 300;
  if (Number.isFinite(media.fixed_margin_dots_300) && media.fixed_margin_dots_300 >= 0) {
    const dots = Math.round(media.fixed_margin_dots_300 * scale);
    const mm = Number.isFinite(media.fixed_margin_mm) ? media.fixed_margin_mm : dots * 25.4 / dpi;
    return { dots, mm };
  }
  if (Number.isFinite(media.fixed_margin_mm) && media.fixed_margin_mm >= 0) {
    return { dots: Math.round(media.fixed_margin_mm * dpi / 25.4), mm: media.fixed_margin_mm };
  }
  const field = capabilities?.fields?.margin_mm;
  const defaultCode = capabilities?.default_settings?.media_code;
  if (media.code === defaultCode && Number.isFinite(field?.fixed) && field.fixed >= 0) {
    return { dots: Math.round(field.fixed * dpi / 25.4), mm: field.fixed };
  }
  return { dots: 0, mm: 0 };
}

export function qlDieCutFixedMarginMm(capabilities, media) {
  return qlDieCutFixedMargin(capabilities, media, 300)?.mm ?? null;
}

export function adaptQlMargin(next, capabilities, media, set) {
  if (next.margin_mm == null) return;
  if (media?.kind === 'die_cut') {
    const fixed = qlDieCutFixedMarginMm(capabilities, media);
    if ((fixed === 0 && next.margin_mm !== 0) || Math.abs(next.margin_mm - fixed) > 1e-3) set('margin_mm', null);
    return;
  }
  const range = qlContinuousMarginRangeMm(capabilities);
  if (!range || next.margin_mm < range.min - 1e-6 || next.margin_mm > range.max + 1e-6) {
    set('margin_mm', null);
  }
}

export function coordinateQlMargin(next, capabilities, media, set) {
  if (next.margin_mm === null) return;
  if (media?.kind === 'die_cut') {
    set('margin_mm', null);
    return;
  }
  const range = qlContinuousMarginRangeMm(capabilities);
  if (!range || next.margin_mm < range.min - 1e-6 || next.margin_mm > range.max + 1e-6) {
    set('margin_mm', null);
  }
}

export function validateQlMargin(settings, capabilities, media, errors) {
  if (settings.margin_mm === null) return;
  if (media?.kind === 'die_cut') {
    const fixed = qlDieCutFixedMarginMm(capabilities, media);
    if (fixed > 0) {
      if (Math.abs(settings.margin_mm) > 1e-3 && Math.abs(settings.margin_mm - fixed) >= 0.1) {
        errors.push(`该标签边距固定为 ${fixed.toFixed(1)} mm`);
      }
    } else if (Math.abs(settings.margin_mm) > 1e-3) {
      errors.push('模切标签边距固定为 0');
    }
    return;
  }
  const range = qlContinuousMarginRangeMm(capabilities);
  if (!range) {
    const reason = capabilities?.fields?.margin_mm?.reason;
    errors.push(`设备边距不支持${reason ? `：${reason}` : ''}`);
    return;
  }
  if (settings.margin_mm < range.min - 1e-6 || settings.margin_mm > range.max + 1e-6) {
    errors.push('设备边距超出范围');
  }
}

export function renderQlMarginControl({ capabilities, settings, media, formatMargin }) {
  if (!media || media.kind === 'die_cut') return '';
  const range = qlContinuousMarginRangeMm(capabilities);
  if (!range) return '';
  const fmt = typeof formatMargin === 'function'
    ? formatMargin
    : (v) => (v == null ? '' : String(Number(Number(v).toFixed(2))));
  const minStr = fmt(range.min, range);
  const maxStr = fmt(range.max, range);
  const valStr = settings?.margin_mm === null || settings?.margin_mm === undefined
    ? ''
    : fmt(settings.margin_mm, range);
  return `<label>设备边距 mm<input data-print-setting="margin_mm" type="number" min="${esc(minStr)}" max="${esc(maxStr)}" step="any" value="${esc(valStr)}" placeholder="默认"></label>`;
}

/** Derives exact QL2 pixel geometry from per-model `ql2_hardware` and `media_code` catalog entries. */
export function ql2EffectiveProfile(baseProfile, capabilities, settings) {
  if (capabilities?.adapter !== 'brother_ql2') return baseProfile;
  if (baseProfile.dynamic_geometry && !settings?.media_code && !capabilities?.default_settings?.media_code) {
    return baseProfile;
  }
  const media = activeQl2Media(capabilities, settings);
  if (!media) return baseProfile;
  const isHighRes = baseProfile.id === 'high_resolution' || baseProfile.feed_dpi === 600;
  const hw = capabilities.ql2_hardware || {};
  const headDpi = baseProfile.head_dpi || hw.head_dpi || 300;
  const feedDpi = isHighRes ? 600 : (baseProfile.feed_dpi || 300);
  const printablePts = media.printable_pins;
  const crossMinMm = Number.isFinite(media.width_offset_dots)
    ? media.width_offset_dots * 25.4 / headDpi
    : Math.max(0, (media.width_mm - printablePts * 25.4 / headDpi) / 2);
  const labelShape = Object.hasOwn(media, 'label_shape')
    ? cloneLabelShape(media.label_shape)
    : (media.code === baseProfile.media_code ? cloneLabelShape(baseProfile.label_shape) : null);

  if (media.kind === 'die_cut' && Number.isSafeInteger(media.printable_length_dots_300)) {
    const lengthDots = isHighRes ? media.printable_length_dots_300 * 2 : media.printable_length_dots_300;
    const fixed = qlDieCutFixedMargin(capabilities, media, feedDpi);
    return {
      ...baseProfile,
      feed_dpi: feedDpi,
      head_dpi: headDpi,
      printable_height_points: printablePts,
      min_length_dots: lengthDots,
      max_length_dots: lengthDots,
      total_max_length_dots: lengthDots,
      margin_dots: fixed.dots,
      min_margin_dots: fixed.dots,
      max_margin_dots: fixed.dots,
      actual_margin_mm: fixed.mm,
      tape_width_mm: media.width_mm,
      label_width_mm: media.width_mm,
      label_length_mm: media.length_mm ?? null,
      cross_min_margin_mm: crossMinMm,
      media_code: media.code,
      media_shape: normalizeMediaShape(media.shape, 'rectangular'),
      length_offset_mm: (media.length_offset_dots || 0) * 25.4 / headDpi,
      center_hole_no_print_mm: null,
      dynamic_geometry: false,
      label_shape: labelShape,
    };
  }

  const is4Inch = hw.head_pins === 1280 || (baseProfile.total_max_length_dots || 0) > 24000;
  const feed = isHighRes && hw.high_res_feed ? hw.high_res_feed : hw.standard_feed;
  const contRange = qlContinuousMarginRangeMm(capabilities);
  const scale = isHighRes ? 2 : 1;
  const baseMinM = feed?.margin_dots?.[0] ?? (contRange ? Math.round(contRange.min * feedDpi / 25.4) : (isHighRes ? 70 : 35));
  const minM = Math.max(baseMinM, (media.length_offset_dots || 0) * scale);
  const maxM = feed?.margin_dots?.[1] ?? (contRange ? Math.round(contRange.max * feedDpi / 25.4) : (isHighRes ? 3000 : 1500));
  const minTot = feed?.total_length_dots?.[0] ?? (isHighRes ? 300 : is4Inch ? 300 : 150);
  const maxTot = feed?.total_length_dots?.[1] ?? (isHighRes ? 23622 : is4Inch ? 35433 : 11811);
  const reqDots = Number.isFinite(settings?.margin_mm)
    ? Math.round(settings.margin_mm * feedDpi / 25.4)
    : minM;
  const marginDots = Math.max(minM, Math.min(maxM, reqDots));
  const minLen = Math.max(1, minTot - 2 * marginDots);
  const maxLen = Math.min(20000, Math.max(minLen, maxTot - 2 * marginDots));
  return {
    ...baseProfile,
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    printable_height_points: printablePts,
    min_length_dots: minLen,
    max_length_dots: maxLen,
    total_max_length_dots: maxTot,
    margin_dots: marginDots,
    min_margin_dots: minM,
    max_margin_dots: maxM,
    actual_margin_mm: marginDots * 25.4 / feedDpi,
    tape_width_mm: media.width_mm,
    label_width_mm: media.width_mm,
    label_length_mm: null,
    cross_min_margin_mm: crossMinMm,
    media_code: media.code,
    media_shape: 'continuous',
    length_offset_mm: null,
    center_hole_no_print_mm: null,
    dynamic_geometry: false,
    label_shape: labelShape,
  };
}

export function adaptQl2Settings(next, capabilities, set) {
  const fields = capabilities?.fields || {}, defaults = capabilities?.default_settings || {};
  const allowedCodes = (fields.media_code?.values || []).map((item) => item.code);
  if (fields.media_code?.locked && defaults.media_code) set('media_code', defaults.media_code);
  else if (!next.media_code || (allowedCodes.length && !allowedCodes.includes(next.media_code))) {
    if (defaults.media_code) set('media_code', defaults.media_code);
  }
  if (!fields.cut_mode?.supported) {
    set('cut_mode', 'none');
    set('cut_every_n', null);
    delete next.cut_at_end;
  } else if (next.cut_mode === 'after_job') {
    set('cut_at_end', true);
  } else if (next.cut_mode === 'none') {
    set('cut_at_end', false);
  } else if (typeof next.cut_at_end !== 'boolean') {
    set('cut_at_end', true);
  }
  if (next.two_color === true && next.mode !== 'standard' && next.mode !== 'default') {
    set('mode', 'standard');
  }
  if (Object.hasOwn(next, 'custom_record')) {
    const maxBytes = fields.custom_record?.max_bytes ?? 64;
    if (!fields.custom_record?.supported || typeof next.custom_record !== 'string' || !next.custom_record || utf8ByteLength(next.custom_record) > maxBytes) {
      delete next.custom_record;
    }
  }
  adaptQlMargin(next, capabilities, activeQl2Media(capabilities, next), set);
}

export function coordinateQl2Settings(next, capabilities, changed, { set }) {
  const fields = capabilities?.fields || {};
  if (changed === 'media_code') {
    const media = activeQl2Media(capabilities, next);
    coordinateQlMargin(next, capabilities, media, set);
    if (!media?.two_color_capable) { delete next.two_color; delete next.bicolor_dither; }
  }
  if (changed === 'cut_mode') {
    if (!fields.cut_at_end?.supported) delete next.cut_at_end;
    else if (next.cut_mode === 'after_job') set('cut_at_end', true);
    else if (next.cut_mode === 'none') set('cut_at_end', false);
  }
}

export function validateQl2Settings(settings, capabilities, errors) {
  const fields = capabilities?.fields || {};
  const values = fields.media_code?.values || [];
  if (settings.media_code && values.length && !values.some((item) => item.code === settings.media_code)) {
    errors.push('当前设备不支持所选标签规格');
  }
  validateQlMargin(settings, capabilities, activeQl2Media(capabilities, settings), errors);
  if (fields.cut_mode?.supported === false && settings.cut_mode !== 'none') {
    errors.push('该机型不支持自动切刀');
  }
  if (fields.cut_at_end?.supported === false && settings.cut_at_end === true) {
    errors.push('该机型不支持自动切刀');
  }
  if (Object.hasOwn(settings, 'custom_record')) {
    const maxBytes = fields.custom_record?.max_bytes ?? 64;
    if (!fields.custom_record?.supported) errors.push('该机型不支持自定义记录');
    else if (typeof settings.custom_record !== 'string' || /\p{Cc}/u.test(settings.custom_record) || utf8ByteLength(settings.custom_record) > maxBytes) {
      errors.push('自定义记录过长或含无效字符');
    }
  }
}

export function renderQl2MediaControl({ capabilities, settings, id }) {
  const field = capabilities?.fields?.media_code;
  if (!field?.supported || !Array.isArray(field.values) || !field.values.length) return '';
  const locked = Boolean(field.locked), current = activeQl2Media(capabilities, settings)?.code || '';
  const cont = field.values.filter((m) => m.kind === 'continuous');
  const die = field.values.filter((m) => m.kind === 'die_cut');
  const opt = (m) => `<option value="${esc(m.code)}" ${m.code === current ? 'selected' : ''}>${esc(m.name)}</option>`;
  const groups = [
    cont.length ? `<optgroup label="连续卷">${cont.map(opt).join('')}</optgroup>` : '',
    die.length ? `<optgroup label="模切标签">${die.map(opt).join('')}</optgroup>` : '',
  ].join('');
  return `<div class="supply-select-field"><label for="${id('ql2-media')}">标签规格 ${locked ? info('换卷后重新同步') : ''}<select id="${id('ql2-media')}" data-print-setting="media_code" ${locked ? 'disabled' : ''}>${groups}</select></label></div>`;
}

export function renderQl2CustomRecordControl({ capabilities, settings }) {
  const field = capabilities?.fields?.custom_record;
  if (!field?.supported) return '';
  const maxBytes = field.max_bytes ?? 64;
  return `<label${tip('随任务写入记录')}>自定义记录<input data-print-setting="custom_record" type="text" maxlength="${esc(maxBytes)}" placeholder="可选" value="${esc(settings.custom_record ?? '')}"></label>`;
}
