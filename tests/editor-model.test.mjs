import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, alignSelection, bindText, change, copiedObjects, createObject,
  createState, defaultSequence, deleteSelection, documentWarnings,
  duplicateSelection, expandGroups, groupSelection, historyStep,
  newDocument, rotateSelection, selected, validateDocument, uuid,
} from '../web/editor-model.js';
import {
  autoLengthDocument, cableLayout, generateTableObjects, mergeCells,
  objectBounds, tableCells, tileGeometry, splitTableCells,
} from '../web/editor-layouts.js';
import { csvText, transformValue } from '../web/editor-data.js';
import { base64Bytes, jobName, printProfile } from '../web/print-settings.js';
import { drawText } from '../web/editor-text.js';
import { renderDocument } from '../web/editor-canvas.js';
import { sequenceValue, previewSequence, selectionFromOffsets } from '../web/editor-sequence.js';

// These tests exercise public behavior, without a browser, network or third-party
// packages. Pixel rendering and DOM interactions remain browser-test coverage.
const near = (actual, expected, tolerance = 1e-9) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};
const centerDistance = (a, b) => Math.hypot(
  a.x_mm + a.width_mm / 2 - b.x_mm - b.width_mm / 2,
  a.y_mm + a.height_mm / 2 - b.y_mm - b.height_mm / 2,
);

function groupFixture() {
  const state = createState();
  const first = addObject(state, 'rect', {
    x_mm: 10, y_mm: 5, width_mm: 6, height_mm: 4,
  });
  const second = addObject(state, 'rect', {
    x_mm: 25, y_mm: 7, width_mm: 8, height_mm: 6,
  });
  state.selection = new Set([first.id, second.id]);
  groupSelection(state);
  return { state, first, second };
}

function tableFixture() {
  const cells = tableCells(2, 2);
  ['A', 'B', 'C', 'D'].forEach((value, index) => { cells[index].text = value; });
  return {
    id: 'table-test', rows: 2, columns: 2,
    x_mm: 2, y_mm: 1, width_mm: 40, height_mm: 20,
    font_size_mm: 2, line_width_mm: 0.2, padding_mm: 0.5, cells,
  };
}

function documentWithTable(table) {
  const document = newDocument();
  document.table_groups = [structuredClone(table)];
  document.objects = generateTableObjects(document, table);
  return document;
}

test('自动编号默认关闭，不改写已有字段或未绑定占位符', () => {
  const sequence = defaultSequence();
  assert.equal(sequence.enabled, false);
  assert.equal(bindText('{{打印序号}}', {}, sequence, 4), '{{打印序号}}');
  const row = { 名称: '交换机', 序号: '000124' };
  assert.equal(bindText('{{序号}} / {{名称}} / {{未知列}}', row, sequence),
    '000124 / 交换机 / {{未知列}}');
  assert.deepEqual(row, { 名称: '交换机', 序号: '000124' });
});

test('自动序号与 Excel 同名时保留原值并报告冲突', () => {
  const document = newDocument();
  document.objects.push(createObject('text', document, { text: '{{序号}}' }));
  const row = { 序号: '000000123456789012345678901' };
  const sequence = { ...defaultSequence(), enabled: true, field: '序号' };
  assert.equal(bindText('{{序号}}', row, sequence, 99), row.序号);
  const warnings = documentWarnings(document, row, sequence, 99);
  assert.ok(warnings.some((message) => message.includes('序号') && message.includes('冲突')));
  assert.equal(row.序号, '000000123456789012345678901');
});

test('负步长跨零时符号与补零分离', () => {
  const sequence = {
    ...defaultSequence(), enabled: true, start: 1, step: -1,
    digits: 3, prefix: '端口-', suffix: '-A',
  };
  assert.deepEqual([0, 1, 2, 3].map((index) => bindText('{{打印序号}}', {}, sequence, index)),
    ['端口-001-A', '端口-000-A', '端口--001-A', '端口--002-A']);
  assert.equal(bindText('{{打印序号}}', {}, { ...sequence, prefix: '', suffix: '' }, 2), '-001');
});

