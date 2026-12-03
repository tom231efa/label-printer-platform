import test from 'node:test';
import assert from 'node:assert/strict';
import {
  CUT_STYLES, adaptPrintSettings, applyCutUiToSettings,
  cutUiCapabilities, cutUiEndCutSupport, cutUiFromSettings,
} from '../web/print-coordination.js';
import {
  defaultPrintSettings, printSettingConflicts, validatePrintSettings,
} from '../web/print-settings.js';

const COMMON_FIELDS = {
  mirror: { supported: true },
  reverse_order: { supported: true },
  collate: { supported: true },
  expected_media_type: { supported: true, values: [{ value: null, label: '自动' }, { value: 1, label: '覆膜带' }, { value: 4, label: '12mm布带' }] },
};

function brotherCap(overrides = {}) {
  const baseFields = {
    ...COMMON_FIELDS,
    mode: { supported: true, values: ['standard'] },
    density: { supported: false, min: -5, max: 5, step: 1 },
    cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
    cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
    half_cut: { supported: true },
    half_cut_continuous: { supported: false },
    half_cut_error_detection: { supported: false },
    drop_stop: { supported: false },
    chain_print: { supported: true },
    special_tape_no_cut: { supported: true },
    margin_mm: { supported: true, min: 14 * 25.4 / 360, max: 127, step: null },
  };
  return {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    default_settings: { ...defaultPrintSettings(), mode: 'standard', margin_mm: 14 * 25.4 / 360 },
    modes: [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] }],
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
    ...overrides,
    fields: { ...baseFields, ...(overrides.fields || {}) },
  };
}

function epsonCap(overrides = {}) {
  const baseFields = {
    ...COMMON_FIELDS,
    mode: { supported: true, values: ['fast', 'medium', 'slow'] },
    density: { supported: true, min: -5, max: 5, step: 1 },
    cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
    cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
    half_cut: { supported: true },
    half_cut_continuous: { supported: true },
    half_cut_error_detection: { supported: true },
    drop_stop: { supported: true },
    chain_print: { supported: false },
    special_tape_no_cut: { supported: false },
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null },
  };
  return {
    native: true,
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, margin_mm: null },
    modes: [{ id: 'fast', label: '高速', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811, limitations: [] }],
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
    ...overrides,
    fields: { ...baseFields, ...(overrides.fields || {}) },
  };
}

test('Brother 普通覆膜带：4 种切割方式 × 结束后切断（开/关）全部精确往返且无冲突', () => {
  const cap = brotherCap({ loaded_media: { media_type: 1 } });
  const caps = cutUiCapabilities(cap);
  assert.deepEqual(caps.styles, ['full', 'interval', 'half', 'none']);
  for (const style of CUT_STYLES) assert.equal(caps.endCutFor(style).canToggle, true, style);

  const cases = [
    ['full', true, { cut_mode: 'each_label', cut_every_n: null, half_cut: false, chain_print: false, special_tape_no_cut: false }],
    ['full', false, { cut_mode: 'each_label', cut_every_n: null, half_cut: false, chain_print: true, special_tape_no_cut: false }],
    ['interval', true, { cut_mode: 'every_n', cut_every_n: 4, half_cut: false, chain_print: false, special_tape_no_cut: false }],
    ['interval', false, { cut_mode: 'every_n', cut_every_n: 4, half_cut: false, chain_print: true, special_tape_no_cut: false }],
    ['half', true, { cut_mode: 'after_job', cut_every_n: null, half_cut: true, chain_print: false, special_tape_no_cut: false }],
    ['half', false, { cut_mode: 'none', cut_every_n: null, half_cut: true, chain_print: true, special_tape_no_cut: false }],
    ['none', true, { cut_mode: 'after_job', cut_every_n: null, half_cut: false, chain_print: false, special_tape_no_cut: false }],
    ['none', false, { cut_mode: 'none', cut_every_n: null, half_cut: false, chain_print: true, special_tape_no_cut: false }],
  ];
  for (const [style, endCut, expected] of cases) {
    const base = { ...defaultPrintSettings(), mode: 'standard', expected_media_type: 1 };
    const { settings, ui } = applyCutUiToSettings(base, cap, { style, endCut, everyN: style === 'interval' ? 4 : undefined });
    assert.deepEqual(ui, { style, endCut }, `${style}/${endCut}`);
    for (const [key, val] of Object.entries(expected)) assert.equal(settings[key], val, `${style}/${endCut}.${key}`);
    assert.deepEqual(printSettingConflicts(settings, cap), [], `${style}/${endCut} no conflicts`);
    assert.doesNotThrow(() => validatePrintSettings(settings, cap), `${style}/${endCut} validates`);
    assert.deepEqual(cutUiFromSettings(settings, cap), { style, endCut, exact: true }, `${style}/${endCut} roundtrip`);
  }
});

