import { mountDataView } from './data-view.js';
import {
  canonicalizeEditorHash,
  mountUnifiedEditorHost,
  redirectColorEditorHash,
} from './unified-editor-host.js';
import {
  editorRouteForNewLabel,
  editorRouteForPrinter,
  editorRouteForRecovery,
  parseEditorHashParams,
} from './editor-routing.js';
import { mountQuickPrint } from './quick-print.js';
import { mountPrinters } from './app-printers.js';
import { mountAgents } from './app-agents.js';
import { mountDiscovery } from './discovery.js';
import { mountJobs } from './app-jobs.js';
import { DEFAULT_SCHEDULING_STRATEGY } from './print-pool.js';
import { apiErrorMessage, count, emptyState, formatDate, networkErrorMessage, printerFields, printerStatusBadge, reportedWidth, setModels, statusBadge, summarizeSyncToast, syncPrinterTarget, tapeWidthText } from './app-common.js';
import { matchJob, matchPrinter } from './audit-format.js';
import { printerIssuesList } from './catalog-filter.js';
import { printerOverviewMeta } from './printer-linkage.js';
import { setSupplies } from './supply-art.js';
import { initTooltips, initMenus, initArtSelects, toast, hideToast, clearTransientToast, noticeSource, confirmBox, showMenu, closeMenu, setFormError, setMessage, icon, esc, command } from './ui.js';
import { initIssuePopovers, setIssues } from './issues.js';

const $ = (id) => document.getElementById(id);
const VIEWS = ['overview', 'editor', 'data', 'compose', 'printers', 'jobs', 'audit'];
const HELP_ITEMS = [
  ['设备', '添加设备，同步状态与耗材'],
  ['编辑', '设计标签，预览后提交打印'],
  ['数据', '新建或导入表格，批量绑定打印'],
  ['任务', '查看进度，处理异常任务'],
  ['同步', '点右上角“同步”更新全部设备'],
];

const state = {
  authenticated: false, sessionPreserved: false, csrf: '', view: 'overview', printers: [], overview: null,
  settings: { scheduling_strategy: DEFAULT_SCHEDULING_STRATEGY },
  overviewEtag: '', snapshot: '', countsKey: '', printersKey: '', recentJobsKey: '',
  refreshing: false, syncing: new Set(), search: '',
};

