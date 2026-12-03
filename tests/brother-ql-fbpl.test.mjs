import assert from 'node:assert/strict';
import test from 'node:test';
import { isNative, reportedWidth, setModels, supportsPrintPool } from '../web/app-common.js';
import { nativePieceGeometry } from '../web/design-match.js';
import { rasterGeometry } from '../web/editor-canvas.js';
import { applyDevicePaper, deviceMarginSpec, prepareOutputDocument } from '../web/editor-page.js';
import { poolPeerReason } from '../web/print-pool.js';
import { adaptPrintSettings, applyCutUiToSettings, coordinatePrintSettings, cutUiCapabilities, cutUiFromSettings } from '../web/print-coordination.js';
import { defaultPrintSettings, normalizePrintSettings, printProfile, printSettingsSummary, validatePrintSettings } from '../web/print-settings.js';
import { fbplBitmapDimensions, renderFbplControls } from '../web/print-settings-brother.js';
import { renderQlMarginControl } from '../web/print-settings-ql2.js';
import { formatMarginMmDisplay } from '../web/printer-linkage.js';
import { nativeImageSize } from '../web/quick-print.js';

const QL_CAP = {
  adapter: 'brother_ql',
  model: 'QL-820NWB',
  native: true,
  default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', media_code: '62', cut_at_end: true },
  modes: [{
    id: 'standard', label: '标准', feed_dpi: 300, head_dpi: 300, printable_height_points: 696,
    min_length_dots: 150, max_length_dots: 11741, total_max_length_dots: 11811,
    margin_dots: 35, min_margin_dots: 35, max_margin_dots: 1500, actual_margin_mm: 2.963,
    tape_width_mm: 62, cross_min_margin_mm: 1.5, media_code: '62', media_shape: 'continuous',
  }],
  fields: {
    mode: { supported: true, values: ['standard', 'high_quality', 'high_resolution'] },
    density: { supported: false },
    cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
    cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
    cut_at_end: { supported: true },
    margin_mm: { supported: true, adjustable: true, min: 2.963, max: 127 },
    mirror: { supported: true },
    reverse_order: { supported: true },
    collate: { supported: true },
    media_code: {
      supported: true,
      locked: false,
      values: [
        { code: '62', name: '62 mm', kind: 'continuous', kind_label: 'DK 连续卷', shape: 'continuous', width_mm: 62, length_mm: null, printable_pins: 696, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0 },
        { code: '29x90', name: '29×90 mm', kind: 'die_cut', kind_label: 'DK 模切标签', shape: 'rectangle', width_mm: 29, length_mm: 90, printable_pins: 306, printable_length_dots_300: 991, width_offset_dots: 18, length_offset_dots: 36 },
        { code: '58dia', name: 'Ø58 mm', kind: 'die_cut', kind_label: 'DK 模切标签', shape: 'round', width_mm: 58, length_mm: 58, printable_pins: 618, printable_length_dots_300: 618, width_offset_dots: 34, length_offset_dots: 34, center_hole_no_print_mm: 22 },
      ],
    },
  },
};

const FBPL_TD4750R_CAP = {
  adapter: 'brother_fbpl',
  model: 'TD-4750TNWBR',
  native: true,
  persistent_settings_note: '纸张尺寸、感测方式与出纸设置会写入打印机，本平台每次打印均显式下发。',
  size_bounds: { min_width_mm: 15, max_width_mm: 105.7, min_length_mm: 10, max_length_mm: 2540 },
  default_settings: {
    ...defaultPrintSettings(), mode: 'standard', density: 8, cut_mode: 'none',
    label_width_mm: 50, label_length_mm: 30, media_sense: 'gap', gap_mm: 2, gap_offset_mm: 0,
    speed_ips: '4', rotate_180: false, thermal_mode: 'direct_thermal', post_print: 'tear_on', rfid_media: false,
  },
  modes: [{
    id: 'standard', label: '标准', feed_dpi: 300, head_dpi: 300, upright_bitmap: true, dots_per_mm: 12,
    printable_height_points: 600, min_length_dots: 360, max_length_dots: 360, total_max_length_dots: 360,
    label_width_mm: 50, label_length_mm: 30, max_bitmap_width_dots: 600, max_bitmap_height_dots: 360,
  }],
  fields: {
    mode: { supported: false, values: ['standard'] },
    density: { supported: true, min: 0, max: 15, step: 1 },
    cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n'] },
    cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
    mirror: { supported: true },
    reverse_order: { supported: true },
    collate: { supported: true },
    label_width_mm: { supported: true, min: 15, max: 105.7, confirmed: true },
    label_length_mm: { supported: true, min: 10, max: 2540 },
    media_sense: { supported: true, values: ['continuous', 'gap', 'black_mark'] },
    gap_mm: { supported: true, min: 0.1, max: 25.4, step: 0.1 },
    gap_offset_mm: { supported: true, min: 0, max: 2540, step: 0.1 },
    speed_ips: { supported: true, values: ['2', '3', '4', '6'] },
    rotate_180: { supported: true },
    thermal_mode: { supported: true, values: ['direct_thermal', 'thermal_transfer'] },
    post_print: { supported: true, values: ['tear_on', 'tear_off', 'peel', 'full_cutter', 'partial_cutter'] },
    backfeed_after_cut: { supported: true },
    fbpl_quality: { supported: false, values: [] },
    rfid_media: { supported: true },
  },
};

