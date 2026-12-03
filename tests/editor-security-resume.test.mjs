import test from 'node:test';
import assert from 'node:assert/strict';
import { createState, loadDocument, newDocument, validateDocument } from '../web/editor-model.js';
import { mountSequencePanel } from '../web/editor-data-ui.js';
import { sequenceDefaults } from '../web/editor-sequence.js';
import * as rangeMod from '../web/editor-output-range.js';
import * as recoveryMod from '../web/job-recovery.js';

function withMockSequenceDom(fn) {
  const prevDocument = globalThis.document;
  const elements = new Map();
  const makeEl = (id) => ({
    id,
    value: '',
    checked: false,
    hidden: false,
    disabled: false,
    innerHTML: '',
    textContent: '',
    dataset: {},
    addEventListener() {},
  });
  const ids = [
    'ed-seq-enabled', 'ed-seq-field', 'ed-seq-mode', 'ed-seq-start', 'ed-seq-start-text',
    'ed-seq-alpha-start', 'ed-seq-step', 'ed-seq-digits', 'ed-seq-repeat', 'ed-seq-limit',
    'ed-seq-format', 'ed-seq-zero-fill', 'ed-seq-thousand-sep', 'ed-seq-prefix', 'ed-seq-suffix',
    'ed-seq-reset-after', 'ed-seq-reset-record', 'ed-seq-progress', 'ed-seq-reset-now',
    'ed-seq-template', 'ed-seq-substring-start', 'ed-seq-substring-length', 'ed-seq-substring-kind',
    'ed-seq-selected', 'ed-seq-segments', 'ed-seq-seg-add', 'ed-seq-example',
  ];
  for (const id of ids) elements.set(id, makeEl(id));
  globalThis.document = {
    activeElement: null,
    getElementById: (id) => elements.get(id) || null,
    querySelectorAll: () => [],
  };
  try {
    return fn(elements);
  } finally {
    globalThis.document = prevDocument;
  }
}

test('F1: 文档校验拒绝组合流水号和顶层流水号中的非法类型与越界数值', () => {
  const docWithSeq = (override) => ({
    ...newDocument(),
    sequence: { ...sequenceDefaults(), ...override },
  });

  // Valid legacy (no sequence) and modern segment documents remain accepted.
  const legacy = newDocument();
  delete legacy.sequence;
  assert.doesNotThrow(() => validateDocument(legacy));
  assert.doesNotThrow(() => validateDocument(docWithSeq({
    enabled: true,
    mode: 'segments',
    segments: [
      { kind: 'string', text: 'R-' },
      { kind: 'numeric', radix: 10, start: 1, step: 2, repeat: 3, digits: 4, zero_fill: true, thousand_sep: false, limit: '99', format: '' },
      { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 2, limit: 'Z' },
      { kind: 'newline' },
    ],
  })));

  // Quoted injection payloads in numeric/alphabetic segment fields must be rejected at validation time.
  const badSegments = [
    [{ kind: 'numeric', radix: 10, start: '1" autofocus onfocus="x' }],
    [{ kind: 'numeric', radix: 10, start: '1' }],
    [{ kind: 'numeric', radix: 10, start: 1.5 }],
    [{ kind: 'numeric', radix: 10, start: 1_000_000_000 }],
    [{ kind: 'numeric', radix: 10, step: '1" data-x="1' }],
    [{ kind: 'numeric', radix: 10, step: 1_000_000 }],
    [{ kind: 'numeric', radix: 10, repeat: '2" data-x="1' }],
    [{ kind: 'numeric', radix: 10, repeat: 0 }],
    [{ kind: 'numeric', radix: 10, repeat: 10_001 }],
    [{ kind: 'numeric', radix: 10, digits: '3" data-x="1' }],
    [{ kind: 'numeric', radix: 10, digits: -1 }],
    [{ kind: 'numeric', radix: 10, digits: 17 }],
    [{ kind: 'numeric', radix: '10', start: 1 }],
    [{ kind: 'numeric', radix: 2, start: 1 }],
    [{ kind: 'alphabetic', alpha_start: 'A', step: '1" data-x="1' }],
    [{ kind: 'alphabetic', alpha_start: 'A', repeat: '1" data-x="1' }],
    [{ kind: 'alphabetic', alpha_start: 'A', repeat: 0 }],
    [{ kind: 'unknown' }],
    [],
    Array.from({ length: 5 }, () => ({ kind: 'newline' })),
  ];
  for (const segments of badSegments) {
    const doc = docWithSeq({ enabled: true, mode: 'segments', segments });
    assert.throws(() => validateDocument(doc), `expected invalid segments to fail: ${JSON.stringify(segments)}`);
    assert.throws(() => loadDocument(createState(), doc, '恶意模板'));
  }

  // Top-level sequence numeric fields must also reject strings / out-of-range values.
  for (const override of [
    { start: '1" data-x="1' },
    { start: -1_000_000_000 },
    { step: '1" data-x="1' },
    { step: 1_000_000 },
    { digits: '3' },
    { digits: 17 },
    { repeat: '2' },
    { repeat: 0 },
    { radix: '16' },
    { continue_offset: -1 },
    { mode: 'invalid' },
  ]) {
    assert.throws(() => validateDocument(docWithSeq(override)), `expected invalid sequence to fail: ${JSON.stringify(override)}`);
  }
});

