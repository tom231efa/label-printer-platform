import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createObject, createState, documentWarnings, newDocument, validateDocument } from '../web/editor-model.js';
import { createCanvasEditor, renderDocument } from '../web/editor-canvas.js';
import { overlayPalette, parseHexRgb, rgbLuminance } from '../web/editor-overlay-palette.js';
import {
  DEFAULT_TAPE_PREVIEW,
  paintCanvasWithTapePreview,
  resolveTapePreview,
  tintMonochromeBuffer,
} from '../web/editor-tape-preview.js';
import {
  MAX_RECENT_FONTS,
  PRESET_FONTS_BY_PLATFORM,
  RECENT_FONTS_STORAGE_KEY,
  buildCanvasFont,
  buildFontFamilyStack,
  buildFontSelectGroups,
  createFontAvailabilityProbe,
  defaultFontFamily,
  detectPlatform,
  filterFontFamilies,
  findMissingDocumentFonts,
  fontCategory,
  fontDisplayName,
  getAvailablePresetFonts,
  getRecentFonts,
  isLocalFontAccessSupported,
  missingFontsWarning,
  normalizeFontName,
  querySystemFonts,
  querySystemFontsDetailed,
  recordRecentFont,
  registerLocalFontFamilies,
  unregisterLocalFontFamilies,
} from '../web/editor-fonts.js';

function makePrinter({
  id = 'p-1',
  enabled = true,
  status = 'ready',
  adapter = 'brother_ptouch',
  tape = null,
  text = null,
  kind = 'tape',
} = {}) {
  const supply = tape || text ? { kind, width_mm: 24, tape, text } : null;
  return { id, enabled, status, adapter, supply };
}

test('resolveTapePreview: falls back to white/black when disabled, unselected, offline, special or unreported', () => {
  const yellow = makePrinter({
    tape: { name: '黄底', rgb: '#f5cc00', finish: 'plain' },
    text: { name: '黑字', rgb: '#111111', finish: 'plain' },
  });
  assert.equal(resolveTapePreview().active, false);
  assert.equal(resolveTapePreview({ printer: yellow, enabled: false }).active, false);
  assert.equal(resolveTapePreview({ printer: { ...yellow, enabled: false } }).active, false);
  assert.equal(resolveTapePreview({ printer: { ...yellow, status: 'offline' } }).active, false);
  assert.equal(resolveTapePreview({ printer: makePrinter() }).active, false);

  const otherTape = makePrinter({
    tape: { name: '其他', rgb: '#d4d0c8', finish: 'other' },
    text: { name: '特殊', rgb: '#6b655c', finish: 'special' },
  });
  assert.deepEqual(resolveTapePreview({ printer: otherTape }), DEFAULT_TAPE_PREVIEW);

  // Standard Brother white/black and QL/TD-RJ white/#111111 require no screen tinting pass.
  const stdWhite = makePrinter({
    tape: { name: '白', rgb: '#ffffff', finish: 'plain' },
    text: { name: '黑', rgb: '#111111', finish: 'plain' },
  });
  const stdRes = resolveTapePreview({ printer: stdWhite });
  assert.equal(stdRes.active, false);
  assert.equal(stdRes.tapeRgb, '#ffffff');
  assert.equal(stdRes.inkRgb, '#000000');
  assert.equal(stdRes.label, '白底 / 黑字');
});

