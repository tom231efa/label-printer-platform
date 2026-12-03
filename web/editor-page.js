// Pure page geometry, margin splitting, orientation, length bounds and mm/inch unit helpers.
// No DOM dependencies so every calculation can be unit-tested directly under Node.
//
// Vendor page-model notes:
// - Brother Raster 1.02 pp.17–18 (confirmed on real PT-P950NW): total label length = image_dots + 2 * margin_dots (ESC i d per end).
// - Portrait orientation maps top/bottom margins to the tape-feed axis and rotates output -90 deg CCW.
// - Epson LW-Z5000 (confirmed on real hardware 2026-11-29): page command L is final label length
//   and T counts leading blank columns in send order without adding/shifting/scaling; Epson margins
//   are implemented purely as canvas whitespace.
// - Epson borderless printing is unsupported on networked LabelWorks models and is omitted.

import {
  DEFAULT_MARGINS,
  MM_PER_INCH,
  crossMargins,
  documentLengthMode,
  documentMargins,
  documentOrientation,
  feedLengthMm,
  feedMargins,
  hasExplicitMargins,
  setCrossHeightMm,
  setFeedLengthMm,
} from './editor-page-units.js';

export {
  DEFAULT_MARGINS,
  MM_PER_INCH,
  UNIT_STORAGE_KEY,
  ZERO_MARGINS,
  applyUniformFeedMargin,
  crossHeightMm,
  crossMargins,
  displayLabelLengthMm,
  documentLengthMode,
  documentMarginUniform,
  documentMargins,
  documentOrientation,
  feedLengthMm,
  feedMargins,
  formatLabelLength,
  formatLabelLengthCeil,
  formatLabelLengthWithUnit,
  formatLabelLengthWithUnitCeil,
  formatLength,
  formatLengthWithUnit,
  getUnitPreference,
  hasExplicitMargins,
  lengthModeLabelsForAdapter,
  marginLabelForAdapter,
  mmToUnit,
  orientationLabelsForAdapter,
  rulerTicks,
  setCrossHeightMm,
  setFeedLengthMm,
  setOrientation,
  setUnitPreference,
  unitDecimals,
  unitInputStep,
  unitSuffix,
  unitToMm,
  updateMarginsFromDeviceFeed,
} from './editor-page-units.js';

const MAX_EDGE_DOTS = 20_000;
const EPS = 1e-4;

// --- Backend capability interpretation ---

