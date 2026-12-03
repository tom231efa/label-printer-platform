import { formatLabelLengthWithUnit } from './editor-page.js';
import { validateEpsonPrePrintCut } from './epson-precut-ui.js';
import { cutUiFromSettings } from './print-coordination.js';
import {
  EXTRA_FIELD_LABELS, displayBrotherValue, effectiveBrotherProfile,
  isBrotherExtraAdapter, summarizeBrotherSettings, validateBrotherSettings,
} from './print-settings-brother.js';
import { normalizePrintSettings } from './print-configuration.js';

export const FIELD_LABELS = { ...EXTRA_FIELD_LABELS, mode: '速度与品质', density: '打印浓度', cut_mode: '切割方式', cut_every_n: '切刀间隔', half_cut: '半切', half_cut_continuous: '连续半切', half_cut_error_detection: '半切异常（全切检测）', drop_stop: '智能感应裁切', chain_print: '链式打印', special_tape_no_cut: '特殊色带（不剪切）', margin_mm: '设备边距', mirror: '镜像打印', reverse_order: '逆序打印', collate: '整套重复', expected_media_type: '耗材' };
// Official Epson Label Editor 2.11 margin term, strictly scoped to Epson margin_mm.
const EPSON_FIELD_LABELS = Object.freeze({ margin_mm: '余白' });
function adapterFieldLabel(key, adapter) {
  if (adapter === 'epson_labelworks' && Object.hasOwn(EPSON_FIELD_LABELS, key)) {
    return EPSON_FIELD_LABELS[key];
  }
  return FIELD_LABELS[key] || key;
}
export const CUT_LABELS = { each_label: '全切', after_job: '结束后切断', every_n: '间隔', none: '不切割' };
export const MODE_LABELS = { default: '自动', standard: '标准', high_resolution: '高分辨率', fast: '高速', medium: '中速', slow: '低速', high_quality: '高品质', vivid: '鲜艳' };

export const FLAG_TIPS = {
  half_cut_error_detection: '半切异常时自动停止',
  drop_stop: '裁切后暂停，取下后继续',
  pre_print_cut: '裁掉带头空白',
  mirror: '左右翻转输出',
  reverse_order: '从末张起逆序输出',
  collate: '整套顺序打印（A,B,A,B）',
};

export function printSettingConflicts(settings, capabilities) {
  const errors = [];
  const actual = capabilities?.loaded_media?.media_type;
  const expected = settings.expected_media_type;
  if (Number.isInteger(actual) && Number.isInteger(expected) && actual !== expected) {
    errors.push('所选耗材与装载不符，请改自动');
  }
  if (capabilities?.adapter === 'brother_raster') {
    const material = actual ?? expected;
    const mode = settings.mode === 'default' ? capabilities.default_settings?.mode : settings.mode;
    if ([4, 21].includes(material) && (mode !== 'standard' || settings.cut_mode !== 'none' || settings.half_cut || settings.chain_print)) {
      errors.push('布带和缎带需标准模式且不切割');
    }
    if (material === 17 && (mode !== 'standard' || settings.cut_mode !== 'none' || settings.half_cut || settings.chain_print)) {
      errors.push('热缩管需标准模式且不切割');
    }
    if (material === 23 && (mode !== 'standard' || settings.cut_mode !== 'none' || settings.half_cut || settings.chain_print)) {
      errors.push('热缩管 3:1 需标准模式且不切割');
    }
    if (material === 19 && (mode !== 'standard' || settings.cut_mode !== 'each_label' || settings.cut_every_n !== null || settings.half_cut || settings.chain_print || settings.special_tape_no_cut || settings.mirror)) {
      errors.push('FLe 模切旗帜请关闭镜像');
    }
    if (material === 3 && settings.half_cut) errors.push('非覆膜带不支持半切，请关闭半切');
    if (material === 20 && settings.half_cut) errors.push('柔性标识带不支持半切，请关闭半切');
    const hgOnly = Boolean(capabilities.fields?.expected_media_type?.values?.some((item) => item.value === 9));
    const loaded = capabilities.loaded_media;
    if (hgOnly && ['fast', 'high_resolution'].includes(mode) && material !== undefined && material !== null && material !== 9) {
      errors.push('该模式仅限 HG 标签带');
    } else if (!hgOnly && loaded?.source === 'brother_status' && ['fast','high_resolution','high_quality'].includes(mode)) {
      if (actual !== 1 || loaded.text_color_code !== 8 || [0x90,0x91].includes(loaded.tape_color_code)) errors.push('该模式仅限黑字覆膜带');
      const needsAc = loaded.battery_status !== null && [0, 1, 2, 3, 255].includes(loaded.battery_level_code);
      if (mode !== 'high_quality' && needsAc) errors.push('高速或高分辨率需接通交流电源');
    }
    if (settings.special_tape_no_cut && (settings.cut_mode !== 'none' || settings.half_cut || settings.chain_print)) errors.push('特殊色带（不剪切）不能同时开启切割');
    if (settings.chain_print && settings.cut_mode === 'after_job') errors.push('链式打印与结束后切断冲突');
    if (settings.cut_mode === 'none' && !settings.chain_print && settings.half_cut) errors.push('不切割且未开链式时不支持半切');
  }
  if (capabilities?.adapter === 'epson_labelworks') {
    if (settings.half_cut_continuous && !settings.half_cut) errors.push('连续半切需先开启半切');
    if (settings.half_cut && ['every_n', 'none'].includes(settings.cut_mode)) errors.push('半切需配合全切或结束后切断');
    if (settings.drop_stop && (settings.cut_mode !== 'each_label' || settings.half_cut)) errors.push('智能感应裁切仅支持全切且不半切');
    if ((capabilities.material_constraints?.manual_cut_only || [146, 150].includes(expected) || [146, 150].includes(actual))
        && (settings.cut_mode !== 'none' || settings.half_cut || settings.half_cut_continuous)) {
      errors.push('缎带或烫印带请选择不切割');
    }
    if (capabilities.material_constraints?.native_material_supported === false) errors.push('该耗材或带宽不支持，请更换');
  }
  if (isBrotherExtraAdapter(capabilities?.adapter)) validateBrotherSettings(settings, capabilities, errors);
  return errors;
}