test('isNative and supportsPrintPool include QL/FBPL as native while disabling multi-device pools', () => {
  const pt = { id: 'p1', adapter: 'brother_raster', model: 'PT-P950NW', enabled: true };
  const ql = { id: 'q1', adapter: 'brother_ql', model: 'QL-820NWB', enabled: true };
  const fbpl = { id: 'f1', adapter: 'brother_fbpl', model: 'TD-4520TN', enabled: true };
  assert.equal(isNative(ql), true);
  assert.equal(isNative(fbpl), true);
  assert.equal(supportsPrintPool(pt), true);
  assert.equal(supportsPrintPool(ql), false);
  assert.equal(supportsPrintPool(fbpl), false);
  assert.equal(poolPeerReason(ql, ql), '不支持打印池');
  assert.equal(poolPeerReason(fbpl, fbpl), '不支持打印池');
  assert.equal(poolPeerReason(pt, ql), '不支持打印池');
});

test('QL die-cut locks fixed dimensions and margin=0, preserves round 58dia center no-print zone, and maps cut_at_end', () => {
  const dieSettings = normalizePrintSettings({ ...defaultPrintSettings(), mode: 'standard', media_code: '29x90', cut_mode: 'each_label', cut_at_end: false });
  const prof = printProfile(QL_CAP, dieSettings);
  assert.equal(prof.printable_height_points, 306);
  assert.equal(prof.min_length_dots, 991);
  assert.equal(prof.max_length_dots, 991);
  assert.equal(prof.min_margin_dots, 0);

  const dieCap = { ...QL_CAP, fields: { ...QL_CAP.fields, margin_mm: { supported: false, adjustable: false, fixed: 0, min: 0, max: 0 } } };
  const spec = deviceMarginSpec(dieCap, prof);
  assert.equal(spec.fixedLength, true);
  assert.equal(spec.adjustable, false);
  assert.equal(spec.minDeviceMm, 0);
  assert.throws(() => validatePrintSettings({ ...dieSettings, margin_mm: 3 }, dieCap), /模切标签边距固定为 0/);

  const roundProf = printProfile(QL_CAP, { ...defaultPrintSettings(), mode: 'standard', media_code: '58dia' });
  assert.equal(roundProf.media_shape, 'round');
  assert.equal(roundProf.center_hole_no_print_mm, 22);

  const cutCaps = cutUiCapabilities(QL_CAP);
  assert.deepEqual(cutCaps.styles, ['full', 'interval', 'none']);
  assert.equal(cutUiFromSettings(dieSettings, QL_CAP).endCut, false);
  const applied = applyCutUiToSettings(dieSettings, QL_CAP, { style: 'interval', endCut: true, everyN: 3 });
  assert.equal(applied.settings.cut_mode, 'every_n');
  assert.equal(applied.settings.cut_every_n, 3);
  assert.equal(applied.settings.cut_at_end, true);
});

