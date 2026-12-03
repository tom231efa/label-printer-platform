// Jobs page (with queue ordering) and the activity record.
import { AUTO_QUERY_AGE, STATUS_TEXT, count, emptyState, formatDate, printerFields, queueHold, statusBadge } from './app-common.js';
import { AUDIT_CATEGORIES, auditActionLabel, auditSubjectLabel, jobInlineSummary } from './audit-format.js';
import { renderNoticeDetailHtml, resolveNoticeDetail } from './notice-details.js';
import { command, confirmBox, esc, icon, info, noticeSource, setFormError, showMenu, tip } from './ui.js';
import { nativeJobDescription } from './quick-print.js';
import {
  DEFAULT_SCHEDULING_STRATEGY,
  SCHEDULING_STRATEGIES,
  SCHEDULING_STRATEGY_TIP,
  printPriority,
  queueMoveBody,
  schedulingStrategy,
  schedulingStrategyLabel,
} from './print-pool.js';
import { editorRouteForRecovery } from './editor-routing.js';
import {
  batchBadgeHtml,
  canOpenJobInEditor,
  canOpenRecovery,
  jobSourceRef,
  openBatchDialog,
  openRecoveryDialog,
  recoveryTagsHtml,
  waitingBatchesHtml,
} from './job-recovery.js';

const $ = (id) => document.getElementById(id);
const PAGE_SIZE = 20;
// `statuses` is sent as the comma-separated status group the jobs API accepts.
const PIVOTS = [
  { key: '', label: '全部' },
  { key: 'queued', label: '排队中', statuses: 'queued', tip: '等待发送' },
  { key: 'active', label: '进行中', statuses: 'sending,submitted,cancel_requested' },
  { key: 'attention', label: '待处理', statuses: 'needs_review,submitted_unconfirmed,failed', tip: '待核对、待确认或失败' },
  { key: 'completed', label: '已完成', statuses: 'completed' },
  { key: 'canceled', label: '已取消', statuses: 'canceled' },
];

const EXPANDABLE_JOB_STATUSES = new Set(['failed', 'needs_review', 'submitted_unconfirmed']);

/** Renders the status badge and optional expandable failure/warning reason for a job row. */
export function renderJobStatusCellHtml(job, { printer = null, expanded = false } = {}) {
  if (job.status !== 'queued' || !job.hold) {
    const badge = statusBadge(job.status, true, job.detail || '');
    const summary = jobInlineSummary(job);
    if (!summary) return badge;
    if (EXPANDABLE_JOB_STATUSES.has(job.status)) {
      const detail = resolveNoticeDetail(summary.full, {
        deviceName: printer?.name || '',
        deviceState: printer?.capabilities?.device_state?.label || '',
        occurredAt: job.updated_at || job.created_at,
      });
      if (detail) {
        const tone = job.status === 'submitted_unconfirmed' ? 'warn' : 'error';
        const isOpen = Boolean(expanded);
        return `${badge}<div class="job-reason-wrap"><button type="button" class="job-reason-toggle is-${tone}" data-job-reason-toggle="${esc(job.id)}" aria-expanded="${isOpen ? 'true' : 'false'}"><span>${esc(summary.text)}</span><span class="notice-chevron" aria-hidden="true">${icon('chevronDown')}</span></button><div class="notice-detail job-reason-detail" ${isOpen ? '' : 'hidden'}>${renderNoticeDetailHtml(detail)}</div></div>`;
      }
    }
    const tipAttr = summary.truncated || summary.full !== summary.text ? tip(summary.full) : '';
    return `${badge}<span class="sub job-reason"${tipAttr}>${esc(summary.text)}</span>`;
  }
  const hold = queueHold(job.hold);
  return `<span class="status ${hold.tone}"${tip([hold.tipText, job.detail].filter(Boolean).join('\n'))}>${esc(hold.text)}</span>`;
}

