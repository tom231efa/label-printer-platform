import test from 'node:test';
import assert from 'node:assert/strict';
import { adaptPrintSettings, coordinatePrintSettings, vendorFields } from '../web/print-coordination.js';
import { defaultPrintSettings, printSettingConflicts } from '../web/print-settings.js';
import { OPTIONAL_SETTING_KEYS } from '../web/print-settings-brother.js';

const COLOR_KEYS = ['two_color', 'bicolor_dither', 'brightness', 'color_balance'];
const BOOL_FLAGS = [
  'half_cut', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop',
  'chain_print', 'special_tape_no_cut', 'mirror', 'reverse_order', 'collate',
  'acknowledge_media_recommendations',
];

const ALL_CAPABILITIES = {
  brother_raster: {
    native: true, adapter: 'brother_raster', model: 'PT-P950NW',
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: 14 * 25.4 / 360, expected_media_type: 1 },
    modes: [
      { id: 'standard', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
      { id: 'high_resolution', feed_dpi: 720, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
      { id: 'fast', feed_dpi: 180, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
      { id: 'high_quality', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'high_resolution', 'fast', 'high_quality'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      half_cut: { supported: true }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: true }, special_tape_no_cut: { supported: true },
      margin_mm: { supported: true, min: 14 * 25.4 / 360, max: 127, step: null },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      expected_media_type: { supported: true, values: [{ value: null }, { value: 1 }, { value: 3 }] },
      acknowledge_media_recommendations: { supported: false },
    },
  },
  epson_labelworks: {
    native: true, adapter: 'epson_labelworks', model: 'LW-Z5000',
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, cut_mode: 'each_label', margin_mm: null, expected_media_type: 0 },
    modes: [
      { id: 'fast', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811 },
      { id: 'medium', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811 },
      { id: 'slow', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811 },
    ],
    fields: {
      mode: { supported: true, values: ['fast', 'medium', 'slow'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
      half_cut: { supported: true }, half_cut_continuous: { supported: true },
      half_cut_error_detection: { supported: true }, drop_stop: { supported: true },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      expected_media_type: { supported: true, values: [{ value: null }, { value: 0 }, { value: 151 }] },
      acknowledge_media_recommendations: { supported: true },
    },
  },
  brother_ql: {
    native: true, adapter: 'brother_ql', model: 'QL-820NWB',
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true, media_code: '62', margin_mm: 35 * 25.4 / 300 },
    modes: [
      { id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 696, min_length_dots: 150, max_length_dots: 11811 },
      { id: 'high_quality', feed_dpi: 300, head_dpi: 300, printable_height_points: 696, min_length_dots: 150, max_length_dots: 11811 },
      { id: 'high_resolution', feed_dpi: 600, head_dpi: 300, printable_height_points: 696, min_length_dots: 300, max_length_dots: 20000 },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'high_quality', 'high_resolution'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      cut_at_end: { supported: true },
      two_color: { supported: true }, bicolor_dither: { supported: true },
      half_cut: { supported: false }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: true, min: 35 * 25.4 / 300, max: 127, continuous_min: 35 * 25.4 / 300, continuous_max: 127, step: null },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      media_code: { supported: true, locked: false, values: [{ code: '62', name: '62 mm', kind: 'continuous', width_mm: 62, length_mm: null, printable_pins: 696 }] },
      expected_media_type: { supported: false, values: [] },
      acknowledge_media_recommendations: { supported: false },
    },
  },
  brother_ql2: {
    native: true, adapter: 'brother_ql2', model: 'QL-2150NWB',
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true, media_code: '62', margin_mm: 35 * 25.4 / 300 },
    modes: [
      { id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 696, min_length_dots: 150, max_length_dots: 11811 },
      { id: 'high_quality', feed_dpi: 300, head_dpi: 300, printable_height_points: 696, min_length_dots: 150, max_length_dots: 11811 },
      { id: 'high_resolution', feed_dpi: 600, head_dpi: 300, printable_height_points: 696, min_length_dots: 300, max_length_dots: 20000 },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'high_quality', 'high_resolution'] },
      density: { supported: true, optional: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      cut_at_end: { supported: true },
      custom_record: { supported: true, max_bytes: 64 },
      two_color: { supported: false }, bicolor_dither: { supported: false },
      half_cut: { supported: false }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: true, min: 35 * 25.4 / 300, max: 127, continuous_min: 35 * 25.4 / 300, continuous_max: 127, step: null },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      media_code: { supported: true, locked: false, values: [{ code: '62', name: '62 mm', kind: 'continuous', width_mm: 62, length_mm: null, printable_pins: 696 }] },
      expected_media_type: { supported: false, values: [] },
      acknowledge_media_recommendations: { supported: false },
    },
  },
  brother_fbpl: {
    native: true, adapter: 'brother_fbpl', model: 'TD-4520TN',
    default_settings: {
      ...defaultPrintSettings(), mode: 'standard', density: 8, cut_mode: 'none', margin_mm: null,
      label_width_mm: 50, label_length_mm: 40, media_sense: 'gap', gap_mm: 3.0, gap_offset_mm: 0.0,
      speed_ips: '4', rotate_180: false, thermal_mode: 'direct_thermal', post_print: 'tear_on',
    },
    modes: [{ id: 'standard', feed_dpi: 300, head_dpi: 300, upright_bitmap: true, dots_per_mm: 12, printable_height_points: 600, min_length_dots: 60, max_length_dots: 480 }],
    fields: {
      mode: { supported: false, values: ['standard'] },
      density: { supported: true, min: 0, max: 15, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n'] },
      cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
      half_cut: { supported: false }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      expected_media_type: { supported: false, values: [] },
      acknowledge_media_recommendations: { supported: false },
      label_width_mm: { supported: true, min: 1, max: 105.7 },
      label_length_mm: { supported: true, min: 5, max: 11430 },
      media_sense: { supported: true, values: ['continuous', 'gap', 'black_mark'] },
      gap_mm: { supported: true, min: 0.1, max: 25.4 },
      gap_offset_mm: { supported: true, min: 0, max: 11430 },
      speed_ips: { supported: true, values: ['1', '2', '3', '4', '5'] },
      rotate_180: { supported: true },
      thermal_mode: { supported: true, values: ['direct_thermal', 'thermal_transfer'] },
      post_print: { supported: true, values: ['tear_on', 'tear_off', 'peel', 'full_cutter', 'partial_cutter'] },
      backfeed_after_cut: { supported: true },
      fbpl_quality: { supported: false, values: [] },
      rfid_media: { supported: false },
    },
  },
  brother_tdrj: {
    native: true, adapter: 'brother_tdrj', model: 'TD-4550DNWB',
    default_settings: {
      ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true,
      media_code: '400', peeler: false, rotate_180: false, wait_sec: 0, margin_mm: 0,
    },
    modes: [{ id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 1200, min_length_dots: 71, max_length_dots: 20000 }],
    fields: {
      mode: { supported: false, values: ['standard'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 255, step: 1 },
      cut_at_end: { supported: true },
      peeler: { supported: true }, rotate_180: { supported: false },
      wait_sec: { supported: false, min: 0, max: 25.5 },
      half_cut: { supported: false }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: true, min: 0, max: 127, continuous_min: 0, continuous_max: 127 },
      mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true },
      media_code: { supported: true, synthesis_supported: true, values: [{ code: '400', name: '102mm 连续纸', sensor_mode: 'continuous', width_mm: 102 }] },
      media_block_base64: { supported: true },
      media_sense: { supported: true, values: ['continuous', 'gap', 'black_mark'] },
      label_width_mm: { supported: true, min: 12, max: 118 },
      label_length_mm: { supported: true, min: 12, max: 3000 },
      gap_mm: { supported: true, min: 0, max: 25.4 },
      gap_offset_mm: { supported: true, min: 0, max: 3000 },
      expected_media_type: { supported: false, values: [] },
      acknowledge_media_recommendations: { supported: false },
    },
  },
  brother_vc500w: {
    native: true, adapter: 'brother_vc500w', model: 'VC-500W',
    default_settings: { ...defaultPrintSettings(), mode: 'vivid', cut_mode: 'each_label', half_cut: false, collate: true, brightness: 0, color_balance: [0, 0, 0] },
    modes: [
      { id: 'vivid', feed_dpi: 317, head_dpi: 320, printable_height_points: 600, min_length_dots: 300, max_length_dots: 5000 },
      { id: 'standard', feed_dpi: 264, head_dpi: 320, printable_height_points: 600, min_length_dots: 250, max_length_dots: 4000 },
    ],
    fields: {
      mode: { supported: true, values: ['vivid', 'standard'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label'] },
      cut_every_n: { supported: false },
      half_cut: { supported: true }, half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false }, drop_stop: { supported: false },
      chain_print: { supported: false }, special_tape_no_cut: { supported: false },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
      mirror: { supported: false }, reverse_order: { supported: false },
      collate: { supported: true, fixed: true },
      brightness: { supported: true, min: -3, max: 3, step: 1 },
      color_balance: { supported: true, min: -3, max: 3, step: 1 },
      two_color: { supported: false }, bicolor_dither: { supported: false },
      expected_media_type: { supported: false, values: [] },
      acknowledge_media_recommendations: { supported: false },
    },
  },
};

