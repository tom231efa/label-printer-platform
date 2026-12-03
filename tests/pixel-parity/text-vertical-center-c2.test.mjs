import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, describe, it } from 'node:test';
import { createPixelParitySession, REPO_ROOT } from './harness.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:unified-c2-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

async function bundleC2Harness() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const modelPath = path.join(pkgRoot, 'src/model/index.ts');
  const storePath = path.join(pkgRoot, 'src/store/index.ts');
  const exportPath = path.join(pkgRoot, 'src/canvas/export/index.ts');
  const monoBridgePath = path.join(pkgRoot, 'src/canvas/mono-bridge/index.ts');
  const geomActionsPath = path.join(pkgRoot, 'src/app/unified-canvas-geometry-actions.ts');

  const entrySource = [
    `import { createDefaultUnifiedDocument } from ${JSON.stringify(modelPath)};`,
    `import { createUnifiedEditorStore } from ${JSON.stringify(storePath)};`,
    `import { exportUnifiedPage, exportUnifiedPages } from ${JSON.stringify(exportPath)};`,
    `import { applyNonExpandableTextClip, drawUnifiedTextOnContext } from ${JSON.stringify(monoBridgePath)};`,
    `import { alignToAreaOrTape } from ${JSON.stringify(geomActionsPath)};`,
    'globalThis.__C2_HARNESS__ = {',
    '  createDefaultUnifiedDocument,',
    '  createUnifiedEditorStore,',
    '  exportUnifiedPage,',
    '  exportUnifiedPages,',
    '  applyNonExpandableTextClip,',
    '  drawUnifiedTextOnContext,',
    '  alignToAreaOrTape,',
    '};',
  ].join('\n');

  const virtualPlugin = {
    name: 'virtual-c2-harness',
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
  throw new Error('Failed to bundle C2 Chromium harness');
}