test('resolveTapePreview: resolves Brother & Epson coloured, dark, red-ink, clear and matte-clear tapes', () => {
  const yellowBlack = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '黄', rgb: '#f5cc00', finish: 'plain' },
      text: { name: '黑', rgb: '#111111', finish: 'plain' },
    }),
  });
  assert.equal(yellowBlack.active, true);
  assert.equal(yellowBlack.isClear, false);
  assert.equal(yellowBlack.darkSurface, false);
  assert.equal(yellowBlack.tapeRgb, '#f5cc00');
  assert.equal(yellowBlack.inkRgb, '#111111');
  assert.equal(yellowBlack.label, '黄底 / 黑字');

  const blackWhite = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '黑底', rgb: '#1d1d1f', finish: 'plain' },
      text: { name: '白字', rgb: '#ffffff', finish: 'plain' },
    }),
  });
  assert.equal(blackWhite.active, true);
  assert.equal(blackWhite.darkSurface, true);
  assert.equal(blackWhite.tapeRgb, '#1d1d1f');
  assert.equal(blackWhite.inkRgb, '#ffffff');

  const whiteRed = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '白底', rgb: '#ffffff', finish: 'plain' },
      text: { name: '红字', rgb: '#d92d20', finish: 'plain' },
    }),
  });
  assert.equal(whiteRed.active, true);
  assert.equal(whiteRed.darkSurface, false);
  assert.equal(whiteRed.tapeRgb, '#ffffff');
  assert.equal(whiteRed.inkRgb, '#d92d20');

  const clearBlack = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '透明底', rgb: '#e9eff5', finish: 'clear' },
      text: { name: '黑字', rgb: '#111111', finish: 'plain' },
    }),
  });
  assert.equal(clearBlack.active, true);
  assert.equal(clearBlack.isClear, true);
  assert.equal(clearBlack.darkSurface, false);

  const clearWhite = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '透明底', rgb: '#e9eff5', finish: 'clear' },
      text: { name: '白字', rgb: '#ffffff', finish: 'plain' },
    }),
  });
  assert.equal(clearWhite.active, true);
  assert.equal(clearWhite.isClear, true);
  // White ink on clear uses darker pale checker tiles than black ink on clear so white text stays legible.
  assert.ok(rgbLuminance(clearWhite.checkerLight) < rgbLuminance(clearBlack.checkerLight));

  const matteClear = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '磨砂透明底', rgb: '#e7ecef', finish: 'matte_clear' },
      text: { name: '黑字', rgb: '#111111', finish: 'plain' },
    }),
  });
  assert.equal(matteClear.active, true);
  assert.equal(matteClear.isClear, true);
  assert.equal(matteClear.finish, 'matte_clear');

  // Dark tape without explicit text colour derives white ink automatically.
  const darkTapeOnly = resolveTapePreview({
    printer: makePrinter({
      adapter: 'epson_labelworks',
      tape: { name: '蓝底', rgb: '#1f5cc8', finish: 'plain' },
    }),
  });
  assert.equal(darkTapeOnly.active, true);
  assert.equal(darkTapeOnly.inkRgb, '#ffffff');

  // White text without known tape colour falls back to default to avoid invisible white-on-white.
  const whiteTextOnly = resolveTapePreview({
    printer: makePrinter({ text: { name: '白字', rgb: '#ffffff', finish: 'plain' } }),
  });
  assert.equal(whiteTextOnly.active, false);
});

test('resolveTapePreview: falls back to capabilities.loaded_media.appearance only for matching printer', () => {
  const printer = makePrinter({ id: 'p-epson', adapter: 'epson_labelworks' });
  const capabilities = {
    printer_id: 'p-epson',
    loaded_media: {
      appearance: {
        kind: 'tape',
        tape: { name: '黄底', rgb: '#f5cc00', finish: 'plain' },
        text: { name: '黑字', rgb: '#111111', finish: 'plain' },
      },
    },
  };
  const matched = resolveTapePreview({ printer, capabilities });
  assert.equal(matched.active, true);
  assert.equal(matched.tapeRgb, '#f5cc00');

  const mismatched = resolveTapePreview({
    printer: makePrinter({ id: 'p-other' }),
    capabilities,
  });
  assert.equal(mismatched.active, false);
});

test('overlayPalette: adapts guides and selection colour for dark tape backgrounds', () => {
  const light = overlayPalette({ darkSurface: false });
  const dark = overlayPalette({ darkSurface: true });
  assert.notEqual(light.selection, dark.selection);
  assert.notEqual(light.grid, dark.grid);
  assert.ok(rgbLuminance(parseHexRgb(dark.selection)) > rgbLuminance(parseHexRgb(light.selection)));
});

