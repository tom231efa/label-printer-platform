import test from 'node:test';
import assert from 'node:assert/strict';
import {
  AUTO_ASSIGN_TARGET,
  openRecoveryDialog,
} from '../web/job-recovery.js';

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
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); }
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
        for (const entry of [...(n._listeners || [])]) {
          if (entry.type === ev.type) entry.fn(ev);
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
    _listeners: [],
    createElement: (tag) => new MockNode(tag),
    addEventListener(type, fn) { this._listeners.push({ type, fn }); },
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); },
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

function makeOptions(candidates) {
  return {
    job: { id: 'job-auto-1', name: '资产贴', status: 'needs_review', detail: '缺纸', copies: 6, native: { source_pages: 6, output_pages: 6, settings: { reverse_order: false, collate: false } } },
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 6,
    confirmed_pages: 2,
    confirmed_known: true,
    default_resume_page: 3,
    page_start_global: 1,
    page_end_global: 6,
    strategy: 'width_and_color',
    batch: null,
    source_ref: null,
    original_printer: { printer_id: 'p1', name: 'A机', model: 'PT-P950NW', can_retry: true, reasons: [], target_fingerprint: 'fp1' },
    candidates,
  };
}

test('自动分配 is first, selected by default, shows top eligible name only, and sends auto_assign shape', async () => {
  const posts = [];
  const toasts = [];
  await withMockDom({ onAskDialog(dlg) { dlg.close('yes'); } }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') {
        return makeOptions([
          { printer_id: 'p2', name: 'B机', model: 'PT-P950NW', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 0, reasons: [], target_fingerprint: 'fp2', media_signature: 'ms2' },
          { printer_id: 'p3', name: 'C机', model: 'PT-P900W', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 4, reasons: [], target_fingerprint: 'fp3', media_signature: 'ms3' },
        ]);
      }
      posts.push({ path, body: structuredClone(body) });
      // Server actually chose C机 at execution time (load changed after GET).
      return {
        created: true,
        target_printer_name: 'C机',
        continuation_job: { id: 'cont-1', printer_id: 'p3' },
      };
    };
    await openRecoveryDialog({ api, job: { id: 'job-auto-1' }, onDone: () => {}, toast: (m) => toasts.push(m) });

    const dialog = doc.querySelector('dialog');
    const labels = dialog.querySelectorAll('.recovery-cand');
    const radios = dialog.querySelectorAll('input[name="rec-target"]');
    assert.equal(radios.length, 3);
    assert.equal(radios[0].value, AUTO_ASSIGN_TARGET);
    assert.equal(radios[0].checked, true, '自动分配 must be selected by default');
    assert.equal(radios[1].checked, false);
    assert.equal(labels[0].querySelector('strong').textContent, '自动分配');
    assert.equal(labels[0].querySelector('.sub').textContent, 'B机', 'secondary text must be top printer name only');

    // Submit with default 自动分配.
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();

    assert.equal(posts.length, 1);
    assert.equal(posts[0].path, '/api/jobs/job-auto-1/recover');
    assert.equal(posts[0].body.action, 'switch_printer');
    assert.equal(posts[0].body.auto_assign, true);
    assert.equal(posts[0].body.resume_from_page, 3);
    assert.equal(posts[0].body.confirmed_pages, 2);
    assert.equal(Object.hasOwn(posts[0].body, 'target_printer_id'), false);
    assert.equal(Object.hasOwn(posts[0].body, 'target_fingerprint'), false);
    assert.equal(Object.hasOwn(posts[0].body, 'media_signature'), false);
    assert.equal(toasts[0], '已切至 C机 续打（3–6 张）', 'toast must name the printer actually chosen by server');
  });
});

