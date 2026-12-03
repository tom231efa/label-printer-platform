import test from 'node:test';
import assert from 'node:assert/strict';
import { coordinatePrintSettings, adaptPrintSettings, vendorFields } from '../web/print-coordination.js';
import { defaultPrintSettings, printSettingConflicts } from '../web/print-settings.js';

// Field tables as src/print_profiles.rs builds them for a tape that allows every cut option.
const common = { mirror: { supported: true }, reverse_order: { supported: true }, collate: { supported: true }, expected_media_type: { supported: true, values: [{ value: null }, { value: 1 }] } };
const brother = { native: true, adapter: 'brother_raster', fields: { ...common,
  mode: { supported: true, values: ['standard', 'high_resolution', 'fast', 'high_quality'] }, density: { supported: false, min: -5, max: 5, step: 1 },
  cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] }, cut_every_n: { supported: true, min: 1, max: 255, step: 1 },
  half_cut: { supported: true }, half_cut_continuous: { supported: false }, half_cut_error_detection: { supported: false }, drop_stop: { supported: false }, chain_print: { supported: true }, special_tape_no_cut: { supported: true },
  margin_mm: { supported: true, min: 14 * 25.4 / 360, max: 127, step: null } } };
const epson = { native: true, adapter: 'epson_labelworks', fields: { ...common,
  mode: { supported: true, values: ['fast', 'medium', 'slow'] }, density: { supported: true, min: -5, max: 5, step: 1 },
  cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] }, cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
  half_cut: { supported: true }, half_cut_continuous: { supported: true }, half_cut_error_detection: { supported: true }, drop_stop: { supported: true }, chain_print: { supported: false }, special_tape_no_cut: { supported: false },
  margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null, reason: '余白由画布留白实现，不增加标签长度' } } };
const settings = (changes = {}) => ({ ...defaultPrintSettings(), ...changes });
const fields = (result) => Object.fromEntries(result.adjusted.map((item) => [item.field, item.to]));
/** Applies one user change the way the panel does and returns the coordinated result. */
const change = (capabilities, before, key, value) => coordinatePrintSettings({ ...settings(before), [key]: value }, capabilities, key);

test('Brother：互斥的切刀选项以最后一次修改为准，结果不再冲突', () => {
  let result = change(brother, { half_cut: true, chain_print: true }, 'special_tape_no_cut', true);
  assert.deepEqual(fields(result), { cut_mode: 'none', half_cut: false, chain_print: false });
  assert.equal(result.settings.special_tape_no_cut, true, '刚改的选项保持不变');
  assert.deepEqual(printSettingConflicts(result.settings, brother), []);

  for (const [key, value] of [['half_cut', true], ['chain_print', true], ['cut_mode', 'each_label']]) {
    result = change(brother, { special_tape_no_cut: true, cut_mode: 'none' }, key, value);
    assert.equal(result.settings.special_tape_no_cut, false, `${key} 打开后禁切让位`);
    assert.equal(result.settings[key], value);
    assert.deepEqual(printSettingConflicts(result.settings, brother), [], key);
  }

  result = change(brother, { cut_mode: 'after_job' }, 'chain_print', true);
  assert.deepEqual(fields(result), { cut_mode: 'each_label' });
  result = change(brother, { chain_print: true }, 'cut_mode', 'after_job');
  assert.deepEqual(fields(result), { chain_print: false });

  result = change(brother, { cut_mode: 'none' }, 'half_cut', true);
  assert.deepEqual(fields(result), { cut_mode: 'each_label' });
  result = change(brother, { half_cut: true }, 'cut_mode', 'none');
  assert.deepEqual(fields(result), { half_cut: false });
  result = change(brother, { half_cut: true, chain_print: true, cut_mode: 'none' }, 'chain_print', false);
  assert.deepEqual(fields(result), { half_cut: false });
  for (const item of [result]) assert.deepEqual(printSettingConflicts(item.settings, brother), []);
});

