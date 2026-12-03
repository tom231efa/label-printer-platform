// Pure cross-page printer linkage helpers shared by overview, editor, quick-print, print-pool,
// and print-settings so availability, media size, default selection, margins, and paper length
// stay consistent everywhere without duplicating rules.
import { isNative, printerDeviceIssues, reportedWidth, supportsPrintPool, tapeWidthText } from './app-common.js';
import {
  applyDevicePaper, defaultMarginsForDevice, documentLengthMode, documentOrientation,
  feedLengthMm, formatLabelLength, formatLabelLengthWithUnit, formatLengthWithUnit,
  setCrossHeightMm, setFeedLengthMm, splitMargins,
} from './editor-page.js';
import { areAllMarginsEqual } from './editor-margins.js';
import { activeQlMedia } from './print-settings-brother.js';

export const MAX_POOL_STATUS_AGE_SECONDS = 180;
export const DEFAULT_CONTINUOUS_LENGTH_MM = 60;
const EPS = 1e-4;

const ceil2 = (mm) => Math.ceil(Math.max(0, mm) * 100 - 1e-9) / 100;
const floor2 = (mm) => Math.floor(Math.max(0, mm) * 100 + 1e-9) / 100;
const round2 = (mm) => Math.round(mm * 100) / 100;
const fmtMm = (mm) => String(Number(Number(mm).toFixed(2)));

/** Formats nominal Brother QL media size (e.g. `29x90` -> `29×90 mm`, `58dia` -> `Ø58 mm`). */
function qlNominalSize(source) {
  if (!source) return '';
  const code = String(source.matched_code || source.media_code || source.code || '').trim();
  const rect = /^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)$/i.exec(code);
  if (rect) return `${rect[1]}×${rect[2]} mm`;
  const round = /^(\d+(?:\.\d+)?)dia$/i.exec(code);
  if (round) return `Ø${round[1]} mm`;
  if (Number(source.width_mm) > 0 && Number(source.length_mm) > 0) {
    return `${fmtMm(source.width_mm)}×${fmtMm(source.length_mm)} mm`;
  }
  if (Number(source.width_mm) > 0) return `${fmtMm(source.width_mm)} mm`;
  return '';
}

/** Short Chinese reason when a printer's own state is not ready, or '' when ready. */
export function printerStatusReason(printer) {
  if (!printer) return '已停用或删除';
  if (printer.enabled === false) return '已停用';
  const ds = printer.capabilities?.device_state;
  const blocking = ds?.blocking === true;
  if (printer.status === 'ready' && !blocking) return '';
  if (printer.status === 'offline') return '离线';
  if (printer.status === 'agent_busy' && !blocking) return '代理繁忙';
  if (ds?.label && ds.label !== '就绪') return ds.label;
  if (printer.status === 'stopped') return '停机';
  if (printer.status === 'busy') return '忙碌';
  if (printer.status === 'unknown') return printer.last_seen == null ? '请先同步' : '未同步';
  if (blocking) return '设备异常';
  return '未就绪';
}

/**
 * Per-device print-pool runtime availability gate matching backend `scheduling::printer_pool_status`.
 * Trusts server-evaluated `pool_ready`/`pool_reason` when attached, and applies the identical
 * predicates locally when evaluating plain printer objects (e.g. unit fixtures).
 */
export function printerPoolAvailabilityReason(printer, { now = null } = {}) {
  if (!printer || !printer.enabled) return '已停用或删除';
  if (!supportsPrintPool(printer)) return '不支持打印池';
  if (Object.hasOwn(printer, 'pool_ready')) {
    if (!printer.pool_ready) return printer.pool_reason || printerStatusReason(printer) || '不可用';
    return '';
  }
  const statusReason = printer.status === 'agent_busy' && printer.capabilities?.device_state?.blocking !== true
    ? ''
    : printerStatusReason(printer);
  if (statusReason) return statusReason;
  if (printer.last_error) return '同步失败';
  if (Number(printer.unsettled_jobs) > 0) return '存在未决任务';
  if (printer.last_seen == null) return '请先同步';
  if (now != null && Number.isFinite(now)) {
    const age = now - printer.last_seen;
    if (age < 0 || age > MAX_POOL_STATUS_AGE_SECONDS) return '状态已过期';
  }
  if (Object.hasOwn(printer, 'media_signature') && !printer.media_signature) return '耗材未识别';
  return '';
}

