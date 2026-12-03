import test from 'node:test';
import assert from 'node:assert/strict';
import { computeArtSelectPosition, closeArtSelect, initArtSelects, mountArtSelect } from '../web/art-select.js';
import { isDialogCloseOrInfo, pickDialogInitialFocus } from '../web/ui.js';
import {
  AUDIT_ACTION_TEXT, AUDIT_CATEGORIES, auditActionCategory, auditActionLabel,
  auditSubjectLabel, isUuidLike, jobInlineSummary, matchJob, matchPrinter,
} from '../web/audit-format.js';
import {
  cleanSupplyFamily, cleanSupplyName, filterModelTable, filterPrinterKinds,
  filterSupplyCatalogue, formatDeviceFormats, formatModelWidths,
  formatTextColorCaption, modelStatusInfo, printerIssuesList,
} from '../web/catalog-filter.js';
import { sortDiscoveredDevices } from '../web/discovery.js';
import { KIND_TEXT, supplyArt } from '../web/supply-art.js';

test('computeArtSelectPosition stays inside viewport and right-aligns near right edge', () => {
  const normal = computeArtSelectPosition(
    { left: 100, right: 260, top: 80, bottom: 112, width: 160 },
    { width: 240, height: 200 },
    { width: 1280, height: 800 },
  );
  assert.equal(normal.left, 100);
  assert.equal(normal.top, 114);

  // Trigger near right edge: left-aligned would overflow 1024, so right-align instead of overflowing.
  const rightEdge = computeArtSelectPosition(
    { left: 860, right: 1010, top: 80, bottom: 112, width: 150 },
    { width: 280, height: 200 },
    { width: 1024, height: 768 },
  );
  assert.ok(rightEdge.left >= 4);
  assert.ok(rightEdge.left + 280 <= 1024 - 4);
  assert.equal(rightEdge.left, 730);

  // Trigger near right edge on narrow viewport where list wider than trigger still clamps >= 4px on left.
  const narrow = computeArtSelectPosition(
    { left: 20, right: 180, top: 680, bottom: 712, width: 160 },
    { width: 320, height: 240 },
    { width: 300, height: 760 },
  );
  assert.equal(narrow.left, 4);
  assert.equal(narrow.maxWidth, 292);
  // Flips above trigger when below overflows viewport.
  assert.equal(narrow.top, 680 - 240 - 2);
});

