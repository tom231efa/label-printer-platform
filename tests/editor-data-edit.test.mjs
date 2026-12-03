import test from 'node:test';
import assert from 'node:assert/strict';
import {
  bindText, change, createObject, createState, historyStep, newDocument, validateDocument,
} from '../web/editor-model.js';
import {
  DATASET_LIMITS, assertDatasetLimits, autoMatchColumnsToDocument, createEmptyDataset,
  deleteColumn, deleteRows, evaluateDataView, fillColumnWithSequence, insertColumn, insertRow,
  nextDefaultColumnName, renameColumn, syncRenamedColumnInDocument, updateCellValue,
  validateColumnName, validateJointField,
} from '../web/editor-data-model.js';
import {
  defaultSegment, expandSequence, MAX_EXPAND_SEQUENCE_COUNT, sequenceDefaults, sequenceValue,
} from '../web/editor-sequence.js';
import {
  cableLayout, defaultTableSpec, generateTableObjects, mergeCells,
} from '../web/editor-layouts.js';
import { buildPrintPlan, resolvePlanTexts } from '../web/editor-output-range.js';

test('DB03: 从零新建空数据集兼容保存与打印路径，并按后端边界拦截非法参数', () => {
  const created = createEmptyDataset({ name: '机柜清单', columnCount: 3, rowCount: 4 });
  assert.equal(created.id, null);
  assert.equal(created.revision, null);
  assert.equal(created.name, '机柜清单');
  assert.deepEqual(created.data.columns, ['列1', '列2', '列3']);
  assert.equal(created.data.rows.length, 4);
  assert.deepEqual(created.data.marked, [false, false, false, false]);
  assert.deepEqual(created.data.joint_fields, []);
  assert.equal(created.data.total_rows, 4);
  assert.doesNotThrow(() => assertDatasetLimits(created.data));

  // Custom headers, 0 rows, and avoiding enabled sequence field name.
  const custom = createEmptyDataset({ columns: ['编号', '位置'], rowCount: 0 });
  assert.deepEqual(custom.data.columns, ['编号', '位置']);
  assert.equal(custom.data.rows.length, 0);
  const avoidSeq = createEmptyDataset({ columnCount: 2, rowCount: 1, sequenceField: '列1' });
  assert.deepEqual(avoidSeq.data.columns, ['列2', '列3']);

  // Direct flow into print plan without any file import.
  created.data.rows[0] = ['SW-01', 'Rack-A', '1U'];
  const doc = newDocument();
  doc.objects.push(createObject('text', doc, { text: '{{列1}}-{{列2}}' }));
  const plan = buildPrintPlan({ hasDataset: true, dataView: evaluateDataView(created.data), options: { range_mode: 'range', row_start: 1, row_end: 1 } });
  const pages = resolvePlanTexts(doc, plan, null);
  assert.equal(pages[0].objects[0].text, 'SW-01-Rack-A');

  // Limit enforcement.
  assert.throws(() => createEmptyDataset({ columnCount: 0 }), /1–200/);
  assert.throws(() => createEmptyDataset({ columnCount: 201 }), /1–200/);
  assert.throws(() => createEmptyDataset({ rowCount: -1 }), /0–10000/);
  assert.throws(() => createEmptyDataset({ rowCount: 10_001 }), /0–10000/);
  assert.throws(() => createEmptyDataset({ columns: ['A', 'A'] }), /已存在/);
  assert.throws(() => createEmptyDataset({ columns: ['   '] }), /不能为空/);
  assert.throws(() => createEmptyDataset({ columns: ['bad{{x}}'] }), /不支持的字符/);
  assert.throws(() => createEmptyDataset({ columns: ['a'.repeat(501)] }), /过长/);
  assert.throws(() => createEmptyDataset({ name: 'bad\nname' }), /名称无效/);
});

