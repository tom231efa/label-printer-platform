import test from 'node:test';
import assert from 'node:assert/strict';
import {
  verifyNativePreview,
  nativeDisplayPage,
  nativePreviewUsageSummary,
  pageCutStatus,
} from '../web/editor-native-print.js';

const FP = 'a'.repeat(64);
const TINY_PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aN2sAAAAASUVORK5CYII=';

function makeDynamicCrossVendorPreview({
  brotherSettings,
  brotherCutAfter,
  brotherCutUncertain,
  brotherHalfCutAfter,
  brotherHalfUncertain,
  brotherLengthsMm,
  poolCutAfter,
  poolCutUncertain,
  poolHalfCutAfter,
  poolHalfUncertain,
  poolLengthsMm,
}) {
  return {
    source_pages: [{ png_base64: TINY_PNG, width: 709, height: 240 }],
    output_order: [0, 0, 0, 0, 0, 0, 0, 0],
    cut_after: poolCutAfter,
    cut_after_uncertain: poolCutUncertain,
    half_cut_after: poolHalfCutAfter,
    half_cut_after_uncertain: poolHalfUncertain,
    half_cut_requested: false,
    leading_pad_dots: [0, 0, 0, 0, 0, 0, 0, 0],
    leading_pad_mm: [0, 0, 0, 0, 0, 0, 0, 0],
    pre_print_cut_before: [false, false, false, false, false, false, false, false],
    pre_print_cut_uncertain: [true, true, true, true, true, true, true, true],
    pre_print_cut_estimated: true,
    page_lengths_mm: poolLengthsMm,
    total_length_mm: poolLengthsMm.reduce((a, b) => a + b, 0),
    length_estimated: true,
    effective_settings: { mode: 'fast', density: 0, cut_mode: 'each_label', pre_print_cut: true },
    profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 240 },
    target_fingerprint: FP,
    media_signature: 'epson:24:0',
    priority: 50,
    dispatch_mode: 'pool',
    auto_distribute: true,
    scheduling_strategy: 'width_and_color',
    scheduling: {
      strategy: 'width_and_color',
      selected_printer_id: 'p-epson',
      reason: '自动分配到 2 台设备',
      targets: [
        { printer_id: 'p-epson', target_fingerprint: FP, media_signature: 'epson:24:0', variant_id: 'primary' },
        { printer_id: 'p-bro', target_fingerprint: FP, media_signature: 'brother:24', variant_id: 'v_bro' },
      ],
      candidates: [
        { printer_id: 'p-epson', name: 'Epson Z5000', eligible: true, reasons: [], variant_id: 'primary', queue_pages: 0 },
        { printer_id: 'p-bro', name: 'Brother PT-P950NW', eligible: true, reasons: [], variant_id: 'v_bro', queue_pages: 0 },
      ],
    },
    variants: [
      {
        variant_id: 'v_bro',
        representative_printer_id: 'p-bro',
        eligible: true,
        error: null,
        use_primary_pages: false,
        source_pages: [{ png_base64: TINY_PNG, width: 850, height: 271 }],
        output_order: [0, 0, 0, 0, 0, 0, 0, 0],
        cut_after: brotherCutAfter,
        cut_after_uncertain: brotherCutUncertain,
        half_cut_after: brotherHalfCutAfter,
        half_cut_after_uncertain: brotherHalfUncertain,
        pre_print_cut_before: [false, false, false, false, false, false, false, false],
        pre_print_cut_uncertain: [false, false, false, false, false, false, false, false],
        pre_print_cut_estimated: false,
        page_lengths_mm: brotherLengthsMm,
        total_length_mm: brotherLengthsMm.reduce((a, b) => a + b, 0),
        length_estimated: false,
        effective_settings: brotherSettings,
        profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360, printable_height_points: 271 },
        printer_ids: ['p-bro'],
      },
    ],
  };
}

