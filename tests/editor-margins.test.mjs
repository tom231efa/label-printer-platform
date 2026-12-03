import test from 'node:test';
import assert from 'node:assert/strict';
import { newDocument, validateDocument } from '../web/editor-model.js';
import {
  DEFAULT_MARGINS, MM_PER_INCH, defaultMarginsForDevice, splitMargins,
} from '../web/editor-page.js';
import {
  MIN_CONTENT_MM, areAllMarginsEqual, evaluateMarginEdit, evaluateMarginLockToggle,
  formatActualMarginSummary, inspectMarginGroups, marginAxisLimits,
} from '../web/editor-margins.js';

const near = (actual, expected, tolerance = 1e-6) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};

function brotherCtx({
  pins = 150, tapeWidthMm = 12, feedDpi = 360, headDpi = 360,
  minMarginDots = 14, maxMarginDots = 1800, minLengthDots = 57,
  maxLengthDots = 14145, supported = true, adjustable = true, reason = '',
} = {}) {
  const printableHeightMm = pins * MM_PER_INCH / headDpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const minMm = minMarginDots * MM_PER_INCH / feedDpi;
  const maxMm = maxMarginDots * MM_PER_INCH / feedDpi;
  const profile = {
    id: 'standard',
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    printable_height_points: pins,
    min_length_dots: minLengthDots,
    max_length_dots: maxLengthDots,
    total_max_length_dots: maxLengthDots + 2 * minMarginDots,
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
    default_settings: { mode: 'standard', margin_mm: null },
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
  return { printer: { adapter: 'brother_raster' }, capabilities, profile };
}

function epsonCtx({ pins = 240, tapeWidthMm = 24, dpi = 300 } = {}) {
  const printableHeightMm = pins * MM_PER_INCH / dpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const profile = {
    id: 'fast',
    feed_dpi: dpi,
    head_dpi: dpi,
    printable_height_points: pins,
    min_length_dots: 1,
    max_length_dots: 11811,
    total_max_length_dots: 11811,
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
        reason: '余白由画布留白实现，不增加标签长度',
      },
    },
  };
  return { printer: { adapter: 'epson_labelworks' }, capabilities, profile };
}

