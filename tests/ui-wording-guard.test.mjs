// Automated site-wide UI wording guard enforcing the project glossary.
// Scans native web modules, web/index.html, React color/unified editor i18n dictionaries
// and TSX components, and key backend user-facing Rust files for forbidden terms,
// punctuation rules, and tooltip/toast/dialog length ceilings.
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const WEB_DIR = join(ROOT, 'web');
const REACT_SRC_DIR = join(ROOT, 'frontend', 'color-editor', 'src');
const REACT_I18N_DIR = join(REACT_SRC_DIR, 'i18n');

const FORBIDDEN_SUBSTRINGS = [
  '介质',
  '纸带',
  '胶带',
  '纸卷',
  '作业',
  '源页',
  '本机代理',
  '本地代理',
  '建议',
  '可能',
  '请注意',
  '仅供参考',
  '以实际为准',
  '不会静默',
  '光栅',
  '栅格',
  '量化',
  '取整',
  '原生',
  '移除',
  '改名',
  '出错',
  '还原',
  '储存',
  '暂无',
  '字节',
  'DK-2251',
  'DK-2205',
  'TD/RJ',
  'TD / RJ',
  'LP_PUBLIC_ORIGIN',
  '定长长度',
  '模板带字',
  '余白',
  '留白',
  '按设备回报',
  '设备回报',
  '设备自报',
  '状态位',
  '状态网页',
  '设备网页',
  '驱动默认',
  '待实机验证',
  '仅官方资料',
  '软展开',
  '软件展开',
  'Mode 9',
  '条码尺寸单位',
  '盖板',
  '打印盖',
  '顶盖',
  '上盖',
  '卷带器盖',
  '卷带器',
  '机盖',
];

const COVER_STATUS_PHRASE_RE =
  /(?:盖板|打印盖|机盖|顶盖|上盖|卷带器盖|合盖|盖子(?:未关|未合|打开|已打开|开启|未闭合|没关)|(?:合上|关上|关好|关闭|打开|合紧|扣好)盖子)/;

const FORBIDDEN_WORD_RE =
  /(?<![A-Za-z0-9_])(?:MiB|KiB|FBPL|XLSB|Normal|Stencil|Premium|IPv4|UTF-8|ASCII|GBK)(?![A-Za-z0-9_])|Flexible ID/;

// Explicit, reasoned whitelist for non-user-facing legacy lookup keys or structural tokens.
const WEB_LITERAL_WHITELIST = new Map([
  // Maps legacy backend/wire family key -> Chinese display label ('柔性标识带').
  ['web/catalog-filter.js:Flexible ID', 'Legacy family lookup key mapped to Chinese display label'],
  ['web/catalog-filter.js:Premium', 'Legacy family lookup key mapped to Chinese display label'],
  ['web/catalog-filter.js:Stencil', 'Legacy family lookup key mapped to Chinese display label'],
]);

// Branch/key-scoped exception for Epson Label Editor 2.11 "余白" in web/print-settings-rules.js.
function isAllowedScopedWebYubai(rel, value, { lineCode = '', cleanedSource = '' } = {}) {
  if (rel !== 'web/print-settings-rules.js' || value !== '余白') return false;
  if (!/^\s*const\s+EPSON_FIELD_LABELS\s*=\s*Object\.freeze\(\{\s*margin_mm:\s*'余白'\s*\}\);?\s*$/.test(lineCode)) {
    return false;
  }
  const refs = cleanedSource.match(/\bEPSON_FIELD_LABELS\b/g) || [];
  if (refs.length !== 3) return false;
  return /function\s+adapterFieldLabel\([^)]*\)\s*\{\s*if\s*\(\s*adapter\s*===\s*'epson_labelworks'\s*&&\s*Object\.hasOwn\(EPSON_FIELD_LABELS,\s*key\)\s*\)\s*\{\s*return\s+EPSON_FIELD_LABELS\[key\];\s*\}/.test(cleanedSource);
}

