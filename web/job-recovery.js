// Batch detail modal and manual recovery dialog (retry / switch printer / abandon).
import { count, statusBadge } from './app-common.js';
import { clone, esc, uuid } from './editor-model.js';
import { editorRouteForRecovery } from './editor-routing.js';
import {
  AUTO_ASSIGN_TARGET,
  batchBadgeHtml,
  batchDialogContentHtml,
  buildEditorResumeRequest,
  canCancelBatch,
  canOpenJobInEditor,
  canOpenRecovery,
  dedupeRecoveryReasons,
  formatCutChangeSummary,
  formatOriginalPrinterNote,
  isJobHandled,
  jobRecovery,
  jobSourceRef,
  recoveryTagsHtml,
  reuseModeLabel,
  validateResumeStartPage,
  waitingBatchesHtml,
} from './job-recovery-helpers.js';
import { schedulingStrategyLabel } from './print-pool.js';
import { command, confirmBox, noticeSource, setFormError, tip } from './ui.js';

export {
  AUTO_ASSIGN_TARGET,
  batchBadgeHtml,
  batchDialogContentHtml,
  buildEditorResumeRequest,
  canCancelBatch,
  canOpenJobInEditor,
  canOpenRecovery,
  dedupeRecoveryReasons,
  formatCutChangeSummary,
  formatOriginalPrinterNote,
  isJobHandled,
  jobRecovery,
  jobSourceRef,
  recoveryTagsHtml,
  reuseModeLabel,
  validateResumeStartPage,
  waitingBatchesHtml,
};

function openHashInBrowser(hash) {
  if (!hash || typeof location === 'undefined') return false;
  if (location.hash === hash) {
    if (typeof window !== 'undefined' && typeof HashChangeEvent !== 'undefined') {
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    }
    return true;
  }
  location.hash = hash;
  return true;
}

/** Opens the split/dynamic-batch detail dialog listing segments, waiting remainder, and stop action. */
export async function openBatchDialog({ api, batchId, onHandleJob, onChanged, toast, pageError }) {
  const dialog = document.createElement('dialog');
  dialog.className = 'wide';
  dialog.innerHTML = `<div class="dialog-head"><h2>批次进度</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-batch-close' })}</div><div data-batch-body><p class="sub">加载中…</p></div><p class="form-message" data-batch-error role="alert"></p><div class="form-actions" data-batch-actions></div>`;
  document.body.append(dialog);
  let busy = false;
  let jobsById = new Map();
  let currentBatch = null;
  const setErr = (msg) => { setFormError(dialog.querySelector('[data-batch-error]'), msg || ''); };
  const renderBatch = (data) => {
    currentBatch = data.batch;
    jobsById = new Map((data.jobs || []).map((j) => [j.id, j]));
    dialog.querySelector('[data-batch-body]').innerHTML = batchDialogContentHtml(currentBatch, jobsById);
    const cancelBtn = canCancelBatch(currentBatch)
      ? `<button type="button" data-batch-cancel ${busy ? 'disabled' : ''}>取消剩余</button>`
      : '';
    dialog.querySelector('[data-batch-actions]').innerHTML = cancelBtn;
  };
  dialog.addEventListener('close', () => dialog.remove());
  dialog.addEventListener('cancel', (event) => { if (busy) event.preventDefault(); });
  dialog.addEventListener('click', async (event) => {
    if (!busy && event.target.closest('[data-batch-close]')) { dialog.close(); return; }
    const handleBtn = event.target.closest('[data-batch-handle]');
    if (handleBtn && !busy) {
      const targetJob = jobsById.get(handleBtn.dataset.batchHandle);
      dialog.close();
      if (targetJob) onHandleJob?.(targetJob);
      return;
    }
    const cancelBtn = event.target.closest('[data-batch-cancel]');
    if (cancelBtn && !busy && currentBatch) {
      busy = true; setErr(''); renderBatch({ batch: currentBatch, jobs: [...jobsById.values()] });
      try {
        const updated = await api(`/api/batches/${encodeURIComponent(batchId)}/cancel`, 'POST');
        busy = false;
        renderBatch(updated);
        toast?.('已取消剩余任务');
        await onChanged?.();
      } catch (error) {
        busy = false;
        renderBatch({ batch: currentBatch, jobs: [...jobsById.values()] });
        setErr(error.message);
      }
    }
  });
  dialog.showModal();
  try {
    const data = await api(`/api/batches/${encodeURIComponent(batchId)}`);
    renderBatch(data);
  } catch (error) {
    dialog.close();
    pageError?.(error.message);
  }
}

