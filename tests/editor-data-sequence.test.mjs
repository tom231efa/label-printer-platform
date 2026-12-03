import test from 'node:test';
import assert from 'node:assert/strict';
import { bindText, createObject, documentWarnings, newDocument } from '../web/editor-model.js';
import {
  FILTER_OPERATORS, applyMarkAction, compareDecimals, evaluateDataView,
  evaluateJointField, matchesFilter, matchesSearch, mergeImportedData,
  parseDecimal, validateFilter, validateJointField,
} from '../web/editor-data-model.js';
import {
  advanceSequence, defaultSegment, previewSequence, resetSequenceProgress,
  sequenceDefaults, sequenceValue,
} from '../web/editor-sequence.js';
import {
  buildPrintPlan, nextSequenceAfterPrint, parseRecordCopies,
  resolvePlanTexts, selectDatasetRecords,
} from '../web/editor-output-range.js';

function sampleDataset() {
  return {
    columns: ['编号', '名称', '机柜', '份数', '备注'],
    rows: [
      ['0010', '核心交换机', 'Rack-B', '2', 'Main'],
      ['10', '汇聚交换机', 'Rack-A', '1', 'main'],
      ['2', '接入交换机', 'Rack-A', '3', 'Backup'],
      ['100', '配线架', 'Rack-C', '1', ''],
      ['0005', '路由器', 'Rack-A', '2', 'Main-2'],
    ],
    marked: [false, false, false, false, false],
    joint_fields: [],
  };
}

test('过滤设置覆盖全部 12 种条件，并明确区分文本与数字比较', () => {
  assert.equal(FILTER_OPERATORS.length, 12);
  // Text vs numeric equality: default ('auto') preserves leading zeros as text; 'number' matches numerically.
  assert.equal(matchesFilter('0010', { operator: 'eq', value: '10' }), false);
  assert.equal(matchesFilter('0010', { operator: 'neq', value: '10' }), true);
  assert.equal(matchesFilter('0010', { operator: 'eq', value: '10', compare: 'number' }), true);
  assert.equal(matchesFilter('10.00', { operator: 'eq', value: '10', compare: 'number' }), true);
  assert.equal(matchesFilter('0010', { operator: 'neq', value: '10', compare: 'number' }), false);
  assert.equal(matchesFilter('非数字', { operator: 'eq', value: '10', compare: 'number' }), false);
  assert.equal(matchesFilter('非数字', { operator: 'neq', value: '10', compare: 'number' }), true);
  assert.throws(() => validateFilter({ field: '编号', operator: 'eq', value: 'abc', compare: 'number' }), /有效数字/);

  // Substring operators & case sensitivity.
  assert.equal(matchesFilter('Core-Switch', { operator: 'contains', value: 'switch' }), true);
  assert.equal(matchesFilter('Core-Switch', { operator: 'contains', value: 'switch', case_sensitive: true }), false);
  assert.equal(matchesFilter('Core-Switch', { operator: 'not_contains', value: 'Router' }), true);
  assert.equal(matchesFilter('Rack-A01', { operator: 'starts_with', value: 'rack-' }), true);
  assert.equal(matchesFilter('Rack-A01', { operator: 'not_starts_with', value: 'rack-', case_sensitive: true }), true);
  assert.equal(matchesFilter('Rack-A01', { operator: 'ends_with', value: '01' }), true);
  assert.equal(matchesFilter('Rack-A01', { operator: 'not_ends_with', value: '02' }), true);

  // Ordering operators: numeric by default when both are valid decimals; high-precision integers never lose precision.
  assert.equal(matchesFilter('10', { operator: 'gt', value: '2' }), true);
  assert.equal(matchesFilter('10', { operator: 'gt', value: '2', compare: 'text' }), false);
  assert.equal(matchesFilter('10', { operator: 'gte', value: '10' }), true);
  assert.equal(matchesFilter('-2.5', { operator: 'lt', value: '-1.2' }), true);
  assert.equal(matchesFilter('2', { operator: 'lte', value: '2.0' }), true);
  assert.equal(matchesFilter('', { operator: 'lt', value: '10' }), false);
  assert.equal(matchesFilter('abc', { operator: 'lt', value: '10', compare: 'number' }), false);
  assert.equal(compareDecimals(parseDecimal('123456789012345678901'), parseDecimal('123456789012345678900')), 1);

  // Multi-condition AND filtering marks excluded rows as hidden.
  const view = evaluateDataView(sampleDataset(), {
    filters: [
      { field: '机柜', operator: 'eq', value: 'Rack-A' },
      { field: '编号', operator: 'gte', value: '5', compare: 'number' },
    ],
  });
  assert.deepEqual(view.visibleRows.map((r) => r.row.编号), ['10', '0005']);
  assert.equal(view.hiddenCount, 3);
  assert.equal(view.allRows.filter((r) => r.hidden).length, 3);
});