/** Extracts device margin and length limits strictly from backend capabilities/profile (no hardcoded model tables). */
export function deviceMarginSpec(capabilities, profile) {
  if (!capabilities?.native || !profile) {
    return {
      native: false, adapter: capabilities?.adapter || '', hasDeviceMargin: false, supported: false, adjustable: false,
      fixedLength: false, fixedImageLengthMm: null, fixedFinalLengthMm: null, feedDpi: null, headDpi: null,
      minDeviceDots: 0, maxDeviceDots: 0, minDeviceMm: 0, maxDeviceMm: 0, printableHeightMm: null, tapeWidthMm: null,
      crossMinMm: 0, minImageDots: 0, maxImageDots: 0, totalMaxDots: 0, minFinalMm: 1, maxFinalMm: 1000,
      reason: capabilities?.adapter === 'ipp' || capabilities?.adapter === 'raw_tcp' ? '该设备不支持设置设备边距' : '',
    };
  }
  if (profile.upright_bitmap) {
    const b = capabilities.size_bounds || {};
    const minW = Number.isFinite(b.min_width_mm) ? b.min_width_mm : 15;
    const maxW = Number.isFinite(b.max_width_mm) ? b.max_width_mm : 108;
    const minL = Number.isFinite(b.min_length_mm) ? b.min_length_mm : 10;
    const maxL = Number.isFinite(b.max_length_mm) ? b.max_length_mm : 2000;
    return {
      native: true, upright: true, adapter: capabilities.adapter, hasDeviceMargin: false, supported: false, adjustable: false,
      fixedLength: false, fixedImageLengthMm: null, fixedFinalLengthMm: null, feedDpi: profile.feed_dpi, headDpi: profile.head_dpi,
      minDeviceDots: 0, maxDeviceDots: 0, minDeviceMm: 0, maxDeviceMm: 0, printableHeightMm: profile.label_length_mm ?? maxL,
      tapeWidthMm: profile.label_width_mm ?? null, crossMinMm: 0, minImageDots: 1, maxImageDots: profile.max_bitmap_height_dots || 20000,
      totalMaxDots: profile.max_bitmap_height_dots || 20000, minFinalMm: minL, maxFinalMm: maxL, minWidthMm: minW, maxWidthMm: maxW, reason: '',
    };
  }
  const field = capabilities.fields?.margin_mm || {};
  const feedDpi = profile.feed_dpi;
  const headDpi = profile.head_dpi;
  const contOverride = profile.media_shape === 'continuous'
    && Number.isFinite(field.continuous_max) && field.continuous_max > (field.continuous_min ?? 0);
  const supported = field.supported !== false || contOverride;
  const fixedMarginMm = !contOverride && Number.isFinite(field.fixed) ? field.fixed : null;
  const effMinMm = contOverride ? field.continuous_min : field.min;
  const effMaxMm = contOverride ? field.continuous_max : field.max;
  const minDeviceDots = Number.isInteger(profile.min_margin_dots)
    ? profile.min_margin_dots
    : (Number.isFinite(effMinMm) ? Math.max(0, Math.round(effMinMm * feedDpi / MM_PER_INCH)) : 0);
  const maxDeviceDots = Number.isInteger(profile.max_margin_dots)
    ? profile.max_margin_dots
    : (Number.isFinite(effMaxMm) ? Math.max(minDeviceDots, Math.round(effMaxMm * feedDpi / MM_PER_INCH)) : Math.round(127 * feedDpi / MM_PER_INCH));
  const minDeviceMm = minDeviceDots * MM_PER_INCH / feedDpi;
  const maxDeviceMm = maxDeviceDots * MM_PER_INCH / feedDpi;
  const hasFixedDeviceMargin = fixedMarginMm !== null && fixedMarginMm > EPS;
  const hasDeviceMargin = supported || hasFixedDeviceMargin || minDeviceDots > 0;
  const adjustable = supported && (contOverride || field.adjustable !== false) && minDeviceDots < maxDeviceDots;
  const printableHeightMm = profile.printable_height_points * MM_PER_INCH / headDpi;
  const rawTape = Number.isFinite(profile.tape_width_mm)
    ? profile.tape_width_mm
    : Number(capabilities.loaded_media?.width_mm);
  const tapeWidthMm = Number.isFinite(rawTape) && rawTape > 0 ? rawTape : null;
  const crossMinMm = Number.isFinite(profile.cross_min_margin_mm)
    ? Math.max(0, profile.cross_min_margin_mm)
    : Number.isFinite(field.cross_min_mm)
      ? Math.max(0, field.cross_min_mm)
      : (tapeWidthMm !== null ? Math.max(0, (tapeWidthMm - printableHeightMm) / 2) : 0);
  const minImageDots = profile.min_length_dots;
  const maxImageDots = profile.max_length_dots;
  const fixedLength = minImageDots === maxImageDots;
  const isBrother = ['brother_raster', 'brother_ql', 'brother_ql2', 'brother_tdrj'].includes(capabilities.adapter);
  const defaultDots = Number.isInteger(profile.margin_dots) ? profile.margin_dots : minDeviceDots;
  const totalMaxDots = Number.isInteger(profile.total_max_length_dots)
    ? profile.total_max_length_dots
    : (isBrother ? maxImageDots + 2 * defaultDots : maxImageDots);
  const minFinalDots = minImageDots + 2 * (hasDeviceMargin ? minDeviceDots : 0);
  const fixedImageLengthMm = fixedLength ? minImageDots * MM_PER_INCH / feedDpi : null;
  const fixedFinalLengthMm = fixedLength ? minFinalDots * MM_PER_INCH / feedDpi : null;
  const minFinalMm = fixedLength
    ? fixedFinalLengthMm
    : Math.max(1, Math.ceil(minFinalDots * MM_PER_INCH / feedDpi * 1000) / 1000);
  const maxReachableDots = Math.min(totalMaxDots, MAX_EDGE_DOTS + (hasDeviceMargin ? 2 * maxDeviceDots : 0));
  const maxFinalMm = fixedLength
    ? fixedFinalLengthMm
    : Math.min(1000, Math.floor(maxReachableDots * MM_PER_INCH / feedDpi * 1000) / 1000);
  const reason = !supported && hasDeviceMargin
    ? (field.reason || `当前耗材设备边距固定为 ${Number(minDeviceMm.toFixed(2))} mm`)
    : !supported
      ? (field.reason || '当前耗材不支持调整设备边距')
      : !adjustable
        ? (field.reason || `当前耗材设备边距固定为 ${Number(minDeviceMm.toFixed(2))} mm`)
        : '';
  return {
    native: true,
    adapter: capabilities.adapter,
    hasDeviceMargin,
    supported,
    adjustable,
    fixedLength,
    customSize: Boolean(profile.custom_size),
    fixedImageLengthMm,
    fixedFinalLengthMm,
    feedDpi,
    headDpi,
    minDeviceDots,
    maxDeviceDots,
    minDeviceMm,
    maxDeviceMm,
    printableHeightMm,
    tapeWidthMm,
    crossMinMm,
    minImageDots,
    maxImageDots,
    totalMaxDots,
    minFinalMm,
    maxFinalMm: Math.max(minFinalMm, maxFinalMm),
    reason,
  };
}

