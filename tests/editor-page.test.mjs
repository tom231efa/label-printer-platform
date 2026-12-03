import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, alignSelection, createObject, createState, documentWarnings,
  newDocument, validateDocument,
} from '../web/editor-model.js';
import { autoLengthDocument, cableLayout, objectBounds } from '../web/editor-layouts.js';
import {
  applyDevicePaper, applyUniformFeedMargin, contentBox, crossHeightMm, defaultMarginsForDevice,
  deviceMarginSpec, documentLengthMode, documentMargins, documentMarginUniform,
  documentOrientation, feedLengthMm, formatLength, formatLengthWithUnit,
  getUnitPreference, hasExplicitMargins, lengthModeLabelsForAdapter,
  marginLabelForAdapter, MM_PER_INCH, mmToUnit, orientationLabelsForAdapter,
  pageLayoutWarnings, prepareOutputDocument, rulerTicks, setOrientation,
  setUnitPreference, snapToMarginBox, splitMargins, UNIT_STORAGE_KEY,
  unitDecimals, unitInputStep, unitSuffix, unitToMm, updateMarginsFromDeviceFeed,
} from '../web/editor-page.js';
import { barcodeRenderMultiplier, barcodeRenderPlacement } from '../web/editor-barcode.js';

const near = (actual, expected, tolerance = 1e-6) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};

function brotherCapabilities({
  feedDpi = 360, headDpi = 360, pins = 150, tapeWidthMm = 12,
  minMarginDots = 14, maxMarginDots = 1800, minLengthDots = 57,
  totalMaxLengthDots = 14_173, supported = true, adjustable = true, reason = undefined,
} = {}) {
  const printableHeightMm = pins * MM_PER_INCH / headDpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const minMm = minMarginDots * MM_PER_INCH / feedDpi;
  const maxMm = maxMarginDots * MM_PER_INCH / feedDpi;
  const profile = {
    id: feedDpi === 720 ? 'high_resolution' : feedDpi === 180 ? 'fast' : 'standard',
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    printable_height_points: pins,
    min_length_dots: minLengthDots,
    max_length_dots: totalMaxLengthDots - 2 * minMarginDots,
    total_max_length_dots: totalMaxLengthDots,
    margin_dots: minMarginDots,
    min_margin_dots: minMarginDots,
    max_margin_dots: maxMarginDots,
    actual_margin_mm: minMm,
    tape_width_mm: tapeWidthMm,
    cross_min_margin_mm: crossMinMm,
  };
  const capabilities = {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    loaded_media: { width_mm: tapeWidthMm },
    modes: [profile],
    default_settings: { mode: profile.id, margin_mm: null },
    fields: {
      margin_mm: {
        supported,
        adjustable,
        min: minMm,
        max: maxMm,
        cross_min_mm: crossMinMm,
        ...(reason ? { reason } : {}),
      },
    },
  };
  return { capabilities, profile };
}

function epsonCapabilities({ tapeWidthMm = 24, pins = 240, dpi = 300 } = {}) {
  const printableHeightMm = pins * MM_PER_INCH / dpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const profile = {
    id: 'fast',
    feed_dpi: dpi,
    head_dpi: dpi,
    printable_height_points: pins,
    min_length_dots: 1,
    max_length_dots: 11_811,
    total_max_length_dots: 11_811,
    margin_dots: 0,
    min_margin_dots: 0,
    max_margin_dots: 0,
    actual_margin_mm: 0,
    tape_width_mm: tapeWidthMm,
    cross_min_margin_mm: crossMinMm,
  };
  const capabilities = {
    native: true,
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    loaded_media: { width_mm: tapeWidthMm },
    modes: [profile],
    default_settings: { mode: 'fast', margin_mm: null },
    fields: {
      margin_mm: {
        supported: false,
        adjustable: false,
        min: 0,
        max: 0,
        cross_min_mm: crossMinMm,
        step: null,
        unit: 'mm',
        reason: '余白由画布留白实现，不增加标签长度',
        note: '余白由画布留白实现，不增加标签长度',
      },
    },
  };
  return { capabilities, profile };
}

