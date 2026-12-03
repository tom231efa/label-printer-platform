// Pure print-settings normalization, content hints, and server configuration proposal controller.
import { isOptionalSettingKey, normalizeOptionalSettings } from './print-settings-brother.js';

// Project-level settings. Vendor protocol values are resolved by the Rust backend.
export const PRINT_MODES = ['default', 'standard', 'high_resolution', 'fast', 'medium', 'slow', 'high_quality', 'vivid'];
export const CUT_MODES = ['each_label', 'after_job', 'every_n', 'none'];
export function defaultPrintSettings() {
  return { mode: 'default', density: null, cut_mode: 'each_label', cut_every_n: null, half_cut: false, half_cut_continuous: false, half_cut_error_detection: false, drop_stop: false, chain_print: false, special_tape_no_cut: false, margin_mm: null, mirror: false, reverse_order: false, collate: false, acknowledge_media_recommendations: false, expected_media_type: null };
}
export function normalizePrintSettings(input = {}) {
  if (!input || typeof input !== 'object' || Array.isArray(input)) throw new Error('打印设置格式无效');
  const settings = defaultPrintSettings();
  for (const key of Object.keys(input)) if (!Object.hasOwn(settings, key) && key !== 'cut_first_group_n' && !isOptionalSettingKey(key)) throw new Error('存在不支持的打印设置');
  Object.assign(settings, input);
  if (settings.cut_first_group_n === null || settings.cut_first_group_n === undefined) delete settings.cut_first_group_n;
  normalizeOptionalSettings(settings);
  if (!PRINT_MODES.includes(settings.mode) || !CUT_MODES.includes(settings.cut_mode)) throw new Error('速度或切割方式无效');
  if (settings.density !== null && !Number.isSafeInteger(settings.density)) throw new Error('打印浓度须为整数');
  if (settings.margin_mm !== null && !Number.isFinite(settings.margin_mm)) throw new Error('设备边距数值无效');
  if (settings.expected_media_type !== null && (!Number.isSafeInteger(settings.expected_media_type) || settings.expected_media_type < 0 || settings.expected_media_type > 255)) throw new Error('耗材选择无效');
  if (settings.cut_every_n !== null && (!Number.isSafeInteger(settings.cut_every_n) || settings.cut_every_n < 1)) throw new Error('切刀间隔须为正整数');
  if (settings.cut_mode === 'every_n' && settings.cut_every_n === null) throw new Error('请填写切割间隔张数');
  if (settings.cut_mode !== 'every_n' && settings.cut_every_n !== null) throw new Error('仅间隔切割可填写张数');
  if (Object.hasOwn(settings, 'cut_first_group_n')) {
    if (settings.cut_mode !== 'every_n') throw new Error('仅间隔切割可设置首组切割张数');
    if (!Number.isSafeInteger(settings.cut_first_group_n) || settings.cut_first_group_n < 1 || settings.cut_first_group_n >= settings.cut_every_n) {
      throw new Error('首组切割张数须小于间隔张数且至少为 1');
    }
  }
  for (const key of ['half_cut', 'half_cut_continuous', 'half_cut_error_detection', 'drop_stop', 'chain_print', 'special_tape_no_cut', 'mirror', 'reverse_order', 'collate', 'acknowledge_media_recommendations']) if (typeof settings[key] !== 'boolean') throw new Error('打印开关设置无效');
  return settings;
}
export const base64Bytes = (value) => value.length / 4 * 3 - (value.endsWith('==') ? 2 : value.endsWith('=') ? 1 : 0);
export function jobName(title, suffix = '') {
  const text = String(title).trim(); if (!text || /\p{Cc}/u.test(text)) throw new Error('任务名称无效');
  const encoder = new TextEncoder(), budget = 200 - encoder.encode(suffix).length; let result = '', bytes = 0;
  for (const char of text) { const size = encoder.encode(char).length; if (bytes + size > budget) break; result += char; bytes += size; }
  return result.trimEnd() + suffix;
}