test('R4 Blocker 4b (native UI): dynamic Brother variant tab shows 待定 on page 5 when after_job + half_cut segment may end there, never false 半切', () => {
  const raw = makeDynamicCrossVendorPreview({
    brotherSettings: { mode: 'standard', cut_mode: 'after_job', half_cut: true },
    brotherCutAfter: [false, false, false, false, false, false, false, true],
    brotherCutUncertain: [true, true, true, true, true, true, true, false],
    brotherHalfCutAfter: [true, true, true, true, true, true, true, true],
    brotherHalfUncertain: [false, false, false, false, false, false, false, false],
    brotherLengthsMm: Array(8).fill(64.0),
    poolCutAfter: [false, false, false, false, false, false, false, true],
    poolCutUncertain: [true, true, true, true, true, true, true, false],
    poolHalfCutAfter: [false, false, false, false, false, false, false, false],
    poolHalfUncertain: [true, true, true, true, true, true, true, true],
    poolLengthsMm: Array(8).fill(64.0),
  });
  const verified = verifyNativePreview(raw, 1, 8, {
    printer_id: 'p-epson',
    candidate_printer_ids: ['p-bro'],
    priority: 50,
    scheduling_strategy: 'width_and_color',
  });
  const prepared = {
    request: { split: false, settings: verified.effective_settings },
    preview: verified,
    printer: { adapter: 'epson_labelworks' },
  };

  // Brother model tab page 5 (index 4): cut_after_uncertain=true -> must show 待定, NOT 半切!
  const page5 = nativeDisplayPage(prepared, 4, 'v_bro');
  assert.equal(page5.cut_after_uncertain, true);
  assert.equal(page5.half_cut_after, true);
  const badge5 = pageCutStatus(page5, { isLast: page5.segment_is_last });
  assert.equal(badge5.label, '待定', `page 5 on Brother tab must not show definite 半切: ${JSON.stringify(badge5)}`);
  assert.equal(badge5.tone, 'pending');

  // Brother model tab page 8 (index 7): definite full cut + half cut -> 全切 · 半切.
  const page8 = nativeDisplayPage(prepared, 7, 'v_bro');
  assert.equal(page8.cut_after, true);
  assert.equal(page8.cut_after_uncertain, false);
  const badge8 = pageCutStatus(page8, { isLast: page8.segment_is_last });
  assert.equal(badge8.label, '全切 · 半切');
  assert.equal(badge8.tone, 'good');

  // Brother model tab usage summary uses backend per-variant page_lengths_mm directly.
  const usage = nativePreviewUsageSummary(prepared, 'v_bro');
  assert.ok(usage);
  assert.equal(usage.totalMm, 512.0);
  assert.equal(usage.estimated, false);
});

test('R4 Blocker 4a (native UI): dynamic cross-vendor Epson each_label + Brother every_n=3 marks page 6 待定 on both pool and Brother tabs', () => {
  const raw = makeDynamicCrossVendorPreview({
    brotherSettings: { mode: 'standard', cut_mode: 'every_n', cut_every_n: 3, half_cut: false },
    brotherCutAfter: [false, false, false, false, false, false, false, true],
    brotherCutUncertain: [true, true, true, true, true, true, true, false],
    brotherHalfCutAfter: Array(8).fill(false),
    brotherHalfUncertain: Array(8).fill(false),
    brotherLengthsMm: Array(8).fill(64.0),
    poolCutAfter: [false, false, false, false, false, false, false, true],
    poolCutUncertain: [true, true, true, true, true, true, true, false],
    poolHalfCutAfter: Array(8).fill(false),
    poolHalfUncertain: Array(8).fill(false),
    poolLengthsMm: Array(8).fill(64.0),
  });
  const verified = verifyNativePreview(raw, 1, 8, {
    printer_id: 'p-epson',
    candidate_printer_ids: ['p-bro'],
    priority: 50,
    scheduling_strategy: 'width_and_color',
  });
  const prepared = {
    request: { split: false, settings: verified.effective_settings },
    preview: verified,
    printer: { adapter: 'epson_labelworks' },
  };

  for (const tab of ['primary', 'v_bro']) {
    const p6 = nativeDisplayPage(prepared, 5, tab);
    assert.equal(p6.cut_after_uncertain, true, `${tab} page 6 must be uncertain`);
    assert.equal(pageCutStatus(p6, { isLast: p6.segment_is_last }).label, '待定');

    const p8 = nativeDisplayPage(prepared, 7, tab);
    assert.equal(p8.cut_after_uncertain, false, `${tab} page 8 must be definite`);
    assert.equal(p8.cut_after, true, `${tab} page 8 must cut`);
    assert.equal(pageCutStatus(p8, { isLast: p8.segment_is_last }).label, '全切');
  }
});