test('单位换算往返、标尺刻度与本地存储回退不污染文档 JSON', () => {
  near(mmToUnit(25.4, 'in'), 1);
  near(unitToMm(1, 'in'), 25.4);
  near(unitToMm(mmToUnit(60, 'in'), 'in'), 60);
  assert.equal(unitSuffix('mm'), 'mm');
  assert.equal(unitSuffix('in'), 'in');
  assert.equal(unitDecimals('mm'), 2);
  assert.equal(unitDecimals('in'), 3);
  assert.equal(unitInputStep('mm'), 0.1);
  assert.equal(unitInputStep('in'), 0.01);
  assert.equal(formatLength(25.4, 'in'), '1');
  assert.equal(formatLengthWithUnit(12.7, 'in'), '0.5 in');
  assert.equal(formatLengthWithUnit(60, 'mm'), '60 mm');

  const mmTicks = rulerTicks(20, 'mm', 2);
  assert.equal(mmTicks[0].posMm, 0);
  assert.equal(mmTicks[5].posMm, 5);
  assert.equal(mmTicks[5].major, true);
  assert.equal(mmTicks[5].label, '5');

  const inTicks = rulerTicks(30, 'in', 2);
  const halfInch = inTicks.find((t) => Math.abs(t.posMm - 12.7) < 1e-6);
  const oneInch = inTicks.find((t) => Math.abs(t.posMm - 25.4) < 1e-6);
  assert.ok(halfInch && halfInch.major && halfInch.label === '0.5"');
  assert.ok(oneInch && oneInch.major && oneInch.label === '1"');

  const map = new Map();
  const mockStorage = {
    getItem: (k) => map.get(k) ?? null,
    setItem: (k, v) => { map.set(k, String(v)); },
  };
  assert.equal(getUnitPreference(mockStorage), 'mm');
  assert.equal(setUnitPreference('in', mockStorage), 'in');
  assert.equal(map.get(UNIT_STORAGE_KEY), 'in');
  assert.equal(getUnitPreference(mockStorage), 'in');
  map.set(UNIT_STORAGE_KEY, 'pt');
  assert.equal(getUnitPreference(mockStorage), 'mm');

  const brokenStorage = {
    getItem() { throw new Error('blocked'); },
    setItem() { throw new Error('blocked'); },
  };
  assert.equal(getUnitPreference(brokenStorage), 'mm');
  assert.equal(setUnitPreference('in', brokenStorage), 'in');

  // Unit preference is never written into document JSON.
  const doc = newDocument();
  assert.equal(Object.hasOwn(doc, 'unit'), false);
});

test('厂商术语按接入类型区分 Brother 边距 与 Epson 余白/横竖写', () => {
  assert.equal(marginLabelForAdapter('brother_raster'), '边距');
  assert.equal(marginLabelForAdapter('epson_labelworks'), '边距');
  assert.equal(marginLabelForAdapter('ipp'), '边距');
  assert.equal(marginLabelForAdapter(''), '边距');

  assert.deepEqual(orientationLabelsForAdapter('brother_raster'), { landscape: '横向', portrait: '纵向' });
  assert.deepEqual(orientationLabelsForAdapter('epson_labelworks'), { landscape: '横写', portrait: '竖写' });
  assert.deepEqual(orientationLabelsForAdapter(''), { landscape: '横向', portrait: '纵向' });

  assert.deepEqual(lengthModeLabelsForAdapter('brother_raster'), { fixed: '固定', auto: '自动' });
  assert.deepEqual(lengthModeLabelsForAdapter('epson_labelworks'), { fixed: '定长', auto: '自动' });
  assert.deepEqual(lengthModeLabelsForAdapter(''), { fixed: '固定', auto: '自动' });
});

test('Brother 边距拆分优先使用设备进带，并正确处理量化、非对称、下限夹紧与上限补白', () => {
  const { capabilities, profile } = brotherCapabilities();
  const doc = newDocument();
  doc.width_mm = 60;
  doc.height_mm = 10.583;

  // 1. Symmetric 5 mm: prefers hardware feed margin (71 dots ≈ 5.0094 mm), 0 canvas pad.
  doc.margins_mm = { top: 0.71, bottom: 0.71, left: 5, right: 5 };
  const sym = splitMargins(doc, capabilities, profile);
  assert.equal(sym.deviceMarginDots, Math.round(5 * 360 / 25.4));
  near(sym.deviceMarginMm, 71 * 25.4 / 360);
  near(sym.canvasPadStartMm, 0);
  near(sym.canvasPadEndMm, 0);
  near(sym.finalLengthMm, sym.imageLengthMm + 2 * sym.deviceMarginMm, 0.08);
  near(sym.finalLengthMm, 60, 0.08);

  // 2. Asymmetric left=6, right=2: hardware takes min(6, 2)=2 mm (28 dots), excess left pads canvas.
  doc.margins_mm = { top: 0.71, bottom: 0.71, left: 6, right: 2 };
  const asym = splitMargins(doc, capabilities, profile);
  assert.equal(asym.deviceMarginDots, 28);
  near(asym.deviceMarginMm, 28 * 25.4 / 360);
  near(asym.canvasPadStartMm, 6 - asym.deviceMarginMm);
  near(asym.canvasPadEndMm, 2 - asym.deviceMarginMm);
  near(asym.effectiveFeedStartMm, 6, 0.08);
  near(asym.effectiveFeedEndMm, 2, 0.08);

  // 3. Below hardware minimum on feed (0.2 mm < 14 dots ≈ 0.988 mm): feed clamped to 14 dots;
  //    cross canvas is already printable height so 0 mm cross margin is NOT clamped to hardwareCrossMm.
  doc.margins_mm = { top: 0, bottom: 0, left: 0.2, right: 0.2 };
  const low = splitMargins(doc, capabilities, profile);
  assert.equal(low.deviceMarginDots, 14);
  assert.equal(low.startClampedToMin, true);
  assert.equal(low.endClampedToMin, true);
  assert.equal(low.crossStartClampedToMin, false);
  near(low.effectiveCrossStartMm, (12 - 150 * 25.4 / 360) / 2);
  near(low.canvasCrossStartMm, 0);

  // 4. Cross margin is pure canvas inset inside printable height (never double-deducting hardwareCrossMm).
  doc.margins_mm = { top: 2, bottom: 2, left: 2, right: 2 };
  const cross = splitMargins(doc, capabilities, profile);
  assert.equal(cross.crossStartClampedToMin, false);
  near(cross.canvasCrossStartMm, 2);
  near(cross.effectiveCrossStartMm, cross.hardwareCrossMm + 2);

  // 5. Above hardware maximum (140 mm > 127 mm max): 127 mm device + 13 mm canvas padding.
  const longDoc = { ...newDocument(), width_mm: 350, height_mm: 10.583, margins_mm: { top: 1, bottom: 1, left: 140, right: 140 } };
  const high = splitMargins(longDoc, capabilities, profile);
  assert.equal(high.deviceMarginDots, 1800);
  near(high.deviceMarginMm, 127);
  near(high.canvasPadStartMm, 13);
  near(high.canvasPadEndMm, 13);
  near(high.effectiveFeedStartMm, 140, 0.08);
});

