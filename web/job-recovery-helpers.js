// Pure formatting, validation, and badge/table HTML helpers for manual recovery & batch progress.
import { count, statusBadge } from './app-common.js';
import { esc } from './editor-model.js';
import { schedulingStrategyLabel } from './print-pool.js';
import { command, tip } from './ui.js';

export const AUTO_ASSIGN_TARGET = '__auto__';

/** Returns the job's editor source reference (draft / template / source kind / editor kind), if any. */
export function jobSourceRef(job) {
  return job?.native?.source_ref || job?.source_ref || null;
}

/** True when a job originated from an editor draft or template and can be reopened in the unified editor. */
export function canOpenJobInEditor(job) {
  const ref = jobSourceRef(job);
  return Boolean(ref && (ref.draft_id || ref.template_id));
}

const HANDLED_LABELS = Object.freeze({
  retry: '已重试',
  switch_printer: '已换机续打',
  abandon: '已放弃',
  returned: '已退回',
  canceled: '已取消',
});

const REUSE_LABELS = Object.freeze({
  same_payload: '直接续打',
  batch_variant: '直接续打',
  needs_rerender: '需回编辑重出图',
  ineligible: '不可用',
});

export function reuseModeLabel(mode) {
  return REUSE_LABELS[mode] || '不可用';
}

const REASON_PREFIX_RE = /^(?:设备未就绪|耗材不满足|设置不兼容)[：:]\s*/;

/** Strips redundant category prefixes and deduplicates overlapping recovery reasons. */
export function dedupeRecoveryReasons(reasons = []) {
  const result = [];
  for (const raw of reasons || []) {
    const cleaned = String(raw || '').trim().replace(REASON_PREFIX_RE, '').trim();
    if (!cleaned) continue;
    const dupIdx = result.findIndex((item) => item === cleaned || item.includes(cleaned) || cleaned.includes(item));
    if (dupIdx >= 0) {
      if (cleaned.length < result[dupIdx].length) result[dupIdx] = cleaned;
    } else {
      result.push(cleaned);
    }
  }
  return result;
}

/** Concise (<= 20 chars) status summary for the original printer in the recovery dialog. */
export function formatOriginalPrinterNote(orig) {
  if (!orig) return '';
  if (orig.can_retry) return '可重试';
  const unique = dedupeRecoveryReasons(orig.reasons);
  if (!unique.length) return '当前不可重试';
  const lead = unique[0].length > 14 ? `${unique[0].slice(0, 13)}…` : unique[0];
  return `不可重试（${lead}）`;
}

/** Returns recovery metadata from either native or generic job payloads. */
export function jobRecovery(job) {
  return job?.native?.recovery || job?.recovery || null;
}

export function isJobHandled(job, recoveryOptions = null) {
  return Boolean(
    recoveryOptions?.already_handled
    || job?.already_handled
    || jobRecovery(job)?.handled_action,
  );
}

export function canOpenRecovery(job, recoveryOptions = null) {
  if (!job || isJobHandled(job, recoveryOptions)) return false;
  if (recoveryOptions && recoveryOptions.can_recover === false) return false;
  return ['needs_review', 'submitted_unconfirmed', 'failed'].includes(job.status);
}

/** Builds the resume payload passed to the editor from backend GET /api/jobs/{id}/recovery data. */
export function buildEditorResumeRequest(opts, rawStartPage) {
  const startPage = Number.isSafeInteger(rawStartPage) && rawStartPage >= 1
    ? rawStartPage
    : opts.default_resume_page;
  const globalStart = opts.page_start_global + startPage - 1;
  const nativeMeta = opts.job?.native || null;
  const settings = nativeMeta?.settings || null;
  return {
    ...(opts.job?.id ? { jobId: opts.job.id } : {}),
    ...(opts.source_ref?.source_kind ? { sourceKind: opts.source_ref.source_kind } : {}),
    ...(opts.source_ref?.editor_kind ? { editorKind: opts.source_ref.editor_kind } : {}),
    ...(opts.job?.printer_id ? { printerId: opts.job.printer_id } : {}),
    draftId: opts.source_ref?.draft_id || null,
    templateId: opts.source_ref?.template_id || null,
    startPage: globalStart,
    ...(globalStart !== startPage ? { resumeStartPage: startPage } : {}),
    endPage: opts.page_end_global,
    totalPages: opts.batch ? opts.batch.total_pages : opts.total_pages,
    isBatchSegment: Boolean(nativeMeta?.batch || opts.batch),
    isContinuation: Boolean(jobRecovery(opts.job)?.resumed_from_job_id),
    jobCopies: Number.isSafeInteger(opts.job?.copies) ? opts.job.copies : null,
    jobSourcePages: Number.isSafeInteger(nativeMeta?.source_pages) ? nativeMeta.source_pages : null,
    jobOutputPages: Number.isSafeInteger(nativeMeta?.output_pages) ? nativeMeta.output_pages : null,
    jobSettings: settings
      ? {
          reverse_order: Boolean(settings.reverse_order),
          collate: Boolean(settings.collate),
          ...(settings.cut_mode === 'every_n' && Number.isSafeInteger(settings.cut_every_n)
            ? {
                cut_mode: 'every_n',
                cut_every_n: settings.cut_every_n,
                ...(Number.isSafeInteger(settings.cut_first_group_n)
                  ? { cut_first_group_n: settings.cut_first_group_n }
                  : {}),
              }
            : {}),
        }
      : null,
  };
}