test('art-select closes on Escape with focus restoration and on outside click', () => {
  const prevDoc = globalThis.document;
  const prevWinListeners = new Map();
  const prevAdd = globalThis.addEventListener;
  const prevInnerW = globalThis.innerWidth;
  const prevInnerH = globalThis.innerHeight;

  let activeElement = null;
  class El {
    constructor(tag = 'DIV') {
      this.tagName = tag.toUpperCase();
      this.className = '';
      this.id = '';
      this.attrs = new Map();
      this.style = {};
      this.children = [];
      this.parentElement = null;
      this.hidden = false;
      this.disabled = false;
      this._listeners = [];
      this.dataset = {};
      this.classList = {
        toggle: () => {},
        contains: (c) => this.className.split(/\s+/).includes(c),
        add: (c) => { if (!this.classList.contains(c)) this.className = `${this.className} ${c}`.trim(); },
        remove: (c) => { this.className = this.className.split(/\s+/).filter((x) => x !== c).join(' '); },
      };
    }
    set innerHTML(html) {
      this._innerHTML = String(html);
      this.children = [];
      if (this._innerHTML.includes('art-select-trigger')) {
        const wrap = new El('DIV');
        wrap.className = 'art-select';
        const btn = new El('BUTTON');
        btn.className = 'art-select-trigger';
        btn.setAttribute('aria-expanded', 'false');
        wrap.append(btn);
        this.append(wrap);
      }
    }
    get innerHTML() { return this._innerHTML || ''; }
    setAttribute(k, v) { this.attrs.set(k, String(v)); }
    getAttribute(k) { return this.attrs.has(k) ? this.attrs.get(k) : null; }
    removeAttribute(k) { this.attrs.delete(k); }
    append(...nodes) { for (const n of nodes) { if (n instanceof El) { n.parentElement = this; this.children.push(n); } } }
    replaceChildren(...nodes) { this.children = []; this.append(...nodes); }
    remove() { if (this.parentElement) this.parentElement.children = this.parentElement.children.filter((c) => c !== this); this.parentElement = null; }
    contains(node) { let c = node; while (c) { if (c === this) return true; c = c.parentElement; } return false; }
    closest() { return null; }
    querySelectorAll(sel) {
      const out = [];
      const cls = sel.startsWith('.') ? sel.slice(1) : null;
      const walk = (n) => {
        for (const ch of n.children) {
          if (cls && ch.classList.contains(cls)) out.push(ch);
          walk(ch);
        }
      };
      walk(this);
      return out;
    }
    querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
    getBoundingClientRect() { return { left: 20, right: 200, top: 40, bottom: 72, width: 180, height: 32 }; }
    focus() { activeElement = this; }
    addEventListener(type, fn, cap) { this._listeners.push({ type, fn, cap: Boolean(cap) }); }
    dispatch(type, ev = {}) {
      const event = {
        type,
        target: this,
        defaultPrevented: false,
        stopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.stopped = true; },
        ...ev,
      };
      for (const l of this._listeners) if (l.type === type) l.fn(event);
      return event;
    }
  }

  const body = new El('BODY');
  const doc = {
    body,
    get activeElement() { return activeElement; },
    _listeners: [],
    createElement(tag) { return new El(tag); },
    addEventListener(type, fn, cap) { this._listeners.push({ type, fn, cap: Boolean(cap) }); },
    dispatch(type, ev = {}) {
      const event = {
        type,
        target: body,
        defaultPrevented: false,
        stopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.stopped = true; },
        ...ev,
      };
      for (const l of this._listeners) if (l.type === type) l.fn(event);
      return event;
    },
  };

  globalThis.document = doc;
  globalThis.addEventListener = (t, fn) => prevWinListeners.set(t, fn);
  globalThis.innerWidth = 1024;
  globalThis.innerHeight = 768;

  try {
    initArtSelects();
    const host = new El('DIV');
    body.append(host);
    const select = mountArtSelect({
      host,
      label: '测试下拉',
      options: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }],
      value: 'a',
    });
    const trigger = host.querySelector('.art-select-trigger');
    // Open via trigger click
    trigger.dispatch('click');
    assert.equal(trigger.getAttribute('aria-expanded'), 'true');
    // Escape closes and restores focus to trigger
    const escEvent = doc.dispatch('keydown', { key: 'Escape' });
    assert.equal(escEvent.defaultPrevented, true);
    assert.equal(trigger.getAttribute('aria-expanded'), 'false');
    assert.equal(activeElement, trigger);

    // Re-open and close via outside click
    trigger.dispatch('click');
    assert.equal(trigger.getAttribute('aria-expanded'), 'true');
    const outside = new El('DIV');
    body.append(outside);
    doc.dispatch('click', { target: outside });
    assert.equal(trigger.getAttribute('aria-expanded'), 'false');
    select.close();
  } finally {
    closeArtSelect();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
    globalThis.innerWidth = prevInnerW;
    globalThis.innerHeight = prevInnerH;
  }
});