test('Brother 高分辨率/高速模式、热缩管 2:1、固定/不支持耗材与 IPP/RAW 边界', () => {
  // HighRes 720 dpi & Fast 180 dpi scale dot limits while preserving physical ~0.988 mm floor.
  for (const [feedDpi, minDots, maxDots] of [[720, 28, 3600], [180, 7, 900]]) {
    const { capabilities, profile } = brotherCapabilities({ feedDpi, minMarginDots: minDots, maxMarginDots: maxDots });
    const doc = { ...newDocument(), width_mm: 60, margins_mm: { top: 1, bottom: 1, left: 0.5, right: 0.5 } };
    const split = splitMargins(doc, capabilities, profile);
    assert.equal(split.deviceMarginDots, minDots);
    near(split.deviceMarginMm, 14 * 25.4 / 360);
  }

  // Brother HS 2:1 (11.7 mm tube, 132 pins, min 28 dots, total max 7087 dots ≈ 500 mm).
  const hs = brotherCapabilities({
    pins: 132, tapeWidthMm: 11.7, minMarginDots: 28, maxMarginDots: 1800,
    minLengthDots: 60, totalMaxLengthDots: 7087,
  });
  const hsSpec = deviceMarginSpec(hs.capabilities, hs.profile);
  near(hsSpec.minDeviceMm, 28 * 25.4 / 360);
  near(hsSpec.crossMinMm, (11.7 - 132 * 25.4 / 360) / 2);
  near(hsSpec.maxFinalMm, Math.floor(7087 * MM_PER_INCH / 360 * 1000) / 1000);
  const hsDefaults = defaultMarginsForDevice(hs.capabilities, hs.profile, 'landscape');
  assert.ok(hsDefaults.left >= hsSpec.minDeviceMm - 1e-6);
  assert.equal(hsDefaults.top, 1);

  // Fixed (unadjustable) margin consumable (e.g. 70 dots fixed) keeps 70 dots and pads excess in canvas.
  const fixed = brotherCapabilities({ minMarginDots: 70, maxMarginDots: 70, adjustable: false });
  const fixedDoc = { ...newDocument(), width_mm: 45, margins_mm: { top: 1, bottom: 1, left: 8, right: 8 } };
  const fixedSplit = splitMargins(fixedDoc, fixed.capabilities, fixed.profile);
  assert.equal(fixedSplit.spec.adjustable, false);
  assert.equal(fixedSplit.deviceMarginDots, 70);
  near(fixedSplit.canvasPadStartMm, 8 - 70 * 25.4 / 360);
  assert.ok(fixedSplit.spec.reason.length > 0);

  // Unsupported margin consumable falls back cleanly to canvas padding only.
  const unsup = brotherCapabilities({ minMarginDots: 0, maxMarginDots: 0, supported: false, adjustable: false, reason: '该耗材不支持进带边距' });
  const unsupSplit = splitMargins(fixedDoc, unsup.capabilities, unsup.profile);
  assert.equal(unsupSplit.spec.supported, false);
  assert.equal(unsupSplit.deviceMarginDots, 0);
  assert.equal(unsupSplit.croppedFeedMm, 0);
  near(unsupSplit.canvasPadStartMm, 8);
  assert.equal(unsupSplit.spec.reason, '该耗材不支持进带边距');

  // IPP / RAW / no device: canvas padding only, 1–1000 mm range.
  const ippSplit = splitMargins(fixedDoc, { native: false, adapter: 'ipp' }, null);
  assert.equal(ippSplit.spec.native, false);
  assert.equal(ippSplit.deviceMarginDots, 0);
  assert.equal(ippSplit.croppedFeedMm, 0);
  near(ippSplit.canvasPadStartMm, 8);
  assert.equal(ippSplit.spec.minFinalMm, 1);
  assert.equal(ippSplit.spec.maxFinalMm, 1000);
});