export function printProfile(capabilities, settings) {
  if (!capabilities?.native || !Array.isArray(capabilities.modes)) throw new Error('尚未获取设备能力，请先同步');
  const value = normalizePrintSettings(settings), mode = value.mode === 'default' ? capabilities.default_settings?.mode : value.mode;
  const profile = capabilities.modes.find((item) => item.id === mode);
  if (!profile || ![profile.feed_dpi, profile.head_dpi, profile.printable_height_points, profile.min_length_dots, profile.max_length_dots].every((n) => Number.isSafeInteger(n) && n > 0) || profile.min_length_dots > profile.max_length_dots) throw new Error('打印模式参数缺失，请重新同步');
  const base = { ...profile, adapter: capabilities.adapter, model: capabilities.model };
  return effectiveBrotherProfile(base, capabilities, value);
}

export function recommendationDifferences(settings, capabilities) {
  const recommendations = capabilities?.recommendations?.settings || {}, defaults = capabilities?.default_settings || {};
  return Object.entries(recommendations).filter(([key, recommended]) => {
    let value = settings[key];
    if (key === 'mode' && value === 'default') value = defaults.mode;
    if (value === null && key === 'density') value = capabilities?.adapter === 'epson_labelworks' ? 0 : defaults[key];
    if (value === null && key === 'margin_mm') value = defaults[key];
    return value !== recommended;
  }).map(([key, recommended]) => ({
    key,
    label: adapterFieldLabel(key, capabilities?.adapter),
    recommended,
    current: settings[key],
  }));
}

