// Cross-platform preset font catalogue, local availability detection, safe fallback stacks,
// recent-font history, Local Font Access integration and missing-font diagnostics.
// Pure functions touch no DOM so they can be verified directly under Node.

export const RECENT_FONTS_STORAGE_KEY = 'lp.editor.recent_fonts';
export const MAX_RECENT_FONTS = 8;
export const MAX_FONT_NAME_LENGTH = 120;

export const FONT_CATEGORIES = Object.freeze([
  Object.freeze({ id: 'sans', label: '无衬线' }),
  Object.freeze({ id: 'serif', label: '衬线' }),
  Object.freeze({ id: 'mono', label: '等宽' }),
]);

const entry = (family, label, category, script = 'latin') => Object.freeze({ family, label, category, script });

/** Platform-specific preset fonts: common CJK and Latin faces grouped by sans / serif / mono. */
export const PRESET_FONTS_BY_PLATFORM = Object.freeze({
  windows: Object.freeze([
    entry('Microsoft YaHei', '微软雅黑', 'sans', 'cjk'),
    entry('SimHei', '黑体', 'sans', 'cjk'),
    entry('DengXian', '等线', 'sans', 'cjk'),
    entry('YouYuan', '幼圆', 'sans', 'cjk'),
    entry('Microsoft JhengHei', '微软正黑体', 'sans', 'cjk'),
    entry('Segoe UI', 'Segoe UI', 'sans', 'latin'),
    entry('Arial', 'Arial', 'sans', 'latin'),
    entry('Calibri', 'Calibri', 'sans', 'latin'),
    entry('Tahoma', 'Tahoma', 'sans', 'latin'),
    entry('Verdana', 'Verdana', 'sans', 'latin'),
    entry('Impact', 'Impact', 'sans', 'latin'),
    entry('SimSun', '宋体', 'serif', 'cjk'),
    entry('NSimSun', '新宋体', 'serif', 'cjk'),
    entry('KaiTi', '楷体', 'serif', 'cjk'),
    entry('FangSong', '仿宋', 'serif', 'cjk'),
    entry('Times New Roman', 'Times New Roman', 'serif', 'latin'),
    entry('Georgia', 'Georgia', 'serif', 'latin'),
    entry('Cambria', 'Cambria', 'serif', 'latin'),
    entry('Consolas', 'Consolas', 'mono', 'latin'),
    entry('Cascadia Mono', 'Cascadia Mono', 'mono', 'latin'),
    entry('Courier New', 'Courier New', 'mono', 'latin'),
    entry('Lucida Console', 'Lucida Console', 'mono', 'latin'),
  ]),
  macos: Object.freeze([
    entry('PingFang SC', '苹方-简', 'sans', 'cjk'),
    entry('Hiragino Sans GB', '冬青黑体', 'sans', 'cjk'),
    entry('Heiti SC', '黑体-简', 'sans', 'cjk'),
    entry('STHeiti', '华文黑体', 'sans', 'cjk'),
    entry('PingFang TC', '苹方-繁', 'sans', 'cjk'),
    entry('Helvetica Neue', 'Helvetica Neue', 'sans', 'latin'),
    entry('Helvetica', 'Helvetica', 'sans', 'latin'),
    entry('Arial', 'Arial', 'sans', 'latin'),
    entry('Avenir Next', 'Avenir Next', 'sans', 'latin'),
    entry('Futura', 'Futura', 'sans', 'latin'),
    entry('Verdana', 'Verdana', 'sans', 'latin'),
    entry('Songti SC', '宋体-简', 'serif', 'cjk'),
    entry('STSong', '华文宋体', 'serif', 'cjk'),
    entry('Kaiti SC', '楷体-简', 'serif', 'cjk'),
    entry('STFangsong', '华文仿宋', 'serif', 'cjk'),
    entry('Times New Roman', 'Times New Roman', 'serif', 'latin'),
    entry('Georgia', 'Georgia', 'serif', 'latin'),
    entry('Baskerville', 'Baskerville', 'serif', 'latin'),
    entry('SF Mono', 'SF Mono', 'mono', 'latin'),
    entry('Menlo', 'Menlo', 'mono', 'latin'),
    entry('Monaco', 'Monaco', 'mono', 'latin'),
    entry('Courier New', 'Courier New', 'mono', 'latin'),
  ]),
  linux: Object.freeze([
    entry('Noto Sans CJK SC', '思源黑体', 'sans', 'cjk'),
    entry('Noto Sans SC', '思源黑体 SC', 'sans', 'cjk'),
    entry('Source Han Sans SC', '思源黑体（Source Han）', 'sans', 'cjk'),
    entry('WenQuanYi Micro Hei', '文泉驿微米黑', 'sans', 'cjk'),
    entry('WenQuanYi Zen Hei', '文泉驿正黑', 'sans', 'cjk'),
    entry('Droid Sans Fallback', 'Droid Sans Fallback', 'sans', 'cjk'),
    entry('DejaVu Sans', 'DejaVu Sans', 'sans', 'latin'),
    entry('Liberation Sans', 'Liberation Sans', 'sans', 'latin'),
    entry('Noto Sans', 'Noto Sans', 'sans', 'latin'),
    entry('Ubuntu', 'Ubuntu', 'sans', 'latin'),
    entry('Cantarell', 'Cantarell', 'sans', 'latin'),
    entry('Nimbus Sans', 'Nimbus Sans', 'sans', 'latin'),
    entry('Noto Serif CJK SC', '思源宋体', 'serif', 'cjk'),
    entry('Noto Serif SC', '思源宋体 SC', 'serif', 'cjk'),
    entry('Source Han Serif SC', '思源宋体（Source Han）', 'serif', 'cjk'),
    entry('AR PL UMing CN', '文鼎明体', 'serif', 'cjk'),
    entry('AR PL UKai CN', '文鼎楷体', 'serif', 'cjk'),
    entry('DejaVu Serif', 'DejaVu Serif', 'serif', 'latin'),
    entry('Liberation Serif', 'Liberation Serif', 'serif', 'latin'),
    entry('Noto Serif', 'Noto Serif', 'serif', 'latin'),
    entry('Nimbus Roman', 'Nimbus Roman', 'serif', 'latin'),
    entry('Noto Sans Mono CJK SC', '思源等宽', 'mono', 'cjk'),
    entry('WenQuanYi Zen Hei Mono', '文泉驿等宽正黑', 'mono', 'cjk'),
    entry('DejaVu Sans Mono', 'DejaVu Sans Mono', 'mono', 'latin'),
    entry('Liberation Mono', 'Liberation Mono', 'mono', 'latin'),
    entry('Noto Sans Mono', 'Noto Sans Mono', 'mono', 'latin'),
    entry('Ubuntu Mono', 'Ubuntu Mono', 'mono', 'latin'),
    entry('Noto Mono', 'Noto Mono', 'mono', 'latin'),
    entry('Nimbus Mono PS', 'Nimbus Mono PS', 'mono', 'latin'),
  ]),
  other: Object.freeze([
    entry('Noto Sans CJK SC', '思源黑体', 'sans', 'cjk'),
    entry('Microsoft YaHei', '微软雅黑', 'sans', 'cjk'),
    entry('PingFang SC', '苹方-简', 'sans', 'cjk'),
    entry('Arial', 'Arial', 'sans', 'latin'),
    entry('DejaVu Sans', 'DejaVu Sans', 'sans', 'latin'),
    entry('Noto Serif CJK SC', '思源宋体', 'serif', 'cjk'),
    entry('SimSun', '宋体', 'serif', 'cjk'),
    entry('Songti SC', '宋体-简', 'serif', 'cjk'),
    entry('Georgia', 'Georgia', 'serif', 'latin'),
    entry('DejaVu Serif', 'DejaVu Serif', 'serif', 'latin'),
    entry('Noto Sans Mono CJK SC', '思源等宽', 'mono', 'cjk'),
    entry('Consolas', 'Consolas', 'mono', 'latin'),
    entry('Menlo', 'Menlo', 'mono', 'latin'),
    entry('DejaVu Sans Mono', 'DejaVu Sans Mono', 'mono', 'latin'),
  ]),
});

