import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createObject, createState, newDocument } from '../web/editor-model.js';
import {
  CSS_PX_PER_MM,
  EDITOR_INTERACTIVE_MAX_PIXELS,
  EDITOR_INTERACTIVE_MAX_SIDE,
  EDITOR_MAX_VIEW_PIXELS,
  EDITOR_MAX_VIEW_SIDE,
  createCanvasEditor,
  editorViewScale,
  rasterGeometry,
  renderDocument,
  watchDevicePixelRatio,
} from '../web/editor-canvas.js';

const near = (actual, expected, tolerance = 1e-6) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected}`);
};

/**
 * Tracks Canvas2D transform matrix, drawing ops, smoothing flag, and optional canvas instances
 * without requiring a browser DOM.
 */
function createRecordingCanvasHarness({ imageSizes = new Map() } = {}) {
  const canvases = [];
  const prevDocument = globalThis.document;
  const prevImage = globalThis.Image;

  const makeMatrix = (a = 1, b = 0, c = 0, d = 1, e = 0, f = 0) => ({ a, b, c, d, e, f });
  const mul = (m, n) => ({
    a: m.a * n.a + m.c * n.b,
    b: m.b * n.a + m.d * n.b,
    c: m.a * n.c + m.c * n.d,
    d: m.b * n.c + m.d * n.d,
    e: m.a * n.e + m.c * n.f + m.e,
    f: m.b * n.e + m.d * n.f + m.f,
  });
  const applyPt = (m, x, y) => ({ x: m.a * x + m.c * y + m.e, y: m.b * x + m.d * y + m.f });

  function makeCanvas() {
    const ops = [];
    const stack = [];
    let matrix = makeMatrix();
    let smoothing = true;
    let fontPx = 16;
    let toDataUrlCalls = 0;

    const ctx = {
      fillStyle: '#000',
      strokeStyle: '#000',
      lineWidth: 1,
      lineJoin: 'miter',
      textAlign: 'left',
      textBaseline: 'alphabetic',
      get imageSmoothingEnabled() { return smoothing; },
      set imageSmoothingEnabled(v) { smoothing = Boolean(v); },
      get font() { return `${fontPx}px sans-serif`; },
      set font(v) {
        const m = String(v).match(/(\d+(?:\.\d+)?)px/);
        if (m) fontPx = Number(m[1]);
      },
      save() { stack.push({ matrix: { ...matrix }, smoothing, fontPx, fillStyle: this.fillStyle, strokeStyle: this.strokeStyle, lineWidth: this.lineWidth }); },
      restore() {
        const prev = stack.pop();
        if (prev) {
          matrix = prev.matrix;
          smoothing = prev.smoothing;
          fontPx = prev.fontPx;
          this.fillStyle = prev.fillStyle;
          this.strokeStyle = prev.strokeStyle;
          this.lineWidth = prev.lineWidth;
        }
      },
      setTransform(a, b, c, d, e, f) {
        matrix = makeMatrix(a, b, c, d, e, f);
        ops.push({ op: 'setTransform', matrix: { ...matrix } });
      },
      scale(x, y) {
        matrix = mul(matrix, makeMatrix(x, 0, 0, y, 0, 0));
        ops.push({ op: 'scale', x, y, matrix: { ...matrix } });
      },
      translate(x, y) {
        matrix = mul(matrix, makeMatrix(1, 0, 0, 1, x, y));
        ops.push({ op: 'translate', x, y, matrix: { ...matrix } });
      },
      rotate(rad) {
        const cos = Math.cos(rad), sin = Math.sin(rad);
        matrix = mul(matrix, makeMatrix(cos, sin, -sin, cos, 0, 0));
        ops.push({ op: 'rotate', rad, matrix: { ...matrix } });
      },
      clearRect() {},
      fillRect(x, y, w, h) { ops.push({ op: 'fillRect', x, y, w, h, p0: applyPt(matrix, x, y), p1: applyPt(matrix, x + w, y + h), smoothing }); },
      strokeRect(x, y, w, h) { ops.push({ op: 'strokeRect', x, y, w, h, p0: applyPt(matrix, x, y), p1: applyPt(matrix, x + w, y + h), smoothing }); },
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      rect(x, y, w, h) { ops.push({ op: 'rect', x, y, w, h, p0: applyPt(matrix, x, y), p1: applyPt(matrix, x + w, y + h) }); },
      roundRect() {},
      ellipse() {},
      arc() {},
      clip() { ops.push({ op: 'clip' }); },
      setLineDash() {},
      fill() { ops.push({ op: 'fill', fillStyle: this.fillStyle, smoothing, matrix: { ...matrix } }); },
      stroke() { ops.push({ op: 'stroke', strokeStyle: this.strokeStyle, smoothing, matrix: { ...matrix } }); },
      measureText: (ch) => ({ width: String(ch).length * fontPx * 0.6 }),
      fillText(text, x, y) { ops.push({ op: 'fillText', text, x, y, p: applyPt(matrix, x, y), fontPx, smoothing, matrix: { ...matrix } }); },
      strokeText(text, x, y) { ops.push({ op: 'strokeText', text, x, y, p: applyPt(matrix, x, y), fontPx, smoothing, matrix: { ...matrix } }); },
      createPattern(off, repeat) { return { __pattern: true, width: off.width, height: off.height, repeat }; },
      drawImage(img, ...args) {
        let dx, dy, dw, dh;
        if (args.length === 2) [dx, dy] = args;
        else if (args.length === 4) [dx, dy, dw, dh] = args;
        else if (args.length === 8) [, , , , dx, dy, dw, dh] = args;
        ops.push({
          op: 'drawImage',
          img,
          args,
          dx,
          dy,
          dw,
          dh,
          p0: applyPt(matrix, dx, dy),
          p1: dw != null && dh != null ? applyPt(matrix, dx + dw, dy + dh) : null,
          smoothing,
          matrix: { ...matrix },
        });
      },
    };

    const canvas = {
      width: 0,
      height: 0,
      style: {},
      ops,
      get toDataUrlCalls() { return toDataUrlCalls; },
      getContext: () => ctx,
      toDataURL: () => { toDataUrlCalls++; return 'data:image/png;base64,AQ=='; },
    };
    canvases.push(canvas);
    return canvas;
  }

  globalThis.document = {
    createElement(kind) {
      assert.equal(kind, 'canvas');
      return makeCanvas();
    },
  };
  globalThis.Image = class MockImage {
    set src(value) {
      this._src = value;
      const dims = imageSizes.get(value) || { width: 90, height: 60 };
      this.width = dims.width;
      this.height = dims.height;
      queueMicrotask(() => this.onload?.());
    }
    get src() { return this._src; }
  };

  return {
    canvases,
    makeCanvas,
    restore() {
      if (prevDocument === undefined) delete globalThis.document; else globalThis.document = prevDocument;
      if (prevImage === undefined) delete globalThis.Image; else globalThis.Image = prevImage;
    },
  };
}

test('editorViewScale 按缩放与像素比计算视图倍率，遵守上下限且不低于文档分辨率', () => {
  const doc360 = { width_mm: 60, height_mm: 24, dpi: 360 };
  const base360 = rasterGeometry(doc360); // 850 x 340

  // Low zoom / 1x DPR never drops below 1 (document resolution floor).
  assert.equal(editorViewScale(doc360, { zoom: 0.25, devicePixelRatio: 1 }), 1);
  assert.equal(editorViewScale(doc360, { zoom: 1, devicePixelRatio: 1 }), 1);
  assert.equal(editorViewScale(doc360, { zoom: 2, devicePixelRatio: 1 }), 1);

  // High zoom or HiDPI matches CSS size * devicePixelRatio.
  const s2x2 = editorViewScale(doc360, { zoom: 2, devicePixelRatio: 2 });
  assert.ok(s2x2 > 1);
  assert.equal(Math.round(base360.width * s2x2), Math.round(doc360.width_mm * CSS_PX_PER_MM * 2 * 2));
  assert.equal(Math.round(base360.height * s2x2), Math.round(doc360.height_mm * CSS_PX_PER_MM * 2 * 2));

  const s6x2 = editorViewScale(doc360, { zoom: 6, devicePixelRatio: 2 });
  assert.equal(Math.round(base360.width * s6x2), Math.round(doc360.width_mm * CSS_PX_PER_MM * 6 * 2));
  assert.equal(Math.round(base360.height * s6x2), Math.round(doc360.height_mm * CSS_PX_PER_MM * 6 * 2));

  // Lower document DPI (180 / 203 / 300 dpi) scales up even at moderate zoom.
  const doc180 = { width_mm: 60, height_mm: 24, dpi: 180 };
  const s180 = editorViewScale(doc180, { zoom: 2, devicePixelRatio: 1 });
  assert.ok(s180 > 1.05);
  assert.equal(Math.round(rasterGeometry(doc180).width * s180), Math.round(doc180.width_mm * CSS_PX_PER_MM * 2));

  // Portrait orientation scales symmetrically and caps on height.
  const portrait = { width_mm: 24, height_mm: 300, dpi: 360 };
  const pBase = rasterGeometry(portrait); // 340 x 4252
  const pScale = editorViewScale(portrait, { zoom: 6, devicePixelRatio: 2 });
  assert.ok(pScale > 1);
  assert.ok(Math.round(pBase.height * pScale) <= EDITOR_MAX_VIEW_SIDE);
  assert.ok(Math.round(pBase.height * pScale) >= EDITOR_MAX_VIEW_SIDE - 1);

  // Single-side cap proportionally limits long horizontal labels.
  const longDoc = { width_mm: 300, height_mm: 24, dpi: 360 };
  const lBase = rasterGeometry(longDoc); // 4252 x 340
  const lScale = editorViewScale(longDoc, { zoom: 6, devicePixelRatio: 2 });
  assert.ok(Math.round(lBase.width * lScale) <= EDITOR_MAX_VIEW_SIDE);
  assert.ok(Math.round(lBase.width * lScale) * Math.round(lBase.height * lScale) <= EDITOR_MAX_VIEW_PIXELS);

  // Total-pixel cap proportionally limits large square labels.
  const largeSquare = { width_mm: 120, height_mm: 120, dpi: 360 };
  const sqBase = rasterGeometry(largeSquare); // 1701 x 1701
  const sqScale = editorViewScale(largeSquare, { zoom: 6, devicePixelRatio: 2 });
  const sqW = Math.round(sqBase.width * sqScale);
  const sqH = Math.round(sqBase.height * sqScale);
  assert.ok(sqScale > 1);
  assert.ok(sqW <= EDITOR_MAX_VIEW_SIDE && sqH <= EDITOR_MAX_VIEW_SIDE);
  assert.ok(sqW * sqH <= EDITOR_MAX_VIEW_PIXELS);
  assert.ok(sqW * sqH > EDITOR_MAX_VIEW_PIXELS * 0.99);

  // A valid document whose base size already exceeds EDITOR_MAX_VIEW_SIDE stays at 1 (never downgraded).
  const hugeValid = { width_mm: 700, height_mm: 24, dpi: 360 };
  assert.ok(rasterGeometry(hugeValid).width > EDITOR_MAX_VIEW_SIDE);
  assert.equal(editorViewScale(hugeValid, { zoom: 6, devicePixelRatio: 2 }), 1);

  // Interactive limits cap large zoomed renders while staying >= 1.
  const interactiveScale = editorViewScale(doc360, {
    zoom: 6,
    devicePixelRatio: 2,
    maxSide: EDITOR_INTERACTIVE_MAX_SIDE,
    maxPixels: EDITOR_INTERACTIVE_MAX_PIXELS,
  });
  assert.ok(interactiveScale >= 1 && interactiveScale < s6x2);
  assert.ok(Math.round(base360.width * interactiveScale) <= EDITOR_INTERACTIVE_MAX_SIDE);
  assert.ok(Math.round(base360.width * interactiveScale) * Math.round(base360.height * interactiveScale) <= EDITOR_INTERACTIVE_MAX_PIXELS);

  // Non-finite or non-positive inputs fall back safely to >= 1.
  assert.equal(editorViewScale(doc360, { zoom: 0, devicePixelRatio: -2 }), 1);
  assert.equal(editorViewScale(doc360, { zoom: Number.NaN, devicePixelRatio: Number.NaN }), 1);
});

test('renderDocument 默认不传视图倍率保持设备分辨率，传入 viewScale 按倍率缩放且毫米坐标不变', async () => {
  const harness = createRecordingCanvasHarness({
    imageSizes: new Map([['data:image/png;base64,IMG', { width: 200, height: 100 }]]),
  });
  try {
    const doc = newDocument();
    doc.width_mm = 60;
    doc.height_mm = 24;
    doc.dpi = 360;
    doc.objects = [
      createObject('text', doc, {
        text: 'hello', x_mm: 10, y_mm: 4, width_mm: 25, height_mm: 8,
        font_size_mm: 4, text_effect: 'faded',
      }),
      createObject('rect', doc, {
        x_mm: 36, y_mm: 4, width_mm: 10, height_mm: 8, fill_pattern: 'diag_right',
      }),
      createObject('image', doc, {
        x_mm: 48, y_mm: 4, width_mm: 10, height_mm: 8, source: 'data:image/png;base64,IMG',
      }),
    ];

    const base = await renderDocument(doc, { draft: true });
    assert.equal(base.width, 850);
    assert.equal(base.height, 340);
    assert.equal(base.feed_dpi, 360);
    assert.equal(base.head_dpi, 360);
    assert.equal(base.png_base64, 'AQ==');
    const baseMain = harness.canvases[0];
    assert.equal(baseMain.toDataUrlCalls, 1);

    harness.canvases.length = 0;
    const scaled = await renderDocument(doc, { draft: true, viewScale: 2.5 });
    assert.equal(scaled.width, Math.round(850 * 2.5));
    assert.equal(scaled.height, Math.round(340 * 2.5));
    assert.equal(scaled.feed_dpi, 360);
    assert.equal(scaled.head_dpi, 360);
    assert.equal(scaled.png_base64, 'AQ==');

    const scaledMain = harness.canvases[0];
    // Text glyph normalized position on canvas (mm coordinate) is invariant across viewScale.
    const baseGlyph = baseMain.ops.find((o) => o.op === 'fillText' && o.text === 'h');
    const scaledGlyph = scaledMain.ops.find((o) => o.op === 'fillText' && o.text === 'h');
    assert.ok(baseGlyph && scaledGlyph);
    near(scaledGlyph.p.x / scaled.width, baseGlyph.p.x / base.width, 1e-6);
    near(scaledGlyph.p.y / scaled.height, baseGlyph.p.y / base.height, 1e-6);
    // 1-bit monochrome text and shape pattern fills disable smoothing in scaled view to avoid gray blur.
    assert.equal(scaledGlyph.smoothing, false);
    const scaledShapeFill = scaledMain.ops.find((o) => o.op === 'fill' && o.fillStyle?.__pattern);
    assert.ok(scaledShapeFill);
    assert.equal(scaledShapeFill.smoothing, false);

    // Image object keeps smoothing enabled for display-resolution resampling and preserves mm bounds.
    const baseImg = baseMain.ops.find((o) => o.op === 'drawImage');
    const scaledImg = scaledMain.ops.find((o) => o.op === 'drawImage');
    assert.ok(baseImg && scaledImg);
    assert.equal(scaledImg.smoothing, true);
    near(scaledImg.p0.x / scaled.width, baseImg.p0.x / base.width, 1e-6);
    near(scaledImg.p1.x / scaled.width, baseImg.p1.x / base.width, 1e-6);
    near(scaledImg.p0.y / scaled.height, baseImg.p0.y / base.height, 1e-6);
    near(scaledImg.p1.y / scaled.height, baseImg.p1.y / base.height, 1e-6);

    // encodePng: false skips synchronous PNG encoding for editor canvas redraws.
    harness.canvases.length = 0;
    const noPng = await renderDocument(doc, { draft: true, viewScale: 2, encodePng: false });
    assert.equal(noPng.png_base64, null);
    assert.equal(harness.canvases[0].toDataUrlCalls, 0);

    // Rejects invalid or out-of-budget viewScale values.
    await assert.rejects(renderDocument(doc, { viewScale: 0.5 }), /viewScale/);
    await assert.rejects(renderDocument(doc, { viewScale: 0 }), /viewScale/);
    await assert.rejects(renderDocument(doc, { viewScale: Number.NaN }), /viewScale/);
    await assert.rejects(renderDocument(doc, { viewScale: 50 }), /pixel budget/);
  } finally {
    harness.restore();
  }
});

test('条码在缩放编辑视图下保持纯整数像素目标与关闭插值，输出路径保持严格设备整数像素', async () => {
  const pngB64 = 'QkFSQ09ERQ==';
  const dataUrl = `data:image/png;base64,${pngB64}`;
  const harness = createRecordingCanvasHarness({
    imageSizes: new Map([[dataUrl, { width: 90, height: 60 }]]),
  });
  const apiPayloads = [];
  const api = async (path, method, body) => {
    assert.equal(path, '/api/barcodes');
    assert.equal(method, 'POST');
    apiPayloads.push(body);
    return { png_base64: pngB64, effective_scale: 3 };
  };

  try {
    for (const rotation of [0, 90, 180, -90]) {
      const doc = newDocument();
      doc.width_mm = 60;
      doc.height_mm = 30;
      doc.dpi = 360;
      doc.objects = [
        createObject('barcode', doc, {
          symbology: 'CODE_128', text: 'A123', scale: 3, bar_height: 60,
          x_mm: 5.3, y_mm: 4.7, width_mm: 24, height_mm: 20, rotation,
        }),
      ];

      harness.canvases.length = 0;
      const out = await renderDocument(doc, { api, draft: true });
      const outDraw = harness.canvases[0].ops.find((o) => o.op === 'drawImage');
      assert.ok(outDraw);
      assert.equal(outDraw.smoothing, false);
      assert.equal(Number.isInteger(Math.round(outDraw.p0.x * 1e6) / 1e6), true);

      harness.canvases.length = 0;
      const viewScale = 2.345;
      const view = await renderDocument(doc, { api, draft: true, viewScale });
      const viewMain = harness.canvases[0];
      const viewDraw = viewMain.ops.find((o) => o.op === 'drawImage');
      assert.ok(viewDraw);
      assert.equal(viewDraw.smoothing, false);
      // After identity setTransform, destination drawImage coordinates and extents are exact integers.
      assert.equal(Number.isInteger(viewDraw.dx), true);
      assert.equal(Number.isInteger(viewDraw.dy), true);
      assert.equal(Number.isInteger(viewDraw.dw), true);
      assert.equal(Number.isInteger(viewDraw.dh), true);
      near(Math.round(viewDraw.p0.x), viewDraw.p0.x, 1e-9);
      near(Math.round(viewDraw.p0.y), viewDraw.p0.y, 1e-9);
      near(Math.round(viewDraw.p1.x), viewDraw.p1.x, 1e-9);
      near(Math.round(viewDraw.p1.y), viewDraw.p1.y, 1e-9);

      // Bounding box center in normalized coordinates matches output placement closely.
      const outCx = (outDraw.p0.x + outDraw.p1.x) / 2 / out.width;
      const outCy = (outDraw.p0.y + outDraw.p1.y) / 2 / out.height;
      const viewCx = (viewDraw.p0.x + viewDraw.p1.x) / 2 / view.width;
      const viewCy = (viewDraw.p0.y + viewDraw.p1.y) / 2 / view.height;
      near(viewCx, outCx, 0.003);
      near(viewCy, outCy, 0.003);
    }

    // Barcode cache hits across viewScale changes: only one API request for identical payload.
    assert.equal(apiPayloads.length, 1);
  } finally {
    harness.restore();
  }
});

test('mirror_output 在缩放编辑视图下按高分辨率画布整幅镜像', async () => {
  const harness = createRecordingCanvasHarness();
  try {
    const doc = newDocument();
    doc.width_mm = 60;
    doc.height_mm = 24;
    doc.dpi = 360;
    doc.mirror_output = true;
    doc.objects = [createObject('text', doc, { text: 'hello', x_mm: 5, y_mm: 4, width_mm: 20, height_mm: 8 })];

    const scaled = await renderDocument(doc, { draft: true, viewScale: 2, encodePng: false });
    assert.equal(scaled.width, 1700);
    assert.equal(scaled.height, 680);
    assert.equal(harness.canvases.length, 2); // main canvas + mirror buffer canvas
    assert.equal(harness.canvases[1].width, 1700);
    assert.equal(harness.canvases[1].height, 680);
    const flipTranslate = harness.canvases[0].ops.find((o) => o.op === 'translate' && o.x === 1700 && o.y === 0);
    const flipScale = harness.canvases[0].ops.find((o) => o.op === 'scale' && o.x === -1 && o.y === 1);
    assert.ok(flipTranslate && flipScale);
  } finally {
    harness.restore();
  }
});

test('createCanvasEditor 随缩放、DPR 变化和拖动起止正确重绘，命中测试与毫米坐标不受位图尺寸影响', async () => {
  const harness = createRecordingCanvasHarness();
  const listeners = new Map();
  let capturedPointer = null;
  const overlay = {
    ...harness.makeCanvas(),
    parentElement: { style: {} },
    focus() {},
    addEventListener(type, fn) { listeners.set(type, fn); },
    setPointerCapture(id) { capturedPointer = id; },
    hasPointerCapture(id) { return capturedPointer === id; },
    releasePointerCapture(id) { if (capturedPointer === id) capturedPointer = null; },
    getBoundingClientRect() {
      const w = parseFloat(this.style.width) || 1;
      const h = parseFloat(this.style.height) || 1;
      return { left: 0, top: 0, width: w, height: h };
    },
  };
  const displayCanvas = harness.makeCanvas();

  let mockDpr = 1;
  let mediaListeners = new Set();
  const resizeListeners = new Set();
  const mockWin = {
    get devicePixelRatio() { return mockDpr; },
    matchMedia() {
      return {
        addEventListener(type, fn) { if (type === 'change') mediaListeners.add(fn); },
        removeEventListener(type, fn) { if (type === 'change') mediaListeners.delete(fn); },
      };
    },
    addEventListener(type, fn) { if (type === 'resize') resizeListeners.add(fn); },
    removeEventListener(type, fn) { if (type === 'resize') resizeListeners.delete(fn); },
  };

  let dprNotifications = 0;
  const state = createState();
  state.active = true;
  state.zoom = 1;
  state.grid = false;
  const textObj = createObject('text', state.document, { text: 'hello', x_mm: 10, y_mm: 5, width_mm: 20, height_mm: 8 });
  state.document.objects.push(textObj);

  const editor = createCanvasEditor({
    state,
    canvas: displayCanvas,
    overlay,
    api: async () => ({}),
    getRow: () => ({ row: {}, sequence: state.sequence, index: 0 }),
    getMarginContext: () => ({}),
    onSelection: () => {},
    onChange: () => {},
    onDprChange: () => { dprNotifications++; },
    win: mockWin,
  });

  try {
    // 1. At zoom=1, dpr=1, 360 dpi: canvas renders at base document resolution (850x340).
    await editor.redraw();
    assert.equal(displayCanvas.width, 850);
    assert.equal(displayCanvas.height, 340);

    // 2. Zooming from 1 to 2 at dpr=1 still needs viewScale=1, so syncView skips redundant re-render.
    const beforeCount = harness.canvases.length;
    state.zoom = 2;
    editor.syncView({ interactive: false });
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(harness.canvases.length, beforeCount);
    assert.equal(displayCanvas.width, 850);

    // 3. Changing DPR from 1 -> 2 triggers re-render at display resolution (907x363) and notifies onDprChange.
    mockDpr = 2;
    for (const fn of [...mediaListeners]) fn();
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(dprNotifications, 1);
    assert.equal(displayCanvas.width, Math.round(60 * CSS_PX_PER_MM * 2 * 2));
    assert.equal(displayCanvas.height, Math.round(24 * CSS_PX_PER_MM * 2 * 2));

    // 4. Zooming to 6x at dpr=2 triggers full high-res render (2721x1089).
    state.zoom = 6;
    editor.syncView({ interactive: false });
    await new Promise((r) => setTimeout(r, 10));
    const fullW = Math.round(60 * CSS_PX_PER_MM * 6 * 2);
    const fullH = Math.round(24 * CSS_PX_PER_MM * 6 * 2);
    assert.equal(displayCanvas.width, fullW);
    assert.equal(displayCanvas.height, fullH);

    // 5. Dragging object at 6x zoom hits accurately in mm, steps down to interactive resolution during move,
    //    and upgrades back to full display resolution on pointerup.
    const cssW = parseFloat(overlay.style.width);
    const cssH = parseFloat(overlay.style.height);
    const startX = (15 / 60) * cssW;
    const startY = (9 / 24) * cssH;
    listeners.get('pointerdown')({ button: 0, clientX: startX, clientY: startY, pointerId: 1, shiftKey: false, altKey: false });
    assert.equal(state.selection.has(textObj.id), true);

    const deltaMmX = 5;
    const moveX = ((15 + deltaMmX) / 60) * cssW;
    listeners.get('pointermove')({ clientX: moveX, clientY: startY, pointerId: 1, shiftKey: false, altKey: true });
    await new Promise((r) => setTimeout(r, 10));
    near(textObj.x_mm, 15, 1e-6);
    // Interactive cap keeps move renders below full 2721px while staying >= 850px.
    assert.ok(displayCanvas.width >= 850 && displayCanvas.width < fullW);

    listeners.get('pointerup')({ clientX: moveX, clientY: startY, pointerId: 1 });
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(displayCanvas.width, fullW);
    assert.equal(displayCanvas.height, fullH);

    // 6. Interactive zoom slider drag settles to crisp resolution after pause.
    state.zoom = 4;
    editor.syncView({ interactive: true });
    assert.equal(displayCanvas.width, fullW); // still previous bitmap immediately during slider tick
    await new Promise((r) => setTimeout(r, 200));
    assert.equal(displayCanvas.width, Math.round(60 * CSS_PX_PER_MM * 4 * 2));
  } finally {
    editor.dispose();
    harness.restore();
  }
});

test('watchDevicePixelRatio 支持 resize 回退并正确清理监听器', () => {
  let dpr = 1;
  const resizeFns = new Set();
  const seen = [];
  const win = {
    get devicePixelRatio() { return dpr; },
    addEventListener(type, fn) { if (type === 'resize') resizeFns.add(fn); },
    removeEventListener(type, fn) { if (type === 'resize') resizeFns.delete(fn); },
  };
  const stop = watchDevicePixelRatio((next) => seen.push(next), win);
  assert.equal(resizeFns.size, 1);
  for (const fn of resizeFns) fn();
  assert.deepEqual(seen, []);
  dpr = 1.5;
  for (const fn of resizeFns) fn();
  assert.deepEqual(seen, [1.5]);
  stop();
  assert.equal(resizeFns.size, 0);
});

test('快速打印路径绝不传入编辑器视图倍率', () => {
  const quickSource = fs.readFileSync(new URL('../web/quick-print.js', import.meta.url), 'utf8');
  assert.doesNotMatch(quickSource, /\bviewScale\b/);
});