test('Epson 余白完全由画布留白实现（deviceMarginDots=0，图像长度等于最终长度）并兼容旧文档', () => {
  const { capabilities, profile } = epsonCapabilities({ tapeWidthMm: 24, pins: 240, dpi: 300 });
  const spec = deviceMarginSpec(capabilities, profile);
  assert.equal(spec.native, true);
  assert.equal(spec.hasDeviceMargin, false);
  assert.equal(spec.supported, false);
  assert.equal(spec.adjustable, false);
  assert.equal(spec.minDeviceDots, 0);
  assert.equal(spec.maxDeviceDots, 0);
  assert.ok(spec.crossMinMm > 1.8);

  // 1. 60 mm document with 5 mm margins on 24 mm 300 dpi tape:
  //    deviceMarginDots = 0, image = final = 60 mm (709 dots), canvas padding 5 mm on each side.
  const doc = {
    ...newDocument(),
    width_mm: 60,
    height_mm: 20.32,
    dpi: 300,
    margins_mm: { top: 1.84, bottom: 1.84, left: 5, right: 5 },
    objects: [createObject('text', newDocument(), { x_mm: 5, y_mm: 4, width_mm: 30, height_mm: 10 })],
  };
  const split = splitMargins(doc, capabilities, profile);
  assert.equal(split.deviceMarginDots, 0);
  assert.equal(split.deviceMarginMm, 0);
  assert.equal(split.croppedFeedMm, 0);
  near(split.canvasPadStartMm, 5);
  near(split.canvasPadEndMm, 5);
  near(split.effectiveFeedStartMm, Math.round(5 * 300 / MM_PER_INCH) * MM_PER_INCH / 300);
  near(split.effectiveFeedEndMm, Math.round(5 * 300 / MM_PER_INCH) * MM_PER_INCH / 300);
  near(split.imageLengthMm, 60);
  near(split.finalLengthMm, 60);
  assert.equal(split.imageLengthDots, 709);
  assert.equal(split.finalLengthDots, 709);
  near(split.canvasGuide.left, 5);
  near(split.canvasGuide.right, 5);

  const out = prepareOutputDocument(doc, capabilities, profile);
  assert.equal(out.rotated, false);
  near(out.doc.width_mm, 60);
  near(out.doc.objects[0].x_mm, 5);
  near(out.imageLengthMm, 60);
  near(out.finalLengthMm, 60);

  // 2. Zero margins remain 0 without device clamping (cross-tape hardware edge still reported).
  const zeroDoc = { ...newDocument(), width_mm: 50, height_mm: 20.32, margins_mm: { top: 0, bottom: 0, left: 0, right: 0 } };
  const zeroSplit = splitMargins(zeroDoc, capabilities, profile);
  assert.equal(zeroSplit.deviceMarginDots, 0);
  assert.equal(zeroSplit.effectiveFeedStartMm, 0);
  assert.ok(zeroSplit.hardwareCrossMm > 1.8);

  // 3. Portrait Epson doc rotates -90° CCW without stripping any length.
  const portrait = setOrientation(doc, 'portrait');
  const pOut = prepareOutputDocument(portrait, capabilities, profile);
  assert.equal(pOut.rotated, true);
  assert.equal(pOut.split.deviceMarginDots, 0);
  assert.equal(pOut.split.croppedFeedMm, 0);
  near(pOut.doc.width_mm, 60);
  near(pOut.finalLengthMm, 60);
  assert.equal(pOut.split.imageLengthDots, 709);

  // 4. Legacy Epson document (without margins_mm): full canvas is the image, final length = canvas length.
  const legacyEpson = {
    schema_version: 1,
    width_mm: 50,
    height_mm: 20.32,
    dpi: 300,
    type_id: 'general',
    objects: [{ id: 'obj-e1', type: 'rect', x_mm: 5, y_mm: 2, width_mm: 20, height_mm: 8, rotation: 0, locked: false, stroke_mm: 0.3, fill: 'none' }],
    image_settings: {},
  };
  const legacyOut = prepareOutputDocument(legacyEpson, capabilities, profile, { settingsMarginMm: 5 });
  assert.equal(legacyOut.split.deviceMarginDots, 0);
  assert.equal(legacyOut.split.croppedFeedMm, 0);
  near(legacyOut.doc.width_mm, 50);
  near(legacyOut.doc.objects[0].x_mm, 5);
  near(legacyOut.imageLengthMm, 50);
  near(legacyOut.finalLengthMm, 50);

  // 5. Default margins on Epson stay finite, non-negative, with 1 mm default canvas whitespace.
  const defaults = defaultMarginsForDevice(capabilities, profile, 'landscape');
  assert.deepEqual(defaults, { top: 1, right: 1, bottom: 1, left: 1 });
});