test('DB03: 增删行列保持 marked 对齐，拦截超限与联合字段依赖', () => {
  let data = createEmptyDataset({ columns: ['编号', '名称'], rowCount: 2 }).data;
  data.rows = [['01', 'A'], ['02', 'B']];
  data.marked = [true, false];

  // Insert row in the middle and at the end.
  let step = insertRow(data, { index: 1, values: ['01.5', 'Mid'] });
  data = step.data;
  assert.deepEqual(step.insertedIndices, [1]);
  assert.deepEqual(data.rows, [['01', 'A'], ['01.5', 'Mid'], ['02', 'B']]);
  assert.deepEqual(data.marked, [true, false, false]);

  step = insertRow(data);
  data = step.data;
  assert.equal(data.rows.length, 4);
  assert.deepEqual(data.rows[3], ['', '']);

  // Delete multiple rows and keep remaining marked flags aligned.
  const del = deleteRows(data, [1, 3]);
  data = del.data;
  assert.equal(del.deletedCount, 2);
  assert.deepEqual(data.rows, [['01', 'A'], ['02', 'B']]);
  assert.deepEqual(data.marked, [true, false]);
  assert.throws(() => deleteRows(data, []), /选定/);

  // Insert column at left and with default generated name.
  const colIns = insertColumn(data, { index: 0, name: '机柜', defaultValue: 'R1' });
  data = colIns.data;
  assert.deepEqual(data.columns, ['机柜', '编号', '名称']);
  assert.deepEqual(data.rows, [['R1', '01', 'A'], ['R1', '02', 'B']]);
  assert.equal(nextDefaultColumnName(['列1', '列2'], [{ name: '列3' }], '列4'), '列5');

  // Joint field blocks deleting a referenced column; deleting an unreferenced column reports object refs.
  data.joint_fields = [
    validateJointField({ name: '标识', parts: [{ kind: 'column', column: '机柜' }, { kind: 'text', value: '-' }, { kind: 'column', column: '编号' }] }, data.columns),
  ];
  assert.throws(() => deleteColumn(data, 0), /联合字段/);

  const doc = newDocument();
  doc.objects.push(createObject('text', doc, { text: '{{名称}}' }));
  const colDel = deleteColumn(data, 2, { document: doc });
  assert.equal(colDel.deletedName, '名称');
  assert.equal(colDel.affectedObjects, 1);
  assert.deepEqual(colDel.data.columns, ['机柜', '编号']);
  assert.deepEqual(colDel.data.rows, [['R1', '01'], ['R1', '02']]);

  // Cannot delete last remaining column.
  const oneCol = createEmptyDataset({ columns: ['唯一'], rowCount: 1 }).data;
  assert.throws(() => deleteColumn(oneCol, 0), /至少保留一列/);

  // Cell length, row cap, column cap, and total byte cap enforcement.
  const maxCell = '字'.repeat(DATASET_LIMITS.MAX_CELL_CHARS);
  assert.doesNotThrow(() => updateCellValue(oneCol, 0, 0, maxCell));
  assert.throws(() => updateCellValue(oneCol, 0, 0, `${maxCell}超`), /过长/);

  const atMaxCols = createEmptyDataset({ columnCount: DATASET_LIMITS.MAX_COLS, rowCount: 1 }).data;
  assert.throws(() => insertColumn(atMaxCols), /200 列上限/);

  const atMaxRows = createEmptyDataset({ columnCount: 1, rowCount: DATASET_LIMITS.MAX_ROWS }).data;
  assert.throws(() => insertRow(atMaxRows), /10000 行上限/);

  // 16 MiB text byte cap: 16 rows × 1 MiB + 1 byte must be blocked.
  const bigRows = createEmptyDataset({ columnCount: 1, rowCount: 0 }).data;
  const chunk = 'a'.repeat(32_000);
  bigRows.rows = Array.from({ length: 525 }, () => [chunk]); // ~16.8 MB
  bigRows.marked = Array(525).fill(false);
  assert.throws(() => assertDatasetLimits(bigRows, { checkJsonSize: false }), /体积超过上限/);
});

