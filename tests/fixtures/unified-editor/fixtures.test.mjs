import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  PLANNED_FEATURE_DOMAINS,
  SHARED_MONO_LAYER,
  checkColorEditorDeps,
} from '../../../scripts/check-color-editor-deps.mjs';
import {
  diffRgbaBuffers,
  loadV1GoldenFixtures,
  loadV2GoldenFixtures,
  sha256Hex,
  synthesizeDeterministicBarcodePng,
} from '../../pixel-parity/harness.mjs';
import { FRAME_IDS } from '../../../web/editor-frames.js';
import { OBJECT_NAMES, validateDocument as validateV1Document } from '../../../web/editor-model.js';
import { FILL_PATTERNS, LINE_ENDPOINTS, LINE_STYLES } from '../../../web/editor-shapes.js';
import { SYMBOL_PACKS } from '../../../web/editor-symbols.js';
import { TEXT_BOX_MODE_IDS, TEXT_EFFECT_IDS } from '../../../web/editor-text-layout.js';
import {
  FILTER_PRESETS,
  SHAPE_KINDS,
  TEXT_DECO_STYLES,
  TRIM_SHAPES,
  validateDocument as validateV2Document,
} from '../../../frontend/color-editor/src/model/index.ts';
import {
  FRAMES as V2_FRAMES,
  PATTERNS as V2_PATTERNS,
  STICKERS as V2_STICKERS,
} from '../../../frontend/color-editor/src/assets/catalog.ts';
import { STICKER_CATEGORIES } from '../../../frontend/color-editor/src/assets/types.ts';

const FIXTURE_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(FIXTURE_DIR, '..', '..', '..');

const manifest = JSON.parse(fs.readFileSync(path.join(FIXTURE_DIR, 'manifest.json'), 'utf8'));
const syntheticAssets = JSON.parse(fs.readFileSync(path.join(FIXTURE_DIR, 'synthetic-assets.json'), 'utf8'));

function loadSymbolCatalog() {
  const symbolToPack = new Map();
  for (const pack of SYMBOL_PACKS) {
    const raw = JSON.parse(fs.readFileSync(path.join(REPO_ROOT, 'web', `symbols-${pack}.json`), 'utf8'));
    for (const sym of raw.symbols) {
      symbolToPack.set(sym.id, pack);
    }
  }
  return symbolToPack;
}