test('Brother 耗材能力约束：非覆膜/FlexID 隐藏半切，布带/缎带/热缩管仅剩不切割，FLe 仅剩全切', () => {
  const noHalf = brotherCap({ loaded_media: { media_type: 3 }, fields: { half_cut: { supported: false } } });
  assert.deepEqual(cutUiCapabilities(noHalf).styles, ['full', 'interval', 'none']);
  assert.equal(cutUiEndCutSupport(noHalf, 'full').canToggle, true);

  for (const mediaType of [4, 17, 21, 23]) {
    const scissors = brotherCap({
      loaded_media: { media_type: mediaType },
      fields: {
        cut_mode: { supported: true, values: ['none'] },
        cut_every_n: { supported: false, min: 1, max: 99, step: 1 },
        half_cut: { supported: false },
        chain_print: { supported: false },
        special_tape_no_cut: { supported: true },
        expected_media_type: { supported: true, values: [{ value: mediaType, label: '特殊带' }] },
      },
    });
    const caps = cutUiCapabilities(scissors);
    assert.deepEqual(caps.styles, ['none'], `media ${mediaType}`);
    assert.equal(caps.endCutFor('none').canToggle, false, `media ${mediaType} hides end-cut toggle`);
    const mapped = applyCutUiToSettings({ ...defaultPrintSettings(), mode: 'standard', expected_media_type: mediaType }, scissors, { style: 'none', endCut: true });
    assert.equal(mapped.ui.endCut, false);
    assert.equal(mapped.settings.cut_mode, 'none');
    assert.equal(mapped.settings.special_tape_no_cut, true);
    assert.equal(mapped.settings.chain_print, false);
    assert.equal(mapped.settings.half_cut, false);
    assert.doesNotThrow(() => validatePrintSettings(mapped.settings, scissors));
    assert.deepEqual(cutUiFromSettings(mapped.settings, scissors), { style: 'none', endCut: false, exact: true });
  }

  const fle = brotherCap({
    loaded_media: { media_type: 19 },
    fields: {
      cut_mode: { supported: true, values: ['each_label'] },
      cut_every_n: { supported: false, min: 1, max: 99, step: 1 },
      half_cut: { supported: false },
      chain_print: { supported: false },
      special_tape_no_cut: { supported: false },
      mirror: { supported: false },
      expected_media_type: { supported: true, values: [{ value: 19, label: 'FLe' }] },
    },
  });
  const fleCaps = cutUiCapabilities(fle);
  assert.deepEqual(fleCaps.styles, ['full']);
  assert.equal(fleCaps.endCutFor('full').canToggle, false);
  const fleMapped = applyCutUiToSettings({ ...defaultPrintSettings(), mode: 'standard', expected_media_type: 19 }, fle, { style: 'full', endCut: false });
  assert.equal(fleMapped.ui.endCut, true);
  assert.equal(fleMapped.settings.cut_mode, 'each_label');
  assert.equal(fleMapped.settings.chain_print, false);
  assert.doesNotThrow(() => validatePrintSettings(fleMapped.settings, fle));
});

