import test from 'node:test';
import assert from 'node:assert/strict';
import { openRecoveryDialog } from '../web/job-recovery.js';

function createDialogDom() {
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
    showModal() { this.open = true; }
    close() { this.open = false; this.dispatchEvent({ type: 'close', bubbles: false }); }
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

function makeRecoveryOptions(evaluatedPage, agentEligible) {
  return {
    job: { id: 'job-500', name: '500张任务', status: 'needs_review', detail: '中断', copies: 500, native: { source_pages: 1, output_pages: 500, settings: {} } },
    can_recover: true,
    already_handled: false,
    is_native: true,
    total_pages: 500,
    confirmed_pages: 1,
    confirmed_known: true,
    default_resume_page: 2,
    evaluated_resume_page: evaluatedPage,
    page_start_global: 1,
    page_end_global: 500,
    strategy: 'model_and_media',
    batch: null,
    source_ref: null,
    original_printer: { printer_id: 'lan-1', name: 'Z5000直连', status: 'offline', can_retry: false, reasons: ['设备未就绪：离线'], target_fingerprint: 'fp1' },
    candidates: [
      {
        printer_id: 'agent-1',
        name: 'Z5000代理',
        model: 'LW-Z5000',
        adapter: 'epson_labelworks',
        status: 'ready',
        eligible: agentEligible,
        needs_rerender: false,
        reuse_mode: agentEligible ? 'same_payload' : 'ineligible',
        queue_pages: 0,
        reasons: agentEligible ? [] : ['打印数据超过 10 MB'],
        target_fingerprint: 'fp-agent',
        media_signature: 'sig-24',
      },
    ],
  };
}

test('Row 1: 修改续打起始张后重新查询候选、不重建输入框并丢弃过期响应', async () => {
  const prevDoc = globalThis.document;
  const doc = createDialogDom();
  globalThis.document = doc;
  try {
    const requestedPaths = [];
    let resolveSlow100;
    const api = async (path) => {
      requestedPaths.push(path);
      if (path === '/api/jobs/job-500/recovery') {
        return makeRecoveryOptions(2, false);
      }
      if (path === '/api/jobs/job-500/recovery?resume_from_page=100') {
        return new Promise((resolve) => {
          resolveSlow100 = () => resolve(makeRecoveryOptions(100, false));
        });
      }
      if (path === '/api/jobs/job-500/recovery?resume_from_page=251') {
        return makeRecoveryOptions(251, true);
      }
      throw new Error(`unexpected path: ${path}`);
    };

    await openRecoveryDialog({ api, job: { id: 'job-500' }, onDone: () => {}, toast: () => {} });
    const dialog = doc.querySelector('dialog');
    const startInput = dialog.querySelector('#rec-start-page');
    assert.ok(startInput);
    assert.equal(startInput.value, '2');

    // Initially at page 2 (499 pages > 10 MB): agent radio & switch button disabled.
    const initialSwitchBtn = dialog.querySelector('[data-rec-action="switch_printer"]');
    assert.equal(initialSwitchBtn.disabled, true);
    const initialAgentRadio = dialog.querySelector('input[value="agent-1"]');
    assert.equal(initialAgentRadio.disabled, true);

    // Fire a slow query for page 100 (change = immediate), then immediately change to 251.
    startInput.value = '100';
    startInput.dispatchEvent({ type: 'change', bubbles: true });
    startInput.value = '251';
    startInput.dispatchEvent({ type: 'change', bubbles: true });
    await new Promise((r) => setTimeout(r, 10));

    assert.deepEqual(requestedPaths, [
      '/api/jobs/job-500/recovery',
      '/api/jobs/job-500/recovery?resume_from_page=100',
      '/api/jobs/job-500/recovery?resume_from_page=251',
    ]);

    // Input DOM node MUST NOT be replaced so keyboard focus / selection is preserved.
    assert.equal(dialog.querySelector('#rec-start-page'), startInput);

    // Agent candidate and switch button are now enabled!
    const refreshedAgentRadio = dialog.querySelector('input[value="agent-1"]');
    assert.equal(refreshedAgentRadio.disabled, false);
    const refreshedSwitchBtn = dialog.querySelector('[data-rec-action="switch_printer"]');
    assert.equal(refreshedSwitchBtn.disabled, false);
    assert.match(dialog.querySelector('[data-rec-range-hint]').textContent, /共 250 张/);

    // Late stale response for page 100 MUST be discarded and NOT re-disable the agent!
    resolveSlow100();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(dialog.querySelector('input[value="agent-1"]').disabled, false);
    assert.equal(dialog.querySelector('[data-rec-action="switch_printer"]').disabled, false);

    dialog.close();
  } finally {
    globalThis.document = prevDoc;
  }
});