export const CONFIGURATION_SOURCES = { device: '自动推荐', driver_default: '默认设置', last_used: '上次设置', current: '修正当前设置' };
export function printContentHints(value = { bitmap_images: 0 }) {
  if (!value || typeof value !== 'object') throw new Error('打印内容参数无效');
  const result = { bitmap_images: value.bitmap_images ?? 0 };
  for (const key of ['solid_fills', 'limited_barcodes']) if (Object.hasOwn(value, key)) result[key] = value[key];
  for (const [key, count] of Object.entries(result)) if (!Number.isSafeInteger(count) || count < 0 || count > 200) throw new Error('内容数量须为 0–200 的整数');
  return result;
}
export function documentContentHints(document) {
  const hints = { bitmap_images: 0, solid_fills: 0, limited_barcodes: 0 }, limited = new Set(['CODE_128', 'GS1_128', 'CODE_39', 'EAN_13', 'EAN_8', 'UPC_A', 'UPC_E', 'CODABAR', 'ITF']);
  for (const object of document.objects) {
    if (object.hidden) continue;
    if (object.type === 'image') hints.bitmap_images++;
    if (['rect', 'ellipse'].includes(object.type) && ['#000', '#000000', 'black'].includes(String(object.fill).toLowerCase())) hints.solid_fills++;
    if (object.type === 'barcode' && limited.has(object.symbology)) hints.limited_barcodes++;
  }
  return printContentHints(hints);
}

/** A read-only proposal is never applied by a poll or by a late response. */
export function createPrintConfiguration({ api, getPrinter, getSettings, getContext = () => '', getContentHints = () => ({ bitmap_images: 0 }), setSettings, onUpdate = () => {} }) {
  let source = 'device', proposal = null, beforeProposal = '', version = 0, busy = false, error = '', message = '', undo = null;
  const identity = () => JSON.stringify([getPrinter()?.id, getContext(), getSettings(), printContentHints(getContentHints())]);
  function status() { return { source, proposal: proposal && structuredClone(proposal), busy, error, message, canUndo: !!undo && undo.printer_id === getPrinter()?.id && undo.context === getContext() && undo.content === JSON.stringify(printContentHints(getContentHints())) && JSON.stringify(getSettings()) === JSON.stringify(undo.after) }; }
  function announce() { onUpdate(status()); }
  function invalidate({ clearUndo = false } = {}) { version++; proposal = null; beforeProposal = ''; busy = false; error = ''; message = ''; if (clearUndo) undo = null; announce(); }
  return {
    status,
    invalidate,
    setSource(value) { if (!Object.hasOwn(CONFIGURATION_SOURCES, value)) throw new Error('配置来源无效'); source = value; invalidate(); },
    async generate() {
      const printer = getPrinter(); if (!printer?.id) throw new Error('请先选择设备');
      const current = getSettings(), context = identity(), requestedSource = source, requestVersion = ++version;
      proposal = null; busy = true; error = ''; message = ''; announce();
      try {
        const body = { source: requestedSource, ...(current ? { settings: structuredClone(current) } : {}), content: printContentHints(getContentHints()) };
        const response = await api(`/api/printers/${encodeURIComponent(printer.id)}/print-configuration`, 'POST', body);
        if (requestVersion !== version) return null;
        if (context !== identity()) { message = '设备或设置已变化，请重新应用'; return null; }
        if (!response || response.source !== requestedSource || typeof response.apply_allowed !== 'boolean' || !Array.isArray(response.changes) || !Array.isArray(response.warnings) || !Array.isArray(response.unresolved)) throw new Error('配置数据异常，未修改设置');
        if (response.changes.some((item) => !item || typeof item.field !== 'string' || typeof item.reason !== 'string' || !Object.hasOwn(item, 'from') || !Object.hasOwn(item, 'to'))) throw new Error('配置数据异常，未修改设置');
        if (response.apply_allowed) {
          if (!response.proposed_settings || !Object.keys(defaultPrintSettings()).every((key) => Object.hasOwn(response.proposed_settings, key))) throw new Error('配置数据异常，未修改设置');
          normalizePrintSettings(response.proposed_settings);
        }
        proposal = structuredClone(response); beforeProposal = context;
        message = response.apply_allowed ? '请核对变更后应用' : '无法自动匹配，请查看原因';
        return structuredClone(response);
      } catch (cause) { if (requestVersion === version) error = cause.message; return null; }
      finally { if (requestVersion === version) { busy = false; announce(); } }
    },
    apply() {
      if (!proposal?.apply_allowed || beforeProposal !== identity()) throw new Error('配置已过期，请重新匹配');
      const before = structuredClone(getSettings()), after = normalizePrintSettings(proposal.proposed_settings);
      undo = { printer_id: getPrinter().id, context: getContext(), content: JSON.stringify(printContentHints(getContentHints())), before, after: structuredClone(after) }; proposal = null; beforeProposal = ''; version++;
      setSettings(after); message = '已匹配耗材，可撤销'; error = ''; announce();
      return structuredClone(after);
    },
    undo() {
      if (!status().canUndo) throw new Error('设置已变更，无法撤销');
      const before = structuredClone(undo.before); undo = null; proposal = null; beforeProposal = ''; version++;
      setSettings(before); message = '已重置设置'; error = ''; announce(); return structuredClone(before);
    },
  };
}

