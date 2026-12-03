import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, createState, historyStep, layerMove, selectionBounds, validateDocument,
} from '../web/editor-model.js';
import {
  alignSelectionToPrintArea, canFlipObject, canFlipSelection, canMoveLayerOrder,
  computePrintAreaAlignDelta, flipSelection, reorderObjectsByLayer,
  resetObjectAspectRatio, resetSelectionAspectRatio, stepResizeSelection,
} from '../web/editor-arrange.js';
import { renderDocument } from '../web/editor-canvas.js';

const near = (actual, expected, tolerance = 1e-4) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};

const flattenItems = (menu) => {
  const out = [];
  for (const item of menu) {
    if (item === '-') continue;
    out.push(item);
    if (Array.isArray(item.children)) out.push(...flattenItems(item.children));
  }
  return out;
};

const byId = (menu, id) => flattenItems(menu).find((i) => i.id === id) || null;

test('层级四级移动（置顶/上移一层/下移一层/置底）覆盖单选、连续与非连续多选及边界空操作', () => {
  const state = createState();
  const a = addObject(state, 'rect', { x_mm: 2, y_mm: 2, width_mm: 8, height_mm: 6 });
  const b = addObject(state, 'text', { x_mm: 12, y_mm: 2, width_mm: 10, height_mm: 6, text: 'B' });
  const c = addObject(state, 'symbol', { x_mm: 24, y_mm: 2, width_mm: 8, height_mm: 8, symbol_id: 'arrow-right' });
  const d = addObject(state, 'frame', { x_mm: 0, y_mm: 0, width_mm: 40, height_mm: 20, frame_id: 'single' });
  const ids = () => state.document.objects.map((o) => o.id);

  // Single selection forward/backward/front/back
  state.selection = new Set([b.id]);
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'forward'), true);
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'backward'), true);
  assert.equal(layerMove(state, 'forward'), true);
  assert.deepEqual(ids(), [a.id, c.id, b.id, d.id]);
  assert.equal(layerMove(state, 'backward'), true);
  assert.deepEqual(ids(), [a.id, b.id, c.id, d.id]);
  assert.equal(layerMove(state, 'front'), true);
  assert.deepEqual(ids(), [a.id, c.id, d.id, b.id]);

  // Boundary no-op produces no extra undo step
  const historyBefore = state.history.length;
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'front'), false);
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'forward'), false);
  assert.equal(layerMove(state, 'forward'), false);
  assert.equal(layerMove(state, 'front'), false);
  assert.equal(state.history.length, historyBefore);

  assert.equal(layerMove(state, 'back'), true);
  assert.deepEqual(ids(), [b.id, a.id, c.id, d.id]);
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'back'), false);
  assert.equal(canMoveLayerOrder(state.document.objects, state.selection, 'backward'), false);
  assert.equal(layerMove(state, 'backward'), false);

  // Undo restores previous order
  assert.equal(historyStep(state, 'undo'), true);
  assert.deepEqual(ids(), [a.id, c.id, d.id, b.id]);

  // Pure helper: non-contiguous multi-selection shifts each selected member by 1 without scrambling
  const objs = [a, b, c, d];
  assert.deepEqual(
    reorderObjectsByLayer(objs, new Set([a.id, c.id]), 'forward').map((o) => o.id),
    [b.id, a.id, d.id, c.id],
  );
  assert.deepEqual(
    reorderObjectsByLayer(objs, new Set([b.id, d.id]), 'backward').map((o) => o.id),
    [b.id, a.id, d.id, c.id],
  );
  // Contiguous multi-selection [b, c] moves together as a block
  assert.deepEqual(
    reorderObjectsByLayer(objs, new Set([b.id, c.id]), 'forward').map((o) => o.id),
    [a.id, d.id, b.id, c.id],
  );
  assert.deepEqual(
    reorderObjectsByLayer(objs, new Set([b.id, c.id]), 'backward').map((o) => o.id),
    [b.id, c.id, a.id, d.id],
  );
});

