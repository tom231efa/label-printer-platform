import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canOpenRecovery,
  isJobHandled,
  openRecoveryDialog,
  recoveryTagsHtml,
} from '../web/job-recovery.js';
import { mountJobs } from '../web/app-jobs.js';

function createDialogDom({ onAskDialog } = {}) {
  const unesc = (s) => String(s)
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'")
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&amp;', '&');

  class MockNode {
    constructor(tag = 'DIV') {
      this.tagName = tag.toUpperCase();
      this.id = '';
      this.className = '';
      this.attrs = new Map();
      this.style = {};
      this.children = [];
      this.parentElement = null;
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this.open = false;
      this.returnValue = '';
      this.value = '';
      this.type = '';
      this.name = '';
      this.min = '';
      this.max = '';
      this.step = '';
      this._text = '';
      this._html = '';
      this._listeners = [];
      const self = this;
      this.dataset = new Proxy({}, {
        get(_, prop) {
          if (typeof prop !== 'string') return undefined;
          return self.attrs.get(`data-${prop.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`);
        },
        set(_, prop, val) {
          self.attrs.set(`data-${String(prop).replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`, String(val));
          return true;
        },
      });
      this.classList = {
        toggle(name, force) {
          const parts = new Set(self.className.split(/\s+/).filter(Boolean));
          const next = force === undefined ? !parts.has(name) : Boolean(force);
          if (next) parts.add(name); else parts.delete(name);
          self.className = [...parts].join(' ');
          return next;
        },
        contains(name) { return self.className.split(/\s+/).includes(name); },
        add(name) { this.toggle(name, true); },
        remove(name) { this.toggle(name, false); },
      };
    }
    setAttribute(name, value) {
      const str = unesc(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'type') this.type = str;
      if (name === 'name') this.name = str;
      if (name === 'value') this.value = str;
      if (name === 'min') this.min = str;
      if (name === 'max') this.max = str;
      if (name === 'step') this.step = str;
      if (name === 'open') this.open = true;
      if (name === 'disabled') this.disabled = true;
      if (name === 'checked') this.checked = true;
      if (name === 'hidden') this.hidden = true;
    }
    getAttribute(name) {
      if (name === 'id' && this.id) return this.id;
      if (name === 'class' && this.className) return this.className;
      return this.attrs.has(name) ? this.attrs.get(name) : null;
    }
    removeAttribute(name) {
      this.attrs.delete(name);
      if (name === 'open') this.open = false;
      if (name === 'disabled') this.disabled = false;
      if (name === 'checked') this.checked = false;
      if (name === 'hidden') this.hidden = false;
    }
    append(...nodes) {
      for (const n of nodes) {
        if (typeof n === 'string') continue;
        if (n.parentElement) n.remove();
        n.parentElement = this;
        this.children.push(n);
      }
    }
    replaceChildren(...nodes) {
      for (const c of this.children) c.parentElement = null;
      this.children = [];
      this.append(...nodes);
    }
    remove() {
      if (!this.parentElement) return;
      const idx = this.parentElement.children.indexOf(this);
      if (idx >= 0) this.parentElement.children.splice(idx, 1);
      this.parentElement = null;
    }
    showModal() {
      this.open = true;
      if (this.classList.contains('ask-dialog') && onAskDialog) {
        queueMicrotask(() => onAskDialog(this));
      }
    }
    close(returnValue) {
      if (returnValue !== undefined) this.returnValue = String(returnValue);
      this.open = false;
      this.dispatchEvent({ type: 'close', bubbles: false });
    }
    click() {
      if (this.disabled) return;
      this.dispatchEvent({ type: 'click', bubbles: true });
    }
    addEventListener(type, fn, opts) {
      this._listeners.push({ type, fn, capture: typeof opts === 'boolean' ? opts : Boolean(opts?.capture) });
    }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn));
    }
    dispatchEvent(event) {
      const ev = {
        bubbles: true, cancelable: true, defaultPrevented: false, propagationStopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.propagationStopped = true; },
        ...event, target: event.target || this,
      };
      const path = [];
      let cur = this;
      while (cur) { path.push(cur); cur = cur.parentElement; }
      path.push(doc);
      for (let i = 0; i < path.length; i++) {
        if (ev.propagationStopped) break;
        if (i > 0 && !ev.bubbles) break;
        const n = path[i];
        ev.currentTarget = n;
        const propHandler = n[`on${ev.type}`];
        if (typeof propHandler === 'function') propHandler(ev);
        for (const entry of [...(n._listeners || [])]) {
          if (entry.type === ev.type && !entry.capture) entry.fn(ev);
        }
      }
      return !ev.defaultPrevented;
    }
    matches(selector) { return selector.split(',').some((p) => matchSel(this, p.trim())); }
    closest(selector) { let cur = this; while (cur) { if (cur.matches(selector)) return cur; cur = cur.parentElement; } return null; }
    querySelectorAll(selector) {
      const out = [];
      const walk = (n) => { for (const c of n.children) { if (c.matches(selector)) out.push(c); walk(c); } };
      walk(this);
      return out;
    }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    set textContent(v) { this._text = String(v ?? ''); }
    get textContent() {
      return this.children.length ? `${this._text}${this.children.map((c) => c.textContent).join('')}` : this._text;
    }
    set innerHTML(html) {
      this._html = String(html);
      this._text = '';
      this.replaceChildren(...parseHtml(this._html, (t) => new MockNode(t)));
    }
    get innerHTML() { return this._html; }
  }

  function matchSel(el, sel) {
    if (!sel) return false;
    const tokens = sel.match(/#[A-Za-z0-9_-]+|\.[A-Za-z0-9_-]+|\[[^\]]+\]|[a-zA-Z0-9_-]+/g) || [];
    for (const token of tokens) {
      if (token.startsWith('#')) { if (el.id !== token.slice(1)) return false; }
      else if (token.startsWith('.')) { if (!el.classList.contains(token.slice(1))) return false; }
      else if (token.startsWith('[')) {
        const inner = token.slice(1, -1), eq = inner.indexOf('=');
        if (eq < 0) { if (inner === 'open' ? !el.open : el.getAttribute(inner) === null) return false; }
        else {
          const k = inner.slice(0, eq), v = inner.slice(eq + 1).replace(/^["']|["']$/g, '');
          if (el.getAttribute(k) !== v) return false;
        }
      } else if (el.tagName !== token.toUpperCase()) return false;
    }
    return true;
  }

  const VOID = new Set(['input', 'br', 'hr', 'img', 'meta', 'link']);
  function parseHtml(html, make) {
    const clean = html.replace(/<svg\b([^>]*)>[\s\S]*?<\/svg>/gi, '<svg$1></svg>');
    const root = { children: [] }, stack = [root];
    const re = /<\/([a-zA-Z0-9-]+)>|<([a-zA-Z0-9-]+)([^>]*?)(\/?)>/g;
    let last = 0;
    for (let m = re.exec(clean); m; m = re.exec(clean)) {
      const text = clean.slice(last, m.index);
      if (text && stack.length > 1) stack.at(-1)._text += unesc(text);
      last = re.lastIndex;
      if (m[1]) {
        const closeTag = m[1].toUpperCase();
        for (let i = stack.length - 1; i >= 1; i--) { if (stack[i].tagName === closeTag) { stack.length = i; break; } }
        continue;
      }
      const tag = m[2].toLowerCase(), attrs = m[3] || '', selfClose = m[4] === '/' || VOID.has(tag);
      const node = make(tag);
      const attrRe = /([a-zA-Z0-9:_-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g;
      for (let am = attrRe.exec(attrs); am; am = attrRe.exec(attrs)) node.setAttribute(am[1], am[2] ?? am[3] ?? am[4] ?? '');
      const parent = stack.at(-1);
      if (parent !== root) node.parentElement = parent;
      parent.children.push(node);
      if (!selfClose) stack.push(node);
    }
    return root.children;
  }

  const doc = {
    body: null,
    activeElement: null,
    _listeners: [],
    createElement: (tag) => new MockNode(tag),
    addEventListener(type, fn) { this._listeners.push({ type, fn }); },
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); },
    getElementById(id) { return doc.body.querySelector(`#${id}`); },
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
    querySelector: (sel) => doc.body.querySelector(sel),
  };
  doc.body = new MockNode('BODY');
  return doc;
}

async function withMockDom(opts, fn) {
  const prevDoc = globalThis.document;
  const doc = createDialogDom(opts);
  globalThis.document = doc;
  try {
    return await fn(doc);
  } finally {
    globalThis.document = prevDoc;
  }
}

async function flush() {
  for (let i = 0; i < 6; i++) await new Promise((resolve) => setTimeout(resolve, 0));
}

function makeAllConfirmedOptions(status = 'needs_review') {
  return {
    job: { id: 'job-2of2', name: '资产标签', status, detail: '释放占用失败', copies: 2, native: { source_pages: 1, output_pages: 2, settings: { reverse_order: false, collate: false } } },
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 2,
    confirmed_pages: 2,
    confirmed_known: true,
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 2,
    strategy: 'model_and_media',
    batch: null,
    source_ref: { draft_id: 'draft-1', template_id: null, source_kind: 'editor' },
    original_printer: { printer_id: 'p1', name: 'A机', model: 'LW-Z5000', can_retry: true, reasons: [], target_fingerprint: 'fp1' },
    candidates: [
      { printer_id: 'p2', name: 'B机', model: 'LW-Z5000', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 0, reasons: [], target_fingerprint: 'fp2', media_signature: 'ms2' },
      { printer_id: 'p3', name: 'C机', model: 'PT-P950NW', eligible: false, needs_rerender: true, reuse_mode: 'needs_rerender', queue_pages: 0, reasons: ['需回编辑页重新生成'], target_fingerprint: 'fp3', media_signature: 'ms3' },
    ],
  };
}

test('F3: 已全部确认出纸（2/2）时默认动作为已打印/放弃，不预填末张且主动补打需明确确认', async () => {
  const confirms = [];
  const calls = [];
  await withMockDom({
    onAskDialog(dlg) {
      confirms.push({
        title: dlg.querySelector('h2')?.textContent || '',
        message: dlg.querySelector('p')?.textContent || '',
        confirmBtn: dlg.querySelector('button[value="yes"]')?.textContent || '',
        danger: dlg.querySelector('button[value="yes"]')?.classList.contains('danger-fill') || false,
      });
      dlg.close('yes');
    },
  }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      calls.push({ path, method, body });
      if (method === 'GET') return makeAllConfirmedOptions('needs_review');
      return { ok: true };
    };
    await openRecoveryDialog({ api, job: { id: 'job-2of2' }, onDone: () => {}, toast: () => {} });

    const dialog = doc.querySelector('dialog');
    const startInput = dialog.querySelector('#rec-start-page');
    const retryBtn = dialog.querySelector('[data-rec-action="retry"]');
    const switchBtn = dialog.querySelector('[data-rec-action="switch_printer"]');
    const markBtn = dialog.querySelector('[data-rec-action="mark_completed"]');
    const openEdBtn = dialog.querySelector('[data-rec-open-editor]');

    // Must NOT prefill 2; default primary action must be "已打印".
    assert.equal(startInput.value, '', 'should not prefill last page when all pages are confirmed');
    assert.equal(markBtn.classList.contains('primary'), true, 'mark_completed should be primary');
    assert.equal(retryBtn.classList.contains('primary'), false, 'retry must not be primary when all confirmed');
    assert.equal(switchBtn.classList.contains('primary'), false, 'switch_printer must not be primary when all confirmed');
    assert.equal(retryBtn.disabled, true, 'retry should stay disabled until user enters a start page');
    assert.equal(switchBtn.disabled, true, 'switch_printer should stay disabled until user enters a start page');
    assert.equal(openEdBtn.disabled, true, 'open-in-editor should stay disabled until user enters a start page');

    // User actively types start page "2" to reprint last page -> buttons enable and confirmation warns about reprinting.
    startInput.value = '2';
    startInput.dispatchEvent({ type: 'input', bubbles: true });
    assert.equal(retryBtn.disabled, false, 'retry should enable after user enters explicit start page');
    assert.equal(switchBtn.disabled, false, 'switch_printer should enable after user enters explicit start page');
    assert.equal(openEdBtn.disabled, false, 'open-in-editor should enable after user enters explicit start page');

    retryBtn.click();
    await flush();
    assert.equal(confirms.length, 1);
    assert.match(confirms[0].title, /补打/);
    assert.equal(confirms[0].danger, true, 'reprinting confirmed pages requires explicit danger confirmation');
    const post = calls.find((c) => c.method === 'POST');
    assert.equal(post.body.action, 'retry');
    assert.equal(post.body.resume_from_page, 2);
  });

  // Failed status with 2/2 confirmed: primary action is "放弃", and abandoning with blank start page sends confirmed_pages = 2 (NOT 1).
  const failCalls = [];
  await withMockDom({
    onAskDialog(dlg) { dlg.close('yes'); },
  }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      failCalls.push({ path, method, body });
      if (method === 'GET') return makeAllConfirmedOptions('failed');
      return { ok: true };
    };
    await openRecoveryDialog({ api, job: { id: 'job-2of2' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    const abandonBtn = dialog.querySelector('[data-rec-action="abandon"]');
    assert.equal(dialog.querySelector('#rec-start-page').value, '');
    assert.equal(abandonBtn.classList.contains('primary'), true, 'abandon should be primary when status is failed and all pages confirmed');
    assert.equal(dialog.querySelector('[data-rec-action="mark_completed"]'), null);
    abandonBtn.click();
    await flush();
    const post = failCalls.find((c) => c.method === 'POST');
    assert.equal(post.body.action, 'abandon');
    assert.equal(post.body.confirmed_pages, 2, 'abandoning 2/2 confirmed job must record 2 confirmed pages, not 1');
  });
});

function makePartialOptions() {
  return {
    job: { id: 'job-partial', name: '箱贴', status: 'needs_review', detail: '网络超时', copies: 5, native: { source_pages: 5, output_pages: 5, settings: { reverse_order: false, collate: false } } },
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 5,
    confirmed_pages: 1,
    confirmed_known: true,
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 5,
    strategy: 'model_and_media',
    batch: null,
    source_ref: null,
    original_printer: { printer_id: 'p1', name: 'A机', model: 'LW-Z5000', can_retry: true, reasons: [], target_fingerprint: 'fp1' },
    candidates: [
      { printer_id: 'p2', name: 'B机', model: 'LW-Z5000', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 0, reasons: [], target_fingerprint: 'fp2', media_signature: 'ms2' },
      { printer_id: 'p3', name: 'C机', model: 'LW-Z5000', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 1, reasons: [], target_fingerprint: 'fp3', media_signature: 'ms3' },
    ],
  };
}

test('F4: 提交失败后保留用户输入的起点、备注与所选设备，同次重试复用原请求体和请求号，修改后生成新请求号', async () => {
  const posts = [];
  let failNext = true;
  await withMockDom({
    onAskDialog(dlg) { dlg.close('yes'); },
  }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') return makePartialOptions();
      posts.push({ path, body: structuredClone(body) });
      if (failNext) {
        failNext = false;
        throw new Error('网络中断，请检查任务页');
      }
      return { ok: true };
    };
    await openRecoveryDialog({ api, job: { id: 'job-partial' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');

    // User changes start page from default 2 -> 4, enters note, selects second candidate printer p3.
    const startInput = dialog.querySelector('#rec-start-page');
    const noteInput = dialog.querySelector('#rec-note');
    startInput.value = '4';
    startInput.dispatchEvent({ type: 'input', bubbles: true });
    noteInput.value = '换带后从第4张补打';
    noteInput.dispatchEvent({ type: 'input', bubbles: true });
    const radioP3 = dialog.querySelector('input[name="rec-target"][value="p3"]');
    radioP3.checked = true;
    radioP3.dispatchEvent({ type: 'change', bubbles: true });

    // First submit fails (network error).
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 1);
    assert.equal(dialog.open, true, 'dialog should remain open after failure');
    assert.equal(dialog.querySelector('[data-rec-error]').textContent, '网络中断，请检查任务页');

    // After error re-render, user inputs and selected target printer MUST be preserved!
    assert.equal(dialog.querySelector('#rec-start-page').value, '4', 'start page must not reset to default 2');
    assert.equal(dialog.querySelector('#rec-note').value, '换带后从第4张补打', 'note must be preserved after failure');
    assert.equal(dialog.querySelector('input[name="rec-target"][value="p3"]').checked, true, 'selected target printer must be preserved');
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').dataset.recPending, 'true', 'failed action should stay marked pending');

    // Clicking the same action again without changing inputs MUST reuse exact body and idempotency_key.
    failNext = true;
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 2);
    assert.deepEqual(posts[1], posts[0], 'retrying unconfirmed submit must send identical path, body, and idempotency_key');

    // Changing start page starts a new operation with a fresh idempotency_key and clears pending marker.
    const startAfter = dialog.querySelector('#rec-start-page');
    startAfter.value = '5';
    startAfter.dispatchEvent({ type: 'input', bubbles: true });
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').dataset.recPending, undefined);
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 3);
    assert.equal(posts[2].body.resume_from_page, 5);
    assert.equal(posts[2].body.confirmed_pages, 4);
    assert.equal(posts[2].body.note, '换带后从第4张补打');
    assert.notEqual(posts[2].body.idempotency_key, posts[0].body.idempotency_key, 'changing range must generate a new idempotency_key');
  });
});

