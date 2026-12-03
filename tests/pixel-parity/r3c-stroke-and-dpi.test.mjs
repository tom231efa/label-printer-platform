import assert from 'node:assert/strict';
import { after, before, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('R3C Blocker 7 (thick stroke parity) & Should-Fix 6 (glyph layout DPI parity) in Chromium', () => {
  let session = null;

  before(async () => {
    session = await openTextFrameSession();
  });

  after(async () => {
    if (session) await session.close();
  });

  it('Blocker 7: 12x7 mm hollow rect with 3 mm stroke matches Konva canvas, full-page output, occupied bounds, draft vs batch, and selection PNG across all 3 modes', async () => {
    const report = await session.page.evaluate(async () => {
      const {
        React,
        createRoot,
        createDefaultUnifiedDocument,
        createUnifiedEditorStore,
        UnifiedStageCanvas,
        UnifiedObjectNode,
        EMPTY_ASSET_REGISTRY,
        ImageCache,
        exportUnifiedPage,
        exportUnifiedPages,
        exportUnifiedPng,
        collectDocumentIssues,
        resolveEffectiveDocumentLayout,
      } = globalThis.__UI3_TEXT__;

      const findInkBounds = (canvas) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { data, width, height } = ctx.getImageData(0, 0, canvas.width, canvas.height);
        let minX = width;
        let maxX = -1;
        let minY = height;
        let maxY = -1;
        let darkCount = 0;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const i = (y * width + x) * 4;
            const a = data[i + 3];
            const r = Math.round((data[i] * a + 255 * (255 - a)) / 255);
            const g = Math.round((data[i + 1] * a + 255 * (255 - a)) / 255);
            const b = Math.round((data[i + 2] * a + 255 * (255 - a)) / 255);
            if (r < 245 || g < 245 || b < 245) {
              darkCount++;
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, maxX, minY, maxY, darkCount, width, height };
      };

      const renderKonvaPaperCrop = async (doc, targetDpi = doc.canvas.dpi) => {
        const host = document.getElementById('root');
        host.innerHTML = '';
        const cache = new ImageCache();
        const pxPerMmStage = 4; // DEFAULT_SCREEN_PX_PER_MM
        const pxPerMmTarget = targetDpi / 25.4;
        const zoom = pxPerMmTarget / pxPerMmStage;
        const paperW = Math.round(doc.canvas.width_mm * pxPerMmTarget);
        const paperH = Math.round(doc.canvas.height_mm * pxPerMmTarget);
        const root = createRoot(host);
        root.render(
          React.createElement(UnifiedStageCanvas, {
            document: doc,
            selectedIds: [],
            width: paperW + 80,
            height: paperH + 80,
            viewport: { zoom, panX: 20, panY: 20 },
            autoFitOnMount: false,
            showRulers: false,
            showSafeArea: false,
            showBleed: false,
            showGuides: false,
            assets: EMPTY_ASSET_REGISTRY,
            imageCache: cache,
            renderObjectNode: (props) =>
              React.createElement(UnifiedObjectNode, {
                object: props.object,
                colorMode: doc.color_mode,
                pxPerMm: props.pxPerMm,
                interactive: false,
                groups: doc.groups,
                assets: EMPTY_ASSET_REGISTRY,
                imageCache: cache,
                dpi: doc.canvas.dpi,
                canvasSpec: doc.canvas,
                dataContext: { row: {}, sequence: doc.sequence, index: 0 },
                onSelect: props.onSelect,
                onDragStart: props.onDragStart,
                onDragMove: props.onDragMove,
                onDragEnd: props.onDragEnd,
                onDoubleClick: props.onDoubleClick,
                registerNodeRef: props.registerNodeRef,
              }),
          }),
        );
        await new Promise((r) => setTimeout(r, 120));
        const stages = globalThis.Konva?.stages || [];
        const stage = stages[stages.length - 1];
        const firstId = doc.objects[0]?.id;
        const node = firstId ? stage?.findOne(`#${firstId}`) : null;
        const layer = node?.getLayer();
        const originPt = node?.getParent()?.getAbsoluteTransform().point({ x: 0, y: 0 }) ?? {
          x: 20,
          y: 20,
        };
        const rawLayer = (layer || stage).toCanvas({
          x: originPt.x,
          y: originPt.y,
          width: paperW,
          height: paperH,
          pixelRatio: 1,
        });
        const snapped = document.createElement('canvas');
        snapped.width = paperW;
        snapped.height = paperH;
        const sctx = snapped.getContext('2d', { willReadFrequently: true });
        sctx.fillStyle = '#ffffff';
        sctx.fillRect(0, 0, paperW, paperH);
        sctx.drawImage(rawLayer, 0, 0);
        root.unmount();
        return snapped;
      };

      const decodeBlobToCanvas = async (blob) => {
        const url = URL.createObjectURL(blob);
        try {
          const img = await new Promise((resolve, reject) => {
            const el = new Image();
            el.onload = () => resolve(el);
            el.onerror = reject;
            el.src = url;
          });
          const c = document.createElement('canvas');
          c.width = img.naturalWidth || img.width;
          c.height = img.naturalHeight || img.height;
          const ctx = c.getContext('2d', { willReadFrequently: true });
          ctx.fillStyle = '#ffffff';
          ctx.fillRect(0, 0, c.width, c.height);
          ctx.drawImage(img, 0, 0);
          return c;
        } finally {
          URL.revokeObjectURL(url);
        }
      };

      const results = {};
      for (const mode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        // Case 1: 300 dpi, 12 x 7 mm hollow rect, 3 mm stroke at x=10, y=5
        const base = createDefaultUnifiedDocument({
          colorMode: mode,
          widthMm: 40,
          heightMm: 20,
          dpi: 300,
          bleedMm: 0,
        });
        base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
        const store = createUnifiedEditorStore(base);
        const added = store.getState().createAndAddObject('shape', {
          shape_kind: 'rect',
          x_mm: 10,
          y_mm: 5,
          width_mm: 12,
          height_mm: 7,
          fill_pattern: 'none',
          fill_color: 'none',
          stroke_color: mode === 'full_color' ? '#1122aa' : '#000000',
          stroke_width_mm: 3,
        });
        const doc = store.getState().document;
        const shapeId = added.value.id;

        const konvaCanvas = await renderKonvaPaperCrop(doc);
        const fullOut = await exportUnifiedPage(
          doc,
          { rasterizeMonochrome: false, encodePng: false, includeBleed: false },
          {},
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const konvaInk = findInkBounds(konvaCanvas);
        const outInk = findInkBounds(fullOut.canvas);
        const layout = resolveEffectiveDocumentLayout(doc);
        const occ = layout.objectsById.get(shapeId).occupiedBounds;
        const pxPerMm = 300 / 25.4;

        // Case 2: x=1 mm with margin=0 -> 0 issues, ink starts at ~12 px (not 0 px!); with margin=2 -> margin_overflow
        const docAt1 = structuredClone(doc);
        docAt1.objects[0].x_mm = 1;
        const issuesAt1NoMargin = collectDocumentIssues(docAt1);
        const outAt1 = await exportUnifiedPage(
          docAt1,
          { rasterizeMonochrome: false, encodePng: false, includeBleed: false },
          {},
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const inkAt1 = findInkBounds(outAt1.canvas);
        const docAt1Margin2 = structuredClone(docAt1);
        docAt1Margin2.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
        const issuesAt1Margin2 = collectDocumentIssues(docAt1Margin2);

        // Case 3a: off-paper rect (x=-12.5, w=12 -> [-12.5, -0.5] completely outside paper [0, 40])
        // Draft MUST render 0 dark pixels (matching formal batch rejection!)
        const docOff = structuredClone(doc);
        docOff.objects[0].x_mm = -12.5;
        const draftOff = await exportUnifiedPage(
          docOff,
          { rasterizeMonochrome: false, encodePng: false, includeBleed: false, draft: true },
          {},
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const draftOffInk = findInkBounds(draftOff.canvas);
        let batchOffErr = null;
        try {
          await exportUnifiedPages(
            docOff,
            {},
            { rasterizeMonochrome: false, includeBleed: false, draft: false },
            { assets: EMPTY_ASSET_REGISTRY },
          );
        } catch (err) {
          batchOffErr = err instanceof Error ? err.message : String(err);
        }

        // Case 3b: Selection-only PNG must keep full 3 mm stroke (~35 px thick on all 4 sides, not chopped to 1.5 mm)
        const selPng = await exportUnifiedPng(doc, {
          selectedOnly: true,
          selectedIds: [shapeId],
          targetSpec: { rasterizeMonochrome: false, includeBleed: false },
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        const selCanvas = await decodeBlobToCanvas(selPng.blob);
        const selInk = findInkBounds(selCanvas);
        // Measure left border stroke width along vertical midline
        const selCtx = selCanvas.getContext('2d', { willReadFrequently: true });
        const midY = Math.floor(selCanvas.height / 2);
        const rowPx = selCtx.getImageData(0, midY, selCanvas.width, 1).data;
        let leftStrokeRun = 0;
        for (let x = 0; x < selCanvas.width; x++) {
          const i = x * 4;
          if (rowPx[i] < 200 || rowPx[i + 1] < 200 || rowPx[i + 2] < 200) leftStrokeRun++;
          else if (leftStrokeRun > 0) break;
        }

        results[mode] = {
          konvaInk,
          outInk,
          occPx: {
            left: Math.round(occ.left * pxPerMm),
            right: Math.round(occ.right * pxPerMm) - 1,
            top: Math.round(occ.top * pxPerMm),
            bottom: Math.round(occ.bottom * pxPerMm) - 1,
          },
          issuesAt1NoMarginCount: issuesAt1NoMargin.length,
          inkAt1MinX: inkAt1.minX,
          issuesAt1Margin2HasMarginOverflow: issuesAt1Margin2.some(
            (i) => i.code === 'margin_overflow',
          ),
          draftOffDarkCount: draftOffInk.darkCount,
          batchOffErr,
          selWidth: selCanvas.width,
          selHeight: selCanvas.height,
          selInk,
          leftStrokeRun,
        };
      }
      return results;
    });

    for (const mode of ['monochrome', 'bicolor_black_red', 'full_color']) {
      const r = report[mode];
      // Canvas and output ink outer edges MUST match within <= 1 px (exact ~118..259 px, NOT 100..277!)
      assert.ok(
        Math.abs(r.konvaInk.minX - r.outInk.minX) <= 1,
        `${mode}: minX canvas=${r.konvaInk.minX} vs output=${r.outInk.minX}`,
      );
      assert.ok(
        Math.abs(r.konvaInk.maxX - r.outInk.maxX) <= 1,
        `${mode}: maxX canvas=${r.konvaInk.maxX} vs output=${r.outInk.maxX}`,
      );
      assert.ok(
        Math.abs(r.konvaInk.minY - r.outInk.minY) <= 1,
        `${mode}: minY canvas=${r.konvaInk.minY} vs output=${r.outInk.minY}`,
      );
      assert.ok(
        Math.abs(r.konvaInk.maxY - r.outInk.maxY) <= 1,
        `${mode}: maxY canvas=${r.konvaInk.maxY} vs output=${r.outInk.maxY}`,
      );
      assert.ok(
        Math.abs(r.outInk.minX - r.occPx.left) <= 1 && Math.abs(r.outInk.maxX - r.occPx.right) <= 1,
        `${mode}: output [${r.outInk.minX}..${r.outInk.maxX}] vs occupied [${r.occPx.left}..${r.occPx.right}]`,
      );
      // x=1 mm: 0 issues without margin & ink starts near 12 px (NOT crashing into x=0!)
      assert.equal(r.issuesAt1NoMarginCount, 0, `${mode}: x=1mm no-margin should have 0 issues`);
      assert.ok(r.inkAt1MinX >= 10 && r.inkAt1MinX <= 13, `${mode}: x=1mm minX=${r.inkAt1MinX}`);
      assert.equal(
        r.issuesAt1Margin2HasMarginOverflow,
        true,
        `${mode}: x=1mm with 2mm margin must report margin_overflow`,
      );
      // Off-paper: draft has 0 dark pixels, matching formal batch rejection
      assert.equal(r.draftOffDarkCount, 0, `${mode}: off-paper draft must have 0 dark pixels`);
      assert.ok(r.batchOffErr, `${mode}: off-paper formal batch must reject`);
      // Selection-only PNG keeps full 3 mm (~35 px) stroke without chopping outer half-stroke
      assert.ok(
        r.leftStrokeRun >= 33 && r.leftStrokeRun <= 37,
        `${mode}: selection PNG left stroke thickness=${r.leftStrokeRun}px (expected ~35px for 3mm@300dpi)`,
      );
    }
  });

  it('Should-Fix 6: 12 W at doc 300 dpi vs VC-500W 320 dpi shares glyph measurement across canvas, single-page, and batch (horizontal & vertical) with stable 6 mm shadow', async () => {
    const report = await session.page.evaluate(async () => {
      const {
        React,
        createRoot,
        createDefaultUnifiedDocument,
        createUnifiedEditorStore,
        UnifiedStageCanvas,
        UnifiedObjectNode,
        EMPTY_ASSET_REGISTRY,
        ImageCache,
        exportUnifiedPage,
        exportUnifiedPages,
      } = globalThis.__UI3_TEXT__;

      const compareCanvases = (a, b) => {
        const ctxA = a.getContext('2d', { willReadFrequently: true });
        const ctxB = b.getContext('2d', { willReadFrequently: true });
        const dA = ctxA.getImageData(0, 0, a.width, a.height).data;
        const dB = ctxB.getImageData(0, 0, b.width, b.height).data;
        let rgbaDiff = 0;
        let crossThresholdDiff = 0;
        const inkBox = (data, w, h) => {
          let minX = w, maxX = -1, minY = h, maxY = -1;
          for (let y = 0; y < h; y++) {
            for (let x = 0; x < w; x++) {
              const i = (y * w + x) * 4;
              if (data[i] < 245 || data[i + 1] < 245 || data[i + 2] < 245) {
                if (x < minX) minX = x;
                if (x > maxX) maxX = x;
                if (y < minY) minY = y;
                if (y > maxY) maxY = y;
              }
            }
          }
          return { minX, maxX, minY, maxY };
        };
        for (let i = 0; i < dA.length; i += 4) {
          if (dA[i] !== dB[i] || dA[i + 1] !== dB[i + 1] || dA[i + 2] !== dB[i + 2]) {
            rgbaDiff++;
            const lA = 0.299 * dA[i] + 0.587 * dA[i + 1] + 0.114 * dA[i + 2];
            const lB = 0.299 * dB[i] + 0.587 * dB[i + 1] + 0.114 * dB[i + 2];
            if ((lA < 128) !== (lB < 128)) crossThresholdDiff++;
          }
        }
        return {
          rgbaDiff,
          crossThresholdDiff,
          inkA: inkBox(dA, a.width, a.height),
          inkB: inkBox(dB, b.width, b.height),
        };
      };

      const renderKonvaAtDpi = async (doc, targetDpi) => {
        const host = document.getElementById('root');
        host.innerHTML = '';
        const cache = new ImageCache();
        const pxPerMmStage = 4;
        const pxPerMmTarget = targetDpi / 25.4;
        const zoom = pxPerMmTarget / pxPerMmStage;
        const paperW = Math.round(doc.canvas.width_mm * pxPerMmTarget);
        const paperH = Math.round(doc.canvas.height_mm * pxPerMmTarget);
        const root = createRoot(host);
        root.render(
          React.createElement(UnifiedStageCanvas, {
            document: doc,
            selectedIds: [],
            width: paperW + 80,
            height: paperH + 80,
            viewport: { zoom, panX: 20, panY: 20 },
            autoFitOnMount: false,
            showRulers: false,
            showSafeArea: false,
            showBleed: false,
            showGuides: false,
            assets: EMPTY_ASSET_REGISTRY,
            imageCache: cache,
            renderObjectNode: (props) =>
              React.createElement(UnifiedObjectNode, {
                object: props.object,
                colorMode: doc.color_mode,
                pxPerMm: props.pxPerMm,
                interactive: false,
                groups: doc.groups,
                assets: EMPTY_ASSET_REGISTRY,
                imageCache: cache,
                dpi: doc.canvas.dpi,
                canvasSpec: doc.canvas,
                dataContext: { row: {}, sequence: doc.sequence, index: 0 },
                onSelect: props.onSelect,
                onDragStart: props.onDragStart,
                onDragMove: props.onDragMove,
                onDragEnd: props.onDragEnd,
                onDoubleClick: props.onDoubleClick,
                registerNodeRef: props.registerNodeRef,
              }),
          }),
        );
        await new Promise((r) => setTimeout(r, 120));
        const stages = globalThis.Konva?.stages || [];
        const stage = stages[stages.length - 1];
        const firstId = doc.objects[0]?.id;
        const node = firstId ? stage?.findOne(`#${firstId}`) : null;
        const layer = node?.getLayer();
        const originPt = node?.getParent()?.getAbsoluteTransform().point({ x: 0, y: 0 }) ?? {
          x: 20,
          y: 20,
        };
        const rawLayer = (layer || stage).toCanvas({
          x: originPt.x,
          y: originPt.y,
          width: paperW,
          height: paperH,
          pixelRatio: 1,
        });
        const snapped = document.createElement('canvas');
        snapped.width = paperW;
        snapped.height = paperH;
        const sctx = snapped.getContext('2d', { willReadFrequently: true });
        sctx.fillStyle = '#ffffff';
        sctx.fillRect(0, 0, paperW, paperH);
        sctx.drawImage(rawLayer, 0, 0);
        root.unmount();
        return snapped;
      };

      const decodePngToCanvas = async (base64) => {
        const img = await new Promise((resolve, reject) => {
          const el = new Image();
          el.onload = () => resolve(el);
          el.onerror = reject;
          el.src = `data:image/png;base64,${base64}`;
        });
        const c = document.createElement('canvas');
        c.width = img.naturalWidth || img.width;
        c.height = img.naturalHeight || img.height;
        const ctx = c.getContext('2d', { willReadFrequently: true });
        ctx.fillStyle = '#ffffff';
        ctx.fillRect(0, 0, c.width, c.height);
        ctx.drawImage(img, 0, 0);
        return c;
      };

      const out = {};
      for (const vertical of [false, true]) {
        const base = createDefaultUnifiedDocument({
          colorMode: 'full_color',
          widthMm: vertical ? 24 : 50,
          heightMm: vertical ? 65 : 24,
          dpi: 300,
          bleedMm: 0,
        });
        base.canvas.orientation = vertical ? 'portrait' : 'landscape';
        base.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
        const store = createUnifiedEditorStore(base);
        store.getState().createAndAddObject('text', {
          content: 'WWWWWWWWWWWW',
          x_mm: 3,
          y_mm: 3,
          width_mm: vertical ? 16 : 44,
          height_mm: vertical ? 58 : 16,
          font_size_mm: 4,
          vertical,
          color: '#000000',
        });
        const doc = store.getState().document;

        const single = await exportUnifiedPage(
          doc,
          { dpiOverride: 320, includeBleed: false, encodePng: false },
          {},
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const batch = await exportUnifiedPages(
          doc,
          {},
          { dpiOverride: 320, includeBleed: false },
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const batchCanvas = await decodePngToCanvas(batch.pages[0].pngBase64);
        const konvaCanvas = await renderKonvaAtDpi(doc, 320);

        out[vertical ? 'vertical' : 'horizontal'] = {
          singleVsBatch: compareCanvases(single.canvas, batchCanvas),
          canvasVsSingle: compareCanvases(konvaCanvas, single.canvas),
        };
      }

      // Shadow offset stability check at doc 300 dpi vs VC 320 dpi: 6 mm shadow must stay ~6.0 mm in output
      const shadowBase = createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 50,
        heightMm: 24,
        dpi: 300,
        bleedMm: 0,
      });
      const shadowStore = createUnifiedEditorStore(shadowBase);
      shadowStore.getState().createAndAddObject('text', {
        content: 'A',
        x_mm: 5,
        y_mm: 4,
        width_mm: 20,
        height_mm: 10,
        font_size_mm: 6,
        color: '#000000',
        color_deco: {
          style: 'shadow',
          stroke_color: '#000000',
          stroke_width_mm: 0,
          shadow_color: '#ff0000',
          shadow_offset_x_mm: 6,
          shadow_offset_y_mm: 0,
          shadow_blur_mm: 0,
          shadow_opacity: 1,
        },
      });
      const shadowDoc = shadowStore.getState().document;
      const shadowSingle = await exportUnifiedPage(
        shadowDoc,
        { dpiOverride: 320, encodePng: false },
        {},
        { assets: EMPTY_ASSET_REGISTRY },
      );
      const sCtx = shadowSingle.canvas.getContext('2d', { willReadFrequently: true });
      const sData = sCtx.getImageData(0, 0, shadowSingle.canvas.width, shadowSingle.canvas.height).data;
      let blackMinX = shadowSingle.canvas.width;
      let redMinX = shadowSingle.canvas.width;
      for (let y = 0; y < shadowSingle.canvas.height; y++) {
        for (let x = 0; x < shadowSingle.canvas.width; x++) {
          const i = (y * shadowSingle.canvas.width + x) * 4;
          const r = sData[i], g = sData[i + 1], b = sData[i + 2];
          if (r < 60 && g < 60 && b < 60 && x < blackMinX) blackMinX = x;
          if (r > 180 && g < 80 && b < 80 && x < redMinX) redMinX = x;
        }
      }
      out.shadowOffsetMm = (redMinX - blackMinX) / (320 / 25.4);
      return out;
    });

    for (const orient of ['horizontal', 'vertical']) {
      const r = report[orient];
      assert.equal(
        r.singleVsBatch.rgbaDiff,
        0,
        `${orient}: single vs batch must be 0 RGBA diff, got ${r.singleVsBatch.rgbaDiff}`,
      );
      assert.equal(
        r.canvasVsSingle.crossThresholdDiff,
        0,
        `${orient}: visible canvas vs 320dpi output cross-threshold diff must be 0 (was 242/96 before fix), got ${r.canvasVsSingle.crossThresholdDiff} (rgbaDiff=${r.canvasVsSingle.rgbaDiff})`,
      );
      assert.ok(
        Math.abs(r.canvasVsSingle.inkA.minX - r.canvasVsSingle.inkB.minX) <= 1 &&
          Math.abs(r.canvasVsSingle.inkA.maxX - r.canvasVsSingle.inkB.maxX) <= 1 &&
          Math.abs(r.canvasVsSingle.inkA.minY - r.canvasVsSingle.inkB.minY) <= 1 &&
          Math.abs(r.canvasVsSingle.inkA.maxY - r.canvasVsSingle.inkB.maxY) <= 1,
        `${orient}: ink bounds mismatch canvas=${JSON.stringify(r.canvasVsSingle.inkA)} vs single=${JSON.stringify(r.canvasVsSingle.inkB)}`,
      );
    }
    // Shadow offset must remain 6.0 mm (within +/- 0.25 mm), NOT inflated to 6.4 mm!
    assert.ok(
      Math.abs(report.shadowOffsetMm - 6.0) <= 0.25,
      `shadow offset at 300->320 dpi drifted to ${report.shadowOffsetMm.toFixed(3)} mm (expected ~6.0 mm)`,
    );
  });
});