test('相对打印区整体居中与贴标签带前端/末端对齐（含横纵向与自定义边距）', () => {
  const state = createState();
  state.document.width_mm = 60;
  state.document.height_mm = 24;
  state.document.margins_mm = { left: 4, right: 6, top: 2, bottom: 2 };
  // Printable area: x=4..54 (w=50), y=2..22 (h=20)
  const a = addObject(state, 'rect', { x_mm: 6, y_mm: 3, width_mm: 10, height_mm: 4 });
  const b = addObject(state, 'text', { x_mm: 18, y_mm: 9, width_mm: 8, height_mm: 4, text: 'X' });
  // Combined bounds: x=6..26 (w=20), y=3..13 (h=10), relative offset = (12, 6)
  state.selection = new Set([a.id, b.id]);

  // Rigid horizontal centering in print area: target x = 4 + (50 - 20)/2 = 19
  assert.equal(alignSelectionToPrintArea(state, 'area-center'), true);
  const bCenter = selectionBounds([a, b]);
  near(bCenter.x_mm, 19);
  near(b.x_mm - a.x_mm, 12);
  near(b.y_mm - a.y_mm, 6);
  // Repeating when already centered is a no-op
  assert.equal(alignSelectionToPrintArea(state, 'area-center'), false);

  // Rigid vertical centering in print area: target y = 2 + (20 - 10)/2 = 7
  assert.equal(alignSelectionToPrintArea(state, 'area-middle'), true);
  near(selectionBounds([a, b]).y_mm, 7);
  near(b.y_mm - a.y_mm, 6);

  // Landscape feed axis is X: tape-start -> x=4, tape-end -> x=54-20=34
  assert.equal(alignSelectionToPrintArea(state, 'tape-start'), true);
  near(selectionBounds([a, b]).x_mm, 4);
  assert.equal(alignSelectionToPrintArea(state, 'tape-end'), true);
  near(selectionBounds([a, b]).x_mm, 34);

  // Undo restores previous step cleanly (state.document is replaced by snapshot)
  assert.equal(historyStep(state, 'undo'), true);
  near(selectionBounds(state.document.objects).x_mm, 4);

  // Portrait orientation: feed axis is Y
  state.document.orientation = 'portrait';
  state.document.width_mm = 24;
  state.document.height_mm = 60;
  state.document.margins_mm = { left: 2, right: 2, top: 5, bottom: 3 };
  // Printable area: y=5..57 (h=52)
  const deltaStart = computePrintAreaAlignDelta(
    state.document,
    { x_mm: 4, y_mm: 20, width_mm: 10, height_mm: 12 },
    'tape-start',
  );
  near(deltaStart.dx, 0);
  near(deltaStart.dy, -15);
  const deltaEnd = computePrintAreaAlignDelta(
    state.document,
    { x_mm: 4, y_mm: 20, width_mm: 10, height_mm: 12 },
    'tape-end',
  );
  near(deltaEnd.dx, 0);
  near(deltaEnd.dy, 25); // 5 + 52 - 12 - 20 = 25

  // Locked selection does not move
  state.document.objects.forEach((o) => { o.locked = true; });
  assert.equal(alignSelectionToPrintArea(state, 'area-center'), false);
});

