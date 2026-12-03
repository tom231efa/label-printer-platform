import test from 'node:test';
import assert from 'node:assert/strict';
import {
  PRE_PRINT_CUT_LABEL,
  PRE_PRINT_CUT_TIP,
  applyPreviewLeadingPad,
  computeLiveQuickPreCutPad,
  isEpsonPrePrintCutVisible,
  measureCanvasLeadingBlankDots,
  preCutBadgeDescriptor,
  renderEpsonPrePrintCutToggle,
} from '../web/epson-precut-ui.js';
import {
  adaptPrintSettings,
  applyCutUiToSettings,
  coordinatePrintSettings,
} from '../web/print-coordination.js';
import {
  defaultPrintSettings,
  normalizePrintSettings,
  printSettingsSummary,
  validatePrintSettings,
} from '../web/print-settings.js';
import { nativeDisplayPage, pageCutStatus } from '../web/editor-native-print.js';
import { formatLabelLengthCeil, formatLabelLengthWithUnitCeil } from '../web/editor-page.js';

const COMMON_FIELDS = {
  mirror: { supported: true },
  reverse_order: { supported: true },
  collate: { supported: true },
  expected_media_type: { supported: true, values: [{ value: null, label: '自动' }, { value: 0, label: '普通带' }] },
};

function epsonCap({
  model = 'LW-Z5000',
  dpi = 300,
  headToCutterMm = 5.0,
  headToCutterDots = 60,
  preCutSupported = true,
  preCutReason = undefined,
  cutValues = ['each_label', 'after_job', 'every_n', 'none'],
} = {}) {
  return {
    native: true,
    adapter: 'epson_labelworks',
    model,
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, ...(preCutSupported ? { pre_print_cut: true } : {}) },
    modes: [{ id: 'fast', label: '高速', feed_dpi: dpi, head_dpi: dpi, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811, limitations: [] }],
    fields: {
      ...COMMON_FIELDS,
      mode: { supported: true, values: ['fast', 'slow'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: cutValues },
      cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
      half_cut: { supported: true },
      half_cut_continuous: { supported: true },
      half_cut_error_detection: { supported: true },
      drop_stop: { supported: true },
      pre_print_cut: preCutSupported
        ? { supported: true, default: true, head_to_cutter_mm: headToCutterMm, head_to_cutter_dots: headToCutterDots }
        : { supported: false, reason: preCutReason || '当前耗材不支持打印前裁切' },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

function brotherCap() {
  return {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    default_settings: { ...defaultPrintSettings(), mode: 'standard', margin_mm: 1.0 },
    modes: [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] }],
    fields: {
      ...COMMON_FIELDS,
      mode: { supported: true, values: ['standard'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      half_cut: { supported: true },
      chain_print: { supported: true },
      special_tape_no_cut: { supported: true },
      margin_mm: { supported: true, min: 1.0, max: 127, step: null },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

test('打印前裁切开关仅在 Epson 支持切割且非不切割模式时显示，标签与提示精确匹配', () => {
  const eps = epsonCap();
  const base = { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label' };
  assert.equal(isEpsonPrePrintCutVisible(eps, base), true);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, cut_mode: 'after_job' }), true);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, cut_mode: 'every_n', cut_every_n: 2 }), true);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, cut_mode: 'none' }), false);

  const htmlDefault = renderEpsonPrePrintCutToggle(eps, base);
  assert.match(htmlDefault, new RegExp(`>${PRE_PRINT_CUT_LABEL}<`));
  assert.match(htmlDefault, new RegExp(`data-tip="${PRE_PRINT_CUT_TIP}"`));
  assert.match(htmlDefault, /role="switch"/);
  assert.match(htmlDefault, /aria-checked="true"/);
  assert.match(htmlDefault, /data-print-setting="pre_print_cut"/);

  const htmlOff = renderEpsonPrePrintCutToggle(eps, { ...base, pre_print_cut: false });
  assert.match(htmlOff, /aria-checked="false"/);
  assert.doesNotMatch(htmlOff, /\schecked/);

  // Hidden on Brother, Epson die-cut / manual-cut, and cut_mode=none
  assert.equal(renderEpsonPrePrintCutToggle(brotherCap(), base), '');
  assert.equal(renderEpsonPrePrintCutToggle(epsonCap({ preCutSupported: false }), base), '');
  assert.equal(renderEpsonPrePrintCutToggle(eps, { ...base, cut_mode: 'none' }), '');
});