test('旧文档缺省新字段仍可正常打开、校验、对齐、自动定长并保留完整图像长度语义', () => {
  const legacy = {
    schema_version: 1,
    width_mm: 50,
    height_mm: 10.583,
    dpi: 360,
    type_id: 'general',
    objects: [
      { id: 'obj-1', type: 'rect', x_mm: 10, y_mm: 2, width_mm: 20, height_mm: 5, rotation: 0, locked: false, stroke_mm: 0.3, fill: 'none' },
    ],
    image_settings: {},
  };
  assert.doesNotThrow(() => validateDocument(legacy));
  assert.equal(hasExplicitMargins(legacy), false);
  assert.equal(documentOrientation(legacy), 'landscape');
  assert.equal(documentLengthMode(legacy), 'fixed');
  assert.deepEqual(documentMargins(legacy), { top: 0, right: 0, bottom: 0, left: 0 });

  // Legacy alignment still aligns to 0 mm.
  const state = createState();
  state.document = structuredClone(legacy);
  state.selection = new Set(['obj-1']);
  alignSelection(state, 'left');
  near(state.document.objects[0].x_mm, 0);

  // Legacy autoLengthDocument keeps its 2 mm fallback on each end.
  const fitted = autoLengthDocument(legacy);
  near(fitted.width_mm, 24);
  near(objectBounds(fitted.objects[0]).left, 2);

  // Legacy native output does NOT clip the canvas and adds device margin to final length.
  const { capabilities, profile } = brotherCapabilities();
  const out = prepareOutputDocument(legacy, capabilities, profile, { settingsMarginMm: 3 });
  near(out.doc.width_mm, 50);
  near(out.doc.objects[0].x_mm, 10);
  assert.equal(out.split.croppedFeedMm, 0);
  assert.equal(out.split.deviceMarginDots, Math.round(3 * 360 / 25.4));
  near(out.finalLengthMm, 50 + 2 * out.split.deviceMarginMm, 0.08);
});

test('自动长度按文档实际边距（含 0 边距、非对称与纵向）及设备上下限计算', () => {
  // 1. Zero feed margins on modern doc -> tight to object width.
  const zeroDoc = { ...newDocument(), margins_mm: { top: 0, bottom: 0, left: 0, right: 0 } };
  zeroDoc.objects = [createObject('rect', zeroDoc, { x_mm: 15, y_mm: 4, width_mm: 18, height_mm: 6 })];
  const zeroFit = autoLengthDocument(zeroDoc);
  near(zeroFit.width_mm, 18);
  near(objectBounds(zeroFit.objects[0]).left, 0);

  // 2. Asymmetric margins left=6, right=1.5 -> width = 18 + 7.5 = 25.5, object starts at 6.
  const asymDoc = { ...newDocument(), margins_mm: { top: 1, bottom: 1, left: 6, right: 1.5 }, margin_uniform: false };
  asymDoc.objects = [createObject('rect', asymDoc, { x_mm: 15, y_mm: 4, width_mm: 18, height_mm: 6 })];
  const asymFit = autoLengthDocument(asymDoc);
  near(asymFit.width_mm, 25.5);
  near(objectBounds(asymFit.objects[0]).left, 6);
  near(asymFit.width_mm - objectBounds(asymFit.objects[0]).right, 1.5);

  // 3. Portrait auto-length computes height_mm using top/bottom margins and respects minLengthMm.
  const portrait = setOrientation(newDocument(), 'portrait');
  portrait.margins_mm = { top: 5, bottom: 3, left: 1, right: 1 };
  portrait.objects = [createObject('rect', portrait, { x_mm: 4, y_mm: 20, width_mm: 8, height_mm: 12 })];
  const pFit = autoLengthDocument(portrait, { minLengthMm: 25 });
  near(pFit.width_mm, portrait.width_mm);
  near(pFit.height_mm, 25); // 12 + 5 + 3 = 20 < minLengthMm 25 -> clamped to 25
  near(objectBounds(pFit.objects[0]).top, 5);
});

test('纵向/横向切换交换宽高与边距轴，保留对象左上角坐标，原生输出按 -90° CCW 旋转并扣除设备进带', () => {
  const land = newDocument();
  land.width_mm = 60;
  land.height_mm = 18;
  land.margins_mm = { top: 1, bottom: 1.5, left: 5, right: 3 };
  land.objects = [
    createObject('text', land, {
      x_mm: 6, y_mm: 2, width_mm: 20, height_mm: 8,
      shadow: true, shadow_x_mm: 0.4, shadow_y_mm: 0.2,
    }),
  ];
  land.guide_regions = [{ x_mm: 2, y_mm: 1, width_mm: 10, height_mm: 16, label: '引导区' }];

  const portrait = setOrientation(land, 'portrait');
  assert.equal(portrait.orientation, 'portrait');
  near(portrait.width_mm, 18);
  near(portrait.height_mm, 60);
  near(feedLengthMm(portrait), 60);
  near(crossHeightMm(portrait), 18);
  assert.deepEqual(portrait.margins_mm, { top: 5, bottom: 3, left: 1, right: 1.5 });
  // Object coordinates stay relative to top-left without distortion.
  near(portrait.objects[0].x_mm, 6);
  near(portrait.objects[0].y_mm, 2);
  near(portrait.objects[0].width_mm, 20);
  near(portrait.objects[0].height_mm, 8);

  // Round-trip back to landscape restores paper and margins identically.
  const back = setOrientation(portrait, 'landscape');
  assert.equal(back.orientation, 'landscape');
  near(back.width_mm, 60);
  near(back.height_mm, 18);
  assert.deepEqual(back.margins_mm, land.margins_mm);

  // Native output of portrait doc rotates -90° CCW and subtracts 2 * deviceMarginMm.
  const { capabilities, profile } = brotherCapabilities({ pins: 234, tapeWidthMm: 18 });
  const pDoc = setOrientation(newDocument(), 'portrait');
  pDoc.width_mm = 16.51;
  pDoc.height_mm = 60;
  pDoc.margins_mm = { top: 5, bottom: 5, left: 1, right: 1 };
  pDoc.objects = [
    createObject('text', pDoc, {
      x_mm: 2, y_mm: 8, width_mm: 12, height_mm: 10, rotation: 0,
      shadow: true, shadow_x_mm: 0.5, shadow_y_mm: 0.2,
    }),
  ];
  pDoc.guide_regions = [{ x_mm: 1, y_mm: 10, width_mm: 14, height_mm: 20, label: '绕线' }];

  const prepared = prepareOutputDocument(pDoc, capabilities, profile);
  assert.equal(prepared.rotated, true);
  assert.equal(prepared.doc.orientation, 'landscape');
  near(prepared.doc.height_mm, 16.51);
  near(prepared.doc.width_mm, 60 - 2 * prepared.split.deviceMarginMm);
  near(prepared.finalLengthMm, 60, 0.08);
  const rotatedObj = prepared.doc.objects[0];
  assert.equal(rotatedObj.rotation, -90);
  // Portrait center (cx=8, cy=13) -> rotated center (ncx=13 - crop, ncy=16.51 - 8 = 8.51).
  near(rotatedObj.x_mm + rotatedObj.width_mm / 2, 13 - prepared.split.deviceMarginMm);
  near(rotatedObj.y_mm + rotatedObj.height_mm / 2, 16.51 - 8);
  near(rotatedObj.shadow_x_mm, 0.5);
  near(rotatedObj.shadow_y_mm, 0.2);
  // Guide region rotated and shifted along feed axis.
  near(prepared.doc.guide_regions[0].x_mm, 10 - prepared.split.deviceMarginMm);
  near(prepared.doc.guide_regions[0].y_mm, 16.51 - 1 - 14);
  near(prepared.doc.guide_regions[0].width_mm, 20);
  near(prepared.doc.guide_regions[0].height_mm, 14);

  // Tiling keeps full rotated feed length without cropping device margins.
  const tiled = prepareOutputDocument(pDoc, capabilities, profile, { tiling: true });
  assert.equal(tiled.rotated, true);
  near(tiled.doc.width_mm, 60);
});