test('F1: 组合流水号渲染对所有属性进行转义，带双引号的值不能破坏属性边界', () => {
  withMockSequenceDom((elements) => {
    const state = createState();
    state.sequence = {
      ...sequenceDefaults(),
      enabled: true,
      mode: 'segments',
      segments: [
        {
          kind: 'numeric',
          radix: 10,
          start: '1" data-injected="start',
          step: '2" data-injected="step',
          repeat: '3" data-injected="repeat',
          digits: '4" data-injected="digits',
        },
        {
          kind: 'alphabetic',
          alpha_start: 'A" data-injected="alpha',
          step: '5" data-injected="astep',
          repeat: '6" data-injected="arepeat',
        },
      ],
    };
    const panel = mountSequencePanel({ state, getAllFields: () => [], onUpdate: () => {} });
    panel.sync();
    const html = elements.get('ed-seq-segments').innerHTML;
    assert.ok(html.length > 0, 'segments HTML should render');
    assert.doesNotMatch(html, /\sdata-injected="/, 'quoted values must never break out into new HTML attributes');
    assert.match(html, /value="1&quot; data-injected=&quot;start"/);
    assert.match(html, /value="2&quot; data-injected=&quot;step"/);
    assert.match(html, /value="3&quot; data-injected=&quot;repeat"/);
    assert.match(html, /value="4&quot; data-injected=&quot;digits"/);
    assert.match(html, /value="5&quot; data-injected=&quot;astep"/);
    assert.match(html, /value="6&quot; data-injected=&quot;arepeat"/);
  });
});

function createMiniDom() {
  const unesc = (s) => String(s)
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'")
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&amp;', '&');
  class Node {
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
      this.min = '';
      this.max = '';
      this.step = '';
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
    get options() { return this.querySelectorAll('option'); }
    setAttribute(name, value) {
      const str = unesc(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'type') this.type = str;
      if (name === 'name') this.name = str;
      if (name === 'value') this.value = str;
      if (name === 'min') this.min = str;
      if (name === 'max') this.max = str;
      if (name === 'step') this.step = str;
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
    after(...nodes) {
      if (!this.parentElement) return;
      const idx = this.parentElement.children.indexOf(this);
      for (const n of nodes) {
        if (typeof n === 'string') continue;
        if (n.parentElement) n.remove();
        n.parentElement = this.parentElement;
        this.parentElement.children.splice(idx + 1, 0, n);
      }
    }
    contains(node) { let cur = node; while (cur) { if (cur === this) return true; cur = cur.parentElement; } return false; }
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
    close() { this.open = false; this.dispatchEvent({ type: 'close', bubbles: false }); }
    focus() { doc.activeElement = this; }
    addEventListener(type, fn, opts) {
      this._listeners.push({ type, fn, capture: typeof opts === 'boolean' ? opts : Boolean(opts?.capture) });
    }
    removeEventListener(type, fn) {
      this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn));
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
      path.push(doc);
      for (let i = 0; i < path.length; i++) {
        if (ev.propagationStopped) break;
        if (i > 0 && !ev.bubbles) break;
        const n = path[i];
        ev.currentTarget = n;
        const propHandler = n[`on${ev.type}`];
        if (typeof propHandler === 'function') propHandler(ev);
        for (const entry of [...(n._listeners || [])]) {
          if (entry.type === ev.type && !entry.capture) entry.fn(ev);
        }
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
    set textContent(v) { this._text = String(v ?? ''); }
    get textContent() { return this._text; }
    set innerHTML(html) {
      this._html = String(html);
      this.replaceChildren(...parseHtml(this._html, (t) => new Node(t)));
      if (this.tagName === 'SELECT') {
        const opts = this.options;
        const selected = opts.find((o) => o.attrs.has('selected')) || opts[0];
        if (selected && this.value === '') this.value = selected.value;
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
      if (text && stack.length > 1) stack.at(-1)._text += text;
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
      if (tag === 'select') {
        // value synced after children parsed if needed
      }
      const parent = stack.at(-1);
      if (parent !== root) node.parentElement = parent;
      parent.children.push(node);
      if (!selfClose) stack.push(node);
    }
    const syncSelects = (nodes) => {
      for (const n of nodes) {
        if (n.tagName === 'SELECT') {
          const opts = n.options;
          const sel = opts.find((o) => o.attrs.has('selected')) || opts[0];
          if (sel) n.value = sel.value;
        }
        syncSelects(n.children);
      }
    };
    syncSelects(root.children);
    return root.children;
  }
  const doc = {
    body: null,
    activeElement: null,
    _listeners: [],
    createElement: (tag) => new Node(tag),
    addEventListener(type, fn) { this._listeners.push({ type, fn }); },
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); },
    getElementById(id) { return doc.body.querySelector(`#${id}`); },
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
    querySelector: (sel) => doc.body.querySelector(sel),
  };
  doc.body = new Node('BODY');
  return doc;
}

function makeABCDView() {
  const rows = ['A', 'B', 'C', 'D'].map((name, idx) => ({
    row: { name },
    sourceIndex: idx,
    marked: false,
    hidden: false,
  }));
  return {
    allRows: rows,
    visibleRows: rows,
    allFields: ['name'],
    columns: ['name'],
    jointFields: [],
    hiddenCount: 0,
    markedCount: 0,
    markedVisibleCount: 0,
  };
}

function expandedLabels(mapped, dataView, sequence = null) {
  if (mapped.kind === 'exact_slice') {
    return mapped.plan.sourceSlots.map((slot) => slot.row.name);
  }
  const plan = rangeMod.buildPrintPlan({
    hasDataset: true,
    dataView,
    sequence,
    options: {
      range_mode: 'range',
      row_start: mapped.rowStart,
      row_end: mapped.rowEnd,
      range_every: mapped.rangeEvery,
      include_hidden: mapped.includeHidden,
      copies: mapped.copies,
      copies_column: '',
      serial_count: 1,
    },
  });
  const order = rangeMod.expandOutputOrder(plan.totalSourcePages, plan.uniformCopies, {
    reverse_order: mapped.reverseOrder,
    collate: mapped.collate,
  });
  return order.map((idx) => plan.sourceSlots[idx].row.name);
}

test('F2: 物理张号按原任务展开顺序准确映射到数据行与剩余张数', () => {
  assert.equal(typeof rangeMod.expandOutputOrder, 'function', 'expandOutputOrder should be exported');
  assert.equal(typeof rangeMod.planResumeFromPhysicalRange, 'function', 'planResumeFromPhysicalRange should be exported');
  assert.equal(typeof recoveryMod.buildEditorResumeRequest, 'function', 'buildEditorResumeRequest should be exported');

  const dataView = makeABCDView();
  const baseDraft = {
    range_mode: 'all',
    row_start: 1,
    row_end: 4,
    range_every: 1,
    include_hidden: false,
    copies_column: '',
    serial_count: 1,
    copies: 2,
    tiled: false,
  };

  // A, B, C, D × 2 copies (normal, uncollated): physical order is [A, A, B, B, C, C, D, D].
  // Physical 3-4 MUST be [B, B] (row 2, copies 2), NEVER [C, C, D, D].
  const p34 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 4, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: false },
    },
  });
  assert.equal(p34.ok, true);
  assert.equal(p34.kind, 'range');
  assert.equal(p34.rowStart, 2);
  assert.equal(p34.rowEnd, 2);
  assert.equal(p34.copies, 2);
  assert.deepEqual(expandedLabels(p34, dataView), ['B', 'B']);

  // Physical 4-8 (non-uniform split mid-row B): MUST be exact [B, C, C, D, D].
  const p48 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 4, endPage: 8, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: false },
    },
  });
  assert.equal(p48.ok, true);
  assert.equal(p48.kind, 'exact_slice');
  assert.equal(p48.totalOutputPages, 5);
  assert.deepEqual(expandedLabels(p48, dataView), ['B', 'C', 'C', 'D', 'D']);

  // Reverse order, uncollated: [D, D, C, C, B, B, A, A]. Physical 3-4 -> [C, C]; 3-8 -> [C, C, B, B, A, A].
  const rev34 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 4, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: true, collate: false },
    },
  });
  assert.equal(rev34.ok, true);
  assert.deepEqual(expandedLabels(rev34, dataView), ['C', 'C']);

  const rev38 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 8, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: true, collate: false },
    },
  });
  assert.equal(rev38.ok, true);
  assert.equal(rev38.kind, 'range');
  assert.equal(rev38.reverseOrder, true);
  assert.deepEqual(expandedLabels(rev38, dataView), ['C', 'C', 'B', 'B', 'A', 'A']);

  // Collated (整套重复), forward: [A, B, C, D, A, B, C, D].
  // Physical 3-4 -> [C, D]; physical 3-8 -> [C, D, A, B, C, D].
  const col34 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 4, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: true },
    },
  });
  assert.equal(col34.ok, true);
  assert.equal(col34.kind, 'range');
  assert.equal(col34.copies, 1);
  assert.deepEqual(expandedLabels(col34, dataView), ['C', 'D']);

  const col38 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 8, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: true },
    },
  });
  assert.equal(col38.ok, true);
  assert.equal(col38.kind, 'exact_slice');
  assert.deepEqual(expandedLabels(col38, dataView), ['C', 'D', 'A', 'B', 'C', 'D']);

  // Collated + reverse: [D, C, B, A, D, C, B, A]. Physical 3-4 -> [B, A].
  const revCol34 = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    draftOptions: baseDraft,
    resume: {
      startPage: 3, endPage: 4, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: true, collate: true },
    },
  });
  assert.equal(revCol34.ok, true);
  assert.deepEqual(expandedLabels(revCol34, dataView), ['B', 'A']);

  // Per-record copies_column: A×1, B×3, C×2 -> physical [A, B, B, B, C, C].
  // Physical 3-5 -> [B, B, C] (exact_slice).
  const copiesRows = [
    { row: { name: 'A', qty: '1' }, sourceIndex: 0, marked: false, hidden: false },
    { row: { name: 'B', qty: '3' }, sourceIndex: 1, marked: false, hidden: false },
    { row: { name: 'C', qty: '2' }, sourceIndex: 2, marked: false, hidden: false },
  ];
  const copiesView = {
    allRows: copiesRows,
    visibleRows: copiesRows,
    allFields: ['name', 'qty'],
    columns: ['name', 'qty'],
    jointFields: [],
    hiddenCount: 0,
    markedCount: 0,
    markedVisibleCount: 0,
  };
  const colCopies = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView: copiesView,
    draftOptions: { ...baseDraft, copies: 1, copies_column: 'qty' },
    resume: {
      startPage: 3, endPage: 5, totalPages: 6,
      jobCopies: 1, jobSourcePages: 6, jobOutputPages: 6,
      jobSettings: { reverse_order: false, collate: false },
    },
  });
  assert.equal(colCopies.ok, true);
  assert.equal(colCopies.kind, 'exact_slice');
  assert.deepEqual(expandedLabels(colCopies, copiesView), ['B', 'B', 'C']);

  // Enabled sequence (reset_after_print: true): preserves original serialIndex for remaining labels.
  const seq = { ...sequenceDefaults(), enabled: true, reset_after_print: true, start: 10, step: 1 };
  const seqRes = rangeMod.planResumeFromPhysicalRange({
    fromDraft: true,
    hasDataset: true,
    dataView,
    sequence: seq,
    draftOptions: { ...baseDraft, copies: 2, serial_count: 1 },
    resume: {
      startPage: 3, endPage: 4, totalPages: 8,
      jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
      jobSettings: { reverse_order: false, collate: false },
    },
  });
  assert.equal(seqRes.ok, true);
  assert.equal(seqRes.kind, 'exact_slice');
  assert.deepEqual(seqRes.plan.sourceSlots.map((s) => [s.row.name, s.serialIndex]), [['B', 1], ['B', 1]]);

  // Recovery request builder passes exact backend fields.
  const req = recoveryMod.buildEditorResumeRequest({
    source_ref: { draft_id: 'draft-1', template_id: 'tpl-1' },
    page_start_global: 1,
    page_end_global: 8,
    total_pages: 8,
    batch: null,
    job: {
      copies: 2,
      native: {
        source_pages: 4,
        output_pages: 8,
        settings: { reverse_order: true, collate: false },
        batch: null,
        recovery: null,
      },
    },
  }, 3);
  assert.deepEqual(req, {
    draftId: 'draft-1',
    templateId: 'tpl-1',
    startPage: 3,
    endPage: 8,
    totalPages: 8,
    isBatchSegment: false,
    isContinuation: false,
    jobCopies: 2,
    jobSourcePages: 4,
    jobOutputPages: 8,
    jobSettings: { reverse_order: true, collate: false },
  });
});

