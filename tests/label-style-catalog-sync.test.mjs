import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { UNIFIED_TEMPLATE_MEDIA_KINDS } from '../frontend/color-editor/src/assets/unified-templates/types.ts';
import { SPECIAL_SHAPE_LAYOUT_STYLES } from '../frontend/color-editor/src/features/layouts/special-shape-specs.ts';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function readRepoFile(relPath) {
  return fs.readFileSync(new URL(`../${relPath}`, import.meta.url), 'utf8');
}

/** Parses all StyleEntry definitions from Rust `src/label_types/catalog.rs`. */
function parseBackendCatalog() {
  const src = readRepoFile('src/label_types/catalog.rs');
  const kindConsts = new Map();
  for (const m of src.matchAll(/const\s+(K_[A-Z0-9_]+):\s*&\[&str\]\s*=\s*&\[([\s\S]*?)\];/g)) {
    kindConsts.set(m[1], [...m[2].matchAll(/"([^"]+)"/g)].map((x) => x[1]));
  }

  const stylesSection = src.split('const STYLES: &[StyleEntry] = &[')[1];
  assert.ok(stylesSection, 'STYLES slice exists in src/label_types/catalog.rs');

  const entries = [];
  for (const blk of stylesSection.split('StyleEntry {').slice(1)) {
    const strField = (key) => {
      const m = blk.match(new RegExp(`\\b${key}:\\s*"([^"]*)"`));
      return m ? m[1] : null;
    };
    const numField = (key) => {
      const m = blk.match(new RegExp(`\\b${key}:\\s*([0-9.]+)`));
      return m ? Number(m[1]) : null;
    };
    const reqMatch = blk.match(/\brequires:\s*(None|Some\("([^"]*)"\))/);
    const requires = reqMatch?.[2] ?? null;

    const compatMatch = blk.match(/compat:\s*compat\(([^,]+),\s*([^,]+),\s*(K_[A-Z0-9_]+)\)/);
    assert.ok(compatMatch, `compat parsed for ${strField('id')}`);
    const optNum = (raw) => {
      const m = raw.match(/Some\(([0-9.]+)\)/);
      return m ? Number(m[1]) : null;
    };
    const minW = optNum(compatMatch[1]);
    const maxW = optNum(compatMatch[2]);
    const mediaKinds = kindConsts.get(compatMatch[3]);
    assert.ok(Array.isArray(mediaKinds), `media_kinds constant ${compatMatch[3]} defined`);
    const compatibility = {
      ...(minW !== null ? { min_width_mm: minW } : {}),
      ...(maxW !== null ? { max_width_mm: maxW } : {}),
      media_kinds: [...mediaKinds],
    };

    const official = {};
    for (const vendor of ['brother', 'epson']) {
      const vm = blk.match(new RegExp(`\\b${vendor}:\\s*(None|official\\(\\s*"([^"]+)",\\s*"([^"]+)")`));
      if (vm && vm[1] !== 'None') {
        official[vendor] = { name: vm[2], name_en: vm[3] };
      }
    }

    entries.push({
      id: strField('id'),
      name: strField('name'),
      category: strField('category'),
      description: strField('description'),
      width_mm: numField('width_mm'),
      height_mm: numField('height_mm'),
      layout: strField('layout'),
      origin: strField('origin'),
      official: Object.keys(official).length > 0 ? official : null,
      requires,
      compatibility,
    });
  }
  return entries;
}

/** Parses `DEFAULT_LAYOUT_COMPAT` from `layout-media-compat.ts`. */
function parseFrontendDefaultCompat() {
  const src = readRepoFile('frontend/color-editor/src/features/layouts/layout-media-compat.ts');
  const lists = new Map([
    ['ALL_MEDIA', [...UNIFIED_TEMPLATE_MEDIA_KINDS]],
    ['CONTINUOUS_MEDIA', [...UNIFIED_TEMPLATE_MEDIA_KINDS]],
  ]);
  for (const m of src.matchAll(/const\s+([A-Z_]+_MEDIA)\s*=\s*\[([\s\S]*?)\]/g)) {
    lists.set(m[1], [...m[2].matchAll(/"([^"]+)"/g)].map((x) => x[1]));
  }
  const compatSection = src.split('export const DEFAULT_LAYOUT_COMPAT')[1]?.split('...Object.fromEntries')[0];
  assert.ok(compatSection, 'DEFAULT_LAYOUT_COMPAT section exists');

  const out = new Map();
  for (const m of compatSection.matchAll(/\b([a-z0-9_]+):\s*\{([^}]*)\}/g)) {
    const [, id, body] = m;
    const minM = body.match(/\bmin_width_mm:\s*([0-9.]+)/);
    const maxM = body.match(/\bmax_width_mm:\s*([0-9.]+)/);
    const kindsM = body.match(/\bmedia_kinds:\s*([A-Z_]+)/);
    assert.ok(kindsM && lists.has(kindsM[1]), `media_kinds list resolved for ${id}`);
    out.set(id, {
      ...(minM ? { min_width_mm: Number(minM[1]) } : {}),
      ...(maxM ? { max_width_mm: Number(maxM[1]) } : {}),
      media_kinds: [...lists.get(kindsM[1])],
    });
  }
  return out;
}

/** Parses the frontend offline fallback catalog (`layout-catalog.ts` + `special-shape-specs.ts`). */
function parseFrontendBuiltinCatalog() {
  const src = readRepoFile('frontend/color-editor/src/features/layouts/layout-catalog.ts');
  const compatMap = parseFrontendDefaultCompat();
  const start = src.indexOf('export const BUILTIN_LAYOUT_STYLES');
  assert.ok(start >= 0, 'BUILTIN_LAYOUT_STYLES exists');
  const arrayBody = src.slice(start);
  const spreadIdx = arrayBody.indexOf('...SPECIAL_SHAPE_LAYOUT_STYLES');
  assert.ok(spreadIdx > 0, 'BUILTIN_LAYOUT_STYLES spreads SPECIAL_SHAPE_LAYOUT_STYLES');
  const baseBody = arrayBody.slice(arrayBody.indexOf('['), spreadIdx);

  const entries = [];
  for (const blk of baseBody.split('\n  {\n').slice(1)) {
    const strField = (key) => {
      const m = blk.match(new RegExp(`\\b${key}:\\s*"([^"]*)"`));
      return m ? m[1] : null;
    };
    const numField = (key) => {
      const m = blk.match(new RegExp(`\\b${key}:\\s*([0-9.]+)`));
      return m ? Number(m[1]) : null;
    };
    const id = strField('id');
    assert.ok(id, 'parsed frontend style id');
    const official = {};
    for (const vendor of ['brother', 'epson']) {
      const vm = blk.match(new RegExp(`\\b${vendor}:\\s*\\{\\s*name:\\s*"([^"]+)",\\s*name_en:\\s*"([^"]+)"`));
      if (vm) official[vendor] = { name: vm[1], name_en: vm[2] };
    }
    const compat = compatMap.get(id);
    assert.ok(compat, `DEFAULT_LAYOUT_COMPAT entry exists for ${id}`);
    entries.push({
      id,
      name: strField('name'),
      category: strField('category'),
      description: strField('description'),
      width_mm: numField('width_mm'),
      height_mm: numField('height_mm'),
      layout: strField('layout'),
      origin: strField('origin'),
      official: Object.keys(official).length > 0 ? official : null,
      requires: strField('requires'),
      compatibility: compat,
    });
  }

  for (const s of SPECIAL_SHAPE_LAYOUT_STYLES) {
    const official = {};
    if (s.official?.brother) {
      official.brother = { name: s.official.brother.name, name_en: s.official.brother.name_en };
    }
    if (s.official?.epson) {
      official.epson = { name: s.official.epson.name, name_en: s.official.epson.name_en };
    }
    const compat = s.compatibility ?? { media_kinds: [] };
    entries.push({
      id: s.id,
      name: s.name,
      category: s.category,
      description: s.description,
      width_mm: s.width_mm,
      height_mm: s.height_mm,
      layout: s.layout,
      origin: s.origin,
      official: Object.keys(official).length > 0 ? official : null,
      requires: s.requires ?? null,
      compatibility: {
        ...(compat.min_width_mm !== undefined ? { min_width_mm: compat.min_width_mm } : {}),
        ...(compat.max_width_mm !== undefined ? { max_width_mm: compat.max_width_mm } : {}),
        media_kinds: [...(compat.media_kinds ?? [])],
      },
    });
  }
  return entries;
}

test('前端内置版式目录与后端目录逐项一致，防止两边再次漂移', () => {
  const backend = parseBackendCatalog();
  const frontend = parseFrontendBuiltinCatalog();

  assert.equal(backend.length, 30, 'backend catalog has 30 styles');
  assert.equal(frontend.length, 30, 'frontend fallback catalog has 30 styles');
  assert.deepEqual(
    frontend.map((s) => s.id),
    backend.map((s) => s.id),
    'style id list and order match',
  );

  const backendById = new Map(backend.map((s) => [s.id, s]));
  for (const fe of frontend) {
    const be = backendById.get(fe.id);
    assert.ok(be, `backend has ${fe.id}`);
    assert.equal(fe.name, be.name, `${fe.id} name`);
    assert.equal(fe.category, be.category, `${fe.id} category`);
    assert.equal(fe.width_mm, be.width_mm, `${fe.id} width_mm`);
    assert.equal(fe.height_mm, be.height_mm, `${fe.id} height_mm`);
    assert.equal(fe.description, be.description, `${fe.id} description`);
    assert.equal(fe.requires, be.requires, `${fe.id} requires`);
    assert.equal(fe.layout, be.layout, `${fe.id} layout`);
    assert.equal(fe.origin, be.origin, `${fe.id} origin`);
    assert.deepEqual(fe.official, be.official, `${fe.id} official`);
    assert.deepEqual(fe.compatibility, be.compatibility, `${fe.id} compatibility`);
  }
});

test('版式目录全部说明文字遵守简洁规矩（<= 15 字，不带毫米尺寸与旧术语）', () => {
  const backend = parseBackendCatalog();
  const bannedTerms = ['自过期', '访客过期签', '中桥', '变色区'];
  const mmPattern = /\d+(?:\.\d+)?\s*(?:×|x|\/)?\s*\d*\s*mm/i;

  for (const entry of backend) {
    const descLen = [...entry.description].length;
    assert.ok(descLen > 0 && descLen <= 15, `${entry.id} description length (${descLen}): ${entry.description}`);
    assert.doesNotMatch(entry.description, mmPattern, `${entry.id} description leaks mm size`);
    if (entry.requires) {
      const reqLen = [...entry.requires].length;
      assert.ok(reqLen <= 20, `${entry.id} requires length (${reqLen}): ${entry.requires}`);
      assert.doesNotMatch(entry.requires, mmPattern, `${entry.id} requires leaks mm size`);
    }
    const text = [entry.name, entry.description, entry.requires ?? ''].join(' ');
    for (const term of bannedTerms) {
      assert.ok(!text.includes(term), `${entry.id} contains banned term "${term}"`);
    }
  }

  const cdStyle = backend.find((entry) => entry.id === 'cd_dvd_label');
  assert.deepEqual(
    cdStyle?.compatibility,
    { media_kinds: ['cd_dvd'] },
    'cd_dvd_label relies on backend center-hole classification (cd_dvd) instead of width >= 50 mm heuristic',
  );
});

function walkProductionFiles(dirAbs, out) {
  for (const ent of fs.readdirSync(dirAbs, { withFileTypes: true })) {
    const abs = path.join(dirAbs, ent.name);
    if (ent.isDirectory()) {
      walkProductionFiles(abs, out);
    } else if (
      /\.(?:ts|tsx|js|mjs|json|html)$/.test(ent.name) &&
      !/\.test\./.test(ent.name) &&
      !/\.spec\./.test(ent.name)
    ) {
      out.push(abs);
    }
  }
}

test('前端、模板与原生页面不再残留旧版异形术语（自过期/访客过期签/中桥/变色区）', () => {
  const bannedTerms = ['自过期', '访客过期签', '中桥', '变色区'];
  const scanDirs = [
    path.join(REPO_ROOT, 'web'),
    path.join(REPO_ROOT, 'frontend', 'color-editor', 'src'),
    path.join(REPO_ROOT, 'tests', 'fixtures', 'unified-editor', 'v3'),
  ];
  const files = [];
  for (const dir of scanDirs) walkProductionFiles(dir, files);

  const hits = [];
  for (const abs of files) {
    const text = fs.readFileSync(abs, 'utf8');
    for (const term of bannedTerms) {
      if (text.includes(term)) {
        hits.push(`${path.relative(REPO_ROOT, abs)} -> ${term}`);
      }
    }
  }
  assert.deepEqual(hits, [], `unexpected legacy special-shape terms: ${hits.join(', ')}`);
});
