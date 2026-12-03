import assert from 'node:assert/strict';
import { after, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('R3 editor autofit, effects, locale, and bounds pixel verification', { timeout: 120_000 }, async () => {
  const session = await openTextFrameSession();

  it('B3: shuffled record browsing and 3 save/restore cycles yield pixel-identical output for record X', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const rows = [{ col: 'X' }, { col: 'W'.repeat(16) }, { col: 'M'.repeat(24) }];
      const dataView = {
        allRows: rows,
        visibleRows: rows.map((row, sourceIndex) => ({ sourceIndex, row, copies: 1 })),
        visibleIndices: [0, 1, 2],
        selectedIndices: [],
        totalRows: 3,
        visibleCount: 3,
        selectedCount: 0,
      };

      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 60,
        heightMm: 20,
        dpi: 300,
        marginPreset: 'small',
        bleedMm: 0,
      });
      const store = H.createUnifiedEditorStore(doc);
      store.getState().setTextMeasureContext({ row: rows[0], index: 0 });
      const created = store.getState().createAndAddObject('text', {
        content: '{{col}}',
        font_size_mm: 4,
        x_mm: 40,
        y_mm: 6,
      });
      const id = created.value.id;
      store.getState().setObjectsAutoFit([id], true);
      store.getState().updateObject(id, { x_mm: 42.045 });
      store.getState().markSaved();

      const decodeInkAndBytes = async (base64) => {
        const img = new Image();
        await new Promise((resolve, reject) => {
          img.onload = resolve;
          img.onerror = reject;
          img.src = `data:image/png;base64,${base64}`;
        });
        const c = document.createElement('canvas');
        c.width = img.naturalWidth;
        c.height = img.naturalHeight;
        const ctx = c.getContext('2d', { willReadFrequently: true });
        ctx.drawImage(img, 0, 0);
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
        let minX = c.width;
        let maxX = -1;
        for (let y = 0; y < c.height; y++) {
          for (let x = 0; x < c.width; x++) {
            const i = (y * c.width + x) * 4;
            if (d[i + 3] > 20 && (d[i] < 200 || d[i + 1] < 200 || d[i + 2] < 200)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
            }
          }
        }
        return { base64, minX, maxX, width: c.width, height: c.height };
      };

      const renderBatch = async (d) => {
        const batch = await H.exportUnifiedPages(
          d,
          { dataView, now: new Date('2026-06-15T00:00:00') },
          { dpiOverride: 300, includeBleed: false, rasterizeMonochrome: false, draft: false },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        return {
          rec0: await decodeInkAndBytes(batch.pages[0].pngBase64),
          rec1: await decodeInkAndBytes(batch.pages[1].pngBase64),
        };
      };

      const baselineJson = JSON.stringify(store.getState().document);
      const baselineObj = store.getState().document.objects.find((o) => o.id === id);
      const baselineBatch = await renderBatch(store.getState().document);
      const baselineRev = store.getState().revision;
      const baselinePast = store.getState().past.length;

      // Shuffle browsing across records (read-only context switch; effective layout adapts per record)
      const browsedFonts = new Map();
      for (const idx of [1, 2, 0, 2, 1, 0]) {
        store.getState().setTextMeasureContext({ row: rows[idx], index: idx });
        const eff = H.resolveEffectiveDocumentLayout(store.getState().document, {
          row: rows[idx],
          index: idx,
        }).objectsById.get(id)?.effectiveObject;
        if (eff && eff.type === 'text') browsedFonts.set(idx, eff.font_size_mm);
      }
      if (!((browsedFonts.get(0) ?? 0) > (browsedFonts.get(1) ?? 0))) {
        throw new Error(`Expected record 0 font > record 1 font, got ${JSON.stringify([...browsedFonts])}`);
      }
      const afterBrowseJson = JSON.stringify(store.getState().document);
      const afterBrowseBatch = await renderBatch(store.getState().document);
      const afterBrowseRev = store.getState().revision;
      const afterBrowsePast = store.getState().past.length;

      // 3 save/restore cycles into fresh stores
      const cycleSnapshots = [];
      let serialized = afterBrowseJson;
      for (let cycle = 0; cycle < 3; cycle += 1) {
        const restoredStore = H.createUnifiedEditorStore();
        restoredStore.getState().setTextMeasureContext({ row: rows[0], index: 0 });
        const loadRes = restoredStore.getState().loadDocument(serialized);
        const restoredDoc = restoredStore.getState().document;
        const restoredBatch = await renderBatch(restoredDoc);
        serialized = JSON.stringify(restoredDoc);
        cycleSnapshots.push({
          ok: loadRes.ok,
          docJson: serialized,
          rec0MinX: restoredBatch.rec0.minX,
          rec0ExactMatch: restoredBatch.rec0.base64 === baselineBatch.rec0.base64,
          rec1ExactMatch: restoredBatch.rec1.base64 === baselineBatch.rec1.base64,
        });
      }

      return {
        baselineJson,
        afterBrowseJson,
        baselineAnchor: baselineObj.auto_fit_anchor,
        baselineRev,
        afterBrowseRev,
        baselinePast,
        afterBrowsePast,
        baselineRec0MinX: baselineBatch.rec0.minX,
        afterBrowseRec0MinX: afterBrowseBatch.rec0.minX,
        afterBrowseRec0Exact: afterBrowseBatch.rec0.base64 === baselineBatch.rec0.base64,
        afterBrowseRec1Exact: afterBrowseBatch.rec1.base64 === baselineBatch.rec1.base64,
        cycleSnapshots,
      };
    });

    assert.ok(out.baselineAnchor && Number.isFinite(out.baselineAnchor.x_mm));
    assert.equal(out.afterBrowseJson, out.baselineJson);
    assert.equal(out.afterBrowseRev, out.baselineRev);
    assert.equal(out.afterBrowsePast, out.baselinePast);
    assert.equal(out.afterBrowseRec0MinX, out.baselineRec0MinX);
    assert.equal(out.afterBrowseRec0Exact, true);
    assert.equal(out.afterBrowseRec1Exact, true);
    assert.ok(out.baselineRec0MinX > 400, `expected X near right side (>400px), got ${out.baselineRec0MinX}`);
    for (const [idx, snap] of out.cycleSnapshots.entries()) {
      assert.equal(snap.ok, true, `cycle ${idx} loadDocument failed`);
      assert.equal(snap.docJson, out.baselineJson, `cycle ${idx} document drifted`);
      assert.equal(snap.rec0MinX, out.baselineRec0MinX, `cycle ${idx} minX drifted`);
      assert.equal(snap.rec0ExactMatch, true, `cycle ${idx} rec0 pixels differed`);
      assert.equal(snap.rec1ExactMatch, true, `cycle ${idx} rec1 pixels differed`);
    }
  });

  it('B5: auto-fit and bounds checking account for stroke, shadow, blur, and mono effects without clipping', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const measureExportInk = async (doc) => {
        const page = await H.exportUnifiedPage(
          doc,
          { now: new Date('2026-06-15T00:00:00') },
          { dpiOverride: 300, includeBleed: false, rasterizeMonochrome: false, draft: false },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        const img = new Image();
        await new Promise((resolve, reject) => {
          img.onload = resolve;
          img.onerror = reject;
          img.src = `data:image/png;base64,${page.pngBase64}`;
        });
        const c = document.createElement('canvas');
        c.width = img.naturalWidth;
        c.height = img.naturalHeight;
        const ctx = c.getContext('2d', { willReadFrequently: true });
        ctx.drawImage(img, 0, 0);
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
        let minX = c.width;
        let maxX = -1;
        let minY = c.height;
        let maxY = -1;
        let edgeTouchCount = 0;
        for (let y = 0; y < c.height; y++) {
          for (let x = 0; x < c.width; x++) {
            const i = (y * c.width + x) * 4;
            // Detect any non-white pixel (including faint shadow blur)
            if (d[i + 3] > 5 && (d[i] < 248 || d[i + 1] < 248 || d[i + 2] < 248)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
              if (x === 0 || y === 0 || x === c.width - 1 || y === c.height - 1) {
                edgeTouchCount += 1;
              }
            }
          }
        }
        const pxPerMm = 300 / 25.4;
        const safeLeftPx = Math.floor(doc.canvas.margins_mm.left * pxPerMm) - 1;
        const safeTopPx = Math.floor(doc.canvas.margins_mm.top * pxPerMm) - 1;
        const safeRightPx = Math.ceil((doc.canvas.width_mm - doc.canvas.margins_mm.right) * pxPerMm) + 1;
        const safeBottomPx = Math.ceil((doc.canvas.height_mm - doc.canvas.margins_mm.bottom) * pxPerMm) + 1;
        const issues = H.collectDocumentIssues(doc);
        return {
          width: c.width,
          height: c.height,
          minX,
          maxX,
          minY,
          maxY,
          edgeTouchCount,
          safeLeftPx,
          safeTopPx,
          safeRightPx,
          safeBottomPx,
          issueIds: issues.map((it) => it.id),
          warnings: page.warnings,
        };
      };

      const runAutoFitCase = async (name, colorMode, patch) => {
        const doc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 65,
          heightMm: 18,
          dpi: 300,
          marginPreset: 'none',
          bleedMm: 0,
        });
        doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', {
          content: 'HH',
          font_size_mm: 10,
          x_mm: 10,
          y_mm: 2,
          ...patch,
        });
        if (!created.ok) throw new Error(`create failed for ${name}: ${JSON.stringify(created)}`);
        const id = created.value.id;
        store.getState().setObjectsAutoFit([id], true);
        const finalDoc = store.getState().document;
        const obj = finalDoc.objects.find((o) => o.id === id);
        const ink = await measureExportInk(finalDoc);
        return { name, fontMm: obj.font_size_mm, box: { x: obj.x_mm, y: obj.y_mm, w: obj.width_mm, h: obj.height_mm }, ...ink };
      };

      const cases = [
        await runAutoFitCase('bicolor-4mm-stroke', 'bicolor_black_red', {
          color: '#000000',
          color_deco: {
            style: 'outline',
            stroke_color: '#D62828',
            stroke_width_mm: 4,
            shadow_color: '#000000',
            shadow_offset_x_mm: 0,
            shadow_offset_y_mm: 0,
            shadow_blur_mm: 0,
            shadow_opacity: 1,
          },
        }),
        await runAutoFitCase('fullcolor-4mm-stroke', 'full_color', {
          color: '#000000',
          color_deco: {
            style: 'outline',
            stroke_color: '#D62828',
            stroke_width_mm: 4,
            shadow_color: '#000000',
            shadow_offset_x_mm: 0,
            shadow_offset_y_mm: 0,
            shadow_blur_mm: 0,
            shadow_opacity: 1,
          },
        }),
        await runAutoFitCase('fullcolor-4mm-shadow-blur', 'full_color', {
          color: '#000000',
          color_deco: {
            style: 'shadow',
            stroke_color: '#000000',
            stroke_width_mm: 0,
            shadow_color: '#000000',
            shadow_offset_x_mm: 0,
            shadow_offset_y_mm: 4,
            shadow_blur_mm: 1,
            shadow_opacity: 0.9,
          },
        }),
        await runAutoFitCase('fullcolor-rotated-shadow-outline', 'full_color', {
          color: '#000000',
          rotation_deg: 30,
          color_deco: {
            style: 'shadow_outline',
            stroke_color: '#1976D2',
            stroke_width_mm: 1.5,
            shadow_color: '#000000',
            shadow_offset_x_mm: 2,
            shadow_offset_y_mm: 2,
            shadow_blur_mm: 0.8,
            shadow_opacity: 0.85,
          },
        }),
        await runAutoFitCase('mono-outline-2mm', 'monochrome', {
          mono_effect: 'outline',
          outline_width_mm: 2,
        }),
        await runAutoFitCase('mono-surround-1.5mm', 'monochrome', {
          mono_effect: 'surround',
          outline_width_mm: 1.5,
        }),
        await runAutoFitCase('mono-shadow-3mm-down', 'monochrome', {
          mono_effect: 'shadow',
          mono_shadow_x_mm: 0,
          mono_shadow_y_mm: 3,
        }),
      ];

      // Non-auto-fit styled text placed inside safe area by box, but effects spill outside paper/margin
      const manualDoc = H.createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 65,
        heightMm: 18,
        dpi: 300,
        marginPreset: 'none',
        bleedMm: 0,
      });
      manualDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      const mStore = H.createUnifiedEditorStore(manualDoc);
      const mCreated = mStore.getState().createAndAddObject('text', {
        content: 'HH',
        font_size_mm: 10,
        x_mm: 10,
        y_mm: 2,
        color_deco: {
          style: 'shadow',
          stroke_color: '#000000',
          stroke_width_mm: 0,
          shadow_color: '#000000',
          shadow_offset_x_mm: 0,
          shadow_offset_y_mm: 6,
          shadow_blur_mm: 0.5,
          shadow_opacity: 0.9,
        },
      });
      const mFinalDoc = mStore.getState().document;
      const mObj = mFinalDoc.objects.find((o) => o.id === mCreated.value.id);
      const manualInk = await measureExportInk(mFinalDoc);

      return { cases, manual: { box: { x: mObj.x_mm, y: mObj.y_mm, w: mObj.width_mm, h: mObj.height_mm }, ...manualInk } };
    });

    for (const c of out.cases) {
      assert.equal(c.edgeTouchCount, 0, `${c.name}: ink touched canvas edge (${JSON.stringify(c)})`);
      assert.ok(c.minX >= c.safeLeftPx, `${c.name}: minX ${c.minX} < safeLeft ${c.safeLeftPx}`);
      assert.ok(c.maxX <= c.safeRightPx, `${c.name}: maxX ${c.maxX} > safeRight ${c.safeRightPx}`);
      assert.ok(c.minY >= c.safeTopPx, `${c.name}: minY ${c.minY} < safeTop ${c.safeTopPx}`);
      assert.ok(c.maxY <= c.safeBottomPx, `${c.name}: maxY ${c.maxY} > safeBottom ${c.safeBottomPx}`);
      assert.deepEqual(c.issueIds, [], `${c.name}: expected 0 issues, got ${JSON.stringify(c.issueIds)}`);
    }
    assert.ok(
      out.manual.issueIds.some((id) => id.includes('paper_overflow') || id.includes('margin_overflow')),
      `manual styled text spilling shadow must trigger overflow issue, got ${JSON.stringify(out.manual)}`,
    );
  });

  it('Locale parity: visible Konva canvas, measurement canvas, and export canvas share identical glyph width and ink bounds under html lang=zh-CN', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const prevLang = document.documentElement.lang;
      document.documentElement.lang = 'zh-CN';
      try {
        const doc = H.createDefaultUnifiedDocument({
          colorMode: 'bicolor_black_red',
          widthMm: 61,
          heightMm: 24,
          dpi: 300,
          marginPreset: 'none',
          bleedMm: 0,
        });
        doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const store = H.createUnifiedEditorStore(doc);
        const created = store.getState().createAndAddObject('text', {
          content: 'H',
          font_family: 'sans-serif',
          font_size_mm: 20,
          color: '#D62828',
          x_mm: 5,
          y_mm: 1,
        });
        const id = created.value.id;
        store.getState().setObjectsAutoFit([id], true);
        const curDoc = store.getState().document;
        const obj = curDoc.objects.find((o) => o.id === id);

        // Mount real visible Konva stage
        const cache = new H.ImageCache();
        const rootEl = document.getElementById('root');
        rootEl.innerHTML = '';
        const root = H.createRoot(rootEl);
        root.render(
          H.React.createElement(H.UnifiedStageCanvas, {
            document: curDoc,
            selectedIds: [],
            width: 900,
            height: 400,
            viewport: { zoom: 2, panX: 40, panY: 40 },
            autoFitOnMount: false,
            showRulers: false,
            showSafeArea: false,
            showBleed: false,
            showGuides: false,
            assets: H.EMPTY_ASSET_REGISTRY,
            imageCache: cache,
            renderObjectNode: (props) =>
              H.React.createElement(H.UnifiedObjectNode, {
                object: props.object,
                colorMode: curDoc.color_mode,
                pxPerMm: props.pxPerMm,
                interactive: false,
                groups: curDoc.groups,
                assets: H.EMPTY_ASSET_REGISTRY,
                imageCache: cache,
                dpi: curDoc.canvas.dpi,
                canvasSpec: curDoc.canvas,
                dataContext: { row: {}, sequence: curDoc.sequence, index: 0 },
                onSelect: props.onSelect,
                onDragStart: props.onDragStart,
                onDragMove: props.onDragMove,
                onDragEnd: props.onDragEnd,
                onDoubleClick: props.onDoubleClick,
                registerNodeRef: props.registerNodeRef,
              }),
          }),
        );
        await new Promise((r) => setTimeout(r, 150));

        const stage = globalThis.Konva?.stages?.[0];
        const node = stage?.findOne(`#${id}`);
        const layer = node?.getLayer();
        const visibleCanvas = layer?.getCanvas()?._canvas;
        const pixelRatio = layer?.getCanvas()?.getPixelRatio?.() ?? window.devicePixelRatio ?? 1;
        const parentAbs = node?.getParent()?.getAbsoluteTransform();
        const originPt = parentAbs.point({ x: 0, y: 0 });
        const pxPerMmStage = 4; // DEFAULT_SCREEN_PX_PER_MM
        const farPt = parentAbs.point({ x: curDoc.canvas.width_mm * pxPerMmStage, y: curDoc.canvas.height_mm * pxPerMmStage });

        // Compare direct glyph measurement on visible DOM canvas vs store measure ctx vs export canvas
        const probeFont = '400 240px sans-serif';
        const visCtx = visibleCanvas.getContext('2d', { willReadFrequently: true });
        visCtx.save();
        visCtx.font = probeFont;
        const visibleWidthPx = visCtx.measureText('H').width;
        visCtx.restore();

        const measCtx = H.getTextMeasureContext();
        measCtx.font = probeFont;
        const measureWidthPx = measCtx.measureText('H').width;

        const exported = await H.exportUnifiedPage(
          curDoc,
          { dpiOverride: 300, includeBleed: false, encodePng: false },
          { now: new Date('2026-06-15T00:00:00') },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        const expCtx = exported.canvas.getContext('2d', { willReadFrequently: true });
        expCtx.save();
        expCtx.font = probeFont;
        const exportWidthPx = expCtx.measureText('H').width;
        expCtx.restore();

        // Measure visible Konva layer ink in label mm
        const visData = visCtx.getImageData(0, 0, visibleCanvas.width, visibleCanvas.height).data;
        let vMinX = visibleCanvas.width, vMaxX = -1, vMinY = visibleCanvas.height, vMaxY = -1;
        for (let y = 0; y < visibleCanvas.height; y++) {
          for (let x = 0; x < visibleCanvas.width; x++) {
            const i = (y * visibleCanvas.width + x) * 4;
            if (visData[i + 3] > 20) {
              if (x < vMinX) vMinX = x;
              if (x > vMaxX) vMaxX = x;
              if (y < vMinY) vMinY = y;
              if (y > vMaxY) vMaxY = y;
            }
          }
        }
        const ox = originPt.x * pixelRatio;
        const oy = originPt.y * pixelRatio;
        const spanCanvasX = (farPt.x - originPt.x) * pixelRatio;
        const spanCanvasY = (farPt.y - originPt.y) * pixelRatio;
        const visibleInkMm = {
          left: ((vMinX - ox) / spanCanvasX) * curDoc.canvas.width_mm,
          right: ((vMaxX + 1 - ox) / spanCanvasX) * curDoc.canvas.width_mm,
          top: ((vMinY - oy) / spanCanvasY) * curDoc.canvas.height_mm,
          bottom: ((vMaxY + 1 - oy) / spanCanvasY) * curDoc.canvas.height_mm,
        };

        // Measure export ink in label mm
        const expData = expCtx.getImageData(0, 0, exported.canvas.width, exported.canvas.height).data;
        let eMinX = exported.canvas.width, eMaxX = -1, eMinY = exported.canvas.height, eMaxY = -1;
        for (let y = 0; y < exported.canvas.height; y++) {
          for (let x = 0; x < exported.canvas.width; x++) {
            const i = (y * exported.canvas.width + x) * 4;
            if (expData[i + 3] > 20 && (expData[i] < 240 || expData[i + 1] < 240 || expData[i + 2] < 240)) {
              if (x < eMinX) eMinX = x;
              if (x > eMaxX) eMaxX = x;
              if (y < eMinY) eMinY = y;
              if (y > eMaxY) eMaxY = y;
            }
          }
        }
        const exportInkMm = {
          left: (eMinX / exported.canvas.width) * curDoc.canvas.width_mm,
          right: ((eMaxX + 1) / exported.canvas.width) * curDoc.canvas.width_mm,
          top: (eMinY / exported.canvas.height) * curDoc.canvas.height_mm,
          bottom: ((eMaxY + 1) / exported.canvas.height) * curDoc.canvas.height_mm,
        };

        root.unmount();
        return {
          fontMm: obj.font_size_mm,
          visibleWidthPx,
          measureWidthPx,
          exportWidthPx,
          visibleInkMm,
          exportInkMm,
        };
      } finally {
        document.documentElement.lang = prevLang;
      }
    });

    assert.ok(
      Math.abs(out.visibleWidthPx - out.measureWidthPx) < 1e-3,
      `visible vs measure glyph width drift: visible=${out.visibleWidthPx} measure=${out.measureWidthPx}`,
    );
    assert.ok(
      Math.abs(out.visibleWidthPx - out.exportWidthPx) < 1e-3,
      `visible vs export glyph width drift: visible=${out.visibleWidthPx} export=${out.exportWidthPx}`,
    );
    for (const side of ['left', 'right', 'top', 'bottom']) {
      assert.ok(
        Math.abs(out.visibleInkMm[side] - out.exportInkMm[side]) < 0.25,
        `visible vs export ink ${side} mismatch: visible=${out.visibleInkMm[side]} export=${out.exportInkMm[side]} (${JSON.stringify(out)})`,
      );
    }
  });

  it('Live datetime refresh: at_print datetime redraws visible Konva canvas across real ticks without dirtying document or history', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 60,
        heightMm: 20,
        dpi: 300,
        marginPreset: 'small',
        bleedMm: 0,
      });
      const store = H.createUnifiedEditorStore(doc);
      const created = store.getState().createAndAddObject('datetime', {
        dt_format: 'HH:mm:ss',
        dt_update_mode: 'at_print',
        font_size_mm: 4,
        x_mm: 5,
        y_mm: 4,
      });
      const id = created.value.id;
      store.getState().setObjectsAutoFit([id], true);
      store.getState().markSaved();
      const cache = new H.ImageCache();

      let latestTick = null;
      function LiveClockApp() {
        const [state, setState] = H.React.useState(() => store.getState());
        H.React.useEffect(() => store.subscribe(setState), []);
        const liveNow = H.useLiveDateTimeClock(state.document);
        latestTick = liveNow ? liveNow.getSeconds() : null;
        const dataContext = H.React.useMemo(
          () => ({ row: {}, sequence: state.document.sequence, index: 0, ...(liveNow ? { now: liveNow } : {}) }),
          [state.document.sequence, liveNow],
        );
        return H.React.createElement(H.UnifiedStageCanvas, {
          document: state.document,
          selectedIds: [],
          width: 900,
          height: 400,
          viewport: { zoom: 2, panX: 40, panY: 40 },
          autoFitOnMount: false,
          showRulers: false,
          showSafeArea: false,
          showBleed: false,
          showGuides: false,
          assets: H.EMPTY_ASSET_REGISTRY,
          imageCache: cache,
          renderObjectNode: (props) =>
            H.React.createElement(H.UnifiedObjectNode, {
              object: props.object,
              colorMode: state.document.color_mode,
              pxPerMm: props.pxPerMm,
              interactive: false,
              groups: state.document.groups,
              assets: H.EMPTY_ASSET_REGISTRY,
              imageCache: cache,
              dpi: state.document.canvas.dpi,
              canvasSpec: state.document.canvas,
              dataContext,
              onSelect: props.onSelect,
              onDragStart: props.onDragStart,
              onDragMove: props.onDragMove,
              onDragEnd: props.onDragEnd,
              onDoubleClick: props.onDoubleClick,
              registerNodeRef: props.registerNodeRef,
            }),
        });
      }

      const rootEl = document.getElementById('root');
      rootEl.innerHTML = '';
      const root = H.createRoot(rootEl);
      root.render(H.React.createElement(LiveClockApp));
      await new Promise((r) => setTimeout(r, 150));

      const snapshotCanvasPng = () => {
        const stage = globalThis.Konva?.stages?.[0];
        const layer = stage?.findOne(`#${id}`)?.getLayer();
        return layer?.getCanvas()?._canvas?.toDataURL('image/png') ?? '';
      };

      const secBefore = latestTick;
      const pngBefore = snapshotCanvasPng();
      const revBefore = store.getState().revision;
      const pastBefore = store.getState().past.length;
      const docJsonBefore = JSON.stringify(store.getState().document);

      // Wait ~1.25s for real wall-clock second tick
      await new Promise((r) => setTimeout(r, 1250));

      const secAfter = latestTick;
      const pngAfter = snapshotCanvasPng();
      const revAfter = store.getState().revision;
      const dirtyAfter = H.selectUnifiedIsDirty(store.getState());
      const pastAfter = store.getState().past.length;
      const docJsonAfter = JSON.stringify(store.getState().document);

      root.unmount();
      return {
        secBefore,
        secAfter,
        canvasRedrawn: pngBefore !== pngAfter && pngBefore.length > 0 && pngAfter.length > 0,
        revSame: revBefore === revAfter,
        dirtyAfter,
        pastSame: pastBefore === pastAfter,
        docUnchanged: docJsonBefore === docJsonAfter,
      };
    });

    assert.notEqual(out.secAfter, out.secBefore, `expected second tick to advance: ${JSON.stringify(out)}`);
    assert.equal(out.canvasRedrawn, true, 'expected Konva canvas bitmap to visibly redraw on second tick');
    assert.equal(out.revSame, true);
    assert.equal(out.dirtyAfter, false);
    assert.equal(out.pastSame, true);
    assert.equal(out.docUnchanged, true);
  });

  it('Bounds & export parity: rotated circle has 0 false overflow, arc reports specific reason, 3 truncations all appear, and single PNG warns in all 3 modes', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const circleIssuesByMode = {};
      const pngWarnByMode = {};
      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        // 1. 10mm rotated circle at x=1.2mm with 1mm margins
        const cDoc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 65,
          heightMm: 18,
          dpi: 300,
          marginPreset: 'none',
          bleedMm: 0,
        });
        cDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const cStore = H.createUnifiedEditorStore(cDoc);
        cStore.getState().createAndAddObject('shape', {
          shape_kind: 'ellipse',
          x_mm: 1.2,
          y_mm: 4,
          width_mm: 10,
          height_mm: 10,
          rotation_deg: 45,
          fill_pattern: 'solid',
          fill_color: '#000000',
          stroke_color: 'none',
          stroke_width_mm: 0,
        });
        circleIssuesByMode[colorMode] = H.collectDocumentIssues(cStore.getState().document).map((i) => i.code);

        // 2. Overflowing rect exported via single-page exportUnifiedPng
        const oDoc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm: 20,
          dpi: 300,
          marginPreset: 'none',
          bleedMm: 0,
        });
        oDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const oStore = H.createUnifiedEditorStore(oDoc);
        oStore.getState().createAndAddObject('shape', {
          shape_kind: 'rect',
          x_mm: -1,
          y_mm: 4,
          width_mm: 10,
          height_mm: 8,
          fill_pattern: 'solid',
          fill_color: '#000000',
        });
        const pngRes = await H.exportUnifiedPng(oStore.getState().document, {
          services: { assets: H.EMPTY_ASSET_REGISTRY },
          targetSpec: { draft: false, includeBleed: false, rasterizeMonochrome: false },
        });
        pngWarnByMode[colorMode] = pngRes.warnings;
      }

      // 3. Arc overflow specific reason + 3 truncated boxes
      const tDoc = H.createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 80,
        heightMm: 30,
        dpi: 300,
        marginPreset: 'small',
        bleedMm: 0,
      });
      const tStore = H.createUnifiedEditorStore(tDoc);
      tStore.getState().createAndAddObject('text', {
        content: '超长弧形测试内容超过弧线',
        x_mm: 4,
        y_mm: 4,
        width_mm: 54,
        height_mm: 18,
        font_size_mm: 5,
        text_path: 'arc',
        arc_radius_mm: 8,
        arc_degrees: 90,
        text_box_mode: 'clip',
        fix_frame_size: true,
      });
      for (const x of [4, 24, 44]) {
        tStore.getState().createAndAddObject('text', {
          content: '明显超出固定宽度的多处截断测试文字',
          x_mm: x,
          y_mm: 20,
          width_mm: 10,
          height_mm: 5,
          font_size_mm: 4.5,
          text_box_mode: 'clip',
          fix_frame_size: true,
        });
      }
      const textIssues = H.collectDocumentIssues(tStore.getState().document).map((i) => ({
        code: i.code,
        message: i.message,
        targetObjectId: i.targetObjectId,
      }));
      return { circleIssuesByMode, pngWarnByMode, textIssues };
    });

    for (const mode of ['monochrome', 'bicolor_black_red', 'full_color']) {
      assert.deepEqual(out.circleIssuesByMode[mode], [], `${mode} rotated circle false overflow`);
      assert.ok(
        out.pngWarnByMode[mode].includes('对象超出标签范围'),
        `${mode} exportUnifiedPng missing overflow warning: ${JSON.stringify(out.pngWarnByMode[mode])}`,
      );
    }
    const arcIssues = out.textIssues.filter((i) => i.code === 'arc_length_overflow');
    assert.equal(arcIssues.length, 1);
    assert.equal(arcIssues[0].message, '文字超出弧线，请调大半径或缩字');
    const truncIssues = out.textIssues.filter((i) => i.code === 'text_truncated');
    assert.equal(truncIssues.length, 3);
    assert.equal(new Set(truncIssues.map((i) => i.targetObjectId)).size, 3);
  });

  after(async () => {
    await session.close();
  });
});