async function request(path, method = 'GET', body, ifNoneMatch = '') {
  const controller = new AbortController(), timer = setTimeout(() => controller.abort(), 45000);
  try {
    const headers = {
      ...(state.csrf && !['GET', 'HEAD'].includes(method) ? { 'X-CSRF-Token': state.csrf } : {}),
      ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      ...(ifNoneMatch && method === 'GET' ? { 'If-None-Match': ifNoneMatch } : {}),
    };
    const response = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body), cache: 'no-store', credentials: 'same-origin', redirect: 'error', signal: controller.signal });
    const etag = response.headers.get('etag') || '';
    if (response.status === 304) return { unchanged: true, data: null, etag: etag || ifNoneMatch };
    if (response.status === 204) return { unchanged: false, data: null, etag };
    const text = await response.text();
    let data;
    try { data = text ? JSON.parse(text) : null; } catch { throw new Error('响应格式无效'); }
    if (!response.ok) {
      if (response.status === 401 && state.authenticated) {
        setConnected(false, true);
        setFormError($('login-error'), '登录已过期，请重新登录', {
          category: 'session_expired',
          http: 401,
          occurredAt: Number.isFinite(data?.occurred_at) ? data.occurred_at : Math.floor(Date.now() / 1000),
        });
      }
      const error = new Error(apiErrorMessage(data, response.status));
      error.http = response.status;
      if (data && typeof data === 'object') {
        if (typeof data.error_category === 'string') error.category = data.error_category;
        if (Number.isFinite(data.occurred_at)) error.occurredAt = data.occurred_at;
      }
      throw error;
    }
    return { unchanged: false, data, etag };
  } catch (error) {
    if (error.name === 'AbortError') {
      const err = new Error(networkErrorMessage('timeout', path, method));
      err.category = 'offline_unreachable'; err.occurredAt = Math.floor(Date.now() / 1000);
      throw err;
    }
    if (error instanceof TypeError) {
      const err = new Error(networkErrorMessage('network', path, method));
      err.category = 'offline_unreachable'; err.occurredAt = Math.floor(Date.now() / 1000);
      throw err;
    }
    throw error;
  } finally { clearTimeout(timer); }
}
async function api(path, method = 'GET', body) {
  return (await request(path, method, body)).data;
}
async function apiIfChanged(path, etag = '') {
  return request(path, 'GET', undefined, etag);
}
async function sessionFetch(path, options = {}) {
  let timedOut = false;
  const method = String(options.method || 'GET').toUpperCase();
  const controller = new AbortController(), timer = setTimeout(() => { timedOut = true; controller.abort(); }, 45000);
  const externalSignal = options.signal;
  const onExternalAbort = () => controller.abort();
  if (externalSignal) {
    if (externalSignal.aborted) controller.abort();
    else externalSignal.addEventListener('abort', onExternalAbort, { once: true });
  }
  try {
    const headers = new Headers(options.headers || undefined);
    headers.delete('x-csrf-token');
    if (state.csrf && !['GET', 'HEAD'].includes(method)) headers.set('X-CSRF-Token', state.csrf);
    const response = await fetch(path, { method, headers, body: options.body, cache: 'no-store', credentials: 'same-origin', redirect: 'error', signal: controller.signal });
    if (response.status === 401 && state.authenticated) {
      setConnected(false, true);
      setFormError($('login-error'), '登录已过期，请重新登录', {
        category: 'session_expired',
        http: 401,
        occurredAt: Math.floor(Date.now() / 1000),
      });
    }
    return response;
  } catch (error) {
    if (error.name === 'AbortError' && timedOut) throw new Error(networkErrorMessage('timeout', path, method));
    if (error instanceof TypeError) throw new Error(networkErrorMessage('network', path, method));
    throw error;
  } finally {
    clearTimeout(timer);
    externalSignal?.removeEventListener('abort', onExternalAbort);
  }
}