test('FBPL upright bitmap uses integer dots_per_mm truncation, skips portrait rotation, and enforces free-size bounds', () => {
  assert.deepEqual(fbplBitmapDimensions(50, 30, { head_dpi: 203, dots_per_mm: 8 }), { width: 400, height: 240, dots_per_mm: 8 });
  assert.deepEqual(fbplBitmapDimensions(101.6, 50.8, { head_dpi: 203, dots_per_mm: 8 }), { width: 812, height: 406, dots_per_mm: 8 });
  assert.deepEqual(fbplBitmapDimensions(50, 30, { head_dpi: 300, dots_per_mm: 12 }), { width: 600, height: 360, dots_per_mm: 12 });
  assert.deepEqual(fbplBitmapDimensions(50, 30, { head_dpi: 600, dots_per_mm: 24 }), { width: 1200, height: 720, dots_per_mm: 24 });

  const settings = normalizePrintSettings({
    ...FBPL_TD4750R_CAP.default_settings,
    label_width_mm: 80,
    label_length_mm: 40,
  });
  const prof = printProfile(FBPL_TD4750R_CAP, settings);
  assert.equal(prof.upright_bitmap, true);
  assert.equal(prof.max_bitmap_width_dots, 960);
  assert.equal(prof.max_bitmap_height_dots, 480);

  const doc = { width_mm: 40, height_mm: 80, dpi: 203, orientation: 'portrait', length_mode: 'auto', objects: [] };
  applyDevicePaper(doc, FBPL_TD4750R_CAP, prof, null);
  assert.equal(doc.width_mm, 80);
  assert.equal(doc.height_mm, 40);
  assert.equal(doc.dpi, 300);
  assert.equal(doc.length_mode, 'fixed');

  const geom = rasterGeometry(doc, { feed_dpi: 300, head_dpi: 300, dots_per_mm: 12 });
  assert.equal(geom.width, 960);
  assert.equal(geom.height, 480);
  assert.deepEqual(nativePieceGeometry({ width: 960, height: 480 }, prof), { width: 960, height: 480, bottomPadding: 0 });
  assert.throws(() => nativePieceGeometry({ width: 961, height: 480 }, prof), /超出标签范围/);
  assert.deepEqual(nativeImageSize(960, 480, prof), { width_mm: 80, height_mm: 40 });

  const spec = deviceMarginSpec(FBPL_TD4750R_CAP, prof);
  assert.equal(spec.upright, true);
  assert.equal(spec.fixedLength, false);
  const prepared = prepareOutputDocument({ ...doc, orientation: 'portrait' }, FBPL_TD4750R_CAP, prof);
  assert.equal(prepared.rotated, false);
});

test('FBPL RFID auto-disables cutter/peeler and cross-adapter adaptation strips foreign optional fields', () => {
  const withCutter = normalizePrintSettings({
    ...FBPL_TD4750R_CAP.default_settings,
    post_print: 'full_cutter',
    cut_mode: 'after_job',
    backfeed_after_cut: true,
    rfid_media: true,
  });
  const coordinated = coordinatePrintSettings(withCutter, FBPL_TD4750R_CAP, 'rfid_media');
  assert.equal(coordinated.settings.post_print, 'tear_on');
  assert.equal(coordinated.settings.cut_mode, 'none');
  assert.equal(coordinated.settings.backfeed_after_cut, undefined);
  assert.ok(printSettingsSummary(coordinated.settings, FBPL_TD4750R_CAP).includes('RFID'));

  // Switching from FBPL to QL drops all FBPL keys and seeds QL media_code cleanly.
  const toQl = adaptPrintSettings(coordinated.settings, QL_CAP);
  assert.equal(toQl.settings.label_width_mm, undefined);
  assert.equal(toQl.settings.post_print, undefined);
  assert.equal(toQl.settings.rfid_media, undefined);
  assert.equal(toQl.settings.media_code, '62');

  // Switching from QL to Brother PT drops QL keys so PT requests stay clean.
  const ptCap = {
    adapter: 'brother_raster', model: 'PT-P950NW', native: true,
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' },
    fields: { mode: { values: ['standard'] }, cut_mode: { values: ['each_label', 'after_job', 'none'] } },
  };
  const toPt = adaptPrintSettings(toQl.settings, ptCap);
  assert.equal(toPt.settings.media_code, undefined);
  assert.equal(toPt.settings.cut_at_end, undefined);

  // reportedWidth ignores FBPL and QL die-cut to avoid false width mismatch warnings.
  setModels([
    { adapter: 'brother_ql', model: 'QL-820NWB', widths: [12, 29, 38, 50, 54, 62] },
    { adapter: 'brother_fbpl', model: 'TD-4520TN', widths: [] },
  ]);
  assert.equal(reportedWidth({ adapter: 'brother_ql', model: 'QL-820NWB', capabilities: { loaded_media: { kind: 'die_cut', width_mm: 29 } } }), null);
  assert.equal(reportedWidth({ adapter: 'brother_ql', model: 'QL-820NWB', capabilities: { loaded_media: { kind: 'continuous', width_mm: 62 } } }), 62);
  assert.equal(reportedWidth({ adapter: 'brother_fbpl', model: 'TD-4520TN', capabilities: {} }), null);
});