/**
 * Shared version-guarded match request & undo-snapshot tracker used by both
 * native print settings and the unified editor print dialog.
 */
export function createAutoConfigTracker() {
  let version = 0;
  let undoSnapshot = null;

  function isCurrent(token, printerId, contextKey = '') {
    return Boolean(
      token
      && token.version === version
      && token.printerId === (printerId || '')
      && token.contextKey === String(contextKey ?? ''),
    );
  }

  return {
    version: () => version,
    /** Advances version on user edit, supply change, printer switch, or reset and clears undo. */
    invalidate() {
      version += 1;
      undoSnapshot = null;
      return version;
    },
    /** Starts a match request: advances version to supersede in-flight calls without clearing undo. */
    begin(printerId, contextKey = '') {
      version += 1;
      return Object.freeze({
        version,
        printerId: printerId || '',
        contextKey: String(contextKey ?? ''),
      });
    },
    isCurrent,
    /** Records undo snapshot only when a current match actually changed state; no-op keeps prior undo. */
    commit(token, { printerId, contextKey = '', hasChanges, snapshot = null }) {
      if (!isCurrent(token, printerId, contextKey)) {
        return { applied: false, stale: true, undo: undoSnapshot };
      }
      if (!hasChanges) {
        return { applied: false, stale: false, undo: undoSnapshot };
      }
      undoSnapshot = snapshot;
      return { applied: true, stale: false, undo: undoSnapshot };
    },
    /** Consumes the active undo snapshot for `printerId` and advances version. */
    takeUndo(printerId) {
      if (!undoSnapshot || !printerId || undoSnapshot.printerId !== printerId) {
        undoSnapshot = null;
        return null;
      }
      const taken = undoSnapshot;
      undoSnapshot = null;
      version += 1;
      return taken;
    },
    peekUndo(printerId) {
      if (!undoSnapshot || !printerId || undoSnapshot.printerId !== printerId) return null;
      return undoSnapshot;
    },
  };
}

/**
 * Shared monotonic request-version & lifecycle guard for async operations across both
 * native pages and the unified editor.
 * - `begin(key)` returns an `isCurrent()` check tied to the global epoch and per-key monotonic sequence.
 * - `invalidate(key)`, `invalidatePrefix(prefix)`, `invalidateAll()`, and `markUnmounted()`
 *   supersede older in-flight calls and abort any matching AbortController created via `beginAbort(key)`.
 */
export function createAsyncGuard() {
  let mounted = true;
  let epoch = 0;
  const seqByKey = new Map();
  const abortByKey = new Map();

  function abortKey(key) {
    const controller = abortByKey.get(key);
    if (controller) {
      controller.abort();
      abortByKey.delete(key);
    }
  }

  function abortAll() {
    for (const controller of abortByKey.values()) controller.abort();
    abortByKey.clear();
  }

  return {
    isMounted: () => mounted,
    markMounted() {
      mounted = true;
    },
    markUnmounted() {
      mounted = false;
      epoch += 1;
      abortAll();
    },
    invalidateAll() {
      epoch += 1;
      abortAll();
    },
    invalidate(key) {
      const k = String(key);
      seqByKey.set(k, (seqByKey.get(k) || 0) + 1);
      abortKey(k);
    },
    invalidatePrefix(prefix) {
      const p = String(prefix);
      for (const k of [...seqByKey.keys()]) {
        if (k.startsWith(p)) seqByKey.set(k, (seqByKey.get(k) || 0) + 1);
      }
      for (const k of [...abortByKey.keys()]) {
        if (k.startsWith(p)) abortKey(k);
      }
    },
    version(key) {
      return seqByKey.get(String(key)) || 0;
    },
    begin(key) {
      const k = String(key);
      const capturedEpoch = epoch;
      const capturedSeq = (seqByKey.get(k) || 0) + 1;
      seqByKey.set(k, capturedSeq);
      return () => mounted && epoch === capturedEpoch && seqByKey.get(k) === capturedSeq;
    },
    beginAbort(key) {
      const k = String(key);
      abortKey(k);
      const controller = new AbortController();
      abortByKey.set(k, controller);
      return controller.signal;
    },
  };
}
