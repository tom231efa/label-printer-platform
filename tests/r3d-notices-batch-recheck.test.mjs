import assert from 'node:assert/strict';
import test from 'node:test';
import { setModels, summarizeSyncToast } from '../web/app-common.js';
import { mountDiscovery, summarizeDiscoveryAddToast } from '../web/discovery.js';
import { hideToast, noticeSource, toast } from '../web/ui.js';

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
    insertBefore(newNode, refNode) {
      if (!newNode) return newNode;
      if (newNode.parentElement) newNode.remove();
      newNode.parentElement = this;
      const idx = refNode ? this.children.indexOf(refNode) : -1;
      if (idx < 0) this.children.push(newNode);
      else this.children.splice(idx, 0, newNode);
      return newNode;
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
  };
  return { doc, toastEl, MiniNode };
}

function makeSyncResult(id, name, { ok = true, blocked = false, warn = false, notes = [] } = {}) {
  return { id, name, ok, blocked, warn, widthFailed: false, notes, printer: null };
}

function readAlertDetails(toastEl) {
  const alertSlot = toastEl.querySelector('.toast-slot-alert');
  if (!alertSlot || alertSlot.hidden) return null;
  const summary = alertSlot.querySelector('.toast-summary')?.textContent
    ?? alertSlot.querySelector('.toast-text')?.textContent
    ?? '';
  const rows = alertSlot.querySelectorAll('.toast-detail-item').map((li) => ({
    title: li.querySelector('strong')?.textContent ?? '',
    detail: li.querySelector('span')?.textContent ?? '',
  }));
  return {
    summary,
    tone: alertSlot.classList.contains('toast-error') ? 'error' : 'warn',
    hasAction: Boolean(alertSlot.querySelector('.link')),
    rows,
  };
}

