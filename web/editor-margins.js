// Pure two-group (vertical / horizontal) page margin lock state, bounds validation and formatting.
// No DOM dependencies so every calculation and legacy-document rule can be unit-tested in Node.
import {
  MM_PER_INCH, crossHeightMm, documentLengthMode, documentMargins, documentOrientation,
  feedLengthMm, formatLength, formatLengthWithUnit, hasExplicitMargins, marginLabelForAdapter,
  splitMargins,
} from './editor-page.js';

// Minimum printable content area kept on each axis when validating user margin inputs (matches minimum 1 mm paper).
export const MIN_CONTENT_MM = 1;
const EPS = 1e-4;
const MAX_MARGIN_MM = 500;

const roundMm = (mm) => Math.round(mm * 1000) / 1000;
const ceil2 = (mm) => (Number.isFinite(mm) && mm > 0 ? Math.ceil(mm * 100 - 1e-9) / 100 : 0);

export function areAllMarginsEqual(margins) {
  if (!margins) return true;
  return Math.abs(margins.top - margins.bottom) < EPS
    && Math.abs(margins.left - margins.right) < EPS
    && Math.abs(margins.top - margins.left) < EPS;
}

/**
 * Inspects a document's four-side `margins_mm` and `margin_uniform` flag for the two-group locked UI:
 * 1. Four sides equal -> locked by default (unless `margin_uniform === false` explicitly unlocked).
 * 2. Top === bottom and left === right (but vertical !== horizontal) -> unlocked, showing both values.
 * 3. Top !== bottom or left !== right -> unlocked, preserving all four values untouched and marking the
 *    asymmetric axis as `mixed` so the UI displays "top / bottom" or "left / right" without losing data.
 */
export function inspectMarginGroups(doc) {
  const m = documentMargins(doc);
  const tbEqual = Math.abs(m.top - m.bottom) < EPS;
  const lrEqual = Math.abs(m.left - m.right) < EPS;
  const allEqual = tbEqual && lrEqual && Math.abs(m.top - m.left) < EPS;
  const locked = allEqual && doc?.margin_uniform !== false;
  return {
    explicit: hasExplicitMargins(doc),
    margins: m,
    locked,
    allEqual,
    verticalEqual: tbEqual,
    horizontalEqual: lrEqual,
    verticalMixed: !tbEqual,
    horizontalMixed: !lrEqual,
    vertical: tbEqual ? m.top : null,
    horizontal: lrEqual ? m.left : null,
  };
}

/**
 * Computes valid margin ranges for vertical (top/bottom), horizontal (left/right), and the
 * locked intersection range, incorporating paper dimensions, `MIN_CONTENT_MM`, and device limits.
 */
export function marginAxisLimits(doc, capabilities = null, profile = null) {
  const split = splitMargins(doc, capabilities, profile);
  const spec = split.spec;
  const portrait = documentOrientation(doc) === 'portrait';
  const autoLen = documentLengthMode(doc) === 'auto' && !spec.fixedLength;
  const fixedFeedDevice = spec.native && spec.hasDeviceMargin && !spec.adjustable;

  const feedFloor = spec.native && spec.hasDeviceMargin ? spec.minDeviceMm : 0;
  // Cross axis is already the printable canvas height; do not re-apply hardware unprintable cross border as UI floor.
  const crossFloor = 0;

  const axisCap = (axisLen, hardwareFloor, isAutoFeed) => {
    const effectiveLen = isAutoFeed && doc.objects?.some((o) => !o.hidden)
      ? Math.max(axisLen, spec.maxFinalMm)
      : axisLen;
    // Ensure at least MIN_CONTENT_MM content area (or at least 0.1 mm if hardware cross floor leaves less on narrow tubes).
    const minClear = Math.min(MIN_CONTENT_MM, Math.max(0.1, effectiveLen - 2 * ceil2(hardwareFloor)));
    return roundMm(Math.min(MAX_MARGIN_MM, Math.max(0, (effectiveLen - minClear) / 2)));
  };

  const vIsFeed = portrait;
  const hIsFeed = !portrait;
  const vFloor = vIsFeed ? feedFloor : crossFloor;
  const hFloor = hIsFeed ? feedFloor : crossFloor;
  const vMax = axisCap(doc.height_mm, vFloor, vIsFeed && autoLen);
  const hMax = axisCap(doc.width_mm, hFloor, hIsFeed && autoLen);
  const vFixed = vIsFeed && fixedFeedDevice;
  const hFixed = hIsFeed && fixedFeedDevice;

  const lockedFloor = Math.max(vFloor, hFloor);
  const lockedMax = Math.min(vMax, hMax);
  const canLock = !fixedFeedDevice && lockedFloor <= lockedMax + EPS;

  return {
    split,
    spec,
    vertical: {
      isFeed: vIsFeed,
      floor: vFloor,
      minInput: ceil2(vFloor),
      max: vMax,
      fixed: vFixed,
    },
    horizontal: {
      isFeed: hIsFeed,
      floor: hFloor,
      minInput: ceil2(hFloor),
      max: hMax,
      fixed: hFixed,
    },
    locked: {
      floor: lockedFloor,
      minInput: ceil2(lockedFloor),
      max: lockedMax,
      canLock,
      fixed: fixedFeedDevice,
    },
  };
}