// Branch/function-scoped exception for Epson Label Editor 2.11 "余白" messages in backend Rust files.
function isAllowedScopedBackendYubai(rel, val, currentFn, lineText) {
  if (rel === 'src/print_profiles_epson_capabilities.rs') {
    return currentFn === 'capabilities' && val === '余白请在布局中设置' && /"(?:reason|note)"\s*:\s*"余白请在布局中设置"/.test(lineText);
  }
  if (rel === 'src/print_profiles_epson.rs') {
    return currentFn === 'epson_options' && val === '余白请在布局中设置';
  }
  if (rel === 'src/print_automation.rs') {
    return currentFn === 'epson_rules' && (val === '余白请在布局中设置' || val === '设备余白已清除，请在布局中设置');
  }
  return false;
}

// Explicit, reasoned whitelist for multi-sentence info() help popovers or dynamic summary templates.
const WEB_INFO_LENGTH_WHITELIST = new Map([
  [
    'web/quick-print.js:${printSettingsSummary(result.request.settings, result.capabilities)}\\n${mode.upright_bitmap ? \'竖排位图\' : \'横向位图\'}',
    'Dynamic summary template assembling concise chips at runtime',
  ],
]);

// Extra forbidden UI terms enforced on React editor i18n dictionaries (matches zh-CN.test.ts).
const REACT_EXTRA_FORBIDDEN_SUBSTRINGS = ['打印机', '像素'];

// Explicit, reasoned whitelist for React i18n keys if a documented exception is ever required.
const REACT_I18N_WHITELIST = new Map();

function stripComments(source) {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, (block) => block.replace(/[^\n]/g, ' '))
    .replace(/<!--[\s\S]*?-->/g, (block) => block.replace(/[^\n]/g, ' '));
}

function stripJsCommentsPreserveLines(source) {
  const out = [];
  let i = 0;
  const n = source.length;
  let quote = null;
  while (i < n) {
    const ch = source[i];
    const next = source[i + 1];
    if (quote) {
      out.push(ch);
      if (ch === '\\' && i + 1 < n) {
        out.push(next);
        i += 2;
        continue;
      }
      if (ch === quote) quote = null;
      i += 1;
      continue;
    }
    if (ch === '/' && next === '/') {
      out.push(' ', ' ');
      i += 2;
      while (i < n && source[i] !== '\n') {
        out.push(' ');
        i += 1;
      }
      continue;
    }
    if (ch === '/' && next === '*') {
      out.push(' ', ' ');
      i += 2;
      while (i < n && !(source[i] === '*' && source[i + 1] === '/')) {
        out.push(source[i] === '\n' ? '\n' : ' ');
        i += 1;
      }
      if (i < n) {
        out.push(' ', ' ');
        i += 2;
      }
      continue;
    }
    if (ch === '"' || ch === '\'' || ch === '`') quote = ch;
    out.push(ch);
    i += 1;
  }
  return out.join('');
}

function walkFiles(dir, predicate, acc = []) {
  for (const name of readdirSync(dir).sort()) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) walkFiles(full, predicate, acc);
    else if (predicate(name, full)) acc.push(full);
  }
  return acc;
}

function extractReactI18nEntries(commentFreeSource) {
  const entries = [];
  const entryRe = /(?:(["'])((?:\\.|(?!\1).)+)\1|\b([A-Za-z_][A-Za-z0-9_]*)\b)\s*:\s*(["'])((?:\\.|(?!\4).)*)\4/g;
  for (const m of commentFreeSource.matchAll(entryRe)) {
    const key = m[2] ?? m[3];
    const rawValue = m[5];
    const value = rawValue.replace(/\\n/g, '\n').replace(/\\"/g, '"').replace(/\\'/g, '\'').replace(/\\\\/g, '\\');
    entries.push({ key, value, lineNo: lineNumberAt(commentFreeSource, m.index) });
  }
  return entries;
}

function renderI18nLengthEstimate(value) {
  return value.replace(/\$\{[^}]+\}/g, 'XX').replace(/\{[^}]+\}/g, 'XX').trim().length;
}

function lineNumberAt(text, offset) {
  let line = 1;
  for (let i = 0; i < offset; i++) {
    if (text.charCodeAt(i) === 10) line++;
  }
  return line;
}

function renderLengthEstimate(literal) {
  return literal.replace(/\$\{[^}]+\}/g, 'XX').trim().length;
}

