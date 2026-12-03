// Pure helpers for global search matching, Chinese audit log presentation, and inline job failure summaries.
// Importing this file touches no DOM so every helper is directly unit-testable under Node.

export const AUDIT_CATEGORIES = Object.freeze([
  ['', '全部类型'],
  ['job', '任务'],
  ['printer', '设备'],
  ['batch', '批次'],
  ['editor', '模板与数据'],
  ['system', '系统'],
]);

export const AUDIT_ACTION_TEXT = Object.freeze({
  'printer.created': '添加设备',
  'printer.auto_registered': '自动登记设备',
  'printer.updated': '更新设备',
  'printer.deleted': '删除设备',
  'printer.preference_skipped': '跳过打印偏好',
  'printer.tape_feed': '传送标签带',
  'printer.tape_feed_cut': '传送并裁切',
  'printer.tape_feed_failed': '传送标签带失败',
  'printer.device_settings_write': '修改设备设置',
  'printer.device_settings_write_failed': '修改设备设置失败',
  'printer.half_cut_test': '半切试印',
  'printer.cancel_job': '取消打印',
  'printer.cancel_job_failed': '取消打印失败',
  'job.created': '创建任务',
  'job.queued': '提交任务',
  'job.claimed': '开始发送',
  'job.submission': '发送任务',
  'job.completed': '完成任务',
  'job.paused': '暂停等待',
  'job.preflight_failed': '发送前校验失败',
  'job.canceled': '取消任务',
  'job.cancel_requested': '请求取消',
  'job.cancel_unconfirmed': '取消未确认',
  'job.manual_resolution': '人工确认',
  'job.interrupted': '打印中断',
  'job.uncertain': '结果待核对',
  'job.recovery': '重启待核对',
  'job.worker_panic': '发送异常',
  'job.device_status': '更新任务状态',
  'job.status_unavailable': '状态查询超时',
  'job.pool_assigned': '打印池分配',
  'job.reordered': '调整队列',
  'job.recovery_retry': '重试续打',
  'job.recovery_switch': '换机续打',
  'job.recovery_abandoned': '放弃剩余',
  'job.agent_reconnected_outcome': '代理重连结果',
  'agent.pair_code_created': '签发配对码',
  'agent.enrolled': '登记代理',
  'agent.renamed': '重命名代理',
  'agent.uninstalled': '卸载代理',
  'agent.wifi_credential_set': '设置直连密码',
  'agent.wifi_credential_cleared': '清除直连密码',
  'agent.wifi_disconnected': '断开无线直连',
  'batch.queued': '批量入队',
  'batch.split_queued': '拆分入队',
  'batch.dynamic_queued': '自动分配入队',
  'batch.chunk_returned': '退回未发任务',
  'batch.remainder_canceled': '停止分配',
  'batch.canceled': '取消批次',
  'draft.created': '保存草稿',
  'draft.deleted': '删除草稿',
  'template.saved': '保存模板',
  'template.deleted': '删除模板',
  'dataset.saved': '保存数据集',
  'dataset.deleted': '删除数据集',
  'asset.saved': '保存图片',
  'asset.deleted': '删除图片',
  'settings.updated': '更新设置',
  'retention.pruned': '清理历史数据',
});

const ACTION_PREFIX_FALLBACK = Object.freeze({
  printer: '设备操作',
  agent: '代理操作',
  job: '任务操作',
  batch: '批次操作',
  draft: '草稿操作',
  template: '模板操作',
  dataset: '数据集操作',
  asset: '图片操作',
  settings: '系统设置',
  retention: '数据清理',
});

const SYSTEM_SUBJECT_TEXT = Object.freeze({
  scheduling_strategy: '调度策略',
  retention: '历史数据',
});

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const HEX32_RE = /^(?:[a-z]{2,4}_)?[0-9a-f]{32}$/i;

export function isUuidLike(value) {
  const text = String(value || '').trim();
  return UUID_RE.test(text) || HEX32_RE.test(text);
}

/** Maps a backend dot-separated audit action code to a concise Chinese verb. Never exposes raw dot-codes. */
export function auditActionLabel(action) {
  const key = String(action || '').trim();
  if (!key) return '系统记录';
  if (Object.hasOwn(AUDIT_ACTION_TEXT, key)) return AUDIT_ACTION_TEXT[key];
  const prefix = key.split('.')[0];
  if (Object.hasOwn(ACTION_PREFIX_FALLBACK, prefix)) return ACTION_PREFIX_FALLBACK[prefix];
  return '系统记录';
}

