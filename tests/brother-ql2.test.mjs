import assert from 'node:assert/strict';
import test from 'node:test';
import { isNative, reportedWidth, setModels, supportsPrintPool } from '../web/app-common.js';
import { auditActionLabel } from '../web/audit-format.js';
import { formatModelWidths } from '../web/catalog-filter.js';
import { pageCutStatus } from '../web/editor-native-print.js';
import { deviceMarginSpec } from '../web/editor-page.js';
import { adaptPrintSettings, applyCutUiToSettings, coordinatePrintSettings, cutUiCapabilities, cutUiFromSettings } from '../web/print-coordination.js';
import { poolPeerReason } from '../web/print-pool.js';
import { defaultPrintSettings, normalizePrintSettings, printProfile, printSettingsSummary, validatePrintSettings } from '../web/print-settings.js';
import { printerMediaSizeText } from '../web/printer-linkage.js';

const QL2_2150_CAP = {
  adapter: 'brother_ql2',
  model: 'QL-2150NWB',
  native: true,
  ql2_hardware: {
    head_pins: 720,
    head_dpi: 300,
    standard_feed: { feed_dpi: 300, total_length_dots: [150, 11811], margin_dots: [35, 1500] },
    high_res_feed: { feed_dpi: 600, total_length_dots: [300, 23622], margin_dots: [70, 3000] },
    cutter: { auto_cut: true, cut_every_max: 99 },
  },
  default_settings: { ...defaultPrintSettings(), mode: 'standard', density: null, cut_mode: 'each_label', media_code: '62', cut_at_end: true },
  modes: [
    {
      id: 'standard', label: '标准', feed_dpi: 300, head_dpi: 300, printable_height_points: 697,
      min_length_dots: 80, max_length_dots: 11741, total_max_length_dots: 11811,
      margin_dots: 35, min_margin_dots: 35, max_margin_dots: 1500, actual_margin_mm: 2.963,
      tape_width_mm: 62, cross_min_margin_mm: 1.016, media_code: '62', media_shape: 'continuous',
    },
    {
      id: 'high_resolution', label: '高分辨率', feed_dpi: 600, head_dpi: 300, printable_height_points: 697,
      min_length_dots: 160, max_length_dots: 20000, total_max_length_dots: 23622,
      margin_dots: 70, min_margin_dots: 70, max_margin_dots: 3000, actual_margin_mm: 2.963,
      tape_width_mm: 62, cross_min_margin_mm: 1.016, media_code: '62', media_shape: 'continuous',
    },
  ],
  fields: {
    mode: { supported: true, values: ['standard', 'high_quality', 'high_resolution'] },
    density: { supported: true, optional: true, min: -5, max: 5, step: 1 },
    cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
    cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
    cut_at_end: { supported: true },
    custom_record: { supported: true, max_bytes: 64 },
    two_color: { supported: false },
    margin_mm: { supported: true, adjustable: true, min: 2.963, max: 127 },
    mirror: { supported: true },
    reverse_order: { supported: true },
    collate: { supported: true },
    media_code: {
      supported: true,
      locked: false,
      values: [
        { code: '62', name: '62 mm', kind: 'continuous', kind_label: '连续卷', shape: 'continuous', width_mm: 62, length_mm: null, printable_pins: 697, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0 },
        { code: '29x90', name: '29×90 mm', kind: 'die_cut', kind_label: '模切标签', shape: 'rectangular', width_mm: 29, length_mm: 90, printable_pins: 307, printable_length_dots_300: 993, width_offset_dots: 18, length_offset_dots: 35 },
        { code: '12dia', name: 'Ø12 mm', kind: 'die_cut', kind_label: '模切标签', shape: 'round', width_mm: 12, length_mm: 12, printable_pins: 95, printable_length_dots_300: 95, width_offset_dots: 24, length_offset_dots: 24 },
      ],
    },
  },
};

const QL2_2010_CAP = {
  ...QL2_2150_CAP,
  model: 'QL-2010',
  ql2_hardware: { ...QL2_2150_CAP.ql2_hardware, high_res_feed: null, cutter: { auto_cut: false, cut_every_max: 0 } },
  default_settings: { ...defaultPrintSettings(), mode: 'standard', density: null, cut_mode: 'none', media_code: '62' },
  modes: [QL2_2150_CAP.modes[0]],
  fields: {
    ...QL2_2150_CAP.fields,
    mode: { supported: true, values: ['standard', 'high_quality'] },
    cut_mode: { supported: false, values: ['none'] },
    cut_every_n: { supported: false, min: 1, max: 0, step: 1 },
    cut_at_end: { supported: false },
  },
};

