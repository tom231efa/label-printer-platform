import test from 'node:test';
import assert from 'node:assert/strict';
import {
  bindText, change, clone, createObject, createState, historyStep, syncLinkedText,
} from '../web/editor-model.js';
import { renderBarcodePropertiesHtml } from '../web/editor-barcode.js';
import {
  applyBarcodePartialSequence, barcodeSequencePreviewSummary,
  inspectBarcodeNumberSelection, pickSequenceFieldName,
} from '../web/editor-barcode-sequence.js';

const CATALOG = [
  { id: 'CODE_128', name: 'Code 128', group: '1d', group_label: '一维条码', two_dimensional: false, supports_bar_height: true, supports_include_text: true, options: [] },
];

test('条码局部连号选区校验：仅允许连续数字且拒绝空选区、非数字、超长及占位符内选区', () => {
  assert.deepEqual(inspectBarcodeNumberSelection('ASSET-0001', 6, 10), {
    valid: true, digits: '0001', start: 6, end: 10,
  });
  assert.equal(inspectBarcodeNumberSelection('ASSET-0001', 6, 6).valid, false);
  assert.equal(inspectBarcodeNumberSelection('ASSET-0001', 0, 5).valid, false);
  assert.equal(inspectBarcodeNumberSelection('ASSET-0001', 5, 10).valid, false);
  assert.equal(inspectBarcodeNumberSelection('{{编号01}}-009', 4, 6).valid, false);
  assert.equal(inspectBarcodeNumberSelection('{{编号01}}-009', 9, 12).valid, true);
  assert.equal(inspectBarcodeNumberSelection('9'.repeat(129), 0, 129).valid, false);
  assert.equal(inspectBarcodeNumberSelection('9'.repeat(128), 0, 128).valid, true);
});

test('条码局部连号生成 substring 序列并绑定回条码，多页递增正确且保留前导零与 Unicode', () => {
  // Plain ASCII prefix + zero-padded digits with carry-over.
  const res = applyBarcodePartialSequence({
    text: 'SN-0099-A',
    selectionStart: 3,
    selectionEnd: 7,
  });
  assert.equal(res.field, '打印序号');
  assert.equal(res.boundText, '{{打印序号}}');
  assert.equal(res.sequence.enabled, true);
  assert.equal(res.sequence.mode, 'substring');
  assert.equal(res.sequence.substring_template, 'SN-0099-A');
  assert.equal(res.sequence.substring_start, 3);
  assert.equal(res.sequence.substring_length, 4);
  assert.equal(res.sequence.substring_kind, 'numeric');
  assert.deepEqual(
    [0, 1, 2].map((i) => bindText(res.boundText, {}, res.sequence, i)),
    ['SN-0099-A', 'SN-0100-A', 'SN-0101-A'],
  );

  // Surrogate-pair emoji prefix preserves exact codepoint offset without splitting UTF-16 pairs.
  const unicodeText = '🔧-005';
  const uStart = unicodeText.indexOf('005');
  const uRes = applyBarcodePartialSequence({
    text: unicodeText,
    selectionStart: uStart,
    selectionEnd: uStart + 3,
  });
  assert.equal(uRes.sequence.substring_start, 2); // 1 emoji codepoint + 1 hyphen
  assert.deepEqual(
    [0, 1, 2].map((i) => bindText(uRes.boundText, {}, uRes.sequence, i)),
    ['🔧-005', '🔧-006', '🔧-007'],
  );

  // Existing {{...}} placeholder in barcode text is preserved while selected digits increment.
  const mixedText = '{{批次}}-001';
  const mStart = mixedText.indexOf('001');
  const mRes = applyBarcodePartialSequence({
    text: mixedText,
    selectionStart: mStart,
    selectionEnd: mStart + 3,
    existingFields: ['批次', '打印序号'],
  });
  assert.equal(mRes.field, '打印序号1');
  assert.equal(mRes.boundText, '{{批次}}-{{打印序号1}}');
  assert.deepEqual(
    [0, 1, 2].map((i) => bindText(mRes.boundText, { 批次: 'B26' }, mRes.sequence, i)),
    ['B26-001', 'B26-002', 'B26-003'],
  );

  // Collision helper avoids dataset columns.
  assert.equal(pickSequenceFieldName({ field: '打印序号' }, ['打印序号', '打印序号1']), '打印序号2');
});

test('条码属性面板渲染局部连号图标按钮（默认禁用）与连号预览，撤销同时还原文本与序列', () => {
  const esc = (v) => String(v ?? '');
  const state = createState();
  const bc = createObject('barcode', state.document, { symbology: 'CODE_128', text: 'ITEM-001' });
  const linkedText = createObject('text', state.document, { text: 'ITEM-001', link_id: 'lk-1' });
  bc.link_id = 'lk-1';
  state.document.objects.push(bc, linkedText);

  const beforeHtml = renderBarcodePropertiesHtml(bc, {
    barcodeTypes: CATALOG, dpi: 360, sequence: state.sequence, esc, info: () => '', tip: () => '',
  });
  assert.match(beforeHtml, /data-ed-barcode-seq-btn="1"[^>]*data-tip="局部流水号"[^>]*aria-label="局部流水号"[^>]*disabled/);
  assert.doesNotMatch(beforeHtml, /barcode-seq-preview/);

  // Apply partial sequence inside change() so undo restores both text and sequence atomically.
  const res = applyBarcodePartialSequence({
    text: bc.text,
    selectionStart: 5,
    selectionEnd: 8,
    currentSequence: state.sequence,
  });
  change(state, (doc) => {
    const target = doc.objects.find((o) => o.id === bc.id);
    target.text = res.boundText;
    syncLinkedText(doc, target);
    doc.sequence = clone(res.sequence);
  });
  state.sequence = clone(res.sequence);

  assert.equal(state.document.objects[0].text, '{{打印序号}}');
  assert.equal(state.document.objects[1].text, '{{打印序号}}');
  assert.match(barcodeSequencePreviewSummary(state.document.objects[0].text, state.sequence), /ITEM-001 → ITEM-002 → ITEM-003/);

  const afterHtml = renderBarcodePropertiesHtml(state.document.objects[0], {
    barcodeTypes: CATALOG, dpi: 360, sequence: state.sequence, esc, info: () => '', tip: () => '',
  });
  assert.match(afterHtml, /barcode-seq-preview/);
  assert.match(afterHtml, /ITEM-001 → ITEM-002 → ITEM-003/);

  // Undo restores original text and disabled sequence.
  assert.equal(historyStep(state, 'undo'), true);
  assert.equal(state.document.objects[0].text, 'ITEM-001');
  assert.equal(state.document.objects[1].text, 'ITEM-001');
  assert.equal(state.sequence.enabled, false);
});
