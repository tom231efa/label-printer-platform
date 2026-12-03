import assert from 'node:assert/strict';
import test from 'node:test';
import { isNative, reportedWidth, setModels, supportsPrintPool } from '../web/app-common.js';
import { applyDevicePaper, deviceMarginSpec } from '../web/editor-page.js';
import { poolPeerReason } from '../web/print-pool.js';
import {
  adaptPrintSettings, applyCutUiToSettings, coordinatePrintSettings, cutUiCapabilities,
  cutUiFromSettings,
} from '../web/print-coordination.js';
import {
  defaultPrintSettings, normalizePrintSettings, printProfile, printSettingsSummary,
  validatePrintSettings,
} from '../web/print-settings.js';
import {
  parseTdrjMediaBlockBase64, renderTdrjControls, syncPaperSizeFromEditor, tdrjCustomGeometry,
} from '../web/print-settings-brother.js';

const TD4550_CAP = {
  adapter: 'brother_tdrj',
  model: 'TD-4550DNWB',
  native: true,
  tdrj_hardware: {
    max_width_mm: 108, head_pins: 1200, min_raster_lines: 144, max_raster_lines: 35433,
    min_peeler_lines: 295, min_cutter_lines: 295, min_continuous_margin_dots: 0,
    max_continuous_margin_dots: 1500, supports_media_synthesis: true, linerless: false,
  },
  default_settings: {
    ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', cut_at_end: true,
    media_code: '301', peeler: false, wait_sec: 0, margin_mm: 0,
  },
  modes: [{
    id: 'standard', label: '标准', feed_dpi: 300, head_dpi: 300, printable_height_points: 1164,
    min_length_dots: 295, max_length_dots: 20000, total_max_length_dots: 35433,
    margin_dots: 0, min_margin_dots: 0, max_margin_dots: 1500, actual_margin_mm: 0,
    tape_width_mm: 102, cross_min_margin_mm: 1.7, media_code: '301', media_shape: 'continuous',
  }],
  fields: {
    mode: { supported: false, values: ['standard'] },
    density: { supported: false },
    cut_mode: { supported: true, values: ['each_label', 'every_n', 'none'] },
    cut_every_n: { supported: true, min: 1, max: 255, step: 1 },
    cut_at_end: { supported: true },
    peeler: { supported: true },
    rotate_180: { supported: false },
    wait_sec: { supported: true, min: 0, max: 25.5, step: 0.1 },
    margin_mm: { supported: true, adjustable: true, min: 0, max: 127, continuous_min: 0, continuous_max: 127 },
    mirror: { supported: true },
    reverse_order: { supported: true },
    collate: { supported: true },
    media_code: {
      supported: true, locked: false, allow_custom: true, allow_raw: true, synthesis_supported: true,
      values: [
        { code: '301', paper_id: 301, name: 'RD 102mm', sensor_mode: 'continuous', width_mm: 102, length_mm: null, printable_pins: 1164, printable_length_dots: null },
        { code: '302', paper_id: 302, name: 'RD 51mm x 26mm', sensor_mode: 'die_cut', width_mm: 51, length_mm: 26, printable_pins: 564, printable_length_dots: 236 },
      ],
    },
    media_block_base64: { supported: true, required: false },
    media_sense: { supported: true, values: ['continuous', 'gap', 'black_mark'] },
    label_width_mm: { supported: true, min: 12, max: 108 },
    label_length_mm: { supported: true, min: 18.2, max: 255 },
    gap_mm: { supported: true, min: 0, max: 25.4 },
    gap_offset_mm: { supported: true, min: 0, max: 255 },
  },
};

const TD2130_CAP = {
  ...TD4550_CAP,
  model: 'TD-2130N',
  tdrj_hardware: {
    max_width_mm: 60, head_pins: 672, min_raster_lines: 144, max_raster_lines: 11811,
    min_peeler_lines: null, min_cutter_lines: null, min_continuous_margin_dots: 35,
    max_continuous_margin_dots: 1500, supports_media_synthesis: false, linerless: false,
  },
  default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'none', media_code: 'raw', rotate_180: false },
  fields: {
    ...TD4550_CAP.fields,
    mode: { supported: true, values: ['standard', 'high_quality'] },
    cut_mode: { supported: false, values: ['none'] },
    cut_every_n: { supported: false },
    cut_at_end: { supported: false },
    peeler: { supported: false },
    rotate_180: { supported: true },
    wait_sec: { supported: false },
    media_code: { supported: true, locked: false, allow_custom: false, allow_raw: true, synthesis_supported: false, values: [] },
    media_block_base64: { supported: true, required: true },
  },
};