test('锁上联动与解锁分别设置，交集边界校验与默认锁上状态', () => {
  const doc = newDocument();
  assert.deepEqual(doc.margins_mm, DEFAULT_MARGINS);
  assert.equal(areAllMarginsEqual(doc.margins_mm), true);
  assert.equal(doc.margin_uniform, true);

  const initial = inspectMarginGroups(doc);
  assert.equal(initial.locked, true);
  assert.equal(initial.vertical, 1);
  assert.equal(initial.horizontal, 1);

  // 1. Locked: changing vertical updates all 4 sides together.
  const lockedEditV = evaluateMarginEdit(doc, { axis: 'vertical', valueMm: 3.5, locked: true });
  assert.equal(lockedEditV.ok, true);
  assert.deepEqual(lockedEditV.margins, { top: 3.5, right: 3.5, bottom: 3.5, left: 3.5 });
  assert.equal(lockedEditV.marginUniform, true);
  doc.margins_mm = lockedEditV.margins;

  // Locked: changing horizontal also updates all 4 sides together.
  const lockedEditH = evaluateMarginEdit(doc, { axis: 'horizontal', valueMm: 1.5, locked: true });
  assert.equal(lockedEditH.ok, true);
  assert.deepEqual(lockedEditH.margins, { top: 1.5, right: 1.5, bottom: 1.5, left: 1.5 });
  doc.margins_mm = lockedEditH.margins;

  // 2. Locked intersection check on 60 x 24 mm: max vertical is (24 - MIN_CONTENT_MM)/2 = 11.5,
  //    max horizontal is 29.5 -> intersection max is 11.5. Entering 12 while locked is rejected!
  const limits = marginAxisLimits(doc);
  near(limits.vertical.max, (24 - MIN_CONTENT_MM) / 2);
  near(limits.horizontal.max, (60 - MIN_CONTENT_MM) / 2);
  near(limits.locked.max, 11.5);

  const lockedTooBig = evaluateMarginEdit(doc, { axis: 'horizontal', valueMm: 12, locked: true });
  assert.equal(lockedTooBig.ok, false);
  assert.match(lockedTooBig.error, /过大/);

  // 3. Unlock: keeps current values, sets margin_uniform = false, allows independent edits.
  const unlocked = evaluateMarginLockToggle(doc, false);
  assert.equal(unlocked.ok, true);
  assert.equal(unlocked.marginUniform, false);
  assert.deepEqual(unlocked.margins, { top: 1.5, right: 1.5, bottom: 1.5, left: 1.5 });
  doc.margins_mm = unlocked.margins;
  doc.margin_uniform = unlocked.marginUniform;
  assert.equal(inspectMarginGroups(doc).locked, false);

  // Now horizontal 12 mm is accepted (<= 29.5) while vertical stays 1.5 mm.
  const freeH = evaluateMarginEdit(doc, { axis: 'horizontal', valueMm: 12, locked: false });
  assert.equal(freeH.ok, true);
  assert.deepEqual(freeH.margins, { top: 1.5, right: 12, bottom: 1.5, left: 12 });
  doc.margins_mm = freeH.margins;

  // Vertical 12 mm is still rejected (> 11.5).
  const freeVBad = evaluateMarginEdit(doc, { axis: 'vertical', valueMm: 12, locked: false });
  assert.equal(freeVBad.ok, false);
  assert.match(freeVBad.error, /过大/);

  // Vertical 4 mm is accepted while horizontal stays 12 mm.
  const freeV = evaluateMarginEdit(doc, { axis: 'vertical', valueMm: 4, locked: false });
  assert.equal(freeV.ok, true);
  assert.deepEqual(freeV.margins, { top: 4, right: 12, bottom: 4, left: 12 });
  doc.margins_mm = freeV.margins;

  // Re-locking clamps into intersection [0, 11.5] and binds all four sides equal.
  const relocked = evaluateMarginLockToggle(doc, true);
  assert.equal(relocked.ok, true);
  assert.equal(relocked.marginUniform, true);
  assert.deepEqual(relocked.margins, { top: 11.5, right: 11.5, bottom: 11.5, left: 11.5 });
});

test('旧文档三种页边距情形正确读入且不丢失四边非对称数据', () => {
  // Case 1: Four sides equal (even without margin_uniform) -> locked.
  const equalLegacy = {
    schema_version: 1, width_mm: 60, height_mm: 24, dpi: 360,
    margins_mm: { top: 3, right: 3, bottom: 3, left: 3 }, objects: [],
  };
  const g1 = inspectMarginGroups(equalLegacy);
  assert.equal(g1.locked, true);
  assert.equal(g1.vertical, 3);
  assert.equal(g1.horizontal, 3);
  assert.equal(g1.verticalMixed, false);
  assert.equal(g1.horizontalMixed, false);

  // Case 2: top == bottom and left == right, vertical != horizontal (even with legacy margin_uniform: true) -> unlocked.
  const pairLegacy = {
    schema_version: 1, width_mm: 60, height_mm: 24, dpi: 360,
    margins_mm: { top: 0, right: 2, bottom: 0, left: 2 }, margin_uniform: true, objects: [],
  };
  const pairBefore = structuredClone(pairLegacy.margins_mm);
  const g2 = inspectMarginGroups(pairLegacy);
  assert.equal(g2.locked, false);
  assert.equal(g2.vertical, 0);
  assert.equal(g2.horizontal, 2);
  assert.equal(g2.verticalMixed, false);
  assert.equal(g2.horizontalMixed, false);
  assert.deepEqual(pairLegacy.margins_mm, pairBefore);

  // Case 3: Asymmetric top != bottom or left != right -> unlocked, keeps all 4 values untouched, marks mixed.
  const asymLegacy = {
    schema_version: 1, width_mm: 60, height_mm: 24, dpi: 360,
    margins_mm: { top: 4, right: 1.5, bottom: 2.5, left: 5 }, margin_uniform: false, objects: [],
  };
  const asymBefore = structuredClone(asymLegacy.margins_mm);
  const g3 = inspectMarginGroups(asymLegacy);
  assert.equal(g3.locked, false);
  assert.equal(g3.verticalMixed, true);
  assert.equal(g3.horizontalMixed, true);
  assert.equal(g3.vertical, null);
  assert.equal(g3.horizontal, null);
  assert.deepEqual(asymLegacy.margins_mm, asymBefore);

  // Editing only vertical sets top & bottom to new value while keeping left=5, right=1.5 untouched!
  const editV = evaluateMarginEdit(asymLegacy, { axis: 'vertical', valueMm: 2, locked: false });
  assert.equal(editV.ok, true);
  assert.deepEqual(editV.margins, { top: 2, right: 1.5, bottom: 2, left: 5 });
  assert.doesNotThrow(() => validateDocument({ ...asymLegacy, margins_mm: editV.margins }));
});

