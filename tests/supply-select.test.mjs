import test from 'node:test';
import assert from 'node:assert/strict';
import { setSupplies } from '../web/supply-art.js';
import {
  AUTO_SUPPLY_VALUE,
  LOADED_SUPPLY_VALUE,
  OTHER_GROUP_LABEL,
  buildSupplyCatalog,
  defaultWidthFilter,
  effectiveSupplyProfile,
  supplyMismatchStatus,
} from '../web/supply-select.js';
import { defaultPrintSettings, mountPrintSettings } from '../web/print-settings.js';
import { closeArtSelect, initTooltips, mountArtSelect } from '../web/ui.js';

function sampleCatalogue() {
  const bModelsAll = ['PT-P950NW', 'PT-P900W', 'PT-D800W', 'PT-E800W', 'PT-E850TKW', 'PT-P750W', 'PT-E550W'];
  const bModels36 = ['PT-P950NW', 'PT-P900W', 'PT-D800W', 'PT-E800W', 'PT-E850TKW'];
  const bModelsSl24 = ['PT-P950NW', 'PT-P900W', 'PT-D800W', 'PT-E800W', 'PT-E850TKW', 'PT-E550W'];
  const eModelsAll = ['LW-Z5000', 'LW-1000P'];
  const eModelsZ5000 = ['LW-Z5000'];
  const spec = (width_code, head_dpi, feed_dpi, pts, min = 57, max = 14145, margin = 14) => ({
    width_code, head_dpi, feed_dpi, printable_height_points: pts, min_length_dots: min, max_length_dots: max, margin_dots: margin,
  });
  return {
    note: '测试用耗材库',
    manufacturers: [
      {
        adapter: 'brother_raster',
        manufacturer: 'Brother',
        source: 'Brother P-touch',
        tape_colors: [
          { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
          { code: 3, name: '透明', rgb: '#eefbfe', finish: 'clear' },
          { code: 5, name: '蓝色', rgb: '#6699ff', finish: 'plain' },
          { code: 6, name: '黄色', rgb: '#ffed00', finish: 'plain' },
          { code: 84, name: '酒红（缎带）', rgb: '#960014', finish: 'plain' },
          { code: 112, name: '白色', rgb: '#fffeff', finish: 'plain' },
          { code: 144, name: '白色', rgb: '#fefeff', finish: 'plain' },
          { code: 241, name: '蜡纸带', rgb: '#f9f9f9', finish: 'special' },
        ],
        text_colors: [
          { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
          { code: 8, name: '黑色', rgb: '#000000', finish: 'plain' },
          { code: 10, name: '金色', rgb: '#ffaa00', finish: 'metallic' },
          { code: 98, name: '蓝色', rgb: '#0055cc', finish: 'plain' },
          { code: 241, name: '蜡纸带', rgb: '#f9f9f9', finish: 'special' },
        ],
        kinds: [
          { code: 1, kind: 'tape', name: '覆膜带' },
          { code: 3, kind: 'tape', name: '非覆膜带' },
          { code: 4, kind: 'fabric', name: '布带' },
          { code: 17, kind: 'tube', name: '热缩管（2:1）' },
          { code: 19, kind: 'flag', name: 'FLe 预切旗帜' },
          { code: 20, kind: 'flexible', name: 'Flexible ID' },
          { code: 21, kind: 'ribbon', name: '缎带' },
          { code: 23, kind: 'tube', name: '热缩管（3:1）' },
        ],
        combinations: [
          { id: 'BlackOnWhite', text: 8, tape: 1, kind: 'tape', family: '标准' },
          { id: 'WhiteOnBlue', text: 1, tape: 5, kind: 'tape', family: '标准' },
          { id: 'BlackOnClear', text: 8, tape: 3, kind: 'tape', family: '透明' },
          { id: 'FlexibleBlackOnWhite', text: 8, tape: 144, kind: 'flexible', family: 'Flexible ID' },
          { id: 'FabricBlueOnWhite', text: 98, tape: 1, kind: 'fabric', family: '布带' },
          { id: 'RibbonGoldOnRed', text: 10, tape: 84, kind: 'ribbon', family: '缎带' },
          { id: 'BlackOnTubeWhite', text: 8, tape: 112, kind: 'tube', family: '热缩管' },
          { id: 'StencilBlackOnStencilWhite', text: 241, tape: 241, kind: 'stencil', family: 'Stencil' },
        ],
        media: [
          { id: 263, name: '3.5 mm', kind: 'tape', width_mm: 3.5, length_mm: null, media_type: null, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(4, 360, 360, 48), 'PT-P750W': spec(4, 180, 180, 24) } },
          { id: 257, name: '6 mm', kind: 'tape', width_mm: 6, length_mm: null, media_type: null, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(6, 360, 360, 64), 'PT-P750W': spec(6, 180, 180, 32) } },
          { id: 259, name: '12 mm', kind: 'tape', width_mm: 12, length_mm: null, media_type: null, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(12, 360, 360, 150), 'PT-P750W': spec(12, 180, 180, 70) } },
          { id: 261, name: '24 mm', kind: 'tape', width_mm: 24, length_mm: null, media_type: null, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(24, 360, 360, 278), 'PT-P750W': spec(24, 180, 180, 128) } },
          { id: 262, name: '36 mm', kind: 'tape', width_mm: 36, length_mm: null, media_type: null, models: bModels36, native_models: bModels36, native_specs: { 'PT-P950NW': spec(36, 360, 360, 454) } },
          { id: 415, name: 'HS 5.8 mm', kind: 'tube', width_mm: 5.8, length_mm: null, media_type: 17, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(6, 360, 360, 56, 60, 7087, 28), 'PT-P750W': spec(6, 180, 180, 28, 30, 3543, 14) } },
          { id: 417, name: 'HS 11.7 mm', kind: 'tube', width_mm: 11.7, length_mm: null, media_type: 17, models: bModelsAll, native_models: bModelsAll, native_specs: { 'PT-P950NW': spec(12, 360, 360, 132, 60, 7087, 28), 'PT-P750W': spec(12, 180, 180, 66, 30, 3543, 14) } },
          { id: 424, name: 'HS 31.0 mm', kind: 'tube', width_mm: 31, length_mm: null, media_type: 23, models: bModels36, native_models: bModels36, native_specs: { 'PT-P950NW': spec(31, 360, 360, 360, 60, 7087, 28) } },
          { id: 447, name: 'FL 21 mm x 45 mm', kind: 'flag', width_mm: 21, length_mm: 45, media_type: 19, models: bModels36, native_models: bModels36, native_specs: { 'PT-P950NW': spec(21, 360, 360, 254, 496, 496, 70) } },
          { id: 457, name: 'SL 24 mm', kind: 'self_laminating', width_mm: 24, length_mm: null, media_type: null, models: bModelsSl24, native_models: [], native_specs: {} },
          { id: 427, name: 'PVC Dia 2.5 mm', kind: 'pvc_tube', width_mm: 2.5, length_mm: null, media_type: null, models: ['PT-E850TKW'], native_models: [], native_specs: {} },
        ],
      },
      {
        adapter: 'epson_labelworks',
        manufacturer: 'Epson',
        source: 'Epson LabelWorks',
        tape_colors: [
          { code: 3, name: '黄色', rgb: '#ffeb3b', finish: 'plain' },
          { code: 9, name: '白色', rgb: '#ffffff', finish: 'plain' },
          { code: 10, name: '黑色', rgb: '#000000', finish: 'plain' },
        ],
        text_colors: [
          { code: 0, name: '黑色', rgb: '#000000', finish: 'plain' },
          { code: 1, name: '白色', rgb: '#ffffff', finish: 'plain' },
        ],
        kinds: [
          { code: 0, kind: 'tape', name: 'Normal' },
          { code: 146, kind: 'ribbon', name: '丝带' },
          { code: 150, kind: 'fabric', name: '烫印布带' },
        ],
        combinations: [],
        media: [
          { id: null, name: '4mm(1/6")', kind: 'tape', width_mm: 4, length_mm: null, media_type: 0, models: eModelsZ5000, native_models: eModelsZ5000, native_specs: { 'LW-Z5000': spec(4, 300, 300, 36, 1, 11811, 0) } },
          { id: null, name: '12mm(1/2")', kind: 'tape', width_mm: 12, length_mm: null, media_type: 0, models: eModelsAll, native_models: eModelsAll, native_specs: { 'LW-Z5000': spec(12, 300, 300, 120, 1, 11811, 0), 'LW-1000P': spec(12, 360, 360, 144, 1, 14173, 0) } },
          { id: null, name: '24mm(1")', kind: 'tape', width_mm: 24, length_mm: null, media_type: 0, models: eModelsAll, native_models: eModelsAll, native_specs: { 'LW-Z5000': spec(24, 300, 300, 240, 1, 11811, 0), 'LW-1000P': spec(24, 360, 360, 288, 1, 14173, 0) } },
          { id: null, name: '50mm(2")', kind: 'tape', width_mm: 50, length_mm: null, media_type: 0, models: eModelsZ5000, native_models: eModelsZ5000, native_specs: { 'LW-Z5000': spec(50, 300, 300, 566, 1, 11811, 0) } },
          { id: null, name: '24mm(1")（线缆）', kind: 'self_laminating', width_mm: 24, length_mm: null, media_type: null, models: eModelsAll, native_models: [], native_specs: {} },
          { id: null, name: '模切 18mm×36mm', kind: 'die_cut', width_mm: 18, length_mm: 36, media_type: null, models: eModelsZ5000, native_models: [], native_specs: {} },
        ],
      },
    ],
  };
}