test('编号拒绝小数、不安全整数与结果溢出', () => {
  const sequence = { ...defaultSequence(), enabled: true };
  for (const override of [
    { start: 1.5 }, { step: 0.5 }, { start: Number.MAX_SAFE_INTEGER + 1 },
    { digits: 1.5 }, { digits: 17 },
  ]) {
    assert.throws(() => bindText('{{打印序号}}', {}, { ...sequence, ...override }, 0));
  }
  assert.throws(() => bindText('{{打印序号}}', {}, sequence, -1));
  assert.throws(() => bindText('{{打印序号}}', {}, sequence, 0.5));
  assert.throws(() => bindText('{{打印序号}}', {}, {
    ...sequence, start: Number.MAX_SAFE_INTEGER, step: 1,
  }, 1));
});

test('长编号补零、前后缀和替换始终保留字符串精度', () => {
  const identifier = '123456789012345678901';
  assert.equal(transformValue(identifier, 'pad', '25').value, '0000123456789012345678901');
  assert.equal(transformValue(identifier, 'affix', 'SW-', '-A').value, 'SW-123456789012345678901-A');
  assert.equal(transformValue('000124', 'pad', '4').value, '000124');
  assert.equal(transformValue('AA.AA', 'replace', '.', '/').value, 'AA/AA');
  assert.equal(transformValue('ab研发', 'upper').value, 'AB研发');
  assert.equal(transformValue('AB研发', 'lower').value, 'ab研发');
  assert.throws(() => transformValue(identifier, 'replace', '', 'x'));
});

test('日期转换验证闰日，并保持无法识别的原文', () => {
  assert.equal(transformValue('2024-02-29T00:00:00+08:00', 'date').value, '2024-02-29');
  assert.equal(transformValue('2026/1/2 09:00:00', 'date').value, '2026-01-02');
  for (const input of ['2023-02-29T00:00:00', '123456789012345678901', '02/03/2024']) {
    const result = transformValue(input, 'date');
    assert.equal(result.value, input);
    assert.ok(result.warning);
  }
});

test('CSV 标准转义完整保留特殊字符与字段内换行', () => {
  const rows = [['A&B "研发"\n交换机', '普通值'], ['逗号,字段', '']];
  const original = structuredClone(rows);
  assert.equal(csvText(['名称', '备注'], rows, false),
    '\uFEFF"名称","备注"\r\n"A&B ""研发""\n交换机","普通值"\r\n"逗号,字段",""\r\n');
  assert.deepEqual(rows, original);
});

test('CSV 默认防公式并显式增加编号文本前缀，不改写数据集', () => {
  const rows = [
    ['=1+1', '+SUM(1,2)', '-1', '@name'],
    ['123456789012345678901', '000124', '正常', '123'],
  ];
  const original = structuredClone(rows);
  assert.equal(csvText(['A', 'B', 'C', 'D'], rows),
    '\uFEFF"A","B","C","D"\r\n"\'=1+1","\'+SUM(1,2)","\'-1","\'@name"\r\n' +
    '"\'123456789012345678901","\'000124","正常","123"\r\n');
  assert.deepEqual(rows, original);
  // CSV has no cell types: opt-out exports literal values, not a formula evaluator.
  assert.equal(csvText(['值'], [['=1+1']], false), '\uFEFF"值"\r\n"=1+1"\r\n');
});

test('选中一个组成员会扩展到整组，对齐保持相对几何', () => {
  const { state, first, second } = groupFixture();
  assert.deepEqual(expandGroups(state, new Set([first.id])), new Set([first.id, second.id]));
  const relative = [second.x_mm - first.x_mm, second.y_mm - first.y_mm];
  alignSelection(state, 'left');
  // Modern documents align inside the configured left margin (2 mm by default).
  near(first.x_mm, state.document.margins_mm.left);
  assert.deepEqual([second.x_mm - first.x_mm, second.y_mm - first.y_mm], relative);
  const distance = centerDistance(first, second);
  rotateSelection(state, 90);
  near(centerDistance(first, second), distance);
  assert.equal(first.rotation, 90);
  assert.equal(second.rotation, 90);
});