function make127BBase64({ widthMm = 58, lengthMm = 0, pins = 640, lenDots = 0, sensorByte = 0 } = {}) {
  const buf = new Uint8Array(127);
  buf[0] = 0x3f; buf[1] = 5; buf[2] = widthMm;
  buf[3] = lengthMm & 0xff; buf[4] = (lengthMm >> 8) & 0xff;
  buf[8] = pins & 0xff; buf[9] = (pins >> 8) & 0xff;
  buf[10] = lenDots & 0xff; buf[11] = (lenDots >> 8) & 0xff;
  buf[121] = sensorByte;
  return Buffer.from(buf).toString('base64');
}

test('isNative includes brother_tdrj while multi-device print pool stays disabled', () => {
  const td = { id: 't1', adapter: 'brother_tdrj', model: 'TD-4550DNWB', enabled: true };
  const pt = { id: 'p1', adapter: 'brother_raster', model: 'PT-P950NW', enabled: true };
  assert.equal(isNative(td), true);
  assert.equal(supportsPrintPool(td), false);
  assert.equal(poolPeerReason(td, td), '不支持打印池');
  assert.equal(poolPeerReason(pt, td), '不支持打印池');
  setModels([{ adapter: 'brother_tdrj', model: 'TD-4550DNWB', widths: [] }]);
  assert.equal(reportedWidth({ ...td, capabilities: { loaded_media: { width_mm: 58 } } }), null);
});

test('tdrjCustomGeometry matches Rust build_media_block dots including adaptive wide side margins', () => {
  // TD-4550DNWB 300 dpi: 50 x 30 mm die-cut with 1.5 mm side margin and 3 mm top/bottom margins.
  const die = tdrjCustomGeometry({ widthMm: 50, lengthMm: 30, sensorMode: 'die_cut', dpi: 300, headPins: 1200 });
  assert.equal(die.printablePins, 555);
  assert.equal(die.printableLengthDots, 284);
  assert.equal(die.sideMarginMm, 1.5);

  // RJ-3150 203 dpi, 576 head pins (~72.07 mm), 80 mm max paper width -> raises side margin so pins <= 576.
  const rj3150 = tdrjCustomGeometry({ widthMm: 80, sensorMode: 'continuous', dpi: 203, headPins: 576 });
  assert.ok(rj3150.printablePins <= 576 && rj3150.printablePins > 550);
  assert.ok(rj3150.sideMarginMm >= 4.0);
});