test('F9-1: QL 手动切换规格刷新外形与中心孔、使用标准 rectangular 且保留老机型 12dia 固定边距', () => {
  const qlWithShapes = structuredClone(QL_CAP);
  qlWithShapes.default_settings.media_code = '58dia';
  qlWithShapes.modes[0] = {
    ...qlWithShapes.modes[0],
    printable_height_points: 618,
    min_length_dots: 618,
    max_length_dots: 618,
    total_max_length_dots: 618,
    margin_dots: 0,
    min_margin_dots: 0,
    max_margin_dots: 0,
    actual_margin_mm: 0,
    tape_width_mm: 58,
    label_width_mm: 58,
    label_length_mm: 58,
    media_code: '58dia',
    media_shape: 'round',
    center_hole_no_print_mm: 22,
    label_shape: { kind: 'round', center_hole: { diameter_mm: 22 } },
  };
  qlWithShapes.fields.media_code.values = [
    { code: '62', name: '62 mm', kind: 'continuous', shape: 'continuous', label_shape: null, width_mm: 62, length_mm: null, printable_pins: 696, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0, center_hole_no_print_mm: null },
    { code: '29x90', name: '29×90 mm', kind: 'die_cut', shape: 'rectangular', label_shape: null, width_mm: 29, length_mm: 90, printable_pins: 306, printable_length_dots_300: 991, width_offset_dots: 18, length_offset_dots: 36, center_hole_no_print_mm: null },
    { code: '12dia', name: 'Ø12 mm', kind: 'die_cut', shape: 'round', label_shape: { kind: 'round' }, width_mm: 12, length_mm: 12, printable_pins: 94, printable_length_dots_300: 94, width_offset_dots: 24, length_offset_dots: 24, center_hole_no_print_mm: null },
    { code: '58dia', name: 'Ø58 mm', kind: 'die_cut', shape: 'round', label_shape: { kind: 'round', center_hole: { diameter_mm: 22 } }, width_mm: 58, length_mm: 58, printable_pins: 618, printable_length_dots_300: 618, width_offset_dots: 34, length_offset_dots: 34, center_hole_no_print_mm: 22 },
  ];

  // Switching from 58dia to 62 continuous must clear center hole, label_shape, and label_length_mm.
  const toCont = printProfile(qlWithShapes, { ...defaultPrintSettings(), mode: 'standard', media_code: '62' });
  assert.equal(toCont.media_shape, 'continuous');
  assert.equal(toCont.label_shape, null);
  assert.equal(toCont.center_hole_no_print_mm, null);
  assert.equal(toCont.label_width_mm, 62);
  assert.equal(toCont.label_length_mm, null);

  // Switching from 58dia to 29x90 die-cut uses canonical 'rectangular' (even if fixture passed 'rectangle') and clears shape.
  const toRect = printProfile(qlWithShapes, { ...defaultPrintSettings(), mode: 'standard', media_code: '29x90' });
  assert.equal(toRect.media_shape, 'rectangular');
  assert.equal(toRect.label_shape, null);
  assert.equal(toRect.center_hole_no_print_mm, null);
  assert.equal(toRect.label_length_mm, 90);

  const legacyRect = printProfile(QL_CAP, { ...defaultPrintSettings(), mode: 'standard', media_code: '29x90' });
  assert.equal(legacyRect.media_shape, 'rectangular');

  // Switching from 62 continuous to 58dia restores backend label_shape with 22 mm center hole.
  const contBase = structuredClone(qlWithShapes);
  contBase.default_settings.media_code = '62';
  contBase.modes[0] = { ...QL_CAP.modes[0], label_shape: null, center_hole_no_print_mm: null };
  const toCd = printProfile(contBase, { ...defaultPrintSettings(), mode: 'standard', media_code: '58dia' });
  assert.equal(toCd.media_shape, 'round');
  assert.deepEqual(toCd.label_shape, { kind: 'round', center_hole: { diameter_mm: 22 } });
  assert.equal(toCd.center_hole_no_print_mm, 22);

  // Legacy QL-580N with 12dia loaded has fixed 35-dot (~2.9633 mm) margin: validation must accept it.
  const fixedMm = 35 * 25.4 / 300;
  const legacy12Cap = structuredClone(qlWithShapes);
  legacy12Cap.model = 'QL-580N';
  legacy12Cap.default_settings = { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true, media_code: '12dia', margin_mm: fixedMm };
  legacy12Cap.modes[0] = {
    ...legacy12Cap.modes[0],
    printable_height_points: 94, min_length_dots: 94, max_length_dots: 94, total_max_length_dots: 94,
    margin_dots: 35, min_margin_dots: 35, max_margin_dots: 35, actual_margin_mm: fixedMm,
    tape_width_mm: 12, label_width_mm: 12, label_length_mm: 12, media_code: '12dia', media_shape: 'round',
    center_hole_no_print_mm: null, label_shape: { kind: 'round' },
  };
  legacy12Cap.fields.margin_mm = { supported: false, adjustable: false, fixed: fixedMm, min: fixedMm, max: fixedMm };
  assert.equal(printProfile(legacy12Cap, legacy12Cap.default_settings).margin_dots, 35);
  assert.doesNotThrow(() => validatePrintSettings(legacy12Cap.default_settings, legacy12Cap));
  const adaptedZero = adaptPrintSettings({ ...legacy12Cap.default_settings, margin_mm: 0 }, legacy12Cap);
  assert.equal(adaptedZero.settings.margin_mm, null);
  assert.doesNotThrow(() => validatePrintSettings(adaptedZero.settings, legacy12Cap));
  assert.throws(() => validatePrintSettings({ ...legacy12Cap.default_settings, margin_mm: 10 }, legacy12Cap), /固定为/);
});