test('coordination、adaptation 与 validation 一致处理 pre_print_cut，旧设置默认等价开启', () => {
  const eps = epsonCap();
  const epsDieCut = epsonCap({ preCutSupported: false, preCutReason: '当前定长/模切耗材不支持打印前裁切' });
  const brother = brotherCap();

  // Legacy settings without pre_print_cut remain valid and default to ON
  const legacy = normalizePrintSettings({ mode: 'fast', cut_mode: 'each_label' });
  assert.equal(Object.hasOwn(legacy, 'pre_print_cut'), false);
  assert.doesNotThrow(() => validatePrintSettings(legacy, eps));

  // Epson continuous accepts pre_print_cut: false and reflects it in summary
  const off = normalizePrintSettings({ mode: 'fast', cut_mode: 'each_label', pre_print_cut: false });
  assert.doesNotThrow(() => validatePrintSettings(off, eps));
  assert.match(printSettingsSummary(off, eps), /打印前不裁切/);
  assert.doesNotMatch(printSettingsSummary(legacy, eps), /打印前不裁切/);

  // Switching Epson cut mode to none clears pre_print_cut
  const coordNone = coordinatePrintSettings({ ...off, cut_mode: 'none' }, eps, 'cut_mode');
  assert.equal(Object.hasOwn(coordNone.settings, 'pre_print_cut'), false);
  const uiNone = applyCutUiToSettings(off, eps, { style: 'none', endCut: false });
  assert.equal(uiNone.settings.cut_mode, 'none');
  assert.equal(Object.hasOwn(uiNone.settings, 'pre_print_cut'), false);

  // Switching Epson -> Brother or Epson die-cut drops pre_print_cut
  const toBrother = adaptPrintSettings(off, brother);
  assert.equal(Object.hasOwn(toBrother.settings, 'pre_print_cut'), false);
  const toDieCut = adaptPrintSettings(off, epsDieCut);
  assert.equal(Object.hasOwn(toDieCut.settings, 'pre_print_cut'), false);

  // Validation rejects pre_print_cut: false on Brother, Epson cut_mode=none, and Epson die-cut
  assert.throws(() => validatePrintSettings({ ...defaultPrintSettings(), mode: 'standard', pre_print_cut: false }, brother), /不支持打印前裁切/);
  assert.throws(() => validatePrintSettings({ ...off, cut_mode: 'none' }, eps), /不切割.*打印前裁切/);
  assert.throws(() => validatePrintSettings(off, epsDieCut), /不支持打印前裁切/);
});

test('画布带头空白扫描支持常规与镜像顺序，并在无 getImageData 的环境中安全降级', () => {
  const makeCanvas = (w, h, inkCols) => {
    const data = new Uint8ClampedArray(w * h * 4).fill(255);
    for (const x of inkCols) {
      const idx = (Math.floor(h / 2) * w + x) * 4;
      data[idx] = 0; data[idx + 1] = 0; data[idx + 2] = 0; data[idx + 3] = 255;
    }
    return { width: w, height: h, getContext: () => ({ getImageData: () => ({ data }) }) };
  };

  const c = makeCanvas(100, 10, [20, 75]);
  assert.equal(measureCanvasLeadingBlankDots(c, { mirror: false }), 20);
  assert.equal(measureCanvasLeadingBlankDots(c, { mirror: true }), 24);

  const eps = epsonCap({ dpi: 300, headToCutterDots: 60 });
  const padNormal = computeLiveQuickPreCutPad({
    canvas: c,
    capabilities: eps,
    settings: { cut_mode: 'each_label', pre_print_cut: false, mirror: false },
    profile: eps.modes[0],
  });
  assert.equal(padNormal.padDots, 40);
  assert.ok(Math.abs(padNormal.padMm - (40 * 25.4 / 300)) < 1e-6);

  // ON -> zero pad
  const padOn = computeLiveQuickPreCutPad({
    canvas: c,
    capabilities: eps,
    settings: { cut_mode: 'each_label', pre_print_cut: true, mirror: false },
    profile: eps.modes[0],
  });
  assert.deepEqual(padOn, { padDots: 0, padMm: 0 });

  // Headless mock canvas without getImageData safely treats existing blanks as 0
  const mockCanvas = { width: 100, height: 10, getContext: () => ({}) };
  const padFallback = computeLiveQuickPreCutPad({
    canvas: mockCanvas,
    capabilities: eps,
    settings: { cut_mode: 'each_label', pre_print_cut: false, mirror: false },
    profile: eps.modes[0],
  });
  assert.equal(padFallback.padDots, 60);
});

