import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { createPixelParitySession, REPO_ROOT } from './harness.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:unified-c1-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

async function bundleC1Harness() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const modelPath = path.join(pkgRoot, 'src/model/index.ts');
  const storePath = path.join(pkgRoot, 'src/store/index.ts');
  const exportPath = path.join(pkgRoot, 'src/canvas/export/index.ts');
  const monoPrepPath = path.join(pkgRoot, 'src/canvas/export/unified-mono-prep.ts');
  const monoBridgePath = path.join(pkgRoot, 'src/canvas/mono-bridge/index.ts');
  const actionsPath = path.join(pkgRoot, 'src/app/unified-canvas-actions.ts');

  const entrySource = [
    `import { createDefaultUnifiedDocument } from ${JSON.stringify(modelPath)};`,
    `import { createUnifiedEditorStore, computeEffectiveTextDisplayBoxMm, resolveEffectiveDocumentLayout, selectUnifiedIsDirty } from ${JSON.stringify(storePath)};`,
    `import { exportUnifiedPage } from ${JSON.stringify(exportPath)};`,
    `import { autoLengthUnifiedDocument } from ${JSON.stringify(monoPrepPath)};`,
    `import { drawUnifiedTextOnContext, isExpandableMonoText } from ${JSON.stringify(monoBridgePath)};`,
    `import { commitInlineTextToStore } from ${JSON.stringify(actionsPath)};`,
    'globalThis.__C1_HARNESS__ = {',
    '  createDefaultUnifiedDocument,',
    '  createUnifiedEditorStore,',
    '  computeEffectiveTextDisplayBoxMm,',
    '  resolveEffectiveDocumentLayout,',
    '  selectUnifiedIsDirty,',
    '  exportUnifiedPage,',
    '  autoLengthUnifiedDocument,',
    '  drawUnifiedTextOnContext,',
    '  isExpandableMonoText,',
    '  commitInlineTextToStore,',
    '};',
  ].join('\n');

  const virtualPlugin = {
    name: 'virtual-c1-harness',
    resolveId(id) {
      return id === VIRTUAL_ENTRY_ID ? RESOLVED_VIRTUAL_ID : null;
    },
    load(id) {
      return id === RESOLVED_VIRTUAL_ID ? entrySource : null;
    },
  };

  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: pkgRoot,
    plugins: [virtualPlugin],
    resolve: { alias: { '@mono': webRoot } },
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

  const outputs = Array.isArray(output) ? output : [output];
  for (const item of outputs) {
    if ('output' in item) {
      for (const chunk of item.output) {
        if (chunk.type === 'chunk' && chunk.isEntry) return chunk.code;
      }
    }
  }
  throw new Error('Failed to bundle C1 Chromium harness');
}