function resetOverviewCache() {
  state.overviewEtag = ''; state.snapshot = ''; state.countsKey = ''; state.printersKey = ''; state.recentJobsKey = '';
}
function resetTokenVisibility() {
  const input = $('admin-token'), btn = $('toggle-token');
  if (input) input.type = 'password';
  if (btn) {
    btn.setAttribute('aria-pressed', 'false');
    btn.setAttribute('aria-label', '显示密钥');
    btn.dataset.tip = '显示密钥';
    btn.innerHTML = icon('eye');
  }
}
function closeOpenDialogs() {
  document.querySelectorAll('dialog[open]').forEach((dialog) => dialog.close());
}
function setConnected(connected, preserve = false) {
  state.authenticated = connected;
  $('login-screen').hidden = connected; $('workspace').hidden = !connected;
  if (connected) return;
  state.sessionPreserved = preserve;
  closeOpenDialogs();
  hideToast();
  state.csrf = ''; $('admin-token').value = ''; resetTokenVisibility();
  state.overviewEtag = ''; jobs.resetCache(); agents.resetCache();
  if (!preserve) {
    state.printers = []; state.overview = null; state.settings = { scheduling_strategy: DEFAULT_SCHEDULING_STRATEGY };
    resetOverviewCache();
    quickPrint.reset(); dataView.disconnect(); unifiedEditor.disconnect();
  }
}
$('toggle-token')?.addEventListener('click', () => {
  const input = $('admin-token'), btn = $('toggle-token');
  if (!input || !btn) return;
  const shown = input.type === 'text';
  input.type = shown ? 'password' : 'text';
  const label = shown ? '显示密钥' : '隐藏密钥';
  btn.setAttribute('aria-pressed', String(!shown));
  btn.setAttribute('aria-label', label);
  btn.dataset.tip = label;
  btn.innerHTML = icon(shown ? 'eye' : 'eyeOff');
  input.focus();
});
$('login-form').addEventListener('submit', async (event) => {
  event.preventDefault();
  const button = event.submitter || $('login-form').querySelector('button[type=submit]');
  if (button) button.disabled = true;
  setFormError($('login-error'), '');
  const accessKey = $('admin-token').value.trim(); $('admin-token').value = ''; resetTokenVisibility();
  try { const session = await api('/auth/login', 'POST', { access_key: accessKey }); state.csrf = session.csrf_token; await enterWorkspace(); }
  catch (error) { state.csrf = ''; setFormError($('login-error'), error); }
  finally { if (button) button.disabled = false; }
});
async function logout() {
  if ((quickPrint.hasPending() || unifiedEditor.hasPending()) && !await confirmBox({ title: '有待确认的提交', message: '退出后无法重试，先核对任务', confirm: '继续退出', danger: true })) return;
  const unifiedUnsaved = unifiedEditor.hasUnsaved();
  const unifiedSaved = !unifiedUnsaved || await unifiedEditor.preserve();
  const dataSaved = !dataView.hasUnsaved() || (unifiedUnsaved && unifiedSaved);
  if ((!unifiedSaved || !dataSaved) && !await confirmBox({ title: '草稿未保存', message: '退出将丢失未保存修改', confirm: '继续退出', danger: true })) return;
  try { await api('/auth/logout', 'POST'); setConnected(false); }
  catch (error) { if (error.http === 401) setConnected(false, true); else toast(`退出失败：${error.message}`, { tone: 'error', source: noticeSource('logout', 'session') }); }
}
function applyOverview(data, etag = '') {
  const snapshot = JSON.stringify(data);
  if (etag) state.overviewEtag = etag;
  if (snapshot === state.snapshot) return false;
  state.snapshot = snapshot; state.overview = data; state.printers = data.printers || [];
  if (data.settings?.scheduling_strategy) state.settings = data.settings;
  return true;
}
async function enterWorkspace() {
  const [overviewRes, modelTable, supplyTable] = await Promise.all([apiIfChanged('/api/overview', ''), api('/api/models'), api('/api/supplies')]);
  setModels(modelTable); setSupplies(supplyTable);
  applyOverview(overviewRes.data, overviewRes.etag);
  const resumingSession = state.sessionPreserved;
  state.sessionPreserved = false;
  setConnected(true);
  await navigate({ skipOverview: true, resumingSession });
}
async function restoreSession() {
  try { const session = await api('/auth/session'); state.csrf = session.csrf_token; await enterWorkspace(); }
  catch (error) { if (error.http !== 401) setFormError($('login-error'), error); }
}

function stripNewParamFromHash(view, hashQuery) {
  if (!hashQuery) return;
  const search = new URLSearchParams(hashQuery);
  if (!search.has('new')) return;
  search.delete('new');
  const next = search.toString();
  history.replaceState(null, '', next ? `#${view}?${next}` : `#${view}`);
}