/** Opens the manual recovery dialog (retry / switch printer / abandon / mark printed). */
export async function openRecoveryDialog({ api, job, onDone, onOpenInEditor, toast }) {
  const dialog = document.createElement('dialog');
  dialog.className = 'wide';
  dialog.innerHTML = `<div class="dialog-head"><h2>断切续打</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-rec-close' })}</div><div data-rec-body><p class="sub">正在检查可用设备…</p></div><p class="form-message" data-rec-error role="alert"></p><div class="form-actions" data-rec-actions></div>`;
  document.body.append(dialog);
  let busy = false;
  let opts = null;
  let selectedTargetId = '';
  let startPageValue = '';
  let noteValue = '';
  let pendingSubmission = null;
  let refreshSeq = 0;
  let refreshTimer = null;
  let lastQueriedStartPage = null;

  const cancelPendingRefresh = () => {
    if (refreshTimer) {
      clearTimeout(refreshTimer);
      refreshTimer = null;
    }
    refreshSeq += 1;
  };

  const setErr = (msg) => { setFormError(dialog.querySelector('[data-rec-error]'), msg || ''); };
  const clearPendingSubmission = () => {
    if (!pendingSubmission) return;
    pendingSubmission = null;
    for (const btn of dialog.querySelectorAll('[data-rec-pending]')) btn.removeAttribute('data-rec-pending');
  };
  const syncFormState = () => {
    const startEl = dialog.querySelector('#rec-start-page');
    if (startEl) startPageValue = String(startEl.value ?? '');
    const noteEl = dialog.querySelector('#rec-note');
    if (noteEl) noteValue = String(noteEl.value ?? '');
  };
  const submissionFor = (action, signature, path, buildBody) => {
    if (pendingSubmission && pendingSubmission.action === action && pendingSubmission.signature === signature) {
      return pendingSubmission;
    }
    pendingSubmission = { action, signature, path, body: clone(buildBody(uuid())) };
    return pendingSubmission;
  };
  dialog.addEventListener('close', () => {
    cancelPendingRefresh();
    dialog.remove();
  });
  dialog.addEventListener('cancel', (event) => { if (busy) event.preventDefault(); });
  dialog.addEventListener('click', (event) => {
    if (!busy && event.target.closest('[data-rec-close]')) dialog.close();
  });
  dialog.showModal();

  const isAllConfirmed = () => Boolean(
    opts?.confirmed_known
    && Number.isSafeInteger(opts.total_pages) && opts.total_pages >= 1
    && Number.isSafeInteger(opts.confirmed_pages) && opts.confirmed_pages >= opts.total_pages,
  );

  function rawStartPage() {
    const el = dialog.querySelector('#rec-start-page');
    return String(el ? el.value : startPageValue).trim();
  }

  function currentResume() {
    const raw = rawStartPage();
    if (!raw) throw new Error('请填写起始张');
    return validateResumeStartPage(Number(raw), opts.total_pages);
  }

  function syncResumeControls() {
    if (!opts) return;
    const hint = dialog.querySelector('[data-rec-range-hint]');
    const allConfirmed = isAllConfirmed();
    const raw = rawStartPage();
    let validResume = null;
    if (allConfirmed && !raw) {
      if (hint) {
        hint.textContent = '已全确认，补打填起始';
        hint.classList.remove('warn');
      }
    } else {
      try {
        validResume = currentResume();
        if (hint) {
          const verb = allConfirmed ? '将补打' : '将续打';
          hint.textContent = `${verb}第 ${validResume.startPage}–${opts.total_pages} 张（共 ${validResume.remainingPages} 张）`;
          hint.classList.remove('warn');
        }
      } catch (error) {
        if (hint) {
          hint.textContent = error.message;
          hint.classList.add('warn');
        }
      }
    }
    const canAct = Boolean(opts.can_recover && !opts.already_handled && !isJobHandled(opts.job, opts));
    const needExplicitStart = allConfirmed && !validResume;
    const retryBtn = dialog.querySelector('[data-rec-action="retry"]');
    if (retryBtn) retryBtn.disabled = busy || !canAct || !opts.original_printer.can_retry || needExplicitStart;
    const switchBtn = dialog.querySelector('[data-rec-action="switch_printer"]');
    if (switchBtn) switchBtn.disabled = busy || !canAct || !selectedTargetId || needExplicitStart;
    const editorBtn = dialog.querySelector('[data-rec-open-editor]');
    if (editorBtn) editorBtn.disabled = busy || !canAct || needExplicitStart;
  }

  function normalizeSelectedTarget() {
    const allCandidates = opts.candidates || [];
    const eligibleCands = allCandidates.filter((c) => c.eligible);
    const hasEligible = eligibleCands.length > 0;
    const validSelection = hasEligible && (
      selectedTargetId === AUTO_ASSIGN_TARGET
      || eligibleCands.some((c) => c.printer_id === selectedTargetId)
    );
    if (!validSelection) {
      selectedTargetId = hasEligible ? AUTO_ASSIGN_TARGET : '';
    }
    return { allCandidates, eligibleCands, hasEligible };
  }

  function origStatusHtml() {
    const orig = opts.original_printer;
    const origReasons = dedupeRecoveryReasons(orig.reasons);
    const origNote = formatOriginalPrinterNote(orig);
    const cutSummary = orig.can_retry && orig.requires_cut_confirmation
      ? formatCutChangeSummary(orig.cut_comparison)
      : '';
    const origNoteTip = !orig.can_retry && origReasons.length > 1
      ? tip(origReasons.join('；'))
      : (cutSummary ? tip(cutSummary) : '');
    const cutTag = cutSummary ? ` · 刀位变化` : '';
    return `<span${origNoteTip}>${esc(origNote)}${esc(cutTag)}</span>`;
  }

  function candidateListHtml(canAct) {
    const { allCandidates, eligibleCands, hasEligible } = normalizeSelectedTarget();
    const topEligible = eligibleCands[0] || null;
    const autoChecked = hasEligible && selectedTargetId === AUTO_ASSIGN_TARGET;
    const autoRow = allCandidates.length
      ? `<label class="recovery-cand${hasEligible ? '' : ' is-disabled'}"${tip('按策略自动选择设备')}>
        <input type="radio" name="rec-target" value="${AUTO_ASSIGN_TARGET}" ${autoChecked ? 'checked' : ''} ${hasEligible && canAct && !busy ? '' : 'disabled'}>
        <span class="recovery-cand-main"><strong>自动分配</strong>${topEligible ? `<span class="sub">${esc(topEligible.name)}</span>` : ''}</span>
        ${hasEligible ? '' : '<span class="recovery-cand-meta muted">无可用设备</span>'}
      </label>`
      : '';
    const candidateRows = `${autoRow}${allCandidates.map((cand) => {
      const checked = cand.eligible && cand.printer_id === selectedTargetId;
      const modeLabel = reuseModeLabel(cand.reuse_mode);
      const cutSummary = cand.eligible && cand.requires_cut_confirmation
        ? formatCutChangeSummary(cand.cut_comparison)
        : '';
      const tone = cand.eligible
        ? (cutSummary ? 'warning' : 'positive')
        : (cand.needs_rerender ? 'warning' : 'muted');
      const detail = cand.eligible
        ? `排队 ${count(cand.queue_pages)} 张 · ${cutSummary ? '刀位变化' : modeLabel}`
        : dedupeRecoveryReasons(cand.reasons).join('；');
      const detailTip = cutSummary ? tip(cutSummary) : '';
      return `<label class="recovery-cand${cand.eligible ? '' : ' is-disabled'}">
        <input type="radio" name="rec-target" value="${esc(cand.printer_id)}" ${checked ? 'checked' : ''} ${cand.eligible && canAct && !busy ? '' : 'disabled'}>
        <span class="recovery-cand-main"><strong>${esc(cand.name)}</strong><span class="sub">${esc(cand.model)}</span></span>
        <span class="recovery-cand-meta ${tone}"${detailTip}>${esc(detail)}</span>
      </label>`;
    }).join('')}`;
    return candidateRows || '<p class="sub">无其他可用设备</p>';
  }

  function renderActionButtons(canAct) {
    const actions = dialog.querySelector('[data-rec-actions]');
    const orig = opts.original_printer;
    const allConfirmed = isAllConfirmed();
    const canMarkPrinted = ['needs_review', 'submitted_unconfirmed'].includes(opts.job.status);
    const retryDisabled = busy || !canAct || !orig.can_retry || allConfirmed;
    const switchDisabled = busy || !canAct || !selectedTargetId || allConfirmed;
    const primaryAction = allConfirmed
      ? (canMarkPrinted ? 'mark_completed' : 'abandon')
      : (orig.can_retry ? 'retry' : (selectedTargetId ? 'switch_printer' : 'retry'));
    const pendingAttr = (name) => (pendingSubmission?.action === name ? ' data-rec-pending="true"' : '');
    const cls = (name) => (primaryAction === name ? 'class="primary" ' : '');
    const buttons = [
      { action: 'abandon', html: `<button type="button" ${cls('abandon')}data-rec-action="abandon"${pendingAttr('abandon')} ${busy || !canAct ? 'disabled' : ''}>放弃剩余</button>` },
      ...(canMarkPrinted ? [{ action: 'mark_completed', html: `<button type="button" ${cls('mark_completed')}data-rec-action="mark_completed"${pendingAttr('mark_completed')} ${busy || !canAct ? 'disabled' : ''}${tip('确认已全部出纸')}>已全部打印</button>` }] : []),
      { action: 'retry', html: `<button type="button" ${cls('retry')}data-rec-action="retry"${pendingAttr('retry')} ${retryDisabled ? 'disabled' : ''}>原机重试</button>` },
      { action: 'switch_printer', html: `<button type="button" ${cls('switch_printer')}data-rec-action="switch_printer"${pendingAttr('switch_printer')} ${switchDisabled ? 'disabled' : ''}>换机继续</button>` },
    ];
    actions.innerHTML = [
      ...buttons.filter((item) => item.action !== primaryAction),
      ...buttons.filter((item) => item.action === primaryAction),
    ].map((item) => item.html).join('');
    syncResumeControls();
  }

  function patchDynamicRegions() {
    if (!opts) return;
    const handled = Boolean(opts.already_handled || isJobHandled(opts.job, opts));
    const canAct = Boolean(opts.can_recover && !handled);
    const origEl = dialog.querySelector('[data-rec-orig-status]');
    if (origEl) origEl.innerHTML = origStatusHtml();
    const candListEl = dialog.querySelector('[data-rec-candidates-list]');
    if (candListEl) candListEl.innerHTML = candidateListHtml(canAct);
    else normalizeSelectedTarget();
    renderActionButtons(canAct);
  }

  function scheduleStartPageRefresh(immediate = false) {
    if (!opts || busy || !dialog.open) return;
    // Always invalidate any pending timer or in-flight response first so typing 2 -> 251 -> 2
    // can never let a late 251 response overwrite the state after returning to 2.
    cancelPendingRefresh();
    const raw = rawStartPage();
    if (!raw) return;
    let startPage;
    try {
      startPage = validateResumeStartPage(Number(raw), opts.total_pages).startPage;
    } catch {
      return;
    }
    if (startPage === lastQueriedStartPage) return;
    const seq = ++refreshSeq;
    const runFetch = async () => {
      refreshTimer = null;
      try {
        const nextOpts = await api(
          `/api/jobs/${encodeURIComponent(job.id)}/recovery?resume_from_page=${encodeURIComponent(startPage)}`,
        );
        if (seq !== refreshSeq || !dialog.open || busy) return;
        const latestRaw = rawStartPage();
        if (!latestRaw || Number(latestRaw) !== startPage) return;
        lastQueriedStartPage = startPage;
        opts = nextOpts;
        patchDynamicRegions();
      } catch {
        // Keep current options on transient refresh error; submit re-validates authoritatively.
      }
    };
    if (immediate) void runFetch();
    else refreshTimer = setTimeout(runFetch, 120);
  }

  function renderOptions() {
    const body = dialog.querySelector('[data-rec-body]');
    const orig = opts.original_printer;
    const handled = Boolean(opts.already_handled || isJobHandled(opts.job, opts));
    const canAct = Boolean(opts.can_recover && !handled);
    const allConfirmed = isAllConfirmed();
    const canEditorResume = Boolean(opts.source_ref && (opts.source_ref.draft_id || opts.source_ref.template_id));
    const confirmedLine = `已确认完成 ${count(opts.confirmed_pages)} / ${count(opts.total_pages)} 张${opts.confirmed_known ? '' : '（请现场核对）'}`;
    const batchLine = opts.batch ? ` · 批次总进度 ${count(opts.batch.completed_pages)}/${count(opts.batch.total_pages)} 张` : '';
    const candidateRowsHtml = candidateListHtml(canAct);

    body.innerHTML = `
      <div class="recovery-summary">
        <div><strong>${esc(opts.job.name)}</strong> ${statusBadge(opts.job.status, true, opts.job.detail || '')} ${recoveryTagsHtml(opts.job, opts)}</div>
        ${opts.job.detail ? `<p class="sub">${esc(opts.job.detail)}</p>` : ''}
        ${handled ? '<p class="sub">该任务已处理，无需重复操作</p>' : ''}
        <p>${esc(confirmedLine)}${esc(batchLine)}</p>
        <p class="sub">策略：${esc(schedulingStrategyLabel(opts.strategy))} · ${esc(orig.name)}：<span data-rec-orig-status>${origStatusHtml()}</span></p>
      </div>
      <div class="recovery-form">
        <label for="rec-start-page">起始张（1–${count(opts.total_pages)}）
          <input id="rec-start-page" type="number" min="1" max="${esc(opts.total_pages)}" step="1" value="${esc(startPageValue)}"${allConfirmed ? ' placeholder="补打时填写"' : ''} ${busy || !canAct ? 'disabled' : ''}>
        </label>
        <p class="sub" data-rec-range-hint></p>
        <label for="rec-note">备注
          <input id="rec-note" maxlength="150" autocomplete="off" placeholder="选填说明" value="${esc(noteValue)}" ${busy || !canAct ? 'disabled' : ''}>
        </label>
      </div>
      ${opts.is_native ? `<div class="recovery-candidates">
        <h3>换机候选</h3>
        <div data-rec-candidates-list>${candidateRowsHtml}</div>
        ${canEditorResume ? `<div class="recovery-rerender"><button type="button" data-rec-open-editor ${busy || !canAct || allConfirmed ? 'disabled' : ''}>在编辑页续打</button></div>` : ''}
      </div>` : ''}`;

    renderActionButtons(canAct);
  }

  async function executeAction(action) {
    if (busy || !opts?.can_recover || opts.already_handled || isJobHandled(opts.job, opts)) return;
    cancelPendingRefresh();
    setErr('');
    syncFormState();
    const allConfirmed = isAllConfirmed();
    const note = noteValue.trim() || undefined;
    try {
      if (action === 'mark_completed') {
        if (!await confirmBox({ title: '确认已全部打印？', message: '标记为已完成，后续任务继续', confirm: '已全部打印' })) return;
        const sig = JSON.stringify(['mark_completed', opts.job.id, note || '']);
        const req = submissionFor('mark_completed', sig, `/api/jobs/${encodeURIComponent(opts.job.id)}/resolve`, () => ({
          outcome: 'completed',
          note: note || '现场确认已打印',
        }));
        busy = true; renderOptions();
        await api(req.path, 'POST', clone(req.body));
        pendingSubmission = null;
        toast('已登记完成', { tone: 'success', source: noticeSource('recovery', opts.job.id) });
        dialog.close();
        await onDone?.();
        return;
      }
      if (action === 'abandon') {
        const raw = rawStartPage();
        const confirmed = raw
          ? validateResumeStartPage(Number(raw), opts.total_pages).confirmedPages
          : (allConfirmed ? opts.total_pages : Math.min(opts.total_pages, Math.max(0, opts.default_resume_page - 1)));
        if (!await confirmBox({
          title: '确认放弃剩余打印？',
          message: `记录已完成 ${confirmed}/${opts.total_pages} 张，放弃剩余`,
          confirm: '放弃剩余',
          danger: true,
        })) return;
        const sig = JSON.stringify(['abandon', opts.job.id, confirmed, note || '']);
        const req = submissionFor('abandon', sig, `/api/jobs/${encodeURIComponent(opts.job.id)}/recover`, (key) => ({
          action: 'abandon',
          confirmed_pages: confirmed,
          note,
          idempotency_key: key,
        }));
        busy = true; renderOptions();
        await api(req.path, 'POST', clone(req.body));
        pendingSubmission = null;
        toast('已放弃剩余打印', { tone: 'success', source: noticeSource('recovery', opts.job.id) });
        dialog.close();
        await onDone?.();
        return;
      }
      const { startPage, confirmedPages, remainingPages } = currentResume();
      if (action === 'retry') {
        const cutChanged = Boolean(opts.original_printer.requires_cut_confirmation);
        const cutSummary = cutChanged ? formatCutChangeSummary(opts.original_printer.cut_comparison) : '';
        const needsConfirm = allConfirmed || cutChanged || opts.confirmed_unsent !== true;
        if (needsConfirm && !await confirmBox(cutChanged
          ? {
              title: '刀位与原任务不同，确认重试？',
              message: cutSummary
                ? `将在“${opts.original_printer.name}”续打 ${remainingPages} 张（${cutSummary}）`
                : `将在“${opts.original_printer.name}”按新刀位续打 ${remainingPages} 张`,
              confirm: '确认按新刀位重试',
              danger: true,
            }
          : allConfirmed
            ? {
                title: '确认补打已确认张？',
                message: `将在“${opts.original_printer.name}”补打 ${startPage}–${opts.total_pages} 张`,
                confirm: '确认补打',
                danger: true,
              }
            : {
                title: '确认在原设备重试？',
                message: `在“${opts.original_printer.name}”续打剩余 ${remainingPages} 张`,
                confirm: '原机重试',
              })) return;
        const sig = JSON.stringify(['retry', opts.job.id, startPage, confirmedPages, cutChanged, note || '']);
        const req = submissionFor('retry', sig, `/api/jobs/${encodeURIComponent(opts.job.id)}/recover`, (key) => ({
          action: 'retry',
          resume_from_page: startPage,
          confirmed_pages: confirmedPages,
          target_fingerprint: opts.original_printer.target_fingerprint || undefined,
          ...(cutChanged ? { confirm_cut_changes: true } : {}),
          note,
          idempotency_key: key,
        }));
        busy = true; renderOptions();
        await api(req.path, 'POST', clone(req.body));
        pendingSubmission = null;
        toast(`已创建续打任务（第 ${startPage}–${opts.total_pages} 张）`, { tone: 'success', source: noticeSource('recovery', opts.job.id) });
        dialog.close();
        await onDone?.();
        return;
      }
      if (action === 'switch_printer') {
        if (selectedTargetId === AUTO_ASSIGN_TARGET) {
          const topEligible = (opts.candidates || []).find((c) => c.eligible);
          if (!topEligible) throw new Error('无可用替换设备');
          const cutChanged = Boolean(topEligible.requires_cut_confirmation);
          const cutSummary = cutChanged ? formatCutChangeSummary(topEligible.cut_comparison) : '';
          if (!await confirmBox(cutChanged
            ? {
                title: '刀位与原任务不同，确认换机？',
                message: cutSummary
                  ? `自动分配续打 ${remainingPages} 张（${cutSummary}）`
                  : `自动分配按新刀位续打 ${remainingPages} 张`,
                confirm: '确认换机',
                danger: true,
              }
            : allConfirmed
              ? {
                  title: '确认换机补打？',
                  message: `自动分配补打第 ${startPage}–${opts.total_pages} 张`,
                  confirm: '确认补打',
                  danger: true,
                }
              : {
                  title: '确认换机继续？',
                  message: `自动分配续打剩余 ${remainingPages} 张`,
                  confirm: '换机继续',
                })) return;
          const sig = JSON.stringify(['switch_printer', opts.job.id, AUTO_ASSIGN_TARGET, startPage, confirmedPages, cutChanged, note || '']);
          const req = submissionFor('switch_printer', sig, `/api/jobs/${encodeURIComponent(opts.job.id)}/recover`, (key) => ({
            action: 'switch_printer',
            auto_assign: true,
            resume_from_page: startPage,
            confirmed_pages: confirmedPages,
            ...(cutChanged ? { confirm_cut_changes: true } : {}),
            note,
            idempotency_key: key,
          }));
          busy = true; renderOptions();
          const res = await api(req.path, 'POST', clone(req.body));
          pendingSubmission = null;
          const usedName = res?.target_printer_name
            || (opts.candidates || []).find((c) => c.printer_id === res?.continuation_job?.printer_id)?.name
            || topEligible.name;
          toast(`已切至 ${usedName} 续打（${startPage}–${opts.total_pages} 张）`, { tone: 'success', source: noticeSource('recovery', opts.job.id) });
          dialog.close();
          await onDone?.();
          return;
        }
        const cand = (opts.candidates || []).find((c) => c.printer_id === selectedTargetId && c.eligible);
        if (!cand) throw new Error('请选择可用目标设备');
        const cutChanged = Boolean(cand.requires_cut_confirmation);
        const cutSummary = cutChanged ? formatCutChangeSummary(cand.cut_comparison) : '';
        if (!await confirmBox(cutChanged
          ? {
              title: '刀位与原任务不同，确认换机？',
              message: cutSummary
                ? `切至“${cand.name}”续打 ${remainingPages} 张（${cutSummary}）`
                : `切至“${cand.name}”按新刀位续打 ${remainingPages} 张`,
              confirm: '确认换机',
              danger: true,
            }
          : allConfirmed
            ? {
                title: '确认换机补打？',
                message: `将在“${cand.name}”补打 ${startPage}–${opts.total_pages} 张`,
                confirm: '确认补打',
                danger: true,
              }
            : {
                title: '确认换机继续？',
                message: `切换至“${cand.name}”续打剩余 ${remainingPages} 张`,
                confirm: '换机继续',
              })) return;
        const sig = JSON.stringify(['switch_printer', opts.job.id, cand.printer_id, startPage, confirmedPages, cutChanged, note || '']);
        const req = submissionFor('switch_printer', sig, `/api/jobs/${encodeURIComponent(opts.job.id)}/recover`, (key) => ({
          action: 'switch_printer',
          target_printer_id: cand.printer_id,
          target_fingerprint: cand.target_fingerprint,
          media_signature: cand.media_signature || undefined,
          resume_from_page: startPage,
          confirmed_pages: confirmedPages,
          ...(cutChanged ? { confirm_cut_changes: true } : {}),
          note,
          idempotency_key: key,
        }));
        busy = true; renderOptions();
        await api(req.path, 'POST', clone(req.body));
        pendingSubmission = null;
        toast(`已切至 ${cand.name} 续打（${startPage}–${opts.total_pages} 张）`, { tone: 'success', source: noticeSource('recovery', opts.job.id) });
        dialog.close();
        await onDone?.();
      }
    } catch (error) {
      busy = false;
      renderOptions();
      setErr(error.message);
    }
  }

  dialog.addEventListener('input', (event) => {
    if (event.target.id === 'rec-start-page') {
      startPageValue = String(event.target.value ?? '');
      clearPendingSubmission();
      syncResumeControls();
      scheduleStartPageRefresh(false);
    }
    if (event.target.id === 'rec-note') {
      noteValue = String(event.target.value ?? '');
      clearPendingSubmission();
    }
  });
  dialog.addEventListener('change', (event) => {
    if (event.target.id === 'rec-start-page') {
      startPageValue = String(event.target.value ?? '');
      clearPendingSubmission();
      syncResumeControls();
      scheduleStartPageRefresh(true);
    }
    if (event.target.id === 'rec-note') {
      noteValue = String(event.target.value ?? '');
      clearPendingSubmission();
    }
    if (event.target.name === 'rec-target') {
      selectedTargetId = event.target.value;
      clearPendingSubmission();
      syncResumeControls();
    }
  });
  dialog.addEventListener('click', (event) => {
    const actionBtn = event.target.closest('[data-rec-action]');
    if (actionBtn && !actionBtn.disabled) {
      executeAction(actionBtn.dataset.recAction);
      return;
    }
    const openEditorBtn = event.target.closest('[data-rec-open-editor]');
    if (openEditorBtn && !openEditorBtn.disabled && opts?.can_recover && !opts.already_handled && !isJobHandled(opts.job, opts) && opts?.source_ref) {
      syncFormState();
      let startPage = opts.default_resume_page;
      if (isAllConfirmed()) {
        try { startPage = currentResume().startPage; } catch { return; }
      } else {
        try { startPage = currentResume().startPage; } catch { /* use default */ }
      }
      const request = buildEditorResumeRequest(opts, startPage);
      dialog.close();
      if (onOpenInEditor) onOpenInEditor(request);
      else openHashInBrowser(editorRouteForRecovery(request).hash);
    }
  });

  try {
    opts = await api(`/api/jobs/${encodeURIComponent(job.id)}/recovery`);
    lastQueriedStartPage = opts.evaluated_resume_page ?? opts.default_resume_page;
    startPageValue = isAllConfirmed() ? '' : String(opts.default_resume_page);
    noteValue = '';
    renderOptions();
  } catch (error) {
    dialog.querySelector('[data-rec-body]').innerHTML = '';
    setErr(error.message);
  }
}
