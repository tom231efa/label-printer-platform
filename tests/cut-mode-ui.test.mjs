import test from 'node:test';
import assert from 'node:assert/strict';
import { cutModeArt } from '../web/cut-mode-art.js';
import { CUT_STYLES, CUT_STYLE_LABELS } from '../web/print-coordination.js';
import { defaultPrintSettings, mountPrintSettings } from '../web/print-settings.js';
import { mountPrintPool } from '../web/print-pool.js';
import {
  bindFoldState, closeArtSelect, foldAttrs, initTooltips, mountArtSelect,
  readFoldState, resetFoldStateCache, writeFoldState,
} from '../web/ui.js';

const COMMON_FIELDS = {
  mirror: { supported: true },
  reverse_order: { supported: true },
  collate: { supported: true },
  expected_media_type: { supported: true, values: [{ value: null, label: '自动' }, { value: 1, label: '覆膜带' }] },
};

function brotherCap() {
  return {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    loaded_media: { media_type: 1 },
    default_settings: { ...defaultPrintSettings(), mode: 'standard', margin_mm: 14 * 25.4 / 360 },
    modes: [{ id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, limitations: [] }],
    fields: {
      ...COMMON_FIELDS,
      mode: { supported: true, values: ['standard'] },
      density: { supported: false, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      half_cut: { supported: true },
      half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false },
      drop_stop: { supported: false },
      chain_print: { supported: true },
      special_tape_no_cut: { supported: true },
      margin_mm: { supported: true, min: 14 * 25.4 / 360, max: 127, step: null },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

function epsonCap() {
  return {
    native: true,
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, margin_mm: null },
    modes: [{ id: 'fast', label: '高速', feed_dpi: 300, head_dpi: 300, printable_height_points: 240, min_length_dots: 1, max_length_dots: 11811, limitations: [] }],
    fields: {
      ...COMMON_FIELDS,
      mode: { supported: true, values: ['fast', 'medium', 'slow'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 1000, step: 1 },
      half_cut: { supported: true },
      half_cut_continuous: { supported: true },
      half_cut_error_detection: { supported: true },
      drop_stop: { supported: true },
      chain_print: { supported: false },
      special_tape_no_cut: { supported: false },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

function createMockDom() {
  class MockNode {
    constructor(tagName = 'DIV') {
      this.tagName = tagName.toUpperCase();
      this.id = '';
      this.className = '';
      this.attrs = new Map();
      const self = this;
      this.dataset = new Proxy({}, {
        get(_, prop) {
          if (typeof prop !== 'string') return undefined;
          const attr = `data-${prop.replace(/[A-Z]/g, (ch) => `-${ch.toLowerCase()}`)}`;
          return self.attrs.get(attr);
        },
        set(_, prop, val) {
          const attr = `data-${String(prop).replace(/[A-Z]/g, (ch) => `-${ch.toLowerCase()}`)}`;
          self.attrs.set(attr, String(val));
          return true;
        },
      });
      this.style = {};
      this.children = [];
      this.parentElement = null;
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this.open = false;
      this.value = '';
      this.type = '';
      this.tabIndex = 0;
      this._textContent = '';
      this._innerHTML = '';
      this._listeners = [];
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
    get isConnected() {
      let cur = this;
      while (cur) {
        if (cur === doc.body) return true;
        cur = cur.parentElement;
      }
      return false;
    }
    setAttribute(name, value) {
      const str = String(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'type') this.type = str;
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
      for (const node of nodes) {
        if (typeof node === 'string') continue;
        if (node.parentElement) node.remove();
        node.parentElement = this;
        this.children.push(node);
      }
    }
    after(...nodes) {
      if (!this.parentElement) return;
      const idx = this.parentElement.children.indexOf(this);
      for (const node of nodes) {
        node.parentElement = this.parentElement;
        this.parentElement.children.splice(idx + 1, 0, node);
      }
    }
    replaceChildren(...nodes) {
      for (const child of this.children) child.parentElement = null;
      this.children = [];
      this.append(...nodes);
    }
    remove() {
      if (!this.parentElement) return;
      const idx = this.parentElement.children.indexOf(this);
      if (idx >= 0) this.parentElement.children.splice(idx, 1);
      this.parentElement = null;
    }
    contains(node) {
      let cur = node;
      while (cur) {
        if (cur === this) return true;
        cur = cur.parentElement;
      }
      return false;
    }
    focus() { doc.activeElement = this; }
    scrollIntoView() {}
    getBoundingClientRect() { return { left: 20, top: 40, right: 240, bottom: 74, width: 220, height: 34 }; }
    addEventListener(type, fn, opts) {
      const capture = typeof opts === 'boolean' ? opts : Boolean(opts?.capture);
      const once = typeof opts === 'object' && Boolean(opts?.once);
      this._listeners.push({ type, fn, capture, once });
    }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((entry) => !(entry.type === type && entry.fn === fn));
    }
    dispatchEvent(event) {
      const ev = {
        bubbles: true,
        cancelable: true,
        defaultPrevented: false,
        propagationStopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.propagationStopped = true; },
        ...event,
        target: event.target || this,
      };
      const path = [];
      let cur = this;
      while (cur) { path.push(cur); cur = cur.parentElement; }
      path.push(doc);
      for (let i = path.length - 1; i >= 0; i--) {
        if (ev.propagationStopped) break;
        const node = path[i];
        ev.currentTarget = node;
        for (const entry of [...(node._listeners || [])]) {
          if (entry.type === ev.type && entry.capture) {
            if (entry.once) node.removeEventListener(entry.type, entry.fn);
            entry.fn(ev);
          }
        }
      }
      for (let i = 0; i < path.length; i++) {
        if (ev.propagationStopped) break;
        if (i > 0 && !ev.bubbles) break;
        const node = path[i];
        ev.currentTarget = node;
        for (const entry of [...(node._listeners || [])]) {
          if (entry.type === ev.type && !entry.capture) {
            if (entry.once) node.removeEventListener(entry.type, entry.fn);
            entry.fn(ev);
          }
        }
      }
      return !ev.defaultPrevented;
    }
    matches(selector) {
      return selector.split(',').some((part) => matchesSimple(this, part.trim()));
    }
    closest(selector) {
      let cur = this;
      while (cur) {
        if (cur.matches(selector)) return cur;
        cur = cur.parentElement;
      }
      return null;
    }
    querySelectorAll(selector) {
      const out = [];
      const walk = (node) => {
        for (const child of node.children) {
          if (child.matches(selector)) out.push(child);
          walk(child);
        }
      };
      walk(this);
      return out;
    }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    set textContent(val) { this._textContent = String(val ?? ''); }
    get textContent() { return this._textContent; }
    set innerHTML(html) {
      this._innerHTML = String(html);
      this.replaceChildren(...parseHtmlFragment(this._innerHTML, (tag) => new MockNode(tag)));
    }
    get innerHTML() { return this._innerHTML; }
  }

  function matchesSimple(el, sel) {
    if (!sel) return false;
    if (sel === ':disabled') return Boolean(el.disabled);
    if (sel.includes(' ')) {
      const parts = sel.split(/\s+/);
      if (!matchesSimple(el, parts.at(-1))) return false;
      let cur = el.parentElement;
      for (let i = parts.length - 2; i >= 0; i--) {
        while (cur && !matchesSimple(cur, parts[i])) cur = cur.parentElement;
        if (!cur) return false;
        cur = cur.parentElement;
      }
      return true;
    }
    const tokens = sel.match(/#[A-Za-z0-9_-]+|\.[A-Za-z0-9_-]+|\[[^\]]+\]|[a-zA-Z0-9_-]+/g) || [];
    for (const token of tokens) {
      if (token.startsWith('#')) { if (el.id !== token.slice(1)) return false; }
      else if (token.startsWith('.')) { if (!el.classList.contains(token.slice(1))) return false; }
      else if (token.startsWith('[')) {
        const inner = token.slice(1, -1);
        const eq = inner.indexOf('=');
        if (eq < 0) {
          if (inner === 'open') { if (!el.open) return false; }
          else if (el.getAttribute(inner) === null) return false;
        } else {
          const key = inner.slice(0, eq);
          const expected = inner.slice(eq + 1).replace(/^["']|["']$/g, '');
          if (el.getAttribute(key) !== expected) return false;
        }
      } else if (el.tagName !== token.toUpperCase()) return false;
    }
    return true;
  }

  const VOID_TAGS = new Set(['input', 'br', 'hr', 'img', 'meta', 'link']);
  function parseHtmlFragment(html, makeNode) {
    const normalized = html.replace(/<svg\b([^>]*)>[\s\S]*?<\/svg>/gi, '<svg$1></svg>');
    const root = { children: [] };
    const stack = [root];
    const tokenRe = /<\/([a-zA-Z0-9-]+)>|<([a-zA-Z0-9-]+)([^>]*?)(\/?)>/g;
    let lastIndex = 0;
    for (let match = tokenRe.exec(normalized); match; match = tokenRe.exec(normalized)) {
      const text = normalized.slice(lastIndex, match.index);
      if (text && stack.length > 1) stack.at(-1)._textContent += text;
      lastIndex = tokenRe.lastIndex;
      if (match[1]) {
        const closeTag = match[1].toUpperCase();
        for (let i = stack.length - 1; i >= 1; i--) {
          if (stack[i].tagName === closeTag) { stack.length = i; break; }
        }
        continue;
      }
      const tag = match[2].toLowerCase();
      const rawAttrs = match[3] || '';
      const selfClosing = match[4] === '/' || VOID_TAGS.has(tag);
      const node = makeNode(tag);
      const attrRe = /([a-zA-Z0-9:_-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g;
      for (let am = attrRe.exec(rawAttrs); am; am = attrRe.exec(rawAttrs)) {
        node.setAttribute(am[1], am[2] ?? am[3] ?? am[4] ?? '');
      }
      const parent = stack.at(-1);
      if (parent !== root) node.parentElement = parent;
      parent.children.push(node);
      if (!selfClosing) stack.push(node);
    }
    return root.children;
  }

  const doc = {
    body: null,
    activeElement: null,
    _listeners: [],
    createElement: (tag) => new MockNode(tag),
    createTextNode: (text) => ({ textContent: String(text) }),
    addEventListener(type, fn, opts) {
      const capture = typeof opts === 'boolean' ? opts : Boolean(opts?.capture);
      this._listeners.push({ type, fn, capture });
    },
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn));
    },
    dispatchEvent(event) {
      const ev = { bubbles: true, cancelable: true, defaultPrevented: false, propagationStopped: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.propagationStopped = true; }, ...event };
      for (const entry of [...this._listeners]) if (entry.type === ev.type) entry.fn(ev);
      return !ev.defaultPrevented;
    },
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
    querySelector: (sel) => doc.body.querySelector(sel),
  };
  doc.body = new MockNode('BODY');
  return doc;
}

async function withMockBrowser(fn) {
  const prevDoc = globalThis.document;
  const prevStorage = globalThis.localStorage;
  const prevInnerW = globalThis.innerWidth;
  const prevInnerH = globalThis.innerHeight;
  const prevMO = globalThis.MutationObserver;
  const prevAdd = globalThis.addEventListener;
  const doc = createMockDom();
  const store = new Map();
  const storage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(k, String(v)); },
    removeItem: (k) => { store.delete(k); },
    clear: () => { store.clear(); },
  };
  globalThis.document = doc;
  globalThis.localStorage = storage;
  globalThis.innerWidth = 1024;
  globalThis.innerHeight = 768;
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  globalThis.addEventListener = () => {};
  resetFoldStateCache();
  try {
    return await fn({ doc, storage, store });
  } finally {
    closeArtSelect();
    resetFoldStateCache();
    if (prevDoc === undefined) delete globalThis.document; else globalThis.document = prevDoc;
    if (prevStorage === undefined) delete globalThis.localStorage; else globalThis.localStorage = prevStorage;
    if (prevInnerW === undefined) delete globalThis.innerWidth; else globalThis.innerWidth = prevInnerW;
    if (prevInnerH === undefined) delete globalThis.innerHeight; else globalThis.innerHeight = prevInnerH;
    if (prevMO === undefined) delete globalThis.MutationObserver; else globalThis.MutationObserver = prevMO;
    if (prevAdd === undefined) delete globalThis.addEventListener; else globalThis.addEventListener = prevAdd;
  }
}

test('自定义 SVG 下拉组件：支持展开收起、键盘导航、无障碍属性、外部点击、tooltip 抑制与 dialog 内挂载', async () => {
  await withMockBrowser(({ doc }) => {
    initTooltips();
    const host = doc.createElement('div');
    doc.body.append(host);
    const changes = [];
    const options = CUT_STYLES.map((id) => ({ value: id, label: CUT_STYLE_LABELS[id], hint: `说明-${id}`, art: cutModeArt(id) }));
    const select = mountArtSelect({ host, id: 'cut-test', label: '切割方式', options, value: 'full', tipText: '按张数计算', onChange: (v) => changes.push(v) });

    const trigger = select.trigger;
    assert.equal(trigger.getAttribute('role'), 'combobox');
    assert.equal(trigger.getAttribute('aria-haspopup'), 'listbox');
    assert.equal(trigger.getAttribute('aria-expanded'), 'false');
    assert.equal(trigger.getAttribute('aria-controls'), 'cut-test-list');
    assert.equal(trigger.querySelector('.art-select-text').textContent, '全切');
    assert.ok(trigger.querySelector('svg'), '按钮内显示当前 SVG 配图');

    trigger.dispatchEvent({ type: 'click' });
    assert.equal(select.isOpen(), true);
    assert.equal(trigger.getAttribute('aria-expanded'), 'true');
    const list = select.list();
    assert.equal(list.parentElement, doc.body);
    assert.equal(list.getAttribute('role'), 'listbox');
    const opts = list.querySelectorAll('[role="option"]');
    assert.equal(opts.length, 4);
    assert.equal(opts[0].getAttribute('aria-selected'), 'true');
    assert.equal(opts[1].getAttribute('aria-selected'), 'false');
    assert.ok(opts.every((opt) => opt.querySelector('svg')), '每个选项左侧都有 SVG 配图');

    // Tooltip stays hidden when hovering a tipped element while dropdown is open.
    const tooltip = doc.querySelector('#tooltip');
    doc.dispatchEvent({ type: 'mouseover', target: trigger });
    assert.equal(tooltip.hidden, true);

    // ArrowDown / ArrowUp / End / Home move active option and aria-activedescendant.
    trigger.dispatchEvent({ type: 'keydown', key: 'ArrowDown' });
    assert.equal(trigger.getAttribute('aria-activedescendant'), 'cut-test-list-opt-1');
    trigger.dispatchEvent({ type: 'keydown', key: 'End' });
    assert.equal(trigger.getAttribute('aria-activedescendant'), 'cut-test-list-opt-3');
    trigger.dispatchEvent({ type: 'keydown', key: 'ArrowUp' });
    assert.equal(trigger.getAttribute('aria-activedescendant'), 'cut-test-list-opt-2');
    trigger.dispatchEvent({ type: 'keydown', key: 'Enter' });

    assert.equal(select.isOpen(), false);
    assert.equal(select.value(), 'half');
    assert.deepEqual(changes, ['half']);
    assert.equal(trigger.querySelector('.art-select-text').textContent, '半切');
    assert.equal(trigger.getAttribute('aria-expanded'), 'false');
    assert.equal(doc.activeElement, trigger, '选中后焦点回到触发按钮');

    // Escape closes without changing value and stops propagation (keeps enclosing dialog open).
    let escapedToParent = false;
    host.addEventListener('keydown', (e) => { if (e.key === 'Escape') escapedToParent = true; });
    trigger.dispatchEvent({ type: 'keydown', key: 'ArrowDown' });
    assert.equal(select.isOpen(), true);
    trigger.dispatchEvent({ type: 'keydown', key: 'ArrowDown' });
    trigger.dispatchEvent({ type: 'keydown', key: 'Escape' });
    assert.equal(select.isOpen(), false);
    assert.equal(select.value(), 'half');
    assert.equal(escapedToParent, false, 'Escape 不应冒泡关闭外层对话框');

    // Tab closes without preventing default focus traversal.
    trigger.dispatchEvent({ type: 'click' });
    assert.equal(select.isOpen(), true);
    let prevented = false;
    trigger.dispatchEvent({ type: 'keydown', key: 'Tab', preventDefault() { prevented = true; } });
    assert.equal(select.isOpen(), false);
    assert.equal(prevented, false);

    // Clicking outside closes the listbox.
    const outside = doc.createElement('button');
    doc.body.append(outside);
    trigger.dispatchEvent({ type: 'click' });
    assert.equal(select.isOpen(), true);
    outside.dispatchEvent({ type: 'pointerdown' });
    assert.equal(select.isOpen(), false);

    // Inside a <dialog>: listbox mounts into the dialog (top layer) and closes when dialog closes.
    const dialog = doc.createElement('dialog');
    dialog.open = true;
    const dialogHost = doc.createElement('div');
    dialog.append(dialogHost);
    doc.body.append(dialog);
    const inDialog = mountArtSelect({ host: dialogHost, id: 'dlg-cut', options, value: 'full' });
    inDialog.open();
    assert.equal(inDialog.list().parentElement, dialog, 'dialog 内的下拉列表挂载在 dialog 顶层中');
    dialog.dispatchEvent({ type: 'close', bubbles: false });
    assert.equal(inDialog.isOpen(), false, 'dialog 关闭时同步收起下拉列表');
  });
});

test('通用折叠状态工具：重渲染与整页刷新后保持展开，localStorage 不可用时安全回退', async () => {
  await withMockBrowser(({ doc, store }) => {
    const container = doc.createElement('div');
    doc.body.append(container);
    bindFoldState(container);

    const renderPanel = () => {
      container.innerHTML = `<details class="fold" ${foldAttrs('test:section')}><summary>高级</summary><p>内容</p></details>`;
    };
    renderPanel();
    let details = container.querySelector('details');
    assert.equal(details.open, false, '默认收起');

    details.open = true;
    details.dispatchEvent({ type: 'toggle', bubbles: false });
    assert.equal(readFoldState('test:section'), true);
    assert.equal(store.get('lp.ui.fold.test:section'), '1');

    renderPanel();
    details = container.querySelector('details');
    assert.equal(details.open, true, '重渲染后保持展开');

    resetFoldStateCache();
    renderPanel();
    details = container.querySelector('details');
    assert.equal(details.open, true, '整页刷新后从 localStorage 恢复展开');

    details.open = false;
    details.dispatchEvent({ type: 'toggle', bubbles: false });
    assert.equal(store.get('lp.ui.fold.test:section'), '0');
    resetFoldStateCache();
    renderPanel();
    assert.equal(container.querySelector('details').open, false, '用户收起后保持收起');

    globalThis.localStorage = {
      getItem() { throw new Error('SecurityError'); },
      setItem() { throw new Error('QuotaExceededError'); },
    };
    resetFoldStateCache();
    assert.equal(readFoldState('test:blocked'), false);
    assert.doesNotThrow(() => writeFoldState('test:blocked', true));
    assert.equal(readFoldState('test:blocked'), true);
  });
});

test('打印参数面板与打印池：标题统一为“打印参数”、无“专有”分组，刷新重渲染后折叠块保持展开', async () => {
  await withMockBrowser(async ({ doc }) => {
    const cap = brotherCap();
    const printer = { id: 'p-1', name: 'Brother P950', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.1:9100', media_width_mm: 24, last_seen: 1, enabled: true };
    const container = doc.createElement('div');
    doc.body.append(container);

    const panel = mountPrintSettings({ container, prefix: 'test-ps', api: async () => cap });
    await panel.setPrinter(printer);

    assert.match(container.innerHTML, /<h3>打印设置/);
    assert.doesNotMatch(container.innerHTML, /设备设置/);
    assert.doesNotMatch(container.innerHTML, /专有/);
    assert.match(container.innerHTML, /切割方式/);
    assert.match(container.innerHTML, /结束后切断<\/span>/);

    const more = container.querySelector('details.more');
    assert.equal(more.open, false);
    more.open = true;
    more.dispatchEvent({ type: 'toggle', bubbles: false });

    await panel.setPrinter({ ...printer, last_seen: 2 }, true);
    assert.equal(container.querySelector('details.more').open, true, '刷新重渲染后“边距与顺序”保持展开');

    container.querySelector('#test-ps-cut-style').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="half"]').dispatchEvent({ type: 'click' });
    assert.equal(panel.rawValue().cut_mode, 'after_job');
    assert.equal(panel.rawValue().half_cut, true);
    assert.equal(panel.rawValue().chain_print, false);
    assert.equal(container.querySelector('details.more').open, true, '切换切割方式重渲染后折叠块仍保持展开');

    const endToggle = container.querySelector('[data-cut-ui="end_cut"]');
    endToggle.checked = false;
    endToggle.dispatchEvent({ type: 'input' });
    assert.equal(panel.rawValue().cut_mode, 'none');
    assert.equal(panel.rawValue().half_cut, true);
    assert.equal(panel.rawValue().chain_print, true);
    assert.equal(container.querySelector('details.more').open, true);

    const poolHost = doc.createElement('div');
    doc.body.append(poolHost);
    let activeTarget = printer;
    const pool = mountPrintPool({ container: poolHost, prefix: 'test-pool', getPrinters: () => [printer], getTarget: () => activeTarget });
    pool.refresh();
    const poolFold = poolHost.querySelector('details.fold');
    assert.equal(poolFold.open, false);
    poolFold.open = true;
    poolFold.dispatchEvent({ type: 'toggle', bubbles: false });
    activeTarget = { ...printer, adapter: 'ipp' };
    pool.refresh();
    resetFoldStateCache();
    activeTarget = printer;
    pool.refresh();
    const foldAfterRestore = poolHost.querySelector('details.fold');
    assert.equal(foldAfterRestore.open, true, '打印池折叠块在切机和刷新后保持展开');
    pool.refresh();
    assert.equal(poolHost.querySelector('details.fold'), foldAfterRestore, '数据未变时轮询刷新不重建打印池 DOM');
  });
});

test('Epson 打印参数面板：合并浓度与独立复选框、隐藏连续半切，仅在不切割时显示结束后切断', async () => {
  await withMockBrowser(async ({ doc }) => {
    const cap = epsonCap();
    const printer = { id: 'e-1', name: 'Epson Z5000', adapter: 'epson_labelworks', model: 'LW-Z5000', endpoint: 'tcp://192.0.2.2:9100', media_width_mm: 24, last_seen: 1, enabled: true };
    const container = doc.createElement('div');
    doc.body.append(container);
    const panel = mountPrintSettings({ container, prefix: 'eps-ps', api: async () => cap });
    await panel.setPrinter(printer);

    assert.match(container.innerHTML, /<h3>打印设置/);
    assert.doesNotMatch(container.innerHTML, /专有/);
    assert.match(container.innerHTML, /打印浓度/);
    assert.match(container.innerHTML, /半切异常（全切检测）/);
    assert.match(container.innerHTML, /智能感应裁切/);
    assert.doesNotMatch(container.innerHTML, /连续半切/, '连续半切已归并入“半切”，不再单独显示');
    assert.equal(container.querySelector('[data-cut-ui="end_cut"]'), null, 'Epson 全切下不显示结束后切断开关');

    container.querySelector('#eps-ps-cut-style').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="half"]').dispatchEvent({ type: 'click' });
    assert.equal(panel.rawValue().cut_mode, 'after_job');
    assert.equal(panel.rawValue().half_cut, true);
    assert.equal(panel.rawValue().half_cut_continuous, true);
    assert.equal(container.querySelector('[data-cut-ui="end_cut"]'), null);

    container.querySelector('#eps-ps-cut-style').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="none"]').dispatchEvent({ type: 'click' });
    assert.equal(panel.rawValue().cut_mode, 'after_job');
    assert.equal(panel.rawValue().half_cut, false);
    assert.equal(panel.rawValue().half_cut_continuous, false);
    const endToggle = container.querySelector('[data-cut-ui="end_cut"]');
    assert.ok(endToggle, 'Epson 不切割时显示结束后切断标签带');
    assert.equal(endToggle.checked, true);

    endToggle.checked = false;
    endToggle.dispatchEvent({ type: 'input' });
    assert.equal(panel.rawValue().cut_mode, 'none');
    assert.equal(panel.rawValue().half_cut, false);
  });
});