test('Epson：连续半切带出半切，半切与不切或间隔切互斥', () => {
  let result = change(epson, {}, 'half_cut_continuous', true);
  assert.deepEqual(fields(result), { half_cut: true });
  result = change(epson, { half_cut: true, half_cut_continuous: true }, 'half_cut', false);
  assert.deepEqual(fields(result), { half_cut_continuous: false });
  result = change(epson, { cut_mode: 'none' }, 'half_cut', true);
  assert.deepEqual(fields(result), { cut_mode: 'each_label' });
  result = change(epson, { half_cut: true, half_cut_continuous: true }, 'cut_mode', 'every_n');
  assert.deepEqual(fields(result), { cut_every_n: 2, half_cut: false, half_cut_continuous: false });
  assert.deepEqual(printSettingConflicts(result.settings, epson), []);
  result = change(epson, { cut_mode: 'none' }, 'half_cut_continuous', true);
  assert.deepEqual(fields(result), { half_cut: true, cut_mode: 'each_label' });
  assert.deepEqual(printSettingConflicts(result.settings, epson), []);

  // Drop stop forces cut_mode=each_label and turns off half_cut / half_cut_continuous.
  result = change(epson, { cut_mode: 'after_job', half_cut: true, half_cut_continuous: true }, 'drop_stop', true);
  assert.deepEqual(fields(result), { cut_mode: 'each_label', half_cut: false, half_cut_continuous: false });
  assert.equal(result.settings.drop_stop, true);
  assert.deepEqual(printSettingConflicts(result.settings, epson), []);
  result = change(epson, { cut_mode: 'every_n', cut_every_n: 3 }, 'drop_stop', true);
  assert.deepEqual(fields(result), { cut_mode: 'each_label', cut_every_n: null });
  // Changing cut_mode away from each_label or enabling half_cut turns drop_stop off.
  for (const [key, value] of [['cut_mode', 'after_job'], ['cut_mode', 'none'], ['cut_mode', 'every_n'], ['half_cut', true], ['half_cut_continuous', true]]) {
    result = change(epson, { cut_mode: 'each_label', drop_stop: true }, key, value);
    assert.equal(result.settings.drop_stop, false, `${key}=${value}`);
    assert.deepEqual(printSettingConflicts(result.settings, epson), [], `${key}=${value}`);
  }
});

test('间隔切自动补上间隔，离开间隔切时清除，没有冲突时什么都不改', () => {
  assert.deepEqual(fields(change(brother, {}, 'cut_mode', 'every_n')), { cut_every_n: 2 });
  assert.deepEqual(fields(change(brother, { cut_mode: 'every_n', cut_every_n: 5 }, 'cut_mode', 'each_label')), { cut_every_n: null });
  assert.deepEqual(change(brother, { cut_mode: 'every_n', cut_every_n: 5 }, 'mirror', true).adjusted, []);
  assert.deepEqual(change(epson, {}, 'density', 3).adjusted, []);
  const before = settings({ half_cut: true }), copy = structuredClone(before);
  coordinatePrintSettings(before, brother, 'half_cut');
  assert.deepEqual(before, copy, '不修改传入的对象');
});

test('换到另一家设备时，丢掉它不支持的选项并保持组合有效', () => {
  let result = adaptPrintSettings(settings({ mode: 'high_resolution', chain_print: true, special_tape_no_cut: false, half_cut: true, margin_mm: 5 }), epson);
  assert.deepEqual(fields(result), { chain_print: false, mode: 'default', margin_mm: null });
  assert.equal(result.settings.margin_mm, null, 'Epson 不使用设备进带边距，切机后归为 null');
  assert.equal(adaptPrintSettings(settings({ margin_mm: 0 }), epson).settings.margin_mm, null, 'Epson 历史 0 边距也归为 null');
  assert.deepEqual(printSettingConflicts(result.settings, epson), []);

  result = adaptPrintSettings(settings({ mode: 'slow', density: 3, half_cut: true, half_cut_continuous: true, half_cut_error_detection: true, drop_stop: true, margin_mm: 0.5 }), brother);
  assert.deepEqual(fields(result), { half_cut_continuous: false, half_cut_error_detection: false, drop_stop: false, mode: 'default', density: null, margin_mm: null });
  assert.equal(result.settings.half_cut, true, '两家都有的半切保留');
  assert.deepEqual(printSettingConflicts(result.settings, brother), []);

  // Brother "no cut" has no Epson counterpart: the cut policy stays "none" and nothing contradicts it.
  result = adaptPrintSettings(settings({ special_tape_no_cut: true, cut_mode: 'none' }), epson);
  assert.deepEqual(fields(result), { special_tape_no_cut: false });
  assert.equal(result.settings.cut_mode, 'none');

  const limited = { ...brother, fields: { ...brother.fields, cut_mode: { supported: true, values: ['none'] }, half_cut: { supported: false }, cut_every_n: { supported: false, min: 1, max: 255 } } };
  result = adaptPrintSettings(settings({ cut_mode: 'every_n', cut_every_n: 3, half_cut: true }), limited);
  assert.deepEqual(fields(result), { half_cut: false, cut_mode: 'none', cut_every_n: null });

  // Switching to FLe drops disallowed options, switches to each_label, and keeps only its fixed margin.
  const fixedMargin = 70 * 25.4 / 360;
  const fle = {
    ...brother,
    fields: {
      ...brother.fields,
      mode: { supported: true, values: ['standard'] },
      cut_mode: { supported: true, values: ['each_label'] },
      cut_every_n: { supported: false, min: 1, max: 99, step: 1 },
      half_cut: { supported: false },
      chain_print: { supported: false },
      special_tape_no_cut: { supported: false },
      mirror: { supported: false },
      margin_mm: { supported: false, fixed: fixedMargin, min: fixedMargin, max: fixedMargin, step: null },
    },
  };
  result = adaptPrintSettings(settings({ mode: 'fast', cut_mode: 'none', special_tape_no_cut: true, half_cut: true, chain_print: true, mirror: true, margin_mm: 1.0 }), fle);
  assert.deepEqual(fields(result), { half_cut: false, chain_print: false, special_tape_no_cut: false, mirror: false, mode: 'default', cut_mode: 'each_label', margin_mm: null });
  assert.deepEqual(adaptPrintSettings(settings({ mode: 'standard', cut_mode: 'each_label', margin_mm: fixedMargin }), fle).adjusted, []);
  assert.deepEqual(vendorFields(fle), { vendor: 'Brother', only: [] });

  assert.deepEqual(adaptPrintSettings(settings({ half_cut: true }), brother).adjusted, [], '已经可用的设置不动');
  assert.deepEqual(adaptPrintSettings(settings({ chain_print: true }), { native: false }).adjusted, [], '没有原生能力时不处理');
});