test('DB03: 重命名列标题同步更新联合字段与画布对象，对禁编和异常占位给出简短提示并支持撤销', () => {
  const data = createEmptyDataset({ columns: ['编号', '偏移天数'], rowCount: 1 }).data;
  data.rows[0] = ['A01', '7'];
  data.joint_fields = [
    validateJointField({ name: '标签码', parts: [{ kind: 'column', column: '编号' }, { kind: 'text', value: '-X' }] }, data.columns),
  ];

  // Rename validation.
  assert.throws(() => validateColumnName('标签码', { columns: data.columns, jointFields: data.joint_fields }), /联合字段重名/);
  assert.throws(() => validateColumnName('流水号', { columns: data.columns, sequenceField: '流水号' }), /流水号重名/);
  assert.throws(() => renameColumn(data, 0, '偏移天数'), /已存在/);

  const renamed = renameColumn(data, 0, '设备号');
  assert.equal(renamed.changed, true);
  assert.deepEqual(renamed.data.columns, ['设备号', '偏移天数']);
  assert.equal(renamed.data.joint_fields[0].parts[0].column, '设备号');
  assert.equal(renamed.updatedJointFields, 1);

  // Build document with text, barcode, datetime offset, table cell, edit_locked peer, and malformed placeholder.
  const state = createState();
  const doc = state.document;
  const table = defaultTableSpec(doc, { rows: 1, columns: 2 });
  table.cells[0].text = '{{编号}}';
  table.cells[1].text = '固定';
  const tableObjs = generateTableObjects(doc, table);
  doc.table_groups = [table];
  doc.objects.push(
    ...tableObjs,
    createObject('text', doc, { text: 'ID:{{ 编号 }} / {{偏移天数}}', link_id: 'L1' }),
    createObject('barcode', doc, { symbology: 'CODE_128', text: '{{编号}}', link_id: 'L1', edit_locked: true }),
    createObject('text', doc, { text: '未闭合 {{编号 提示' }),
    createObject('datetime', doc, { dt_offset_field: '偏移天数' }),
  );

  // Sync rename of '编号' -> '设备号' inside editor undo transaction.
  const sync1 = syncRenamedColumnInDocument(state.document, '编号', '设备号');
  assert.equal(sync1.changed, true);
  assert.equal(sync1.updatedObjects, 2); // table cell text + unlocked linked text
  assert.equal(sync1.updatedTableCells, 1);
  assert.equal(sync1.skippedLocked, 1);
  assert.equal(sync1.skippedMalformed, 1);
  assert.ok(sync1.warnings.some((w) => w.includes('禁编')));
  assert.ok(sync1.warnings.some((w) => w.includes('链接')));
  assert.ok(sync1.warnings.some((w) => w.includes('占位符')));

  change(state, (d) => {
    d.objects = sync1.document.objects;
    d.table_groups = sync1.document.table_groups;
  });
  const linkedText = state.document.objects.find((o) => o.link_id === 'L1' && o.type === 'text');
  const lockedBarcode = state.document.objects.find((o) => o.link_id === 'L1' && o.type === 'barcode');
  assert.equal(linkedText.text, 'ID:{{设备号}} / {{偏移天数}}');
  assert.equal(lockedBarcode.text, '{{编号}}'); // untouched because edit_locked
  assert.equal(state.document.table_groups[0].cells[0].text, '{{设备号}}');

  // Undo restores original placeholders; redo re-applies them.
  assert.equal(historyStep(state, 'undo'), true);
  assert.equal(state.document.table_groups[0].cells[0].text, '{{编号}}');
  assert.equal(historyStep(state, 'redo'), true);
  assert.equal(state.document.table_groups[0].cells[0].text, '{{设备号}}');

  // Datetime offset field also syncs on rename.
  const syncDt = syncRenamedColumnInDocument(state.document, '偏移天数', '保质天数');
  assert.equal(syncDt.updatedObjects, 2); // text placeholder + datetime dt_offset_field
  assert.equal(syncDt.document.objects.find((o) => o.type === 'datetime').dt_offset_field, '保质天数');
});