test('组副本获得独立 UUID，撤销重做保留整组关系', () => {
  const { state, first, second } = groupFixture();
  const before = structuredClone(state.document);
  duplicateSelection(state);
  const copies = selected(state);
  assert.equal(copies.length, 2);
  const uuidV4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  copies.forEach((object) => assert.match(object.id, uuidV4));
  assert.match(copies[0].group_id, uuidV4);
  assert.notEqual(copies[0].group_id, first.group_id);
  assert.equal(copies[0].group_id, copies[1].group_id);
  assert.equal(new Set(state.document.objects.map((object) => object.id)).size, 4);
  near(copies[1].x_mm - copies[0].x_mm, second.x_mm - first.x_mm);
  near(copies[1].y_mm - copies[0].y_mm, second.y_mm - first.y_mm);
  assert.deepEqual(state.document.objects.slice(0, 2), before.objects);
  const duplicated = structuredClone(state.document);
  assert.equal(historyStep(state, 'undo'), true);
  assert.deepEqual(state.document, before);
  assert.equal(historyStep(state, 'redo'), true);
  assert.deepEqual(state.document, duplicated);
});

test('组内锁定成员阻止部分移动和删除，分支编辑清除旧重做', () => {
  const { state, first } = groupFixture();
  first.locked = true;
  const before = structuredClone(state.document);
  assert.equal(selected(state, true).length, 0);
  alignSelection(state, 'right');
  deleteSelection(state);
  assert.deepEqual(state.document, before);
  first.locked = false;
  change(state, (document) => { document.width_mm = 75; });
  historyStep(state, 'undo');
  change(state, (document) => { document.width_mm = 80; });
  assert.equal(historyStep(state, 'redo'), false);
  assert.equal(state.document.width_mm, 80);
});

test('矩形连续单元格合并保留阅读顺序与完整网格', () => {
  const table = tableFixture();
  const merged = mergeCells(table, new Set(['0:1', '0:0']));
  assert.deepEqual(merged, { row: 0, col: 0, rowspan: 1, colspan: 2, text: 'A\nB' });
  assert.equal(table.cells.length, 3);
  const document = documentWithTable(table);
  assert.doesNotThrow(() => validateDocument(document));
  const rectangles = document.objects.filter((object) => object.type === 'rect');
  assert.equal(rectangles.length, 3);
  const wide = rectangles.find((object) => object.table_cell === '0:0');
  near(wide.width_mm, table.width_mm);
  assert.ok(document.objects.every((object) => object.table_group === table.id));
});

test('不连续合并必须拒绝，失败不能改变原始表格', () => {
  const table = tableFixture();
  const before = structuredClone(table);
  assert.throws(() => mergeCells(table, new Set(['0:0', '1:1'])), /矩形区域/);
  assert.deepEqual(table, before);
  assert.throws(() => mergeCells(table, new Set(['0:0'])), /至少两个/);
  assert.deepEqual(table, before);
});

test('重新建立网格拆开合并区域，保留锚点文本且不交叠', () => {
  const table = tableFixture();
  mergeCells(table, new Set(['0:0', '0:1']));
  table.cells = tableCells(table.rows, table.columns, table.cells);
  assert.equal(table.cells.length, 4);
  assert.ok(table.cells.every((cell) => cell.rowspan === 1 && cell.colspan === 1));
  assert.deepEqual(table.cells.map((cell) => cell.text), ['A\nB', '', 'C', 'D']);
  assert.doesNotThrow(() => validateDocument(documentWithTable(table)));
});

test('表格导入拒绝交叠、缺格与越界合并区域', () => {
  const overlap = tableFixture();
  overlap.cells.push(structuredClone(overlap.cells[0]));
  assert.throws(() => validateDocument(documentWithTable(overlap)), /重叠/);
  const missing = tableFixture();
  missing.cells.pop();
  assert.throws(() => validateDocument(documentWithTable(missing)), /不完整/);
  const outside = tableFixture();
  outside.cells[0].rowspan = 3;
  assert.throws(() => validateDocument(documentWithTable(outside)), /区域无效/);
});