test('各类不合理输入被拒绝、不改文档，设备最小留白与点阵量化显示正确', () => {
  const doc = newDocument();
  const before = structuredClone(doc.margins_mm);

  // Unreasonable values rejected without mutating doc.
  for (const bad of [Number.NaN, Number.POSITIVE_INFINITY, -0.1, -5, 500.1, 11.6, 12, 30]) {
    const res = evaluateMarginEdit(doc, { axis: 'vertical', valueMm: bad, locked: true });
    assert.equal(res.ok, false, `expected ${bad} to be rejected`);
    assert.ok(res.error.length > 0 && res.error.length <= 24, `error concise: ${res.error}`);
    assert.deepEqual(doc.margins_mm, before);
  }

  // Brother 12mm (printable 10.583 mm, minDeviceMm ≈ 0.99, crossMinMm ≈ 0.71):
  const br = brotherCtx({ pins: 150, tapeWidthMm: 12 });
  const brDoc = { ...newDocument(), width_mm: 60, height_mm: 150 * MM_PER_INCH / 360 };
  brDoc.margins_mm = defaultMarginsForDevice(br.capabilities, br.profile, 'landscape');
  assert.equal(areAllMarginsEqual(brDoc.margins_mm), true);

  // Below Brother minimum feed margin -> clamped to device minimum with short notice.
  const lowBr = evaluateMarginEdit(brDoc, {
    axis: 'horizontal', valueMm: 0.3, locked: true, capabilities: br.capabilities, profile: br.profile,
  });
  assert.equal(lowBr.ok, true);
  assert.equal(lowBr.clampedToMin, true);
  assert.ok(lowBr.appliedMm >= br.profile.actual_margin_mm - 1e-6);
  assert.match(lowBr.notice, /最小/);

  // Above Brother vertical max (~4.79 mm) while locked -> rejected!
  const bigBr = evaluateMarginEdit(brDoc, {
    axis: 'horizontal', valueMm: 5, locked: true, capabilities: br.capabilities, profile: br.profile,
  });
  assert.equal(bigBr.ok, false);
  assert.match(bigBr.error, /过大/);

  // Quantized readout for 2 mm at 360 dpi shows actual rounded 1.98 mm (28 dots).
  brDoc.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  const brActual = formatActualMarginSummary(splitMargins(brDoc, br.capabilities, br.profile), 'mm', inspectMarginGroups(brDoc));
  assert.match(brActual, /1\.98/);

  // Brother FLe fixed 70-dot feed margin cannot be locked, feed axis is fixed, cross axis remains editable.
  const fle = brotherCtx({
    pins: 254, tapeWidthMm: 21, minMarginDots: 70, maxMarginDots: 70,
    minLengthDots: 496, maxLengthDots: 496, supported: false, adjustable: false,
    reason: 'FLe 预切旗帜边距固定为 70 点（约 4.94 mm），不可调整',
  });
  const fleDoc = { ...newDocument(), width_mm: 636 * MM_PER_INCH / 360, height_mm: 254 * MM_PER_INCH / 360 };
  fleDoc.margins_mm = defaultMarginsForDevice(fle.capabilities, fle.profile, 'landscape');
  assert.equal(inspectMarginGroups(fleDoc).locked, false);
  assert.equal(evaluateMarginLockToggle(fleDoc, true, { capabilities: fle.capabilities, profile: fle.profile }).ok, false);
  assert.equal(evaluateMarginEdit(fleDoc, { axis: 'horizontal', valueMm: 6, locked: false, capabilities: fle.capabilities, profile: fle.profile }).ok, false);
  assert.equal(evaluateMarginEdit(fleDoc, { axis: 'vertical', valueMm: 3, locked: false, capabilities: fle.capabilities, profile: fle.profile }).ok, true);
  assert.match(formatActualMarginSummary(splitMargins(fleDoc, fle.capabilities, fle.profile), 'mm'), /固定 4\.94/);

  // Epson 24mm (canvas whitespace only): horizontal 0 mm allowed when unlocked.
  const ep = epsonCtx({ pins: 240, tapeWidthMm: 24, dpi: 300 });
  const epDoc = { ...newDocument(), width_mm: 60, height_mm: 240 * MM_PER_INCH / 300, dpi: 300 };
  epDoc.margins_mm = defaultMarginsForDevice(ep.capabilities, ep.profile, 'landscape');
  assert.equal(areAllMarginsEqual(epDoc.margins_mm), true);
  const epZeroH = evaluateMarginEdit(epDoc, {
    axis: 'horizontal', valueMm: 0, locked: false, capabilities: ep.capabilities, profile: ep.profile,
  });
  assert.equal(epZeroH.ok, true);
  assert.equal(epZeroH.clampedToMin, false);
  assert.equal(epZeroH.margins.left, 0);
  assert.equal(epZeroH.margins.right, 0);
});