test('isDialogCloseOrInfo and pickDialogInitialFocus skip close/info buttons', () => {
  const makeNode = (tag, { cls = '', attrs = {}, hidden = false, disabled = false, type = '', parent = null } = {}) => ({
    tagName: tag.toUpperCase(),
    hidden,
    disabled,
    type,
    parentElement: parent,
    tabIndex: undefined,
    classList: { contains: (c) => cls.split(/\s+/).includes(c) },
    getAttribute: (k) => (k in attrs ? attrs[k] : null),
    matches: (sel) => sel.split(',').some((s) => {
      const m = s.trim().match(/^\[([^=\]]+)\]$/);
      return m ? m[1] in attrs : false;
    }),
    closest: (sel) => {
      let cur = parent;
      while (cur) {
        if (sel.split(',').some((s) => cur.classList?.contains(s.trim().slice(1)))) return cur;
        cur = cur.parentElement;
      }
      return null;
    },
  });

  const head = makeNode('DIV', { cls: 'dialog-head' });
  const closeBtn = makeNode('BUTTON', { attrs: { 'data-close-dialog': '' }, parent: head });
  const infoBtn = makeNode('BUTTON', { cls: 'info' });
  const ariaClose = makeNode('BUTTON', { attrs: { 'aria-label': '关闭' } });
  const submitBtn = makeNode('BUTTON', { cls: 'primary' });
  assert.equal(isDialogCloseOrInfo(closeBtn), true);
  assert.equal(isDialogCloseOrInfo(infoBtn), true);
  assert.equal(isDialogCloseOrInfo(ariaClose), true);
  assert.equal(isDialogCloseOrInfo(submitBtn), false);

  const hiddenField = makeNode('INPUT', { hidden: true });
  const disabledField = makeNode('INPUT', { disabled: true });
  const visibleInput = makeNode('INPUT', { type: 'text' });
  const dialogWithInput = {
    querySelectorAll: () => [hiddenField, disabledField, visibleInput],
    getAttribute: () => null,
  };
  assert.equal(pickDialogInitialFocus(dialogWithInput), visibleInput);

  const dialogWithoutInput = {
    querySelectorAll: () => [hiddenField, disabledField],
    getAttribute: () => null,
    tabIndex: undefined,
  };
  assert.equal(pickDialogInitialFocus(dialogWithoutInput), dialogWithoutInput);
  assert.equal(dialogWithoutInput.tabIndex, -1);
});

test('audit formatting translates all codes to Chinese and hides raw UUIDs while preserving named subjects', () => {
  assert.ok(AUDIT_CATEGORIES.length >= 6);
  for (const [code, label] of Object.entries(AUDIT_ACTION_TEXT)) {
    assert.equal(auditActionLabel(code), label);
    assert.ok(!/[a-z]+\.[a-z_]+/.test(label), `label for ${code} must not contain raw code`);
  }
  assert.equal(auditActionLabel('job.future_event'), '任务操作');
  assert.equal(auditActionLabel('printer.future_event'), '设备操作');
  assert.equal(auditActionLabel('unknown.thing'), '系统记录');
  assert.equal(auditActionCategory('draft.created'), 'editor');
  assert.equal(auditActionCategory('retention.pruned'), 'system');

  const uuid = '39f49f18-4821-4d48-878b-4a34f6448e0e';
  assert.equal(isUuidLike(uuid), true);
  assert.equal(isUuidLike('PAGE-2-ROW'), false);

  // Server-resolved label wins
  assert.equal(auditSubjectLabel({ action: 'job.queued', subject: uuid, subject_label: '资产标签' }), '资产标签');
  // Known system key maps cleanly
  assert.equal(auditSubjectLabel({ action: 'settings.updated', subject: 'scheduling_strategy' }), '调度策略');
  // UUID falls back to printer lookup or Chinese placeholder, never leaks UUID
  assert.equal(auditSubjectLabel({ action: 'printer.updated', subject: uuid }, () => ({ name: '办公室 PT-P950NW' })), '办公室 PT-P950NW');
  const fallback = auditSubjectLabel({ action: 'job.completed', subject: uuid });
  assert.equal(fallback, '历史任务');
  assert.ok(!fallback.includes(uuid));
  // Non-UUID explicit subject stays intact (e.g. legacy test fixtures)
  assert.equal(auditSubjectLabel({ action: 'job.queued', subject: 'PAGE-2-ROW' }), 'PAGE-2-ROW');
});

