// Unit tests for U3 editing & data workflow fixes and post-merge editor polish helpers.
import test from 'node:test';
import assert from 'node:assert/strict';

import {
  addObject, createObject, createState, defaultNewBarcode, fitDefaultObject,
  newDocument, resolveStaggeredPosition,
} from '../web/editor-model.js';
import {
  autoMatchColumnsToDocument, formatPreviewRecord, resolveAutoMatchScope,
} from '../web/editor-data-model.js';
import { buildCanvasFont, buildFontFamilyStack } from '../web/editor-fonts.js';
import { drawGuidesOverlay } from '../web/editor-canvas-guides.js';
import { overlayPalette, parseHexRgb, rgbLuminance } from '../web/editor-overlay-palette.js';
import { resolveTapePreview } from '../web/editor-tape-preview.js';

const overlaps = (a, b, tol = 0.05) => (
  a.x_mm < b.x_mm + b.width_mm - tol && a.x_mm + a.width_mm > b.x_mm + tol
  && a.y_mm < b.y_mm + b.height_mm - tol && a.y_mm + a.height_mm > b.y_mm + tol
);

test('UX-13: 连续插入对象自动错位，窄带下不越界，并遵守显式坐标与居中开关', () => {
  const doc = newDocument();
  const box = { x_mm: 2, y_mm: 2, width_mm: 56, height_mm: 20 };

  // Empty canvas places at default base position inside content box.
  const f1 = fitDefaultObject(doc, 'text', { width_mm: 18, height_mm: 6, font_size_mm: 4, text: '标签文字' });
  assert.equal(f1.x_mm, 3);
  assert.equal(f1.y_mm, 2.4);
  const o1 = createObject('text', doc, { ...f1, text: '标签文字' });
  doc.objects.push(o1);

  // Second insertion staggers to the right on the same row without overlapping o1.
  const f2 = fitDefaultObject(doc, 'text', { width_mm: 18, height_mm: 6, font_size_mm: 4, text: '标签文字' });
  assert.equal(overlaps(o1, f2), false);
  assert.ok(f2.x_mm >= o1.x_mm + o1.width_mm - 0.01);
  const o2 = createObject('text', doc, { ...f2, text: '标签文字' });
  doc.objects.push(o2);

  // Third insertion (wide barcode) cannot fit on row 1 and cleanly moves below without overlapping o1/o2.
  const f3 = fitDefaultObject(doc, 'barcode', { height_mm: 9 });
  assert.equal(overlaps(o1, f3), false);
  assert.equal(overlaps(o2, f3), false);
  assert.ok(f3.y_mm >= o1.y_mm + o1.height_mm - 0.01);
  assert.ok(f3.x_mm >= box.x_mm && f3.y_mm >= box.y_mm);
  assert.ok(f3.x_mm + f3.width_mm <= box.x_mm + box.width_mm + 0.01);
  assert.ok(f3.y_mm + f3.height_mm <= box.y_mm + box.height_mm + 0.01);

  // Hidden objects do not block placement.
  const hiddenDoc = newDocument();
  hiddenDoc.objects.push(createObject('text', hiddenDoc, { x_mm: 2, y_mm: 2, width_mm: 20, height_mm: 6, hidden: true }));
  const hiddenPos = resolveStaggeredPosition(hiddenDoc, { x_mm: 2, y_mm: 2, width_mm: 20, height_mm: 6 }, box);
  assert.deepEqual(hiddenPos, { x_mm: 2, y_mm: 2 });

  // Narrow 6 mm tape: stays strictly within the content box even when cascading diagonally.
  const narrow = Object.assign(newDocument(), { width_mm: 30, height_mm: 6, dpi: 180, margins_mm: { left: 1, right: 1, top: 0.5, bottom: 0.5 } });
  const nBox = { x_mm: 1, y_mm: 0.5, width_mm: 28, height_mm: 5 };
  narrow.objects.push(createObject('rect', narrow, { x_mm: 1, y_mm: 0.5, width_mm: 20, height_mm: 5 }));
  const nPos = resolveStaggeredPosition(narrow, { x_mm: 1, y_mm: 0.5, width_mm: 16, height_mm: 4 }, nBox);
  assert.ok(nPos.x_mm >= nBox.x_mm && nPos.y_mm >= nBox.y_mm);
  assert.ok(nPos.x_mm + 16 <= nBox.x_mm + nBox.width_mm + 0.01);
  assert.ok(nPos.y_mm + 4 <= nBox.y_mm + nBox.height_mm + 0.01);
  assert.ok(nPos.x_mm > 1);

  // Explicit preferred coordinates, stagger:false, and table bypass auto-stagger.
  const pinned = fitDefaultObject(doc, 'text', { preferredX: 3, preferredY: 2.4 });
  assert.equal(pinned.x_mm, 3);
  assert.equal(pinned.y_mm, 2.4);
  const noStagger = fitDefaultObject(doc, 'text', { stagger: false });
  assert.equal(noStagger.x_mm, 3);
  assert.equal(noStagger.y_mm, 2.4);
  const tbl = fitDefaultObject(doc, 'table');
  assert.equal(tbl.x_mm, 1);
  assert.equal(tbl.y_mm, 1);
});