const QL2_4150_CAP = {
  ...QL2_2150_CAP,
  model: 'QL-4150NWB',
  ql2_hardware: {
    head_pins: 1280,
    head_dpi: 300,
    standard_feed: { feed_dpi: 300, total_length_dots: [300, 35433], margin_dots: [35, 1500] },
    high_res_feed: null,
    cutter: { auto_cut: true, cut_every_max: 99 },
  },
  default_settings: { ...defaultPrintSettings(), mode: 'standard', density: null, cut_mode: 'each_label', media_code: '103.6', cut_at_end: true },
  modes: [{
    id: 'standard', label: '标准', feed_dpi: 300, head_dpi: 300, printable_height_points: 1200,
    min_length_dots: 230, max_length_dots: 20000, total_max_length_dots: 35433,
    margin_dots: 35, min_margin_dots: 35, max_margin_dots: 1500, actual_margin_mm: 2.963,
    tape_width_mm: 103.6, cross_min_margin_mm: 2.032, media_code: '103.6', media_shape: 'continuous',
  }],
  fields: {
    ...QL2_2150_CAP.fields,
    mode: { supported: true, values: ['standard', 'high_quality'] },
    media_code: {
      supported: true,
      locked: false,
      values: [
        { code: '62', name: '62 mm', kind: 'continuous', kind_label: '连续卷', shape: 'continuous', width_mm: 62, length_mm: null, printable_pins: 696, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0 },
        { code: '103.6', name: '103.6 mm', kind: 'continuous', kind_label: '连续卷', shape: 'continuous', width_mm: 103.6, length_mm: null, printable_pins: 1200, printable_length_dots_300: null, width_offset_dots: 24, length_offset_dots: 0 },
      ],
    },
  },
};

test('brother_ql2 is native with multi-device pool disabled and clean catalogue/audit text', () => {
  const ql2 = { id: 'q2', adapter: 'brother_ql2', model: 'QL-2150NWB', enabled: true };
  assert.equal(isNative(ql2), true);
  assert.equal(supportsPrintPool(ql2), false);
  assert.equal(poolPeerReason(ql2, ql2), '不支持打印池');

  const w = formatModelWidths({ native: true, widths: [12, 62, 104], widths_mm: [12, 62, 103.6], media_model: 'ql2_roll' }, (m, width) => String(width === 104 ? 103.6 : width));
  assert.equal(w.note, '含模切');
  assert.equal(auditActionLabel('printer.cancel_job'), '取消打印');
  assert.equal(pageCutStatus({ cut_after: true, half_cut_after: false }).label, '全切');
  assert.equal(pageCutStatus({ cut_after: false, half_cut_after: false }).label, '不切割');
});

test('QL2 exact pixel geometry locks die-cut dimensions & margin=0 and distinguishes 720-pin vs 1280-pin', () => {
  const p62 = printProfile(QL2_2150_CAP, { ...defaultPrintSettings(), mode: 'standard', media_code: '62' });
  assert.equal(p62.printable_height_points, 697);
  assert.equal(p62.total_max_length_dots, 11811);

  const dieSettings = normalizePrintSettings({ ...defaultPrintSettings(), mode: 'standard', media_code: '29x90', cut_mode: 'each_label', cut_at_end: true });
  const pDie = printProfile(QL2_2150_CAP, dieSettings);
  assert.equal(pDie.printable_height_points, 307);
  assert.equal(pDie.min_length_dots, 993);
  assert.equal(pDie.max_length_dots, 993);
  assert.equal(pDie.margin_dots, 0);

  const pDieHi = printProfile(QL2_2150_CAP, { ...dieSettings, mode: 'high_resolution' });
  assert.equal(pDieHi.feed_dpi, 600);
  assert.equal(pDieHi.min_length_dots, 1986);
  assert.equal(pDieHi.max_length_dots, 1986);

  const dieCap = { ...QL2_2150_CAP, fields: { ...QL2_2150_CAP.fields, margin_mm: { supported: false, adjustable: false, fixed: 0, min: 0, max: 0 } } };
  const spec = deviceMarginSpec(dieCap, pDie);
  assert.equal(spec.fixedLength, true);
  assert.equal(spec.adjustable, false);
  assert.equal(spec.minDeviceMm, 0);
  assert.throws(() => validatePrintSettings({ ...dieSettings, margin_mm: 3 }, dieCap), /模切标签边距固定为 0/);

  const pRound = printProfile(QL2_2150_CAP, { ...defaultPrintSettings(), mode: 'standard', media_code: '12dia' });
  assert.equal(pRound.printable_height_points, 95);
  assert.equal(pRound.min_length_dots, 95);
  assert.equal(pRound.media_shape, 'round');
  assert.equal(pRound.center_hole_no_print_mm, null);

  const p1036 = printProfile(QL2_4150_CAP, { ...defaultPrintSettings(), mode: 'standard', media_code: '103.6' });
  assert.equal(p1036.printable_height_points, 1200);
  assert.equal(p1036.total_max_length_dots, 35433);
  assert.equal(p1036.max_length_dots, 20000);
});