test('matchPrinter, matchJob, and jobInlineSummary work for global search and inline failure reasons', () => {
  const printer = { id: 'p1', name: '办公室 PT', manufacturer: 'Brother', model: 'PT-P950NW', location: '3F', endpoint: '192.0.2.20:9100' };
  assert.equal(matchPrinter(printer, 'pt 3f'), true);
  assert.equal(matchPrinter(printer, 'epson'), false);

  const job = {
    id: 'j1',
    name: '机柜巡检标签',
    printer_id: 'p1',
    status: 'needs_review',
    detail: '打印到一半缺带，请现场核对输出。',
    native: { output_pages: 5, confirmed_pages: 2 },
  };
  assert.equal(matchJob(job, '巡检 pt-p950nw', () => printer), true);
  assert.equal(matchJob(job, '缺带', () => printer), true);
  assert.equal(matchJob(job, '不存在', () => printer), false);

  const summary = jobInlineSummary(job);
  assert.ok(summary);
  assert.equal(summary.text, '打印到一半缺带 · 已完 2/5 张');
  assert.equal(summary.full, '打印到一半缺带，请现场核对输出。');

  // Completed / queued jobs do not show an inline error summary
  assert.equal(jobInlineSummary({ status: 'completed', detail: '已完成' }), null);
  assert.equal(jobInlineSummary({ status: 'queued', detail: '排队中' }), null);
});

test('catalog-filter cleans supply names, formats compact widths, filters tables, and hides native MIME', () => {
  assert.equal(cleanSupplyFamily('Premium'), '高级标签带');
  assert.equal(cleanSupplyFamily('Flexible ID'), '柔性标识带');
  assert.equal(cleanSupplyName('蓝色（D）'), '蓝色');
  assert.equal(cleanSupplyName('黄色（F）'), '黄色');
  assert.equal(cleanSupplyName('莓果粉（S）'), '莓果粉');
  assert.equal(cleanSupplyName('金色（Premium）'), '金色（高级）');
  assert.equal(cleanSupplyName('白色（Flexible ID）'), '白色（柔性）');
  assert.equal(formatTextColorCaption('模板带'), '模板带');
  assert.equal(formatTextColorCaption('黑色'), '黑色字');
  assert.equal(KIND_TEXT.stencil, '模板带');

  const kinds = {
    brother_pt: { label: 'Brother PT-P950NW', manufacturer: 'Brother', model: 'PT-P950NW' },
    epson_lw: { label: 'Epson LW-Z5000', manufacturer: 'Epson', model: 'LW-Z5000' },
  };
  assert.deepEqual(Object.keys(filterPrinterKinds(kinds, 'z5000')), ['epson_lw']);

  const model = {
    manufacturer: 'Brother',
    model: 'PT-P950NW',
    native: true,
    widths: [3.5, 6, 12, 24, 36, 21],
    width_labels: ['', '', '', '', '', '21（FLe）'],
  };
  const widthSummary = formatModelWidths(model, (_, w) => String(w));
  assert.equal(widthSummary.text, '3.5 / 6 / 12 / 24 / 36 mm');
  assert.equal(widthSummary.note, '另含 FLe');
  assert.match(widthSummary.tip, /21（FLe）/);

  const models = [
    model,
    { manufacturer: 'Epson', model: 'LW-600P', native: true, requires_local_agent: true, adapter: 'epson_labelworks', connections: { usb: true }, agent_identifiers: { usb: {} }, widths: [6, 12] },
    { manufacturer: 'Other', model: 'X1', native: false },
  ];
  assert.equal(modelStatusInfo(models[0]).code, 'supported');
  assert.equal(modelStatusInfo(models[1]).code, 'local_agent');
  assert.equal(modelStatusInfo(models[2]).code, 'unsupported');
  // Needs the local agent but has no transport the agent can drive yet.
  assert.equal(modelStatusInfo({ manufacturer: 'Other', model: 'LocalOnly', native: true, requires_local_agent: true, adapter: 'raw_tcp', connections: { usb: false, bluetooth_classic: false, ble: false }, agent_identifiers: {}, widths: [6, 12] }).code, 'unsupported');
  // BLE-only agent models now show local_agent ("代理").
  assert.equal(modelStatusInfo({ manufacturer: 'Brother', model: 'PT-P320BT', native: true, requires_local_agent: true, adapter: 'brother_raster', connections: { usb: false, bluetooth_classic: false, ble: true }, agent_identifiers: { usb: null, bluetooth_classic: null, ble: {} }, widths: [6, 12] }).code, 'local_agent');
  // Bluetooth Classic agent-only models now show local_agent ("代理").
  assert.equal(modelStatusInfo({ manufacturer: 'Epson', model: 'LW-C410', native: true, requires_local_agent: true, adapter: 'epson_labelworks', connections: { usb: false, bluetooth_classic: true }, agent_identifiers: { bluetooth_classic: { status_command: 'Q' } }, widths: [6, 12] }).code, 'local_agent');
  assert.equal(filterModelTable(models, { maker: 'Brother', status: 'supported', query: '950' }, (_, w) => String(w)).length, 1);
  assert.equal(filterModelTable(models, { status: 'local_agent' }).length, 1);

  const catalogue = [{
    manufacturer: 'Brother',
    tape_colors: [{ code: 9, name: '透明' }, { code: 144, name: '白色（Flexible ID）' }],
    text_colors: [{ code: 1, name: '白色' }, { code: 8, name: '黑色' }],
    combinations: [
      { id: 'WhiteOnClear', kind: 'tape', family: '标准', tape: 9, text: 1 },
      { id: 'Flex', kind: 'flexible', family: 'Flexible ID', tape: 144, text: 8 },
    ],
    media: [{ name: '12mm', kind: 'tape', width_mm: 12, models: ['PT-P950NW'] }],
  }];
  const filtered = filterSupplyCatalogue(catalogue, { query: '柔性' }, KIND_TEXT);
  assert.equal(filtered.length, 1);
  assert.equal(filtered[0].combinations.length, 1);
  assert.equal(filtered[0].combinations[0].id, 'Flex');

  assert.equal(formatDeviceFormats({ adapter: 'brother_raster', capabilities: { document_formats: ['image/png'] } }), null);
  assert.equal(formatDeviceFormats({ adapter: 'raw_tcp' }), '打印文件');
  assert.equal(formatDeviceFormats({ adapter: 'ipp', capabilities: { document_formats: ['application/pdf', 'image/png', 'image/pwg-raster'] } }), 'PDF / PNG / 打印图像');

  const issues = printerIssuesList({ last_error: '连接超时', adapter: 'raw_tcp', capabilities: { warnings: ['无法查询缺带'] } });
  assert.equal(issues.length, 2);
});

