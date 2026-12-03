import test from 'node:test';
import assert from 'node:assert/strict';
import { setModels } from '../web/app-common.js';
import { newDocument } from '../web/editor-model.js';
import { defaultMarginsForDevice, splitMargins } from '../web/editor-page.js';
import { formatActualMarginSummary } from '../web/editor-margins.js';
import { mountPrintPool, poolPeerReason } from '../web/print-pool.js';
import { mountPrintSettings } from '../web/print-settings.js';
import { mountDesignMatch } from '../web/design-match.js';
import {
  applyPristinePaperState,
  editorTargetMediaSummary,
  formatMarginMmDisplay,
  preferredPrinter,
  previewTargetLabel,
  printerMediaSizeText,
  printerOptionLabel,
  printerOverviewMeta,
  printerPoolAvailabilityReason,
  printerStatusReason,
  quickContinuousLengthRestore,
  quickPrinterHint,
  sortPrintersForSelect,
  syncedDeviceMarginMm,
} from '../web/printer-linkage.js';
import { effectiveSupplyProfile } from '../web/supply-select.js';

function makeDomNode(tag = 'div') {
  const listeners = new Map();
  const children = [];
  const classes = new Set();
  const node = {
    tagName: tag.toUpperCase(),
    id: '',
    hidden: false,
    open: false,
    disabled: false,
    checked: false,
    value: '',
    type: '',
    dataset: {},
    textContent: '',
    innerHTML: '',
    children,
    classList: {
      add: (c) => classes.add(c),
      remove: (c) => classes.delete(c),
      contains: (c) => classes.has(c),
      toggle: (c, force) => (force === undefined ? (classes.has(c) ? classes.delete(c) : classes.add(c)) : (force ? classes.add(c) : classes.delete(c))),
    },
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
    dispatchEvent(event) {
      event.target ||= node;
      for (const fn of listeners.get(event.type) || []) fn(event);
    },
    replaceChildren(...items) {
      children.length = 0;
      children.push(...items);
      node.innerHTML = '';
    },
    closest(selector) {
      if (selector === '[data-print-setting]' && node.dataset.printSetting) return node;
      if (selector === '[data-cut-ui="end_cut"]' && node.dataset.cutUi === 'end_cut') return node;
      if (selector === '[data-tdrj-media-file]' && node.dataset.tdrjMediaFile != null) return node;
      if (selector === '[data-pool-candidate]' && node.dataset.poolCandidate) return node;
      return null;
    },
    matches(selector) {
      if (selector === '[data-pool-strategy]') return node.dataset.poolStrategy != null;
      if (selector === '[data-pool-priority]') return node.dataset.poolPriority != null;
      return false;
    },
    querySelector: () => null,
    querySelectorAll: () => [],
    setAttribute() {},
    focus() {},
  };
  return node;
}