/**
 * Splits user-requested four-side margins into hardware feed margin (`margin_mm` / `margin_dots`)
 * plus canvas white padding, and computes cross-tape unprintable edge + canvas inset.
 *
 * Priority on the feed axis: prefer hardware feed margin within `[minDeviceDots, maxDeviceDots]`
 * (and constrained so image width remains valid for the protocol), padding any remainder or
 * asymmetry in canvas pixels.
 */
export function splitMargins(doc, capabilities = null, profile = null, { deviceMarginDotsOverride = null, settingsMarginMm = null } = {}) {
  const spec = deviceMarginSpec(capabilities, profile);
  const orientation = documentOrientation(doc);
  const explicit = hasExplicitMargins(doc);
  const margins = documentMargins(doc);
  const feed = feedMargins(doc);
  const cross = crossMargins(doc);
  const feedLen = feedLengthMm(doc);

  let deviceMarginDots = 0;
  let deviceMarginMm = 0;
  let canvasPadStartMm = feed.start;
  let canvasPadEndMm = feed.end;
  let effectiveFeedStartMm = feed.start;
  let effectiveFeedEndMm = feed.end;
  let imageLengthMm = feedLen;
  let imageLengthDots = spec.feedDpi ? Math.round(feedLen * spec.feedDpi / MM_PER_INCH) : null;
  let finalLengthMm = feedLen;
  let finalLengthDots = imageLengthDots;
  let croppedFeedMm = 0;
  let startClampedToMin = false;
  let endClampedToMin = false;

  if (spec.native && spec.hasDeviceMargin) {
    if (!explicit) {
      // Legacy document without margins_mm: preserve full canvas as image and add device feed margins.
      if (Number.isFinite(settingsMarginMm) && spec.adjustable) {
        const requestedDots = Math.round(settingsMarginMm * spec.feedDpi / MM_PER_INCH);
        deviceMarginDots = Math.max(spec.minDeviceDots, Math.min(spec.maxDeviceDots, requestedDots));
      } else {
        deviceMarginDots = Number.isInteger(profile?.margin_dots) ? profile.margin_dots : spec.minDeviceDots;
      }
      deviceMarginMm = deviceMarginDots * MM_PER_INCH / spec.feedDpi;
      canvasPadStartMm = 0;
      canvasPadEndMm = 0;
      effectiveFeedStartMm = deviceMarginMm;
      effectiveFeedEndMm = deviceMarginMm;
      imageLengthMm = feedLen;
      imageLengthDots = Math.round(feedLen * spec.feedDpi / MM_PER_INCH);
      finalLengthDots = imageLengthDots + 2 * deviceMarginDots;
      finalLengthMm = finalLengthDots * MM_PER_INCH / spec.feedDpi;
      croppedFeedMm = 0;
    } else {
      const totalDots = Math.round(feedLen * spec.feedDpi / MM_PER_INCH);
      const maxByMinImage = Math.floor((totalDots - spec.minImageDots) / 2);
      const upperDots = Math.max(spec.minDeviceDots, Math.min(spec.maxDeviceDots, maxByMinImage));
      if (!spec.adjustable) {
        deviceMarginDots = spec.minDeviceDots;
      } else if (Number.isInteger(deviceMarginDotsOverride)) {
        deviceMarginDots = Math.max(spec.minDeviceDots, Math.min(upperDots, deviceMarginDotsOverride));
      } else {
        const symmetric = Math.max(0, Math.min(feed.start, feed.end));
        const desiredDots = Math.round(symmetric * spec.feedDpi / MM_PER_INCH);
        deviceMarginDots = Math.max(spec.minDeviceDots, Math.min(upperDots, desiredDots));
      }
      deviceMarginMm = deviceMarginDots * MM_PER_INCH / spec.feedDpi;
      canvasPadStartMm = Math.max(0, feed.start - deviceMarginMm);
      canvasPadEndMm = Math.max(0, feed.end - deviceMarginMm);
      const padStartDots = Math.round(canvasPadStartMm * spec.feedDpi / MM_PER_INCH);
      const padEndDots = Math.round(canvasPadEndMm * spec.feedDpi / MM_PER_INCH);
      effectiveFeedStartMm = deviceMarginMm + padStartDots * MM_PER_INCH / spec.feedDpi;
      effectiveFeedEndMm = deviceMarginMm + padEndDots * MM_PER_INCH / spec.feedDpi;
      startClampedToMin = feed.start < deviceMarginMm - EPS;
      endClampedToMin = feed.end < deviceMarginMm - EPS;
      imageLengthMm = Math.max(0, feedLen - 2 * deviceMarginMm);
      imageLengthDots = Math.round(imageLengthMm * spec.feedDpi / MM_PER_INCH);
      finalLengthDots = imageLengthDots + 2 * deviceMarginDots;
      finalLengthMm = finalLengthDots * MM_PER_INCH / spec.feedDpi;
      croppedFeedMm = deviceMarginMm;
    }
  } else if (spec.native && spec.feedDpi) {
    // Native printer without device feed margin (e.g. Epson, where L is final length and T counts leading blank columns):
    // margins are pure canvas whitespace, quantized to feed dots; image length equals final length.
    const padStartDots = Math.round(canvasPadStartMm * spec.feedDpi / MM_PER_INCH);
    const padEndDots = Math.round(canvasPadEndMm * spec.feedDpi / MM_PER_INCH);
    effectiveFeedStartMm = padStartDots * MM_PER_INCH / spec.feedDpi;
    effectiveFeedEndMm = padEndDots * MM_PER_INCH / spec.feedDpi;
  }

  const hardwareCrossMm = spec.crossMinMm;
  // On printable-area canvases, cross height is already the printable span (excluding hardware cross borders).
  const canvasCrossStartMm = explicit ? Math.max(0, cross.start) : 0;
  const canvasCrossEndMm = explicit ? Math.max(0, cross.end) : 0;
  const effectiveCrossStartMm = hardwareCrossMm + canvasCrossStartMm;
  const effectiveCrossEndMm = hardwareCrossMm + canvasCrossEndMm;
  const crossStartClampedToMin = false;
  const crossEndClampedToMin = false;

  const canvasFeedStartMm = explicit ? Math.max(deviceMarginMm, feed.start) : 0;
  const canvasFeedEndMm = explicit ? Math.max(deviceMarginMm, feed.end) : 0;
  const canvasGuide = orientation === 'portrait'
    ? { top: canvasFeedStartMm, bottom: canvasFeedEndMm, left: canvasCrossStartMm, right: canvasCrossEndMm }
    : { left: canvasFeedStartMm, right: canvasFeedEndMm, top: canvasCrossStartMm, bottom: canvasCrossEndMm };

  const effectiveSides = orientation === 'portrait'
    ? { top: effectiveFeedStartMm, bottom: effectiveFeedEndMm, left: effectiveCrossStartMm, right: effectiveCrossEndMm }
    : { left: effectiveFeedStartMm, right: effectiveFeedEndMm, top: effectiveCrossStartMm, bottom: effectiveCrossEndMm };

  return {
    spec,
    orientation,
    explicit,
    desired: margins,
    deviceMarginDots,
    deviceMarginMm,
    canvasPadStartMm,
    canvasPadEndMm,
    effectiveFeedStartMm,
    effectiveFeedEndMm,
    hardwareCrossMm,
    canvasCrossStartMm,
    canvasCrossEndMm,
    effectiveCrossStartMm,
    effectiveCrossEndMm,
    effectiveSides,
    canvasGuide,
    imageLengthMm,
    imageLengthDots,
    finalLengthMm,
    finalLengthDots,
    croppedFeedMm,
    startClampedToMin,
    endClampedToMin,
    crossStartClampedToMin,
    crossEndClampedToMin,
  };
}

