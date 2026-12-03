import assert from 'node:assert/strict';
import test from 'node:test';
import { createIssueController } from '../web/issues.js';
import { defaultPrintSettings, mountPrintSettings } from '../web/print-settings.js';
import { setSupplies } from '../web/supply-art.js';
import { hideToast, toast } from '../web/ui.js';
import { createUnifiedHostBridge } from '../web/unified-editor-host.js';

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
      while (cur) {
        if (cur === body) return true;
        cur = cur.parentElement;
      }
      return false;
    }
    get nextElementSibling() {
      if (!this.parentElement) return null;
      const siblings = this.parentElement.children;
      const idx = siblings.indexOf(this);
      if (idx < 0) return null;
      for (let i = idx + 1; i < siblings.length; i++) {
        if (siblings[i].tagName !== '#TEXT') return siblings[i];
      }
      return null;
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
      while (cur) {
        if (cur === this) return true;
        cur = cur.parentElement;
      }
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
          const val = am[2] ?? am[3] ?? am[4] ?? '';
          el.setAttribute(am[1], val);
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
      while (cur) {
        if (cur.matches?.(sel)) return cur;
        cur = cur.parentElement;
      }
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

  const listeners = new Map();
  const doc = {
    body,
    activeElement: body,
    createElement: (tag) => new MiniNode(tag),
    createTextNode: (text) => {
      const n = new MiniNode('#TEXT');
      n._text = String(text ?? '');
      return n;
    },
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
    addEventListener(type, fn) {
      const list = listeners.get(type) || [];
      list.push(fn);
      listeners.set(type, list);
    },
    removeEventListener(type, fn) {
      const list = listeners.get(type) || [];
      listeners.set(type, list.filter((f) => f !== fn));
    },
  };
  return { doc, body, toastEl, MiniNode };
}

function brotherCaps({ widthMm = 12, mediaType = 1, pts = 150, mode = 'standard' } = {}) {
  return {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    default_settings: { ...defaultPrintSettings(), mode, cut_mode: 'each_label' },
    modes: [
      { id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: pts, min_length_dots: 57, max_length_dots: 14145 },
      { id: 'fast', label: '高速', feed_dpi: 180, head_dpi: 360, printable_height_points: pts, min_length_dots: 29, max_length_dots: 7072 },
    ],
    fields: {
      mode: { supported: true, values: ['standard', 'fast'] },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'none'] },
      mirror: { supported: true },
      expected_media_type: { supported: true, values: [{ value: 1, label: '覆膜带' }, { value: 4, label: '布带' }] },
    },
    loaded_media: {
      source: 'brother_status',
      width_mm: widthMm,
      media_type: mediaType,
      media_type_name: '覆膜带',
      appearance: {
        kind: 'tape',
        width_mm: widthMm,
        tape: { code: 1, name: '白色', rgb: '#ffffff', finish: 'gloss' },
        text: { code: 8, name: '黑色', rgb: '#111111' },
      },
    },
    configuration_sources: ['device', 'current'],
    warnings: [],
  };
}