test('复制表格隔离对象、组与表格元数据，修改副本不影响原件', () => {
  const original = documentWithTable(tableFixture());
  const before = structuredClone(original);
  const copied = copiedObjects(original, original.objects);
  assert.equal(copied.tableGroups.length, 1);
  const table = copied.tableGroups[0];
  assert.notEqual(table.id, original.table_groups[0].id);
  assert.ok(copied.objects.every((object) => object.table_group === table.id));
  assert.ok(copied.objects.every((object) => object.group_id !== original.objects[0].group_id));
  assert.equal(new Set(copied.objects.map((object) => object.group_id)).size, 1);
  copied.tableGroups[0].cells[0].text = '副本';
  assert.deepEqual(original, before);
});

test('线缆直径、周长和旗帜参数产生可核对的物理长度', () => {
  const document = newDocument();
  const wrapType = { id: 'cable_wrap', layout: 'wrap', width_mm: 50, height_mm: 24 };
  const diameter = cableLayout(document, wrapType, { diameter: 10, overlap: 3 });
  near(diameter.width_mm, Math.PI * 10 + 3);
  const circumference = cableLayout(document, wrapType, {
    wrapMode: 'circumference', circumference: 32, overlap: 4,
  });
  near(circumference.width_mm, 36);
  near(circumference.guide_regions[0].width_mm, 4);
  const flag = cableLayout(document, {
    id: 'cable_flag', layout: 'flag', width_mm: 80, height_mm: 18,
  }, { flagLength: 20, flagWrap: 15 });
  near(flag.width_mm, 55);
  near(flag.guide_regions[0].width_mm, 15);
  assert.equal(document.objects.length, 0);
});

test('自动长度使用旋转后的外边界，忽略隐藏对象且不改原文档', () => {
  const document = newDocument();
  document.objects = [
    createObject('rect', document, {
      x_mm: 10, y_mm: 3, width_mm: 30, height_mm: 10, rotation: 90,
    }),
    createObject('rect', document, { x_mm: 500, hidden: true }),
  ];
  const before = structuredClone(document);
  const fitted = autoLengthDocument(document);
  near(fitted.width_mm, 12);
  const visibleBounds = objectBounds(fitted.objects[0]);
  near(visibleBounds.left, 1);
  near(fitted.width_mm - visibleBounds.right, 1);
  assert.deepEqual(document, before);
});

test('不同对象内容宽度可生成不同标签长度，同时保持介质高度', () => {
  const widths = [10, 25, 55];
  const documents = widths.map((width) => {
    const document = newDocument();
    document.objects.push(createObject('rect', document, { width_mm: width }));
    return autoLengthDocument(document);
  });
  assert.deepEqual(documents.map((document) => document.width_mm), [12, 27, 57]);
  assert.ok(documents.every((document) => document.height_mm === 24 && document.dpi === 360));
  // fitText=true requires real browser font metrics; it is intentionally not mocked here.
});

test('分片按行排列，搭接准确并覆盖源图全部像素', () => {
  const width = 83, height = 47;
  const tiles = tileGeometry(width, height, 254, {
    width_mm: 5, height_mm: 3, overlap_mm: 0.5,
  });
  assert.deepEqual(tiles.map(({ x, y }) => [x, y]), [[0, 0], [45, 0], [0, 25], [45, 25]]);
  near(tiles[0].x + tiles[0].width - tiles[1].x, 5);
  near(tiles[0].y + tiles[0].height - tiles[2].y, 5);
  assert.ok(tiles.every((tile) => tile.width_mm === 5 && tile.height_mm === 3));
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      assert.ok(tiles.some((tile) => x >= tile.x && y >= tile.y &&
        x < tile.x + tile.width && y < tile.y + tile.height), `源像素 ${x},${y} 未覆盖`);
    }
  }
});