test('TD/RJ standard die-cut locks dimensions, custom mode supports bidirectional editor sync, and 300 dpi td-g-2000 requires raw block', () => {
  const dieSettings = normalizePrintSettings({ ...TD4550_CAP.default_settings, media_code: '302', margin_mm: 0 });
  const dieProf = printProfile(TD4550_CAP, dieSettings);
  assert.equal(dieProf.printable_height_points, 564);
  assert.equal(dieProf.min_length_dots, 236);
  assert.equal(dieProf.max_length_dots, 236);
  assert.equal(deviceMarginSpec(TD4550_CAP, dieProf).fixedLength, true);
  assert.throws(() => validatePrintSettings({ ...dieSettings, margin_mm: 2 }, TD4550_CAP), /模切与黑标纸边距固定为 0/);

  // Custom die-cut enables customSize and bidirectional editor canvas <-> print-settings sync.
  const customSettings = normalizePrintSettings({
    ...TD4550_CAP.default_settings, media_code: 'custom', media_sense: 'gap',
    label_width_mm: 50, label_length_mm: 30, gap_mm: 3, margin_mm: 0,
  });
  const customProf = printProfile(TD4550_CAP, customSettings);
  assert.equal(customProf.custom_size, true);
  assert.equal(deviceMarginSpec(TD4550_CAP, customProf).customSize, true);
  const doc = { width_mm: 24, height_mm: 47, dpi: 300, orientation: 'landscape', length_mode: 'fixed', objects: [] };
  applyDevicePaper(doc, TD4550_CAP, customProf, null);
  assert.ok(Math.abs(doc.height_mm - 555 * 25.4 / 300) < 0.02);
  assert.ok(Math.abs(doc.width_mm - 284 * 25.4 / 300) < 0.02);
  // Small quantization noise does not trigger feedback loop; genuine user edit syncs back!
  assert.equal(syncPaperSizeFromEditor(customSettings, TD4550_CAP, doc, customProf), false);
  doc.height_mm = 60;
  doc.width_mm = 40;
  assert.equal(syncPaperSizeFromEditor(customSettings, TD4550_CAP, doc, customProf), true);
  assert.equal(customSettings.label_width_mm, 63);
  assert.equal(customSettings.label_length_mm, 46);

  // TD-2130N (td-g-2000 300 dpi): rejects missing official media block, accepts valid 127B block.
  assert.throws(() => validatePrintSettings(TD2130_CAP.default_settings, TD2130_CAP), /官方纸张文件/);
  const b64 = make127BBase64({ widthMm: 58, lengthMm: 40, pins: 640, lenDots: 400, sensorByte: 1 });
  const parsed = parseTdrjMediaBlockBase64(b64);
  assert.equal(parsed.printablePins, 640);
  assert.equal(parsed.printableLengthDots, 400);
  const rawSettings = normalizePrintSettings({ ...TD2130_CAP.default_settings, media_block_base64: b64 });
  const rawProf = printProfile(TD2130_CAP, rawSettings);
  assert.equal(rawProf.printable_height_points, 640);
  assert.equal(rawProf.min_length_dots, 400);
  assert.equal(rawProf.max_length_dots, 400);
});

test('TD/RJ cutter/peeler mutual exclusion, no after_job, UI gating, and cross-adapter adaptation', () => {
  // Peeler turns off auto-cut; enabling auto-cut turns off peeler.
  const withPeeler = coordinatePrintSettings({ ...TD4550_CAP.default_settings, peeler: true }, TD4550_CAP, 'peeler');
  assert.equal(withPeeler.settings.cut_mode, 'none');
  assert.equal(withPeeler.settings.cut_at_end, undefined);
  const backToCut = coordinatePrintSettings({ ...withPeeler.settings, cut_mode: 'each_label' }, TD4550_CAP, 'cut_mode');
  assert.equal(backToCut.settings.peeler, false);
  assert.equal(backToCut.settings.cut_at_end, true);

  // Cut UI never offers endCut on 'none' (no AfterJob on TD/RJ).
  const cutCaps = cutUiCapabilities(TD4550_CAP);
  assert.deepEqual(cutCaps.styles, ['full', 'interval', 'none']);
  assert.equal(cutCaps.endCutFor('none').canEndCut, false);
  const appliedNone = applyCutUiToSettings(backToCut.settings, TD4550_CAP, { style: 'none', endCut: true });
  assert.equal(appliedNone.settings.cut_mode, 'none');
  assert.equal(cutUiFromSettings(appliedNone.settings, TD4550_CAP).endCut, false);
  assert.throws(() => validatePrintSettings({ ...TD4550_CAP.default_settings, cut_mode: 'after_job' }, TD4550_CAP), /不支持/);

  // UI markup hides rotate_180 on TD-4550DNWB and hides cutter/peeler/wait_sec on TD-2130N.
  const helpers = {
    id: (n) => `p-${n}`, prefix: 'p', foldAttrs: () => '',
    option: (v, l, s) => `<option value="${v}"${v === s ? ' selected' : ''}>${l}</option>`,
    flag: (k, l) => `<input data-print-setting="${k}" type="checkbox">${l}`,
    numeric: (k, l) => `<input data-print-setting="${k}" type="number">${l}`,
  };
  const html4550 = renderTdrjControls({ capabilities: TD4550_CAP, settings: TD4550_CAP.default_settings, ...helpers });
  assert.ok(html4550.includes('data-print-setting="peeler"'));
  assert.ok(html4550.includes('data-print-setting="wait_sec"'));
  assert.ok(!html4550.includes('data-print-setting="rotate_180"'));
  const html2130 = renderTdrjControls({ capabilities: TD2130_CAP, settings: TD2130_CAP.default_settings, ...helpers });
  assert.ok(html2130.includes('data-print-setting="rotate_180"'));
  assert.ok(html2130.includes('data-tdrj-media-file'));
  assert.ok(!html2130.includes('data-print-setting="peeler"'));
  assert.ok(!html2130.includes('data-print-setting="cut_mode"'));
  assert.ok(printSettingsSummary(withPeeler.settings, TD4550_CAP).includes('剥离器'));

  // Cross-adapter adaptation strips TD/RJ-only fields cleanly.
  const ptCap = {
    adapter: 'brother_raster', model: 'PT-P950NW', native: true,
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' },
    fields: { mode: { values: ['standard'] }, cut_mode: { values: ['each_label', 'after_job', 'none'] } },
  };
  const toPt = adaptPrintSettings({ ...TD4550_CAP.default_settings, peeler: true, wait_sec: 2.5 }, ptCap);
  assert.equal(toPt.settings.peeler, undefined);
  assert.equal(toPt.settings.wait_sec, undefined);
  assert.equal(toPt.settings.media_code, undefined);
  assert.equal(toPt.settings.cut_at_end, undefined);
});