export function mountJobs({ api, apiIfChanged, state, toast, printerById, refresh, syncPrinters, pageError, onSettingsChanged, onOpenInEditor }) {
  const view = { pivot: '', jobs: [], batches: {}, waitingBatches: [], offset: 0, queueRevision: null, queueWindow: [], auditOffset: 0, auditCategory: '' };
  const poll = apiIfChanged || (async (path) => ({ unchanged: false, data: await api(path), etag: '' }));
  const asked = new Set();
  const expandedJobReasons = new Set();
  let loadEpoch = 0;
  let auditEpoch = 0;
  let searchTimer = 0;
  let jobsCache = { path: '', etag: '', total: 0, printerNamesKey: '' };
  let auditCache = { path: '', etag: '' };
  const printerNamesKey = () => (state.printers || []).map((p) => `${p.id}\0${p.name}`).join('\n');
  function resetCache() {
    loadEpoch++;
    auditEpoch++;
    jobsCache = { path: '', etag: '', total: 0, printerNamesKey: '' };
    auditCache = { path: '', etag: '' };
  }

  function renderPivot() {
    $('job-pivot').innerHTML = PIVOTS.map((item) => `<button type="button" role="tab" aria-selected="${item.key === view.pivot}" data-pivot-key="${item.key}"${tip(item.tip)}>${item.label}</button>`).join('');
  }
  function showPivot(key) {
    view.pivot = PIVOTS.some((item) => item.key === key) ? key : '';
    view.offset = 0; asked.clear();
    renderPivot();
  }
  function detailCell(job) {
    const native = nativeJobDescription(job);
    if (!native) {
      const fmt = { 'application/pdf': 'PDF', 'image/png': 'PNG', 'image/jpeg': 'JPEG', 'application/octet-stream': '打印文件' }[job.document_format] || '打印文件';
      return `<span class="sub">${esc(fmt)} · ${count(Math.ceil(job.payload_bytes / 1024))} KB</span>`;
    }
    const assignment = job.native.assignment, lines = [native.summary];
    if (assignment?.dispatch_mode === 'pool') {
      const strategy = assignment.scheduling_strategy ? `（${schedulingStrategyLabel(assignment.scheduling_strategy)}）` : '';
      lines.push(`打印池分配${strategy}：${assignment.reason}`);
    }
    return `<span class="sub"${tip(lines.join('\n'))}>${esc(native.quantity)}</span>`;
  }
  function queueButtons(job) {
    if (view.queueRevision === null) return '';
    const queuedCount = view.queueWindow.filter((item) => item.status === 'queued').length;
    const row = view.queueWindow.findIndex((item) => item.id === job.id), id = esc(job.id);
    const same = (other) => other?.status === 'queued' && (other.priority ?? 50) === (job.priority ?? 50);
    const moveBtns = queuedCount >= 2
      ? command({ icon: 'up', tipText: '上移', attrs: `data-job-command="up" data-id="${id}" ${row >= 0 && same(view.queueWindow[row - 1]) ? '' : 'disabled'}` })
        + command({ icon: 'down', tipText: '下移', attrs: `data-job-command="down" data-id="${id}" ${row >= 0 && same(view.queueWindow[row + 1]) ? '' : 'disabled'}` })
      : '';
    return `${moveBtns}${command({ icon: 'more', tipText: '更多', attrs: `data-job-command="queue-menu" data-id="${id}"` })}`;
  }
  function priorityBadgeHtml(job) {
    const prio = job.priority ?? 50;
    if (prio === 50) return '';
    if (job.status === 'queued' && view.queueRevision !== null) {
      return `<button type="button" class="recovery-tag" data-job-command="priority" data-id="${esc(job.id)}"${tip('调整优先级')}>优先 ${count(prio)}</button>`;
    }
    return `<span class="recovery-tag">优先 ${count(prio)}</span>`;
  }
  /** The one-click fix for whatever keeps a queued job from being sent. */
  function holdButton(job) {
    const action = job.hold && queueHold(job.hold).action, id = esc(job.id);
    if (action === 'enable') return command({ icon: 'check', text: '启用', tipText: '启用并同步', attrs: `data-job-command="hold-enable" data-id="${id}"`, className: 'primary' });
    if (action === 'resolve') return command({ icon: 'check', text: '核对', tipText: '核对并处理', attrs: `data-job-command="hold-resolve" data-id="${id}"`, className: 'primary' });
    return '';
  }
  function statusCell(job) {
    return renderJobStatusCellHtml(job, {
      printer: printerById(job.printer_id),
      expanded: expandedJobReasons.has(job.id),
    });
  }
  function editJobButton(job, { compact = false } = {}) {
    if (!canOpenJobInEditor(job)) return '';
    return command({
      icon: 'label',
      text: compact ? '' : '编辑',
      tipText: '回到编辑',
      attrs: `data-job-command="edit" data-id="${esc(job.id)}"`,
    });
  }
  function actionCell(job) {
    const id = esc(job.id);
    if (canOpenRecovery(job)) {
      const resumeBtn = canOpenJobInEditor(job)
        ? command({ icon: 'redo', text: '续打', tipText: '编辑页续打', attrs: `data-job-command="resume-editor" data-id="${id}"` })
        : '';
      return `${command({ icon: 'check', text: '处理', tipText: '处理异常任务', attrs: `data-job-command="recover" data-id="${id}"`, className: 'primary' })}${resumeBtn}${editJobButton(job, { compact: true })}`;
    }
    if (job.status === 'queued') return `${holdButton(job)}${queueButtons(job)}${editJobButton(job, { compact: true })}${command({ icon: 'close', text: '取消', attrs: `data-job-command="cancel" data-id="${id}"` })}`;
    if (job.status === 'submitted') return `${editJobButton(job, { compact: true })}${command({ icon: 'close', text: '取消', tipText: '取消任务', attrs: `data-job-command="cancel" data-id="${id}"` })}`;
    return editJobButton(job);
  }
  function renderJobs(total) {
    const query = (state.search || '').trim();
    $('job-total').textContent = `${count(total)} 个${query ? '匹配' : ''}`;
    const waitingHtml = waitingBatchesHtml(view.waitingBatches);
    if (!view.jobs.length && !waitingHtml) { $('job-list').innerHTML = emptyState(query ? '无匹配任务' : '', query ? '' : command({ icon: 'add', text: '新建标签', attrs: 'data-action="new-label"', className: 'primary' })); $('job-pager').innerHTML = ''; return; }
    const jobsHtml = view.jobs.length ? `<table class="grid"><thead><tr><th>任务</th><th>状态</th><th class="num">份数</th><th>时间</th><th>内容</th><th class="actions-cell"></th></tr></thead><tbody>${view.jobs.map((j) => `<tr>
      <td class="identity"><strong>${esc(j.name)}</strong><span class="sub">${esc(printerById(j.printer_id)?.name || '已删除设备')}</span><div class="job-badges">${batchBadgeHtml(j, view.batches)}${priorityBadgeHtml(j)}${recoveryTagsHtml(j)}</div></td>
      <td data-label="状态">${statusCell(j)}</td>
      <td class="num" data-label="份数">${count(j.copies)}</td>
      <td data-label="时间">${esc(formatDate(j.created_at))}</td>
      <td data-label="内容">${detailCell(j)}</td>
      <td class="actions-cell"><div class="row-actions">${actionCell(j)}</div></td></tr>`).join('')}</tbody></table>` : '';
    $('job-list').innerHTML = `${waitingHtml}${jobsHtml}`;
    $('job-pager').innerHTML = pager(total, view.offset, 'jobs');
  }
  function pager(total, offset, type) {
    if (total <= PAGE_SIZE) return '';
    const end = Math.min(total, offset + PAGE_SIZE);
    return `<span>${count(offset + 1)}–${count(end)} / ${count(total)}</span>${command({ icon: 'chevronLeft', tipText: '上一页', attrs: `data-page="${type}-prev" ${offset <= 0 ? 'disabled' : ''}` })}${command({ icon: 'chevronRight', tipText: '下一页', attrs: `data-page="${type}-next" ${end >= total ? 'disabled' : ''}` })}`;
  }
  async function loadJobs() {
    const epoch = ++loadEpoch, pivot = view.pivot, offset = view.offset, query = (state.search || '').trim();
    const queued = pivot === 'queued' && !query;
    const group = PIVOTS.find((item) => item.key === pivot)?.statuses;
    // One row before and two after the page are needed for swaps across a page edge.
    const windowOffset = Math.max(0, offset - 1);
    const path = queued
      ? `/api/queue?limit=${PAGE_SIZE + 3}&offset=${windowOffset}`
      : `/api/jobs?limit=${PAGE_SIZE}&offset=${offset}${group ? `&status=${encodeURIComponent(group)}` : ''}${query ? `&q=${encodeURIComponent(query)}` : ''}`;
    const result = await poll(path, jobsCache.path === path ? jobsCache.etag : '');
    if (epoch !== loadEpoch || pivot !== view.pivot || offset !== view.offset || query !== (state.search || '').trim()) return;
    const namesKey = printerNamesKey();
    if (result.unchanged) {
      if (namesKey !== jobsCache.printerNamesKey) {
        jobsCache.printerNamesKey = namesKey;
        renderJobs(jobsCache.total);
      }
      return;
    }
    const data = result.data;
    if (queued) {
      if (data.ordering !== 'priority_desc_queue_order_asc' || !Number.isSafeInteger(data.revision)) throw new Error('队列异常，请刷新');
      view.queueRevision = data.revision; view.queueWindow = data.items;
      data.items = data.items.slice(offset - windowOffset, offset - windowOffset + PAGE_SIZE);
    } else { view.queueRevision = null; view.queueWindow = []; }
    if (offset && !data.items.length) { view.offset = Math.max(0, Math.floor((data.total - 1) / PAGE_SIZE) * PAGE_SIZE); return loadJobs(); }
    view.jobs = data.items;
    view.batches = data.batches || {};
    view.waitingBatches = data.waiting_batches || [];
    jobsCache = { path, etag: result.etag, total: data.total, printerNamesKey: namesKey };
    renderJobs(data.total);
    // Printers that keep jobs waiting are asked once per visit; the sync button in the header asks again.
    const waiting = [...new Set(data.items.filter((job) => job.hold && queueHold(job.hold).query && !asked.has(job.printer_id)).map((job) => job.printer_id))];
    if (waiting.length) { waiting.forEach((id) => asked.add(id)); syncPrinters(waiting, { quiet: true, staleAfter: AUTO_QUERY_AGE }).catch(() => {}); }
  }
  function searchChanged() {
    view.offset = 0;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => { loadJobs().catch((error) => pageError(error.message)); }, 150);
  }
  async function loadAudit() {
    const epoch = ++auditEpoch, offset = view.auditOffset, category = view.auditCategory;
    const path = `/api/audit?limit=${PAGE_SIZE}&offset=${offset}${category ? `&category=${encodeURIComponent(category)}` : ''}`;
    const result = await poll(path, auditCache.path === path ? auditCache.etag : '');
    if (epoch !== auditEpoch || offset !== view.auditOffset || category !== view.auditCategory) return;
    if (result.unchanged) return;
    const data = result.data;
    auditCache = { path, etag: result.etag };
    if ($('audit-total')) $('audit-total').textContent = `${count(data.total)} 条`;
    $('audit-list').innerHTML = data.items.length ? `<table class="grid"><thead><tr><th class="num">#</th><th>操作</th><th>对象</th><th>内容</th><th>时间</th></tr></thead><tbody>${data.items.map((r) => `<tr><td class="num" data-label="#">${count(r.seq)}</td><td class="identity">${esc(auditActionLabel(r.action))}</td><td data-label="对象">${esc(auditSubjectLabel(r, printerById))}</td><td data-label="内容">${esc(r.detail)}</td><td data-label="时间">${esc(formatDate(r.at))}</td></tr>`).join('')}</tbody></table>` : emptyState('');
    $('audit-pager').innerHTML = pager(data.total, offset, 'audit');
  }

  async function changeQueue(job, body) {
    try { await api(`/api/jobs/${encodeURIComponent(job.id)}/queue`, 'PUT', body); }
    catch (error) {
      if (error.http === 409) { await loadJobs(); error.message = '队列已变化，请重试'; }
      throw error;
    }
  }
  function ask({ title, body, buttons }) {
    return new Promise((resolve) => {
      const dialog = document.createElement('dialog');
      dialog.className = 'ask-dialog';
      dialog.innerHTML = `<form method="dialog"><h2>${esc(title)}</h2>${body}<div class="form-actions">${buttons}</div></form>`;
      document.body.append(dialog);
      dialog.addEventListener('click', (event) => { if (event.target.closest('[data-ask-cancel]')) dialog.close(''); });
      dialog.addEventListener('close', () => { const value = dialog.returnValue, input = dialog.querySelector('input')?.value ?? ''; dialog.remove(); resolve({ value, input }); });
      dialog.showModal();
    });
  }
  function navigateToHash(hash) {
    if (!hash || typeof location === 'undefined') return;
    if (location.hash === hash && typeof window !== 'undefined' && typeof HashChangeEvent !== 'undefined') {
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      return;
    }
    location.hash = hash;
  }
  function openJobInUnifiedEditor(job, { recovery = false } = {}) {
    const printer = job?.printer_id ? printerById(job.printer_id) : null;
    const route = editorRouteForRecovery(job, printer, { recovery });
    if (onOpenInEditor) {
      const ref = jobSourceRef(job);
      onOpenInEditor({
        route,
        recovery,
        jobId: job.id,
        printerId: job.printer_id,
        sourceKind: ref?.source_kind || null,
        editorKind: ref?.editor_kind || null,
        draftId: ref?.draft_id || null,
        templateId: ref?.template_id || null,
      });
      return;
    }
    navigateToHash(route.hash);
  }
  async function handleRecovery(job) {
    await openRecoveryDialog({
      api,
      job,
      onDone: refresh,
      onOpenInEditor: (request) => {
        const printer = request?.printerId ? printerById(request.printerId) : printerById(job?.printer_id);
        const route = editorRouteForRecovery(request, printer);
        if (onOpenInEditor) onOpenInEditor({ ...request, route, recovery: true });
        else navigateToHash(route.hash);
      },
      toast,
    });
  }
  async function setPriority(job) {
    const revision = view.queueRevision;
    const answer = await ask({
      title: '优先级',
      body: `<label for="queue-priority">范围 0–100，数值越大越优先</label><input id="queue-priority" type="number" step="1" min="0" max="100" value="${printPriority(job.priority ?? 50)}" required>`,
      buttons: '<button type="button" value="" data-ask-cancel>取消</button><button type="submit" value="save" class="primary">保存</button>',
    });
    if (!answer.value) return;
    const priority = printPriority(Number(answer.input));
    if (priority === (job.priority ?? 50)) return;
    await changeQueue(job, { priority, expected_revision: revision, before_job_id: null });
    toast(`优先级已设为 ${priority}`, { tone: 'success', source: noticeSource('job-priority', job.id) });
    await loadJobs();
  }
  async function cancelJob(job) {
    const queued = job.status === 'queued';
    if (!await confirmBox({ title: `取消任务“${job.name}”？`, message: queued ? '' : '已打印部分无法撤回', confirm: '取消任务', cancel: '返回', danger: true })) return;
    const result = await api(`/api/jobs/${encodeURIComponent(job.id)}/cancel`, 'POST');
    toast(`任务：${STATUS_TEXT[result.status] || result.status}`, { tone: 'success', source: noticeSource('job-cancel', job.id) });
    await refresh();
  }

  $('job-pivot').addEventListener('click', (event) => {
    const tab = event.target.closest('[data-pivot-key]');
    if (!tab) return;
    showPivot(tab.dataset.pivotKey);
    loadJobs().catch((error) => pageError(error.message));
  });
  document.addEventListener('click', async (event) => {
    const reasonToggle = event.target.closest('[data-job-reason-toggle]');
    if (reasonToggle) {
      const jobId = reasonToggle.dataset.jobReasonToggle;
      const open = !expandedJobReasons.has(jobId);
      if (open) expandedJobReasons.add(jobId);
      else expandedJobReasons.delete(jobId);
      reasonToggle.setAttribute('aria-expanded', String(open));
      const detailEl = reasonToggle.parentElement?.querySelector('.job-reason-detail');
      if (detailEl) detailEl.hidden = !open;
      return;
    }
    const page = event.target.closest('[data-page]');
    const batchBtn = event.target.closest('[data-batch-open]');
    const cancelBatchBtn = event.target.closest('[data-batch-cancel-inline]');
    const button = event.target.closest('[data-job-command]');
    try {
      if (batchBtn) {
        await openBatchDialog({ api, batchId: batchBtn.dataset.batchOpen, onHandleJob: handleRecovery, onChanged: refresh, toast, pageError });
        return;
      }
      if (cancelBatchBtn && !cancelBatchBtn.disabled) {
        cancelBatchBtn.disabled = true;
        const batchId = cancelBatchBtn.dataset.batchCancelInline;
        await api(`/api/batches/${encodeURIComponent(batchId)}/cancel`, 'POST');
        toast('已取消剩余任务', { tone: 'success', source: noticeSource('batch-cancel', batchId) });
        await refresh();
        return;
      }
      if (page && !page.disabled) {
        const [type, direction] = page.dataset.page.split('-'), step = direction === 'next' ? PAGE_SIZE : -PAGE_SIZE;
        if (type === 'jobs') { view.offset = Math.max(0, view.offset + step); await loadJobs(); }
        else { view.auditOffset = Math.max(0, view.auditOffset + step); await loadAudit(); }
      }
      if (!button || button.disabled) return;
      const job = view.jobs.find((item) => item.id === button.dataset.id), action = button.dataset.jobCommand;
      if (!job) return;
      if (action === 'edit') openJobInUnifiedEditor(job);
      if (action === 'resume-editor') openJobInUnifiedEditor(job, { recovery: true });
      if (action === 'recover') await handleRecovery(job);
      if (action === 'hold-resolve') await handleRecovery(job.hold.job);
      if (action === 'hold-enable') {
        const printer = printerById(job.printer_id); if (!printer) throw new Error('设备已删除');
        await api(`/api/printers/${encodeURIComponent(printer.id)}`, 'PUT', { ...printerFields(printer), enabled: true });
        await refresh(); await syncPrinters([printer.id]); await loadJobs();
      }
      if (action === 'cancel') await cancelJob(job);
      if (action === 'priority' && view.queueRevision !== null) await setPriority(job);
      if (action === 'queue-menu' && view.queueRevision !== null) {
        showMenu(button, [
          { label: `设置优先级（当前 ${count(job.priority ?? 50)}）`, icon: 'tune', run: () => setPriority(job).catch((error) => pageError(error)) },
        ]);
      }
      if (['up', 'down'].includes(action) && view.queueRevision !== null) {
        button.disabled = true;
        await changeQueue(job, queueMoveBody(job, view.queueWindow, view.queueRevision, action));
        await loadJobs();
      }
    } catch (error) { pageError(error); }
  });
  const settingsDialog = document.createElement('dialog');
  settingsDialog.id = 'scheduling-settings-dialog';
  settingsDialog.className = 'form-dialog';
  settingsDialog.setAttribute('aria-labelledby', 'scheduling-settings-title');
  const strategyOptions = SCHEDULING_STRATEGIES.map((item) => `<option value="${item.value}">${esc(item.label)}</option>`).join('');
  settingsDialog.innerHTML = `<form>
    <div class="dialog-head">
      <h2 id="scheduling-settings-title">调度策略 ${info(SCHEDULING_STRATEGY_TIP)}</h2>
      ${command({ icon: 'close', tipText: '关闭', attrs: 'data-sched-close' })}
    </div>
    <label for="global-scheduling-strategy">打印池默认策略</label>
    <select id="global-scheduling-strategy">${strategyOptions}</select>
    <p class="sub">编辑与快速打印默认采用此策略</p>
    <p class="form-message" data-sched-error role="alert"></p>
    <div class="form-actions">
      <button type="button" data-sched-close>取消</button>
      <button type="submit" class="primary" data-sched-save>保存</button>
    </div>
  </form>`;
  document.body.append(settingsDialog);

  let settingsBusy = false, settingsEpoch = 0;
  function setSettingsBusy(next) {
    settingsBusy = next;
    settingsDialog.querySelector('#global-scheduling-strategy').disabled = next;
    settingsDialog.querySelector('[data-sched-save]').disabled = next;
  }
  async function openSettingsDialog() {
    const version = ++settingsEpoch;
    const select = settingsDialog.querySelector('#global-scheduling-strategy');
    const errEl = settingsDialog.querySelector('[data-sched-error]');
    select.value = state.settings?.scheduling_strategy || DEFAULT_SCHEDULING_STRATEGY;
    setFormError(errEl, '');
    setSettingsBusy(true);
    if (!settingsDialog.open) settingsDialog.showModal();
    try {
      const current = await api('/api/settings');
      if (version !== settingsEpoch) return;
      if (current?.scheduling_strategy) {
        select.value = schedulingStrategy(current.scheduling_strategy);
        state.settings = current;
      }
    } catch (error) {
      if (version === settingsEpoch) setFormError(errEl, error);
    } finally {
      if (version === settingsEpoch) setSettingsBusy(false);
    }
  }
  settingsDialog.addEventListener('click', (event) => {
    if (event.target.closest('[data-sched-close]')) settingsDialog.close();
  });
  settingsDialog.querySelector('form').addEventListener('submit', async (event) => {
    event.preventDefault();
    if (settingsBusy) return;
    const errEl = settingsDialog.querySelector('[data-sched-error]');
    const select = settingsDialog.querySelector('#global-scheduling-strategy');
    setFormError(errEl, '');
    setSettingsBusy(true);
    try {
      const next = schedulingStrategy(select.value);
      const saved = await api('/api/settings', 'PUT', { scheduling_strategy: next });
      state.settings = saved;
      onSettingsChanged?.(saved);
      settingsDialog.close();
      toast('默认调度策略已更新', { tone: 'success', source: noticeSource('settings', 'scheduling') });
    } catch (error) {
      setFormError(errEl, error);
    } finally {
      setSettingsBusy(false);
    }
  });

  if ($('audit-actions')) {
    $('audit-actions').innerHTML = `<select id="audit-category" class="audit-filter-select" aria-label="操作类型">${AUDIT_CATEGORIES.map(([value, label]) => `<option value="${esc(value)}">${esc(label)}</option>`).join('')}</select>`;
    $('audit-category')?.addEventListener('change', (event) => {
      view.auditCategory = event.target.value || '';
      view.auditOffset = 0;
      loadAudit().catch((error) => pageError(error.message));
    });
  }
  $('job-actions').innerHTML = `${command({ icon: 'tune', text: '调度策略', tipText: '默认调度策略', attrs: 'data-job-settings' })}${command({ icon: 'add', text: '新建标签', attrs: 'data-action="new-label"', className: 'primary' })}`;
  $('job-actions').addEventListener('click', (event) => {
    if (event.target.closest('[data-job-settings]')) openSettingsDialog().catch((error) => pageError(error.message));
  });
  renderPivot();
  return { loadJobs, loadAudit, showPivot, searchChanged, resetCache };
}