test('F9-1: FBPL 切换纸张检测方式刷新 media_shape，关闭 RFID 清理残留芯片禁打区', () => {
  const fbplCap = structuredClone(FBPL_TD4750R_CAP);
  fbplCap.modes[0].media_shape = 'rectangular';
  fbplCap.modes[0].label_shape = {
    kind: 'rectangular',
    keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: { feed_start_mm: 12.7 } }],
  };

  const contProf = printProfile(fbplCap, {
    ...fbplCap.default_settings,
    media_sense: 'continuous',
    gap_mm: undefined,
    gap_offset_mm: undefined,
    rfid_media: false,
  });
  assert.equal(contProf.media_shape, 'continuous');
  assert.equal(contProf.label_shape, null);

  const gapOffProf = printProfile(fbplCap, {
    ...fbplCap.default_settings,
    media_sense: 'gap',
    rfid_media: false,
  });
  assert.equal(gapOffProf.media_shape, 'rectangular');
  assert.equal(gapOffProf.label_shape, null);

  const contBase = structuredClone(FBPL_TD4750R_CAP);
  contBase.default_settings.media_sense = 'continuous';
  contBase.modes[0].media_shape = 'continuous';
  const toMarkProf = printProfile(contBase, {
    ...contBase.default_settings,
    media_sense: 'black_mark',
    gap_mm: 3,
    gap_offset_mm: 0,
  });
  assert.equal(toMarkProf.media_shape, 'rectangular');
});

test('F9-3: FBPL 启用 RFID 隐藏禁用出纸与连续纸项、按后端默认回退，单选项不显示下拉', () => {
  const helpers = {
    prefix: 'fb', foldAttrs: () => '',
    option: (v, l, s) => `<option value="${v}"${v === s ? ' selected' : ''}>${l}</option>`,
    flag: (k, l) => `<input data-print-setting="${k}" type="checkbox">${l}`,
    numeric: (k, l) => `<input data-print-setting="${k}" type="number">${l}`,
  };
  const rfidCap = structuredClone(FBPL_TD4750R_CAP);
  rfidCap.default_settings.post_print = 'tear_off';
  rfidCap.default_settings.media_sense = 'gap';
  rfidCap.fields.rfid_media = {
    supported: true,
    disallowed_media_sense: ['continuous'],
    disallowed_post_print: ['peel', 'full_cutter', 'partial_cutter'],
  };
  rfidCap.fields.speed_ips = { supported: true, values: ['4'] };
  rfidCap.fields.thermal_mode = { supported: true, values: ['direct_thermal'] };

  // Enabling RFID resets continuous media_sense & full_cutter post_print to backend defaults (gap + tear_off).
  const coordinated = coordinatePrintSettings(
    normalizePrintSettings({
      ...rfidCap.default_settings,
      media_sense: 'continuous',
      post_print: 'full_cutter',
      cut_mode: 'after_job',
      rfid_media: true,
    }),
    rfidCap,
    'rfid_media',
  );
  assert.equal(coordinated.settings.post_print, 'tear_off');
  assert.equal(coordinated.settings.media_sense, 'gap');
  assert.equal(coordinated.settings.cut_mode, 'none');

  // Validation rejects rfid_media + continuous media_sense.
  assert.throws(
    () => validatePrintSettings(
      normalizePrintSettings({ ...rfidCap.default_settings, rfid_media: true, media_sense: 'continuous', post_print: 'tear_off', cut_mode: 'none' }),
      rfidCap,
    ),
    /RFID/,
  );

  // Rendered FBPL controls hide RFID-disallowed post_print and continuous sense, and hide single-option selects.
  const html = renderFbplControls({
    capabilities: rfidCap,
    settings: coordinated.settings,
    ...helpers,
  });
  assert.match(html, /data-print-setting="post_print"/);
  assert.doesNotMatch(html, /<option value="peel"/);
  assert.doesNotMatch(html, /<option value="full_cutter"/);
  assert.doesNotMatch(html, /<option value="partial_cutter"/);
  assert.doesNotMatch(html, /<option value="continuous"/);
  assert.doesNotMatch(html, /data-print-setting="speed_ips"/);
  assert.doesNotMatch(html, /data-print-setting="thermal_mode"/);

  // When only 1 post_print remains after RFID filtering, hide post_print select completely.
  const onePostCap = structuredClone(rfidCap);
  onePostCap.fields.post_print = { supported: true, values: ['tear_on', 'peel', 'full_cutter'] };
  const onePostHtml = renderFbplControls({
    capabilities: onePostCap,
    settings: { ...coordinated.settings, post_print: 'tear_on' },
    ...helpers,
  });
  assert.doesNotMatch(onePostHtml, /data-print-setting="post_print"/);
});