test('搜索增强支持区分大小写与精确匹配字段', () => {
  const dataset = sampleDataset();
  assert.equal(matchesSearch(['Main', 'Main-2'], { query: 'main', match_case: false, exact_field: false }), true);
  assert.equal(matchesSearch(['Main', 'Main-2'], { query: 'main', match_case: true, exact_field: false }), false);
  assert.equal(matchesSearch(['Main-2'], { query: 'Main', match_case: true, exact_field: true }), false);
  assert.equal(matchesSearch(['Main', 'Main-2'], { query: 'Main', match_case: true, exact_field: true }), true);

  const exactCase = evaluateDataView(dataset, { query: 'Main', search_match_case: true, search_exact_field: true });
  assert.deepEqual(exactCase.visibleRows.map((r) => r.row.编号), ['0010']);

  const exactInsensitive = evaluateDataView(dataset, { query: 'Main', search_match_case: false, search_exact_field: true });
  assert.deepEqual(exactInsensitive.visibleRows.map((r) => r.row.编号), ['0010', '10']);
});

test('标记记录 / 打印检查支持全选、选择选定部分、全部取消与取消选定部分', () => {
  const data = sampleDataset();
  delete data.marked; // Legacy dataset without marked array.
  const view = evaluateDataView(data, { filters: [{ field: '机柜', operator: 'eq', value: 'Rack-A' }] });
  const visibleIndices = view.visibleRows.map((r) => r.sourceIndex); // [1, 2, 4]

  // Mark only selected subset [1, 4].
  let step = applyMarkAction(data, 'selected', { visibleIndices, selectedIndices: [1, 4] });
  assert.equal(step.changed, 2);
  data.marked = step.marked;
  assert.deepEqual(data.marked, [false, true, false, false, true]);

  // Unmark selected subset [1].
  step = applyMarkAction(data, 'unselect', { visibleIndices, selectedIndices: [1] });
  data.marked = step.marked;
  assert.deepEqual(data.marked, [false, false, false, false, true]);

  // Mark hidden row 0 directly, then clear visible rows only: hidden row 0 stays marked.
  data.marked[0] = true;
  step = applyMarkAction(data, 'all', { visibleIndices });
  data.marked = step.marked;
  assert.deepEqual(data.marked, [true, true, true, false, true]);

  step = applyMarkAction(data, 'none', { visibleIndices });
  data.marked = step.marked;
  assert.deepEqual(data.marked, [true, false, false, false, false]);

  step = applyMarkAction(data, 'none_all', { visibleIndices });
  assert.deepEqual(step.marked, [false, false, false, false, false]);
});