/**
 * Validates and computes the next `margins_mm` & `margin_uniform` when the user edits either the
 * vertical or horizontal margin input. Does NOT mutate `doc`; returns `{ ok, error, notice, ... }`.
 */
export function evaluateMarginEdit(doc, {
  axis,
  valueMm,
  locked,
  capabilities = null,
  profile = null,
  unit = 'mm',
  runAutoLength = null,
}) {
  const limits = marginAxisLimits(doc, capabilities, profile);
  const adapter = limits.spec.adapter || capabilities?.adapter || '';
  const mLabel = marginLabelForAdapter(adapter);
  const axisLabel = locked ? mLabel : (axis === 'vertical' ? `上下${mLabel}` : `左右${mLabel}`);

  if (!Number.isFinite(valueMm)) {
    return { ok: false, error: `${axisLabel}数值无效` };
  }
  if (valueMm < 0) {
    return { ok: false, error: `${axisLabel}不能小于 0` };
  }
  if (valueMm > MAX_MARGIN_MM) {
    return { ok: false, error: `${axisLabel}不能大于 ${formatLengthWithUnit(MAX_MARGIN_MM, unit)}` };
  }

  const rule = locked ? limits.locked : limits[axis];
  if (rule.fixed) {
    return { ok: false, error: `当前耗材${axisLabel}不可调整` };
  }
  if (locked && !limits.locked.canLock) {
    return { ok: false, error: `纸面尺寸过小，请解锁分别设置` };
  }

  let applied = roundMm(valueMm);
  let clampedToMin = false;
  let notice = '';
  if (applied < rule.floor - EPS) {
    applied = Math.min(rule.max, ceil2(rule.floor));
    clampedToMin = true;
    notice = `已按设备最小${mLabel}调至 ${formatLengthWithUnit(applied, unit)}`;
  }

  if (applied > rule.max + EPS) {
    return { ok: false, error: `${axisLabel}过大，最大 ${formatLengthWithUnit(rule.max, unit)}` };
  }

  const nextMargins = documentMargins(doc);
  if (locked) {
    nextMargins.top = applied;
    nextMargins.bottom = applied;
    nextMargins.left = applied;
    nextMargins.right = applied;
  } else if (axis === 'vertical') {
    nextMargins.top = applied;
    nextMargins.bottom = applied;
  } else {
    nextMargins.left = applied;
    nextMargins.right = applied;
  }

  // Verify against final paper dimensions (accounting for auto-length recalculation when active).
  const candidate = structuredClone(doc);
  candidate.margins_mm = nextMargins;
  candidate.margin_uniform = Boolean(locked);
  if (documentLengthMode(candidate) === 'auto' && candidate.objects?.some((o) => !o.hidden) && typeof runAutoLength === 'function') {
    try {
      runAutoLength(candidate);
    } catch (e) {
      return { ok: false, error: e.message || `${axisLabel}超出长度范围` };
    }
  }
  if (nextMargins.left + nextMargins.right >= candidate.width_mm - 0.1 + EPS) {
    return { ok: false, error: `左右${mLabel}过大` };
  }
  if (nextMargins.top + nextMargins.bottom >= candidate.height_mm - 0.1 + EPS) {
    return { ok: false, error: `上下${mLabel}过大` };
  }

  // Enforce MIN_CONTENT_MM on final content box (after auto-length) when paper supports it.
  const finalSplit = splitMargins(candidate, capabilities, profile);
  const feedLen = feedLengthMm(candidate);
  const crossLen = crossHeightMm(candidate);
  const feedSum = documentOrientation(candidate) === 'portrait'
    ? nextMargins.top + nextMargins.bottom
    : nextMargins.left + nextMargins.right;
  const crossSum = documentOrientation(candidate) === 'portrait'
    ? nextMargins.left + nextMargins.right
    : nextMargins.top + nextMargins.bottom;
  const feedMinClear = Math.min(MIN_CONTENT_MM, Math.max(0.1, feedLen - 2 * ceil2(limits.spec.hasDeviceMargin ? limits.spec.minDeviceMm : 0)));
  const crossMinClear = Math.min(MIN_CONTENT_MM, Math.max(0.1, crossLen));
  if (feedLen - feedSum < feedMinClear - EPS) {
    return { ok: false, error: `${axisLabel}过大，内容区不足` };
  }
  if (crossLen - crossSum < crossMinClear - EPS) {
    return { ok: false, error: `${axisLabel}过大，内容区不足` };
  }
  if (finalSplit.spec.native && finalSplit.croppedFeedMm > 0 && finalSplit.imageLengthDots < finalSplit.spec.minImageDots) {
    return { ok: false, error: `${axisLabel}过大，可打印长度不足` };
  }

  return {
    ok: true,
    margins: nextMargins,
    marginUniform: Boolean(locked),
    appliedMm: applied,
    clampedToMin,
    notice,
    candidate,
  };
}

