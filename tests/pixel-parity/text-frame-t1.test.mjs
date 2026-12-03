import assert from 'node:assert/strict';
import { after, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('UI3 text frame resize without glyph stretching', { timeout: 120_000 }, async () => {
  const session = await openTextFrameSession();

  it('T1: dragging text frame handles never stretches glyphs mid-drag or post-drag, switches default text to fixed clip, and undoes/redoes in one step', async () => {
    const setup = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const doc = H.createDefaultUnifiedDocument({ colorMode: 'monochrome', widthMm: 60, heightMm: 20, dpi: 360 });
      const store = H.createUnifiedEditorStore(doc);
      const created = store.getState().createAndAddObject('text', {
        x_mm: 5,
        y_mm: 5,
        font_size_mm: 5,
        content: '标签文字',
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
      globalThis.__T1_ROOT__ = root;
      globalThis.__T1_STORE__ = store;
      globalThis.__T1_ID__ = id;
      await new Promise((r) => setTimeout(r, 150));

      const measureInk = () => {
        const stage = globalThis.Konva?.stages?.[0];
        const layer = stage.findOne('.unified-content-layer') || stage.getLayers()[1];
        const c = layer.getCanvas()._canvas;
        const ctx = c.getContext('2d', { willReadFrequently: true });
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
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
        return { minX, maxX, spanX: maxX - minX + 1, spanY: maxY - minY + 1 };
      };
      globalThis.__T1_INK__ = measureInk;

      const stage = globalThis.Konva?.stages?.[0];
      const tr = stage?.findOne('.unified-selection-transformer');
      const mr = tr?.findOne('.middle-right');
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const pos = mr?.getAbsolutePosition();
      const obj = store.getState().document.objects.find((o) => o.id === id);
      return {
        beforeInk: measureInk(),
        beforeWidthMm: obj.width_mm,
        beforeMode: obj.text_box_mode,
        handle: { x: rect.left + pos.x, y: rect.top + pos.y },
      };
    });

    await session.page.mouse.move(setup.handle.x, setup.handle.y);
    await session.page.mouse.down();
    await session.page.mouse.move(setup.handle.x + 140, setup.handle.y, { steps: 6 });
    await session.page.waitForTimeout(80);
    const midInk = await session.page.evaluate(() => globalThis.__T1_INK__());
    await session.page.mouse.up();
    await session.page.waitForTimeout(100);

    const post = await session.page.evaluate(() => {
      const store = globalThis.__T1_STORE__;
      const id = globalThis.__T1_ID__;
      const obj = store.getState().document.objects.find((o) => o.id === id);
      const afterDrag = {
        widthMm: obj.width_mm,
        heightMm: obj.height_mm,
        fontSizeMm: obj.font_size_mm,
        scaleX: obj.text_scale_x,
        scaleY: obj.text_scale_y,
        mode: obj.text_box_mode,
        fixFrame: obj.fix_frame_size,
        ink: globalThis.__T1_INK__(),
      };
      // Editing content after manual drag must keep the user-dragged box size
      store.getState().updateObject(id, { content: '标签文字加长测试' });
      const afterEditWidth = store.getState().document.objects.find((o) => o.id === id).width_mm;
      store.getState().undo(); // undo content edit
      store.getState().undo(); // single undo step restores pre-drag state (mode + width)
      const afterUndo = store.getState().document.objects.find((o) => o.id === id);
      store.getState().redo(); // single redo step restores post-drag fixed box
      const afterRedo = store.getState().document.objects.find((o) => o.id === id);
      globalThis.__T1_ROOT__?.unmount();
      return {
        afterDrag,
        afterEditWidth,
        afterUndo: { widthMm: afterUndo.width_mm, mode: afterUndo.text_box_mode, fixFrame: afterUndo.fix_frame_size },
        afterRedo: { widthMm: afterRedo.width_mm, mode: afterRedo.text_box_mode, fixFrame: afterRedo.fix_frame_size },
      };
    });

    assert.ok(
      Math.abs(midInk.spanX - setup.beforeInk.spanX) <= 3,
      `glyph width stretched mid-drag: before=${setup.beforeInk.spanX}px mid=${midInk.spanX}px`,
    );
    assert.ok(
      Math.abs(midInk.spanY - setup.beforeInk.spanY) <= 3,
      `glyph height stretched mid-drag: before=${setup.beforeInk.spanY}px mid=${midInk.spanY}px`,
    );
    assert.ok(
      Math.abs(post.afterDrag.ink.spanX - setup.beforeInk.spanX) <= 3,
      `glyph width changed post-drag: before=${setup.beforeInk.spanX}px after=${post.afterDrag.ink.spanX}px`,
    );
    assert.equal(post.afterDrag.fontSizeMm, 5);
    assert.equal(post.afterDrag.scaleX, 1);
    assert.equal(post.afterDrag.scaleY, 1);
    assert.equal(post.afterDrag.mode, 'clip');
    assert.equal(post.afterDrag.fixFrame, true);
    assert.ok(post.afterDrag.widthMm > setup.beforeWidthMm + 12);
    assert.equal(post.afterEditWidth, post.afterDrag.widthMm);
    assert.equal(post.afterUndo.mode, setup.beforeMode);
    assert.equal(post.afterUndo.fixFrame, false);
    assert.ok(Math.abs(post.afterUndo.widthMm - setup.beforeWidthMm) < 0.05);
    assert.equal(post.afterRedo.mode, 'clip');
    assert.equal(post.afterRedo.fixFrame, true);
    assert.ok(Math.abs(post.afterRedo.widthMm - post.afterDrag.widthMm) < 0.05);
  });

  it('T1b: Shift proportional corner drag, multi-select/group drag, and wrap/align reflow never stretch glyphs', async () => {
    const setup = await session.page.evaluate(async () => {
      const H = globalThis.__UI3_TEXT__;
      const doc = H.createDefaultUnifiedDocument({ colorMode: 'full_color', widthMm: 80, heightMm: 30, dpi: 360 });
      const store = H.createUnifiedEditorStore(doc);
      const tRes = store.getState().createAndAddObject('text', {
        x_mm: 5,
        y_mm: 5,
        font_size_mm: 4,
        content: 'ABCD',
        align: 'center',
        valign: 'middle',
      });
      const rRes = store.getState().createAndAddObject('shape', {
        shape_kind: 'rect',
        x_mm: 32,
        y_mm: 5,
        width_mm: 10,
        height_mm: 8,
        fill_color: '#FFFFFF',
        stroke_color: '#FFFFFF',
        stroke_width_mm: 0,
      });
      const tid = tRes.value.id;
      const rid = rRes.value.id;
      // Group text + shape and select the group
      store.getState().createGroup([tid, rid], { name: 'G1' });
      store.getState().setSelectedIds([tid, rid]);
      const cache = new H.ImageCache();

      function App() {
        const [state, setState] = H.React.useState(() => store.getState());
        H.React.useEffect(() => store.subscribe(setState), []);
        return H.React.createElement(H.UnifiedStageCanvas, {
          document: state.document,
          selectedIds: state.selectedIds,
          width: 900,
          height: 400,
          viewport: { zoom: 2, panX: 40, panY: 40 },
          autoFitOnMount: false,
          showRulers: false,
          assets: H.EMPTY_ASSET_REGISTRY,
          imageCache: cache,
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
      globalThis.__T1B_ROOT__ = root;
      globalThis.__T1B_STORE__ = store;
      globalThis.__T1B_TID__ = tid;
      await new Promise((r) => setTimeout(r, 150));

      const measureDarkInk = () => {
        const stage = globalThis.Konva?.stages?.[0];
        const layer = stage.findOne('.unified-content-layer') || stage.getLayers()[1];
        const c = layer.getCanvas()._canvas;
        const ctx = c.getContext('2d', { willReadFrequently: true });
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
        let minX = c.width;
        let maxX = -1;
        let minY = c.height;
        let maxY = -1;
        for (let y = 0; y < c.height; y++) {
          for (let x = 0; x < c.width; x++) {
            const i = (y * c.width + x) * 4;
            if (d[i + 3] > 20 && d[i] < 120 && d[i + 1] < 120 && d[i + 2] < 120) {
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, maxX, minY, maxY, spanX: maxX - minX + 1, spanY: maxY - minY + 1 };
      };
      globalThis.__T1B_INK__ = measureDarkInk;

      const stage = globalThis.Konva?.stages?.[0];
      const tr = stage?.findOne('.unified-selection-transformer');
      const br = tr?.findOne('.bottom-right');
      const rect = document.querySelector('#root canvas').getBoundingClientRect();
      const pos = br?.getAbsolutePosition();
      return {
        beforeInk: measureDarkInk(),
        handle: { x: rect.left + pos.x, y: rect.top + pos.y },
      };
    });

    await session.page.keyboard.down('Shift');
    await session.page.mouse.move(setup.handle.x, setup.handle.y);
    await session.page.mouse.down();
    await session.page.mouse.move(setup.handle.x + 120, setup.handle.y + 80, { steps: 6 });
    await session.page.waitForTimeout(80);
    const midInk = await session.page.evaluate(() => globalThis.__T1B_INK__());
    await session.page.mouse.up();
    await session.page.keyboard.up('Shift');
    await session.page.waitForTimeout(100);

    const post = await session.page.evaluate(() => {
      const store = globalThis.__T1B_STORE__;
      const tid = globalThis.__T1B_TID__;
      const obj = store.getState().document.objects.find((o) => o.id === tid);
      const afterInk = globalThis.__T1B_INK__();
      globalThis.__T1B_ROOT__?.unmount();
      return {
        fontSizeMm: obj.font_size_mm,
        scaleX: obj.text_scale_x,
        scaleY: obj.text_scale_y,
        mode: obj.text_box_mode,
        fixFrame: obj.fix_frame_size,
        widthMm: obj.width_mm,
        heightMm: obj.height_mm,
        afterInk,
      };
    });

    assert.ok(
      Math.abs(midInk.spanX - setup.beforeInk.spanX) <= 3 &&
        Math.abs(midInk.spanY - setup.beforeInk.spanY) <= 3,
      `group/Shift mid-drag stretched glyphs: before=${JSON.stringify(setup.beforeInk)} mid=${JSON.stringify(midInk)}`,
    );
    assert.ok(
      Math.abs(post.afterInk.spanX - setup.beforeInk.spanX) <= 3 &&
        Math.abs(post.afterInk.spanY - setup.beforeInk.spanY) <= 3,
      `group/Shift post-drag stretched glyphs: before=${JSON.stringify(setup.beforeInk)} after=${JSON.stringify(post.afterInk)}`,
    );
    assert.equal(post.fontSizeMm, 4);
    assert.equal(post.scaleX, 1);
    assert.equal(post.scaleY, 1);
    assert.equal(post.mode, 'clip');
    assert.equal(post.fixFrame, true);
  });

  after(async () => {
    await session.close();
  });
});
