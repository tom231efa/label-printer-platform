import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_SCHEDULING_STRATEGY,
  canSubmitNative,
  extraCandidateIds,
  poolPeerReason,
  poolPreviewHtml,
  queueMoveBody,
  schedulingStrategy,
  schedulingStrategyLabel,
  verifyScheduling,
} from '../web/print-pool.js';
import { prepareNativeJob, createNativeSubmission } from '../web/editor-native-print.js';
import { setModels } from '../web/app-common.js';
import { defaultPrintSettings, documentContentHints, printSettingConflicts } from '../web/print-settings.js';

const target = (id) => ({ printer_id: id, target_fingerprint: id + '-connection', media_signature: 'same-medium' });
const candidate = (id, eligible) => ({ printer_id: id, name: id, eligible, reasons: eligible ? [] : ['缓存过期'], queue_pages: 1 });
const settings = { ...defaultPrintSettings(), mode: 'standard' };
const pages = ['AA=='];
function preview() {
  return {
    effective_settings: settings, source_pages: [{ width: 57, height: 150, png_base64: pages[0] }], output_order: [0],
    cut_after: [true], half_cut_after: [false], half_cut_requested: false, profile: {}, media_signature: 'same-medium', target_fingerprint: 'a'.repeat(64),
    dispatch_mode: 'pool', priority: 75,
    scheduling: { reason: '队列较短', selected_printer_id: 'peer', targets: [target('peer')], candidates: [candidate('primary', false), candidate('peer', true)] },
  };
}
const selection = { printer_id: 'primary', candidate_printer_ids: ['peer'], priority: 75 };
const prepare = (api) => prepareNativeJob({ api, ...selection, name: 'Simulation', pages_base64: pages, copies: 1, settings, idFactory: () => 'pool-fixture-001' });

test('打印池入队与丢响应重试冻结候选与优先级', async () => {
  const planned = await prepare(async (path, method, body) => {
    assert.equal(path, '/api/print/preview');
    assert.equal(Object.hasOwn(body, 'required_stock'), false);
    assert.deepEqual(body.candidate_printer_ids, ['peer']); return preview();
  });
  assert.equal(canSubmitNative(planned), true);
  assert.equal(Object.hasOwn(planned.request, 'required_stock'), false);
  assert.deepEqual(planned.request.candidate_targets, [target('peer')]);
  const attempts = [], sender = createNativeSubmission(async (path, method, body) => {
    attempts.push({ path, body }); if (attempts.length === 1) throw new Error('reply lost');
    return { job: { id: 'stable-job', printer_id: 'peer' }, created: false };
  });
  await assert.rejects(sender.send(planned.request), /reply lost/);
  planned.request.priority = 99; planned.request.candidate_targets.length = 0;
  await sender.send(planned.request); assert.deepEqual(attempts[1], attempts[0]);
  assert.equal(attempts[1].body.priority, 75);
});

test('无合格候选仍可阅读原因，不能回退成固定目标或提交空的池', async () => {
  const allRejected = preview();
  allRejected.scheduling.candidates.forEach((entry) => { entry.eligible = false; entry.reasons = ['缓存过期']; });
  allRejected.scheduling.targets = []; allRejected.scheduling.selected_printer_id = null;
  const planned = await prepare(async () => allRejected);
  assert.equal(canSubmitNative(planned), false); assert.match(poolPreviewHtml(planned), /缓存过期/);
  const sender = createNativeSubmission(() => assert.fail('空候选不能调用任务接口'));
  assert.throws(() => sender.send(planned.request), /候选设备设置不一致/);
  assert.equal(sender.hasPending(), false);
});

test('候选资格、优先级与冻结目标不一致时拒绝预览', async () => {
  for (const mutate of [
    (p) => { p.priority = 76; }, (p) => { p.scheduling.targets.push(target('unselected')); },
    (p) => { p.scheduling.targets[0].media_signature = 'another'; }, (p) => { p.scheduling.selected_printer_id = 'primary'; },
    (p) => { p.scheduling.candidates.pop(); }, (p) => { p.scheduling.targets = []; },
  ]) {
    const data = preview(); mutate(data); await assert.rejects(prepare(async () => data));
  }
  const fixed = { ...preview(), dispatch_mode: 'fixed', scheduling: { candidates: [candidate('peer', false)], reason: '固定', selected_printer_id: 'peer', targets: [] } };
  assert.throws(() => verifyScheduling(fixed), /目标设备与请求不符/);
  assert.equal(extraCandidateIds('p', Array(15).fill('a')).length, 1);
  assert.throws(() => extraCandidateIds('p', Array.from({length:16}, (_, i) => String(i))), /16/);
});