/** Groups an audit action code into one of the Records page filter categories. */
export function auditActionCategory(action) {
  const prefix = String(action || '').split('.')[0];
  if (prefix === 'job') return 'job';
  if (prefix === 'printer') return 'printer';
  if (prefix === 'batch') return 'batch';
  if (['draft', 'template', 'dataset', 'asset'].includes(prefix)) return 'editor';
  if (['settings', 'retention'].includes(prefix)) return 'system';
  return 'system';
}

/** Resolves a human-readable subject name for an audit row, hiding raw UUIDs and internal keys. */
export function auditSubjectLabel(record, printerById = null) {
  const direct = typeof record?.subject_label === 'string' ? record.subject_label.trim() : '';
  if (direct) return direct;
  const subject = String(record?.subject || '').trim();
  if (!subject) return '—';
  if (Object.hasOwn(SYSTEM_SUBJECT_TEXT, subject)) return SYSTEM_SUBJECT_TEXT[subject];
  const printer = typeof printerById === 'function' ? printerById(subject) : null;
  if (printer?.name) return printer.name;
  if (!isUuidLike(subject)) return subject;
  const action = String(record?.action || '');
  const detail = String(record?.detail || '').trim();
  if (['printer.created', 'printer.auto_registered', 'printer.updated', 'job.queued'].includes(action)
    && detail && detail !== '批量任务入队' && !detail.includes('\n') && detail.length <= 60) {
    return detail;
  }
  if (action === 'batch.chunk_returned') return '历史任务';
  const prefix = action.split('.')[0];
  switch (prefix) {
    case 'printer': return '已删设备';
    case 'agent': return action === 'agent.pair_code_created' ? '配对码' : '代理';
    case 'job': return '历史任务';
    case 'batch': return '打印批次';
    case 'draft': return '编辑草稿';
    case 'template': return '历史模板';
    case 'dataset': return '历史数据集';
    case 'asset': return '图片资产';
    default: return '—';
  }
}

function searchTokens(query) {
  return String(query || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
}

/** Multi-token case-insensitive matcher for printers in global search and the Devices view. */
export function matchPrinter(printer, query) {
  const tokens = searchTokens(query);
  if (!tokens.length) return true;
  if (!printer) return false;
  const haystack = [printer.name, printer.manufacturer, printer.model, printer.location, printer.endpoint]
    .map((v) => String(v || '').toLowerCase())
    .join('\n');
  return tokens.every((tok) => haystack.includes(tok));
}

/** Multi-token case-insensitive matcher for jobs by job name, printer name/model, or status detail. */
export function matchJob(job, query, printerById = null) {
  const tokens = searchTokens(query);
  if (!tokens.length) return true;
  if (!job) return false;
  const printer = typeof printerById === 'function' ? printerById(job.printer_id) : null;
  const haystack = [job.name, job.detail, printer?.name, printer?.model]
    .map((v) => String(v || '').toLowerCase())
    .join('\n');
  return tokens.every((tok) => haystack.includes(tok));
}

/**
 * Produces a concise 1-line inline reason/progress summary for `needs_review`, `submitted_unconfirmed`,
 * and `failed` job rows so operators see why a job stopped without opening the modal.
 */
export function jobInlineSummary(job, { maxLen = 40 } = {}) {
  if (!job || !['needs_review', 'submitted_unconfirmed', 'failed'].includes(job.status)) return null;
  const rawDetail = String(job.detail || '').replace(/\s+/g, ' ').trim();
  let cleaned = rawDetail
    .replace(/[，,；;]\s*请现场核对(?:输出)?[。.]?$/u, '')
    .replace(/^请现场核对(?:输出)?[：:]?\s*/u, '')
    .trim();
  if (!cleaned && rawDetail) cleaned = rawDetail;

  const totalPages = job.native?.output_pages;
  const confirmed = job.native?.confirmed_pages ?? job.recovery?.confirmed_completed_pages;
  if (Number.isSafeInteger(totalPages) && totalPages > 1 && Number.isSafeInteger(confirmed)) {
    const progressMentioned = cleaned.includes(`/${totalPages}`) || cleaned.includes('已完');
    if (!progressMentioned) {
      const progress = `已完 ${confirmed}/${totalPages} 张`;
      cleaned = cleaned ? `${cleaned} · ${progress}` : progress;
    }
  }
  if (!cleaned) return null;
  const chars = [...cleaned];
  const truncated = chars.length > maxLen;
  const text = truncated ? `${chars.slice(0, Math.max(1, maxLen - 1)).join('')}…` : cleaned;
  return { text, full: rawDetail || cleaned, truncated };
}
