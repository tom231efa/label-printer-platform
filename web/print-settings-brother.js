// Brother QL (`brother_ql`), FBPL (`brother_fbpl`), and TD/RJ (`brother_tdrj`) print settings
// helpers: optional field normalization, conflict checks, profile derivation, summaries, and UI.
import { esc } from './editor-model.js';
import { info, switchRow, tip } from './ui.js';
import {
  adaptQl2Settings, adaptQlMargin, coordinateQl2Settings, coordinateQlMargin,
  ql2EffectiveProfile, qlContinuousMarginRangeMm, qlDieCutFixedMargin,
  renderQl2CustomRecordControl, renderQl2MediaControl, renderQlMarginControl,
  utf8ByteLength, validateQl2Settings, validateQlMargin,
} from './print-settings-ql2.js';

export { qlContinuousMarginRangeMm, renderQl2CustomRecordControl, renderQl2MediaControl, renderQlMarginControl };

export const BROTHER_EXTRA_ADAPTERS = Object.freeze(['brother_ql', 'brother_ql2', 'brother_fbpl', 'brother_tdrj']);
export const isBrotherExtraAdapter = (adapter) => BROTHER_EXTRA_ADAPTERS.includes(adapter);

export const OPTIONAL_SETTING_KEYS = Object.freeze([
  'media_code', 'cut_at_end', 'custom_record', 'label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm',
  'gap_offset_mm', 'speed_ips', 'rotate_180', 'thermal_mode', 'post_print', 'backfeed_after_cut',
  'fbpl_quality', 'rfid_media', 'peeler', 'wait_sec', 'media_block_base64',
  'die_cut_width_offset', 'die_cut_length_offset', 'pre_print_cut',
]);

const ADAPTER_ALLOWED_KEYS = {
  brother_ql: new Set(['media_code', 'cut_at_end']),
  brother_ql2: new Set(['media_code', 'cut_at_end', 'custom_record']),
  brother_fbpl: new Set([
    'label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm', 'gap_offset_mm', 'speed_ips',
    'rotate_180', 'thermal_mode', 'post_print', 'backfeed_after_cut', 'fbpl_quality', 'rfid_media',
  ]),
  brother_tdrj: new Set([
    'media_code', 'cut_at_end', 'label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm',
    'gap_offset_mm', 'rotate_180', 'peeler', 'wait_sec', 'media_block_base64',
  ]),
  epson_labelworks: new Set(['die_cut_width_offset', 'die_cut_length_offset', 'pre_print_cut']),
};

export const EXTRA_FIELD_LABELS = Object.freeze({
  media_code: '纸张规格', cut_at_end: '结束后切断', custom_record: '自定义记录', label_width_mm: '标签宽度', label_length_mm: '标签长度',
  media_sense: '纸张感测', gap_mm: '间隙 / 黑标高度', gap_offset_mm: '感测偏移', speed_ips: '打印速度',
  rotate_180: '旋转 180°', thermal_mode: '打印方式', post_print: '出纸处理', backfeed_after_cut: '切后回退',
  fbpl_quality: '打印品质', rfid_media: 'RFID 标签', peeler: '剥离器', wait_sec: '张间等待',
  media_block_base64: '官方纸张文件',
  die_cut_width_offset: '标签带宽度方向', die_cut_length_offset: '标签带长度方向', pre_print_cut: '打印前裁切',
});
export const MEDIA_SENSE_LABELS = Object.freeze({ continuous: '连续纸', gap: '模切 / 间隙', black_mark: '黑标纸' });
export const THERMAL_MODE_LABELS = Object.freeze({ direct_thermal: '热敏', thermal_transfer: '热转印' });
export const POST_PRINT_LABELS = Object.freeze({ tear_on: '撕纸开', tear_off: '撕纸关', peel: '剥离', full_cutter: '全切', partial_cutter: '半切' });
export const FBPL_QUALITY_LABELS = Object.freeze({ draft: '草稿', standard: '标准', optimum: '最佳' });
const FBPL_CUT_SCHEDULE_LABELS = Object.freeze({ each_label: '每张切', after_job: '批末切', every_n: '每 N 张切' });
const TDRJ_CUT_LABELS = Object.freeze({ each_label: '每张切', every_n: '每 N 张切', none: '不切割' });
const CUTTER_POST_PRINTS = new Set(['full_cutter', 'partial_cutter']);
const RFID_BLOCKED_POST_PRINTS = new Set(['peel', 'full_cutter', 'partial_cutter']);
const RFID_BLOCKED_SENSES = new Set(['continuous']);
const TDRJ_CMD_PREFIX = [0x1b, 0x69, 0x55, 0x77, 0x01];

function rfidDisallowedSet(list, fallback) {
  return Array.isArray(list) ? new Set(list) : fallback;
}
function pickAllowedFallback(defaultVal, allowed, fallback) {
  return typeof defaultVal === 'string' && allowed.includes(defaultVal) ? defaultVal : (allowed[0] ?? fallback);
}

export const isOptionalSettingKey = (key) => OPTIONAL_SETTING_KEYS.includes(key);

/** Validates and normalizes optional QL/FBPL/TD-RJ fields on `settings`, stripping empty entries. */
export function normalizeOptionalSettings(settings) {
  for (const key of OPTIONAL_SETTING_KEYS) {
    if (Object.hasOwn(settings, key) && (settings[key] === null || settings[key] === undefined || settings[key] === '')) delete settings[key];
  }
  if (Object.hasOwn(settings, 'media_code') && (typeof settings.media_code !== 'string' || !settings.media_code.trim() || settings.media_code.length > 32)) throw new Error('纸张规格无效');
  for (const key of ['cut_at_end', 'rotate_180', 'backfeed_after_cut', 'rfid_media', 'peeler', 'pre_print_cut']) {
    if (Object.hasOwn(settings, key) && typeof settings[key] !== 'boolean') throw new Error('打印开关设置无效');
  }
  for (const key of ['label_width_mm', 'label_length_mm']) {
    if (Object.hasOwn(settings, key) && (!Number.isFinite(settings[key]) || settings[key] <= 0 || settings[key] > 5000)) throw new Error(`${EXTRA_FIELD_LABELS[key]}数值无效`);
  }
  if (Object.hasOwn(settings, 'gap_mm') && (!Number.isFinite(settings.gap_mm) || settings.gap_mm < 0 || settings.gap_mm > 25.4)) throw new Error('间隙或黑标高度数值无效');
  if (Object.hasOwn(settings, 'gap_offset_mm') && (!Number.isFinite(settings.gap_offset_mm) || settings.gap_offset_mm < 0 || settings.gap_offset_mm > 5000)) throw new Error('感测偏移数值无效');
  if (Object.hasOwn(settings, 'media_sense') && !Object.hasOwn(MEDIA_SENSE_LABELS, settings.media_sense)) throw new Error('纸张感测方式无效');
  if (Object.hasOwn(settings, 'speed_ips') && (typeof settings.speed_ips !== 'string' || !settings.speed_ips.trim() || settings.speed_ips.length > 16)) throw new Error('打印速度档位无效');
  if (Object.hasOwn(settings, 'thermal_mode') && !Object.hasOwn(THERMAL_MODE_LABELS, settings.thermal_mode)) throw new Error('打印方式无效');
  if (Object.hasOwn(settings, 'post_print') && !Object.hasOwn(POST_PRINT_LABELS, settings.post_print)) throw new Error('出纸处理方式无效');
  if (Object.hasOwn(settings, 'fbpl_quality') && !Object.hasOwn(FBPL_QUALITY_LABELS, settings.fbpl_quality)) throw new Error('打印品质无效');
  if (Object.hasOwn(settings, 'wait_sec') && (!Number.isFinite(settings.wait_sec) || settings.wait_sec < 0 || settings.wait_sec > 25.5)) throw new Error('张间等待须在 0–25.5 秒内');
  if (Object.hasOwn(settings, 'media_block_base64') && (typeof settings.media_block_base64 !== 'string' || !settings.media_block_base64.trim() || settings.media_block_base64.length > 256)) throw new Error('官方纸张文件格式无效');
  if (Object.hasOwn(settings, 'custom_record') && (typeof settings.custom_record !== 'string' || /\p{Cc}/u.test(settings.custom_record) || utf8ByteLength(settings.custom_record) > 64)) throw new Error('自定义记录过长');
  for (const key of ['die_cut_width_offset', 'die_cut_length_offset']) {
    if (Object.hasOwn(settings, key)) {
      if (!Number.isSafeInteger(settings[key]) || settings[key] < -5 || settings[key] > 5) throw new Error('模切对齐偏移须在 -5 到 5 之间');
      if (Object.is(settings[key], -0)) settings[key] = 0;
    }
  }
}