test('nativeDisplayPage、preCutBadgeDescriptor 与 applyPreviewLeadingPad 正确映射单机与跨品牌拆分预览', () => {
  const preparedOff = {
    printer: { id: 'p-eps', adapter: 'epson_labelworks' },
    request: { settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false } },
    preview: {
      profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300 },
      effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
      source_pages: [{ png_base64: 'AA==', width: 300, height: 240 }],
      output_order: [0, 0],
      cut_after: [true, true],
      half_cut_after: [false, false],
      half_cut_requested: false,
      leading_pad_dots: [60, 0],
      leading_pad_mm: [5.08, 0],
      pre_print_cut_before: [false, false],
    },
  };

  const p0 = nativeDisplayPage(preparedOff, 0);
  assert.equal(p0.leading_pad_dots, 60);
  assert.equal(p0.leading_pad_mm, 5.08);
  assert.equal(p0.pre_print_cut_before, false);
  const b0 = preCutBadgeDescriptor(p0);
  assert.equal(b0.label, '打印前不裁切');
  assert.equal(b0.tone, 'off');
  assert.match(b0.tip, /前端补空白 5\.1 mm/);

  const p1 = nativeDisplayPage(preparedOff, 1);
  assert.equal(p1.leading_pad_dots, 0);
  assert.equal(preCutBadgeDescriptor(p1), null, '后续非首张不重复显示打印前裁切状态');

  // Pre-cut ON shows pre-cut badge on group-first page only
  const bOn = preCutBadgeDescriptor({
    adapter: 'epson_labelworks',
    physical_index: 0,
    pre_print_cut_before: true,
    leading_pad_dots: 0,
    leading_pad_mm: 0,
    settings: { cut_mode: 'each_label', pre_print_cut: true },
  });
  assert.equal(bOn.label, '打印前裁切');
  assert.equal(bOn.tone, 'good');
  assert.equal(bOn.tip, '开始打印前先裁掉带头空白');

  // Already enough leading blanks on group-first page when OFF
  const bEnough = preCutBadgeDescriptor({
    adapter: 'epson_labelworks',
    physical_index: 0,
    pre_print_cut_before: false,
    leading_pad_dots: 0,
    leading_pad_mm: 0,
    settings: { cut_mode: 'each_label', pre_print_cut: false },
  });
  assert.equal(bEnough.label, '打印前不裁切');
  assert.equal(bEnough.tip, '前端空白已够，不会先裁切');

  // Cross-vendor split: segment 1 Epson (pages 1-2), segment 2 Brother (pages 3-4)
  const preparedSplit = {
    printer: { id: 'p-eps', adapter: 'epson_labelworks' },
    request: { split: true, settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false } },
    preview: {
      profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300 },
      effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
      source_pages: [{ png_base64: 'AA==', width: 300, height: 240 }],
      output_order: [0, 0, 0, 0],
      cut_after: [true, true, true, true],
      half_cut_after: [false, false, false, false],
      half_cut_requested: false,
      leading_pad_dots: [60, 0, 0, 0],
      leading_pad_mm: [5.08, 0, 0, 0],
      pre_print_cut_before: [false, false, false, false],
      variants: [
        { variant_id: 'primary', eligible: true, profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300 } },
        { variant_id: 'v1', eligible: true, use_primary_pages: false, profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360 }, source_pages: [{ png_base64: 'AA==', width: 360, height: 150 }], output_order: [0, 0, 0, 0], cut_after: [true, true, true, true], half_cut_after: [false, false, false, false] },
      ],
      split_plan: {
        total_pages: 4,
        split_active: true,
        segments: [
          { page_start: 1, page_end: 2, page_count: 2, variant_id: 'primary', cut_after: [true, true], half_cut_after: [false, false], leading_pad_dots: [60, 0], leading_pad_mm: [5.08, 0], pre_print_cut_before: [false, false], effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false } },
          { page_start: 3, page_end: 4, page_count: 2, variant_id: 'v1', cut_after: [true, true], half_cut_after: [false, false], leading_pad_dots: [0, 0], leading_pad_mm: [0, 0], pre_print_cut_before: [false, false], effective_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' } },
        ],
      },
    },
  };
  const seg1Start = nativeDisplayPage(preparedSplit, 0);
  assert.equal(seg1Start.leading_pad_dots, 60);
  assert.equal(preCutBadgeDescriptor(seg1Start)?.label, '打印前不裁切');
  const seg2Start = nativeDisplayPage(preparedSplit, 2);
  assert.equal(seg2Start.adapter, 'brother_raster');
  assert.equal(seg2Start.leading_pad_dots, 0);
  assert.equal(preCutBadgeDescriptor(seg2Start), null, 'Brother 分段不显示 Epson 打印前裁切标记');

  // applyPreviewLeadingPad toggles pad strip and cleans up when pad is 0
  const attrs = new Map();
  const classes = new Set();
  const frame = { style: {}, classList: { add: (c) => classes.add(c), remove: (c) => classes.delete(c) } };
  const padEl = {
    hidden: true, style: {}, dataset: {},
    setAttribute: (k, v) => attrs.set(k, v),
    removeAttribute: (k) => attrs.delete(k),
  };
  const mediaEl = { style: {} };
  applyPreviewLeadingPad({ frame, padEl, mediaEl, padDots: 60, padMm: 5.08, imageWidthPx: 300, imageHeightPx: 240, feedDpi: 300, headDpi: 300, maxHeight: 200 });
  assert.equal(classes.has('has-pad'), true);
  assert.equal(padEl.hidden, false);
  assert.equal(attrs.get('data-pad-mm'), '5.08');
  assert.equal(padEl.style.flex, '60 0 0');
  assert.equal(mediaEl.style.flex, '300 0 0');

  applyPreviewLeadingPad({ frame, padEl, mediaEl, padDots: 0, padMm: 0, imageWidthPx: 300, imageHeightPx: 240, feedDpi: 300, headDpi: 300, maxHeight: 200 });
  assert.equal(classes.has('has-pad'), false);
  assert.equal(padEl.hidden, true);
  assert.equal(attrs.has('data-pad-mm'), false);
});

