import test from 'node:test';
import assert from 'node:assert/strict';
import {
  MAX_POOL_VARIANTS,
  PRIMARY_VARIANT_ID,
  adaptGroupSettings,
  groupPoolCandidates,
  prepareGroupDocument,
  profileKey,
  splitPlanHtml,
  variantTabsHtml,
} from '../web/print-pool-variants.js';
import { nativeDisplayPage, nativeRequest, prepareNativeJob } from '../web/editor-native-print.js';
import { defaultPrintSettings } from '../web/print-settings.js';
import {
  batchBadgeHtml,
  canOpenRecovery,
  recoveryTagsHtml,
  reuseModeLabel,
  validateResumeStartPage,
} from '../web/job-recovery.js';

function brotherCaps(model = 'PT-P950NW', dpi = 360, height = 150, mediaType = 1) {
  return {
    native: true,
    adapter: 'brother_raster',
    model,
    default_settings: { mode: 'standard' },
    loaded_media: { media_type: mediaType, source: 'brother_status', text_color_code: 8, tape_color_code: 1, battery_level_code: 4 },
    modes: [{ id: 'standard', feed_dpi: dpi, head_dpi: dpi, printable_height_points: height, min_length_dots: 57, max_length_dots: 14145, margin_dots: 14 }],
    fields: {
      mode: { supported: true, values: ['standard'] },
      cut_mode: { supported: true, values: mediaType === 21 ? ['none'] : ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: mediaType !== 21, min: 1, max: 99 },
      half_cut: { supported: mediaType === 1 },
      chain_print: { supported: mediaType !== 21 },
      special_tape_no_cut: { supported: true },
      margin_mm: { supported: true, min: 1, max: 127 },
      mirror: { supported: true },
      reverse_order: { supported: true },
      collate: { supported: true },
      expected_media_type: { supported: true, values: [{ value: mediaType, label: 'media' }] },
    },
  };
}

function epsonCaps(model = 'LW-Z5000', dpi = 300, height = 120, { manualCutOnly = false } = {}) {
  return {
    native: true,
    adapter: 'epson_labelworks',
    model,
    default_settings: { mode: 'fast' },
    loaded_media: { media_type: manualCutOnly ? 146 : 0 },
    material_constraints: { manual_cut_only: manualCutOnly, native_material_supported: true },
    modes: [{ id: 'fast', feed_dpi: dpi, head_dpi: dpi, printable_height_points: height, min_length_dots: 1, max_length_dots: 11811, margin_dots: 0 }],
    fields: {
      mode: { supported: true, values: ['fast'] },
      density: { supported: true, min: -5, max: 5 },
      cut_mode: { supported: true, values: manualCutOnly ? ['none'] : ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: !manualCutOnly, min: 1, max: 100 },
      half_cut: { supported: !manualCutOnly },
      half_cut_continuous: { supported: !manualCutOnly },
      drop_stop: { supported: !manualCutOnly },
      margin_mm: { supported: false },
      mirror: { supported: true },
      reverse_order: { supported: true },
      collate: { supported: true },
      expected_media_type: { supported: true, values: [{ value: 0, label: 'Normal' }] },
    },
  };
}