test('分片拒绝无效搭接、超过百页和过大单片', () => {
  assert.equal(tileGeometry(1000, 1000, 254, {
    width_mm: 10, height_mm: 10,
  }).length, 100);
  assert.throws(() => tileGeometry(1001, 1000, 254, {
    width_mm: 10, height_mm: 10,
  }), /100/);
  assert.throws(() => tileGeometry(100, 50, 254, {
    width_mm: 6, height_mm: 5, overlap_mm: 5,
  }));
  assert.throws(() => tileGeometry(4001, 4000, 600, {
    width_mm: 4001 / 600 * 25.4, height_mm: 4000 / 600 * 25.4,
  }), /分片尺寸过大/);
});

test('分片接受 1600 万与单边 20000 的边界，拒绝任一边越界', () => {
  const atAreaLimit = tileGeometry(4000, 4000, 600, {
    width_mm: 4000 / 600 * 25.4, height_mm: 4000 / 600 * 25.4,
  });
  assert.equal(atAreaLimit.length, 1);
  assert.equal(atAreaLimit[0].width * atAreaLimit[0].height, 16_000_000);
  const atEdgeLimit = tileGeometry(20_000, 800, 600, {
    width_mm: 20_000 / 600 * 25.4, height_mm: 800 / 600 * 25.4,
  });
  assert.equal(atEdgeLimit.length, 1);
  assert.equal(atEdgeLimit[0].width, 20_000);
  for (const dimensions of [
    { width_mm: 20_001 / 600 * 25.4, height_mm: 1 },
    { width_mm: 1, height_mm: 20_001 / 600 * 25.4 },
  ]) {
    assert.throws(() => tileGeometry(20_001, 24, 600, dimensions), /分片尺寸过大/);
  }
});

test('画布在分配浏览器像素前拒绝超面积或单边超限', async () => {
  const document = { ...newDocument(), dpi: 600 };
  await assert.rejects(renderDocument({
    ...document, width_mm: 4001 / 600 * 25.4, height_mm: 4000 / 600 * 25.4,
  }), /标签尺寸过大/);
  for (const dimensions of [
    { width_mm: 20_001 / 600 * 25.4, height_mm: 1 },
    { width_mm: 1, height_mm: 20_001 / 600 * 25.4 },
  ]) {
    await assert.rejects(renderDocument({ ...document, ...dimensions }), /标签尺寸过大/);
  }
  // Rounded pixels alone would fit; the template API uses ceil for its allocation budget.
  await assert.rejects(renderDocument({
    ...document, width_mm: 4000.1 / 600 * 25.4, height_mm: 4000 / 600 * 25.4,
  }), /标签尺寸过大/);
});

test('弧形文字逐字使用不同切线，不是旋转整块文字', () => {
  const rotations = [], glyphs = [];
  const context = {
    measureText: () => ({ width: 8 }),
    save() {}, restore() {}, translate() {}, scale() {},
    rotate(angle) { rotations.push(angle); },
    fillText(text) { glyphs.push(text); },
    beginPath() {}, moveTo() {}, lineTo() {}, stroke() {},
  };
  const result = drawText(context, {
    font_size_mm: 10, font_family: 'Arial', text_path: 'arc',
    arc_radius_mm: 40, arc_degrees: 120, align: 'center',
  }, 'ABCD', 100, 60, 1);
  assert.equal(result.fits, true);
  assert.deepEqual(glyphs, ['A', 'B', 'C', 'D']);
  assert.equal(rotations.length, 4);
  assert.ok(rotations[0] < rotations[1] && rotations[1] < rotations[2] && rotations[2] < rotations[3]);
  assert.ok(rotations[0] < 0 && rotations[3] > 0);
});

test('任务名称按 UTF-8 字节限制，保留完整字符与批次后缀', () => {
  const suffix = ' · 100000 片100';
  const name = jobName('研发🖨'.repeat(100), suffix);
  assert.ok(Buffer.byteLength(name, 'utf8') <= 200);
  assert.ok(name.endsWith(suffix));
  assert.equal(Buffer.from(name, 'utf8').toString('utf8'), name);
  assert.throws(() => jobName('不允许\n控制字符'));
  assert.throws(() => jobName('   '));
});