/** Exact integer-truncated FBPL bitmap pixel dimensions (`mm_001 * dots_per_mm / 100`). */
export function fbplBitmapDimensions(widthMm, lengthMm, profile) {
  const dpmm = Number.isSafeInteger(profile?.dots_per_mm) && profile.dots_per_mm > 0
    ? profile.dots_per_mm : profile?.head_dpi === 600 ? 24 : profile?.head_dpi === 300 ? 12 : 8;
  const w001 = Math.round(Number(widthMm) * 100), l001 = Math.round(Number(lengthMm) * 100);
  return { width: Math.max(1, Math.floor((w001 * dpmm) / 100)), height: Math.max(1, Math.floor((l001 * dpmm) / 100)), dots_per_mm: dpmm };
}

function roundDecimalDiv(value, digits) {
  if (digits === 0) return value;
  const scale = 10 ** digits, half = scale / 2;
  return Math.trunc((value >= 0 ? value + half : value - half) / scale);
}
const mmToDots3 = (mm, dpi10) => roundDecimalDiv(Math.trunc(1000 * mm * dpi10 / 254), 3);

/** Mirrors Rust `custom_side_margin_mm` + `build_media_block` dot-for-dot. */
export function tdrjCustomGeometry({ widthMm, lengthMm = 0, sensorMode = 'continuous', dpi = 203, headPins = 576 }) {
  const dpi10 = dpi * 10, w10 = Math.trunc(widthMm * 10), continuous = sensorMode === 'continuous';
  const widthDots = roundDecimalDiv(Math.trunc((w10 * dpi10) / 254), 1);
  const headMm = headPins * 25.4 / dpi;
  let side = Math.max(1.5, Math.ceil(Math.max(0, (widthMm - headMm) / 2) * 10) / 10);
  let imageWidth = 1;
  for (let i = 0; i < 20; i++) {
    const sideDots = mmToDots3(side, dpi10);
    imageWidth = widthDots - 2 * sideDots;
    const effDots = roundDecimalDiv(Math.trunc((w10 - 20 * side) * dpi10 / 254), 1);
    const pinOffsetLeft = Math.trunc((headPins - effDots) / 2);
    if (imageWidth > 0 && imageWidth <= headPins && pinOffsetLeft >= 0 && pinOffsetLeft + imageWidth <= headPins) break;
    side = (Math.round(side * 10) + 1) / 10;
  }
  const lengthDots = continuous ? 0 : roundDecimalDiv(Math.trunc((Math.trunc(lengthMm * 10) * dpi10) / 254), 1);
  const topBot = continuous ? 0 : mmToDots3(3.0, dpi10);
  const printableLengthDots = continuous ? 0 : Math.max(1, lengthDots - 2 * topBot);
  return { printablePins: Math.max(1, Math.min(headPins, imageWidth)), printableLengthDots, physicalLengthDots: lengthDots, sideMarginMm: side };
}

/** Parses a Base64-encoded 127B TD/RJ media block or 132B `ESC i U w 01` command. */
export function parseTdrjMediaBlockBase64(b64) {
  if (typeof b64 !== 'string' || !b64.trim()) return null;
  let bytes;
  try {
    const bin = atob(b64.trim());
    bytes = Uint8Array.from(bin, (ch) => ch.charCodeAt(0));
  } catch { return null; }
  let off = 0;
  if (bytes.length === 132 && TDRJ_CMD_PREFIX.every((v, i) => bytes[i] === v)) off = 5;
  else if (bytes.length !== 127) return null;
  if (bytes[off] !== 0x3f) return null;
  const u16 = (i) => bytes[off + i] | (bytes[off + i + 1] << 8);
  const modeByte = bytes[off + 121];
  const sensorMode = modeByte === 0 ? 'continuous' : modeByte === 1 ? 'die_cut' : modeByte === 2 ? 'black_mark' : null;
  if (!sensorMode) return null;
  const widthMm = bytes[off + 2], lengthMm = u16(3), printablePins = u16(8), printableLengthDots = u16(10);
  if (!widthMm || !printablePins) return null;
  return { sensorMode, widthMm, lengthMm, printablePins, printableLengthDots, pinOffsetLeft: u16(6) };
}

/** Reads an uploaded 127B / 132B official media file as Base64. */
export async function readTdrjMediaFile(file) {
  if (!file || !file.size || file.size > 1024) throw new Error('请选择有效的官方纸张文件');
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes.length !== 127 && bytes.length !== 132) throw new Error('纸张文件无效');
  let bin = '';
  for (const b of bytes) bin += String.fromCharCode(b);
  const b64 = btoa(bin);
  if (!parseTdrjMediaBlockBase64(b64)) throw new Error('官方纸张文件格式无效');
  return b64;
}

export function activeQlMedia(capabilities, settings) {
  const values = capabilities?.fields?.media_code?.values;
  if (!Array.isArray(values) || !values.length) return null;
  const loadedCode = capabilities?.loaded_media?.matched_code;
  if (capabilities?.fields?.media_code?.locked && loadedCode) return values.find((item) => item.code === loadedCode) || null;
  const chosen = settings?.media_code || capabilities?.default_settings?.media_code || loadedCode;
  return values.find((item) => item.code === chosen) || values[0] || null;
}

export function activeTdrjPaper(capabilities, settings) {
  const code = settings?.media_code || capabilities?.default_settings?.media_code;
  if (!code || code === 'custom' || code === 'raw') return null;
  return (capabilities?.fields?.media_code?.values || []).find((item) => item.code === code) || null;
}

const normalizeMediaShape = (shape, fallback) => {
  if (typeof shape !== 'string' || !shape.trim()) return fallback;
  const s = shape.trim().toLowerCase();
  return s === 'rectangle' ? 'rectangular' : s;
};
const cloneLabelShape = (shape) => (shape && typeof shape === 'object' ? structuredClone(shape) : null);

export function qlEffectiveProfile(baseProfile, capabilities, settings) {
  if (capabilities?.adapter !== 'brother_ql') return baseProfile;
  const media = activeQlMedia(capabilities, settings);
  if (!media) return baseProfile;
  const isHighRes = baseProfile.id === 'high_resolution' || baseProfile.feed_dpi === 600;
  const headDpi = baseProfile.head_dpi || 300;
  const feedDpi = isHighRes ? 600 : (baseProfile.feed_dpi || 300);
  const printablePts = media.printable_pins;
  const crossMinMm = Number.isFinite(media.width_offset_dots)
    ? media.width_offset_dots * 25.4 / headDpi
    : Math.max(0, (media.width_mm - printablePts * 25.4 / headDpi) / 2);
  const labelShape = Object.hasOwn(media, 'label_shape')
    ? cloneLabelShape(media.label_shape)
    : (media.code === baseProfile.media_code ? cloneLabelShape(baseProfile.label_shape) : null);
  if (media.kind === 'die_cut' && Number.isSafeInteger(media.printable_length_dots_300)) {
    if (media.code === baseProfile.media_code) return baseProfile;
    const lengthDots = isHighRes ? media.printable_length_dots_300 * 2 : media.printable_length_dots_300;
    const fixed = qlDieCutFixedMargin(capabilities, media, feedDpi);
    return {
      ...baseProfile, feed_dpi: feedDpi, head_dpi: headDpi, printable_height_points: printablePts,
      min_length_dots: lengthDots, max_length_dots: lengthDots, total_max_length_dots: lengthDots,
      margin_dots: fixed.dots, min_margin_dots: fixed.dots, max_margin_dots: fixed.dots, actual_margin_mm: fixed.mm,
      tape_width_mm: media.width_mm, label_width_mm: media.width_mm, label_length_mm: media.length_mm ?? null,
      cross_min_margin_mm: crossMinMm, media_code: media.code, media_shape: normalizeMediaShape(media.shape, 'rectangular'),
      length_offset_mm: (media.length_offset_dots || 0) * 25.4 / headDpi, center_hole_no_print_mm: media.center_hole_no_print_mm ?? null,
      label_shape: labelShape,
    };
  }
  const contRange = qlContinuousMarginRangeMm(capabilities);
  const minM = contRange ? Math.round(contRange.min * feedDpi / 25.4) : (isHighRes ? 70 : 35);
  const maxM = contRange ? Math.round(contRange.max * feedDpi / 25.4) : (isHighRes ? 3000 : 1500);
  const reqDots = Number.isFinite(settings?.margin_mm) ? Math.round(settings.margin_mm * feedDpi / 25.4) : minM;
  const marginDots = Math.max(minM, Math.min(maxM, reqDots));
  const sameCont = media.code === baseProfile.media_code && baseProfile.media_shape === 'continuous';
  const minL = sameCont ? baseProfile.min_length_dots : (isHighRes ? 300 : 150);
  const maxTot = sameCont ? (baseProfile.total_max_length_dots || (isHighRes ? 23622 : 11811)) : (isHighRes ? 23622 : 11811);
  if (sameCont && marginDots === baseProfile.margin_dots) return baseProfile;
  return {
    ...baseProfile, feed_dpi: feedDpi, head_dpi: headDpi, printable_height_points: printablePts, min_length_dots: minL,
    max_length_dots: Math.min(20000, Math.max(minL, maxTot - 2 * marginDots)),
    total_max_length_dots: maxTot, margin_dots: marginDots, min_margin_dots: minM, max_margin_dots: maxM,
    actual_margin_mm: marginDots * 25.4 / feedDpi,
    tape_width_mm: media.width_mm, label_width_mm: media.width_mm, label_length_mm: null, cross_min_margin_mm: crossMinMm,
    media_code: media.code, media_shape: normalizeMediaShape(media.shape, 'continuous'),
    length_offset_mm: null, center_hole_no_print_mm: null, label_shape: labelShape,
  };
}

