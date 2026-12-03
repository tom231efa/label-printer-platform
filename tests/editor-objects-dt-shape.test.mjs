import test from 'node:test';
import assert from 'node:assert/strict';
import { createObject, newDocument, validateDocument } from '../web/editor-model.js';
import {
  DATETIME_FORMATS, applyDateOffset, formatDateTime, parseLocalDateTime, refreshDocumentDateTimes,
  resolveDateTimeText, toLocalIsoString,
} from '../web/editor-datetime.js';
import {
  arcGeometry, drawShape, endpointGeometry, fillPatternTile,
  lineDashSegments, polygonVertices,
} from '../web/editor-shapes.js';
import { buildPrintPlan, resolvePlanTexts } from '../web/editor-output-range.js';

test('日期/时间格式化涵盖预设、自定义转义、12/24 小时制、星期与半角/全角数字', () => {
  const dt = new Date(2026, 10, 29, 20, 9, 5); // 2026-11-29 20:09:05 (Sunday)
  assert.equal(formatDateTime(dt, 'YYYY-MM-DD'), '2026-11-29');
  assert.equal(formatDateTime(dt, 'YY/MM/DD HH:mm:ss'), '26/11/29 20:09:05');
  assert.equal(formatDateTime(dt, 'YYYY年M月D日 dddd'), '2026年11月29日 星期日');
  assert.equal(formatDateTime(dt, 'AA hh:mm A'), '下午 08:09 PM');
  assert.equal(formatDateTime(dt, '[EXP ]YYYY.MM.DD'), 'EXP 2026.11.29');
  assert.equal(formatDateTime(dt, 'YYYY-MM-DD', { halfWidth: false }), '２０２６-１１-２９');

  // Strict local calendar parsing rejects nonexistent leap days.
  assert.ok(parseLocalDateTime('2024-02-29T12:30:00'));
  assert.equal(parseLocalDateTime('2025-02-29T12:30:00'), null);
  assert.equal(parseLocalDateTime('2026-13-01'), null);

  // V-30: preset labels format the live current date instead of hardcoded 2026-11-29
  const today = new Date();
  const isoPreset = DATETIME_FORMATS.find((f) => f.id === 'iso_date');
  const slashPreset = DATETIME_FORMATS.find((f) => f.id === 'slash_date');
  const dotPreset = DATETIME_FORMATS.find((f) => f.id === 'dot_date');
  const shortSlashPreset = DATETIME_FORMATS.find((f) => f.id === 'short_year_slash');
  const weekdayPreset = DATETIME_FORMATS.find((f) => f.id === 'date_weekday');
  assert.equal(isoPreset.label, `YYYY-MM-DD（${formatDateTime(today, 'YYYY-MM-DD')}）`);
  assert.equal(slashPreset.label, `YYYY/MM/DD（${formatDateTime(today, 'YYYY/MM/DD')}）`);
  assert.equal(dotPreset.label, `YYYY.MM.DD（${formatDateTime(today, 'YYYY.MM.DD')}）`);
  assert.equal(shortSlashPreset.label, `YY/MM/DD（${formatDateTime(today, 'YY/MM/DD')}）`);
  assert.equal(weekdayPreset.label, `YYYY-MM-DD ddd（${formatDateTime(today, 'ddd')}）`);
  assert.equal(structuredClone(isoPreset).label, isoPreset.label);
});

test('日期/时间加减正确处理月末夹紧、闰年、跨年、周与时分进位', () => {
  // Month-end clamping in leap vs non-leap years
  assert.equal(formatDateTime(applyDateOffset(new Date(2024, 0, 31), { months: 1 }), 'YYYY-MM-DD'), '2024-02-29');
  assert.equal(formatDateTime(applyDateOffset(new Date(2025, 0, 31), { months: 1 }), 'YYYY-MM-DD'), '2025-02-28');
  assert.equal(formatDateTime(applyDateOffset(new Date(2026, 2, 31), { months: -1 }), 'YYYY-MM-DD'), '2026-02-28');

  // Leap-day + 1 year vs + 4 years
  assert.equal(formatDateTime(applyDateOffset(new Date(2024, 1, 29), { years: 1 }), 'YYYY-MM-DD'), '2025-02-28');
  assert.equal(formatDateTime(applyDateOffset(new Date(2024, 1, 29), { years: 4 }), 'YYYY-MM-DD'), '2028-02-29');

  // Cross-year forward & backward + weeks + hours/minutes
  assert.equal(formatDateTime(applyDateOffset(new Date(2026, 11, 28, 23, 30), { days: 5, hours: 2, minutes: 45 }), 'YYYY-MM-DD HH:mm'), '2027-01-03 02:15');
  assert.equal(formatDateTime(applyDateOffset(new Date(2026, 0, 3), { weeks: -1 }), 'YYYY-MM-DD'), '2025-12-27');
});