test('F11-1: QL 消费逐耗材固定边距与连续纸边距范围（12dia / dt102 / 模切切回连续卷）', () => {
  const fixed35Mm = 35 * 25.4 / 300;
  const fixed36Mm = 36 * 25.4 / 300;
  const fixed72Mm = 72 * 25.4 / 300;

  // 1) Legacy QL-580N starting on 62 continuous -> manual switch to 12dia gets 35-dot (2.9633 mm) fixed margin immediately.
  const ql580Cap = structuredClone(QL_CAP);
  ql580Cap.model = 'QL-580N';
  ql580Cap.modes.push({
    ...ql580Cap.modes[0],
    id: 'high_resolution', label: '高分辨率', feed_dpi: 600,
    min_length_dots: 300, max_length_dots: 20000, total_max_length_dots: 23622,
    margin_dots: 70, min_margin_dots: 70, max_margin_dots: 3000, actual_margin_mm: fixed35Mm,
  });
  ql580Cap.fields.margin_mm = {
    supported: true, adjustable: true, min: fixed35Mm, max: 127,
    continuous_min: fixed35Mm, continuous_max: 127,
  };
  ql580Cap.fields.media_code.values = [
    { code: '62', name: '62 mm', kind: 'continuous', shape: 'continuous', width_mm: 62, length_mm: null, printable_pins: 696, printable_length_dots_300: null, width_offset_dots: 12, length_offset_dots: 0, fixed_margin_dots_300: null, fixed_margin_mm: null },
    { code: '12dia', name: 'Ø12 mm', kind: 'die_cut', shape: 'round', label_shape: { kind: 'round' }, width_mm: 12, length_mm: 12, printable_pins: 94, printable_length_dots_300: 94, width_offset_dots: 24, length_offset_dots: 24, fixed_margin_dots_300: 35, fixed_margin_mm: fixed35Mm, center_hole_no_print_mm: null },
    { code: 'dt102x51', name: 'DT 102×51 mm', kind: 'die_cut', shape: 'rectangular', label_shape: null, width_mm: 102, length_mm: 51, printable_pins: 1164, printable_length_dots_300: 530, width_offset_dots: 20, length_offset_dots: 36, fixed_margin_dots_300: 36, fixed_margin_mm: fixed36Mm, center_hole_no_print_mm: null },
    { code: 'dt102x152', name: 'DT 102×152 mm', kind: 'die_cut', shape: 'rectangular', label_shape: null, width_mm: 102, length_mm: 152, printable_pins: 1164, printable_length_dots_300: 1656, width_offset_dots: 20, length_offset_dots: 72, fixed_margin_dots_300: 72, fixed_margin_mm: fixed72Mm, center_hole_no_print_mm: null },
  ];

  const prof12 = printProfile(ql580Cap, { ...ql580Cap.default_settings, mode: 'standard', media_code: '12dia', margin_mm: null });
  assert.equal(prof12.margin_dots, 35);
  assert.equal(prof12.min_margin_dots, 35);
  assert.equal(prof12.max_margin_dots, 35);
  assert.ok(Math.abs(prof12.actual_margin_mm - fixed35Mm) < 1e-6);
  const spec12 = deviceMarginSpec(ql580Cap, prof12);
  assert.equal(spec12.adjustable, false);
  assert.equal(spec12.fixedLength, true);
  assert.equal(spec12.minDeviceDots, 35);
  assert.ok(Math.abs(spec12.minDeviceMm - fixed35Mm) < 1e-6);
  assert.ok(Math.abs(spec12.fixedFinalLengthMm - (94 + 70) * 25.4 / 300) < 1e-6);

  // High resolution scales 35 -> 70 dots while keeping mm identical.
  const prof12Hi = printProfile(ql580Cap, { ...ql580Cap.default_settings, mode: 'high_resolution', media_code: '12dia', margin_mm: null });
  assert.equal(prof12Hi.margin_dots, 70);
  assert.equal(prof12Hi.min_margin_dots, 70);
  assert.equal(prof12Hi.max_margin_dots, 70);
  assert.ok(Math.abs(prof12Hi.actual_margin_mm - fixed35Mm) < 1e-6);

  // Validation for switched 12dia accepts null, 0, fixed35Mm and rejects 5 mm.
  assert.doesNotThrow(() => validatePrintSettings({ ...ql580Cap.default_settings, media_code: '12dia', margin_mm: null }, ql580Cap));
  assert.doesNotThrow(() => validatePrintSettings({ ...ql580Cap.default_settings, media_code: '12dia', margin_mm: 0 }, ql580Cap));
  assert.doesNotThrow(() => validatePrintSettings({ ...ql580Cap.default_settings, media_code: '12dia', margin_mm: fixed35Mm }, ql580Cap));
  assert.throws(() => validatePrintSettings({ ...ql580Cap.default_settings, media_code: '12dia', margin_mm: 5 }, ql580Cap), /固定为 3\.0 mm/);

  // DT die-cut rolls carry 36 / 72 fixed dots.
  const profDt51 = printProfile(ql580Cap, { ...ql580Cap.default_settings, mode: 'standard', media_code: 'dt102x51', margin_mm: null });
  assert.equal(profDt51.margin_dots, 36);
  assert.ok(Math.abs(profDt51.actual_margin_mm - fixed36Mm) < 1e-6);
  const profDt152 = printProfile(ql580Cap, { ...ql580Cap.default_settings, mode: 'standard', media_code: 'dt102x152', margin_mm: null });
  assert.equal(profDt152.margin_dots, 72);
  assert.ok(Math.abs(profDt152.actual_margin_mm - fixed72Mm) < 1e-6);

  // 2) QL starting on die-cut (fields.margin_mm.supported = false) -> switching to 62 continuous unlocks margin control & validation.
  const qlDieCap = structuredClone(ql580Cap);
  qlDieCap.default_settings = { ...ql580Cap.default_settings, media_code: '58dia', margin_mm: 0 };
  qlDieCap.modes[0] = {
    ...qlDieCap.modes[0],
    printable_height_points: 618, min_length_dots: 618, max_length_dots: 618, total_max_length_dots: 618,
    margin_dots: 0, min_margin_dots: 0, max_margin_dots: 0, actual_margin_mm: 0,
    tape_width_mm: 58, label_width_mm: 58, label_length_mm: 58, media_code: '58dia', media_shape: 'round',
  };
  qlDieCap.fields.margin_mm = {
    supported: false, adjustable: false, fixed: 0, min: 0, max: 0,
    continuous_min: fixed35Mm, continuous_max: 127,
    reason: '模切标签边距固定为 0',
  };
  qlDieCap.fields.media_code.values.push({
    code: '58dia', name: 'Ø58 mm', kind: 'die_cut', shape: 'round', label_shape: { kind: 'round', center_hole: { diameter_mm: 22 } },
    width_mm: 58, length_mm: 58, printable_pins: 618, printable_length_dots_300: 618,
    width_offset_dots: 34, length_offset_dots: 34, fixed_margin_dots_300: 0, fixed_margin_mm: 0, center_hole_no_print_mm: 22,
  });

  // Coordinating media_code from 58dia (margin_mm=0) to 62 clears out-of-range 0 to null.
  const switched = coordinatePrintSettings(
    normalizePrintSettings({ ...qlDieCap.default_settings, media_code: '62', margin_mm: 0 }),
    qlDieCap,
    'media_code',
  );
  assert.equal(switched.settings.margin_mm, null);

  // Profile & deviceMarginSpec on 62 continuous unlock adjustable [35, 1500] dots and honor custom margin_mm=10.
  const profCont10 = printProfile(qlDieCap, { ...switched.settings, margin_mm: 10 });
  assert.equal(profCont10.media_shape, 'continuous');
  assert.equal(profCont10.min_margin_dots, 35);
  assert.equal(profCont10.max_margin_dots, 1500);
  assert.equal(profCont10.margin_dots, Math.round(10 * 300 / 25.4));
  const specCont = deviceMarginSpec(qlDieCap, profCont10);
  assert.equal(specCont.supported, true);
  assert.equal(specCont.adjustable, true);
  assert.equal(specCont.minDeviceDots, 35);
  assert.equal(specCont.maxDeviceDots, 1500);

  // Validation & adaptation on switched continuous roll accept 10 mm and reject/clear 1 mm & 200 mm.
  assert.doesNotThrow(() => validatePrintSettings({ ...switched.settings, margin_mm: 10 }, qlDieCap));
  assert.throws(() => validatePrintSettings({ ...switched.settings, margin_mm: 1 }, qlDieCap), /超出范围/);
  assert.throws(() => validatePrintSettings({ ...switched.settings, margin_mm: 200 }, qlDieCap), /超出范围/);
  assert.equal(adaptPrintSettings({ ...switched.settings, margin_mm: 10 }, qlDieCap).settings.margin_mm, 10);
  assert.equal(adaptPrintSettings({ ...switched.settings, margin_mm: 1 }, qlDieCap).settings.margin_mm, null);

  // Quick-print margin control renders editable input with continuous_min/max on continuous, empty on die-cut.
  const contHtml = renderQlMarginControl({
    capabilities: qlDieCap,
    settings: { ...switched.settings, margin_mm: 10 },
    media: qlDieCap.fields.media_code.values[0],
    formatMargin: formatMarginMmDisplay,
  });
  assert.match(contHtml, /data-print-setting="margin_mm"/);
  assert.match(contHtml, /min="2\.97"/);
  assert.match(contHtml, /max="127"/);
  assert.match(contHtml, /value="10"/);
  const dieHtml = renderQlMarginControl({
    capabilities: qlDieCap,
    settings: qlDieCap.default_settings,
    media: qlDieCap.fields.media_code.values[1],
    formatMargin: formatMarginMmDisplay,
  });
  assert.equal(dieHtml, '');
});