async function navigate({ skipOverview = false, resumingSession = false } = {}) {
  const rawHash = location.hash.slice(1);
  const qIndex = rawHash.indexOf('?');
  let requested = qIndex >= 0 ? rawHash.slice(0, qIndex) : rawHash;
  let hashQuery = qIndex >= 0 ? rawHash.slice(qIndex + 1) : '';
  if (requested === 'color-editor') {
    const redirected = redirectColorEditorHash(hashQuery);
    history.replaceState(null, '', redirected);
    const nextRaw = redirected.slice(1);
    const nextQ = nextRaw.indexOf('?');
    requested = nextQ >= 0 ? nextRaw.slice(0, nextQ) : nextRaw;
    hashQuery = nextQ >= 0 ? nextRaw.slice(nextQ + 1) : '';
  } else if (requested === 'editor') {
    const canonical = canonicalizeEditorHash(hashQuery);
    if (canonical) {
      history.replaceState(null, '', canonical);
      const nextRaw = canonical.slice(1);
      const nextQ = nextRaw.indexOf('?');
      hashQuery = nextQ >= 0 ? nextRaw.slice(nextQ + 1) : '';
    }
  }
  state.view = VIEWS.includes(requested) ? requested : requested === 'capabilities' ? 'printers' : 'overview';
  if (!state.authenticated) return;
  const activeViewId = state.view === 'editor' ? 'view-unified-editor' : `view-${state.view}`;
  for (const view of document.querySelectorAll('.view')) view.hidden = view.id !== activeViewId;
  for (const link of document.querySelectorAll('.rail [data-view]')) { if (link.dataset.view === state.view) link.setAttribute('aria-current', 'page'); else link.removeAttribute('aria-current'); }
  document.body.dataset.view = state.view;
  $('rail').classList.remove('open'); $('menu-toggle').setAttribute('aria-expanded', 'false');
  closeSearchPopover();
  printers.closePanel();
  if (!resumingSession) {
    closeOpenDialogs();
    closeMenu();
    clearTransientToast();
  }
  if (state.view !== 'editor') unifiedEditor.deactivate();
  renderCommon();
  if (skipOverview) {
    try {
      if (state.view === 'printers') await agents.load();
      if (state.view === 'jobs') await jobs.loadJobs();
      if (state.view === 'audit') await jobs.loadAudit();
      stamp('更新'); pageError('');
    } catch (error) { pageError(error.message); }
  } else {
    await refresh();
  }
  if (state.view === 'printers' && pendingPrinterPanelId) {
    const targetId = pendingPrinterPanelId;
    pendingPrinterPanelId = null;
    printers.openPanel(targetId);
  }
  if (state.view === 'printers' && pendingPrinterAdd) {
    pendingPrinterAdd = false;
    printers.openDialog();
  }
  await dataView.activate(state.view, hashQuery);
  if (state.view === 'editor') {
    const unifiedQuery = resumingSession && unifiedEditor.isLoaded() ? '' : hashQuery;
    try { await unifiedEditor.activate(state.view, unifiedQuery); } catch { /* shown inside unified editor view */ }
  } else {
    unifiedEditor.deactivate();
  }
  if (!resumingSession && parseEditorHashParams(hashQuery).startNew) stripNewParamFromHash(state.view, hashQuery);
}
window.addEventListener('hashchange', () => navigate());

function pageError(messageOrError) {
  const hasMessage = Boolean(messageOrError instanceof Error ? messageOrError.message : messageOrError);
  setMessage($('page-error'), messageOrError || '', { actions: hasMessage ? [{ label: '重试', run: () => refresh() }] : [] });
}
/** Reads the state the server already holds. No printer is contacted. */
async function refresh() {
  if (!state.authenticated || state.refreshing) return;
  state.refreshing = true;
  try {
    const result = await apiIfChanged('/api/overview', state.overviewEtag);
    // The periodic read mostly returns 304; skipping rebuilds avoids wasted work
    // and leaves focused inputs, open dropdowns, and hover tooltips undisturbed.
    if (!result.unchanged && applyOverview(result.data, result.etag)) {
      renderCommon();
    }
    if (state.view === 'printers') await agents.load();
    if (state.view === 'jobs') await jobs.loadJobs();
    if (state.view === 'audit') await jobs.loadAudit();
    stamp('更新'); pageError('');
  } catch (error) { pageError(error.message); }
  finally { state.refreshing = false; }
}
function stamp(word) { $('updated-at').textContent = `${word} ${new Date().toLocaleTimeString('zh-CN', { hour12: false })}`; }

async function syncOne(printer) {
  return syncPrinterTarget(printer, { api, reportedWidthFn: reportedWidth, printerFieldsFn: printerFields, tapeWidthTextFn: tapeWidthText });
}
/**
 * Asks the printers themselves, aligns the configured tape width with what each one reports,
 * then reloads every view. Without ids all enabled printers are queried. Print settings are never changed.
 * `staleAfter` (seconds) is for the automatic queries: printers that answered more recently are left alone.
 */