function resolveFbplRfidLabelShape(capabilities, baseProfile, labelLengthMm) {
  const rules = capabilities?.fields?.rfid_media?.label_shapes;
  if (Array.isArray(rules) && rules.length) {
    for (const rule of rules) {
      if (!rule || typeof rule !== 'object' || !rule.label_shape || typeof rule.label_shape !== 'object') continue;
      const minExcl = rule.min_label_length_mm_exclusive;
      if (minExcl === null || minExcl === undefined) return cloneLabelShape(rule.label_shape);
      if (Number.isFinite(minExcl) && Number.isFinite(labelLengthMm) && labelLengthMm > minExcl) {
        return cloneLabelShape(rule.label_shape);
      }
    }
    return null;
  }
  const baseHasRfid = Array.isArray(baseProfile.label_shape?.keepout_zones)
    && baseProfile.label_shape.keepout_zones.some((z) => z?.kind === 'rfid_inlay');
  if (baseHasRfid && Number.isFinite(baseProfile.label_length_mm) && Math.abs(baseProfile.label_length_mm - labelLengthMm) < 1e-6) {
    return cloneLabelShape(baseProfile.label_shape);
  }
  return null;
}

export function fbplEffectiveProfile(baseProfile, capabilities, settings) {
  if (capabilities?.adapter !== 'brother_fbpl') return baseProfile;
  const wMm = Number.isFinite(settings?.label_width_mm) ? settings.label_width_mm : (baseProfile.label_width_mm ?? capabilities?.default_settings?.label_width_mm ?? 50);
  const lMm = Number.isFinite(settings?.label_length_mm) ? settings.label_length_mm : (baseProfile.label_length_mm ?? capabilities?.default_settings?.label_length_mm ?? 30);
  const { width, height, dots_per_mm } = fbplBitmapDimensions(wMm, lMm, baseProfile);
  const defaultSense = capabilities?.default_settings?.media_sense ?? (baseProfile.media_shape === 'continuous' ? 'continuous' : 'gap');
  const sense = settings?.media_sense ?? defaultSense;
  const mediaShape = sense === 'continuous' ? 'continuous' : 'rectangular';
  const rfidSupported = Boolean(capabilities?.fields?.rfid_media?.supported);
  const rfidOn = rfidSupported && (typeof settings?.rfid_media === 'boolean' ? settings.rfid_media : Boolean(capabilities?.default_settings?.rfid_media));
  const labelShape = rfidOn && mediaShape !== 'continuous'
    ? resolveFbplRfidLabelShape(capabilities, baseProfile, lMm) : null;
  return {
    ...baseProfile, upright_bitmap: true, dots_per_mm, printable_height_points: width, min_length_dots: height, max_length_dots: height,
    total_max_length_dots: height, tape_width_mm: wMm, label_width_mm: wMm, label_length_mm: lMm, max_bitmap_width_dots: width,
    max_bitmap_height_dots: height, cross_min_margin_mm: 0, media_shape: mediaShape, center_hole_no_print_mm: null, label_shape: labelShape,
  };
}

export function tdrjEffectiveProfile(baseProfile, capabilities, settings) {
  if (capabilities?.adapter !== 'brother_tdrj') return baseProfile;
  const hw = capabilities.tdrj_hardware || {};
  const dpi = baseProfile.head_dpi || 203, headPins = hw.head_pins || baseProfile.printable_height_points;
  const code = settings?.media_code || capabilities.default_settings?.media_code;
  const autoCut = ['each_label', 'every_n'].includes(settings?.cut_mode), peeler = Boolean(settings?.peeler);
  const finalize = ({ pins, fixedLen, widthMm, lengthMm, continuous, customSize, sideMarginMm }) => {
    const minM = continuous ? (hw.min_continuous_margin_dots ?? 0) : 0;
    const maxM = continuous ? (hw.max_continuous_margin_dots ?? 0) : 0;
    const reqDots = continuous && Number.isFinite(settings?.margin_mm) ? Math.round(settings.margin_mm * dpi / 25.4) : minM;
    const marginDots = continuous ? Math.max(minM, Math.min(maxM, reqDots)) : 0;
    const maxRaster = Math.min(20000, hw.max_raster_lines || baseProfile.max_length_dots || 20000);
    let minLen = fixedLen || (hw.min_raster_lines || baseProfile.min_length_dots || 1);
    if (continuous) {
      if (peeler && hw.min_peeler_lines) minLen = Math.max(minLen, hw.min_peeler_lines - 2 * marginDots);
      if (autoCut && hw.min_cutter_lines) minLen = Math.max(minLen, hw.min_cutter_lines - 2 * marginDots);
      minLen = Math.min(minLen, maxRaster);
    }
    const maxLen = fixedLen ? Math.min(fixedLen, maxRaster) : maxRaster;
    const crossMin = Math.max(0, (widthMm - pins * 25.4 / dpi) / 2);
    return {
      ...baseProfile, printable_height_points: pins, min_length_dots: Math.min(minLen, maxLen), max_length_dots: maxLen,
      total_max_length_dots: fixedLen ? maxLen : (hw.max_raster_lines || maxRaster) + 2 * marginDots,
      margin_dots: marginDots, min_margin_dots: minM, max_margin_dots: maxM, actual_margin_mm: marginDots * 25.4 / dpi,
      tape_width_mm: widthMm, label_width_mm: widthMm, label_length_mm: continuous ? null : lengthMm,
      cross_min_margin_mm: crossMin, media_code: code || baseProfile.media_code,
      media_shape: continuous ? 'continuous' : 'rectangular', center_hole_no_print_mm: null,
      label_shape: null, custom_size: Boolean(customSize), custom_side_margin_mm: sideMarginMm ?? null,
    };
  };
  if (code === 'raw') {
    const parsed = parseTdrjMediaBlockBase64(settings?.media_block_base64);
    if (!parsed) return baseProfile;
    const continuous = parsed.sensorMode === 'continuous';
    return finalize({ pins: parsed.printablePins, fixedLen: continuous ? null : parsed.printableLengthDots, widthMm: parsed.widthMm, lengthMm: parsed.lengthMm || null, continuous, customSize: false });
  }
  if (code === 'custom') {
    const sense = settings?.media_sense || 'continuous', continuous = sense === 'continuous';
    const wMm = Number.isFinite(settings?.label_width_mm) ? settings.label_width_mm : (hw.max_width_mm || 58);
    const lMm = continuous ? 0 : (Number.isFinite(settings?.label_length_mm) ? settings.label_length_mm : 40);
    const g = tdrjCustomGeometry({ widthMm: wMm, lengthMm: lMm, sensorMode: continuous ? 'continuous' : sense === 'black_mark' ? 'black_mark' : 'die_cut', dpi, headPins });
    return finalize({ pins: g.printablePins, fixedLen: continuous ? null : g.printableLengthDots, widthMm: wMm, lengthMm: continuous ? null : lMm, continuous, customSize: true, sideMarginMm: g.sideMarginMm });
  }
  const paper = activeTdrjPaper(capabilities, settings);
  if (!paper) return baseProfile;
  const continuous = paper.sensor_mode === 'continuous';
  return finalize({ pins: paper.printable_pins, fixedLen: continuous ? null : paper.printable_length_dots, widthMm: paper.width_mm, lengthMm: paper.length_mm ?? null, continuous, customSize: false });
}

export function effectiveBrotherProfile(baseProfile, capabilities, settings) {
  if (capabilities?.adapter === 'brother_ql') return qlEffectiveProfile(baseProfile, capabilities, settings);
  if (capabilities?.adapter === 'brother_ql2') return ql2EffectiveProfile(baseProfile, capabilities, settings);
  if (capabilities?.adapter === 'brother_fbpl') return fbplEffectiveProfile(baseProfile, capabilities, settings);
  if (capabilities?.adapter === 'brother_tdrj') return tdrjEffectiveProfile(baseProfile, capabilities, settings);
  return baseProfile;
}