test('同级调序以完整相邻窗口换位，跨页也保留队列版本', () => {
  const items = Array.from({ length: 47 }, (_, index) => ({ id: String(index), priority: index < 43 ? 75 : 10, status: 'queued' }));
  const secondPageWindow = items.slice(19, 42);
  assert.deepEqual(queueMoveBody(items[20], secondPageWindow, 7, 'up'), { priority: 75, before_job_id:'19', expected_revision:7 });
  assert.deepEqual(queueMoveBody(items[39], secondPageWindow, 7, 'down'), { priority: 75, before_job_id:'41', expected_revision:7 });
  assert.equal(queueMoveBody(items[41], items, 8, 'down').before_job_id, null);
  assert.throws(() => queueMoveBody(items[42], items, 8, 'down'), /同优先级/);
  assert.throws(() => queueMoveBody({ ...items[42], status:'sending' }, items, 8, 'up'), /排队中/);
});

test('换上缎带与旧的速度、耗材及切刀设置冲突时立即显示原因', () => {
  const cap = { adapter:'brother_raster', loaded_media:{ media_type:21 }, default_settings:{ mode:'standard' } };
  const old = { ...settings, mode:'fast', cut_mode:'each_label', half_cut:true, expected_media_type:1 };
  assert.match(printSettingConflicts(old,cap).join(' '), /所选耗材与装载不符/);
  assert.match(printSettingConflicts({ ...old,expected_media_type:21 },cap).join(' '), /标准模式且不切割/);
  const epson = { adapter:'epson_labelworks', loaded_media:{media_type:146} };
  assert.match(printSettingConflicts({ ...old,expected_media_type:146,cut_mode:'every_n' },epson).join(' '), /缎带或烫印带/);
});

test('内容计数仅采用可见图片、黑色实心图形与已验证一维码，表格条码对象只计一次', () => {
  const objects = [
    {type:'image'}, {type:'image',hidden:true}, {type:'rect', fill:'#000000'}, {type:'ellipse', fill:'white'},
    {type:'barcode', symbology:'QR_CODE'}, {type:'barcode', symbology:'DATA_MATRIX'}, {type:'barcode', symbology:'EAN_13', table_cell:'0:0'},
    {type:'barcode',symbology:'CODE_128',hidden:true},
  ];
  assert.deepEqual(documentContentHints({objects}), { bitmap_images:1, solid_fills:1, limited_barcodes:1 });
});