async function syncPrinters(ids = null, { quiet = false, staleAfter = 0 } = {}) {
  const fresh = (p) => staleAfter > 0 && Number.isFinite(p.last_seen) && Date.now() / 1000 - p.last_seen < staleAfter;
  const targets = state.printers.filter((p) => ids ? ids.includes(p.id) : p.enabled).filter((p) => !state.syncing.has(p.id) && !fresh(p));
  if (!targets.length) { if (!ids) await refresh(); return []; }
  targets.forEach((p) => state.syncing.add(p.id));
  renderSyncState();
  let results = [];
  try {
    results = await Promise.all(targets.map(syncOne));
    await refresh();
    stamp('已同步');
    await Promise.all([
      quickPrint.printersSynced(results.map((r) => r.id)),
      Promise.resolve(unifiedEditor.printersSynced()),
    ]);
  } finally {
    targets.forEach((p) => state.syncing.delete(p.id));
    renderSyncState(); renderCommon();
  }
  if (!quiet) {
    const showJobsAction = { label: '查看任务', run: () => { jobs.showPivot(''); location.hash = 'jobs'; } };
    const summary = summarizeSyncToast(results, { showJobsAction });
    if (summary) toast(summary.message, summary.action, summary.options);
  }
  return results;
}
function renderSyncState() {
  const busy = state.syncing.size > 0;
  $('sync-all').classList.toggle('spinning', busy); $('sync-all').disabled = busy;
  if (state.view === 'printers') printers.render();
}

function renderCommon() {
  const attention = state.overview?.counts?.attention || 0;
  $('attention-count').textContent = count(attention); $('attention-count').hidden = !attention;
  if (state.view === 'overview') renderOverview();
  else if (state.view === 'printers') { printers.render(); agents.render(); }
  else if (state.view === 'compose') quickPrint.refreshPrinters();
  else if (state.view === 'editor') unifiedEditor.refreshPrinters();
}
function renderOverview() {
  const c = state.overview?.counts || {};
  const countsKey = JSON.stringify([c.printers, c.queued, c.active, c.attention, c.completed]);
  if (countsKey !== state.countsKey) {
    state.countsKey = countsKey;
    const stats = [['设备', c.printers, '#printers', ''], ['排队中', c.queued, '#jobs', 'queued'], ['进行中', c.active, '#jobs', 'active'], ['待处理', c.attention, '#jobs', 'attention'], ['已完成', c.completed, '#jobs', 'completed']];
    $('metrics').innerHTML = stats.map(([name, value, href, pivot]) => `<a class="stat ${name === '待处理' && value ? 'attention' : ''}" href="${href}" data-pivot="${pivot}"><strong>${count(value)}</strong><span>${name}</span></a>`).join('');
  }
  const devices = state.printers.slice(0, 6);
  const printersKey = JSON.stringify(devices);
  if (printersKey !== state.printersKey) {
    state.printersKey = printersKey;
    $('overview-printers').innerHTML = devices.length ? `<ul class="list">${devices.map((p) => `<li class="overview-printer-item" data-open-printer="${esc(p.id)}"><div class="list-main"><button type="button" class="link strong" data-open-printer="${esc(p.id)}">${esc(p.name)}</button><span class="sub">${esc(printerOverviewMeta(p))}</span></div><div class="status-row">${printerStatusBadge(p, p.last_error || '')}<span class="issue-host" data-overview-printer-issues="${esc(p.id)}"></span></div></li>`).join('')}</ul>` : emptyState('', command({ icon: 'search', text: '查找设备', attrs: 'data-action="find-printers"', className: 'primary' }));
    for (const p of devices) {
      const host = $('overview-printers').querySelector(`[data-overview-printer-issues="${CSS.escape(p.id)}"]`);
      setIssues(host, printerIssuesList(p));
    }
  }
  const recent = (state.overview?.jobs || []).slice(0, 6);
  const recentJobsKey = JSON.stringify([recent, recent.map((j) => printerById(j.printer_id)?.name || '')]);
  if (recentJobsKey !== state.recentJobsKey) {
    state.recentJobsKey = recentJobsKey;
    $('overview-jobs').innerHTML = recent.length ? `<ul class="list">${recent.map((j) => `<li><div class="list-main"><strong>${esc(j.name)}</strong><span class="sub">${esc(printerById(j.printer_id)?.name || '已删除设备')} · ${esc(formatDate(j.created_at))}</span></div>${statusBadge(j.status, true, j.detail || '')}</li>`).join('')}</ul>` : emptyState('', command({ icon: 'add', text: '新建标签', attrs: 'data-action="new-label"' }));
  }
}
const printerById = (id) => state.printers.find((p) => p.id === id);