test('原生端打印前裁切开关随手选耗材刷新，不支持情形显式传 true/false 均拒', () => {
  const eps = epsonCap();
  eps.fields.expected_media_type = {
    supported: true,
    values: [
      { value: 0, label: '常规标签带', pre_print_cut_supported: true },
      { value: 16, label: '自覆膜标签带', pre_print_cut_supported: true },
      { value: 146, label: '缎带', pre_print_cut_supported: false },
      { value: 151, label: '50 mm 大卷模切', pre_print_cut_supported: false },
    ],
  };
  const base = { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false };
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, expected_media_type: 0 }), true);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, expected_media_type: 16 }), true);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, expected_media_type: 146 }), false);
  assert.equal(isEpsonPrePrintCutVisible(eps, { ...base, expected_media_type: 151 }), false);
  assert.equal(renderEpsonPrePrintCutToggle(eps, { ...base, expected_media_type: 146 }), '');
  assert.equal(renderEpsonPrePrintCutToggle(eps, { ...base, expected_media_type: 151 }), '');

  const coordRibbon = coordinatePrintSettings({ ...base, expected_media_type: 146 }, eps, 'expected_media_type');
  assert.equal(Object.hasOwn(coordRibbon.settings, 'pre_print_cut'), false);

  // Explicit `pre_print_cut: true` on Brother / cut_mode=none / manual forbidden media must fail validation
  const brother = brotherCap();
  assert.throws(
    () => validatePrintSettings({ ...defaultPrintSettings(), mode: 'standard', pre_print_cut: true }, brother),
    /不支持打印前裁切/,
  );
  assert.throws(
    () => validatePrintSettings({ ...defaultPrintSettings(), mode: 'fast', cut_mode: 'none', pre_print_cut: true }, eps),
    /打印前裁切/,
  );
  assert.throws(
    () => validatePrintSettings({ ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', expected_media_type: 151, pre_print_cut: true }, eps),
    /打印前裁切/,
  );
});

