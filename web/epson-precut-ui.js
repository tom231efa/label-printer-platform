// Epson LabelWorks "打印前裁切" UI helpers: visibility, toggle markup, live leading-blank
// measurement, preview leading-pad framing, and per-page pre-cut status badges.
import { formatLabelLengthWithUnit, formatLabelLengthWithUnitCeil } from './editor-page.js';
import { isEpsonPrePrintCutSupported } from './print-coordination.js';
import { switchRow } from './ui.js';

export const PRE_PRINT_CUT_LABEL = '打印前裁切';
export const PRE_PRINT_CUT_TIP = '裁掉带头空白';

/** Whether the Epson-only "打印前裁切" toggle should be shown for the active capabilities and settings. */
export function isEpsonPrePrintCutVisible(capabilities, settings) {
  return isEpsonPrePrintCutSupported(capabilities, settings);
}

/** Validates an explicit boolean `pre_print_cut` field against capabilities, selected media, and cut mode. */
export function validateEpsonPrePrintCut(settings, capabilities) {
  if (typeof settings?.pre_print_cut !== 'boolean') return null;
  if (isEpsonPrePrintCutSupported(capabilities, settings)) return null;
  if (capabilities?.adapter !== 'epson_labelworks') return '该机型不支持打印前裁切';
  if (settings?.cut_mode === 'none') return '不切割不支持打印前裁切';
  return capabilities?.fields?.pre_print_cut?.reason || '当前耗材不支持打印前裁切';
}

/** Renders the Epson "打印前裁切" switch row, or an empty string when not applicable. */
export function renderEpsonPrePrintCutToggle(capabilities, settings) {
  if (!isEpsonPrePrintCutVisible(capabilities, settings)) return '';
  return switchRow({
    label: PRE_PRINT_CUT_LABEL,
    checked: settings?.pre_print_cut !== false,
    tip: PRE_PRINT_CUT_TIP,
    className: 'cut-precut-toggle',
    attrs: 'data-print-setting="pre_print_cut"',
  });
}

/** True when `localIndex` starts an Epson native group (job/segment start or EveryN group boundary). */
export function isEpsonPreCutGroupStart(localIndex, settings) {
  if (!Number.isSafeInteger(localIndex) || localIndex < 0) return false;
  if (localIndex === 0) return true;
  if (settings?.cut_mode === 'every_n' && Number.isSafeInteger(settings?.cut_every_n) && settings.cut_every_n >= 1) {
    const n = settings.cut_every_n;
    const first = Number.isSafeInteger(settings.cut_first_group_n)
      && settings.cut_first_group_n >= 1
      && settings.cut_first_group_n < n
      ? settings.cut_first_group_n
      : n;
    return localIndex >= first && (localIndex - first) % n === 0;
  }
  return false;
}

function resolveSelfLamWhiteDots({ height, profile, capabilities, settings }) {
  const mediaType = settings?.expected_media_type ?? capabilities?.loaded_media?.media_type ?? null;
  const shape = profile?.label_shape;
  const isSelfLamShape = shape?.kind === 'self_laminating' && !shape?.laminate_zone?.outside_printable;
  if (mediaType !== 16 && !isSelfLamShape) return null;
  const headDpi = Number.isFinite(profile?.head_dpi) && profile.head_dpi > 0 ? profile.head_dpi : 300;
  const crossStart = shape?.laminate_zone?.region?.cross_start_mm;
  let whiteMm = Number.isFinite(crossStart) && crossStart > 0 ? crossStart : null;
  if (whiteMm === null) {
    const tapeWidthMm = Math.round(profile?.tape_width_mm || capabilities?.loaded_media?.width_mm || 0);
    const printableMm = (height * 25.4) / headDpi;
    if (tapeWidthMm === 24) whiteMm = printableMm >= 19.5 ? 5.1 : 4.0;
    else if (tapeWidthMm === 36) whiteMm = headDpi === 300 ? 9.3 : 7.5;
  }
  return whiteMm !== null ? Math.round((whiteMm * headDpi) / 25.4) : null;
}

/** Single monochrome binarization contract shared by quick-print live preview and `/api/images/monochrome`. */
export const QUICK_PRINT_BW_SETTINGS = Object.freeze({
  algorithm: 'threshold',
  threshold: 128,
  brightness: 0,
  contrast: 1,
  gamma: 1,
  invert: false,
  auto_contrast: false,
  sharpen: 0,
  adaptive_window: 25,
  adaptive_k: 0.2,
  target_width: null,
  target_height: null,
  fit: 'contain',
});