test('自动分配 is disabled when no candidate is eligible and manual choice keeps existing request shape', async () => {
  // 1. No eligible candidates -> 自动分配 disabled, switch button disabled.
  await withMockDom({}, async (doc) => {
    const api = async () => makeOptions([
      { printer_id: 'p2', name: 'B机', model: 'PT-P950NW', eligible: false, needs_rerender: false, reuse_mode: 'ineligible', queue_pages: 0, reasons: ['设备未就绪'], target_fingerprint: 'fp2', media_signature: 'ms2' },
    ]);
    await openRecoveryDialog({ api, job: { id: 'job-auto-1' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    const autoRadio = dialog.querySelector(`input[name="rec-target"][value="${AUTO_ASSIGN_TARGET}"]`);
    assert.equal(autoRadio.disabled, true);
    assert.equal(autoRadio.checked, false);
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').disabled, true);
  });

  // 2. Manual printer selection sends target_printer_id + target_fingerprint without auto_assign.
  const posts = [];
  await withMockDom({ onAskDialog(dlg) { dlg.close('yes'); } }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') {
        return makeOptions([
          { printer_id: 'p2', name: 'B机', model: 'PT-P950NW', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 0, reasons: [], target_fingerprint: 'fp2', media_signature: 'ms2' },
          { printer_id: 'p3', name: 'C机', model: 'PT-P900W', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 2, reasons: [], target_fingerprint: 'fp3', media_signature: 'ms3' },
        ]);
      }
      posts.push(structuredClone(body));
      return { created: true, target_printer_name: 'C机', continuation_job: { id: 'c2', printer_id: 'p3' } };
    };
    await openRecoveryDialog({ api, job: { id: 'job-auto-1' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    const radioP3 = dialog.querySelector('input[name="rec-target"][value="p3"]');
    radioP3.checked = true;
    radioP3.dispatchEvent({ type: 'change', bubbles: true });
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 1);
    assert.equal(posts[0].action, 'switch_printer');
    assert.equal(posts[0].target_printer_id, 'p3');
    assert.equal(posts[0].target_fingerprint, 'fp3');
    assert.equal(posts[0].media_signature, 'ms3');
    assert.equal(Object.hasOwn(posts[0], 'auto_assign'), false);
  });
});

test('自动分配 selection survives failed submission and reuses idempotency_key until target changes', async () => {
  const posts = [];
  let failTimes = 2;
  await withMockDom({ onAskDialog(dlg) { dlg.close('yes'); } }, async (doc) => {
    const api = async (path, method = 'GET', body) => {
      if (method === 'GET') {
        return makeOptions([
          { printer_id: 'p2', name: 'B机', model: 'PT-P950NW', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 0, reasons: [], target_fingerprint: 'fp2', media_signature: 'ms2' },
          { printer_id: 'p3', name: 'C机', model: 'PT-P900W', eligible: true, needs_rerender: false, reuse_mode: 'same_payload', queue_pages: 1, reasons: [], target_fingerprint: 'fp3', media_signature: 'ms3' },
        ]);
      }
      posts.push(structuredClone(body));
      if (failTimes-- > 0) throw new Error('网络超时');
      return { created: true, target_printer_name: 'C机', continuation_job: { id: 'c3', printer_id: 'p3' } };
    };
    await openRecoveryDialog({ api, job: { id: 'job-auto-1' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');

    // Attempt 1 (auto_assign) fails -> 自动分配 stays checked and pending.
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 1);
    assert.equal(dialog.querySelector(`input[name="rec-target"][value="${AUTO_ASSIGN_TARGET}"]`).checked, true);
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').dataset.recPending, 'true');

    // Attempt 2 (retry auto_assign) reuses exact body and idempotency_key.
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 2);
    assert.deepEqual(posts[1], posts[0]);

    // Switching from 自动分配 to manual p3 clears pending and generates a fresh idempotency_key.
    const radioP3 = dialog.querySelector('input[name="rec-target"][value="p3"]');
    radioP3.checked = true;
    radioP3.dispatchEvent({ type: 'change', bubbles: true });
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').dataset.recPending, undefined);
    dialog.querySelector('[data-rec-action="switch_printer"]').click();
    await flush();
    assert.equal(posts.length, 3);
    assert.equal(posts[2].target_printer_id, 'p3');
    assert.notEqual(posts[2].idempotency_key, posts[0].idempotency_key);
  });
});
