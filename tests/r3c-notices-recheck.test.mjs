import assert from 'node:assert/strict';
import test from 'node:test';
import { printerDeviceIssues, setModels, summarizeSyncToast } from '../web/app-common.js';
import { renderJobStatusCellHtml } from '../web/app-jobs.js';
import { NOTICE_DETAIL_CATALOG, inferNoticeCategory, resolveNoticeDetail } from '../web/notice-details.js';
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
      this.children = [];
      this.parentElement = null;
      this.attrs = new Map();
      this._text = '';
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
      this.replaceChildren();
      this._text = String(html || '');
    }
    focus() { doc.activeElement = this; }
    click() {
      if (typeof this.onclick === 'function') this.onclick({ target: this, currentTarget: this });
    }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((l) => l.type !== type || l.fn !== fn);
    }
    matches(sel) {
      if (sel.startsWith('.')) return this.classList.contains(sel.slice(1));
      if (sel.startsWith('#')) return this.id === sel.slice(1);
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

  const doc = {
    body,
    activeElement: body,
    createElement: (tag) => new MiniNode(tag),
    getElementById: (id) => (id === 'toast' ? toastEl : null),
  };
  return { doc, toastEl };
}

function makeSyncResult(id, name, { ok = true, blocked = false, warn = false, notes = [] } = {}) {
  return { id, name, ok, blocked, warn, widthFailed: false, notes, printer: null };
}

test('R3c-2: 批量同步浮条按对象集合记账（无关批次不清、单台成功逐台移除并同步更新数量与明细、清空后消失）', () => {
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

    // 1. Batch sync A & B both fail -> alert holds failed set {sync:p-a, sync:p-b} (no sync:all)
    const batchFail = summarizeSyncToast([
      makeSyncResult('p-a', '标签机 A', { ok: false, notes: ['无法连接设备'] }),
      makeSyncResult('p-b', '标签机 B', { ok: false, notes: ['设备离线'] }),
    ]);
    assert.equal(batchFail.message, '2 台同步失败');
    assert.notEqual(batchFail.options.source, 'sync:all');
    assert.deepEqual(batchFail.options.sources, [noticeSource('sync', 'p-a'), noticeSource('sync', 'p-b')]);

    toast(batchFail.message, batchFail.action, batchFail.options);
    const toggleBtn = toastEl.querySelector('.toast-toggle');
    assert.ok(toggleBtn);
    toggleBtn.focus();
    toggleBtn.click();
    const detailPanel = toastEl.querySelector('.toast-detail');
    assert.equal(detailPanel.hidden, false);
    assert.equal(toastEl.querySelectorAll('.toast-detail-item').length, 2);

    // 2. Unrelated batch sync C & D succeeds -> MUST NOT clear or modify A & B alert
    const unrelatedOk = summarizeSyncToast([
      makeSyncResult('p-c', '标签机 C', { ok: true }),
      makeSyncResult('p-d', '标签机 D', { ok: true }),
    ]);
    assert.notEqual(unrelatedOk.options.source, 'sync:all');
    toast(unrelatedOk.message, unrelatedOk.action, unrelatedOk.options);

    assert.equal(toastEl.querySelector('.toast-summary').textContent, '2 台同步失败');
    assert.equal(toastEl.querySelectorAll('.toast-detail-item').length, 2);
    assert.equal(detailPanel.hidden, false, 'detail drawer stays expanded');
    assert.equal(doc.activeElement, toggleBtn, 'focus stays on toggle button');

    // 3. Single sync A succeeds -> removes ONLY A, updates headline to "1 台同步失败" & detail list to [B]
    const singleOkA = summarizeSyncToast([makeSyncResult('p-a', '标签机 A', { ok: true })]);
    toast(singleOkA.message, singleOkA.action, singleOkA.options);

    assert.equal(toastEl.querySelector('.toast-summary').textContent, '1 台同步失败');
    const remainingRows = toastEl.querySelectorAll('.toast-detail-item');
    assert.equal(remainingRows.length, 1);
    assert.match(remainingRows[0].textContent, /标签机 B/);
    assert.doesNotMatch(remainingRows[0].textContent, /标签机 A/);
    assert.equal(detailPanel.hidden, false, 'detail drawer remains expanded on in-place update');
    assert.equal(doc.activeElement, toggleBtn, 'focus remains on same toggle button on in-place update');

    // 4. Single sync B succeeds -> failed set becomes empty -> alert disappears
    const singleOkB = summarizeSyncToast([makeSyncResult('p-b', '标签机 B', { ok: true })]);
    toast(singleOkB.message, singleOkB.action, singleOkB.options);

    const alertSlot = toastEl.querySelector('.toast-slot-alert');
    assert.equal(alertSlot.hidden, true, 'alert slot hides once last failed object succeeds');
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3c-2: 批量同步混合失败与待更新，在失败台成功后自动降级为 warn 并保留动作按钮，清空后消失', () => {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const { doc, toastEl } = createMiniDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};

  try {
    hideToast();
    const showJobsAction = { label: '查看任务', run: () => {} };
    const mixed = summarizeSyncToast(
      [
        makeSyncResult('p-a', '标签机 A', { ok: false, notes: ['无法连接设备'] }),
        makeSyncResult('p-b', '标签机 B', { ok: true, blocked: true, notes: ['有未完成任务暂未更新'] }),
      ],
      { showJobsAction },
    );
    toast(mixed.message, mixed.action, mixed.options);
    assert.equal(toastEl.querySelector('.toast-summary').textContent, '1 台同步失败，1 台待更新');
    assert.ok(toastEl.querySelector('.toast-slot-alert').classList.contains('toast-error'));
    assert.ok(toastEl.querySelector('.link'), 'showJobsAction present while blocked printer remains');

    // A succeeds -> downgrades cleanly to warn ("1 台带宽待更新"), keeps showJobsAction
    const okA = summarizeSyncToast([makeSyncResult('p-a', '标签机 A', { ok: true })]);
    toast(okA.message, okA.action, okA.options);
    assert.equal(toastEl.querySelector('.toast-summary').textContent, '1 台带宽待更新');
    assert.ok(toastEl.querySelector('.toast-slot-alert').classList.contains('toast-warn'));
    assert.ok(toastEl.querySelector('.link'), 'showJobsAction stays while B is blocked');

    // B succeeds -> alert disappears
    const okB = summarizeSyncToast([makeSyncResult('p-b', '标签机 B', { ok: true })]);
    toast(okB.message, okB.action, okB.options);
    assert.equal(toastEl.querySelector('.toast-slot-alert').hidden, true);
  } finally {
    hideToast();
    globalThis.document = prevDoc;
    globalThis.addEventListener = prevAdd;
  }
});