test('线缆版式在纵向下生成竖排画布并保持物理长度', () => {
  const portrait = setOrientation(newDocument(), 'portrait');
  const flag = cableLayout(portrait, { id: 'cable_flag', layout: 'flag', width_mm: 80, height_mm: 18 }, { flagLength: 20, flagWrap: 15 });
  assert.equal(flag.orientation, 'portrait');
  near(flag.width_mm, 18);
  near(flag.height_mm, 55);
  assert.equal(flag.guide_regions.length, 1);
  near(flag.guide_regions[0].height_mm, 15);
  near(flag.guide_regions[0].width_mm, 18);
});

test('边距框吸附、双向边距同步、固定长度越界警告与文档校验', () => {
  const doc = newDocument();
  doc.width_mm = 60;
  doc.height_mm = 20;
  doc.margins_mm = { top: 2, bottom: 2, left: 5, right: 5 };
  const box = contentBox(doc);
  near(box.x_mm, 5);
  near(box.y_mm, 2);
  near(box.width_mm, 50);
  near(box.height_mm, 16);

  const snapped = snapToMarginBox({ x_mm: 5.3, y_mm: 1.7, width_mm: 10, height_mm: 6 }, box, 0.5);
  assert.equal(snapped.snappedX, true);
  assert.equal(snapped.snappedY, true);
  near(snapped.x, 5);
  near(snapped.y, 2);

  const far = snapToMarginBox({ x_mm: 12, y_mm: 5, width_mm: 10, height_mm: 6 }, box, 0.5);
  assert.equal(far.snappedX, false);
  assert.equal(far.snappedY, false);

  // Bidirectional sync preserves asymmetric delta when individual margins are enabled.
  doc.margins_mm = { top: 1, bottom: 1, left: 6, right: 2 };
  doc.margin_uniform = false;
  updateMarginsFromDeviceFeed(doc, 4, 0.7);
  near(doc.margins_mm.left, 8);
  near(doc.margins_mm.right, 4);
  near(doc.margins_mm.top, 1);
  assert.equal(documentMarginUniform(doc), false);

  applyUniformFeedMargin(doc, 3, 1.2);
  near(doc.margins_mm.left, 3);
  near(doc.margins_mm.right, 3);
  near(doc.margins_mm.top, 1.2);
  assert.equal(documentMarginUniform(doc), true);

  // Overflow warning when object crosses margin line or fixed length exceeds device range.
  const { capabilities, profile } = brotherCapabilities({ pins: 150, tapeWidthMm: 12, totalMaxLengthDots: 7087 });
  const warnDoc = { ...newDocument(), width_mm: 60, height_mm: 10.583, margins_mm: { top: 1, bottom: 1, left: 5, right: 5 } };
  warnDoc.objects = [createObject('rect', warnDoc, { x_mm: 1, y_mm: 2, width_mm: 10, height_mm: 5 })];
  const warnings = documentWarnings(warnDoc, {}, null, 0, { capabilities, profile });
  assert.ok(warnings.some((w) => w.includes('超出边距线')));

  const tooLong = { ...newDocument(), width_mm: 600, height_mm: 10.583, margins_mm: { top: 1, bottom: 1, left: 2, right: 2 } };
  const lenWarnings = pageLayoutWarnings(tooLong, capabilities, profile);
  assert.ok(lenWarnings.some((w) => w.includes('超出范围')));

  // Validation rejects bad orientation, length_mode, margin_uniform, or oversized margin sums.
  assert.throws(() => validateDocument({ ...newDocument(), orientation: 'diagonal' }), /方向/);
  assert.throws(() => validateDocument({ ...newDocument(), length_mode: 'infinite' }), /长度模式/);
  assert.throws(() => validateDocument({ ...newDocument(), margin_uniform: 'yes' }), /边距设置/);
  assert.throws(() => validateDocument({ ...newDocument(), margins_mm: { top: -1, right: 0, bottom: 0, left: 0 } }), /0–500/);
  assert.throws(() => validateDocument({ ...newDocument(), width_mm: 20, margins_mm: { top: 0, right: 10, bottom: 0, left: 10 } }), /左右边距之和/);
  assert.throws(() => validateDocument({ ...newDocument(), height_mm: 10, margins_mm: { top: 5, right: 0, bottom: 5, left: 0 } }), /上下边距之和/);
});