test('UX-14: 新建条码默认采用 Code 128 与可编码示例，并按纸高与分辨率自适应尺寸', () => {
  const catalog = [
    { id: 'CODE_128', name: 'Code 128', two_dimensional: false },
    { id: 'QR_CODE', name: 'QR Code', two_dimensional: true },
  ];
  const baseObj = createObject('barcode', newDocument());
  assert.equal(baseObj.symbology, 'CODE_128');
  assert.equal(baseObj.text, '12345678');

  // 24 mm @ 360 DPI -> readable bar height with human-readable text enabled.
  const doc24 = newDocument();
  const d24 = defaultNewBarcode(doc24, { width_mm: 36, height_mm: 14, barcodeTypes: catalog });
  assert.equal(d24.symbology, 'CODE_128');
  assert.equal(d24.text, '12345678');
  assert.equal(d24.include_text, true);
  assert.ok(d24.scale >= 1 && d24.scale <= 4);
  assert.ok(d24.bar_height >= 16 && d24.bar_height <= Math.round(14 * 360 / 25.4));

  // Narrow 6 mm @ 180 DPI -> hides human-readable text to preserve scannable bar height.
  const doc6 = Object.assign(newDocument(), { width_mm: 40, height_mm: 6, dpi: 180 });
  const d6 = defaultNewBarcode(doc6, { width_mm: 28, height_mm: 5, barcodeTypes: catalog });
  assert.equal(d6.symbology, 'CODE_128');
  assert.equal(d6.include_text, false);
  assert.ok(d6.scale >= 1 && d6.bar_height >= 8);

  // 2D barcode (QR_CODE) uses 2D scale and disables 1D caption.
  const dQr = defaultNewBarcode(doc24, { width_mm: 16, height_mm: 16, barcodeTypes: catalog, symbology: 'QR_CODE' });
  assert.equal(dQr.symbology, 'QR_CODE');
  assert.equal(dQr.include_text, false);
  assert.ok(dQr.scale >= 2 && dQr.scale <= 6);
});