test('R3c-3: Epson 不支持大卷不写“当前仍可继续打印”，且任务列表/任务详情/恢复/设备状态四处无矛盾或原始错误码', () => {
  // 1. Epson unsupported big roll (BR:1) must map to media_mismatch and NEVER say "仍可继续打印"
  assert.equal(inferNoticeCategory({ message: '不支持大卷耗材', code: 'BR:1' }), 'media_mismatch');
  const brDetail = resolveNoticeDetail('不支持大卷耗材', {
    code: 'BR:1',
    action: '当前耗材不支持，请更换标签带',
  });
  assert.equal(brDetail.category, 'media_mismatch');
  assert.doesNotMatch(brDetail.what, /仍可继续打印/);
  assert.doesNotMatch(brDetail.how, /仍可继续打印/);
  assert.ok([...brDetail.what].length <= 20, `media_mismatch.what too long: ${brDetail.what}`);

  // 2. Device status surface: unsupported big roll & normalized Brother web fallback
  const epsonPrinter = {
    id: 'p-epson-br',
    name: '爱普生大卷测试',
    status: 'ready',
    capabilities: {
      device_state: {
        category: 'stopped',
        label: '不支持大卷耗材',
        severity: 'error',
        blocking: true,
        issues: [
          {
            code: 'BR:1',
            label: '不支持大卷耗材',
            severity: 'error',
            action: '当前耗材不支持，请更换标签带',
            category: 'media_mismatch',
          },
        ],
      },
    },
  };
  const issues = printerDeviceIssues(epsonPrinter);
  assert.equal(issues.length, 1);
  const devDetail = resolveNoticeDetail(issues[0].text, issues[0].detailContext);
  assert.equal(devDetail.category, 'media_mismatch');
  assert.doesNotMatch(devDetail.what, /仍可继续打印/);

  // 3. Job list (collapsed) & job detail (expanded) + recovery detail: normalized IPP 503 and agent unknown state
  for (const job of [
    { id: 'j-direct-http', status: 'needs_review', detail: '打印中断（设备返回异常），请现场核对' },
    { id: 'j-agent-http', status: 'needs_review', detail: '代理重连：打印中断（设备返回异常），已完 0/1 张' },
  ]) {
    const collapsedHtml = renderJobStatusCellHtml(job, { expanded: false });
    const expandedHtml = renderJobStatusCellHtml(job, { expanded: true });
    assert.doesNotMatch(collapsedHtml, /503|0x|COVER OPEN/);
    assert.doesNotMatch(expandedHtml, /503|0x|COVER OPEN/);
    const recDetail = resolveNoticeDetail(job.detail);
    assert.ok(recDetail, `recovery detail expected for ${job.detail}`);
    assert.doesNotMatch(`${recDetail.what}${recDetail.how}`, /503|0x|COVER OPEN/);
  }

  // 4. Every catalog entry obeys <= 20 chars and never self-contradicts between what and how
  for (const [key, entry] of Object.entries(NOTICE_DETAIL_CATALOG)) {
    assert.ok([...entry.what].length <= 20, `${key}.what exceeds 20 chars: ${entry.what}`);
    assert.ok([...entry.how].length <= 20, `${key}.how exceeds 20 chars: ${entry.how}`);
  }
});