const SOURCE_PRESETS = {
  brother_raster: {
    ...defaultPrintSettings(),
    mode: 'high_resolution', cut_mode: 'every_n', cut_every_n: 3, cut_first_group_n: 2,
    half_cut: true, chain_print: true, special_tape_no_cut: false, margin_mm: 6.0,
    mirror: true, reverse_order: true, collate: true, expected_media_type: 1,
  },
  epson_labelworks: {
    ...defaultPrintSettings(),
    mode: 'slow', density: 4, cut_mode: 'each_label', half_cut: false,
    half_cut_error_detection: true, drop_stop: true, mirror: true, reverse_order: true,
    collate: true, expected_media_type: 151, acknowledge_media_recommendations: true,
    die_cut_width_offset: 3, die_cut_length_offset: -2,
  },
  brother_ql: {
    ...defaultPrintSettings(),
    mode: 'high_resolution', cut_mode: 'none', cut_at_end: false, media_code: '62',
    margin_mm: 5.0, mirror: true, reverse_order: true, collate: true,
    two_color: true, bicolor_dither: true,
  },
  brother_ql2: {
    ...defaultPrintSettings(),
    mode: 'high_quality', density: 3, cut_mode: 'every_n', cut_every_n: 4, cut_at_end: true,
    media_code: '62', custom_record: 'LOT-42', margin_mm: 4.5, mirror: true, reverse_order: true,
    collate: true, two_color: true, bicolor_dither: true,
  },
  brother_fbpl: {
    ...defaultPrintSettings(),
    mode: 'standard', density: 12, cut_mode: 'after_job', margin_mm: null,
    label_width_mm: 80, label_length_mm: 50, media_sense: 'gap', gap_mm: 3.0, gap_offset_mm: 2.0,
    speed_ips: '4', rotate_180: true, thermal_mode: 'thermal_transfer',
    post_print: 'full_cutter', backfeed_after_cut: true, fbpl_quality: 'optimum', rfid_media: true,
    mirror: true, reverse_order: true, collate: true,
  },
  brother_tdrj: {
    ...defaultPrintSettings(),
    mode: 'high_quality', cut_mode: 'none', cut_at_end: true, media_code: 'custom',
    media_sense: 'black_mark', label_width_mm: 60, label_length_mm: 80, gap_mm: 3.0,
    gap_offset_mm: 5.0, peeler: true, rotate_180: true, wait_sec: 1.5, margin_mm: 4.0,
    mirror: true, reverse_order: true, collate: true,
  },
  brother_vc500w: {
    ...defaultPrintSettings(),
    mode: 'vivid', cut_mode: 'each_label', half_cut: true, collate: true,
    brightness: 2, color_balance: [1, -2, 3],
  },
};