test('UX-02: 打印池可用性与后端状态门禁完全对齐，涵盖离线、开盖、未同步、过期、未决任务与耗材差异', () => {
  setModels([
    { adapter: 'brother_raster', model: 'PT-P950NW', resolution_dpi: 360, widths: [12, 24] },
    { adapter: 'epson_labelworks', model: 'LW-Z5000', resolution_dpi: 300, widths: [12, 18, 24] },
  ]);
  const ready = {
    id: 'p1', name: 'P950 主机', enabled: true, status: 'ready', adapter: 'brother_raster',
    model: 'PT-P950NW', media_width_mm: 24, last_seen: 1000,
    media_signature: 'sig-white-24', media_color: { tape: 'white', text: 'black' },
  };
  assert.equal(printerStatusReason(ready), '');
  assert.equal(printerPoolAvailabilityReason(ready, { now: 1020 }), '');
  assert.equal(printerPoolAvailabilityReason({ ...ready, status: 'offline' }), '离线');
  assert.equal(printerPoolAvailabilityReason({ ...ready, status: 'stopped', capabilities: { device_state: { blocking: true, label: '舱盖未关' } } }), '舱盖未关');
  assert.equal(printerPoolAvailabilityReason({ ...ready, status: 'ready', capabilities: { device_state: { blocking: true, label: '缺带' } } }), '缺带');
  assert.equal(printerPoolAvailabilityReason({ ...ready, status: 'unknown', last_seen: null }), '请先同步');
  assert.equal(printerPoolAvailabilityReason({ ...ready, last_error: 'timeout' }), '同步失败');
  assert.equal(printerPoolAvailabilityReason({ ...ready, unsettled_jobs: 2 }), '存在未决任务');
  assert.equal(printerPoolAvailabilityReason({ ...ready, last_seen: 1000 }, { now: 1200 }), '状态已过期');
  assert.equal(printerPoolAvailabilityReason({ ...ready, media_signature: null }), '耗材未识别');
  // Trusts server-computed pool_ready/pool_reason when present.
  assert.equal(printerPoolAvailabilityReason({ ...ready, pool_ready: false, pool_reason: '颜色未知' }), '颜色未知');
  assert.equal(printerPoolAvailabilityReason({ ...ready, pool_ready: true, pool_reason: null }), '');

  // Strict model_and_media catches yellow-tape peer via signature/color, and allows peer when primary has unsettled job.
  const peerYellow = { ...ready, id: 'p2', media_signature: 'sig-yellow-24', media_color: { tape: 'yellow', text: 'black' } };
  assert.equal(poolPeerReason(ready, peerYellow, 'model_and_media'), '耗材与基准不同');
  const primaryUnsettled = { ...ready, unsettled_jobs: 1, pool_ready: false, pool_reason: '存在未决任务' };
  const peerOk = { ...ready, id: 'p3', pool_ready: true, pool_reason: null };
  assert.equal(poolPeerReason(primaryUnsettled, peerOk, 'model_and_media'), '');
  assert.equal(poolPeerReason({ ...ready, media_signature: null }, peerOk, 'model_and_media'), '基准耗材未识别');
});

test('UX-02 DOM: mountPrintPool 在基准异常时标注原因，并在候选离线时自动禁选与移出', () => {
  const container = makeDomNode('div');
  let printers = [
    {
      id: 'p1', name: 'P950-1', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P950NW',
      media_width_mm: 24, last_seen: 1000, media_signature: 'sig-1', pool_ready: false, pool_reason: '存在未决任务',
    },
    {
      id: 'p2', name: 'P950-2', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P950NW',
      media_width_mm: 24, last_seen: 1000, media_signature: 'sig-1', pool_ready: true, pool_reason: null,
    },
    {
      id: 'p3', name: 'P950-3', enabled: true, status: 'offline', adapter: 'brother_raster', model: 'PT-P950NW',
      media_width_mm: 24, last_seen: 1000, media_signature: 'sig-1', pool_ready: false, pool_reason: '离线',
    },
  ];
  const pool = mountPrintPool({
    container,
    getPrinters: () => printers,
    getTarget: () => printers[0],
  });
  pool.restore({ candidate_printer_ids: ['p2', 'p3'], priority: 50 });
  // Offline p3 is pruned from selection, healthy p2 remains selected, primary shows unsettled status.
  assert.deepEqual(pool.value().candidate_printer_ids, ['p2']);
  assert.match(container.innerHTML, /基准 · 存在未决任务/);
  assert.match(container.innerHTML, /P950-3[\s\S]*离线/);
  assert.match(container.innerHTML, /data-pool-candidate="p3"[^>]*disabled/);

  // When p2 goes offline on next refresh, it is also dropped and marked unavailable.
  printers = [
    printers[0],
    { ...printers[1], status: 'offline', pool_ready: false, pool_reason: '离线' },
    printers[2],
  ];
  pool.refresh();
  assert.deepEqual(pool.value().candidate_printer_ids, []);
  assert.match(container.innerHTML, /data-pool-candidate="p2"[^>]*disabled/);
});

