import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { quickContentHints, nativeImageSize, renderQuickText, quickAutoLength, nativeJobDescription, submitLegacyQuickJob, mountQuickPrint, quickSwitchState } from '../web/quick-print.js';
import { defaultPrintSettings, createPrintConfiguration, printContentHints } from '../web/print-settings.js';
import { createNativeSubmission } from '../web/editor-native-print.js';

const profile = (feed_dpi = 360) => ({ feed_dpi, head_dpi: 360, printable_height_points: 150, min_length_dots: 57, max_length_dots: 14145 });
function canvas() {
  const calls = [], context = { fillRect() {}, save() {}, restore() {}, scale: (x, y) => calls.push(['scale', x, y]), measureText: (text) => ({ width: text.length * 10 }), fillText: (...args) => calls.push(['text', ...args]) };
  return { calls, getContext: () => context, width: 0, height: 0 };
}
test('快速文字不报告位图，PNG 文件报告一个位图并接受大小写扩展名', () => {
  assert.deepEqual(quickContentHints('label', 'old.png'), { bitmap_images: 0 });
  assert.deepEqual(quickContentHints('file', '资产.PNG'), { bitmap_images: 1 });
  assert.deepEqual(quickContentHints('file', 'label.pdf'), { bitmap_images: 0 });
  assert.deepEqual(quickContentHints('file'), { bitmap_images: 0 });
});
test('快速文字按实际 feed/head DPI 渲染，三个模式物理长度一致', () => {
  for (const feed of [180, 360, 720]) {
    const target = canvas(), result = renderQuickText(target, { text: '资产 A', length_mm: 50.8, font_mm: 2, align: 'center', profile: profile(feed) });
    assert.equal(result.width, feed * 2); assert.equal(result.height, 150); assert.equal(result.width_mm, 50.8); assert.equal(result.overflow, false);
    assert.deepEqual(target.calls[0], ['scale', feed / 360, 1]); assert.equal(target.calls[1][2], 360);
  }
});
test('快速文字超出范围明确报告，非法尺寸在像素分配前拒绝', () => {
  const target = canvas();
  const result = renderQuickText(target, { text: '1234567890'.repeat(100), length_mm: 50.8, font_mm: 2, align: 'left', profile: profile() });
  assert.equal(result.overflow, true);
  const before = target.width; assert.throws(() => renderQuickText(target, { text: 'A', length_mm: 1000, font_mm: 2, align: 'left', profile: profile(720) }), /图片尺寸与设备不符/); assert.equal(target.width, before);
  assert.throws(() => renderQuickText(target, { text: 'A', length_mm: 50, font_mm: 0, align: 'left', profile: profile() }), /无效/);
});
test('原生 PNG 校验只接受准确点高和长度，不修改或自动缩放尺寸', () => {
  const image = { width: 720, height: 150 }, before = structuredClone(image);
  assert.equal(nativeImageSize(image.width, image.height, profile(720)).width_mm, 25.4);
  assert.deepEqual(image, before);
  for (const [width, height] of [[720, 149], [56, 150], [14146, 150], [720.5, 150]]) assert.throws(() => nativeImageSize(width, height, profile()), /图片尺寸与设备不符/);
});
test('任务列表原生记录显示源页、实际页和可读参数，不依赖私有 MIME', () => {
  const description = nativeJobDescription({ native: { source_pages: 2, output_pages: 6, settings: { ...defaultPrintSettings(), mode: 'slow', cut_mode: 'every_n', cut_every_n: 2, half_cut_error_detection: true } } });
  assert.equal(description.quantity, '2 张 / 共打印 6 张'); assert.match(description.summary, /低速/); assert.match(description.summary, /间隔（每 2 张）/); assert.match(description.summary, /半切异常（全切检测）/);
  assert.equal(nativeJobDescription({ document_format: 'application/pdf' }), null);
});
test('模拟提交：原生请求被旧接口拒绝，原生控制器只使用 native 路径', async () => {
  const calls = [], api = async (path, method, body) => { calls.push({ path, method, body }); return path === '/api/jobs/native' ? { job: { id: 'native-simulation' }, created: true } : { id: 'legacy-simulation' }; };
  const request = { printer_id: 'simulation-only', name: '模拟标签', pages_base64: ['AQ=='], copies: 3, settings: { ...defaultPrintSettings(), mode: 'standard' }, media_signature: null, target_fingerprint: 'a'.repeat(64), idempotency_key: 'native-routing-test' };
  await assert.rejects(submitLegacyQuickJob(api, request), /请求格式不匹配/); assert.equal(calls.length, 0);
  await createNativeSubmission(api).send(request); assert.equal(calls[0].path, '/api/jobs/native'); assert.equal(calls[0].body.pages_base64.length, 1); assert.equal(calls[0].body.copies, 3);
  await submitLegacyQuickJob(api, { printer_id: 'simulation-only', name: '文件', document_format: 'application/pdf', payload_base64: 'AQ==', copies: 1, idempotency_key: 'legacy-routing-test' }); assert.equal(calls[1].path, '/api/jobs');
});
test('自动配置发送位图上下文，返回前图片数量变化不会覆盖建议', async () => {
  let imageCount = 1, resolve; const settings = { ...defaultPrintSettings(), mode: 'fast' }, requests = [];
  const controller = createPrintConfiguration({ getPrinter: () => ({ id: 'simulation-only' }), getSettings: () => settings, getContentHints: () => ({ bitmap_images: imageCount }), setSettings: () => assert.fail('只读建议不应应用'), api: async (path, method, body) => { requests.push({ path, method, body }); return new Promise((done) => { resolve = done; }); } });
  const pending = controller.generate(); assert.deepEqual(requests[0].body.content, { bitmap_images: 1 });
  imageCount = 0; resolve({ source: 'device', proposed_settings: { ...settings, mode: 'slow' }, changes: [], warnings: [], unresolved: [], apply_allowed: true }); await pending;
  assert.equal(controller.status().proposal, null); assert.match(controller.status().message, /已变化/);
});
test('已生成建议在图片数量改变后不能应用，内容计数有严格边界', async () => {
  let images = 0; const settings = { ...defaultPrintSettings(), mode: 'fast' };
  const controller = createPrintConfiguration({ getPrinter: () => ({ id: 'simulation-only' }), getSettings: () => settings, getContentHints: () => ({ bitmap_images: images }), setSettings: () => assert.fail('过期建议不能应用'), api: async () => ({ source: 'device', proposed_settings: settings, changes: [], warnings: [], unresolved: [], apply_allowed: true }) });
  await controller.generate(); images = 1; assert.throws(() => controller.apply(), /过期/);
  assert.deepEqual(printContentHints({ bitmap_images: 200 }), { bitmap_images: 200 });
  for (const bitmap_images of [-1, 201, 1.5, NaN]) assert.throws(() => printContentHints({ bitmap_images }), /0–200/);
});

