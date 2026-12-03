// Unit conversion, ruler ticks, document axis/margin accessors, and adapter terminology helpers.
// Split out of `editor-page.js` as a pure move so every file stays well under the 800-line ceiling.

export const MM_PER_INCH = 25.4;
export const UNIT_STORAGE_KEY = 'lp.editor.unit';
export const DEFAULT_MARGINS = Object.freeze({ top: 1, right: 1, bottom: 1, left: 1 });
export const ZERO_MARGINS = Object.freeze({ top: 0, right: 0, bottom: 0, left: 0 });

const EPS = 1e-4;

// --- Unit preference (user preference only; never serialized into document JSON) ---

function defaultStorage() {
  try { return globalThis.localStorage || null; } catch { return null; }
}

export function getUnitPreference(storage = defaultStorage()) {
  try {
    const value = storage?.getItem?.(UNIT_STORAGE_KEY);
    return value === 'in' ? 'in' : 'mm';
  } catch {
    return 'mm';
  }
}

export function setUnitPreference(unit, storage = defaultStorage()) {
  const normalized = unit === 'in' ? 'in' : 'mm';
  try { storage?.setItem?.(UNIT_STORAGE_KEY, normalized); } catch { /* ignore storage errors */ }
  return normalized;
}

export const mmToUnit = (mm, unit = 'mm') => (unit === 'in' ? mm / MM_PER_INCH : mm);
export const unitToMm = (value, unit = 'mm') => (unit === 'in' ? value * MM_PER_INCH : value);
export const unitSuffix = (unit = 'mm') => (unit === 'in' ? 'in' : 'mm');
export const unitDecimals = (unit = 'mm') => (unit === 'in' ? 3 : 2);
export const unitInputStep = (unit = 'mm', fine = false) => (unit === 'in' ? (fine ? 0.005 : 0.01) : (fine ? 0.05 : 0.1));

export function formatLength(mm, unit = 'mm', decimals = unitDecimals(unit)) {
  const converted = mmToUnit(Number(mm) || 0, unit);
  return String(Number(converted.toFixed(decimals)));
}

export function formatLengthWithUnit(mm, unit = 'mm', decimals = unitDecimals(unit)) {
  return `${formatLength(mm, unit, decimals)} ${unitSuffix(unit)}`;
}

/**
 * Formats a label length for consistent display across all views:
 * at most one decimal place in mm (two in inches), stripping trailing zeros and `-0`,
 * hiding sub-0.1 mm dot-quantization noise (e.g. 60.03 -> "60", 59.97 -> "60", 9.06 -> "9.1").
 */
export function formatLabelLength(mm, unit = 'mm') {
  const raw = Number(mm);
  if (!Number.isFinite(raw)) return '0';
  const converted = mmToUnit(raw, unit);
  const decimals = unit === 'in' ? 2 : 1;
  const rounded = Number(converted.toFixed(decimals)) || 0;
  return String(rounded);
}

export function formatLabelLengthWithUnit(mm, unit = 'mm') {
  return `${formatLabelLength(mm, unit)} ${unitSuffix(unit)}`;
}

function ceilToDecimals(value, decimals) {
  const factor = 10 ** decimals;
  const scaled = value * factor;
  const nearest = Math.round(scaled);
  if (Math.abs(scaled - nearest) < 1e-9) return nearest / factor;
  return Math.ceil(scaled) / factor;
}

/**
 * Formats an upper-bound ("最多") label length by rounding UP at display precision
 * (0.1 mm for metric, 0.01 in for inches) so displayed ceilings never understate actual usage.
 */
export function formatLabelLengthCeil(mm, unit = 'mm') {
  const raw = Number(mm);
  if (!Number.isFinite(raw) || raw <= 0) return '0';
  const converted = mmToUnit(raw, unit);
  const decimals = unit === 'in' ? 2 : 1;
  const rounded = Number(ceilToDecimals(converted, decimals).toFixed(decimals)) || 0;
  return String(rounded);
}

export function formatLabelLengthWithUnitCeil(mm, unit = 'mm') {
  return `${formatLabelLengthCeil(mm, unit)} ${unitSuffix(unit)}`;
}

/**
 * Returns the canonical label length to display for a document on the active device:
 * preserves the user's fixed length when explicitly configured, and uses the final total length
 * (image + device feed margins) for fixed-length media or legacy documents without explicit margins.
 */