/** Inside-margin content box in canvas coordinates (used by overlay guides, alignment and snapping). */
export function contentBox(doc, capabilities = null, profile = null) {
  const split = splitMargins(doc, capabilities, profile);
  const g = split.canvasGuide;
  const x = Math.max(0, Math.min(doc.width_mm, g.left));
  const y = Math.max(0, Math.min(doc.height_mm, g.top));
  const width = Math.max(0, doc.width_mm - g.left - g.right);
  const height = Math.max(0, doc.height_mm - g.top - g.bottom);
  return { x_mm: x, y_mm: y, width_mm: width, height_mm: height, guide: g, split };
}

/**
 * Snaps a candidate object rectangle `(x, y, width, height)` to the margin guide edges and center
 * when within `thresholdMm`. Returns `{ x, y, snappedX, snappedY }`.
 */
export function snapToMarginBox(rect, box, thresholdMm) {
  let x = rect.x_mm;
  let y = rect.y_mm;
  let snappedX = false;
  let snappedY = false;
  if (!box || box.width_mm <= 0 || box.height_mm <= 0 || !Number.isFinite(thresholdMm) || thresholdMm <= 0) {
    return { x, y, snappedX, snappedY };
  }
  const xTargets = [
    box.x_mm,
    box.x_mm + box.width_mm - rect.width_mm,
    box.x_mm + (box.width_mm - rect.width_mm) / 2,
  ];
  let bestDx = thresholdMm + 1;
  for (const target of xTargets) {
    const dist = Math.abs(rect.x_mm - target);
    if (dist <= thresholdMm && dist < bestDx) { bestDx = dist; x = target; snappedX = true; }
  }
  const yTargets = [
    box.y_mm,
    box.y_mm + box.height_mm - rect.height_mm,
    box.y_mm + (box.height_mm - rect.height_mm) / 2,
  ];
  let bestDy = thresholdMm + 1;
  for (const target of yTargets) {
    const dist = Math.abs(rect.y_mm - target);
    if (dist <= thresholdMm && dist < bestDy) { bestDy = dist; y = target; snappedY = true; }
  }
  return { x, y, snappedX, snappedY };
}