test('v1 golden fixtures: 18 valid documents cover every required monochrome capability', () => {
  assert.equal(manifest.v1.length, 18, 'expected exactly 18 v1 golden fixtures');

  const symbolToPack = loadSymbolCatalog();
  const seenIds = new Set();
  const seenObjectTypes = new Set();
  const seenTextEffects = new Set();
  const seenTextModes = new Set();
  const seenFillPatterns = new Set();
  const seenLineStyles = new Set();
  const seenLineCaps = new Set();
  const seenFrameIds = new Set();
  const seenSymbolPacks = new Set();
  const seenTableCellKinds = new Set();
  let hasArcText = false;
  let hasBarcodeMm = false;
  let hasBarcodePx = false;
  let hasBarcode2D = false;
  let hasTableMerged = false;
  let hasTableRegionalBorders = false;
  let hasTableCellBarcodeMm = false;
  let hasCableLayout = false;
  let hasMirrorOutput = false;
  let hasAsymmetricDpi = false;
  let hasGroups = false;
  let hasSequence = false;

  for (const entry of manifest.v1) {
    assert.ok(!seenIds.has(entry.id), `duplicate manifest id: ${entry.id}`);
    seenIds.add(entry.id);

    const filePath = path.join(FIXTURE_DIR, entry.file);
    const doc = JSON.parse(fs.readFileSync(filePath, 'utf8'));
    assert.equal(doc.schema_version, 1, `${entry.id} must be schema_version 1`);

    // Must pass native v1 strict validator cleanly.
    const validated = validateV1Document(doc);
    assert.ok(validated && validated.schema_version === 1, `${entry.id} failed v1 validation`);

    if (doc.mirror_output) hasMirrorOutput = true;
    if (doc.type_id && Array.isArray(doc.guide_regions) && doc.guide_regions.length > 0) hasCableLayout = true;
    if (doc.sequence?.enabled) hasSequence = true;
    const ro = entry.render_options || {};
    if (ro.feed_dpi && ro.head_dpi && ro.feed_dpi !== ro.head_dpi) hasAsymmetricDpi = true;

    for (const obj of doc.objects) {
      seenObjectTypes.add(obj.type);
      if (obj.group_id) hasGroups = true;
      if (obj.type === 'text') {
        if (obj.text_effect) seenTextEffects.add(obj.text_effect);
        if (obj.text_box_mode) seenTextModes.add(obj.text_box_mode);
        if (obj.text_path === 'arc') hasArcText = true;
      }
      if (obj.fill_pattern) seenFillPatterns.add(obj.fill_pattern);
      if (obj.line_style) seenLineStyles.add(obj.line_style);
      if (obj.type === 'line') {
        if (obj.line_start_cap) seenLineCaps.add(obj.line_start_cap);
        if (obj.line_end_cap) seenLineCaps.add(obj.line_end_cap);
      }
      if (obj.type === 'frame') {
        assert.ok(FRAME_IDS.has(obj.frame_id), `${entry.id} unknown frame_id: ${obj.frame_id}`);
        seenFrameIds.add(obj.frame_id);
      }
      if (obj.type === 'symbol') {
        const pack = symbolToPack.get(obj.symbol_id);
        assert.ok(pack, `${entry.id} unknown symbol_id: ${obj.symbol_id}`);
        seenSymbolPacks.add(pack);
      }
      if (obj.type === 'barcode') {
        if (obj.size_mode === 'mm') hasBarcodeMm = true;
        else hasBarcodePx = true;
        if (['QR_CODE', 'DATA_MATRIX', 'PDF_417'].includes(obj.symbology)) hasBarcode2D = true;
      }
    }

    for (const table of doc.table_groups || []) {
      if (table.borders) hasTableRegionalBorders = true;
      for (const cell of table.cells) {
        seenTableCellKinds.add(cell.kind || 'text');
        if (cell.rowspan > 1 || cell.colspan > 1) hasTableMerged = true;
        if (
          cell.kind === 'barcode' &&
          cell.barcode?.size_mode === 'mm' &&
          typeof cell.barcode?.narrow_bar_mm === 'number' &&
          typeof cell.barcode?.bar_height_mm === 'number'
        ) {
          hasTableCellBarcodeMm = true;
        }
      }
    }
  }

  for (const type of Object.keys(OBJECT_NAMES)) {
    assert.ok(seenObjectTypes.has(type), `missing v1 object type: ${type}`);
  }
  for (const fx of TEXT_EFFECT_IDS) {
    assert.ok(seenTextEffects.has(fx), `missing v1 text_effect: ${fx}`);
  }
  for (const mode of TEXT_BOX_MODE_IDS) {
    assert.ok(seenTextModes.has(mode), `missing v1 text_box_mode: ${mode}`);
  }
  for (const p of FILL_PATTERNS) {
    assert.ok(seenFillPatterns.has(p.id), `missing v1 fill_pattern: ${p.id}`);
  }
  for (const s of LINE_STYLES) {
    assert.ok(seenLineStyles.has(s.id), `missing v1 line_style: ${s.id}`);
  }
  for (const cap of LINE_ENDPOINTS) {
    assert.ok(seenLineCaps.has(cap.id), `missing v1 line cap: ${cap.id}`);
  }
  for (const frameId of FRAME_IDS) {
    assert.ok(seenFrameIds.has(frameId), `missing v1 frame_id: ${frameId}`);
  }
  for (const pack of SYMBOL_PACKS) {
    assert.ok(seenSymbolPacks.has(pack), `missing v1 symbol pack representative: ${pack}`);
  }
  for (const kind of ['text', 'datetime', 'barcode', 'image']) {
    assert.ok(seenTableCellKinds.has(kind), `missing v1 table cell kind: ${kind}`);
  }
  assert.ok(hasArcText, 'missing v1 arc text');
  assert.ok(hasBarcodePx && hasBarcodeMm && hasBarcode2D, 'missing v1 barcode modes/2D coverage');
  assert.ok(hasTableMerged && hasTableRegionalBorders, 'missing v1 merged table / regional borders');
  assert.ok(hasTableCellBarcodeMm, 'missing v1 table cell mm-mode barcode coverage');
  assert.ok(hasCableLayout, 'missing v1 cable layout with guide_regions');
  assert.ok(hasMirrorOutput, 'missing v1 mirror_output fixture');
  assert.ok(hasAsymmetricDpi, 'missing v1 asymmetric DPI render_options');
  assert.ok(hasGroups && hasSequence, 'missing v1 group_id or sequence coverage');
});