/** Syncs editor canvas dimensions back into FBPL or TD/RJ custom print settings without oscillation. */
export function syncPaperSizeFromEditor(settings, capabilities, doc, profile) {
  if (!settings || !capabilities || !doc) return false;
  const fields = capabilities.fields || {};
  let changed = false;
  if (capabilities.adapter === 'brother_fbpl') {
    if (Number.isFinite(doc.width_mm) && (!Number.isFinite(settings.label_width_mm) || Math.abs(settings.label_width_mm - doc.width_mm) > 1e-3)) {
      settings.label_width_mm = Number(doc.width_mm.toFixed(2)); changed = true;
    }
    if (Number.isFinite(doc.height_mm) && (!Number.isFinite(settings.label_length_mm) || Math.abs(settings.label_length_mm - doc.height_mm) > 1e-3)) {
      settings.label_length_mm = Number(doc.height_mm.toFixed(2)); changed = true;
    }
    return changed;
  }
  if (capabilities.adapter === 'brother_tdrj' && settings.media_code === 'custom' && profile) {
    const portrait = doc.orientation === 'portrait';
    const crossMm = portrait ? doc.width_mm : doc.height_mm, feedMm = portrait ? doc.height_mm : doc.width_mm;
    const dpi = profile.head_dpi || 203, curCross = profile.printable_height_points * 25.4 / dpi;
    const side = Number.isFinite(profile.custom_side_margin_mm) ? profile.custom_side_margin_mm : 1.5;
    if (Number.isFinite(crossMm) && Math.abs(crossMm - curCross) > 0.15) {
      const wf = fields.label_width_mm || { min: 12, max: 108 };
      const nextW = Number(Math.max(wf.min, Math.min(wf.max, crossMm + 2 * side)).toFixed(1));
      if (!Number.isFinite(settings.label_width_mm) || Math.abs(settings.label_width_mm - nextW) > 0.05) { settings.label_width_mm = nextW; changed = true; }
    }
    if (settings.media_sense && settings.media_sense !== 'continuous' && profile.min_length_dots === profile.max_length_dots) {
      const curFeed = profile.min_length_dots * 25.4 / (profile.feed_dpi || dpi);
      if (Number.isFinite(feedMm) && Math.abs(feedMm - curFeed) > 0.15) {
        const lf = fields.label_length_mm || { min: 18, max: 255 };
        const nextL = Number(Math.max(lf.min, Math.min(lf.max, feedMm + 6.0)).toFixed(1));
        if (!Number.isFinite(settings.label_length_mm) || Math.abs(settings.label_length_mm - nextL) > 0.05) { settings.label_length_mm = nextL; changed = true; }
      }
    }
  }
  return changed;
}

export function adaptBrotherSettings(next, capabilities, set) {
  const adapter = capabilities?.adapter, fields = capabilities?.fields || {}, defaults = capabilities?.default_settings || {};
  const allowed = ADAPTER_ALLOWED_KEYS[adapter] || new Set();
  for (const key of OPTIONAL_SETTING_KEYS) if (!allowed.has(key) && Object.hasOwn(next, key)) delete next[key];

  if (adapter === 'brother_ql') {
    const allowedCodes = (fields.media_code?.values || []).map((item) => item.code);
    if (fields.media_code?.locked && defaults.media_code) set('media_code', defaults.media_code);
    else if (!next.media_code || (allowedCodes.length && !allowedCodes.includes(next.media_code))) { if (defaults.media_code) set('media_code', defaults.media_code); }
    if (next.cut_mode === 'after_job') set('cut_at_end', true);
    else if (next.cut_mode === 'none') set('cut_at_end', false);
    else if (typeof next.cut_at_end !== 'boolean') set('cut_at_end', true);
    if (next.two_color === true && next.mode !== 'standard' && next.mode !== 'default') set('mode', 'standard');
    adaptQlMargin(next, capabilities, activeQlMedia(capabilities, next), set);
  }
  if (adapter === 'brother_ql2') adaptQl2Settings(next, capabilities, set);
  if (adapter === 'brother_fbpl') {
    set('mode', 'standard');
    const clampNum = (key, fallback) => { const f = fields[key], v = next[key]; if (Number.isFinite(v) && (!f || (v >= f.min - 1e-6 && v <= f.max + 1e-6))) return; if (Number.isFinite(fallback)) set(key, fallback); };
    clampNum('label_width_mm', defaults.label_width_mm); clampNum('label_length_mm', defaults.label_length_mm);
    const senses = fields.media_sense?.values || ['continuous'];
    if (!senses.includes(next.media_sense)) set('media_sense', defaults.media_sense || senses[0]);
    if (next.media_sense === 'continuous') { delete next.gap_mm; delete next.gap_offset_mm; }
    else { clampNum('gap_mm', defaults.gap_mm ?? 2.0); clampNum('gap_offset_mm', defaults.gap_offset_mm ?? 0.0); }
    const speeds = fields.speed_ips?.values || [];
    if (speeds.length && !speeds.includes(next.speed_ips)) set('speed_ips', defaults.speed_ips || speeds[0]);
    if (next.density == null && Number.isSafeInteger(defaults.density)) set('density', defaults.density);
    const thermals = fields.thermal_mode?.values || ['direct_thermal'];
    if (!thermals.includes(next.thermal_mode)) set('thermal_mode', defaults.thermal_mode || thermals[0]);
    const posts = fields.post_print?.values || ['tear_on'];
    if (!posts.includes(next.post_print)) set('post_print', defaults.post_print || posts[0]);
    if (typeof next.rotate_180 !== 'boolean') set('rotate_180', false);
    if (fields.rfid_media?.supported) { if (typeof next.rfid_media !== 'boolean') set('rfid_media', false); } else delete next.rfid_media;
    const rfidBlockedPosts = rfidDisallowedSet(fields.rfid_media?.disallowed_post_print, RFID_BLOCKED_POST_PRINTS);
    const rfidBlockedSenses = rfidDisallowedSet(fields.rfid_media?.disallowed_media_sense, RFID_BLOCKED_SENSES);
    if (next.rfid_media && rfidBlockedPosts.has(next.post_print)) {
      set('post_print', pickAllowedFallback(defaults.post_print, posts.filter((v) => !rfidBlockedPosts.has(v)), 'tear_on'));
    }
    if (next.rfid_media && rfidBlockedSenses.has(next.media_sense)) {
      const nextSense = pickAllowedFallback(defaults.media_sense, senses.filter((v) => !rfidBlockedSenses.has(v)), 'gap');
      set('media_sense', nextSense);
      if (nextSense !== 'continuous') { clampNum('gap_mm', defaults.gap_mm ?? 2.0); clampNum('gap_offset_mm', defaults.gap_offset_mm ?? 0.0); }
    }
    if (next.media_sense !== 'continuous' && Number.isFinite(next.gap_offset_mm) && Number.isFinite(next.label_length_mm) && next.gap_offset_mm > next.label_length_mm) set('gap_offset_mm', 0.0);
    if (next.rfid_media && next.media_sense !== 'continuous' && Number.isFinite(next.label_length_mm) && Number.isFinite(next.gap_mm) && next.label_length_mm + next.gap_mm < (fields.rfid_media?.min_pitch_mm ?? 15.875) - 1e-6) {
      set('label_length_mm', defaults.label_length_mm ?? 40.0);
    }
    if (CUTTER_POST_PRINTS.has(next.post_print)) {
      if (!['each_label', 'after_job', 'every_n'].includes(next.cut_mode)) set('cut_mode', 'after_job');
      if (next.cut_mode !== 'every_n') set('cut_every_n', null);
    } else { set('cut_mode', 'none'); set('cut_every_n', null); }
    if (!fields.backfeed_after_cut?.supported || next.post_print !== 'full_cutter') delete next.backfeed_after_cut;
    else if (typeof next.backfeed_after_cut !== 'boolean') set('backfeed_after_cut', false);
    const qValues = fields.fbpl_quality?.values || [];
    if (fields.fbpl_quality?.supported && qValues.length) { if (!qValues.includes(next.fbpl_quality)) set('fbpl_quality', defaults.fbpl_quality || qValues[0]); } else delete next.fbpl_quality;
  }
  if (adapter === 'brother_tdrj') {
    const modes = fields.mode?.values || ['standard'];
    if (!modes.includes(next.mode)) set('mode', 'standard');
    const synthesis = fields.media_code?.synthesis_supported !== false;
    const paperCodes = (fields.media_code?.values || []).map((item) => item.code);
    if (!synthesis) { set('media_code', 'raw'); }
    else if (next.media_code === 'raw') { if (!next.media_block_base64) set('media_code', defaults.media_code || paperCodes[0] || 'custom'); }
    else if (next.media_code !== 'custom' && !paperCodes.includes(next.media_code)) set('media_code', defaults.media_code || paperCodes[0] || 'custom');
    if (next.media_code === 'custom') {
      delete next.media_block_base64;
      const senses = fields.media_sense?.values || ['continuous'];
      if (!senses.includes(next.media_sense)) set('media_sense', senses[0]);
      const wf = fields.label_width_mm;
      if (!Number.isFinite(next.label_width_mm) || (wf && (next.label_width_mm < wf.min || next.label_width_mm > wf.max))) set('label_width_mm', fields.media_code?.values?.[0]?.width_mm ?? wf?.max ?? 58);
      if (next.media_sense === 'continuous') { delete next.label_length_mm; delete next.gap_mm; delete next.gap_offset_mm; }
      else {
        const lf = fields.label_length_mm;
        if (!Number.isFinite(next.label_length_mm) || (lf && (next.label_length_mm < lf.min || next.label_length_mm > lf.max))) set('label_length_mm', Math.max(lf?.min ?? 25, 40));
        if (!Number.isFinite(next.gap_mm) || next.gap_mm < 0 || next.gap_mm > 25.4) set('gap_mm', 3.0);
        if (next.media_sense === 'black_mark') { if (!Number.isFinite(next.gap_offset_mm) || next.gap_offset_mm < 0 || (Number.isFinite(next.label_length_mm) && next.gap_offset_mm > next.label_length_mm)) set('gap_offset_mm', 0.0); }
        else delete next.gap_offset_mm;
      }
    } else {
      for (const k of ['label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm', 'gap_offset_mm']) delete next[k];
      if (next.media_code !== 'raw') delete next.media_block_base64;
    }
    const cutVals = fields.cut_mode?.values || ['none'];
    if (!cutVals.includes(next.cut_mode)) set('cut_mode', defaults.cut_mode || cutVals[0]);
    if (next.cut_mode !== 'every_n') set('cut_every_n', null);
    if (next.cut_mode === 'none' || !fields.cut_at_end?.supported) delete next.cut_at_end;
    else if (typeof next.cut_at_end !== 'boolean') set('cut_at_end', true);
    if (!fields.peeler?.supported) delete next.peeler;
    else if (next.cut_mode !== 'none') set('peeler', false);
    else if (typeof next.peeler !== 'boolean') set('peeler', false);
    if (!fields.rotate_180?.supported) delete next.rotate_180; else if (typeof next.rotate_180 !== 'boolean') set('rotate_180', false);
    if (!fields.wait_sec?.supported) delete next.wait_sec; else if (!Number.isFinite(next.wait_sec) || next.wait_sec < 0 || next.wait_sec > 25.5) set('wait_sec', 0);
    const isFixed = next.media_code === 'custom' ? next.media_sense !== 'continuous' : activeTdrjPaper(capabilities, next)?.sensor_mode !== 'continuous';
    if (isFixed && next.margin_mm !== null && next.margin_mm !== 0) set('margin_mm', null);
  }
}