test('UX-05: Brother QL 模切/无耗材与 TD-RJ/FBPL 尺寸在首页、编辑页和快速打印一致显示，不残留 62 mm', () => {
  const qlDieCut = {
    id: 'ql1', name: 'QL 模切机', enabled: true, status: 'ready', adapter: 'brother_ql', model: 'QL-820NWB',
    media_width_mm: 62, tape_width_mm: 62,
    supply: { kind: 'die_cut', kind_name: 'DK 模切标签 29×90 mm', media_code: '29x90', width_mm: 29, length_mm: 89.8 },
    capabilities: { loaded_media: { kind: 'die_cut', width_mm: 29, length_mm: 89.8, matched_code: '29x90', display_name: 'DK 模切标签 29×90 mm' } },
  };
  const qlRound = {
    id: 'ql-round', name: 'QL 圆形', enabled: true, status: 'ready', adapter: 'brother_ql', model: 'QL-820NWB',
    media_width_mm: 62, capabilities: { loaded_media: { kind: 'die_cut', shape: 'round', width_mm: 58, length_mm: 58, matched_code: '58dia', display_name: 'DK 圆形标签 58 mm' } },
  };
  const qlEmpty = {
    id: 'ql2', name: 'QL 未装卷', enabled: true, status: 'stopped', adapter: 'brother_ql', model: 'QL-820NWB',
    media_width_mm: 62, tape_width_mm: 62, supply: null,
    capabilities: { loaded_media: { kind: 'no_media', display_name: '未装耗材' } },
  };
  const tdDieCut = {
    id: 'td1', name: 'TD 桌机', enabled: true, status: 'ready', adapter: 'brother_tdrj', model: 'TD-4420DN',
    media_width_mm: null,
    capabilities: { loaded_media: { kind: 'die_cut', width_mm: 50, length_mm: 30, display_name: 'RD 模切 50×30 mm' } },
  };
  const fbpl = {
    id: 'fb1', name: 'TJ 工业机', enabled: true, status: 'ready', adapter: 'brother_fbpl', model: 'TJ-4420TN',
    media_width_mm: null, capabilities: {},
  };

  assert.equal(printerMediaSizeText(qlDieCut), '29×90 mm');
  assert.equal(printerMediaSizeText(qlRound), 'Ø58 mm');
  assert.equal(printerOverviewMeta(qlDieCut), 'QL-820NWB · 29×90 mm');
  assert.doesNotMatch(printerOverviewMeta(qlDieCut), /62/);
  assert.equal(printerOverviewMeta(qlEmpty), 'QL-820NWB · 未装耗材');
  assert.equal(printerOverviewMeta(tdDieCut), 'TD-4420DN · 50×30 mm');
  assert.equal(printerOverviewMeta(fbpl), 'TJ-4420TN · 自由尺寸');

  const qlProfile = { tape_width_mm: 29, min_length_dots: 991, max_length_dots: 991, feed_dpi: 300, head_dpi: 300, printable_height_points: 306 };
  const edNote = editorTargetMediaSummary({
    printer: qlDieCut, profile: qlProfile, displayLenMm: 83.9, printableHeightMm: 25.91, unit: 'mm',
  });
  assert.match(edNote, /模切 29×90 mm/);
  assert.doesNotMatch(edNote, /62/);
  assert.equal(editorTargetMediaSummary({ printer: qlDieCut }), 'QL-820NWB · 29×90 mm');

  // TD/RJ with inch unit never mixes inch value with hardcoded ' mm'.
  const tdProfile = { tape_width_mm: 50, label_length_mm: 30, feed_dpi: 203, head_dpi: 203, printable_height_points: 376 };
  const tdNoteIn = editorTargetMediaSummary({
    printer: tdDieCut, profile: tdProfile, displayLenMm: 30, printableHeightMm: 47, unit: 'in',
  });
  assert.match(tdNoteIn, /纸张 50×30 mm/);
  assert.match(tdNoteIn, /in/);
  const qlCapWithValues = { fields: { media_code: { values: [{ code: '29x90', kind: 'die_cut', width_mm: 29, length_mm: 89.8 }] } } };
  assert.equal(quickPrinterHint({ printer: qlDieCut, profile: qlProfile, capabilities: qlCapWithValues }), 'QL-820NWB · 模切 29×90 mm');
  assert.match(quickPrinterHint({ printer: qlEmpty }), /未装耗材/);
});