test('联合字段支持多列、固定文字与控制码拼接，可绑定文本与条码并拒绝重名冲突', () => {
  const data = sampleDataset();
  const joint = validateJointField({
    name: '资产码',
    parts: [
      { kind: 'column', column: '机柜' },
      { kind: 'text', value: '/' },
      { kind: 'column', column: '编号' },
      { kind: 'control', code: 'tab' },
      { kind: 'column', column: '名称' },
      { kind: 'control', code: 'lf' },
      { kind: 'control', code: 'gs' },
    ],
  }, data.columns, [], '打印序号');
  data.joint_fields = [joint];
  assert.equal(evaluateJointField(joint, { 机柜: 'Rack-B', 编号: '0010', 名称: '核心交换机' }), 'Rack-B/0010\t核心交换机\n\x1d');

  // Validation rejects duplicates with columns, existing joint fields, and sequence field.
  assert.throws(() => validateJointField({ name: '编号', parts: [{ kind: 'column', column: '编号' }] }, data.columns, data.joint_fields), /重名/);
  assert.throws(() => validateJointField({ name: '资产码', parts: [{ kind: 'column', column: '编号' }] }, data.columns, data.joint_fields), /已存在/);
  assert.throws(() => validateJointField({ name: '打印序号', parts: [{ kind: 'column', column: '编号' }] }, data.columns, data.joint_fields, '打印序号'), /流水号/);
  assert.throws(() => validateJointField({ name: '非法{{名}}', parts: [{ kind: 'column', column: '编号' }] }, data.columns, data.joint_fields), /\{\{/);
  assert.throws(() => validateJointField({ name: '缺列', parts: [{ kind: 'column', column: '无此列' }] }, data.columns, data.joint_fields), /不存在/);

  // Joint fields are evaluated into row objects and work with both text and barcode binding, and block sequence overwrite.
  const view = evaluateDataView(data);
  const doc = newDocument();
  doc.objects.push(
    createObject('text', doc, { text: '{{资产码}}' }),
    createObject('barcode', doc, { symbology: 'CODE_128', text: '{{资产码}}' }),
  );
  assert.equal(bindText(doc.objects[1].text, view.visibleRows[0].row), 'Rack-B/0010\t核心交换机\n\x1d');
  const collidingSeq = { ...sequenceDefaults(), enabled: true, field: '资产码' };
  assert.equal(bindText('{{资产码}}', view.visibleRows[0].row, collidingSeq, 0), 'Rack-B/0010\t核心交换机\n\x1d');
  assert.ok(documentWarnings(doc, view.visibleRows[0].row, collidingSeq, 0).some((w) => w.includes('冲突')));
});

test('三级排序按第 1 / 2 / 3 优先依次比较并兼容旧单列排序', () => {
  const data = {
    columns: ['楼层', '机柜', '端口'],
    rows: [
      ['2F', 'B', '10'],
      ['1F', 'A', '2'],
      ['1F', 'A', '10'],
      ['1F', 'B', '1'],
      ['1F', 'A', '1'],
    ],
  };
  const view = evaluateDataView(data, {
    sorts: [
      { column: '楼层', descending: false },
      { column: '机柜', descending: true },
      { column: '端口', descending: false },
    ],
  });
  assert.deepEqual(
    view.visibleRows.map((r) => `${r.row.楼层}-${r.row.机柜}-${r.row.端口}`),
    ['1F-B-1', '1F-A-1', '1F-A-2', '1F-A-10', '2F-B-10'],
  );
  // Legacy single-column sort fields still work.
  const legacy = evaluateDataView(data, { sort_column: '端口', descending: true });
  assert.deepEqual(legacy.visibleRows.map((r) => r.row.端口), ['10', '10', '2', '1', '1']);
});

test('导入覆盖与添加至现有数据按列名对齐并明确处理列不一致', () => {
  const base = {
    columns: ['编号', '名称'],
    rows: [['001', '交换机']],
    marked: [true],
    joint_fields: [{ name: '标题', parts: [{ kind: 'column', column: '编号' }] }],
  };
  const incoming = {
    columns: ['名称', '位置', '编号'],
    rows: [['路由器', '机房A', '002'], ['防火墙', '机房B', '003']],
    warnings: [],
  };

  // Default union mode aligns by name, appends new column, preserves existing marked & joint_fields.
  const appended = mergeImportedData(base, incoming, { mode: 'append', mismatch: 'union' });
  assert.deepEqual(appended.data.columns, ['编号', '名称', '位置']);
  assert.deepEqual(appended.data.rows, [
    ['001', '交换机', ''],
    ['002', '路由器', '机房A'],
    ['003', '防火墙', '机房B'],
  ]);
  assert.deepEqual(appended.data.marked, [true, false, false]);
  assert.equal(appended.data.joint_fields.length, 1);
  assert.deepEqual(appended.summary.addedColumns, ['位置']);

  // Existing-only mode drops extra columns and blanks missing ones.
  const existingOnly = mergeImportedData(base, { columns: ['编号', '位置'], rows: [['004', 'X']] }, { mode: 'append', mismatch: 'existing_only' });
  assert.deepEqual(existingOnly.data.columns, ['编号', '名称']);
  assert.deepEqual(existingOnly.data.rows[1], ['004', '']);
  assert.deepEqual(existingOnly.summary.missingColumns, ['名称']);
  assert.deepEqual(existingOnly.summary.ignoredColumns, ['位置']);

  // Strict mode rejects mismatched column sets.
  assert.throws(() => mergeImportedData(base, incoming, { mode: 'append', mismatch: 'strict' }), /列名不一致/);

  // Union mode rejects incoming column colliding with an existing joint field.
  assert.throws(() => mergeImportedData(base, { columns: ['编号', '标题'], rows: [['005', '冲突']] }, { mode: 'append', mismatch: 'union' }), /联合字段重名/);

  // Replace mode resets marked and joint_fields.
  const replaced = mergeImportedData(base, incoming, { mode: 'replace' });
  assert.deepEqual(replaced.data.columns, ['名称', '位置', '编号']);
  assert.deepEqual(replaced.data.marked, [false, false]);
  assert.deepEqual(replaced.data.joint_fields, []);
});

test('连号规则补全：格式占位符、上下限回绕、千位分隔、补零、8/16进制、多段组合与旧配置兼容', () => {
  // 1. Legacy document sequence object (without any newly introduced properties) remains identical.
  const legacyNumeric = { enabled: true, field: '打印序号', mode: 'numeric', start: 1, step: 1, digits: 3, prefix: 'S-', suffix: '', repeat: 2 };
  assert.deepEqual([0, 1, 2, 3].map((i) => sequenceValue(legacyNumeric, i)), ['S-001', 'S-001', 'S-002', 'S-002']);

  // 2. Epson official format placeholder examples (#, up to 9 digits).
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 10, format: '0####' }, 0), '0010');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1000, format: '$#,###' }, 0), '$1,000');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 55, format: 'LABEL#' }, 0), 'LABEL55');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 55, format: '$#,###' }, 0), '$55');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 12345, format: '0####' }, 0), '12345');
  assert.throws(() => sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1, format: 'NO-HASH' }, 0), /#/);
  assert.throws(() => sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1, format: '##########' }, 0), /1–9/);
  assert.throws(() => sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1, format: '##-##' }, 0), /连续/);

  // 3. Limit wrap-around (numeric ascending/descending & alphabetic).
  const wrapUp = { ...sequenceDefaults(), enabled: true, start: 1, step: 2, digits: 2, limit: '6' };
  assert.deepEqual(previewSequence(wrapUp, 6).map((p) => p.value), ['01', '03', '05', '01', '03', '05']);
  const wrapDown = { ...sequenceDefaults(), enabled: true, start: 5, step: -2, digits: 1, limit: '1' };
  assert.deepEqual(previewSequence(wrapDown, 5).map((p) => p.value), ['5', '3', '1', '5', '3']);
  const wrapAlpha = { ...sequenceDefaults(), enabled: true, mode: 'alphabetic', alpha_start: 'A', step: 1, limit: 'C' };
  assert.deepEqual(previewSequence(wrapAlpha, 5).map((p) => p.value), ['A', 'B', 'C', 'A', 'B']);
  assert.throws(() => sequenceValue({ ...sequenceDefaults(), enabled: true, start: 10, step: 1, limit: '5' }, 0), /不能小于/);
  assert.throws(() => sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1, step: -1, limit: '5' }, 0), /不能大于/);

  // 4. Thousand separator & zero_fill toggle.
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1000, digits: 3, zero_fill: false, thousand_sep: true }, 0), '1,000');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 7, digits: 4, zero_fill: false }, 0), '7');
  assert.equal(sequenceValue({ ...sequenceDefaults(), enabled: true, start: 1000, digits: 6, zero_fill: true, thousand_sep: true }, 0), '001,000');

  // 5. Octal (0-7) and Hex (0-9 A-F) per Brother Cable Label Tool.
  const octal = { ...sequenceDefaults(), enabled: true, mode: 'octal', start_text: '06', step: 1, digits: 2, limit: '11' };
  assert.deepEqual(previewSequence(octal, 6).map((p) => p.value), ['06', '07', '10', '11', '06', '07']);
  assert.throws(() => sequenceValue({ ...octal, start_text: '08' }, 0), /八进制/);

  const hex = { ...sequenceDefaults(), enabled: true, mode: 'hex', start_text: '0E', step: 1, digits: 2, limit: '11' };
  assert.deepEqual(previewSequence(hex, 6).map((p) => p.value), ['0E', '0F', '10', '11', '0E', '0F']);
  assert.throws(() => sequenceValue({ ...hex, start_text: '0G' }, 0), /十六进制/);

  // 6. Multi-segment combination (up to 4 segments: string, alpha, newline, numeric with wrap).
  const multi = {
    ...sequenceDefaults(),
    enabled: true,
    mode: 'segments',
    segments: [
      { kind: 'string', text: 'R' },
      { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 2, limit: '' },
      { kind: 'newline' },
      { ...defaultSegment('numeric'), start: 1, step: 1, digits: 2, limit: '2' },
    ],
  };
  assert.deepEqual(previewSequence(multi, 4).map((p) => p.value), ['RA\n01', 'RA\n02', 'RB\n01', 'RB\n02']);
  assert.throws(() => sequenceValue({ ...multi, segments: Array(5).fill({ kind: 'string', text: 'x' }) }, 0), /1–4/);
  assert.throws(() => sequenceValue({ ...multi, segments: [{ kind: 'string', text: 'a'.repeat(256) }] }, 0), /255/);

  // 7. Brother reset_after_print=false advances continue_offset; reset restores to 0.
  const cont = { ...sequenceDefaults(), enabled: true, start: 1, step: 1, digits: 3, reset_after_print: false };
  const after = advanceSequence(cont, 3);
  assert.equal(after.continue_offset, 3);
  assert.deepEqual(previewSequence(after, 2).map((p) => p.value), ['004', '005']);
  assert.equal(sequenceValue(resetSequenceProgress(after), 0), '001');
  assert.equal(advanceSequence({ ...cont, reset_after_print: true }, 3).continue_offset, 0);

  // 8. Substring mode with limit wrap and negative hex decrement.
  const subWrap = {
    ...sequenceDefaults(), enabled: true, mode: 'substring',
    substring_template: 'P-01-X', substring_start: 2, substring_length: 2,
    substring_kind: 'numeric', step: 1, limit: '3',
  };
  assert.deepEqual(previewSequence(subWrap, 5).map((p) => p.value), ['P-01-X', 'P-02-X', 'P-03-X', 'P-01-X', 'P-02-X']);
  const hexDown = { ...sequenceDefaults(), enabled: true, mode: 'hex', start_text: '10', step: -1, digits: 2, limit: '0E' };
  assert.deepEqual(previewSequence(hexDown, 5).map((p) => p.value), ['10', '0F', '0E', '10', '0F']);
});