test('F9-3: TD/RJ 原生控件按能力隐藏单选项并读取自定义尺寸与黑标偏移范围', () => {
  const helpers = {
    id: (n) => `p-${n}`, prefix: 'p', foldAttrs: () => '',
    option: (v, l, s) => `<option value="${v}"${v === s ? ' selected' : ''}>${l}</option>`,
    flag: (k, l) => `<input data-print-setting="${k}" type="checkbox">${l}`,
    numeric: (k, l) => `<input data-print-setting="${k}" type="number">${l}`,
  };
  const customCap = structuredClone(TD4550_CAP);
  customCap.fields.label_length_mm = { supported: true, min: 18.2, max: 3000, step: 0.1 };
  customCap.fields.gap_mm = { supported: true, min: 0.5, max: 20, step: 0.2 };
  customCap.fields.gap_offset_mm = { supported: true, min: 0, max: 3000, step: 0.5 };
  customCap.fields.media_sense = { supported: true, values: ['continuous', 'black_mark'] };

  const html = renderTdrjControls({
    capabilities: customCap,
    settings: { ...customCap.default_settings, media_code: 'custom', media_sense: 'black_mark', label_width_mm: 58, label_length_mm: 60 },
    ...helpers,
  });
  assert.match(html, /data-print-setting="media_sense"[^>]*><option value="continuous"[^>]*>[^<]*<\/option><option value="black_mark"/);
  assert.doesNotMatch(html, /<option value="gap"/);
  assert.match(html, /data-print-setting="label_length_mm"[^>]*min="18\.2"[^>]*max="3000"/);
  assert.match(html, /data-print-setting="gap_mm"[^>]*min="0\.5"[^>]*max="20"[^>]*step="0\.2"/);
  assert.match(html, /data-print-setting="gap_offset_mm"[^>]*min="0"[^>]*max="3000"[^>]*step="0\.5"/);

  // Single-option media_sense, mode, and cut_mode are hidden completely.
  const singleCap = structuredClone(customCap);
  singleCap.fields.media_sense = { supported: true, values: ['continuous'] };
  singleCap.fields.mode = { supported: true, values: ['standard'] };
  singleCap.fields.cut_mode = { supported: true, values: ['none'] };
  const singleHtml = renderTdrjControls({
    capabilities: singleCap,
    settings: { ...singleCap.default_settings, media_code: 'custom', media_sense: 'continuous', cut_mode: 'none' },
    ...helpers,
  });
  assert.doesNotMatch(singleHtml, /data-print-setting="media_sense"/);
  assert.doesNotMatch(singleHtml, /data-print-setting="mode"/);
  assert.doesNotMatch(singleHtml, /data-print-setting="cut_mode"/);
});
