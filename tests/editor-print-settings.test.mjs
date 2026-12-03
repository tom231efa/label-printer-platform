import test from 'node:test';
import assert from 'node:assert/strict';
import { defaultPrintSettings, mountPrintSettings, normalizePrintSettings, printProfile, validatePrintSettings, recommendationDifferences, printSettingsSummary, createPrintConfiguration } from '../web/print-settings.js';
import { nativeRequest, verifyNativePreview, prepareNativeJob, nativeDisplayPage, pageCutStatus, resolveEffectiveHalfCut, createNativeSubmission } from '../web/editor-native-print.js';
import { rasterGeometry, renderDocument } from '../web/editor-canvas.js';
import { tileGeometry } from '../web/editor-layouts.js';

function capabilities() {
  return {
    adapter: 'brother_raster', model: 'PT-P950NW', native: true,
    default_settings: { ...defaultPrintSettings(), mode: 'standard' },
    modes: [
      { id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] },
      { id: 'high_resolution', label: '高分辨率', feed_dpi: 720, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] },
      { id: 'fast', label: '高速', feed_dpi: 180, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'high_resolution', 'fast'] },
      density: { supported: false, reason: '此配置不支持' },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      half_cut: { supported: true }, half_cut_continuous: { supported: false },
      chain_print: { supported: true }, special_tape_no_cut: { supported: true },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      margin_mm: { supported: true, min: 0, max: 127, step: 0.1, unit: 'mm' },
      expected_media_type: { supported: true, values: [{ value: null, label: '按设备回报' }, { value: 1, label: '普通覆膜' }, { value: 4, label: '布带', limitations: ['采用设备限制'] }] },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: true },
    copies: { min: 1, max: 1000, max_output_pages: 1000 }, warnings: [],
  };
}
function request(overrides = {}) {
  return { printer_id: 'printer-for-model-test', target_fingerprint: 'a'.repeat(64), name: '多页标签', pages_base64: ['AQ==', 'Ag=='], copies: 2, settings: { ...defaultPrintSettings(), mode: 'standard' }, idempotency_key: 'native-test-id-001', ...overrides };
}
function preview(overrides = {}) {
  return {
    effective_settings: { ...defaultPrintSettings(), mode: 'standard', mirror: true, collate: true },
    source_pages: [{ png_base64: 'Aw==', width: 720, height: 150 }, { png_base64: 'BA==', width: 360, height: 150 }],
    output_order: [0, 1, 0, 1], cut_after: [false, true, false, true], half_cut_after: [false, false, false, false], half_cut_requested: false,
    warnings: [], profile: capabilities().modes[0], media_signature: 'test-media-fingerprint', target_fingerprint: 'a'.repeat(64), priority: 50, dispatch_mode: 'fixed',
    scheduling: { reason: '固定目标', selected_printer_id: 'printer-for-model-test', candidates: [{ printer_id: 'printer-for-model-test', name: '测试设备', eligible: true, reasons: [] }], targets: [] },
    ...overrides,
  };
}

test('统一设置具有完整默认值，拒绝未知字段和含糊切刀间隔', () => {
  assert.deepEqual(normalizePrintSettings({}), defaultPrintSettings());
  assert.throws(() => normalizePrintSettings({ speed: 'slow' }), /不支持的打印设置/);
  assert.throws(() => normalizePrintSettings({ half_cut: 'true' }), /打印开关设置无效/);
  assert.throws(() => normalizePrintSettings({ density: 0.5 }), /整数/);
  assert.throws(() => normalizePrintSettings({ margin_mm: Infinity }), /数值无效/);
  assert.throws(() => normalizePrintSettings({ cut_mode: 'every_n' }), /间隔/);
  assert.throws(() => normalizePrintSettings({ cut_every_n: 3 }), /仅间隔切割/);
  assert.equal(normalizePrintSettings({ cut_mode: 'every_n', cut_every_n: 3 }).cut_every_n, 3);
});

test('设备默认模式解析为明确 DPI，缺失或无效 profile 不推测', () => {
  const cap = capabilities();
  assert.equal(printProfile(cap, {}).id, 'standard');
  assert.equal(printProfile(cap, { mode: 'high_resolution' }).feed_dpi, 720);
  assert.equal(printProfile(cap, { mode: 'fast' }).feed_dpi, 180);
  assert.throws(() => printProfile(cap, { mode: 'slow' }), /参数缺失/);
  cap.modes[0].head_dpi = null;
  assert.throws(() => printProfile(cap, {}), /参数缺失/);
  assert.throws(() => printProfile({ native: false }, {}), /尚未获取/);
});

test('换机后不支持的速度与标志保留为错误，不静默修改旧设置', () => {
  const cap = capabilities(), settings = { ...defaultPrintSettings(), mode: 'slow', half_cut_continuous: true }, original = structuredClone(settings);
  assert.throws(() => validatePrintSettings(settings, cap), /参数缺失/);
  assert.deepEqual(settings, original);
  assert.throws(() => validatePrintSettings({ half_cut_continuous: true }, cap), /连续半切不支持/);
  assert.throws(() => validatePrintSettings({ density: 1 }, cap), /打印浓度不支持/);
  assert.equal(validatePrintSettings({ density: null, margin_mm: null }, cap).density, null);
});