function assertNoUnsupportedFields(settings, targetCap, pairLabel) {
  const fields = targetCap.fields || {};
  const adapter = targetCap.adapter;

  for (const key of BOOL_FLAGS) {
    if (!fields[key]?.supported) {
      assert.equal(Boolean(settings[key]), false, `${pairLabel}: unsupported bool ${key} must be false`);
    }
  }
  for (const key of COLOR_KEYS) {
    if (!fields[key]?.supported) {
      assert.equal(settings[key], undefined, `${pairLabel}: unsupported color field ${key} must be cleared`);
    }
  }
  if (!fields.density?.supported) {
    assert.equal(settings.density, null, `${pairLabel}: unsupported density must be null`);
  }
  if (!fields.expected_media_type?.supported) {
    assert.equal(settings.expected_media_type, null, `${pairLabel}: unsupported expected_media_type must be null`);
  }
  if (!fields.margin_mm?.supported && !Number.isFinite(fields.margin_mm?.fixed)) {
    assert.equal(settings.margin_mm, null, `${pairLabel}: unsupported margin_mm must be null`);
  }
  if (!['brother_raster', 'epson_labelworks'].includes(adapter)) {
    assert.equal(settings.cut_first_group_n, undefined, `${pairLabel}: cut_first_group_n must be cleared`);
  }
  if (settings.mode !== 'default') {
    assert.ok(fields.mode?.values?.includes(settings.mode), `${pairLabel}: unsupported mode ${settings.mode}`);
  }
  if (adapter === 'brother_ql' || adapter === 'brother_ql2') {
    if (fields.cut_mode?.supported !== false) {
      if (settings.cut_mode === 'after_job') assert.equal(settings.cut_at_end, true, `${pairLabel}: after_job needs cut_at_end=true`);
      if (settings.cut_mode === 'none') assert.equal(settings.cut_at_end, false, `${pairLabel}: none needs cut_at_end=false`);
    } else {
      assert.equal(settings.cut_at_end, undefined, `${pairLabel}: no-cutter QL2 must drop cut_at_end`);
    }
    if (settings.two_color === true) {
      assert.ok(['default', 'standard'].includes(settings.mode), `${pairLabel}: two_color requires standard mode`);
    }
  }
  if (adapter === 'brother_fbpl') {
    if (settings.post_print !== 'full_cutter' || !fields.backfeed_after_cut?.supported) {
      assert.equal(settings.backfeed_after_cut, undefined, `${pairLabel}: backfeed_after_cut must be cleared`);
    }
    if (!fields.fbpl_quality?.supported) {
      assert.equal(settings.fbpl_quality, undefined, `${pairLabel}: fbpl_quality must be cleared`);
    }
    if (!fields.rfid_media?.supported) {
      assert.equal(settings.rfid_media, undefined, `${pairLabel}: rfid_media must be cleared`);
    }
  }
  if (adapter === 'brother_vc500w') {
    assert.equal(settings.cut_mode, 'each_label', `${pairLabel}: VC-500W cut_mode`);
    assert.equal(settings.collate, true, `${pairLabel}: VC-500W collate must be true`);
    for (const key of OPTIONAL_SETTING_KEYS) {
      assert.equal(settings[key], undefined, `${pairLabel}: VC-500W must drop ${key}`);
    }
  } else {
    const forCheck = structuredClone(settings);
    for (const key of COLOR_KEYS) delete forCheck[key];
    const conflicts = printSettingConflicts(forCheck, targetCap);
    assert.deepEqual(conflicts, [], `${pairLabel}: unexpected conflicts ${JSON.stringify(conflicts)}`);
  }
}