function brotherCap({ model = 'PT-P950NW', widthMm = 12, mediaType = 1, tapeCode = 1, tapeName = '白色', tapeRgb = '#ffffff', textCode = 8, textName = '黑色', textRgb = '#000000', headDpi = 360, pts = 150 } = {}) {
  const kindMap = { 1: 'tape', 3: 'tape', 4: 'fabric', 17: 'tube', 19: 'flag', 20: 'flexible', 21: 'ribbon', 23: 'tube' };
  const nameMap = { 1: '覆膜带', 3: '非覆膜带', 4: '布带', 17: '热缩管（2:1）', 19: 'FLe 预切旗帜', 20: 'Flexible ID', 21: '缎带', 23: '热缩管（3:1）' };
  const codes = model === 'PT-P750W'
    ? [
      { value: null, label: '自动' },
      { value: 1, label: '覆膜带' },
      { value: 3, label: '非覆膜带', limitations: ['不支持半切'] },
      { value: 4, label: '12mm布带', limitations: ['禁用机切'] },
      { value: 17, label: '热缩管（2:1）', limitations: ['禁用机切'] },
      { value: 20, label: 'Flexible ID' },
      { value: 21, label: '缎带', limitations: ['禁用机切'] },
    ]
    : [
      { value: null, label: '自动' },
      { value: 1, label: '覆膜带' },
      { value: 3, label: '非覆膜带', limitations: ['不支持半切'] },
      { value: 4, label: '12mm布带', limitations: ['禁用机切'] },
      { value: 17, label: '热缩管（2:1）', limitations: ['禁用机切'] },
      { value: 19, label: 'FLe 预切旗帜', limitations: ['仅定长与每张全切'] },
      { value: 20, label: 'Flexible ID' },
      { value: 21, label: '缎带', limitations: ['禁用机切'] },
      { value: 23, label: '热缩管（3:1）', limitations: ['禁用机切'] },
    ];
  return {
    adapter: 'brother_raster',
    model,
    native: true,
    loaded_media: {
      source: 'brother_status',
      media_type: mediaType,
      media_type_name: nameMap[mediaType] || '覆膜带',
      width_mm: widthMm,
      media_width_code: Math.round(widthMm),
      appearance: {
        kind: kindMap[mediaType] || 'tape',
        kind_name: nameMap[mediaType] || '覆膜带',
        width_mm: widthMm,
        tape: { code: tapeCode, name: tapeName, rgb: tapeRgb, finish: 'plain' },
        text: { code: textCode, name: textName, rgb: textRgb, finish: 'plain' },
      },
      warnings: [],
    },
    default_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', expected_media_type: mediaType },
    modes: [{ id: 'standard', label: '标准', feed_dpi: headDpi, head_dpi: headDpi, printable_height_points: pts, min_length_dots: 57, max_length_dots: 14145, limitations: [] }],
    fields: {
      mode: { supported: true, values: ['standard'] },
      density: { supported: false },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'every_n', 'none'] },
      cut_every_n: { supported: true, min: 1, max: 99, step: 1 },
      half_cut: { supported: true },
      half_cut_continuous: { supported: false },
      half_cut_error_detection: { supported: false },
      drop_stop: { supported: false },
      chain_print: { supported: true },
      special_tape_no_cut: { supported: true },
      mirror: { supported: true },
      reverse_order: { supported: true },
      collate: { supported: true },
      margin_mm: { supported: true, min: 1, max: 127, step: 0.1 },
      expected_media_type: { supported: true, values: codes },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

function epsonCap({ model = 'LW-Z5000', widthMm = 24, mediaType = 0, pts = 240, dpi = 300 } = {}) {
  const values = model === 'LW-1000P'
    ? [{ value: null, label: '自动' }, { value: 0, label: '普通标签带' }]
    : [
      { value: null, label: '自动' },
      { value: 0, label: '普通标签带' },
      { value: 146, label: '12mm丝带/缎带', limitations: ['禁止机切'] },
      { value: 150, label: '12mm烫印带', limitations: ['禁止机切'] },
    ];
  return {
    adapter: 'epson_labelworks',
    model,
    native: true,
    loaded_media: {
      source: 'epson_status',
      media_type: mediaType,
      media_name: 'Normal',
      width_mm: widthMm,
      appearance: {
        kind: 'tape',
        kind_name: 'Normal',
        width_mm: widthMm,
        tape: { code: 9, name: '白色', rgb: '#ffffff', finish: 'plain' },
        text: { code: 0, name: '黑色', rgb: '#000000', finish: 'plain' },
      },
      warnings: [],
    },
    default_settings: { ...defaultPrintSettings(), mode: 'fast', density: 0, cut_mode: 'each_label', expected_media_type: 0 },
    modes: [{ id: 'fast', label: '高速', feed_dpi: dpi, head_dpi: dpi, printable_height_points: pts, min_length_dots: 1, max_length_dots: 11811, limitations: [] }],
    fields: {
      mode: { supported: true, values: ['fast'] },
      density: { supported: true, min: -5, max: 5, step: 1 },
      cut_mode: { supported: true, values: ['each_label', 'after_job', 'none'] },
      cut_every_n: { supported: false },
      half_cut: { supported: true },
      half_cut_continuous: { supported: true },
      half_cut_error_detection: { supported: false },
      drop_stop: { supported: false },
      chain_print: { supported: false },
      special_tape_no_cut: { supported: false },
      mirror: { supported: true },
      reverse_order: { supported: true },
      collate: { supported: true },
      margin_mm: { supported: false, adjustable: false, min: 0, max: 0, step: null },
      expected_media_type: { supported: true, values },
    },
    recommendations: { settings: {}, requires_ack_if_overridden: false },
    warnings: [],
  };
}

function createMockDom() {
  class MockNode {
    constructor(tagName = 'DIV') {
      this.tagName = tagName.toUpperCase();
      this.id = ''; this.className = ''; this.attrs = new Map();
      const self = this;
      this.dataset = new Proxy({}, {
        get(_, prop) { return typeof prop === 'string' ? self.attrs.get(`data-${prop.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`) : undefined; },
        set(_, prop, val) { self.attrs.set(`data-${String(prop).replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`, String(val)); return true; },
      });
      this.style = {}; this.children = []; this.parentElement = null;
      this.hidden = false; this.disabled = false; this.checked = false; this.open = false;
      this.value = ''; this.type = ''; this.tabIndex = 0; this.scrollTop = 0;
      this._textContent = ''; this._innerHTML = ''; this._listeners = [];
      this.classList = {
        toggle(name, force) {
          const parts = new Set(self.className.split(/\s+/).filter(Boolean));
          const next = force === undefined ? !parts.has(name) : Boolean(force);
          if (next) parts.add(name); else parts.delete(name);
          self.className = [...parts].join(' ');
          return next;
        },
        contains: (name) => self.className.split(/\s+/).includes(name),
        add(name) { this.toggle(name, true); },
        remove(name) { this.toggle(name, false); },
      };
    }
    get isConnected() { for (let cur = this; cur; cur = cur.parentElement) if (cur === doc.body) return true; return false; }
    setAttribute(name, value) {
      const str = String(value);
      this.attrs.set(name, str);
      if (name === 'id') this.id = str;
      else if (name === 'class') this.className = str;
      else if (name === 'type') this.type = str;
      else if (name === 'open' || name === 'disabled' || name === 'checked' || name === 'hidden') this[name] = true;
    }
    getAttribute(name) { return name === 'id' && this.id ? this.id : name === 'class' && this.className ? this.className : (this.attrs.get(name) ?? null); }
    removeAttribute(name) { this.attrs.delete(name); if (name === 'open' || name === 'disabled' || name === 'checked' || name === 'hidden') this[name] = false; }
    append(...nodes) {
      for (const node of nodes) {
        if (typeof node === 'string') continue;
        if (node.parentElement) node.remove();
        node.parentElement = this; this.children.push(node);
      }
    }
    replaceChildren(...nodes) { for (const child of this.children) child.parentElement = null; this.children = []; this.append(...nodes); }
    remove() { if (!this.parentElement) return; const i = this.parentElement.children.indexOf(this); if (i >= 0) this.parentElement.children.splice(i, 1); this.parentElement = null; }
    contains(node) { for (let cur = node; cur; cur = cur.parentElement) if (cur === this) return true; return false; }
    focus() { doc.activeElement = this; }
    scrollIntoView() {}
    getBoundingClientRect() { return { left: 20, top: 40, right: 280, bottom: 74, width: 260, height: 34 }; }
    addEventListener(type, fn, opts) { this._listeners.push({ type, fn, capture: typeof opts === 'boolean' ? opts : Boolean(opts?.capture), once: typeof opts === 'object' && Boolean(opts?.once) }); }
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); }
    dispatchEvent(event) {
      const ev = { bubbles: true, cancelable: true, defaultPrevented: false, propagationStopped: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.propagationStopped = true; }, ...event, target: event.target || this };
      const path = []; for (let cur = this; cur; cur = cur.parentElement) path.push(cur); path.push(doc);
      for (let i = path.length - 1; i >= 0 && !ev.propagationStopped; i--) {
        ev.currentTarget = path[i];
        for (const e of [...(path[i]._listeners || [])]) if (e.type === ev.type && e.capture) { if (e.once) path[i].removeEventListener(e.type, e.fn); e.fn(ev); }
      }
      for (let i = 0; i < path.length && !ev.propagationStopped; i++) {
        if (i > 0 && !ev.bubbles) break;
        ev.currentTarget = path[i];
        for (const e of [...(path[i]._listeners || [])]) if (e.type === ev.type && !e.capture) { if (e.once) path[i].removeEventListener(e.type, e.fn); e.fn(ev); }
      }
      return !ev.defaultPrevented;
    }
    matches(selector) { return selector.split(',').some((part) => matchesSimple(this, part.trim())); }
    closest(selector) { for (let cur = this; cur; cur = cur.parentElement) if (cur.matches(selector)) return cur; return null; }
    querySelectorAll(selector) { const out = []; const walk = (n) => { for (const c of n.children) { if (c.matches(selector)) out.push(c); walk(c); } }; walk(this); return out; }
    querySelector(selector) { return this.querySelectorAll(selector)[0] || null; }
    set textContent(val) { this._textContent = String(val ?? ''); }
    get textContent() { return this._textContent; }
    set innerHTML(html) { this._innerHTML = String(html); this.replaceChildren(...parseHtmlFragment(this._innerHTML, (tag) => new MockNode(tag))); }
    get innerHTML() { return this._innerHTML; }
  }

  function matchesSimple(el, sel) {
    if (!sel) return false;
    if (sel === ':disabled') return Boolean(el.disabled);
    if (sel.includes(' ')) {
      const parts = sel.split(/\s+/);
      if (!matchesSimple(el, parts.at(-1))) return false;
      let cur = el.parentElement;
      for (let i = parts.length - 2; i >= 0; i--) {
        while (cur && !matchesSimple(cur, parts[i])) cur = cur.parentElement;
        if (!cur) return false;
        cur = cur.parentElement;
      }
      return true;
    }
    const tokens = sel.match(/#[A-Za-z0-9_-]+|\.[A-Za-z0-9_-]+|\[[^\]]+\]|[a-zA-Z0-9_-]+/g) || [];
    for (const token of tokens) {
      if (token.startsWith('#')) { if (el.id !== token.slice(1)) return false; }
      else if (token.startsWith('.')) { if (!el.classList.contains(token.slice(1))) return false; }
      else if (token.startsWith('[')) {
        const inner = token.slice(1, -1), eq = inner.indexOf('=');
        if (eq < 0) {
          if (inner === 'open') { if (!el.open) return false; }
          else if (el.getAttribute(inner) === null) return false;
        } else {
          const key = inner.slice(0, eq), expected = inner.slice(eq + 1).replace(/^["']|["']$/g, '');
          if (el.getAttribute(key) !== expected) return false;
        }
      } else if (el.tagName !== token.toUpperCase()) return false;
    }
    return true;
  }

  const VOID_TAGS = new Set(['input', 'br', 'hr', 'img', 'meta', 'link']);
  function parseHtmlFragment(html, makeNode) {
    const normalized = html.replace(/<svg\b([^>]*)>[\s\S]*?<\/svg>/gi, '<svg$1></svg>');
    const root = { children: [] }, stack = [root];
    const tokenRe = /<\/([a-zA-Z0-9-]+)>|<([a-zA-Z0-9-]+)([^>]*?)(\/?)>/g;
    let lastIndex = 0;
    for (let m = tokenRe.exec(normalized); m; m = tokenRe.exec(normalized)) {
      const text = normalized.slice(lastIndex, m.index);
      if (text && stack.length > 1) stack.at(-1)._textContent += text;
      lastIndex = tokenRe.lastIndex;
      if (m[1]) {
        const closeTag = m[1].toUpperCase();
        for (let i = stack.length - 1; i >= 1; i--) if (stack[i].tagName === closeTag) { stack.length = i; break; }
        continue;
      }
      const tag = m[2].toLowerCase(), rawAttrs = m[3] || '', selfClosing = m[4] === '/' || VOID_TAGS.has(tag);
      const node = makeNode(tag);
      const attrRe = /([a-zA-Z0-9:_-]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g;
      for (let am = attrRe.exec(rawAttrs); am; am = attrRe.exec(rawAttrs)) node.setAttribute(am[1], am[2] ?? am[3] ?? am[4] ?? '');
      const parent = stack.at(-1);
      if (parent !== root) node.parentElement = parent;
      parent.children.push(node);
      if (!selfClosing) stack.push(node);
    }
    return root.children;
  }

  const doc = {
    body: null, activeElement: null, _listeners: [],
    createElement: (tag) => new MockNode(tag),
    createTextNode: (text) => ({ textContent: String(text) }),
    addEventListener(type, fn, opts) { this._listeners.push({ type, fn, capture: typeof opts === 'boolean' ? opts : Boolean(opts?.capture) }); },
    removeEventListener(type, fn) { this._listeners = this._listeners.filter((e) => !(e.type === type && e.fn === fn)); },
    dispatchEvent(event) {
      const ev = { bubbles: true, cancelable: true, defaultPrevented: false, propagationStopped: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.propagationStopped = true; }, ...event };
      for (const entry of [...this._listeners]) if (entry.type === ev.type) entry.fn(ev);
      return !ev.defaultPrevented;
    },
    querySelectorAll: (sel) => doc.body.querySelectorAll(sel),
    querySelector: (sel) => doc.body.querySelector(sel),
  };
  doc.body = new MockNode('BODY');
  return { doc };
}

async function withMockBrowser(fn) {
  const prevDoc = globalThis.document;
  const prevAdd = globalThis.addEventListener;
  const prevW = globalThis.innerWidth;
  const prevH = globalThis.innerHeight;
  const prevMO = globalThis.MutationObserver;
  const { doc } = createMockDom();
  globalThis.document = doc;
  globalThis.addEventListener = () => {};
  globalThis.innerWidth = 1024;
  globalThis.innerHeight = 768;
  globalThis.MutationObserver = class { observe() {} disconnect() {} };
  setSupplies(sampleCatalogue());
  try {
    return await fn({ doc });
  } finally {
    closeArtSelect();
    setSupplies({ manufacturers: [], note: '' });
    if (prevDoc === undefined) delete globalThis.document; else globalThis.document = prevDoc;
    if (prevAdd === undefined) delete globalThis.addEventListener; else globalThis.addEventListener = prevAdd;
    if (prevW === undefined) delete globalThis.innerWidth; else globalThis.innerWidth = prevW;
    if (prevH === undefined) delete globalThis.innerHeight; else globalThis.innerHeight = prevH;
    if (prevMO === undefined) delete globalThis.MutationObserver; else globalThis.MutationObserver = prevMO;
  }
}

test('耗材库按厂商隔离、按宽度升序分组，置顶自动与当前装载，其他类型位于最底部且按宽度升序', () => {
  const catalogue = sampleCatalogue();
  const bCat = buildSupplyCatalog({
    catalogue,
    capabilities: brotherCap({ model: 'PT-P950NW', widthMm: 12 }),
    printer: { id: 'b1', adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 12 },
  });
  assert.equal(bCat.options[0].value, AUTO_SUPPLY_VALUE);
  assert.equal(bCat.options[0].label, '自动');
  assert.equal(bCat.options[1].value, LOADED_SUPPLY_VALUE);
  assert.match(bCat.options[1].hint, /^当前装载/);
  assert.ok(bCat.options.every((opt) => !opt.value.startsWith('epson:')), 'Brother 列表不含 Epson 耗材');
  assert.ok(bCat.options.every((opt) => opt.art.includes('<svg')), '所有耗材项均带原创 SVG 耗材图');

  const groupOrder = [...new Set(bCat.options.map((o) => o.group).filter(Boolean))];
  assert.deepEqual(groupOrder, ['3.5 mm', '6 mm', '12 mm', '24 mm', '36 mm', OTHER_GROUP_LABEL]);
  assert.equal(groupOrder.at(-1), OTHER_GROUP_LABEL, '其他类型位于最底部');

  const otherWidths = bCat.options
    .filter((o) => o.group === OTHER_GROUP_LABEL)
    .map((o) => (Number.isFinite(o.widthMm) ? o.widthMm : Number.POSITIVE_INFINITY));
  for (let i = 1; i < otherWidths.length; i++) {
    assert.ok(otherWidths[i] >= otherWidths[i - 1], '其他类型组内按宽度升序排列');
  }
  assert.equal(defaultWidthFilter(bCat), '12', '默认筛选到当前设备带宽 12 mm');

  // Special loaded width (HS 11.7 mm) appears in width filter and becomes the default filter.
  const hsCat = buildSupplyCatalog({
    catalogue,
    capabilities: brotherCap({ model: 'PT-P950NW', widthMm: 11.7, mediaType: 17, pts: 108 }),
    printer: { id: 'b1', adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 12 },
  });
  assert.equal(defaultWidthFilter(hsCat), '11.7', '装载特殊带宽热缩管时默认筛到 11.7 mm');

  // Epson scope & ascending widths.
  const eCat = buildSupplyCatalog({
    catalogue,
    capabilities: epsonCap({ model: 'LW-Z5000', widthMm: 24 }),
    printer: { id: 'e1', adapter: 'epson_labelworks', model: 'LW-Z5000', media_width_mm: 24 },
  });
  assert.ok(eCat.options.every((opt) => !opt.value.startsWith('brother:')), 'Epson 列表不含 Brother 耗材');
  assert.deepEqual(
    [...new Set(eCat.options.map((o) => o.group).filter(Boolean))],
    ['4 mm', '12 mm', '24 mm', '50 mm', OTHER_GROUP_LABEL],
  );
  assert.equal(defaultWidthFilter(eCat), '24');
});

test('设备不支持的带宽或特殊介质灰显禁用并附简短 tooltip 原因，不可选中', () => {
  const catalogue = sampleCatalogue();
  const p750 = buildSupplyCatalog({
    catalogue,
    capabilities: brotherCap({ model: 'PT-P750W', widthMm: 12, headDpi: 180, pts: 70 }),
    printer: { id: 'b2', adapter: 'brother_raster', model: 'PT-P750W', media_width_mm: 12 },
  });
  const tape36 = p750.options.find((o) => o.value === 'brother:tape:36:BlackOnWhite');
  assert.equal(tape36.disabled, true);
  assert.equal(tape36.tip, '该机型不支持 36 mm');
  const fle = p750.options.find((o) => o.label === 'FL 21 mm x 45 mm');
  assert.equal(fle.disabled, true);
  assert.equal(fle.tip, '该机型不支持此耗材');
  const sl24 = p750.options.find((o) => o.label === 'SL 24 mm');
  assert.equal(sl24.disabled, true);
  assert.equal(sl24.tip, '该机型不支持此耗材');
  const stencil = p750.options.find((o) => o.kind === 'stencil');
  assert.equal(stencil.disabled, true);
  assert.equal(stencil.tip, '暂不支持直接打印');

  const p950 = buildSupplyCatalog({
    catalogue,
    capabilities: brotherCap({ model: 'PT-P950NW', widthMm: 12 }),
    printer: { id: 'b1', adapter: 'brother_raster', model: 'PT-P950NW', media_width_mm: 12 },
  });
  assert.equal(p950.options.find((o) => o.value === 'brother:tape:36:BlackOnWhite').disabled, false);
  assert.equal(p950.options.find((o) => o.label === 'FL 21 mm x 45 mm').disabled, false);
  assert.equal(p950.options.find((o) => o.label === 'SL 24 mm').tip, '暂不支持直接打印');
  assert.equal(p950.options.find((o) => o.label === 'PVC Dia 2.5 mm').tip, '该机型不支持此耗材');

  const lw1000 = buildSupplyCatalog({
    catalogue,
    capabilities: epsonCap({ model: 'LW-1000P', widthMm: 24, dpi: 360, pts: 272 }),
    printer: { id: 'e2', adapter: 'epson_labelworks', model: 'LW-1000P', media_width_mm: 24 },
  });
  assert.equal(lw1000.options.find((o) => o.value === 'epson:tape:50:c9').disabled, true);
  assert.equal(lw1000.options.find((o) => o.value === 'epson:tape:50:c9').tip, '该机型不支持 50 mm');
  assert.equal(lw1000.options.find((o) => o.value === 'epson:ribbon:12:146').disabled, true);
  assert.equal(lw1000.options.find((o) => o.label === '24mm(1")（线缆）').tip, '暂不支持直接打印');

  const z5000 = buildSupplyCatalog({
    catalogue,
    capabilities: epsonCap({ model: 'LW-Z5000', widthMm: 24 }),
    printer: { id: 'e1', adapter: 'epson_labelworks', model: 'LW-Z5000', media_width_mm: 24 },
  });
  assert.equal(z5000.options.find((o) => o.value === 'epson:tape:50:c9').disabled, false);
  assert.equal(z5000.options.find((o) => o.value === 'epson:ribbon:12:146').disabled, false);
});

test('mountArtSelect 分组、顶部宽度筛选器、键盘操作、禁用项 tooltip 与不持久化筛选状态', async () => {
  await withMockBrowser(async ({ doc }) => {
    initTooltips();
    const host = doc.createElement('div');
    doc.body.append(host);
    const changes = [];
    const ctrl = mountArtSelect({
      host,
      id: 'sup-test',
      label: '耗材',
      className: 'supply-select',
      filters: [
        { value: 'all', label: '全部' },
        { value: '12', label: '12 mm' },
        { value: '24', label: '24 mm' },
      ],
      defaultFilter: '12',
      filterLabel: '按宽度筛选',
      value: '',
      options: [
        { value: '', label: '自动', pinned: true },
        { value: 'b12w', label: '白底黑字', triggerLabel: '12 mm · 白底黑字', group: '12 mm', filterKey: '12' },
        { value: 'b24w', label: '白底黑字', triggerLabel: '24 mm · 白底黑字', group: '24 mm', filterKey: '24' },
        { value: 'b36x', label: '36 mm 不支持', group: OTHER_GROUP_LABEL, filterKey: '24', disabled: true, tip: '该机型不支持 36 mm' },
      ],
      onChange: (v) => changes.push(v),
    });

    ctrl.trigger.dispatchEvent({ type: 'click' });
    assert.equal(ctrl.isOpen(), true);
    assert.equal(ctrl.activeFilter(), '12');
    assert.deepEqual(ctrl.list().querySelectorAll('[role="option"]').map((n) => n.dataset.artValue), ['', 'b12w']);

    // ArrowRight on trigger steps to next filter ("24").
    ctrl.trigger.dispatchEvent({ type: 'keydown', key: 'ArrowRight' });
    assert.equal(ctrl.activeFilter(), '24');
    assert.deepEqual(ctrl.list().querySelectorAll('[role="option"]').map((n) => n.dataset.artValue), ['', 'b24w', 'b36x']);
    assert.deepEqual(ctrl.list().querySelectorAll('.art-select-group').map((n) => n.textContent), ['24 mm', OTHER_GROUP_LABEL]);

    // Clicking disabled item does not select it, and hovering it shows tooltip inside open list.
    const disabledOpt = ctrl.list().querySelector('[data-art-value="b36x"]');
    assert.equal(disabledOpt.getAttribute('aria-disabled'), 'true');
    assert.equal(disabledOpt.dataset.tip, '该机型不支持 36 mm');
    disabledOpt.dispatchEvent({ type: 'click' });
    assert.equal(changes.length, 0);
    assert.equal(ctrl.isOpen(), true);

    const tipEl = doc.body.querySelector('#tooltip');
    disabledOpt.dispatchEvent({ type: 'mouseover', target: disabledOpt });
    await new Promise((r) => setTimeout(r, 380));
    assert.equal(tipEl.hidden, false);
    assert.equal(tipEl.textContent, '该机型不支持 36 mm');

    // Tab moves into filter bar; Home switches to "全部"; ArrowDown returns to trigger.
    ctrl.trigger.dispatchEvent({ type: 'keydown', key: 'Tab', shiftKey: false });
    assert.equal(doc.activeElement.dataset.artFilter, '24');
    doc.activeElement.dispatchEvent({ type: 'keydown', key: 'Home' });
    assert.equal(ctrl.activeFilter(), 'all');
    assert.equal(ctrl.list().querySelectorAll('[role="option"]').length, 4);
    doc.activeElement.dispatchEvent({ type: 'keydown', key: 'ArrowDown' });
    assert.equal(doc.activeElement, ctrl.trigger);

    // Closing without selecting and reopening resets filter back to defaultFilter ('12').
    ctrl.trigger.dispatchEvent({ type: 'keydown', key: 'Escape' });
    assert.equal(ctrl.isOpen(), false);
    ctrl.trigger.dispatchEvent({ type: 'click' });
    assert.equal(ctrl.activeFilter(), '12', '筛选状态不持久化，重开回到默认带宽');

    // Selecting updates triggerLabel cleanly.
    ctrl.setFilter('24');
    ctrl.list().querySelector('[data-art-value="b24w"]').dispatchEvent({ type: 'click' });
    assert.deepEqual(changes, ['b24w']);
    assert.equal(ctrl.trigger.querySelector('.art-select-text').textContent, '24 mm · 白底黑字');
    ctrl.destroy();
  });
});

test('打印参数面板：跨宽选择更新 profile、提交拦截不符并经换带同步后通过，草稿保留但请求绝不发送未知字段', async () => {
  await withMockBrowser(async ({ doc }) => {
    const container = doc.createElement('div');
    doc.body.append(container);
    let currentCap = brotherCap({ model: 'PT-P950NW', widthMm: 12, mediaType: 1, pts: 150 });
    const configRequests = [];
    const panel = mountPrintSettings({
      container,
      prefix: 'sup-ps',
      api: async (path, method, body) => {
        if (path.endsWith('/print-capabilities')) return currentCap;
        if (path.endsWith('/print-configuration')) {
          configRequests.push({ path, method, body });
          return {
            source: body.source,
            proposed_settings: { ...defaultPrintSettings(), mode: 'standard', cut_mode: 'each_label', expected_media_type: currentCap.loaded_media.media_type },
            changes: [],
            warnings: [],
            unresolved: [],
            apply_allowed: true,
          };
        }
        throw new Error(`unexpected api ${path}`);
      },
    });

    const p12 = { id: 'p-1', name: 'P950', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.1:9100', media_width_mm: 12, last_seen: 1, enabled: true };
    await panel.setPrinter(p12);
    assert.equal(panel.rawValue().expected_media_type, null, '初始默认为自动');
    assert.equal(panel.profile().printable_height_points, 150);

    // Open supply selector, switch filter to 24 mm, and pick 24 mm white/black laminated tape.
    container.querySelector('#sup-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-filter="24"]').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:tape:24:BlackOnWhite"]').dispatchEvent({ type: 'click' });

    assert.equal(panel.profile().printable_height_points, 278, 'profile 跟随所选 24 mm 可打印高度');
    assert.equal(panel.rawValue().expected_media_type, 1);
    assert.ok(panel.rawValue().supply_selection, 'rawValue 保留前端耗材选择供草稿使用');
    assert.throws(() => panel.value(), /装载耗材与所选不符/, '带宽不符时阻塞提交并给出简短提示');
    assert.deepEqual(await panel.repair(), [], 'repair 不自动抹除耗材不符阻塞');

    // Issue badge shows the concise blocking error.
    assert.match(container.querySelector('#sup-ps-issues').innerHTML, /issue-trigger/);

    // Verify /print-configuration request never leaks frontend-only `supply_selection`.
    const changed = await panel.autoConfigure('device');
    assert.equal(configRequests.length, 1);
    assert.equal('supply_selection' in configRequests[0].body.settings, false, '后端请求不含未知字段');
    assert.deepEqual(changed, ['耗材'], '应用建议设置可清除仅带宽不符的耗材选择');
    assert.equal(panel.value().expected_media_type, 1);

    // Re-select 24 mm, then simulate swapping physical cassette to 24 mm and syncing.
    container.querySelector('#sup-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-filter="24"]').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:tape:24:BlackOnWhite"]').dispatchEvent({ type: 'click' });
    assert.throws(() => panel.value(), /装载耗材与所选不符/);

    currentCap = brotherCap({ model: 'PT-P950NW', widthMm: 24, mediaType: 1, pts: 278 });
    await panel.setPrinter({ ...p12, media_width_mm: 24, last_seen: 2 }, true);
    const validated = panel.value();
    assert.equal(validated.expected_media_type, 1);
    assert.equal('supply_selection' in validated, false, 'value() 返回给后端的设置绝不含 supply_selection');

    // Same width & type, different colour => non-blocking warning only.
    container.querySelector('#sup-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:tape:24:WhiteOnBlue"]').dispatchEvent({ type: 'click' });
    assert.equal(supplyMismatchStatus(panel.selectedSupply(), currentCap, { ...p12, media_width_mm: 24 }).blockingError, '');
    assert.equal(supplyMismatchStatus(panel.selectedSupply(), currentCap, { ...p12, media_width_mm: 24 }).colourWarning, '装载带色与所选不同');
    assert.equal(panel.value().expected_media_type, 1, '仅带色差异不阻塞打印');

    // Generic non-laminated tape does not raise false colour warnings when loaded non-laminated is yellow.
    currentCap = brotherCap({ model: 'PT-P950NW', widthMm: 24, mediaType: 3, tapeCode: 6, tapeName: '黄色', tapeRgb: '#ffed00', pts: 278 });
    await panel.setPrinter({ ...p12, media_width_mm: 24, last_seen: 3 }, true);
    container.querySelector('#sup-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:tape:24:non_laminated"]').dispatchEvent({ type: 'click' });
    assert.deepEqual(supplyMismatchStatus(panel.selectedSupply(), currentCap, { ...p12, media_width_mm: 24 }), { blockingError: '', colourWarning: '' });

    // Fixed-length FLe updates effective profile geometry.
    container.querySelector('#sup-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-filter="other"]').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:flag:447"]').dispatchEvent({ type: 'click' });
    const fleProfile = panel.profile();
    assert.equal(fleProfile.printable_height_points, 254);
    assert.equal(fleProfile.min_length_dots, 496);
    assert.equal(fleProfile.max_length_dots, 496);
    assert.equal(effectiveSupplyProfile(currentCap.modes[0], panel.selectedSupply()).max_length_dots, 496);
  });
});

test('跨厂商切机与草稿恢复：换厂商自动重置为自动，同厂商草稿保留所选耗材', async () => {
  await withMockBrowser(async ({ doc }) => {
    const container = doc.createElement('div');
    doc.body.append(container);
    const caps = {
      'b-950': brotherCap({ model: 'PT-P950NW', widthMm: 24, mediaType: 1, pts: 278 }),
      'b-750': brotherCap({ model: 'PT-P750W', widthMm: 12, mediaType: 1, headDpi: 180, pts: 70 }),
      'e-5000': epsonCap({ model: 'LW-Z5000', widthMm: 24, mediaType: 0, pts: 240 }),
    };
    const panel = mountPrintSettings({
      container,
      prefix: 'sw-ps',
      api: async (path) => {
        const id = decodeURIComponent(path.split('/')[3]);
        return caps[id];
      },
    });
    const b950 = { id: 'b-950', name: 'P950', adapter: 'brother_raster', model: 'PT-P950NW', endpoint: 'tcp://192.0.2.1:9100', media_width_mm: 24, last_seen: 1, enabled: true };
    const b750 = { id: 'b-750', name: 'P750', adapter: 'brother_raster', model: 'PT-P750W', endpoint: 'tcp://192.0.2.2:9100', media_width_mm: 12, last_seen: 1, enabled: true };
    const e5000 = { id: 'e-5000', name: 'Z5000', adapter: 'epson_labelworks', model: 'LW-Z5000', endpoint: 'tcp://192.0.2.3:9100', media_width_mm: 24, last_seen: 1, enabled: true };

    await panel.setPrinter(b950);
    container.querySelector('#sw-ps-supply').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-filter="36"]').dispatchEvent({ type: 'click' });
    doc.body.querySelector('[data-art-value="brother:tape:36:BlackOnWhite"]').dispatchEvent({ type: 'click' });
    const savedDraft = panel.rawValue();
    assert.equal(savedDraft.supply_selection.id, 'brother:tape:36:BlackOnWhite');

    // Switch to another manufacturer (Epson): automatically resets to Auto.
    await panel.setPrinter(e5000);
    assert.equal(panel.rawValue().supply_selection, undefined, '跨厂商切机自动清除原厂商耗材选择');
    assert.equal(panel.rawValue().expected_media_type, null, '跨厂商切机重置为自动');
    assert.equal(panel.selectedSupply().value, AUTO_SUPPLY_VALUE);

    // Restoring Brother draft while Epson is active ignores Brother supply_selection cleanly.
    panel.restore(savedDraft);
    assert.equal(panel.rawValue().supply_selection, undefined);
    assert.equal(panel.rawValue().expected_media_type, null);

    // Switch back to Brother P950 and restore Brother draft: preserves 36 mm selection.
    await panel.setPrinter(b950);
    panel.restore(savedDraft);
    assert.equal(panel.selectedSupply().value, 'brother:tape:36:BlackOnWhite');
    assert.equal(panel.profile().printable_height_points, 454);

    // Switch to same-vendor P750W which does not support 36 mm: resets to Auto cleanly.
    await panel.setPrinter(b750);
    assert.equal(panel.rawValue().supply_selection, undefined);
    assert.equal(panel.rawValue().expected_media_type, null);
    assert.equal(panel.selectedSupply().value, AUTO_SUPPLY_VALUE);

    // Cross-adapter switch clears numeric expected_media_type even when supply_selection is absent
    // (Brother code 1 = laminated must not bleed into Epson code 1 = heat-shrink tube).
    await panel.setPrinter(b950);
    panel.restore({ mode: 'standard', expected_media_type: 1 });
    assert.equal(panel.rawValue().expected_media_type, 1);
    await panel.setPrinter(e5000);
    assert.equal(panel.rawValue().expected_media_type, null, '跨厂商切机无 supply_selection 时也须重置 expected_media_type');
  });
});