/** Exact integer sRGB/BT.709 grayscale + alpha-on-white compositing matching `src/imaging.rs::decode_grayscale`. */
export function rgbaToGrayOnWhite(r, g, b, a) {
  if (a === 0) return 255;
  const luma = Math.trunc((r * 2126 + g * 7152 + b * 722 + 5000) / 10000);
  return a === 255 ? luma : Math.trunc((luma * a + 255 * (255 - a) + 127) / 255);
}

/** Binarizes an RGBA pixel to ink (`true`) or paper white (`false`) via `QUICK_PRINT_BW_SETTINGS`. */
export function isQuickPrintInkPixel(r, g, b, a, bwSettings = QUICK_PRINT_BW_SETTINGS) {
  const onWhite = rgbaToGrayOnWhite(r, g, b, a);
  const threshold = Number.isFinite(bwSettings?.threshold)
    ? bwSettings.threshold
    : QUICK_PRINT_BW_SETTINGS.threshold;
  const dark = onWhite < threshold;
  return bwSettings?.invert ? !dark : dark;
}

/** Counts leading all-white columns in send order on a 2D canvas within the media's printable area. */
export function measureCanvasLeadingBlankDots(
  canvas,
  { mirror = false, profile = null, capabilities = null, settings = null, bwSettings = QUICK_PRINT_BW_SETTINGS } = {},
) {
  const width = canvas?.width | 0;
  const height = canvas?.height | 0;
  if (width <= 0 || height <= 0) return 0;
  const ctx = canvas?.getContext?.('2d');
  if (!ctx || typeof ctx.getImageData !== 'function') return 0;
  let data;
  try {
    data = ctx.getImageData(0, 0, width, height)?.data;
  } catch {
    return 0;
  }
  if (!data || data.length < width * height * 4) return 0;
  const mediaType = settings?.expected_media_type ?? capabilities?.loaded_media?.media_type ?? null;
  const whiteDots = resolveSelfLamWhiteDots({ height, profile, capabilities, settings });
  const maxY = whiteDots !== null ? Math.min(height, Math.max(0, whiteDots)) : height;
  const isEllipse = mediaType === 96 || mediaType === 97;
  const rx = width / 2;
  const ry = height / 2;
  for (let step = 0; step < width; step++) {
    const x = mirror ? (width - 1 - step) : step;
    for (let y = 0; y < maxY; y++) {
      if (isEllipse) {
        const dx = (x + 0.5 - rx) / rx;
        const dy = (y + 0.5 - ry) / ry;
        if (dx * dx + dy * dy > 1.0) continue;
      }
      const i = (y * width + x) * 4;
      if (isQuickPrintInkPixel(data[i], data[i + 1], data[i + 2], data[i + 3], bwSettings)) return step;
    }
  }
  return width;
}

/** Computes live quick-print leading-blank pad when Epson "打印前裁切" is switched off. */
export function computeLiveQuickPreCutPad({
  canvas,
  capabilities,
  settings,
  profile,
  bwSettings = QUICK_PRINT_BW_SETTINGS,
}) {
  if (!isEpsonPrePrintCutVisible(capabilities, settings) || settings?.pre_print_cut !== false) {
    return { padDots: 0, padMm: 0 };
  }
  const requiredDots = capabilities?.fields?.pre_print_cut?.head_to_cutter_dots;
  if (!Number.isSafeInteger(requiredDots) || requiredDots <= 0) {
    return { padDots: 0, padMm: 0 };
  }
  const existing = measureCanvasLeadingBlankDots(canvas, {
    mirror: Boolean(settings?.mirror),
    profile,
    capabilities,
    settings,
    bwSettings,
  });
  const padDots = Math.max(0, requiredDots - existing);
  const feedDpi = Number.isFinite(profile?.feed_dpi) && profile.feed_dpi > 0 ? profile.feed_dpi : 360;
  return { padDots, padMm: padDots > 0 ? (padDots * 25.4 / feedDpi) : 0 };
}

function isFixedLengthProfile(profile) {
  if (!profile) return false;
  if (Number.isFinite(profile.label_length_mm) && profile.label_length_mm > 0) return true;
  return Number.isSafeInteger(profile.min_length_dots)
    && Number.isSafeInteger(profile.max_length_dots)
    && profile.min_length_dots > 0
    && profile.min_length_dots === profile.max_length_dots;
}