test('应修1与2：前端空白已够时开关切刀标识完全一致，自覆膜带实时扫描仅看可打印区', () => {
  // 应修1: When bytes are identical (pre_print_cut_before=false, leading_pad_dots=0), ON and OFF badges MUST be identical.
  const badgeOn = preCutBadgeDescriptor({
    adapter: 'epson_labelworks',
    physical_index: 0,
    pre_print_cut_before: false,
    leading_pad_dots: 0,
    leading_pad_mm: 0,
    profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
    settings: { cut_mode: 'each_label', pre_print_cut: true },
  });
  const badgeOff = preCutBadgeDescriptor({
    adapter: 'epson_labelworks',
    physical_index: 0,
    pre_print_cut_before: false,
    leading_pad_dots: 0,
    leading_pad_mm: 0,
    profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
    settings: { cut_mode: 'each_label', pre_print_cut: false },
  });
  assert.ok(badgeOn, 'ON with sufficient leading blank must still show consistent non-cut badge');
  assert.deepEqual(badgeOn, badgeOff);
  assert.equal(badgeOn.label, '打印前不裁切');

  // 应修2: 24 mm self-laminating tape (300 dpi, 248x240, white zone y < 60).
  // Line 1 'A' at y=20, x=180..220; Line 2 'WWWWW' in laminate zone y=100, x=15..220; Line 3 'A' at y=180, x=180..220.
  const w = 248;
  const h = 240;
  const data = new Uint8ClampedArray(w * h * 4).fill(255);
  const paint = (x0, x1, y0, y1) => {
    for (let y = y0; y < y1; y++) {
      for (let x = x0; x < x1; x++) {
        const idx = (y * w + x) * 4;
        data[idx] = 0; data[idx + 1] = 0; data[idx + 2] = 0; data[idx + 3] = 255;
      }
    }
  };
  paint(180, 220, 10, 40);
  paint(15, 220, 90, 140);
  paint(180, 220, 170, 200);
  const canvas = { width: w, height: h, getContext: () => ({ getImageData: () => ({ data }) }) };

  const lamCap = epsonCap({ dpi: 300, headToCutterDots: 60 });
  lamCap.loaded_media = { width_mm: 24, media_type: 16 };
  const lamProfile = {
    ...lamCap.modes[0],
    tape_width_mm: 24,
    label_shape: {
      kind: 'self_laminating',
      laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false },
    },
  };
  const padSelfLam = computeLiveQuickPreCutPad({
    canvas,
    capabilities: lamCap,
    settings: { cut_mode: 'each_label', pre_print_cut: false, mirror: false, expected_media_type: 16 },
    profile: lamProfile,
  });
  assert.deepEqual(padSelfLam, { padDots: 0, padMm: 0 }, 'self-laminating tape must ignore ink in laminate zone');

  const stdCap = epsonCap({ dpi: 300, headToCutterDots: 60 });
  stdCap.loaded_media = { width_mm: 24, media_type: 0 };
  const padStd = computeLiveQuickPreCutPad({
    canvas,
    capabilities: stdCap,
    settings: { cut_mode: 'each_label', pre_print_cut: false, mirror: false, expected_media_type: 0 },
    profile: { ...stdCap.modes[0], tape_width_mm: 24 },
  });
  assert.equal(padStd.padDots, 45, 'standard tape sees ink at x=15 -> pads 60 - 15 = 45 dots');
});

