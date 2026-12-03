import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { mountJobs } from '../web/app-jobs.js';
import { mountDesignMatch } from '../web/design-match.js';
import {
  buildEditorHash,
  colorModeForCapability,
  editorRouteForNewLabel,
  editorRouteForPrinter,
  editorRouteForRecovery,
  printerColorCapability,
} from '../web/editor-routing.js';
const {
  designContentHints,
  designMatchRequirements,
  designSchemaVersion,
  extractDesignSpec,
  unifiedEditorHashForMatchedDesign,
} = mountDesignMatch;
import {
  buildEditorResumeRequest,
  canOpenJobInEditor,
  openRecoveryDialog,
} from '../web/job-recovery.js';
import { quickPrinterOptionLabel } from '../web/quick-print.js';

const PT_MONO = {
  id: 'pt-1',
  name: 'PT-P950NW',
  adapter: 'brother_raster',
  model: 'PT-P950NW',
  enabled: true,
  status: 'ready',
  media_width_mm: 24,
  color_capability: 'monochrome_1bit',
};

const QL_BICOLOR = {
  id: 'ql-1',
  name: 'QL-820NWB',
  adapter: 'brother_ql',
  model: 'QL-820NWB',
  enabled: true,
  status: 'ready',
  media_width_mm: 62,
  color_capability: 'bicolor_black_red',
  roll_media_kind: 'dk_2251_bicolor',
};

const QL_UNCONFIRMED = {
  id: 'ql-ask',
  name: 'QL-820NWB 待确认',
  adapter: 'brother_ql',
  model: 'QL-820NWB',
  enabled: true,
  status: 'ready',
  media_width_mm: 62,
  color_capability: 'monochrome_1bit',
  roll_media_kind: 'unknown',
};

const VC_FULL = {
  id: 'vc-1',
  name: 'VC-500W',
  adapter: 'brother_vc500w',
  model: 'VC-500W',
  enabled: true,
  status: 'ready',
  media_width_mm: 50,
  color_capability: 'full_color_rgb24',
};

const RAW_PRINTER = {
  id: 'raw-1',
  name: 'RAW 设备',
  adapter: 'raw_tcp',
  model: 'RAW',
  enabled: true,
  status: 'ready',
};

test('unified editor route builders emit clean #editor routes without redundant unified=1', () => {
  assert.equal(colorModeForCapability(printerColorCapability(PT_MONO)), 'monochrome');
  assert.equal(colorModeForCapability(printerColorCapability(QL_BICOLOR)), 'bicolor_black_red');
  assert.equal(colorModeForCapability(printerColorCapability(QL_UNCONFIRMED)), 'monochrome');
  assert.equal(colorModeForCapability(printerColorCapability(VC_FULL)), 'full_color');

  assert.equal(editorRouteForPrinter(PT_MONO).hash, '#editor?printer=pt-1&mode=monochrome');
  assert.equal(editorRouteForPrinter(QL_BICOLOR).hash, '#editor?printer=ql-1&mode=bicolor_black_red');
  assert.equal(editorRouteForPrinter(QL_UNCONFIRMED).hash, '#editor?printer=ql-ask&mode=monochrome');
  assert.equal(editorRouteForPrinter(VC_FULL).hash, '#editor?printer=vc-1&mode=full_color');
  assert.equal(editorRouteForPrinter(RAW_PRINTER).hash, '#editor');
  assert.equal(editorRouteForPrinter(null, { startNew: true }).hash, '#editor?new=1');

  assert.equal(editorRouteForNewLabel([]).hash, '#editor?new=1');
  assert.equal(editorRouteForNewLabel([PT_MONO]).hash, '#editor?printer=pt-1&mode=monochrome&new=1');
  assert.equal(
    editorRouteForNewLabel([PT_MONO, VC_FULL], { preferredPrinterId: 'vc-1' }).hash,
    '#editor?printer=vc-1&mode=full_color&new=1',
  );
  assert.equal(
    editorRouteForNewLabel([{ ...PT_MONO, status: 'offline' }, QL_BICOLOR]).hash,
    '#editor?printer=ql-1&mode=bicolor_black_red&new=1',
  );
});

