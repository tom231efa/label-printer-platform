import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import {
  createPixelParitySession,
  diffRgbaBuffers,
  loadSyntheticAssets,
  loadV1GoldenFixtures,
  loadV2GoldenFixtures,
  REPO_ROOT,
  sha256Hex,
} from './harness.mjs';
import { runPageFrameAndEdgePixelParity } from './page-frame-parity-check.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:unified-export-parity-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

function parseBackendHeaders() {
  const headers = {};
  if (process.env.PIXEL_PARITY_BACKEND_COOKIE) {
    headers.cookie = process.env.PIXEL_PARITY_BACKEND_COOKIE;
  }
  if (process.env.PIXEL_PARITY_BACKEND_AUTH) {
    headers.authorization = process.env.PIXEL_PARITY_BACKEND_AUTH;
  }
  return headers;
}

/**
 * Bundles the unified v3 exporter, v1/v2 migrators, legacy v2 color exporter, and built-in
 * asset registries in memory via Vite so Chromium tests run without writing build artifacts.
 */
async function bundleExportersForChromium() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const modelPath = path.join(pkgRoot, 'src/model/index.ts');
  const storePath = path.join(pkgRoot, 'src/store/index.ts');
  const exportPath = path.join(pkgRoot, 'src/canvas/export/index.ts');
  const monoBridgePath = path.join(pkgRoot, 'src/canvas/mono-bridge/index.ts');
  const legacyColorExportPath = path.join(pkgRoot, 'src/canvas/export-renderer.ts');
  const imageProcessingPath = path.join(pkgRoot, 'src/canvas/image-processing.ts');
  const assetRegistryPath = path.join(pkgRoot, 'src/canvas/asset-registry.ts');
  const imageCachePath = path.join(pkgRoot, 'src/canvas/image-cache.ts');
  const sharedMonoPath = path.join(pkgRoot, 'src/shared-mono/index.ts');
  const colorCatalogPath = path.join(pkgRoot, 'src/assets/catalog.ts');
  const unifiedCatalogPath = path.join(pkgRoot, 'src/assets/unified-catalog.ts');

  const entrySource = [
    `import { createDefaultUnifiedDocument, migrateV1ToV3, migrateV2ToV3, resolvePageFrameBoxMm, validateUnifiedDocument } from ${JSON.stringify(modelPath)};`,
    `import { createUnifiedObject, resolveUnifiedSafeAreaBoxMm } from ${JSON.stringify(storePath)};`,
    `import { exportUnifiedPage, exportUnifiedPages, computeUnifiedExportGeometry } from ${JSON.stringify(exportPath)};`,
    `import { drawUnifiedPageFrameOnContext } from ${JSON.stringify(monoBridgePath)};`,
    `import { renderDocumentToCanvas, computeDocumentExportGeometry } from ${JSON.stringify(legacyColorExportPath)};`,
    `import { applyBicolorSimulationToCanvas } from ${JSON.stringify(imageProcessingPath)};`,
    `import { createAssetRegistry } from ${JSON.stringify(assetRegistryPath)};`,
    `import { ImageCache } from ${JSON.stringify(imageCachePath)};`,
    `import { editorSymbols } from ${JSON.stringify(sharedMonoPath)};`,
    `import { FRAMES, PATTERNS, STICKERS } from ${JSON.stringify(colorCatalogPath)};`,
    `import { createPageFrameSpec, createUnifiedAssetRegistry } from ${JSON.stringify(unifiedCatalogPath)};`,
    'globalThis.__UNIFIED_PARITY__ = {',
    '  createDefaultUnifiedDocument,',
    '  createUnifiedObject,',
    '  createPageFrameSpec,',
    '  drawUnifiedPageFrameOnContext,',
    '  resolvePageFrameBoxMm,',
    '  resolveUnifiedSafeAreaBoxMm,',
    '  applyBicolorSimulationToCanvas,',
    '  migrateV1ToV3,',
    '  migrateV2ToV3,',
    '  validateUnifiedDocument,',
    '  exportUnifiedPage,',
    '  exportUnifiedPages,',
    '  computeUnifiedExportGeometry,',
    '  renderDocumentToCanvas,',
    '  computeDocumentExportGeometry,',
    '  createLegacyAssets: () => createAssetRegistry({ stickers: STICKERS, patterns: PATTERNS, frames: FRAMES }),',
    '  createUnifiedAssets: () => createUnifiedAssetRegistry(),',
    '  ImageCache,',
    '  SYMBOL_PACKS: editorSymbols.SYMBOL_PACKS,',
    '  buildSymbolLibrary: editorSymbols.buildSymbolLibrary,',
    '};',
  ].join('\n');

  const virtualPlugin = {
    name: 'virtual-unified-export-parity',
    resolveId(id) {
      if (id === VIRTUAL_ENTRY_ID) return RESOLVED_VIRTUAL_ID;
      return null;
    },
    load(id) {
      if (id === RESOLVED_VIRTUAL_ID) return entrySource;
      return null;
    },
  };

  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: pkgRoot,
    plugins: [virtualPlugin],
    resolve: {
      alias: {
        '@mono': webRoot,
      },
    },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: 'es2022',
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: {
          format: 'es',
          codeSplitting: false,
        },
      },
    },
  });

  const outputs = Array.isArray(output) ? output : [output];
  for (const item of outputs) {
    if ('output' in item) {
      for (const chunk of item.output) {
        if (chunk.type === 'chunk' && chunk.isEntry) {
          return chunk.code;
        }
      }
    }
  }
  throw new Error('Failed to bundle unified exporter for Chromium pixel-parity verification');
}

