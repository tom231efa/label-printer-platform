import test from 'node:test';
import assert from 'node:assert/strict';
import {
  nativeDisplayPage,
  pageCutStatus,
  prepareNativeJob,
  verifyNativePreview,
} from '../web/editor-native-print.js';
import { defaultPrintSettings } from '../web/print-settings.js';
import { PRIMARY_VARIANT_ID } from '../web/print-pool-variants.js';

function makeSixPageSplitPreview({
  primarySettings,
  topCutAfter,
  topHalfCutAfter,
  halfCutRequested = false,
  segments,
  split = true,
  splitActive = segments.length > 1,
  variants = null,
} = {}) {
  const sourcePages = Array.from({ length: 6 }, (_, i) => ({
    width: 57 + i,
    height: 150,
    png_base64: Buffer.from([i + 1]).toString('base64'),
  }));
  const targets = [
    { printer_id: 'p1', target_fingerprint: 'fp1', media_signature: 'sig1', ...(variants ? { variant_id: 'primary' } : {}) },
    { printer_id: 'p2', target_fingerprint: 'fp2', media_signature: variants ? 'sig2' : 'sig1', ...(variants ? { variant_id: 'v1' } : {}) },
  ];
  return {
    effective_settings: primarySettings,
    source_pages: sourcePages,
    output_order: [0, 1, 2, 3, 4, 5],
    cut_after: topCutAfter,
    half_cut_after: topHalfCutAfter,
    half_cut_requested: halfCutRequested,
    profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360, printable_height_points: 150 },
    media_signature: 'sig1',
    target_fingerprint: 'a'.repeat(64),
    dispatch_mode: 'pool',
    scheduling_strategy: variants ? 'width_and_color' : 'model_and_media',
    priority: 50,
    scheduling: {
      strategy: variants ? 'width_and_color' : 'model_and_media',
      reason: '可用 2 台',
      selected_printer_id: 'p1',
      targets,
      candidates: [
        { printer_id: 'p1', name: 'Brother A', eligible: true, reasons: [], queue_pages: 0, rank: 1, ...(variants ? { variant_id: 'primary' } : {}) },
        { printer_id: 'p2', name: variants ? 'Epson B' : 'Brother B', eligible: true, reasons: [], queue_pages: 0, rank: 2, ...(variants ? { variant_id: 'v1' } : {}) },
      ],
    },
    ...(variants ? { variants } : {}),
    split,
    split_plan: {
      total_pages: 6,
      split_active: splitActive,
      segments,
    },
  };
}

test('拆分启用时预览按分段切割数据展示，关闭拆分后回退到单机切割数据', async () => {
  const afterJob = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'after_job' };
  const previewResp = makeSixPageSplitPreview({
    primarySettings: afterJob,
    topCutAfter: [false, false, false, false, false, true],
    topHalfCutAfter: [false, false, false, false, false, false],
    segments: [
      {
        segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary',
        page_start: 1, page_end: 3, page_count: 3, queue_pages_before: 0, queue_pages_after: 3,
        cut_after: [false, false, true],
        half_cut_after: [false, false, false],
        effective_settings: afterJob,
      },
      {
        segment_index: 1, printer_id: 'p2', name: 'Brother B', variant_id: 'primary',
        page_start: 4, page_end: 6, page_count: 3, queue_pages_before: 0, queue_pages_after: 3,
        cut_after: [false, false, true],
        half_cut_after: [false, false, false],
        effective_settings: afterJob,
      },
    ],
  });

  const prepared = await prepareNativeJob({
    api: async () => previewResp,
    printer_id: 'p1',
    candidate_printer_ids: ['p2'],
    name: 'AfterJob Split',
    pages_base64: previewResp.source_pages.map((p) => p.png_base64),
    copies: 1,
    settings: afterJob,
    split: true,
    idFactory: () => 'split-after-job-01',
  });

  assert.equal(prepared.request.split, true);
  // Active split: page 3 (index 2) is end of segment 0 -> full cut; page 6 (index 5) -> full cut.
  const splitCuts = Array.from({ length: 6 }, (_, i) => nativeDisplayPage(prepared, i).cut_after);
  assert.deepEqual(splitCuts, [false, false, true, false, false, true]);
  assert.equal(pageCutStatus(nativeDisplayPage(prepared, 2), { settings: nativeDisplayPage(prepared, 2).settings, isLast: false }).label, '全切');

  // Toggle split OFF: falls back to single-printer top-level cut_after ([F, F, F, F, F, T]).
  delete prepared.request.split;
  const singleCuts = Array.from({ length: 6 }, (_, i) => nativeDisplayPage(prepared, i).cut_after);
  assert.deepEqual(singleCuts, [false, false, false, false, false, true]);
  assert.equal(pageCutStatus(nativeDisplayPage(prepared, 2), { settings: nativeDisplayPage(prepared, 2).settings, isLast: false }).label, '不切割');
});

