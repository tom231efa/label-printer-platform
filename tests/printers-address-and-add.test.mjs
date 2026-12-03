import test from 'node:test';
import assert from 'node:assert/strict';
import { setModels } from '../web/app-common.js';
import { mountPrinters } from '../web/app-printers.js';

function createPrintersDom() {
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
    close() { this.open = false; }
    focus() {}
    select() {}
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    dispatchEvent(event) {
      const ev = {
        bubbles: true, cancelable: true, defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
        ...event, target: event.target || this,
      };
      const propHandler = this[`on${ev.type}`];
      if (typeof propHandler === 'function') propHandler(ev);
      for (const entry of [...this._listeners]) if (entry.type === ev.type) entry.fn(ev);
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
    set textContent(v) { this._text = String(v ?? ''); this.children = []; }
    get textContent() {
      return this.children.length ? `${this._text}${this.children.map((c) => c.textContent).join('')}` : this._text;
    }
    set innerHTML(html) {
      this._html = String(html);
      this._text = '';
      this.replaceChildren(...parseHtml(this._html, (t) => new MockNode(t)));
      const selects = this.tagName === 'SELECT' ? [this] : this.querySelectorAll('select');
      for (const select of selects) {
        const opts = select.querySelectorAll('option');
        const sel = opts.find((o) => o.getAttribute('selected') !== null) || opts[0];
        select.value = sel ? sel.value : '';
      }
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

  const body = new MockNode('BODY');
  for (const [tag, id] of [
    ['dialog', 'printer-dialog'],
    ['dialog', 'discovery-dialog'],
    ['aside', 'printer-panel'],
    ['div', 'printer-panel-backdrop'],
    ['div', 'printer-actions'],
    ['span', 'printer-total'],
    ['div', 'printer-list'],
  ]) {
    const el = new MockNode(tag);
    el.id = id;
    body.append(el);
  }
  const doc = {
    body,
    _listeners: [],
    createElement: (tag) => new MockNode(tag),
    addEventListener(type, fn) { this._listeners.push({ type, fn }); },
    getElementById: (id) => body.querySelector(`#${id}`),
    querySelectorAll: (sel) => body.querySelectorAll(sel),
    querySelector: (sel) => body.querySelector(sel),
  };
  return doc;
}

async function withPrintersDom(fn) {
  const prevDoc = globalThis.document;
  const prevCss = globalThis.CSS;
  const prevAdd = globalThis.addEventListener;
  const doc = createPrintersDom();
  globalThis.document = doc;
  globalThis.CSS = { escape: (s) => String(s) };
  globalThis.addEventListener = () => {};
  try {
    return await fn(doc);
  } finally {
    globalThis.document = prevDoc;
    globalThis.CSS = prevCss;
    globalThis.addEventListener = prevAdd;
  }
}

test('A-3: 设备列表的地址列只显示局域网主机地址，代理显示代理名，详情保留完整地址', async () => {
  setModels([
    { manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', native: true, widths: [12, 24], default_width: 24, port: 9100, proof: 'device' },
    { manufacturer: 'Epson', model: 'LW-Z5000', adapter: 'epson_labelworks', native: true, widths: [12, 24], default_width: 24, port: 9100, proof: 'device' },
  ]);
  const printersData = [
    { id: 'p-lan', name: '前台 PT', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.20:9100', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} },
    { id: 'p-ipp', name: '文档机', manufacturer: 'Office', model: 'IPP-1', adapter: 'ipp', endpoint: 'ipp://192.0.2.30:631/ipp/print', status: 'ready', enabled: true, capabilities: {} },
    { id: 'p-v6', name: 'IPv6 机', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://[2001:db8::10]:9100', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} },
    { id: 'p-agent', name: 'USB 机', manufacturer: 'Epson', model: 'LW-Z5000', adapter: 'epson_labelworks', endpoint: 'agent://ag1/usb/dev1', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} },
  ];
  await withPrintersDom(async (doc) => {
    const state = { printers: printersData, search: '', syncing: new Set() };
    const view = mountPrinters({
      api: async () => ({}),
      state,
      toast: () => {},
      printerById: (id) => state.printers.find((p) => p.id === id),
      refresh: async () => {},
      syncPrinters: async () => {},
      pageError: () => {},
      agentNameByEndpoint: (ep) => (ep.startsWith('agent://ag1/') ? '前台电脑' : ''),
    });
    view.render();

    const cellText = (id) => doc.querySelector(`tr[data-printer-row="${id}"]`).querySelector('td[data-label="地址"]').textContent.trim();
    assert.equal(cellText('p-lan'), '192.0.2.20');
    assert.equal(cellText('p-ipp'), '192.0.2.30');
    assert.equal(cellText('p-v6'), '2001:db8::10');
    assert.equal(cellText('p-agent'), '代理 · 前台电脑');

    // Details panel preserves full endpoint for non-agent printers.
    view.openPanel('p-ipp');
    const panelHtml = doc.getElementById('printer-panel').innerHTML;
    assert.match(panelHtml, /<dt>地址<\/dt><dd>ipp:\/\/192\.0\.2\.30:631\/ipp\/print<\/dd>/);

    view.openPanel('p-lan');
    const lanPanelHtml = doc.getElementById('printer-panel').innerHTML;
    assert.match(lanPanelHtml, /<dt>地址<\/dt><dd>tcp:\/\/192\.0\.2\.20:9100<\/dd>/);
  });
});

test('A-1: 手动添加设备默认选择“自动”，只按地址提交后端识别；失败后可改选具体机型', async () => {
  setModels([
    { manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', native: true, widths: [12, 24], default_width: 24, port: 9100, proof: 'device' },
    { manufacturer: 'Epson', model: 'LW-Z5000', adapter: 'epson_labelworks', native: true, widths: [12, 24], default_width: 24, port: 9100, proof: 'device' },
  ]);

  await withPrintersDom(async (doc) => {
    const calls = [];
    let failAuto = false;
    const state = { printers: [], search: '', syncing: new Set() };
    const view = mountPrinters({
      api: async (path, method, body) => {
        calls.push({ path, method, body });
        if (failAuto && body?.adapter === 'auto') {
          throw new Error('设备无响应，请检查地址或手动选择');
        }
        return { id: 'p-new', enabled: true, ...body };
      },
      state,
      toast: () => {},
      printerById: (id) => state.printers.find((p) => p.id === id),
      refresh: async () => {},
      syncPrinters: async () => {},
      pageError: () => {},
    });

    // 1. Add dialog defaults to "自动" and shows IP input without forcing a Brother model.
    view.openDialog();
    const dialog = doc.getElementById('printer-dialog');
    const kindSelect = dialog.querySelector('#printer-kind');
    assert.equal(kindSelect.value, 'auto', 'add-printer dialog must default to auto');
    assert.equal(kindSelect.querySelector('option[value="auto"]')?.textContent, '自动');
    assert.equal(dialog.querySelector('#printer-ip-field').hidden, false);
    assert.equal(dialog.querySelector('#printer-uri-field').hidden, true);
    assert.equal(dialog.querySelector('#printer-width-field').hidden, true);
    assert.equal(dialog.querySelector('#printer-port-field').hidden, true);

    dialog.querySelector('#printer-ip').value = '192.0.2.55';
    const submitBtn = dialog.querySelector('button[type="submit"]');
    await dialog.querySelector('#printer-form').onsubmit({ preventDefault() {}, submitter: submitBtn });
    assert.equal(calls.length, 1);
    assert.equal(calls[0].path, '/api/printers');
    assert.equal(calls[0].method, 'POST');
    assert.equal(calls[0].body.adapter, 'auto');
    assert.equal(calls[0].body.address, '192.0.2.55');
    assert.equal(dialog.open, false);

    // 2. When auto-detect fails, error shows and user can switch dropdown to explicit model.
    failAuto = true;
    view.openDialog();
    dialog.querySelector('#printer-ip').value = '192.0.2.88';
    const submitBtn2 = dialog.querySelector('button[type="submit"]');
    await dialog.querySelector('#printer-form').onsubmit({ preventDefault() {}, submitter: submitBtn2 });
    assert.equal(dialog.open, true, 'dialog must stay open when auto-detect fails');
    assert.equal(dialog.querySelector('#printer-error').textContent, '设备无响应，请检查地址或手动选择');

    const kind2 = dialog.querySelector('#printer-kind');
    kind2.value = 'epson_labelworks/LW-Z5000';
    kind2.onchange();
    assert.equal(dialog.querySelector('#printer-width-field').hidden, false);
    await dialog.querySelector('#printer-form').onsubmit({ preventDefault() {}, submitter: submitBtn2 });
    assert.equal(calls.at(-1).body.adapter, 'epson_labelworks');
    assert.equal(calls.at(-1).body.model, 'LW-Z5000');
    assert.equal(calls.at(-1).body.endpoint, 'tcp://192.0.2.88:9100');
    assert.equal(dialog.open, false);

    // 3. Editing an existing LAN printer keeps its stored model rather than switching to auto.
    view.openDialog({
      id: 'p-1',
      name: '办公室爱普生',
      manufacturer: 'Epson',
      model: 'LW-Z5000',
      adapter: 'epson_labelworks',
      endpoint: 'tcp://192.0.2.88:9100',
      media_width_mm: 24,
      enabled: true,
    });
    assert.equal(dialog.querySelector('#printer-kind').value, 'epson_labelworks/LW-Z5000');
    assert.equal(dialog.querySelector('#printer-kind option[value="auto"]'), null);
  });
});