test('tintMonochromeBuffer: maps solid, inverted, red-ink, halftone gray and clear checkerboard pixels accurately without mutating input', () => {
  // 4x2 monochrome test pattern: white bg, black ink, 50% gray, and dark-on-white / white-on-black pairs.
  const rgba = new Uint8ClampedArray([
    255, 255, 255, 255,   0,   0,   0, 255, 128, 128, 128, 255, 255, 255, 255, 255,
      0,   0,   0, 255, 255, 255, 255, 255,  64,  64,  64, 255,   0,   0,   0, 255,
  ]);
  const copy = new Uint8ClampedArray(rgba);

  // Inactive preview leaves pixels untouched.
  const passthrough = tintMonochromeBuffer(rgba, 4, 2, DEFAULT_TAPE_PREVIEW);
  assert.deepEqual(passthrough, copy);
  assert.deepEqual(rgba, copy);

  // Yellow tape / black ink.
  const yellowPreview = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '黄底', rgb: '#f5cc00', finish: 'plain' },
      text: { name: '黑字', rgb: '#111111', finish: 'plain' },
    }),
  });
  const yellowOut = tintMonochromeBuffer(rgba, 4, 2, yellowPreview);
  assert.deepEqual([...yellowOut.slice(0, 4)], [245, 204, 0, 255]); // white -> yellow ground
  assert.deepEqual([...yellowOut.slice(4, 8)], [17, 17, 17, 255]); // black -> black ink
  assert.ok(yellowOut[8] > 120 && yellowOut[8] < 140); // 50% gray blends linearly
  assert.deepEqual(rgba, copy); // input never mutated

  // Black tape / white ink (handles both regular text and inverted white-on-black boxes).
  const blackPreview = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '黑底', rgb: '#1d1d1f', finish: 'plain' },
      text: { name: '白字', rgb: '#ffffff', finish: 'plain' },
    }),
  });
  const blackOut = tintMonochromeBuffer(rgba, 4, 2, blackPreview);
  assert.deepEqual([...blackOut.slice(0, 4)], [29, 29, 31, 255]); // white bg -> black tape
  assert.deepEqual([...blackOut.slice(4, 8)], [255, 255, 255, 255]); // black ink -> white ink

  // White tape / red ink.
  const redPreview = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '白底', rgb: '#ffffff', finish: 'plain' },
      text: { name: '红字', rgb: '#d92d20', finish: 'plain' },
    }),
  });
  const redOut = tintMonochromeBuffer(rgba, 4, 2, redPreview);
  assert.deepEqual([...redOut.slice(0, 4)], [255, 255, 255, 255]);
  assert.deepEqual([...redOut.slice(4, 8)], [217, 45, 32, 255]);

  // Clear tape / black ink renders pale checkerboard on white pixels and solid ink on black pixels.
  const clearPreview = resolveTapePreview({
    printer: makePrinter({
      tape: { name: '透明底', rgb: '#e9eff5', finish: 'clear' },
      text: { name: '黑字', rgb: '#111111', finish: 'plain' },
    }),
  });
  const whiteTile = new Uint8ClampedArray(4 * 4 * 4).fill(255);
  // Put a black ink pixel at (1, 1).
  const inkOffset = (1 * 4 + 1) * 4;
  whiteTile[inkOffset] = 0;
  whiteTile[inkOffset + 1] = 0;
  whiteTile[inkOffset + 2] = 0;
  const clearOut = tintMonochromeBuffer(whiteTile, 4, 4, clearPreview, { cellPx: 2 });
  assert.deepEqual([...clearOut.slice(0, 3)], clearPreview.checkerLight); // (0,0) even cell
  assert.deepEqual([...clearOut.slice(2 * 4, 2 * 4 + 3)], clearPreview.checkerDark); // (2,0) odd cell
  assert.deepEqual([...clearOut.slice(inkOffset, inkOffset + 4)], [17, 17, 17, 255]); // ink covers checkerboard

  assert.throws(() => tintMonochromeBuffer(new Uint8ClampedArray(3), 2, 2, yellowPreview), /画布数据无效/);
});