/**
 * Prepares a document for native rendering:
 * 1. For Portrait documents on native devices, rotates -90° CCW so feed-axis becomes horizontal
 *    (portrait top -> leading edge x=0, portrait bottom -> trailing edge x=feed_length).
 * 2. When explicit margins are present and not tiling, strips the device-supplied feed margin
 *    from both ends so `image_length + 2 * device_margin = final_length`.
 */
export function prepareOutputDocument(document, capabilities = null, profile = null, { tiling = false, deviceMarginDotsOverride = null, settingsMarginMm = null } = {}) {
  const split = splitMargins(document, capabilities, profile, { deviceMarginDotsOverride, settingsMarginMm });
  const out = structuredClone(document);
  const rotated = split.spec.native && !profile?.upright_bitmap && documentOrientation(out) === 'portrait';
  if (rotated) {
    const oldW = out.width_mm;
    const oldH = out.height_mm;
    out.width_mm = oldH;
    out.height_mm = oldW;
    out.orientation = 'landscape';
    for (const o of out.objects || []) {
      const cx = o.x_mm + o.width_mm / 2;
      const cy = o.y_mm + o.height_mm / 2;
      const ncx = cy;
      const ncy = oldW - cx;
      o.x_mm = ncx - o.width_mm / 2;
      o.y_mm = ncy - o.height_mm / 2;
      o.rotation = (Number(o.rotation) || 0) - 90;
    }
    for (const r of out.guide_regions || []) {
      const rx = r.x_mm;
      const ry = r.y_mm;
      const rw = r.width_mm;
      const rh = r.height_mm;
      r.x_mm = ry;
      r.y_mm = oldW - rx - rw;
      r.width_mm = rh;
      r.height_mm = rw;
    }
  }
  if (split.spec.native && !tiling && split.croppedFeedMm > 0) {
    const remaining = out.width_mm - 2 * split.croppedFeedMm;
    if (remaining < 0.1) {
      throw new Error('长度不足，请增大长度或减小边距');
    }
    out.width_mm = remaining;
    for (const o of out.objects || []) o.x_mm -= split.croppedFeedMm;
    for (const t of out.table_groups || []) t.x_mm -= split.croppedFeedMm;
    for (const r of out.guide_regions || []) r.x_mm -= split.croppedFeedMm;
  }
  return {
    doc: out,
    split,
    rotated,
    finalLengthMm: tiling && split.spec.native ? split.imageLengthMm + 2 * split.deviceMarginMm : split.finalLengthMm,
    imageLengthMm: tiling ? out.width_mm : split.imageLengthMm,
  };
}