test('边界拒绝：无标记行、非法步进与无数据集张数边界均明确报错', () => {
  const data = sampleDataset();
  const view = evaluateDataView(data);
  assert.throws(() => selectDatasetRecords(view, { range_mode: 'marked' }), /没有已标记/);
  assert.throws(() => selectDatasetRecords(view, { range_mode: 'range', row_start: 3, row_end: 2 }), /起止有序/);
  assert.throws(() => selectDatasetRecords(view, { range_mode: 'range', row_start: 1, row_end: 5, range_every: 0 }), /每 N 条/);
  assert.throws(() => buildPrintPlan({ hasDataset: false, options: { serial_count: 101 } }), /1–100/);
  assert.throws(() => buildPrintPlan({ hasDataset: false, options: { serial_count: 10, copies: 101 }, limits: { max_source_pages: 100, max_copies: 1000, max_output_pages: 1000 } }), /总张数/);
  const noDataPlan = buildPrintPlan({ hasDataset: false, sequence: { ...sequenceDefaults(), enabled: true, reset_after_print: false }, options: { serial_count: 3, copies: 2 } });
  assert.equal(noDataPlan.totalSourcePages, 3);
  assert.equal(noDataPlan.totalOutputPages, 6);
  assert.equal(noDataPlan.serialStepsConsumed, 3);
});