/** Validates the 1-based start page entered by the operator before recovery submission. */
export function validateResumeStartPage(value, totalPages) {
  if (!Number.isSafeInteger(totalPages) || totalPages < 1) throw new Error('任务总张数无效');
  const start = Number(value);
  if (!Number.isSafeInteger(start) || start < 1 || start > totalPages) {
    throw new Error(`起始张须在 1–${totalPages} 之间`);
  }
  return {
    startPage: start,
    confirmedPages: start - 1,
    remainingPages: totalPages - start + 1,
  };
}

/** Renders the clickable batch membership & progress badge shown beside a split/dynamic job. */
export function batchBadgeHtml(job, batches = {}) {
  const seg = job?.native?.batch;
  const batchId = job?.batch_id || seg?.batch_id;
  if (!batchId) return '';
  const summary = batches?.[batchId] || null;
  const isDynamic = Boolean(summary?.dynamic);
  const prefix = isDynamic ? '自动分配' : '拆分';
  const rangePart = seg ? `第 ${seg.page_start}–${seg.page_end} 张` : '批次';
  const progressPart = summary ? ` · 已完成 ${summary.completed_pages}/${summary.total_pages}` : '';
  const waitingPart = summary?.unassigned_pages > 0 ? ` · 待分配 ${summary.unassigned_pages} 张` : '';
  const tipText = '查看批次进度';
  return `<button type="button" class="batch-badge" data-batch-open="${esc(batchId)}"${tip(tipText)}>${prefix} ${esc(rangePart)}${esc(progressPart)}${esc(waitingPart)}</button>`;
}

/** Renders compact recovery provenance / handled badges for continuation and resolved jobs. */
export function recoveryTagsHtml(job, recoveryOptions = null) {
  const rec = jobRecovery(job);
  const parts = [];
  if (rec?.resumed_from_job_id) {
    const modeText = rec.mode === 'switch_printer' ? '换机续打' : '重试续打';
    parts.push(`<span class="recovery-tag"${tip(`接续自原任务第 ${rec.resumed_from_page ?? 1} 张`)}>${esc(modeText)}</span>`);
  }
  if (rec?.handled_action) {
    const label = HANDLED_LABELS[rec.handled_action] || '已处理';
    parts.push(`<span class="recovery-tag is-handled">${esc(label)}</span>`);
  } else if (recoveryOptions?.already_handled || job?.already_handled) {
    parts.push('<span class="recovery-tag is-handled">已处理</span>');
  }
  return parts.join('');
}

/** True when a batch still has an unassigned remainder or queued segments that can be stopped. */
export function canCancelBatch(batch) {
  return Boolean(
    batch && (
      (batch.unassigned_pages || 0) > 0
      || (batch.segments || []).some((seg) => seg.status === 'queued')
    ),
  );
}