test('7×7 全原生家族互切：切机后不含目标不支持的专有选项且无组合冲突', () => {
  const families = Object.keys(ALL_CAPABILITIES);
  assert.equal(families.length, 7);
  for (const from of families) {
    for (const to of families) {
      const adapted = adaptPrintSettings(SOURCE_PRESETS[from], ALL_CAPABILITIES[to]);
      assertNoUnsupportedFields(adapted.settings, ALL_CAPABILITIES[to], `${from} -> ${to}`);
    }
  }
});

test('同家族受限机型/耗材切换：无切刀 QL2、非 RFID FBPL、FBPL post_print 切换、PT PVC->覆膜 均无残留', () => {
  // QL-2150NWB -> no-cutter QL-2010
  const ql2NoCut = structuredClone(ALL_CAPABILITIES.brother_ql2);
  ql2NoCut.model = 'QL-2010';
  ql2NoCut.fields.cut_mode = { supported: false, values: ['none'] };
  ql2NoCut.fields.cut_every_n = { supported: false, min: 1, max: 99 };
  ql2NoCut.fields.cut_at_end = { supported: false };
  assertNoUnsupportedFields(
    adaptPrintSettings(SOURCE_PRESETS.brother_ql2, ql2NoCut).settings,
    ql2NoCut,
    'ql2 -> ql2(no-cutter)',
  );

  // FBPL full_cutter + backfeed_after_cut:true -> coordinate post_print=tear_on must DELETE backfeed_after_cut
  const fbplCoord = coordinatePrintSettings(
    { ...ALL_CAPABILITIES.brother_fbpl.default_settings, post_print: 'tear_on', cut_mode: 'after_job', backfeed_after_cut: true },
    ALL_CAPABILITIES.brother_fbpl,
    'post_print',
  );
  assert.equal(fbplCoord.settings.backfeed_after_cut, undefined, 'tear_on must delete backfeed_after_cut');
  assert.equal(fbplCoord.settings.cut_mode, 'none');

  // PT PVC (cut_mode=none, half_cut=true, expected_media_type=18) -> PT laminated (expected_media_type=[null,1,3])
  const pvcSettings = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'none', half_cut: true, expected_media_type: 18 };
  const pvcToLam = adaptPrintSettings(pvcSettings, ALL_CAPABILITIES.brother_raster);
  assertNoUnsupportedFields(pvcToLam.settings, ALL_CAPABILITIES.brother_raster, 'pt(pvc) -> pt(laminated)');
  assert.ok(!(pvcToLam.settings.cut_mode === 'none' && !pvcToLam.settings.chain_print && pvcToLam.settings.half_cut));

  // vendorFields covers VC-500W and QL/QL2 bicolor fields
  assert.deepEqual(vendorFields(ALL_CAPABILITIES.brother_vc500w), { vendor: 'Brother', only: ['brightness', 'color_balance'] });
  assert.ok(vendorFields(ALL_CAPABILITIES.brother_ql).only.includes('two_color'));
  assert.ok(vendorFields(ALL_CAPABILITIES.brother_ql).only.includes('bicolor_dither'));
});
