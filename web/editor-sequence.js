// One deterministic generator is shared by field binding, previews and final output.
const MAX_SAFE = BigInt(Number.MAX_SAFE_INTEGER);
const MAX_SEGMENTS = 4;
const MAX_RESULT_CHARS = 255;
const SEQUENCE_MODES = new Set(['numeric', 'octal', 'hex', 'alphabetic', 'substring', 'segments']);
const SUBSTRING_KINDS = new Set(['numeric', 'alphabetic']);
const SEGMENT_KINDS = new Set(['numeric', 'alphabetic', 'string', 'newline']);
const RADICES = new Set([8, 10, 16]);
const MIN_START = -999_999_999;
const MAX_START = 999_999_999;
const MIN_STEP = -999_999;
const MAX_STEP = 999_999;

function checkOptionalSafeInt(value, min, max, message) {
  if (value == null) return;
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value < min || value > max) {
    throw new Error(message);
  }
}

function checkOptionalString(value, maxChars, message) {
  if (value == null) return;
  if (typeof value !== 'string' || [...value].length > maxChars) {
    throw new Error(message);
  }
}

function checkOptionalBool(value, message) {
  if (value != null && typeof value !== 'boolean') throw new Error(message);
}

/** Validates a document's `sequence` object (including all multi-segment entries) on load/save. */
export function validateSequence(sequence) {
  if (!sequence || typeof sequence !== 'object' || Array.isArray(sequence)) {
    throw new Error('流水号设置无效');
  }
  for (const flag of ['enabled', 'zero_fill', 'thousand_sep', 'reset_after_print', 'reset_per_record']) {
    checkOptionalBool(sequence[flag], '流水号设置无效');
  }
  checkOptionalString(sequence.field, 50, '流水号字段名过长');
  if (sequence.mode != null && (typeof sequence.mode !== 'string' || !SEQUENCE_MODES.has(sequence.mode))) {
    throw new Error('流水号模式无效');
  }
  if (sequence.radix != null && (typeof sequence.radix !== 'number' || !RADICES.has(sequence.radix))) {
    throw new Error('流水号进制无效');
  }
  checkOptionalSafeInt(sequence.start, MIN_START, MAX_START, '流水号起始值无效');
  checkOptionalString(sequence.start_text, 18, '流水号起始值无效');
  checkOptionalString(sequence.alpha_start, 32, '流水号起始值无效');
  checkOptionalSafeInt(sequence.step, MIN_STEP, MAX_STEP, '流水号步长无效');
  checkOptionalSafeInt(sequence.digits, 0, 16, '流水号位数须为 0–16');
  checkOptionalSafeInt(sequence.repeat, 1, 10_000, '流水号重复须为 1–10000');
  checkOptionalString(sequence.limit, 32, '流水号上下限过长');
  checkOptionalString(sequence.format, MAX_RESULT_CHARS, '流水号格式过长');
  checkOptionalString(sequence.prefix, 500, '流水号前后缀过长');
  checkOptionalString(sequence.suffix, 500, '流水号前后缀过长');
  checkOptionalString(sequence.substring_template, 500, '流水号基础文本过长');
  checkOptionalSafeInt(sequence.substring_start, 0, 500, '流水号局部递增设置无效');
  checkOptionalSafeInt(sequence.substring_length, 1, 500, '流水号局部递增设置无效');
  if (sequence.substring_kind != null && (typeof sequence.substring_kind !== 'string' || !SUBSTRING_KINDS.has(sequence.substring_kind))) {
    throw new Error('流水号局部递增设置无效');
  }
  checkOptionalSafeInt(sequence.continue_offset, 0, Number.MAX_SAFE_INTEGER, '流水号偏移无效');

  if (sequence.segments != null) {
    if (!Array.isArray(sequence.segments) || sequence.segments.length < 1 || sequence.segments.length > MAX_SEGMENTS) {
      throw new Error('流水号分段设置无效');
    }
    for (const seg of sequence.segments) {
      if (!seg || typeof seg !== 'object' || Array.isArray(seg)) {
        throw new Error('流水号分段设置无效');
      }
      if (typeof seg.kind !== 'string' || !SEGMENT_KINDS.has(seg.kind)) {
        throw new Error('流水号分段类型无效');
      }
      if (seg.kind === 'string') {
        checkOptionalString(seg.text, MAX_RESULT_CHARS, '流水号文字过长');
      } else if (seg.kind === 'alphabetic') {
        checkOptionalString(seg.alpha_start, 32, '流水号起始值无效');
        checkOptionalSafeInt(seg.step, MIN_STEP, MAX_STEP, '流水号步长无效');
        checkOptionalSafeInt(seg.repeat, 1, 10_000, '流水号重复须为 1–10000');
        checkOptionalString(seg.limit, 32, '流水号上下限过长');
      } else if (seg.kind === 'numeric') {
        if (seg.radix != null && (typeof seg.radix !== 'number' || !RADICES.has(seg.radix))) {
          throw new Error('流水号进制无效');
        }
        checkOptionalSafeInt(seg.start, MIN_START, MAX_START, '流水号起始值无效');
        checkOptionalString(seg.start_text, 18, '流水号起始值无效');
        checkOptionalSafeInt(seg.step, MIN_STEP, MAX_STEP, '流水号步长无效');
        checkOptionalSafeInt(seg.repeat, 1, 10_000, '流水号重复须为 1–10000');
        checkOptionalSafeInt(seg.digits, 0, 16, '流水号位数须为 0–16');
        checkOptionalBool(seg.zero_fill, '流水号分段设置无效');
        checkOptionalBool(seg.thousand_sep, '流水号分段设置无效');
        checkOptionalString(seg.limit, 32, '流水号上下限过长');
        checkOptionalString(seg.format, MAX_RESULT_CHARS, '流水号格式过长');
      }
    }
  }
}