// Native faces that commonly back a platform's generic sans-serif / serif / monospace families.
// Used to distinguish genuine system default faces from cross-OS fontconfig aliases (e.g. SimSun -> DejaVu Serif on Linux).
const PLATFORM_GENERIC_BACKERS = Object.freeze({
  windows: new Set(['microsoft yahei', 'microsoft yahei ui', 'segoe ui', 'arial', 'simsun', 'nsimsun', 'times new roman', 'consolas', 'courier new']),
  macos: new Set(['pingfang sc', 'helvetica', 'helvetica neue', 'arial', 'times', 'times new roman', 'songti sc', 'courier', 'courier new', 'menlo', 'sf mono']),
  linux: new Set(['dejavu sans', 'dejavu serif', 'dejavu sans mono', 'liberation sans', 'liberation serif', 'liberation mono', 'noto sans', 'noto serif', 'noto sans mono', 'noto mono', 'noto sans cjk sc', 'noto serif cjk sc', 'noto sans mono cjk sc', 'ubuntu', 'ubuntu mono', 'cantarell', 'wenquanyi micro hei', 'wenquanyi zen hei', 'nimbus sans', 'nimbus roman', 'nimbus mono ps']),
  other: new Set(['arial', 'dejavu sans', 'dejavu serif', 'dejavu sans mono', 'noto sans cjk sc', 'microsoft yahei', 'pingfang sc']),
});