test('拦路3（原生端）：跨品牌静态拆分各页使用对应分段位图/分辨率/切刀，动态估算带上限标识', () => {
  // Brother primary (360 dpi, 360x150, chain_print=true) + Epson v1 (300 dpi, 300x240, pre_print_cut=false)
  const crossSplit = {
    printer: { id: 'p-pt', adapter: 'brother_raster' },
    request: {
      split: true,
      settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', chain_print: true },
    },
    preview: {
      dispatch_mode: 'pool',
      profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360 },
      effective_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', chain_print: true },
      source_pages: [{ png_base64: 'BROTHER_PNG', width: 360, height: 150 }],
      output_order: [0, 0, 0, 0],
      cut_after: [true, true, true, false],
      half_cut_after: [false, false, false, false],
      half_cut_requested: false,
      leading_pad_dots: [0, 0, 0, 0],
      leading_pad_mm: [0, 0, 0, 0],
      pre_print_cut_before: [false, false, false, false],
      variants: [
        { variant_id: 'primary', eligible: true, use_primary_pages: true, profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360 } },
        {
          variant_id: 'v1',
          eligible: true,
          use_primary_pages: false,
          profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
          effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
          source_pages: [{ png_base64: 'EPSON_PNG', width: 300, height: 240 }],
          output_order: [0, 0, 0, 0],
          cut_after: [true, true, true, true],
          half_cut_after: [false, false, false, false],
        },
      ],
      split_plan: {
        total_pages: 4,
        split_active: true,
        segments: [
          {
            page_start: 1, page_end: 2, page_count: 2, variant_id: 'primary',
            cut_after: [true, true], half_cut_after: [false, false],
            leading_pad_dots: [0, 0], leading_pad_mm: [0, 0], pre_print_cut_before: [false, false],
            effective_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', chain_print: false },
          },
          {
            page_start: 3, page_end: 4, page_count: 2, variant_id: 'v1',
            cut_after: [true, true], half_cut_after: [false, false],
            leading_pad_dots: [60, 0], leading_pad_mm: [5.08, 0], pre_print_cut_before: [false, false],
            effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
          },
        ],
      },
    },
  };

  // Segment 1 (Brother non-final last page): Brother bitmap/dpi + full cut (chain_print cleared)
  const ptLast = nativeDisplayPage(crossSplit, 1, 'primary');
  assert.equal(ptLast.png_base64, 'BROTHER_PNG');
  assert.equal(ptLast.profile.feed_dpi, 360);
  assert.equal(ptLast.cut_after, true);
  assert.equal(ptLast.settings.chain_print, false);

  // Segment 2 (Epson first page): MUST use Epson v1 bitmap, width/height, 300 dpi profile, and 60-dot pad
  const epsFirst = nativeDisplayPage(crossSplit, 2, 'primary');
  assert.equal(epsFirst.png_base64, 'EPSON_PNG', 'Epson split segment must use Epson variant bitmap');
  assert.equal(epsFirst.width, 300);
  assert.equal(epsFirst.height, 240);
  assert.equal(epsFirst.profile.feed_dpi, 300);
  assert.equal(epsFirst.profile.adapter, 'epson_labelworks');
  assert.equal(epsFirst.leading_pad_dots, 60);
  assert.equal(epsFirst.leading_pad_mm, 5.08);
  assert.equal(epsFirst.pre_print_cut_estimated, false);

  // Dynamic pool estimation propagates pre_print_cut_estimated to page & badge
  const dynOff = {
    printer: { id: 'p-eps', adapter: 'epson_labelworks' },
    request: { settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false } },
    preview: {
      dispatch_mode: 'pool',
      auto_distribute: true,
      pre_print_cut_estimated: true,
      profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
      effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
      source_pages: [{ png_base64: 'EPSON_PNG', width: 300, height: 240 }],
      output_order: [0, 0, 0, 0],
      cut_after: [true, true, true, true],
      half_cut_after: [false, false, false, false],
      half_cut_requested: false,
      leading_pad_dots: [60, 60, 60, 60],
      leading_pad_mm: [5.08, 5.08, 5.08, 5.08],
      pre_print_cut_before: [false, false, false, false],
    },
  };
  const dynP2 = nativeDisplayPage(dynOff, 2, 'primary');
  assert.equal(dynP2.pre_print_cut_estimated, true);
  assert.equal(dynP2.leading_pad_dots, 60);
  const dynBadge = preCutBadgeDescriptor(dynP2);
  assert.equal(dynBadge.label, '打印前不裁切');
  assert.match(dynBadge.tip, /前端最多补空白/);

  // Single-device pool selecting non-primary variant uses selected variant's bitmap/profile
  const singleSelectedNonPrimary = {
    printer: { id: 'p-pt', adapter: 'brother_raster' },
    request: { settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' } },
    preview: {
      dispatch_mode: 'pool',
      auto_distribute: false,
      scheduling: {
        selected_printer_id: 'p-eps',
        candidates: [
          { printer_id: 'p-pt', eligible: true, variant_id: 'primary', rank: 2 },
          { printer_id: 'p-eps', eligible: true, variant_id: 'v1', rank: 1 },
        ],
      },
      profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360 },
      effective_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label' },
      source_pages: [{ png_base64: 'BROTHER_PNG', width: 360, height: 150 }],
      output_order: [0],
      cut_after: [true],
      half_cut_after: [false],
      half_cut_requested: false,
      leading_pad_dots: [45],
      leading_pad_mm: [3.81],
      pre_print_cut_before: [false],
      variants: [
        { variant_id: 'primary', eligible: true, use_primary_pages: true, profile: { adapter: 'brother_raster', feed_dpi: 360, head_dpi: 360 } },
        {
          variant_id: 'v1',
          eligible: true,
          use_primary_pages: false,
          profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
          effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: false },
          source_pages: [{ png_base64: 'EPSON_PNG', width: 300, height: 240 }],
          output_order: [0],
          cut_after: [true],
          half_cut_after: [false],
          leading_pad_dots: [45],
          leading_pad_mm: [3.81],
          pre_print_cut_before: [false],
        },
      ],
    },
  };
  const selPage = nativeDisplayPage(singleSelectedNonPrimary, 0, 'primary');
  assert.equal(selPage.png_base64, 'EPSON_PNG');
  assert.equal(selPage.profile.feed_dpi, 300);
  assert.equal(selPage.leading_pad_dots, 45);
});