test('打印正文的 Base64 字节数正确处理两种 padding 与 Unicode', () => {
  for (const content of ['a', 'ab', 'abc', '标签数据\n123', '\u0000\u0001']) {
    const bytes = Buffer.from(content, 'utf8');
    assert.equal(base64Bytes(bytes.toString('base64')), bytes.length);
  }
});

test('字母流水号跨 Z/AA，保持大小写并支持递减', () => {
  const sequence = { ...defaultSequence(), enabled: true, mode: 'alphabetic', alpha_start: 'Z' };
  assert.deepEqual(previewSequence(sequence, 3).map((entry) => entry.value), ['Z', 'AA', 'AB']);
  assert.deepEqual(previewSequence({ ...sequence, alpha_start: 'z' }, 3).map((entry) => entry.value), ['z', 'aa', 'ab']);
  assert.deepEqual(previewSequence({ ...sequence, alpha_start: 'AA', step: -1 }, 3).map((entry) => entry.value), ['AA', 'Z', 'Y']);
  assert.throws(() => sequenceValue({ ...sequence, alpha_start: 'A', step: -1 }, 1));
  assert.throws(() => sequenceValue({ ...sequence, alpha_start: 'Aa' }, 0));
});

test('每值重复、序列段预览和正式字段绑定使用相同结果', () => {
  const sequence = { ...defaultSequence(), enabled: true, start: 2, step: 3, repeat: 2, digits: 2 };
  const preview = previewSequence(sequence, 6);
  assert.deepEqual(preview.map((entry) => entry.value), ['02', '02', '05', '05', '08', '08']);
  assert.deepEqual(preview.map((entry) => entry.segment), [0, 0, 1, 1, 2, 2]);
  preview.forEach((entry) => assert.equal(bindText('{{打印序号}}', {}, sequence, entry.index), entry.value));
  assert.throws(() => sequenceValue({ ...sequence, repeat: 0 }, 0));
  assert.throws(() => sequenceValue({ ...sequence, repeat: 1.5 }, 0));
});

test('选定长数字子串按精确整数递增，其他字符保持不变', () => {
  const sequence = {
    ...defaultSequence(), enabled: true, mode: 'substring', step: 2,
    substring_template: 'ID-123456789012345678901-X', substring_start: 3,
    substring_length: 21, substring_kind: 'numeric',
  };
  assert.equal(sequenceValue(sequence, 1), 'ID-123456789012345678903-X');
  assert.equal(sequenceValue({ ...sequence, step: -2 }, 1), 'ID-123456789012345678899-X');
  assert.equal(sequenceValue({ ...sequence, substring_template: 'ID-999-X', substring_length: 3, step: 1 }, 1), 'ID-1000-X');
});

test('Unicode 选区不会切开代理对，子串重复预览保持基础串', () => {
  const text = '设备😀-009-Z';
  const selected = selectionFromOffsets(text, 5, 8);
  assert.deepEqual(selected, { substring_start: 4, substring_length: 3 });
  const sequence = { ...defaultSequence(), mode: 'substring', substring_template: text, ...selected, repeat: 2 };
  assert.deepEqual(previewSequence(sequence, 4).map((entry) => entry.value), ['设备😀-009-Z', '设备😀-009-Z', '设备😀-010-Z', '设备😀-010-Z']);
  assert.throws(() => selectionFromOffsets(text, 3, 8));
  assert.throws(() => selectionFromOffsets(text, 5, 5));
});

test('选定字母子串跨位增长，不递增旁边数字且不覆盖同名数据', () => {
  const sequence = {
    ...defaultSequence(), enabled: true, mode: 'substring', substring_template: '柜-Z-009',
    substring_start: 2, substring_length: 1, substring_kind: 'alphabetic',
  };
  assert.equal(sequenceValue(sequence, 1), '柜-AA-009');
  assert.equal(bindText('{{打印序号}}', { 打印序号: '原始000124' }, sequence, 1), '原始000124');
});