const SAMPLE_SUPPLIES = {
  note: '测试用耗材库',
  manufacturers: [
    {
      adapter: 'brother_raster',
      manufacturer: 'Brother',
      source: 'Brother P-touch',
      tape_colors: [{ code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' }],
      text_colors: [{ code: 8, name: '黑色', rgb: '#000000', finish: 'plain' }],
      kinds: [
        { code: 1, kind: 'tape', name: '覆膜带' },
        { code: 4, kind: 'fabric', name: '布带' },
      ],
      combinations: [
        { id: 'BlackOnWhite', text: 8, tape: 1, kind: 'tape', family: '标准' },
      ],
      media: [
        {
          id: 259, name: '12 mm', kind: 'tape', width_mm: 12, length_mm: null, media_type: null,
          models: ['PT-P950NW'], native_models: ['PT-P950NW'],
          native_specs: { 'PT-P950NW': { width_code: 12, head_dpi: 360, feed_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145, margin_dots: 14 } },
        },
        {
          id: 261, name: '24 mm', kind: 'tape', width_mm: 24, length_mm: null, media_type: null,
          models: ['PT-P950NW'], native_models: ['PT-P950NW'],
          native_specs: { 'PT-P950NW': { width_code: 24, head_dpi: 360, feed_dpi: 360, printable_height_points: 278, min_length_dots: 57, max_length_dots: 14145, margin_dots: 14 } },
        },
      ],
    },
  ],
};

test('Row 4: 原生页面手选耗材后再匹配，无论有无设置变更都保留可撤销入口并恢复耗材与设置', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const prevInnerWidth = globalThis.innerWidth;
  const prevInnerHeight = globalThis.innerHeight;
  const { doc, body } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  globalThis.innerWidth = 1280;
  globalThis.innerHeight = 800;
  setSupplies(SAMPLE_SUPPLIES);

  try {
    const container = doc.createElement('div');
    body.append(container);
    const caps = brotherCaps({ widthMm: 12, mediaType: 1, pts: 150, mode: 'fast' });
    let configMode = 'supply-only';
    const panel = mountPrintSettings({
      container,
      prefix: 'r4-ps',
      api: async (path) => {
        if (path.endsWith('/print-capabilities')) return caps;
        if (path.endsWith('/print-configuration')) {
          if (configMode === 'supply-only') {
            return {
              source: 'device',
              apply_allowed: true,
              proposed_settings: { ...defaultPrintSettings(), mode: 'fast', cut_mode: 'each_label', expected_media_type: 1 },
              changes: [],
              warnings: [],
              unresolved: [],
            };
          }
          return {
            source: 'device',
            apply_allowed: true,
            proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', expected_media_type: 1 },
            changes: [{ field: 'mode', from: 'fast', to: 'standard', reason: '匹配耗材速度' }],
            warnings: [],
            unresolved: [],
          };
        }
        throw new Error(`unexpected ${path}`);
      },
    });
    const printer = {
      id: 'pt-1', name: 'P950', adapter: 'brother_raster', model: 'PT-P950NW',
      endpoint: 'tcp://192.0.2.10:9100', media_width_mm: 12, last_seen: 1, enabled: true,
    };
    await panel.setPrinter(printer);

    // 1. Hand-pick 24 mm tape while machine has 12 mm tape; match with ZERO other setting changes.
    container.querySelector('#r4-ps-supply').dispatchEvent({ type: 'click' });
    body.querySelector('[data-art-filter="24"]').dispatchEvent({ type: 'click' });
    body.querySelector('[data-art-value="brother:tape:24:BlackOnWhite"]').dispatchEvent({ type: 'click' });
    assert.equal(panel.profile().printable_height_points, 278);

    const changed1 = await panel.autoConfigure('device');
    assert.deepEqual(changed1, ['耗材']);
    assert.equal(panel.profile().printable_height_points, 150, 'match cleared manual 24mm supply');
    assert.equal(doc.getElementById('r4-ps-undo').hidden, false, 'undo button stays visible after supply-only match');
    assert.equal(doc.getElementById('r4-ps-configuration-result').hidden, false, '6s green notice visible');

    // After 6s notice vanishes, undo button stays visible
    t.mock.timers.tick(6000);
    assert.equal(doc.getElementById('r4-ps-configuration-result').hidden, true);
    assert.equal(doc.getElementById('r4-ps-undo').hidden, false, 'undo button remains visible after 6s toast dismiss');

    // Clicking undo restores the manual 24 mm supply selection
    doc.getElementById('r4-ps-undo').click();
    assert.equal(panel.profile().printable_height_points, 278, 'undo restored 24 mm supply selection');
    assert.equal(panel.rawValue().supply_selection?.id, 'brother:tape:24:BlackOnWhite');
    assert.equal(doc.getElementById('r4-ps-undo').hidden, true, 'undo button hides after undo');

    // 2. Match WITH both supply clearing and mode change (fast -> standard)
    configMode = 'supply-and-mode';
    await panel.autoConfigure('device');
    assert.equal(panel.rawValue().mode, 'standard');
    assert.equal(panel.rawValue().supply_selection, undefined);
    assert.equal(doc.getElementById('r4-ps-undo').hidden, false, 'undo button stays visible after supply+setting match');

    // Undo restores BOTH mode and manual 24 mm supply
    doc.getElementById('r4-ps-undo').click();
    assert.equal(panel.rawValue().mode, 'fast');
    assert.equal(panel.rawValue().supply_selection?.id, 'brother:tape:24:BlackOnWhite');
    assert.equal(doc.getElementById('r4-ps-undo').hidden, true);

    // 3. Re-match, then manually toggle mirror -> undo snapshot invalidates and button hides
    await panel.autoConfigure('device');
    assert.equal(doc.getElementById('r4-ps-undo').hidden, false);
    const mirrorInput = container.querySelector('[data-print-setting="mirror"]');
    mirrorInput.checked = true;
    mirrorInput.dispatchEvent({ type: 'change', bubbles: true });
    assert.equal(doc.getElementById('r4-ps-undo').hidden, true, 'manual setting edit invalidates undo');

    // 4. Re-match, then manually pick a supply -> undo snapshot invalidates and button hides
    await panel.autoConfigure('device');
    assert.equal(doc.getElementById('r4-ps-undo').hidden, false);
    container.querySelector('#r4-ps-supply').dispatchEvent({ type: 'click' });
    body.querySelector('[data-art-filter="24"]').dispatchEvent({ type: 'click' });
    body.querySelector('[data-art-value="brother:tape:24:BlackOnWhite"]').dispatchEvent({ type: 'click' });
    assert.equal(doc.getElementById('r4-ps-undo').hidden, true, 'manual supply edit invalidates undo');
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
    globalThis.innerWidth = prevInnerWidth;
    globalThis.innerHeight = prevInnerHeight;
  }
});

test('Row 5: 浮动提示按严重级别区分持久与 6 秒消失、切页清瞬时提示、且成功提示不顶掉未读出错提示', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const hashListeners = [];
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = (type, fn) => {
    if (type === 'hashchange') hashListeners.push(fn);
  };
  const emitHashChange = () => {
    for (const fn of hashListeners) fn();
  };

  try {
    hideToast();
    const bridge = createUnifiedHostBridge({
      sessionFetch: async () => new Response('{}'),
      getPrinters: () => [],
      getDefaultStrategy: () => 'model_and_media',
      toast,
      onSubmitted: () => {},
      syncPrinters: async () => {},
      navigateTo: () => {},
    });

    // 1. Host bridge error toast keeps role="alert", never auto-dismisses after 6001ms, and renders close icon button
    bridge.toast('同步失败', 'error');
    assert.equal(toastEl.hidden, false);
    assert.equal(toastEl.getAttribute('role'), 'alert', 'error toast must use alert role');
    t.mock.timers.tick(6001);
    assert.equal(toastEl.hidden, false, 'error toast must NOT auto-dismiss after 6s');
    const closeBtn = toastEl.querySelector('.toast-close');
    assert.ok(closeBtn, 'error toast must include a close icon button');
    assert.equal(closeBtn.getAttribute('aria-label'), '关闭');
    assert.equal(closeBtn.getAttribute('data-tip'), '关闭');

    // 2. Unrelated success toast must NOT overwrite unread error toast; success vanishes in 6s while error stays
    toast('已保存', { tone: 'success' });
    assert.equal(toastEl.hidden, false);
    assert.match(toastEl.textContent, /同步失败/, 'unread error toast must stay visible');
    assert.match(toastEl.textContent, /已保存/, 'new success toast also displays');
    t.mock.timers.tick(6000);
    assert.equal(toastEl.hidden, false, 'error toast stays visible after success toast expires');
    assert.match(toastEl.textContent, /同步失败/);
    assert.doesNotMatch(toastEl.textContent, /已保存/);

    // Clicking close dismisses the error toast
    toastEl.querySelector('.toast-close').click();
    assert.equal(toastEl.hidden, true);

    // 3. Route change (hashchange) clears transient success/info toast
    bridge.toast('已保存草稿', 'ok');
    assert.equal(toastEl.hidden, false);
    assert.equal(toastEl.getAttribute('role'), 'status');
    emitHashChange();
    assert.equal(toastEl.hidden, true, 'hashchange must clear transient success/info toast');

    // 4. Warning toast survives hashchange and stays until user closes or same-source operation succeeds
    toast('有未完成任务暂未更新', { tone: 'warn', source: 'sync' });
    assert.equal(toastEl.hidden, false);
    assert.equal(toastEl.getAttribute('role'), 'alert');
    t.mock.timers.tick(10000);
    assert.equal(toastEl.hidden, false, 'warn toast never auto-dismisses');
    emitHashChange();
    assert.equal(toastEl.hidden, false, 'warn toast survives hashchange');

    // Same-source success replaces the previous alert and auto-dismisses in 6s
    toast('已同步 1 台设备', { tone: 'success', source: 'sync' });
    assert.doesNotMatch(toastEl.textContent, /有未完成任务/);
    assert.match(toastEl.textContent, /已同步 1 台设备/);
    assert.equal(toastEl.getAttribute('role'), 'status');
    t.mock.timers.tick(6000);
    assert.equal(toastEl.hidden, true);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3-8: 原生问题列表键盘展开/收起保留焦点在原按钮，回车与空格均可切换', () => {
  const { doc, body } = createMiniDom();
  const prevDoc = globalThis.document;
  const prevInnerWidth = globalThis.innerWidth;
  const prevInnerHeight = globalThis.innerHeight;
  globalThis.document = doc;
  globalThis.innerWidth = 1024;
  globalThis.innerHeight = 768;

  const pressKeyOnFocused = (key) => {
    const target = doc.activeElement;
    const allowed = target.dispatchEvent({ type: 'keydown', key, bubbles: true });
    // Real browsers fire click when Enter or Space activates a focused native <button>.
    if (allowed && target.tagName === 'BUTTON' && (key === 'Enter' || key === ' ')) {
      target.click();
    }
  };

  try {
    const host = doc.createElement('div');
    body.append(host);
    const ctrl = createIssueController();
    ctrl.attach(host);
    ctrl.set([
      { severity: 'error', text: '舱盖未关', category: 'cover_open', action: '请合上舱盖后重试' },
      { severity: 'warn', text: '剩余耗材不足', category: 'media_low' },
    ]);
    host.querySelector('.issue-trigger').click();

    const popover = body.querySelector('.issue-popover');
    assert.ok(popover, 'issue popover should be mounted');
    const firstToggle = popover.querySelector('[data-issue-toggle="0"]');
    assert.ok(firstToggle, 'first issue row toggle button should exist');
    assert.equal(firstToggle.getAttribute('aria-expanded'), 'false');

    // Focus the button and press Enter to expand
    firstToggle.focus();
    assert.equal(doc.activeElement, firstToggle);
    pressKeyOnFocused('Enter');

    const activeAfterEnter = doc.activeElement;
    assert.equal(
      activeAfterEnter.getAttribute('data-issue-toggle'),
      '0',
      `focus must stay on toggle button 0 after Enter, got ${activeAfterEnter.tagName}`,
    );
    assert.equal(activeAfterEnter, firstToggle, 'toggle button node should be preserved in place');
    assert.equal(activeAfterEnter.getAttribute('aria-expanded'), 'true');
    assert.equal(activeAfterEnter.nextElementSibling?.hidden, false);

    // Press Space on the SAME focused button to collapse
    pressKeyOnFocused(' ');
    assert.equal(doc.activeElement, firstToggle, 'focus must stay on toggle button 0 after Space');
    assert.equal(firstToggle.getAttribute('aria-expanded'), 'false');
    assert.equal(firstToggle.nextElementSibling?.hidden, true);

    // Press Space again to expand, then Enter to collapse
    pressKeyOnFocused(' ');
    assert.equal(firstToggle.getAttribute('aria-expanded'), 'true');
    assert.equal(firstToggle.nextElementSibling?.hidden, false);
    pressKeyOnFocused('Enter');
    assert.equal(firstToggle.getAttribute('aria-expanded'), 'false');
    assert.equal(firstToggle.nextElementSibling?.hidden, true);

    // Updating issues while focused on row 1 toggle restores focus to row 1 toggle
    const secondToggle = popover.querySelector('[data-issue-toggle="1"]');
    secondToggle.focus();
    ctrl.set([
      { severity: 'error', text: '舱盖未关', category: 'cover_open', action: '请合上舱盖后重试' },
      { severity: 'warn', text: '剩余耗材不足', category: 'media_low' },
    ]);
    assert.equal(
      doc.activeElement.getAttribute('data-issue-toggle'),
      '1',
      're-syncing popover while a toggle is focused should restore focus to the matching row button',
    );
  } finally {
    globalThis.document = prevDoc;
    globalThis.innerWidth = prevInnerWidth;
    globalThis.innerHeight = prevInnerHeight;
  }
});