test('Brother FLe 21×45 mm 定长且固定 70 点边距，精确生成 496 点图像并兼容旧文档', () => {
  const fixedMarginMm = 70 * MM_PER_INCH / 360;
  const crossMinMm = (21 - 254 * MM_PER_INCH / 360) / 2;
  const profile = {
    id: 'standard',
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 254,
    min_length_dots: 496,
    max_length_dots: 496,
    total_max_length_dots: 636,
    margin_dots: 70,
    min_margin_dots: 70,
    max_margin_dots: 70,
    actual_margin_mm: fixedMarginMm,
    tape_width_mm: 21,
    cross_min_margin_mm: crossMinMm,
  };
  const capabilities = {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    loaded_media: { width_mm: 21 },
    modes: [profile],
    default_settings: { mode: 'standard', margin_mm: fixedMarginMm },
    fields: {
      margin_mm: {
        supported: false,
        adjustable: false,
        fixed: fixedMarginMm,
        min: fixedMarginMm,
        max: fixedMarginMm,
        cross_min_mm: crossMinMm,
        reason: 'FLe 预切旗帜边距固定为 70 点（约 4.94 mm），不可调整',
      },
      mirror: { supported: false, reason: 'FLe 预切旗帜不支持镜像打印' },
    },
  };

  const spec = deviceMarginSpec(capabilities, profile);
  assert.equal(spec.fixedLength, true);
  assert.equal(spec.hasDeviceMargin, true);
  assert.equal(spec.supported, false);
  assert.equal(spec.adjustable, false);
  near(spec.fixedImageLengthMm, 496 * MM_PER_INCH / 360);
  near(spec.fixedFinalLengthMm, 636 * MM_PER_INCH / 360);
  near(spec.minFinalMm, spec.fixedFinalLengthMm);
  near(spec.maxFinalMm, spec.fixedFinalLengthMm);
  assert.match(spec.reason, /70 点/);

  // Explicit-margin FLe document strips 2 * 70 dots and produces exact 496-dot printable image.
  const doc = newDocument();
  doc.width_mm = spec.fixedFinalLengthMm;
  doc.height_mm = 254 * MM_PER_INCH / 360;
  doc.margins_mm = defaultMarginsForDevice(capabilities, profile, 'landscape');
  const out = prepareOutputDocument(doc, capabilities, profile);
  assert.equal(out.split.deviceMarginDots, 70);
  assert.equal(Math.round(out.doc.width_mm * 360 / MM_PER_INCH), 496);
  near(out.finalLengthMm, 636 * MM_PER_INCH / 360);
  assert.deepEqual(pageLayoutWarnings(doc, capabilities, profile), []);

  // Legacy FLe document (without margins_mm) uses exact 496-dot printable width and adds 2 * 70 dots.
  const legacyFle = {
    schema_version: 1,
    width_mm: spec.fixedImageLengthMm,
    height_mm: 254 * MM_PER_INCH / 360,
    dpi: 360,
    type_id: 'general',
    objects: [],
  };
  const legacyOut = prepareOutputDocument(legacyFle, capabilities, profile);
  assert.equal(legacyOut.split.croppedFeedMm, 0);
  assert.equal(legacyOut.split.deviceMarginDots, 70);
  assert.equal(legacyOut.split.imageLengthDots, 496);
  assert.equal(legacyOut.split.finalLengthDots, 636);
  assert.deepEqual(pageLayoutWarnings(legacyFle, capabilities, profile), []);

  // Brother HS 3:1 (5.2 mm / 40 pins, 28-dot min margin, 7087 total max).
  const hs3 = brotherCapabilities({
    pins: 40, tapeWidthMm: 5.2, minMarginDots: 28, maxMarginDots: 1800,
    minLengthDots: 60, totalMaxLengthDots: 7087,
  });
  const hs3Spec = deviceMarginSpec(hs3.capabilities, hs3.profile);
  assert.equal(hs3Spec.fixedLength, false);
  near(hs3Spec.minDeviceMm, 28 * MM_PER_INCH / 360);
  near(hs3Spec.crossMinMm, (5.2 - 40 * MM_PER_INCH / 360) / 2);
});