export function defaultSegment(kind = 'numeric') {
  if (kind === 'string') return { kind: 'string', text: '' };
  if (kind === 'newline') return { kind: 'newline' };
  if (kind === 'alphabetic') return { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 1, limit: '' };
  return {
    kind: 'numeric', radix: 10, start: 1, start_text: '1', step: 1,
    repeat: 1, digits: 3, zero_fill: true, thousand_sep: false, limit: '', format: '',
  };
}

export function sequenceDefaults() {
  return {
    enabled: false, field: '打印序号', mode: 'numeric', radix: 10,
    start: 1, start_text: '1', step: 1, digits: 3, zero_fill: true,
    thousand_sep: false, limit: '', format: '', prefix: '', suffix: '',
    repeat: 1, alpha_start: 'A',
    substring_template: '设备-001-A', substring_start: 3, substring_length: 3,
    substring_kind: 'numeric',
    segments: [{ kind: 'string', text: 'A-' }, defaultSegment('numeric')],
    continue_offset: 0, reset_after_print: true, reset_per_record: false,
  };
}

function hasValue(value) {
  return value !== null && value !== undefined && String(value).trim() !== '';
}

function parseRadix(config) {
  if (config.mode === 'octal') return 8;
  if (config.mode === 'hex') return 16;
  const radix = Number(config.radix ?? 10);
  if (![8, 10, 16].includes(radix)) throw new Error('进制须为 8、10 或 16');
  return radix;
}

function parseBaseInteger(raw, radix, label) {
  if (radix === 10) {
    if (typeof raw === 'number') {
      if (!Number.isSafeInteger(raw)) throw new Error(`${label}须为整数`);
      return BigInt(raw);
    }
    const text = String(raw ?? '').trim();
    if (!/^[+-]?\d+$/.test(text)) throw new Error(`${label}须为十进制整数`);
    const value = BigInt(text);
    if (value > MAX_SAFE || value < -MAX_SAFE) throw new Error(`${label}超出数值范围`);
    return value;
  }
  const text = String(raw ?? '').trim();
  const pattern = radix === 8 ? /^([+-]?)([0-7]{1,16})$/ : /^([+-]?)([0-9a-fA-F]{1,16})$/;
  const match = text.match(pattern);
  if (!match) {
    throw new Error(radix === 8
      ? `${label}须为 1–16 位八进制数`
      : `${label}须为 1–16 位十六进制数`);
  }
  const prefix = radix === 8 ? '0o' : '0x';
  const magnitude = BigInt(`${prefix}${match[2]}`);
  const value = match[1] === '-' ? -magnitude : magnitude;
  if (value > MAX_SAFE || value < -MAX_SAFE) throw new Error(`${label}超出数值范围`);
  return value;
}