const context = { api, apiIfChanged, state, toast, printerById, refresh, syncPrinters, pageError };
// The worker picks the job up within a few seconds; look again so the counts and the list follow.
const afterSubmit = async () => { jobs.showPivot(''); location.hash = 'jobs'; await refresh(); setTimeout(() => refresh().catch(() => {}), 3000); };
const getDefaultStrategy = () => state.settings?.scheduling_strategy || DEFAULT_SCHEDULING_STRATEGY;
function goToEditorRoute(route) {
  if (!route?.hash) return;
  if (location.hash === route.hash) {
    navigate({ skipOverview: true }).catch((error) => pageError(error.message));
    return;
  }
  location.hash = route.hash;
}
const openEditorForPrinter = (printer) => goToEditorRoute(editorRouteForPrinter(printer));
const dataView = mountDataView({ api, toast });
const unifiedEditor = mountUnifiedEditorHost({
  sessionFetch,
  getPrinters: () => state.printers,
  getDefaultStrategy,
  toast,
  onSubmitted: afterSubmit,
  syncPrinters,
  navigateTo: (hash) => { location.hash = hash; },
  eventBus: dataView.eventBus,
  getActiveDataset: () => dataView.eventBus?.getActiveDataset?.() ?? null,
});
const quickPrint = mountQuickPrint({ api, getPrinters: () => state.printers, getDefaultStrategy, toast, onSubmitted: afterSubmit, syncPrinters, onEditLabel: openEditorForPrinter, onAddPrinter: openAddPrinter });
let printers;
const agents = mountAgents({ ...context, onAgentsUpdated: () => { if (state.view === 'printers') printers?.render(); } });
printers = mountPrinters({ ...context, agentNameByEndpoint: agents.agentNameByEndpoint, onEditLabel: openEditorForPrinter });
const jobs = mountJobs({
  ...context,
  onSettingsChanged: (settings) => { state.settings = settings; quickPrint.refreshPool(); },
  onOpenInEditor: (info) => {
    if (info?.route?.hash) { goToEditorRoute(info.route); return; }
    const printer = info?.printerId ? printerById(info.printerId) : null;
    goToEditorRoute(editorRouteForRecovery(info, printer, { recovery: info?.recovery !== false }));
  },
});
const discovery = mountDiscovery({ api, toast, refresh, syncPrinters, openManual: () => printers.openDialog() });