/** Renders the body HTML of the batch progress dialog, including any waiting unassigned ranges. */
export function batchDialogContentHtml(batch, jobsById = new Map()) {
  const rows = (batch.segments || []).map((seg) => {
    const segJob = jobsById.get(seg.job_id);
    const handled = seg.handled_action ? ` · ${HANDLED_LABELS[seg.handled_action] || seg.handled_action}` : '';
    const handleBtn = segJob && canOpenRecovery(segJob)
      ? command({ icon: 'check', text: '处理', attrs: `data-batch-handle="${esc(seg.job_id)}"`, className: 'primary' })
      : '';
    return `<tr>
      <td><strong>${esc(seg.printer_name)}</strong></td>
      <td>第 ${count(seg.page_start)}–${count(seg.page_end)} 张</td>
      <td>${count(seg.confirmed_pages)} / ${count(seg.output_pages)} 张</td>
      <td>${statusBadge(seg.status, true, segJob?.detail || '')}${handled ? `<span class="sub">${esc(handled)}</span>` : ''}</td>
      <td class="actions-cell">${handleBtn}</td>
    </tr>`;
  }).join('');
  const waitingRanges = Array.isArray(batch.unassigned_ranges) && batch.unassigned_ranges.length
    ? batch.unassigned_ranges
    : batch.unassigned_pages > 0
      ? [{ start: null, end: null, count: batch.unassigned_pages }]
      : [];
  const waitingRows = waitingRanges.map((range) => {
    const pages = range.count ?? (range.end - range.start + 1);
    const rangeLabel = range.start != null ? `第 ${count(range.start)}–${count(range.end)} 张` : `剩余 ${count(pages)} 张`;
    return `<tr class="batch-waiting-row">
      <td><span class="sub">待分配</span></td>
      <td>${rangeLabel}</td>
      <td>0 / ${count(pages)} 张</td>
      <td><span class="status warn">等待分配</span></td>
      <td class="actions-cell"></td>
    </tr>`;
  }).join('');
  const waitingPart = batch.unassigned_pages > 0 ? ` · 待分配 <strong>${count(batch.unassigned_pages)}</strong> 张` : '';
  const canceledPart = batch.canceled ? ' · 已停止分配' : '';
  return `
    <p class="recovery-summary"><strong>${esc(batch.name)}</strong> · ${esc(schedulingStrategyLabel(batch.strategy))} · 已完成 <strong>${count(batch.completed_pages)} / ${count(batch.total_pages)}</strong> 张${waitingPart}${canceledPart}</p>
    <table class="grid"><thead><tr><th>设备</th><th>范围</th><th>已确认</th><th>状态</th><th class="actions-cell"></th></tr></thead><tbody>${rows}${waitingRows}</tbody></table>`;
}

/** Renders active waiting dynamic batches on the Jobs page while unassigned pages remain. */
export function waitingBatchesHtml(waitingBatches = []) {
  if (!Array.isArray(waitingBatches) || !waitingBatches.length) return '';
  const rows = waitingBatches.map((batch) => `<tr>
    <td class="identity"><strong>${esc(batch.name)}</strong><span class="sub">待分配 ${count(batch.unassigned_pages)} 张 · 已完成 ${count(batch.completed_pages)}/${count(batch.total_pages)} 张</span></td>
    <td><span class="status warn">等待分配</span></td>
    <td class="actions-cell"><div class="row-actions">${command({ text: '查看批次', attrs: `data-batch-open="${esc(batch.batch_id)}"` })}${command({ icon: 'close', text: '取消剩余', attrs: `data-batch-cancel-inline="${esc(batch.batch_id)}"` })}</div></td>
  </tr>`).join('');
  return `<table class="grid waiting-batches-table"><thead><tr><th>等待分配的批次</th><th>状态</th><th class="actions-cell"></th></tr></thead><tbody>${rows}</tbody></table>`;
}

/** Formats concise Simplified Chinese summary of cut changes when recovery cannot match original cuts. */
export function formatCutChangeSummary(cutComparison) {
  if (!cutComparison || cutComparison.identical) return '';
  const parts = [];
  if (Array.isArray(cutComparison.extra_cuts) && cutComparison.extra_cuts.length) {
    parts.push(`多切第 ${cutComparison.extra_cuts.join('、')} 张后`);
  }
  if (Array.isArray(cutComparison.missing_cuts) && cutComparison.missing_cuts.length) {
    parts.push(`少切第 ${cutComparison.missing_cuts.join('、')} 张后`);
  }
  if (Array.isArray(cutComparison.extra_pre_print_cuts) && cutComparison.extra_pre_print_cuts.length) {
    parts.push(`第 ${cutComparison.extra_pre_print_cuts.join('、')} 张前将裁切`);
  }
  if (Array.isArray(cutComparison.missing_pre_print_cuts) && cutComparison.missing_pre_print_cuts.length) {
    parts.push(`第 ${cutComparison.missing_pre_print_cuts.join('、')} 张前不裁切`);
  }
  return parts.join('；');
}