export function validatePrintSettings(input, capabilities, { requireAcknowledgement = true } = {}) {
  const settings = normalizePrintSettings(input); printProfile(capabilities, settings);
  const errors = printSettingConflicts(settings, capabilities), fields = capabilities.fields || {}, defaults = capabilities.default_settings || {};
  const mode = settings.mode === 'default' ? defaults.mode : settings.mode;
  const fbplNonCutter = capabilities.adapter === 'brother_fbpl' && !['full_cutter', 'partial_cutter'].includes(settings.post_print);
  if (fields.mode?.values?.length && !fields.mode.values.includes(mode)) errors.push('当前设备不支持所选速度与品质');
  if (!fbplNonCutter && !fields.cut_mode?.values?.includes(settings.cut_mode)) errors.push('当前耗材不支持所选切割方式');
  if (settings.expected_media_type !== null && !fields.expected_media_type?.values?.some((item) => item.value === settings.expected_media_type)) errors.push('当前设备不支持所选耗材');
  for (const key of ['density', 'margin_mm', 'cut_every_n']) {
    const value = settings[key], field = fields[key];
    if (value === null || (key === 'cut_every_n' && settings.cut_mode !== 'every_n') || (key === 'margin_mm' && ['brother_ql', 'brother_ql2', 'brother_tdrj'].includes(capabilities.adapter))) continue;
    if (!field?.supported) {
      if (Number.isFinite(field?.fixed) && Math.abs(value - field.fixed) <= 1e-3) continue;
      const label = adapterFieldLabel(key, capabilities.adapter);
      errors.push(`${label}不支持${field?.reason ? `：${field.reason}` : ''}`);
      continue;
    }
    if (!Number.isFinite(field.min) || !Number.isFinite(field.max) || value < field.min || value > field.max) errors.push(`${FIELD_LABELS[key]}超出范围`);
    else if (Number.isFinite(field.step) && field.step > 0) { const steps = (value - field.min) / field.step; if (Math.abs(steps - Math.round(steps)) > 1e-6) errors.push(`${FIELD_LABELS[key]}须按 ${field.step} 递增`); }
  }
  for (const key of ['half_cut', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop', 'chain_print', 'special_tape_no_cut', 'mirror', 'reverse_order', 'collate']) if (settings[key] && !fields[key]?.supported) errors.push(`${FIELD_LABELS[key]}不支持${fields[key]?.reason ? `：${fields[key].reason}` : ''}`);
  const prePrintCutError = validateEpsonPrePrintCut(settings, capabilities);
  if (prePrintCutError) errors.push(prePrintCutError);
  let dieCutUnsupported = false, dieCutOutOfRange = false;
  for (const key of ['die_cut_width_offset', 'die_cut_length_offset']) {
    const value = settings[key], field = fields[key];
    if (value === undefined || value === null) continue;
    if (capabilities.adapter !== 'epson_labelworks' || !field?.supported) {
      if (value !== 0) dieCutUnsupported = true;
      continue;
    }
    const min = Number.isFinite(field.min) ? field.min : -5, max = Number.isFinite(field.max) ? field.max : 5;
    const step = Number.isFinite(field.step) && field.step > 0 ? field.step : 1;
    if (!Number.isSafeInteger(value) || value < min || value > max || (step > 1 && Math.abs((value - min) / step - Math.round((value - min) / step)) > 1e-6)) {
      dieCutOutOfRange = true;
    }
  }
  if (dieCutUnsupported) errors.push('当前耗材不支持模切标签对齐');
  if (dieCutOutOfRange) errors.push('模切标签对齐超出范围');
  const differences = recommendationDifferences(settings, capabilities);
  if (differences.length && capabilities.recommendations?.requires_ack_if_overridden && requireAcknowledgement && !settings.acknowledge_media_recommendations) errors.push('设置与耗材要求不同，请确认');
  if (errors.length) throw new Error(errors.join(' '));
  return settings;
}

/** Concise single job-level cut status label using the unified UI terms (全切 / 间隔 / 半切 / 不切割). */
export function jobCutStatus(settings) {
  if (!settings) return '';
  if (settings.drop_stop) return '智能感应裁切';
  const ui = cutUiFromSettings(settings);
  if (ui.style === 'full') {
    const base = settings.half_cut ? '全切 · 半切' : '全切';
    return ui.endCut ? base : `${base} · 结束后不切断`;
  }
  if (ui.style === 'interval') {
    const base = settings.cut_every_n ? `间隔（每 ${settings.cut_every_n} 张）` : '间隔';
    const withHalf = settings.half_cut ? `${base} · 半切` : base;
    return ui.endCut ? withHalf : `${withHalf} · 结束后不切断`;
  }
  if (ui.style === 'half') {
    return ui.endCut ? '半切' : '半切 · 结束后不切断';
  }
  return ui.endCut ? '不切割 · 结束后切断' : '不切割';
}

export function printSettingsSummary(settings, capabilities) {
  const value = normalizePrintSettings(settings);
  const extraSummary = summarizeBrotherSettings(value, capabilities);
  if (extraSummary) return extraSummary;
  const mode = value.mode === 'default' ? capabilities?.default_settings?.mode : value.mode;
  const label = capabilities?.modes?.find((item) => item.id === mode)?.label || MODE_LABELS[mode] || mode;
  const parts = [label, jobCutStatus(value)];
  if (value.media_code) parts.push(displayBrotherValue(value.media_code, 'media_code', capabilities) || value.media_code);
  if (value.density !== null) parts.push(`浓度 ${value.density}`);
  if ((Number.isSafeInteger(value.die_cut_width_offset) && value.die_cut_width_offset !== 0)
    || (Number.isSafeInteger(value.die_cut_length_offset) && value.die_cut_length_offset !== 0)) {
    const fmt = (n) => (n > 0 ? `+${n}` : String(n));
    parts.push(`模切对齐 ${fmt(value.die_cut_width_offset ?? 0)}/${fmt(value.die_cut_length_offset ?? 0)}`);
  }
  if (value.custom_record) parts.push(`记录 ${value.custom_record}`);
  const showMargin = value.margin_mm !== null && (
    !capabilities?.fields?.margin_mm
    || capabilities.fields.margin_mm.supported !== false
    || Number.isFinite(capabilities.fields.margin_mm.fixed)
  );
  if (showMargin) parts.push(`设备边距 ${formatLabelLengthWithUnit(value.margin_mm)}`);
  if (value.expected_media_type !== null) parts.push(capabilities?.fields?.expected_media_type?.values?.find((item) => item.value === value.expected_media_type)?.label || `耗材代码 ${value.expected_media_type}`);
  if (value.pre_print_cut === false) parts.push('打印前不裁切');
  for (const key of ['half_cut_error_detection', 'mirror', 'reverse_order']) if (value[key]) parts.push(FIELD_LABELS[key]);
  parts.push(value.collate ? '整套重复' : '逐张重复');
  return parts.join(' · ');
}