function mulberry32(seed) {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

test('R3d-5: 批量同步失败后只重试其中一个且再次失败，未参与重试的失败对象不丢失且明细同步更新', () => {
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

    // 1. A & B both fail
    const batchFail = summarizeSyncToast([
      makeSyncResult('p-a', '标签机 A', { ok: false, notes: ['超时'] }),
      makeSyncResult('p-b', '标签机 B', { ok: false, notes: ['设备离线'] }),
    ]);
    toast(batchFail.message, batchFail.action, batchFail.options);
    const toggleBtn = toastEl.querySelector('.toast-toggle');
    toggleBtn.focus();
    toggleBtn.click();
    assert.deepEqual(readAlertDetails(toastEl)?.rows, [
      { title: '标签机 A', detail: '超时' },
      { title: '标签机 B', detail: '设备离线' },
    ]);

    // 2. Retry ONLY A and A fails again -> B MUST stay, A detail updates in place!
    const retryAFail = summarizeSyncToast([
      makeSyncResult('p-a', '标签机 A', { ok: false, notes: ['拒绝连接'] }),
    ]);
    toast(retryAFail.message, retryAFail.action, retryAFail.options);

    const afterRetryAFail = readAlertDetails(toastEl);
    assert.ok(afterRetryAFail);
    assert.equal(afterRetryAFail.summary, '2 台同步失败');
    assert.deepEqual(afterRetryAFail.rows, [
      { title: '标签机 A', detail: '拒绝连接' },
      { title: '标签机 B', detail: '设备离线' },
    ]);
    assert.equal(doc.activeElement, toggleBtn, 'focus preserved on in-place retry update');
    assert.equal(toastEl.querySelector('.toast-detail').hidden, false, 'detail drawer stays expanded');

    // 3. A succeeds -> B MUST still remain ("1 台同步失败")
    const retryAOk = summarizeSyncToast([makeSyncResult('p-a', '标签机 A', { ok: true })]);
    toast(retryAOk.message, retryAOk.action, retryAOk.options);

    const afterAOk = readAlertDetails(toastEl);
    assert.ok(afterAOk);
    assert.equal(afterAOk.summary, '1 台同步失败');
    assert.deepEqual(afterAOk.rows, [{ title: '标签机 B', detail: '设备离线' }]);

    // 4. B succeeds -> failed set empty -> alert closes
    const retryBOk = summarizeSyncToast([makeSyncResult('p-b', '标签机 B', { ok: true })]);
    toast(retryBOk.message, retryBOk.action, retryBOk.options);
    assert.equal(readAlertDetails(toastEl), null);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3d-5: 连续单台失败合并计数、混合批次清理成功台、blocked 动作按钮就地增删、跨操作替换', () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  try {
    hideToast();
    const showJobsAction = { label: '查看任务', run: () => {} };

    // Sequential single failures: A fails, then B becomes blocked -> merges into "1 台同步失败，1 台待更新" with action
    const failA = summarizeSyncToast([makeSyncResult('p-a', '标签机 A', { ok: false, notes: ['离线'] })], { showJobsAction });
    toast(failA.message, failA.action, failA.options);
    assert.equal(readAlertDetails(toastEl)?.hasAction, false);

    const blockedB = summarizeSyncToast(
      [makeSyncResult('p-b', '标签机 B', { ok: true, blocked: true, notes: ['有未完成任务暂未更新'] })],
      { showJobsAction },
    );
    toast(blockedB.message, blockedB.action, blockedB.options);
    const merged = readAlertDetails(toastEl);
    assert.equal(merged?.summary, '1 台同步失败，1 台待更新');
    assert.equal(merged?.tone, 'error');
    assert.equal(merged?.hasAction, true, 'action button inserted in-place when blocked printer merges in');
    assert.deepEqual(merged?.rows.map((r) => r.title), ['标签机 A', '标签机 B']);

    // Mixed batch [A (ok), C (fail)] -> removes A, keeps B (blocked), adds C (fail)
    const mixedAC = summarizeSyncToast(
      [
        makeSyncResult('p-a', '标签机 A', { ok: true }),
        makeSyncResult('p-c', '标签机 C', { ok: false, notes: ['无响应'] }),
      ],
      { showJobsAction },
    );
    toast(mixedAC.message, mixedAC.action, mixedAC.options);
    const afterMixed = readAlertDetails(toastEl);
    assert.equal(afterMixed?.summary, '1 台同步失败，1 台待更新');
    assert.equal(afterMixed?.hasAction, true);
    assert.deepEqual(afterMixed?.rows.map((r) => r.title), ['标签机 B', '标签机 C']);

    // Unrelated operation alert replaces sync alert
    toast('字体上传失败', {
      tone: 'error',
      source: noticeSource('font-upload', 'f1'),
      sources: [noticeSource('font-upload', 'f1')],
      details: [{ source: noticeSource('font-upload', 'f1'), title: 'f1.ttf', detail: '损坏', tone: 'error' }],
    });
    const afterOtherOp = readAlertDetails(toastEl);
    assert.deepEqual(afterOtherOp?.rows.map((r) => r.title), ['f1.ttf']);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3d-5: 发现页批量添加部分重试保留未参与重试的失败设备，混合批次清除成功设备', async () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl, MiniNode } = createMiniDom();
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

  const failAdd = new Set(['192.0.2.10', '192.0.2.11', '192.0.2.12']);
  const failReason = new Map([
    ['192.0.2.10', '连接超时'],
    ['192.0.2.11', '端口拒绝'],
    ['192.0.2.12', '型号未识别'],
  ]);
  const api = async (path, method = 'GET', body) => {
    if (path === '/api/discovery' && method === 'GET') {
      return { ranges: ['192.0.2.0/24'] };
    }
    if (path === '/api/discovery' && method === 'POST') {
      return {
        scanned: 3,
        devices: [
          { address: '192.0.2.10', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.10:9100', support: 'official' },
          { address: '192.0.2.11', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.11:9100', support: 'official' },
          { address: '192.0.2.12', manufacturer: 'Brother', model: 'PT-P950NW', adapter: 'brother_raster', endpoint: 'tcp://192.0.2.12:9100', support: 'official' },
        ],
      };
    }
    if (path === '/api/printers' && method === 'POST') {
      const addr = body.name.split(' ').at(-1);
      if (failAdd.has(addr)) throw new Error(failReason.get(addr) || '添加失败');
      return { id: `pr-${addr}`, name: body.name };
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

    await discovery.open();
    await new Promise((r) => setTimeout(r, 10));

    // 1. Batch add [10, 11, 12] all fail
    await addAllBtn.onclick();
    assert.deepEqual(readAlertDetails(toastEl)?.rows.map((r) => r.title), [
      '192.0.2.10',
      '192.0.2.11',
      '192.0.2.12',
    ]);

    // 2. Single retry 10 fails again -> 11 & 12 MUST stay, 10 detail updates
    failReason.set('192.0.2.10', '鉴权失败');
    const retry0 = new MiniNode('BUTTON');
    retry0.setAttribute('data-discovery-add', '0');
    dialog.dispatchEvent({ type: 'click', target: retry0 });
    await new Promise((r) => setTimeout(r, 10));
    const afterPartial = readAlertDetails(toastEl);
    assert.equal(afterPartial?.summary, '3 台添加失败');
    assert.deepEqual(afterPartial?.rows, [
      { title: '192.0.2.10', detail: '鉴权失败' },
      { title: '192.0.2.11', detail: '端口拒绝' },
      { title: '192.0.2.12', detail: '型号未识别' },
    ]);

    // 3. Batch add remaining: 10 succeeds, 11 & 12 fail -> 10 MUST be cleared from alert!
    failAdd.delete('192.0.2.10');
    failReason.set('192.0.2.11', '依然拒绝');
    await addAllBtn.onclick();
    const afterMixed = readAlertDetails(toastEl);
    assert.deepEqual(afterMixed?.rows, [
      { title: '192.0.2.11', detail: '依然拒绝' },
      { title: '192.0.2.12', detail: '型号未识别' },
    ]);

    // 4. Retry 11 & 12 one by one -> alert closes only when both succeed
    failAdd.delete('192.0.2.11');
    const retry1 = new MiniNode('BUTTON');
    retry1.setAttribute('data-discovery-add', '1');
    dialog.dispatchEvent({ type: 'click', target: retry1 });
    await new Promise((r) => setTimeout(r, 10));
    assert.deepEqual(readAlertDetails(toastEl)?.rows, [{ title: '192.0.2.12', detail: '型号未识别' }]);

    failAdd.delete('192.0.2.12');
    const retry2 = new MiniNode('BUTTON');
    retry2.setAttribute('data-discovery-add', '2');
    dialog.dispatchEvent({ type: 'click', target: retry2 });
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(readAlertDetails(toastEl), null);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3d-5: 固定种子随机序列不变量 — 批量同步、字体上传、发现页批量添加的浮条对象集合始终等于最近一次失败集合', () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  const rng = mulberry32(0x52336434);
  const randInt = (n) => Math.floor(rng() * n);
  const pickSubset = (arr, minSize, maxSize) => {
    const copy = [...arr];
    for (let i = copy.length - 1; i > 0; i--) {
      const j = randInt(i + 1);
      [copy[i], copy[j]] = [copy[j], copy[i]];
    }
    const size = Math.min(copy.length, minSize + randInt(Math.max(1, maxSize - minSize + 1)));
    return copy.slice(0, size);
  };

  try {
    const operations = [
      {
        name: 'sync',
        universe: ['p-1', 'p-2', 'p-3', 'p-4', 'p-5', 'p-6', 'p-7'],
        labelOf: (id) => `设备 ${id}`,
        emitBatch(entries) {
          const summary = summarizeSyncToast(
            entries.map((e) =>
              makeSyncResult(e.id, `设备 ${e.id}`, {
                ok: e.ok,
                notes: e.ok ? [] : [e.reason],
              }),
            ),
          );
          if (summary) toast(summary.message, summary.action, summary.options);
        },
        assertSummaryCount(summary, count) {
          if (count > 1) assert.equal(summary, `${count} 台同步失败`);
        },
      },
      {
        name: 'font-upload',
        universe: ['f1', 'f2', 'f3', 'f4', 'f5', 'f6'],
        labelOf: (id) => `${id}.ttf`,
        emitBatch(entries) {
          const formatFontSummary = (rem) => ({
            message: `${rem.length} 个字体上传失败`,
            tone: 'error',
          });
          if (entries.length === 1) {
            const e = entries[0];
            const src = noticeSource('font-upload', e.id);
            if (e.ok) {
              toast('字体已上传', { tone: 'success', source: src, clearsSources: [src] });
            } else {
              toast(e.reason, {
                tone: 'error',
                source: src,
                sources: [src],
                details: [{ source: src, title: `${e.id}.ttf`, detail: e.reason, tone: 'error' }],
                formatBatchSummary: formatFontSummary,
              });
            }
            return;
          }
          const failed = entries
            .filter((e) => !e.ok)
            .map((e) => ({
              source: noticeSource('font-upload', e.id),
              title: `${e.id}.ttf`,
              detail: e.reason,
              tone: 'error',
            }));
          const okSources = entries
            .filter((e) => e.ok)
            .map((e) => noticeSource('font-upload', e.id));
          if (failed.length) {
            const failedSources = failed.map((d) => d.source);
            toast(`${failed.length} 个字体上传失败`, {
              tone: 'error',
              ...(failedSources.length === 1 ? { source: failedSources[0] } : {}),
              sources: failedSources,
              ...(okSources.length ? { clearsSources: okSources } : {}),
              details: failed,
              formatBatchSummary: formatFontSummary,
            });
          } else {
            toast('字体已上传', { tone: 'success', clearsSources: okSources });
          }
        },
        assertSummaryCount(summary, count) {
          if (count > 1) assert.equal(summary, `${count} 个字体上传失败`);
        },
      },
      {
        name: 'discovery-add',
        universe: ['192.0.2.1', '192.0.2.2', '192.0.2.3', '192.0.2.4', '192.0.2.5', '192.0.2.6'],
        labelOf: (id) => id,
        emitBatch(entries) {
          const failed = entries
            .filter((e) => !e.ok)
            .map((e) => ({
              source: noticeSource('discovery-add', e.id),
              title: e.id,
              detail: e.reason,
              tone: 'error',
            }));
          const savedSources = entries
            .filter((e) => e.ok)
            .map((e) => noticeSource('discovery-add', e.id));
          const summary = summarizeDiscoveryAddToast({
            savedCount: savedSources.length,
            failed,
            savedSources,
          });
          if (summary) toast(summary.message, summary.options);
        },
        assertSummaryCount(summary, count) {
          if (count > 1 && !summary.startsWith('已添 ')) assert.equal(summary, `${count} 台添加失败`);
        },
      },
    ];

    for (const op of operations) {
      hideToast();
      const expectedFailed = new Map();

      for (let step = 1; step <= 80; step++) {
        const failedIds = [...expectedFailed.keys()];
        const nonFailedIds = op.universe.filter((id) => !expectedFailed.has(id));
        const actionRoll = randInt(5);
        let batch = [];

        if (actionRoll === 0 || failedIds.length === 0) {
          const subset = pickSubset(op.universe, 2, 4);
          batch = subset.map((id) => ({ id, ok: false, reason: `错#${step}-${id}` }));
        } else if (actionRoll === 1) {
          const subset = pickSubset(failedIds, 1, Math.max(1, failedIds.length));
          batch = subset.map((id) => {
            const ok = rng() < 0.45;
            return { id, ok, reason: ok ? '' : `重错#${step}-${id}` };
          });
        } else if (actionRoll === 2 && nonFailedIds.length > 0) {
          const subset = pickSubset(nonFailedIds, 1, Math.min(3, nonFailedIds.length));
          batch = subset.map((id) => ({ id, ok: true, reason: '' }));
        } else if (actionRoll === 3) {
          const id = failedIds[randInt(failedIds.length)];
          batch = [{ id, ok: true, reason: '' }];
        } else {
          const subset = pickSubset(op.universe, 1, 4);
          batch = subset.map((id) => {
            const ok = rng() < 0.5;
            return { id, ok, reason: ok ? '' : `混错#${step}-${id}` };
          });
        }

        for (const entry of batch) {
          if (entry.ok) expectedFailed.delete(entry.id);
          else expectedFailed.set(entry.id, entry.reason);
        }

        op.emitBatch(batch);

        const actual = readAlertDetails(toastEl);
        if (expectedFailed.size === 0) {
          assert.equal(actual, null, `[${op.name} step ${step}] alert must be hidden when failed set is empty`);
        } else {
          assert.ok(actual, `[${op.name} step ${step}] alert must be visible for ${expectedFailed.size} failures`);
          const actualMap = new Map(actual.rows.map((r) => [r.title, r.detail]));
          assert.equal(
            actual.rows.length,
            expectedFailed.size,
            `[${op.name} step ${step}] row count ${actual.rows.length} !== expected ${expectedFailed.size}`,
          );
          for (const [id, reason] of expectedFailed.entries()) {
            const label = op.labelOf(id);
            assert.equal(
              actualMap.get(label),
              reason,
              `[${op.name} step ${step}] object ${label} detail mismatch`,
            );
          }
          op.assertSummaryCount(actual.summary, expectedFailed.size);
        }
      }
    }
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});