/** Minimal pixel-backed Canvas2D stub to prove screen tinting never alters renderDocument() output. */
function createPixelCanvasHarness() {
  const prevDocument = globalThis.document;
  const prevWindow = globalThis.window;

  function makeCanvas() {
    let width = 10;
    let height = 10;
    let pixels = new Uint8ClampedArray(width * height * 4).fill(255);
    const alloc = () => { pixels = new Uint8ClampedArray(Math.max(1, width) * Math.max(1, height) * 4).fill(255); };
    const parseColor = (style) => {
      const s = String(style || '#000').trim().toLowerCase();
      if (s === '#fff' || s === '#ffffff' || s === 'white') return [255, 255, 255];
      if (s === '#000' || s === '#000000' || s === 'black') return [0, 0, 0];
      return parseHexRgb(s) || [0, 0, 0];
    };
    const canvas = {
      style: {},
      get width() { return width; },
      set width(v) { width = Math.max(1, Math.trunc(v)); alloc(); },
      get height() { return height; },
      set height(v) { height = Math.max(1, Math.trunc(v)); alloc(); },
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 200, height: 80 }),
      addEventListener() {},
      removeEventListener() {},
      toDataURL() {
        return `data:image/png;base64,${Buffer.from(pixels).toString('base64')}`;
      },
      _pixels: () => pixels,
    };
    const ctx = {
      fillStyle: '#000',
      strokeStyle: '#000',
      lineWidth: 1,
      lineJoin: 'miter',
      textAlign: 'left',
      textBaseline: 'alphabetic',
      imageSmoothingEnabled: true,
      font: '16px sans-serif',
      save() {},
      restore() {},
      setTransform() {},
      scale() {},
      translate() {},
      rotate() {},
      clearRect() { pixels.fill(0); },
      fillRect(x, y, w, h) {
        const [r, g, b] = parseColor(this.fillStyle);
        const x0 = Math.max(0, Math.min(width, Math.floor(x)));
        const y0 = Math.max(0, Math.min(height, Math.floor(y)));
        const x1 = Math.max(0, Math.min(width, Math.ceil(x + w)));
        const y1 = Math.max(0, Math.min(height, Math.ceil(y + h)));
        for (let py = y0; py < y1; py++) {
          for (let px = x0; px < x1; px++) {
            const o = (py * width + px) * 4;
            pixels[o] = r; pixels[o + 1] = g; pixels[o + 2] = b; pixels[o + 3] = 255;
          }
        }
      },
      strokeRect(x, y, w, h) { this.fillRect(x, y, Math.max(1, Math.min(2, w)), Math.max(1, Math.min(2, h))); },
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      rect() {},
      roundRect() {},
      ellipse() {},
      arc() {},
      clip() {},
      setLineDash() {},
      fill() { this.fillRect(2, 2, Math.min(6, width - 2), Math.min(6, height - 2)); },
      stroke() { this.fillRect(1, 1, 2, 2); },
      measureText: (t) => ({ width: String(t).length * 8 }),
      fillText() { this.fillRect(4, 4, Math.min(8, width - 4), Math.min(6, height - 4)); },
      strokeText() { this.fillRect(4, 4, 4, 4); },
      createPattern: () => '#000',
      getImageData(sx, sy, sw, sh) {
        const out = new Uint8ClampedArray(sw * sh * 4);
        for (let y = 0; y < sh; y++) {
          for (let x = 0; x < sw; x++) {
            const srcO = ((sy + y) * width + (sx + x)) * 4;
            const dstO = (y * sw + x) * 4;
            out[dstO] = pixels[srcO];
            out[dstO + 1] = pixels[srcO + 1];
            out[dstO + 2] = pixels[srcO + 2];
            out[dstO + 3] = pixels[srcO + 3];
          }
        }
        return { width: sw, height: sh, data: out };
      },
      putImageData(imgData) {
        pixels.set(imgData.data.subarray(0, pixels.length));
      },
      drawImage(src) {
        if (src && typeof src._pixels === 'function') {
          pixels.set(src._pixels().subarray(0, pixels.length));
        }
      },
    };
    canvas.getContext = () => ctx;
    return canvas;
  }

  globalThis.document = {
    createElement(tag) {
      if (tag === 'canvas') return makeCanvas();
      return { style: {}, addEventListener() {} };
    },
  };
  globalThis.window = {
    devicePixelRatio: 1,
    addEventListener() {},
    removeEventListener() {},
    matchMedia: null,
  };

  return {
    makeCanvas,
    restore() {
      globalThis.document = prevDocument;
      globalThis.window = prevWindow;
    },
  };
}

test('screen tape preview tints editor canvas while leaving print/export renderDocument pixels bit-for-bit identical', async () => {
  const harness = createPixelCanvasHarness();
  try {
    const doc = newDocument({ width_mm: 20, height_mm: 10, dpi: 72 });
    const txt = createObject('text', doc);
    txt.text = 'TAG-01';
    const inv = createObject('text', doc);
    inv.text = 'INV';
    inv.invert_text = true;
    const rect = createObject('rect', doc);
    rect.fill = true;
    doc.objects.push(txt, inv, rect);

    const state = createState(doc);
    let currentPrinter = null;
    const screenCanvas = harness.makeCanvas();
    const overlayCanvas = harness.makeCanvas();
    const editor = createCanvasEditor({
      state,
      canvas: screenCanvas,
      overlay: overlayCanvas,
      getApi: () => null,
      getRow: () => ({ row: {}, index: 0 }),
      getMarginContext: () => ({ printer: currentPrinter, capabilities: null, profile: null }),
      onChange() {},
    });

    // Baseline print/export output without any printer selected.
    const exportBefore = await renderDocument(doc, { encodePng: true });
    await editor.redraw();
    assert.deepEqual([...screenCanvas._pixels().slice(0, 4)], [255, 255, 255, 255]);

    // Switch to yellow tape / black ink -> screen canvas becomes yellow, export pixels stay identical.
    currentPrinter = makePrinter({
      id: 'p-yellow',
      tape: { name: '黄', rgb: '#f5cc00', finish: 'plain' },
      text: { name: '黑', rgb: '#111111', finish: 'plain' },
    });
    await editor.redraw();
    assert.deepEqual([...screenCanvas._pixels().slice(0, 4)], [245, 204, 0, 255]);
    const exportDuringYellow = await renderDocument(doc, { encodePng: true });
    assert.equal(exportDuringYellow.png_base64, exportBefore.png_base64);

    // Switch to black tape / white ink -> screen background becomes black, ink becomes white.
    currentPrinter = makePrinter({
      id: 'p-black',
      tape: { name: '黑', rgb: '#1d1d1f', finish: 'plain' },
      text: { name: '白', rgb: '#ffffff', finish: 'plain' },
    });
    await editor.redraw();
    assert.deepEqual([...screenCanvas._pixels().slice(0, 4)], [29, 29, 31, 255]);
    const exportDuringBlack = await renderDocument(doc, { encodePng: true });
    assert.equal(exportDuringBlack.png_base64, exportBefore.png_base64);

    // Toggle tape preview off -> screen canvas reverts to white/black immediately.
    state.tapePreview = false;
    await editor.redraw();
    assert.deepEqual([...screenCanvas._pixels().slice(0, 4)], [255, 255, 255, 255]);

    // Re-enable preview then printer goes offline -> screen canvas reverts to white/black.
    state.tapePreview = true;
    currentPrinter = { ...currentPrinter, status: 'offline' };
    await editor.redraw();
    assert.deepEqual([...screenCanvas._pixels().slice(0, 4)], [255, 255, 255, 255]);
    editor.dispose();
  } finally {
    harness.restore();
  }
});