export function coordinateBrotherSettings(next, capabilities, changed, { set, cut }) {
  const adapter = capabilities?.adapter, fields = capabilities?.fields || {};
  if (adapter === 'brother_ql') {
    if (changed === 'media_code') {
      const media = activeQlMedia(capabilities, next);
      coordinateQlMargin(next, capabilities, media, set);
      if (media?.code !== '62') { delete next.two_color; delete next.bicolor_dither; }
    }
    if (changed === 'cut_mode') { if (next.cut_mode === 'after_job') set('cut_at_end', true); else if (next.cut_mode === 'none') set('cut_at_end', false); }
  }
  if (adapter === 'brother_ql2') coordinateQl2Settings(next, capabilities, changed, { set });
  if (adapter === 'brother_fbpl') {
    const defaults = capabilities?.default_settings || {};
    const senses = fields.media_sense?.values || ['continuous', 'gap', 'black_mark'];
    const posts = fields.post_print?.values || ['tear_on', 'tear_off', 'peel', 'full_cutter', 'partial_cutter'];
    const rfidBlockedPosts = rfidDisallowedSet(fields.rfid_media?.disallowed_post_print, RFID_BLOCKED_POST_PRINTS);
    const rfidBlockedSenses = rfidDisallowedSet(fields.rfid_media?.disallowed_media_sense, RFID_BLOCKED_SENSES);
    if (changed === 'media_sense') {
      if (rfidBlockedSenses.has(next.media_sense) && next.rfid_media) set('rfid_media', false);
      if (next.media_sense === 'continuous') { delete next.gap_mm; delete next.gap_offset_mm; }
      else { if (!Number.isFinite(next.gap_mm)) set('gap_mm', defaults.gap_mm ?? 2.0); if (!Number.isFinite(next.gap_offset_mm)) set('gap_offset_mm', defaults.gap_offset_mm ?? 0.0); }
    }
    if (changed === 'rfid_media' && next.rfid_media) {
      if (rfidBlockedPosts.has(next.post_print)) {
        set('post_print', pickAllowedFallback(defaults.post_print, posts.filter((v) => !rfidBlockedPosts.has(v)), 'tear_on'));
        delete next.backfeed_after_cut;
        cut('none');
      }
      if (rfidBlockedSenses.has(next.media_sense)) {
        const nextSense = pickAllowedFallback(defaults.media_sense, senses.filter((v) => !rfidBlockedSenses.has(v)), 'gap');
        set('media_sense', nextSense);
        if (nextSense !== 'continuous') {
          if (!Number.isFinite(next.gap_mm)) set('gap_mm', defaults.gap_mm ?? 2.0);
          if (!Number.isFinite(next.gap_offset_mm)) set('gap_offset_mm', defaults.gap_offset_mm ?? 0.0);
        }
      }
    }
    if (changed === 'post_print') {
      if (rfidBlockedPosts.has(next.post_print) && next.rfid_media) set('rfid_media', false);
      if (CUTTER_POST_PRINTS.has(next.post_print)) { if (!['each_label', 'after_job', 'every_n'].includes(next.cut_mode)) cut('after_job'); } else cut('none');
      if (next.post_print !== 'full_cutter') delete next.backfeed_after_cut;
    }
    if (!CUTTER_POST_PRINTS.has(next.post_print) && next.cut_mode !== 'none') cut('none');
    if (next.post_print !== 'full_cutter' || !fields.backfeed_after_cut?.supported) delete next.backfeed_after_cut;
  }
  if (adapter === 'brother_tdrj') {
    if (changed === 'media_code') {
      if (next.media_code === 'custom') {
        delete next.media_block_base64;
        if (!next.media_sense) set('media_sense', fields.media_sense?.values?.[0] || 'continuous');
        if (!Number.isFinite(next.label_width_mm)) set('label_width_mm', fields.media_code?.values?.[0]?.width_mm ?? fields.label_width_mm?.max ?? 58);
        if (next.media_sense === 'continuous') { delete next.label_length_mm; delete next.gap_mm; delete next.gap_offset_mm; }
      } else {
        for (const k of ['label_width_mm', 'label_length_mm', 'media_sense', 'gap_mm', 'gap_offset_mm']) delete next[k];
        if (next.media_code !== 'raw') delete next.media_block_base64;
        if (activeTdrjPaper(capabilities, next)?.sensor_mode !== 'continuous' && next.margin_mm !== null) set('margin_mm', null);
      }
    }
    if (changed === 'media_sense' && next.media_code === 'custom') {
      if (next.media_sense === 'continuous') { delete next.label_length_mm; delete next.gap_mm; delete next.gap_offset_mm; }
      else {
        const lf = fields.label_length_mm;
        if (!Number.isFinite(next.label_length_mm)) set('label_length_mm', Math.max(lf?.min ?? 25, 40));
        if (!Number.isFinite(next.gap_mm)) set('gap_mm', 3.0);
        if (next.media_sense === 'black_mark') { if (!Number.isFinite(next.gap_offset_mm)) set('gap_offset_mm', 0.0); } else delete next.gap_offset_mm;
        if (next.margin_mm !== null) set('margin_mm', null);
      }
    }
    if (changed === 'peeler' && next.peeler) { cut('none'); delete next.cut_at_end; }
    if (changed === 'cut_mode') {
      if (next.cut_mode !== 'none' && next.peeler) set('peeler', false);
      if (next.cut_mode === 'none') delete next.cut_at_end;
      else if (fields.cut_at_end?.supported && typeof next.cut_at_end !== 'boolean') set('cut_at_end', true);
    }
  }
}

