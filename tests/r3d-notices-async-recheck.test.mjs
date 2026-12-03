import assert from 'node:assert/strict';
import test from 'node:test';
import { mountPrinters } from '../web/app-printers.js';
import { mountDesignMatch } from '../web/design-match.js';
import { mountDiscovery } from '../web/discovery.js';
import { createAsyncGuard } from '../web/print-configuration.js';
import { mountPrintSettings } from '../web/print-settings.js';
import { hideToast, toast } from '../web/ui.js';

function createMiniDom() {
  class MiniNode {
    constructor(tag = 'DIV') {
      this.tagName = tag.toUpperCase();
      this.id = '';
      this.className = '';
      this.hidden = false;
      this.disabled = false;
      this.type = '';
      this.value = '';
      this.checked = false;
      this.open = false;
      this.dataset = {};
      this.children = [];
      this.parentElement = null;
      this.attrs = new Map();
      this._text = '';
      this._innerHtml = '';
      this._listeners = [];
      const self = this;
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
      const str = String(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'type') this.type = str;
      if (name === 'hidden') this.hidden = true;
      if (name.startsWith('data-')) {
        const camel = name.slice(5).replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
        this.dataset[camel] = str;
      }
    }
    getAttribute(name) {
      if (name === 'id' && this.id) return this.id;
      if (name === 'class' && this.className) return this.className;
      return this.attrs.has(name) ? this.attrs.get(name) : null;
    }
    append(...nodes) {
      for (const n of nodes) {
        if (!n) continue;
        if (typeof n === 'string') { this._text += n; continue; }
        if (n.parentElement) n.remove();
        n.parentElement = this;
        this.children.push(n);
      }
    }
    remove() {
      if (!this.parentElement) return;
      if (this.contains(doc.activeElement)) doc.activeElement = body;
      const idx = this.parentElement.children.indexOf(this);
      if (idx >= 0) this.parentElement.children.splice(idx, 1);
      this.parentElement = null;
    }
    replaceChildren(...nodes) {
      if (this.children.some((c) => c.contains(doc.activeElement))) doc.activeElement = body;
      for (const c of this.children) c.parentElement = null;
      this.children = [];
      this._text = '';
      this._innerHtml = '';
      this.append(...nodes);
    }
    contains(other) {
      let cur = other;
      while (cur) { if (cur === this) return true; cur = cur.parentElement; }
      return false;
    }
    get textContent() {
      if (!this.children.length) return this._text;
      return this.children.map((c) => c.textContent).join('');
    }
    set textContent(val) {
      for (const c of this.children) c.parentElement = null;
      this.children = [];
      this._text = String(val ?? '');
      this._innerHtml = '';
    }
    get innerHTML() { return this._innerHtml; }
    set innerHTML(html) {
      this.replaceChildren();
      this._innerHtml = String(html || '');
      this._text = this._innerHtml;
    }
    focus() { doc.activeElement = this; }
    select() {}
    showModal() { this.open = true; }
    close() {
      if (!this.open) return;
      this.open = false;
      this.dispatchEvent({ type: 'close', target: this });
    }
    click() {
      if (typeof this.onclick === 'function') this.onclick({ target: this, currentTarget: this });
      this.dispatchEvent({ type: 'click', target: this });
    }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((l) => l.type !== type || l.fn !== fn);
    }
    dispatchEvent(event) {
      for (const l of [...this._listeners]) {
        if (l.type === event.type) l.fn(event);
      }
    }
    closest(sel) {
      let cur = this;
      while (cur) {
        if (cur.matches(sel)) return cur;
        cur = cur.parentElement;
      }
      return null;
    }
    matches(sel) {
      if (sel.startsWith('.')) return this.classList.contains(sel.slice(1));
      if (sel.startsWith('#')) return this.id === sel.slice(1);
      if (sel.startsWith('[') && sel.endsWith(']')) {
        const inner = sel.slice(1, -1);
        const eq = inner.indexOf('=');
        if (eq < 0) return this.attrs.has(inner) || (inner === 'hidden' && this.hidden);
        const k = inner.slice(0, eq);
        const v = inner.slice(eq + 1).replace(/^["']|["']$/g, '');
        return this.getAttribute(k) === v;
      }
      return this.tagName === sel.toUpperCase();
    }
    querySelectorAll(sel) {
      const out = [];
      const walk = (node) => {
        for (const c of node.children) {
          if (c.matches(sel)) out.push(c);
          walk(c);
        }
      };
      walk(this);
      return out;
    }
    querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
  }

  const body = new MiniNode('BODY');
  const toastEl = new MiniNode('DIV');
  toastEl.id = 'toast';
  toastEl.hidden = true;
  body.append(toastEl);

  const byId = new Map([['toast', toastEl]]);
  const docListeners = [];
  const doc = {
    body,
    activeElement: body,
    createElement: (tag) => new MiniNode(tag),
    getElementById: (id) => byId.get(id) || null,
    registerElement(el) {
      if (el.id) byId.set(el.id, el);
      body.append(el);
      return el;
    },
    querySelector: (sel) => body.querySelector(sel),
    querySelectorAll: (sel) => body.querySelectorAll(sel),
    addEventListener(type, fn) { docListeners.push({ type, fn }); },
    dispatchEvent(event) {
      for (const l of [...docListeners]) {
        if (l.type === event.type) l.fn(event);
      }
    },
  };
  return { doc, toastEl, MiniNode };
}

test('R3d-4: createAsyncGuard 单调版本、前缀失效、中断信号与卸载生命周期语义', () => {
  const guard = createAsyncGuard();
  const isCapsA1 = guard.begin('caps:A');
  const isMediaA1 = guard.begin('media:A');
  const isCapsB1 = guard.begin('caps:B');
  assert.equal(isCapsA1(), true);
  assert.equal(isMediaA1(), true);
  assert.equal(isCapsB1(), true);

  // Re-beginning the same key invalidates only the prior request for that key
  const isMediaA2 = guard.begin('media:A');
  assert.equal(isMediaA1(), false);
  assert.equal(isMediaA2(), true);
  assert.equal(isCapsA1(), true);

  // invalidatePrefix invalidates matching keys only
  guard.invalidatePrefix('media:');
  assert.equal(isMediaA2(), false);
  assert.equal(isCapsA1(), true);
  assert.equal(isCapsB1(), true);

  // Abort signals abort on re-begin or invalidateAll/unmount
  const sig1 = guard.beginAbort('sync');
  assert.equal(sig1.aborted, false);
  const sig2 = guard.beginAbort('sync');
  assert.equal(sig1.aborted, true);
  assert.equal(sig2.aborted, false);

  guard.invalidateAll();
  assert.equal(sig2.aborted, true);
  assert.equal(isCapsA1(), false);
  assert.equal(isCapsB1(), false);

  const afterReset = guard.begin('select');
  assert.equal(afterReset(), true);
  guard.markUnmounted();
  assert.equal(guard.isMounted(), false);
  assert.equal(afterReset(), false);
});

test('R3d-4: 原生发现页关闭/重开时忽略迟到网段响应，不误填网段也不触发查找', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, MiniNode } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  const dialog = new MiniNode('DIALOG');
  dialog.id = 'discovery-dialog';
  const rangeInput = new MiniNode('INPUT');
  rangeInput.id = 'discovery-range';
  const rangesList = new MiniNode('DATALIST');
  rangesList.id = 'discovery-ranges';
  const searchBtn = new MiniNode('BUTTON');
  searchBtn.id = 'discovery-search';
  const summaryEl = new MiniNode('DIV');
  summaryEl.id = 'discovery-summary';
  const addAllBtn = new MiniNode('BUTTON');
  addAllBtn.id = 'discovery-add-all';
  addAllBtn.append(new MiniNode('SPAN'));
  const resultsEl = new MiniNode('DIV');
  resultsEl.id = 'discovery-results';
  const errorEl = new MiniNode('DIV');
  errorEl.id = 'discovery-error';
  const formEl = new MiniNode('FORM');
  formEl.id = 'discovery-form';
  const manualBtn = new MiniNode('BUTTON');
  manualBtn.id = 'discovery-manual';
  const fieldMap = new Map([
    ['#discovery-range', rangeInput],
    ['#discovery-ranges', rangesList],
    ['#discovery-search', searchBtn],
    ['#discovery-summary', summaryEl],
    ['#discovery-add-all', addAllBtn],
    ['#discovery-results', resultsEl],
    ['#discovery-error', errorEl],
    ['#discovery-form', formEl],
    ['#discovery-manual', manualBtn],
  ]);
  dialog.querySelector = (sel) => fieldMap.get(sel) || null;
  Object.defineProperty(dialog, 'innerHTML', {
    get() { return ''; },
    set() { rangeInput.value = ''; rangesList._innerHtml = ''; summaryEl.textContent = ''; },
  });
  doc.registerElement(dialog);

  const rangesPending = [];
  const searchPending = [];
  const api = async (path, method = 'GET', body) => {
    if (path === '/api/discovery' && method === 'GET') {
      return new Promise((resolve) => rangesPending.push(resolve));
    }
    if (path === '/api/discovery' && method === 'POST') {
      return new Promise((resolve) => searchPending.push({ body, resolve }));
    }
    throw new Error(`unexpected ${method} ${path}`);
  };

  try {
    hideToast();
    const discovery = mountDiscovery({
      api,
      toast,
      refresh: async () => {},
      syncPrinters: async () => {},
      openManual: () => {},
    });

    // 1. Open discovery (GET #1 pending), then close dialog via Escape (close event)
    const open1 = discovery.open();
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(rangesPending.length, 1);
    dialog.close();

    // Late GET #1 resolves AFTER close -> MUST NOT populate range or start search()
    rangesPending[0]({ ranges: ['192.0.2.0/24'] });
    await open1;
    assert.equal(rangeInput.value, '', 'stale ranges response after close must not fill range input');
    assert.equal(searchPending.length, 0, 'stale ranges response after close must not trigger search');

    // 2. Reopen discovery twice: open2 (slow) -> open3 (fast) -> stale open2 resolves last
    const open2 = discovery.open();
    await new Promise((r) => setTimeout(r, 5));
    const open3 = discovery.open();
    await new Promise((r) => setTimeout(r, 5));
    assert.equal(rangesPending.length, 3);

    rangesPending[2]({ ranges: ['198.51.100.0/24'] });
    await open3;
    assert.equal(rangeInput.value, '198.51.100.0/24');
    assert.equal(searchPending.length, 1);

    rangesPending[1]({ ranges: ['203.0.113.0/24'] });
    await open2;
    assert.equal(rangeInput.value, '198.51.100.0/24', 'stale earlier open must not overwrite newer range');
    assert.equal(searchPending.length, 1, 'stale earlier open must not start a duplicate search');
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3d-4: 原生设备页耗材确认（setQlRollKind）连续点击忽略迟到旧响应，不弹旧成功提示也不报旧错', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, MiniNode } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  for (const id of ['printer-dialog', 'printer-panel', 'printer-panel-backdrop', 'printer-actions', 'printer-total', 'printer-list']) {
    const el = new MiniNode(id.includes('dialog') ? 'DIALOG' : 'DIV');
    el.id = id;
    doc.registerElement(el);
  }
  const origCreateElement = doc.createElement;
  doc.createElement = (tag) => {
    const node = origCreateElement(tag);
    if (tag.toLowerCase() === 'dialog') {
      const dsStubs = new Map([
        ['form', new MiniNode('FORM')],
        ['#ds-half-cut-depth', new MiniNode('SELECT')],
        ['#ds-power-off', new MiniNode('SELECT')],
        ['[data-ds-hcd-test]', new MiniNode('BUTTON')],
        ['[data-ds-refresh]', new MiniNode('BUTTON')],
      ]);
      const origQs = node.querySelector.bind(node);
      node.querySelector = (sel) => origQs(sel) || dsStubs.get(sel) || null;
    }
    return node;
  };

  const printerQl = {
    id: 'p-ql',
    name: 'QL-820NWB',
    manufacturer: 'Brother',
    model: 'QL-820NWB',
    adapter: 'brother_ql',
    endpoint: 'tcp://192.0.2.20:9100',
    enabled: true,
    roll_media_confirmable: true,
    roll_media_kind: 'unknown',
  };
  const pendingRoll = [];
  const toastCalls = [];
  const pageErrors = [];
  let refreshCount = 0;

  try {
    mountPrinters({
      api: async (path, method, body) => {
        if (path === '/api/printers/p-ql/roll-kind' && method === 'PUT') {
          return new Promise((resolve, reject) => {
            pendingRoll.push({ body, resolve, reject });
          });
        }
        return {};
      },
      state: { printers: [printerQl], search: '', syncing: new Set() },
      toast: (msg, opts) => toastCalls.push({ msg, opts }),
      printerById: (id) => (id === 'p-ql' ? printerQl : null),
      refresh: async () => { refreshCount += 1; },
      syncPrinters: async () => {},
      pageError: (msg) => pageErrors.push(msg),
      agentNameByEndpoint: () => '',
      onEditLabel: () => {},
    });

    const btnBicolor = new MiniNode('BUTTON');
    btnBicolor.setAttribute('data-printer-command', 'roll-bicolor');
    btnBicolor.setAttribute('data-id', 'p-ql');
    const btnMono = new MiniNode('BUTTON');
    btnMono.setAttribute('data-printer-command', 'roll-mono');
    btnMono.setAttribute('data-id', 'p-ql');

    // Click bicolor (#1 slow), then immediately click mono (#2 fast)
    doc.dispatchEvent({ type: 'click', target: btnBicolor });
    doc.dispatchEvent({ type: 'click', target: btnMono });
    assert.equal(pendingRoll.length, 2);

    // #2 (mono) finishes first
    pendingRoll[1].resolve({});
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(toastCalls.length, 1);
    assert.equal(toastCalls[0].msg, '已确认黑白卷');
    assert.equal(refreshCount, 1);

    // #1 (bicolor) finishes late -> MUST NOT emit stale "已确认黑红卷" or refresh again
    pendingRoll[0].resolve({});
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(toastCalls.length, 1, 'late roll-kind response must not emit stale toast');
    assert.equal(refreshCount, 1, 'late roll-kind response must not trigger stale refresh');

    // Repeat with late rejection: #3 slow fails after #4 fast succeeds -> MUST NOT call pageError
    doc.dispatchEvent({ type: 'click', target: btnBicolor });
    doc.dispatchEvent({ type: 'click', target: btnMono });
    assert.equal(pendingRoll.length, 4);
    pendingRoll[3].resolve({});
    await new Promise((r) => setTimeout(r, 10));
    pendingRoll[2].reject(new Error('旧请求超时'));
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(pageErrors.length, 0, 'late roll-kind rejection must not overwrite newer success with pageError');
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3d-4: 原生打印设置能力查询（setPrinter）与找设备（mountDesignMatch）在 A -> B -> A 下拒绝旧响应', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, MiniNode } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  const container = new MiniNode('DIV');
  const pA = { id: 'p-a', name: 'A', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.30:9100', media_width_mm: 12, last_seen: 1, capabilities: {} };
  const pB = { id: 'p-b', name: 'B', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.31:9100', media_width_mm: 18, last_seen: 1, capabilities: {} };
  const capsPendingA = [];
  const makeCaps = (widthMm) => ({
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    default_settings: { mode: 'standard', cut_mode: 'each_label', margin_mm: 2, mirror: false, reverse_order: false, collate: false, half_cut: false, half_cut_continuous: false, half_cut_error_detection: false, drop_stop: false, chain_print: false, special_tape_no_cut: false, acknowledge_media_recommendations: false, expected_media_type: null, density: null, cut_every_n: null },
    fields: { mode: { supported: true, values: ['standard'] }, cut_mode: { supported: true } },
    modes: [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 128, min_length_dots: 10, max_length_dots: 1000 }],
    loaded_media: { width_mm: widthMm, display_name: `${widthMm} mm` },
  });

  try {
    const ctrl = mountPrintSettings({
      container,
      api: async (path) => {
        if (path === '/api/printers/p-a/print-capabilities') {
          return new Promise((resolve) => capsPendingA.push(resolve));
        }
        return makeCaps(18);
      },
    });

    const req1 = ctrl.setPrinter(pA);
    await ctrl.setPrinter(pB);
    const req2 = ctrl.setPrinter(pA);
    assert.equal(capsPendingA.length, 2);

    capsPendingA[1](makeCaps(12));
    await req2;
    assert.equal(ctrl.capability()?.loaded_media?.width_mm, 12);

    capsPendingA[0](makeCaps(24));
    await req1;
    assert.equal(ctrl.capability()?.loaded_media?.width_mm, 12);

    // Also verify mountDesignMatch ignores late onSelect after reset()
    const matchBox = new MiniNode('DIV');
    const detailsEl = new MiniNode('DETAILS');
    detailsEl.open = true;
    const familySel = new MiniNode('SELECT');
    familySel.value = 'ordinary';
    const widthSel = new MiniNode('SELECT');
    widthSel.value = 'design';
    widthSel.options = [];
    const modeSel = new MiniNode('SELECT');
    const cutSel = new MiniNode('SELECT');
    const halfInput = new MiniNode('INPUT');
    const findBtn = new MiniNode('BUTTON');
    const msgEl = new MiniNode('P');
    const rowsEl = new MiniNode('DIV');
    const dmMap = new Map([
      ['details', detailsEl],
      ['[data-dm="family"]', familySel],
      ['[data-dm="width"]', widthSel],
      ['[data-dm="mode"]', modeSel],
      ['[data-dm="cut"]', cutSel],
      ['[data-dm="half"]', halfInput],
      ['[data-dm="find"]', findBtn],
      ['[data-dm="message"]', msgEl],
      ['[data-dm="rows"]', rowsEl],
    ]);
    matchBox.querySelector = (sel) => dmMap.get(sel) || null;
    matchBox.querySelectorAll = (sel) => (sel === 'select,input' ? [familySel, widthSel, modeSel, cutSel, halfInput] : []);
    Object.defineProperty(matchBox, 'innerHTML', { get() { return ''; }, set() {} });

    let resolveOnSelect = null;
    const dm = mountDesignMatch({
      container: matchBox,
      api: async () => ({
        selected_printer_id: 'p-a',
        candidates: [{
          printer_id: 'p-a',
          name: '设备 A',
          model: 'PT-P950NW',
          eligible: true,
          queue_pages: 0,
          media_signature: 'sig-a',
          target_fingerprint: 'fp-a',
          profile: { adapter: 'brother_raster', label: '标准', feed_dpi: 360, head_dpi: 360 },
          settings: { cut_mode: 'each_label' },
        }],
      }),
      getDocument: () => ({ width_mm: 40, height_mm: 12, media_width_mm: 12, objects: [] }),
      onSelect: () => new Promise((resolve) => { resolveOnSelect = resolve; }),
      isLocked: () => false,
    });
    await findBtn.onclick();
    const choiceBtn = new MiniNode('BUTTON');
    choiceBtn.setAttribute('data-match-choice', '0');
    const clickPromise = rowsEl.onclick({ target: choiceBtn });
    await new Promise((r) => setTimeout(r, 5));
    dm.reset();
    resolveOnSelect?.();
    await clickPromise;
    assert.equal(dm.selected(), null, 'late onSelect after reset must not populate chosen selection');
    assert.equal(msgEl.textContent, '', 'late onSelect after reset must not write stale message');
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});