test('print and export pipelines never import or invoke screen tape preview', () => {
  const nativePrintSrc = fs.readFileSync(new URL('../web/editor-native-print.js', import.meta.url), 'utf8');
  const quickPrintSrc = fs.readFileSync(new URL('../web/quick-print.js', import.meta.url), 'utf8');
  const canvasSrc = fs.readFileSync(new URL('../web/editor-canvas.js', import.meta.url), 'utf8');
  assert.doesNotMatch(nativePrintSrc, /editor-tape-preview/);
  assert.doesNotMatch(quickPrintSrc, /editor-tape-preview/);
  // renderDocument itself must never touch tape preview helpers.
  const renderFnStart = canvasSrc.indexOf('export async function renderDocument');
  const renderFnEnd = canvasSrc.indexOf('export function createCanvasEditor');
  assert.ok(renderFnStart > 0 && renderFnEnd > renderFnStart);
  const renderFnBody = canvasSrc.slice(renderFnStart, renderFnEnd);
  assert.doesNotMatch(renderFnBody, /tintMonochromeBuffer|paintCanvasWithTapePreview|resolveTapePreview/);
});

test('paintCanvasWithTapePreview falls back gracefully when getImageData is unavailable', () => {
  let drew = false;
  const target = {
    width: 0,
    height: 0,
    getContext: () => ({ drawImage() { drew = true; } }),
  };
  const source = { width: 12, height: 6, getContext: () => ({}) };
  paintCanvasWithTapePreview(target, source, { active: true, tapeRgb: '#f5cc00', inkRgb: '#111111' });
  assert.equal(drew, true);
  assert.equal(target.width, 12);
  assert.equal(target.height, 6);
});

test('detectPlatform identifies Windows, macOS, Linux and fallback environments', () => {
  assert.equal(detectPlatform({ userAgentData: { platform: 'Windows' } }), 'windows');
  assert.equal(detectPlatform({ platform: 'MacIntel' }), 'macos');
  assert.equal(detectPlatform({ userAgent: 'Mozilla/5.0 (iPad; CPU OS 17_0)' }), 'macos');
  assert.equal(detectPlatform({ platform: 'Linux x86_64' }), 'linux');
  assert.equal(detectPlatform({ userAgent: 'UnknownOS/1.0' }), 'other');
  assert.equal(detectPlatform(null), 'other');
});

test('PRESET_FONTS_BY_PLATFORM covers sans, serif and mono CJK + Latin fonts on every OS', () => {
  for (const platform of ['windows', 'macos', 'linux', 'other']) {
    const list = PRESET_FONTS_BY_PLATFORM[platform];
    assert.ok(list.length >= 12, `${platform} should have a rich preset list`);
    for (const cat of ['sans', 'serif', 'mono']) {
      assert.ok(list.some((f) => f.category === cat), `${platform} missing category ${cat}`);
    }
    assert.ok(list.some((f) => f.script === 'cjk'), `${platform} missing CJK preset`);
    assert.ok(list.some((f) => f.script === 'latin'), `${platform} missing Latin preset`);
  }
});