test('数值范围与步进来自能力，不替设备接受越界值', () => {
  const cap = capabilities();
  cap.fields.density = { supported: true, min: -3, max: 3, step: 1 };
  assert.equal(validatePrintSettings({ density: -3, margin_mm: 1.2 }, cap).density, -3);
  assert.throws(() => validatePrintSettings({ density: 4 }, cap), /超出范围/);
  assert.throws(() => validatePrintSettings({ margin_mm: 1.25 }, cap), /递增/);
  assert.throws(() => validatePrintSettings({ cut_mode: 'every_n', cut_every_n: 100 }, cap), /超出范围/);
  cap.fields.margin_mm = { supported: true, min: 14 * 25.4 / 360, max: 127, step: null, unit: 'mm' };
  assert.equal(validatePrintSettings({ margin_mm: 1 }, cap).margin_mm, 1);
});

test('耗材选择必须在能力列表中，选择不冒充硬件识别', () => {
  const cap = capabilities(), before = structuredClone(cap);
  assert.equal(validatePrintSettings({ expected_media_type: 4, cut_mode: 'none', special_tape_no_cut: true }, cap).expected_media_type, 4);
  assert.throws(() => validatePrintSettings({ expected_media_type: 4, mode: 'fast', cut_mode: 'each_label' }, cap), /布带和缎带/);
  assert.throws(() => validatePrintSettings({ expected_media_type: 21 }, cap), /不支持所选耗材/);
  assert.throws(() => normalizePrintSettings({ expected_media_type: 256 }), /耗材选择无效/);
  assert.deepEqual(cap, before);
  assert.match(printSettingsSummary({ expected_media_type: 4 }, cap), /布带/);
  const extended = capabilities();
  extended.fields.expected_media_type.values.push(
    { value: 20, label: 'Flexible ID 标签带' },
    { value: 17, label: '热缩管 2:1' },
    { value: 23, label: '热缩管 3:1' },
    { value: 19, label: 'FLe 模切旗帜' },
  );
  assert.equal(validatePrintSettings({ expected_media_type: 20, cut_mode: 'each_label' }, extended).expected_media_type, 20);
  assert.throws(() => validatePrintSettings({ expected_media_type: 20, half_cut: true }, extended), /柔性标识带/);
  assert.equal(validatePrintSettings({ expected_media_type: 17, cut_mode: 'none', special_tape_no_cut: true }, extended).expected_media_type, 17);
  assert.throws(() => validatePrintSettings({ expected_media_type: 17, mode: 'fast', cut_mode: 'each_label' }, extended), /热缩管/);
  assert.equal(validatePrintSettings({ expected_media_type: 23, cut_mode: 'none', special_tape_no_cut: true }, extended).expected_media_type, 23);
  assert.throws(() => validatePrintSettings({ expected_media_type: 23, mode: 'fast', cut_mode: 'each_label' }, extended), /热缩管 3:1/);
  // FLe 21 × 45 mm: auto-cut each label only, fixed 70-dot margin, no mirror/half-cut/chain/no-cut.
  const fleCap = capabilities();
  const fixedMargin = 70 * 25.4 / 360;
  fleCap.default_settings = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: fixedMargin, expected_media_type: 19 };
  fleCap.modes = [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 254, min_length_dots: 496, max_length_dots: 496, limitations: [] }];
  fleCap.fields.mode = { supported: true, values: ['standard'] };
  fleCap.fields.cut_mode = { supported: true, values: ['each_label'] };
  fleCap.fields.cut_every_n = { supported: false, min: 1, max: 99, step: 1, reason: 'FLe 模切旗帜仅支持每张自动剪切' };
  fleCap.fields.half_cut = { supported: false, reason: 'FLe 不支持半切' };
  fleCap.fields.chain_print = { supported: false, reason: 'FLe 不支持链式打印' };
  fleCap.fields.special_tape_no_cut = { supported: false, reason: 'FLe 不支持特殊禁切' };
  fleCap.fields.mirror = { supported: false, reason: 'FLe 不支持镜像打印' };
  fleCap.fields.margin_mm = { supported: false, fixed: fixedMargin, min: fixedMargin, max: fixedMargin, step: null, unit: 'mm', reason: 'FLe 模切旗帜边距固定为 70 点（约 4.94 mm），不可调整' };
  fleCap.fields.expected_media_type.values.push({ value: 19, label: 'FLe 模切旗帜' });
  assert.equal(validatePrintSettings({ expected_media_type: 19, mode: 'standard', cut_mode: 'each_label', margin_mm: fixedMargin }, fleCap).expected_media_type, 19);
  assert.equal(validatePrintSettings({ expected_media_type: 19, mode: 'standard', cut_mode: 'each_label', margin_mm: null }, fleCap).margin_mm, null);
  assert.throws(() => validatePrintSettings({ expected_media_type: 19, margin_mm: 1.0 }, fleCap), /70 点/);
  assert.throws(() => validatePrintSettings({ expected_media_type: 19, mirror: true }, fleCap), /FLe 模切旗帜/);
  assert.throws(() => validatePrintSettings({ expected_media_type: 19, cut_mode: 'none', special_tape_no_cut: true }, fleCap), /FLe 模切旗帜/);
  assert.match(printSettingsSummary({ margin_mm: fixedMargin }, fleCap), /设备边距/);

  // Epson: margin_mm unsupported without fixed -> only null passes, summary never mentions 设备边距.
  const epsonCap = {
    ...capabilities(),
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, margin_mm: null },
    modes: [{ id: 'fast', label: '高速', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811, limitations: [] }],
    fields: {
      ...capabilities().fields,
      mode: { supported: true, values: ['fast'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null, unit: 'mm', reason: '余白由画布留白实现，不增加标签长度' },
    },
  };
  assert.equal(validatePrintSettings({ mode: 'fast', margin_mm: null }, epsonCap).margin_mm, null);
  assert.throws(() => validatePrintSettings({ mode: 'fast', margin_mm: 5 }, epsonCap), /^Error: 余白不支持：.*画布留白/);
  assert.throws(() => validatePrintSettings({ mode: 'fast', margin_mm: 0 }, epsonCap), /^Error: 余白不支持：.*画布留白/);
  assert.doesNotMatch(printSettingsSummary({ mode: 'fast', margin_mm: null }, epsonCap), /设备边距/);
  assert.doesNotMatch(printSettingsSummary({ mode: 'fast', margin_mm: 0 }, epsonCap), /设备边距/);
});