function checkForbidden(relPath, lineNo, value, violations, scopeCtx) {
  if (WEB_LITERAL_WHITELIST.has(`${relPath}:${value}`)) return;
  if (isAllowedScopedWebYubai(relPath, value, scopeCtx)) return;
  for (const term of FORBIDDEN_SUBSTRINGS) {
    if (value.includes(term)) {
      violations.push(`${relPath}:${lineNo} forbidden "${term}": ${value.slice(0, 80)}`);
    }
  }
  if (value.includes('色带') && !value.includes('特殊色带（不剪切）')) {
    violations.push(`${relPath}:${lineNo} forbidden "色带": ${value.slice(0, 80)}`);
  }
  const coverMatch = value.match(COVER_STATUS_PHRASE_RE);
  if (coverMatch) {
    violations.push(`${relPath}:${lineNo} forbidden cover phrase "${coverMatch[0]}": ${value.slice(0, 80)}`);
  }
  const wordMatch = value.match(FORBIDDEN_WORD_RE);
  if (wordMatch) {
    violations.push(`${relPath}:${lineNo} forbidden "${wordMatch[0]}": ${value.slice(0, 80)}`);
  }
  if (/[\u4e00-\u9fff]/.test(value)) {
    if (value.includes('！')) {
      violations.push(`${relPath}:${lineNo} forbidden exclamation mark "！": ${value.slice(0, 80)}`);
    }
    if (value.endsWith('。')) {
      violations.push(`${relPath}:${lineNo} trailing period "。": ${value.slice(0, 80)}`);
    }
  }
}