test('UX-15: 自动绑列在未选或仅单选时作用于整张画布，多选时仅作用于所选对象', () => {
  const state = createState();
  const t1 = addObject(state, 'text', { x_mm: 2, y_mm: 2, width_mm: 20, height_mm: 6, text: '标题' });
  const t2 = addObject(state, 'text', { x_mm: 2, y_mm: 10, width_mm: 20, height_mm: 6, text: '编号' });
  const t3 = addObject(state, 'text', { x_mm: 26, y_mm: 10, width_mm: 20, height_mm: 6, text: '备注' });
  const r1 = addObject(state, 'rect', { x_mm: 48, y_mm: 2, width_mm: 8, height_mm: 8 });
  const r2 = addObject(state, 'rect', { x_mm: 48, y_mm: 12, width_mm: 8, height_mm: 8 });

  // 0 selected -> whole canvas.
  assert.deepEqual(resolveAutoMatchScope(state.document, new Set()), { scoped: false, selectedIds: null });

  // 1 bindable object selected -> still whole canvas (prevents accidental 1-column binding after editing).
  const singleScope = resolveAutoMatchScope(state.document, new Set([t1.id]));
  assert.deepEqual(singleScope, { scoped: false, selectedIds: null });
  const resAll = autoMatchColumnsToDocument(state.document, ['名称', '工号', '部门'], {
    mode: 'order',
    selectedIds: singleScope.selectedIds,
  });
  assert.equal(resAll.scoped, false);
  assert.equal(resAll.matchedCount, 3);
  assert.equal(resAll.document.objects.find((o) => o.id === t1.id).text, '{{名称}}');
  assert.equal(resAll.document.objects.find((o) => o.id === t2.id).text, '{{工号}}');
  assert.equal(resAll.document.objects.find((o) => o.id === t3.id).text, '{{部门}}');

  // 2 bindable objects selected -> scoped only to those 2.
  const multiScope = resolveAutoMatchScope(state.document, new Set([t1.id, t2.id]));
  assert.equal(multiScope.scoped, true);
  assert.deepEqual([...multiScope.selectedIds].sort(), [t1.id, t2.id].sort());
  const resScoped = autoMatchColumnsToDocument(state.document, ['A', 'B', 'C'], {
    mode: 'order',
    selectedIds: multiScope.selectedIds,
  });
  assert.equal(resScoped.scoped, true);
  assert.equal(resScoped.matchedCount, 2);
  assert.equal(resScoped.document.objects.find((o) => o.id === t1.id).text, '{{A}}');
  assert.equal(resScoped.document.objects.find((o) => o.id === t2.id).text, '{{B}}');
  assert.equal(resScoped.document.objects.find((o) => o.id === t3.id).text, '备注');

  // 2 non-bindable shapes selected -> falls back to whole canvas.
  assert.deepEqual(resolveAutoMatchScope(state.document, new Set([r1.id, r2.id])), { scoped: false, selectedIds: null });
});

test('UX-28: 数据预览条过滤空白列、折叠换行并最多展示前 3 个有效值', () => {
  assert.equal(formatPreviewRecord({ A: '001', B: '', C: '   ' }), '001');
  assert.equal(formatPreviewRecord({ A: '', B: '设备名', C: '型号\nPro', D: 'A1', E: '多余列' }), '设备名 · 型号 Pro · A1');
  assert.equal(formatPreviewRecord({ A: '', B: '\t\n ' }), '');
  assert.equal(formatPreviewRecord(null), '');
});

test('Step 2: 字体回退栈一致、深色带调色板高对比且辅助线无硬编码', () => {
  // 2.1: Canvas font stack matches buildFontFamilyStack across platforms.
  const textObj = { font_family: 'SimSun', invert_text: false };
  const fontStack = buildFontFamilyStack('SimSun', { platform: 'linux' });
  assert.ok(buildCanvasFont(textObj, 16, { platform: 'linux' }).endsWith(fontStack));

  // 2.2: Dark tape (black ground / white ink) yields dark bg + bright fg + bright border & ruler guides.
  const darkPreview = resolveTapePreview({
    printer: {
      id: 'p-black', enabled: true, status: 'ready',
      supply: {
        kind: 'tape',
        tape: { name: '黑底', rgb: '#1d1d1f', finish: 'plain' },
        text: { name: '白字', rgb: '#ffffff', finish: 'plain' },
      },
    },
  });
  const darkPal = overlayPalette(darkPreview);
  const lightPal = overlayPalette(null);
  assert.notEqual(darkPal.rulerGuide, lightPal.rulerGuide);
  assert.notEqual(darkPal.inlineBg, lightPal.inlineBg);
  assert.ok(rgbLuminance(parseHexRgb(darkPal.inlineBorder)) > rgbLuminance(parseHexRgb(lightPal.inlineBorder)));

  // drawGuidesOverlay honours the supplied dark-tape palette instead of hardcoded light colours.
  const strokes = [];
  const fakeCtx = {
    strokeStyle: '', lineWidth: 1,
    save() {}, restore() {}, setLineDash() {}, beginPath() {}, moveTo() {}, lineTo() {},
    stroke() { strokes.push(this.strokeStyle); },
  };
  drawGuidesOverlay(fakeCtx, { width_mm: 60, height_mm: 24, guides: [{ id: 'g1', axis: 'x', pos_mm: 20 }] }, {
    factor: 4, visible: true, palette: darkPal,
  });
  assert.deepEqual(strokes, [darkPal.rulerGuide]);
});