test('拦路6与应修3（原生端）：动态半切待定、确定打印前裁切标识与“最多”向上取整', () => {
  // Blocker 6: half_cut_after_uncertain forces "待定" even when cut_after is definite true
  const prepared = {
    printer: { id: 'p-eps', adapter: 'epson_labelworks' },
    request: { settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: true } },
    preview: {
      dispatch_mode: 'pool',
      auto_distribute: true,
      profile: { adapter: 'epson_labelworks', feed_dpi: 300, head_dpi: 300, min_length_dots: 1, max_length_dots: 11811 },
      effective_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', pre_print_cut: true },
      source_pages: [{ png_base64: 'EPS', width: 600, height: 240 }],
      output_order: [0, 0, 0, 0],
      cut_after: [true, true, true, true],
      cut_after_uncertain: [false, false, false, false],
      half_cut_after: [false, false, false, false],
      half_cut_after_uncertain: [true, true, true, true],
      leading_pad_dots: [0, 0, 0, 0],
      leading_pad_mm: [0, 0, 0, 0],
      pre_print_cut_before: [true, false, true, false],
      pre_print_cut_uncertain: [false, true, false, true],
      pre_print_cut_estimated: true,
    },
  };
  const p0 = nativeDisplayPage(prepared, 0);
  const p1 = nativeDisplayPage(prepared, 1);
  assert.equal(p0.half_cut_after_uncertain, true);
  assert.deepEqual(pageCutStatus(p0), { label: '待定', tone: 'pending', tip: '按分配定' });
  assert.deepEqual(pageCutStatus(p1), { label: '待定', tone: 'pending', tip: '按分配定' });

  // Row 3b: page 0 is definite pre_print_cut_before (pre_print_cut_uncertain=false), page 1 is uncertain
  const badge0 = preCutBadgeDescriptor(p0);
  const badge1 = preCutBadgeDescriptor(p1);
  assert.equal(badge0.label, '打印前裁切');
  assert.equal(badge0.tone, 'good');
  assert.equal(badge1.label, '已开打印前裁切');
  assert.equal(badge1.tone, 'off');

  // Row 3c: ceiling rounding for "最多" values (250.0489 mm -> 250.1 mm, exact 250.0 -> 250 mm)
  assert.equal(formatLabelLengthWithUnitCeil(250.0489, 'mm'), '250.1 mm');
  assert.equal(formatLabelLengthWithUnitCeil(250.0, 'mm'), '250 mm');
  assert.equal(formatLabelLengthCeil(250.00000000000003, 'mm'), '250');
  assert.equal(formatLabelLengthWithUnitCeil(5.08, 'mm'), '5.1 mm');
});