/** Device-derived default margins for a newly matched pristine document. */
export function defaultMarginsForDevice(capabilities, profile, orientation = 'landscape') {
  const spec = deviceMarginSpec(capabilities, profile);
  if (!spec.native || spec.upright) return { ...DEFAULT_MARGINS };
  const ceil2 = (v) => (Number.isFinite(v) && v > 0 ? Math.ceil(v * 100 - 1e-9) / 100 : 0);
  const floor2 = (v) => (Number.isFinite(v) && v > 0 ? Math.floor(v * 100 + 1e-9) / 100 : 0);
  const base = DEFAULT_MARGINS.left;
  const feed = spec.hasDeviceMargin
    ? (spec.adjustable ? Math.max(base, ceil2(spec.minDeviceMm)) : ceil2(spec.minDeviceMm))
    : base;
  const crossMax = Number.isFinite(spec.printableHeightMm)
    ? floor2(Math.max(0, (spec.printableHeightMm - 1) / 2))
    : base;
  const cross = Math.min(base, crossMax);
  if (Math.abs(feed - cross) < EPS) {
    return { top: feed, right: feed, bottom: feed, left: feed };
  }
  return orientation === 'portrait'
    ? { top: feed, bottom: feed, left: cross, right: cross }
    : { left: feed, right: feed, top: cross, bottom: cross };
}