/** Whether a printer currently reports warnings, errors, empty media, or unsettled jobs. */
export function printerHasWarning(printer) {
  if (!printer) return false;
  const ds = printer.capabilities?.device_state;
  if (printer.last_error) return true;
  if (ds?.blocking || ds?.severity === 'warn' || ds?.severity === 'error') return true;
  if (printerDeviceIssues(printer).length > 0) return true;
  if (Array.isArray(printer.capabilities?.warnings) && printer.capabilities.warnings.length > 0) return true;
  if (Array.isArray(printer.capabilities?.loaded_media?.warnings) && printer.capabilities.loaded_media.warnings.length > 0) return true;
  if (printer.capabilities?.loaded_media?.kind === 'no_media') return true;
  if (Number(printer.unsettled_jobs) > 0) return true;
  if (Object.hasOwn(printer, 'pool_ready') && printer.pool_ready === false && supportsPrintPool(printer) && printer.status === 'ready') return true;
  return false;
}

/** Concise loaded-media size summary for a printer (respecting QL die-cut/no_media and TD/RJ echo). */
export function printerMediaSizeText(printer) {
  if (!printer) return '';
  const loaded = printer.capabilities?.loaded_media;
  const supply = printer.supply;
  if (printer.adapter === 'brother_ql' || printer.adapter === 'brother_ql2') {
    if (loaded?.kind === 'no_media') return '未装耗材';
    const fromLoaded = qlNominalSize(loaded);
    if (fromLoaded) return fromLoaded;
    const fromSupply = qlNominalSize(supply);
    if (fromSupply) return fromSupply;
    return printer.media_width_mm ? `${tapeWidthText(printer)} mm` : '';
  }
  if (printer.adapter === 'brother_tdrj') {
    if (Number(loaded?.width_mm) > 0) {
      if (loaded.kind === 'die_cut' && Number(loaded.length_mm) > 0) return `${fmtMm(loaded.width_mm)}×${fmtMm(loaded.length_mm)} mm`;
      return `${fmtMm(loaded.width_mm)} mm`;
    }
    if (Number(supply?.width_mm) > 0) {
      if (supply.kind === 'die_cut' && Number(supply.length_mm) > 0) return `${fmtMm(supply.width_mm)}×${fmtMm(supply.length_mm)} mm`;
      return `${fmtMm(supply.width_mm)} mm`;
    }
    return '';
  }
  if (printer.adapter === 'brother_fbpl') return '';
  if (Number(loaded?.width_mm) > 0) return `${fmtMm(loaded.width_mm)} mm`;
  if (Number(supply?.width_mm) > 0) return `${fmtMm(supply.width_mm)} mm`;
  const reported = reportedWidth(printer);
  if (reported) return `${tapeWidthText(printer, reported)} mm`;
  if (printer.media_width_mm) return `${tapeWidthText(printer)} mm`;
  return '';
}

/** Concise subtitle for a printer card on Overview (model + actual loaded media or family mode). */
export function printerOverviewMeta(printer) {
  if (!printer) return '';
  const parts = [];
  if (printer.model) parts.push(printer.model);
  const media = printerMediaSizeText(printer);
  if (media) parts.push(media);
  else if (printer.adapter === 'brother_fbpl') parts.push('自由尺寸');
  else if (printer.adapter === 'brother_tdrj') parts.push('按纸张规格');
  return parts.join(' · ');
}