test('厂商专有选项只列出当前设备确实支持的', () => {
  assert.deepEqual(vendorFields(brother), { vendor: 'Brother', only: ['chain_print', 'special_tape_no_cut'] });
  assert.deepEqual(vendorFields(epson), { vendor: 'Epson', only: ['density', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop'] });
  const noHalfCut = { ...epson, fields: { ...epson.fields, half_cut_continuous: { supported: false }, drop_stop: { supported: false } } };
  assert.deepEqual(vendorFields(noHalfCut).only, ['density', 'half_cut_error_detection']);
  assert.deepEqual(vendorFields({ adapter: 'ipp', fields: {} }), { vendor: '', only: [] });
});

test('Brother HG 系列高速与高分辨率按 HG 标签带能力校验，不误按黑字颜色字段拦截', () => {
  const hgCap = {
    ...brother,
    fields: {
      ...brother.fields,
      mode: { supported: true, values: ['standard', 'high_resolution', 'fast'] },
      expected_media_type: { supported: true, values: [{ value: null }, { value: 1 }, { value: 3 }, { value: 9 }] },
    },
    loaded_media: {
      source: 'brother_status',
      media_type: 9,
      tape_color_code: 0,
      text_color_code: 0,
      battery_status: null,
      battery_level_code: 0,
    },
  };
  assert.deepEqual(printSettingConflicts(settings({ mode: 'high_resolution', half_cut: true }), hgCap), []);
  assert.deepEqual(printSettingConflicts(settings({ mode: 'fast' }), hgCap), []);
  const tzLoaded = { ...hgCap, loaded_media: { ...hgCap.loaded_media, media_type: 1 } };
  assert.deepEqual(printSettingConflicts(settings({ mode: 'high_resolution' }), tzLoaded), ['该模式仅限 HG 标签带']);
  assert.deepEqual(printSettingConflicts(settings({ mode: 'standard', half_cut: true }), tzLoaded), []);
});

test('Epson 模切标签对齐在厂商专有字段登记，切机或换连续带时自动清理，范围缩小则归位', () => {
  const epsonDieCut = {
    ...epson,
    fields: {
      ...epson.fields,
      die_cut_width_offset: { supported: true, min: -5, max: 5, step: 1, default: 0 },
      die_cut_length_offset: { supported: true, min: -5, max: 5, step: 1, default: 0 },
    },
  };
  assert.deepEqual(vendorFields(epsonDieCut), {
    vendor: 'Epson',
    only: ['density', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop', 'die_cut_width_offset', 'die_cut_length_offset'],
  });
  assert.deepEqual(vendorFields(epson).only, ['density', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop']);

  // Preserved when valid on Epson die-cut.
  const kept = adaptPrintSettings(settings({ die_cut_width_offset: 2, die_cut_length_offset: -3 }), epsonDieCut);
  assert.equal(kept.settings.die_cut_width_offset, 2);
  assert.equal(kept.settings.die_cut_length_offset, -3);
  assert.deepEqual(kept.adjusted, []);

  // Out-of-range resets to default (0) when bounds narrow.
  const narrow = {
    ...epsonDieCut,
    fields: {
      ...epsonDieCut.fields,
      die_cut_width_offset: { supported: true, min: -2, max: 2, step: 1, default: 0 },
      die_cut_length_offset: { supported: true, min: -2, max: 2, step: 1, default: 0 },
    },
  };
  const clamped = adaptPrintSettings(settings({ die_cut_width_offset: 4, die_cut_length_offset: -2 }), narrow);
  assert.equal(clamped.settings.die_cut_width_offset, 0);
  assert.equal(clamped.settings.die_cut_length_offset, -2);

  // Dropped when switching to Epson continuous tape or Brother.
  const toCont = adaptPrintSettings(settings({ die_cut_width_offset: 2, die_cut_length_offset: -3 }), epson);
  assert.equal(Object.hasOwn(toCont.settings, 'die_cut_width_offset'), false);
  assert.equal(Object.hasOwn(toCont.settings, 'die_cut_length_offset'), false);
  const toBrother = adaptPrintSettings(settings({ die_cut_width_offset: 2, die_cut_length_offset: -3 }), brother);
  assert.equal(Object.hasOwn(toBrother.settings, 'die_cut_width_offset'), false);
  assert.equal(Object.hasOwn(toBrother.settings, 'die_cut_length_offset'), false);
});
