import test from 'node:test';
import assert from 'node:assert/strict';
import {
  normalizeIssues, summarizeIssues, createIssueState,
  renderIssueTriggerHtml, renderIssueListHtml,
} from '../web/issues.js';
import {
  displayLabelLengthMm, formatLabelLength, formatLabelLengthWithUnit, splitMargins,
} from '../web/editor-page.js';
import { pageCutStatus, cutStatusBadge } from '../web/editor-native-print.js';
import { defaultPrintSettings, jobCutStatus } from '../web/print-settings.js';

test('issue widget renders nothing when empty and escalates count, tone and aria-label', () => {
  const empty = summarizeIssues([]);
  assert.equal(empty.count, 0);
  assert.equal(empty.tone, '');
  assert.equal(empty.ariaLabel, '');
  assert.equal(renderIssueTriggerHtml(empty), '');
  assert.equal(renderIssueListHtml(empty), '');

  const warns = summarizeIssues(['第一条警告', '第一条警告', { text: '第二条警告', severity: 'warn' }]);
  assert.equal(warns.count, 2);
  assert.equal(warns.tone, 'warn');
  assert.equal(warns.ariaLabel, '2 个问题');
  const warnBtn = renderIssueTriggerHtml(warns, { panelId: 'issue-panel-1' });
  assert.match(warnBtn, /class="issue-trigger warn"/);
  assert.match(warnBtn, /aria-expanded="false"/);
  assert.match(warnBtn, /aria-controls="issue-panel-1"/);
  assert.match(warnBtn, /aria-label="2 个问题"/);
  assert.match(warnBtn, /<span class="issue-count">2<\/span>/);

  const mixed = summarizeIssues([
    { text: '普通警告', severity: 'warn' },
    { text: '阻止打印的错误', severity: 'error' },
  ]);
  assert.equal(mixed.count, 2);
  assert.equal(mixed.tone, 'error');
  assert.equal(mixed.items[0].severity, 'error');
  assert.equal(mixed.items[1].severity, 'warn');
  assert.match(renderIssueTriggerHtml(mixed), /class="issue-trigger error"/);
});

test('issue state toggles expand/collapse and auto-opens once for unconfirmed confirmation items', () => {
  const state = createIssueState();
  assert.equal(state.toggle(), false);

  let snap = state.update(['纸面高度低于可打印高度，底部将补白 27 点。']);
  assert.equal(snap.count, 1);
  assert.equal(snap.open, false);

  assert.equal(state.toggle(), true);
  assert.equal(state.snapshot().open, true);
  assert.match(renderIssueTriggerHtml(state.snapshot()), /aria-expanded="true"/);

  assert.equal(state.close(), false);
  assert.equal(state.snapshot().open, false);

  // Adding a required unconfirmed item auto-opens once.
  const confirmItem = {
    text: '与耗材建议不同：镜像 建议 开',
    severity: 'error',
    actions: [{ label: '采用建议', run: () => {} }],
    confirm: { label: '确认按当前设置打印', checked: false, onChange: () => {} },
  };
  snap = state.update([confirmItem]);
  assert.equal(snap.open, true);
  const listHtml = renderIssueListHtml(snap);
  assert.match(listHtml, /data-issue-confirm="0"/);
  assert.match(listHtml, /确认按当前设置打印/);
  assert.match(listHtml, /data-issue-action="0:0"/);

  // Manually closing keeps it closed across repeated updates with the same unconfirmed item.
  state.close();
  snap = state.update([confirmItem]);
  assert.equal(snap.open, false);

  // Confirming clears the unconfirmed key; a later unconfirmed state auto-opens again once.
  snap = state.update([{ ...confirmItem, severity: 'warn', confirm: { ...confirmItem.confirm, checked: true } }]);
  assert.equal(snap.open, false);
  snap = state.update([confirmItem]);
  assert.equal(snap.open, true);

  // Clearing issues resets state and closes the panel.
  snap = state.update([]);
  assert.equal(snap.count, 0);
  assert.equal(snap.open, false);
});

test('normalizeIssues ignores blanks and preserves confirm/actions on duplicate merge', () => {
  const items = normalizeIssues([
    '',
    '   ',
    null,
    { text: '重复项', severity: 'warn' },
    {
      text: '重复项',
      severity: 'warn',
      actions: [{ label: '修复', run: () => {} }],
      confirm: { label: '确认', checked: false, onChange: () => {} },
    },
  ]);
  assert.equal(items.length, 1);
  assert.equal(items[0].actions.length, 1);
  assert.equal(items[0].confirm.label, '确认');
});

test('formatLabelLength rounds to 1 decimal in mm and hides dot-quantization drift', () => {
  assert.equal(formatLabelLength(60.03), '60');
  assert.equal(formatLabelLength(59.97), '60');
  assert.equal(formatLabelLength(9.06), '9.1');
  assert.equal(formatLabelLength(40.22), '40.2');
  assert.equal(formatLabelLength(60), '60');
  assert.equal(formatLabelLength(60.0), '60');
  assert.equal(formatLabelLength(12.5), '12.5');
  assert.equal(formatLabelLength(-0.01), '0');
  assert.equal(formatLabelLength(Number.NaN), '0');

  assert.equal(formatLabelLengthWithUnit(60.03, 'mm'), '60 mm');
  assert.equal(formatLabelLengthWithUnit(9.06, 'mm'), '9.1 mm');
  assert.equal(formatLabelLengthWithUnit(25.4, 'in'), '1 in');
  assert.equal(formatLabelLengthWithUnit(50.8, 'in'), '2 in');
});

