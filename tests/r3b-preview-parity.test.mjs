// Automated tests for R3b Blocker 5 (5A/5B/5C) native preview parity in web/editor-native-print.js.
import assert from 'node:assert/strict';
import test from 'node:test';
import {
  cutStatusBadge,
  nativeDisplayPage,
  nativePreviewUsageSummary,
  pageCutStatus,
  verifyNativePreview,
} from '../web/editor-native-print.js';

const FP = 'a'.repeat(64);
const SIG = 'b'.repeat(64);
const TINY_PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==';

function basePreview(overrides = {}) {
  return {
    effective_settings: {
      mode: 'fast',
      density: 0,
      cut_mode: 'each_label',
      cut_every_n: null,
      half_cut: false,
      half_cut_continuous: false,
      half_cut_error_detection: false,
      drop_stop: false,
      chain_print: false,
      special_tape_no_cut: false,
      margin_mm: null,
      mirror: false,
      reverse_order: false,
      collate: false,
      acknowledge_media_recommendations: false,
      expected_media_type: 0,
      pre_print_cut: true,
    },
    source_pages: [{ png_base64: TINY_PNG, width: 709, height: 240 }],
    output_order: [0],
    cut_after: [true],
    cut_after_uncertain: [false],
    half_cut_after: [false],
    half_cut_requested: false,
    leading_pad_dots: [0],
    leading_pad_mm: [0],
    pre_print_cut_before: [true],
    pre_print_cut_estimated: false,
    page_lengths_mm: [60.03],
    total_length_mm: 60.03,
    length_estimated: false,
    encoded_bytes: 1200,
    warnings: [],
    profile: {
      adapter: 'epson_labelworks',
      model: 'LW-Z5000',
      id: 'fast',
      label: '高速',
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 240,
      min_length_dots: 1,
      max_length_dots: 11811,
      actual_margin_mm: 0,
      tape_width_mm: 24,
    },
    media_signature: SIG,
    target_fingerprint: FP,
    dispatch_mode: 'pool',
    scheduling_strategy: 'width_and_color',
    priority: 50,
    scheduling: {
      strategy: 'width_and_color',
      selected_printer_id: 'p-epson',
      reason: '预计由 Epson 打印（排队 0 张）',
      candidates: [
        { printer_id: 'p-epson', name: 'Epson', eligible: true, reasons: [], queue_pages: 0, rank: 1 },
        { printer_id: 'p-brother', name: 'Brother', eligible: true, reasons: [], queue_pages: 0, rank: 2 },
      ],
      targets: [
        { printer_id: 'p-epson', target_fingerprint: FP, media_signature: SIG },
        { printer_id: 'p-brother', target_fingerprint: FP, media_signature: SIG, variant_id: 'v1' },
      ],
    },
    ...overrides,
  };
}

test('Blocker 5A: dynamic Epson+Brother preview usage upper-bounds whole physical length with estimated=true even when pad=0', () => {
  const raw = basePreview({
    output_order: [0, 0, 0, 0],
    cut_after: [true, true, true, true],
    cut_after_uncertain: [false, false, false, false],
    half_cut_after: [false, false, false, false],
    leading_pad_dots: [0, 0, 0, 0],
    leading_pad_mm: [0, 0, 0, 0],
    pre_print_cut_before: [true, true, true, true],
    pre_print_cut_estimated: false,
    page_lengths_mm: [64.0, 64.0, 64.0, 64.0],
    total_length_mm: 256.0,
    length_estimated: true,
    auto_distribute: true,
  });
  const verified = verifyNativePreview(raw, 1, 4, {
    printer_id: 'p-epson',
    candidate_printer_ids: ['p-brother'],
    priority: 50,
    scheduling_strategy: 'width_and_color',
  });
  const prepared = { request: { settings: verified.effective_settings, split: false }, preview: verified };
  const page0 = nativeDisplayPage(prepared, 0);
  assert.equal(page0.physical_length_mm, 64.0);
  assert.equal(page0.length_estimated, true);

  const usage = nativePreviewUsageSummary(prepared);
  assert.ok(usage, 'usage summary must be computed from backend page_lengths_mm');
  assert.equal(usage.totalMm, 256.0);
  assert.equal(usage.estimated, true, 'must flag estimated=true so UI displays 预计耗材最多');
});