describe('C1 Chromium real-pixel regression: text box sync & fixed-width containment', { timeout: 120_000 }, async () => {
  const bundleCode = await bundleC1Harness();
  const session = await createPixelParitySession();
  await session.page.addScriptTag({ type: 'module', content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__C1_HARNESS__));

  it('keeps free_size bounding box tightly synchronized with rendered ink pixels across all editing paths & 3 color modes', async () => {
    const report = await session.page.evaluate(async () => {
      const H = globalThis.__C1_HARNESS__;

      const measureInkOnExport = async (doc, objId, dataContext = {}, useEffectiveBox = false) => {
        const res = await H.exportUnifiedPage(doc, { encodePng: false, draft: true }, dataContext, {});
        const ctx = res.canvas.getContext('2d', { willReadFrequently: true });
        const { width, height } = res.canvas;
        const data = ctx.getImageData(0, 0, width, height).data;
        let minX = width;
        let minY = height;
        let maxX = -1;
        let maxY = -1;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const idx = (y * width + x) * 4;
            if (data[idx] < 245 || data[idx + 1] < 245 || data[idx + 2] < 245) {
              if (x < minX) minX = x;
              if (y < minY) minY = y;
              if (x > maxX) maxX = x;
              if (y > maxY) maxY = y;
            }
          }
        }
        const obj = useEffectiveBox
          ? H.resolveEffectiveDocumentLayout(doc, dataContext).objectsById.get(objId)?.effectiveObject
          : doc.objects.find((o) => o.id === objId);
        const scale = res.geometry.pxPerMm ?? (doc.canvas.dpi / 25.4);
        const offX = res.geometry.offsetXpx ?? 0;
        const offY = res.geometry.offsetYpx ?? 0;
        const boxLeft = offX + obj.x_mm * scale;
        const boxRight = offX + (obj.x_mm + obj.width_mm) * scale;
        const boxTop = offY + obj.y_mm * scale;
        const boxBottom = offY + (obj.y_mm + obj.height_mm) * scale;
        return {
          widthMm: obj.width_mm,
          heightMm: obj.height_mm,
          hasInk: maxX >= minX,
          rightOverflowPx: maxX - boxRight,
          leftOverflowPx: boxLeft - minX,
          bottomOverflowPx: maxY - boxBottom,
          topOverflowPx: boxTop - minY,
          rightSlackPx: boxRight - maxX,
        };
      };

      const checks = [];
      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const store = H.createUnifiedEditorStore(
          H.createDefaultUnifiedDocument({ colorMode, widthMm: 90, heightMm: 30, dpi: 300 }),
        );
        const created = store.getState().createAndAddObject('text', {
          content: 'Hi',
          x_mm: 5,
          y_mm: 4,
          font_size_mm: 4,
        });
        const id = created.value.id;

        // 1. Lengthen via inspector update
        store.getState().updateObject(id, { content: 'Hello World!!!' });
        checks.push({ step: `${colorMode}:lengthen`, ...(await measureInkOnExport(store.getState().document, id)) });

        // 2. Font size + bold + monospace + letter spacing
        store.getState().updateObject(id, {
          font_size_mm: 6,
          bold: true,
          font_family: 'DejaVu Sans Mono',
          letter_spacing_mm: 0.6,
        });
        checks.push({ step: `${colorMode}:styled`, ...(await measureInkOnExport(store.getState().document, id)) });

        // 3. Inline edit commit + undo + redo
        H.commitInlineTextToStore(
          store,
          { kind: 'text', objectId: id, tableGroupId: null, tableCell: null },
          'Inline Edit\nSecond Line',
          () => {},
        );
        checks.push({ step: `${colorMode}:inline`, ...(await measureInkOnExport(store.getState().document, id)) });

        store.getState().undo();
        checks.push({ step: `${colorMode}:undo`, ...(await measureInkOnExport(store.getState().document, id)) });

        store.getState().redo();
        checks.push({ step: `${colorMode}:redo`, ...(await measureInkOnExport(store.getState().document, id)) });

        // 4. Draft reopen with stale narrow width: loadDocument keeps persisted box untouched; effective layout matches ink
        const staleDoc = structuredClone(store.getState().document);
        staleDoc.objects.find((o) => o.id === id).width_mm = 10;
        const freshStore = H.createUnifiedEditorStore();
        freshStore.getState().loadDocument(staleDoc);
        checks.push({
          step: `${colorMode}:reopen`,
          dirty: H.selectUnifiedIsDirty(freshStore.getState()),
          persistedWidthMm: freshStore.getState().document.objects.find((o) => o.id === id).width_mm,
          ...(await measureInkOnExport(freshStore.getState().document, id, {}, true)),
        });

        // 5. Grouped text edit
        const s = store.getState().createAndAddObject('shape', { x_mm: 75, y_mm: 4, width_mm: 6, height_mm: 6, fill_color: '#FFFFFF', stroke_color: '#FFFFFF' });
        store.getState().createGroup([id, s.value.id]);
        store.getState().updateObject(id, { content: 'Grouped Wide Text!!!', font_size_mm: 4, bold: false, letter_spacing_mm: 0, font_family: 'system-ui' });
        checks.push({ step: `${colorMode}:grouped`, ...(await measureInkOnExport(store.getState().document, id)) });
      }
      return checks;
    });

    for (const item of report) {
      assert.equal(item.hasInk, true, `${item.step}: expected rendered ink`);
      assert.ok(
        item.rightOverflowPx <= 2,
        `${item.step}: text overflowed right of box by ${item.rightOverflowPx.toFixed(1)}px (boxW=${item.widthMm}mm)`,
      );
      assert.ok(
        item.leftOverflowPx <= 2,
        `${item.step}: text overflowed left of box by ${item.leftOverflowPx.toFixed(1)}px`,
      );
      assert.ok(
        item.bottomOverflowPx <= 2,
        `${item.step}: text overflowed bottom of box by ${item.bottomOverflowPx.toFixed(1)}px (boxH=${item.heightMm}mm)`,
      );
      assert.ok(
        item.topOverflowPx <= 2,
        `${item.step}: text overflowed top of box by ${item.topOverflowPx.toFixed(1)}px`,
      );
      assert.ok(
        item.rightSlackPx <= 25,
        `${item.step}: excess empty space on right (${item.rightSlackPx.toFixed(1)}px)`,
      );
      if (item.dirty !== undefined) {
        assert.equal(item.dirty, false, `${item.step}: reopened draft must remain pristine`);
      }
      if (item.persistedWidthMm !== undefined) {
        assert.equal(
          item.persistedWidthMm,
          10,
          `${item.step}: loadDocument must not rewrite persisted box width`,
        );
      }
    }
  });

  it('never paints fixed-width text outside its box in fixed_frame, fixed_frame_wrap, and clip across all 3 color modes', async () => {
    const violations = await session.page.evaluate(async () => {
      const H = globalThis.__C1_HARNESS__;
      const results = [];
      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        for (const mode of ['fixed_frame', 'fixed_frame_wrap', 'clip']) {
          const store = H.createUnifiedEditorStore(
            H.createDefaultUnifiedDocument({ colorMode, widthMm: 60, heightMm: 30, dpi: 300 }),
          );
          const created = store.getState().createAndAddObject('text', {
            x_mm: 10,
            y_mm: 6,
            width_mm: 24,
            height_mm: 8,
            font_size_mm: 5,
            text_box_mode: mode,
            wrap_text: mode === 'fixed_frame_wrap',
            fix_frame_size: true,
            valign: 'top',
            content: 'Very Long Overflowing Fixed Width Text Line 1\nLine 2 Extra Overflow\nLine 3 Overflow',
          });
          const doc = store.getState().document;
          const obj = doc.objects.find((o) => o.id === created.value.id);
          const res = await H.exportUnifiedPage(doc, { encodePng: false, draft: true }, {}, {});
          const ctx = res.canvas.getContext('2d', { willReadFrequently: true });
          const { width, height } = res.canvas;
          const data = ctx.getImageData(0, 0, width, height).data;
          const scale = res.geometry.pxPerMm ?? (doc.canvas.dpi / 25.4);
          const offX = res.geometry.offsetXpx ?? 0;
          const offY = res.geometry.offsetYpx ?? 0;
          const boxLeft = Math.floor(offX + obj.x_mm * scale) - 1;
          const boxRight = Math.ceil(offX + (obj.x_mm + obj.width_mm) * scale) + 1;
          const boxTop = Math.floor(offY + obj.y_mm * scale) - 1;
          const boxBottom = Math.ceil(offY + (obj.y_mm + obj.height_mm) * scale) + 1;

          let outsidePixels = 0;
          let insidePixels = 0;
          for (let y = 0; y < height; y++) {
            for (let x = 0; x < width; x++) {
              const idx = (y * width + x) * 4;
              if (data[idx] < 245 || data[idx + 1] < 245 || data[idx + 2] < 245) {
                if (x < boxLeft || x > boxRight || y < boxTop || y > boxBottom) {
                  outsidePixels++;
                } else {
                  insidePixels++;
                }
              }
            }
          }
          results.push({ colorMode, mode, insidePixels, outsidePixels });
        }
      }
      return results;
    });

    for (const r of violations) {
      assert.ok(r.insidePixels > 0, `${r.colorMode}/${r.mode}: expected ink inside box`);
      assert.equal(
        r.outsidePixels,
        0,
        `${r.colorMode}/${r.mode}: painted ${r.outsidePixels} ink pixels outside fixed box`,
      );
    }
  });

  it('expands display box and auto-length export cleanly for data-merge multiline values', async () => {
    const dataResult = await session.page.evaluate(async () => {
      const H = globalThis.__C1_HARNESS__;
      const initDoc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 45,
        heightMm: 28,
        dpi: 300,
      });
      initDoc.canvas.length_mode = 'auto';
      const store = H.createUnifiedEditorStore(initDoc);
      const created = store.getState().createAndAddObject('text', {
        x_mm: 4,
        y_mm: 4,
        font_size_mm: 4,
        content: '{{title}}',
      });
      const id = created.value.id;
      const doc = store.getState().document;
      const obj = doc.objects.find((o) => o.id === id);
      const merged = '工业热敏标签纸\n40×30mm 超长第二行内容';
      const effBox = H.computeEffectiveTextDisplayBoxMm(obj, merged, 300);

      const autoDoc = H.autoLengthUnifiedDocument(doc, {
        row: { title: merged },
        fitText: true,
      });
      const autoObj = autoDoc.objects.find((o) => o.id === id);
      const exported = await H.exportUnifiedPage(
        autoDoc,
        { encodePng: false, draft: true },
        { row: { title: merged } },
        {},
      );
      const ctx = exported.canvas.getContext('2d', { willReadFrequently: true });
      const { width, height } = exported.canvas;
      const data = ctx.getImageData(0, 0, width, height).data;
      let maxX = -1;
      let maxY = -1;
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          const idx = (y * width + x) * 4;
          if (data[idx] < 245 || data[idx + 1] < 245 || data[idx + 2] < 245) {
            if (x > maxX) maxX = x;
            if (y > maxY) maxY = y;
          }
        }
      }
      const scale = 300 / 25.4;
      return {
        origW: obj.width_mm,
        origH: obj.height_mm,
        effW: effBox?.width_mm ?? 0,
        effH: effBox?.height_mm ?? 0,
        autoW: autoObj.width_mm,
        autoH: autoObj.height_mm,
        rightOverflowPx: maxX - (autoObj.x_mm + autoObj.width_mm) * scale,
        bottomOverflowPx: maxY - (autoObj.y_mm + autoObj.height_mm) * scale,
      };
    });

    assert.ok(dataResult.effW > dataResult.origW + 15, 'effective display width must grow for multiline data');
    assert.ok(dataResult.effH > dataResult.origH * 1.6, 'effective display height must grow for multiline data');
    assert.ok(dataResult.autoW > dataResult.origW + 15, 'auto-length export text width must grow');
    assert.ok(dataResult.autoH > dataResult.origH * 1.6, 'auto-length export text height must grow');
    assert.ok(dataResult.rightOverflowPx <= 2, `data-merge right overflow ${dataResult.rightOverflowPx}px`);
    assert.ok(dataResult.bottomOverflowPx <= 2, `data-merge bottom overflow ${dataResult.bottomOverflowPx}px`);
  });

  after(async () => {
    await session.close();
  });
});