test('拆分下结束后不切断仅保留在末段末页，非末段显示正常裁切', async () => {
  const halfChain = {
    ...defaultPrintSettings(),
    mode: 'standard',
    cut_mode: 'none',
    half_cut: true,
    chain_print: true,
  };
  const seg0Settings = {
    ...defaultPrintSettings(),
    mode: 'standard',
    cut_mode: 'after_job',
    half_cut: true,
    chain_print: false,
  };
  const previewResp = makeSixPageSplitPreview({
    primarySettings: halfChain,
    topCutAfter: [false, false, false, false, false, false],
    topHalfCutAfter: [true, true, true, true, true, false],
    halfCutRequested: true,
    segments: [
      {
        segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary',
        page_start: 1, page_end: 3, page_count: 3, queue_pages_before: 0, queue_pages_after: 3,
        cut_after: [false, false, true],
        half_cut_after: [true, true, true],
        effective_settings: seg0Settings,
      },
      {
        segment_index: 1, printer_id: 'p2', name: 'Brother B', variant_id: 'primary',
        page_start: 4, page_end: 6, page_count: 3, queue_pages_before: 0, queue_pages_after: 3,
        cut_after: [false, false, false],
        half_cut_after: [true, true, false],
        effective_settings: halfChain,
      },
    ],
  });

  const prepared = await prepareNativeJob({
    api: async () => previewResp,
    printer_id: 'p1',
    candidate_printer_ids: ['p2'],
    name: 'Half Chain Split',
    pages_base64: previewResp.source_pages.map((p) => p.png_base64),
    copies: 1,
    settings: halfChain,
    split: true,
    idFactory: () => 'split-half-chain-01',
  });

  const statuses = Array.from({ length: 6 }, (_, i) => {
    const page = nativeDisplayPage(prepared, i);
    return pageCutStatus(page, { settings: page.settings, isLast: i === 5 });
  });
  assert.deepEqual(
    statuses.map((s) => s.label),
    ['半切', '半切', '全切 · 半切', '半切', '半切', '不切割'],
  );
  assert.equal(statuses[5].tip, '结束后不切断');
  assert.equal(statuses[2].tip, '');
});