test('M2 全系列最小边距与默认边距：跨带不二次扣除、保留硬件进带下限、模切允许 0 mm', () => {
  // 1. Epson 24mm (60 x 20.32 mm, crossMinMm = 1.84 mm): default 1 mm uniform, min 0 mm on all 4 sides, 1 mm & 0 mm accepted while locked.
  const ep = epsonCtx({ pins: 240, tapeWidthMm: 24, dpi: 300 });
  const epDefaults = defaultMarginsForDevice(ep.capabilities, ep.profile, 'landscape');
  assert.deepEqual(epDefaults, { top: 1, right: 1, bottom: 1, left: 1 });
  const epDoc = { ...newDocument(), width_mm: 60, height_mm: 240 * MM_PER_INCH / 300, dpi: 300, margins_mm: epDefaults };
  const epLim = marginAxisLimits(epDoc, ep.capabilities, ep.profile);
  assert.equal(epLim.vertical.minInput, 0);
  assert.equal(epLim.horizontal.minInput, 0);
  assert.equal(epLim.locked.minInput, 0);
  const epOne = evaluateMarginEdit(epDoc, { axis: 'horizontal', valueMm: 1, locked: true, capabilities: ep.capabilities, profile: ep.profile });
  assert.equal(epOne.ok, true);
  assert.equal(epOne.clampedToMin, false);
  assert.deepEqual(epOne.margins, { top: 1, right: 1, bottom: 1, left: 1 });
  const epZeroLocked = evaluateMarginEdit(epDoc, { axis: 'vertical', valueMm: 0, locked: true, capabilities: ep.capabilities, profile: ep.profile });
  assert.equal(epZeroLocked.ok, true);
  assert.equal(epZeroLocked.clampedToMin, false);
  assert.deepEqual(epZeroLocked.margins, { top: 0, right: 0, bottom: 0, left: 0 });
  const epActualOne = formatActualMarginSummary(splitMargins(epDoc, ep.capabilities, ep.profile), 'mm', inspectMarginGroups(epDoc));
  assert.equal(epActualOne, '实际 1.02 mm');

  // 2. Brother PT 360 dpi (24mm): default 1 mm uniform; feed min 0.99 mm, cross min 0 mm.
  const pt360 = brotherCtx({ pins: 320, tapeWidthMm: 24, feedDpi: 360, headDpi: 360, minMarginDots: 14 });
  const pt360Defaults = defaultMarginsForDevice(pt360.capabilities, pt360.profile, 'landscape');
  assert.deepEqual(pt360Defaults, { top: 1, right: 1, bottom: 1, left: 1 });
  const pt360Doc = { ...newDocument(), width_mm: 60, height_mm: 320 * MM_PER_INCH / 360, margins_mm: pt360Defaults };
  const pt360Lim = marginAxisLimits(pt360Doc, pt360.capabilities, pt360.profile);
  assert.equal(pt360Lim.horizontal.minInput, 0.99);
  assert.equal(pt360Lim.vertical.minInput, 0);

  // 3. Brother PT 180 dpi (24mm): feed hardware floor 1.98 mm retained; cross defaults to 1 mm & editable to 0 mm.
  const pt180 = brotherCtx({ pins: 128, tapeWidthMm: 24, feedDpi: 180, headDpi: 180, minMarginDots: 14, maxMarginDots: 900 });
  const pt180Defaults = defaultMarginsForDevice(pt180.capabilities, pt180.profile, 'landscape');
  assert.deepEqual(pt180Defaults, { top: 1, right: 1.98, bottom: 1, left: 1.98 });
  const pt180Doc = { ...newDocument(), width_mm: 60, height_mm: 128 * MM_PER_INCH / 180, dpi: 180, margins_mm: pt180Defaults, margin_uniform: false };
  const pt180Lim = marginAxisLimits(pt180Doc, pt180.capabilities, pt180.profile);
  assert.equal(pt180Lim.horizontal.minInput, 1.98);
  assert.equal(pt180Lim.vertical.minInput, 0);

  // 4. Brother TD modern continuous (min_margin_dots = 0, cross_min_margin_mm = 1.53): default 1 mm, min 0 mm all sides.
  const tdModernProfile = {
    id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 649,
    min_length_dots: 142, max_length_dots: 11811, total_max_length_dots: 11811,
    margin_dots: 0, min_margin_dots: 0, max_margin_dots: 1500, actual_margin_mm: 0,
    tape_width_mm: 58, cross_min_margin_mm: 1.53, media_shape: 'continuous',
  };
  const tdModernCaps = {
    native: true, adapter: 'brother_tdrj', model: 'TD-4550DNWB',
    loaded_media: { width_mm: 58 }, modes: [tdModernProfile],
    fields: { margin_mm: { supported: true, adjustable: true, min: 0, max: 127, continuous_min: 0, continuous_max: 127, cross_min_mm: 1.53 } },
  };
  assert.deepEqual(defaultMarginsForDevice(tdModernCaps, tdModernProfile, 'landscape'), { top: 1, right: 1, bottom: 1, left: 1 });
  const tdDoc = { ...newDocument(), width_mm: 60, height_mm: 649 * MM_PER_INCH / 300, dpi: 300, margins_mm: { top: 1, right: 1, bottom: 1, left: 1 } };
  const tdLim = marginAxisLimits(tdDoc, tdModernCaps, tdModernProfile);
  assert.equal(tdLim.horizontal.minInput, 0);
  assert.equal(tdLim.vertical.minInput, 0);

  // 5. Brother QL/QL2 die-cut (fixed: 0.0, min_margin_dots: 0): default 1 mm, all 4 sides editable down to 0 mm (not locked!).
  const qlDieProfile = {
    id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 306,
    min_length_dots: 991, max_length_dots: 991, total_max_length_dots: 991,
    margin_dots: 0, min_margin_dots: 0, max_margin_dots: 0, actual_margin_mm: 0,
    tape_width_mm: 29, label_length_mm: 90, cross_min_margin_mm: 1.55, media_shape: 'rectangular',
  };
  const qlDieCaps = {
    native: true, adapter: 'brother_ql', model: 'QL-820NWB',
    loaded_media: { width_mm: 29, length_mm: 90, kind: 'die_cut' }, modes: [qlDieProfile],
    fields: { margin_mm: { supported: false, adjustable: false, fixed: 0, min: 0, max: 0, continuous_min: 2.9633, continuous_max: 127, cross_min_mm: 1.55 } },
  };
  assert.deepEqual(defaultMarginsForDevice(qlDieCaps, qlDieProfile, 'landscape'), { top: 1, right: 1, bottom: 1, left: 1 });
  const qlDieDoc = { ...newDocument(), width_mm: 991 * MM_PER_INCH / 300, height_mm: 306 * MM_PER_INCH / 300, dpi: 300, margins_mm: { top: 1, right: 1, bottom: 1, left: 1 } };
  const qlDieLim = marginAxisLimits(qlDieDoc, qlDieCaps, qlDieProfile);
  assert.equal(qlDieLim.horizontal.fixed, false);
  assert.equal(qlDieLim.horizontal.minInput, 0);
  assert.equal(qlDieLim.vertical.minInput, 0);
  const qlDieZero = evaluateMarginEdit(qlDieDoc, { axis: 'horizontal', valueMm: 0, locked: true, capabilities: qlDieCaps, profile: qlDieProfile });
  assert.equal(qlDieZero.ok, true);
  assert.deepEqual(qlDieZero.margins, { top: 0, right: 0, bottom: 0, left: 0 });

  // 6. Brother QL continuous (35 dots @ 300 dpi = 2.97 mm): feed floor 2.97 mm retained, cross defaults 1 mm & min 0 mm.
  const qlContProfile = {
    id: 'standard', feed_dpi: 300, head_dpi: 300, printable_height_points: 696,
    min_length_dots: 150, max_length_dots: 11811, total_max_length_dots: 11881,
    margin_dots: 35, min_margin_dots: 35, max_margin_dots: 1500, actual_margin_mm: 35 * MM_PER_INCH / 300,
    tape_width_mm: 62, cross_min_margin_mm: 1.53, media_shape: 'continuous',
  };
  const qlContCaps = {
    native: true, adapter: 'brother_ql', model: 'QL-820NWB',
    loaded_media: { width_mm: 62, kind: 'continuous' }, modes: [qlContProfile],
    fields: { margin_mm: { supported: true, adjustable: true, min: 35 * MM_PER_INCH / 300, max: 127, continuous_min: 35 * MM_PER_INCH / 300, continuous_max: 127, cross_min_mm: 1.53 } },
  };
  assert.deepEqual(defaultMarginsForDevice(qlContCaps, qlContProfile, 'landscape'), { top: 1, right: 2.97, bottom: 1, left: 2.97 });
  const qlContDoc = { ...newDocument(), width_mm: 60, height_mm: 696 * MM_PER_INCH / 300, dpi: 300, margins_mm: { top: 1, right: 2.97, bottom: 1, left: 2.97 }, margin_uniform: false };
  const qlContLim = marginAxisLimits(qlContDoc, qlContCaps, qlContProfile);
  assert.equal(qlContLim.horizontal.minInput, 2.97);
  assert.equal(qlContLim.vertical.minInput, 0);
});