test('日期/时间更新方式（打开/保存/打印/固定）与按数据库字段加减及非法值校验', () => {
  const doc = newDocument();
  const dtOpen = createObject('datetime', doc, { dt_update_mode: 'at_open', dt_fixed_value: '2020-01-01T00:00:00', dt_format: 'YYYY-MM-DD' });
  const dtSave = createObject('datetime', doc, { dt_update_mode: 'at_save', dt_fixed_value: '2020-01-01T00:00:00', dt_format: 'YYYY-MM-DD' });
  const dtManual = createObject('datetime', doc, { dt_update_mode: 'manual', dt_fixed_value: '2025-05-01T08:00:00', dt_format: 'YYYY-MM-DD' });
  const dtPrint = createObject('datetime', doc, { dt_update_mode: 'at_print', dt_format: 'YYYY-MM-DD', dt_offset_field: '保质期天数', dt_offset_field_unit: 'days', dt_offset_field_sign: 1 });
  doc.objects.push(dtOpen, dtSave, dtManual, dtPrint);

  const openClock = new Date(2026, 4, 10, 9, 0, 0);
  assert.equal(refreshDocumentDateTimes(doc, 'at_open', openClock), 1);
  assert.equal(dtOpen.dt_fixed_value, toLocalIsoString(openClock));
  assert.equal(dtSave.dt_fixed_value, '2020-01-01T00:00:00');
  assert.equal(dtManual.dt_fixed_value, '2025-05-01T08:00:00');

  const saveClock = new Date(2026, 4, 12, 14, 30, 0);
  assert.equal(refreshDocumentDateTimes(doc, 'at_save', saveClock), 1);
  assert.equal(dtSave.dt_fixed_value, toLocalIsoString(saveClock));

  // Database field offset (valid)
  const printClock = new Date(2026, 10, 29, 10, 0, 0);
  assert.equal(resolveDateTimeText(dtPrint, { now: printClock, row: { 保质期天数: '30' }, strict: true }).text, '2026-12-29');

  // Subtraction via sign=-1
  const dtSub = { ...dtPrint, dt_offset_field_sign: -1 };
  assert.equal(resolveDateTimeText(dtSub, { now: printClock, row: { 保质期天数: '10' }, strict: true }).text, '2026-11-19');

  // Invalid / missing field values: warning in draft mode, error in strict mode
  for (const badRow of [{}, { 保质期天数: '' }, { 保质期天数: 'abc' }, { 保质期天数: '1.5' }, { 保质期天数: '999999' }]) {
    const draftRes = resolveDateTimeText(dtPrint, { now: printClock, row: badRow, strict: false });
    assert.ok(draftRes.warning.includes('偏移字段'));
    assert.throws(() => resolveDateTimeText(dtPrint, { now: printClock, row: badRow, strict: true }), /偏移字段/);
  }
});

test('同一打印任务所有页共用同一时间基准，且与数据合并、连号、按列份数协同工作', () => {
  const doc = newDocument();
  doc.objects.push(
    createObject('text', doc, { text: '{{品名}} #{{打印序号}}' }),
    createObject('datetime', doc, { dt_update_mode: 'at_print', dt_format: 'YYYY-MM-DD HH:mm:ss', dt_offset_field: '效期月', dt_offset_field_unit: 'months' }),
  );
  const rows = [
    { sourceIndex: 0, marked: true, row: { 品名: '试剂A', 效期月: '6', 份数: '2' } },
    { sourceIndex: 1, marked: true, row: { 品名: '试剂B', 效期月: '12', 份数: '1' } },
  ];
  const dataView = { allRows: rows, visibleRows: rows, markedCount: 2, markedVisibleCount: 2 };
  const sequence = { enabled: true, field: '打印序号', mode: 'numeric', start: 1, step: 1, digits: 3, repeat: 1 };
  const plan = buildPrintPlan({
    hasDataset: true, dataView, sequence,
    options: { range_mode: 'all', copies_column: '份数', serial_count: 1 },
  });
  const fixedJobClock = new Date(2026, 0, 31, 8, 15, 42);
  const pages = resolvePlanTexts(doc, plan, sequence, { now: fixedJobClock });
  assert.equal(pages.length, 3);
  assert.equal(pages[0].objects[0].text, '试剂A #001');
  assert.equal(pages[0].objects[1].text, '2026-07-31 08:15:42');
  assert.equal(pages[1].objects[1].text, '2026-07-31 08:15:42'); // copy 2 identical timestamp
  assert.equal(pages[2].objects[0].text, '试剂B #002');
  assert.equal(pages[2].objects[1].text, '2027-01-31 08:15:42'); // exact same second 08:15:42
});

