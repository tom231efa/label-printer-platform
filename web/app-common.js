// Small helpers shared by the shell pages.
import { esc, noticeSource, tip } from './ui.js';

// The model table of the server (GET /api/models): every model with a native connection and what it accepts.
let modelTable = [];
export function setModels(list) { modelTable = Array.isArray(list) ? list : []; }
export const models = () => modelTable;
export const modelOf = (printer) => modelTable.find((m) => m.adapter === printer?.adapter && m.model === printer?.model) || null;
export const NATIVE_ADAPTERS = Object.freeze(['brother_raster', 'epson_labelworks', 'brother_ql', 'brother_ql2', 'brother_fbpl', 'brother_tdrj', 'brother_vc500w']);
export const POOL_ADAPTERS = Object.freeze(['brother_raster', 'epson_labelworks']);
export const STATUS_TEXT = { unknown: '未知', ready: '就绪', busy: '忙碌', agent_busy: '代理繁忙', stopped: '停机', port_ready: '就绪', offline: '离线', queued: '排队中', sending: '发送中', submitted: '已提交', submitted_unconfirmed: '待确认', needs_review: '待核对', cancel_requested: '取消中', completed: '已完成', failed: '失败', canceled: '已取消' };
export const ADAPTER_TEXT = { ipp: 'IPP', raw_tcp: 'RAW', brother_raster: 'Brother', epson_labelworks: 'Epson', brother_ql: 'Brother', brother_ql2: 'Brother', brother_fbpl: 'Brother', brother_tdrj: 'Brother', brother_vc500w: 'Brother' };
const STATUS_TONE = { ready: 'good', completed: 'good', port_ready: 'good', offline: 'bad', failed: 'bad', stopped: 'warn', agent_busy: 'warn', needs_review: 'warn', submitted_unconfirmed: 'warn', busy: 'busy', sending: 'busy', submitted: 'busy', cancel_requested: 'busy' };
export const isNative = (printer) => NATIVE_ADAPTERS.includes(printer?.adapter);
export const supportsPrintPool = (printer) => POOL_ADAPTERS.includes(printer?.adapter);
export const formatDate = (value) => value ? new Date(value * 1000).toLocaleString('zh-CN', { hour12: false }) : '—';
export const count = (value) => Number(value ?? 0).toLocaleString('zh-CN');
export function statusBadge(value, enabled = true, tipText = '') {
  if (!enabled) return `<span class="status off"${tip(tipText)}>已停用</span>`;
  return `<span class="status ${STATUS_TONE[value] || ''}"${tip(tipText)}>${esc(STATUS_TEXT[value] || value || '未知')}</span>`;
}
/** Extracts actionable error/warn items from a printer's structured `device_state` for `!` popovers. */
export function printerDeviceIssues(printer) {
  const state = printer?.capabilities?.device_state;
  const issues = state?.issues;
  if (!Array.isArray(issues)) return [];
  return issues
    .filter((item) => item && (item.severity === 'error' || item.severity === 'warn'))
    .map((item) => {
      const entry = {
        text: item.action ? `${item.label}：${item.action}` : String(item.label || ''),
        severity: item.severity === 'error' ? 'error' : 'warn',
      };
      // Attach structured detail metadata non-enumerably so callers keep `{ text, severity }` shape.
      Object.defineProperties(entry, {
        code: { value: item.code || '', enumerable: false },
        category: { value: item.category || '', enumerable: false },
        action: { value: item.action || '', enumerable: false },
        deviceName: { value: printer?.name || '', enumerable: false },
        deviceState: { value: state?.label || '', enumerable: false },
      });
      return entry;
    })
    .filter((item) => item.text);
}
/** Renders a printer status badge using its concise Chinese `device_state` short label when present. */
export function printerStatusBadge(printer, tipText = '') {
  if (!printer) return '';
  if (!printer.enabled) return `<span class="status off"${tip(tipText)}>已停用</span>`;
  if (printer.status === 'agent_busy') {
    const lines = [...new Set(['空出后自动恢复', ...String(tipText || '').split('\n').filter(Boolean)])];
    return statusBadge('agent_busy', printer.enabled, lines.join('\n'));
  }
  const state = printer.capabilities?.device_state;
  if (printer.status !== 'offline' && state && typeof state.label === 'string' && state.label && state.label !== '就绪') {
    const tone = state.category === 'busy' ? 'busy' : state.severity === 'error' ? 'bad' : 'warn';
    const actions = Array.isArray(state.issues) ? state.issues.map((item) => item?.action).filter(Boolean) : [];
    const lines = [...new Set([...actions, ...String(tipText || '').split('\n').filter(Boolean)])];
    return `<span class="status ${tone}"${tip(lines.join('\n'))}>${esc(state.label)}</span>`;
  }
  return statusBadge(printer.status, printer.enabled, tipText);
}
/** An empty list: a short line, an action, or both. */
export const emptyState = (title, action = '') => `<div class="empty">${title ? `<strong>${esc(title)}</strong>` : ''}${action}</div>`;
/** Returns the server-supplied error message verbatim without truncating, falling back to HTTP status. */
export function apiErrorMessage(data, status) {
  return typeof data?.error === 'string' && data.error ? data.error : `请求失败（${status}）`;
}
const PRINT_SUBMIT_PATH_RE = /^\/api\/jobs(?:\/(?:native|batch)|\/[^/?#]+\/recover)?(?:[?#]|$)/;
/** Returns true for print job submission/recovery POST requests where a disconnect may still have queued work. */
export function isPrintSubmitRequest(path, method = 'GET') {
  return String(method || 'GET').toUpperCase() === 'POST' && PRINT_SUBMIT_PATH_RE.test(String(path || ''));
}
/** Concise timeout/network error copy; only print submissions ask the user to check the jobs page. */
export function networkErrorMessage(kind, path, method = 'GET') {
  const suffix = isPrintSubmitRequest(path, method) ? '请检查任务页' : '请重试';
  return kind === 'timeout' ? `请求超时，${suffix}` : `网络中断，${suffix}`;
}
/** Appends the running platform version to the help text when available. */
export function helpWithVersion(baseText, version) {
  return typeof version === 'string' && version ? `${baseText}\n\n版本 ${version}` : baseText;
}
export const printerFields = (p) => ({ name: p.name, manufacturer: p.manufacturer, model: p.model, location: p.location || '', adapter: p.adapter, endpoint: p.endpoint, web_url: p.web_url || null, media_width_mm: p.media_width_mm ?? null, enabled: p.enabled });
/** Paper width text (without "mm") for a registered tape/special-medium width of a printer or model. */
export function tapeWidthText(subject, width = subject?.media_width_mm) {
  if (!Number.isFinite(width)) return '';
  if (width === subject?.media_width_mm && Number.isFinite(subject?.tape_width_mm)) return String(subject.tape_width_mm);
  const listed = modelOf(subject);
  const labelSource = Array.isArray(subject?.width_labels) ? subject : listed;
  if (Array.isArray(labelSource?.widths) && Array.isArray(labelSource?.width_labels)) {
    const labelIndex = labelSource.widths.indexOf(width);
    if (labelIndex >= 0 && typeof labelSource.width_labels[labelIndex] === 'string' && labelSource.width_labels[labelIndex]) {
      return labelSource.width_labels[labelIndex];
    }
  }
  const model = Array.isArray(subject?.widths) ? subject : listed;
  const index = Array.isArray(model?.widths) ? model.widths.indexOf(width) : -1;
  const paper = index >= 0 && Array.isArray(model.widths_mm) ? model.widths_mm[index] : null;
  return String(Number.isFinite(paper) ? paper : width);
}
/** Tape width the device itself last reported, as the registered width this model accepts. */
export function reportedWidth(printer) {
  const cap = printer?.capabilities || {}, model = modelOf(printer);
  if (!model || !Array.isArray(model.widths) || !model.widths.length) return null;
  if (printer?.adapter === 'brother_ql' || printer?.adapter === 'brother_ql2') {
    const loaded = cap.loaded_media;
    if (!loaded || loaded.kind !== 'continuous' || !Number.isFinite(loaded.width_mm)) return null;
    const width = Math.round(loaded.width_mm);
    return model.widths.includes(width) ? width : null;
  }
  if (printer?.adapter === 'brother_vc500w') {
    const width = cap.loaded_roll?.nominal_width_mm;
    return Number.isFinite(width) && model.widths.includes(width) ? width : null;
  }
  if (cap.source === 'brother_web') {
    if (!Number.isFinite(cap.width_mm)) return null;
    if (Array.isArray(model.widths_mm)) {
      const index = model.widths_mm.indexOf(cap.width_mm);
      return index >= 0 && Number.isFinite(model.widths[index]) ? model.widths[index] : null;
    }
    return model.widths.includes(cap.width_mm) ? cap.width_mm : null;
  }
  return Number.isFinite(cap.media_width_mm) && model.widths.includes(cap.media_width_mm) ? cap.media_width_mm : null;
}

/**
 * Turns the `hold` of a queued job (see `Store::queue`) into what to show and which one-click fix applies:
 * `sync` the printer, `enable` it, or `resolve` the job that blocks it.
 */
/** Seconds after which an automatic query asks a printer again; a more recent answer is reused. */
export const AUTO_QUERY_AGE = 20;

export function queueHold(hold) {
  const ahead = Number.isSafeInteger(hold?.ahead) ? hold.ahead : 0;
  switch (hold?.code) {
    case 'ready': return ahead ? { text: `前方 ${ahead} 个任务`, tone: '', tipText: '按顺序逐个打印' } : { text: '即将发送', tone: 'busy', tipText: '即将发送' };
    case 'agent_busy': return { text: '代理繁忙', tone: 'warn', tipText: '空出后自动继续' };
    case 'printer_offline': return { text: '设备离线', tone: 'bad', query: true, tipText: '恢复后自动继续' };
    case 'printer_stopped': return { text: hold.label || '设备停机', tone: 'warn', query: true, tipText: hold.action || '排除故障后继续' };
    case 'printer_busy': return { text: hold.label || '设备忙碌', tone: 'busy', query: true, tipText: hold.action || '空闲后自动继续' };
    case 'status_unknown': return { text: hold.label || '状态未知', tone: 'warn', query: true, tipText: hold.action || '点同步获取状态' };
    case 'printer_disabled': return { text: '设备已停用', tone: 'off', action: 'enable', tipText: '启用后自动继续' };
    case 'printer_missing': return { text: '设备已删除', tone: 'bad', tipText: '取消后重新创建' };
    case 'unsettled_job': {
      const name = hold.job?.name || '';
      return ['needs_review', 'submitted_unconfirmed'].includes(hold.job?.status)
        ? { text: `待核对“${name}”`, tone: 'warn', action: 'resolve', tipText: '处理待核对任务后继续' }
        : { text: `正在处理“${name}”`, tone: 'busy', tipText: '前一任务结束后继续' };
    }
    default: return { text: '排队中', tone: '', tipText: '' };
  }
}

/**
 * Probes one printer, aligns its configured tape width when the device reports a different registered width,
 * and propagates failure severity from every step (probe, width PUT, device error/blocking state).
 */
export async function syncPrinterTarget(printer, { api, reportedWidthFn = reportedWidth, printerFieldsFn = printerFields, tapeWidthTextFn = tapeWidthText } = {}) {
  const result = {
    id: printer.id,
    name: printer.name,
    notes: [],
    ok: true,
    blocked: false,
    warn: false,
    widthFailed: false,
    printer: null,
  };
  const path = `/api/printers/${encodeURIComponent(printer.id)}`;
  const probe = async () => {
    try { return await api(`${path}/probe`, 'POST'); }
    catch (error) { result.notes.push(error?.message || '无法连接设备'); result.ok = false; return null; }
  };
  let current = await probe();
  const width = current && reportedWidthFn(current);
  if (width && width !== current.media_width_mm) {
    try {
      await api(path, 'PUT', { ...printerFieldsFn(current), media_width_mm: width });
      result.notes.push(`带宽已更新为 ${tapeWidthTextFn(current, width)} mm`);
      current = await probe();
    } catch (error) {
      // The server keeps the target of a printer fixed while it has unfinished jobs, so they are not sent for the wrong tape.
      if (error?.http === 409) {
        result.blocked = true;
        result.notes.push(`实际 ${tapeWidthTextFn(current, width)} mm，有未完成任务暂未更新`);
      } else {
        result.ok = false;
        result.widthFailed = true;
        result.notes.push(`带宽更新失败：${error?.message || '请重试'}`);
      }
    }
  }
  if (current?.last_error) {
    result.notes.push(current.last_error);
    result.ok = false;
  } else {
    const devState = current?.capabilities?.device_state;
    if (devState?.blocking && devState.label) {
      result.notes.push(devState.label);
      if (devState.category === 'stopped' || devState.category === 'offline') result.ok = false;
      else result.warn = true;
    } else if (devState?.category === 'offline') {
      result.notes.push(devState.label || '设备离线');
      result.ok = false;
    }
  }
  result.printer = current;
  return result;
}

function formatSyncBatchSummary(remainingDetails) {
  const failedCount = remainingDetails.filter((d) => d.tone === 'error').length;
  const warnCount = remainingDetails.filter((d) => d.tone === 'warn').length;
  const blockedCount = remainingDetails.filter((d) => d.blocked).length;
  if (failedCount > 0) {
    return {
      message: warnCount ? `${failedCount} 台同步失败，${warnCount} 台待更新` : `${failedCount} 台同步失败`,
      tone: 'error',
      keepAction: blockedCount > 0,
    };
  }
  return {
    message: blockedCount > 0 ? `${warnCount} 台带宽待更新` : `${warnCount} 台状态提醒`,
    tone: 'warn',
    keepAction: blockedCount > 0,
  };
}

/**
 * Formats single- or multi-printer sync results into a concise toast descriptor with
 * canonical per-object `sync:<printerId>` source keys and expandable failure details.
 */
export function summarizeSyncToast(results, { showJobsAction = null } = {}) {
  if (!Array.isArray(results) || !results.length) return null;
  if (results.length === 1) {
    const r = results[0];
    const source = noticeSource('sync', r.id);
    const tone = !r.ok ? 'error' : (r.blocked || r.warn) ? 'warn' : 'success';
    const action = r.blocked ? showJobsAction : null;
    if (tone === 'success') {
      const note = r.notes.join('；');
      const full = note ? `${r.name}：${note}` : `${r.name}：已同步`;
      const message = [...full].length <= 20 ? full : (note && [...note].length <= 20 ? note : '已同步设备状态');
      return { message, action: null, options: { tone: 'success', source } };
    }
    const detailText = r.notes.join('；') || (tone === 'warn' ? '带宽暂未更新' : '同步失败');
    const shortTitle = tone === 'warn'
      ? (r.blocked ? `${r.name}：带宽暂未更新` : `${r.name}：${r.notes[0] || '状态提醒'}`)
      : (r.widthFailed ? `${r.name}：带宽更新失败` : `${r.name}：同步失败`);
    const fallbackTitle = tone === 'warn' ? (r.blocked ? '带宽暂未更新' : '设备状态提醒') : (r.widthFailed ? '带宽更新失败' : '同步失败');
    const message = [...shortTitle].length <= 18 ? shortTitle : fallbackTitle;
    return {
      message,
      action,
      options: {
        tone,
        source,
        sources: source ? [source] : [],
        details: [{ source, title: r.name, detail: detailText, tone, blocked: Boolean(r.blocked) }],
        formatBatchSummary: formatSyncBatchSummary,
      },
    };
  }

  const failed = results.filter((r) => !r.ok);
  const warned = results.filter((r) => r.ok && (r.blocked || r.warn));
  if (failed.length || warned.length) {
    const details = [
      ...failed.map((r) => ({
        source: noticeSource('sync', r.id),
        title: r.name,
        detail: r.notes.join('；') || '同步失败',
        tone: 'error',
        blocked: false,
      })),
      ...warned.map((r) => ({
        source: noticeSource('sync', r.id),
        title: r.name,
        detail: r.notes.join('；') || (r.blocked ? '有未完成任务暂未更新' : '状态提醒'),
        tone: 'warn',
        blocked: Boolean(r.blocked),
      })),
    ];
    const sources = details.map((d) => d.source).filter(Boolean);
    const failedOrWarnedSet = new Set(sources);
    const clearedSources = [
      ...new Set(
        results
          .filter((r) => r.ok && !r.blocked && !r.warn)
          .map((r) => noticeSource('sync', r.id))
          .filter((src) => src && !failedOrWarnedSet.has(src)),
      ),
    ];
    const summary = formatSyncBatchSummary(details);
    return {
      message: summary.message,
      action: summary.keepAction ? showJobsAction : null,
      options: {
        tone: summary.tone,
        ...(sources.length === 1 ? { source: sources[0] } : {}),
        sources,
        ...(clearedSources.length ? { clearsSources: clearedSources } : {}),
        details,
        formatBatchSummary: formatSyncBatchSummary,
      },
    };
  }
  return {
    message: `已同步 ${results.length} 台设备`,
    action: null,
    options: {
      tone: 'success',
      clearsSources: results.map((r) => noticeSource('sync', r.id)).filter(Boolean),
    },
  };
}