test('跨厂商拆分按页所属分段返回切割与半切动作，并保持变体图像切换', async () => {
  const bEvery2 = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'every_n', cut_every_n: 2 };
  const eAfterHalf = { ...defaultPrintSettings(), mode: 'fast', density: 0, cut_mode: 'after_job', half_cut: true, half_cut_continuous: true };
  const ePages = Array.from({ length: 6 }, (_, i) => ({
    width: 60 + i,
    height: 120,
    png_base64: Buffer.from([10 + i]).toString('base64'),
  }));
  const previewResp = makeSixPageSplitPreview({
    primarySettings: bEvery2,
    topCutAfter: [false, true, false, true, false, true],
    topHalfCutAfter: [false, false, false, false, false, false],
    variants: [
      { variant_id: PRIMARY_VARIANT_ID, model: 'PT-P950NW', eligible: true, use_primary_pages: true, profile: { feed_dpi: 360, head_dpi: 360 }, printer_ids: ['p1'] },
      {
        variant_id: 'v1', model: 'LW-Z5000', eligible: true, use_primary_pages: false,
        effective_settings: eAfterHalf,
        profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 120 },
        source_pages: ePages,
        output_order: [0, 1, 2, 3, 4, 5],
        cut_after: [false, false, false, false, false, true],
        half_cut_after: [null, null, null, null, null, null],
        printer_ids: ['p2'],
      },
    ],
    segments: [
      {
        segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary',
        page_start: 1, page_end: 4, page_count: 4, queue_pages_before: 0, queue_pages_after: 4,
        cut_after: [false, true, false, true],
        half_cut_after: [false, false, false, false],
        effective_settings: bEvery2,
      },
      {
        segment_index: 1, printer_id: 'p2', name: 'Epson B', variant_id: 'v1',
        page_start: 5, page_end: 6, page_count: 2, queue_pages_before: 0, queue_pages_after: 2,
        cut_after: [false, true],
        half_cut_after: [null, null],
        effective_settings: eAfterHalf,
      },
    ],
  });

  const prepared = await prepareNativeJob({
    api: async () => previewResp,
    printer_id: 'p1',
    candidate_printer_ids: ['p2'],
    name: 'Cross Split',
    pages_base64: previewResp.source_pages.map((p) => p.png_base64),
    copies: 1,
    settings: bEvery2,
    scheduling_strategy: 'width_and_color',
    split: true,
    variants: [{ variant_id: 'v1', representative_printer_id: 'p2', settings: eAfterHalf, pages_base64: ePages.map((p) => p.png_base64) }],
    idFactory: () => 'split-cross-cut-01',
  });

  // Page 1 (index 0) belongs to Brother segment 0: uses Brother's raster image (height 150).
  const page1PrimaryTab = nativeDisplayPage(prepared, 0, PRIMARY_VARIANT_ID);
  assert.equal(page1PrimaryTab.height, 150);
  assert.equal(page1PrimaryTab.profile.feed_dpi, 360);

  // Page 5 (index 4) belongs to Epson segment 1: even in the primary ("All") view, bitmap,
  // profile, and cut status must all come from Epson segment 1 (height 120, 300 dpi, half-cut).
  const page5PrimaryTab = nativeDisplayPage(prepared, 4, PRIMARY_VARIANT_ID);
  assert.equal(page5PrimaryTab.height, 120);
  assert.equal(page5PrimaryTab.profile.feed_dpi, 300);
  assert.equal(page5PrimaryTab.cut_after, false);
  assert.equal(page5PrimaryTab.half_cut_after, null);
  assert.equal(pageCutStatus(page5PrimaryTab, { settings: page5PrimaryTab.settings }).label, '半切');

  // Switching to v1 tab renders Epson's raster image and keeps the same segment 1 cut info.
  const page5V1Tab = nativeDisplayPage(prepared, 4, 'v1');
  assert.equal(page5V1Tab.height, 120);
  assert.equal(page5V1Tab.cut_after, false);
  assert.equal(page5V1Tab.half_cut_after, null);
  const page6V1Tab = nativeDisplayPage(prepared, 5, 'v1');
  assert.equal(pageCutStatus(page6V1Tab, { settings: page6V1Tab.settings, isLast: true }).label, '全切 · 半切');
});