test('调度策略在宽松与严格模式下正确评估候选可用性与短原因', () => {
  setModels([
    { adapter: 'brother_raster', model: 'PT-P950NW', resolution_dpi: 360 },
    { adapter: 'brother_raster', model: 'PT-P900W', resolution_dpi: 360 },
    { adapter: 'brother_raster', model: 'PT-P750W', resolution_dpi: 180 },
    { adapter: 'epson_labelworks', model: 'LW-Z5000', resolution_dpi: 300 },
    { adapter: 'epson_labelworks', model: 'LW-1000P', resolution_dpi: 360 },
  ]);
  assert.equal(schedulingStrategy(), DEFAULT_SCHEDULING_STRATEGY);
  assert.equal(schedulingStrategy('width_and_color'), 'width_and_color');
  assert.throws(() => schedulingStrategy('bad'), /调度策略/);
  assert.equal(schedulingStrategyLabel('model_and_media'), '型号与标签带一致');
  assert.equal(schedulingStrategyLabel('width_and_color'), '宽度与颜色一致');

  const p950 = { id: 'p1', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 12, media_color: { tape: 'white', text: 'black' }, last_seen: 100 };
  const p900Same = { id: 'p2', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P900W', media_width_mm: 12, media_color: { tape: 'white', text: 'black' }, last_seen: 100 };
  const p900Yellow = { ...p900Same, id: 'p3', media_color: { tape: 'yellow', text: 'black' } };
  const p900Wide = { ...p900Same, id: 'p4', media_width_mm: 24 };
  const p900Unknown = { ...p900Same, id: 'p5', media_color: null };
  const p900Unprobed = { id: 'p6', enabled: true, status: 'unknown', adapter: 'brother_raster', model: 'PT-P900W', media_width_mm: 12, media_color: null, last_seen: null, capabilities: {} };
  const p750 = { id: 'p7', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P750W', media_width_mm: 12, media_color: { tape: 'white', text: 'black' }, last_seen: 100 };
  const epson300 = { id: 'p8', enabled: true, status: 'ready', adapter: 'epson_labelworks', model: 'LW-Z5000', media_width_mm: 12, media_color: { tape: 'white', text: 'black' }, last_seen: 100 };
  const epson360 = { id: 'p9', enabled: true, status: 'ready', adapter: 'epson_labelworks', model: 'LW-1000P', media_width_mm: 12, media_color: { tape: 'white', text: 'black' }, last_seen: 100 };

  assert.equal(poolPeerReason(p950, p900Same, 'model_and_media'), '型号不同');
  assert.equal(poolPeerReason(p950, p900Same, 'width_and_color'), '');
  assert.equal(poolPeerReason(p950, p900Yellow, 'width_and_color'), '颜色不同');
  assert.equal(poolPeerReason(p950, p900Wide, 'width_and_color'), '标签带宽不同');
  assert.equal(poolPeerReason(p950, p900Unknown, 'width_and_color'), '颜色未知');
  assert.equal(poolPeerReason(p950, p900Unprobed, 'width_and_color'), '请先同步');
  assert.equal(poolPeerReason(p950, p750, 'width_and_color'), '');
  assert.equal(poolPeerReason(p950, epson300, 'width_and_color'), '');
  assert.equal(poolPeerReason(p950, epson360, 'width_and_color'), '');
  assert.equal(poolPeerReason(p950, p750, 'width_and_color', { allowRerender: false }), '分辨率不同');
  assert.equal(poolPeerReason(p950, epson300, 'width_and_color', { allowRerender: false }), '分辨率不同');
  assert.equal(poolPeerReason(p950, epson360, 'width_and_color', { allowRerender: false }), '设备参数不兼容');
  assert.equal(poolPeerReason({ ...p950, media_color: null }, p900Same, 'width_and_color'), '基准颜色未知');
  assert.equal(poolPeerReason(p950, { ...p900Same, enabled: false }, 'width_and_color'), '已停用或删除');
  assert.equal(poolPeerReason(p950, { ...p950, id: 'p-off', status: 'offline' }, 'model_and_media'), '离线');
  assert.equal(poolPeerReason(p950, { ...p950, id: 'p-cover', status: 'stopped', capabilities: { device_state: { blocking: true, label: '舱盖未关' } } }, 'model_and_media'), '舱盖未关');
  assert.equal(poolPeerReason(p950, { ...p950, id: 'p-unsettled', unsettled_jobs: 1 }, 'model_and_media'), '存在未决任务');
  assert.equal(poolPeerReason(p950, { ...p950, id: 'p-stale', last_seen: 100 }, 'model_and_media', { now: 400 }), '状态已过期');
  assert.equal(poolPeerReason({ ...p950, media_signature: 'sig-a' }, { ...p950, id: 'p-sig-b', media_signature: 'sig-b' }, 'model_and_media'), '耗材与基准不同');
  assert.equal(poolPeerReason(p950, { ...p950, id: 'p-srv', pool_ready: false, pool_reason: '存在未决任务' }, 'model_and_media'), '存在未决任务');
});

test('宽松调度允许候选拥有各自耗材签名并冻结所选策略，策略不符时拒绝预览', async () => {
  const loosePreview = {
    ...preview(),
    scheduling_strategy: 'width_and_color',
    scheduling: {
      strategy: 'width_and_color',
      reason: '队列较短',
      selected_printer_id: 'peer',
      targets: [{ printer_id: 'peer', target_fingerprint: 'peer-connection', media_signature: 'peer-different-signature' }],
      candidates: [candidate('primary', false), candidate('peer', true)],
    },
  };
  const planned = await prepareNativeJob({
    api: async (path, method, body) => {
      assert.equal(path, '/api/print/preview');
      assert.equal(body.scheduling_strategy, 'width_and_color');
      return loosePreview;
    },
    ...selection,
    scheduling_strategy: 'width_and_color',
    name: 'Loose Pool',
    pages_base64: pages,
    copies: 1,
    settings,
    idFactory: () => 'loose-pool-fixture',
  });
  assert.equal(canSubmitNative(planned), true);
  assert.equal(planned.request.scheduling_strategy, 'width_and_color');
  assert.equal(planned.request.candidate_targets[0].media_signature, 'peer-different-signature');
  const html = poolPreviewHtml(planned);
  assert.match(html, /宽度与颜色一致/);
  assert.match(html, /已选中/);
  assert.match(html, /pool-candidate-state unavailable/);

  // Same distinct peer media_signature must be rejected under strict strategy.
  const strictMismatch = { ...loosePreview, scheduling_strategy: 'model_and_media', scheduling: { ...loosePreview.scheduling, strategy: 'model_and_media' } };
  assert.throws(() => verifyScheduling(strictMismatch, { ...selection, scheduling_strategy: 'model_and_media' }), /耗材不符/);
  // Server returning a different strategy than requested must be rejected.
  assert.throws(() => verifyScheduling(loosePreview, { ...selection, scheduling_strategy: 'model_and_media' }), /调度策略与请求不符/);
});
