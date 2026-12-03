import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  extractUnifiedAssetReferences,
  validateUnifiedDocument,
} from '../../../frontend/color-editor/src/model/index.ts';
import {
  REGEN_COMMAND,
  V3_FIXTURE_DIR,
  checkV3Fixtures,
} from './generate-v3-fixtures.mjs';

const FIXTURE_DIR = path.dirname(fileURLToPath(import.meta.url));
const V3_INVALID_DIR = path.join(FIXTURE_DIR, 'v3-invalid');

function listJsonFiles(rootDir, prefix = '') {
  const out = [];
  for (const dirent of fs.readdirSync(rootDir, { withFileTypes: true })) {
    const rel = prefix ? `${prefix}/${dirent.name}` : dirent.name;
    const abs = path.join(rootDir, dirent.name);
    if (dirent.isDirectory()) out.push(...listJsonFiles(abs, rel));
    else if (dirent.isFile() && dirent.name.endsWith('.json')) out.push(rel);
  }
  return out.sort();
}

test('v3 contract fixtures match generate-v3-fixtures.mjs output byte-for-byte', () => {
  const res = checkV3Fixtures(V3_FIXTURE_DIR);
  assert.equal(
    res.ok,
    true,
    `Committed v3 fixtures drifted from generator. Re-run: ${REGEN_COMMAND}\n` +
      JSON.stringify({ missing: res.missing, changed: res.changed, extra: res.extra }),
  );
});

test('all v3 contract fixtures pass frontend validation and cover all sources and downgrades', () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(V3_FIXTURE_DIR, 'manifest.json'), 'utf8'));
  assert.equal(manifest.schema_version, 3);
  assert.equal(manifest.fixtures.length, manifest.count);

  const byKind = new Map();
  const byTransform = new Map();
  let assetFixtureCount = 0;

  for (const entry of manifest.fixtures) {
    const doc = JSON.parse(fs.readFileSync(path.join(V3_FIXTURE_DIR, entry.file), 'utf8'));
    const res = validateUnifiedDocument(doc);
    assert.deepEqual(res.issues, [], `Fixture ${entry.file} failed frontend validation`);
    assert.deepEqual(extractUnifiedAssetReferences(doc), entry.asset_references);
    if (entry.asset_references.length > 0) assetFixtureCount++;
    byKind.set(entry.source_kind, (byKind.get(entry.source_kind) ?? 0) + 1);
    byTransform.set(entry.transform, (byTransform.get(entry.transform) ?? 0) + 1);
  }

  assert.equal(byKind.get('golden_v1'), 18);
  assert.equal(byKind.get('builtin_mono_template'), 52);
  assert.ok((byKind.get('golden_v2') ?? 0) >= 10);
  assert.ok((byKind.get('builtin_color_template') ?? 0) >= 12);
  assert.ok((byKind.get('synthetic_v3') ?? 0) >= 5);
  for (const transform of [
    'migrate_v1',
    'direct',
    'convert_to_bicolor_black_red',
    'remove_to_bicolor_black_red',
    'convert_to_monochrome',
    'remove_to_monochrome',
  ]) {
    assert.ok((byTransform.get(transform) ?? 0) > 0, `missing transform coverage: ${transform}`);
  }
  assert.ok(assetFixtureCount >= 10, 'expected multiple fixtures exercising external asset_references');
});

test('all v3-invalid fixtures are indexed and rejected by frontend validator', () => {
  const manifest = JSON.parse(fs.readFileSync(path.join(V3_INVALID_DIR, 'manifest.json'), 'utf8'));
  assert.equal(manifest.fixtures.length, manifest.count);
  assert.ok(manifest.count >= 40);

  const diskFiles = listJsonFiles(V3_INVALID_DIR).filter((f) => f !== 'manifest.json');
  const manifestFiles = manifest.fixtures.map((f) => f.file).sort();
  assert.deepEqual(diskFiles, manifestFiles);

  for (const entry of manifest.fixtures) {
    const payload = JSON.parse(fs.readFileSync(path.join(V3_INVALID_DIR, entry.file), 'utf8'));
    const res = validateUnifiedDocument(payload);
    assert.equal(res.valid, false, `Invalid fixture ${entry.file} unexpectedly passed`);
    const codes = new Set(res.issues.map((i) => i.code));
    for (const expected of entry.expected_frontend_codes) {
      assert.ok(
        codes.has(expected),
        `Invalid fixture ${entry.file} missing code ${expected}; got ${JSON.stringify([...codes])}`,
      );
    }
  }
});
