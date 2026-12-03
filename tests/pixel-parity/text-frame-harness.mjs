import { createRequire } from 'node:module';
import path from 'node:path';
import { createPixelParitySession, REPO_ROOT } from './harness.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:unified-text-t1-t4-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

async function bundleHarness() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const entrySource = [
    `import React from 'react';`,
    `import { createRoot } from 'react-dom/client';`,
    `import { createDefaultUnifiedDocument } from ${JSON.stringify(path.join(pkgRoot, 'src/model/index.ts'))};`,
    `import { computeAutoFitTextLayout, computeObjectOccupiedBoundsMm, createUnifiedEditorStore, createUnifiedObject, evaluateDocumentBoundsIssues, getTextMeasureContext, resolveEffectiveDocumentLayout, selectUnifiedIsDirty } from ${JSON.stringify(path.join(pkgRoot, 'src/store/index.ts'))};`,
    `import { computeTextOccupiedBoundsMm } from ${JSON.stringify(path.join(pkgRoot, 'src/store/unified-text-effects-bounds.ts'))};`,
    `import { UnifiedStageCanvas } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/UnifiedStageCanvas.tsx'))};`,
    `import { UnifiedObjectNode } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/nodes/UnifiedObjectNode.tsx'))};`,
    `import { EMPTY_ASSET_REGISTRY } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/asset-registry.ts'))};`,
    `import { createUnifiedAssetRegistry, UNIFIED_FRAMES } from ${JSON.stringify(path.join(pkgRoot, 'src/assets/unified-catalog.ts'))};`,
    `import { ImageCache } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/image-cache.ts'))};`,
    `import { compileFinalOutputMask, countCanvasInkPixels, exportUnifiedPage, exportUnifiedPages, exportUnifiedPng, judgeFinalOutputPages } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/export/index.ts'))};`,
    `import { collectDocumentIssues } from ${JSON.stringify(path.join(pkgRoot, 'src/features/status-bar/index.ts'))};`,
    `import { fitObjectToPrintAreaInStore } from ${JSON.stringify(path.join(pkgRoot, 'src/app/unified-canvas-geometry-actions.ts'))};`,
    `import { useLiveDateTimeClock } from ${JSON.stringify(path.join(pkgRoot, 'src/app/use-live-datetime-clock.ts'))};`,
    `import { insertFieldPlaceholderInStore } from ${JSON.stringify(path.join(pkgRoot, 'src/features/data-merge/v3-document-binding.ts'))};`,
    'globalThis.__UI3_TEXT__ = {',
    '  React,',
    '  createRoot,',
    '  createDefaultUnifiedDocument,',
    '  createUnifiedEditorStore,',
    '  createUnifiedObject,',
    '  computeAutoFitTextLayout,',
    '  computeObjectOccupiedBoundsMm,',
    '  computeTextOccupiedBoundsMm,',
    '  evaluateDocumentBoundsIssues,',
    '  getTextMeasureContext,',
    '  resolveEffectiveDocumentLayout,',
    '  selectUnifiedIsDirty,',
    '  UnifiedStageCanvas,',
    '  UnifiedObjectNode,',
    '  EMPTY_ASSET_REGISTRY,',
    '  createUnifiedAssetRegistry,',
    '  UNIFIED_FRAMES,',
    '  ImageCache,',
    '  compileFinalOutputMask,',
    '  countCanvasInkPixels,',
    '  judgeFinalOutputPages,',
    '  exportUnifiedPage,',
    '  exportUnifiedPages,',
    '  exportUnifiedPng,',
    '  collectDocumentIssues,',
    '  fitObjectToPrintAreaInStore,',
    '  useLiveDateTimeClock,',
    '  insertFieldPlaceholderInStore,',
    '};',
  ].join('\n');

  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: pkgRoot,
    plugins: [
      {
        name: 'virtual-ui3-text-harness',
        resolveId(id) {
          return id === VIRTUAL_ENTRY_ID ? RESOLVED_VIRTUAL_ID : null;
        },
        load(id) {
          return id === RESOLVED_VIRTUAL_ID ? entrySource : null;
        },
      },
    ],
    resolve: { alias: { '@mono': webRoot } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: 'es2022',
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: { format: 'es', codeSplitting: false },
      },
    },
  });

  for (const item of Array.isArray(output) ? output : [output]) {
    if ('output' in item) {
      for (const chunk of item.output) {
        if (chunk.type === 'chunk' && chunk.isEntry) return chunk.code;
      }
    }
  }
  throw new Error('Failed to bundle UI3 text parity harness');
}

/** Opens a Chromium page with the text frame harness bundle loaded as `globalThis.__UI3_TEXT__`. */
export async function openTextFrameSession() {
  const bundleCode = await bundleHarness();
  const session = await createPixelParitySession();
  await session.page.setContent('<div id="root" style="width:900px;height:400px;"></div>');
  await session.page.addScriptTag({ type: 'module', content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__UI3_TEXT__));
  return session;
}