test('UX-06: 空白画布从定长/自由尺寸设备切回连续带恢复原连续长度，快速打印同步恢复整数长度', () => {
  const tracker = { fromFixed: false, savedFeedMm: null, savedLengthMode: null, savedOrientation: null };
  const doc = newDocument();
  assert.equal(doc.width_mm, 60);

  const qlCap = { native: true, adapter: 'brother_ql', fields: { margin_mm: { supported: false } } };
  const qlProf = {
    adapter: 'brother_ql', head_dpi: 300, feed_dpi: 300, printable_height_points: 306,
    min_length_dots: 991, max_length_dots: 991, margin_dots: 0, min_margin_dots: 0, max_margin_dots: 0,
    actual_margin_mm: 0, tape_width_mm: 29, cross_min_margin_mm: 1.5,
  };
  applyPristinePaperState(doc, { capabilities: qlCap, profile: qlProf, mediaWidthCode: 29, tracker });
  assert.equal(tracker.fromFixed, true);
  assert.ok(Math.abs(doc.width_mm - 991 * 25.4 / 300) < 0.05);

  // Switching to a second fixed-length device keeps the original saved 60 mm.
  const tdCap = { native: true, adapter: 'brother_tdrj', fields: { margin_mm: { supported: false } } };
  const tdProf = {
    adapter: 'brother_tdrj', head_dpi: 203, feed_dpi: 203, printable_height_points: 376,
    min_length_dots: 788, max_length_dots: 788, margin_dots: 0, min_margin_dots: 0, max_margin_dots: 0,
    actual_margin_mm: 0, tape_width_mm: 50, label_length_mm: 102, cross_min_margin_mm: 1.5,
  };
  applyPristinePaperState(doc, { capabilities: tdCap, profile: tdProf, mediaWidthCode: null, tracker });
  assert.equal(tracker.savedFeedMm, 60);

  // Switching back to a continuous Brother PT tape restores 60 mm!
  const ptCap = { native: true, adapter: 'brother_raster', fields: { margin_mm: { supported: true, adjustable: true, min: 14 * 25.4 / 360, max: 127 } } };
  const ptProf = {
    adapter: 'brother_raster', head_dpi: 360, feed_dpi: 360, printable_height_points: 256,
    min_length_dots: 57, max_length_dots: 14145, margin_dots: 14, min_margin_dots: 14, max_margin_dots: 1800,
    actual_margin_mm: 14 * 25.4 / 360, tape_width_mm: 24, cross_min_margin_mm: 2.97,
  };
  applyPristinePaperState(doc, { capabilities: ptCap, profile: ptProf, mediaWidthCode: 24, tracker });
  assert.equal(tracker.fromFixed, false);
  assert.equal(doc.width_mm, 60);

  // Upright FBPL -> continuous also restores 60 mm and landscape orientation.
  const fbCap = { native: true, adapter: 'brother_fbpl', fields: {} };
  const fbProf = { adapter: 'brother_fbpl', upright_bitmap: true, head_dpi: 203, feed_dpi: 203, dots_per_mm: 8, label_width_mm: 100, label_length_mm: 60, printable_height_points: 800, min_length_dots: 480, max_length_dots: 480 };
  applyPristinePaperState(doc, { capabilities: fbCap, profile: fbProf, mediaWidthCode: null, tracker });
  assert.equal(doc.width_mm, 100);
  assert.equal(doc.height_mm, 60);
  applyPristinePaperState(doc, { capabilities: ptCap, profile: ptProf, mediaWidthCode: 24, tracker });
  assert.equal(doc.width_mm, 60);

  // Quick Print continuous length restore avoids fractional 83.9 left under step="1".
  const qTracker = { fromFixed: false, savedLength: null };
  assert.equal(quickContinuousLengthRestore({ tracker: qTracker, currentValue: '55', fixedLength: true }), null);
  assert.equal(quickContinuousLengthRestore({ tracker: qTracker, currentValue: '83.9', fixedLength: true }), null);
  assert.equal(quickContinuousLengthRestore({ tracker: qTracker, currentValue: '83.9', fixedLength: false }), 55);
  assert.equal(quickContinuousLengthRestore({ tracker: qTracker, currentValue: '55', fixedLength: false }), null);
});