test('通用水平/垂直翻转支持文字/日期/图形/符号/边框/图片，禁止条码翻转，并满足双次翻转复原', () => {
  const state = createState();
  const txt = addObject(state, 'text', { x_mm: 4, y_mm: 4, width_mm: 16, height_mm: 6, text: '翻转', rotation: 30 });
  const dt = addObject(state, 'datetime', { x_mm: 4, y_mm: 12, width_mm: 16, height_mm: 5 });
  const line = addObject(state, 'line', { x_mm: 24, y_mm: 4, width_mm: 12, height_mm: 6, line_end_cap: 'arrow_filled' });
  const sym = addObject(state, 'symbol', { x_mm: 38, y_mm: 4, width_mm: 8, height_mm: 8, symbol_id: 'arrow-right' });
  const frame = addObject(state, 'frame', { x_mm: 1, y_mm: 1, width_mm: 50, height_mm: 20, frame_id: 'brackets' });
  const bc = addObject(state, 'barcode', { x_mm: 24, y_mm: 12, width_mm: 20, height_mm: 8, symbology: 'CODE_128', text: '12345' });

  for (const o of [txt, dt, line, sym, frame]) assert.equal(canFlipObject(o), true);
  assert.equal(canFlipObject(bc), false);
  assert.equal(canFlipSelection([bc]), false);
  assert.equal(canFlipSelection([bc, txt]), true);

  // Single non-barcode flip toggles mirror_x / mirror_y and validates cleanly
  state.selection = new Set([txt.id]);
  assert.equal(flipSelection(state, 'x'), true);
  assert.equal(txt.mirror_x, true);
  assert.equal(Boolean(txt.mirror_y), false);
  assert.doesNotThrow(() => validateDocument(state.document));
  assert.equal(flipSelection(state, 'y'), true);
  assert.equal(txt.mirror_y, true);
  assert.equal(flipSelection(state, 'x'), true);
  assert.equal(flipSelection(state, 'y'), true);
  assert.equal(txt.mirror_x, false);
  assert.equal(txt.mirror_y, false);

  // Single barcode flip is rejected
  state.selection = new Set([bc.id]);
  assert.throws(() => flipSelection(state, 'x'), /条码不支持翻转/);
  assert.throws(() => flipSelection(state, 'y'), /条码不支持翻转/);

  // Validation rejects mirror_x / mirror_y on barcode
  bc.mirror_x = true;
  assert.throws(() => validateDocument(state.document), /条码不支持翻转/);
  bc.mirror_x = false;

  // Multi-select flip reflects positions, negates rotations, flips non-barcodes, and skips barcode mirror flags
  const origTxt = { x: txt.x_mm, y: txt.y_mm, rot: txt.rotation };
  const origLine = { x: line.x_mm, y: line.y_mm, rot: line.rotation };
  const origBc = { x: bc.x_mm, y: bc.y_mm };
  state.selection = new Set([txt.id, line.id, bc.id]);
  assert.equal(flipSelection(state, 'x'), true);
  assert.equal(txt.mirror_x, true);
  assert.equal(line.mirror_x, true);
  assert.equal(Boolean(bc.mirror_x), false);
  assert.equal(txt.rotation, -30);

  // Flipping horizontally a second time restores exact coordinates, rotation and mirror flags
  assert.equal(flipSelection(state, 'x'), true);
  near(txt.x_mm, origTxt.x);
  near(txt.y_mm, origTxt.y);
  near(txt.rotation, origTxt.rot);
  near(line.x_mm, origLine.x);
  near(bc.x_mm, origBc.x);
  assert.equal(Boolean(txt.mirror_x), false);
  assert.equal(Boolean(line.mirror_x), false);
  assert.equal(Boolean(bc.mirror_x), false);
});

test('renderDocument 统一渲染路径对文字/图形/边框应用镜像变换，且不翻转条码', async () => {
  const scales = [];
  const fakeCtx = {
    save() {},
    restore() {},
    translate() {},
    rotate() {},
    scale(x, y) { scales.push([x, y]); },
    beginPath() {},
    rect() {},
    clip() {},
    fillRect() {},
    strokeRect() {},
    moveTo() {},
    lineTo() {},
    arc() {},
    ellipse() {},
    closePath() {},
    stroke() {},
    fill() {},
    setLineDash() {},
    fillText() {},
    strokeText() {},
    drawImage() {},
    measureText: () => ({ width: 8 }),
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    setTransform() {},
    set fillStyle(_) {},
    set strokeStyle(_) {},
    set lineWidth(_) {},
    set lineJoin(_) {},
    set lineCap(_) {},
    set font(_) {},
    set textBaseline(_) {},
  };
  const fakeCanvas = {
    width: 0,
    height: 0,
    getContext: () => fakeCtx,
    toDataURL: () => 'data:image/png;base64,',
  };

  const state = createState();
  addObject(state, 'text', { x_mm: 2, y_mm: 2, width_mm: 16, height_mm: 6, text: 'AB', mirror_x: true });
  addObject(state, 'rect', { x_mm: 20, y_mm: 2, width_mm: 10, height_mm: 6, mirror_y: true });
  addObject(state, 'frame', { x_mm: 1, y_mm: 1, width_mm: 40, height_mm: 18, frame_id: 'single', mirror_x: true, mirror_y: true });
  const bc = addObject(state, 'barcode', { x_mm: 2, y_mm: 10, width_mm: 20, height_mm: 8, symbology: 'CODE_128', text: '999' });
  bc.mirror_x = true;

  const prevDoc = globalThis.document;
  const prevPath2D = globalThis.Path2D;
  globalThis.document = { createElement: () => fakeCanvas };
  globalThis.Path2D = class Path2D { constructor(d) { this.d = d; } };
  try {
    await renderDocument(state.document, { draft: true, encodePng: false });
  } finally {
    globalThis.document = prevDoc;
    globalThis.Path2D = prevPath2D;
  }
  const mirrorScales = scales.filter(([sx, sy]) => sx < 0 || sy < 0);
  assert.deepEqual(mirrorScales, [[-1, 1], [1, -1], [-1, -1]]);
});

