// Native host adapter for the lazily loaded unified label editor (zero React code).
import { apiErrorMessage } from './app-common.js';
import { buildEditorHash, parseEditorHashParams } from './editor-routing.js';
import { command, confirmBox, esc } from './ui.js';

const UNIFIED_EDITOR_VIEW = 'editor';
const COLOR_REDIRECT_INTENT_TTL_MS = 30_000;
const VALID_HASH_RE = /^[a-z0-9-]+(?:\?[^\s]*)?$/i;
let pendingColorRedirectIntent = null;

function extractHashQuery(hash) {
  const qIndex = String(hash || '').indexOf('?');
  return qIndex >= 0 ? String(hash).slice(qIndex + 1) : '';
}

function consumePendingColorRedirectIntent(query = '') {
  const intent = pendingColorRedirectIntent;
  pendingColorRedirectIntent = null;
  if (!intent || intent.expiresAt < Date.now()) return false;
  return intent.query === String(query || '').replace(/^\?/, '');
}
const VERSIONED_ASSETS_RE = /^\/assets\/([A-Za-z0-9_-]+)(?:\/|$)/;
const STATIC_JSON_PATH_RE = /^\/(?:assets\/[A-Za-z0-9_-]+\/)?[A-Za-z0-9][A-Za-z0-9._-]*\.json$/;
const REDIRECT_CONSUMED_KEYS = new Set([
  'printer',
  'printerId',
  'mode',
  'colorMode',
  'draft',
  'draftId',
  'template',
  'templateId',
  'recovery',
  'recoveryJob',
  'recoveryJobId',
  buildEditorHash.RECOVERY_START_PAGE_PARAM,
  'resumePage',
  'new',
  'unified',
  'legacy_editor',
]);

const RETIRED_EDITOR_QUERY_KEYS = new Set(['legacy_editor', 'unified']);

/** Parses optional `#editor?printer=...&mode=...&draft=...&template=...&recovery=...&resume_page=...&new=1` parameters. */
export function parseUnifiedEditorParams(query = '') {
  return parseEditorHashParams(query);
}

/**
 * Strips retired rollback/transition parameters (`legacy_editor`, `unified`) from an `#editor`
 * query string while preserving all other parameters. Returns `null` when no rewrite is needed.
 */
export function canonicalizeEditorHash(query = '') {
  const raw = String(query || '').replace(/^\?/, '');
  if (!raw) return null;
  const search = new URLSearchParams(raw);
  let hasRetired = false;
  for (const key of RETIRED_EDITOR_QUERY_KEYS) {
    if (search.has(key)) {
      hasRetired = true;
      break;
    }
  }
  if (!hasRetired) return null;
  const parsed = parseEditorHashParams(raw);
  const extraParams = [];
  for (const [key, value] of search.entries()) {
    if (!REDIRECT_CONSUMED_KEYS.has(key)) extraParams.push([key, value]);
  }
  return buildEditorHash('unified', { ...parsed, extraParams });
}

/**
 * Losslessly rewrites a retired `#color-editor` query string (including any `legacy_editor`
 * bookmark parameter) into a canonical `#editor` hash, delegating to `buildEditorHash`.
 */
export function redirectColorEditorHash(query = '') {
  const raw = String(query || '').replace(/^\?/, '');
  if (!raw) {
    const target = buildEditorHash('unified');
    pendingColorRedirectIntent = { query: '', expiresAt: Date.now() + COLOR_REDIRECT_INTENT_TTL_MS };
    return target;
  }
  const parsed = parseEditorHashParams(raw);
  const extraParams = [];
  for (const [key, value] of new URLSearchParams(raw).entries()) {
    if (!REDIRECT_CONSUMED_KEYS.has(key)) extraParams.push([key, value]);
  }
  const target = buildEditorHash('unified', { ...parsed, extraParams });
  if (!parsed.colorMode && !parsed.draftId && !parsed.templateId && !parsed.recoveryJobId) {
    pendingColorRedirectIntent = {
      query: extractHashQuery(target),
      expiresAt: Date.now() + COLOR_REDIRECT_INTENT_TTL_MS,
    };
  } else {
    pendingColorRedirectIntent = null;
  }
  return target;
}