test('UX-07: 默认选机避开告警与未决任务设备，下拉排序就绪优先并附带宽与状态标签', () => {
  const tdWarn = {
    id: 'td-warn', name: 'TD-4420', enabled: true, status: 'ready', adapter: 'brother_tdrj', model: 'TD-4420DN',
    capabilities: { warnings: ['未读到传感器纸张'] },
  };
  const ptUnsettled = {
    id: 'pt-unsettled', name: 'P950 未决', enabled: true, status: 'ready', adapter: 'brother_raster', model: 'PT-P950NW',
    media_width_mm: 24, unsettled_jobs: 1, pool_ready: false, pool_reason: '存在未决任务',
  };
  const ptOffline = {
    id: 'pt-off', name: 'P950 离线', enabled: true, status: 'offline', adapter: 'brother_raster', model: 'PT-P950NW',
    media_width_mm: 24,
  };
  const ptCover = {
    id: 'pt-cover', name: 'P950 开盖', enabled: true, status: 'stopped', adapter: 'brother_raster', model: 'PT-P950NW',
    media_width_mm: 12, capabilities: { device_state: { blocking: true, label: '舱盖未关' } },
  };
  const epsonClean = {
    id: 'ep-ok', name: 'LW-Z5000', enabled: true, status: 'ready', adapter: 'epson_labelworks', model: 'LW-Z5000',
    media_width_mm: 18, last_seen: 1000, pool_ready: true,
  };
  const ippReady = {
    id: 'ipp-ok', name: '办公 IPP', enabled: true, status: 'ready', adapter: 'ipp', model: 'Laser',
  };

  assert.equal(preferredPrinter([ptOffline, tdWarn, ptUnsettled, epsonClean, ippReady]).id, 'ep-ok');
  assert.equal(preferredPrinter([ptOffline, ptCover, tdWarn]).id, 'td-warn');
  // Offline native still preferred over IPP when no other native is available (contract).
  assert.equal(preferredPrinter([ippReady, ptOffline]).id, 'pt-off');

  const sorted = sortPrintersForSelect([ptOffline, ptCover, ippReady, ptUnsettled, tdWarn, epsonClean]);
  assert.deepEqual(sorted.map((p) => p.id), ['ep-ok', 'pt-unsettled', 'td-warn', 'ipp-ok', 'pt-cover', 'pt-off']);

  assert.equal(printerOptionLabel(epsonClean), 'LW-Z5000 · 18 mm');
  assert.equal(printerOptionLabel(ptUnsettled), 'P950 未决 · 24 mm · 有未决任务');
  assert.equal(printerOptionLabel(ptOffline), 'P950 离线 · 24 mm · 离线');
  assert.equal(printerOptionLabel(ptCover), 'P950 开盖 · 12 mm · 舱盖未关');
  assert.equal(printerOptionLabel(tdWarn), 'TD-4420 · 有提示');
});