/**
 * Computes the next margin state when the user toggles the lock button between bound and unbound.
 * Locking picks a valid unified value within the intersection range; unlocking keeps current values.
 */
export function evaluateMarginLockToggle(doc, nextLocked, {
  capabilities = null,
  profile = null,
  unit = 'mm',
  runAutoLength = null,
} = {}) {
  const m = documentMargins(doc);
  if (!nextLocked) {
    return { ok: true, margins: m, marginUniform: false, notice: '' };
  }
  const limits = marginAxisLimits(doc, capabilities, profile);
  if (!limits.locked.canLock) {
    const adapter = limits.spec.adapter || capabilities?.adapter || '';
    const mLabel = marginLabelForAdapter(adapter);
    return { ok: false, error: limits.locked.fixed ? `固定${mLabel}耗材不可绑定` : `当前尺寸无法同步${mLabel}` };
  }
  // Prefer the current feed margin (or max of the two groups) clamped into the locked intersection.
  const preferred = Math.max(m.top, m.bottom, m.left, m.right);
  const target = roundMm(Math.max(limits.locked.minInput, Math.min(limits.locked.max, preferred)));
  return evaluateMarginEdit(doc, {
    axis: 'horizontal',
    valueMm: target,
    locked: true,
    capabilities,
    profile,
    unit,
    runAutoLength,
  });
}

/**
 * Formats the concise actual/quantized margin readout for `#ed-margin-actual`, distinguishing
 * fixed hardware margins, dot-quantized native values, and generic canvas whitespace.
 */
export function formatActualMarginSummary(split, unit = 'mm', groupState = null) {
  if (!split) return '';
  const fixedDeviceMargin = split.spec.native && split.spec.hasDeviceMargin && !split.spec.adjustable;
  if (fixedDeviceMargin) {
    return `固定 ${formatLengthWithUnit(split.deviceMarginMm, unit)}`;
  }
  if (!split.spec.native) {
    return split.explicit ? '画布边距' : '';
  }

  const headDpi = split.spec.headDpi || split.spec.feedDpi;
  const quantizeCanvasCross = (mm) => {
    const pad = Math.max(0, mm);
    const padDots = headDpi ? Math.round(pad * headDpi / MM_PER_INCH) : 0;
    return headDpi ? padDots * MM_PER_INCH / headDpi : pad;
  };
  const crossStartActual = split.explicit ? quantizeCanvasCross(split.canvasCrossStartMm) : 0;
  const crossEndActual = split.explicit ? quantizeCanvasCross(split.canvasCrossEndMm) : 0;

  const portrait = split.orientation === 'portrait';
  const vStart = portrait ? split.effectiveFeedStartMm : crossStartActual;
  const vEnd = portrait ? split.effectiveFeedEndMm : crossEndActual;
  const hStart = portrait ? crossStartActual : split.effectiveFeedStartMm;
  const hEnd = portrait ? crossEndActual : split.effectiveFeedEndMm;

  const fmtPair = (a, b) => (Math.abs(a - b) < 5e-3
    ? formatLength(a, unit)
    : `${formatLength(a, unit)}/${formatLength(b, unit)}`);

  const vText = fmtPair(vStart, vEnd);
  const hText = fmtPair(hStart, hEnd);
  if (groupState?.locked && vText === hText) {
    return `实际 ${formatLengthWithUnit(vStart, unit)}`;
  }
  if (vText === hText) {
    return `实际 ${formatLengthWithUnit(vStart, unit)}`;
  }
  return `实际 上下 ${vText} / 左右 ${hText} ${unit === 'in' ? 'in' : 'mm'}`;
}