export function validateBrotherSettings(settings, capabilities, errors) {
  const adapter = capabilities?.adapter, fields = capabilities?.fields || {};
  if (adapter === 'brother_ql') {
    const values = fields.media_code?.values || [];
    if (settings.media_code && values.length && !values.some((item) => item.code === settings.media_code)) errors.push('当前设备不支持所选标签规格');
    validateQlMargin(settings, capabilities, activeQlMedia(capabilities, settings), errors);
  }
  if (adapter === 'brother_ql2') validateQl2Settings(settings, capabilities, errors);
  if (adapter === 'brother_fbpl') {
    for (const key of ['label_width_mm', 'label_length_mm']) {
      const f = fields[key], v = settings[key];
      if (!Number.isFinite(v)) errors.push(`请填写${EXTRA_FIELD_LABELS[key]}`);
      else if (f && (v < f.min - 1e-6 || v > f.max + 1e-6)) errors.push(`${EXTRA_FIELD_LABELS[key]}须在 ${f.min}–${f.max} mm 之间`);
    }
    if (settings.media_sense && !(fields.media_sense?.values || []).includes(settings.media_sense)) errors.push('当前机型不支持所选纸张感测方式');
    if (settings.media_sense === 'gap' || settings.media_sense === 'black_mark') {
      const gf = fields.gap_mm, of = fields.gap_offset_mm;
      if (!Number.isFinite(settings.gap_mm) || (gf && (settings.gap_mm < gf.min - 1e-6 || settings.gap_mm > gf.max + 1e-6))) errors.push('间隙或黑标高度超出范围');
      if (Number.isFinite(settings.gap_offset_mm) && of && (settings.gap_offset_mm < of.min - 1e-6 || settings.gap_offset_mm > of.max + 1e-6)) errors.push('感测偏移超出范围');
    }
    if (settings.speed_ips && !(fields.speed_ips?.values || []).includes(settings.speed_ips)) errors.push('当前机型不支持所选打印速度');
    if (settings.thermal_mode && !(fields.thermal_mode?.values || []).includes(settings.thermal_mode)) errors.push('当前机型不支持热转印模式');
    if (settings.post_print && !(fields.post_print?.values || []).includes(settings.post_print)) errors.push('当前机型不支持所选出纸处理');
    if (settings.rfid_media) {
      const rfidBlockedPosts = rfidDisallowedSet(fields.rfid_media?.disallowed_post_print, RFID_BLOCKED_POST_PRINTS);
      const rfidBlockedSenses = rfidDisallowedSet(fields.rfid_media?.disallowed_media_sense, RFID_BLOCKED_SENSES);
      if (!fields.rfid_media?.supported) errors.push('当前机型不支持 RFID 标签');
      else {
        if (rfidBlockedPosts.has(settings.post_print)) errors.push('RFID 标签不可启用切刀或剥离');
        if (rfidBlockedSenses.has(settings.media_sense)) errors.push('RFID 标签不支持连续纸感测');
      }
    }
    if (settings.backfeed_after_cut) {
      if (!fields.backfeed_after_cut?.supported) errors.push('当前机型不支持切后回退');
      else if (settings.post_print !== 'full_cutter') errors.push('仅全切模式支持切后回退');
    }
    if (settings.fbpl_quality && !(fields.fbpl_quality?.values || []).includes(settings.fbpl_quality)) errors.push('当前机型不支持所选打印品质');
  }
  if (adapter === 'brother_tdrj') {
    const synthesis = fields.media_code?.synthesis_supported !== false;
    const code = settings.media_code || (settings.media_block_base64 ? 'raw' : '');
    if (!synthesis && !settings.media_block_base64) errors.push('请先导入官方纸张文件');
    else if (code === 'raw') { if (!parseTdrjMediaBlockBase64(settings.media_block_base64)) errors.push('请先导入有效的官方纸张文件'); }
    else if (code === 'custom') {
      const wf = fields.label_width_mm, lf = fields.label_length_mm, gf = fields.gap_mm, of = fields.gap_offset_mm;
      if (!Number.isFinite(settings.label_width_mm) || (wf && (settings.label_width_mm < wf.min - 1e-6 || settings.label_width_mm > wf.max + 1e-6))) errors.push(`标签宽度须在 ${wf?.min ?? 12}–${wf?.max ?? 108} mm 之间`);
      if (settings.media_sense && !(fields.media_sense?.values || []).includes(settings.media_sense)) errors.push('当前机型不支持所选纸张感测方式');
      if (settings.media_sense === 'gap' || settings.media_sense === 'black_mark') {
        if (!Number.isFinite(settings.label_length_mm) || (lf && (settings.label_length_mm < lf.min - 1e-6 || settings.label_length_mm > lf.max + 1e-6))) errors.push(`标签长度须在 ${lf?.min ?? 12}–${lf?.max ?? 255} mm 之间`);
        if (Number.isFinite(settings.gap_mm) && gf && (settings.gap_mm < gf.min - 1e-6 || settings.gap_mm > gf.max + 1e-6)) errors.push('间隙或黑标高度超出范围');
        if (settings.media_sense === 'black_mark' && Number.isFinite(settings.gap_offset_mm) && of && (settings.gap_offset_mm < of.min - 1e-6 || settings.gap_offset_mm > of.max + 1e-6)) errors.push('黑标偏移超出范围');
      }
    } else if (code && !(fields.media_code?.values || []).some((item) => item.code === code)) errors.push('当前机型不支持所选标准纸张');
    if (settings.cut_mode === 'after_job') errors.push('不支持结束后单独切断');
    if (settings.peeler) {
      if (!fields.peeler?.supported) errors.push('该机型不支持剥离器');
      else if (settings.cut_mode !== 'none') errors.push('自动切刀与剥离器不可同时启用');
    }
    if (settings.rotate_180 && !fields.rotate_180?.supported) errors.push('该机型不支持硬件旋转 180°');
    if (Number.isFinite(settings.wait_sec) && settings.wait_sec > 0 && !fields.wait_sec?.supported) errors.push('该机型不支持张间等待');
    const isCont = code === 'custom' ? (settings.media_sense || 'continuous') === 'continuous'
      : code === 'raw' ? parseTdrjMediaBlockBase64(settings.media_block_base64)?.sensorMode === 'continuous'
        : activeTdrjPaper(capabilities, settings)?.sensor_mode === 'continuous';
    if (settings.margin_mm !== null) {
      if (!isCont && Math.abs(settings.margin_mm) > 1e-3) errors.push('模切与黑标纸边距固定为 0');
      else if (isCont) {
        const mn = fields.margin_mm?.continuous_min ?? 0, mx = fields.margin_mm?.continuous_max ?? 127;
        if (settings.margin_mm < mn - 0.05 || settings.margin_mm > mx + 0.05) errors.push('连续纸边距超出范围');
      }
    }
  }
}

export function displayBrotherValue(value, key, capabilities) {
  if (key === 'media_code') {
    if (value === 'custom') return '自定义尺寸';
    if (value === 'raw') return '官方纸张文件';
    const hit = capabilities?.fields?.media_code?.values?.find((item) => item.code === value);
    return hit ? (hit.kind_label ? `${hit.kind_label} ${hit.name}` : hit.name) : String(value);
  }
  if (key === 'media_sense') return MEDIA_SENSE_LABELS[value] || String(value);
  if (key === 'thermal_mode') return THERMAL_MODE_LABELS[value] || String(value);
  if (key === 'post_print') return POST_PRINT_LABELS[value] || String(value);
  if (key === 'fbpl_quality') return FBPL_QUALITY_LABELS[value] || String(value);
  if (key === 'speed_ips') return `${value} ips`;
  if (key === 'wait_sec') return `${Number(Number(value).toFixed(1))} 秒`;
  if (key === 'media_block_base64') return value ? '已导入' : '未导入';
  if (['label_width_mm', 'label_length_mm', 'gap_mm', 'gap_offset_mm'].includes(key)) return `${Number(Number(value).toFixed(2))} mm`;
  return null;
}