test('SEQ06: 批量序列填列复用现有连号展开函数，支持 1–1000 行、多模式及边界拦截', () => {
  // expandSequence directly matches sequenceValue across modes.
  const hexRule = { ...sequenceDefaults(), mode: 'hex', start_text: '0E', step: 1, digits: 2, limit: '11', prefix: 'P-' };
  assert.deepEqual(expandSequence(hexRule, 5), [0, 1, 2, 3, 4].map((i) => sequenceValue(hexRule, i)));
  assert.equal(expandSequence(sequenceDefaults(), MAX_EXPAND_SEQUENCE_COUNT).length, 1000);
  assert.throws(() => expandSequence(sequenceDefaults(), 0), /1–1000/);
  assert.throws(() => expandSequence(sequenceDefaults(), 1001), /1–1000/);

  // Multi-segment rule fills a brand new dataset from null (ignoring continue_offset).
  const segRule = {
    ...sequenceDefaults(),
    mode: 'segments',
    continue_offset: 50,
    segments: [
      { kind: 'string', text: 'R' },
      { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 2, limit: '' },
      { ...defaultSegment('numeric'), start: 1, step: 1, digits: 2, limit: '2' },
    ],
  };
  const fromNull = fillColumnWithSequence(null, { sequence: segRule, count: 4, newColumnName: '端口编号' });
  assert.deepEqual(fromNull.data.columns, ['端口编号']);
  assert.deepEqual(fromNull.data.rows.map((r) => r[0]), ['RA01', 'RA02', 'RB01', 'RB02']);
  assert.equal(fromNull.addedRows, 4);

  // Overwrite existing column starting at row 2 and auto-extend rows.
  const numRule = { ...sequenceDefaults(), start: 10, step: 1, digits: 3, prefix: 'SW-' };
  const extended = fillColumnWithSequence(fromNull.data, {
    sequence: numRule, count: 5, columnIndex: 0, startRow: 2, mode: 'overwrite',
  });
  assert.deepEqual(extended.data.rows.map((r) => r[0]), ['RA01', 'RA02', 'SW-010', 'SW-011', 'SW-012', 'SW-013', 'SW-014']);
  assert.equal(extended.addedRows, 3);
  assert.equal(extended.data.marked.length, 7);

  // Append into a newly created column.
  const newColAppend = fillColumnWithSequence(extended.data, {
    sequence: { ...sequenceDefaults(), mode: 'alphabetic', alpha_start: 'A', step: 1 },
    count: 2,
    newColumnName: '序列',
    mode: 'append',
  });
  assert.deepEqual(newColAppend.data.columns, ['端口编号', '序列']);
  assert.equal(newColAppend.data.rows.length, 9);
  assert.deepEqual(newColAppend.data.rows.slice(7), [['', 'A'], ['', 'B']]);

  // Individual exception row can be edited after batch fill without breaking other rows.
  const tweaked = updateCellValue(newColAppend.data, 7, 1, 'A-备用');
  assert.equal(tweaked.rows[7][1], 'A-备用');
  assert.equal(tweaked.rows[8][1], 'B');

  // Exceeding 10,000 total rows is rejected.
  const nearLimit = createEmptyDataset({ columnCount: 1, rowCount: 9995 }).data;
  assert.throws(() => fillColumnWithSequence(nearLimit, {
    sequence: numRule, count: 10, columnIndex: 0, mode: 'append',
  }), /10000 行上限/);
});