test('跨厂商参数适配保留语义切割意图并在不兼容耗材上返回短原因', () => {
  const bCap = brotherCaps('PT-P950NW', 360, 150, 1);
  const eCap = epsonCaps('LW-Z5000', 300, 120);
  const bHalfChain = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'none', half_cut: true, chain_print: true, margin_mm: 2, expected_media_type: 1 };

  const adapted = adaptGroupSettings(bHalfChain, bCap, eCap);
  assert.equal(adapted.ok, true);
  assert.equal(adapted.settings.mode, 'fast');
  assert.equal(adapted.settings.cut_mode, 'after_job');
  assert.equal(adapted.settings.half_cut, true);
  assert.equal(adapted.settings.half_cut_continuous, true);
  assert.equal(adapted.settings.chain_print, false);
  assert.equal(adapted.settings.margin_mm, null);
  assert.equal(adapted.settings.expected_media_type, null);

  const ribbonCap = epsonCaps('LW-Z5000', 300, 120, { manualCutOnly: true });
  const rejected = adaptGroupSettings({ ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' }, bCap, ribbonCap);
  assert.equal(rejected.ok, false);
  assert.match(rejected.reason, /不支持当前切割方式/);
});

test('候选按栅格配置分组：同配置共享变体、跨厂商独立变体、超过 4 组拒绝并附原因', () => {
  const bCap360 = brotherCaps('PT-P950NW', 360, 150);
  const baseSettings = { ...defaultPrintSettings(), mode: 'standard' };
  const primary = { id: 'p950', model: 'PT-P950NW', media_width_mm: 12 };
  const candidates = [
    { id: 'p900', model: 'PT-P900W', media_width_mm: 12 },
    { id: 'z5000', model: 'LW-Z5000', media_width_mm: 12 },
    { id: 'z5010', model: 'LW-Z5010', media_width_mm: 12 },
    { id: 'p750', model: 'PT-P750W', media_width_mm: 12 },
    { id: 'lw1000', model: 'LW-1000P', media_width_mm: 12 },
    { id: 'extra5', model: 'PT-EXTRA', media_width_mm: 12 },
  ];
  const caps = new Map([
    ['p900', brotherCaps('PT-P900W', 360, 150)],
    ['z5000', epsonCaps('LW-Z5000', 300, 120)],
    ['z5010', epsonCaps('LW-Z5010', 300, 120)],
    ['p750', brotherCaps('PT-P750W', 180, 70)],
    ['lw1000', epsonCaps('LW-1000P', 360, 144)],
    ['extra5', brotherCaps('PT-EXTRA', 203, 96)],
  ]);

  const grouped = groupPoolCandidates({
    primaryPrinter: primary,
    primaryCapabilities: bCap360,
    primarySettings: baseSettings,
    primaryProfile: { ...bCap360.modes[0], adapter: 'brother_raster', model: 'PT-P950NW' },
    candidates,
    candidateCapabilities: caps,
  });

  // p900 shares primary -> not in extra groups. z5000 + z5010 share v1; p750 gets v2; lw1000 gets v3.
  assert.equal(grouped.groups.length, MAX_POOL_VARIANTS - 1);
  assert.deepEqual(grouped.groups[0].printer_ids, ['z5000', 'z5010']);
  assert.equal(grouped.groups[0].variant_id, 'v1');
  assert.deepEqual(grouped.groups[1].printer_ids, ['p750']);
  assert.deepEqual(grouped.groups[2].printer_ids, ['lw1000']);
  // 5th distinct raster group exceeds the 4-group limit.
  assert.match(grouped.groupRejections.extra5, /4 组.*上限/);
  assert.notEqual(profileKey(grouped.groups[0].profile), grouped.primaryKey);
});

test('跨设备纸面几何保持标签长度毫米数不变，只改跨带高度且不缩放对象，溢出时提示', () => {
  const doc = {
    schema_version: 1,
    width_mm: 50,
    height_mm: 10.583,
    dpi: 360,
    orientation: 'landscape',
    margins_mm: { top: 0.5, right: 2, bottom: 0.5, left: 2 },
    objects: [
      { id: 'o1', type: 'text', x_mm: 5, y_mm: 1, width_mm: 20, height_mm: 9.4, font_size_mm: 4, hidden: false },
    ],
  };
  const epsonProfile = { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 120 };
  const prepared = prepareGroupDocument(doc, epsonProfile, { media_width_mm: 12 });
  assert.equal(prepared.feed_length_mm, 50);
  assert.ok(Math.abs(prepared.cross_height_mm - 10.16) < 0.01);
  // Object coordinates and font size must never be scaled.
  assert.equal(prepared.doc.objects[0].x_mm, 5);
  assert.equal(prepared.doc.objects[0].height_mm, 9.4);
  assert.equal(prepared.doc.objects[0].font_size_mm, 4);
  // y=1 + h=9.4 = 10.4 > 10.16 -> overflow flagged.
  assert.equal(prepared.overflow, true);
});

test('多变体预览与拆分计划冻结有效变体、过滤被拒变体，并支持切换预览页与拆分开关 HTML', async () => {
  const settings = { ...defaultPrintSettings(), mode: 'standard' };
  const eSettings = { ...defaultPrintSettings(), mode: 'fast', density: 0 };
  const previewResp = {
    effective_settings: settings,
    source_pages: [{ width: 57, height: 150, png_base64: 'AA==' }, { width: 57, height: 150, png_base64: 'AQ==' }],
    output_order: [0, 1],
    cut_after: [true, true],
    half_cut_after: [false, false],
    half_cut_requested: false,
    profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360, printable_height_points: 150 },
    media_signature: 'b-sig',
    target_fingerprint: 'a'.repeat(64),
    dispatch_mode: 'pool',
    scheduling_strategy: 'width_and_color',
    priority: 50,
    scheduling: {
      strategy: 'width_and_color',
      reason: '可用 2 台',
      selected_printer_id: 'p1',
      targets: [
        { printer_id: 'p1', target_fingerprint: 'fp1', media_signature: 'b-sig', variant_id: 'primary' },
        { printer_id: 'e1', target_fingerprint: 'fp2', media_signature: 'e-sig', variant_id: 'v1' },
      ],
      candidates: [
        { printer_id: 'p1', name: 'Brother P950', eligible: true, reasons: [], queue_pages: 0, rank: 1, variant_id: 'primary' },
        { printer_id: 'e1', name: 'Epson Z5000', eligible: true, reasons: [], queue_pages: 0, rank: 2, variant_id: 'v1' },
      ],
    },
    variants: [
      { variant_id: PRIMARY_VARIANT_ID, model: 'PT-P950NW', eligible: true, use_primary_pages: true, profile: { feed_dpi: 360, head_dpi: 360 }, printer_ids: ['p1'] },
      {
        variant_id: 'v1', model: 'LW-Z5000', eligible: true, use_primary_pages: false,
        effective_settings: eSettings,
        profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 120 },
        source_pages: [{ width: 60, height: 120, png_base64: 'BA==' }, { width: 60, height: 120, png_base64: 'BQ==' }],
        output_order: [0, 1], cut_after: [true, true], half_cut_after: [false, false], printer_ids: ['e1'],
      },
      { variant_id: 'v2', eligible: false, error: '耗材不兼容', printer_ids: [] },
    ],
    split: true,
    split_plan: {
      total_pages: 2,
      split_active: true,
      segments: [
        {
          segment_index: 0, printer_id: 'p1', name: 'Brother P950', variant_id: 'primary',
          page_start: 1, page_end: 1, page_count: 1, queue_pages_before: 0,
          cut_after: [true], half_cut_after: [false], effective_settings: settings,
        },
        {
          segment_index: 1, printer_id: 'e1', name: 'Epson Z5000', variant_id: 'v1',
          page_start: 2, page_end: 2, page_count: 1, queue_pages_before: 0,
          cut_after: [true], half_cut_after: [false], effective_settings: eSettings,
        },
      ],
    },
  };

  const prepared = await prepareNativeJob({
    api: async () => previewResp,
    printer_id: 'p1',
    candidate_printer_ids: ['e1'],
    name: 'Split Batch',
    pages_base64: ['AA==', 'AQ=='],
    copies: 1,
    settings,
    scheduling_strategy: 'width_and_color',
    split: true,
    variants: [
      { variant_id: 'v1', representative_printer_id: 'e1', settings: eSettings, pages_base64: ['BA==', 'BQ=='] },
      { variant_id: 'v2', representative_printer_id: 'bad', settings: eSettings, pages_base64: ['BA==', 'BQ=='] },
    ],
    idFactory: () => 'split-preview-test-01',
  });

  // Rejected v2 must be dropped from frozen submit request; v1 stays frozen with split: true.
  assert.equal(prepared.request.split, true);
  assert.equal(prepared.request.variants.length, 1);
  assert.equal(prepared.request.variants[0].variant_id, 'v1');
  assert.doesNotThrow(() => nativeRequest(prepared.request));

  const primaryPage = nativeDisplayPage(prepared, 0, PRIMARY_VARIANT_ID);
  const epsonPage = nativeDisplayPage(prepared, 1, 'v1');
  assert.equal(primaryPage.height, 150);
  assert.equal(epsonPage.height, 120);
  assert.equal(epsonPage.png_base64, 'BQ==');

  const tabsHtml = variantTabsHtml(prepared, 'v1');
  assert.match(tabsHtml, /PT-P950NW/);
  assert.match(tabsHtml, /LW-Z5000/);
  assert.match(tabsHtml, /disabled/);

  const splitOn = splitPlanHtml(prepared, { splitEnabled: true, toggleId: 't-split' });
  assert.match(splitOn, /Brother P950/);
  assert.match(splitOn, /第 1–1 张/);
  assert.match(splitOn, /第 2–2 张/);
  const splitOff = splitPlanHtml(prepared, { splitEnabled: false, toggleId: 't-split' });
  assert.match(splitOff, /不拆分，共/);
});