test('数据库打印范围（全部/当前/标记/起止每N条/含隐藏）与按列份数严格校验', () => {
  const data = sampleDataset();
  data.marked = [true, false, true, true, false];
  // Filter hides rows 0 ('Rack-B') and 3 ('Rack-C'); visible are rows 1, 2, 4.
  const view = evaluateDataView(data, { filters: [{ field: '机柜', operator: 'eq', value: 'Rack-A' }] });

  assert.deepEqual(selectDatasetRecords(view, { range_mode: 'all' }).map((r) => r.sourceIndex), [1, 2, 4]);
  assert.deepEqual(selectDatasetRecords(view, { range_mode: 'all', include_hidden: true }).map((r) => r.sourceIndex), [0, 1, 2, 3, 4]);
  assert.deepEqual(selectDatasetRecords(view, { range_mode: 'current', preview_row: 1 }).map((r) => r.sourceIndex), [2]);
  assert.deepEqual(selectDatasetRecords(view, { range_mode: 'marked' }).map((r) => r.sourceIndex), [2]);
  assert.deepEqual(selectDatasetRecords(view, { range_mode: 'marked', include_hidden: true }).map((r) => r.sourceIndex), [0, 2, 3]);

  // Every N records (range_every).
  const fullView = evaluateDataView(data);
  assert.deepEqual(selectDatasetRecords(fullView, { range_mode: 'range', row_start: 1, row_end: 5, range_every: 2 }).map((r) => r.sourceIndex), [0, 2, 4]);
  assert.deepEqual(selectDatasetRecords(fullView, { range_mode: 'range', row_start: 2, row_end: 5, range_every: 3 }).map((r) => r.sourceIndex), [1, 4]);

  // Per-record copies validation rejects blank, zero, negative, float, text, over-limit with row number.
  assert.equal(parseRecordCopies(' 3 ', { rowLabel: '第 1 行', columnName: '份数', maxCopies: 10 }), 3);
  for (const [bad, pattern] of [['', /第 2 行.*为空/], ['0', /第 2 行.*正整数/], ['-1', /第 2 行.*正整数/], ['1.5', /第 2 行.*正整数/], ['两张', /第 2 行.*正整数/], ['11', /第 2 行.*超上限/]]) {
    assert.throws(() => parseRecordCopies(bad, { rowLabel: '第 2 行', columnName: '份数', maxCopies: 10 }), pattern);
  }
  // Batch 100-page ceiling is enforced when per-record copies expand past 100.
  const big = { columns: ['编号', '份数'], rows: [['A', '60'], ['B', '41']] };
  assert.throws(() => buildPrintPlan({
    hasDataset: true, dataView: evaluateDataView(big),
    options: { range_mode: 'all', copies_column: '份数' },
    limits: { max_source_pages: 100, max_copies: 1000, max_output_pages: 1000 },
  }), /100 张上限/);
});