test('QL-2010 hides/disables auto-cutter, custom_record validates UTF-8 64B and strips on adapter switch', () => {
  const fromCutter = normalizePrintSettings({ ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true, density: 3, custom_record: 'BATCH-01' });
  const adapted = adaptPrintSettings(fromCutter, QL2_2010_CAP);
  assert.equal(adapted.settings.cut_mode, 'none');
  assert.equal(adapted.settings.cut_at_end, undefined);
  assert.equal(adapted.settings.density, 3);
  assert.equal(adapted.settings.custom_record, 'BATCH-01');
  assert.deepEqual(cutUiCapabilities(QL2_2010_CAP).styles, ['none']);
  assert.equal(cutUiFromSettings(adapted.settings, QL2_2010_CAP).style, 'none');
  assert.equal(applyCutUiToSettings(adapted.settings, QL2_2010_CAP, { style: 'full', endCut: true }).settings.cut_mode, 'none');

  assert.throws(() => validatePrintSettings({ ...adapted.settings, cut_mode: 'each_label' }, QL2_2010_CAP), /不支持/);
  assert.throws(() => validatePrintSettings({ ...adapted.settings, custom_record: '中'.repeat(22) }, QL2_2010_CAP), /自定义记录/);
  assert.ok(printSettingsSummary(adapted.settings, QL2_2010_CAP).includes('记录 BATCH-01'));

  // Switching to Brother PT strips custom_record & media_code cleanly.
  const ptCap = {
    adapter: 'brother_raster', model: 'PT-P950NW', native: true,
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' },
    fields: { mode: { values: ['standard'] }, cut_mode: { values: ['each_label', 'after_job', 'none'] } },
  };
  const toPt = adaptPrintSettings(adapted.settings, ptCap);
  assert.equal(toPt.settings.custom_record, undefined);
  assert.equal(toPt.settings.media_code, undefined);
});

test('QL2 reportedWidth and media display text work for continuous & die-cut', () => {
  setModels([
    { adapter: 'brother_ql2', model: 'QL-4150NWB', widths: [12, 29, 38, 50, 54, 62, 104], widths_mm: [12, 29, 38, 50, 54, 62, 103.6] },
  ]);
  const contPrinter = { adapter: 'brother_ql2', model: 'QL-4150NWB', capabilities: { loaded_media: { kind: 'continuous', width_mm: 103.6, display_name: '连续卷 103.6 mm' } } };
  const diePrinter = { adapter: 'brother_ql2', model: 'QL-4150NWB', capabilities: { loaded_media: { kind: 'die_cut', width_mm: 29, length_mm: 90, display_name: '模切标签 29×90 mm' } } };
  assert.equal(reportedWidth(contPrinter), 104);
  assert.equal(reportedWidth(diePrinter), null);
  assert.equal(printerMediaSizeText(diePrinter), '29×90 mm');
});