/** Concise media summary line for `#ed-target-note` in the editor print pane. */
export function editorTargetMediaSummary({
  printer,
  profile = null,
  capabilities = null,
  rawSettings = null,
  selectedSupply = null,
  displayLenMm = null,
  printableHeightMm = null,
  unit = 'mm',
}) {
  if (!printer) return '选择设备后可打印';
  if (!isNative(printer)) return printer.adapter === 'raw_tcp' ? '该设备仅支持快速打印' : 'IPP 设备';
  if (!profile) return printerOverviewMeta(printer) || printer.model || '';
  if (profile.upright_bitmap) {
    return `自由尺寸 ${formatLabelLength(profile.label_width_mm, unit)} × ${formatLabelLengthWithUnit(profile.label_length_mm, unit)}`;
  }
  const heightPart = Number.isFinite(printableHeightMm) ? `可打印高 ${formatLengthWithUnit(printableHeightMm, unit)}` : '';
  const lenPart = Number.isFinite(displayLenMm) ? `长度 ${formatLabelLengthWithUnit(displayLenMm, unit)}` : '';
  let mediaPart = '';
  if (printer.adapter === 'brother_ql' || printer.adapter === 'brother_ql2') {
    const ql = activeQlMedia(capabilities, rawSettings);
    const loaded = printer.capabilities?.loaded_media;
    const isDieCut = ql ? ql.kind === 'die_cut' : (loaded?.kind === 'die_cut' || profile.min_length_dots === profile.max_length_dots);
    const nominal = qlNominalSize(ql) || qlNominalSize(loaded) || (Number(profile.tape_width_mm) > 0 ? `${fmtMm(profile.tape_width_mm)} mm` : '');
    if (isDieCut && nominal) mediaPart = `模切 ${nominal}`;
    else if (nominal) mediaPart = `带宽 ${nominal}`;
    else if (loaded?.kind === 'no_media') mediaPart = '未装耗材';
  } else if (printer.adapter === 'brother_tdrj') {
    const widthMm = Number(profile.tape_width_mm) > 0 ? profile.tape_width_mm : null;
    const lenMm = Number(profile.label_length_mm) > 0 ? profile.label_length_mm : null;
    if (widthMm && lenMm) mediaPart = `纸张 ${fmtMm(widthMm)}×${fmtMm(lenMm)} mm`;
    else if (widthMm) mediaPart = `纸宽 ${fmtMm(widthMm)} mm`;
    else mediaPart = '按纸张规格';
  } else {
    const widthText = selectedSupply && !selectedSupply.isAuto && Number.isFinite(selectedSupply.widthMm)
      ? fmtMm(selectedSupply.widthMm)
      : (Number.isFinite(profile.tape_width_mm) && profile.tape_width_mm > 0
        ? fmtMm(profile.tape_width_mm)
        : (Number(capabilities?.loaded_media?.width_mm) > 0
          ? fmtMm(capabilities.loaded_media.width_mm)
          : tapeWidthText(printer)));
    if (widthText) mediaPart = `带宽 ${widthText} mm`;
  }
  return [mediaPart, heightPart, lenPart].filter(Boolean).join(' · ');
}

/** Concise media/format subtitle for Quick Print (`#printer-format-hint`). */
export function quickPrinterHint({ printer, profile = null, capabilities = null, rawSettings = null, formats = [] }) {
  if (!printer) return '';
  if (!isNative(printer)) {
    return [printer.model || printer.manufacturer, formats.join(' / ') || '格式未知，请同步'].filter(Boolean).join(' · ');
  }
  if (profile?.upright_bitmap) {
    return `${printer.model} · 自由尺寸 ${fmtMm(profile.label_width_mm)}×${fmtMm(profile.label_length_mm)} mm`;
  }
  if (printer.adapter === 'brother_ql' || printer.adapter === 'brother_ql2') {
    const ql = activeQlMedia(capabilities, rawSettings);
    const loaded = printer.capabilities?.loaded_media;
    if (ql?.display_name) return `${printer.model} · ${ql.display_name}`;
    const nominal = qlNominalSize(ql);
    if (nominal) return `${printer.model} · ${ql.kind === 'die_cut' ? `模切 ${nominal}` : `带宽 ${nominal}`}`;
    if (loaded?.kind === 'no_media') return `${printer.model} · 未装耗材`;
    if (loaded?.display_name) return `${printer.model} · ${loaded.display_name}`;
    return printerOverviewMeta(printer);
  }
  if (printer.adapter === 'brother_tdrj') {
    if (Number(profile?.tape_width_mm) > 0) {
      const size = Number(profile.label_length_mm) > 0
        ? `${fmtMm(profile.tape_width_mm)}×${fmtMm(profile.label_length_mm)} mm`
        : `${fmtMm(profile.tape_width_mm)} mm`;
      return `${printer.model} · ${size}`;
    }
    if (printer.capabilities?.loaded_media?.display_name) {
      return `${printer.model} · ${printer.capabilities.loaded_media.display_name}`;
    }
    return printerOverviewMeta(printer);
  }
  return printerOverviewMeta(printer);
}

/**
 * Priority rank for preselecting a default printer (`preferNative = true`) or sorting dropdowns
 * (`preferNative = false`, ready-first then abnormal/offline). Lower score is higher priority.
 */
export function printerSelectionScore(printer, { preferNative = true } = {}) {
  const native = isNative(printer);
  const status = printer?.status || 'unknown';
  const blocking = printer?.capabilities?.device_state?.blocking === true;
  const warn = printerHasWarning(printer);
  const ready = (status === 'ready' || (!native && status === 'port_ready')) && !blocking;
  const agentBusy = status === 'agent_busy' && !blocking;

  if (preferNative) {
    if (native) {
      if (ready && !warn) return 0;
      if (ready) return 1;
      if (agentBusy) return 2;
      if (status === 'busy') return 3;
      if (status === 'unknown') return 4;
      if (status === 'offline') return 6;
      return 5; // stopped / blocking error
    }
    if (ready && !warn) return 7;
    if (ready) return 8;
    if (agentBusy) return 9;
    if (status === 'busy' || status === 'unknown') return 10;
    if (status === 'offline') return 12;
    return 11;
  }

  // Dropdown ordering: healthy ready native first, then ready with warning, agent_busy native,
  // ready non-native, agent_busy non-native, busy/unknown, stopped/error, offline last.
  if (native && ready && !warn) return 0;
  if (native && ready) return 1;
  if (native && agentBusy) return 2;
  if (!native && ready && !warn) return 3;
  if (!native && ready) return 4;
  if (agentBusy) return 5;
  if (status === 'busy' || status === 'unknown') return 6;
  if (status === 'offline') return 8;
  return 7;
}