test('UX-11: 设备边距按两位小数无点阵抖动展示，实际边距带轴方向标注，change 事件可触发同步', async () => {
  const ptMin = 14 * 25.4 / 360; // 0.98777...
  const tdMin = 12 * 25.4 / 203; // 1.50147...
  const qlMin = 35 * 25.4 / 300; // 2.96333...
  assert.equal(formatMarginMmDisplay(ptMin, { min: ptMin, max: 127 }), '0.99');
  assert.equal(formatMarginMmDisplay(tdMin, { min: tdMin, max: 127 }), '1.51');
  assert.equal(formatMarginMmDisplay(qlMin, { min: qlMin, max: 127 }), '2.97');
  assert.equal(formatMarginMmDisplay(2, { min: ptMin, max: 127 }), '2');
  assert.equal(formatMarginMmDisplay(8, { min: ptMin, max: 127 }), '8');

  const ptCap = { native: true, adapter: 'brother_raster', fields: { margin_mm: { supported: true, adjustable: true, min: ptMin, max: 127 } } };
  const ptProf = {
    adapter: 'brother_raster', head_dpi: 360, feed_dpi: 360, printable_height_points: 256,
    min_length_dots: 57, max_length_dots: 14145, margin_dots: 14, min_margin_dots: 14, max_margin_dots: 1800,
    actual_margin_mm: ptMin, tape_width_mm: 24, cross_min_margin_mm: 0,
  };
  const doc = { ...newDocument(), width_mm: 60, height_mm: 256 * 25.4 / 360, dpi: 360 };
  doc.margins_mm = defaultMarginsForDevice(ptCap, ptProf, 'landscape');
  assert.equal(syncedDeviceMarginMm(splitMargins(doc, ptCap, ptProf), ptCap.fields.margin_mm), 1);
  doc.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  assert.equal(syncedDeviceMarginMm(splitMargins(doc, ptCap, ptProf), ptCap.fields.margin_mm), 2);
  doc.margins_mm = { top: 2, right: 8, bottom: 2, left: 8 };
  assert.equal(syncedDeviceMarginMm(splitMargins(doc, ptCap, ptProf), ptCap.fields.margin_mm), 8);
  const actualAsym = formatActualMarginSummary(splitMargins(doc, ptCap, ptProf), 'mm', { locked: false });
  assert.match(actualAsym, /^实际 上下 1\.98 \/ 左右 7\.97 mm$/);

  // DOM test: mountPrintSettings handles change-only edits on margin_mm without double-notifying after input.
  const prevDoc = globalThis.document;
  const prevWin = globalThis.window;
  const prevAdd = globalThis.addEventListener;
  globalThis.addEventListener = () => {};
  globalThis.window = { addEventListener() {}, removeEventListener() {} };
  globalThis.document = {
    activeElement: null,
    body: { append() {}, contains: () => false },
    addEventListener() {},
    removeEventListener() {},
    getElementById: () => null,
    createElement: (tag) => makeDomNode(tag),
  };
  try {
    const container = makeDomNode('div');
    const events = [];
    const cap = {
      native: true, adapter: 'brother_raster', model: 'PT-P950NW',
      default_settings: { mode: 'standard', cut_mode: 'each_label', margin_mm: ptMin, mirror: false, reverse_order: false, collate: false, half_cut: false, chain_print: false, special_tape_no_cut: false, cut_every_n: null, density: null, expected_media_type: 1 },
      modes: [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 256, min_length_dots: 57, max_length_dots: 14145, margin_dots: 14, min_margin_dots: 14, max_margin_dots: 1800, actual_margin_mm: ptMin, tape_width_mm: 24 }],
      fields: {
        mode: { supported: true, values: ['standard'] },
        cut_mode: { supported: true, values: ['each_label', 'none'] },
        margin_mm: { supported: true, adjustable: true, min: ptMin, max: 127 },
        expected_media_type: { supported: true, values: [{ value: 1, name: '覆膜' }] },
      },
      copies: { max: 100, max_output_pages: 1000 },
    };
    const ps = mountPrintSettings({
      container,
      api: async () => cap,
      onChange: (settings, meta) => events.push({ margin: settings.margin_mm, meta }),
    });
    await ps.setPrinter({ id: 'p1', adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 24, enabled: true });
    assert.match(container.innerHTML, /value="0\.99"/);
    events.length = 0;

    // Simulate a change-only edit (no preceding input event).
    const inputEl = makeDomNode('input');
    inputEl.type = 'number';
    inputEl.dataset.printSetting = 'margin_mm';
    inputEl.value = '5';
    container.dispatchEvent({ type: 'change', target: inputEl });
    assert.equal(events.length, 1);
    assert.equal(events[0].margin, 5);
    assert.deepEqual(events[0].meta, { source: 'user', key: 'margin_mm' });

    // A subsequent change with the same value does not double-notify.
    container.dispatchEvent({ type: 'change', target: inputEl });
    assert.equal(events.length, 1);
  } finally {
    globalThis.document = prevDoc;
    globalThis.window = prevWin;
    globalThis.addEventListener = prevAdd;
  }
});