test('DB10: 一键自动绑列覆盖 24 口配线架（横/纵）与表格（空表/合并格/条码格），并支持一步撤销', () => {
  // 1. 24-port landscape patch panel
  const base = newDocument();
  const patchType = { id: 'patch_panel', layout: 'panel', width_mm: 288, height_mm: 12 };
  const panelDoc = cableLayout(base, patchType, { count: 24, pitch: 12, text: 'P' });
  const cols24 = Array.from({ length: 24 }, (_, i) => `端口${i + 1}`);
  const state = createState();
  state.document = panelDoc;

  const panelResult = autoMatchColumnsToDocument(state.document, cols24, { mode: 'order' });
  assert.equal(panelResult.matchedCount, 24);
  assert.equal(panelResult.totalTargets, 24);
  change(state, (doc) => { doc.objects = panelResult.document.objects; });
  const boundTexts = state.document.objects.filter((o) => o.type === 'text').sort((a, b) => a.x_mm - b.x_mm);
  assert.deepEqual(boundTexts.map((o) => o.text), cols24.map((c) => `{{${c}}}`));
  assert.equal(bindText(boundTexts[23].text, { 端口24: 'CORE-24' }), 'CORE-24');

  // Single undo restores all 24 ports at once.
  assert.equal(historyStep(state, 'undo'), true);
  const restoredTexts = state.document.objects.filter((o) => o.type === 'text').sort((a, b) => a.x_mm - b.x_mm);
  assert.equal(restoredTexts[0].text, 'P\n01');
  assert.equal(restoredTexts[23].text, 'P\n24');

  // 2. 24-port portrait patch panel (vertical reading order)
  const portraitBase = { ...newDocument(), orientation: 'portrait', width_mm: 12, height_mm: 288 };
  const portraitPanel = cableLayout(portraitBase, patchType, { count: 24, pitch: 12, text: 'V' });
  const portraitRes = autoMatchColumnsToDocument(portraitPanel, cols24, { mode: 'order' });
  assert.equal(portraitRes.matchedCount, 24);
  const vTexts = portraitRes.document.objects.filter((o) => o.type === 'text').sort((a, b) => a.y_mm - b.y_mm);
  assert.deepEqual(vTexts.map((o) => o.text), cols24.map((c) => `{{${c}}}`));

  // 3. Fresh empty 3x4 table (no pre-existing cell text objects) + merged cell + barcode cell
  const tableDoc = newDocument();
  const table = defaultTableSpec(tableDoc, { rows: 3, columns: 4 });
  mergeCells(table, new Set(['0:0', '0:1'])); // now 11 visible cells
  table.cells[1].kind = 'barcode';
  table.cells[1].barcode = { symbology: 'CODE_128', scale: 2, height: 40 };
  tableDoc.table_groups = [table];
  tableDoc.objects = generateTableObjects(tableDoc, table);
  // Confirm empty text cells started without text objects.
  assert.equal(tableDoc.objects.filter((o) => o.type === 'text').length, 0);

  const tableCols = Array.from({ length: 11 }, (_, i) => `C${i + 1}`);
  const tableRes = autoMatchColumnsToDocument(tableDoc, tableCols, { mode: 'order' });
  assert.equal(tableRes.matchedCount, 11);
  assert.equal(tableRes.document.table_groups[0].cells.length, 11);
  assert.deepEqual(tableRes.document.table_groups[0].cells.map((c) => c.text), tableCols.map((c) => `{{${c}}}`));
  assert.equal(tableRes.document.objects.find((o) => o.type === 'barcode' && o.table_cell === '0:2').text, '{{C2}}');
  // Newly created table cell text objects inherit the table group_id so group selection stays whole.
  assert.ok(tableRes.document.objects.filter((o) => o.table_group === table.id && o.type === 'text').every((o) => o.group_id === table.id));
  assert.doesNotThrow(() => validateDocument(tableRes.document));

  // 4. Name-based matching: object name, exact text, case-insensitive, prefix with colon, and edit_locked skip
  const namedDoc = newDocument();
  namedDoc.objects.push(
    createObject('text', namedDoc, { x_mm: 2, y_mm: 2, name: '资产编号', text: '占位' }),
    createObject('text', namedDoc, { x_mm: 2, y_mm: 8, text: '型号：' }),
    createObject('text', namedDoc, { x_mm: 2, y_mm: 14, text: 'port' }),
    createObject('text', namedDoc, { x_mm: 30, y_mm: 2, text: '备注', edit_locked: true }),
  );
  const nameRes = autoMatchColumnsToDocument(namedDoc, ['资产编号', '型号', 'Port', '备注'], { mode: 'name' });
  assert.equal(nameRes.matchedCount, 3);
  assert.equal(nameRes.skippedLocked, 1);
  assert.equal(nameRes.document.objects[0].text, '{{资产编号}}');
  assert.equal(nameRes.document.objects[1].text, '型号：{{型号}}');
  assert.equal(nameRes.document.objects[2].text, '{{Port}}');
  assert.equal(nameRes.document.objects[3].text, '备注');

  // 5. Linked text + barcode pair counts as one logical slot in order mode.
  const linkedDoc = newDocument();
  linkedDoc.objects.push(
    createObject('text', linkedDoc, { x_mm: 2, y_mm: 2, text: 'A', link_id: 'grp1' }),
    createObject('barcode', linkedDoc, { x_mm: 2, y_mm: 8, symbology: 'CODE_128', text: 'A', link_id: 'grp1' }),
    createObject('text', linkedDoc, { x_mm: 30, y_mm: 2, text: 'B' }),
  );
  const linkRes = autoMatchColumnsToDocument(linkedDoc, ['编码', '名称'], { mode: 'order' });
  assert.equal(linkRes.matchedCount, 2);
  assert.equal(linkRes.document.objects[0].text, '{{编码}}');
  assert.equal(linkRes.document.objects[1].text, '{{编码}}');
  assert.equal(linkRes.document.objects[2].text, '{{名称}}');

  // 6. Respects 200-object limit when creating new table cell text objects.
  const crowdedDoc = newDocument();
  const smallTable = defaultTableSpec(crowdedDoc, { rows: 2, columns: 2 });
  crowdedDoc.table_groups = [smallTable];
  crowdedDoc.objects = [
    ...Array.from({ length: 194 }, () => createObject('rect', crowdedDoc, { x_mm: 1, y_mm: 1, width_mm: 2, height_mm: 2 })),
    ...generateTableObjects(crowdedDoc, smallTable), // +4 rects = 198 objects
  ];
  const cappedRes = autoMatchColumnsToDocument(crowdedDoc, ['A', 'B', 'C', 'D'], { mode: 'order' });
  assert.equal(cappedRes.matchedCount, 2);
  assert.equal(cappedRes.truncatedByObjectLimit, true);
  assert.equal(cappedRes.document.objects.length, 200);
});