test('恢复原始比例与 10% 步进缩放（文字/图片/符号/几何/二维码与单步撤销）', async () => {
  const state = createState();
  const txt = addObject(state, 'text', {
    x_mm: 4, y_mm: 4, width_mm: 20, height_mm: 6, text: '比例', text_scale_x: 1.5, text_scale_y: 0.75, font_size_mm: 4,
  });
  const img = addObject(state, 'image', {
    x_mm: 26, y_mm: 4, width_mm: 20, height_mm: 10, fit: 'stretch', crop: { x: 0, y: 0, width: 0.5, height: 1 },
  });
  const sym = addObject(state, 'symbol', { x_mm: 10, y_mm: 12, width_mm: 12, height_mm: 6, symbol_id: 'arrow-right' });
  const qr = addObject(state, 'barcode', { x_mm: 24, y_mm: 12, width_mm: 14, height_mm: 8, symbology: 'QR_CODE', text: 'QR' });
  const c128 = addObject(state, 'barcode', { x_mm: 40, y_mm: 12, width_mm: 16, height_mm: 6, symbology: 'CODE_128', text: '123' });

  // Natural image 200x100 cropped to width 0.5 => cropped aspect = 100:100 = 1:1
  // Current box 20x10 centered at (36, 9) => restored to 10x10 centered at (36, 9), fit='contain'
  state.selection = new Set([txt.id, img.id, sym.id, qr.id, c128.id]);
  let autoBoxSynced = 0;
  const histBefore = state.history.length;
  const changed = await resetSelectionAspectRatio(state, {
    getImageDimensions: async () => ({ width: 200, height: 100 }),
    syncAutoTextBox: () => { autoBoxSynced += 1; },
  });
  assert.equal(changed, true);
  assert.equal(state.history.length, histBefore + 1);
  assert.equal(autoBoxSynced, 1);
  assert.equal(txt.text_scale_x, 1);
  assert.equal(txt.text_scale_y, 1);
  near(img.width_mm, 10);
  near(img.height_mm, 10);
  near(img.x_mm + img.width_mm / 2, 36);
  near(img.y_mm + img.height_mm / 2, 9);
  assert.equal(img.fit, 'contain');
  near(sym.width_mm, 6);
  near(sym.height_mm, 6);
  near(sym.x_mm + sym.width_mm / 2, 16);
  near(qr.width_mm, 8);
  near(qr.height_mm, 8);
  // 1D barcode untouched
  near(c128.width_mm, 16);
  near(c128.height_mm, 6);

  // Calling again when already restored makes no change and pushes no undo step
  const histAfter = state.history.length;
  assert.equal(await resetSelectionAspectRatio(state, { getImageDimensions: async () => ({ width: 200, height: 100 }) }), false);
  assert.equal(state.history.length, histAfter);

  // Pure single-object helper ignores locked objects
  const lockedEll = { type: 'ellipse', locked: true, x_mm: 0, y_mm: 0, width_mm: 10, height_mm: 4 };
  assert.equal(resetObjectAspectRatio(lockedEll), false);

  // 10% step resize scales box and font size around center
  state.selection = new Set([txt.id]);
  const cxBefore = txt.x_mm + txt.width_mm / 2;
  const cyBefore = txt.y_mm + txt.height_mm / 2;
  const wBefore = txt.width_mm;
  const fontBefore = txt.font_size_mm;
  assert.equal(stepResizeSelection(state, 1.1), true);
  near(txt.width_mm, wBefore * 1.1);
  near(txt.x_mm + txt.width_mm / 2, cxBefore);
  near(txt.y_mm + txt.height_mm / 2, cyBefore);
  near(txt.font_size_mm, Math.round(fontBefore * 1.1 * 100) / 100);
  assert.equal(stepResizeSelection(state, 1 / 1.1), true);
  near(txt.width_mm, wBefore, 1e-3);
});