function rotatedBounds(o) {
  const angle = (Number(o.rotation) || 0) * Math.PI / 180;
  const cx = o.x_mm + o.width_mm / 2;
  const cy = o.y_mm + o.height_mm / 2;
  const hw = o.width_mm / 2;
  const hh = o.height_mm / 2;
  const cos = Math.cos(angle);
  const sin = Math.sin(angle);
  const xs = [cx - hw * cos + hh * sin, cx + hw * cos + hh * sin, cx - hw * cos - hh * sin, cx + hw * cos - hh * sin];
  const ys = [cy - hw * sin - hh * cos, cy + hw * sin - hh * cos, cy - hw * sin + hh * cos, cy + hw * sin + hh * cos];
  return { left: Math.min(...xs), top: Math.min(...ys), right: Math.max(...xs), bottom: Math.max(...ys) };
}

/**
 * Applies a native device's paper geometry (DPI, cross printable height, fixed feed length if
 * applicable, and valid margin bounds) to `doc` in place without modifying any object positions,
 * sizes, font sizes, or table geometry.
 */
export function applyDevicePaper(doc, capabilities, profile, mediaWidthMm = null) {
  if (profile?.upright_bitmap) {
    doc.dpi = profile.head_dpi;
    doc.orientation = 'landscape';
    doc.length_mode = 'fixed';
    if (Number.isFinite(profile.label_width_mm)) doc.width_mm = profile.label_width_mm;
    if (Number.isFinite(profile.label_length_mm)) doc.height_mm = profile.label_length_mm;
    doc.media_width_mm = null;
    if (!hasExplicitMargins(doc)) { doc.margins_mm = { ...DEFAULT_MARGINS }; doc.margin_uniform = true; }
    return doc;
  }
  const height = profile.printable_height_points * MM_PER_INCH / profile.head_dpi;
  const split = splitMargins(doc, capabilities, profile);
  const defaults = defaultMarginsForDevice(capabilities, profile, documentOrientation(doc));
  doc.dpi = profile.head_dpi;
  setCrossHeightMm(doc, height);
  if (mediaWidthMm != null) doc.media_width_mm = mediaWidthMm;
  const ceil2 = (v) => (Number.isFinite(v) && v > 0 ? Math.ceil(v * 100 - 1e-9) / 100 : 0);
  const feedFloor = split.spec.hasDeviceMargin ? ceil2(split.spec.minDeviceMm) : 0;
  const fixedFeedDevice = split.spec.hasDeviceMargin && !split.spec.adjustable;
  const portrait = documentOrientation(doc) === 'portrait';
  if (split.spec.fixedLength) {
    doc.length_mode = 'fixed';
    if (!hasExplicitMargins(doc)) {
      doc.margins_mm = defaults;
      doc.margin_uniform = true;
    } else if (fixedFeedDevice) {
      const m = doc.margins_mm;
      if (portrait) {
        m.top = feedFloor; m.bottom = feedFloor;
      } else {
        m.left = feedFloor; m.right = feedFloor;
      }
    }
    setFeedLengthMm(doc, split.spec.fixedFinalLengthMm);
  } else if (!hasExplicitMargins(doc)) {
    doc.margins_mm = defaults;
    doc.margin_uniform = true;
  } else if (feedFloor > 0) {
    const m = doc.margins_mm;
    if (portrait) {
      m.top = Math.max(feedFloor, m.top); m.bottom = Math.max(feedFloor, m.bottom);
    } else {
      m.left = Math.max(feedFloor, m.left); m.right = Math.max(feedFloor, m.right);
    }
  }
  if (hasExplicitMargins(doc)) {
    const m = doc.margins_mm;
    const maxW = Math.max(0, doc.width_mm - 0.1);
    if (m.left + m.right > maxW) {
      const r = m.left + m.right > 0 ? maxW / (m.left + m.right) : 0;
      m.left = Math.floor(m.left * r * 1000) / 1000;
      m.right = Math.floor(m.right * r * 1000) / 1000;
    }
    const maxH = Math.max(0, doc.height_mm - 0.1);
    if (m.top + m.bottom > maxH) {
      const r = m.top + m.bottom > 0 ? maxH / (m.top + m.bottom) : 0;
      m.top = Math.floor(m.top * r * 1000) / 1000;
      m.bottom = Math.floor(m.bottom * r * 1000) / 1000;
    }
    const equalAll = Math.abs(m.top - m.bottom) < EPS && Math.abs(m.left - m.right) < EPS && Math.abs(m.top - m.left) < EPS;
    if (!equalAll) doc.margin_uniform = false;
  }
  return doc;
}