export function summarizeBrotherSettings(value, capabilities) {
  if (capabilities?.adapter === 'brother_tdrj' || value.peeler !== undefined || value.wait_sec !== undefined || value.media_block_base64) {
    const parts = [];
    if (value.media_code === 'custom') {
      const dim = Number.isFinite(value.label_width_mm)
        ? (Number.isFinite(value.label_length_mm) ? `${Number(value.label_width_mm.toFixed(1))}×${Number(value.label_length_mm.toFixed(1))} mm` : `${Number(value.label_width_mm.toFixed(1))} mm`)
        : '自定义尺寸';
      parts.push(`${dim}${value.media_sense ? ` ${MEDIA_SENSE_LABELS[value.media_sense] || ''}` : ''}`.trim());
    } else if (value.media_code === 'raw' || value.media_block_base64) parts.push('官方纸张文件');
    else if (value.media_code) parts.push(displayBrotherValue(value.media_code, 'media_code', capabilities));
    if (value.mode === 'high_quality') parts.push('高品质');
    if (value.cut_mode === 'each_label') parts.push(value.cut_at_end === false ? '全切（末张不切）' : '全切');
    else if (value.cut_mode === 'every_n') parts.push(`每 ${value.cut_every_n || 1} 张切${value.cut_at_end === false ? '（末张不切）' : ''}`);
    else if (value.peeler) parts.push('剥离器');
    else parts.push('不切割');
    if (Number.isFinite(value.wait_sec) && value.wait_sec > 0) parts.push(`等待 ${Number(value.wait_sec.toFixed(1))} s`);
    if (value.rotate_180) parts.push('旋转 180°');
    if (value.mirror) parts.push('镜像打印');
    if (value.reverse_order) parts.push('逆序打印');
    parts.push(value.collate ? '整套重复' : '逐张重复');
    return parts.join(' · ');
  }
  if (capabilities?.adapter === 'brother_fbpl' || value.post_print || value.label_width_mm) {
    const parts = [];
    if (Number.isFinite(value.label_width_mm) && Number.isFinite(value.label_length_mm)) parts.push(`${Number(value.label_width_mm.toFixed(1))}×${Number(value.label_length_mm.toFixed(1))} mm`);
    if (value.media_sense) parts.push(MEDIA_SENSE_LABELS[value.media_sense] || value.media_sense);
    if (value.speed_ips) parts.push(`${value.speed_ips} ips`);
    if (value.density != null) parts.push(`浓度 ${value.density}`);
    if (value.thermal_mode) parts.push(THERMAL_MODE_LABELS[value.thermal_mode] || value.thermal_mode);
    if (value.post_print) {
      let post = POST_PRINT_LABELS[value.post_print] || value.post_print;
      if (CUTTER_POST_PRINTS.has(value.post_print)) {
        const sched = value.cut_mode === 'every_n' && value.cut_every_n ? `每 ${value.cut_every_n} 张` : (FBPL_CUT_SCHEDULE_LABELS[value.cut_mode] || '');
        if (sched) post += `（${sched}）`;
      }
      parts.push(post);
    }
    if (value.backfeed_after_cut) parts.push('切后回退');
    if (value.fbpl_quality) parts.push(FBPL_QUALITY_LABELS[value.fbpl_quality] || value.fbpl_quality);
    if (value.rfid_media) parts.push('RFID');
    if (value.rotate_180) parts.push('旋转 180°');
    if (value.mirror) parts.push('镜像打印');
    if (value.reverse_order) parts.push('逆序打印');
    parts.push(value.collate ? '整套重复' : '逐张重复');
    return parts.join(' · ');
  }
  return null;
}

export function renderQlMediaControl({ capabilities, settings, id }) {
  const field = capabilities?.fields?.media_code;
  if (!field?.supported || !Array.isArray(field.values) || !field.values.length) return '';
  const locked = Boolean(field.locked), current = activeQlMedia(capabilities, settings)?.code || '';
  const cont = field.values.filter((m) => m.kind === 'continuous'), die = field.values.filter((m) => m.kind === 'die_cut');
  const opt = (m) => `<option value="${esc(m.code)}" ${m.code === current ? 'selected' : ''}>${esc(m.name)}${m.code === '58dia' ? '（中心孔）' : ''}</option>`;
  const groups = [cont.length ? `<optgroup label="连续卷">${cont.map(opt).join('')}</optgroup>` : '', die.length ? `<optgroup label="模切标签">${die.map(opt).join('')}</optgroup>` : ''].join('');
  return `<div class="supply-select-field"><label for="${id('ql-media')}">标签规格 ${locked ? info('换卷后重新同步') : ''}<select id="${id('ql-media')}" data-print-setting="media_code" ${locked ? 'disabled' : ''}>${groups}</select></label></div>`;
}

export function renderFbplControls({ capabilities, settings, prefix, foldAttrs, option, flag, numeric }) {
  const fields = capabilities.fields || {}, wField = fields.label_width_mm || { min: 15, max: 108, confirmed: true }, lField = fields.label_length_mm || { min: 10, max: 2000 };
  const rfidBlockedPosts = rfidDisallowedSet(fields.rfid_media?.disallowed_post_print, RFID_BLOCKED_POST_PRINTS);
  const rfidBlockedSenses = rfidDisallowedSet(fields.rfid_media?.disallowed_media_sense, RFID_BLOCKED_SENSES);
  const rawSenses = fields.media_sense?.values || ['continuous'], senses = settings.rfid_media ? rawSenses.filter((v) => !rfidBlockedSenses.has(v)) : rawSenses;
  const currentSense = senses.includes(settings.media_sense) ? settings.media_sense : (senses[0] || settings.media_sense || 'continuous');
  const needsGap = currentSense === 'gap' || currentSense === 'black_mark';
  const speeds = fields.speed_ips?.values || [], thermals = fields.thermal_mode?.values || [], qualities = fields.fbpl_quality?.values || [];
  const rawPosts = fields.post_print?.values || ['tear_on'], posts = settings.rfid_media ? rawPosts.filter((v) => !rfidBlockedPosts.has(v)) : rawPosts;
  const currentPost = posts.includes(settings.post_print) ? settings.post_print : (posts[0] || settings.post_print || 'tear_on');
  const cutModes = (fields.cut_mode?.values || ['each_label', 'after_job', 'every_n']).filter((m) => m !== 'none');
  const gf = fields.gap_mm, of = fields.gap_offset_mm;
  const rfidCheck = fields.rfid_media?.supported ? switchRow({ label: 'RFID 标签', checked: Boolean(settings.rfid_media), tip: 'RFID 标签不启用切刀与剥离', attrs: 'data-print-setting="rfid_media"' }) : '';
  const backfeedCheck = fields.backfeed_after_cut?.supported && currentPost === 'full_cutter' ? switchRow({ label: '切后回退', checked: Boolean(settings.backfeed_after_cut), tip: '全切后回退至起始位置', attrs: 'data-print-setting="backfeed_after_cut"' }) : '';
  const cutSchedule = CUTTER_POST_PRINTS.has(currentPost) && cutModes.length > 1
    ? `<div class="pane-grid"><label>裁切频率<select data-print-setting="cut_mode">${cutModes.map((m) => option(m, FBPL_CUT_SCHEDULE_LABELS[m] || m, settings.cut_mode || cutModes[0])).join('')}</select></label>${settings.cut_mode === 'every_n' ? numeric('cut_every_n', '每 N 张') : ''}</div>`
    : '';
  return `<div class="pane-grid">
      <label${tip(wField.confirmed === false ? '最大宽度以官方标称为准' : '')}>标签宽 mm<input data-print-setting="label_width_mm" type="number" min="${esc(wField.min)}" max="${esc(wField.max)}" step="${esc(wField.step ?? 0.1)}" value="${esc(settings.label_width_mm ?? '')}"></label>
      <label>标签长 mm<input data-print-setting="label_length_mm" type="number" min="${esc(lField.min)}" max="${esc(lField.max)}" step="${esc(lField.step ?? 0.1)}" value="${esc(settings.label_length_mm ?? '')}"></label>
      ${fields.media_sense?.supported !== false && senses.length > 1 ? `<label>纸张感测<select data-print-setting="media_sense">${senses.map((v) => option(v, MEDIA_SENSE_LABELS[v] || v, currentSense)).join('')}</select></label>` : ''}
      ${needsGap && gf?.supported !== false ? `<label>${currentSense === 'black_mark' ? '黑标高度 mm' : '间隙高度 mm'}<input data-print-setting="gap_mm" type="number" min="${esc(gf?.min ?? 0.1)}" max="${esc(gf?.max ?? 25.4)}" step="${esc(gf?.step ?? 0.1)}" value="${esc(settings.gap_mm ?? 2)}"></label>` : ''}
      ${needsGap && of?.supported !== false ? `<label>感测偏移 mm<input data-print-setting="gap_offset_mm" type="number" min="${esc(of?.min ?? 0)}" max="${esc(of?.max ?? lField.max)}" step="${esc(of?.step ?? 0.1)}" value="${esc(settings.gap_offset_mm ?? 0)}"></label>` : ''}
      ${fields.speed_ips?.supported !== false && speeds.length > 1 ? `<label>打印速度<select data-print-setting="speed_ips">${speeds.map((v) => option(v, `${v} ips`, settings.speed_ips || speeds[0] || '')).join('')}</select></label>` : ''}
      ${numeric('density', '打印浓度')}
      ${fields.thermal_mode?.supported && thermals.length > 1 ? `<label>打印方式<select data-print-setting="thermal_mode">${thermals.map((v) => option(v, THERMAL_MODE_LABELS[v] || v, settings.thermal_mode || thermals[0])).join('')}</select></label>` : ''}
      ${fields.fbpl_quality?.supported && qualities.length > 1 ? `<label>打印品质<select data-print-setting="fbpl_quality">${qualities.map((v) => option(v, FBPL_QUALITY_LABELS[v] || v, settings.fbpl_quality || qualities[0])).join('')}</select></label>` : ''}
      ${fields.post_print?.supported !== false && posts.length > 1 ? `<label>出纸处理<select data-print-setting="post_print">${posts.map((v) => option(v, POST_PRINT_LABELS[v] || v, currentPost)).join('')}</select></label>` : ''}
    </div>${cutSchedule}${rfidCheck || backfeedCheck ? `<div class="pane-checks">${rfidCheck}${backfeedCheck}</div>` : ''}
    <details class="more" ${foldAttrs(`${prefix}:more`)}><summary>方向与顺序</summary><div class="pane-checks">${switchRow({ label: '旋转 180°', checked: Boolean(settings.rotate_180), tip: '整张旋转 180° 输出', attrs: 'data-print-setting="rotate_180"' })}${flag('mirror', '镜像打印')}${flag('reverse_order', '逆序打印')}${flag('collate', '整套重复')}</div></details>`;
}