const GENERIC_FAMILIES = new Set(['sans-serif', 'serif', 'monospace', 'system-ui', 'ui-sans-serif', 'ui-serif', 'ui-monospace']);
const ALL_PRESETS = Object.values(PRESET_FONTS_BY_PLATFORM).flat();
const LABEL_BY_LOWER = new Map();
const CATEGORY_BY_LOWER = new Map();
for (const item of ALL_PRESETS) {
  const key = item.family.toLowerCase();
  if (!LABEL_BY_LOWER.has(key)) LABEL_BY_LOWER.set(key, item.label);
  if (!CATEGORY_BY_LOWER.has(key)) CATEGORY_BY_LOWER.set(key, item.category);
}

/** Sanitizes a font family name for storage and Canvas CSS font strings. */
export function normalizeFontName(name) {
  return String(name ?? '').replace(/["\\\r\n]/g, '').trim().slice(0, MAX_FONT_NAME_LENGTH);
}

/** Detects the browser's OS platform (`windows` | `macos` | `linux` | `other`). */
export function detectPlatform(nav = globalThis.navigator) {
  const raw = String(nav?.userAgentData?.platform || nav?.platform || nav?.userAgent || '').toLowerCase();
  if (!raw) return 'other';
  if (/mac|iphone|ipad|ipod|darwin/.test(raw)) return 'macos';
  if (/win/.test(raw)) return 'windows';
  if (/linux|x11|cros/.test(raw)) return 'linux';
  return 'other';
}

/** Returns the Chinese-friendly display label for known fonts, or the family name itself. */
export function fontDisplayName(family) {
  const clean = normalizeFontName(family);
  if (!clean) return '';
  return LABEL_BY_LOWER.get(clean.toLowerCase()) || clean;
}

/** Classifies any font family name into `sans`, `serif`, or `mono` for safe fallback selection. */
export function fontCategory(family) {
  const clean = normalizeFontName(family).toLowerCase();
  if (!clean) return 'sans';
  if (CATEGORY_BY_LOWER.has(clean)) return CATEGORY_BY_LOWER.get(clean);
  if (clean === 'monospace' || /mono|consolas|courier|menlo|monaco|code|fixed|terminal/.test(clean)) return 'mono';
  if (clean === 'serif' || /serif|song|kai|fangsong|ming|times|georgia|cambria|baskerville|garamond|palatino|charter|roman/.test(clean)) return 'serif';
  return 'sans';
}

const PROBE_BASES = ['sans-serif', 'serif', 'monospace'];
const PROBE_STRINGS = ['mmmmmmmmmmlli10OQ@#', '永国酬标签印刷测试', 'iIl1|.,:;[]{}'];
const PROBE_EPSILON = 0.5;

function sameTuple(a, b) {
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (Math.abs(a[i] - b[i]) > PROBE_EPSILON) return false;
  }
  return true;
}

/**
 * Creates a cached font-availability detector using a 3-baseline Canvas width probe plus optional
 * Local Font Access results. Avoids false positives from OS generic-family aliases (e.g. fontconfig
 * mapping missing Windows fonts to DejaVu Serif/Mono on Linux).
 */
export function createFontAvailabilityProbe({ platform = detectPlatform(), localFamilies = null, measureTextWidth = null } = {}) {
  const cache = new Map();
  let localSet = new Set((localFamilies || []).map((f) => normalizeFontName(f).toLowerCase()).filter(Boolean));
  let ctx = null;
  let baseWidths = null;

  const measure = (fontSpec, text) => {
    if (typeof measureTextWidth === 'function') return Number(measureTextWidth(fontSpec, text));
    if (!ctx) {
      if (typeof globalThis.document?.createElement !== 'function') return null;
      ctx = globalThis.document.createElement('canvas').getContext('2d');
    }
    if (!ctx) return null;
    ctx.font = fontSpec;
    return ctx.measureText(text).width;
  };

  const tupleFor = (fontSpec) => {
    const out = [];
    for (const sample of PROBE_STRINGS) {
      const w = measure(fontSpec, sample);
      if (!Number.isFinite(w)) return null;
      out.push(w);
    }
    return out;
  };

  const ensureBaselines = () => {
    if (baseWidths) return baseWidths;
    const map = {};
    for (const base of PROBE_BASES) {
      const t = tupleFor(`72px ${base}`);
      if (!t) return null;
      map[base] = t;
    }
    // If all 3 baselines produce identical measurements (e.g. synthetic constant mock), probing cannot distinguish fonts.
    if (sameTuple(map['sans-serif'], map.serif) && sameTuple(map['sans-serif'], map.monospace)) return null;
    baseWidths = map;
    return baseWidths;
  };

  const backers = PLATFORM_GENERIC_BACKERS[platform] || PLATFORM_GENERIC_BACKERS.other;

  function isAvailable(family) {
    const clean = normalizeFontName(family);
    if (!clean) return false;
    const key = clean.toLowerCase();
    if (GENERIC_FAMILIES.has(key)) return true;
    if (localSet.has(key)) return true;
    if (cache.has(key)) return cache.get(key);

    const bases = ensureBaselines();
    if (!bases) return true; // No distinguishable canvas probe (Node / non-browser): assume available.

    const measured = PROBE_BASES.map((base) => tupleFor(`72px "${clean}", ${base}`));
    if (measured.some((t) => !t)) return true;

    const matchesOwnBase = PROBE_BASES.every((base, i) => sameTuple(measured[i], bases[base]));
    if (matchesOwnBase) {
      cache.set(key, false);
      return false;
    }

    const differsFromAllBases = PROBE_BASES.every((base) => !sameTuple(measured[0], bases[base]));
    const invariantAcrossFallbacks = sameTuple(measured[0], measured[1]) && sameTuple(measured[0], measured[2]);
    // Genuine installed font that differs from generic defaults, or a native generic default of this platform.
    const available = differsFromAllBases || (invariantAcrossFallbacks && backers.has(key));
    cache.set(key, available);
    return available;
  }

  return {
    isAvailable,
    addLocalFamilies(families) {
      for (const f of families || []) {
        const key = normalizeFontName(f).toLowerCase();
        if (key) {
          localSet.add(key);
          cache.set(key, true);
        }
      }
    },
    removeLocalFamilies(families) {
      for (const f of families || []) {
        const key = normalizeFontName(f).toLowerCase();
        if (key) {
          localSet.delete(key);
          cache.delete(key);
        }
      }
    },
    clearCache() {
      cache.clear();
      baseWidths = null;
    },
  };
}

let sharedProbe = null;
function getSharedProbe() {
  if (!sharedProbe) sharedProbe = createFontAvailabilityProbe();
  return sharedProbe;
}

export function registerLocalFontFamilies(families) {
  getSharedProbe().addLocalFamilies(families);
  if (typeof globalThis.dispatchEvent === 'function' && typeof globalThis.Event === 'function') {
    globalThis.dispatchEvent(new globalThis.Event('lp:fonts-changed'));
  }
}

export function unregisterLocalFontFamilies(families) {
  getSharedProbe().removeLocalFamilies(families);
}

export function isFontAvailable(family, { isAvailable = null } = {}) {
  if (typeof isAvailable === 'function') return Boolean(isAvailable(family));
  return getSharedProbe().isAvailable(family);
}

/** Returns preset fonts for the platform filtered to faces actually available on this machine. */
export function getAvailablePresetFonts({ platform = detectPlatform(), isAvailable = null } = {}) {
  const list = PRESET_FONTS_BY_PLATFORM[platform] || PRESET_FONTS_BY_PLATFORM.other;
  const check = typeof isAvailable === 'function' ? isAvailable : (f) => getSharedProbe().isAvailable(f);
  const available = list.filter((item) => check(item.family));
  if (available.length) return available;
  return [
    entry('sans-serif', '默认无衬线', 'sans', 'latin'),
    entry('serif', '默认衬线', 'serif', 'latin'),
    entry('monospace', '默认等宽', 'mono', 'latin'),
  ];
}

/** Picks the best available default sans-serif font for new text objects on the current OS. */
export function defaultFontFamily({ platform = detectPlatform(), isAvailable = null } = {}) {
  if (typeof isAvailable !== 'function' && typeof globalThis.document?.createElement !== 'function') {
    return 'Microsoft YaHei';
  }
  const available = getAvailablePresetFonts({ platform, isAvailable });
  const cjkSans = available.find((f) => f.category === 'sans' && f.script === 'cjk');
  if (cjkSans) return cjkSans.family;
  const anySans = available.find((f) => f.category === 'sans');
  return anySans ? anySans.family : (available[0]?.family || 'sans-serif');
}

const FALLBACK_STACKS = Object.freeze({
  windows: Object.freeze({
    sans: ['Microsoft YaHei', 'Segoe UI', 'Arial'],
    serif: ['SimSun', 'Times New Roman'],
    mono: ['Consolas', 'Courier New'],
  }),
  macos: Object.freeze({
    sans: ['PingFang SC', 'Hiragino Sans GB', 'Helvetica Neue', 'Arial'],
    serif: ['Songti SC', 'STSong', 'Georgia'],
    mono: ['SF Mono', 'Menlo', 'Courier New'],
  }),
  linux: Object.freeze({
    sans: ['Noto Sans CJK SC', 'WenQuanYi Micro Hei', 'DejaVu Sans', 'Liberation Sans'],
    serif: ['Noto Serif CJK SC', 'DejaVu Serif', 'Liberation Serif'],
    mono: ['Noto Sans Mono CJK SC', 'DejaVu Sans Mono', 'Liberation Mono'],
  }),
  other: Object.freeze({
    sans: ['Noto Sans CJK SC', 'Microsoft YaHei', 'PingFang SC', 'DejaVu Sans', 'Arial'],
    serif: ['Noto Serif CJK SC', 'SimSun', 'Songti SC', 'DejaVu Serif', 'Georgia'],
    mono: ['Noto Sans Mono CJK SC', 'Consolas', 'Menlo', 'DejaVu Sans Mono'],
  }),
});

/** Builds a CSS `font-family` list with category-matched, cross-platform safe fallbacks. */
export function buildFontFamilyStack(family, { platform = detectPlatform() } = {}) {
  const clean = normalizeFontName(family) || 'Microsoft YaHei';
  const cat = fontCategory(clean);
  const generic = cat === 'mono' ? 'monospace' : cat === 'serif' ? 'serif' : 'sans-serif';
  const seen = new Set();
  const out = [];
  const push = (name) => {
    const key = name.toLowerCase();
    if (seen.has(key)) return;
    seen.add(key);
    out.push(GENERIC_FAMILIES.has(key) ? name : `"${name}"`);
  };
  push(clean);
  for (const fallback of (FALLBACK_STACKS[platform] || FALLBACK_STACKS.other)[cat] || []) push(fallback);
  push(generic);
  return out.join(', ');
}

/** Builds a Canvas2D `ctx.font` string for a text/datetime object with safe cross-OS fallbacks. */
export function buildCanvasFont(object, fontPx, { platform = detectPlatform() } = {}) {
  const italic = object?.italic ? 'italic ' : '';
  const weight = object?.bold ? '700 ' : '400 ';
  return `${italic}${weight}${fontPx}px ${buildFontFamilyStack(object?.font_family, { platform })}`;
}

/** Scans a document's text and date/time objects and returns unique font families missing on this machine. */
export function findMissingDocumentFonts(doc, { isAvailable = null } = {}) {
  const missing = [];
  const seen = new Set();
  for (const o of doc?.objects || []) {
    if (o.hidden || (o.type !== 'text' && o.type !== 'datetime')) continue;
    const family = normalizeFontName(o.font_family);
    if (!family) continue;
    const key = family.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    if (!isFontAvailable(family, { isAvailable })) missing.push(family);
  }
  return missing;
}

/** Concise warning (<= 15 chars) shown inside the status exclamation popover when fonts are missing. */
export function missingFontsWarning(missing) {
  const count = Array.isArray(missing) ? missing.length : 0;
  if (!count) return '';
  return `缺 ${count} 款字体，已回退`;
}

function defaultStorage() {
  try { return globalThis.localStorage || null; } catch { return null; }
}

/** Reads recently used font families (most recent first) from storage. */
export function getRecentFonts(storage = defaultStorage()) {
  try {
    const raw = storage?.getItem?.(RECENT_FONTS_STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const seen = new Set();
    const out = [];
    for (const item of parsed) {
      const clean = normalizeFontName(item);
      if (!clean) continue;
      const key = clean.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(clean);
      if (out.length >= MAX_RECENT_FONTS) break;
    }
    return out;
  } catch {
    return [];
  }
}

/** Records a font family as most recently used, bounded to `MAX_RECENT_FONTS`. */
export function recordRecentFont(family, storage = defaultStorage()) {
  const clean = normalizeFontName(family);
  if (!clean) return getRecentFonts(storage);
  const current = getRecentFonts(storage);
  const next = [clean, ...current.filter((item) => item.toLowerCase() !== clean.toLowerCase())].slice(0, MAX_RECENT_FONTS);
  try { storage?.setItem?.(RECENT_FONTS_STORAGE_KEY, JSON.stringify(next)); } catch { /* ignore quota / private mode */ }
  return next;
}

/** Whether the browser supports the Local Font Access API (`window.queryLocalFonts`). */
export function isLocalFontAccessSupported(win = globalThis.window) {
  return typeof win?.queryLocalFonts === 'function' && win?.isSecureContext !== false;
}

/** Queries local fonts via the browser API, deduplicating by family and sorting predictably. */
export async function querySystemFonts(win = globalThis.window) {
  if (!isLocalFontAccessSupported(win)) throw new Error('浏览器不支持读取本机字体');
  let list;
  try {
    list = await win.queryLocalFonts();
  } catch {
    throw new Error('未获得本机字体权限');
  }
  const byLower = new Map();
  for (const item of list || []) {
    const family = normalizeFontName(item?.family);
    if (!family) continue;
    const key = family.toLowerCase();
    if (!byLower.has(key)) byLower.set(key, family);
  }
  const families = [...byLower.values()].sort((a, b) => a.localeCompare(b, 'zh-CN', { sensitivity: 'base' }));
  registerLocalFontFamilies(families);
  return families;
}

/**
 * Queries local fonts and preserves `FontData` face handles (for optional `.blob()` upload),
 * returning a structured status (`unsupported` / `denied` / `granted`) without throwing.
 */
export async function querySystemFontsDetailed(win = globalThis.window) {
  if (!isLocalFontAccessSupported(win)) {
    return { status: 'unsupported', entries: [] };
  }
  let list;
  try {
    list = await win.queryLocalFonts();
  } catch {
    return { status: 'denied', entries: [] };
  }
  const byLower = new Map();
  for (const item of list || []) {
    const family = normalizeFontName(item?.family);
    if (!family) continue;
    const key = family.toLowerCase();
    const existing = byLower.get(key);
    if (existing) {
      existing.faces.push(item);
    } else {
      byLower.set(key, { family, faces: [item] });
    }
  }
  if (byLower.size === 0) {
    return { status: 'denied', entries: [] };
  }
  const entries = [...byLower.values()].sort((a, b) =>
    a.family.localeCompare(b.family, 'zh-CN', { sensitivity: 'base' }),
  );
  registerLocalFontFamilies(entries.map((entryItem) => entryItem.family));
  return { status: 'granted', entries };
}

/** Filters font family names by English family name or Chinese display label. */
export function filterFontFamilies(families, query) {
  const terms = String(query || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return [...families];
  return families.filter((family) => {
    const raw = family.toLowerCase();
    const label = fontDisplayName(family).toLowerCase();
    return terms.every((t) => raw.includes(t) || label.includes(t));
  });
}

/**
 * Builds grouped `<select>` option metadata:
 * 1. Missing current font (marked with fallback note) if the selected object uses an unavailable face.
 * 2. Recently used available fonts (MRU order).
 * 3. Platform preset fonts grouped into 无衬线 / 衬线 / 等宽 (excluding duplicates already in recent).
 */
export function buildFontSelectGroups({
  selectedFamily = '',
  platform = detectPlatform(),
  isAvailable = null,
  recentFamilies = [],
  localFamilies = [],
} = {}) {
  const check = typeof isAvailable === 'function' ? isAvailable : (f) => getSharedProbe().isAvailable(f);
  const localSet = new Set((localFamilies || []).map((f) => normalizeFontName(f).toLowerCase()));
  const avail = (f) => localSet.has(f.toLowerCase()) || check(f);
  const groups = [];
  const listed = new Set();

  const current = normalizeFontName(selectedFamily);
  const currentAvailable = current ? avail(current) : true;
  if (current && !currentAvailable) {
    listed.add(current.toLowerCase());
    groups.push({
      id: 'missing',
      label: '当前字体（本机缺失）',
      items: [{ family: current, label: `${fontDisplayName(current)}（已回退）`, missing: true }],
    });
  }

  const recentItems = [];
  for (const raw of recentFamilies || []) {
    const f = normalizeFontName(raw);
    if (!f || listed.has(f.toLowerCase()) || !avail(f)) continue;
    listed.add(f.toLowerCase());
    recentItems.push({ family: f, label: fontDisplayName(f), missing: false });
  }
  if (recentItems.length) groups.push({ id: 'recent', label: '最近使用', items: recentItems });

  const presets = getAvailablePresetFonts({ platform, isAvailable: avail });
  for (const cat of FONT_CATEGORIES) {
    const items = presets
      .filter((p) => p.category === cat.id && !listed.has(p.family.toLowerCase()))
      .map((p) => {
        listed.add(p.family.toLowerCase());
        return { family: p.family, label: p.label, missing: false };
      });
    if (items.length) groups.push({ id: cat.id, label: cat.label, items });
  }

  if (current && currentAvailable && !listed.has(current.toLowerCase())) {
    groups.unshift({
      id: 'current',
      label: '当前字体',
      items: [{ family: current, label: fontDisplayName(current), missing: false }],
    });
  }

  return groups;
}