/** Rejects cross-origin or malformed paths before forwarding a request with session credentials. */
export function normalizeSameOriginPath(path) {
  if (typeof path !== 'string' || !path.startsWith('/') || path.startsWith('//') || /[\r\n\0]/.test(path)) {
    throw new Error('请求路径无效');
  }
  return path;
}

/** Normalizes hashes passed to `bridge.navigateTo` so navigation stays within shell views. */
export function normalizeNavigationHash(hash) {
  const trimmed = String(hash || '').trim().replace(/^#+/, '');
  if (!trimmed || !VALID_HASH_RE.test(trimmed)) {
    throw new Error('目标页面无效');
  }
  return `#${trimmed}`;
}

/** Resolves versioned entry module, stylesheet, and static asset prefix relative to this host module. */
export function resolveUnifiedEditorUrls(baseUrl = import.meta.url) {
  const jsUrl = new URL('./color-editor/entry.js', baseUrl);
  const cssUrl = new URL('./color-editor/entry.css', baseUrl);
  const versionMatch = VERSIONED_ASSETS_RE.exec(jsUrl.pathname);
  return {
    js: jsUrl.href,
    css: cssUrl.href,
    staticAssetBasePath: versionMatch ? `/assets/${versionMatch[1]}` : '',
  };
}

function isPlainJsonBody(body) {
  if (body === null || body === undefined || typeof body !== 'object') return false;
  if (typeof FormData !== 'undefined' && body instanceof FormData) return false;
  if (typeof Blob !== 'undefined' && body instanceof Blob) return false;
  if (typeof URLSearchParams !== 'undefined' && body instanceof URLSearchParams) return false;
  if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return false;
  if (typeof ReadableStream !== 'undefined' && body instanceof ReadableStream) return false;
  return true;
}

function prepareRequestInit(options = {}) {
  const method = String(options?.method || 'GET').toUpperCase();
  const headers = new Headers(options?.headers || undefined);
  let body = options?.body;
  if (isPlainJsonBody(body)) {
    body = JSON.stringify(body);
    if (!headers.has('content-type')) headers.set('content-type', 'application/json');
  }
  return {
    method,
    headers,
    body,
    signal: options?.signal,
  };
}

async function parseErrorData(response) {
  try {
    const text = await response.text();
    return text ? JSON.parse(text) : null;
  } catch {
    return null;
  }
}

export function createUnifiedHostBridge({
  sessionFetch,
  getPrinters,
  getDefaultStrategy,
  toast,
  onSubmitted,
  syncPrinters,
  navigateTo,
  confirm = confirmBox,
  eventBus = null,
  getActiveDataset = null,
  staticAssetBasePath = '',
}) {
  async function api(path, options) {
    const target = normalizeSameOriginPath(path);
    const response = await sessionFetch(target, prepareRequestInit(options));
    if (response.status === 204) return null;
    const text = await response.text();
    let data = null;
    let validJson = true;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      validJson = false;
    }
    if (!response.ok) {
      const error = new Error(apiErrorMessage(validJson ? data : null, response.status));
      error.http = response.status;
      if (validJson && data && typeof data === 'object') {
        if (typeof data.error_category === 'string') error.category = data.error_category;
        if (Number.isFinite(data.occurred_at)) error.occurredAt = data.occurred_at;
      }
      throw error;
    }
    if (!validJson) throw new Error('响应格式无效');
    return data;
  }

  async function apiBinary(path, options) {
    const target = normalizeSameOriginPath(path);
    const response = await sessionFetch(target, prepareRequestInit(options));
    if (!response.ok) {
      const data = await parseErrorData(response);
      const error = new Error(apiErrorMessage(data, response.status));
      error.http = response.status;
      if (data && typeof data === 'object') {
        if (typeof data.error_category === 'string') error.category = data.error_category;
        if (Number.isFinite(data.occurred_at)) error.occurredAt = data.occurred_at;
      }
      throw error;
    }
    return response.blob();
  }

  async function fetchStaticText(assetPath) {
    const target = normalizeSameOriginPath(assetPath);
    if (!STATIC_JSON_PATH_RE.test(target) || target.includes('..')) {
      throw new Error('请求路径无效');
    }
    const response = await sessionFetch(target, { method: 'GET' });
    if (!response.ok) {
      const error = new Error(`加载失败 (${response.status})`);
      error.http = response.status;
      throw error;
    }
    return response.text();
  }

  return Object.freeze({
    api,
    apiBinary,
    getPrinters: () => [...(getPrinters() || [])],
    getDefaultStrategy: () => getDefaultStrategy(),
    toast: (message, kind, options) => {
      toast(String(message ?? ''), {
        tone: kind,
        ...(options && typeof options === 'object' ? options : {}),
      });
    },
    onSubmitted: (jobId) => { Promise.resolve(onSubmitted(jobId)).catch(() => {}); },
    syncPrinters: async () => { await syncPrinters(); },
    syncPrinter: async (printerId, options) => {
      await syncPrinters(printerId ? [printerId] : null, { quiet: Boolean(options?.silent) });
    },
    navigateTo: (hash) => { navigateTo(normalizeNavigationHash(hash)); },
    confirm: (opts) => Promise.resolve(confirm(opts)),
    ...(eventBus ? {
      eventBus,
      getSequence: () => eventBus.getSequence?.() ?? null,
      setSequence: (sequence) => { eventBus.setSequence?.(sequence, 'editor'); },
      registerDocumentProvider: (getter) => (
        typeof eventBus.registerDocumentProvider === 'function'
          ? eventBus.registerDocumentProvider('unified-editor', getter)
          : () => {}
      ),
    } : {}),
    ...(typeof getActiveDataset === 'function' ? { getActiveDataset } : {}),
    staticAssetBasePath,
    fetchStaticText,
  });
}