function deferred() {
  let resolve, reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

test('F5: 记录页翻页时迟到的旧响应不能覆盖当前页表格、页码或 ETag 缓存', async () => {
  await withMockDom({}, async (doc) => {
    for (const id of ['job-pivot', 'job-actions', 'job-total', 'job-list', 'job-pager', 'audit-list', 'audit-pager']) {
      const el = doc.createElement('div');
      el.id = id;
      doc.body.append(el);
    }
    const pending = [];
    const seenRequests = [];
    const apiIfChanged = (path, etag) => {
      seenRequests.push({ path, etag });
      const d = deferred();
      pending.push({ path, etag, ...d });
      return d.promise;
    };
    const jobs = mountJobs({
      api: async () => ({}),
      apiIfChanged,
      state: { printers: [], settings: { scheduling_strategy: 'model_and_media' } },
      toast: () => {},
      printerById: () => null,
      refresh: async () => {},
      syncPrinters: async () => [],
      pageError: () => {},
      onSettingsChanged: () => {},
      onOpenInEditor: () => {},
    });

    // Request 1: audit page 1 (offset=0), keep in flight.
    const req1 = jobs.loadAudit();
    assert.equal(pending.length, 1);
    assert.equal(pending[0].path, '/api/audit?limit=20&offset=0');

    // Render page 1's pager so we can click next-page, or simulate user clicking next page while req1 is still pending.
    doc.getElementById('audit-pager').innerHTML = '<button type="button" data-page="audit-next">下一页</button>';
    doc.querySelector('[data-page="audit-next"]').click();
    assert.equal(pending.length, 2);
    assert.equal(pending[1].path, '/api/audit?limit=20&offset=20');

    // Page 2 (offset=20) arrives FIRST.
    pending[1].resolve({
      unchanged: false,
      etag: 'W/"audit-page-2"',
      data: {
        total: 40,
        items: [{ seq: 21, action: 'job.created', subject: 'PAGE-2-ROW', detail: '第二页数据', at: 1700000020 }],
      },
    });
    await flush();
    assert.match(doc.getElementById('audit-list').innerHTML, /PAGE-2-ROW/);
    assert.match(doc.getElementById('audit-pager').textContent, /21–40 \/ 40/);

    // Page 1 (offset=0) arrives LATE.
    pending[0].resolve({
      unchanged: false,
      etag: 'W/"audit-page-1"',
      data: {
        total: 40,
        items: [{ seq: 1, action: 'job.created', subject: 'STALE-PAGE-1-ROW', detail: '旧第一页数据', at: 1700000001 }],
      },
    });
    await req1;
    await flush();

    // Table and pager MUST still show page 2, NOT be overwritten by stale page 1.
    assert.match(doc.getElementById('audit-list').innerHTML, /PAGE-2-ROW/, 'stale response must not overwrite page 2 table');
    assert.doesNotMatch(doc.getElementById('audit-list').innerHTML, /STALE-PAGE-1-ROW/, 'stale page 1 row must not appear');
    assert.match(doc.getElementById('audit-pager').textContent, /21–40 \/ 40/);

    // Subsequent poll on page 2 MUST still send page 2 ETag (stale page 1 must not clobber auditCache).
    const req3 = jobs.loadAudit();
    assert.equal(seenRequests[2].path, '/api/audit?limit=20&offset=20');
    assert.equal(seenRequests[2].etag, 'W/"audit-page-2"', 'stale response must not overwrite audit ETag cache');
    pending[2].resolve({ unchanged: true, etag: 'W/"audit-page-2"', data: null });
    await req3;
  });
});

test('F6: 已处理的非原生失败任务不再显示处理入口，旧库审计痕迹按 already_handled 禁用操作', async () => {
  // Generic (IPP/RAW) failed job with top-level job.recovery.handled_action.
  const retriedGeneric = {
    id: 'ipp-1',
    status: 'failed',
    native: null,
    recovery: { handled_action: 'retry', handled_at: 1700000100, continuation_job_id: 'ipp-2' },
  };
  assert.equal(isJobHandled(retriedGeneric), true, 'generic retried job must be recognized as handled');
  assert.equal(canOpenRecovery(retriedGeneric), false, 'generic retried job must not show recovery entry');
  assert.match(recoveryTagsHtml(retriedGeneric), /已重试/);

  const abandonedGeneric = {
    id: 'raw-1',
    status: 'failed',
    native: null,
    recovery: { handled_action: 'abandon', handled_at: 1700000101 },
  };
  assert.equal(isJobHandled(abandonedGeneric), true);
  assert.equal(canOpenRecovery(abandonedGeneric), false);
  assert.match(recoveryTagsHtml(abandonedGeneric), /已放弃/);

  // Continuation of a generic job renders provenance tag.
  const continuedGeneric = {
    id: 'ipp-2',
    status: 'completed',
    native: null,
    recovery: { resumed_from_job_id: 'ipp-1', resumed_from_page: 1, mode: 'retry' },
  };
  assert.equal(isJobHandled(continuedGeneric), false);
  assert.match(recoveryTagsHtml(continuedGeneric), /重试续打/);

  // Unhandled generic failed job can still be opened for recovery.
  const unhandledGeneric = { id: 'ipp-3', status: 'failed', native: null, recovery: null };
  assert.equal(isJobHandled(unhandledGeneric), false);
  assert.equal(canOpenRecovery(unhandledGeneric), true);

  // Legacy DB generic failed job: no job.recovery, but GET /recovery returns already_handled: true.
  const legacyOpts = {
    job: { id: 'legacy-1', name: '旧通用任务', status: 'failed', detail: 'IPP 失败', copies: 1, native: null, recovery: null },
    can_recover: false,
    already_handled: true,
    is_native: false,
    total_pages: 1,
    confirmed_pages: 0,
    confirmed_known: false,
    default_resume_page: 1,
    page_start_global: 1,
    page_end_global: 1,
    strategy: 'model_and_media',
    batch: null,
    source_ref: null,
    original_printer: { printer_id: 'p-ipp', name: 'IPP机', model: 'Generic', can_retry: true, reasons: [], target_fingerprint: 'fp' },
    candidates: [],
  };
  assert.equal(isJobHandled(legacyOpts.job, legacyOpts), true, 'already_handled from recovery options must mark job handled');
  assert.equal(canOpenRecovery(legacyOpts.job, legacyOpts), false);
  assert.match(recoveryTagsHtml(legacyOpts.job, legacyOpts), /已处理/);

  const postCalls = [];
  await withMockDom({ onAskDialog(dlg) { dlg.close('yes'); } }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') return legacyOpts;
      postCalls.push({ path, method, body });
      return { ok: true };
    };
    await openRecoveryDialog({ api, job: legacyOpts.job, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    assert.match(dialog.querySelector('[data-rec-body]').textContent, /已处理/);
    assert.equal(dialog.querySelector('#rec-start-page').disabled, true);
    assert.equal(dialog.querySelector('#rec-note').disabled, true);
    for (const btn of dialog.querySelectorAll('[data-rec-action]')) {
      assert.equal(btn.disabled, true, `action ${btn.dataset.recAction} must be disabled when already_handled`);
      btn.click();
    }
    await flush();
    assert.equal(postCalls.length, 0, 'no recovery API call may fire when already_handled');
  });
});

test('UF-24: 断切续打弹窗术语与编辑器一致、单主按钮靠右且不可重试说明去重压缩至 20 字内', async () => {
  const mod = await import('../web/job-recovery.js');
  assert.equal(typeof mod.formatOriginalPrinterNote, 'function');
  assert.equal(typeof mod.dedupeRecoveryReasons, 'function');

  // Duplicate reasons from status + media validation deduplicate cleanly and stay <= 20 chars
  const note = mod.formatOriginalPrinterNote({
    name: 'PT-P950NW',
    can_retry: false,
    reasons: ['设备未就绪：标签带已用完', '耗材不满足：标签带已用完'],
  });
  assert.equal(note, '不可重试（标签带已用完）');
  assert.ok(note.length <= 20, `non-retryable note too long (${note.length}): ${note}`);
  assert.equal(note.split('标签带已用完').length - 1, 1, 'reason must not repeat');

  const longNote = mod.formatOriginalPrinterNote({
    name: 'PT-P950NW',
    can_retry: false,
    reasons: ['设备未就绪：未检测到已装耗材，请先同步设备后再继续打印'],
  });
  assert.ok(longNote.length <= 20, `long note must clamp to <= 20 chars (${longNote.length}): ${longNote}`);

  // Case 1: Partial job with original printer unavailable (non-retryable) -> switch_printer is sole rightmost primary
  await withMockDom({}, async (doc) => {
    const opts = {
      ...makePartialOptions(),
      original_printer: {
        printer_id: 'p1',
        name: 'A机',
        model: 'PT-P950NW',
        can_retry: false,
        reasons: ['设备未就绪：标签带已用完', '耗材不满足：标签带已用完'],
        target_fingerprint: 'fp1',
      },
    };
    await openRecoveryDialog({ api: async () => opts, job: opts.job, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    assert.equal(dialog.querySelector('h2').textContent, '断切续打');
    const bodyText = dialog.querySelector('[data-rec-body]').textContent;
    assert.match(bodyText, /起始张/);
    assert.doesNotMatch(bodyText, /从第几张继续|补打起始张|换机继续候选/);
    assert.match(bodyText, /换机候选/);
    assert.match(bodyText, /不可重试（标签带已用完）/);

    const buttons = dialog.querySelector('[data-rec-actions]').querySelectorAll('button');
    const labels = buttons.map((b) => b.textContent);
    assert.ok(labels.includes('原机重试'));
    assert.ok(labels.includes('换机继续'));
    assert.ok(labels.includes('放弃剩余'));
    assert.ok(labels.includes('已全部打印'));
    const primaries = buttons.filter((b) => b.classList.contains('primary'));
    assert.equal(primaries.length, 1, 'dialog must have exactly one primary action');
    assert.equal(primaries[0].dataset.recAction, 'switch_printer');
    assert.equal(buttons.at(-1), primaries[0], 'single primary action must sit rightmost (V-15)');
  });

  // Case 2: Partial job with original printer ready -> retry is sole rightmost primary
  await withMockDom({}, async (doc) => {
    const opts = makePartialOptions();
    await openRecoveryDialog({ api: async () => opts, job: opts.job, onDone: () => {}, toast: () => {} });
    const buttons = doc.querySelector('dialog').querySelector('[data-rec-actions]').querySelectorAll('button');
    const primaries = buttons.filter((b) => b.classList.contains('primary'));
    assert.equal(primaries.length, 1);
    assert.equal(primaries[0].dataset.recAction, 'retry');
    assert.equal(buttons.at(-1), primaries[0]);
  });

  // Case 3: All-confirmed needs_review -> mark_completed is sole rightmost primary
  await withMockDom({}, async (doc) => {
    const opts = makeAllConfirmedOptions('needs_review');
    await openRecoveryDialog({ api: async () => opts, job: opts.job, onDone: () => {}, toast: () => {} });
    const buttons = doc.querySelector('dialog').querySelector('[data-rec-actions]').querySelectorAll('button');
    const primaries = buttons.filter((b) => b.classList.contains('primary'));
    assert.equal(primaries.length, 1);
    assert.equal(primaries[0].dataset.recAction, 'mark_completed');
    assert.equal(buttons.at(-1), primaries[0]);
  });
});

test('A-4: 后端确认未发出任何张数时原机重试免二次确认，不确定或已发出的任务保持确认', async () => {
  const makeUnsent = (confirmedUnsent, status = 'failed') => ({
    ...makePartialOptions(),
    job: {
      id: 'job-unsent',
      name: '校验失败任务',
      status,
      detail: '发送前校验失败：未装标签带',
      copies: 2,
      native: { source_pages: 1, output_pages: 2, settings: { reverse_order: false, collate: false } },
    },
    total_pages: 2,
    confirmed_pages: 0,
    confirmed_known: true,
    ...(confirmedUnsent === undefined ? {} : { confirmed_unsent: confirmedUnsent }),
    default_resume_page: 1,
    page_end_global: 2,
  });

  // 1. confirmed_unsent === true: retry submits directly with zero confirm dialogs.
  const unsentConfirms = [];
  const unsentPosts = [];
  await withMockDom({
    onAskDialog(dlg) { unsentConfirms.push(dlg.querySelector('h2')?.textContent || ''); dlg.close('yes'); },
  }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') return makeUnsent(true, 'failed');
      unsentPosts.push({ path, body });
      return { ok: true };
    };
    await openRecoveryDialog({ api, job: { id: 'job-unsent' }, onDone: () => {}, toast: () => {} });
    doc.querySelector('dialog').querySelector('[data-rec-action="retry"]').click();
    await flush();
    assert.equal(unsentConfirms.length, 0, 'confirmed unsent job must not prompt second confirmation on retry');
    assert.equal(unsentPosts.length, 1);
    assert.equal(unsentPosts[0].body.action, 'retry');
    assert.equal(unsentPosts[0].body.resume_from_page, 1);
    assert.equal(unsentPosts[0].body.confirmed_pages, 0);
  });

  // 2. confirmed_unsent === false (uncertain, even with 0 confirmed): retry still prompts confirmation.
  const uncertainConfirms = [];
  await withMockDom({
    onAskDialog(dlg) { uncertainConfirms.push(dlg.querySelector('h2')?.textContent || ''); dlg.close('yes'); },
  }, async (doc) => {
    const api = async (_path, method = 'GET') => (method === 'GET' ? makeUnsent(false, 'needs_review') : { ok: true });
    await openRecoveryDialog({ api, job: { id: 'job-unsent' }, onDone: () => {}, toast: () => {} });
    doc.querySelector('dialog').querySelector('[data-rec-action="retry"]').click();
    await flush();
    assert.equal(uncertainConfirms.length, 1, 'uncertain job must keep retry confirmation');
  });

  // 3. confirmed_unsent omitted (unknown/legacy): retry safely keeps confirmation.
  const legacyConfirms = [];
  await withMockDom({
    onAskDialog(dlg) { legacyConfirms.push(dlg.querySelector('h2')?.textContent || ''); dlg.close('yes'); },
  }, async (doc) => {
    const api = async (_path, method = 'GET') => (method === 'GET' ? makeUnsent(undefined, 'failed') : { ok: true });
    await openRecoveryDialog({ api, job: { id: 'job-unsent' }, onDone: () => {}, toast: () => {} });
    doc.querySelector('dialog').querySelector('[data-rec-action="retry"]').click();
    await flush();
    assert.equal(legacyConfirms.length, 1, 'missing confirmed_unsent must keep retry confirmation');
  });
});