test('createFontAvailabilityProbe detects installed fonts and rejects Linux fontconfig aliases', () => {
  // Simulate Debian 13 fontconfig behaviour:
  // - Generic baselines: sans-serif -> DejaVu Sans, serif -> DejaVu Serif, monospace -> DejaVu Sans Mono
  // - Installed: Noto Sans CJK SC (distinct metrics), Liberation Sans (distinct), DejaVu Sans/Serif/Mono
  // - Missing Windows fonts aliased by fontconfig: SimSun -> DejaVu Serif, Consolas -> DejaVu Sans Mono, Microsoft YaHei -> DejaVu Sans
  const metrics = {
    'dejavu sans': [500, 620, 210],
    'dejavu serif': [530, 640, 225],
    'dejavu sans mono': [600, 660, 380],
    'noto sans cjk sc': [515, 720, 235],
    'liberation sans': [472, 620, 198],
  };
  const aliases = {
    'sans-serif': 'dejavu sans',
    'serif': 'dejavu serif',
    'monospace': 'dejavu sans mono',
    'simsun': 'dejavu serif',
    'consolas': 'dejavu sans mono',
    'microsoft yahei': 'dejavu sans',
  };
  const samples = ['mmmmmmmmmmlli10OQ@#', '永国酬标签印刷测试', 'iIl1|.,:;[]{}'];
  const measureTextWidth = (fontSpec, text) => {
    const idx = samples.indexOf(text);
    const list = fontSpec.replace(/^72px\s+/, '').split(',').map((s) => s.trim().replace(/^"|"$/g, '').toLowerCase());
    for (const name of list) {
      const resolved = aliases[name] || name;
      if (metrics[resolved]) return metrics[resolved][idx];
    }
    return metrics['dejavu sans'][idx];
  };

  const probe = createFontAvailabilityProbe({ platform: 'linux', measureTextWidth });
  assert.equal(probe.isAvailable('Noto Sans CJK SC'), true);
  assert.equal(probe.isAvailable('Liberation Sans'), true);
  assert.equal(probe.isAvailable('DejaVu Sans'), true);
  assert.equal(probe.isAvailable('DejaVu Serif'), true);
  assert.equal(probe.isAvailable('DejaVu Sans Mono'), true);
  // Cross-OS fontconfig aliases and completely unknown faces must report false.
  assert.equal(probe.isAvailable('SimSun'), false);
  assert.equal(probe.isAvailable('Consolas'), false);
  assert.equal(probe.isAvailable('Microsoft YaHei'), false);
  assert.equal(probe.isAvailable('TotallyMissingFont'), false);

  // Local Font Access discovery overrides probe cache immediately.
  probe.addLocalFamilies(['Custom Brand Font']);
  assert.equal(probe.isAvailable('Custom Brand Font'), true);

  // Constant-width synthetic canvas (e.g. non-browser test mock) gracefully assumes available.
  const constantProbe = createFontAvailabilityProbe({ platform: 'linux', measureTextWidth: () => 100 });
  assert.equal(constantProbe.isAvailable('AnyFont'), true);
});

test('getAvailablePresetFonts and defaultFontFamily filter by platform and fall back safely', () => {
  const onlyNoto = new Set(['Noto Sans CJK SC', 'Noto Serif CJK SC', 'DejaVu Sans Mono']);
  const available = getAvailablePresetFonts({ platform: 'linux', isAvailable: (f) => onlyNoto.has(f) });
  assert.deepEqual(available.map((f) => f.family), ['Noto Sans CJK SC', 'Noto Serif CJK SC', 'DejaVu Sans Mono']);
  assert.equal(defaultFontFamily({ platform: 'linux', isAvailable: (f) => onlyNoto.has(f) }), 'Noto Sans CJK SC');

  const noneAvailable = getAvailablePresetFonts({ platform: 'windows', isAvailable: () => false });
  assert.deepEqual(noneAvailable.map((f) => f.family), ['sans-serif', 'serif', 'monospace']);
  assert.equal(defaultFontFamily({ platform: 'windows', isAvailable: () => false }), 'sans-serif');
});