function defaultEnsureStylesheet(href, doc) {
  const existing = doc.head.querySelector('link[rel="stylesheet"][data-color-editor-css]');
  if (existing && existing.getAttribute('href') === href) {
    if (existing.dataset.loaded === 'true') return Promise.resolve();
    if (existing.dataset.loading === 'true') {
      return new Promise((resolve, reject) => {
        existing.addEventListener('load', () => resolve(), { once: true });
        existing.addEventListener('error', () => reject(new Error('样式加载失败')), { once: true });
      });
    }
  }
  existing?.remove();
  return new Promise((resolve, reject) => {
    const link = doc.createElement('link');
    link.rel = 'stylesheet';
    link.href = href;
    link.dataset.colorEditorCss = 'true';
    link.dataset.loading = 'true';
    link.addEventListener('load', () => {
      link.dataset.loading = 'false';
      link.dataset.loaded = 'true';
      resolve();
    }, { once: true });
    link.addEventListener('error', () => {
      link.remove();
      reject(new Error('样式加载失败'));
    }, { once: true });
    doc.head.append(link);
  });
}

export function mountUnifiedEditorHost({
  sessionFetch,
  getPrinters,
  getDefaultStrategy,
  toast,
  onSubmitted,
  syncPrinters,
  navigateTo = (hash) => { location.hash = hash; },
  confirm = confirmBox,
  eventBus = null,
  getActiveDataset = null,
  container = null,
  doc = typeof document !== 'undefined' ? document : null,
  baseUrl = import.meta.url,
  importEntry = (href) => import(href),
  ensureCss = defaultEnsureStylesheet,
}) {
  const urls = resolveUnifiedEditorUrls(baseUrl);
  const bridge = createUnifiedHostBridge({
    sessionFetch,
    getPrinters,
    getDefaultStrategy,
    toast,
    onSubmitted,
    syncPrinters,
    navigateTo,
    confirm,
    eventBus,
    getActiveDataset,
    staticAssetBasePath: urls.staticAssetBasePath,
  });

  let instance = null;
  let loading = null;
  let active = false;
  let generation = 0;
  let lastParams = {};
  let unregisterDocProvider = null;
  let offSequence = null;

  function detachBusBindings() {
    if (unregisterDocProvider) { unregisterDocProvider(); unregisterDocProvider = null; }
    if (offSequence) { offSequence(); offSequence = null; }
  }

  function attachBusBindings(mounted) {
    detachBusBindings();
    if (!eventBus || !mounted) return;
    if (typeof mounted.getDocument === 'function' && typeof eventBus.registerDocumentProvider === 'function') {
      unregisterDocProvider = eventBus.registerDocumentProvider('unified-editor', () => instance?.getDocument?.() ?? null);
    }
    if (typeof mounted.setSequence === 'function' && typeof eventBus.on === 'function') {
      offSequence = eventBus.on('sequence:changed', (payload) => {
        if (payload?.source === 'editor') return;
        instance?.setSequence?.(payload?.sequence ?? null);
      });
    }
  }

  const resolveContainer = () => container || doc?.getElementById('view-unified-editor') || null;

  function renderLoading(root) {
    if (!root || instance) return;
    root.innerHTML = '<div class="empty"><strong>正在加载编辑器…</strong></div>';
  }

  function renderError(root, message) {
    if (!root || instance) return;
    const text = message || '加载失败，请重试';
    root.innerHTML = `<div class="empty color-editor-status"><strong>${esc(text)}</strong>${command({ icon: 'sync', text: '重试', attrs: 'data-unified-editor-retry', className: 'primary' })}</div>`;
    const button = root.querySelector('[data-unified-editor-retry]');
    if (button) button.onclick = () => { retryMount().catch(() => {}); };
  }

  async function retryMount() {
    if (!active) return;
    const mounted = await ensureMounted();
    if (!mounted) return;
    if (active) mounted.activate?.(lastParams);
    else mounted.deactivate?.();
  }

  async function ensureMounted() {
    if (instance) return instance;
    if (loading) return loading;
    const root = resolveContainer();
    if (!root) throw new Error('编辑器容器不存在');
    const epoch = generation;
    renderLoading(root);

    loading = (async () => {
      const [, mod] = await Promise.all([
        ensureCss(urls.css, doc),
        importEntry(urls.js),
      ]);
      if (typeof mod?.mountUnifiedEditor !== 'function') {
        throw new Error('编辑器入口无效');
      }
      if (epoch !== generation) return null;
      const mounted = mod.mountUnifiedEditor(root, bridge);
      if (epoch !== generation) {
        mounted?.unmount?.();
        return null;
      }
      instance = mounted;
      attachBusBindings(mounted);
      return mounted;
    })()
      .catch((error) => {
        if (epoch === generation && active) {
          renderError(resolveContainer(), '编辑器加载失败');
        }
        throw error;
      })
      .finally(() => {
        loading = null;
      });

    return loading;
  }

  async function activate(view, query = '') {
    if (view !== UNIFIED_EDITOR_VIEW) {
      if (active) {
        active = false;
        instance?.deactivate?.();
      }
      return;
    }
    active = true;
    const parsedParams = parseUnifiedEditorParams(query);
    const preferColorMode = consumePendingColorRedirectIntent(query);
    lastParams = preferColorMode ? { ...parsedParams, preferColorMode: true } : parsedParams;
    const mounted = await ensureMounted();
    if (!mounted) return;
    if (active) mounted.activate?.(lastParams);
    else mounted.deactivate?.();
  }

  function deactivate() {
    if (!active) return;
    active = false;
    instance?.deactivate?.();
  }

  async function preserve() {
    if (!instance || typeof instance.preserve !== 'function') return true;
    try {
      const result = await instance.preserve();
      return result !== false;
    } catch {
      return false;
    }
  }

  function disconnect() {
    generation++;
    active = false;
    loading = null;
    lastParams = {};
    pendingColorRedirectIntent = null;
    detachBusBindings();
    if (instance) {
      const current = instance;
      instance = null;
      try { current.disconnect?.(); } finally {
        try { current.unmount?.(); } catch { /* ignore cleanup error during logout */ }
      }
    }
    const root = resolveContainer();
    if (root) root.replaceChildren();
  }

  return {
    activate,
    deactivate,
    refreshPrinters: () => { instance?.refreshPrinters?.(); },
    printersSynced: () => { instance?.printersSynced?.(); },
    getDocument: () => instance?.getDocument?.() ?? null,
    hasUnsaved: () => Boolean(instance?.hasUnsaved?.()),
    hasPending: () => Boolean(instance?.hasPending?.()),
    preserve,
    disconnect,
    isLoaded: () => Boolean(instance),
  };
}