/** Returns true when any visible object extends beyond the physical paper edges. */
export function hasPaperOverflow(doc, boundsOf = rotatedBounds) {
  const measure = boundsOf || rotatedBounds;
  for (const o of (doc?.objects || []).filter((item) => !item.hidden)) {
    const b = measure(o);
    if (b.left < -0.01 || b.top < -0.01 || b.right > doc.width_mm + 0.01 || b.bottom > doc.height_mm + 0.01) {
      return true;
    }
  }
  return false;
}

/**
 * Checks whether visible objects overflow the inside-margin printable area or whether fixed length
 * falls outside the selected device's valid range.
 */
export function pageLayoutWarnings(doc, capabilities = null, profile = null, boundsOf = rotatedBounds) {
  const warnings = [];
  const box = contentBox(doc, capabilities, profile);
  const split = box.split;
  const fixed = documentLengthMode(doc) === 'fixed';
  const measure = boundsOf || rotatedBounds;
  const hasMarginInset = box.guide.left > EPS || box.guide.right > EPS || box.guide.top > EPS || box.guide.bottom > EPS;
  if (hasMarginInset) {
    for (const o of (doc.objects || []).filter((item) => !item.hidden)) {
      const b = measure(o);
      const insidePaper = b.left >= -0.01 && b.top >= -0.01 && b.right <= doc.width_mm + 0.01 && b.bottom <= doc.height_mm + 0.01;
      const outsideMargin = b.left < box.x_mm - 0.01 || b.top < box.y_mm - 0.01
        || b.right > box.x_mm + box.width_mm + 0.01 || b.bottom > box.y_mm + box.height_mm + 0.01;
      if (insidePaper && outsideMargin) {
        warnings.push(fixed
          ? '固定长度下有对象超出边距线'
          : '有对象超出边距线');
        break;
      }
    }
  }
  if (split.spec.native && split.spec.upright) {
    if (doc.width_mm < split.spec.minWidthMm - 0.02 || doc.width_mm > split.spec.maxWidthMm + 0.02) {
      warnings.push(`标签宽度 ${Number(doc.width_mm.toFixed(2))} mm 超出范围（${split.spec.minWidthMm}–${split.spec.maxWidthMm} mm）`);
    }
    if (doc.height_mm < split.spec.minFinalMm - 0.02 || doc.height_mm > split.spec.maxFinalMm + 0.02) {
      warnings.push(`标签长度 ${Number(doc.height_mm.toFixed(2))} mm 超出范围（${split.spec.minFinalMm}–${split.spec.maxFinalMm} mm）`);
    }
  } else if (split.spec.native) {
    const len = split.finalLengthMm;
    if (len < split.spec.minFinalMm - 0.02 || len > split.spec.maxFinalMm + 0.02) {
      const rangeText = split.spec.fixedLength
        ? `固定 ${Number(split.spec.minFinalMm.toFixed(2))} mm`
        : `${Number(split.spec.minFinalMm.toFixed(2))}–${Number(split.spec.maxFinalMm.toFixed(2))} mm`;
      warnings.push(`标签长度 ${Number(len.toFixed(2))} mm 超出范围（${rangeText}）`);
    }
    if (split.explicit && split.croppedFeedMm > 0 && split.imageLengthDots < split.spec.minImageDots) {
      warnings.push('长度过短，请增大长度或减小边距');
    } else if (split.spec.maxImageDots > 0 && split.imageLengthDots > split.spec.maxImageDots) {
      warnings.push('长度过长，请减小长度或增大边距');
    }
  }
  return warnings;
}