test('Epson 映射与能力约束：CL4/CL3 半切、仅不切割可切换结束后切断、drop_stop 联动与丝带禁切', () => {
  const cl4 = epsonCap();
  const caps = cutUiCapabilities(cl4);
  assert.deepEqual(caps.styles, ['full', 'interval', 'half', 'none']);
  assert.equal(caps.endCutFor('full').canToggle, false, 'Epson 全切无法表达末张不切');
  assert.equal(caps.endCutFor('interval').canToggle, false, 'Epson 间隔切无法表达末张不切');
  assert.equal(caps.endCutFor('half').canToggle, false, 'Epson 半切无法表达末张不切');
  assert.equal(caps.endCutFor('none').canToggle, true, 'Epson 不切割可切换结束后切断');

  const cases = [
    ['full', true, { cut_mode: 'each_label', cut_every_n: null, half_cut: false, half_cut_continuous: false, chain_print: false, special_tape_no_cut: false }],
    ['interval', true, { cut_mode: 'every_n', cut_every_n: 5, half_cut: false, half_cut_continuous: false, drop_stop: false }],
    ['half', true, { cut_mode: 'after_job', cut_every_n: null, half_cut: true, half_cut_continuous: true, drop_stop: false }],
    ['none', true, { cut_mode: 'after_job', cut_every_n: null, half_cut: false, half_cut_continuous: false, drop_stop: false }],
    ['none', false, { cut_mode: 'none', cut_every_n: null, half_cut: false, half_cut_continuous: false, drop_stop: false }],
  ];
  for (const [style, endCut, expected] of cases) {
    const base = { ...defaultPrintSettings(), mode: 'fast', density: 0, drop_stop: true };
    const { settings, ui } = applyCutUiToSettings(base, cl4, { style, endCut, everyN: style === 'interval' ? 5 : undefined });
    assert.deepEqual(ui, { style, endCut }, `CL4 ${style}/${endCut}`);
    for (const [key, val] of Object.entries(expected)) assert.equal(settings[key], val, `CL4 ${style}/${endCut}.${key}`);
    if (style === 'full') assert.equal(settings.drop_stop, true, '全切保留 drop_stop');
    assert.deepEqual(printSettingConflicts(settings, cl4), [], `CL4 ${style}/${endCut} no conflicts`);
    assert.doesNotThrow(() => validatePrintSettings(settings, cl4), `CL4 ${style}/${endCut} validates`);
    assert.deepEqual(cutUiFromSettings(settings, cl4), { style, endCut, exact: true }, `CL4 ${style}/${endCut} roundtrip`);
  }

  // Command Level 3 (e.g. LW-1000P): half_cut supported, half_cut_continuous unsupported.
  const cl3 = epsonCap({ model: 'LW-1000P', fields: { half_cut_continuous: { supported: false }, half_cut_error_detection: { supported: false }, drop_stop: { supported: false } } });
  const cl3Half = applyCutUiToSettings({ ...defaultPrintSettings(), mode: 'fast', density: 0 }, cl3, { style: 'half', endCut: true });
  assert.equal(cl3Half.settings.cut_mode, 'after_job');
  assert.equal(cl3Half.settings.half_cut, true);
  assert.equal(cl3Half.settings.half_cut_continuous, false);
  assert.doesNotThrow(() => validatePrintSettings(cl3Half.settings, cl3));
  assert.deepEqual(cutUiFromSettings(cl3Half.settings, cl3), { style: 'half', endCut: true, exact: true });

  // 36 mm TO 0x80 or half-cut forbidden: no 'half' option.
  const noHalf = epsonCap({ fields: { half_cut: { supported: false }, half_cut_continuous: { supported: false } } });
  assert.deepEqual(cutUiCapabilities(noHalf).styles, ['full', 'interval', 'none']);

  // Ribbon / iron-on (manual_cut_only): only 'none', toggle hidden.
  const ribbon = epsonCap({
    loaded_media: { media_type: 146 },
    material_constraints: { manual_cut_only: true },
    fields: {
      cut_mode: { supported: true, values: ['none'] },
      cut_every_n: { supported: false, min: 1, max: 1000, step: 1 },
      half_cut: { supported: false },
      half_cut_continuous: { supported: false },
      drop_stop: { supported: false },
      expected_media_type: { supported: true, values: [{ value: 146, label: '12mm丝带' }] },
    },
  });
  assert.deepEqual(cutUiCapabilities(ribbon).styles, ['none']);
  assert.equal(cutUiEndCutSupport(ribbon, 'none').canToggle, false);
  const ribbonMapped = applyCutUiToSettings({ ...defaultPrintSettings(), mode: 'fast', density: 0, expected_media_type: 146 }, ribbon, { style: 'none', endCut: true });
  assert.equal(ribbonMapped.ui.endCut, false);
  assert.equal(ribbonMapped.settings.cut_mode, 'none');
  assert.doesNotThrow(() => validatePrintSettings(ribbonMapped.settings, ribbon));
});