test('线型、端点箭头、正多边形/星形、圆弧与 1-bit 填充图案几何计算正确', () => {
  // Line dash styles
  assert.deepEqual(lineDashSegments('solid', 2), { segments: [], isDouble: false });
  assert.equal(lineDashSegments('dash', 2).segments.length, 2);
  assert.equal(lineDashSegments('dot', 2).segments.length, 2);
  assert.equal(lineDashSegments('dash_dot', 2).segments.length, 4);
  assert.equal(lineDashSegments('dash_dot_dot', 2).segments.length, 6);
  assert.equal(lineDashSegments('double', 2).isDouble, true);

  // Endpoint geometry (arrow angle 1–80° and length)
  const narrow = endpointGeometry('arrow_filled', 100, 10, 1, 0, 20, 10);
  const wide = endpointGeometry('arrow_filled', 100, 10, 1, 0, 60, 10);
  assert.equal(narrow.points.length, 3);
  assert.ok(Math.abs(wide.points[1].y - 10) > Math.abs(narrow.points[1].y - 10), 'larger angle produces wider wings');
  assert.ok(narrow.trimPx > 0);
  assert.equal(endpointGeometry('arrow_open', 100, 10, 1, 0, 30, 10).trimPx, 0);
  assert.equal(endpointGeometry('circle', 100, 10, 1, 0, 30, 10).r, 5);
  assert.equal(endpointGeometry('diamond', 100, 10, 1, 0, 30, 10).points.length, 4);
  assert.equal(endpointGeometry('square', 100, 10, 1, 0, 30, 10).points.length, 4);

  // Regular polygon (triangle, hexagon, 60-gon) & star
  assert.equal(polygonVertices(50, 50, 40, 40, 3, false).length, 3);
  assert.equal(polygonVertices(50, 50, 40, 40, 60, false).length, 60);
  const star5 = polygonVertices(50, 50, 40, 40, 5, true, 40);
  assert.equal(star5.length, 10);
  const outerDist = Math.hypot(star5[0].x - 50, star5[0].y - 50);
  const innerDist = Math.hypot(star5[1].x - 50, star5[1].y - 50);
  assert.ok(Math.abs(innerDist / outerDist - 0.4) < 1e-6);

  // Arc / sector / chord geometry
  assert.equal(arcGeometry(40, 40, 2, 'pie', 0, 180).closed, true);
  assert.equal(arcGeometry(40, 40, 2, 'chord', 0, 180).closed, true);
  assert.equal(arcGeometry(40, 40, 2, 'open', 0, 180).closed, false);

  // 1-bit pattern tiles contain ONLY binary values (-1/0/1) and non-zero distinct densities
  for (const pat of ['horizontal', 'vertical', 'diag_right', 'diag_left', 'cross', 'diag_cross', 'dots_light', 'dots_dense']) {
    const tile = fillPatternTile(pat, 8, true);
    const fg = tile.pixels.filter((v) => v === 1).length;
    const bg = tile.pixels.filter((v) => v === 0).length;
    assert.equal(fg + bg, tile.size * tile.size, `${pat} tile must contain only pure fg/bg pixels`);
    assert.ok(fg > 0 && bg > 0, `${pat} tile must contain both black and white pixels`);
  }
  const lightFg = fillPatternTile('dots_light', 8, true).pixels.filter((v) => v === 1).length;
  const denseFg = fillPatternTile('dots_dense', 8, true).pixels.filter((v) => v === 1).length;
  assert.ok(denseFg > lightFg, 'dots_dense has higher black density than dots_light');

  // drawShape smoke test across all shape types on a mock context
  const ops = [];
  const mockCtx = {
    save() {}, restore() {}, setLineDash(d) { ops.push(['dash', d]); },
    beginPath() {}, closePath() {}, moveTo() {}, lineTo() {}, rect() {}, roundRect() {},
    ellipse() {}, arc() {}, fill() { ops.push(['fill']); }, stroke() { ops.push(['stroke']); },
  };
  for (const obj of [
    { type: 'line', stroke_mm: 0.4, line_style: 'dash', line_start_cap: 'circle', line_end_cap: 'arrow_filled', cap_angle: 30, cap_length_mm: 2 },
    { type: 'rect', stroke_mm: 0.3, radius_mm: 2, radius_y_mm: 1, fill_pattern: 'diag_right', line_style: 'double' },
    { type: 'polygon', stroke_mm: 0.3, sides: 5, star: true, star_ratio: 50, fill_pattern: 'dots_dense' },
    { type: 'arc', stroke_mm: 0.3, arc_kind: 'pie', start_angle: 0, end_angle: 270, fill: '#000000' },
  ]) {
    drawShape(mockCtx, obj, 100, 60, 10);
  }
  assert.ok(ops.some((o) => o[0] === 'stroke') && ops.some((o) => o[0] === 'fill'));
});