test('人工恢复起始页校验、批次进度徽章与处理资格判断', () => {
  assert.deepEqual(validateResumeStartPage(2, 5), { startPage: 2, confirmedPages: 1, remainingPages: 4 });
  assert.deepEqual(validateResumeStartPage(1, 1), { startPage: 1, confirmedPages: 0, remainingPages: 1 });
  assert.throws(() => validateResumeStartPage(0, 5), /1–5/);
  assert.throws(() => validateResumeStartPage(6, 5), /1–5/);
  assert.throws(() => validateResumeStartPage(1.5, 5), /1–5/);

  const segJob = {
    id: 'j1',
    status: 'needs_review',
    batch_id: 'b1',
    native: {
      batch: { batch_id: 'b1', segment_index: 0, total_segments: 2, page_start: 1, page_end: 3, batch_total_pages: 6 },
    },
  };
  assert.equal(canOpenRecovery(segJob), true);
  assert.equal(canOpenRecovery({ ...segJob, native: { ...segJob.native, recovery: { handled_action: 'retry' } } }), false);
  assert.equal(canOpenRecovery({ ...segJob, status: 'completed' }), false);

  const badge = batchBadgeHtml(segJob, { b1: { name: '批次A', total_pages: 6, completed_pages: 4, segments: [{}, {}] } });
  assert.match(badge, /第 1–3 张/);
  assert.match(badge, /已完成 4\/6/);

  const tags = recoveryTagsHtml({ native: { recovery: { resumed_from_job_id: 'j0', resumed_from_page: 2, mode: 'switch_printer', handled_action: 'abandon' } } });
  assert.match(tags, /换机续打/);
  assert.match(tags, /已放弃/);
  assert.equal(reuseModeLabel('batch_variant'), '直接续打');
  assert.equal(reuseModeLabel('needs_rerender'), '需回编辑重出图');
});