test('v2 golden fixtures: 12 valid documents cover full-color, bicolor, backgrounds, frames, stickers, masks and filters', () => {
  assert.equal(manifest.v2.length, 12, 'expected exactly 12 v2 golden fixtures');

  const validFrameIds = new Set(V2_FRAMES.map((f) => f.id));
  const validPatternIds = new Set(V2_PATTERNS.map((p) => p.id));
  const stickerById = new Map(V2_STICKERS.map((s) => [s.id, s]));

  const seenIds = new Set();
  const seenModes = new Set();
  const seenBgKinds = new Set();
  const seenTrimShapes = new Set();
  const seenFilters = new Set();
  const seenShapeKinds = new Set();
  const seenTextDecos = new Set();
  const seenStickerCategories = new Set();
  const seenRollWidths = new Set();
  let hasFrame = false;
  let hasNullFrame = false;
  let hasVertical = false;
  let hasMixedOpacity = false;

  for (const entry of manifest.v2) {
    assert.ok(!seenIds.has(entry.id), `duplicate manifest id: ${entry.id}`);
    seenIds.add(entry.id);

    const filePath = path.join(FIXTURE_DIR, entry.file);
    const doc = JSON.parse(fs.readFileSync(filePath, 'utf8'));
    assert.equal(doc.schema_version, 2, `${entry.id} must be schema_version 2`);
    assert.equal(doc.color_mode, entry.color_mode, `${entry.id} color_mode mismatch with manifest`);

    const validation = validateV2Document(doc);
    assert.equal(
      validation.valid,
      true,
      `${entry.id} failed v2 validation: ${JSON.stringify(validation.issues)}`,
    );

    seenModes.add(doc.color_mode);
    seenBgKinds.add(doc.background.kind);
    seenRollWidths.add(doc.canvas.width_mm);
    if (doc.canvas.orientation === 'vertical') hasVertical = true;

    if (doc.background.kind === 'pattern') {
      assert.ok(validPatternIds.has(doc.background.pattern_id), `${entry.id} unknown pattern_id`);
    }
    if (doc.background.kind === 'image') {
      assert.ok(syntheticAssets.assets[doc.background.asset_id], `${entry.id} missing synthetic asset ${doc.background.asset_id}`);
    }

    if (doc.frame) {
      hasFrame = true;
      assert.ok(validFrameIds.has(doc.frame.frame_id), `${entry.id} unknown frame_id: ${doc.frame.frame_id}`);
    } else {
      hasNullFrame = true;
    }

    for (const obj of doc.objects) {
      if (obj.opacity < 1) hasMixedOpacity = true;
      if (obj.type === 'text') seenTextDecos.add(obj.deco.style);
      if (obj.type === 'shape') seenShapeKinds.add(obj.shape_kind);
      if (obj.type === 'image') {
        assert.ok(syntheticAssets.assets[obj.asset_id], `${entry.id} missing synthetic asset ${obj.asset_id}`);
        seenTrimShapes.add(obj.trim_shape);
        seenFilters.add(obj.filter.preset);
      }
      if (obj.type === 'sticker') {
        const def = stickerById.get(obj.sticker_id);
        assert.ok(def, `${entry.id} unknown sticker_id: ${obj.sticker_id}`);
        seenStickerCategories.add(def.category);
        for (const slot of Object.keys(obj.palette_overrides)) {
          assert.ok(Object.hasOwn(def.palette, slot), `${entry.id} unknown slot ${slot} on ${obj.sticker_id}`);
        }
      }
    }
  }

  assert.deepEqual([...seenModes].sort(), ['bicolor_black_red', 'full_color']);
  assert.deepEqual([...seenBgKinds].sort(), ['color', 'image', 'pattern']);
  for (const w of [9, 12, 19, 25, 50, 62]) {
    assert.ok(seenRollWidths.has(w), `missing v2 roll width: ${w}mm`);
  }
  for (const shape of TRIM_SHAPES) {
    assert.ok(seenTrimShapes.has(shape), `missing v2 trim_shape: ${shape}`);
  }
  for (const filter of FILTER_PRESETS) {
    assert.ok(seenFilters.has(filter), `missing v2 filter preset: ${filter}`);
  }
  for (const kind of SHAPE_KINDS) {
    assert.ok(seenShapeKinds.has(kind), `missing v2 shape_kind: ${kind}`);
  }
  for (const deco of TEXT_DECO_STYLES) {
    assert.ok(seenTextDecos.has(deco), `missing v2 text deco style: ${deco}`);
  }
  for (const cat of STICKER_CATEGORIES) {
    assert.ok(seenStickerCategories.has(cat), `missing v2 sticker category: ${cat}`);
  }
  assert.ok(hasFrame && hasNullFrame, 'expected both framed and frameless v2 fixtures');
  assert.ok(hasVertical && hasMixedOpacity, 'expected vertical orientation and mixed opacity coverage');
});