test('旧草稿、驱动默认与冲突组合反向归并确定，且跨厂商换机无冲突', () => {
  const bCap = brotherCap();
  const eCap = epsonCap();
  const base = defaultPrintSettings();

  assert.deepEqual(cutUiFromSettings(base, bCap), { style: 'full', endCut: true, exact: true });
  assert.deepEqual(cutUiFromSettings(base, eCap), { style: 'full', endCut: true, exact: true });

  // Brother driver_default (each_label + half_cut) -> merges cleanly to full, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'each_label', half_cut: true }, bCap), { style: 'full', endCut: true, exact: false });
  // Brother legacy every_n + half_cut + chain_print -> interval, endCut=false, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'every_n', cut_every_n: 3, half_cut: true, chain_print: true }, bCap), { style: 'interval', endCut: false, exact: false });
  // Brother contradictory after_job + chain_print -> none/half with endCut=false, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'after_job', chain_print: true }, bCap), { style: 'none', endCut: false, exact: false });
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'after_job', half_cut: true, chain_print: true }, bCap), { style: 'half', endCut: false, exact: false });
  // Brother invalid none + half_cut without chain -> half, endCut=false, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'none', half_cut: true, chain_print: false }, bCap), { style: 'half', endCut: false, exact: false });
  // Brother stale special_tape_no_cut=true with cut_mode='each_label' -> none, endCut=false, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'each_label', special_tape_no_cut: true }, bCap), { style: 'none', endCut: false, exact: false });

  // Epson legacy each_label + half_cut -> full, endCut=true, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'each_label', half_cut: true }, eCap), { style: 'full', endCut: true, exact: false });
  // Epson legacy after_job + half_cut + half_cut_continuous=false on CL4 -> half, endCut=true, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'after_job', half_cut: true, half_cut_continuous: false }, eCap), { style: 'half', endCut: true, exact: false });
  // Epson invalid none + half_cut -> none, endCut=false, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'none', half_cut: true }, eCap), { style: 'none', endCut: false, exact: false });
  // Epson invalid every_n + half_cut -> interval, endCut=true, exact=false.
  assert.deepEqual(cutUiFromSettings({ ...base, cut_mode: 'every_n', cut_every_n: 2, half_cut: true }, eCap), { style: 'interval', endCut: true, exact: false });

  // Cross-vendor adapt: Brother half-cut + chain (cut_mode=none, half_cut=true, chain_print=true) -> Epson normal tape promotes to after_job + half_cut without conflict.
  const adapted = adaptPrintSettings({ ...base, cut_mode: 'none', half_cut: true, chain_print: true }, eCap);
  assert.equal(adapted.settings.chain_print, false);
  assert.equal(adapted.settings.half_cut, true);
  assert.equal(adapted.settings.cut_mode, 'after_job');
  assert.deepEqual(printSettingConflicts(adapted.settings, eCap), []);
});