test('端到端流程：导入追加 → 联合字段 → 过滤与标记 → 三级排序 → 按列份数 + 连号 → 逐页输出一致', () => {
  // 1. Import batch 1 and append batch 2 with reordered columns + extra column.
  const batch1 = {
    columns: ['机柜', '端口', '份数'],
    rows: [
      ['R1', '2', '2'],
      ['R2', '1', '1'],
      ['R1', '1', '1'],
    ],
  };
  const batch2 = {
    columns: ['端口', '机柜', '份数', '区域'],
    rows: [
      ['3', 'R1', '2', '核心'],
      ['4', 'R1', '3', '备用'],
    ],
  };
  const merged = mergeImportedData(
    mergeImportedData(null, batch1, { mode: 'replace' }).data,
    batch2,
    { mode: 'append', mismatch: 'union' },
  ).data;

  // 2. Define a joint field combining rack + fixed separator + port.
  merged.joint_fields = [
    validateJointField({
      name: '端口标识',
      parts: [
        { kind: 'column', column: '机柜' },
        { kind: 'text', value: '-P' },
        { kind: 'column', column: '端口' },
      ],
    }, merged.columns, [], '流水号'),
  ];

  // 3. Filter to Rack R1 (hides R2), sort by 机柜 asc + 端口 asc, then mark rows R1-P1 (source 2) and R1-P3 (source 3).
  merged.marked[2] = true; // R1-P1, copies=1
  merged.marked[3] = true; // R1-P3, copies=2
  merged.marked[1] = true; // R2-P1 (hidden by filter!)

  const dataView = evaluateDataView(merged, {
    filters: [{ field: '机柜', operator: 'eq', value: 'R1' }],
    sorts: [
      { column: '机柜', descending: false },
      { column: '端口', descending: false },
    ],
  });
  assert.equal(dataView.hiddenCount, 1);
  assert.equal(dataView.markedVisibleCount, 2);
  assert.equal(dataView.markedCount, 3);

  // 4. Label document binding both the joint field (text + barcode) and a multi-segment sequence.
  const doc = newDocument();
  doc.objects.push(
    createObject('text', doc, { text: '{{端口标识}} #{{流水号}}' }),
    createObject('barcode', doc, { symbology: 'CODE_128', text: '{{端口标识}}-{{流水号}}' }),
  );
  const seq = {
    ...sequenceDefaults(),
    enabled: true,
    field: '流水号',
    mode: 'numeric',
    start: 10,
    step: 1,
    format: '0####',
    reset_after_print: false,
    reset_per_record: false,
  };

  // 5. Build print plan: marked records (excluding hidden), per-record copies from '份数', serial_count=2 per record.
  const plan = buildPrintPlan({
    hasDataset: true,
    dataView,
    sequence: seq,
    options: {
      range_mode: 'marked',
      include_hidden: false,
      copies_column: '份数',
      serial_count: 2,
      reset_after_print: false,
      reset_per_record: false,
    },
  });

  // Record 1 (R1-P1, viewIndex=0, copies=1) × 2 serials = 2 pages (0010, 0011);
  // Record 3 (R1-P3, viewIndex=2, copies=2) × 2 serials = 4 pages (0014 ×2, 0015 ×2) → 6 pages total.
  // R1-P3 preserves its view-position serial cursor (0014/0015) rather than stealing R1-P2's (0012/0013).
  const pages = resolvePlanTexts(doc, plan, seq);
  assert.deepEqual(
    pages.map((p) => ({ text: p.objects[0].text, barcode: p.objects[1].text, copy: `${p.copyNumber}/${p.totalRecordCopies}` })),
    [
      { text: 'R1-P1 #0010', barcode: 'R1-P1-0010', copy: '1/1' },
      { text: 'R1-P1 #0011', barcode: 'R1-P1-0011', copy: '1/1' },
      { text: 'R1-P3 #0014', barcode: 'R1-P3-0014', copy: '1/2' },
      { text: 'R1-P3 #0014', barcode: 'R1-P3-0014', copy: '2/2' },
      { text: 'R1-P3 #0015', barcode: 'R1-P3-0015', copy: '1/2' },
      { text: 'R1-P3 #0015', barcode: 'R1-P3-0015', copy: '2/2' },
    ],
  );
  // Unique renders only ran 4 times (not 6), reusing monochrome PNGs for duplicate copies.
  assert.equal(plan.uniqueEntries.length, 4);
  assert.equal(plan.totalSourcePages, 6);

  // 6. Since reset_after_print=false, advancing after print sets next start past the highest printed serial (0016).
  const nextSeq = nextSequenceAfterPrint(seq, plan);
  assert.equal(sequenceValue(nextSeq, 0), '0016');

  // 7. Re-verify with reset_per_record=true + include_hidden=true: each record restarts from 0010.
  const restartPlan = buildPrintPlan({
    hasDataset: true,
    dataView,
    sequence: { ...seq, reset_per_record: true },
    options: {
      range_mode: 'marked',
      include_hidden: true,
      copies_column: '份数',
      serial_count: 2,
      reset_per_record: true,
    },
  });
  const restartPages = resolvePlanTexts(doc, restartPlan, { ...seq, reset_per_record: true });
  assert.deepEqual(
    restartPages.map((p) => p.objects[0].text),
    ['R1-P1 #0010', 'R1-P1 #0011', 'R1-P3 #0010', 'R1-P3 #0010', 'R1-P3 #0011', 'R1-P3 #0011', 'R2-P1 #0010', 'R2-P1 #0011'],
  );
});