test('R4 Blocker 4b (native UI): static split Brother model tab uses Brother segment cuts and does not leak Epson segment onto non-matching pages', () => {
  const raw = {
    source_pages: [{ png_base64: TINY_PNG, width: 709, height: 240 }],
    output_order: [0, 0, 0, 0, 0, 0, 0, 0],
    cut_after: [true, true, true, true, true, true, true, true],
    half_cut_after: [false, false, false, false, false, false, false, false],
    half_cut_requested: false,
    effective_settings: { mode: 'fast', density: 0, cut_mode: 'each_label', pre_print_cut: true },
    profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 240 },
    target_fingerprint: FP,
    media_signature: 'epson:24:0',
    priority: 50,
    dispatch_mode: 'pool',
    auto_distribute: false,
    split: true,
    scheduling_strategy: 'width_and_color',
    scheduling: {
      strategy: 'width_and_color',
      selected_printer_id: 'p-bro',
      reason: '按 2 台设备拆分',
      targets: [
        { printer_id: 'p-epson', target_fingerprint: FP, media_signature: 'epson:24:0', variant_id: 'primary' },
        { printer_id: 'p-bro', target_fingerprint: FP, media_signature: 'brother:24', variant_id: 'v_bro' },
      ],
      candidates: [
        { printer_id: 'p-bro', name: 'Brother PT-P950NW', eligible: true, reasons: [], variant_id: 'v_bro', queue_pages: 0 },
        { printer_id: 'p-epson', name: 'Epson Z5000', eligible: true, reasons: [], variant_id: 'primary', queue_pages: 1 },
      ],
    },
    split_plan: {
      total_pages: 8,
      split_active: true,
      segments: [
        {
          segment_index: 0,
          printer_id: 'p-bro',
          name: 'Brother PT-P950NW',
          variant_id: 'v_bro',
          page_start: 1,
          page_end: 5,
          page_count: 5,
          cut_after: [false, false, false, false, true],
          half_cut_after: [true, true, true, true, true],
          page_lengths_mm: [64, 64, 64, 64, 64],
          effective_settings: { mode: 'standard', cut_mode: 'after_job', half_cut: true },
          profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360, printable_height_points: 271 },
        },
        {
          segment_index: 1,
          printer_id: 'p-epson',
          name: 'Epson Z5000',
          variant_id: 'primary',
          page_start: 6,
          page_end: 8,
          page_count: 3,
          cut_after: [true, true, true],
          half_cut_after: [false, false, false],
          page_lengths_mm: [60, 60, 60],
          effective_settings: { mode: 'fast', cut_mode: 'each_label', pre_print_cut: true },
          profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, printable_height_points: 240 },
        },
      ],
    },
    variants: [
      {
        variant_id: 'v_bro',
        representative_printer_id: 'p-bro',
        eligible: true,
        error: null,
        use_primary_pages: false,
        source_pages: [{ png_base64: TINY_PNG, width: 850, height: 271 }],
        output_order: [0, 0, 0, 0, 0, 0, 0, 0],
        // Backend `apply_split_variant_segments` writes segment 1..=5 cuts onto v_bro.
        cut_after: [false, false, false, false, true, false, false, true],
        half_cut_after: [true, true, true, true, true, true, true, true],
        page_lengths_mm: [64, 64, 64, 64, 64, 64, 64, 64],
        effective_settings: { mode: 'standard', cut_mode: 'after_job', half_cut: true },
        profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360, printable_height_points: 271 },
        printer_ids: ['p-bro'],
      },
    ],
  };

  const verified = verifyNativePreview(raw, 1, 8, {
    printer_id: 'p-epson',
    candidate_printer_ids: ['p-bro'],
    priority: 50,
    scheduling_strategy: 'width_and_color',
    split: true,
  });
  const prepared = {
    request: { split: true, settings: verified.effective_settings },
    preview: verified,
    printer: { adapter: 'epson_labelworks' },
  };

  // Brother tab page 5 (end of Brother's segment 1..=5) MUST show 全切 · 半切 (not 半切)!
  const broP5 = nativeDisplayPage(prepared, 4, 'v_bro');
  assert.equal(broP5.cut_after, true);
  assert.equal(broP5.half_cut_after, true);
  assert.equal(broP5.segment_is_last, true);
  assert.equal(pageCutStatus(broP5, { isLast: broP5.segment_is_last }).label, '全切 · 半切');

  // Brother tab page 4 (interior of Brother's segment 1..=5) shows 半切.
  const broP4 = nativeDisplayPage(prepared, 3, 'v_bro');
  assert.equal(broP4.cut_after, false);
  assert.equal(broP4.half_cut_after, true);
  assert.equal(pageCutStatus(broP4, { isLast: broP4.segment_is_last }).label, '半切');

  // Brother tab page 6 belongs to Epson segment (not Brother), so it must NOT inherit Epson's each_label cut!
  const broP6 = nativeDisplayPage(prepared, 5, 'v_bro');
  assert.equal(broP6.adapter, 'brother_raster');
  assert.equal(broP6.cut_after, false);
});