test('F2: 缺少信息或数据变化时保守退回，要求重新选择范围且不伪装定位成功', () => {
  assert.equal(typeof rangeMod.planResumeFromPhysicalRange, 'function', 'planResumeFromPhysicalRange should be exported');
  const dataView = makeABCDView();
  const baseDraft = { range_mode: 'all', row_start: 1, row_end: 4, range_every: 1, include_hidden: false, copies_column: '', serial_count: 1, copies: 2, tiled: false };
  const validResume = {
    startPage: 3, endPage: 4, totalPages: 8,
    jobCopies: 2, jobSourcePages: 4, jobOutputPages: 8,
    jobSettings: { reverse_order: false, collate: false },
  };

  const cases = [
    ['无数据集', { fromDraft: true, hasDataset: false, dataView: null, draftOptions: baseDraft, resume: validResume }],
    ['仅模板无草稿', { fromDraft: false, hasDataset: true, dataView, draftOptions: baseDraft, resume: validResume }],
    ['拆分批次分段', { fromDraft: true, hasDataset: true, dataView, draftOptions: baseDraft, resume: { ...validResume, isBatchSegment: true } }],
    ['续打任务再续打', { fromDraft: true, hasDataset: true, dataView, draftOptions: baseDraft, resume: { ...validResume, isContinuation: true } }],
    ['缺少原打印顺序', { fromDraft: true, hasDataset: true, dataView, draftOptions: baseDraft, resume: { startPage: 3, endPage: 4 } }],
    ['数据集行数变化', { fromDraft: true, hasDataset: true, dataView: { ...dataView, allRows: dataView.allRows.slice(0, 3), visibleRows: dataView.visibleRows.slice(0, 3) }, draftOptions: baseDraft, resume: validResume }],
    ['草稿份数变化', { fromDraft: true, hasDataset: true, dataView, draftOptions: { ...baseDraft, copies: 3 }, resume: validResume }],
    ['分片拼接任务', { fromDraft: true, hasDataset: true, dataView, draftOptions: { ...baseDraft, tiled: true }, resume: validResume }],
    ['流水号已推进', { fromDraft: true, hasDataset: true, dataView, sequence: { ...sequenceDefaults(), enabled: true, reset_after_print: false, continue_offset: 4 }, draftOptions: baseDraft, resume: validResume }],
  ];
  for (const [label, input] of cases) {
    const res = rangeMod.planResumeFromPhysicalRange(input);
    assert.equal(res.ok, false, `${label} must refuse auto-mapping`);
    assert.match(res.message, /重新选择|手动/, `${label} message should instruct user to re-select`);
  }
});
