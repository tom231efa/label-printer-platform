import test from 'node:test';
import assert from 'node:assert/strict';

import { removeBorderBackground } from '../web/editor-image-key.js';
import { newDocument, validateDocument } from '../web/editor-model.js';

function makeImage(w, h, fill = [255, 255, 255, 255]) {
  const data = new Uint8ClampedArray(w * h * 4);
  for (let i = 0; i < w * h; i++) {
    data[i * 4] = fill[0];
    data[i * 4 + 1] = fill[1];
    data[i * 4 + 2] = fill[2];
    data[i * 4 + 3] = fill[3];
  }
  return data;
}

function setPx(data, w, x, y, [r, g, b, a = 255]) {
  const o = (y * w + x) * 4;
  data[o] = r; data[o + 1] = g; data[o + 2] = b; data[o + 3] = a;
}

const alphaAt = (data, w, x, y) => data[(y * w + x) * 4 + 3];

test('白底去底只移除四周连通背景，保留前景与封闭内部白孔', () => {
  // 7x7: outer 1px white border, 5x5 black ring, 3x3 enclosed white interior.
  const w = 7, h = 7;
  const img = makeImage(w, h, [255, 255, 255, 255]);
  for (let y = 1; y <= 5; y++) {
    for (let x = 1; x <= 5; x++) {
      const onRing = x === 1 || x === 5 || y === 1 || y === 5;
      if (onRing) setPx(img, w, x, y, [0, 0, 0, 255]);
    }
  }
  const { data, removed } = removeBorderBackground(img, w, h);
  assert.equal(removed, 24);
  assert.equal(alphaAt(data, w, 0, 0), 0);
  assert.equal(alphaAt(data, w, 6, 6), 0);
  // Black ring stays opaque.
  assert.equal(alphaAt(data, w, 1, 1), 255);
  assert.equal(alphaAt(data, w, 5, 3), 255);
  // Enclosed interior white hole is NOT connected to border -> stays opaque!
  assert.equal(alphaAt(data, w, 3, 3), 255);
  // Original buffer is never mutated.
  assert.equal(alphaAt(img, w, 0, 0), 255);
});

test('浅色带噪底在默认容差内完整去底，且不误伤深色或中灰前景', () => {
  const w = 8, h = 8;
  const img = makeImage(w, h, [250, 250, 248, 255]);
  // Add gentle JPEG-like light noise (238..255) across background.
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const n = ((x * 7 + y * 13) % 16);
      setPx(img, w, x, y, [240 + n, 239 + n, 238 + n, 255]);
    }
  }
  // Center 4x4 foreground: dark + medium gray (160, 160, 160).
  for (let y = 2; y <= 5; y++) {
    for (let x = 2; x <= 5; x++) {
      setPx(img, w, x, y, y === 2 ? [160, 160, 160, 255] : [20, 20, 20, 255]);
    }
  }
  const { data, removed } = removeBorderBackground(img, w, h);
  assert.equal(removed, 48);
  assert.equal(alphaAt(data, w, 0, 0), 0);
  assert.equal(alphaAt(data, w, 1, 4), 0);
  assert.equal(alphaAt(data, w, 2, 2), 255);
  assert.equal(alphaAt(data, w, 4, 4), 255);
});

test('前景贴边时不被去底，且 50/50 边界平局优先移除浅色底', () => {
  // Left half (x = 0..2) is solid black touching top/left/bottom edges; right half (x = 3..5) is white.
  const w = 6, h = 6;
  const img = makeImage(w, h, [255, 255, 255, 255]);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < 3; x++) setPx(img, w, x, y, [0, 0, 0, 255]);
  }
  const { data, removed } = removeBorderBackground(img, w, h);
  assert.equal(removed, 18);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < 3; x++) assert.equal(alphaAt(data, w, x, y), 255);
    for (let x = 3; x < w; x++) assert.equal(alphaAt(data, w, x, y), 0);
  }
});

test('已带透明通道的图片：四周已透明时不破坏内部，半透明前景边缘保持不变', () => {
  // Case 1: Fully transparent border around an opaque white-and-black emblem.
  const w = 6, h = 6;
  const transparentImg = makeImage(w, h, [0, 0, 0, 0]);
  for (let y = 1; y <= 4; y++) {
    for (let x = 1; x <= 4; x++) {
      setPx(transparentImg, w, x, y, (x === 2 && y === 2) ? [0, 0, 0, 255] : [255, 255, 255, 255]);
    }
  }
  const res1 = removeBorderBackground(transparentImg, w, h);
  assert.equal(res1.removed, 0);
  assert.equal(alphaAt(res1.data, w, 0, 0), 0);
  assert.equal(alphaAt(res1.data, w, 1, 1), 255);
  assert.equal(alphaAt(res1.data, w, 2, 2), 255);

  // Case 2: Partially transparent border + opaque white bg + semi-transparent dark anti-aliased edge.
  const mixed = makeImage(w, h, [255, 255, 255, 255]);
  setPx(mixed, w, 0, 0, [0, 0, 0, 0]);
  setPx(mixed, w, 5, 0, [0, 0, 0, 0]);
  setPx(mixed, w, 2, 2, [30, 30, 30, 128]);
  setPx(mixed, w, 3, 2, [0, 0, 0, 255]);
  const res2 = removeBorderBackground(mixed, w, h);
  assert.equal(alphaAt(res2.data, w, 0, 0), 0);
  assert.equal(alphaAt(res2.data, w, 1, 0), 0);
  assert.equal(alphaAt(res2.data, w, 2, 2), 128);
  assert.equal(alphaAt(res2.data, w, 3, 2), 255);
});

test('非白纯色底同样可去底，且文档校验接受布尔值、兼容旧文档、拒绝非布尔值', () => {
  const w = 5, h = 5;
  const img = makeImage(w, h, [210, 232, 250, 255]);
  setPx(img, w, 2, 2, [20, 20, 20, 255]);
  const { data, removed } = removeBorderBackground(img, w, h);
  assert.equal(removed, 24);
  assert.equal(alphaAt(data, w, 0, 0), 0);
  assert.equal(alphaAt(data, w, 2, 2), 255);

  const doc = newDocument();
  doc.objects.push({
    id: 'img-1', type: 'image', x_mm: 1, y_mm: 1, width_mm: 10, height_mm: 10, rotation: 0,
    source: 'data:image/png;base64,iVBORw0KGgo=', fit: 'contain',
  });
  assert.doesNotThrow(() => validateDocument(doc));
  doc.objects[0].transparent_bg = true;
  assert.doesNotThrow(() => validateDocument(doc));
  doc.objects[0].transparent_bg = false;
  assert.doesNotThrow(() => validateDocument(doc));
  doc.objects[0].transparent_bg = 'true';
  assert.throws(() => validateDocument(doc), /透明背景/);
});
