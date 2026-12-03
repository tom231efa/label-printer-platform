// Pure Date/Time object formatting, calendar arithmetic and update-trigger engine.
// Zero DOM dependencies; supports injected reference clocks so every page in a print job
// shares the exact same base timestamp and can be deterministically unit-tested.
//
// Supports Brother P-touch Editor & Epson Label Editor date/time workflows:
// - Update triggers: manual / at_open / at_save / at_print.
// - Calendar offsets (years/months/weeks/days/hours/minutes), bound database-field offsets,
//   and half-width / full-width digits.
// - Preset format list covers standard ISO / zh-CN / US / 12h / 24h patterns (vendor lists depend on OS locale).

export const DATETIME_UPDATE_MODE_IDS = ['at_print', 'manual', 'at_open', 'at_save'];
export const DATETIME_OFFSET_UNITS = [
  { id: 'years', label: '年' },
  { id: 'months', label: '月' },
  { id: 'weeks', label: '周' },
  { id: 'days', label: '日' },
  { id: 'hours', label: '时' },
  { id: 'minutes', label: '分' },
];
const OFFSET_UNIT_IDS = new Set(DATETIME_OFFSET_UNITS.map((u) => u.id));

/**
 * Platform-convention preset formats (official Brother/Epson lists depend on OS locale at runtime).
 * Token vocabulary: YYYY, YY, MM, M, DD, D, HH, H, hh, h, mm, m, ss, s, dddd, ddd, AA (上午/下午), A (AM/PM), a (am/pm).
 * Literal text can be escaped with square brackets, e.g. `[EXP ]YYYY-MM-DD`.
 */
function dynamicDatePreset(id, group, pattern, examplePattern = pattern) {
  return {
    id,
    group,
    pattern,
    get label() {
      return `${pattern}（${formatDateTime(new Date(), examplePattern)}）`;
    },
  };
}

export const DATETIME_FORMATS = [
  dynamicDatePreset('iso_date', '日期', 'YYYY-MM-DD'),
  dynamicDatePreset('slash_date', '日期', 'YYYY/MM/DD'),
  dynamicDatePreset('dot_date', '日期', 'YYYY.MM.DD'),
  { id: 'cn_date', group: '日期', label: 'YYYY年MM月DD日', pattern: 'YYYY年MM月DD日' },
  { id: 'cn_date_short', group: '日期', label: 'YYYY年M月D日', pattern: 'YYYY年M月D日' },
  dynamicDatePreset('short_year_slash', '日期', 'YY/MM/DD'),
  { id: 'us_date', group: '日期', label: 'MM/DD/YYYY', pattern: 'MM/DD/YYYY' },
  { id: 'eu_date', group: '日期', label: 'DD/MM/YYYY', pattern: 'DD/MM/YYYY' },
  { id: 'ym_dash', group: '日期', label: 'YYYY-MM', pattern: 'YYYY-MM' },
  { id: 'ym_cn', group: '日期', label: 'YYYY年MM月', pattern: 'YYYY年MM月' },
  dynamicDatePreset('date_weekday', '日期', 'YYYY-MM-DD ddd', 'ddd'),
  { id: 'cn_date_weekday', group: '日期', label: 'YYYY年MM月DD日 dddd', pattern: 'YYYY年MM月DD日 dddd' },
  { id: 'time_24', group: '时间', label: 'HH:mm（24 小时）', pattern: 'HH:mm' },
  { id: 'time_24_sec', group: '时间', label: 'HH:mm:ss（24 小时含秒）', pattern: 'HH:mm:ss' },
  { id: 'time_12_en', group: '时间', label: 'hh:mm A（12 小时 AM/PM）', pattern: 'hh:mm A' },
  { id: 'time_12_cn', group: '时间', label: 'AA hh:mm（上午/下午）', pattern: 'AA hh:mm' },
  { id: 'time_cn', group: '时间', label: 'HH时mm分', pattern: 'HH时mm分' },
  { id: 'time_cn_sec', group: '时间', label: 'HH时mm分ss秒', pattern: 'HH时mm分ss秒' },
  { id: 'dt_iso', group: '日期与时间', label: 'YYYY-MM-DD HH:mm', pattern: 'YYYY-MM-DD HH:mm' },
  { id: 'dt_iso_sec', group: '日期与时间', label: 'YYYY-MM-DD HH:mm:ss', pattern: 'YYYY-MM-DD HH:mm:ss' },
  { id: 'dt_slash', group: '日期与时间', label: 'YYYY/MM/DD HH:mm', pattern: 'YYYY/MM/DD HH:mm' },
  { id: 'dt_cn', group: '日期与时间', label: 'YYYY年MM月DD日 HH:mm', pattern: 'YYYY年MM月DD日 HH:mm' },
  { id: 'dt_12', group: '日期与时间', label: 'YYYY-MM-DD hh:mm A', pattern: 'YYYY-MM-DD hh:mm A' },
];