test('F9-1: QL2 手动切换特形模切与连续卷时刷新 label_shape 且不残留上一个规格外形', () => {
  const glassesShape = {
    kind: 'glasses',
    corner_radius_mm: 1.2,
    folds: [{ position_axis: 'feed', position_ratio: 0.5, style: 'fold', invert_back_panel: true }],
  };
  const wristbandShape = {
    kind: 'wristband',
    tails: { leading_mm: 80.01, trailing_mm: 35.98 },
  };
  const priceTagShape = {
    kind: 'price_tag',
    corner_radius_mm: 2.2,
    folds: [{ position_axis: 'feed', position_ratio: 0.5, style: 'fold', invert_back_panel: true }],
    keepout_zones: [{ kind: 'cutout', enforcement: 'warn', rect: { feed_start_mm: 6, feed_end_mm: 16, cross_end_mm: 18 } }],
  };
  const cap = structuredClone(QL2_2150_CAP);
  cap.default_settings.media_code = '35x21glasses';
  cap.modes[0] = {
    ...cap.modes[0],
    media_code: '35x21glasses',
    media_shape: 'glasses',
    label_shape: glassesShape,
    label_width_mm: 35,
    label_length_mm: 21,
  };
  cap.fields.media_code.values = [
    { code: '62', name: '62 mm', kind: 'continuous', shape: 'continuous', label_shape: null, width_mm: 62, length_mm: null, printable_pins: 697, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0 },
    { code: '35x21glasses', name: '35×21 mm 眼镜标签', kind: 'die_cut', shape: 'glasses', label_shape: glassesShape, width_mm: 35, length_mm: 21, printable_pins: 378, printable_length_dots_300: 179, width_offset_dots: 18, length_offset_dots: 34 },
    { code: '25x254wristband', name: '25×254 mm 腕带', kind: 'die_cut', shape: 'wristband', label_shape: wristbandShape, width_mm: 25, length_mm: 254, printable_pins: 253, printable_length_dots_300: 1630, width_offset_dots: 21, length_offset_dots: 945 },
    { code: '57x26pricetag', name: '57×26 mm 价签', kind: 'die_cut', shape: 'price_tag', label_shape: priceTagShape, width_mm: 57, length_mm: 26, printable_pins: 637, printable_length_dots_300: 238, width_offset_dots: 18, length_offset_dots: 34 },
    { code: '29x90', name: '29×90 mm', kind: 'die_cut', shape: 'rectangular', width_mm: 29, length_mm: 90, printable_pins: 307, printable_length_dots_300: 993, width_offset_dots: 18, length_offset_dots: 35 },
  ];

  const toWristband = printProfile(cap, { ...defaultPrintSettings(), mode: 'standard', media_code: '25x254wristband' });
  assert.equal(toWristband.media_shape, 'wristband');
  assert.deepEqual(toWristband.label_shape, wristbandShape);

  const toPriceTag = printProfile(cap, { ...defaultPrintSettings(), mode: 'standard', media_code: '57x26pricetag' });
  assert.equal(toPriceTag.media_shape, 'price_tag');
  assert.deepEqual(toPriceTag.label_shape, priceTagShape);

  const toCont = printProfile(cap, { ...defaultPrintSettings(), mode: 'standard', media_code: '62' });
  assert.equal(toCont.media_shape, 'continuous');
  assert.equal(toCont.label_shape, null);

  // Catalog entry without label_shape must not inherit glasses label_shape from baseProfile.
  const toRectNoShape = printProfile(cap, { ...defaultPrintSettings(), mode: 'standard', media_code: '29x90' });
  assert.equal(toRectNoShape.media_shape, 'rectangular');
  assert.equal(toRectNoShape.label_shape, null);
});

test('F11-1: QL2 模切启动切回连续卷解锁可调边距范围并正确校验与适配', () => {
  const fixed35Mm = 35 * 25.4 / 300;
  const dieCap = structuredClone(QL2_2150_CAP);
  dieCap.default_settings = { ...dieCap.default_settings, media_code: '29x90', margin_mm: 0 };
  dieCap.modes[0] = {
    ...dieCap.modes[0],
    printable_height_points: 307, min_length_dots: 993, max_length_dots: 993, total_max_length_dots: 993,
    margin_dots: 0, min_margin_dots: 0, max_margin_dots: 0, actual_margin_mm: 0,
    tape_width_mm: 29, label_width_mm: 29, label_length_mm: 90, media_code: '29x90', media_shape: 'rectangular',
  };
  dieCap.fields.margin_mm = {
    supported: false, adjustable: false, fixed: 0, min: 0, max: 0,
    continuous_min: fixed35Mm, continuous_max: 127,
    reason: '模切标签边距固定为 0',
  };
  dieCap.fields.media_code.values = dieCap.fields.media_code.values.map((m) => ({
    ...m,
    fixed_margin_dots_300: m.kind === 'die_cut' ? 0 : null,
    fixed_margin_mm: m.kind === 'die_cut' ? 0 : null,
  }));

  const switched = coordinatePrintSettings(
    normalizePrintSettings({ ...dieCap.default_settings, media_code: '62', margin_mm: 0 }),
    dieCap,
    'media_code',
  );
  assert.equal(switched.settings.margin_mm, null);

  const profCont = printProfile(dieCap, { ...switched.settings, margin_mm: 8 });
  assert.equal(profCont.media_shape, 'continuous');
  assert.equal(profCont.min_margin_dots, 35);
  assert.equal(profCont.max_margin_dots, 1500);
  const spec = deviceMarginSpec(dieCap, profCont);
  assert.equal(spec.supported, true);
  assert.equal(spec.adjustable, true);

  assert.doesNotThrow(() => validatePrintSettings({ ...switched.settings, margin_mm: 8 }, dieCap));
  assert.throws(() => validatePrintSettings({ ...switched.settings, margin_mm: 1 }, dieCap), /超出范围/);
  assert.equal(adaptPrintSettings({ ...switched.settings, margin_mm: 8 }, dieCap).settings.margin_mm, 8);
  assert.equal(adaptPrintSettings({ ...switched.settings, margin_mm: 1 }, dieCap).settings.margin_mm, null);
});