test('旧文档格式完全兼容，新字段非法值被前端校验拒绝', () => {
  const legacy = {
    schema_version: 1,
    width_mm: 60,
    height_mm: 24,
    dpi: 360,
    type_id: 'general',
    objects: [
      { id: 't1', type: 'text', x_mm: 2, y_mm: 2, width_mm: 30, height_mm: 8, rotation: 0, locked: false, hidden: false, text: '旧文本', font_family: 'Microsoft YaHei', font_size_mm: 4, bold: false, italic: false, underline: false, strike: false, shadow: true, align: 'left', vertical: false, color: '#000000' },
      { id: 'r1', type: 'rect', x_mm: 1, y_mm: 1, width_mm: 20, height_mm: 10, rotation: 0, locked: false, hidden: false, stroke: '#000', fill: 'none', stroke_mm: 0.25, radius_mm: 0 },
    ],
    image_settings: {},
  };
  assert.doesNotThrow(() => validateDocument(legacy));

  // Modern document with datetime, polygon, arc, text effects, drag_box, more fields
  const modern = newDocument();
  modern.objects.push(
    createObject('text', modern, { name: '标题', text_box_mode: 'fixed_frame_wrap', text_effect: 'surround', outline_width_mm: 0.5, double_strike: true, thousand_sep: true, edit_locked: true, drag_box: { max_font_size_mm: 8, max_text_width_mm: 50, max_char_spacing_mm: 2, variable_length: true } }),
    createObject('datetime', modern, { name: '有效期', dt_format: 'YYYY-MM-DD', dt_update_mode: 'at_print', dt_offset: { years: 0, months: 6, weeks: 0, days: 0, hours: 0, minutes: 0 }, dt_offset_field: '效期天', dt_offset_field_unit: 'days', dt_offset_field_sign: 1 }),
    createObject('polygon', modern, { sides: 6, star: true, star_ratio: 45, fill_pattern: 'diag_cross', line_style: 'dash' }),
    createObject('arc', modern, { arc_kind: 'pie', start_angle: 0, end_angle: 270, fill_pattern: 'dots_dense' }),
  );
  assert.doesNotThrow(() => validateDocument(modern));

  // Invalid new fields must fail
  for (const mutate of [
    (d) => { d.objects[0].text_box_mode = 'invalid_mode'; },
    (d) => { d.objects[0].text_effect = 'glow'; },
    (d) => { d.objects[0].outline_width_mm = 3.0; },
    (d) => { d.objects[0].drag_box = { max_font_size_mm: 500 }; },
    (d) => { d.objects[1].dt_update_mode = 'hourly'; },
    (d) => { d.objects[1].dt_fixed_value = '2025-02-29T00:00:00'; },
    (d) => { d.objects[1].dt_offset = { days: 1.5 }; },
    (d) => { d.objects[2].sides = 2; },
    (d) => { d.objects[2].fill_pattern = 'gradient'; },
    (d) => { d.objects[3].arc_kind = 'spiral'; },
  ]) {
    const bad = structuredClone(modern);
    mutate(bad);
    assert.throws(() => validateDocument(bad));
  }
});
