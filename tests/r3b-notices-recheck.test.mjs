import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { setModels, summarizeSyncToast, syncPrinterTarget } from '../web/app-common.js';
import { renderJobStatusCellHtml } from '../web/app-jobs.js';
import { computeLiveQuickPreCutPad, measureCanvasLeadingBlankDots } from '../web/epson-precut-ui.js';
import { NOTICE_DETAIL_CATALOG, inferNoticeCategory, resolveNoticeDetail } from '../web/notice-details.js';
import { defaultPrintSettings, mountPrintSettings } from '../web/print-settings.js';
import { setSupplies } from '../web/supply-art.js';
import { hideToast, noticeSource, shouldClearAlert, toast } from '../web/ui.js';

function createMiniDom() {
  class MiniNode {
    constructor(tag = 'DIV') {
      this.tagName = tag.toUpperCase();
      this.id = '';
      this.className = '';
      this.hidden = false;
      this.disabled = false;
      this.checked = false;
      this.value = '';
      this.type = '';
      this.children = [];
      this.parentElement = null;
      this.attrs = new Map();
      this.style = {};
      this._text = '';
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
      const str = String(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'type') this.type = str;
      if (name === 'value') this.value = str;
      if (name === 'disabled') this.disabled = true;
      if (name === 'hidden') this.hidden = true;
    }
    getAttribute(name) {
      if (name === 'id' && this.id) return this.id;
      if (name === 'class' && this.className) return this.className;
      return this.attrs.has(name) ? this.attrs.get(name) : null;
    }
    removeAttribute(name) {
      this.attrs.delete(name);
      if (name === 'disabled') this.disabled = false;
      if (name === 'hidden') this.hidden = false;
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
    get isConnected() {
      let cur = this;
      while (cur) { if (cur === body) return true; cur = cur.parentElement; }
      return false;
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
    }
    set innerHTML(html) {
      if (this.children.some((c) => c.contains(doc.activeElement))) doc.activeElement = body;
      for (const c of this.children) c.parentElement = null;
      this.children = [];
      this._text = '';
      const src = String(html || '');
      const stack = [this];
      const tokenRe = /<(\/)?([a-zA-Z0-9-]+)([^>]*)>|([^<]+)/g;
      const voidTags = new Set(['INPUT', 'IMG', 'BR', 'HR', 'PATH']);
      let m;
      while ((m = tokenRe.exec(src))) {
        const cur = stack[stack.length - 1];
        if (m[4]) {
          const t = m[4].replaceAll('&amp;', '&').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&quot;', '"');
          if (t.trim()) {
            const textNode = new MiniNode('#TEXT');
            textNode._text = t;
            cur.append(textNode);
          }
          continue;
        }
        const closing = Boolean(m[1]);
        const tag = m[2].toUpperCase();
        const attrText = m[3] || '';
        const selfClosing = attrText.trim().endsWith('/') || voidTags.has(tag);
        if (closing) {
          for (let i = stack.length - 1; i > 0; i--) {
            if (stack[i].tagName === tag) { stack.length = i; break; }
          }
          continue;
        }
        const el = new MiniNode(tag);
        const attrRe = /([a-zA-Z0-9_:-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;
        let am;
        while ((am = attrRe.exec(attrText))) {
          if (am[1] === '/') continue;
          el.setAttribute(am[1], am[2] ?? am[3] ?? am[4] ?? '');
        }
        cur.append(el);
        if (!selfClosing) stack.push(el);
      }
    }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((l) => !(l.type === type && l.fn === fn));
    }
    getBoundingClientRect() { return { left: 10, top: 10, right: 120, bottom: 40, width: 110, height: 30 }; }
    focus() { doc.activeElement = this; }
    dispatchEvent(event) {
      const ev = {
        type: event.type,
        key: event.key || '',
        target: event.target || this,
        relatedTarget: event.relatedTarget || null,
        bubbles: Boolean(event.bubbles),
        defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this._stopped = true; },
      };
      let cur = this;
      while (cur) {
        ev.currentTarget = cur;
        for (const l of [...cur._listeners]) {
          if (l.type === ev.type) l.fn(ev);
        }
        if (ev.type === 'click' && cur.onclick) cur.onclick(ev);
        if (!ev.bubbles || ev._stopped) break;
        cur = cur.parentElement;
      }
      return !ev.defaultPrevented;
    }
    click() {
      if (this.disabled) return;
      this.dispatchEvent({ type: 'click', bubbles: true });
    }
    matches(sel) {
      if (sel.startsWith('#')) return this.id === sel.slice(1);
      if (sel.startsWith('.')) return this.classList.contains(sel.slice(1));
      const attrEq = sel.match(/^\[([a-zA-Z0-9_-]+)(?:="([^"]*)")?\]$/);
      if (attrEq) {
        const val = this.getAttribute(attrEq[1]);
        return attrEq[2] === undefined ? val !== null : val === attrEq[2];
      }
      return this.tagName === sel.toUpperCase();
    }
    closest(sel) {
      let cur = this;
      while (cur) { if (cur.matches?.(sel)) return cur; cur = cur.parentElement; }
      return null;
    }
    querySelectorAll(sel) {
      const out = [];
      const walk = (node) => {
        for (const c of node.children) {
          if (c.matches?.(sel)) out.push(c);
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
  toastEl.className = 'toast';
  toastEl.hidden = true;
  body.append(toastEl);
  const doc = {
    body,
    activeElement: body,
    createElement: (tag) => new MiniNode(tag),
    createTextNode: (text) => { const n = new MiniNode('#TEXT'); n._text = String(text ?? ''); return n; },
    getElementById(id) {
      if (body.id === id) return body;
      const walk = (node) => {
        for (const c of node.children) {
          if (c.id === id) return c;
          const hit = walk(c);
          if (hit) return hit;
        }
        return null;
      };
      return walk(body);
    },
    querySelector: (sel) => body.querySelector(sel),
    querySelectorAll: (sel) => body.querySelectorAll(sel),
    addEventListener() {},
    removeEventListener() {},
  };
  return { doc, body, toastEl };
}

function brotherCaps({ widthMm = 12, mediaType = 1, pts = 150, mode = 'standard' } = {}) {
  return {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    default_settings: { ...defaultPrintSettings(), mode, cut_mode: 'each_label', margin_mm: 2 },
    modes: [
      { id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: pts, min_length_dots: 57, max_length_dots: 14145 },
      { id: 'fast', label: '高速', feed_dpi: 180, head_dpi: 360, printable_height_points: pts, min_length_dots: 29, max_length_dots: 7072 },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'fast'] },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'none'] },
      margin_mm: { supported: true, min: 0, max: 50, step: 0.5, default: 2 },
      mirror: { supported: true },
      expected_media_type: { supported: true, values: [{ value: 1, label: '覆膜带' }, { value: 4, label: '布带' }] },
    },
    loaded_media: { source: 'brother_status', width_mm: widthMm, media_type: mediaType, media_type_name: '覆膜带' },
    configuration_sources: ['device', 'current'],
    warnings: [],
  };
}

test('Blocker 6 (原生): 等待中手改设置/切机丢弃迟到响应，且第二次无变化匹配保留第一次撤销快照', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, body } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  setSupplies({ note: '', manufacturers: [] });

  try {
    const container = doc.createElement('div');
    body.append(container);
    const caps1 = brotherCaps({ widthMm: 12, pts: 150 });
    const caps2 = brotherCaps({ widthMm: 24, pts: 278 });
    const pending = [];
    const panel = mountPrintSettings({
      container,
      prefix: 'b6-ps',
      api: async (path) => {
        if (path.includes('pt-1/print-capabilities')) return caps1;
        if (path.includes('pt-2/print-capabilities')) return caps2;
        if (path.endsWith('/print-configuration')) {
          return new Promise((resolve, reject) => pending.push({ resolve, reject }));
        }
        throw new Error(`unexpected ${path}`);
      },
    });
    const p1 = { id: 'pt-1', name: 'P1', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.10:9100', media_width_mm: 12, last_seen: 1, enabled: true };
    const p2 = { id: 'pt-2', name: 'P2', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.11:9100', media_width_mm: 24, last_seen: 1, enabled: true };
    await panel.setPrinter(p1);

    // 1. 2 mm -> match -> edit to 7 mm while waiting -> late 5 mm response discarded (returns null, stays 7 mm)
    const marginInput = container.querySelector('[data-print-setting="margin_mm"]');
    marginInput.value = '2';
    marginInput.dispatchEvent({ type: 'input', bubbles: true });
    assert.equal(panel.rawValue().margin_mm, 2);

    const pLate = panel.autoConfigure('device');
    assert.equal(pending.length, 1);
    marginInput.value = '7';
    marginInput.dispatchEvent({ type: 'input', bubbles: true });
    assert.equal(panel.rawValue().margin_mm, 7);

    pending[0].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: 5 },
      changes: [{ field: 'margin_mm', from: 2, to: 5, reason: '匹配' }],
      warnings: [],
      unresolved: [],
    });
    const lateResult = await pLate;
    assert.equal(lateResult, null, 'stale match response must return null so callers suppress toasts');
    assert.equal(panel.rawValue().margin_mm, 7);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, true);

    // 2. Match 1 changes 7 -> 5; Match 2 returns 5 (no-op) -> undo still restores 7
    const m1 = panel.autoConfigure('device');
    pending[1].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: 5 },
      changes: [{ field: 'margin_mm', from: 7, to: 5, reason: '匹配' }],
      warnings: [],
      unresolved: [],
    });
    const r1 = await m1;
    assert.deepEqual(r1, ['设备边距']);
    assert.equal(panel.rawValue().margin_mm, 5);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, false);

    const m2 = panel.autoConfigure('device');
    pending[2].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: 5 },
      changes: [],
      warnings: [],
      unresolved: [],
    });
    const r2 = await m2;
    assert.deepEqual(r2, []);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, false, 'no-op second match must keep first undo snapshot');
    doc.getElementById('b6-ps-undo').click();
    assert.equal(panel.rawValue().margin_mm, 7);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, true);

    // 3. Switch printer while match in flight (p1 -> p2 -> p1) -> late response discarded
    const mSwitch = panel.autoConfigure('device');
    await panel.setPrinter(p2);
    await panel.setPrinter(p1);
    pending[3].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', margin_mm: 9 },
      changes: [{ field: 'margin_mm', from: 7, to: 9, reason: '迟到' }],
      warnings: [],
      unresolved: [],
    });
    assert.equal(await mSwitch, null);
    assert.equal(panel.rawValue().margin_mm, 7);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, true);

    // 4. Concurrent match: request 1 started, then request 2 started; request 2 resolves first, request 1 arrives late -> ignored
    const c1 = panel.autoConfigure('device');
    const c2 = panel.autoConfigure('device');
    assert.equal(pending.length, 6);
    pending[5].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', margin_mm: 4 },
      changes: [{ field: 'margin_mm', from: 7, to: 4, reason: '最新' }],
      warnings: [],
      unresolved: [],
    });
    assert.deepEqual(await c2, ['设备边距']);
    assert.equal(panel.rawValue().margin_mm, 4);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, false);

    pending[4].resolve({
      source: 'device',
      apply_allowed: true,
      proposed_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', margin_mm: 9 },
      changes: [{ field: 'margin_mm', from: 7, to: 9, reason: '过期' }],
      warnings: [],
      unresolved: [],
    });
    assert.equal(await c1, null);
    assert.equal(panel.rawValue().margin_mm, 4);
    assert.equal(doc.getElementById('b6-ps-undo').hidden, false);
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('Toast 2: 焦点复用（无关提示出现与消失时不丢关闭按钮焦点）、操作+对象来源隔离、批量失败可展开详情', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  try {
    hideToast();

    // 1. Focus preservation on .toast-close across transient appear + auto-dismiss
    toast('设备 A：同步失败', { tone: 'error', source: 'sync:p-a' });
    const closeBtn = toastEl.querySelector('.toast-close');
    assert.ok(closeBtn, 'alert toast must have close button');
    closeBtn.focus();
    assert.equal(doc.activeElement, closeBtn);

    // Unrelated success toast arrives -> must NOT destroy closeBtn or drop focus
    toast('已保存草稿', { tone: 'success', source: 'draft-save:d-1' });
    assert.equal(doc.activeElement, closeBtn, 'focus must stay on same .toast-close node when transient toast appears');
    assert.equal(toastEl.querySelector('.toast-close'), closeBtn, 'close button node must be reused');

    // Different-object same-op success (sync:p-b) must NOT clear sync:p-a error
    toast('设备 B：已同步', { tone: 'success', source: 'sync:p-b' });
    assert.match(toastEl.textContent, /设备 A：同步失败/, 'sync:p-b success must not clear sync:p-a error');
    assert.equal(doc.activeElement, closeBtn, 'focus must stay on .toast-close after sync:p-b toast');

    // Sourceless success toast must NOT clear sync:p-a error
    toast('已完成', { tone: 'success' });
    assert.match(toastEl.textContent, /设备 A：同步失败/, 'sourceless success must not clear alert');

    // Transient auto-dismisses after 6s -> focus STILL on same closeBtn
    t.mock.timers.tick(6000);
    assert.equal(doc.activeElement, closeBtn, 'focus must stay on same .toast-close node after transient toast vanishes');

    // Same-op + same-object success (sync:p-a) DOES clear sync:p-a error
    toast('设备 A：已同步', { tone: 'success', source: 'sync:p-a' });
    assert.doesNotMatch(toastEl.textContent, /设备 A：同步失败/);
    assert.match(toastEl.textContent, /设备 A：已同步/);

    // 2. Bulk failure details: concise headline with expandable detail list
    const details = Array.from({ length: 80 }, (_, idx) => ({
      title: `标签机-${idx + 1}`,
      detail: '无法连接设备',
    }));
    toast('80 台同步失败', { tone: 'error', source: 'sync:all', details });
    const toggleBtn = toastEl.querySelector('.toast-toggle');
    assert.ok(toggleBtn, 'alert toast with details must render expandable .toast-toggle button');
    assert.equal(toggleBtn.getAttribute('aria-expanded'), 'false');
    const detailPanel = toastEl.querySelector('.toast-detail');
    assert.ok(detailPanel, 'alert toast with details must render .toast-detail panel');
    assert.equal(detailPanel.hidden, true, 'detail panel starts collapsed');

    // Focus toggle button and click to expand -> detail visible and focus stays on same toggle button
    toggleBtn.focus();
    toggleBtn.click();
    assert.equal(toggleBtn.getAttribute('aria-expanded'), 'true');
    assert.equal(detailPanel.hidden, false);
    assert.match(detailPanel.textContent, /标签机-1/);
    assert.match(detailPanel.textContent, /标签机-80/);
    assert.equal(doc.activeElement, toggleBtn, 'expanding toast detail must preserve focus on toggle button');

    // Unrelated transient toast arrives while expanded -> stays expanded and keeps focus on toggleBtn
    toast('已复制', { tone: 'info' });
    assert.equal(detailPanel.hidden, false, 'detail panel must remain expanded when transient toast arrives');
    assert.equal(doc.activeElement, toggleBtn);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('Toast 2b: 探测成功但更新带宽返回 500 必须报 error，设备 A/B 来源隔离，80 台批量失败只显数量与可展开详情', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  setModels([
    { adapter: 'brother_raster', model: 'PT-P950NW', manufacturer: 'Brother', widths: [12, 24] },
  ]);

  try {
    hideToast();
    const printerA = {
      id: 'p-a',
      name: '标签机 A',
      manufacturer: 'Brother',
      model: 'PT-P950NW',
      location: '',
      adapter: 'brother_raster',
      endpoint: 'tcp://192.0.2.10:9100',
      web_url: null,
      media_width_mm: 12,
      enabled: true,
    };
    const printerB = { ...printerA, id: 'p-b', name: '标签机 B', endpoint: 'tcp://192.0.2.11:9100' };

    // 1. Multi-step failure: probe succeeds with new width 24 mm, PUT /api/printers/p-a returns HTTP 500
    const resA = await syncPrinterTarget(printerA, {
      api: async (path, method) => {
        if (path === '/api/printers/p-a/probe' && method === 'POST') {
          return { ...printerA, capabilities: { media_width_mm: 24 } };
        }
        if (path === '/api/printers/p-a' && method === 'PUT') {
          const err = new Error('保存失败');
          err.http = 500;
          throw err;
        }
        throw new Error(`unexpected ${method} ${path}`);
      },
    });
    assert.equal(resA.ok, false, 'width PUT 500 must fail sync result');
    assert.equal(resA.widthFailed, true);
    const toastA = summarizeSyncToast([resA]);
    assert.equal(toastA.options.tone, 'error', 'width PUT 500 must emit error tone, never success');
    assert.equal(toastA.options.source, noticeSource('sync', 'p-a'));
    assert.ok([...toastA.message].length <= 20, `single failure headline too long: ${toastA.message}`);
    assert.equal(toastA.options.details.length, 1);
    assert.match(toastA.options.details[0].detail, /带宽更新失败/);

    toast(toastA.message, toastA.action, toastA.options);
    assert.equal(toastEl.getAttribute('role'), 'alert');
    assert.match(toastEl.textContent, /带宽更新失败/);

    // 2. Syncing device B succeeds -> must NOT clear device A's error alert
    const resB = await syncPrinterTarget(printerB, {
      api: async (path, method) => {
        if (path === '/api/printers/p-b/probe' && method === 'POST') {
          return { ...printerB, capabilities: { media_width_mm: 12 } };
        }
        throw new Error(`unexpected ${method} ${path}`);
      },
    });
    assert.equal(resB.ok, true);
    const toastB = summarizeSyncToast([resB]);
    assert.equal(toastB.options.tone, 'success');
    assert.equal(toastB.options.source, 'sync:p-b');
    toast(toastB.message, toastB.action, toastB.options);
    assert.match(toastEl.textContent, /带宽更新失败/, 'sync:p-b success must NOT clear sync:p-a error');
    assert.match(toastEl.textContent, /标签机 B：已同步/);

    // 3. Bulk sync where both A and B succeed clears prior sync:p-a alert via clearsSources
    const okA = { ...resA, ok: true, widthFailed: false, notes: [] };
    const bulkOk = summarizeSyncToast([okA, resB]);
    assert.equal(bulkOk.options.tone, 'success');
    assert.equal(bulkOk.options.source, undefined);
    assert.equal(shouldClearAlert('sync:p-a', bulkOk.options.tone, bulkOk.options.source ?? '', bulkOk.options.clearsSources), true);
    toast(bulkOk.message, bulkOk.action, bulkOk.options);
    assert.doesNotMatch(toastEl.textContent, /带宽更新失败/, 'bulk sync success including p-a clears p-a alert');

    // 4. 80 printers fail simultaneously -> headline is concise count ("80 台同步失败"), all 80 in expandable details
    const eightyFailed = Array.from({ length: 80 }, (_, idx) => ({
      id: `p-${idx + 1}`,
      name: `车间北线标签打印机-${idx + 1}`,
      notes: ['无法连接设备'],
      ok: false,
      blocked: false,
      warn: false,
      widthFailed: false,
      printer: null,
    }));
    const bulkFail = summarizeSyncToast(eightyFailed);
    assert.equal(bulkFail.options.tone, 'error');
    assert.equal(bulkFail.options.source, undefined);
    assert.equal(bulkFail.options.sources.length, 80);
    assert.equal(bulkFail.message, '80 台同步失败');
    assert.ok([...bulkFail.message].length <= 15);
    assert.equal(bulkFail.options.details.length, 80);

    // 5. CSS layout contract: max-height + internal scrolling + fixed head + narrow viewport bounds
    const css = fs.readFileSync(new URL('../web/style.css', import.meta.url), 'utf8');
    assert.match(css, /\.toast\{[^}]*max-height:/);
    assert.match(css, /\.toast-entry\{[^}]*max-height:/);
    assert.match(css, /\.toast-head\{[^}]*flex:none/);
    assert.match(css, /\.toast-detail\{[^}]*overflow-y:auto/);
    assert.match(css, /@media\(max-width:640px\)\{[\s\S]*\.toast\{[^}]*max-height:/);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('Status 3: 非阻断维护与提醒类告警（FBPL 坏点、设备告警、TD/RJ 未知耗材、MIB 保养逾期/出纸盒将满）不写停机或暂停，Epson 不支持大卷为 media_mismatch', () => {
  const nonBlockingCases = [
    { message: '打印头存在坏点', code: 'fbpl_warn:0x60', action: '请清洁或检修打印头' },
    { message: '设备告警', code: 'fbpl_warn:0x44', action: '请检查设备状态' },
    { message: '未知耗材', action: '请确认装载的纸张类型' },
    { message: '保养逾期' },
    { message: '出纸盒将满' },
  ];
  for (const item of nonBlockingCases) {
    assert.equal(
      inferNoticeCategory({ message: item.message, code: item.code }),
      'device_advisory',
      `expected device_advisory for ${JSON.stringify(item)}`,
    );
    const detail = resolveNoticeDetail(item.message, { code: item.code, action: item.action });
    assert.ok(detail, `detail must exist for ${item.message}`);
    assert.equal(detail.category, 'device_advisory');
    assert.doesNotMatch(detail.what, /已停止打印|已暂停|已停机|无法打印/, `non-blocking advisory must not claim stopped: ${detail.what}`);
    assert.match(detail.what, /仍可继续打印/);
  }
  assert.ok(Object.hasOwn(NOTICE_DETAIL_CATALOG, 'device_advisory'));

  // Job list + expandable job detail for normalized agent interruption
  const jobHtml = renderJobStatusCellHtml(
    {
      id: 'job-1',
      status: 'needs_review',
      detail: '打印中断（未知状态），已完 0/1 张',
      updated_at: 1_700_000_000,
    },
    { printer: { name: 'PT-P710BT' }, expanded: true },
  );
  assert.match(jobHtml, /打印中断（未知状态）/);
  assert.match(jobHtml, /打印中途中断，部分标签印出情况待核对/);
  assert.doesNotMatch(jobHtml, /0x7F|状态类型/);
});

test('Live Preview 4 (像素边界与唯一定义): 实时空白扫描与 /api/images/monochrome 共用 BT.709 灰度合成及阈值 128', () => {
  const makeCanvas = (w, h, pixels) => {
    const data = new Uint8ClampedArray(w * h * 4).fill(255);
    for (const [x, y, r, g, b, a = 255] of pixels) {
      const idx = (y * w + x) * 4;
      data[idx] = r; data[idx + 1] = g; data[idx + 2] = b; data[idx + 3] = a;
    }
    return { width: w, height: h, getContext: () => ({ getImageData: () => ({ data }) }) };
  };
  const cap = {
    native: true,
    adapter: 'epson_labelworks',
    model: 'LW-Z5000',
    loaded_media: { width_mm: 24, media_type: 16 },
    fields: {
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      expected_media_type: { supported: true, values: [{ value: 16, label: '自覆膜', pre_print_cut_supported: true }] },
      pre_print_cut: { supported: true, default: true, head_to_cutter_mm: 5.08, head_to_cutter_dots: 60 },
    },
  };
  const profile = {
    id: 'fast', feed_dpi: 300, head_dpi: 300, printable_height_points: 240,
    min_length_dots: 1, max_length_dots: 11811, tape_width_mm: 24,
    label_shape: { kind: 'self_laminating', laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false } },
  };
  const settings = { cut_mode: 'each_label', pre_print_cut: false, mirror: false, expected_media_type: 16 };

  // 1) Anti-aliased gray in [128, 139] inside white zone must NOT count as ink; 127 MUST count as ink.
  const cAa = makeCanvas(248, 240, [
    [26, 59, 135, 135, 135, 255],
    [28, 59, 128, 128, 128, 255],
    [90, 59, 127, 127, 127, 255],
  ]);
  assert.equal(measureCanvasLeadingBlankDots(cAa, { profile, capabilities: cap, settings }), 90);
  assert.deepEqual(computeLiveQuickPreCutPad({ canvas: cAa, capabilities: cap, settings, profile }), { padDots: 0, padMm: 0 });

  // 2) BT.709 vs BT.601 discriminator: rgb(0, 185, 0) has BT.709=132 (white) vs BT.601=108.6 (ink);
  //    rgb(255, 100, 0) has BT.709=126 (ink) vs BT.601=134.9 (white at 128).
  const cColor = makeCanvas(100, 10, [
    [10, 5, 0, 185, 0, 255],
    [25, 5, 255, 100, 0, 255],
  ]);
  assert.equal(measureCanvasLeadingBlankDots(cColor), 25);

  // 3) Alpha compositing on white: black @ alpha 127 -> gray 128 (white); alpha 128 -> gray 127 (ink).
  const cAlpha = makeCanvas(100, 10, [
    [12, 5, 0, 0, 0, 127],
    [33, 5, 0, 0, 0, 128],
  ]);
  assert.equal(measureCanvasLeadingBlankDots(cAlpha), 33);

  // 4) Single source of truth: quick-print.js imports QUICK_PRINT_BW_SETTINGS instead of defining DEFAULT_BW_SETTINGS.
  const quickSrc = fs.readFileSync(new URL('../web/quick-print.js', import.meta.url), 'utf8');
  assert.doesNotMatch(quickSrc, /DEFAULT_BW_SETTINGS/);
  assert.match(quickSrc, /QUICK_PRINT_BW_SETTINGS/);
});

test('Live Preview 4 (Chrome 实测): 复审原例两行 9 及多字号/对齐下实时与正式二值化补白一致', async (t) => {
  const chromeBin = ['/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser'].find((p) => fs.existsSync(p));
  if (!chromeBin) { t.skip('headless chrome unavailable'); return; }
  const execFileAsync = promisify(execFile);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const mime = { '.html': 'text/html', '.js': 'application/javascript', '.css': 'text/css' };
  const html = `<!doctype html><meta charset="utf-8"><canvas id="c"></canvas><script type="module">
import { renderQuickText } from "/web/quick-print.js";
import { computeLiveQuickPreCutPad, measureCanvasLeadingBlankDots } from "/web/epson-precut-ui.js";
function rustOfficial(canvas, { maxY, mirror }) {
  const w = canvas.width, h = canvas.height;
  const data = canvas.getContext("2d").getImageData(0, 0, w, h).data;
  let blank = w;
  outer: for (let step = 0; step < w; step++) {
    const x = mirror ? (w - 1 - step) : step;
    for (let y = 0; y < maxY; y++) {
      const i = (y * w + x) * 4;
      const luma = Math.trunc((data[i] * 2126 + data[i + 1] * 7152 + data[i + 2] * 722 + 5000) / 10000);
      const a = data[i + 3];
      const onWhite = a === 255 ? luma : Math.trunc((luma * a + 255 * (255 - a) + 127) / 255);
      if ((onWhite < 128 ? 0 : 255) < 140) { blank = step; break outer; }
    }
  }
  return { blank, padDots: Math.max(0, 60 - blank) };
}
const cases = [
  { name: "repro_9x2_5mm_left", text: "9\\n9", length_mm: 21, font_mm: 5, align: "left", media: 16, mirror: false },
  { name: "repro_9x2_5mm_right_mirror", text: "9\\n9", length_mm: 21, font_mm: 5, align: "right", media: 16, mirror: true },
  { name: "9x2_3mm_left", text: "9\\n9", length_mm: 21, font_mm: 3, align: "left", media: 16, mirror: false },
  { name: "9x2_5mm_center", text: "9\\n9", length_mm: 21, font_mm: 5, align: "center", media: 16, mirror: false },
  { name: "9x2_5mm_right", text: "9\\n9", length_mm: 21, font_mm: 5, align: "right", media: 16, mirror: false },
  { name: "9x2_8mm_left", text: "9\\n9", length_mm: 21, font_mm: 8, align: "left", media: 16, mirror: false },
  { name: "std_4mm_left", text: "A\\n9", length_mm: 21, font_mm: 4, align: "left", media: 0, mirror: false },
  { name: "std_6mm_center", text: "9\\n9", length_mm: 25, font_mm: 6, align: "center", media: 0, mirror: false },
  { name: "std_7mm_right_mirror", text: "9\\n9", length_mm: 25, font_mm: 7, align: "right", media: 0, mirror: true },
];
const canvas = document.getElementById("c");
const out = cases.map((tc) => {
  const cap = {
    native: true, adapter: "epson_labelworks", model: "LW-Z5000",
    loaded_media: { width_mm: 24, media_type: tc.media },
    fields: {
      cut_mode: { supported: true, values: ["each_label", "after_job", "every_n", "none"] },
      expected_media_type: { supported: true, values: [{ value: tc.media, label: "带", pre_print_cut_supported: true }] },
      pre_print_cut: { supported: true, default: true, head_to_cutter_mm: 5.08, head_to_cutter_dots: 60 },
    },
  };
  const profile = {
    id: "fast", feed_dpi: 300, head_dpi: 300, printable_height_points: 240,
    min_length_dots: 1, max_length_dots: 11811, tape_width_mm: 24,
    ...(tc.media === 16 ? { label_shape: { kind: "self_laminating", laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false } } } : {}),
  };
  const settings = { cut_mode: "each_label", pre_print_cut: false, mirror: tc.mirror, expected_media_type: tc.media };
  renderQuickText(canvas, { text: tc.text, length_mm: tc.length_mm, font_mm: tc.font_mm, align: tc.align, profile });
  const liveBlank = measureCanvasLeadingBlankDots(canvas, { mirror: tc.mirror, profile, capabilities: cap, settings });
  const live = computeLiveQuickPreCutPad({ canvas, capabilities: cap, settings, profile });
  const maxY = tc.media === 16 ? Math.round(5.1 * 300 / 25.4) : 240;
  const off = rustOfficial(canvas, { maxY, mirror: tc.mirror });
  return { name: tc.name, liveBlank, livePad: live.padDots, offBlank: off.blank, offPad: off.padDots };
});
document.body.textContent = "PROBE_JSON=" + JSON.stringify(out);
</script>`;
  const server = http.createServer((req, res) => {
    if (req.url === '/probe.html') { res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' }); return res.end(html); }
    const fp = path.join(root, req.url.split('?')[0]);
    if (fs.existsSync(fp) && fs.statSync(fp).isFile()) { res.writeHead(200, { 'content-type': mime[path.extname(fp)] || 'application/octet-stream' }); return res.end(fs.readFileSync(fp)); }
    res.writeHead(404); res.end('not found');
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();
  try {
    const { stdout } = await execFileAsync(chromeBin, [
      '--headless=new', '--no-sandbox', '--disable-gpu', '--dump-dom', `http://127.0.0.1:${port}/probe.html`,
    ], { maxBuffer: 4 * 1024 * 1024, timeout: 15000 });
    const m = stdout.match(/PROBE_JSON=(\[.*?\])/);
    assert.ok(m, 'Chrome probe must emit PROBE_JSON');
    const rows = JSON.parse(m[1]);
    for (const row of rows) {
      assert.equal(row.liveBlank, row.offBlank, `${row.name}: liveBlank ${row.liveBlank} !== offBlank ${row.offBlank}`);
      assert.equal(row.livePad, row.offPad, `${row.name}: livePad ${row.livePad} !== offPad ${row.offPad}`);
    }
    const repro = rows.find((r) => r.name === 'repro_9x2_5mm_left');
    assert.equal(repro.livePad, 0);
  } finally {
    server.close();
  }
});
