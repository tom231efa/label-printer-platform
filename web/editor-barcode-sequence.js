// Barcode partial-sequence shortcut: inspects selected digits inside barcode content,
// creates/updates a `substring` sequence reusing `editor-sequence.js`, and binds it back.
import {
  selectionFromOffsets, sequenceDefaults, sequenceValue, validateSequence,
} from './editor-sequence.js';
import { icon } from './icons.js';

const PLACEHOLDER_RE = /\{\{[^{}]*\}\}/g;
const MAX_DIGITS = 128;
const MAX_TEMPLATE_CHARS = 500;

const escHtml = (value) => String(value ?? '').replace(/[&<>"']/g, (c) => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;',
}[c]));

/**
 * Checks whether `[selectionStart, selectionEnd)` in `text` is a valid contiguous ASCII digit run
 * suitable for barcode partial numbering (not empty, <= 128 digits, not overlapping `{{...}}`).
 */
export function inspectBarcodeNumberSelection(text, selectionStart, selectionEnd) {
  const raw = String(text ?? '');
  if (!Number.isInteger(selectionStart) || !Number.isInteger(selectionEnd)
    || selectionStart < 0 || selectionEnd <= selectionStart || selectionEnd > raw.length) {
    return { valid: false, reason: '请先在条码内容中选中连续数字' };
  }
  const digits = raw.slice(selectionStart, selectionEnd);
  if (!/^\d+$/.test(digits)) {
    return { valid: false, reason: '局部流水号仅支持选中连续数字' };
  }
  if (digits.length > MAX_DIGITS) {
    return { valid: false, reason: `连续数字不能超过 ${MAX_DIGITS} 位` };
  }
  PLACEHOLDER_RE.lastIndex = 0;
  for (const match of raw.matchAll(PLACEHOLDER_RE)) {
    const mStart = match.index;
    const mEnd = mStart + match[0].length;
    if (selectionStart < mEnd && selectionEnd > mStart) {
      return { valid: false, reason: '不能对已有字段占位符设局部流水号' };
    }
  }
  return { valid: true, digits, start: selectionStart, end: selectionEnd };
}

/** Picks a sequence field name that does not collide with loaded dataset columns. */
export function pickSequenceFieldName(currentSequence = null, existingFields = []) {
  const taken = new Set((existingFields || []).map((f) => String(f || '').trim()).filter(Boolean));
  const preferred = String(currentSequence?.field || '').trim() || '打印序号';
  if (!taken.has(preferred)) return preferred;
  for (let i = 1; i <= 999; i++) {
    const candidate = `${preferred}${i}`.slice(0, 50);
    if (!taken.has(candidate)) return candidate;
  }
  return '条码序号';
}

/**
 * Turns the selected digit segment of a barcode's text into a `substring` sequence and binds it.
 * - Plain text (<= 500 chars, no other `{{...}}`): stores the entire barcode text in `substring_template`
 *   with exact character offsets and sets `boundText = "{{field}}"`.
 * - Text containing existing `{{...}}` placeholders (or > 500 chars): stores the selected digits in
 *   `substring_template` and replaces only the selected range with `{{field}}` to preserve other fields.
 */
export function applyBarcodePartialSequence({
  text,
  selectionStart,
  selectionEnd,
  currentSequence = null,
  existingFields = [],
}) {
  const raw = String(text ?? '');
  const check = inspectBarcodeNumberSelection(raw, selectionStart, selectionEnd);
  if (!check.valid) throw new Error(check.reason);

  const field = pickSequenceFieldName(currentSequence, existingFields);
  const base = { ...sequenceDefaults(), ...(currentSequence || {}) };
  const hasOtherPlaceholder = /\{\{[^{}]+\}\}/.test(raw);
  const useWholeTemplate = !hasOtherPlaceholder && [...raw].length <= MAX_TEMPLATE_CHARS;

  let sequence;
  let boundText;
  if (useWholeTemplate) {
    const offsets = selectionFromOffsets(raw, selectionStart, selectionEnd);
    sequence = {
      ...base,
      enabled: true,
      field,
      mode: 'substring',
      substring_template: raw,
      substring_start: offsets.substring_start,
      substring_length: offsets.substring_length,
      substring_kind: 'numeric',
      step: 1,
      repeat: 1,
      prefix: '',
      suffix: '',
      limit: '',
      thousand_sep: false,
      continue_offset: 0,
    };
    boundText = `{{${field}}}`;
  } else {
    sequence = {
      ...base,
      enabled: true,
      field,
      mode: 'substring',
      substring_template: check.digits,
      substring_start: 0,
      substring_length: check.digits.length,
      substring_kind: 'numeric',
      step: 1,
      repeat: 1,
      prefix: '',
      suffix: '',
      limit: '',
      thousand_sep: false,
      continue_offset: 0,
    };
    boundText = `${raw.slice(0, selectionStart)}{{${field}}}${raw.slice(selectionEnd)}`;
  }

  validateSequence(sequence);
  const preview = [0, 1, 2].map((i) => {
    const val = sequenceValue(sequence, i);
    return boundText.replaceAll(`{{${field}}}`, val);
  });
  return {
    sequence,
    boundText,
    field,
    selectedDigits: check.digits,
    preview,
  };
}