test('只在偏离耗材建议时要求确认，确认不能绕过硬禁切范围', () => {
  const cap = capabilities();
  assert.equal(validatePrintSettings({ mode: 'fast' }, cap).acknowledge_media_recommendations, false);
  cap.default_settings.mirror = true;
  cap.recommendations.settings = { mirror: true };
  assert.deepEqual(recommendationDifferences({ ...defaultPrintSettings(), mirror: true }, cap), []);
  assert.throws(() => validatePrintSettings({ mirror: false }, cap), /与耗材要求不同/);
  assert.equal(validatePrintSettings({ mirror: false, acknowledge_media_recommendations: true }, cap).mirror, false);
  cap.fields.cut_mode.values = ['none'];
  assert.throws(() => validatePrintSettings({ cut_mode: 'each_label', mirror: true, acknowledge_media_recommendations: true }, cap), /切割方式/);
  assert.equal(validatePrintSettings({ cut_mode: 'none', mirror: true }, cap).cut_mode, 'none');
});

test('空浓度采用设备默认值比较建议，不误报覆盖', () => {
  const cap = capabilities(); cap.default_settings.density = 2; cap.recommendations.settings = { mode: 'standard', density: 2 };
  assert.deepEqual(recommendationDifferences(defaultPrintSettings(), cap), []);
});

test('原生请求只保存唯一源页面，份数与实际页数分别有界', () => {
  const body = request(), native = nativeRequest(body);
  assert.equal(native.pages_base64.length, 2); assert.equal(native.copies, 2);
  body.pages_base64[0] = 'BQ=='; assert.equal(native.pages_base64[0], 'AQ==');
  assert.equal(nativeRequest(request({ pages_base64: Array(100).fill('AQ=='), copies: 10 })).pages_base64.length, 100);
  assert.equal(nativeRequest(request({ pages_base64: ['AQ=='], copies: 1000 })).copies, 1000);
  for (const overrides of [{ pages_base64: [] }, { pages_base64: Array(101).fill('AQ==') }, { copies: 0 }, { copies: 1001 }, { pages_base64: Array(100).fill('AQ=='), copies: 11 }]) assert.throws(() => nativeRequest(request(overrides)));
});

test('原生请求严格验证 Base64、幂等编号以及源页面字节预算', () => {
  assert.throws(() => nativeRequest(request({ idempotency_key: 'uuid:0' })), /请求编号无效/);
  assert.throws(() => nativeRequest(request({ pages_base64: ['not base64'] })), /图像数据无效/);
  const page = Buffer.alloc(8 * 1024 * 1024).toString('base64');
  assert.equal(nativeRequest(request({ pages_base64: [page], copies: 1 })).pages_base64.length, 1);
  assert.throws(() => nativeRequest(request({ pages_base64: [page, page, page], copies: 1 })), /20 MB/);
  assert.throws(() => nativeRequest(request({ pages_base64: [Buffer.alloc(8 * 1024 * 1024 + 1).toString('base64')], copies: 1 })), /8 MB/);
});