test('UX-12 & UX-30: 匹配适用设备在展开时随切机/同步刷新，折叠时不发请求；打印池预览标题显示池台数', async () => {
  // UX-30
  assert.equal(previewTargetLabel({ name: 'P950 主机' }, { dispatch_mode: 'fixed' }), 'P950 主机');
  assert.equal(
    previewTargetLabel({ name: 'P950 主机' }, { dispatch_mode: 'pool', scheduling: { candidates: [{ printer_id: 'p1' }, { printer_id: 'p2' }] } }),
    '打印池（2 台）',
  );

  // UX-12 DOM test on mountDesignMatch
  const detailsEl = makeDomNode('details');
  const findBtn = makeDomNode('button');
  const rowsEl = makeDomNode('div');
  const msgEl = makeDomNode('p');
  const familyEl = makeDomNode('select'); familyEl.value = 'ordinary';
  const widthEl = makeDomNode('select'); widthEl.value = 'design'; widthEl.options = [];
  const modeEl = makeDomNode('select'); modeEl.value = '';
  const cutEl = makeDomNode('select'); cutEl.value = '';
  const halfEl = makeDomNode('input'); halfEl.checked = false;
  const map = {
    details: detailsEl,
    '[data-dm="find"]': findBtn,
    '[data-dm="rows"]': rowsEl,
    '[data-dm="message"]': msgEl,
    '[data-dm="family"]': familyEl,
    '[data-dm="width"]': widthEl,
    '[data-dm="mode"]': modeEl,
    '[data-dm="cut"]': cutEl,
    '[data-dm="half"]': halfEl,
  };
  const container = makeDomNode('section');
  container.querySelector = (sel) => map[sel] || null;
  container.querySelectorAll = () => [familyEl, widthEl, modeEl, cutEl, halfEl];

  let calls = 0;
  const doc = { ...newDocument(), width_mm: 60, height_mm: 18, media_width_mm: 24 };
  const matcher = mountDesignMatch({
    container,
    api: async () => {
      calls += 1;
      return { selected_printer_id: 'p1', candidates: [{ printer_id: 'p1', name: 'P950', model: 'PT-P950NW', eligible: true, queue_pages: 0, settings: { cut_mode: 'each_label' }, profile: { label: '标准', feed_dpi: 360, head_dpi: 360, adapter: 'brother_raster' } }] };
    },
    getDocument: () => doc,
    onSelect: async () => {},
    isLocked: () => false,
  });

  // Closed: refreshIfOpen does not call API.
  matcher.refreshIfOpen({ force: true });
  assert.equal(calls, 0);

  // Open: refreshIfOpen runs match once, skips duplicate with identical requirements, and re-runs on force or requirement change.
  detailsEl.open = true;
  matcher.refreshIfOpen();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(calls, 1);

  matcher.refreshIfOpen();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(calls, 1, 'same requirements without force does not re-query');

  matcher.refreshIfOpen({ force: true });
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(calls, 2, 'force refresh re-queries on target switch / sync');

  doc.media_width_mm = 12;
  matcher.refreshIfOpen();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(calls, 3, 'document requirement change triggers automatic refresh');

  matcher.reset();
  assert.equal(rowsEl.innerHTML, '');
  assert.equal(msgEl.textContent, '');
});

test('跟随装载宽度口径一致：登记 24 mm 但探测到 12 mm 时，概要、编辑状态与档案均采用探测 12 mm', () => {
  setModels([
    { adapter: 'brother_raster', model: 'PT-P950NW', resolution_dpi: 360, widths: [12, 24], widths_mm: [12, 24] },
    { adapter: 'epson_labelworks', model: 'LW-Z5000', resolution_dpi: 300, widths: [12, 24], widths_mm: [12, 24] },
  ]);
  const ptPrinter = {
    id: 'pt-24-loaded-12', name: 'PT-P950NW', enabled: true, status: 'ready',
    adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 24, tape_width_mm: 24,
    supply: { kind: 'tape', width_mm: 12 },
    capabilities: { media_width_code: 12, media_width_mm: 12, loaded_media: { width_mm: 12 } },
  };
  const ptProfile12 = {
    adapter: 'brother_raster', head_dpi: 360, feed_dpi: 360, printable_height_points: 150,
    min_length_dots: 57, max_length_dots: 14145, tape_width_mm: 12, cross_min_margin_mm: 0.71,
  };
  assert.equal(printerMediaSizeText(ptPrinter), '12 mm');
  const note = editorTargetMediaSummary({
    printer: ptPrinter, profile: ptProfile12, displayLenMm: 60, printableHeightMm: 10.58, unit: 'mm',
  });
  assert.match(note, /带宽 12 mm/);
  assert.doesNotMatch(note, /24 mm/);

  // Even if baseProfile is stale 24 mm, an isLoaded 12 mm supply item derives the 12 mm profile.
  const stale24 = {
    adapter: 'epson_labelworks', head_dpi: 300, feed_dpi: 300, printable_height_points: 240,
    min_length_dots: 1, max_length_dots: 11811, tape_width_mm: 24, cross_min_margin_mm: 1.84,
  };
  const loaded12Item = {
    isAuto: false, isLoaded: true, kind: 'tape', widthMm: 12,
    spec: { head_dpi: 300, feed_dpi: 300, printable_height_points: 108, min_length_dots: 1, max_length_dots: 11811 },
  };
  const eff = effectiveSupplyProfile(stale24, loaded12Item);
  assert.equal(eff.tape_width_mm, 12);
  assert.equal(eff.printable_height_points, 108);
});