test('job edit and recovery routes preserve document color mode and carry resume_page across all three sources', () => {
  assert.equal(
    buildEditorHash('unified', {
      printerId: 'vc-1',
      recoveryJobId: 'job-9',
      recoveryStartPage: 3,
    }),
    '#editor?printer=vc-1&recovery=job-9&resume_page=3',
  );

  const monoJob = {
    id: 'job-mono',
    printer_id: 'pt-1',
    status: 'completed',
    native: { source_ref: { source_kind: 'editor', editor_kind: 'mono', draft_id: 'd-mono-1' } },
  };
  const colorJob = {
    id: 'job-color',
    printer_id: 'vc-1',
    status: 'failed',
    native: { source_ref: { source_kind: 'color_editor', editor_kind: 'color', template_id: 't-color-1' } },
  };
  const unifiedJob = {
    id: 'job-unified',
    printer_id: 'ql-1',
    status: 'failed',
    native: { source_ref: { source_kind: 'unified_editor', editor_kind: 'unified', draft_id: 'd-uni-1' } },
  };
  const quickJob = {
    id: 'job-quick',
    printer_id: 'pt-1',
    status: 'completed',
    native: { source_ref: { source_kind: 'quick_text' } },
  };

  assert.equal(canOpenJobInEditor(monoJob), true);
  assert.equal(canOpenJobInEditor(colorJob), true);
  assert.equal(canOpenJobInEditor(unifiedJob), true);
  assert.equal(canOpenJobInEditor(quickJob), false);
  assert.equal(canOpenJobInEditor({ id: 'ipp-1', native: null }), false);

  // "回到编辑" routes preserve printer and draft/template without forcing mode= or unified=1.
  assert.equal(
    editorRouteForRecovery(monoJob, PT_MONO, { recovery: false }).hash,
    '#editor?printer=pt-1&draft=d-mono-1',
  );
  assert.equal(
    editorRouteForRecovery(colorJob, VC_FULL, { recovery: false }).hash,
    '#editor?printer=vc-1&template=t-color-1',
  );
  assert.equal(
    editorRouteForRecovery(unifiedJob, QL_BICOLOR, { recovery: false }).hash,
    '#editor?printer=ql-1&draft=d-uni-1',
  );

  // "续打" routes emit recovery=<jobId> without forcing mode= or unified=1.
  assert.equal(
    editorRouteForRecovery(monoJob, PT_MONO).hash,
    '#editor?printer=pt-1&recovery=job-mono',
  );
  assert.equal(
    editorRouteForRecovery(colorJob, VC_FULL).hash,
    '#editor?printer=vc-1&recovery=job-color',
  );
  assert.equal(
    editorRouteForRecovery(unifiedJob, QL_BICOLOR).hash,
    '#editor?printer=ql-1&recovery=job-unified',
  );

  // buildEditorResumeRequest carries jobId, editorKind, and 1-based job-local resumeStartPage.
  const req = buildEditorResumeRequest({
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 4,
    total_pages: 4,
    source_ref: { source_kind: 'unified_editor', editor_kind: 'unified', draft_id: 'd-uni-1' },
    job: { id: 'job-unified', printer_id: 'ql-1', copies: 2, native: { source_pages: 2, output_pages: 4 } },
  }, 3);
  assert.equal(req.jobId, 'job-unified');
  assert.equal(req.editorKind, 'unified');
  assert.equal(req.startPage, 3);
  assert.equal(
    editorRouteForRecovery(req, QL_BICOLOR).hash,
    '#editor?printer=ql-1&recovery=job-unified&resume_page=3',
  );
});

test('quick print labels and all migrated modules contain zero dual-editor wording', () => {
  assert.equal(quickPrinterOptionLabel(VC_FULL, 'VC-500W · 50 mm'), 'VC-500W · 50 mm · 彩色');
  assert.equal(quickPrinterOptionLabel(VC_FULL, 'VC-500W · 50 mm 彩色'), 'VC-500W · 50 mm 彩色');
  assert.equal(quickPrinterOptionLabel(QL_BICOLOR, 'QL-820NWB · 62 mm'), 'QL-820NWB · 62 mm · 黑红');
  assert.equal(quickPrinterOptionLabel(PT_MONO, 'PT-P950NW · 24 mm'), 'PT-P950NW · 24 mm');

  for (const rel of [
    'web/job-recovery.js',
    'web/app-jobs.js',
    'web/app-printers.js',
    'web/quick-print.js',
    'web/design-match.js',
  ]) {
    const src = fs.readFileSync(new URL(`../${rel}`, import.meta.url), 'utf8');
    assert.doesNotMatch(src, /彩色编辑|单色编辑/, `${rel} must not contain legacy dual-editor wording`);
  }
});