export function datetimeUpdateModesForAdapter(adapter = '') {
  if (adapter === 'epson_labelworks') {
    return [
      { id: 'manual', label: '不更新' },
      { id: 'at_open', label: '打开文件时更新' },
      { id: 'at_save', label: '保存时更新' },
      { id: 'at_print', label: '打印时更新' },
    ];
  }
  return [
    { id: 'at_print', label: '打印时取值' },
    { id: 'manual', label: '不更新' },
    { id: 'at_open', label: '打开文件时更新' },
    { id: 'at_save', label: '保存时更新' },
  ];
}

export function defaultDateTimeOffset() {
  return { years: 0, months: 0, weeks: 0, days: 0, hours: 0, minutes: 0 };
}

const pad2 = (n) => String(Math.trunc(n)).padStart(2, '0');
const WEEKDAYS_FULL = ['星期日', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六'];
const WEEKDAYS_SHORT = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];

/** Formats a local Date as `YYYY-MM-DDTHH:mm:ss` without UTC shift. */
export function toLocalIsoString(date) {
  const d = date instanceof Date && !Number.isNaN(date.getTime()) ? date : new Date();
  return `${String(d.getFullYear()).padStart(4, '0')}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}

/** Parses `YYYY-MM-DD` or `YYYY-MM-DDTHH:mm[:ss]` as local calendar time, rejecting invalid dates (e.g. Feb 29 on non-leap years). */
export function parseLocalDateTime(value) {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  const match = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})(?:[T\s](\d{2}):(\d{2})(?::(\d{2}))?)?$/);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  const hour = match[4] != null ? Number(match[4]) : 0;
  const minute = match[5] != null ? Number(match[5]) : 0;
  const second = match[6] != null ? Number(match[6]) : 0;
  if (month < 1 || month > 12 || day < 1 || day > 31 || hour > 23 || minute > 59 || second > 59) return null;
  const d = new Date(year, month - 1, day, hour, minute, second, 0);
  d.setFullYear(year);
  if (d.getFullYear() !== year || d.getMonth() !== month - 1 || d.getDate() !== day) return null;
  return d;
}

export function daysInMonth(year, monthIndex) {
  // Day 0 of monthIndex + 1 gives exact last day of monthIndex, handling leap years automatically.
  const d = new Date(year, monthIndex + 1, 0);
  d.setFullYear(year);
  return d.getDate();
}

/**
 * Adds/subtracts calendar units in canonical order: years -> months -> weeks -> days -> hours -> minutes.
 * Year/month additions clamp day-of-month to the target month's last valid day (e.g. Jan 31 + 1m -> Feb 28/29).
 */
export function applyDateOffset(baseDate, offset = {}) {
  const src = baseDate instanceof Date && !Number.isNaN(baseDate.getTime()) ? baseDate : new Date();
  const years = Math.trunc(Number(offset.years || 0));
  const months = Math.trunc(Number(offset.months || 0));
  const weeks = Math.trunc(Number(offset.weeks || 0));
  const days = Math.trunc(Number(offset.days || 0));
  const hours = Math.trunc(Number(offset.hours || 0));
  const minutes = Math.trunc(Number(offset.minutes || 0));

  const totalMonths = src.getFullYear() * 12 + src.getMonth() + years * 12 + months;
  const targetYear = Math.floor(totalMonths / 12);
  const targetMonth = ((totalMonths % 12) + 12) % 12;
  const clampedDay = Math.min(src.getDate(), daysInMonth(targetYear, targetMonth));

  const result = new Date(targetYear, targetMonth, clampedDay, src.getHours(), src.getMinutes(), src.getSeconds(), 0);
  result.setFullYear(targetYear);
  if (weeks || days) result.setDate(result.getDate() + weeks * 7 + days);
  if (hours) result.setHours(result.getHours() + hours);
  if (minutes) result.setMinutes(result.getMinutes() + minutes);
  return result;
}

export function toFullWidthDigits(text) {
  return String(text ?? '').replace(/[0-9]/g, (d) => String.fromCharCode(0xff10 + Number(d)));
}

const TOKEN_RE = /\[([^\]]*)\]|YYYY|YY|MM|M|DD|D|HH|H|hh|h|mm|m|ss|s|dddd|ddd|AA|A|a/g;

export function formatDateTime(date, pattern = 'YYYY-MM-DD', { halfWidth = true } = {}) {
  const d = date instanceof Date && !Number.isNaN(date.getTime()) ? date : new Date();
  const year = d.getFullYear();
  const month = d.getMonth() + 1;
  const day = d.getDate();
  const hours24 = d.getHours();
  const hours12 = hours24 % 12 || 12;
  const minutes = d.getMinutes();
  const seconds = d.getSeconds();
  const dow = d.getDay();

  const formatted = String(pattern || 'YYYY-MM-DD').replace(TOKEN_RE, (token, escaped) => {
    if (escaped !== undefined) return escaped;
    switch (token) {
      case 'YYYY': return String(year).padStart(4, '0');
      case 'YY': return String(Math.abs(year) % 100).padStart(2, '0');
      case 'MM': return pad2(month);
      case 'M': return String(month);
      case 'DD': return pad2(day);
      case 'D': return String(day);
      case 'HH': return pad2(hours24);
      case 'H': return String(hours24);
      case 'hh': return pad2(hours12);
      case 'h': return String(hours12);
      case 'mm': return pad2(minutes);
      case 'm': return String(minutes);
      case 'ss': return pad2(seconds);
      case 's': return String(seconds);
      case 'dddd': return WEEKDAYS_FULL[dow];
      case 'ddd': return WEEKDAYS_SHORT[dow];
      case 'AA': return hours24 < 12 ? '上午' : '下午';
      case 'A': return hours24 < 12 ? 'AM' : 'PM';
      case 'a': return hours24 < 12 ? 'am' : 'pm';
      default: return token;
    }
  });
  return halfWidth === false ? toFullWidthDigits(formatted) : formatted;
}

/**
 * Parses an integer offset from the bound database field.
 */
export function resolveFieldOffset(object, row = {}) {
  const field = typeof object?.dt_offset_field === 'string' ? object.dt_offset_field.trim() : '';
  if (!field) return { used: false, unit: 'days', delta: 0, error: '' };
  const unit = OFFSET_UNIT_IDS.has(object.dt_offset_field_unit) ? object.dt_offset_field_unit : 'days';
  const sign = object.dt_offset_field_sign === -1 ? -1 : 1;
  if (!row || !Object.hasOwn(row, field)) {
    return { used: true, unit, delta: 0, error: `偏移字段“${field}”不存在` };
  }
  const raw = String(row[field] ?? '');
  const trimmed = raw.trim();
  if (!trimmed || !/^[+-]?\d+$/.test(trimmed)) {
    return { used: true, unit, delta: 0, error: `偏移字段“${field}”须为整数` };
  }
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || Math.abs(value) > 100_000) {
    return { used: true, unit, delta: 0, error: `偏移字段“${field}”超出 ±100000` };
  }
  return { used: true, unit, delta: value * sign, error: '' };
}

/**
 * Resolves the display text of a `datetime` object using `now` (reference clock) and `row`.
 * When `strict=true` (final print/PDF output), invalid database field offsets throw an Error.
 */
export function resolveDateTimeText(object, { now = new Date(), row = {}, strict = false } = {}) {
  const mode = DATETIME_UPDATE_MODE_IDS.includes(object?.dt_update_mode) ? object.dt_update_mode : 'at_print';
  const fallbackNow = now instanceof Date && !Number.isNaN(now.getTime()) ? now : new Date();
  let baseDate = fallbackNow;
  let warning = '';

  if (mode !== 'at_print') {
    const parsed = parseLocalDateTime(object?.dt_fixed_value);
    if (parsed) baseDate = parsed;
    else if (object?.dt_fixed_value) warning = '固定时间无效，已用当前时间';
  }

  const fixedOffset = { ...defaultDateTimeOffset(), ...(object?.dt_offset || {}) };
  const fieldOffset = resolveFieldOffset(object, row);
  if (fieldOffset.error) {
    if (strict) throw new Error(fieldOffset.error);
    warning = warning ? `${warning}；${fieldOffset.error}` : fieldOffset.error;
  } else if (fieldOffset.used) {
    fixedOffset[fieldOffset.unit] = Math.trunc(Number(fixedOffset[fieldOffset.unit] || 0)) + fieldOffset.delta;
  }

  const effectiveDate = applyDateOffset(baseDate, fixedOffset);
  const pattern = typeof object?.dt_format === 'string' && object.dt_format.length ? object.dt_format : 'YYYY-MM-DD';
  const text = formatDateTime(effectiveDate, pattern, { halfWidth: object?.dt_half_width !== false });
  return { text, warning, baseDate, effectiveDate };
}

/**
 * Refreshes `dt_fixed_value` for all `datetime` objects whose `dt_update_mode` matches `trigger`
 * (`'at_open'` when opening/importing a template, `'at_save'` before saving).
 */
export function refreshDocumentDateTimes(doc, trigger, now = new Date()) {
  if (!['at_open', 'at_save'].includes(trigger) || !Array.isArray(doc?.objects)) return 0;
  const stamp = toLocalIsoString(now);
  let count = 0;
  for (const o of doc.objects) {
    if (o.type === 'datetime' && o.dt_update_mode === trigger) {
      o.dt_fixed_value = stamp;
      count++;
    }
  }
  return count;
}

export function validateDateTimeObject(o) {
  if (o.dt_format != null && (typeof o.dt_format !== 'string' || !o.dt_format.length || o.dt_format.length > 120)) {
    throw new Error('日期格式须为 1–120 个字符');
  }
  if (o.dt_update_mode != null && !DATETIME_UPDATE_MODE_IDS.includes(o.dt_update_mode)) {
    throw new Error('不支持该更新方式');
  }
  if (o.dt_fixed_value != null && o.dt_fixed_value !== '' && !parseLocalDateTime(o.dt_fixed_value)) {
    throw new Error('固定时间格式无效');
  }
  if (o.dt_half_width != null && typeof o.dt_half_width !== 'boolean') {
    throw new Error('半角数字设置无效');
  }
  if (o.dt_offset != null) {
    if (typeof o.dt_offset !== 'object' || Array.isArray(o.dt_offset)) throw new Error('日期偏移设置无效');
    for (const unit of OFFSET_UNIT_IDS) {
      if (o.dt_offset[unit] != null) {
        const v = Number(o.dt_offset[unit]);
        if (!Number.isInteger(v) || Math.abs(v) > 9999) {
          throw new Error('日期偏移须为 -9999 至 9999 整数');
        }
      }
    }
  }
  if (o.dt_offset_field != null && (typeof o.dt_offset_field !== 'string' || o.dt_offset_field.length > 500)) {
    throw new Error('偏移字段名无效');
  }
  if (o.dt_offset_field_unit != null && !OFFSET_UNIT_IDS.has(o.dt_offset_field_unit)) {
    throw new Error('偏移单位无效');
  }
  if (o.dt_offset_field_sign != null && o.dt_offset_field_sign !== 1 && o.dt_offset_field_sign !== -1) {
    throw new Error('偏移方向无效');
  }
}