test('verifyNativePreview 校验分段切割数组长度、类型、页段连续性并兼容非拆分场景', () => {
  const settings = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'every_n', cut_every_n: 2 };
  const validSegments = [
    {
      segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary',
      page_start: 1, page_end: 4, page_count: 4, queue_pages_before: 0, queue_pages_after: 4,
      cut_after: [false, true, false, true],
      half_cut_after: [false, false, false, false],
      effective_settings: settings,
    },
    {
      segment_index: 1, printer_id: 'p2', name: 'Brother B', variant_id: 'primary',
      page_start: 5, page_end: 6, page_count: 2, queue_pages_before: 0, queue_pages_after: 2,
      cut_after: [false, true],
      half_cut_after: [false, false],
      effective_settings: settings,
    },
  ];
  const base = () => makeSixPageSplitPreview({
    primarySettings: settings,
    topCutAfter: [false, true, false, true, false, true],
    topHalfCutAfter: [false, false, false, false, false, false],
    segments: structuredClone(validSegments),
  });

  // Valid active split passes.
  assert.doesNotThrow(() => verifyNativePreview(base(), 6, 1));

  // Missing cut_after / half_cut_after on an active split is rejected.
  const missingCut = base();
  delete missingCut.split_plan.segments[0].cut_after;
  assert.throws(() => verifyNativePreview(missingCut, 6, 1), /裁切设置不一致/);

  // Wrong length cut_after on a segment is rejected.
  const wrongLen = base();
  wrongLen.split_plan.segments[1].cut_after = [true];
  assert.throws(() => verifyNativePreview(wrongLen, 6, 1), /裁切设置不一致/);

  // Non-boolean entry in segment cut_after is rejected.
  const badCutType = base();
  badCutType.split_plan.segments[1].cut_after = [0, 1];
  assert.throws(() => verifyNativePreview(badCutType, 6, 1), /裁切设置不一致/);

  // Invalid type in segment half_cut_after is rejected (null and boolean are allowed).
  const badHalfType = base();
  badHalfType.split_plan.segments[1].half_cut_after = ['yes', false];
  assert.throws(() => verifyNativePreview(badHalfType, 6, 1), /半切设置不完整/);

  const nullHalfAllowed = base();
  nullHalfAllowed.split_plan.segments[1].half_cut_after = [null, null];
  assert.doesNotThrow(() => verifyNativePreview(nullHalfAllowed, 6, 1));

  // Invalid segment effective_settings is rejected.
  const badSegSettings = base();
  badSegSettings.split_plan.segments[0].effective_settings = { ...settings, unknown_field: true };
  assert.throws(() => verifyNativePreview(badSegSettings, 6, 1), /不支持的打印设置/);

  // Non-contiguous segment bounds (gap or overlap) are rejected.
  const gap = base();
  gap.split_plan.segments[1].page_start = 6;
  gap.split_plan.segments[1].page_count = 1;
  gap.split_plan.segments[1].cut_after = [true];
  gap.split_plan.segments[1].half_cut_after = [false];
  assert.throws(() => verifyNativePreview(gap, 6, 1), /拆分预览分段无效/);

  // split: false without per-segment cut arrays stays valid (non-split preview path).
  const splitOff = makeSixPageSplitPreview({
    primarySettings: settings,
    topCutAfter: [false, true, false, true, false, true],
    topHalfCutAfter: [false, false, false, false, false, false],
    split: false,
    splitActive: true,
    segments: [
      { segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary', page_start: 1, page_end: 4, page_count: 4 },
      { segment_index: 1, printer_id: 'p2', name: 'Brother B', variant_id: 'primary', page_start: 5, page_end: 6, page_count: 2 },
    ],
  });
  assert.doesNotThrow(() => verifyNativePreview(splitOff, 6, 1));

  // Single-segment split_plan (e.g. total <= N) without per-segment cut arrays stays valid.
  const singleSeg = makeSixPageSplitPreview({
    primarySettings: settings,
    topCutAfter: [false, true, false, true, false, true],
    topHalfCutAfter: [false, false, false, false, false, false],
    split: true,
    splitActive: false,
    segments: [
      { segment_index: 0, printer_id: 'p1', name: 'Brother A', variant_id: 'primary', page_start: 1, page_end: 6, page_count: 6 },
    ],
  });
  assert.doesNotThrow(() => verifyNativePreview(singleSeg, 6, 1));
});