function position(config, index) {
  const repeat = Number(config.repeat ?? 1), step = Number(config.step ?? 1);
  if (!Number.isSafeInteger(index) || index < 0 || !Number.isSafeInteger(step)) {
    throw new Error('行号与步长须为有效整数');
  }
  if (!Number.isSafeInteger(repeat) || repeat < 1 || repeat > 10_000) {
    throw new Error('重复次数须为 1–10000');
  }
  const segment = Math.floor(index / repeat);
  return { segment, repeat, repeat_position: index % repeat, offset: BigInt(segment) * BigInt(step), step: BigInt(step) };
}

function applyLimit(start, stepBig, segment, limit) {
  if (limit === null) return start + BigInt(segment) * stepBig;
  if (stepBig === 0n) return start;
  if (stepBig > 0n) {
    if (limit < start) throw new Error('上限不能小于起始值');
    const cycle = (limit - start) / stepBig + 1n;
    return start + (BigInt(segment) % cycle) * stepBig;
  }
  if (limit > start) throw new Error('下限不能大于起始值');
  const absStep = -stepBig;
  const cycle = (start - limit) / absStep + 1n;
  return start - (BigInt(segment) % cycle) * absStep;
}

function addThousandSeparators(digitsText) {
  return digitsText.replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

function formatWithPattern(valueBig, pattern, forceThousandSep) {
  if (typeof pattern !== 'string' || [...pattern].length > MAX_RESULT_CHARS) {
    throw new Error(`格式不能超过 ${MAX_RESULT_CHARS} 字符`);
  }
  const firstHash = pattern.indexOf('#'), lastHash = pattern.lastIndexOf('#');
  if (firstHash < 0) throw new Error('格式须包含 1–9 个 #');
  const slot = pattern.slice(firstHash, lastHash + 1);
  if (!/^[#,]+$/.test(slot) || slot.includes(',,') || slot.startsWith(',') || slot.endsWith(',')) {
    throw new Error('格式中的 # 须连续');
  }
  const hashCount = [...slot].filter((ch) => ch === '#').length;
  if (hashCount < 1 || hashCount > 9) throw new Error('格式中的 # 须为 1–9 个');
  const zeroPad = firstHash > 0 && pattern[firstHash - 1] === '0';
  const prefixPart = zeroPad ? pattern.slice(0, firstHash - 1) : pattern.slice(0, firstHash);
  const suffixPart = pattern.slice(lastHash + 1);
  const useGrouping = slot.includes(',') || Boolean(forceThousandSep);
  const sign = valueBig < 0n ? '-' : '';
  let digits = String(valueBig < 0n ? -valueBig : valueBig);
  if (zeroPad) digits = digits.padStart(hashCount, '0');
  if (useGrouping) digits = addThousandSeparators(digits);
  return `${prefixPart}${sign}${digits}${suffixPart}`;
}

function signedDigits(value, digits, positiveSign = false, radix = 10, thousandSep = false) {
  const sign = value < 0n ? '-' : positiveSign ? '+' : '';
  let raw = (value < 0n ? -value : value).toString(radix).toUpperCase();
  if (digits > 0) raw = raw.padStart(digits, '0');
  if (radix === 10 && thousandSep) raw = addThousandSeparators(raw);
  return `${sign}${raw}`;
}

function numericSegmentValue(config, index) {
  const radix = parseRadix(config);
  const { segment, step } = position(config, index);
  const startRaw = radix === 10 ? config.start : (hasValue(config.start_text) ? config.start_text : config.start);
  const start = parseBaseInteger(startRaw, radix, radix === 10 ? '数字流水号起始值' : `${radix}进制起始值`);
  const limit = hasValue(config.limit) ? parseBaseInteger(config.limit, radix, '上下限值') : null;
  const result = applyLimit(start, step, segment, limit);
  if (result > MAX_SAFE || result < -MAX_SAFE) throw new Error('流水号超出数值范围');
  const format = typeof config.format === 'string' ? config.format : '';
  if (format) {
    if (radix !== 10) throw new Error('格式占位符仅支持十进制');
    return formatWithPattern(result, format, config.thousand_sep === true);
  }
  const digits = Number(config.digits ?? 0);
  if (!Number.isSafeInteger(digits) || digits < 0 || digits > 16) {
    throw new Error('补零位数须为 0–16');
  }
  const padWidth = config.zero_fill === false ? 0 : digits;
  return signedDigits(result, padWidth, false, radix, radix === 10 && config.thousand_sep === true);
}

function parseAlpha(text, label) {
  const clean = String(text ?? '').trim();
  if (clean.length < 1 || clean.length > 32 || !(/^[A-Z]+$/.test(clean) || /^[a-z]+$/.test(clean))) {
    throw new Error(`${label}须为 1–32 个同大小写字母`);
  }
  let value = 0n;
  for (const char of clean.toUpperCase()) value = value * 26n + BigInt(char.charCodeAt(0) - 64);
  return { value, lower: clean === clean.toLowerCase() };
}

function alphaValue(start, offset, { step = null, segment = null, limit = '' } = {}) {
  const parsed = parseAlpha(start, '字母起始值');
  let value;
  if (hasValue(limit) && step !== null && segment !== null) {
    const parsedLimit = parseAlpha(limit, '字母上下限');
    if (parsedLimit.lower !== parsed.lower) throw new Error('上下限与起始值大小写须一致');
    value = applyLimit(parsed.value, step, segment, parsedLimit.value);
  } else {
    value = parsed.value + offset;
  }
  if (value < 1n) throw new Error('字母不能递减到 A 之前');
  let result = '';
  while (value > 0n) { value -= 1n; result = String.fromCharCode(65 + Number(value % 26n)) + result; value /= 26n; }
  return parsed.lower ? result.toLowerCase() : result;
}

function selectedValue(sequence, index) {
  const { offset, segment, step } = position(sequence, index);
  const text = String(sequence.substring_template ?? ''), characters = [...text];
  const start = Number(sequence.substring_start), length = Number(sequence.substring_length);
  if (characters.length > 500 || !Number.isSafeInteger(start) || !Number.isSafeInteger(length) || start < 0 || length < 1 || start + length > characters.length) {
    throw new Error('请选择有效的递增片段');
  }
  const token = characters.slice(start, start + length).join(''); let replacement;
  if (sequence.substring_kind === 'alphabetic') {
    replacement = alphaValue(token, offset, { step, segment, limit: sequence.limit });
  } else if ((sequence.substring_kind || 'numeric') === 'numeric') {
    const match = token.match(/^([+-]?)(\d{1,128})$/);
    if (!match) throw new Error('数字片段须为不超过 128 位整数');
    const startBig = BigInt(token);
    let valueBig;
    if (hasValue(sequence.limit)) {
      const limitText = String(sequence.limit).trim();
      if (!/^[+-]?\d{1,128}$/.test(limitText)) throw new Error('数字上下限须为整数');
      valueBig = applyLimit(startBig, step, segment, BigInt(limitText));
    } else {
      valueBig = startBig + offset;
    }
    replacement = signedDigits(valueBig, match[2].length, match[1] === '+', 10, sequence.thousand_sep === true);
  } else throw new Error('局部递增类型无效');
  return characters.slice(0, start).join('') + replacement + characters.slice(start + length).join('');
}

function segmentsValue(sequence, index) {
  const segments = sequence.segments;
  if (!Array.isArray(segments) || segments.length < 1 || segments.length > MAX_SEGMENTS) {
    throw new Error(`多段连号须为 1–${MAX_SEGMENTS} 段`);
  }
  const pieces = segments.map((seg, i) => {
    if (!seg || typeof seg !== 'object') throw new Error(`第 ${i + 1} 段配置无效`);
    if (seg.kind === 'string') {
      const text = String(seg.text ?? '');
      if ([...text].length > MAX_RESULT_CHARS) throw new Error(`第 ${i + 1} 段文字超过 ${MAX_RESULT_CHARS} 字`);
      return text;
    }
    if (seg.kind === 'newline') return '\n';
    if (seg.kind === 'numeric') return numericSegmentValue(seg, index);
    if (seg.kind === 'alphabetic') {
      const { offset, segment, step } = position(seg, index);
      return alphaValue(seg.alpha_start ?? 'A', offset, { step, segment, limit: seg.limit });
    }
    throw new Error(`第 ${i + 1} 段类型无效`);
  });
  return pieces.join('');
}

function effectiveIndex(sequence, index) {
  const offset = Number(sequence?.continue_offset ?? 0);
  if (!Number.isSafeInteger(offset) || offset < 0) throw new Error('续打偏移须为非负整数');
  if (!Number.isSafeInteger(index) || index < 0) throw new Error('行号与步长须为有效整数');
  const combined = offset + index;
  if (!Number.isSafeInteger(combined)) throw new Error('流水号超出范围');
  return combined;
}

export function sequenceValue(sequence, index = 0) {
  if ([sequence.prefix, sequence.suffix].some((value) => value != null && (typeof value !== 'string' || [...value].length > 500))) {
    throw new Error('前后缀各不能超过 500 字符');
  }
  const resolvedIndex = effectiveIndex(sequence, index);
  const mode = sequence.mode || 'numeric';
  let value;
  if (mode === 'numeric' || mode === 'octal' || mode === 'hex') {
    value = numericSegmentValue(sequence, resolvedIndex);
  } else if (mode === 'alphabetic') {
    const { offset, segment, step } = position(sequence, resolvedIndex);
    value = alphaValue(sequence.alpha_start ?? 'A', offset, { step, segment, limit: sequence.limit });
  } else if (mode === 'substring') {
    value = selectedValue(sequence, resolvedIndex);
  } else if (mode === 'segments') {
    value = segmentsValue(sequence, resolvedIndex);
  } else {
    throw new Error('流水号模式无效');
  }
  const combined = `${sequence.prefix || ''}${value}${sequence.suffix || ''}`;
  if (mode === 'segments' && [...combined].length > MAX_RESULT_CHARS) {
    throw new Error(`连号结果超过 ${MAX_RESULT_CHARS} 字符`);
  }
  return combined;
}

export const MAX_EXPAND_SEQUENCE_COUNT = 1000;

export function expandSequence(sequence, count, startIndex = 0) {
  if (!Number.isSafeInteger(count) || count < 1 || count > MAX_EXPAND_SEQUENCE_COUNT) {
    throw new Error(`填充行数须为 1–${MAX_EXPAND_SEQUENCE_COUNT}`);
  }
  if (!Number.isSafeInteger(startIndex) || startIndex < 0) {
    throw new Error('起始序号须为非负整数');
  }
  validateSequence(sequence);
  return Array.from({ length: count }, (_, n) => sequenceValue(sequence, startIndex + n));
}

export function previewSequence(sequence, count = 6, startIndex = 0) {
  if (!Number.isSafeInteger(count) || count < 1 || count > 100) throw new Error('预览数量须为 1–100');
  const mode = sequence.mode || 'numeric';
  const values = expandSequence(sequence, count, startIndex);
  return values.map((value, n) => {
    const index = startIndex + n;
    const resolved = effectiveIndex(sequence, index);
    const info = mode === 'segments'
      ? { segment: resolved, repeat: 1, repeat_position: 0 }
      : position(sequence, resolved);
    return { index, segment: info.segment, repeat_position: info.repeat_position, repeat: info.repeat, value };
  });
}

export function advanceSequence(sequence, consumedCount) {
  const next = structuredClone(sequence);
  if (!next?.enabled || next.reset_after_print !== false) return next;
  if (!Number.isSafeInteger(consumedCount) || consumedCount < 0) throw new Error('推进数量须为非负整数');
  if (consumedCount === 0) return next;
  const current = Number(next.continue_offset ?? 0);
  if (!Number.isSafeInteger(current) || current < 0 || !Number.isSafeInteger(current + consumedCount)) {
    throw new Error('续打偏移超出范围');
  }
  next.continue_offset = current + consumedCount;
  return next;
}

export function resetSequenceProgress(sequence) {
  return { ...structuredClone(sequence), continue_offset: 0 };
}

export function selectionFromOffsets(text, start, end) {
  const boundaries = [0]; let offset = 0;
  for (const char of text) { offset += char.length; boundaries.push(offset); }
  const first = boundaries.indexOf(start), last = boundaries.indexOf(end);
  if (first < 0 || last <= first) throw new Error('请完整选中至少一个字符');
  return { substring_start: first, substring_length: last - first };
}
