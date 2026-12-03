// Tests for Blocker 2 cut-change confirmation and Should-Fix 3 stale start-page response guard
// in `web/job-recovery.js` (zero-dependency DOM harness matching tests/r3c-recovery-start-page.test.mjs).
import assert from 'node:assert/strict';
import test from 'node:test';
import { openRecoveryDialog } from '../web/job-recovery.js';

function createDialogDom({ onConfirmDialog } = {}) {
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
      if (this.querySelector('[data-ask-cancel]') && onConfirmDialog) {
        queueMicrotask(() => onConfirmDialog(this));
      }
    }
    close(val) {
      if (val !== undefined) this.returnValue = val;
      this.open = false;
      this.dispatchEvent({ type: 'close', bubbles: false });
    }
    click() {
      this.dispatchEvent({ type: 'click', bubbles: true });
    }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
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
      for (let i = 0; i < path.length; i++) {
        if (ev.propagationStopped) break;
        if (i > 0 && !ev.bubbles) break;
        ev.currentTarget = path[i];
        for (const entry of [...(path[i]._listeners || [])]) {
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
    body: new MockNode('BODY'),
    createElement: (tag) => new MockNode(tag),
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
    querySelector: (sel) => doc.body.querySelector(sel),
  };
  return doc;
}

function makeBaseOptions(overrides = {}) {
  return {
    job: { id: 'job-r4-ui', name: 'R4 UI Recovery', status: 'needs_review', detail: '中断', copies: 500 },
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 500,
    confirmed_pages: 1,
    confirmed_known: true,
    confirmed_unsent: false,
    default_resume_page: 2,
    evaluated_resume_page: 2,
    page_start_global: 1,
    page_end_global: 500,
    strategy: 'model_and_media',
    original_printer: {
      printer_id: 'p-orig',
      name: 'LW-Z5000',
      status: 'offline',
      can_retry: false,
      reasons: ['设备未就绪'],
      target_fingerprint: 'a'.repeat(64),
      media_signature: 'sig-1',
    },
    candidates: [
      {
        printer_id: 'p-agent',
        name: '代理 LW-Z5000',
        model: 'LW-Z5000',
        adapter: 'epson_labelworks',
        status: 'ready',
        eligible: false,
        reasons: ['打印数据超过 10 MB'],
        queue_pages: 0,
        queued_jobs: 0,
        reuse_mode: 'ineligible',
        needs_rerender: false,
        target_fingerprint: 'b'.repeat(64),
        media_signature: 'sig-1',
      },
    ],
    ...overrides,
  };
}

test('web job-recovery ignores late 251 response after typing 2 -> 251 -> 2 (Should-Fix 3)', async () => {
  const prevDoc = globalThis.document;
  const doc = createDialogDom();
  globalThis.document = doc;
  try {
    const opts2 = makeBaseOptions();
    const opts251 = makeBaseOptions({
      evaluated_resume_page: 251,
      candidates: [{ ...opts2.candidates[0], eligible: true, reasons: [], reuse_mode: 'same_payload' }],
    });
    let resolve251;
    const calls = [];
    const api = (url) => {
      calls.push(url);
      if (url.includes('resume_from_page=251')) {
        return new Promise((resolve) => { resolve251 = resolve; });
      }
      return Promise.resolve(opts2);
    };

    await openRecoveryDialog({ api, job: opts2.job, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    const input = dialog.querySelector('#rec-start-page');
    assert.equal(input.value, '2');
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').disabled, true);

    // Type 251 + change -> triggers immediate fetch for 251
    input.value = '251';
    input.dispatchEvent({ type: 'change', bubbles: true });
    assert.ok(calls.some((u) => u.includes('resume_from_page=251')));

    // Return to 2 BEFORE 251 resolves -> must cancel/invalidate 251 even though 2 === lastQueriedStartPage
    input.value = '2';
    input.dispatchEvent({ type: 'input', bubbles: true });

    resolve251(opts251);
    await new Promise((r) => setTimeout(r, 20));

    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').disabled, true);
    assert.match(dialog.querySelector('[data-rec-candidates-list]').textContent, /打印数据超过 10 MB/);
    dialog.close();
  } finally {
    globalThis.document = prevDoc;
  }
});

test('web job-recovery shows cut-change warning and sends confirm_cut_changes=true after confirmation', async () => {
  const prevDoc = globalThis.document;
  const confirmTexts = [];
  const doc = createDialogDom({
    onConfirmDialog(confirmDlg) {
      confirmTexts.push(confirmDlg.textContent);
      confirmDlg.close('yes');
    },
  });
  globalThis.document = doc;
  try {
    const opts = makeBaseOptions({
      confirmed_unsent: true,
      original_printer: {
        printer_id: 'p-orig',
        name: 'TD-4420TN',
        status: 'ready',
        can_retry: true,
        reasons: [],
        target_fingerprint: 'a'.repeat(64),
        media_signature: 'sig-fbpl',
        requires_cut_confirmation: true,
        cut_comparison: { identical: false, extra_cuts: [2], missing_cuts: [] },
      },
      candidates: [],
    });
    const posts = [];
    const api = (url, method, body) => {
      if (method === 'POST') {
        posts.push({ url, body });
        return Promise.resolve({ created: true });
      }
      return Promise.resolve(opts);
    };

    await openRecoveryDialog({ api, job: opts.job, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    assert.match(dialog.querySelector('[data-rec-orig-status]').textContent, /刀位变化/);

    dialog.querySelector('[data-rec-action="retry"]').click();
    await new Promise((r) => setTimeout(r, 30));

    assert.equal(confirmTexts.length, 1, 'cut-change confirmation dialog must open');
    assert.match(confirmTexts[0], /多切第 2 张后/);
    assert.equal(posts.length, 1);
    assert.equal(posts[0].body.action, 'retry');
    assert.equal(posts[0].body.confirm_cut_changes, true);
  } finally {
    globalThis.document = prevDoc;
  }
});