/** Renders the complete Brother TD / RJ parameter body inside the print-settings panel. */
export function renderTdrjControls({ capabilities, settings, id, prefix, foldAttrs, option, flag, numeric, formatMargin }) {
  const fields = capabilities.fields || {}, mc = fields.media_code || {};
  const papers = Array.isArray(mc.values) ? mc.values : [], synthesis = mc.synthesis_supported !== false;
  const allowCustom = synthesis && mc.allow_custom !== false, allowRaw = mc.allow_raw !== false;
  const code = settings.media_code || capabilities.default_settings?.media_code || (synthesis ? papers[0]?.code : 'raw');
  const contPapers = papers.filter((p) => p.sensor_mode === 'continuous'), diePapers = papers.filter((p) => p.sensor_mode !== 'continuous');
  const pOpt = (p) => `<option value="${esc(p.code)}" ${p.code === code ? 'selected' : ''}>${esc(p.name)}</option>`;
  const otherOpts = `${allowCustom ? option('custom', '自定义尺寸', code) : ''}${allowRaw ? option('raw', '官方纸张文件', code) : ''}`;
  const mediaGroups = [
    synthesis && contPapers.length ? `<optgroup label="连续纸 / 无底纸">${contPapers.map(pOpt).join('')}</optgroup>` : '',
    synthesis && diePapers.length ? `<optgroup label="模切标签">${diePapers.map(pOpt).join('')}</optgroup>` : '',
    otherOpts ? `<optgroup label="其他">${otherOpts}</optgroup>` : '',
  ].join('');
  const senses = fields.media_sense?.values || ['continuous'];
  const curSense = senses.includes(settings.media_sense) ? settings.media_sense : senses[0];
  const wf = fields.label_width_mm || { min: 12, max: 108 }, lf = fields.label_length_mm || { min: 18, max: 255 };
  const gf = fields.gap_mm, of = fields.gap_offset_mm;
  const customBlock = code === 'custom' ? `<div class="pane-grid">
      ${fields.media_sense?.supported !== false && senses.length > 1 ? `<label>纸张感测<select data-print-setting="media_sense">${senses.map((v) => option(v, MEDIA_SENSE_LABELS[v] || v, curSense)).join('')}</select></label>` : ''}
      <label>标签宽 mm<input data-print-setting="label_width_mm" type="number" min="${esc(wf.min)}" max="${esc(wf.max)}" step="${esc(wf.step ?? 0.1)}" value="${esc(settings.label_width_mm ?? '')}"></label>
      ${curSense !== 'continuous' && lf.supported !== false ? `<label>标签长 mm<input data-print-setting="label_length_mm" type="number" min="${esc(lf.min)}" max="${esc(lf.max)}" step="${esc(lf.step ?? 0.1)}" value="${esc(settings.label_length_mm ?? '')}"></label>` : ''}
      ${curSense !== 'continuous' && gf?.supported !== false ? `<label>${curSense === 'black_mark' ? '黑标高度 mm' : '间隙高度 mm'}<input data-print-setting="gap_mm" type="number" min="${esc(gf?.min ?? 0)}" max="${esc(gf?.max ?? 25.4)}" step="${esc(gf?.step ?? 0.1)}" value="${esc(settings.gap_mm ?? 3)}"></label>` : ''}
      ${curSense === 'black_mark' && of?.supported !== false ? `<label>黑标偏移 mm<input data-print-setting="gap_offset_mm" type="number" min="${esc(of?.min ?? 0)}" max="${esc(of?.max ?? lf.max)}" step="${esc(of?.step ?? 0.1)}" value="${esc(settings.gap_offset_mm ?? 0)}"></label>` : ''}
    </div>` : '';
  const parsedRaw = code === 'raw' ? parseTdrjMediaBlockBase64(settings.media_block_base64) : null;
  const rawBlock = code === 'raw' ? `<div class="supply-select-field"><label for="${id('tdrj-raw')}">官方纸张文件 ${info('导入官方工具导出的纸张文件')}<input id="${id('tdrj-raw')}" type="file" data-tdrj-media-file></label><span class="sub">${parsedRaw ? `已导入（${parsedRaw.widthMm}${parsedRaw.lengthMm ? `×${parsedRaw.lengthMm}` : ''} mm）` : '尚未导入'}</span></div>` : '';
  const modeVals = fields.mode?.values || [];
  const modeCtrl = fields.mode?.supported && modeVals.length > 1 ? `<label>打印品质<select data-print-setting="mode">${modeVals.map((v) => option(v, v === 'high_quality' ? '高品质' : '标准', settings.mode || 'standard')).join('')}</select></label>` : '';
  const cutVals = fields.cut_mode?.values || ['none'];
  const cutCtrl = fields.cut_mode?.supported && cutVals.length > 1 ? `<label>切割方式<select data-print-setting="cut_mode">${cutVals.map((v) => option(v, TDRJ_CUT_LABELS[v] || v, settings.cut_mode || 'none')).join('')}</select></label>${settings.cut_mode === 'every_n' ? numeric('cut_every_n', '每 N 张') : ''}` : '';
  const waitCtrl = fields.wait_sec?.supported ? numeric('wait_sec', '张间等待 s', true) : '';
  const cutEndCheck = fields.cut_at_end?.supported && settings.cut_mode !== 'none' ? switchRow({ label: '结束后切断', checked: settings.cut_at_end !== false, tip: '末张打完后自动裁切', attrs: 'data-print-setting="cut_at_end"' }) : '';
  const peelerCheck = fields.peeler?.supported ? switchRow({ label: '剥离器', checked: Boolean(settings.peeler), tip: '自动剥离底纸，与切刀互斥', attrs: 'data-print-setting="peeler"' }) : '';
  const isCont = code === 'custom' ? curSense === 'continuous' : code === 'raw' ? parsedRaw?.sensorMode === 'continuous' : activeTdrjPaper(capabilities, settings)?.sensor_mode === 'continuous';
  const contMin = fields.margin_mm?.continuous_min ?? 0, contMax = fields.margin_mm?.continuous_max ?? 127;
  const fmt = typeof formatMargin === 'function' ? formatMargin : (v) => (v == null ? '' : String(Number(Number(v).toFixed(2))));
  const bounds = { min: contMin, max: contMax };
  const marginInput = isCont && contMax > contMin ? `<label>设备边距 mm<input data-print-setting="margin_mm" type="number" min="${esc(fmt(contMin, bounds))}" max="${esc(fmt(contMax, bounds))}" step="any" value="${settings.margin_mm === null ? '' : esc(fmt(settings.margin_mm, bounds))}" placeholder="默认"></label>` : '';
  const rotCheck = fields.rotate_180?.supported ? switchRow({ label: '旋转 180°', checked: Boolean(settings.rotate_180), tip: '硬件旋转 180° 输出', attrs: 'data-print-setting="rotate_180"' }) : '';
  return `<div class="supply-select-field"><label for="${id('tdrj-media')}">纸张规格 ${info('选择标准纸张或自定义尺寸')}<select id="${id('tdrj-media')}" data-print-setting="media_code">${mediaGroups}</select></label></div>
    ${customBlock}${rawBlock}
    ${modeCtrl || cutCtrl || waitCtrl ? `<div class="pane-grid">${modeCtrl}${cutCtrl}${waitCtrl}</div>` : ''}
    ${cutEndCheck || peelerCheck ? `<div class="pane-checks">${cutEndCheck}${peelerCheck}</div>` : ''}
    <details class="more" ${foldAttrs(`${prefix}:more`)}><summary>${marginInput ? '边距与顺序' : '方向与顺序'}</summary>${marginInput ? `<div class="pane-grid">${marginInput}</div>` : ''}<div class="pane-checks">${rotCheck}${flag('mirror', '镜像打印')}${flag('reverse_order', '逆序打印')}${flag('collate', '整套重复')}</div></details>`;
}