test('fontCategory, buildFontFamilyStack and buildCanvasFont produce safe category-matched fallbacks', () => {
  assert.equal(fontCategory('Microsoft YaHei'), 'sans');
  assert.equal(fontCategory('SimSun'), 'serif');
  assert.equal(fontCategory('Consolas'), 'mono');
  assert.equal(fontCategory('My Custom Serif Face'), 'serif');
  assert.equal(fontCategory('JetBrains Mono'), 'mono');
  assert.equal(fontCategory('Brand Grotesque'), 'sans');

  const linuxSerif = buildFontFamilyStack('SimSun', { platform: 'linux' });
  assert.ok(linuxSerif.startsWith('"SimSun", "Noto Serif CJK SC"'));
  assert.ok(linuxSerif.endsWith(', serif'));

  const macMono = buildFontFamilyStack('Consolas', { platform: 'macos' });
  assert.ok(macMono.startsWith('"Consolas", "SF Mono"'));
  assert.ok(macMono.endsWith(', monospace'));

  const canvasFont = buildCanvasFont({ font_family: 'Bad"\nFont', bold: true, italic: true }, 24, { platform: 'windows' });
  assert.ok(canvasFont.startsWith('italic 700 24px "BadFont", "Microsoft YaHei"'));
  assert.equal(normalizeFontName('  "Test\\Font"\n '), 'TestFont');
});

test('recent fonts persist in MRU order, deduplicate case-insensitively, cap length, and tolerate storage errors', () => {
  const store = new Map();
  const storage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => { store.set(k, v); },
  };
  assert.deepEqual(getRecentFonts(storage), []);
  for (let i = 1; i <= MAX_RECENT_FONTS + 3; i++) {
    recordRecentFont(`Font ${i}`, storage);
  }
  const list = getRecentFonts(storage);
  assert.equal(list.length, MAX_RECENT_FONTS);
  assert.equal(list[0], `Font ${MAX_RECENT_FONTS + 3}`);

  // Recording an existing font moves it to the front without duplicating.
  recordRecentFont('font 6', storage);
  const reordered = getRecentFonts(storage);
  assert.equal(reordered[0], 'font 6');
  assert.equal(reordered.filter((f) => f.toLowerCase() === 'font 6').length, 1);

  // Corrupted JSON or throwing storage never crashes.
  store.set(RECENT_FONTS_STORAGE_KEY, '{bad json');
  assert.deepEqual(getRecentFonts(storage), []);
  const brokenStorage = {
    getItem() { throw new Error('denied'); },
    setItem() { throw new Error('quota'); },
  };
  assert.deepEqual(getRecentFonts(brokenStorage), []);
  assert.deepEqual(recordRecentFont('Arial', brokenStorage), ['Arial']);
});

test('findMissingDocumentFonts and missingFontsWarning stay concise and never block document validation', () => {
  const doc = newDocument();
  const t1 = createObject('text', doc); t1.font_family = 'Microsoft YaHei';
  const t2 = createObject('text', doc); t2.font_family = 'Microsoft YaHei'; // duplicate
  const dt = createObject('datetime', doc); dt.font_family = 'SimSun';
  const hidden = createObject('text', doc); hidden.font_family = 'HiddenMissingFont'; hidden.hidden = true;
  const ok = createObject('text', doc); ok.font_family = 'Noto Sans CJK SC';
  doc.objects.push(t1, t2, dt, hidden, ok);

  const missing = findMissingDocumentFonts(doc, { isAvailable: (f) => f === 'Noto Sans CJK SC' });
  assert.deepEqual(missing, ['Microsoft YaHei', 'SimSun']);

  const warn = missingFontsWarning(missing);
  assert.equal(warn, '缺 2 款字体，已回退');
  assert.ok(warn.length <= 15);
  assert.equal(missingFontsWarning([]), '');

  // Missing fonts must never fail document validation or print warnings.
  assert.doesNotThrow(() => validateDocument(doc));
  assert.deepEqual(documentWarnings(doc), []);
});

test('Local Font Access detection, querying, deduplication, permission error and search filtering', async () => {
  assert.equal(isLocalFontAccessSupported({}), false);
  assert.equal(isLocalFontAccessSupported({ queryLocalFonts: async () => [], isSecureContext: false }), false);
  assert.equal(isLocalFontAccessSupported({ queryLocalFonts: async () => [], isSecureContext: true }), true);

  const mockWin = {
    isSecureContext: true,
    async queryLocalFonts() {
      return [
        { family: 'Noto Sans CJK SC', fullName: 'Noto Sans CJK SC Bold' },
        { family: 'Noto Sans CJK SC', fullName: 'Noto Sans CJK SC Regular' },
        { family: 'DejaVu Sans' },
        { family: 'Cantarell' },
      ];
    },
  };
  const families = await querySystemFonts(mockWin);
  assert.equal(families.length, 3);
  assert.ok(families.includes('Noto Sans CJK SC'));
  assert.ok(families.includes('DejaVu Sans'));

  // Search matches both English family names and Chinese display labels.
  assert.deepEqual(filterFontFamilies(families, '思源'), ['Noto Sans CJK SC']);
  assert.deepEqual(filterFontFamilies(families, 'dejavu sans'), ['DejaVu Sans']);
  assert.equal(fontDisplayName('Noto Sans CJK SC'), '思源黑体');

  const deniedWin = {
    isSecureContext: true,
    async queryLocalFonts() { throw new DOMException('Denied', 'NotAllowedError'); },
  };
  await assert.rejects(() => querySystemFonts(deniedWin), /未获得本机字体权限/);
});