test('原生预览只请求预览 API，最终图与提交的未镜像源字节严格分开', async () => {
  const calls = [], body = request({ settings: { ...defaultPrintSettings(), mode: 'default', mirror: true } });
  const ready = await prepareNativeJob({ ...body, api: async (path, method, payload) => { calls.push({ path, method, payload }); return preview(); }, idFactory: () => 'fixed-preview-key' });
  assert.equal(calls.length, 1); assert.equal(calls[0].path, '/api/print/preview'); assert.equal(calls[0].method, 'POST');
  assert.equal('name' in calls[0].payload, false); assert.equal('idempotency_key' in calls[0].payload, false);
  assert.deepEqual(ready.request.pages_base64, body.pages_base64);
  assert.notDeepEqual(ready.request.pages_base64, ready.preview.source_pages.map((page) => page.png_base64));
  assert.equal(ready.request.settings.mode, 'standard'); assert.equal(ready.request.settings.mirror, true);
  assert.equal(ready.request.media_signature, 'test-media-fingerprint');
  assert.equal(ready.request.idempotency_key, 'fixed-preview-key');
  assert.equal(verifyNativePreview(preview({ media_signature: null }), 2, 2).media_signature, null);
});

test('实际页预览按后端索引翻页，并映射为简洁裁切状态', () => {
  const data = preview({ half_cut_after: [null, null, null, null], half_cut_requested: true });
  const prepared = { preview: verifyNativePreview(data, 2, 2) };
  assert.equal(nativeDisplayPage(prepared, 2).png_base64, 'Aw==');
  assert.equal(nativeDisplayPage(prepared, 2).source_index, 0);
  assert.equal(nativeDisplayPage(prepared, 2).half_cut_after, null);
  assert.equal(pageCutStatus(nativeDisplayPage(prepared, 2)).label, '半切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: true }).label, '半切');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: false }).label, '全切');
  assert.equal(nativeDisplayPage(prepared, 3).cut_after, true);
  assert.throws(() => nativeDisplayPage(prepared, 4), /张号/);
});

test('预览响应缺页、份数不均、切刀数组不完整或未解析模式时停止确认', () => {
  for (const overrides of [
    { source_pages: [] }, { output_order: [0, 1] }, { output_order: [0, 0, 0, 1] }, { output_order: [0, 1, 0, 2] },
    { cut_after: [true] }, { half_cut_after: [false] }, { half_cut_after: [0, 0, 0, 0] },
    { effective_settings: defaultPrintSettings() }, { profile: null }, { media_signature: undefined },
    { source_pages: [{ png_base64: 'AQ==', width: 20001, height: 1 }, preview().source_pages[1]] },
  ]) assert.throws(() => verifyNativePreview(preview(overrides), 2, 2));
});

test('原生提交丢响应后保留完整原请求，改选设备和参数不会污染重试', async () => {
  const calls = [], source = request({ media_signature: 'observed-media-for-test' }); let first = true;
  const controller = createNativeSubmission(async (path, method, body) => { calls.push({ path, method, body }); if (first) { first = false; throw new Error('response lost'); } return { job: { id: 'existing-job' }, created: false }; });
  await assert.rejects(controller.send(source), /response lost/); assert.equal(controller.hasPending(), true);
  source.pages_base64[0] = 'BQ=='; source.settings.mode = 'fast'; source.printer_id = 'changed-target'; source.media_signature = 'new-media';
  const response = await controller.send(source);
  assert.equal(response.created, false); assert.equal(controller.hasPending(), false);
  assert.equal(calls[0].path, '/api/jobs/native'); assert.deepEqual(calls[1], calls[0]);
  assert.equal(calls[1].body.pages_base64[0], 'AQ=='); assert.equal(calls[1].body.settings.mode, 'standard');
  assert.equal(calls[1].body.media_signature, 'observed-media-for-test');
});

test('并发点击复用一个在途请求，等待期间不能清除未决正文', async () => {
  let resolve, count = 0; const controller = createNativeSubmission(() => { count++; return new Promise((done) => { resolve = done; }); });
  const one = controller.send(request()), two = controller.send(request({ idempotency_key: 'different-key' }));
  assert.equal(one, two); assert.throws(() => controller.discard(), /正在提交/);
  await Promise.resolve(); assert.equal(count, 1); resolve({ job: { id: 'one-job' }, created: true }); await one;
  assert.equal(controller.hasPending(), false);
});

test('无法确认的响应保留原请求，显式清除后才允许新幂等编号', async () => {
  let response = {}; const seen = [];
  const controller = createNativeSubmission(async (_path, _method, body) => { seen.push(body); return response; });
  await assert.rejects(controller.send(request()), /未收到任务确认/); assert.equal(controller.hasPending(), true);
  controller.discard(); response = { job: { id: 'new-job' }, created: true };
  await controller.send(request({ idempotency_key: 'explicit-new-request' }));
  assert.notEqual(seen[0].idempotency_key, seen[1].idempotency_key);
});

test('非方形 DPI 改变走纸像素而保持物理尺寸与文档分辨率', () => {
  const doc = { width_mm: 50.8, height_mm: 25.4, dpi: 360 }, original = structuredClone(doc);
  assert.deepEqual(rasterGeometry(doc, { feed_dpi: 720, head_dpi: 360 }), { width: 1440, height: 360, feed_dpi: 720, head_dpi: 360 });
  assert.equal(rasterGeometry(doc, { feed_dpi: 180, head_dpi: 360 }).width, 360);
  assert.deepEqual(doc, original);
  assert.throws(() => rasterGeometry(doc, { feed_dpi: 0, head_dpi: 360 }), /打印分辨率无效/);
  assert.throws(() => rasterGeometry({ width_mm: 1000, height_mm: 1000, dpi: 360 }, { feed_dpi: 720, head_dpi: 360 }), /标签尺寸过大/);
});

test('真实渲染路径按走纸 / 打印头比例缩放，关闭源镜像不会二次镜像', async () => {
  const previous = globalThis.document, calls = [], canvases = [];
  globalThis.document = { createElement(kind) {
    assert.equal(kind, 'canvas');
    const ctx = { save() {}, restore() {}, fillRect() {}, scale: (x, y) => calls.push(['scale', x, y]), translate: (x, y) => calls.push(['translate', x, y]), drawImage: () => calls.push(['drawImage']) };
    const canvas = { getContext: () => ctx, toDataURL: () => 'data:image/png;base64,AQ==' }; canvases.push(canvas); return canvas;
  } };
  try {
    const doc = { width_mm: 50.8, height_mm: 25.4, dpi: 360, objects: [], mirror_output: true };
    const source = await renderDocument(doc, { feed_dpi: 720, head_dpi: 360, mirror_output: false });
    assert.equal(source.width, 1440); assert.equal(source.height, 360); assert.equal(canvases.length, 1); assert.deepEqual(calls, [['scale', 2, 1]]);
    calls.length = 0; canvases.length = 0;
    await renderDocument(doc, { feed_dpi: 180, head_dpi: 360, mirror_output: false });
    assert.deepEqual(calls, [['scale', 0.5, 1]]); assert.equal(canvases[0].width, 360);
  } finally { if (previous === undefined) delete globalThis.document; else globalThis.document = previous; }
});

test('非方形分片使用不同轴 DPI，像素搭接与逐页毫米都正确', () => {
  const tiles = tileGeometry(1500, 360, 720, { width_mm: 25.4, height_mm: 25.4, overlap_mm: 2.54 }, 360);
  assert.equal(tiles.length, 3); assert.equal(tiles[0].width, 720); assert.equal(tiles[0].height, 360);
  assert.equal(tiles[1].x, 648); assert.equal(tiles[0].width_mm, 25.4); assert.equal(tiles[0].height_mm, 25.4);
  assert.equal(tiles.at(-1).x + tiles.at(-1).width >= 1500, true);
});

test('半切异常全切检测与连续半切是独立设置，按能力分别校验', () => {
  const cap = capabilities();
  assert.equal(defaultPrintSettings().half_cut_error_detection, false);
  assert.throws(() => validatePrintSettings({ half_cut_error_detection: true }, cap), /半切异常（全切检测）不支持/);
  cap.fields.half_cut_error_detection = { supported: true };
  const settings = validatePrintSettings({ half_cut_error_detection: true, half_cut_continuous: false }, cap);
  assert.equal(settings.half_cut_error_detection, true); assert.equal(settings.half_cut_continuous, false);
  assert.match(printSettingsSummary(settings, cap), /半切异常（全切检测）/);
  assert.throws(() => normalizePrintSettings({ half_cut_error_detection: 1 }), /打印开关设置无效/);
  assert.equal(verifyNativePreview(preview({ effective_settings: { ...preview().effective_settings, half_cut_error_detection: true } }), 2, 2).effective_settings.half_cut_error_detection, true);
});

test('智能感应裁切按能力与互斥条件校验并显示官方中文名', () => {
  const cap = capabilities();
  assert.equal(defaultPrintSettings().drop_stop, false);
  assert.throws(() => normalizePrintSettings({ drop_stop: 'yes' }), /打印开关设置无效/);
  assert.throws(() => validatePrintSettings({ drop_stop: true }, cap), /智能感应裁切不支持/);
  cap.adapter = 'epson_labelworks';
  cap.fields.drop_stop = { supported: true };
  const ok = validatePrintSettings({ cut_mode: 'each_label', half_cut: false, drop_stop: true }, cap);
  assert.equal(ok.drop_stop, true);
  assert.match(printSettingsSummary(ok, cap), /智能感应裁切/);
  assert.throws(() => validatePrintSettings({ cut_mode: 'after_job', drop_stop: true }, cap), /全切且不半切/);
  assert.throws(() => validatePrintSettings({ cut_mode: 'each_label', half_cut: true, drop_stop: true }, cap), /全切且不半切/);
});

function configurationHarness(api) {
  let printer = { id: 'target', model: 'PT-P950NW' }, settings = { ...defaultPrintSettings(), mode: 'standard', special_tape_no_cut: true, half_cut: true }, context = 'material-1';
  const applied = [];
  const controller = createPrintConfiguration({ api, getPrinter: () => printer, getSettings: () => settings, getContext: () => context, setSettings: (value) => { settings = value; applied.push(structuredClone(value)); } });
  return { controller, applied, getSettings: () => settings, setSettings: (value) => { settings = value; }, setPrinter: (value) => { printer = value; }, setContext: (value) => { context = value; } };
}
function configurationResponse(source = 'device', overrides = {}) {
  return { source, proposed_settings: { ...defaultPrintSettings(), mode: 'standard', special_tape_no_cut: true, cut_mode: 'none' }, changes: [{ field: 'cut_mode', from: 'each_label', to: 'none', reason: '特殊纸带使用禁切策略', evidence: 'test-rule-evidence' }], warnings: [], unresolved: [], apply_allowed: true, ...overrides };
}

test('自动配置只请求只读建议，互斥的当前意图完整提交且不自动应用', async () => {
  const calls = [], harness = configurationHarness(async (path, method, body) => { calls.push({ path, method, body }); return configurationResponse(); });
  const before = structuredClone(harness.getSettings());
  await harness.controller.generate();
  assert.equal(calls.length, 1); assert.equal(calls[0].path, '/api/printers/target/print-configuration'); assert.equal(calls[0].method, 'POST');
  assert.equal(calls[0].body.source, 'device'); assert.equal(calls[0].body.settings.special_tape_no_cut, true); assert.equal(calls[0].body.settings.half_cut, true);
  assert.deepEqual(harness.getSettings(), before); assert.equal(harness.applied.length, 0);
  assert.equal(harness.controller.status().proposal.changes[0].reason, '特殊纸带使用禁切策略');
});

test('显式应用自动配置产生一个可撤销快照，撤销恢复完整原值', async () => {
  const harness = configurationHarness(async () => configurationResponse()), before = structuredClone(harness.getSettings());
  await harness.controller.generate(); const after = harness.controller.apply();
  assert.equal(after.cut_mode, 'none'); assert.equal(after.half_cut, false); assert.equal(harness.controller.status().canUndo, true);
  after.cut_mode = 'every_n'; assert.equal(harness.getSettings().cut_mode, 'none');
  assert.deepEqual(harness.controller.undo(), before); assert.deepEqual(harness.getSettings(), before);
  assert.equal(harness.applied.length, 2); assert.equal(harness.controller.status().canUndo, false);
});

test('不可用的驱动来源展示原因，不假用其他来源也不允许应用', async () => {
  const harness = configurationHarness(async (_path, _method, body) => configurationResponse(body.source, { apply_allowed: false, proposed_settings: null, changes: [], unresolved: ['尚未核实此Windows驱动默认值'] }));
  harness.controller.setSource('driver_default'); await harness.controller.generate();
  assert.equal(harness.controller.status().source, 'driver_default'); assert.match(harness.controller.status().proposal.unresolved[0], /未核实/);
  assert.throws(() => harness.controller.apply(), /已过期/); assert.equal(harness.applied.length, 0);
  const rejected = configurationHarness(async () => { throw new Error('Windows驱动默认值不可用'); });
  rejected.controller.setSource('driver_default'); await rejected.controller.generate();
  assert.match(rejected.controller.status().error, /不可用/); assert.equal(rejected.applied.length, 0);
});

test('自动建议返回前目标、耗材或当前设置变更时丢弃旧结果', async () => {
  for (const mutate of [(h) => h.setPrinter({ id: 'another-target' }), (h) => h.setContext('changed-media'), (h) => h.setSettings({ ...h.getSettings(), mirror: true })]) {
    let resolve; const harness = configurationHarness(() => new Promise((done) => { resolve = done; }));
    const promise = harness.controller.generate(); mutate(harness); resolve(configurationResponse()); await promise;
    assert.equal(harness.controller.status().proposal, null); assert.match(harness.controller.status().message, /已变化/); assert.equal(harness.applied.length, 0);
  }
});

test('较晚完成的旧来源请求不能覆盖新来源建议', async () => {
  const pending = [], harness = configurationHarness((_path, _method, body) => new Promise((resolve) => pending.push({ body, resolve })));
  const first = harness.controller.generate(); harness.controller.setSource('current'); const second = harness.controller.generate();
  pending[1].resolve(configurationResponse('current')); await second;
  pending[0].resolve(configurationResponse('device')); await first;
  assert.equal(harness.controller.status().proposal.source, 'current'); assert.equal(harness.applied.length, 0);
});

test('应用后手动编辑或换带时不能用自动撤销覆盖新状态', async () => {
  for (const mutate of [(h) => h.setSettings({ ...h.getSettings(), mirror: true }), (h) => h.setContext('changed-media')]) {
    const harness = configurationHarness(async () => configurationResponse()); await harness.controller.generate(); harness.controller.apply(); mutate(harness);
    const before = structuredClone(harness.getSettings()); assert.equal(harness.controller.status().canUndo, false);
    assert.throws(() => harness.controller.undo(), /无法撤销/); assert.deepEqual(harness.getSettings(), before);
  }
});

test('候选设置或差异不完整时保留当前值，并拒绝把错误响应当成功', async () => {
  for (const overrides of [{ proposed_settings: { mode: 'standard' } }, { changes: [{ field: 'mode', to: 'standard', reason: '缺少原值' }] }, { source: 'unexpected' }]) {
    const harness = configurationHarness(async () => configurationResponse('device', overrides)); await harness.controller.generate();
    assert.equal(harness.controller.status().proposal, null); assert.ok(harness.controller.status().error); assert.equal(harness.applied.length, 0);
  }
});

test('Epson 模切标签对齐：规范化、能力校验、预览校验、摘要与原生控件渲染', async () => {
  // 1. normalizePrintSettings accepts integer -5..=5, strips empty, rejects invalid.
  const norm = normalizePrintSettings({ die_cut_width_offset: 3, die_cut_length_offset: -4 });
  assert.equal(norm.die_cut_width_offset, 3);
  assert.equal(norm.die_cut_length_offset, -4);
  const zeroNorm = normalizePrintSettings({ die_cut_width_offset: -0, die_cut_length_offset: null });
  assert.ok(Object.is(zeroNorm.die_cut_width_offset, 0));
  assert.equal(Object.hasOwn(zeroNorm, 'die_cut_length_offset'), false);
  for (const bad of [{ die_cut_width_offset: 6 }, { die_cut_length_offset: -6 }, { die_cut_width_offset: 1.5 }, { die_cut_length_offset: '2' }]) {
    assert.throws(() => normalizePrintSettings(bad), /模切对齐偏移须在 -5 到 5 之间/);
  }

  // 2. validatePrintSettings & printSettingsSummary with Epson die-cut vs continuous vs Brother.
  const epsonDieCutCap = {
    adapter: 'epson_labelworks', model: 'LW-Z5000', native: true,
    default_settings: { ...defaultPrintSettings(), mode: 'fast' },
    modes: [{ id: 'fast', label: '高速', feed_dpi: 300, head_dpi: 300, printable_height_points: 384, min_length_dots: 384, max_length_dots: 384, limitations: [] }],
    fields: {
      mode: { supported: true, values: ['fast'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'none'] },
      cut_every_n: { supported: false, min: 1, max: 1000, step: 1 },
      half_cut: { supported: false }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: false, min: 0, max: 0, step: null },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      expected_media_type: { supported: true, values: [{ value: null, label: '自动' }, { value: 151, label: '模切标签' }] },
      die_cut_width_offset: { supported: true, group: '模切标签对齐', label: '标签带宽度方向', min: -5, max: 5, step: 1, default: 0 },
      die_cut_length_offset: { supported: true, group: '模切标签对齐', label: '标签带长度方向', min: -5, max: 5, step: 1, default: 0 },
    },
    copies: { min: 1, max: 1000, max_output_pages: 1000 }, warnings: [],
  };
  const valid = validatePrintSettings({ mode: 'fast', die_cut_width_offset: 2, die_cut_length_offset: -3 }, epsonDieCutCap);
  assert.equal(valid.die_cut_width_offset, 2);
  assert.equal(valid.die_cut_length_offset, -3);
  assert.match(printSettingsSummary(valid, epsonDieCutCap), /模切对齐 \+2\/-3/);
  assert.doesNotMatch(printSettingsSummary({ mode: 'fast', die_cut_width_offset: 0, die_cut_length_offset: 0 }, epsonDieCutCap), /模切对齐/);

  const narrowDieCutCap = structuredClone(epsonDieCutCap);
  narrowDieCutCap.fields.die_cut_width_offset.min = -2;
  narrowDieCutCap.fields.die_cut_width_offset.max = 2;
  assert.throws(() => validatePrintSettings({ mode: 'fast', die_cut_width_offset: 4 }, narrowDieCutCap), /模切标签对齐超出范围/);

  const epsonContCap = structuredClone(epsonDieCutCap);
  delete epsonContCap.fields.die_cut_width_offset;
  delete epsonContCap.fields.die_cut_length_offset;
  assert.throws(() => validatePrintSettings({ mode: 'fast', die_cut_width_offset: 1 }, epsonContCap), /不支持模切标签对齐/);
  assert.doesNotThrow(() => validatePrintSettings({ mode: 'fast', die_cut_width_offset: 0 }, epsonContCap));
  assert.throws(() => validatePrintSettings({ mode: 'standard', die_cut_length_offset: -1 }, capabilities()), /不支持模切标签对齐/);

  // 3. nativeRequest & verifyNativePreview pass die-cut alignment natively without stripping.
  const req = nativeRequest(request({ settings: { ...defaultPrintSettings(), mode: 'fast', die_cut_width_offset: 2, die_cut_length_offset: -1 } }));
  assert.equal(req.settings.die_cut_width_offset, 2);
  assert.equal(req.settings.die_cut_length_offset, -1);
  const verified = verifyNativePreview(preview({ effective_settings: { ...defaultPrintSettings(), mode: 'fast', die_cut_width_offset: 2, die_cut_length_offset: -1 } }), 2, 2);
  assert.equal(verified.effective_settings.die_cut_width_offset, 2);
  assert.equal(verified.effective_settings.die_cut_length_offset, -1);

  // 4. mountPrintSettings (Quick Print) shows controls only when Epson die-cut capability supports them.
  const listeners = new Map();
  const container = {
    hidden: false,
    _html: '',
    set innerHTML(v) { this._html = v; },
    get innerHTML() { return this._html; },
    replaceChildren() { this._html = ''; },
    addEventListener(type, fn) { listeners.set(type, fn); },
    querySelector() { return null; },
    querySelectorAll() { return []; },
  };
  let activeCap = epsonDieCutCap;
  const panel = mountPrintSettings({ container, api: async () => activeCap, prefix: 'qp-test' });
  await panel.setPrinter({ id: 'ep-dc', adapter: 'epson_labelworks', model: 'LW-Z5000', endpoint: 'http://192.0.2.1', media_width_mm: 24, enabled: true });
  assert.match(container.innerHTML, /data-epson-die-cut-alignment/);
  assert.match(container.innerHTML, /data-print-setting="die_cut_width_offset"/);
  assert.match(container.innerHTML, /data-print-setting="die_cut_length_offset"/);
  assert.match(container.innerHTML, /模切标签对齐/);

  // Simulate user changing both controls -> value() includes them cleanly.
  const fakeInput = (key, value) => ({
    target: {
      closest(sel) { return sel === '[data-print-setting]' ? { dataset: { printSetting: key }, type: 'number', value: String(value) } : null; },
    },
  });
  listeners.get('input')(fakeInput('die_cut_width_offset', 2));
  listeners.get('input')(fakeInput('die_cut_length_offset', -3));
  const out = panel.value();
  assert.equal(out.die_cut_width_offset, 2);
  assert.equal(out.die_cut_length_offset, -3);

  // Switch to continuous tape (no die-cut alignment field) -> controls hidden and offsets stripped.
  activeCap = epsonContCap;
  await panel.setPrinter({ id: 'ep-cont', adapter: 'epson_labelworks', model: 'LW-Z5000', endpoint: 'http://192.0.2.2', media_width_mm: 24, enabled: true });
  assert.doesNotMatch(container.innerHTML, /data-epson-die-cut-alignment/);
  assert.doesNotMatch(container.innerHTML, /data-print-setting="die_cut_width_offset"/);
  const contOut = panel.value();
  assert.equal(contOut.die_cut_width_offset, undefined);
  assert.equal(contOut.die_cut_length_offset, undefined);
});

