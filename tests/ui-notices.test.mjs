import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import { setMessage, toast } from '../web/ui.js';
import { defaultPrintSettings, mountPrintSettings } from '../web/print-settings.js';

function createNoticeDom() {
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
      this.isConnected = true;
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
        if (typeof n === 'string') {
          this._text += n;
          continue;
        }
        if (n.parentElement) n.remove();
        n.parentElement = this;
        this.children.push(n);
      }
    }
    remove() {
      if (!this.parentElement) return;
      const idx = this.parentElement.children.indexOf(this);
      if (idx >= 0) this.parentElement.children.splice(idx, 1);
      this.parentElement = null;
    }
    replaceChildren(...nodes) {
      for (const c of this.children) c.parentElement = null;
      this.children = [];
      this._text = '';
      this.append(...nodes);
    }
    contains(other) {
      if (!other) return false;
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
    dispatchEvent(event) {
      const ev = {
        type: event.type,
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

  const doc = {
    body,
    activeElement: null,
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
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  return { doc, body, toastEl, MiniNode };
}

test('N2: web/ui.js toast 统一 6 秒自动消失，支持新提示重置与悬停/聚焦暂停', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createNoticeDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  try {
    // 1. Plain toast: visible at 5999ms, dismissed at 6000ms (not 4500ms)
    toast('已保存');
    assert.equal(toastEl.hidden, false);
    t.mock.timers.tick(4500);
    assert.equal(toastEl.hidden, false, 'toast must not vanish at legacy 4500ms');
    t.mock.timers.tick(1499);
    assert.equal(toastEl.hidden, false, 'toast must still be visible at 5999ms');
    t.mock.timers.tick(1);
    assert.equal(toastEl.hidden, true, 'toast must dismiss at 6000ms');

    // 2. Action toast: also 6000ms (not 9000ms)
    let actionRan = 0;
    toast('已同步', { label: '查看', run: () => { actionRan += 1; } });
    assert.equal(toastEl.hidden, false);
    t.mock.timers.tick(5999);
    assert.equal(toastEl.hidden, false);
    t.mock.timers.tick(1);
    assert.equal(toastEl.hidden, true, 'action toast must dismiss at 6000ms instead of 9000ms');
    assert.equal(actionRan, 0);

    // 3. New toast resets the 6s timer
    toast('第一条');
    t.mock.timers.tick(4000);
    toast('第二条');
    t.mock.timers.tick(5999);
    assert.equal(toastEl.hidden, false, 'replaced toast should reset full 6000ms');
    t.mock.timers.tick(1);
    assert.equal(toastEl.hidden, true);

    // 4. Mouse hover pauses timer and resumes remaining time on leave
    toast('悬停测试');
    t.mock.timers.tick(2000);
    toastEl.dispatchEvent({ type: 'mouseenter' });
    t.mock.timers.tick(10000);
    assert.equal(toastEl.hidden, false, 'toast must stay open while hovered');
    toastEl.dispatchEvent({ type: 'mouseleave' });
    t.mock.timers.tick(3999);
    assert.equal(toastEl.hidden, false, 'remaining 4000ms should resume after mouseleave');
    t.mock.timers.tick(1);
    assert.equal(toastEl.hidden, true);

    // 5. Keyboard focus inside toast pauses timer and resumes on focusout outside
    toast('聚焦测试', { label: '撤销', run: () => {} });
    const btn = toastEl.querySelector('button');
    assert.ok(btn, 'action button should exist inside toast');
    t.mock.timers.tick(3000);
    btn.dispatchEvent({ type: 'focusin', bubbles: true });
    t.mock.timers.tick(12000);
    assert.equal(toastEl.hidden, false, 'toast must stay open while focused inside');
    // Moving focus to another child inside toast keeps it paused
    btn.dispatchEvent({ type: 'focusout', bubbles: true, relatedTarget: toastEl });
    t.mock.timers.tick(10000);
    assert.equal(toastEl.hidden, false, 'focus moving within toast must stay paused');
    // Leaving toast resumes remaining 3000ms
    btn.dispatchEvent({ type: 'focusout', bubbles: true, relatedTarget: null });
    t.mock.timers.tick(2999);
    assert.equal(toastEl.hidden, false);
    t.mock.timers.tick(1);
    assert.equal(toastEl.hidden, true);
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('N2: web/style.css .toast 允许鼠标悬停接收事件 (pointer-events:auto)', () => {
  const css = fs.readFileSync(new URL('../web/style.css', import.meta.url), 'utf8');
  assert.match(css, /\.toast\{[^}]*pointer-events:auto/);
});

test('N2: web/ui.js setMessage 仅成功与信息类 6 秒自动消失，错误与警告类永不自动消失', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, body } = createNoticeDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  try {
    const el = doc.createElement('div');
    el.hidden = true;
    body.append(el);

    // success auto-dismisses at 6000ms
    setMessage(el, '已保存设置', { tone: 'success' });
    assert.equal(el.hidden, false);
    t.mock.timers.tick(5999);
    assert.equal(el.hidden, false);
    t.mock.timers.tick(1);
    assert.equal(el.hidden, true);

    // info auto-dismisses at 6000ms and pauses on hover
    setMessage(el, '已开始同步', { tone: 'info' });
    t.mock.timers.tick(2500);
    el.dispatchEvent({ type: 'mouseenter' });
    t.mock.timers.tick(15000);
    assert.equal(el.hidden, false);
    el.dispatchEvent({ type: 'mouseleave' });
    t.mock.timers.tick(3499);
    assert.equal(el.hidden, false);
    t.mock.timers.tick(1);
    assert.equal(el.hidden, true);

    // error never auto-dismisses
    setMessage(el, '设备离线', { tone: 'error' });
    assert.equal(el.hidden, false);
    t.mock.timers.tick(60000);
    assert.equal(el.hidden, false, 'error banner must never auto-dismiss');

    // warn never auto-dismisses
    setMessage(el, '耗材宽度待确认', { tone: 'warn' });
    assert.equal(el.hidden, false);
    t.mock.timers.tick(60000);
    assert.equal(el.hidden, false, 'warn banner must never auto-dismiss');
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('N2: web/print-settings.js 匹配耗材绿条 6 秒后消失并在按钮旁保留撤销图标入口', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, body } = createNoticeDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  try {
    const container = doc.createElement('div');
    body.append(container);
    const printer = {
      id: 'p1',
      name: 'PT-P950NW',
      manufacturer: 'Brother',
      model: 'PT-P950NW',
      adapter: 'brother_raster',
      endpoint: 'tcp://192.0.2.20:9100',
      media_width_mm: 24,
      status: 'ready',
      enabled: true,
      capabilities: {},
    };
    const defaultSettings = {
      ...defaultPrintSettings(),
      mode: 'fast',
      cut_mode: 'each_label',
    };
    const caps = {
      native: true,
      adapter: 'brother_raster',
      default_settings: defaultSettings,
      modes: [
        { id: 'fast', label: '快速', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
        { id: 'standard', label: '标准', feed_dpi: 360, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 },
      ],
      fields: {
        mode: { supported: true, values: ['fast', 'standard'] },
        cut_mode: { supported: true, values: ['each_label', 'after_job', 'none'] },
      },
      configuration_sources: ['device', 'current'],
    };
    const panel = mountPrintSettings({
      container,
      prefix: 'quick-ps',
      api: async (path) => {
        if (path.endsWith('/print-capabilities')) return caps;
        if (path.endsWith('/print-configuration')) {
          return {
            source: 'device',
            apply_allowed: true,
            proposed_settings: { ...defaultSettings, mode: 'standard' },
            changes: [{ field: 'mode', from: 'fast', to: 'standard', reason: '按耗材匹配标准模式' }],
            warnings: [],
            unresolved: [],
          };
        }
        return {};
      },
    });
    await panel.setPrinter(printer);

    const undoBtnBefore = doc.getElementById('quick-ps-undo');
    assert.ok(undoBtnBefore, 'expected compact undo icon button beside suggest button');
    assert.equal(undoBtnBefore.hidden, true, 'undo icon button must be hidden before autoConfigure');

    const changed = await panel.autoConfigure('device');
    assert.deepEqual(changed, ['速度与品质']);
    const resultBox = doc.getElementById('quick-ps-configuration-result');
    assert.equal(resultBox.hidden, false);
    assert.match(resultBox.textContent, /已匹配 1 项设置/);
    assert.equal(doc.getElementById('quick-ps-undo').hidden, false, 'undo icon button visible while undoable');

    // Hover pauses dismissal
    t.mock.timers.tick(3000);
    resultBox.dispatchEvent({ type: 'mouseenter' });
    t.mock.timers.tick(10000);
    assert.equal(resultBox.hidden, false, 'green bar stays visible while hovered');
    resultBox.dispatchEvent({ type: 'mouseleave' });
    t.mock.timers.tick(2999);
    assert.equal(resultBox.hidden, false);
    t.mock.timers.tick(1);
    assert.equal(resultBox.hidden, true, 'green bar auto-dismisses after remaining 3000ms');

    // Undo icon button stays visible after green bar vanishes and restores previous setting
    const undoBtnAfter = doc.getElementById('quick-ps-undo');
    assert.equal(undoBtnAfter.hidden, false, 'undo icon button must stay visible after green bar auto-dismisses');
    undoBtnAfter.click();
    assert.equal(panel.rawValue().mode, 'fast', 'clicking undo icon button must revert setting');
    assert.equal(doc.getElementById('quick-ps-undo').hidden, true, 'undo icon button hides once undone');
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('N3: 红底错误条与黄底警告条有详情时可点击展开/收起，无详情时不可点击且无箭头', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, body } = createNoticeDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  try {
    const { setFormError } = await import('../web/ui.js');
    const el = doc.createElement('div');
    el.hidden = true;
    body.append(el);

    // 1. Error with device-state detail is expandable and preserves action button isolation
    let retryClicks = 0;
    const err = new Error('舱盖未关');
    err.category = 'cover_open';
    err.occurredAt = 1730000000;
    setMessage(el, err.message, {
      tone: 'error',
      error: err,
      context: { deviceName: '仓储标签机 A', deviceState: '舱盖未关' },
      actions: [{ label: '重试', run: () => { retryClicks += 1; } }],
    });
    const toggle = el.querySelector('.notice-toggle');
    const detail = el.querySelector('.notice-detail');
    const chevron = el.querySelector('.notice-chevron');
    assert.ok(toggle, 'expandable error must render .notice-toggle button');
    assert.ok(chevron, 'expandable error must render chevron indicator');
    assert.ok(detail, 'expandable error must render .notice-detail panel');
    assert.equal(toggle.getAttribute('aria-expanded'), 'false');
    assert.equal(detail.hidden, true);
    assert.equal(el.classList.contains('is-expandable'), true);

    // Clicking action button runs action without expanding detail
    const actionBtn = el.querySelector('.notice-actions')?.querySelector('button');
    assert.ok(actionBtn, 'action button should sit outside toggle');
    actionBtn.click();
    assert.equal(retryClicks, 1);
    assert.equal(toggle.getAttribute('aria-expanded'), 'false');
    assert.equal(detail.hidden, true);

    // Clicking toggle expands detail with operator-friendly copy (舱盖, device name, time)
    toggle.click();
    assert.equal(toggle.getAttribute('aria-expanded'), 'true');
    assert.equal(detail.hidden, false);
    assert.match(detail.textContent, /舱盖/);
    assert.match(detail.textContent, /仓储标签机 A/);
    assert.doesNotMatch(detail.textContent, /盖板|盖子|上盖|0x|9100|IPP|SNMP|TCP|UDP|os error/i);

    // Clicking toggle again collapses detail
    toggle.click();
    assert.equal(toggle.getAttribute('aria-expanded'), 'false');
    assert.equal(detail.hidden, true);

    // 2. Warning with detail is also expandable
    setMessage(el, '剩余耗材不足', { tone: 'warn', context: { deviceName: '彩色机 VC' } });
    const warnToggle = el.querySelector('.notice-toggle');
    assert.ok(warnToggle, 'warning with detail should be expandable');
    warnToggle.click();
    assert.equal(warnToggle.getAttribute('aria-expanded'), 'true');
    assert.equal(el.querySelector('.notice-detail').hidden, false);

    // 3. Simple single-field validation error without extra detail must NOT be clickable
    setMessage(el, '请填写名称', { tone: 'error' });
    assert.equal(el.querySelector('.notice-toggle'), null, 'no toggle for error without detail');
    assert.equal(el.querySelector('.notice-chevron'), null, 'no chevron for error without detail');
    assert.equal(el.classList.contains('is-expandable'), false);

    const formErr = doc.createElement('div');
    formErr.className = 'form-message';
    body.append(formErr);
    setFormError(formErr, '请选择机型');
    assert.equal(formErr.querySelector('.notice-toggle'), null);
    assert.equal(formErr.classList.contains('has-error'), true);
    assert.equal(formErr.classList.contains('is-expandable'), false);

    // Form error WITH detail becomes expandable
    setFormError(formErr, '连接密码错误');
    const formToggle = formErr.querySelector('.notice-toggle');
    assert.ok(formToggle, 'form error with detail should be expandable');
    formToggle.click();
    assert.equal(formToggle.getAttribute('aria-expanded'), 'true');
    assert.equal(formErr.querySelector('.notice-detail').hidden, false);

    // Clearing form error empties element cleanly
    setFormError(formErr, '');
    assert.equal(formErr.textContent, '');
    assert.equal(formErr.classList.contains('has-error'), false);
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('N3: 全部设备异常状态均提供面向操作员的详细说明且不泄露技术术语', async () => {
  const { resolveNoticeDetail } = await import('../web/notice-details.js');
  const deviceErrors = [
    '舱盖未关',
    '打印头舱盖未关',
    '复卷机舱盖未关',
    '未装标签带',
    '未装标签卷',
    '未装套管碳带',
    '未装耗材',
    '标签带已用完',
    '套管碳带已用完',
    '耗材不符',
    '需更换标签带',
    '标签卡纸',
    '出带异常',
    '切刀故障',
    '半切刀片脱落',
    '打印头过热',
    '冷却中',
    '电量不足',
    '电量偏低',
    '电源电压过高',
    '设备已关机',
    '设备离线',
    '设备响应超时',
    '设备被占用',
    '设备忙碌',
    '代理繁忙',
    '复卷机故障',
    '打印中断（无法连接设备），已完 1/3 张',
  ];
  for (const msg of deviceErrors) {
    const detail = resolveNoticeDetail(msg, { deviceName: '测试设备' });
    assert.ok(detail, `expected detail for device error: ${msg}`);
    assert.ok(detail.what && detail.what.length > 0, `missing what for ${msg}`);
    assert.ok(detail.how && detail.how.length > 0, `missing how for ${msg}`);
    const combined = `${detail.what} ${detail.how}`;
    assert.doesNotMatch(
      combined,
      /盖板|盖子|上盖|合紧|合盖|降温|原厂适配器|卷带器|切刀卡住|设备正忙|9100|631|3289|0x[0-9a-f]+|IPP|SNMP|TCP|UDP|HTTP|FBPL|stack|Error|Exception|127\.0|192\.168/i,
      `detail leaked technical jargon or retired wording for "${msg}": ${combined}`,
    );
  }
  // Simple empty-input prompts stay non-expandable (null)
  for (const trivial of ['请填写名称', '请选择机型', '标签没有内容', '']) {
    assert.equal(resolveNoticeDetail(trivial), null, `expected null detail for trivial message: ${trivial}`);
  }
});

test('N3: 任务列表失败原因与感叹号问题弹层支持展开面向操作员的详情', async () => {
  const { renderJobStatusCellHtml } = await import('../web/app-jobs.js');
  const { renderIssueListHtml, summarizeIssues } = await import('../web/issues.js');

  const printer = {
    id: 'p1',
    name: '前台 P950',
    capabilities: { device_state: { label: '切刀故障' } },
  };
  const failedJob = {
    id: 'job-1',
    status: 'failed',
    detail: '切刀故障',
    created_at: 1730000000,
    updated_at: 1730000100,
  };
  const collapsedHtml = renderJobStatusCellHtml(failedJob, { printer, expanded: false });
  assert.match(collapsedHtml, /data-job-reason-toggle="job-1"/);
  assert.match(collapsedHtml, /aria-expanded="false"/);
  assert.match(collapsedHtml, /class="notice-chevron"/);
  assert.match(collapsedHtml, /裁切机构受阻/);
  assert.match(collapsedHtml, /前台 P950/);

  const expandedHtml = renderJobStatusCellHtml(failedJob, { printer, expanded: true });
  assert.match(expandedHtml, /aria-expanded="true"/);

  const completedJob = { id: 'job-ok', status: 'completed', detail: '' };
  const okHtml = renderJobStatusCellHtml(completedJob, { printer });
  assert.doesNotMatch(okHtml, /data-job-reason-toggle/);

  // Issue popover: item with detail gets toggle; trivial item has no toggle
  const summary = summarizeIssues([
    { text: '舱盖未关：请关好舱盖', severity: 'error', code: 'error_2:4', deviceName: '前台 P950' },
    { text: '请填写名称', severity: 'warn' },
  ]);
  const listHtml = renderIssueListHtml(summary);
  assert.match(listHtml, /data-issue-toggle="0"/);
  assert.match(listHtml, /舱盖/);
  assert.doesNotMatch(listHtml, /data-issue-toggle="1"/);
});