test('F11-2: FBPL 消费 fields.rfid_media.label_shapes，开关 RFID 与修改长度即时更新芯片禁印区', () => {
  const rfidCap = structuredClone(FBPL_TD4750R_CAP);
  rfidCap.modes[0].label_shape = null;
  rfidCap.fields.rfid_media = {
    supported: true,
    min_pitch_mm: 15.875,
    disallowed_media_sense: ['continuous'],
    disallowed_post_print: ['peel', 'full_cutter', 'partial_cutter'],
    label_shapes: [
      {
        min_label_length_mm_exclusive: 25.4,
        label_shape: {
          kind: 'rectangular',
          keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: { feed_start_mm: 12.7 } }],
        },
      },
      {
        min_label_length_mm_exclusive: null,
        label_shape: {
          kind: 'rectangular',
          keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: {} }],
        },
      },
    ],
  };

  // Starting with RFID OFF -> no label_shape.
  const offProf = printProfile(rfidCap, { ...rfidCap.default_settings, label_length_mm: 40, rfid_media: false });
  assert.equal(offProf.label_shape, null);

  // Toggling RFID ON at 40 mm -> immediate 12.7 mm leading-edge setback keepout zone.
  const longOn = printProfile(rfidCap, { ...rfidCap.default_settings, label_length_mm: 40, rfid_media: true });
  assert.deepEqual(longOn.label_shape, {
    kind: 'rectangular',
    keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: { feed_start_mm: 12.7 } }],
  });

  // Changing length to 25.4 mm (exclusive boundary) and 20 mm -> fallback keepout zone without feed_start_mm.
  const boundaryOn = printProfile(rfidCap, { ...rfidCap.default_settings, label_length_mm: 25.4, rfid_media: true });
  assert.deepEqual(boundaryOn.label_shape, {
    kind: 'rectangular',
    keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: {} }],
  });
  const shortOn = printProfile(rfidCap, { ...rfidCap.default_settings, label_length_mm: 20, rfid_media: true });
  assert.deepEqual(shortOn.label_shape, {
    kind: 'rectangular',
    keepout_zones: [{ kind: 'rfid_inlay', enforcement: 'warn', rect: {} }],
  });

  // Switching to continuous sense clears label_shape even if rfid_media flag is still true.
  const contProf = printProfile(rfidCap, {
    ...rfidCap.default_settings,
    media_sense: 'continuous',
    gap_mm: undefined,
    gap_offset_mm: undefined,
    label_length_mm: 40,
    rfid_media: true,
  });
  assert.equal(contProf.label_shape, null);

  // Non-RFID model produces null even if rfid_media: true is passed.
  const nonRfidCap = structuredClone(rfidCap);
  nonRfidCap.fields.rfid_media = { supported: false, reason: '该机型不支持 RFID' };
  const nonRfidProf = printProfile(nonRfidCap, { ...nonRfidCap.default_settings, label_length_mm: 40, rfid_media: true });
  assert.equal(nonRfidProf.label_shape, null);
});