test('条码单元格生成真实条码对象，字段绑定与元数据保持一致', () => {
  const table = tableFixture();
  table.cells[0] = { ...table.cells[0], kind: 'barcode', text: '{{资产编号}}', barcode: { symbology: 'QR_CODE', scale: 2, height: 60 } };
  const document = documentWithTable(table), codes = document.objects.filter((object) => object.type === 'barcode');
  assert.equal(codes.length, 1);
  assert.equal(codes[0].symbology, 'QR_CODE');
  assert.equal(codes[0].table_cell, '0:0');
  assert.equal(codes[0].include_text, false);
  assert.equal(bindText(codes[0].text, { 资产编号: '000124' }), '000124');
  assert.doesNotThrow(() => validateDocument(document));
});

test('条码与空白格合并后拆分，只保留一个条码并保留参数', () => {
  const table = tableFixture();
  table.cells[0] = { ...table.cells[0], kind: 'barcode', text: 'A-001', barcode: { symbology: 'CODE_128', scale: 2, height: 60 } };
  table.cells[1].text = '';
  const merged = mergeCells(table, new Set(['0:0', '0:1']));
  assert.equal(merged.kind, 'barcode');
  assert.equal(merged.text, 'A-001');
  splitTableCells(table, new Set(['0:0']));
  assert.equal(table.cells.length, 4);
  assert.equal(table.cells.filter((cell) => cell.kind === 'barcode').length, 1);
  assert.equal(table.cells[1].text, '');
  assert.deepEqual(table.cells[0].barcode, { symbology: 'CODE_128', scale: 2, height: 60 });
  assert.doesNotThrow(() => validateDocument(documentWithTable(table)));
});

test('不同条码内容不能静默合并，网格重建保留锚点条码', () => {
  const table = tableFixture();
  table.cells[0] = { ...table.cells[0], kind: 'barcode', barcode: { symbology: 'QR_CODE', scale: 2, height: 60 } };
  const before = structuredClone(table);
  assert.throws(() => mergeCells(table, new Set(['0:0', '0:1'])), /空白格/);
  assert.deepEqual(table, before);
  const rebuilt = tableCells(3, 2, table.cells);
  assert.equal(rebuilt[0].kind, 'barcode');
  rebuilt[0].barcode.scale = 4;
  assert.equal(table.cells[0].barcode.scale, 2);
  table.cells[0].barcode.height = 1001;
  assert.throws(() => generateTableObjects(newDocument(), table), /高度/);
});

test('Epson 原生尺寸来自探测 profile，缺失或错误 profile 不推测', () => {
  const profile = { id: 'fast', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811 };
  const cap = { native: true, adapter: 'epson_labelworks', model: 'LW-Z5000', modes: [profile], default_settings: { mode: 'fast' } };
  assert.deepEqual(printProfile(cap, {}), { ...profile, adapter: cap.adapter, model: cap.model });
  assert.throws(() => printProfile(null, {}), /尚未获取/);
  assert.throws(() => printProfile({ ...cap, modes: [] }, {}), /参数缺失/);
  assert.throws(() => printProfile({ ...cap, modes: [{ ...profile, head_dpi: null }] }, {}), /参数缺失/);
});

test('UUID 在没有 randomUUID 时使用安全随机值并设置版本及变体位', () => {
  let calls = 0;
  const result = uuid({ getRandomValues(bytes) { calls++; bytes.fill(255); return bytes; } });
  assert.equal(calls, 1);
  assert.equal(result, 'ffffffff-ffff-4fff-bfff-ffffffffffff');
  assert.equal(uuid({ getRandomValues(bytes) { bytes.fill(0); return bytes; } }), '00000000-0000-4000-8000-000000000000');
  assert.equal(uuid({ randomUUID() { return '00000000-0000-4000-8000-000000000001'; }, getRandomValues() { throw new Error('fallback should not run'); } }), '00000000-0000-4000-8000-000000000001');
  assert.throws(() => uuid({}), /随机数/);
});