function createMiniDom() {
  const unesc = (s) => String(s)
    .replaceAll('&quot;', '"')
    .replaceAll('&#39;', "'")
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&amp;', '&');
  const VOID = new Set(['input', 'br', 'hr', 'img', 'meta', 'link']);

  class Node {
    constructor(tag = 'DIV') {
      this.tagName = tag.toUpperCase();
      this.id = '';
      this.className = '';
      this.attrs = new Map();
      this.children = [];
      this.parentElement = null;
      this.disabled = false;
      this.checked = false;
      this.open = false;
      this.value = '';
      this._text = '';
      this._html = '';
      this._listeners = [];
      const self = this;
      this.dataset = new Proxy({}, {
        get(_, prop) {
          return typeof prop === 'string'
            ? self.attrs.get(`data-${prop.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`)
            : undefined;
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
        add(name) { this.toggle(name, true); },
        remove(name) { this.toggle(name, false); },
        contains(name) { return self.className.split(/\s+/).includes(name); },
      };
    }
    setAttribute(name, value) {
      const str = unesc(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      if (name === 'class') this.className = str;
      if (name === 'value') this.value = str;
      if (name === 'disabled') this.disabled = true;
      if (name === 'checked') this.checked = true;
      if (name === 'open') this.open = true;
    }
    getAttribute(name) {
      if (name === 'id' && this.id) return this.id;
      if (name === 'class' && this.className) return this.className;
      return this.attrs.has(name) ? this.attrs.get(name) : null;
    }
    removeAttribute(name) {
      this.attrs.delete(name);
      if (name === 'disabled') this.disabled = false;
      if (name === 'open') this.open = false;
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
    close() { this.open = false; this.dispatchEvent({ type: 'close', bubbles: false }); }
    click() { if (!this.disabled) this.dispatchEvent({ type: 'click', bubbles: true }); }
    addEventListener(type, fn) { this._listeners.push({ type, fn }); }
    dispatchEvent(event) {
      const ev = {
        bubbles: true,
        immediateStopped: false,
        stopImmediatePropagation() { this.immediateStopped = true; },
        ...event,
        target: event.target || this,
      };
      const path = [];
      let cur = this;
      while (cur) { path.push(cur); cur = cur.parentElement; }
      path.push(doc);
      for (let i = 0; i < path.length; i++) {
        if (i > 0 && !ev.bubbles) break;
        const n = path[i];
        ev.currentTarget = n;
        if (typeof n[`on${ev.type}`] === 'function') n[`on${ev.type}`](ev);
        for (const entry of [...(n._listeners || [])]) {
          if (ev.immediateStopped) break;
          if (entry.type === ev.type) entry.fn(ev);
        }
        if (ev.immediateStopped) break;
      }
      return true;
    }
    matches(selector) {
      return selector.split(',').some((part) => {
        const tokens = part.trim().match(/#[A-Za-z0-9_-]+|\.[A-Za-z0-9_-]+|\[[^\]]+\]|[a-zA-Z0-9_-]+/g) || [];
        return tokens.length > 0 && tokens.every((tok) => {
          if (tok.startsWith('#')) return this.id === tok.slice(1);
          if (tok.startsWith('.')) return this.classList.contains(tok.slice(1));
          if (tok.startsWith('[')) {
            const inner = tok.slice(1, -1), eq = inner.indexOf('=');
            if (eq < 0) return this.getAttribute(inner) !== null;
            return this.getAttribute(inner.slice(0, eq)) === inner.slice(eq + 1).replace(/^["']|["']$/g, '');
          }
          return this.tagName === tok.toUpperCase();
        });
      });
    }
    closest(selector) { let cur = this; while (cur) { if (cur.matches(selector)) return cur; cur = cur.parentElement; } return null; }
    querySelectorAll(selector) {
      const out = [];
      const walk = (n) => { for (const c of n.children) { if (c.matches(selector)) out.push(c); walk(c); } };
      walk(this);
      return out;
    }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    set textContent(v) { this._text = String(v ?? ''); }
    get textContent() { return this.children.length ? `${this._text}${this.children.map((c) => c.textContent).join('')}` : this._text; }
    set innerHTML(html) {
      this._html = String(html);
      this._text = '';
      const clean = this._html.replace(/<svg\b([^>]*)>[\s\S]*?<\/svg>/gi, '<svg$1></svg>');
      const root = { children: [] }, stack = [root];
      const re = /<\/([a-zA-Z0-9-]+)>|<([a-zA-Z0-9-]+)([^>]*?)(\/?)>/g;
      let last = 0;
      for (let m = re.exec(clean); m; m = re.exec(clean)) {
        const text = clean.slice(last, m.index);
        if (text && stack.length > 1) stack.at(-1)._text += unesc(text);
        last = re.lastIndex;
        if (m[1]) {
          for (let i = stack.length - 1; i >= 1; i--) { if (stack[i].tagName === m[1].toUpperCase()) { stack.length = i; break; } }
          continue;
        }
        const tag = m[2].toLowerCase(), attrs = m[3] || '', selfClose = m[4] === '/' || VOID.has(tag);
        const node = new Node(tag);
        for (const am of attrs.matchAll(/([a-zA-Z0-9:_-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)) {
          node.setAttribute(am[1], am[2] ?? am[3] ?? am[4] ?? '');
        }
        const parent = stack.at(-1);
        if (parent !== root) node.parentElement = parent;
        parent.children.push(node);
        if (!selfClose) stack.push(node);
      }
      this.replaceChildren(...root.children);
    }
    get innerHTML() { return this._html; }
  }

  const doc = {
    body: new Node('BODY'),
    _listeners: [],
    createElement: (tag) => new Node(tag),
    addEventListener(type, fn) { this._listeners.push({ type, fn }); },
    getElementById(id) { return doc.body.querySelector(`#${id}`); },
    querySelector: (sel) => doc.body.querySelector(sel),
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
  };
  return doc;
}

test('jobs page & recovery dialog route completed/failed mono, color, and unified jobs cleanly via editor-routing.js', async () => {
  const prevDoc = globalThis.document;
  const prevLoc = globalThis.location;
  const doc = createMiniDom();
  const loc = { hash: '#jobs' };
  globalThis.document = doc;
  globalThis.location = loc;
  try {
    for (const id of ['job-pivot', 'job-actions', 'job-total', 'job-list', 'job-pager', 'audit-list', 'audit-pager']) {
      const el = doc.createElement('div');
      el.id = id;
      doc.body.append(el);
    }
    const printers = [PT_MONO, QL_BICOLOR, VC_FULL];
    const items = [
      {
        id: 'j-mono-done',
        name: '旧单色完成',
        printer_id: 'pt-1',
        status: 'completed',
        copies: 1,
        created_at: 1700000001,
        native: {
          source_pages: 1,
          output_pages: 1,
          settings: { mode: 'standard', cut_mode: 'each_label' },
          source_ref: { source_kind: 'editor', editor_kind: 'mono', draft_id: 'd-mono' },
        },
      },
      {
        id: 'j-color-fail',
        name: '旧彩色失败',
        printer_id: 'vc-1',
        status: 'failed',
        copies: 2,
        created_at: 1700000002,
        native: {
          source_pages: 2,
          output_pages: 2,
          settings: { mode: 'vivid', cut_mode: 'each_label' },
          source_ref: { source_kind: 'color_editor', editor_kind: 'color', draft_id: 'd-color' },
        },
      },
      {
        id: 'j-uni-fail',
        name: '统一失败',
        printer_id: 'ql-1',
        status: 'failed',
        copies: 2,
        created_at: 1700000003,
        native: {
          source_pages: 2,
          output_pages: 2,
          settings: { mode: 'standard', cut_mode: 'each_label' },
          source_ref: { source_kind: 'unified_editor', editor_kind: 'unified', template_id: 't-uni' },
        },
      },
    ];
    const api = async (url) => {
      if (url.startsWith('/api/jobs?')) return { total: items.length, items, batches: {}, waiting_batches: [] };
      if (url === '/api/jobs/j-color-fail/recovery') {
        return {
          job: items[1],
          can_recover: true,
          already_handled: false,
          is_native: true,
          total_pages: 5,
          confirmed_pages: 1,
          confirmed_known: true,
          default_resume_page: 2,
          page_start_global: 1,
          page_end_global: 5,
          strategy: 'model_and_media',
          batch: null,
          source_ref: { source_kind: 'color_editor', editor_kind: 'color', draft_id: 'd-color' },
          original_printer: { printer_id: 'vc-1', name: 'VC-500W', model: 'VC-500W', can_retry: true, reasons: [], target_fingerprint: 'fp' },
          candidates: [],
        };
      }
      return {};
    };
    const openedRoutes = [];
    const jobs = mountJobs({
      api,
      state: { printers, settings: { scheduling_strategy: 'model_and_media' } },
      toast: () => {},
      printerById: (id) => printers.find((p) => p.id === id) || null,
      refresh: async () => {},
      syncPrinters: async () => [],
      pageError: (msg) => assert.fail(`unexpected pageError: ${msg}`),
      onSettingsChanged: () => {},
      onOpenInEditor: (info) => {
        openedRoutes.push(info);
        if (info?.route?.hash) loc.hash = info.route.hash;
      },
    });

    await jobs.loadJobs();

    // 1) Completed legacy mono job -> "回到编辑" (no unified=1, no forced mode=)
    const editMono = doc.querySelector('[data-job-command="edit"][data-id="j-mono-done"]');
    assert.ok(editMono, 'completed editor job must render edit button');
    editMono.click();
    assert.equal(loc.hash, '#editor?printer=pt-1&draft=d-mono');

    // 2) Failed unified job -> row "续打" and row "回到编辑"
    const resumeUni = doc.querySelector('[data-job-command="resume-editor"][data-id="j-uni-fail"]');
    assert.ok(resumeUni, 'recoverable editor job must render direct resume button');
    resumeUni.click();
    assert.equal(loc.hash, '#editor?printer=ql-1&recovery=j-uni-fail');

    const editUni = doc.querySelector('[data-job-command="edit"][data-id="j-uni-fail"]');
    assert.ok(editUni, 'failed editor job must also render edit button');
    editUni.click();
    assert.equal(loc.hash, '#editor?printer=ql-1&template=t-uni');

    // 3) Failed legacy color job -> recovery dialog passes user-selected start page via resume_page=
    const recBtn = doc.querySelector('[data-job-command="recover"][data-id="j-color-fail"]');
    recBtn.click();
    await new Promise((r) => setTimeout(r, 10));
    const startPageInput = doc.querySelector('#rec-start-page');
    assert.ok(startPageInput, 'recovery dialog must render #rec-start-page');
    startPageInput.value = '4';
    const dialogEditorBtn = doc.querySelector('[data-rec-open-editor]');
    assert.ok(dialogEditorBtn, 'recovery dialog must show editor resume button even with no rerender candidates');
    assert.equal(dialogEditorBtn.textContent.trim(), '在编辑页续打');
    dialogEditorBtn.click();
    assert.equal(loc.hash, '#editor?printer=vc-1&recovery=j-color-fail&resume_page=4');
    assert.equal(openedRoutes.at(-1)?.startPage, 4);

    // 4) app-jobs.js does NOT intercept [data-action="new-label"]; app.js handles it via editorRouteForNewLabel
    let appShellHandlerFired = false;
    doc.addEventListener('click', (ev) => {
      if (ev.target.closest('[data-action="new-label"]')) {
        appShellHandlerFired = true;
        loc.hash = editorRouteForNewLabel(printers).hash;
      }
    });
    const newLabelBtn = doc.querySelector('[data-action="new-label"]');
    newLabelBtn.click();
    assert.equal(appShellHandlerFired, true, 'app-jobs.js must let [data-action="new-label"] bubble to app.js');
    assert.equal(loc.hash, '#editor?printer=pt-1&mode=monochrome&new=1');
  } finally {
    globalThis.document = prevDoc;
    globalThis.location = prevLoc;
  }
});

test('openRecoveryDialog default fallback navigates directly when onOpenInEditor is omitted', async () => {
  const prevDoc = globalThis.document;
  const prevLoc = globalThis.location;
  const doc = createMiniDom();
  const loc = { hash: '#jobs' };
  globalThis.document = doc;
  globalThis.location = loc;
  try {
    await openRecoveryDialog({
      api: async () => ({
        job: { id: 'j-solo', name: '单机任务', status: 'failed', copies: 1, printer_id: 'pt-1', native: { source_pages: 1, output_pages: 1 } },
        can_recover: true,
        already_handled: false,
        is_native: true,
        total_pages: 1,
        confirmed_pages: 0,
        confirmed_known: true,
        default_resume_page: 1,
        page_start_global: 1,
        page_end_global: 1,
        strategy: 'model_and_media',
        batch: null,
        source_ref: { source_kind: 'editor', editor_kind: 'mono', draft_id: 'd-solo' },
        original_printer: { printer_id: 'pt-1', name: 'PT', model: 'PT-P950NW', can_retry: false, reasons: ['离线'], target_fingerprint: 'fp' },
        candidates: [],
      }),
      job: { id: 'j-solo', printer_id: 'pt-1' },
      toast: () => {},
    });
    const btn = doc.querySelector('[data-rec-open-editor]');
    assert.ok(btn);
    btn.click();
    assert.equal(loc.hash, '#editor?printer=pt-1&recovery=j-solo&resume_page=1');
  } finally {
    globalThis.document = prevDoc;
    globalThis.location = prevLoc;
  }
});

test('design-match supports v1, v2, and v3 templates/documents and emits strict Requirements payloads', async () => {
  const allowedKeys = new Set([
    'length_mm',
    'height_mm',
    'feed_margin_mm',
    'tape_width_mm',
    'family',
    'mode',
    'cut_mode',
    'cut_every_n',
    'require_half_cut',
    'content',
  ]);
  const fixtureRoot = fileURLToPath(new URL('./fixtures/unified-editor/', import.meta.url));

  const v1Portrait = JSON.parse(fs.readFileSync(path.join(fixtureRoot, 'v1/14-mirror-portrait-auto.json'), 'utf8'));
  const v1Spec = extractDesignSpec({ id: 'tpl-v1', document: v1Portrait });
  assert.equal(v1Spec.schemaVersion, 1);
  assert.equal(v1Spec.colorMode, 'monochrome');
  assert.equal(v1Spec.lengthMm, 64);
  assert.equal(v1Spec.heightMm, 24);
  assert.equal(v1Spec.feedMarginMm, 2);

  const v2Vertical = JSON.parse(fs.readFileSync(path.join(fixtureRoot, 'v2/03-fullcolor-image-bg-vertical.json'), 'utf8'));
  const v2Spec = extractDesignSpec(v2Vertical);
  assert.equal(v2Spec.schemaVersion, 2);
  assert.equal(v2Spec.colorMode, 'full_color');
  assert.equal(v2Spec.lengthMm, 60);
  assert.equal(v2Spec.heightMm, 19);
  assert.equal(v2Spec.tapeWidthMm, 19);
  assert.equal(v2Spec.feedMarginMm, 2);
  assert.equal(v2Spec.content.bitmap_images, 1, 'v2 image background counts as bitmap image');

  const v2Bicolor = JSON.parse(fs.readFileSync(path.join(fixtureRoot, 'v2/09-bicolor-ql62-full-featured.json'), 'utf8'));
  const v2BiSpec = extractDesignSpec({ id: 'd-v2', snapshot: { document: v2Bicolor } });
  assert.equal(v2BiSpec.schemaVersion, 2);
  assert.equal(v2BiSpec.colorMode, 'bicolor_black_red');
  assert.equal(v2BiSpec.lengthMm, 100);
  assert.equal(v2BiSpec.heightMm, 62);
  assert.equal(v2BiSpec.tapeWidthMm, 62);
  assert.equal(v2BiSpec.content.bitmap_images, 2);

  const v3MonoPortrait = JSON.parse(fs.readFileSync(path.join(fixtureRoot, 'v3/golden-v1/14-mirror-portrait-auto.json'), 'utf8'));
  const v3Spec = extractDesignSpec(v3MonoPortrait);
  assert.equal(v3Spec.schemaVersion, 3);
  assert.equal(v3Spec.colorMode, 'monochrome');
  assert.equal(v3Spec.lengthMm, 64);
  assert.equal(v3Spec.heightMm, 24);
  assert.equal(v3Spec.tapeWidthMm, null);
  assert.equal(v3Spec.feedMarginMm, 2);

  const v3ColorVertical = JSON.parse(fs.readFileSync(path.join(fixtureRoot, 'v3/golden-v2/03-fullcolor-image-bg-vertical.json'), 'utf8'));
  const v3ColorSpec = extractDesignSpec(v3ColorVertical);
  assert.equal(v3ColorSpec.schemaVersion, 3);
  assert.equal(v3ColorSpec.colorMode, 'full_color');
  assert.equal(v3ColorSpec.lengthMm, 60);
  assert.equal(v3ColorSpec.heightMm, 19);
  assert.equal(v3ColorSpec.tapeWidthMm, 19);
  assert.equal(v3ColorSpec.feedMarginMm, 2);
  assert.equal(v3ColorSpec.content.bitmap_images, 1);

  // Content hints ignore invisible v3 objects and count solid shapes and 1D barcodes.
  const v3Synthetic = {
    schema_version: 3,
    color_mode: 'monochrome',
    canvas: { width_mm: 50, height_mm: 18, orientation: 'landscape', margins_mm: { top: 1, right: 2, bottom: 1, left: 3 } },
    media_width_mm: 24,
    objects: [
      { type: 'shape', visible: true, fill_pattern: 'solid', fill_color: '#000000' },
      { type: 'shape', visible: false, fill_pattern: 'solid', fill_color: '#000000' },
      { type: 'barcode', visible: true, symbology: 'CODE_128' },
      { type: 'image', visible: true },
    ],
  };
  assert.equal(designSchemaVersion(v3Synthetic), 3);
  assert.deepEqual(designContentHints(v3Synthetic), { bitmap_images: 1, solid_fills: 1, limited_barcodes: 1 });
  const req = designMatchRequirements(v3Synthetic);
  assert.equal(req.length_mm, 50);
  assert.equal(req.height_mm, 18);
  assert.equal(req.feed_margin_mm, 2);
  assert.equal(req.tape_width_mm, 24);
  for (const key of Object.keys(req)) {
    assert.ok(allowedKeys.has(key), `unexpected key in match-design payload: ${key}`);
  }

  // Matched design unified route builder (delegates to editor-routing.js without unified=1).
  assert.equal(
    unifiedEditorHashForMatchedDesign({ printer_id: 'pt-1', adapter: 'brother_raster' }, { templateId: 'tpl-3' }),
    '#editor?printer=pt-1&mode=monochrome&template=tpl-3',
  );
  assert.equal(
    unifiedEditorHashForMatchedDesign(VC_FULL, { draftId: 'd-9' }),
    '#editor?printer=vc-1&mode=full_color&draft=d-9',
  );

  // mountDesignMatch works with v3 docs and navigates to unified editor when onSelect is omitted.
  const prevLoc = globalThis.location;
  const loc = { hash: '#overview' };
  globalThis.location = loc;
  try {
    const doc = createMiniDom();
    const container = doc.createElement('section');
    doc.body.append(container);
    let postedBody = null;
    const matcher = mountDesignMatch({
      container,
      api: async (_url, _method, body) => {
        postedBody = body;
        return {
          selected_printer_id: 'pt-1',
          candidates: [{
            printer_id: 'pt-1',
            name: 'PT-P950NW',
            model: 'PT-P950NW',
            eligible: true,
            queue_pages: 0,
            settings: { cut_mode: 'each_label' },
            profile: { label: '标准', feed_dpi: 360, head_dpi: 360, adapter: 'brother_raster' },
          }],
        };
      },
      getDocument: () => v3MonoPortrait,
      getTemplateId: () => 'tpl-v3-portrait',
      isLocked: () => false,
    });
    container.querySelector('[data-dm="family"]').value = 'ordinary';
    container.querySelector('[data-dm="width"]').value = 'design';
    container.querySelector('details').open = true;
    matcher.refreshIfOpen();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(postedBody.length_mm, 64);
    assert.equal(postedBody.height_mm, 24);
    assert.equal(postedBody.tape_width_mm, null);
    container.querySelector('button[data-match-choice="0"]').click();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(loc.hash, '#editor?printer=pt-1&mode=monochrome&template=tpl-v3-portrait');
  } finally {
    globalThis.location = prevLoc;
  }
});
