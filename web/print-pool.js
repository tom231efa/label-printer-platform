import { modelOf, supportsPrintPool } from './app-common.js';
import { clone, esc } from './editor-model.js';
import { printerPoolAvailabilityReason } from './printer-linkage.js';
import { bindFoldState, foldAttrs, info, setFormError, switchRow, tip } from './ui.js';
import { icon } from './icons.js';

/** A candidate's state: colour and symbol carry the verdict, the text gives the short reason. */
const candidateState = (available, text) => `<span class="pool-candidate-state ${available ? 'available' : 'unavailable'}">${icon(available ? 'check' : 'close')}<span>${esc(text)}</span></span>`;

export const SCHEDULING_STRATEGIES = Object.freeze([
  { value: 'model_and_media', label: '型号与标签带一致' },
  { value: 'width_and_color', label: '宽度与颜色一致' },
]);
export const DEFAULT_SCHEDULING_STRATEGY = 'model_and_media';
export const SCHEDULING_STRATEGY_TIP =
  '同型号与耗材，或仅按带宽与颜色跨机分配';

export function schedulingStrategy(value = DEFAULT_SCHEDULING_STRATEGY) {
  if (SCHEDULING_STRATEGIES.some((item) => item.value === value)) return value;
  throw new Error('调度策略无效');
}
export function schedulingStrategyLabel(value = DEFAULT_SCHEDULING_STRATEGY) {
  return SCHEDULING_STRATEGIES.find((item) => item.value === value)?.label || SCHEDULING_STRATEGIES[0].label;
}
export function printPriority(value = 50) {
  if (!Number.isSafeInteger(value) || value < 0 || value > 100) throw new Error('优先级须为 0–100 的整数');
  return value;
}
export function extraCandidateIds(primaryId, values = []) {
  if (!Array.isArray(values) || values.some((id) => typeof id !== 'string' || !id)) throw new Error('候选设备列表无效');
  const ids = [...new Set(values)].filter((id) => id !== primaryId);
  if (ids.length > 15) throw new Error('打印池最多 16 台设备');
  return ids;
}
export function frozenCandidateTargets(values = []) {
  if (!Array.isArray(values) || values.length > 16) throw new Error('候选设备信息无效，请重新预览');
  const ids = new Set();
  for (const target of values) {
    if (!target || typeof target.printer_id !== 'string' || !target.printer_id || ids.has(target.printer_id) || typeof target.target_fingerprint !== 'string' || !target.target_fingerprint || typeof target.media_signature !== 'string' || !target.media_signature) throw new Error('候选设备信息无效，请重新预览');
    if (target.variant_id != null && (typeof target.variant_id !== 'string' || !target.variant_id || target.variant_id.length > 64)) throw new Error('候选设备信息无效，请重新预览');
    ids.add(target.printer_id);
  }
  return values.map(({ printer_id, target_fingerprint, media_signature, variant_id }) => ({
    printer_id,
    target_fingerprint,
    media_signature,
    ...(variant_id ? { variant_id } : {}),
  }));
}
export function verifyScheduling(preview, selection = null) {
  const { scheduling, dispatch_mode, media_signature } = preview;
  if (!['fixed', 'pool'].includes(dispatch_mode) || !scheduling || typeof scheduling.reason !== 'string' || !Array.isArray(scheduling.candidates)) throw new Error('调度预览信息不完整，请重试');
  const rawStrategy = scheduling.strategy ?? preview.scheduling_strategy;
  const strategy = rawStrategy != null ? schedulingStrategy(rawStrategy) : DEFAULT_SCHEDULING_STRATEGY;
  if (selection?.scheduling_strategy && strategy !== selection.scheduling_strategy) throw new Error('调度策略与请求不符，请重试');
  const targets = frozenCandidateTargets(scheduling.targets), ids = new Set(), allowed = selection ? new Set([selection.printer_id, ...extraCandidateIds(selection.printer_id, selection.candidate_printer_ids)]) : null;
  if (selection && dispatch_mode !== (allowed.size > 1 ? 'pool' : 'fixed')) throw new Error('派发模式不符，请重新预览');
  for (const candidate of scheduling.candidates) {
    if (!candidate || typeof candidate.printer_id !== 'string' || !candidate.printer_id || ids.has(candidate.printer_id) || allowed && !allowed.has(candidate.printer_id) || typeof candidate.name !== 'string' || typeof candidate.eligible !== 'boolean' || !Array.isArray(candidate.reasons) || candidate.reasons.some((reason) => typeof reason !== 'string')) throw new Error('候选设备状态异常，请重新预览');
    if (candidate.queue_pages != null && (!Number.isSafeInteger(candidate.queue_pages) || candidate.queue_pages < 0)) throw new Error('候选设备排队数无效');
    ids.add(candidate.printer_id);
  }
  const eligible = new Set(scheduling.candidates.filter((item) => item.eligible).map((item) => item.printer_id));
  if (dispatch_mode === 'fixed') {
    if (targets.length || eligible.size !== 1 || ids.size !== 1 || !eligible.has(scheduling.selected_printer_id) || selection && scheduling.selected_printer_id !== selection.printer_id) throw new Error('目标设备与请求不符');
  } else {
    if (allowed && (ids.size !== allowed.size || [...allowed].some((id) => !ids.has(id)))) throw new Error('候选设备列表不完整，请重试');
    for (const target of targets) {
      if (!eligible.has(target.printer_id) || allowed && !allowed.has(target.printer_id)) throw new Error('候选设备已变化，请重新预览');
      if (strategy === 'model_and_media' && target.media_signature !== media_signature) throw new Error('候选设备耗材不符，请重新预览');
    }
    if (targets.length !== eligible.size) throw new Error('候选设备列表异常，请重试');
    if (targets.length ? !targets.some((target) => target.printer_id === scheduling.selected_printer_id) : scheduling.selected_printer_id !== null) throw new Error('选中设备不可用，请重新预览');
  }
  return clone(scheduling);
}
export function canSubmitNative(prepared) { return prepared?.preview?.dispatch_mode === 'fixed' || prepared?.preview?.dispatch_mode === 'pool' && prepared.preview.scheduling.targets.length > 0; }
export function poolPreviewHtml(prepared, { splitHtml = '' } = {}) {
  const { scheduling, dispatch_mode, auto_distribute } = prepared.preview, chosen = scheduling.candidates.find((item) => item.printer_id === scheduling.selected_printer_id);
  const title = dispatch_mode === 'fixed' ? '单机打印' : auto_distribute ? '自动分配打印' : chosen ? `预计分配：${chosen.name}` : '无可用设备';
  const ranked = [...scheduling.candidates].sort((a, b) => (a.rank ?? Infinity) - (b.rank ?? Infinity));
  const rows = ranked.map((item) => `<li><div><strong>${esc(item.name)}</strong>${candidateState(item.eligible, item.eligible ? (!auto_distribute && item.printer_id === scheduling.selected_printer_id ? '已选中' : '可用') : item.reasons[0] || '不可用')}</div>${dispatch_mode === 'pool' && item.eligible && item.queue_pages != null ? `<p>排队 ${item.queue_pages} 张</p>` : ''}</li>`).join('');
  const strategy = scheduling.strategy ?? prepared.preview.scheduling_strategy;
  const strategyPart = dispatch_mode === 'pool' && strategy ? schedulingStrategyLabel(strategy) : '';
  const summaryParts = [strategyPart, !chosen && scheduling.reason ? scheduling.reason : ''].filter(Boolean);
  const notes = dispatch_mode === 'pool' ? (scheduling.warnings || []) : [];
  return `<h3>${esc(title)}</h3>${summaryParts.length ? `<p>${esc(summaryParts.join(' · '))}</p>` : ''}${splitHtml}${rows ? `<ul class="print-pool-results">${rows}</ul>` : ''}${notes.map((message) => `<p class="hint">${esc(message)}</p>`).join('')}`;
}
export function queueMoveBody(job, rows, revision, direction) {
  if (!job || job.status !== 'queued' || !Number.isSafeInteger(revision) || !['up', 'down'].includes(direction)) throw new Error('仅排队中任务可调序，请刷新');
  const index = rows.findIndex((item) => item.id === job.id), priority = printPriority(job.priority ?? 50);
  if (index < 0) throw new Error('任务已不在队列，请刷新');
  const neighbor = rows[index + (direction === 'up' ? -1 : 1)];
  if (!neighbor || neighbor.status !== 'queued' || (neighbor.priority ?? 50) !== priority) throw new Error('仅同优先级内可上下移动');
  const following = rows[index + 2];
  return { priority, before_job_id: direction === 'up' ? neighbor.id : following && following.status === 'queued' && (following.priority ?? 50) === priority ? following.id : null, expected_revision: revision };
}
function printerWidthMm(printer) {
  if (Number.isFinite(printer?.supply?.width_mm)) return printer.supply.width_mm;
  if (Number.isFinite(printer?.tape_width_mm)) return printer.tape_width_mm;
  if (Number.isFinite(printer?.media_width_mm)) return printer.media_width_mm;
  return null;
}
function printerDpi(printer) {
  if (Number.isFinite(printer?.resolution_dpi)) return printer.resolution_dpi;
  const listed = modelOf(printer);
  if (Number.isFinite(listed?.resolution_dpi)) return listed.resolution_dpi;
  if (Number.isFinite(printer?.capabilities?.resolution_dpi)) return printer.capabilities.resolution_dpi;
  return null;
}
function printerColorInfo(printer) {
  if (!printer) return null;
  if (Object.hasOwn(printer, 'media_color')) {
    const color = printer.media_color;
    return color && typeof color.tape === 'string' && typeof color.text === 'string'
      ? { known: true, key: `${color.tape}/${color.text}` }
      : { known: false, key: null };
  }
  if (Object.hasOwn(printer, 'supply')) {
    const tape = printer.supply?.tape, text = printer.supply?.text;
    if (!tape || !text || ['other', 'special'].includes(tape.finish) || ['other', 'special'].includes(text.finish)) {
      return { known: false, key: null };
    }
    return { known: true, key: `${tape.name || tape.rgb}/${text.name || text.rgb}` };
  }
  return null;
}
export function poolPeerReason(primary, candidate, strategy = DEFAULT_SCHEDULING_STRATEGY, { allowRerender = true, now = null } = {}) {
  const mode = schedulingStrategy(strategy);
  if (!candidate?.enabled) return '已停用或删除';
  if (!supportsPrintPool(primary) || !supportsPrintPool(candidate)) return '不支持打印池';
  const runtimeReason = printerPoolAvailabilityReason(candidate, { now });
  if (runtimeReason) return runtimeReason;
  if (Object.hasOwn(primary || {}, 'media_signature') && !primary.media_signature) return '基准耗材未识别';
  if (mode === 'model_and_media') {
    if (candidate.adapter !== primary?.adapter || candidate.model !== primary?.model) return '型号不同';
    const baseWidth = printerWidthMm(primary), candWidth = printerWidthMm(candidate);
    if (baseWidth !== null && candWidth !== null && Math.abs(baseWidth - candWidth) >= 0.01) return '标签带宽不同';
    if (primary?.media_signature && candidate.media_signature && primary.media_signature !== candidate.media_signature) {
      return '耗材与基准不同';
    }
    const baseColor = printerColorInfo(primary), candColor = printerColorInfo(candidate);
    if (baseColor && !baseColor.known) return '基准颜色未知';
    if (candColor && !candColor.known) return '颜色未知';
    if (baseColor && candColor && baseColor.key !== candColor.key) return '颜色不同';
    return '';
  }
  const baseWidth = printerWidthMm(primary), candWidth = printerWidthMm(candidate);
  if (baseWidth !== null && candWidth !== null && Math.abs(baseWidth - candWidth) >= 0.01) return '标签带宽不同';
  const baseColor = printerColorInfo(primary), candColor = printerColorInfo(candidate);
  if (baseColor && !baseColor.known) return '基准颜色未知';
  if (candColor && !candColor.known) return '颜色未知';
  if (baseColor && candColor && baseColor.key !== candColor.key) return '颜色不同';
  if (!allowRerender) {
    const baseDpi = printerDpi(primary), candDpi = printerDpi(candidate);
    if (baseDpi !== null && candDpi !== null && baseDpi !== candDpi) return '分辨率不同';
    if (candidate.adapter !== primary?.adapter) return '设备参数不兼容';
  }
  return '';
}
export function mountPrintPool({ container, getPrinters, getTarget, getDefaultStrategy = () => DEFAULT_SCHEDULING_STRATEGY, canRerender = () => true, onChange = () => {}, prefix = 'pool' }) {
  let primaryId = null, extra = [], priority = 50, strategyOverride = null, locked = false, error = '', lastRenderKey = '';
  bindFoldState(container);
  const activeStrategy = () => strategyOverride ?? schedulingStrategy(getDefaultStrategy() || DEFAULT_SCHEDULING_STRATEGY);
  const peerOptions = () => ({ allowRerender: Boolean(canRerender()) });
  function render() {
    const primary = getTarget(); container.hidden = !supportsPrintPool(primary);
    if (container.hidden) {
      if (lastRenderKey !== '') { container.replaceChildren(); lastRenderKey = ''; }
      primaryId = primary?.id || null; extra = []; return;
    }
    if (primaryId !== primary.id) { primaryId = primary.id; extra = []; error = ''; }
    const strategy = activeStrategy(), opts = peerOptions();
    const printers = getPrinters();
    // A device that stopped matching leaves the selection, so what is shown is what gets submitted.
    if (!locked) {
      const byId = new Map(printers.map((p) => [p.id, p]));
      extra = extra.filter((id) => !poolPeerReason(primary, byId.get(id), strategy, opts));
    }
    const primaryReason = printerPoolAvailabilityReason(primary);
    const candidates = printers.filter((p) => p.id !== primary.id), known = new Set(printers.map((p) => p.id));
    for (const id of extra) if (!known.has(id)) candidates.push({ id, name: '已删除设备', enabled: false });
    const rows = candidates.map((p) => ({ p, checked: extra.includes(p.id), reason: poolPeerReason(primary, p, strategy, opts) }));
    const renderKey = JSON.stringify([primary.id, primary.name, primaryReason, strategy, locked, priority, error, extra, rows.map(({ p, checked, reason }) => [p.id, p.name, checked, reason])]);
    if (renderKey === lastRenderKey) return;
    lastRenderKey = renderKey;
    const choices = rows.map(({ p, checked, reason }) => {
      // A device with a reason cannot be chosen: its switch stays off and locked.
      return switchRow({
        labelHtml: `<span class="pool-candidate-name">${esc(p.name)}</span>${candidateState(!reason, reason || '可用')}`,
        checked,
        disabled: Boolean(locked || reason),
        className: `pool-candidate${reason ? ' is-unavailable' : ''}`,
        attrs: `data-pool-candidate="${esc(p.id)}"`,
      });
    }).join('');
    const strategyOptions = SCHEDULING_STRATEGIES.map((item) => `<option value="${item.value}" ${item.value === strategy ? 'selected' : ''}>${esc(item.label)}</option>`).join('');
    const primaryState = candidateState(!primaryReason, primaryReason ? `基准 · ${primaryReason}` : '基准');
    container.innerHTML = `<details class="fold" ${foldAttrs(`${prefix}:pool`)}><summary>打印池与优先级${extra.length ? ` · ${extra.length + 1} 台` : ''} ${info('多台设备按负载自动分配，支持拆分并行')}</summary>
      <label for="${prefix}-strategy">调度策略 ${info(SCHEDULING_STRATEGY_TIP)}<select id="${prefix}-strategy" data-pool-strategy ${locked ? 'disabled' : ''}>${strategyOptions}</select></label>
      ${switchRow({ labelHtml: `<span class="pool-candidate-name">${esc(primary.name)}</span>${primaryState}`, checked: true, disabled: true, className: `pool-candidate${primaryReason ? ' is-unavailable' : ''}` })}
      ${choices || '<p class="sub">无其他可选设备</p>'}
      <label for="${prefix}-priority"${tip('0–100，越大越优先')}>优先级<input id="${prefix}-priority" data-pool-priority type="number" min="0" max="100" step="1" value="${esc(priority)}" ${locked ? 'disabled' : ''}></label>
      <p class="form-message" data-pool-error role="alert"></p></details>`;
    if (error) setFormError(container.querySelector('[data-pool-error]'), error);
  }
  container.addEventListener('change', (event) => {
    if (locked) return;
    const checkbox = event.target.closest('[data-pool-candidate]');
    const opts = peerOptions();
    try {
      if (event.target.matches('[data-pool-strategy]')) {
        const next = schedulingStrategy(event.target.value);
        const fallback = schedulingStrategy(getDefaultStrategy() || DEFAULT_SCHEDULING_STRATEGY);
        strategyOverride = next === fallback ? null : next;
        const primary = getTarget(), byId = new Map(getPrinters().map((p) => [p.id, p]));
        extra = extra.filter((id) => !poolPeerReason(primary, byId.get(id), next, opts));
      }
      if (checkbox) { const id = checkbox.dataset.poolCandidate; if (checkbox.checked) { const reason = poolPeerReason(getTarget(), getPrinters().find((p) => p.id === id), activeStrategy(), opts); if (reason) throw new Error(reason); extra = extraCandidateIds(primaryId, [...extra, id]); } else extra = extra.filter((value) => value !== id); }
      if (event.target.matches('[data-pool-priority]')) { priority = event.target.value === '' ? null : Number(event.target.value); printPriority(priority); }
      error = '';
    } catch (cause) { error = cause.message; }
    onChange(); render();
  });
  return {
    refresh: render,
    value() { return { candidate_printer_ids: extraCandidateIds(getTarget()?.id, extra), priority: printPriority(priority), scheduling_strategy: activeStrategy() }; },
    rawValue: () => ({ candidate_printer_ids: [...extra], priority, scheduling_strategy: strategyOverride }),
    restore(value = {}) { lastRenderKey = ''; primaryId = getTarget()?.id || null; extra = extraCandidateIds(primaryId, value.candidate_printer_ids || []); priority = value.priority ?? 50; strategyOverride = value.scheduling_strategy ? schedulingStrategy(value.scheduling_strategy) : null; try { printPriority(priority); error = ''; } catch (cause) { error = cause.message; } render(); },
    setLocked(value) { const next = !!value; if (locked !== next) { locked = next; render(); } },
  };
}