export function displayLabelLengthMm(doc, split) {
  if (split?.spec?.fixedLength && Number.isFinite(split.spec.fixedFinalLengthMm)) {
    return split.spec.fixedFinalLengthMm;
  }
  const feed = feedLengthMm(doc);
  if (split?.explicit) return feed;
  if (split?.spec?.hasDeviceMargin && Number.isFinite(split.deviceMarginMm)) {
    return feed + 2 * split.deviceMarginMm;
  }
  return feed;
}

/** Tick positions in millimetres for the editor rulers in either mm or inches. */
export function rulerTicks(maxMm, unit = 'mm', zoom = 1) {
  const ticks = [];
  if (!Number.isFinite(maxMm) || maxMm <= 0) return ticks;
  if (unit === 'in') {
    const stepIn = zoom < 0.8 ? 0.25 : 0.125;
    const majorEvery = zoom < 0.8 ? 4 : 4; // major every 1" (zoom < 0.8) or 0.5"
    const count = Math.floor((maxMm / MM_PER_INCH) / stepIn + 1e-9);
    for (let i = 0; i <= count; i++) {
      const inches = i * stepIn;
      const major = i % majorEvery === 0;
      ticks.push({
        posMm: inches * MM_PER_INCH,
        major,
        label: major && i > 0 ? `${Number(inches.toFixed(2))}"` : '',
      });
    }
    return ticks;
  }
  const step = zoom < 1 ? 5 : 1;
  const majorMod = zoom < 0.6 ? 10 : 5;
  for (let n = 0; n <= maxMm + 1e-9; n += step) {
    const major = n % majorMod === 0;
    ticks.push({ posMm: n, major, label: major && n > 0 ? String(n) : '' });
  }
  return ticks;
}

// --- Document orientation, length mode and margins ---

export const documentOrientation = (doc) => (doc?.orientation === 'portrait' ? 'portrait' : 'landscape');
export const documentLengthMode = (doc) => (doc?.length_mode === 'auto' ? 'auto' : 'fixed');
export const hasExplicitMargins = (doc) => Boolean(doc && doc.margins_mm && typeof doc.margins_mm === 'object' && !Array.isArray(doc.margins_mm));

export function documentMargins(doc) {
  if (!hasExplicitMargins(doc)) return { ...ZERO_MARGINS };
  const m = doc.margins_mm;
  return {
    top: Number.isFinite(m.top) && m.top >= 0 ? m.top : 0,
    right: Number.isFinite(m.right) && m.right >= 0 ? m.right : 0,
    bottom: Number.isFinite(m.bottom) && m.bottom >= 0 ? m.bottom : 0,
    left: Number.isFinite(m.left) && m.left >= 0 ? m.left : 0,
  };
}

export function feedLengthMm(doc) {
  return documentOrientation(doc) === 'portrait' ? doc.height_mm : doc.width_mm;
}

export function crossHeightMm(doc) {
  return documentOrientation(doc) === 'portrait' ? doc.width_mm : doc.height_mm;
}

export function setFeedLengthMm(doc, value) {
  if (documentOrientation(doc) === 'portrait') doc.height_mm = value;
  else doc.width_mm = value;
}

export function setCrossHeightMm(doc, value) {
  if (documentOrientation(doc) === 'portrait') doc.width_mm = value;
  else doc.height_mm = value;
}

export function feedMargins(doc) {
  const m = documentMargins(doc);
  return documentOrientation(doc) === 'portrait'
    ? { start: m.top, end: m.bottom }
    : { start: m.left, end: m.right };
}

export function crossMargins(doc) {
  const m = documentMargins(doc);
  return documentOrientation(doc) === 'portrait'
    ? { start: m.left, end: m.right }
    : { start: m.top, end: m.bottom };
}

export function documentMarginUniform(doc) {
  if (typeof doc?.margin_uniform === 'boolean') return doc.margin_uniform;
  const feed = feedMargins(doc);
  return Math.abs(feed.start - feed.end) < EPS;
}

/** Writes symmetric feed margins while preserving the cross-tape margins. */
export function applyUniformFeedMargin(doc, valueMm, crossMinMm = null) {
  const m = hasExplicitMargins(doc) ? documentMargins(doc) : { ...ZERO_MARGINS };
  const clamped = Math.max(0, Number(valueMm) || 0);
  const crossCap = Math.max(0, (crossHeightMm(doc) - 0.2) / 2);
  const safeCrossMin = Number.isFinite(crossMinMm) ? Math.min(crossCap, Math.max(0, crossMinMm)) : null;
  if (documentOrientation(doc) === 'portrait') {
    m.top = clamped;
    m.bottom = clamped;
    if (safeCrossMin !== null) {
      m.left = Math.max(safeCrossMin, m.left);
      m.right = Math.max(safeCrossMin, m.right);
    }
  } else {
    m.left = clamped;
    m.right = clamped;
    if (safeCrossMin !== null) {
      m.top = Math.max(safeCrossMin, m.top);
      m.bottom = Math.max(safeCrossMin, m.bottom);
    }
  }
  doc.margins_mm = m;
  doc.margin_uniform = true;
}

