import assert from 'node:assert/strict';
import { after, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('UI3 text auto-fit real Chromium rendering, interaction, and 3-mode export', { timeout: 120_000 }, async () => {
  const session = await openTextFrameSession();

  it('A1: right-click context menu toggles auto-fit with checkmark, fills Y on wide label, X on narrow label, and shrinks oversized content with zero overflow', async () => {
    const setup = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 80,
        heightMm: 24,
        dpi: 300,
        marginPreset: 'small',
      });
      const store = H.createUnifiedEditorStore(doc);
      const created = store.getState().createAndAddObject('text', {
        content: 'AB',
        font_size_mm: 4,
        x_mm: 48,
        y_mm: 6,
      });
      const id = created.value.id;
      store.getState().selectObject(id);
      const cache = new H.ImageCache();

      function App() {
        const [state, setState] = H.React.useState(() => store.getState());
        H.React.useEffect(() => store.subscribe(setState), []);
        return H.React.createElement(H.UnifiedStageCanvas, {
          document: state.document,
          selectedIds: state.selectedIds,
          width: 900,
          height: 400,
          viewport: { zoom: 2, panX: 60, panY: 60 },
          autoFitOnMount: false,
          showRulers: false,
          assets: H.EMPTY_ASSET_REGISTRY,
          imageCache: cache,
          onSelectIds: (ids) => store.getState().setSelectedIds(ids),
          onBeginTransaction: (l) => store.getState().beginTransaction(l),
          onCommitTransaction: () => store.getState().commitTransaction(),
          onUpdateObjects: (updates) => store.getState().updateObjects(updates),
          onContextAction: (evt) => {
            if (evt.actionId === 'auto-fit') {
              const s = store.getState();
              const targets = s.document.objects.filter(
                (o) => s.selectedIds.includes(o.id) && (o.type === 'text' || o.type === 'datetime') && !o.locked,
              );
              const nextEnabled = !targets.every((o) => o.auto_fit === true);
              s.setObjectsAutoFit(targets.map((o) => o.id), nextEnabled);
            }
          },
          renderObjectNode: (props) =>
            H.React.createElement(H.UnifiedObjectNode, {
              object: props.object,
              colorMode: state.document.color_mode,
              pxPerMm: props.pxPerMm,
              interactive: props.interactive,
              groups: state.document.groups,
              assets: H.EMPTY_ASSET_REGISTRY,
              imageCache: cache,
              dpi: state.document.canvas.dpi,
              canvasSpec: state.document.canvas,
              dataContext: { row: {}, sequence: state.document.sequence, index: 0 },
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
      root.render(H.React.createElement(App));
      globalThis.__AF_ROOT__ = root;
      globalThis.__AF_STORE__ = store;
      globalThis.__AF_ID__ = id;
      await new Promise((r) => setTimeout(r, 150));

      const stage = globalThis.Konva?.stages?.[0];
      const node = stage?.findOne(`#${id}`);
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const abs = node.getAbsolutePosition();
      const obj = store.getState().document.objects.find((o) => o.id === id);
      return {
        clickPoint: { x: rect.left + abs.x, y: rect.top + abs.y },
        origCx: obj.x_mm + obj.width_mm / 2,
      };
    });

    try {
    // Right-click the text object to open real FloatingContextMenu
    await session.page.mouse.click(setup.clickPoint.x, setup.clickPoint.y, { button: 'right' });
    await session.page.waitForSelector('[data-testid="ctx-item-auto-fit"]');

    const menuBefore = await session.page.evaluate(() => {
      const btn = document.querySelector('[data-testid="ctx-item-auto-fit"]');
      return { text: btn?.textContent?.trim() ?? '', hasCheckSvg: Boolean(btn?.querySelector('svg')) };
    });
    assert.equal(menuBefore.text, '自动缩放');
    assert.equal(menuBefore.hasCheckSvg, false);

    // Click "自动缩放" -> turns auto_fit ON
    await session.page.click('[data-testid="ctx-item-auto-fit"]');
    await session.page.waitForTimeout(120);

    // Reopen context menu on fitted text to confirm checkmark is displayed
    const fittedCenter = await session.page.evaluate(() => {
      const stage = globalThis.Konva?.stages?.[0];
      const node = stage?.findOne(`#${globalThis.__AF_ID__}`);
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const abs = node.getAbsolutePosition();
      return { x: rect.left + abs.x, y: rect.top + abs.y };
    });
    await session.page.mouse.click(fittedCenter.x, fittedCenter.y, { button: 'right' });
    await session.page.waitForSelector('[data-testid="ctx-item-auto-fit"]');
    const menuAfter = await session.page.evaluate(() => {
      const btn = document.querySelector('[data-testid="ctx-item-auto-fit"]');
      return { text: btn?.textContent?.trim() ?? '', hasCheckSvg: Boolean(btn?.querySelector('svg')) };
    });
    assert.equal(menuAfter.text, '自动缩放');
    assert.equal(menuAfter.hasCheckSvg, true);
    await session.page.keyboard.press('Escape');

    // Inspect wide-label Y-fill, narrow-label X-fill, and shrink-down via real export ink bounds
    const results = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const store = globalThis.__AF_STORE__;
      const id = globalThis.__AF_ID__;

      const measureExportInkMm = async (doc) => {
        const res = await H.exportUnifiedPage(doc, { encodePng: false });
        const c = res.canvas;
        const d = c.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, c.width, c.height).data;
        let minX = c.width;
        let maxX = -1;
        let minY = c.height;
        let maxY = -1;
        for (let y = 0; y < c.height; y++) {
          for (let x = 0; x < c.width; x++) {
            const i = (y * c.width + x) * 4;
            if (d[i + 3] > 20 && (d[i] < 200 || d[i + 1] < 200 || d[i + 2] < 200)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        const pxPerMmX = c.width / res.widthMm;
        const pxPerMmY = c.height / res.heightMm;
        const issues = H.collectDocumentIssues(doc);
        const overflowCount = issues.filter(
          (it) => it.id === 'doc-paper-overflow' || it.id === 'doc-margin-overflow' || it.id === 'doc-text-truncated',
        ).length;
        const effLayout = H.resolveEffectiveDocumentLayout(doc);
        const effObj = effLayout.objectsById.get(id)?.effectiveObject ?? doc.objects.find((o) => o.id === id);
        return {
          fontSizeMm: effObj.font_size_mm,
          xMm: effObj.x_mm,
          yMm: effObj.y_mm,
          widthMm: effObj.width_mm,
          heightMm: effObj.height_mm,
          inkLeftMm: minX / pxPerMmX,
          inkRightMm: (maxX + 1) / pxPerMmX,
          inkTopMm: minY / pxPerMmY,
          inkBottomMm: (maxY + 1) / pxPerMmY,
          overflowCount,
        };
      };

      const wide = await measureExportInkMm(store.getState().document);

      // Push near right edge -> unfilled X center clamps back flush inside [1..79]
      store.getState().updateObject(id, { x_mm: 72 });
      const edgeClamped = await measureExportInkMm(store.getState().document);

      // Switch to narrow label 30x60mm -> should fill X [1..29]
      store.getState().updateCanvas({ width_mm: 30, height_mm: 60 });
      store.getState().updateObject(id, { content: 'NARROW LABEL TEXT' });
      const narrow = await measureExportInkMm(store.getState().document);

      // Oversized shrink-down: grow content significantly -> font shrinks, stays strictly inside [1..29]
      store.getState().updateObject(id, { content: 'SUPER LONG SHRINK DOWN LABEL CONTENT 2026' });
      const shrunk = await measureExportInkMm(store.getState().document);

      return { wide, edgeClamped, narrow, shrunk };
    });

    // Wide 80x24 (safe [1..79] x [1..23]): Y fills flush, X preserves center & stays inside
    assert.ok(results.wide.fontSizeMm > 12, `expected wide font > 12mm, got ${results.wide.fontSizeMm}`);
    assert.ok(Math.abs(results.wide.yMm - 1) < 0.1, `wide yMm=${results.wide.yMm}`);
    assert.ok(Math.abs(results.wide.yMm + results.wide.heightMm - 23) < 0.1);
    assert.ok(Math.abs(results.wide.xMm + results.wide.widthMm / 2 - setup.origCx) < 0.2);
    assert.ok(results.wide.inkTopMm >= 0.9 && results.wide.inkBottomMm <= 23.1);
    assert.ok(results.wide.inkLeftMm >= 0.9 && results.wide.inkRightMm <= 79.1);
    assert.equal(results.wide.overflowCount, 0);

    // Edge clamp: right edge clamped inside 79mm with zero overflow
    assert.ok(Math.abs(results.edgeClamped.xMm + results.edgeClamped.widthMm - 79) < 0.1);
    assert.ok(results.edgeClamped.inkRightMm <= 79.1);
    assert.equal(results.edgeClamped.overflowCount, 0);

    // Narrow 30x60 (safe [1..29] x [1..59]): X fills flush, ink inside printable area
    assert.ok(Math.abs(results.narrow.xMm - 1) < 0.1, `narrow xMm=${results.narrow.xMm}`);
    assert.ok(Math.abs(results.narrow.xMm + results.narrow.widthMm - 29) < 0.1);
    assert.ok(results.narrow.inkLeftMm >= 0.9 && results.narrow.inkRightMm <= 29.1);
    assert.ok(results.narrow.inkTopMm >= 0.9 && results.narrow.inkBottomMm <= 59.1);
    assert.equal(results.narrow.overflowCount, 0);

    // Shrunk long text: smaller font, still flush on X with zero overflow
    assert.ok(results.shrunk.fontSizeMm < results.narrow.fontSizeMm);
    assert.ok(results.shrunk.inkLeftMm >= 0.9 && results.shrunk.inkRightMm <= 29.1);
    assert.equal(results.shrunk.overflowCount, 0);
    } finally {
      await session.page.evaluate(() => {
        globalThis.__AF_ROOT__?.unmount();
        globalThis.__AF_ROOT__ = null;
      });
    }
  });

  it('A2: drag moves unfilled axis & snaps filled axis back visually; handle drag deactivates auto-fit and undoes in 1 step', async () => {
    const setup = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 80,
        heightMm: 24,
        dpi: 300,
        marginPreset: 'small',
      });
      const store = H.createUnifiedEditorStore(doc);
      const created = store.getState().createAndAddObject('text', {
        content: 'HI',
        font_size_mm: 4,
        x_mm: 18,
        y_mm: 6,
      });
      const id = created.value.id;
      store.getState().setObjectsAutoFit([id], true);
      store.getState().selectObject(id);
      const cache = new H.ImageCache();

      function App() {
        const [state, setState] = H.React.useState(() => store.getState());
        H.React.useEffect(() => store.subscribe(setState), []);
        return H.React.createElement(H.UnifiedStageCanvas, {
          document: state.document,
          selectedIds: state.selectedIds,
          width: 900,
          height: 400,
          viewport: { zoom: 2, panX: 60, panY: 60 },
          autoFitOnMount: false,
          showRulers: false,
          assets: H.EMPTY_ASSET_REGISTRY,
          imageCache: cache,
          onSelectIds: (ids) => store.getState().setSelectedIds(ids),
          onBeginTransaction: (l) => store.getState().beginTransaction(l),
          onCommitTransaction: () => store.getState().commitTransaction(),
          onUpdateObjects: (updates) => store.getState().updateObjects(updates),
          renderObjectNode: (props) =>
            H.React.createElement(H.UnifiedObjectNode, {
              object: props.object,
              colorMode: state.document.color_mode,
              pxPerMm: props.pxPerMm,
              interactive: props.interactive,
              groups: state.document.groups,
              assets: H.EMPTY_ASSET_REGISTRY,
              imageCache: cache,
              dpi: state.document.canvas.dpi,
              canvasSpec: state.document.canvas,
              dataContext: { row: {}, sequence: state.document.sequence, index: 0 },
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
      root.render(H.React.createElement(App));
      globalThis.__AF2_ROOT__ = root;
      globalThis.__AF2_STORE__ = store;
      globalThis.__AF2_ID__ = id;
      await new Promise((r) => setTimeout(r, 150));

      const stage = globalThis.Konva?.stages?.[0];
      const node = stage.findOne(`#${id}`);
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const abs = node.getAbsolutePosition();
      const obj = store.getState().document.objects.find((o) => o.id === id);
      return {
        nodeCenter: { x: rect.left + abs.x, y: rect.top + abs.y },
        beforeNodeY: node.y(),
        beforeXMm: obj.x_mm,
        beforeYMm: obj.y_mm,
        beforeFontMm: obj.font_size_mm,
      };
    });

    try {
    // Drag diagonally (+90px right along unfilled X, +60px down along filled Y)
    await session.page.mouse.move(setup.nodeCenter.x, setup.nodeCenter.y);
    await session.page.mouse.down();
    await session.page.mouse.move(setup.nodeCenter.x + 90, setup.nodeCenter.y + 60, { steps: 6 });
    await session.page.mouse.up();
    await session.page.waitForTimeout(150);

    const afterMove = await session.page.evaluate(() => {
      const H = globalThis.__UI3_TEXT__;
      const store = globalThis.__AF2_STORE__;
      const id = globalThis.__AF2_ID__;
      const doc = store.getState().document;
      const obj = doc.objects.find((o) => o.id === id);
      const eff = H.resolveEffectiveDocumentLayout(doc).objectsById.get(id)?.effectiveObject ?? obj;
      const stage = globalThis.Konva?.stages?.[0];
      const node = stage.findOne(`#${id}`);
      const tr = stage.findOne('.unified-selection-transformer');
      const mr = tr.findOne('.middle-right');
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const pos = mr.getAbsolutePosition();
      return {
        autoFit: obj.auto_fit,
        xMm: obj.x_mm,
        yMm: obj.y_mm,
        widthMm: obj.width_mm,
        fontMm: obj.font_size_mm,
        effWidthMm: eff.width_mm,
        effFontMm: eff.font_size_mm,
        nodeY: node.y(),
        handle: { x: rect.left + pos.x, y: rect.top + pos.y },
      };
    });

    assert.equal(afterMove.autoFit, true);
    assert.ok(afterMove.xMm > setup.beforeXMm + 8, `expected unfilled X move, before=${setup.beforeXMm} after=${afterMove.xMm}`);
    assert.ok(Math.abs(afterMove.yMm - setup.beforeYMm) < 0.05, `expected filled Y snap-back, before=${setup.beforeYMm} after=${afterMove.yMm}`);
    assert.ok(Math.abs(afterMove.nodeY - setup.beforeNodeY) < 0.5, `Konva node Y desynced: before=${setup.beforeNodeY} after=${afterMove.nodeY}`);

    // Drag middle-right resize handle -> manual takeover turns auto_fit OFF
    await session.page.mouse.move(afterMove.handle.x, afterMove.handle.y);
    await session.page.mouse.down();
    await session.page.mouse.move(afterMove.handle.x + 100, afterMove.handle.y, { steps: 6 });
    await session.page.mouse.up();
    await session.page.waitForTimeout(120);

    const afterResize = await session.page.evaluate(() => {
      const store = globalThis.__AF2_STORE__;
      const id = globalThis.__AF2_ID__;
      const obj = store.getState().document.objects.find((o) => o.id === id);
      const resized = {
        autoFit: obj.auto_fit,
        mode: obj.text_box_mode,
        fixFrame: obj.fix_frame_size,
        widthMm: obj.width_mm,
        fontMm: obj.font_size_mm,
      };
      store.getState().undo();
      const undone = store.getState().document.objects.find((o) => o.id === id);
      return {
        resized,
        undone: {
          autoFit: undone.auto_fit,
          mode: undone.text_box_mode,
          fixFrame: undone.fix_frame_size,
          widthMm: undone.width_mm,
          fontMm: undone.font_size_mm,
        },
      };
    });

    assert.equal(afterResize.resized.autoFit, false);
    assert.equal(afterResize.resized.mode, 'clip');
    assert.equal(afterResize.resized.fixFrame, true);
    assert.ok(afterResize.resized.widthMm > afterMove.effWidthMm + 8);
    assert.equal(afterResize.resized.fontMm, afterMove.effFontMm);

    // Single undo restores auto_fit: true and original box
    assert.equal(afterResize.undone.autoFit, true);
    assert.equal(afterResize.undone.mode, 'free_size');
    assert.equal(afterResize.undone.fixFrame, false);
    assert.ok(Math.abs(afterResize.undone.widthMm - afterMove.widthMm) < 0.05);
    } finally {
      await session.page.evaluate(() => {
        globalThis.__AF2_ROOT__?.unmount();
        globalThis.__AF2_ROOT__ = null;
      });
    }
  });

  it('A3: rotated (90° & 45°) and auto-length auto-fit render strictly inside printable bounds without overflow', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const inspectExport = async (doc) => {
        const res = await H.exportUnifiedPage(doc, { encodePng: false });
        const c = res.canvas;
        const d = c.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, c.width, c.height).data;
        let minX = c.width;
        let maxX = -1;
        let minY = c.height;
        let maxY = -1;
        for (let y = 0; y < c.height; y++) {
          for (let x = 0; x < c.width; x++) {
            const i = (y * c.width + x) * 4;
            if (d[i + 3] > 20 && (d[i] < 200 || d[i + 1] < 200 || d[i + 2] < 200)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        const pxX = c.width / res.widthMm;
        const pxY = c.height / res.heightMm;
        const issues = H.collectDocumentIssues(doc).filter(
          (it) => it.id === 'doc-paper-overflow' || it.id === 'doc-margin-overflow' || it.id === 'doc-text-truncated',
        );
        return {
          widthMm: res.widthMm,
          inkLeftMm: minX / pxX,
          inkRightMm: (maxX + 1) / pxX,
          inkTopMm: minY / pxY,
          inkBottomMm: (maxY + 1) / pxY,
          issueCount: issues.length,
        };
      };

      // 90° and 45° rotated on 80x24mm (safe [1..79] x [1..23])
      const doc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 80,
        heightMm: 24,
        dpi: 300,
        marginPreset: 'small',
      });
      const store = H.createUnifiedEditorStore(doc);
      const id = store.getState().createAndAddObject('text', { content: 'ROTATE TEST', font_size_mm: 5 }).value.id;
      store.getState().setObjectsAutoFit([id], true);
      store.getState().updateObject(id, { rotation_deg: 90 });
      const rot90 = await inspectExport(store.getState().document);
      store.getState().updateObject(id, { rotation_deg: 45 });
      const rot45 = await inspectExport(store.getState().document);

      // Auto-length landscape label
      const autoDoc = H.createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 35,
        heightMm: 24,
        dpi: 300,
        marginPreset: 'small',
      });
      autoDoc.canvas.length_mode = 'auto';
      const autoStore = H.createUnifiedEditorStore(autoDoc);
      const autoId = autoStore.getState().createAndAddObject('text', {
        content: 'CONTINUOUS TAPE',
        font_size_mm: 4,
        x_mm: 2,
        y_mm: 5,
      }).value.id;
      autoStore.getState().setObjectsAutoFit([autoId], true);
      const autoRes = await inspectExport(autoStore.getState().document);
      return { rot90, rot45, autoRes };
    });

    for (const [label, r] of [['rot90', out.rot90], ['rot45', out.rot45]]) {
      assert.equal(r.issueCount, 0, `${label} had overflow/truncation issues`);
      assert.ok(r.inkLeftMm >= 0.8 && r.inkRightMm <= 79.2, `${label} X out of safe area: ${JSON.stringify(r)}`);
      assert.ok(r.inkTopMm >= 0.8 && r.inkBottomMm <= 23.2, `${label} Y out of safe area: ${JSON.stringify(r)}`);
    }
    assert.equal(out.autoRes.issueCount, 0);
    assert.ok(out.autoRes.widthMm > 50, `auto-length did not expand: widthMm=${out.autoRes.widthMm}`);
    assert.ok(out.autoRes.inkTopMm >= 0.8 && out.autoRes.inkBottomMm <= 23.2);
    assert.ok(out.autoRes.inkLeftMm >= 0.8 && out.autoRes.inkRightMm <= out.autoRes.widthMm - 0.8);
  });

  it('A4: matches canvas vs export across all 3 color modes and computes per-record batch auto-fit independently', async () => {
    const out = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const measureInkFromCanvas = (canvas) => {
        const d = canvas.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, canvas.width, canvas.height).data;
        let minX = canvas.width;
        let maxX = -1;
        let minY = canvas.height;
        let maxY = -1;
        for (let y = 0; y < canvas.height; y++) {
          for (let x = 0; x < canvas.width; x++) {
            const i = (y * canvas.width + x) * 4;
            if (d[i + 3] > 20 && (d[i] < 210 || d[i + 1] < 210 || d[i + 2] < 210)) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, maxX, minY, maxY, w: canvas.width, h: canvas.height };
      };

      const decodePngToInk = async (base64) => {
        const img = new Image();
        await new Promise((resolve, reject) => {
          img.onload = resolve;
          img.onerror = reject;
          img.src = `data:image/png;base64,${base64}`;
        });
        const c = document.createElement('canvas');
        c.width = img.naturalWidth;
        c.height = img.naturalHeight;
        c.getContext('2d').drawImage(img, 0, 0);
        return measureInkFromCanvas(c);
      };

      // Check all 3 color modes: monochrome, bicolor_black_red, full_color
      // Mount real visible Konva UnifiedStageCanvas and compare its rendered ink bounds against exportUnifiedPage.
      const prevLang = document.documentElement.lang;
      document.documentElement.lang = 'zh-CN';
      const modeResults = {};
      try {
        for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
          const doc = H.createDefaultUnifiedDocument({
            colorMode,
            widthMm: 70,
            heightMm: 24,
            dpi: 300,
            marginPreset: 'small',
            bleedMm: 0,
          });
          const store = H.createUnifiedEditorStore(doc);
          const tid = store.getState().createAndAddObject('text', {
            content: 'MODE',
            font_family: 'sans-serif',
            font_size_mm: 4,
            color: colorMode === 'bicolor_black_red' ? '#D62828' : '#000000',
          }).value.id;
          store.getState().setObjectsAutoFit([tid], true);
          const curDoc = store.getState().document;

          const cache = new H.ImageCache();
          const rootEl = document.getElementById('root');
          rootEl.innerHTML = '';
          const root = H.createRoot(rootEl);
          let canvasInkMm;
          try {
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
            await new Promise((r) => setTimeout(r, 120));

            const stage = globalThis.Konva?.stages?.[0];
            const node = stage?.findOne(`#${tid}`);
            const layer = node?.getLayer();
            const visCanvas = layer?.getCanvas()?._canvas;
            const pixelRatio = layer?.getCanvas()?.getPixelRatio?.() ?? window.devicePixelRatio ?? 1;
            const parentAbs = node?.getParent()?.getAbsoluteTransform();
            const originPt = parentAbs.point({ x: 0, y: 0 });
            const farPt = parentAbs.point({
              x: curDoc.canvas.width_mm * 4,
              y: curDoc.canvas.height_mm * 4,
            });
            const visData = visCanvas
              .getContext('2d', { willReadFrequently: true })
              .getImageData(0, 0, visCanvas.width, visCanvas.height).data;
            let vMinX = visCanvas.width;
            let vMaxX = -1;
            let vMinY = visCanvas.height;
            let vMaxY = -1;
            for (let y = 0; y < visCanvas.height; y++) {
              for (let x = 0; x < visCanvas.width; x++) {
                const i = (y * visCanvas.width + x) * 4;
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
            canvasInkMm = {
              left: ((vMinX - ox) / spanCanvasX) * curDoc.canvas.width_mm,
              right: ((vMaxX + 1 - ox) / spanCanvasX) * curDoc.canvas.width_mm,
              top: ((vMinY - oy) / spanCanvasY) * curDoc.canvas.height_mm,
              bottom: ((vMaxY + 1 - oy) / spanCanvasY) * curDoc.canvas.height_mm,
            };
          } finally {
            root.unmount();
          }

          const exported = await H.exportUnifiedPage(curDoc, { encodePng: false });
          const ink = measureInkFromCanvas(exported.canvas);
          const pxX = ink.w / exported.widthMm;
          const pxY = ink.h / exported.heightMm;
          const effObj =
            H.resolveEffectiveDocumentLayout(curDoc).objectsById.get(tid)?.effectiveObject ??
            curDoc.objects.find((o) => o.id === tid);
          modeResults[colorMode] = {
            fontSizeMm: effObj.font_size_mm,
            inkLeftMm: ink.minX / pxX,
            inkRightMm: (ink.maxX + 1) / pxX,
            inkTopMm: ink.minY / pxY,
            inkBottomMm: (ink.maxY + 1) / pxY,
            canvasInkMm,
            warnings: exported.warnings,
          };
        }
      } finally {
        document.documentElement.lang = prevLang;
      }

      // Per-record batch export across all 3 color modes
      const batchResults = {};
      const rows = [{ item: 'OK' }, { item: 'VERY LONG BATCH RECORD ITEM 2026' }];
      const dataView = {
        allRows: rows,
        visibleRows: rows.map((row, sourceIndex) => ({ sourceIndex, row, copies: 1 })),
        visibleIndices: [0, 1],
        selectedIndices: [],
        totalRows: 2,
        visibleCount: 2,
        selectedCount: 0,
      };
      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const doc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm: 20,
          dpi: 300,
          marginPreset: 'small',
          bleedMm: 0,
        });
        const store = H.createUnifiedEditorStore(doc);
        store.getState().createAndAddObject('text', {
          content: '{{item}}',
          font_size_mm: 4,
          auto_fit: true,
        });
        const batch = await H.exportUnifiedPages(
          store.getState().document,
          { dataView, now: new Date('2026-06-15T00:00:00') },
          { dpiOverride: 300, includeBleed: false, rasterizeMonochrome: false, draft: false },
          { assets: H.EMPTY_ASSET_REGISTRY },
        );
        const ink0 = await decodePngToInk(batch.pages[0].pngBase64);
        const ink1 = await decodePngToInk(batch.pages[1].pngBase64);
        batchResults[colorMode] = {
          pageCount: batch.pages.length,
          warnings: batch.warnings,
          spanY0: ink0.maxY - ink0.minY + 1,
          spanY1: ink1.maxY - ink1.minY + 1,
          ink0TopMm: (ink0.minY / ink0.h) * 20,
          ink0BottomMm: ((ink0.maxY + 1) / ink0.h) * 20,
          ink1LeftMm: (ink1.minX / ink1.w) * 60,
          ink1RightMm: ((ink1.maxX + 1) / ink1.w) * 60,
        };
      }

      return { modeResults, batchResults };
    });

    // All 3 color modes agree on font size and visible-canvas vs export ink fill within printable area [1..69] x [1..23]
    const monoFont = out.modeResults.monochrome.fontSizeMm;
    for (const mode of ['monochrome', 'bicolor_black_red', 'full_color']) {
      const r = out.modeResults[mode];
      assert.ok(Math.abs(r.fontSizeMm - monoFont) < 0.05, `${mode} font=${r.fontSizeMm} vs mono=${monoFont}`);
      assert.ok(r.inkTopMm >= 0.8 && r.inkBottomMm <= 23.2, `${mode} Y out of safe area: ${JSON.stringify(r)}`);
      assert.ok(r.inkLeftMm >= 0.8 && r.inkRightMm <= 69.2, `${mode} X out of safe area: ${JSON.stringify(r)}`);
      assert.ok(Math.abs(r.canvasInkMm.left - r.inkLeftMm) < 0.3, `${mode} canvas vs export left: ${JSON.stringify(r)}`);
      assert.ok(Math.abs(r.canvasInkMm.right - r.inkRightMm) < 0.3, `${mode} canvas vs export right: ${JSON.stringify(r)}`);
      assert.ok(Math.abs(r.canvasInkMm.top - r.inkTopMm) < 0.3, `${mode} canvas vs export top: ${JSON.stringify(r)}`);
      assert.ok(Math.abs(r.canvasInkMm.bottom - r.inkBottomMm) < 0.3, `${mode} canvas vs export bottom: ${JSON.stringify(r)}`);
      assert.equal(r.warnings.length, 0, `${mode} warnings: ${JSON.stringify(r.warnings)}`);
    }

    // Batch export per-record auto-fit across all 3 color modes
    for (const mode of ['monochrome', 'bicolor_black_red', 'full_color']) {
      const b = out.batchResults[mode];
      assert.equal(b.pageCount, 2);
      assert.equal(b.warnings.length, 0, `${mode} batch warnings: ${JSON.stringify(b.warnings)}`);
      assert.ok(b.spanY0 > b.spanY1 * 2, `${mode} expected record 0 taller than record 1: y0=${b.spanY0} y1=${b.spanY1}`);
      assert.ok(b.ink0TopMm >= 0.8 && b.ink0BottomMm <= 19.2, `${mode} rec0 Y out of safe area: ${JSON.stringify(b)}`);
      assert.ok(b.ink1LeftMm >= 0.8 && b.ink1RightMm <= 59.2, `${mode} rec1 X out of safe area: ${JSON.stringify(b)}`);
    }
  });

  after(async () => {
    await session.close();
  });
});