test('displayLabelLengthMm preserves user fixed length and reflects device feed margin for legacy docs', () => {
  const epsonCap = {
    adapter: 'epson_labelworks',
    native: true,
    fields: { margin_mm: { supported: false, adjustable: false, min: 0, max: 0, cross_min_mm: 0 } },
  };
  const epsonProf = {
    adapter: 'epson_labelworks',
    feed_dpi: 300,
    head_dpi: 300,
    printable_height_points: 240,
    min_length_dots: 1,
    max_length_dots: 11811,
    margin_dots: 0,
    min_margin_dots: 0,
    max_margin_dots: 0,
    actual_margin_mm: 0,
    tape_width_mm: 24,
    cross_min_margin_mm: 1.84,
  };
  const explicitDoc = { width_mm: 60, height_mm: 20.32, orientation: 'landscape', margins_mm: { top: 0, right: 2, bottom: 0, left: 2 } };
  const epsonSplit = splitMargins(explicitDoc, epsonCap, epsonProf);
  assert.equal(displayLabelLengthMm(explicitDoc, epsonSplit), 60);
  assert.equal(formatLabelLengthWithUnit(displayLabelLengthMm(explicitDoc, epsonSplit)), '60 mm');

  const brotherCap = {
    adapter: 'brother_raster',
    native: true,
    fields: { margin_mm: { supported: true, adjustable: true, min: 1.0, max: 127, cross_min_mm: 0.7 } },
  };
  const brotherProf = {
    adapter: 'brother_raster',
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 150,
    min_length_dots: 57,
    max_length_dots: 14145,
    margin_dots: 14,
    min_margin_dots: 14,
    max_margin_dots: 1800,
    actual_margin_mm: 14 * 25.4 / 360,
    tape_width_mm: 12,
    cross_min_margin_mm: 0.7,
  };
  // Explicit margins include device feed margin inside the user's fixed 60 mm length.
  const brotherExplicitSplit = splitMargins(explicitDoc, brotherCap, brotherProf);
  assert.equal(displayLabelLengthMm(explicitDoc, brotherExplicitSplit), 60);

  // Legacy document without explicit margins adds both device margins to the image length.
  const legacyDoc = { width_mm: 50, height_mm: 10.58, orientation: 'landscape' };
  const brotherLegacySplit = splitMargins(legacyDoc, brotherCap, brotherProf);
  assert.equal(formatLabelLength(displayLabelLengthMm(legacyDoc, brotherLegacySplit)), '52');
});

test('pageCutStatus and jobCutStatus map cut configurations to concise unified statuses', () => {
  assert.deepEqual(pageCutStatus({ cut_after: true, half_cut_after: false }), { label: '全切', tone: 'good', tip: '' });
  assert.deepEqual(pageCutStatus({ cut_after: false, half_cut_after: true }), { label: '半切', tone: 'busy', tip: '' });
  assert.deepEqual(pageCutStatus({ cut_after: false, half_cut_after: false }), { label: '不切割', tone: 'off', tip: '' });
  assert.equal(
    pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { half_cut_continuous: true } }).label,
    '半切',
  );
  assert.equal(
    pageCutStatus({ cut_after: true, half_cut_after: true }).label,
    '全切 · 半切',
  );
  assert.equal(
    pageCutStatus({ cut_after: true, half_cut_after: null }, { settings: { half_cut_continuous: true } }).label,
    '全切 · 半切',
  );
  assert.deepEqual(
    pageCutStatus({ cut_after: false, half_cut_after: false }, { settings: { chain_print: true }, isLast: true }),
    { label: '不切割', tone: 'off', tip: '结束后不切断' },
  );
  assert.equal(
    pageCutStatus({ cut_after: true, half_cut_after: false }, { settings: { drop_stop: true } }).label,
    '智能感应裁切',
  );
  assert.deepEqual(
    pageCutStatus({ cut_after: false, half_cut_after: false }, { settings: { special_tape_no_cut: true } }),
    { label: '不切割', tone: 'off', tip: '特殊色带（不剪切）' },
  );
  assert.equal(
    pageCutStatus({ cut_after: true, half_cut_after: false }, { settings: { cut_mode: 'every_n', cut_every_n: 3 } }).tip,
    '间隔（每 3 张）',
  );
  assert.match(cutStatusBadge({ label: '全切', tone: 'good', tip: '' }), /<span class="status good">全切<\/span>/);
  assert.equal(cutStatusBadge(null), '');

  const base = defaultPrintSettings();
  assert.equal(jobCutStatus({ ...base, cut_mode: 'each_label' }), '全切');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'each_label', chain_print: true }), '全切 · 结束后不切断');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'after_job' }), '不切割 · 结束后切断');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'after_job', half_cut: true }), '半切');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'after_job', half_cut: true, half_cut_continuous: true }), '半切');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'none', half_cut: true, chain_print: true }), '半切 · 结束后不切断');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'every_n', cut_every_n: 3 }), '间隔（每 3 张）');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'every_n', cut_every_n: 3, chain_print: true }), '间隔（每 3 张） · 结束后不切断');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'none' }), '不切割');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'none', special_tape_no_cut: true }), '不切割');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'none', chain_print: true }), '不切割');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'each_label', drop_stop: true }), '智能感应裁切');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'each_label', half_cut: true }), '全切 · 半切');
  assert.equal(jobCutStatus({ ...base, cut_mode: 'each_label', half_cut: true, half_cut_continuous: true }), '全切 · 半切');
});