test('B5-1: 当前记录、指定范围与筛选后记录保留视图位次流水号，不从 0 重计', () => {
  const ds = {
    columns: ['名称', '分组'],
    rows: Array.from({ length: 10 }, (_, idx) => ['BOX', idx % 2 === 0 ? 'A' : 'B']),
    marked: Array.from({ length: 10 }, () => false),
  };
  const fullView = evaluateDataView(ds);
  const filteredView = evaluateDataView(ds, {
    filters: [{ field: '分组', operator: 'eq', value: 'B' }],
  });
  const doc = newDocument();
  doc.objects.push(createObject('text', doc, { text: '{{名称}}-{{流水号}}' }));

  for (const [label, radix, startText, expected9, expectedRange5to9, expectedFiltered3] of [
    ['十进制', 10, '1', 'BOX-009', ['BOX-005', 'BOX-006', 'BOX-007', 'BOX-008', 'BOX-009'], 'BOX-003'],
    ['八进制', 8, '1', 'BOX-011', ['BOX-005', 'BOX-006', 'BOX-007', 'BOX-010', 'BOX-011'], 'BOX-003'],
    ['十六进制', 16, '1', 'BOX-009', ['BOX-005', 'BOX-006', 'BOX-007', 'BOX-008', 'BOX-009'], 'BOX-003'],
  ]) {
    const seq = {
      ...sequenceDefaults(),
      enabled: true,
      field: '流水号',
      mode: radix === 10 ? 'numeric' : radix === 8 ? 'octal' : 'hex',
      radix,
      start: 1,
      start_text: startText,
      step: 1,
      digits: 3,
      zero_fill: true,
      reset_after_print: false,
      reset_per_record: false,
    };

    const currentPlan = buildPrintPlan({
      hasDataset: true,
      dataView: fullView,
      sequence: seq,
      options: { range_mode: 'current', preview_row: 8 },
    });
    assert.equal(resolvePlanTexts(doc, currentPlan, seq)[0].objects[0].text, expected9, `${label} current row 9`);

    const rangePlan = buildPrintPlan({
      hasDataset: true,
      dataView: fullView,
      sequence: seq,
      options: { range_mode: 'range', row_start: 5, row_end: 9 },
    });
    assert.deepEqual(
      resolvePlanTexts(doc, rangePlan, seq).map((p) => p.objects[0].text),
      expectedRange5to9,
      `${label} range 5..9`,
    );

    const filteredPlan = buildPrintPlan({
      hasDataset: true,
      dataView: filteredView,
      sequence: seq,
      options: { range_mode: 'current', preview_row: 2 },
    });
    assert.equal(resolvePlanTexts(doc, filteredPlan, seq)[0].objects[0].text, expectedFiltered3, `${label} filtered 3rd`);

    const resetPlan = buildPrintPlan({
      hasDataset: true,
      dataView: fullView,
      sequence: { ...seq, reset_per_record: true },
      options: { range_mode: 'current', preview_row: 8, reset_per_record: true },
    });
    assert.equal(resolvePlanTexts(doc, resetPlan, { ...seq, reset_per_record: true })[0].objects[0].text, 'BOX-001', `${label} reset_per_record`);
  }
});