/** Enabled printer to preselect: clean ready native device first, avoiding warnings/unsettled jobs. */
export function preferredPrinter(printers = []) {
  const usable = (printers || []).filter((p) => p && p.enabled && p.adapter !== 'raw_tcp');
  if (!usable.length) return null;
  let best = usable[0];
  let bestScore = printerSelectionScore(best, { preferNative: true });
  for (let i = 1; i < usable.length; i++) {
    const score = printerSelectionScore(usable[i], { preferNative: true });
    if (score < bestScore) {
      best = usable[i];
      bestScore = score;
    }
  }
  return best;
}

/** Stable sort for printer `<select>` dropdowns: ready first, abnormal/offline last. */
export function sortPrintersForSelect(printers = []) {
  return [...(printers || [])]
    .map((printer, index) => ({ printer, index, score: printerSelectionScore(printer, { preferNative: false }) }))
    .sort((a, b) => (a.score - b.score) || (a.index - b.index))
    .map((entry) => entry.printer);
}

/** Concise dropdown option text: `<name> · <media> · <abnormal status if any>`. */
export function printerOptionLabel(printer) {
  if (!printer) return '';
  const media = printerMediaSizeText(printer);
  const ds = printer.capabilities?.device_state;
  let tag = '';
  if (printer.status === 'offline') tag = '离线';
  else if (ds?.blocking) tag = ds.label && ds.label !== '就绪' ? ds.label : '异常';
  else if (printer.status === 'stopped') tag = ds?.label && ds.label !== '就绪' ? ds.label : '停机';
  else if (printer.status === 'agent_busy') tag = '代理繁忙';
  else if (printer.status === 'busy') tag = '忙碌';
  else if (printer.status === 'unknown') tag = '未同步';
  else if (printer.last_error) tag = '同步失败';
  else if (Number(printer.unsettled_jobs) > 0) tag = '有未决任务';
  else if (printerHasWarning(printer) && media !== '未装耗材') tag = '有提示';
  return [printer.name, media, tag].filter(Boolean).join(' · ');
}

/** Preview modal header target name: `打印池（N 台）` in pool mode, otherwise the printer name. */
export function previewTargetLabel(printer, preview) {
  if (preview?.dispatch_mode === 'pool') {
    const count = preview.scheduling?.candidates?.length || 0;
    return count > 0 ? `打印池（${count} 台）` : '打印池';
  }
  return printer?.name || '';
}

/**
 * Applies a native device's geometry to a pristine blank document while remembering whether the
 * current feed length came from a fixed-length / upright device so switching back to continuous
 * tape restores the saved continuous length (default 60 mm) instead of keeping stale 83.9/98.6 mm.
 */
export function applyPristinePaperState(doc, { capabilities, profile, mediaWidthCode = null, tracker }) {
  if (!doc || !capabilities?.native || !profile) return false;
  const state = tracker || { fromFixed: false, savedFeedMm: null, savedLengthMode: null, savedOrientation: null };
  if (profile.upright_bitmap) {
    if (!state.fromFixed) {
      state.savedFeedMm = feedLengthMm(doc);
      state.savedLengthMode = documentLengthMode(doc);
      state.savedOrientation = documentOrientation(doc);
    }
    state.fromFixed = true;
    applyDevicePaper(doc, capabilities, profile, null);
    return true;
  }
  const heightMm = profile.printable_height_points * 25.4 / profile.head_dpi;
  if (state.fromFixed && state.savedOrientation) {
    doc.orientation = state.savedOrientation;
  }
  doc.dpi = profile.head_dpi;
  setCrossHeightMm(doc, heightMm);
  doc.media_width_mm = mediaWidthCode;
  doc.margins_mm = defaultMarginsForDevice(capabilities, profile, documentOrientation(doc));
  doc.margin_uniform = areAllMarginsEqual(doc.margins_mm);
  const split = splitMargins(doc, capabilities, profile);
  if (split.spec.fixedLength) {
    if (!state.fromFixed) {
      state.savedFeedMm = feedLengthMm(doc);
      state.savedLengthMode = documentLengthMode(doc);
      state.savedOrientation = documentOrientation(doc);
    }
    state.fromFixed = true;
    doc.length_mode = 'fixed';
    setFeedLengthMm(doc, split.spec.fixedFinalLengthMm);
  } else if (state.fromFixed) {
    const targetFeed = Number.isFinite(state.savedFeedMm) && state.savedFeedMm > 0
      ? state.savedFeedMm
      : DEFAULT_CONTINUOUS_LENGTH_MM;
    const minMm = Number.isFinite(split.spec.minFinalMm) ? split.spec.minFinalMm : 10;
    const maxMm = Number.isFinite(split.spec.maxFinalMm) ? split.spec.maxFinalMm : 1000;
    doc.length_mode = state.savedLengthMode || 'fixed';
    setFeedLengthMm(doc, Math.min(maxMm, Math.max(minMm, targetFeed)));
    state.fromFixed = false;
    state.savedFeedMm = null;
    state.savedLengthMode = null;
    state.savedOrientation = null;
  }
  return true;
}