describe('C2 Chromium real-pixel regression: visual vertical centering & 4-surface consistency', { timeout: 120_000 }, async () => {
  const bundleCode = await bundleC2Harness();
  const session = await createPixelParitySession();
  await session.page.addScriptTag({ type: 'module', content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__C2_HARNESS__));

  it('visually centers single-line valign="middle" glyphs across fonts, sizes, and Latin/CJK scripts', async () => {
    const rows = await session.page.evaluate(async () => {
      const H = globalThis.__C2_HARNESS__;
      const fonts = ['system-ui', 'Noto Sans CJK SC', 'DejaVu Sans Mono'];
      const sizes = [2.5, 5, 10];
      const samples = ['HELLO WORLD', 'Hello World!!!', '标签管理测试'];
      const results = [];

      const findInkBoundsY = (canvas) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { width, height } = canvas;
        const data = ctx.getImageData(0, 0, width, height).data;
        let minY = height;
        let maxY = -1;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const idx = (y * width + x) * 4;
            if (data[idx] < 245 || data[idx + 1] < 245 || data[idx + 2] < 245) {
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minY, maxY, hasInk: maxY >= minY };
      };

      for (const fontFamily of fonts) {
        for (const fontSizeMm of sizes) {
          for (const content of samples) {
            const doc = H.createDefaultUnifiedDocument({
              colorMode: 'monochrome',
              widthMm: 120,
              heightMm: 26,
              dpi: 300,
            });
            doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
            const store = H.createUnifiedEditorStore(doc);
            const created = store.getState().createAndAddObject('text', {
              x_mm: 4,
              y_mm: 2,
              width_mm: 112,
              height_mm: 22,
              font_family: fontFamily,
              font_size_mm: fontSizeMm,
              text_box_mode: 'fixed_frame',
              fix_frame_size: true,
              valign: 'middle',
              align: 'center',
              line_height: 1.2,
              content,
            });
            const exported = await H.exportUnifiedPage(
              store.getState().document,
              { encodePng: false, draft: true },
              {},
              {},
            );
            const ink = findInkBoundsY(exported.canvas);
            const scale = exported.geometry.pxPerMm ?? 300 / 25.4;
            const obj = store.getState().document.objects.find((o) => o.id === created.value.id);
            const boxCenterMm = obj.y_mm + obj.height_mm / 2;
            const inkTopMm = ink.minY / scale;
            const inkBotMm = (ink.maxY + 1) / scale;
            const inkCenterMm = (inkTopMm + inkBotMm) / 2;
            results.push({
              fontFamily,
              fontSizeMm,
              content,
              hasInk: ink.hasInk,
              deltaMm: Number((inkCenterMm - boxCenterMm).toFixed(3)),
              deltaPct: Number((((inkCenterMm - boxCenterMm) / fontSizeMm) * 100).toFixed(1)),
            });
          }
        }
      }
      return results;
    });

    for (const r of rows) {
      assert.equal(r.hasInk, true, `${r.fontFamily} ${r.fontSizeMm}mm "${r.content}": no ink`);
      const maxErrMm = Math.max(0.22, 0.055 * r.fontSizeMm);
      assert.ok(
        Math.abs(r.deltaMm) <= maxErrMm,
        `${r.fontFamily} ${r.fontSizeMm}mm "${r.content}": ink center off by ${r.deltaMm}mm (${r.deltaPct}% of font, limit ±${maxErrMm.toFixed(2)}mm)`,
      );
    }
  });

  it('keeps single-line vertical centering and auto-height independent of line_height', async () => {
    const data = await session.page.evaluate(async () => {
      const H = globalThis.__C2_HARNESS__;
      const measureCenter = async (mode, content, lineHeight) => {
        const doc = H.createDefaultUnifiedDocument({
          colorMode: 'monochrome',
          widthMm: 80,
          heightMm: 24,
          dpi: 300,
        });
        doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', {
          x_mm: 5,
          y_mm: 2,
          ...(mode === 'fixed_frame'
            ? { width_mm: 70, height_mm: 20, text_box_mode: 'fixed_frame', fix_frame_size: true }
            : { text_box_mode: 'free_size' }),
          font_size_mm: 5,
          valign: 'middle',
          line_height: lineHeight,
          content,
        });
        const exported = await H.exportUnifiedPage(
          store.getState().document,
          { encodePng: false, draft: true },
          {},
          {},
        );
        const ctx = exported.canvas.getContext('2d', { willReadFrequently: true });
        const { width, height } = exported.canvas;
        const px = ctx.getImageData(0, 0, width, height).data;
        let minY = height;
        let maxY = -1;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const idx = (y * width + x) * 4;
            if (px[idx] < 245 || px[idx + 1] < 245 || px[idx + 2] < 245) {
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        const scale = exported.geometry.pxPerMm ?? 300 / 25.4;
        const obj = store.getState().document.objects.find((o) => o.id === created.value.id);
        return {
          heightMm: obj.height_mm,
          inkCenterMm: ((minY + maxY + 1) / 2) / scale,
          boxCenterMm: obj.y_mm + obj.height_mm / 2,
        };
      };

      const out = [];
      for (const mode of ['fixed_frame', 'free_size']) {
        for (const content of ['HELLO WORLD', '标签管理测试']) {
          const lh10 = await measureCenter(mode, content, 1.0);
          const lh12 = await measureCenter(mode, content, 1.2);
          const lh18 = await measureCenter(mode, content, 1.8);
          out.push({ mode, content, lh10, lh12, lh18 });
        }
      }
      return out;
    });

    for (const row of data) {
      assert.ok(
        Math.abs(row.lh18.inkCenterMm - row.lh10.inkCenterMm) <= 0.05,
        `${row.mode} "${row.content}": line_height 1.0->1.8 shifted single-line ink center by ${(row.lh18.inkCenterMm - row.lh10.inkCenterMm).toFixed(3)}mm`,
      );
      assert.ok(
        Math.abs(row.lh12.inkCenterMm - row.lh10.inkCenterMm) <= 0.05,
        `${row.mode} "${row.content}": line_height 1.0->1.2 shifted single-line ink center by ${(row.lh12.inkCenterMm - row.lh10.inkCenterMm).toFixed(3)}mm`,
      );
      if (row.mode === 'free_size') {
        assert.ok(
          Math.abs(row.lh18.heightMm - row.lh10.heightMm) <= 0.02,
          `free_size "${row.content}": line_height 1.0->1.8 changed single-line box height (${row.lh10.heightMm} -> ${row.lh18.heightMm}mm)`,
        );
      }
    }
  });

  it('gives auto-height free_size boxes symmetric top/bottom padding and centers labels vertically', async () => {
    const report = await session.page.evaluate(async () => {
      const H = globalThis.__C2_HARNESS__;

      const measureObj = async (overrides, alignMode = 'none') => {
        const doc = H.createDefaultUnifiedDocument({
          colorMode: 'monochrome',
          widthMm: 60,
          heightMm: 20.32,
          dpi: 300,
        });
        doc.canvas.margins_mm = { top: 0, right: 2, bottom: 0, left: 2 };
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', {
          x_mm: 5,
          y_mm: 3,
          font_size_mm: 4,
          text_box_mode: 'free_size',
          ...overrides,
        });
        const id = created.value.id;
        if (alignMode === 'area-middle') {
          H.alignToAreaOrTape(store, 'align-area-middle', [id]);
        } else if (alignMode === 'canvas-center-y') {
          store.getState().alignObjects([id], 'center_y', 'canvas');
        }
        const exported = await H.exportUnifiedPage(
          store.getState().document,
          { encodePng: false, draft: true },
          {},
          {},
        );
        const ctx = exported.canvas.getContext('2d', { willReadFrequently: true });
        const { width, height } = exported.canvas;
        const px = ctx.getImageData(0, 0, width, height).data;
        let minY = height;
        let maxY = -1;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const idx = (y * width + x) * 4;
            if (px[idx] < 245 || px[idx + 1] < 245 || px[idx + 2] < 245) {
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        const scale = exported.geometry.pxPerMm ?? 300 / 25.4;
        const obj = store.getState().document.objects.find((o) => o.id === id);
        const inkTopMm = minY / scale;
        const inkBotMm = (maxY + 1) / scale;
        const inkCenterMm = (inkTopMm + inkBotMm) / 2;
        const boxCenterMm = obj.y_mm + obj.height_mm / 2;
        return {
          heightMm: obj.height_mm,
          topGapMm: Number((inkTopMm - obj.y_mm).toFixed(3)),
          botGapMm: Number((obj.y_mm + obj.height_mm - inkBotMm).toFixed(3)),
          boxDeltaMm: Number((inkCenterMm - boxCenterMm).toFixed(3)),
          labelDeltaMm: Number((inkCenterMm - 20.32 / 2).toFixed(3)),
          topOverflowPx: Number((obj.y_mm * scale - minY).toFixed(1)),
          botOverflowPx: Number((maxY - (obj.y_mm + obj.height_mm) * scale).toFixed(1)),
        };
      };

      return {
        latinDefaultTop: await measureObj({ content: 'Hello World!!!', valign: 'top' }, 'area-middle'),
        latinMiddle: await measureObj({ content: 'Hello World!!!', valign: 'middle' }, 'area-middle'),
        latinCapsCanvasCenter: await measureObj({ content: 'HELLO WORLD', valign: 'top' }, 'canvas-center-y'),
        cjkDefaultTop: await measureObj({ content: '标签管理测试', valign: 'top' }, 'area-middle'),
        cjkMiddle: await measureObj({ content: '标签管理测试', valign: 'middle' }, 'area-middle'),
        descenders: await measureObj({ content: 'Hello gy', valign: 'top' }, 'area-middle'),
        underlined: await measureObj({ content: 'HELLO WORLD', valign: 'top', underline: true }, 'area-middle'),
        multilineFree: await measureObj({ content: 'Line 1\nLine 2', valign: 'top' }, 'area-middle'),
        multilineFixed: await measureObj(
          { content: '第一行\n第二行', valign: 'middle', text_box_mode: 'fixed_frame', fix_frame_size: true, width_mm: 40, height_mm: 16 },
          'area-middle',
        ),
      };
    });

    for (const key of ['latinDefaultTop', 'latinMiddle', 'latinCapsCanvasCenter', 'cjkDefaultTop', 'cjkMiddle']) {
      const m = report[key];
      assert.ok(
        Math.abs(m.topGapMm - m.botGapMm) <= 0.25,
        `${key}: asymmetric auto-height padding topGap=${m.topGapMm}mm vs botGap=${m.botGapMm}mm`,
      );
      assert.ok(
        Math.abs(m.boxDeltaMm) <= 0.15,
        `${key}: ink center off from box center by ${m.boxDeltaMm}mm`,
      );
      assert.ok(
        Math.abs(m.labelDeltaMm) <= 0.2,
        `${key}: ink center off from label printable center by ${m.labelDeltaMm}mm`,
      );
    }

    // Descenders & underline must never clip out of auto-height box
    for (const key of ['descenders', 'underlined']) {
      const m = report[key];
      assert.ok(m.topOverflowPx <= 2, `${key}: top overflow ${m.topOverflowPx}px`);
      assert.ok(m.botOverflowPx <= 2, `${key}: bottom overflow ${m.botOverflowPx}px`);
    }

    // Multi-line visual centering
    assert.ok(
      Math.abs(report.multilineFree.boxDeltaMm) <= 0.25,
      `multilineFree: ink center off by ${report.multilineFree.boxDeltaMm}mm`,
    );
    assert.ok(
      Math.abs(report.multilineFree.topGapMm - report.multilineFree.botGapMm) <= 0.3,
      `multilineFree: asymmetric top=${report.multilineFree.topGapMm}mm bot=${report.multilineFree.botGapMm}mm`,
    );
    assert.ok(
      Math.abs(report.multilineFixed.boxDeltaMm) <= 0.25,
      `multilineFixed: ink center off by ${report.multilineFixed.boxDeltaMm}mm`,
    );
  });

  it('matches vertical glyph center across Editor Canvas, Mono Export, Color/Bicolor Export, and Print Preview', async () => {
    const surfaces = await session.page.evaluate(async () => {
      const H = globalThis.__C2_HARNESS__;

      const measureCanvasInkCenterMm = (canvas, pxPerMm, offsetYpx = 0) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { width, height } = canvas;
        const px = ctx.getImageData(0, 0, width, height).data;
        let minY = height;
        let maxY = -1;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const idx = (y * width + x) * 4;
            if (px[idx] < 245 || px[idx + 1] < 245 || px[idx + 2] < 245) {
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return {
          hasInk: maxY >= minY,
          inkTopMm: Number(((minY - offsetYpx) / pxPerMm).toFixed(3)),
          inkBotMm: Number(((maxY + 1 - offsetYpx) / pxPerMm).toFixed(3)),
          inkCenterMm: Number((((minY + maxY + 1) / 2 - offsetYpx) / pxPerMm).toFixed(3)),
        };
      };

      const buildDoc = (colorMode, extra = {}) => {
        const doc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm: 20.32,
          dpi: 300,
        });
        doc.canvas.margins_mm = { top: 0, right: 2, bottom: 0, left: 2 };
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', {
          x_mm: 5,
          y_mm: 2,
          font_size_mm: 4.5,
          text_box_mode: 'free_size',
          valign: 'middle',
          align: 'center',
          content: 'Hello 标签',
          ...extra,
        });
        H.alignToAreaOrTape(store, 'align-area-center', [created.value.id]);
        H.alignToAreaOrTape(store, 'align-area-middle', [created.value.id]);
        return { doc: store.getState().document, id: created.value.id };
      };

      // 1. Editor Canvas (screen pxPerMm = 6, matching Konva UnifiedTextNode)
      const monoBuilt = buildDoc('monochrome');
      const editorPxPerMm = 6;
      const editorCanvas = document.createElement('canvas');
      editorCanvas.width = Math.round(60 * editorPxPerMm);
      editorCanvas.height = Math.round(20.32 * editorPxPerMm);
      const ectx = editorCanvas.getContext('2d', { willReadFrequently: true });
      ectx.fillStyle = '#FFFFFF';
      ectx.fillRect(0, 0, editorCanvas.width, editorCanvas.height);
      const obj = monoBuilt.doc.objects.find((o) => o.id === monoBuilt.id);
      ectx.save();
      ectx.translate(obj.x_mm * editorPxPerMm, obj.y_mm * editorPxPerMm);
      H.applyNonExpandableTextClip(
        ectx,
        obj,
        'monochrome',
        obj.width_mm * editorPxPerMm,
        obj.height_mm * editorPxPerMm,
        editorPxPerMm,
      );
      H.drawUnifiedTextOnContext(
        ectx,
        obj,
        'monochrome',
        obj.width_mm * editorPxPerMm,
        obj.height_mm * editorPxPerMm,
        editorPxPerMm,
      );
      ectx.restore();
      const editor = measureCanvasInkCenterMm(editorCanvas, editorPxPerMm);

      // 2. Monochrome Export
      const monoExp = await H.exportUnifiedPage(monoBuilt.doc, { encodePng: false, draft: true }, {}, {});
      const monoExport = measureCanvasInkCenterMm(
        monoExp.canvas,
        monoExp.geometry.pxPerMm ?? 300 / 25.4,
        monoExp.geometry.offsetYpx ?? 0,
      );

      // 3. Bicolor Export
      const biBuilt = buildDoc('bicolor_black_red');
      const biExp = await H.exportUnifiedPage(biBuilt.doc, { encodePng: false, draft: true, simulateBicolor: true }, {}, {});
      const bicolorExport = measureCanvasInkCenterMm(
        biExp.canvas,
        biExp.geometry.pxPerMm ?? 300 / 25.4,
        biExp.geometry.offsetYpx ?? 0,
      );

      // 4. Full-Color Export (with colored outline to verify drawColoredTextDecoPass alignment!)
      const colorBuilt = buildDoc('full_color', {
        color: '#1D4ED8',
        color_deco: {
          style: 'outline',
          stroke_color: '#DC2626',
          stroke_width_mm: 0.35,
          shadow_color: '#000000',
          shadow_opacity: 0.35,
          shadow_blur_mm: 0,
          shadow_offset_x_mm: 0,
          shadow_offset_y_mm: 0,
        },
      });
      const colorExp = await H.exportUnifiedPage(colorBuilt.doc, { encodePng: false, draft: true }, {}, {});
      const fullColorExport = measureCanvasInkCenterMm(
        colorExp.canvas,
        colorExp.geometry.pxPerMm ?? 300 / 25.4,
        colorExp.geometry.offsetYpx ?? 0,
      );

      // 5. Print Preview (exportUnifiedPages batch path used by unified-print-engine.ts)
      const previewBatch = await H.exportUnifiedPages(
        monoBuilt.doc,
        { currentRow: {}, currentIndex: 0 },
        { encodePng: true, draft: true, rasterizeMonochrome: false },
        {},
      );
      const previewPage = previewBatch.pages[0];
      const previewCanvas = document.createElement('canvas');
      previewCanvas.width = previewPage.widthPx;
      previewCanvas.height = previewPage.heightPx;
      const pctx = previewCanvas.getContext('2d', { willReadFrequently: true });
      await new Promise((resolve, reject) => {
        const img = new Image();
        img.onload = () => {
          pctx.drawImage(img, 0, 0);
          resolve();
        };
        img.onerror = reject;
        img.src = `data:image/png;base64,${previewPage.pngBase64}`;
      });
      const printPreview = measureCanvasInkCenterMm(
        previewCanvas,
        previewPage.heightPx / previewPage.heightMm,
      );

      return { editor, monoExport, bicolorExport, fullColorExport, printPreview };
    });

    const targetCenterMm = 20.32 / 2;
    const entries = Object.entries(surfaces);
    for (const [name, m] of entries) {
      assert.equal(m.hasInk, true, `${name}: expected ink`);
      assert.ok(
        Math.abs(m.inkCenterMm - targetCenterMm) <= 0.22,
        `${name}: ink center ${m.inkCenterMm}mm off from label center ${targetCenterMm}mm by ${(m.inkCenterMm - targetCenterMm).toFixed(3)}mm`,
      );
    }
    const centers = entries.map(([, m]) => m.inkCenterMm);
    const spreadMm = Math.max(...centers) - Math.min(...centers);
    assert.ok(
      spreadMm <= 0.15,
      `4-surface center spread too large: ${spreadMm.toFixed(3)}mm (${JSON.stringify(surfaces)})`,
    );
  });

  after(async () => {
    await session.close();
  });
});