document.addEventListener('click', (event) => {
  const stat = event.target.closest('.stat[data-pivot]');
  if (stat?.dataset.pivot) jobs.showPivot(stat.dataset.pivot);
  const openPrinter = !event.target.closest('.issue-host') && event.target.closest('[data-open-printer]');
  if (openPrinter) { openPrinterDetail(openPrinter.dataset.openPrinter); return; }
  const button = event.target.closest('[data-action]');
  if (!button || button.disabled) return;
  if (button.dataset.action === 'new-label') {
    goToEditorRoute(editorRouteForNewLabel(state.printers));
  }
  if (button.dataset.action === 'add-printer') printers.openDialog();
  if (button.dataset.action === 'add-agent') agents.openAddDialog();
  if (button.dataset.action === 'find-printers') discovery.open().catch((error) => pageError(error.message));
  if (button.dataset.action === 'model-table') printers.openModelTable();
  if (button.dataset.action === 'supply-table') printers.openSupplyTable();
});
let helpDialog = null;
function openHelpDialog() {
  if (!helpDialog) {
    helpDialog = document.createElement('dialog');
    helpDialog.id = 'help-dialog';
    helpDialog.addEventListener('click', (event) => { if (event.target.closest('[data-close-dialog]')) helpDialog.close(); });
    document.body.append(helpDialog);
  }
  const version = state.overview?.version;
  helpDialog.innerHTML = `<div class="dialog-head"><h2>使用说明</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'data-close-dialog' })}</div>
    <ul class="help-list">${HELP_ITEMS.map(([title, desc]) => `<li><strong>${esc(title)}</strong>：${esc(desc)}</li>`).join('')}</ul>
    ${version ? `<p class="sub help-version">版本 ${esc(version)}</p>` : ''}`;
  helpDialog.showModal();
}
$('help-button').onclick = openHelpDialog;
$('sync-all').onclick = () => syncPrinters().catch((error) => pageError(error.message));
$('menu-toggle').onclick = () => { const open = $('rail').classList.toggle('open'); $('menu-toggle').setAttribute('aria-expanded', String(open)); };
$('account-button').onclick = () => showMenu($('account-button'), [
  ...(state.overview?.version ? [{ label: `版本 ${state.overview.version}`, disabled: true, run: () => {} }, '-'] : []),
  { label: '退出登录', icon: 'signout', run: logout },
]);
let searchFetchTimer = 0, searchFetchSeq = 0;
function closeSearchPopover() {
  clearTimeout(searchFetchTimer);
  const box = $('global-search-results');
  if (box) { box.hidden = true; box.replaceChildren(); }
}
function renderSearchPopover(query, remoteJobs = null) {
  const box = $('global-search-results');
  if (!box || !query) { closeSearchPopover(); return; }
  const matchedPrinters = state.printers.filter((p) => matchPrinter(p, query));
  const localJobs = (state.overview?.jobs || []).filter((j) => matchJob(j, query, printerById));
  const matchedJobs = remoteJobs ?? localJobs;
  const parts = [];
  if (matchedPrinters.length) {
    parts.push('<div class="search-group">设备</div>');
    for (const p of matchedPrinters.slice(0, 5)) {
      parts.push(`<button type="button" class="search-item" data-search-printer="${esc(p.id)}"><span class="search-item-main"><strong>${esc(p.name)}</strong><span class="sub">${esc(p.model)}${p.location ? ` · ${esc(p.location)}` : ''}</span></span>${printerStatusBadge(p)}</button>`);
    }
    if (matchedPrinters.length > 5) parts.push(`<button type="button" class="search-more" data-search-view="printers">查看全部 ${count(matchedPrinters.length)} 台匹配设备</button>`);
  }
  if (matchedJobs.length) {
    parts.push('<div class="search-group">任务</div>');
    for (const j of matchedJobs.slice(0, 5)) {
      parts.push(`<button type="button" class="search-item" data-search-job="${esc(j.id)}"><span class="search-item-main"><strong>${esc(j.name)}</strong><span class="sub">${esc(printerById(j.printer_id)?.name || '已删除设备')} · ${esc(formatDate(j.created_at))}</span></span>${statusBadge(j.status, true)}</button>`);
    }
    parts.push('<button type="button" class="search-more" data-search-view="jobs">在任务页查看全部结果</button>');
  }
  if (!parts.length) {
    parts.push('<div class="search-empty">无匹配设备或任务</div>');
  }
  box.innerHTML = parts.join('');
  box.hidden = false;
}
function updateGlobalSearch() {
  state.search = $('global-search').value.trim().toLowerCase();
  if (state.view === 'printers') { closeSearchPopover(); printers.render(); agents.render(); return; }
  if (state.view === 'jobs') { closeSearchPopover(); jobs.searchChanged(); return; }
  if (!state.search) { closeSearchPopover(); return; }
  const q = state.search;
  renderSearchPopover(q);
  clearTimeout(searchFetchTimer);
  const seq = ++searchFetchSeq;
  searchFetchTimer = setTimeout(async () => {
    try {
      const res = await api(`/api/jobs?limit=5&q=${encodeURIComponent(q)}`);
      if (seq !== searchFetchSeq || state.search !== q || state.view === 'printers' || state.view === 'jobs') return;
      renderSearchPopover(q, res?.items || []);
    } catch { /* keep local results on transient error */ }
  }, 180);
}
$('global-search').addEventListener('input', updateGlobalSearch);
$('global-search').addEventListener('focus', () => {
  if (state.search && state.view !== 'printers' && state.view !== 'jobs') updateGlobalSearch();
});
$('global-search').addEventListener('keydown', (event) => {
  if (event.key === 'Escape') {
    const box = $('global-search-results');
    if (box && !box.hidden) { event.preventDefault(); closeSearchPopover(); }
    else if ($('global-search').value) { event.preventDefault(); $('global-search').value = ''; updateGlobalSearch(); }
  }
});
$('global-search-results')?.addEventListener('click', (event) => {
  const printerBtn = event.target.closest('[data-search-printer]');
  if (printerBtn) {
    const id = printerBtn.dataset.searchPrinter;
    closeSearchPopover();
    openPrinterDetail(id);
    return;
  }
  const jobBtn = event.target.closest('[data-search-job]');
  if (jobBtn) {
    closeSearchPopover();
    jobs.showPivot('');
    if (state.view === 'jobs') jobs.searchChanged();
    else location.hash = 'jobs';
    return;
  }
  const viewBtn = event.target.closest('[data-search-view]');
  if (viewBtn) {
    const target = viewBtn.dataset.searchView;
    closeSearchPopover();
    if (target === 'jobs') jobs.showPivot('');
    location.hash = target;
  }
});
document.addEventListener('pointerdown', (event) => {
  if (!event.target.closest?.('.suite-search')) closeSearchPopover();
});
let pendingPrinterPanelId = null;
let pendingPrinterAdd = false;
function openPrinterDetail(id) {
  if (!id) return;
  if (state.view === 'printers') { printers.openPanel?.(id); return; }
  pendingPrinterPanelId = id;
  location.hash = 'printers';
}
function openAddPrinter() {
  if (state.view === 'printers') { printers.openDialog(); return; }
  pendingPrinterAdd = true;
  location.hash = 'printers';
}
window.addEventListener('beforeunload', (event) => { if (quickPrint.hasPending() || dataView.hasUnsaved() || unifiedEditor.hasPending() || unifiedEditor.hasUnsaved()) { event.preventDefault(); event.returnValue = ''; } });
setInterval(() => { if (state.authenticated && !document.hidden && !document.querySelector('dialog[open]') && !quickPrint.hasPending()) refresh(); }, 5000);

function decorate() {
  const tile = document.querySelector('.brand-tile');
  if (tile) tile.innerHTML = icon('label');
  resetTokenVisibility();
  $('menu-toggle').innerHTML = icon('waffle');
  $('sync-all').innerHTML = `${icon('sync')}<span>同步</span>`;
  $('help-button').innerHTML = icon('help'); $('help-button').dataset.tip = '使用说明';
  $('overview-actions').innerHTML = `${command({ icon: 'add', text: '新建标签', attrs: 'data-action="new-label"', className: 'primary' })}<a class="cmd" href="#compose">${icon('bolt')}<span>快速打印</span></a>${command({ icon: 'search', text: '查找设备', attrs: 'data-action="find-printers"' })}`;
  for (const link of document.querySelectorAll('.rail [data-icon]')) link.insertAdjacentHTML('afterbegin', icon(link.dataset.icon));
  for (const mark of document.querySelectorAll('.info:empty')) mark.innerHTML = icon('info');
}
decorate(); initTooltips(); initMenus(); initArtSelects(); initIssuePopovers();
restoreSession();