test('sortDiscoveredDevices sorts by support tier then numeric IPv4 order', () => {
  const sorted = sortDiscoveredDevices([
    { support: 'unidentified', address: '192.0.2.2' },
    { support: 'device', address: '192.0.2.10' },
    { support: 'device', address: '192.0.2.2' },
    { support: 'local_agent', address: '192.0.2.5' },
    { support: 'standard', address: '192.0.2.3' },
  ]);
  assert.deepEqual(sorted.map((d) => `${d.support}:${d.address}`), [
    'device:192.0.2.2',
    'device:192.0.2.10',
    'standard:192.0.2.3',
    'local_agent:192.0.2.5',
    'unidentified:192.0.2.2',
  ]);
});

test('supplyArt renders white-on-clear with dark high-contrast checkerboard and thicker outline', () => {
  const whiteOnClear = supplyArt({
    kind: 'tape',
    widthMm: 12,
    tape: { name: '透明', rgb: '#e1ecee', finish: 'clear' },
    text: { name: '白色', rgb: '#ffffff', finish: 'plain' },
  });
  assert.match(whiteOnClear, /#323a45/);
  assert.match(whiteOnClear, /#485362/);
  assert.match(whiteOnClear, /stroke="#1f2630"/);
  assert.match(whiteOnClear, /paint-order="stroke"/);
  assert.match(whiteOnClear, /stroke-dasharray="/);

  const blackOnClear = supplyArt({
    kind: 'tape',
    widthMm: 12,
    tape: { name: '透明', rgb: '#eefbfe', finish: 'clear' },
    text: { name: '黑色', rgb: '#000000', finish: 'plain' },
  });
  assert.match(blackOnClear, /#ffffff/);
  assert.match(blackOnClear, /#cfd5dd/);
  assert.doesNotMatch(blackOnClear, /#323a45/);
});