/** Maps an Epson preview output page's pre-print cut state to a status badge descriptor, or null. */
export function preCutBadgeDescriptor(page, { settings = null, adapter = null, capabilities = null } = {}) {
  const effectiveAdapter = adapter ?? page?.adapter ?? page?.profile?.adapter ?? capabilities?.adapter ?? null;
  if (effectiveAdapter !== 'epson_labelworks') return null;
  const effectiveSettings = settings ?? page?.settings ?? null;
  if (effectiveSettings?.cut_mode === 'none') return null;
  if (capabilities?.fields?.pre_print_cut?.supported === false) return null;
  if (isFixedLengthProfile(page?.profile)) return null;
  const estimated = Boolean(page?.pre_print_cut_estimated);
  const preCutUncertain = typeof page?.pre_print_cut_uncertain === 'boolean'
    ? page.pre_print_cut_uncertain
    : estimated;
  const padDots = Number.isSafeInteger(page?.leading_pad_dots) ? page.leading_pad_dots : 0;
  const padMm = Number.isFinite(page?.leading_pad_mm) ? page.leading_pad_mm : 0;
  if (!preCutUncertain && page?.pre_print_cut_before === true) {
    return { label: PRE_PRINT_CUT_LABEL, tone: 'good', tip: '开始打印前先裁掉带头空白' };
  }
  if (preCutUncertain && effectiveSettings?.pre_print_cut !== false) {
    return { label: '已开打印前裁切', tone: 'off', tip: '按实际分派决定是否先裁切' };
  }
  if (padDots > 0 && padMm > 0) {
    return {
      label: '打印前不裁切',
      tone: 'off',
      tip: estimated
        ? `前端最多补空白 ${formatLabelLengthWithUnitCeil(padMm)}`
        : `前端补空白 ${formatLabelLengthWithUnit(padMm)}`,
    };
  }
  const localIdx = Number.isSafeInteger(page?.segment_local_index) ? page.segment_local_index : page?.physical_index;
  if (preCutUncertain || isEpsonPreCutGroupStart(localIdx, effectiveSettings)) {
    return {
      label: '打印前不裁切',
      tone: 'off',
      tip: '前端空白已够，不会先裁切',
    };
  }
  return null;
}

/** Updates a preview frame + leading-pad strip + media element while preserving exact physical ratio. */
export function applyPreviewLeadingPad({
  frame,
  padEl,
  mediaEl,
  padDots = 0,
  padMm = 0,
  estimated = false,
  imageWidthPx,
  imageHeightPx,
  feedDpi = 360,
  headDpi = 360,
  maxHeight = 200,
  upright = false,
}) {
  if (!mediaEl) return;
  const safeFeed = Number.isFinite(feedDpi) && feedDpi > 0 ? feedDpi : 360;
  const safeHead = Number.isFinite(headDpi) && headDpi > 0 ? headDpi : 360;
  const imgRatio = upright
    ? (imageWidthPx / imageHeightPx)
    : ((imageWidthPx / safeFeed) / (imageHeightPx / safeHead));
  const hasPad = Boolean(
    frame && padEl && !upright
    && Number.isFinite(padDots) && padDots > 0
    && Number.isFinite(imageWidthPx) && imageWidthPx > 0,
  );
  if (hasPad) {
    const totalRatio = ((imageWidthPx + padDots) / safeFeed) / (imageHeightPx / safeHead);
    frame.classList.add('has-pad');
    frame.style.width = '100%';
    frame.style.height = 'auto';
    frame.style.aspectRatio = String(totalRatio);
    frame.style.maxWidth = `min(100%, ${maxHeight * totalRatio}px)`;
    padEl.hidden = false;
    padEl.style.flex = `${padDots} 0 0`;
    padEl.setAttribute('data-pad-mm', String(Number(padMm.toFixed(2))));
    padEl.dataset.tip = estimated
      ? `前端最多补空白 ${formatLabelLengthWithUnitCeil(padMm)}`
      : `前端补空白 ${formatLabelLengthWithUnit(padMm)}`;
    mediaEl.style.flex = `${imageWidthPx} 0 0`;
    mediaEl.style.width = '0';
    mediaEl.style.height = '100%';
    mediaEl.style.aspectRatio = '';
    mediaEl.style.maxWidth = 'none';
    mediaEl.style.maxHeight = 'none';
    mediaEl.style.objectFit = 'fill';
    return;
  }
  if (frame) {
    frame.classList.remove('has-pad');
    frame.style.width = '';
    frame.style.height = '';
    frame.style.aspectRatio = '';
    frame.style.maxWidth = '';
  }
  if (padEl) {
    padEl.hidden = true;
    padEl.style.flex = '';
    padEl.removeAttribute('data-pad-mm');
    padEl.dataset.tip = '';
  }
  mediaEl.style.flex = '';
  mediaEl.style.width = '100%';
  mediaEl.style.height = 'auto';
  mediaEl.style.aspectRatio = String(imgRatio);
  mediaEl.style.maxWidth = `min(100%, ${maxHeight * imgRatio}px)`;
  mediaEl.style.maxHeight = 'none';
  mediaEl.style.objectFit = 'fill';
}
