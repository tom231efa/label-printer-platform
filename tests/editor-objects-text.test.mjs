import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, createObject, createState, fitSelectionToPrintArea,
  historyStep, linkSelection, newDocument, syncLinkedText, unlinkSelection,
} from '../web/editor-model.js';
import {
  effectiveTextBoxMode, effectiveTextEffect, fitTextFontSizeForBox,
  formatThousandSeparator, layoutText, textAlignLabelsForAdapter,
  textBoxModesForAdapter, textEffectsForAdapter,
} from '../web/editor-text-layout.js';
import { drawText } from '../web/editor-text.js';

// Deterministic font metric: Latin char width = 0.6 * fontPx, CJK char width = 1.0 * fontPx.
const fixedMeasure = (ch, fontPx) => (/[\u3000-\u9fff]/.test(ch) ? fontPx : fontPx * 0.6);

/**
 * Minimal pure-JS software Canvas2D rasterizer producing an 8-bit grayscale buffer so every
 * text effect can be binarized at threshold=128 and checked for real 1-bit pixel features.
 */
function createRasterMock(width, height) {
  const buf = new Uint8Array(width * height).fill(255);
  const stack = [];
  let state = { tx: 0, ty: 0, sx: 1, sy: 1, fontPx: 16 };
  let path = [];

  const parseColor = (style) => {
    if (style && typeof style === 'object' && style.__pattern) return style;
    const s = String(style || '#000000').toLowerCase();
    if (s === '#ffffff' || s === '#fff' || s === 'white') return 255;
    if (s === '#000000' || s === '#000' || s === 'black') return 0;
    const hex = s.match(/^#([0-9a-f]{6})$/);
    if (hex) {
      const r = parseInt(hex[1].slice(0, 2), 16);
      const g = parseInt(hex[1].slice(2, 4), 16);
      const b = parseInt(hex[1].slice(4, 6), 16);
      return Math.round(0.299 * r + 0.587 * g + 0.114 * b);
    }
    return 0;
  };

  const paintPixel = (px, py, styleObj) => {
    const ix = Math.floor(px), iy = Math.floor(py);
    if (ix < 0 || iy < 0 || ix >= width || iy >= height) return;
    if (typeof styleObj === 'number') {
      buf[iy * width + ix] = styleObj;
      return;
    }
    if (styleObj?.__pattern) {
      const { tile, color } = styleObj;
      const tx = ((ix % tile.width) + tile.width) % tile.width;
      const ty = ((iy % tile.height) + tile.height) % tile.height;
      if (tile.pixels[ty * tile.width + tx] === 1) buf[iy * width + ix] = parseColor(color);
    }
  };

  const fillBox = (x0, y0, w, h, style) => {
    const styleObj = parseColor(style);
    const gx0 = Math.floor(state.tx + x0 * state.sx);
    const gy0 = Math.floor(state.ty + y0 * state.sy);
    const gx1 = Math.ceil(state.tx + (x0 + w) * state.sx);
    const gy1 = Math.ceil(state.ty + (y0 + h) * state.sy);
    for (let y = gy0; y < gy1; y++) {
      for (let x = gx0; x < gx1; x++) paintPixel(x, y, styleObj);
    }
  };

  const ctx = {
    fillStyle: '#000000',
    strokeStyle: '#000000',
    lineWidth: 1,
    lineJoin: 'miter',
    textAlign: 'left',
    textBaseline: 'alphabetic',
    set font(v) {
      const m = String(v).match(/(\d+(?:\.\d+)?)px/);
      if (m) state.fontPx = Number(m[1]);
    },
    get font() { return `${state.fontPx}px sans-serif`; },
    measureText: (ch) => ({ width: fixedMeasure(ch, state.fontPx) }),
    save() { stack.push({ ...state, fillStyle: this.fillStyle, strokeStyle: this.strokeStyle, lineWidth: this.lineWidth }); },
    restore() {
      const prev = stack.pop();
      if (prev) {
        state = { tx: prev.tx, ty: prev.ty, sx: prev.sx, sy: prev.sy, fontPx: prev.fontPx };
        this.fillStyle = prev.fillStyle; this.strokeStyle = prev.strokeStyle; this.lineWidth = prev.lineWidth;
      }
    },
    translate(x, y) { state.tx += x * state.sx; state.ty += y * state.sy; },
    scale(x, y) { state.sx *= x; state.sy *= y; },
    rotate() {},
    fillRect(x, y, w, h) { fillBox(x, y, w, h, this.fillStyle); },
    strokeRect(x, y, w, h) {
      const lw = Math.max(1, this.lineWidth);
      fillBox(x - lw / 2, y - lw / 2, w + lw, lw, this.strokeStyle);
      fillBox(x - lw / 2, y + h - lw / 2, w + lw, lw, this.strokeStyle);
      fillBox(x - lw / 2, y - lw / 2, lw, h + lw, this.strokeStyle);
      fillBox(x + w - lw / 2, y - lw / 2, lw, h + lw, this.strokeStyle);
    },
    fillText(ch, x, y) {
      const gw = Math.max(2, fixedMeasure(ch, state.fontPx) - 2);
      const gh = Math.max(4, state.fontPx * 0.72);
      fillBox(x + 1, y - gh, gw, gh, this.fillStyle);
    },
    strokeText(ch, x, y) {
      const gw = Math.max(2, fixedMeasure(ch, state.fontPx) - 2);
      const gh = Math.max(4, state.fontPx * 0.72);
      const pad = Math.max(1, this.lineWidth / 2);
      fillBox(x + 1 - pad, y - gh - pad, gw + pad * 2, gh + pad * 2, this.strokeStyle);
    },
    beginPath() { path = []; },
    moveTo(x, y) { path.push({ op: 'M', x, y }); },
    lineTo(x, y) { path.push({ op: 'L', x, y }); },
    stroke() {
      const lw = Math.max(1, this.lineWidth);
      let prev = null;
      for (const p of path) {
        if (p.op === 'L' && prev) {
          const x0 = Math.min(prev.x, p.x), y0 = Math.min(prev.y, p.y);
          const w = Math.max(lw, Math.abs(p.x - prev.x)), h = Math.max(lw, Math.abs(p.y - prev.y));
          fillBox(x0, y0 - lw / 2, w, h, this.strokeStyle);
        }
        prev = p;
      }
    },
  };

  const binarize = (threshold = 128) => Uint8Array.from(buf, (v) => (v < threshold ? 0 : 255));
  const countBlack = (bin, x0 = 0, y0 = 0, x1 = width, y1 = height) => {
    let n = 0;
    for (let y = Math.max(0, y0); y < Math.min(height, y1); y++) {
      for (let x = Math.max(0, x0); x < Math.min(width, x1); x++) {
        if (bin[y * width + x] === 0) n++;
      }
    }
    return n;
  };
  return { ctx, buf, binarize, countBlack };
}

test('五种 Brother 文本框方式按各自规则计算行数、字号与目标框尺寸', () => {
  const scale = 10; // 10 px per mm
  const base = { font_size_mm: 5, line_height: 1.2, text_scale_x: 1, text_scale_y: 1, letter_spacing_mm: 0 };

  // 1. 自由尺寸：保持字号，框宽与框高随内容扩展
  const free = layoutText(fixedMeasure, { ...base, text_box_mode: 'free_size' }, 'ABCDEFGHIJ\nKLMNO', 200, 60, scale);
  assert.equal(free.fits, true);
  assert.equal(free.lines.length, 2);
  assert.equal(free.fontMm, 5);
  assert.ok(free.targetBoxWidthPx > 200, 'free_size width should grow beyond initial 200px');
  assert.ok(free.targetBoxHeightPx > 60, 'free_size height should grow for 2 lines');

  // 2. 自动长度：固定高度、宽度水平扩展；内容超过高度时缩小字号
  const autoLen = layoutText(fixedMeasure, { ...base, text_box_mode: 'auto_length' }, 'ABCDEFGHIJKLMN', 150, 80, scale);
  assert.equal(autoLen.fits, true);
  assert.equal(autoLen.lines.length, 1);
  assert.equal(autoLen.fontMm, 5);
  assert.ok(autoLen.targetBoxWidthPx > 150);
  assert.equal(autoLen.targetBoxHeightPx, 80);

  const autoLenTightH = layoutText(fixedMeasure, { ...base, text_box_mode: 'auto_length' }, 'L1\nL2\nL3', 150, 60, scale);
  assert.equal(autoLenTightH.fits, true);
  assert.ok(autoLenTightH.fontMm < 5, 'auto_length should shrink font when multi-line height exceeds box height');

  // 3. 固定框架尺寸：不换行，超出时缩小字号以适应（保持高宽比）
  const fixedShrink = layoutText(fixedMeasure, { ...base, text_box_mode: 'fixed_frame', keep_aspect: true }, 'ABCDEFGHIJKLMN', 180, 70, scale);
  assert.equal(fixedShrink.fits, true);
  assert.equal(fixedShrink.lines.length, 1);
  assert.ok(fixedShrink.fontMm < 5);
  assert.equal(fixedShrink.scaleX, 1);
  assert.equal(fixedShrink.targetBoxWidthPx, 180);

  // 3b. 固定框架尺寸 + 取消“保持高宽比不变”：优先压缩横向比例而保持字高
  const fixedCompress = layoutText(fixedMeasure, { ...base, text_box_mode: 'fixed_frame', keep_aspect: false }, 'ABCDEFGHIJKLMN', 180, 70, scale);
  assert.equal(fixedCompress.fits, true);
  assert.equal(fixedCompress.fontMm, 5);
  assert.ok(fixedCompress.scaleX < 0.6);

  // 4. 固定框架尺寸(环绕)：自动换行，换行后超出高度时继续缩小字号
  const fixedWrap = layoutText(fixedMeasure, { ...base, text_box_mode: 'fixed_frame_wrap' }, '标签打印机管理平台文字自动换行测试内容', 180, 90, scale);
  assert.equal(fixedWrap.fits, true);
  assert.ok(fixedWrap.lines.length >= 2, `expected wrapping, got ${fixedWrap.lines.length} line(s)`);
  assert.ok(fixedWrap.fontMm < 5, 'should shrink font so wrapped lines fit height');
  assert.equal(fixedWrap.targetBoxWidthPx, 180);
  assert.equal(fixedWrap.targetBoxHeightPx, 90);

  // 5. 长文本：固定宽度、自动换行、保持字号并向下扩展框高
  const longText = layoutText(fixedMeasure, { ...base, text_box_mode: 'long_text' }, '标签打印机长文本自动换行向下扩展', 180, 70, scale);
  assert.equal(longText.fits, true);
  assert.ok(longText.lines.length >= 4);
  assert.equal(longText.fontMm, 5);
  assert.equal(longText.targetBoxWidthPx, 180);
  assert.ok(longText.targetBoxHeightPx > 200);

  // 6. 旧文档缺省（clip）：不缩字不换行，溢出返回 fits=false
  const legacy = layoutText(fixedMeasure, { ...base }, 'ABCDEFGHIJKLMN', 180, 70, scale);
  assert.equal(effectiveTextBoxMode(base), 'clip');
  assert.equal(legacy.fits, false);
  assert.equal(legacy.fontMm, 5);
});

test('Epson 拖曳框设定（最大字号/最大宽度/最大间距/可变长度）与厂商用语切换生效', () => {
  const scale = 10;
  const obj = {
    font_size_mm: 8, line_height: 1.2, text_box_mode: 'fixed_frame',
    drag_box: { max_font_size_mm: 4, max_text_width_mm: 24, max_char_spacing_mm: 1.5, variable_length: true },
  };
  const res = layoutText(fixedMeasure, obj, 'AB', 400, 100, scale);
  assert.equal(res.fontMm, 4, 'drag_box.max_font_size_mm caps effective font size');
  assert.equal(res.maxCharSpacingPx, 15);
  assert.ok(res.targetBoxWidthPx < 240, 'variable_length fits short text width');

  const wide = layoutText(fixedMeasure, obj, 'ABCDEFGHIJKLMNOP', 400, 100, scale);
  assert.ok(wide.targetBoxWidthPx <= 240.5, 'variable_length respects max_text_width_mm');
  assert.ok(wide.fontMm < 4, 'shrinks font when text exceeds max_text_width_mm');

  // Vendor terminology switching
  assert.equal(textBoxModesForAdapter('epson_labelworks')[0].label, '自动调整大小文本框');
  assert.equal(textBoxModesForAdapter('brother_raster')[0].label, '自由尺寸');
  assert.equal(textBoxModesForAdapter('')[0].label, '自由尺寸');
  assert.equal(textEffectsForAdapter('epson_labelworks').find((e) => e.id === 'outline').label, '空心');
  assert.equal(textEffectsForAdapter('brother_raster').find((e) => e.id === 'outline').label, '轮廓线');
  assert.equal(textAlignLabelsForAdapter('epson_labelworks').justify, '等距对齐');
  assert.equal(textAlignLabelsForAdapter('brother_raster').justify, '分散对齐');
});

test('千位分隔符按行格式化纯数字并保留前导零与非数字文本', () => {
  assert.equal(formatThousandSeparator('1234567'), '1,234,567');
  assert.equal(formatThousandSeparator('-12345.67'), '-12,345.67');
  assert.equal(formatThousandSeparator('1000\n9876543210'), '1,000\n9,876,543,210');
  assert.equal(formatThousandSeparator('001234'), '001234');
  assert.equal(formatThousandSeparator('型号12345'), '型号12345');
  assert.equal(formatThousandSeparator('999'), '999');
});

test('全部文字效果与装饰在 1 位黑白阈值化下产生可辨认像素特征', () => {
  const W = 160, H = 80, scale = 10;
  const renderEffect = (overrides, prefill = null) => {
    const mock = createRasterMock(W, H);
    if (prefill) prefill(mock.ctx);
    drawText(mock.ctx, {
      font_family: 'Arial', font_size_mm: 3.6, line_height: 1.2,
      text_box_mode: 'clip', align: 'center', valign: 'middle',
      outline_width_mm: 0.3, ...overrides,
    }, 'AB', W, H, scale);
    const bin = mock.binarize(128);
    return { bin, countBlack: (x0, y0, x1, y1) => mock.countBlack(bin, x0, y0, x1, y1) };
  };

  const plain = renderEffect({ text_effect: 'none' });
  const plainBlack = plain.countBlack();
  assert.ok(plainBlack > 200, 'plain text must produce black glyph pixels');

  // 1. 阴影 vs 阴影浅：阴影浅为 1-bit 点阵，黑像素明显少于实心阴影且仍高于纯白
  const shadow = renderEffect({ text_effect: 'shadow', shadow: true, shadow_x_mm: 0.8, shadow_y_mm: 0.8 });
  const shadowLight = renderEffect({ text_effect: 'shadow_light', shadow: true, shadow_x_mm: 0.8, shadow_y_mm: 0.8 });
  assert.ok(shadow.countBlack() > plainBlack, 'solid shadow adds black pixels');
  assert.ok(shadowLight.countBlack() > plainBlack * 0.9, 'shadow_light renders main glyph + halftone shadow');
  assert.ok(shadowLight.countBlack() < shadow.countBlack(), 'shadow_light has strictly fewer black pixels than solid shadow in 1-bit B&W');

  // 2. 轮廓线 / 空心：字形中心区域为空白（255），外圈为黑色
  const outline = renderEffect({ text_effect: 'outline', outline_width_mm: 0.4 });
  assert.ok(outline.countBlack() > 100);
  assert.ok(outline.countBlack() < plainBlack * 1.4);
  // Center pixel of glyph interior must be white (hollow).
  const centerIdx = Math.floor(H / 2) * W + Math.floor(W / 2 - 12);
  assert.equal(outline.bin[centerIdx], 255, 'outline/hollow glyph interior must be white in 1-bit B&W');

  // 3. 包围线 / 描边：中心为黑、外围有黑环，黑像素显著多于空心轮廓
  const surround = renderEffect({ text_effect: 'surround', outline_width_mm: 0.3 });
  assert.equal(surround.bin[centerIdx], 0, 'surround glyph interior stays black');
  assert.ok(surround.countBlack() > outline.countBlack(), 'surround has both inner fill and outer contour');

  // 4. 横条纹：字形内存在水平交替的黑白扫描行
  const stripe = renderEffect({ text_effect: 'horizontal_stripe' });
  assert.ok(stripe.countBlack() > 50 && stripe.countBlack() < plainBlack, 'horizontal_stripe removes white bands across glyphs');
  let blackRows = 0, whiteRowsInsideGlyph = 0;
  for (let y = 24; y < 48; y++) {
    const rowBlack = stripe.countBlack(40, y, 120, y + 1);
    if (rowBlack > 10) blackRows++; else whiteRowsInsideGlyph++;
  }
  assert.ok(blackRows >= 3 && whiteRowsInsideGlyph >= 3, 'horizontal_stripe produces alternating black and white scanlines');

  // 5. 淡化文字：1-bit 棋盘点阵约 50% 密度，严格轻于实心文字
  const faded = renderEffect({ text_effect: 'faded' });
  assert.ok(faded.countBlack() > plainBlack * 0.25 && faded.countBlack() < plainBlack * 0.75, 'faded uses 1-bit halftone (~50% density)');

  // 6. 装饰框 vs 外框突出显示：外框在四边有黑像素；突出显示底部与右侧多出实心阴影条
  const frame = renderEffect({ text_effect: 'frame', outline_width_mm: 0.3 });
  const highlight = renderEffect({ text_effect: 'frame_highlight', outline_width_mm: 0.3 });
  assert.ok(frame.countBlack(0, 0, W, 5) > 80, 'frame draws top border');
  assert.ok(highlight.countBlack(0, H - 8, W, H) > frame.countBlack(0, H - 8, W, H), 'frame_highlight adds thick bottom highlight bar');

  // 7. 反转文字颜色（实底反显）vs 透明背景反向显示（在黑块上镂空出白字）
  const inverted = renderEffect({ invert_text: true, background_fill: 'solid', background_color: '#000000' });
  assert.ok(inverted.countBlack() > W * H * 0.75, 'inverted solid text fills black background');
  assert.equal(inverted.bin[centerIdx], 255, 'inverted glyph strokes render white');

  const invertedTransparent = renderEffect(
    { invert_text: true, background_fill: 'transparent' },
    (ctx) => { ctx.fillStyle = '#000000'; ctx.fillRect(0, 0, W, H); },
  );
  assert.equal(invertedTransparent.bin[centerIdx], 255, 'transparent reverse text knocks out underlying black shape');
  assert.equal(invertedTransparent.bin[2 * W + 2], 0, 'underlying black shape outside glyph stays black');

  // 8. 双下划线与双删除线：各比单线产生更多黑像素且存在两条分离黑带
  const singleUl = renderEffect({ underline: true });
  const dblUl = renderEffect({ double_underline: true });
  assert.ok(dblUl.countBlack() > singleUl.countBlack(), 'double underline draws two lines');
  const singleSt = renderEffect({ strike: true });
  const dblSt = renderEffect({ double_strike: true });
  assert.ok(dblSt.countBlack() > singleSt.countBlack(), 'double strike draws two lines');

  // 9. 旧版 shadow: true 无 text_effect 保持有效阴影语义
  assert.equal(effectiveTextEffect({ shadow: true }), 'shadow');
});

test('适合打印区域、按比例缩放、对象链接与分项锁定互不冲突', () => {
  const state = createState();
  state.document.width_mm = 60;
  state.document.height_mm = 24;
  state.document.margins_mm = { top: 2, right: 4, bottom: 2, left: 4 };

  const txt = addObject(state, 'text', { x_mm: 10, y_mm: 6, width_mm: 20, height_mm: 6, font_size_mm: 3, text: 'TEST' });
  const before = structuredClone(state.document);
  const fitFont = (o, content, bw, bh) => fitTextFontSizeForBox(fixedMeasure, o, content, bw, bh, 10);

  // Fit to print area (inside margins: x=4, y=2, w=52, h=20)
  assert.equal(fitSelectionToPrintArea(state, null, { proportional: false, fitFont }), true);
  assert.equal(txt.x_mm, 4);
  assert.equal(txt.y_mm, 2);
  assert.equal(txt.width_mm, 52);
  assert.equal(txt.height_mm, 20);
  assert.ok(txt.font_size_mm > 10, 'fit to paper enlarges font size to fill box');

  // Undo restores exact pre-fit geometry
  assert.equal(historyStep(state, 'undo'), true);
  assert.deepEqual(state.document, before);

  // Proportional scale preserves aspect ratio and centers inside margin box
  const rect = addObject(state, 'rect', { x_mm: 5, y_mm: 5, width_mm: 10, height_mm: 10 });
  state.selection = new Set([rect.id]);
  assert.equal(fitSelectionToPrintArea(state, null, { proportional: true }), true);
  assert.equal(rect.width_mm, 20);
  assert.equal(rect.height_mm, 20);
  assert.equal(rect.y_mm, 2);
  assert.equal(rect.x_mm, 20); // 4 + (52 - 20) / 2

  // Locked object is skipped by fit-to-print-area
  rect.locked = true;
  assert.equal(fitSelectionToPrintArea(state, null, { proportional: false }), false);

  // Linked objects sync text while respecting edit_locked
  const t1 = addObject(state, 'text', { text: 'A-100' });
  const b1 = addObject(state, 'barcode', { symbology: 'CODE_128', text: 'OLD' });
  state.selection = new Set([t1.id, b1.id]);
  const linkId = linkSelection(state);
  assert.equal(b1.link_id, linkId);
  assert.equal(b1.text, 'A-100');
  t1.text = 'A-200';
  syncLinkedText(state.document, t1);
  assert.equal(b1.text, 'A-200');
  b1.edit_locked = true;
  t1.text = 'A-300';
  syncLinkedText(state.document, t1);
  assert.equal(b1.text, 'A-200', 'edit_locked target is not overwritten by link sync');
  state.selection = new Set([t1.id]);
  unlinkSelection(state);
  assert.equal(t1.link_id, undefined);
  assert.equal(b1.link_id, undefined, 'dangling single-member link_id is cleaned up');
});

test('单行垂直居中与自动高度不受 line_height 偏置，且上下留白对称', () => {
  const scale = 10;
  const fixed10 = layoutText(
    fixedMeasure,
    { font_size_mm: 5, line_height: 1.0, text_box_mode: 'fixed_frame', valign: 'middle' },
    'HELLO',
    200,
    120,
    scale,
  );
  const fixed18 = layoutText(
    fixedMeasure,
    { font_size_mm: 5, line_height: 1.8, text_box_mode: 'fixed_frame', valign: 'middle' },
    'HELLO',
    200,
    120,
    scale,
  );
  assert.equal(fixed10.firstBaselineY, fixed18.firstBaselineY, 'single-line valign=middle must not drift with line_height');
  const visualCenter = fixed10.firstBaselineY - fixed10.visualAscPx / 2;
  assert.ok(Math.abs(visualCenter - 60) < 0.01, `expected cap visual center at 60px, got ${visualCenter}`);

  const freeTop = layoutText(
    fixedMeasure,
    { font_size_mm: 4, line_height: 1.6, text_box_mode: 'free_size', valign: 'top' },
    'HELLO',
    100,
    20,
    scale,
  );
  const freeMid = layoutText(
    fixedMeasure,
    { font_size_mm: 4, line_height: 1.0, text_box_mode: 'free_size', valign: 'middle' },
    'HELLO',
    100,
    20,
    scale,
  );
  assert.equal(freeTop.targetBoxHeightPx, freeMid.targetBoxHeightPx, 'single-line free_size height is independent of line_height');
  assert.equal(freeTop.firstBaselineY, freeMid.firstBaselineY, 'free_size valign=top and valign=middle share identical symmetric baseline');
  const topGap = freeTop.firstBaselineY - freeTop.visualAscPx;
  const botGap = freeTop.targetBoxHeightPx - (freeTop.firstBaselineY + freeTop.visualDescPx);
  assert.ok(Math.abs(topGap - botGap) < 0.01, `asymmetric free_size padding: top=${topGap}, bot=${botGap}`);
});