function scanWebSource(rel, rawSource) {
  const violations = [];
  const cleaned = stripComments(rawSource);
  const lines = cleaned.split('\n');
  for (let i = 0; i < lines.length; i++) {
    const code = lines[i].replace(/\/\/.*$/, '');
    for (const m of code.matchAll(/(['"`])((?:\\.|(?!\1).)*)\1/g)) {
      checkForbidden(rel, i + 1, m[2], violations, { lineCode: code, cleanedSource: cleaned });
    }
  }
  return violations;
}

test('web/*.js and web/index.html string literals obey site-wide wording rules', () => {
  const files = readdirSync(WEB_DIR)
    .filter((name) => name.endsWith('.js') || name === 'index.html')
    .sort()
    .map((name) => join(WEB_DIR, name));

  const violations = [];
  for (const file of files) {
    const rel = relative(ROOT, file);
    violations.push(...scanWebSource(rel, readFileSync(file, 'utf8')));
  }
  assert.deepEqual(violations, []);
});

test('web/*.js and web/index.html tooltips, toasts, info popovers, and confirm boxes stay concise', () => {
  const files = readdirSync(WEB_DIR)
    .filter((name) => name.endsWith('.js') || name === 'index.html')
    .sort()
    .map((name) => join(WEB_DIR, name));

  const violations = [];
  for (const file of files) {
    const rel = relative(ROOT, file);
    const cleaned = stripComments(readFileSync(file, 'utf8'));

    // tip(...), toast(...), info(...)
    for (const m of cleaned.matchAll(/\b(tip|toast|info)\(\s*(['"`])((?:\\.|(?!\2).)*)\2/g)) {
      const fn = m[1];
      const val = m[3];
      if (fn === 'info' && WEB_INFO_LENGTH_WHITELIST.has(`${rel}:${val}`)) continue;
      if (fn === 'info' && val.includes('${')) continue;
      const len = renderLengthEstimate(val);
      const maxLen = fn === 'tip' ? 16 : 20;
      if (len > maxLen) {
        violations.push(`${rel}:${lineNumberAt(cleaned, m.index)} ${fn} too long (${len} > ${maxLen}): ${val}`);
      }
    }

    // Static data-tip="..." attributes (skip dynamic template expressions)
    for (const m of cleaned.matchAll(/\bdata-tip="([^"]+)"/g)) {
      const val = m[1];
      if (val.includes('${')) continue;
      if (val.length > 12) {
        violations.push(`${rel}:${lineNumberAt(cleaned, m.index)} data-tip too long (${val.length} > 12): ${val}`);
      }
    }

    // confirmBox({ title, message }) object-style messages
    for (const m of cleaned.matchAll(/\bconfirmBox\(\s*\{[\s\S]{0,240}?\bmessage:\s*(['"`])((?:\\.|(?!\1).)*)\1/g)) {
      const val = m[2];
      const len = renderLengthEstimate(val);
      if (len > 20) {
        violations.push(`${rel}:${lineNumberAt(cleaned, m.index)} confirmBox.message too long (${len} > 20): ${val}`);
      }
    }

    // confirmBox(title, body) positional messages
    for (const m of cleaned.matchAll(/\bconfirmBox\(\s*[^,{]+,\s*(['"`])((?:\\.|(?!\1).)*)\1/g)) {
      const val = m[2];
      const len = renderLengthEstimate(val);
      if (len > 20) {
        violations.push(`${rel}:${lineNumberAt(cleaned, m.index)} confirmBox body too long (${len} > 20): ${val}`);
      }
    }
  }
  assert.deepEqual(violations, []);
});

const BACKEND_USER_FILES = [
  'src/auth.rs',
  'src/error.rs',
  'src/error_meta.rs',
  'src/scheduling.rs',
  'src/store_recovery.rs',
  'src/store_recovery_exec.rs',
  'src/label_types/catalog.rs',
  'src/editor_store_objects.rs',
  'src/editor_store_unified_barcode.rs',
  'src/print_profiles.rs',
  'src/print_profiles_brother.rs',
  'src/print_profiles_epson.rs',
  'src/print_profiles_epson_capabilities.rs',
  'src/print_profiles_fbpl.rs',
  'src/print_profiles_ql.rs',
  'src/print_profiles_tdrj.rs',
  'src/print_profiles_tdrj_media.rs',
  'src/print_profiles_vc500w.rs',
  'src/print_automation.rs',
  'src/print_automation_brother.rs',
  'src/print_automation_ql_fbpl.rs',
  'src/print_automation_tdrj.rs',
  'src/print_automation_vc500w.rs',
  'src/protocol/epson.rs',
  'src/protocol/device_state.rs',
  'src/worker_probe.rs',
  'src/worker_remote.rs',
  'src/models/brother_catalog.rs',
  'src/models/brother_ql2_catalog.rs',
  'src/models/brother_vc500w_catalog.rs',
];

const BACKEND_FORBIDDEN = [
  'MiB',
  'KiB',
  'LP_PUBLIC_ORIGIN',
  '介质',
  '作业',
  '移除',
  '本机代理',
  '本地代理',
  '暂无',
  '待实机验证',
  '条码尺寸单位',
  '余白',
  '留白',
  'Flexible ID',
  'Premium',
  'DK-2251',
  'DK-2205',
  'Brother FBPL',
  'Brother TD/RJ',
  'Brother QL 不支持',
  'Brother QL 按',
];

const AGENT_CLI_FORBIDDEN = [
  'MiB',
  'KiB',
  'LP_PUBLIC_ORIGIN',
  '介质',
  '纸带',
  '胶带',
  '纸卷',
  '作业',
  '移除',
  '本机代理',
  '本地代理',
  '待实机验证',
  '条码尺寸单位',
];

function scanRustUserStrings(rel, rawSource, forbiddenTerms, { checkNormal = false, checkCoverPhrases = true } = {}) {
  const violations = [];
  const testIdx = rawSource.indexOf('#[cfg(test)]');
  const text = testIdx !== -1 ? rawSource.slice(0, testIdx) : rawSource;
  const lines = text.split('\n');
  let currentFn = null;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const fnMatch = line.match(/^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)\b/);
    if (fnMatch) currentFn = fnMatch[1];
    else if (line.startsWith('}')) currentFn = null;
    const trimmed = line.trim();
    if (trimmed.startsWith('//')) continue;
    for (const m of line.matchAll(/"((?:\\.|[^"\\])*)"/g)) {
      const val = m[1];
      if (!/[\u4e00-\u9fff]/.test(val) && !(checkNormal && val === 'Normal')) continue;
      if (isAllowedScopedBackendYubai(rel, val, currentFn, line)) continue;
      if (checkNormal && val === 'Normal') {
        violations.push(`${rel}:${i + 1} forbidden "Normal": ${val}`);
        continue;
      }
      for (const term of forbiddenTerms) {
        if (val.includes(term)) {
          violations.push(`${rel}:${i + 1} forbidden "${term}": ${val.slice(0, 80)}`);
        }
      }
      if (checkCoverPhrases) {
        const coverMatch = val.match(COVER_STATUS_PHRASE_RE);
        if (coverMatch) {
          violations.push(`${rel}:${i + 1} forbidden cover phrase "${coverMatch[0]}": ${val.slice(0, 80)}`);
        }
      }
    }
  }
  return violations;
}

test('key backend user-facing Rust files stay free of retired display terms', () => {
  const violations = [];
  for (const rel of BACKEND_USER_FILES) {
    violations.push(...scanRustUserStrings(rel, readFileSync(join(ROOT, rel), 'utf8'), BACKEND_FORBIDDEN, { checkNormal: true }));
  }
  assert.deepEqual(violations, []);
});

test('frontend/color-editor/src/i18n/*.ts dictionaries obey site-wide wording rules', () => {
  const dictFiles = readdirSync(REACT_I18N_DIR)
    .filter((name) => name.endsWith('.ts') && !name.endsWith('.test.ts') && name !== 'index.ts')
    .sort()
    .map((name) => join(REACT_I18N_DIR, name));

  assert.ok(
    dictFiles.some((file) => file.endsWith(`${join('i18n', 'zh-CN.ts')}`)),
    'expected frontend/color-editor/src/i18n/zh-CN.ts to be scanned',
  );

  const violations = [];
  let zhCnEntryCount = 0;

  for (const file of dictFiles) {
    const rel = relative(ROOT, file);
    const cleaned = stripJsCommentsPreserveLines(readFileSync(file, 'utf8'));
    const entries = extractReactI18nEntries(cleaned);
    if (rel.endsWith('zh-CN.ts')) zhCnEntryCount = entries.length;

    for (const { key, value, lineNo } of entries) {
      if (REACT_I18N_WHITELIST.has(`${rel}:${key}`)) continue;

      checkForbidden(rel, lineNo, value, violations);
      for (const term of REACT_EXTRA_FORBIDDEN_SUBSTRINGS) {
        if (value.includes(term)) {
          violations.push(`${rel}:${lineNo} [${key}] forbidden "${term}": ${value}`);
        }
      }
      if (value.includes('!')) {
        violations.push(`${rel}:${lineNo} [${key}] forbidden exclamation mark "!": ${value}`);
      }
      if (!/[\u4e00-\u9fff]/.test(value) && value.endsWith('。')) {
        violations.push(`${rel}:${lineNo} [${key}] trailing period "。": ${value}`);
      }
      const len = renderI18nLengthEstimate(value);
      if (len > 20) {
        violations.push(`${rel}:${lineNo} [${key}] wording too long (${len} > 20): ${value}`);
      }
      if (
        (key.startsWith('host.error.') || key.startsWith('host.toast.') || key.startsWith('print.warn.')) &&
        /\b(?:MiB|KiB|MB|KB)\b/i.test(value)
      ) {
        violations.push(`${rel}:${lineNo} [${key}] exposes size unit: ${value}`);
      }
    }
  }

  assert.ok(zhCnEntryCount >= 100, `expected >= 100 entries parsed from zh-CN.ts, got ${zhCnEntryCount}`);
  assert.deepEqual(violations, []);
});

test('frontend/color-editor/src/**/*.tsx keeps CJK copy inside i18n dictionaries', () => {
  const tsxFiles = walkFiles(REACT_SRC_DIR, (name) => name.endsWith('.tsx') && !name.endsWith('.test.tsx'));
  assert.ok(tsxFiles.length > 0, 'expected TSX components under frontend/color-editor/src');

  const violations = [];
  for (const file of tsxFiles) {
    const rel = relative(ROOT, file);
    const cleaned = stripJsCommentsPreserveLines(readFileSync(file, 'utf8'));
    const lines = cleaned.split('\n');
    for (let i = 0; i < lines.length; i += 1) {
      if (/[\u4e00-\u9fff]/.test(lines[i])) {
        violations.push(`${rel}:${i + 1} hardcoded CJK literal outside i18n: ${lines[i].trim().slice(0, 80)}`);
      }
    }
  }
  assert.deepEqual(violations, []);
});

test('frontend/color-editor/src/i18n/unified-*.ts enforce unified terminology and official vendor names (V-08/V-17)', () => {
  const unifiedFiles = readdirSync(REACT_I18N_DIR)
    .filter((name) => name.startsWith('unified-') && name.endsWith('.ts') && !name.endsWith('.test.ts'))
    .sort()
    .map((name) => join(REACT_I18N_DIR, name));

  const retiredTerms = [
    '导出图片',
    '导出模板',
    '自动检测',
    '镜像输出',
    '镜像出纸',
    '反序输出',
    '自动配置',
    '分片拼接',
    '拼接分片',
    '分片选区',
    '断切恢复',
    '断切续打与恢复',
    '特殊耗材不切',
    '半切异常检测',
    '色偏微调',
    '批量填列',
    '黑红双色',
    '全彩',
    '单色',
  ];

  const violations = [];
  const allEntries = new Map();
  for (const file of unifiedFiles) {
    const rel = relative(ROOT, file);
    const cleaned = stripJsCommentsPreserveLines(readFileSync(file, 'utf8'));
    for (const { key, value, lineNo } of extractReactI18nEntries(cleaned)) {
      allEntries.set(key, value);
      for (const retired of retiredTerms) {
        if (value.includes(retired)) {
          violations.push(`${rel}:${lineNo} [${key}] retired variant "${retired}": ${value}`);
        }
      }
    }
  }

  assert.equal(allEntries.get('uPrint.cut.specialNoCut'), '特殊色带（不剪切）');
  assert.equal(allEntries.get('uPrint.cut.halfErrDetect'), '半切异常（全切检测）');
  assert.equal(allEntries.get('uInsp.print.pagesCount'), '预计 {count} 张');
  assert.deepEqual(violations, []);
});

test('V-17: web/*.js and web/index.html enforce unified standard terminology', () => {
  const retiredWebTerms = [
    '结束后切断标签带',
    '镜像输出',
    '镜像出纸',
    '反序输出',
    '打印参数',
    '匹配耗材设置',
    '分片拼接',
    '任务处理',
    '批量填列',
    '批量序列填充',
    '批量序列填列',
    '黑红双色',
    '单色打印',
    '全彩连续卷',
    '全彩设备',
    '全彩机型',
    '全彩请用',
  ];
  const files = readdirSync(WEB_DIR)
    .filter((name) => name.endsWith('.js') || name === 'index.html')
    .sort()
    .map((name) => join(WEB_DIR, name));

  const violations = [];
  for (const file of files) {
    const rel = relative(ROOT, file);
    const cleaned = stripJsCommentsPreserveLines(readFileSync(file, 'utf8'));
    const lines = cleaned.split('\n');
    for (let i = 0; i < lines.length; i++) {
      for (const term of retiredWebTerms) {
        if (lines[i].includes(term)) {
          violations.push(`${rel}:${i + 1} retired term "${term}": ${lines[i].trim().slice(0, 80)}`);
        }
      }
    }
  }
  assert.deepEqual(violations, []);

  // Verify standardized terms appear in their canonical native locations
  const printSettings = readFileSync(join(WEB_DIR, 'print-settings.js'), 'utf8');
  assert.match(printSettings, /<h3>打印设置/);
  assert.match(printSettings, /text:\s*'匹配耗材'/);
  assert.match(printSettings, /结束后切断<\/span>/);
  assert.match(printSettings, /flag\('mirror',\s*'镜像打印'\)/);
  assert.match(printSettings, /flag\('reverse_order',\s*'逆序打印'\)/);
  const brotherSettings = readFileSync(join(WEB_DIR, 'print-settings-brother.js'), 'utf8');
  assert.match(brotherSettings, /flag\('mirror',\s*'镜像打印'\)/);
  assert.match(brotherSettings, /flag\('reverse_order',\s*'逆序打印'\)/);
  assert.match(readFileSync(join(WEB_DIR, 'job-recovery.js'), 'utf8'), /<h2>断切续打<\/h2>/);
  assert.match(readFileSync(join(WEB_DIR, 'supply-select.js'), 'utf8'), /label:\s*'自动'/);
  assert.match(readFileSync(join(WEB_DIR, 'editor-shapes.js'), 'utf8'), /label:\s*'点线'/);
});

test('W1: backend status, notice-detail, and agent CLI modules unify cover and status wording to 舱盖', () => {
  const statusTargets = [
    'src/protocol/epson_status.rs',
    'src/protocol/epson_status_decode.rs',
    'src/protocol/epson_options.rs',
    'src/protocol/brother.rs',
    'src/protocol/brother_status.rs',
    'src/protocol/brother_status_table.rs',
    'src/protocol/brother_status_tube.rs',
    'src/protocol/brother_options.rs',
    'src/protocol/brother_ql_status.rs',
    'src/protocol/brother_ql_status_eval.rs',
    'src/protocol/brother_ql2_status.rs',
    'src/protocol/brother_ql2_status_types.rs',
    'src/protocol/brother_tdrj_status.rs',
    'src/protocol/brother_tdrj_status_tables.rs',
    'src/protocol/brother_tdrj_link.rs',
    'src/protocol/brother_fbpl_status.rs',
    'src/protocol/brother_vc500w_status.rs',
    'src/protocol/printer_mib.rs',
    'src/print_profiles_epson_capabilities.rs',
    'src/print_automation.rs',
    'src/error.rs',
    'src/error_meta.rs',
    'src/worker_probe.rs',
    'src/worker_remote.rs',
    'crates/lp-agent-proto/src/status.rs',
    'crates/lp-agent-proto/src/status_fbpl.rs',
    'crates/lp-agent-proto/src/status_vc500w.rs',
    'crates/lp-agent/src/session/brother.rs',
    'crates/lp-agent/src/session/brother_ql.rs',
    'crates/lp-agent/src/session/brother_ql2.rs',
    'crates/lp-agent/src/session/brother_tdrj.rs',
    'crates/lp-agent/src/session/wifi_brother_snmp.rs',
  ];
  const agentCliFiles = walkFiles(
    join(ROOT, 'crates', 'lp-agent', 'src', 'cli'),
    (name) => name.endsWith('.rs') && !name.includes('test') && !name.startsWith('mock_'),
  ).map((full) => relative(ROOT, full));
  assert.ok(agentCliFiles.length >= 5, `expected agent CLI modules to be scanned, got ${agentCliFiles.length}`);

  const retiredStatusTerms = [
    '卷带器',
    '打印头未合紧',
    '套管色带',
    '切刀卡住',
    '降温中',
    '降温完成',
    '打印头降温',
    '设备冷却中',
    '设备正忙',
  ];
  const violations = [];
  for (const rel of statusTargets) {
    violations.push(...scanRustUserStrings(rel, readFileSync(join(ROOT, rel), 'utf8'), retiredStatusTerms));
  }
  for (const rel of agentCliFiles) {
    violations.push(
      ...scanRustUserStrings(rel, readFileSync(join(ROOT, rel), 'utf8'), [
        ...retiredStatusTerms,
        ...AGENT_CLI_FORBIDDEN,
      ]),
    );
  }
  for (const rel of [
    'frontend/color-editor/src/ui/notice-details.ts',
    'frontend/color-editor/src/features/layouts/layout-catalog.ts',
    'frontend/color-editor/src/features/layouts/special-shape-specs.ts',
  ]) {
    const cleaned = stripJsCommentsPreserveLines(readFileSync(join(ROOT, rel), 'utf8'));
    const lines = cleaned.split('\n');
    for (let i = 0; i < lines.length; i++) {
      for (const m of lines[i].matchAll(/(['"`])((?:\\.|(?!\1).)*)\1/g)) {
        const val = m[2];
        const coverMatch = val.match(COVER_STATUS_PHRASE_RE);
        if (coverMatch) violations.push(`${rel}:${i + 1} forbidden cover phrase "${coverMatch[0]}": ${val.slice(0, 80)}`);
        if (val.includes('条码尺寸单位')) violations.push(`${rel}:${i + 1} forbidden "条码尺寸单位": ${val.slice(0, 80)}`);
      }
    }
  }
  assert.deepEqual(violations, []);
});

test('W2: guard rejects injected retired cover/barcode phrases across Epson, agent CLI, and UI while preserving valid exceptions', () => {
  // 1. Injected "盖板未关" and "盖子未关" fail in Epson status AND agent CLI setup modules
  assert.ok(
    scanRustUserStrings('src/protocol/epson_status.rs', 'const MSG: &str = "盖板未关";', []).length > 0,
    'guard must reject 盖板未关 in Epson status',
  );
  assert.ok(
    scanRustUserStrings('src/protocol/epson_status.rs', 'const MSG: &str = "盖子未关";', []).length > 0,
    'guard must reject 盖子未关 in Epson status',
  );
  assert.ok(
    scanRustUserStrings('crates/lp-agent/src/cli/setup_prompt.rs', 'println!("盖板未关，请合上盖子");', AGENT_CLI_FORBIDDEN).length > 0,
    'guard must reject cover phrases in agent CLI',
  );
  assert.ok(
    scanRustUserStrings('crates/lp-agent/src/cli/setup.rs', 'println!("正在连接本机代理");', AGENT_CLI_FORBIDDEN).length > 0,
    'guard must reject 本机代理 in agent CLI',
  );
  assert.ok(
    scanRustUserStrings('src/editor_store_unified_barcode.rs', 'bail!("条码尺寸单位无效");', BACKEND_FORBIDDEN).length > 0,
    'guard must reject 条码尺寸单位 in backend validator',
  );

  // 2. UI checkForbidden rejects injected cover phrases and 条码尺寸单位
  const uiBad = [];
  checkForbidden('web/notice-details.js', 1, '打印机盖子未关，请合上盖子', uiBad);
  checkForbidden('web/editor-barcode.js', 299, '条码尺寸单位无效', uiBad);
  assert.ok(uiBad.some((v) => v.includes('盖子未关')));
  assert.ok(uiBad.some((v) => v.includes('条码尺寸单位')));

  // 3. Legitimate exceptions pass: sticker color slot lid: "盖子", plus unrelated 覆盖/盖章/屏蔽盖
  const uiOk = [];
  for (const safe of ['盖子', '覆盖', '盖章', '屏蔽盖', '舱盖未关']) {
    checkForbidden('frontend/color-editor/src/i18n/asset-labels.ts', 101, safe, uiOk);
  }
  assert.deepEqual(uiOk, [], 'valid non-cover terms and sticker lid slot must not trigger guard');

  // 4. Epson-exclusive "余白" is scoped to Epson branch/key only; generic FIELD_LABELS or non-Epson branches MUST fail
  const genericYubaiUi = [];
  checkForbidden('web/editor-page-units.js', 256, '余白', genericYubaiUi);
  checkForbidden('frontend/color-editor/src/i18n/unified-p3-3.ts', 61, '余白', genericYubaiUi);
  assert.equal(genericYubaiUi.length, 2, 'non-whitelisted 余白 in shared UI must fail guard');
  const rulesSrc = readFileSync(join(WEB_DIR, 'print-settings-rules.js'), 'utf8');
  const mutatedFieldLabel = rulesSrc.replace("margin_mm: '设备边距'", "margin_mm: '余白'");
  assert.notEqual(mutatedFieldLabel, rulesSrc, 'FIELD_LABELS.margin_mm must exist in print-settings-rules.js');
  assert.ok(
    scanWebSource('web/print-settings-rules.js', mutatedFieldLabel).some((v) => v.includes('余白')),
    'changing generic FIELD_LABELS.margin_mm to 余白 must fail guard',
  );
  const leakedToBrother = rulesSrc.replace("adapter === 'epson_labelworks'", "adapter === 'brother_raster'");
  assert.ok(
    scanWebSource('web/print-settings-rules.js', leakedToBrother).some((v) => v.includes('余白')),
    'widening EPSON_FIELD_LABELS gate beyond epson_labelworks must fail guard',
  );
  assert.ok(
    scanRustUserStrings('src/print_profiles_brother.rs', 'bail!("余白请在布局中设置");', BACKEND_FORBIDDEN).length > 0,
    'non-whitelisted 余白 in Brother backend must fail guard',
  );
  assert.ok(
    scanRustUserStrings('src/print_automation.rs', 'fn select_material() {\n    let _ = "余白请在布局中设置";\n}\n', BACKEND_FORBIDDEN).length > 0,
    '余白 outside epson_rules in shared print_automation.rs must fail guard',
  );
  assert.deepEqual(
    scanRustUserStrings('src/print_automation.rs', 'fn epson_rules() {\n    let _ = "余白请在布局中设置";\n}\n', BACKEND_FORBIDDEN),
    [],
    'scoped epson_rules 余白 passes backend guard',
  );
  assert.deepEqual(
    scanRustUserStrings('src/print_profiles_epson.rs', 'pub fn epson_options() {\n    ensure!(ok, "余白请在布局中设置");\n}\n', BACKEND_FORBIDDEN),
    [],
    'scoped Epson-exclusive 余白 string passes backend guard',
  );
});