test('FLe 预切旗帜定长模式按 496 × 254 点渲染并拒绝其他长度', () => {
  const fleProfile = { feed_dpi: 360, head_dpi: 360, printable_height_points: 254, min_length_dots: 496, max_length_dots: 496 };
  const target = canvas();
  const autoLen = quickAutoLength(target.getContext(), { text: 'FLe', font_mm: 3, profile: fleProfile });
  assert.equal(autoLen, 34.996);
  const rendered = renderQuickText(target, { text: 'FLe', length_mm: autoLen, font_mm: 3, align: 'center', profile: fleProfile });
  assert.equal(rendered.width, 496);
  assert.equal(rendered.height, 254);
  assert.equal(rendered.overflow, false);
  assert.throws(() => renderQuickText(target, { text: 'FLe', length_mm: 45, font_mm: 3, align: 'center', profile: fleProfile }), /图片尺寸与设备不符/);
});

function createQuickDom() {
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
      this.files = [];
      this.options = [];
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
      if (this.tagName === 'SELECT') this.value = this.children[0]?.value ?? '';
    }
    add(opt) {
      this.append(opt);
      if (!this.value && opt?.value !== undefined) this.value = opt.value;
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
    getContext() { return canvas().getContext(); }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    click() {
      if (this.disabled) return;
      this.dispatchEvent({ type: 'click', bubbles: true });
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
      for (let i = 0; i < path.length; i++) {
        if (i > 0 && (!ev.bubbles || ev.propagationStopped)) break;
        const n = path[i];
        ev.currentTarget = n;
        const propHandler = n[`on${ev.type}`];
        if (typeof propHandler === 'function') propHandler(ev);
        for (const entry of [...n._listeners]) if (entry.type === ev.type) entry.fn(ev);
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
    set textContent(v) { this._text = String(v ?? ''); this.children = []; }
    get textContent() {
      return this.children.length ? `${this._text}${this.children.map((c) => c.textContent).join('')}` : this._text;
    }
    set innerHTML(html) {
      this._html = String(html);
      this._text = '';
      this.replaceChildren(...parseHtml(this._html, (t) => new MockNode(t)));
      if (this.tagName === 'SELECT') {
        const opts = this.querySelectorAll('option');
        const sel = opts.find((o) => o.getAttribute('selected') !== null) || opts[0];
        this.value = sel ? (sel.value || sel.textContent) : '';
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
        if (eq < 0) { if (el.getAttribute(inner) === null) return false; }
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
  const view = new MockNode('SECTION');
  view.id = 'view-compose';
  body.append(view);
  return {
    MockNode,
    doc: {
      body,
      createElement: (tag) => new MockNode(tag),
      addEventListener() {},
      getElementById: (id) => body.querySelector(`#${id}`),
      querySelectorAll: (sel) => body.querySelectorAll(sel),
      querySelector: (sel) => body.querySelector(sel),
    },
  };
}

test('A-5: 快速打印页无任何设备时隐藏表单，仅展示去添加设备的操作按钮且不加说明文字', async () => {
  const prevDoc = globalThis.document;
  const prevOpt = globalThis.Option;
  const prevAdd = globalThis.addEventListener;
  const { MockNode, doc } = createQuickDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  globalThis.Option = function Option(text, value = '') {
    const opt = new MockNode('option');
    opt.textContent = text;
    opt.value = value;
    return opt;
  };
  let printers = [];
  let addTriggered = 0;
  try {
    const qp = mountQuickPrint({
      api: async () => ({}),
      getPrinters: () => printers,
      getDefaultStrategy: () => 'model_and_media',
      toast: () => {},
      onSubmitted: async () => {},
      syncPrinters: async () => [],
      onAddPrinter: () => { addTriggered += 1; },
    });
    qp.refreshPrinters();

    const emptyBox = doc.getElementById('quick-empty');
    const form = doc.getElementById('job-form');
    assert.ok(emptyBox, 'expected #quick-empty container when no printers exist');
    assert.equal(emptyBox.hidden, false, 'empty container must be visible when no printers exist');
    assert.equal(form.hidden, true, 'quick-print form must be hidden when no printers exist');
    // Only action button, no explanatory heading/text inside .empty
    assert.equal(emptyBox.querySelector('strong'), null, 'empty state must not render explanatory text');
    const addBtn = emptyBox.querySelector('[data-quick-add-printer]');
    assert.ok(addBtn, 'expected add-printer action button');
    assert.equal(emptyBox.textContent.trim(), addBtn.textContent.trim(), 'empty state must contain only the action button');
    addBtn.click();
    assert.equal(addTriggered, 1, 'clicking add button must trigger device-page add entry');

    // Adding a printer hides empty state and reveals form.
    printers = [{ id: 'p1', name: '办公室 PT', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.20:9100', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} }];
    qp.refreshPrinters();
    assert.equal(emptyBox.hidden, true, 'empty container must hide once printers exist');
    assert.equal(form.hidden, false, 'quick-print form must show once printers exist');
    await new Promise((resolve) => setTimeout(resolve, 0));
  } finally {
    globalThis.document = prevDoc;
    globalThis.Option = prevOpt;
    globalThis.addEventListener = prevAdd;
  }

  // Verify web/app.js wires onAddPrinter to open the printers page add-device dialog.
  const appSrc = fs.readFileSync(new URL('../web/app.js', import.meta.url), 'utf8');
  assert.match(appSrc, /onAddPrinter:\s*openAddPrinter/);
});

test('P4: 快速打印设备选择器使用自绘列表框，展示“名称 + 状态标签”且无括号', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc } = createQuickDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  const printers = [
    { id: 'p-ready', name: 'LW-Z5000 模拟机', manufacturer: 'Epson', model: 'LW-Z5000', adapter: 'epson_labelworks', endpoint: 'tcp://192.0.2.21:9100', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} },
    { id: 'p-off', name: 'PT-P950NW 离线机', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.22:9100', media_width_mm: 24, status: 'offline', enabled: true, capabilities: {} },
  ];
  try {
    const qp = mountQuickPrint({
      api: async () => ({}),
      getPrinters: () => printers,
      getDefaultStrategy: () => 'model_and_media',
      toast: () => {},
      onSubmitted: async () => {},
      syncPrinters: async () => [],
      onAddPrinter: () => {},
    });
    qp.refreshPrinters();

    const trigger = doc.getElementById('job-printer');
    assert.ok(trigger, 'expected #job-printer trigger');
    assert.equal(trigger.tagName, 'BUTTON', 'quick-print device selector must be custom combobox button, not native select');
    assert.equal(trigger.getAttribute('role'), 'combobox');
    assert.equal(trigger.getAttribute('aria-haspopup'), 'listbox');
    assert.doesNotMatch(trigger.textContent, /[()（）]/, 'trigger must not wrap status in parentheses');
    const triggerBadge = trigger.querySelector('.status');
    assert.ok(triggerBadge, 'trigger must contain colored .status tag');
    assert.equal(triggerBadge.textContent.trim(), '就绪');
    assert.equal(triggerBadge.classList.contains('good'), true);

    // Open dropdown and verify each option renders device name + colored .status tag without parentheses
    trigger.click();
    const list = doc.querySelector('[role="listbox"]');
    assert.ok(list, 'clicking #job-printer should open listbox');
    const options = list.querySelectorAll('[role="option"]');
    assert.equal(options.length, 2);
    assert.doesNotMatch(list.textContent, /[()（）]/);
    assert.equal(options[0].querySelector('.status.good')?.textContent.trim(), '就绪');
    assert.equal(options[1].querySelector('.status.bad')?.textContent.trim(), '离线');

    // Selecting offline device updates trigger badge
    options[1].click();
    assert.equal(doc.getElementById('job-printer').querySelector('.status.bad')?.textContent.trim(), '离线');
    await new Promise((resolve) => setTimeout(resolve, 0));
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('N1: 快速打印未输入文字时预览区空白无占位字且不塌陷，全彩设备仍保留不支持提示', async () => {
  const mono = { id: 'p-mono', name: '办公室 PT', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', color_capability: 'monochrome_1bit', endpoint: 'tcp://192.0.2.20:9100', media_width_mm: 24, status: 'ready', enabled: true, capabilities: {} };
  const bicolor = { id: 'p-bi', name: '双色 QL', manufacturer: 'Brother', model: 'QL-820NWB', adapter: 'brother_ql', color_capability: 'bicolor_black_red', roll_media_kind: 'dk_2251_bicolor', endpoint: 'tcp://192.0.2.21:9100', media_width_mm: 62, status: 'ready', enabled: true, capabilities: {} };
  const fullColor = { id: 'p-vc', name: '全彩 VC', manufacturer: 'Brother', model: 'VC-500W', adapter: 'brother_vc500w', color_capability: 'full_color_rgb24', endpoint: 'tcp://192.0.2.22:9100', media_width_mm: 50, status: 'ready', enabled: true, capabilities: {} };

  assert.equal(quickSwitchState(mono).emptyPreviewText, '');
  assert.equal(quickSwitchState(bicolor).emptyPreviewText, '');
  assert.equal(quickSwitchState(fullColor).emptyPreviewText, '彩色设备不支持快速打印');

  const src = fs.readFileSync(new URL('../web/quick-print.js', import.meta.url), 'utf8');
  assert.equal(src.includes('输入文字后显示'), false, 'web/quick-print.js must not contain placeholder text');

  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc } = createQuickDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  try {
    const qp = mountQuickPrint({
      api: async () => ({}),
      getPrinters: () => [mono, fullColor],
      getDefaultStrategy: () => 'model_and_media',
      toast: () => {},
      onSubmitted: async () => {},
      syncPrinters: async () => [],
      onAddPrinter: () => {},
    });
    qp.refreshPrinters();

    const emptyPreview = doc.getElementById('empty-preview');
    const stage = doc.querySelector('.label-stage');
    assert.ok(emptyPreview, 'expected #empty-preview node');
    assert.ok(stage, 'expected .label-stage container');
    assert.equal(stage.hidden, false, 'preview stage must remain visible when text is empty');
    assert.equal(emptyPreview.hidden, true, '#empty-preview must be hidden for normal printers with empty text');
    assert.equal(emptyPreview.textContent, '', '#empty-preview must have no placeholder text');

    // Switch to full-color printer -> shows unsupported message in preview area
    doc.getElementById('job-printer').click();
    const opts = doc.querySelectorAll('[role="option"]');
    opts[1].click();
    assert.equal(emptyPreview.hidden, false);
    assert.equal(emptyPreview.textContent, '彩色设备不支持快速打印');

    // Switch back to mono -> empty preview hidden & cleared again
    doc.getElementById('job-printer').click();
    doc.querySelectorAll('[role="option"]')[0].click();
    assert.equal(stage.hidden, false);
    assert.equal(emptyPreview.hidden, true);
    assert.equal(emptyPreview.textContent, '');
    await new Promise((resolve) => setTimeout(resolve, 0));
  } finally {
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});