/** Returns a short preview line (e.g. `连号：A001 → A002 → A003`) when the barcode binds the active sequence. */
export function barcodeSequencePreviewSummary(text, sequence) {
  if (!sequence?.enabled || !sequence.field) return '';
  const raw = String(text ?? '');
  const token = `{{${sequence.field}}}`;
  if (!raw.includes(token)) return '';
  try {
    const samples = [0, 1, 2].map((i) => raw.replaceAll(token, sequenceValue(sequence, i)));
    const joined = samples.join(' → ');
    return `流水号：${joined.length > 48 ? `${joined.slice(0, 47)}…` : joined}`;
  } catch {
    return '';
  }
}

/** Renders the compact `局部连号` icon button placed alongside the barcode content label. */
export function renderBarcodePartialSeqButtonHtml({ attr = 'data-ed-barcode-seq="1"' } = {}) {
  return `<button type="button" class="cmd barcode-seq-btn" ${attr} data-ed-barcode-seq-btn="1" data-tip="局部流水号" aria-label="局部流水号" disabled>${icon('barcodeSeq')}</button>`;
}

/**
 * Delegated DOM binder that keeps the `局部连号` icon button enabled strictly while a valid
 * contiguous digit span is selected in `[data-ed-barcode-text="1"]`, without losing focus on click.
 */
export function bindBarcodeSequenceControl(container, { onApply }) {
  if (!container) return () => {};
  let cached = null;

  const findPair = (origin) => {
    const root = origin?.closest?.('.barcode-text-field') || container.querySelector('.barcode-text-field');
    if (!root) return { textarea: null, button: null };
    return {
      textarea: root.querySelector('textarea[data-ed-barcode-text="1"]'),
      button: root.querySelector('[data-ed-barcode-seq-btn="1"]'),
    };
  };

  const syncButton = (textarea) => {
    const { button } = findPair(textarea);
    if (!textarea || !button) return;
    if (textarea.disabled) {
      button.disabled = true;
      cached = null;
      return;
    }
    const start = textarea.selectionStart;
    const end = textarea.selectionEnd;
    const check = inspectBarcodeNumberSelection(textarea.value, start, end);
    button.disabled = !check.valid;
    cached = check.valid ? { textarea, text: textarea.value, start, end } : null;
  };

  const onSelectionChange = (event) => {
    const ta = event.target?.closest?.('textarea[data-ed-barcode-text="1"]');
    if (ta) syncButton(ta);
  };

  const onPointerDown = (event) => {
    const btn = event.target?.closest?.('[data-ed-barcode-seq-btn="1"]');
    if (btn && !btn.disabled) {
      // Keep textarea focus & selection alive so focusout doesn't prematurely re-render the panel.
      event.preventDefault();
    }
  };

  const onClick = (event) => {
    const btn = event.target?.closest?.('[data-ed-barcode-seq-btn="1"]');
    if (!btn || btn.disabled) return;
    const { textarea } = findPair(btn);
    if (!textarea || textarea.disabled) return;
    let start = textarea.selectionStart;
    let end = textarea.selectionEnd;
    let check = inspectBarcodeNumberSelection(textarea.value, start, end);
    if (!check.valid && cached && cached.textarea === textarea && cached.text === textarea.value) {
      start = cached.start;
      end = cached.end;
      check = inspectBarcodeNumberSelection(textarea.value, start, end);
    }
    if (!check.valid) {
      btn.disabled = true;
      return;
    }
    cached = null;
    onApply?.({ textarea, start, end, text: textarea.value });
  };

  const events = ['select', 'keyup', 'mouseup', 'pointerup', 'input', 'focus'];
  for (const name of events) container.addEventListener(name, onSelectionChange);
  container.addEventListener('pointerdown', onPointerDown);
  container.addEventListener('mousedown', onPointerDown);
  container.addEventListener('click', onClick);

  return () => {
    for (const name of events) container.removeEventListener(name, onSelectionChange);
    container.removeEventListener('pointerdown', onPointerDown);
    container.removeEventListener('mousedown', onPointerDown);
    container.removeEventListener('click', onClick);
  };
}