test('check-color-editor-deps allows shared-mono and planned feature domains while blocking cross-domain imports', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'ue-deps-guard-'));
  try {
    const write = (rel, content) => {
      const abs = path.join(dir, rel);
      fs.mkdirSync(path.dirname(abs), { recursive: true });
      fs.writeFileSync(abs, content, 'utf8');
    };
    write('web/editor-page.js', 'export const page = 1;\n');
    write('src/model/unified-schema.ts', 'export interface UnifiedDoc { schema_version: 3 }\n');
    write(
      `src/${SHARED_MONO_LAYER}/page.ts`,
      'import { page } from "../../web/editor-page.js";\nimport type { UnifiedDoc } from "../model/unified-schema.ts";\nexport const p = (d: UnifiedDoc) => [page, d];\n',
    );
    write('src/store/unified-store.ts', `import { p } from "../${SHARED_MONO_LAYER}/page.ts";\nexport const st = p;\n`);
    write('src/canvas/export/unified-exporter.ts', `import { p } from "../../${SHARED_MONO_LAYER}/page.ts";\nexport const ex = p;\n`);

    for (const domain of PLANNED_FEATURE_DOMAINS) {
      write(
        `src/features/${domain}/index.ts`,
        `import { st } from "../../store/unified-store.ts";\nimport { p } from "../../${SHARED_MONO_LAYER}/page.ts";\nexport const dom = [st, p];\n`,
      );
    }
    write(
      'src/features/print-dialog/UnifiedPrintDialog.tsx',
      'import { ex } from "../../canvas/export/unified-exporter.ts";\nexport const dlg = () => ex;\n',
    );
    write(
      'src/app/UnifiedEditorApp.tsx',
      'import { dom as a } from "../features/color-mode/index.ts";\nimport { dom as b } from "../features/layers/index.ts";\nexport const App = () => [a, b];\n',
    );

    const okRes = checkColorEditorDeps(path.join(dir, 'src'));
    assert.equal(okRes.ok, true, JSON.stringify(okRes.violations, null, 2));

    // Now inject cross-domain import and shared-mono upper-layer violation.
    write('src/features/layers/bad.tsx', 'import { dom } from "../color-mode";\nexport const bad = dom;\n');
    write(`src/${SHARED_MONO_LAYER}/bad.ts`, 'import { st } from "../store/unified-store.ts";\nexport const bad = st;\n');

    const failRes = checkColorEditorDeps(path.join(dir, 'src'));
    assert.equal(failRes.ok, false);
    const rules = new Set(failRes.violations.map((v) => v.rule));
    assert.ok(rules.has('features-no-cross-domain'));
    assert.ok(rules.has('shared-mono-layer-boundary'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('pixel-parity harness pure helpers load fixtures, hash buffers, detect 1px diffs and synthesize deterministic barcodes', () => {
  assert.equal(loadV1GoldenFixtures().length, 18);
  assert.equal(loadV2GoldenFixtures().length, 12);

  const a = new Uint8Array([255, 255, 255, 255, 0, 0, 0, 255, 10, 20, 30, 255, 40, 50, 60, 255]);
  const b = new Uint8Array(a);
  const same = diffRgbaBuffers(a, b, 2, 2);
  assert.equal(same.equal, true);
  assert.equal(same.diffPixels, 0);
  assert.equal(same.diffBytes, 0);
  assert.equal(same.firstDiff, null);
  assert.equal(sha256Hex(a), sha256Hex(b));

  b[9] = 25; // pixel (0, 1), green channel delta = 5
  const changed = diffRgbaBuffers(a, b, 2, 2);
  assert.equal(changed.equal, false);
  assert.equal(changed.diffPixels, 1);
  assert.equal(changed.diffBytes, 1);
  assert.equal(changed.maxChannelDelta, 5);
  assert.deepEqual(changed.firstDiff, { x: 0, y: 1, baseline: [10, 20, 30, 255], candidate: [10, 25, 30, 255] });
  assert.throws(() => diffRgbaBuffers(a, b.subarray(0, 8), 2, 2), /length mismatch/);

  const bc1 = synthesizeDeterministicBarcodePng({ symbology: 'CODE_128', text: 'LP-12801', scale: 2, height: 50, include_text: true });
  const bc1Again = synthesizeDeterministicBarcodePng({ symbology: 'CODE_128', text: 'LP-12801', scale: 2, height: 50, include_text: true });
  assert.equal(bc1.png_base64, bc1Again.png_base64);
  assert.equal(bc1.effective_scale, 2);
  const pngMagic = Buffer.from(bc1.png_base64, 'base64').subarray(0, 8);
  assert.deepEqual([...pngMagic], [137, 80, 78, 71, 13, 10, 26, 10]);

  const bcMm = synthesizeDeterministicBarcodePng({ symbology: 'CODE_39', text: 'AB-01', dpi: 360, narrow_bar_mm: 0.25, bar_height_mm: 8, include_text: true });
  assert.equal(bcMm.effective_scale, 4);
  assert.ok(bcMm.width > 0 && bcMm.height > 0);

  const qr = synthesizeDeterministicBarcodePng({ symbology: 'QR_CODE', text: 'UE-QR-01', scale: 2 });
  assert.equal(qr.width, qr.height);
  assert.equal(qr.effective_scale, 2);
});