/**
 * Updates document feed margins when the user changes `margin_mm` in the print-settings pane
 * (or applies a server proposal). Keeps asymmetric canvas-padding deltas intact when individual
 * four-side margins are active.
 */
export function updateMarginsFromDeviceFeed(doc, deviceMarginMm, crossMinMm = 0) {
  const base = Math.max(0, Number(deviceMarginMm) || 0);
  const current = hasExplicitMargins(doc) ? documentMargins(doc) : { ...ZERO_MARGINS };
  const uniform = documentMarginUniform(doc);
  const prevFeed = feedMargins(doc);
  const prevMin = Math.min(prevFeed.start, prevFeed.end);
  const nextStart = uniform ? base : Number((base + Math.max(0, prevFeed.start - prevMin)).toFixed(3));
  const nextEnd = uniform ? base : Number((base + Math.max(0, prevFeed.end - prevMin)).toFixed(3));
  const feedLen = feedLengthMm(doc);
  const cap = Math.max(0, feedLen - 0.5);
  const scale = nextStart + nextEnd > cap && nextStart + nextEnd > 0 ? cap / (nextStart + nextEnd) : 1;
  const start = Number((nextStart * scale).toFixed(3));
  const end = Number((nextEnd * scale).toFixed(3));
  const crossCap = Math.max(0, (crossHeightMm(doc) - 0.2) / 2);
  const crossFloor = Math.min(crossCap, Math.max(0, Number(crossMinMm) || 0));
  if (documentOrientation(doc) === 'portrait') {
    doc.margins_mm = {
      top: start,
      bottom: end,
      left: Math.max(crossFloor, current.left),
      right: Math.max(crossFloor, current.right),
    };
  } else {
    doc.margins_mm = {
      left: start,
      right: end,
      top: Math.max(crossFloor, current.top),
      bottom: Math.max(crossFloor, current.bottom),
    };
  }
  const equalAll = Math.abs(doc.margins_mm.top - doc.margins_mm.bottom) < EPS
    && Math.abs(doc.margins_mm.left - doc.margins_mm.right) < EPS
    && Math.abs(doc.margins_mm.top - doc.margins_mm.left) < EPS;
  if (!equalAll) doc.margin_uniform = false;
  else if (typeof doc.margin_uniform !== 'boolean') doc.margin_uniform = uniform;
}

/**
 * Switches paper orientation between landscape and portrait.
 * Swaps width/height and feed/cross margin axes. Existing object coordinates stay relative to
 * top-left without distortion (platform convention; official coordinate repositioning was not
 * documented in the analyzed materials).
 */
export function setOrientation(document, nextOrientation) {
  if (!['landscape', 'portrait'].includes(nextOrientation)) throw new Error('方向须为横向或纵向');
  const doc = structuredClone(document);
  const previous = documentOrientation(doc);
  doc.orientation = nextOrientation;
  if (previous === nextOrientation) return doc;
  const oldW = doc.width_mm;
  doc.width_mm = doc.height_mm;
  doc.height_mm = oldW;
  if (hasExplicitMargins(doc)) {
    const m = documentMargins(doc);
    doc.margins_mm = { top: m.left, bottom: m.right, left: m.top, right: m.bottom };
  }
  return doc;
}

// --- Vendor terminology ---

export function marginLabelForAdapter(_adapter) {
  return '边距';
}

export function orientationLabelsForAdapter(adapter) {
  // Epson UI uses "横写 / 竖写"; Brother and generic fallback use "横向 / 纵向".
  return adapter === 'epson_labelworks'
    ? { landscape: '横写', portrait: '竖写' }
    : { landscape: '横向', portrait: '纵向' };
}

export function lengthModeLabelsForAdapter(adapter) {
  // Epson UI uses "定长 / 自动"; Brother and generic fallback use "固定 / 自动".
  return adapter === 'epson_labelworks'
    ? { fixed: '定长', auto: '自动' }
    : { fixed: '固定', auto: '自动' };
}