test('buildFontSelectGroups orders missing current font, recent fonts and grouped OS presets cleanly', () => {
  const installed = new Set(['Noto Sans CJK SC', 'Noto Serif CJK SC', 'DejaVu Sans', 'DejaVu Sans Mono', 'Custom Local Font']);
  const groups = buildFontSelectGroups({
    selectedFamily: 'Microsoft YaHei',
    platform: 'linux',
    isAvailable: (f) => installed.has(f),
    recentFamilies: ['DejaVu Sans Mono', 'MissingRecentFont', 'Noto Sans CJK SC'],
  });
  assert.equal(groups[0].id, 'missing');
  assert.equal(groups[0].items[0].family, 'Microsoft YaHei');
  assert.match(groups[0].items[0].label, /已回退/);

  assert.equal(groups[1].id, 'recent');
  assert.deepEqual(groups[1].items.map((i) => i.family), ['DejaVu Sans Mono', 'Noto Sans CJK SC']);

  // Recent items must not duplicate in preset category groups.
  const sansGroup = groups.find((g) => g.id === 'sans');
  assert.deepEqual(sansGroup.items.map((i) => i.family), ['DejaVu Sans']);
  assert.equal(groups.find((g) => g.id === 'mono'), undefined); // DejaVu Sans Mono already in recent

  // Available non-preset local font currently applied on an object stays selectable at top.
  const localGroups = buildFontSelectGroups({
    selectedFamily: 'Custom Local Font',
    platform: 'linux',
    isAvailable: (f) => installed.has(f),
    recentFamilies: [],
    localFamilies: ['Custom Local Font'],
  });
  assert.equal(localGroups[0].id, 'current');
  assert.equal(localGroups[0].items[0].family, 'Custom Local Font');
});

test('probe removeLocalFamilies and querySystemFontsDetailed handle unregister and permission states', async () => {
  const probe = createFontAvailabilityProbe({
    platform: 'linux',
    measureTextWidth: (spec) => {
      if (spec.includes('"Installed"')) return 222;
      if (spec.endsWith('monospace')) return 130;
      if (spec.endsWith('serif')) return 115;
      return 100;
    },
  });
  probe.addLocalFamilies(['Temp Uploaded Font']);
  assert.equal(probe.isAvailable('Temp Uploaded Font'), true);
  probe.removeLocalFamilies(['Temp Uploaded Font']);
  assert.equal(probe.isAvailable('Temp Uploaded Font'), false);

  // Shared unregisterLocalFontFamilies does not throw
  registerLocalFontFamilies(['Shared Temp Font']);
  unregisterLocalFontFamilies(['Shared Temp Font']);

  // Unsupported browser -> no throw
  const unsupported = await querySystemFontsDetailed({});
  assert.equal(unsupported.status, 'unsupported');
  assert.deepEqual(unsupported.entries, []);

  // Denied via exception -> no throw
  const deniedThrow = await querySystemFontsDetailed({
    isSecureContext: true,
    async queryLocalFonts() { throw new DOMException('Denied', 'NotAllowedError'); },
  });
  assert.equal(deniedThrow.status, 'denied');
  assert.deepEqual(deniedThrow.entries, []);

  // Denied / prompt dismissed returning empty array -> denied status
  const deniedEmpty = await querySystemFontsDetailed({
    isSecureContext: true,
    async queryLocalFonts() { return []; },
  });
  assert.equal(deniedEmpty.status, 'denied');

  // Granted preserves faces with .blob()
  const mockBlob = new Blob([new Uint8Array([0, 1, 0, 0])]);
  const granted = await querySystemFontsDetailed({
    isSecureContext: true,
    async queryLocalFonts() {
      return [
        { family: 'Custom Local', style: 'Regular', blob: async () => mockBlob },
        { family: 'Custom Local', style: 'Bold', blob: async () => mockBlob },
      ];
    },
  });
  assert.equal(granted.status, 'granted');
  assert.equal(granted.entries.length, 1);
  assert.equal(granted.entries[0].family, 'Custom Local');
  assert.equal(granted.entries[0].faces.length, 2);
  assert.equal(await granted.entries[0].faces[0].blob(), mockBlob);
});