test('纵向文档旋转输出与非方形 DPI 下条码仍保持整数像素对齐', () => {
  // Portrait doc with barcode at fractional position, prepared for Brother 360×360 native output.
  const { capabilities, profile } = brotherCapabilities({ pins: 234, tapeWidthMm: 18 });
  const pDoc = setOrientation(newDocument(), 'portrait');
  pDoc.width_mm = 16.51;
  pDoc.height_mm = 60;
  pDoc.margins_mm = { top: 2, bottom: 2, left: 1, right: 1 };
  pDoc.objects = [
    createObject('barcode', pDoc, {
      x_mm: 2.33, y_mm: 7.77, width_mm: 12, height_mm: 14, rotation: 0,
      symbology: 'QR_CODE', text: 'PORT-01', scale: 3,
    }),
  ];
  const prepared = prepareOutputDocument(pDoc, capabilities, profile);
  const rotatedBc = prepared.doc.objects[0];
  assert.equal(rotatedBc.rotation, -90);

  const place360 = barcodeRenderPlacement(rotatedBc, 87, 87, {
    sizeMode: 'px', effectiveScale: 3, feedDpi: 360, headDpi: 360,
  });
  assert.equal(place360.q, 3);
  assert.equal(place360.quarter, true);
  assert.equal(place360.multiplier, 1);
  assert.equal(Number.isInteger(place360.leftDev), true);
  assert.equal(Number.isInteger(place360.topDev), true);
  assert.equal(place360.spanX, 87);
  assert.equal(place360.spanY, 87);

  // Brother HighRes 720×360 with -90° rotated barcode doubles feed-axis pixels cleanly.
  const place720 = barcodeRenderPlacement(rotatedBc, 87, 87, {
    sizeMode: 'px', effectiveScale: 3, feedDpi: 720, headDpi: 360,
  });
  assert.equal(place720.spanX, 174);
  assert.equal(place720.spanY, 87);
  assert.equal(Number.isInteger(place720.leftDev), true);
  assert.equal(Number.isInteger(place720.topDev), true);

  // Brother Fast 180×360 with -90° rotated 1D barcode having odd height 61 and even scale 2:
  // multiplier 1 would give 30.5 feed pixels (rejected); multiplier 2 gives 61 exact integer pixels.
  assert.equal(
    barcodeRenderMultiplier(180, 100, 120, 61, {
      sizeMode: 'px', effectiveScale: 2, feedDpi: 180, headDpi: 360, rotation: -90,
    }),
    0,
  );
  assert.equal(
    barcodeRenderMultiplier(260, 140, 120, 61, {
      sizeMode: 'px', effectiveScale: 2, feedDpi: 180, headDpi: 360, rotation: -90,
    }),
    2,
  );

  // Non-90° rotation is still rejected.
  assert.throws(
    () => barcodeRenderPlacement({ ...rotatedBc, rotation: -45 }, 87, 87, { feedDpi: 360, headDpi: 360 }),
    /90°/,
  );
});

test('M2 已有显式边距草稿在 applyDevicePaper 后不被抬高至默认值，跨带保留 0 mm 且画布引导框对齐', () => {
  // Explicit 0 mm draft on Epson 24mm (crossMinMm = 1.84) must remain 0 mm on all 4 sides.
  const ep = epsonCapabilities({ tapeWidthMm: 24, pins: 240, dpi: 300 });
  const zeroDraft = {
    ...newDocument(),
    width_mm: 60,
    height_mm: 20.32,
    margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
    margin_uniform: true,
  };
  applyDevicePaper(zeroDraft, ep.capabilities, ep.profile, 24);
  assert.deepEqual(zeroDraft.margins_mm, { top: 0, right: 0, bottom: 0, left: 0 });

  // Explicit 2 mm template draft on Epson 24mm must remain 2 mm on all 4 sides and canvasGuide == 2 mm.
  const tplDraft = {
    ...newDocument(),
    width_mm: 60,
    height_mm: 20.32,
    margins_mm: { top: 2, right: 2, bottom: 2, left: 2 },
    margin_uniform: true,
  };
  applyDevicePaper(tplDraft, ep.capabilities, ep.profile, 24);
  assert.deepEqual(tplDraft.margins_mm, { top: 2, right: 2, bottom: 2, left: 2 });
  const tplBox = contentBox(tplDraft, ep.capabilities, ep.profile);
  near(tplBox.x_mm, 2);
  near(tplBox.y_mm, 2);
  near(tplBox.width_mm, 56);
  near(tplBox.height_mm, 20.32 - 4);

  // Explicit 0 mm draft on Brother PT 360 dpi clamps feed to hardware floor (0.99 mm) while keeping cross at 0 mm.
  const pt = brotherCapabilities({ pins: 320, tapeWidthMm: 24 });
  const ptZero = {
    ...newDocument(),
    width_mm: 60,
    height_mm: 320 * MM_PER_INCH / 360,
    margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
    margin_uniform: true,
  };
  applyDevicePaper(ptZero, pt.capabilities, pt.profile, 24);
  assert.deepEqual(ptZero.margins_mm, { top: 0, right: 0.99, bottom: 0, left: 0.99 });
  assert.equal(ptZero.margin_uniform, false);
});