describe('unified offline exporter pixel-parity regression suite', { timeout: 120_000 }, async () => {
  const backendOrigin = process.env.PIXEL_PARITY_BACKEND_URL || null;
  const backendHeaders = parseBackendHeaders();
  const bundleCode = await bundleExportersForChromium();
  const session = await createPixelParitySession({ backendOrigin, backendHeaders });

  await session.page.addScriptTag({ type: 'module', content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__UNIFIED_PARITY__));

  it('matches legacy web/editor-canvas.js with 0 RGBA pixel diff across all 18 v1 monochrome golden fixtures', async () => {
    const fixtures = loadV1GoldenFixtures();
    assert.equal(fixtures.length, 18, 'expected exactly 18 v1 monochrome golden fixtures');
    const exporterMonoByFixture = new Map();

    const summary = await session.runV1ParitySuite(
      async (fixture, helpers) => {
        const normalized = await helpers.renderCandidateInPage(
          async ({ fixtureId, docInput, optsInput, catalog, verifyMono }) => {
            const parity = globalThis.__UNIFIED_PARITY__;
            const api = async (url, method = 'GET', body = null) => {
              const res = await fetch(url, {
                method,
                headers: body ? { 'content-type': 'application/json' } : undefined,
                body: body ? JSON.stringify(body) : undefined,
              });
              const data = await res.json();
              if (!res.ok) throw new Error(data?.error || `HTTP ${res.status}`);
              return data;
            };
            const loadSymbolLibrary = () => {
              if (!globalThis.__PARITY_SYMBOLS__) {
                globalThis.__PARITY_SYMBOLS__ = Promise.all(
                  parity.SYMBOL_PACKS.map(async (name) => {
                    const res = await fetch(`/web/symbols-${name}.json`);
                    if (!res.ok) throw new Error(`HTTP ${res.status} for symbols-${name}`);
                    return res.text();
                  }),
                ).then((texts) => parity.buildSymbolLibrary(texts.map((text) => JSON.parse(text))));
              }
              return globalThis.__PARITY_SYMBOLS__;
            };

            const v3Doc = parity.migrateV1ToV3(docInput);
            const validation = parity.validateUnifiedDocument(v3Doc);
            if (!validation.valid) {
              throw new Error(`Migrated v3 invalid: ${JSON.stringify(validation.issues.slice(0, 3))}`);
            }

            const targetOpts = {
              draft: Boolean(optsInput.draft ?? false),
              feed_dpi: typeof optsInput.feed_dpi === 'number' ? optsInput.feed_dpi : v3Doc.canvas.dpi,
              head_dpi: typeof optsInput.head_dpi === 'number' ? optsInput.head_dpi : v3Doc.canvas.dpi,
              dots_per_mm: typeof optsInput.dots_per_mm === 'number' ? optsInput.dots_per_mm : null,
              mirrorOutput:
                typeof optsInput.mirror_output === 'boolean'
                  ? optsInput.mirror_output
                  : v3Doc.mirror_output,
              rasterizeMonochrome: verifyMono,
              encodePng: true,
            };
            const dataCtx = {
              row: optsInput.row || {},
              sequence: optsInput.sequence ?? v3Doc.sequence ?? null,
              index: typeof optsInput.index === 'number' ? optsInput.index : 0,
              now: new Date(String(optsInput.now || '2026-04-15T09:30:00Z')),
            };
            const services = {
              api,
              loadSymbolLibrary,
              barcodeTypes: catalog,
            };

            // v1-09 has legacy `brightness: 5` (clamped to +1.0), which washes out the live
            // `/api/images/monochrome` 1-bit output to 0 black dots (`black_ratio === 0`).
            // Under R3C Blocker 1 formal export MUST reject that all-white 1-bit page, while
            // `draft: true` still verifies 0-RGBA & 1-bit SHA-256 parity against legacy baseline.
            let result;
            if (fixtureId === 'v1-09-images-crop-key-mirror' && verifyMono && !targetOpts.draft) {
              let rejectedMsg = null;
              try {
                await parity.exportUnifiedPage(v3Doc, targetOpts, dataCtx, services);
              } catch (err) {
                rejectedMsg = err instanceof Error ? err.message : String(err);
              }
              if (rejectedMsg !== '标签没有内容') {
                throw new Error(
                  `Expected v1-09 brightness=1.0 all-white 1-bit output to be rejected with 标签没有内容, got ${String(rejectedMsg)}`,
                );
              }
              result = await parity.exportUnifiedPage(
                v3Doc,
                { ...targetOpts, draft: true },
                dataCtx,
                services,
              );
            } else {
              result = await parity.exportUnifiedPage(v3Doc, targetOpts, dataCtx, services);
            }
            globalThis.__LAST_EXPORTER_MONO_B64__ = result.monochromePngBase64;

            const ctx = result.canvas.getContext('2d', { willReadFrequently: true });
            const imageData = ctx.getImageData(0, 0, result.widthPx, result.heightPx);
            const bytes = new Uint8Array(
              imageData.data.buffer,
              imageData.data.byteOffset,
              imageData.data.byteLength,
            );
            let binary = '';
            const chunk = 0x8000;
            for (let i = 0; i < bytes.length; i += chunk) {
              binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
            }
            return {
              width: result.widthPx,
              height: result.heightPx,
              feed_dpi: result.geometry.feedDpi,
              head_dpi: result.geometry.headDpi,
              warnings: [...result.warnings],
              pngBase64: result.pngBase64,
              rgbaBase64: btoa(binary),
            };
          },
          {
            fixtureId: fixture.id,
            docInput: fixture.doc,
            optsInput: fixture.renderOptions,
            catalog: helpers.barcodeTypes,
            verifyMono: Boolean(backendOrigin),
          },
        );
        if (backendOrigin) {
          const monoB64 = await session.page.evaluate(() => globalThis.__LAST_EXPORTER_MONO_B64__ || null);
          if (monoB64) {
            exporterMonoByFixture.set(fixture.id, sha256Hex(monoB64, { encoding: 'base64' }));
          }
        }
        return normalized;
      },
      { verifyMonochrome: Boolean(backendOrigin) },
    );

    assert.equal(summary.total, 18);
    assert.equal(summary.failed, 0, JSON.stringify(summary.results.filter((r) => !r.pass), null, 2));
    for (const item of summary.results) {
      assert.equal(item.dimensionMismatch, false, `${item.id}: dimension mismatch`);
      assert.deepEqual(item.candidateWarnings, [], `${item.id}: unexpected warnings`);
      assert.ok(item.candidateNonWhitePixels > 0, `${item.id}: rendered blank`);
      assert.equal(
        item.rgbaDiff?.diffPixels,
        0,
        `${item.id}: non-zero RGBA diff: ${JSON.stringify(item.rgbaDiff?.firstDiff)}`,
      );
      assert.equal(item.rgbaDiff?.diffBytes, 0, `${item.id}: non-zero byte diff`);
      assert.equal(item.candidateRgbaSha256, item.baselineRgbaSha256, `${item.id}: RGBA SHA-256 mismatch`);
      if (backendOrigin) {
        assert.equal(
          item.monochrome?.equal,
          true,
          `${item.id}: /api/images/monochrome 1-bit PNG SHA-256 mismatch`,
        );
        assert.equal(
          exporterMonoByFixture.get(item.id),
          item.monochrome?.baselineSha256,
          `${item.id}: exportUnifiedPage rasterizeMonochrome 1-bit PNG SHA-256 mismatch`,
        );
      }
    }
  });

  it('matches legacy export-renderer.ts directly across all 12 v2 color and bicolor golden fixtures', async () => {
    const v2Fixtures = loadV2GoldenFixtures();
    const syntheticJson = loadSyntheticAssets();
    const syntheticAssets = Object.fromEntries(
      Object.entries(syntheticJson.assets || {}).map(([id, meta]) => [id, meta.data_url]),
    );
    assert.equal(v2Fixtures.length, 12, 'expected exactly 12 v2 color/bicolor golden fixtures');

    // Legacy export-renderer.ts ignored canvas.auto_length and always rendered stored length_mm.
    // With the unified single-source effective layout resolver (no onlyWhenDynamic bypass), these
    // two auto_length=true golden fixtures now tighten to their exact content + margin lengths:
    // - v2-03-fullcolor-image-bg-vertical: content ends at y=36mm + 2mm bottom margin = 38mm (stored 60mm)
    // - v2-10-bicolor-ql62-vertical-solid-red: content ends at y=68mm + 8mm bottom margin = 76mm (stored 80mm)
    const EXPECTED_V2_AUTO_LENGTH_MM = {
      'v2-03-fullcolor-image-bg-vertical': 38,
      'v2-10-bicolor-ql62-vertical-solid-red': 76,
    };

    // Legacy export-renderer.ts drew v2 shapes and lines center-stroked (spilling stroke/2 outside
    // object bounds). Unified R3C Blocker 7 unifies color/bicolor shape & line output with the
    // visible Konva canvas and monochrome renderer (`drawUnifiedShapeOrLineOnContext`, inset stroke).
    // For the 7 v2 fixtures containing stroked shapes/lines, we still verify full-doc geometry,
    // dimensions, bleed, rotation, and bicolor palette purity, plus 0-pixel parity vs legacy
    // export-renderer.ts on all non-shape/line layers (backgrounds, frames, text, stickers, images).
    const V2_UNIFIED_STROKE_FIXTURES = new Set([
      'v2-02-fullcolor-pattern-bg-all-shapes',
      'v2-07-fullcolor-mixed-colors-downgrade',
      'v2-08-fullcolor-narrow-9mm-zero-impact',
      'v2-09-bicolor-ql62-full-featured',
      'v2-10-bicolor-ql62-vertical-solid-red',
      'v2-11-fullcolor-migration-parity-edges',
      'v2-12-bicolor-opacity-zero-and-edges',
    ]);

    for (const fixture of v2Fixtures) {
      const expectedAutoLengthMm = EXPECTED_V2_AUTO_LENGTH_MM[fixture.id] ?? null;
      const unifiedStrokeFixture = V2_UNIFIED_STROKE_FIXTURES.has(fixture.id);
      const comparison = await session.page.evaluate(
        async ({ docV2, assetsMap, autoLengthMm, compareNonShapeLayers }) => {
          const parity = globalThis.__UNIFIED_PARITY__;
          const legacyAssets = parity.createLegacyAssets();
          const unifiedAssets = parity.createUnifiedAssets();
          const cache = new parity.ImageCache();

          const loadDataUrl = (dataUrl) =>
            new Promise((resolve, reject) => {
              const img = new Image();
              img.onload = () => resolve(img);
              img.onerror = () => reject(new Error('SYNTHETIC_IMAGE_DECODE_FAILED'));
              img.src = dataUrl;
            });

          for (const [assetId, dataUrl] of Object.entries(assetsMap)) {
            await cache.load(assetId, () => loadDataUrl(dataUrl));
          }

          const readRgbaBase64 = (canvas) => {
            const ctx = canvas.getContext('2d', { willReadFrequently: true });
            const imgData = ctx.getImageData(0, 0, canvas.width, canvas.height);
            const bytes = new Uint8Array(
              imgData.data.buffer,
              imgData.data.byteOffset,
              imgData.data.byteLength,
            );
            let binary = '';
            const chunk = 0x8000;
            for (let i = 0; i < bytes.length; i += chunk) {
              binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
            }
            return btoa(binary);
          };

          const isBicolor = docV2.color_mode === 'bicolor_black_red';
          const legacyDoc =
            autoLengthMm !== null
              ? { ...docV2, canvas: { ...docV2.canvas, length_mm: autoLengthMm } }
              : docV2;
          const legacyRendered = await parity.renderDocumentToCanvas(legacyDoc, {
            assets: legacyAssets,
            imageCache: cache,
            simulateBicolor: isBicolor,
          });

          const v3Doc = parity.migrateV2ToV3(docV2);
          const v3Validation = parity.validateUnifiedDocument(v3Doc);
          if (!v3Validation.valid) {
            throw new Error(`Migrated v2->v3 invalid: ${JSON.stringify(v3Validation.issues.slice(0, 3))}`);
          }

          const unifiedDirect = await parity.exportUnifiedPage(
            v3Doc,
            { simulateBicolor: isBicolor, encodePng: false },
            {},
            { assets: unifiedAssets, imageCache: cache },
          );

          let legacyNonShapeRgbaBase64 = null;
          let unifiedNonShapeRgbaBase64 = null;
          if (compareNonShapeLayers) {
            const strippedLegacy = {
              ...legacyDoc,
              canvas: { ...legacyDoc.canvas, auto_length: false },
              objects: (legacyDoc.objects || []).filter(
                (o) => o.type !== 'shape' && o.type !== 'line',
              ),
            };
            const strippedV3 = {
              ...parity.migrateV2ToV3(strippedLegacy),
              canvas: {
                ...v3Doc.canvas,
                length_mode: 'fixed',
                ...(autoLengthMm !== null
                  ? docV2.canvas.orientation === 'vertical'
                    ? { height_mm: autoLengthMm }
                    : { width_mm: autoLengthMm }
                  : {}),
              },
            };
            const legNoShape = await parity.renderDocumentToCanvas(strippedLegacy, {
              assets: legacyAssets,
              imageCache: cache,
              simulateBicolor: isBicolor,
            });
            const uniNoShape = await parity.exportUnifiedPage(
              strippedV3,
              { simulateBicolor: isBicolor, encodePng: false, draft: true },
              {},
              { assets: unifiedAssets, imageCache: cache },
            );
            legacyNonShapeRgbaBase64 = readRgbaBase64(legNoShape.canvas);
            unifiedNonShapeRgbaBase64 = readRgbaBase64(uniNoShape.canvas);
          }

          return {
            isBicolor,
            unifiedWidthMm: unifiedDirect.widthMm,
            unifiedHeightMm: unifiedDirect.heightMm,
            legacyGeometry: legacyRendered.geometry,
            unifiedGeometry: unifiedDirect.geometry,
            legacySize: { width: legacyRendered.widthPx, height: legacyRendered.heightPx },
            unifiedSize: { width: unifiedDirect.widthPx, height: unifiedDirect.heightPx },
            legacyRgbaBase64: readRgbaBase64(legacyRendered.canvas),
            unifiedRgbaBase64: readRgbaBase64(unifiedDirect.canvas),
            legacyNonShapeRgbaBase64,
            unifiedNonShapeRgbaBase64,
          };
        },
        {
          docV2: fixture.doc,
          assetsMap: syntheticAssets,
          autoLengthMm: expectedAutoLengthMm,
          compareNonShapeLayers: unifiedStrokeFixture,
        },
      );

      if (expectedAutoLengthMm !== null) {
        const resolvedFeedMm =
          fixture.doc.canvas.orientation === 'vertical'
            ? comparison.unifiedHeightMm
            : comparison.unifiedWidthMm;
        assert.equal(
          resolvedFeedMm,
          expectedAutoLengthMm,
          `${fixture.id}: expected auto_length=${expectedAutoLengthMm}mm, got ${resolvedFeedMm}mm`,
        );
      }

      assert.deepEqual(
        comparison.unifiedSize,
        comparison.legacySize,
        `${fixture.id}: export pixel dimensions mismatch`,
      );
      assert.equal(
        comparison.unifiedGeometry.baseDpi,
        comparison.legacyGeometry.baseDpi,
        `${fixture.id}: baseDpi mismatch`,
      );
      assert.deepEqual(
        comparison.unifiedGeometry.bleedMm,
        comparison.legacyGeometry.bleedMm,
        `${fixture.id}: bleedMm mismatch`,
      );
      assert.equal(
        comparison.unifiedGeometry.rotateForPrint,
        comparison.legacyGeometry.rotateForPrint,
        `${fixture.id}: rotateForPrint mismatch`,
      );

      const legacyRgba = Buffer.from(comparison.legacyRgbaBase64, 'base64');
      const directRgba = Buffer.from(comparison.unifiedRgbaBase64, 'base64');

      // Verify bicolor output contains only pure black (#000000), red (#D62828), or white (#FFFFFF)
      if (comparison.isBicolor) {
        for (let i = 0; i < directRgba.length; i += 4) {
          const r = directRgba[i];
          const g = directRgba[i + 1];
          const b = directRgba[i + 2];
          const a = directRgba[i + 3];
          const validPixel =
            a === 255 &&
            ((r === 255 && g === 255 && b === 255) ||
              (r === 0 && g === 0 && b === 0) ||
              (r === 0xd6 && g === 0x28 && b === 0x28));
          assert.ok(validPixel, `${fixture.id}: invalid bicolor pixel rgba(${r},${g},${b},${a})`);
        }
      }

      if (unifiedStrokeFixture) {
        const legacyBase = Buffer.from(comparison.legacyNonShapeRgbaBase64, 'base64');
        const directBase = Buffer.from(comparison.unifiedNonShapeRgbaBase64, 'base64');
        const baseDiff = diffRgbaBuffers(
          legacyBase,
          directBase,
          comparison.legacySize.width,
          comparison.legacySize.height,
        );
        assert.equal(
          baseDiff.diffPixels,
          0,
          `${fixture.id}: non-shape/line layer RGBA diff vs export-renderer.ts (${baseDiff.diffPixels} px, firstDiff=${JSON.stringify(baseDiff.firstDiff)})`,
        );
        assert.equal(
          sha256Hex(directBase),
          sha256Hex(legacyBase),
          `${fixture.id}: non-shape/line layer RGBA SHA-256 mismatch`,
        );
      } else {
        const diff = diffRgbaBuffers(
          legacyRgba,
          directRgba,
          comparison.legacySize.width,
          comparison.legacySize.height,
        );
        assert.equal(
          diff.diffPixels,
          0,
          `${fixture.id}: non-zero RGBA diff vs export-renderer.ts (${diff.diffPixels} px, firstDiff=${JSON.stringify(diff.firstDiff)})`,
        );
        assert.equal(sha256Hex(directRgba), sha256Hex(legacyRgba), `${fixture.id}: RGBA SHA-256 mismatch`);
      }
    }
  });

  it('produces deterministic multi-row, sequence, frozen-timestamp, mirror, and tiled output in Chromium', async () => {
    const v1Fixtures = loadV1GoldenFixtures();
    const dataSeqFixture = v1Fixtures.find((f) => f.id === 'v1-03-datetime-and-sequence');
    assert.ok(dataSeqFixture, 'missing v1-03-datetime-and-sequence fixture');

    const batchInfo = await session.page.evaluate(async (rawV1) => {
      const parity = globalThis.__UNIFIED_PARITY__;
      const v3Doc = parity.migrateV1ToV3(rawV1);
      const dataView = {
        allRows: [
          { sourceIndex: 0, row: { 品名: '核心交换机', 保质天数: '30', qty: '2' }, values: ['核心交换机', '30', '2'], marked: false, visible: true, displayRowNumber: 1 },
          { sourceIndex: 1, row: { 品名: '汇聚路由器', 保质天数: '90', qty: '1' }, values: ['汇聚路由器', '90', '1'], marked: false, visible: true, displayRowNumber: 2 },
        ],
        visibleRows: [
          { sourceIndex: 0, row: { 品名: '核心交换机', 保质天数: '30', qty: '2' }, values: ['核心交换机', '30', '2'], marked: false, visible: true, displayRowNumber: 1 },
          { sourceIndex: 1, row: { 品名: '汇聚路由器', 保质天数: '90', qty: '1' }, values: ['汇聚路由器', '90', '1'], marked: false, visible: true, displayRowNumber: 2 },
        ],
        hiddenCount: 0,
        markedCount: 0,
      };
      const frozenNow = new Date('2026-06-15T09:30:00Z');
      const batch = await parity.exportUnifiedPages(
        v3Doc,
        {
          dataView,
          rangeOptions: { range_mode: 'all', copies_column: 'qty' },
          now: frozenNow,
        },
        { rasterizeMonochrome: false, draft: true },
        {},
      );
      const tiled = await parity.exportUnifiedPages(
        v3Doc,
        {
          currentRow: { 品名: '核心交换机', 保质天数: '30' },
          currentIndex: 0,
          now: frozenNow,
        },
        {
          rasterizeMonochrome: false,
          draft: true,
          tiling: {
            enabled: true,
            width_mm: Math.max(10, Math.ceil(v3Doc.canvas.width_mm / 2)),
            height_mm: v3Doc.canvas.height_mm,
            overlap_mm: 0,
            selected_tiles: [1],
          },
        },
        {},
      );
      return {
        pageCount: batch.pages.length,
        row1Copy1EqualsCopy2: batch.pages[0].pngBase64 === batch.pages[1].pngBase64,
        row1DiffersFromRow2: batch.pages[0].pngBase64 !== batch.pages[2].pngBase64,
        tileCount: tiled.pages.length,
        tileNumber: tiled.pages[0]?.tileNumber,
        tileTotal: tiled.pages[0]?.totalTiles,
      };
    }, dataSeqFixture.doc);

    assert.equal(batchInfo.pageCount, 3);
    assert.equal(batchInfo.row1Copy1EqualsCopy2, true);
    assert.equal(batchInfo.row1DiffersFromRow2, true);
    assert.equal(batchInfo.tileCount, 1);
    assert.equal(batchInfo.tileNumber, 1);
    assert.equal(batchInfo.tileTotal >= 2, true);
  });

  it('keeps decorative page frames and edge-hugging content inside physical printable area with zero stage/export diff across monochrome, bicolor, and full_color', async () => {
    await runPageFrameAndEdgePixelParity(session.page, backendOrigin);
  });

  after(async () => {
    await session.close();
  });
});