test('Blocker 5B: dynamic AfterJob uncertain pages render pending badge with <=4-char tooltip, while deterministic final page renders 全切', () => {
  const raw = basePreview({
    effective_settings: { ...basePreview().effective_settings, cut_mode: 'after_job' },
    output_order: [0, 0, 0, 0],
    cut_after: [false, false, false, true],
    cut_after_uncertain: [true, true, true, false],
    half_cut_after: [false, false, false, false],
    leading_pad_dots: [0, 0, 0, 0],
    leading_pad_mm: [0, 0, 0, 0],
    pre_print_cut_before: [true, false, false, false],
    page_lengths_mm: [60.03, 60.03, 60.03, 60.03],
    total_length_mm: 240.12,
    length_estimated: false,
    auto_distribute: true,
  });
  const verified = verifyNativePreview(raw, 1, 4);
  const prepared = { request: { settings: verified.effective_settings, split: false }, preview: verified };

  for (let i = 0; i < 3; i += 1) {
    const page = nativeDisplayPage(prepared, i);
    assert.equal(page.cut_after_uncertain, true);
    const status = pageCutStatus(page, { settings: page.settings, isLast: false, adapter: 'epson_labelworks' });
    assert.equal(status.label, '待定');
    assert.equal(status.tone, 'pending');
    assert.equal(status.tip, '按分配定');
    assert.ok([...status.tip].length <= 4, 'tooltip must be <= 4 Chinese characters');
    const html = cutStatusBadge(status);
    assert.match(html, /class="status pending"/);
    assert.match(html, />待定<\/span>/);
  }

  const last = nativeDisplayPage(prepared, 3);
  assert.equal(last.cut_after_uncertain, false);
  const lastStatus = pageCutStatus(last, { settings: last.settings, isLast: true, adapter: 'epson_labelworks' });
  assert.equal(lastStatus.label, '全切');
  assert.equal(lastStatus.tone, 'good');

  // Special tape never cuts regardless of uncertainty flag.
  const specialStatus = pageCutStatus(
    { cut_after: false, cut_after_uncertain: true, half_cut_after: false },
    { settings: { special_tape_no_cut: true } },
  );
  assert.equal(specialStatus.label, '不切割');
  assert.equal(specialStatus.tone, 'off');
});

test('Blocker 5C: non-split selected standard-tape peer uses selected_profile and selected_settings instead of reference self_laminating', () => {
  const refSelfLamProfile = {
    ...basePreview().profile,
    media_shape: 'self_laminating',
    label_shape: { kind: 'self_laminating', laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false } },
  };
  const selectedStandardProfile = {
    ...basePreview().profile,
  };
  const selectedStandardSettings = {
    ...basePreview().effective_settings,
    expected_media_type: 0,
    pre_print_cut: false,
  };
  const raw = basePreview({
    effective_settings: { ...basePreview().effective_settings, expected_media_type: 16 },
    profile: refSelfLamProfile,
    selected_profile: selectedStandardProfile,
    selected_settings: selectedStandardSettings,
    auto_distribute: false,
    scheduling: {
      ...basePreview().scheduling,
      selected_printer_id: 'p-standard',
      candidates: [
        { printer_id: 'p-selflam', name: 'SelfLam', eligible: true, reasons: [], queue_pages: 1, rank: 2 },
        { printer_id: 'p-standard', name: 'Standard', eligible: true, reasons: [], queue_pages: 0, rank: 1 },
      ],
      targets: [
        { printer_id: 'p-selflam', target_fingerprint: FP, media_signature: SIG },
        { printer_id: 'p-standard', target_fingerprint: FP, media_signature: 'c'.repeat(64) },
      ],
    },
  });
  const verified = verifyNativePreview(raw, 1, 1);
  const prepared = { request: { settings: verified.effective_settings, split: false }, preview: verified };
  const page = nativeDisplayPage(prepared, 0);
  assert.equal(page.profile.media_shape, undefined);
  assert.equal(page.profile.label_shape, undefined);
  assert.equal(page.settings.expected_media_type, 0);
  assert.equal(page.settings.pre_print_cut, false);
});