test('F9-2: resolveEffectiveHalfCut 与 pageCutStatus 对无半切机型返回 null 不误报半切', () => {
  // QL / TD-RJ / FBPL non-partial-cutter: half_cut_after === null means N/A, never "半切".
  assert.equal(resolveEffectiveHalfCut(null, { settings: { cut_mode: 'each_label' }, adapter: 'brother_ql' }), false);
  assert.equal(resolveEffectiveHalfCut(null, { settings: { cut_mode: 'each_label', half_cut: true }, adapter: 'brother_ql' }), false);
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: null }, { settings: { cut_mode: 'each_label' }, adapter: 'brother_ql' }).label, '全切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { cut_mode: 'none' }, adapter: 'brother_ql' }).label, '不切割');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: null }, { settings: { cut_mode: 'each_label' }, adapter: 'brother_tdrj' }).label, '全切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { post_print: 'tear_on' }, adapter: 'brother_fbpl' }).label, '不切割');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: true }, { settings: { post_print: 'partial_cutter' }, adapter: 'brother_fbpl' }).label, '半切');

  // PT: explicit true/false; null with half_cut false must not show half-cut.
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: true }, { settings: { half_cut: true }, adapter: 'brother_raster' }).label, '半切');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: false }, { settings: { half_cut: false }, adapter: 'brother_raster' }).label, '全切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { half_cut: false }, adapter: 'brother_raster' }).label, '不切割');

  // Epson: null means half-cut only when half_cut is requested AND supported by capabilities.
  const epsonHalfCap = { adapter: 'epson_labelworks', fields: { half_cut: { supported: true } } };
  const epsonNoHalfCap = { adapter: 'epson_labelworks', fields: { half_cut: { supported: false } } };
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { half_cut: true }, adapter: 'epson_labelworks', capabilities: epsonHalfCap }).label, '半切');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: null }, { settings: { half_cut: true }, adapter: 'epson_labelworks', capabilities: epsonHalfCap }).label, '全切 · 半切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: null }, { settings: { half_cut: false }, adapter: 'epson_labelworks', capabilities: epsonHalfCap }).label, '不切割');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: null }, { settings: { half_cut: true }, adapter: 'epson_labelworks', capabilities: epsonNoHalfCap }).label, '全切');

  // Quick Print end-to-end: nativeDisplayPage on QL preview with half_cut_after=[null] shows 全切/不切割, never 半切.
  const qlData = preview({
    half_cut_after: [null, null, null, null],
    half_cut_requested: false,
    profile: { ...capabilities().modes[0], adapter: 'brother_ql' },
  });
  const qlPrepared = { preview: verifyNativePreview(qlData, 2, 2), printer: { adapter: 'brother_ql' } };
  const qlPage0 = nativeDisplayPage(qlPrepared, 0);
  const qlPage1 = nativeDisplayPage(qlPrepared, 1);
  assert.equal(pageCutStatus(qlPage0, { settings: qlPage0.settings }).label, '不切割');
  assert.equal(pageCutStatus(qlPage1, { settings: qlPage1.settings }).label, '全切');
});