test('DB10: 选区自动绑列仅作用于所选对象，新建空数据集与序列填列结果保持一致', () => {
  // 1. Selection-scoped auto-match leaves unselected objects untouched.
  const doc = newDocument();
  const title = createObject('text', doc, { x_mm: 2, y_mm: 2, text: '固定标题' });
  const a = createObject('text', doc, { x_mm: 2, y_mm: 8, text: '槽1' });
  const b = createObject('text', doc, { x_mm: 20, y_mm: 8, text: '槽2' });
  doc.objects.push(title, a, b);
  const scoped = autoMatchColumnsToDocument(doc, ['编号', '位置'], {
    mode: 'order',
    selectedIds: new Set([a.id, b.id]),
  });
  assert.equal(scoped.matchedCount, 2);
  assert.equal(scoped.document.objects[0].text, '固定标题');
  assert.equal(scoped.document.objects[1].text, '{{编号}}');
  assert.equal(scoped.document.objects[2].text, '{{位置}}');
  assert.doesNotThrow(() => validateDocument(scoped.document));

  // 2. Newly created empty dataset + batch fill keeps rows aligned.
  const created = createEmptyDataset({ name: '零基础表', columns: ['端口', '位置'], rowCount: 2 });
  const filled = fillColumnWithSequence(created.data, {
    sequence: { ...sequenceDefaults(), start: 1, step: 1, digits: 2, prefix: 'P-' },
    count: 3,
    columnIndex: 0,
    startRow: 0,
  });
  created.data = filled.data;
  assert.deepEqual(created.data.rows.map((r) => r[0]), ['P-01', 'P-02', 'P-03']);
  created.data = insertRow(created.data, { values: ['P-04', 'D'] }).data;
  assert.equal(created.data.rows.length, 4);
});