/**
 * Tracks Quick Print's `#label-length` value across fixed-length/upright <-> continuous transitions
 * so switching back to continuous never leaves a fractional fixed length (e.g. `83.9`) under `step="1"`.
 */
export function quickContinuousLengthRestore({ tracker, currentValue, fixedLength, minMm = 5, maxMm = 998 }) {
  if (fixedLength) {
    if (!tracker.fromFixed) {
      const parsed = Number(currentValue);
      tracker.savedLength = Number.isFinite(parsed) && parsed > 0 ? Math.round(parsed) : 50;
    }
    tracker.fromFixed = true;
    return null;
  }
  if (!tracker.fromFixed) return null;
  const restored = Math.min(Math.floor(maxMm), Math.max(Math.ceil(minMm), Math.round(tracker.savedLength || 50)));
  tracker.fromFixed = false;
  tracker.savedLength = null;
  return restored;
}

/**
 * Formats a margin in mm to at most 2 decimals while staying strictly inside `[field.min, field.max]`
 * (matching the Layout tab's `ceil2` lower bound so `0.988 -> 0.99`, `1.501 -> 1.51`, `2.963 -> 2.97`).
 */
export function formatMarginMmDisplay(mm, field = null) {
  if (mm === null || mm === undefined || mm === '') return '';
  const value = Number(mm);
  if (!Number.isFinite(value)) return '';
  let display = round2(value);
  if (field && Number.isFinite(field.min) && display < field.min - 1e-9 && value >= field.min - EPS) {
    display = ceil2(field.min);
  }
  if (field && Number.isFinite(field.max) && display > field.max + 1e-9 && value <= field.max + EPS) {
    display = floor2(field.max);
  }
  return String(Number(display.toFixed(2)));
}

/**
 * Computes the clean `margin_mm` value to display in Print Settings from a Layout `splitMargins`
 * result: preserves the user's symmetric input (e.g. `2`, `8`, `0.99`, `1.51`) whenever it
 * quantizes to the exact same hardware dot count, avoiding 3-decimal dot-quantization jitter.
 */
export function syncedDeviceMarginMm(split, field = null) {
  if (!split || !field?.supported || field.adjustable === false) return null;
  const min = Number.isFinite(field.min) ? field.min : 0;
  const max = Number.isFinite(field.max) ? field.max : 127;
  const feedDpi = split.spec?.feedDpi;
  const desiredStart = split.orientation === 'portrait' ? split.desired?.top : split.desired?.left;
  const desiredEnd = split.orientation === 'portrait' ? split.desired?.bottom : split.desired?.right;
  if (
    split.explicit
    && Number.isFinite(feedDpi) && feedDpi > 0
    && Number.isFinite(desiredStart) && Number.isFinite(desiredEnd)
    && Math.abs(desiredStart - desiredEnd) < EPS
  ) {
    const desired = desiredStart;
    const desiredDots = Math.round(desired * feedDpi / 25.4);
    if (desiredDots === split.deviceMarginDots && desired >= min - EPS && desired <= max + EPS) {
      const text = formatMarginMmDisplay(desired, { min, max });
      return text === '' ? null : Number(text);
    }
  }
  if (!Number.isFinite(split.deviceMarginMm)) return null;
  const clamped = Math.min(max, Math.max(min, split.deviceMarginMm));
  const text = formatMarginMmDisplay(clamped, { min, max });
  return text === '' ? null : Number(text);
}
