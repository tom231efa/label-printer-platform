// Shared Chromium bundle & Canvas2D pixel comparison helpers for `r3c-same-page-same-pixel.test.mjs`.
import { createRequire } from 'node:module';
import path from 'node:path';
import { createPixelParitySession, REPO_ROOT } from './harness.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:r3c-same-page-pixel-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

async function bundleSuiteHarness() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const entrySource = [
    `import { createDefaultUnifiedDocument } from ${JSON.stringify(path.join(pkgRoot, 'src/model/index.ts'))};`,
    `import { createUnifiedEditorStore, createUnifiedObject, resolveEffectiveDocumentLayout } from ${JSON.stringify(path.join(pkgRoot, 'src/store/index.ts'))};`,
    `import { EMPTY_ASSET_REGISTRY } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/asset-registry.ts'))};`,
    `import { exportUnifiedPages, exportUnifiedPng } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/export/index.ts'))};`,
    `import { DEFAULT_UNIFIED_DRAFT_SETTINGS, prepareUnifiedPreview } from ${JSON.stringify(path.join(pkgRoot, 'src/features/print-dialog/index.ts'))};`,
    `import { DATETIME_FORMATS } from ${JSON.stringify(path.join(pkgRoot, 'src/shared-mono/editor-datetime.ts'))};`,
    'globalThis.__R3C_PIXEL__ = {',
    '  createDefaultUnifiedDocument,',
    '  createUnifiedEditorStore,',
    '  createUnifiedObject,',
    '  resolveEffectiveDocumentLayout,',
    '  EMPTY_ASSET_REGISTRY,',
    '  exportUnifiedPages,',
    '  exportUnifiedPng,',
    '  DEFAULT_UNIFIED_DRAFT_SETTINGS,',
    '  prepareUnifiedPreview,',
    '  DATETIME_FORMATS,',
    '};',
  ].join('\n');

  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: pkgRoot,
    plugins: [
      {
        name: 'virtual-r3c-same-page-pixel',
        resolveId(id) {
          return id === VIRTUAL_ENTRY_ID ? RESOLVED_VIRTUAL_ID : null;
        },
        load(id) {
          return id === RESOLVED_VIRTUAL_ID ? entrySource : null;
        },
      },
    ],
    resolve: { alias: { '@mono': webRoot } },
    define: { 'process.env.NODE_ENV': '"production"' },
    build: {
      write: false,
      minify: false,
      sourcemap: false,
      target: 'es2022',
      rolldownOptions: {
        input: VIRTUAL_ENTRY_ID,
        output: { format: 'es', codeSplitting: false },
      },
    },
  });

  for (const item of Array.isArray(output) ? output : [output]) {
    if ('output' in item) {
      for (const chunk of item.output) {
        if (chunk.type === 'chunk' && chunk.isEntry) return chunk.code;
      }
    }
  }
  throw new Error('Failed to bundle R3c same-page pixel harness');
}

/**
 * Launches a real headless Chromium session preloaded with `globalThis.__R3C_PIXEL__`
 * and `globalThis.__R3C_UTIL__` (PNG decoder, RGBA/ink-bbox diff, synthetic barcode/mono helpers).
 */
export async function openSamePagePixelSession() {
  const bundleCode = await bundleSuiteHarness();
  const session = await createPixelParitySession();
  await session.page.setContent('<div id="root"></div>');
  await session.page.addScriptTag({ type: 'module', content: bundleCode });
  await session.page.waitForFunction(() => Boolean(globalThis.__R3C_PIXEL__));

  await session.page.evaluate(() => {
    const decodePng = async (pngBase64) => {
      const img = new Image();
      await new Promise((resolve, reject) => {
        img.onload = resolve;
        img.onerror = () => reject(new Error('PNG decode failed'));
        img.src = `data:image/png;base64,${pngBase64}`;
      });
      const c = document.createElement('canvas');
      c.width = img.naturalWidth;
      c.height = img.naturalHeight;
      const ctx = c.getContext('2d', { willReadFrequently: true });
      ctx.drawImage(img, 0, 0);
      return {
        width: c.width,
        height: c.height,
        data: ctx.getImageData(0, 0, c.width, c.height).data,
      };
    };

    const blobToBase64 = async (blob) => {
      const buf = await blob.arrayBuffer();
      const bytes = new Uint8Array(buf);
      let bin = '';
      for (let i = 0; i < bytes.length; i += 0x8000) {
        bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
      }
      return btoa(bin);
    };

    const diffRgba = (a, b) => {
      if (a.width !== b.width || a.height !== b.height) {
        return {
          equal: false,
          reason: `dim mismatch ${a.width}x${a.height} vs ${b.width}x${b.height}`,
          diffPixels: -1,
        };
      }
      let diffPixels = 0;
      for (let i = 0; i < a.data.length; i += 4) {
        if (
          a.data[i] !== b.data[i] ||
          a.data[i + 1] !== b.data[i + 1] ||
          a.data[i + 2] !== b.data[i + 2] ||
          a.data[i + 3] !== b.data[i + 3]
        ) {
          diffPixels += 1;
        }
      }
      return { equal: diffPixels === 0, diffPixels };
    };

    const findInkBbox = (img, rx0 = 0, ry0 = 0, rx1 = img.width, ry1 = img.height) => {
      const x0 = Math.max(0, Math.floor(rx0));
      const y0 = Math.max(0, Math.floor(ry0));
      const x1 = Math.min(img.width, Math.ceil(rx1));
      const y1 = Math.min(img.height, Math.ceil(ry1));
      let minX = x1;
      let minY = y1;
      let maxX = -1;
      let maxY = -1;
      let inkCount = 0;
      for (let y = y0; y < y1; y += 1) {
        for (let x = x0; x < x1; x += 1) {
          const i = (y * img.width + x) * 4;
          if (img.data[i + 3] > 20 && (img.data[i] < 245 || img.data[i + 1] < 245 || img.data[i + 2] < 245)) {
            inkCount += 1;
            if (x < minX) minX = x;
            if (y < minY) minY = y;
            if (x > maxX) maxX = x;
            if (y > maxY) maxY = y;
          }
        }
      }
      if (maxX < minX || maxY < minY) return null;
      return { minX, minY, maxX, maxY, w: maxX - minX + 1, h: maxY - minY + 1, inkCount };
    };

    const diffInkBbox = (fullImg, region, selImg, { strictRgba = true } = {}) => {
      const fullBox = findInkBbox(fullImg, region.x0, region.y0, region.x1, region.y1);
      const selBox = findInkBbox(selImg);
      if (!fullBox || !selBox) {
        return {
          equal: false,
          reason: `empty ink bbox full=${Boolean(fullBox)} sel=${Boolean(selBox)}`,
          diffPixels: -1,
        };
      }
      const maxDimDelta = strictRgba ? 0 : 1;
      if (Math.abs(fullBox.w - selBox.w) > maxDimDelta || Math.abs(fullBox.h - selBox.h) > maxDimDelta) {
        return {
          equal: false,
          reason: `ink bbox size mismatch full=${fullBox.w}x${fullBox.h} sel=${selBox.w}x${selBox.h}`,
          diffPixels: -1,
          fullBox,
          selBox,
        };
      }
      const w = Math.min(fullBox.w, selBox.w);
      const h = Math.min(fullBox.h, selBox.h);
      let diffPixels = 0;
      let crossThreshold = 0;
      let maxDelta = 0;
      for (let y = 0; y < h; y += 1) {
        for (let x = 0; x < w; x += 1) {
          const fi = ((fullBox.minY + y) * fullImg.width + (fullBox.minX + x)) * 4;
          const si = ((selBox.minY + y) * selImg.width + (selBox.minX + x)) * 4;
          const d = Math.max(
            Math.abs(fullImg.data[fi] - selImg.data[si]),
            Math.abs(fullImg.data[fi + 1] - selImg.data[si + 1]),
            Math.abs(fullImg.data[fi + 2] - selImg.data[si + 2]),
            Math.abs(fullImg.data[fi + 3] - selImg.data[si + 3]),
          );
          if (d > maxDelta) maxDelta = d;
          if (d > 0) diffPixels += 1;
          const fl = 0.299 * fullImg.data[fi] + 0.587 * fullImg.data[fi + 1] + 0.114 * fullImg.data[fi + 2];
          const sl = 0.299 * selImg.data[si] + 0.587 * selImg.data[si + 1] + 0.114 * selImg.data[si + 2];
          if ((fl < 128) !== (sl < 128) && d > 80) {
            crossThreshold += 1;
          }
        }
      }
      return {
        equal: strictRgba ? diffPixels === 0 : crossThreshold === 0 && maxDelta <= 80,
        diffPixels: strictRgba ? diffPixels : crossThreshold,
        maxDelta,
        fullBox,
        selBox,
      };
    };

    const snapMmToPx = (mm, dpi) => (Math.round((mm * dpi) / 25.4) * 25.4) / dpi;

    const convertMonoThreshold = async (pngBase64) => {
      const decoded = await decodePng(pngBase64);
      const c = document.createElement('canvas');
      c.width = decoded.width;
      c.height = decoded.height;
      const ctx = c.getContext('2d');
      const out = ctx.createImageData(decoded.width, decoded.height);
      let black = 0;
      for (let i = 0; i < decoded.data.length; i += 4) {
        const luma = 0.299 * decoded.data[i] + 0.587 * decoded.data[i + 1] + 0.114 * decoded.data[i + 2];
        const v = luma < 128 ? 0 : 255;
        if (v === 0) black += 1;
        out.data[i] = v;
        out.data[i + 1] = v;
        out.data[i + 2] = v;
        out.data[i + 3] = 255;
      }
      ctx.putImageData(out, 0, 0);
      return {
        png_base64: c.toDataURL('image/png').split(',')[1],
        width: decoded.width,
        height: decoded.height,
        threshold_used: 128,
        black_ratio: black / Math.max(1, decoded.width * decoded.height),
        elapsed_ms: 1,
        warnings: [],
      };
    };

    const renderSyntheticBarcode = async (req) => {
      const sym = String(req.symbology || 'CODE128').toUpperCase();
      const text = String(req.data || '');
      const isQr = sym.includes('QR');
      const w = isQr ? 72 : 120;
      const h = isQr ? 72 : 36;
      const c = document.createElement('canvas');
      c.width = w;
      c.height = h;
      const ctx = c.getContext('2d');
      ctx.fillStyle = '#FFFFFF';
      ctx.fillRect(0, 0, w, h);
      ctx.fillStyle = '#000000';
      let seed = 2166136261;
      for (let i = 0; i < text.length; i += 1) {
        seed = Math.imul(seed ^ text.charCodeAt(i), 16777619) >>> 0;
      }
      if (isQr) {
        const grid = 12;
        const cell = Math.floor(w / grid);
        ctx.fillRect(0, 0, cell * 3, cell * 3);
        ctx.fillRect(w - cell * 3, 0, cell * 3, cell * 3);
        ctx.fillRect(0, h - cell * 3, cell * 3, cell * 3);
        let bits = seed || 0x5a5a5a5a;
        for (let gy = 0; gy < grid; gy += 1) {
          for (let gx = 0; gx < grid; gx += 1) {
            if ((gx < 3 && gy < 3) || (gx >= grid - 3 && gy < 3) || (gx < 3 && gy >= grid - 3)) continue;
            bits = Math.imul(bits ^ (gx * 31 + gy * 17 + 1), 1664525) >>> 0;
            if ((bits & 1) === 1) ctx.fillRect(gx * cell, gy * cell, cell, cell);
          }
        }
      } else {
        ctx.fillRect(4, 2, 3, h - 4);
        ctx.fillRect(w - 7, 2, 3, h - 4);
        let bits = seed || 0xa5a5a5a5;
        for (let x = 10; x < w - 10; x += 3) {
          bits = Math.imul(bits ^ (x * 13 + 7), 1664525) >>> 0;
          if ((bits & 1) === 1) ctx.fillRect(x, 2, 2, h - 4);
        }
      }
      return { png_base64: c.toDataURL('image/png').split(',')[1], width: w, height: h };
    };

    const makeMockServices = ({ withMonoConvert = false } = {}) => ({
      assets: globalThis.__R3C_PIXEL__.EMPTY_ASSET_REGISTRY,
      generateBarcode: renderSyntheticBarcode,
      ...(withMonoConvert ? { convertMonochromeImage: convertMonoThreshold } : {}),
    });

    const makePreviewHost = (capturedRequests, colorMode) => {
      const dpi = colorMode === 'full_color' ? 320 : 300;
      const printer = {
        id: `p-${colorMode}`,
        name: `Sim ${colorMode}`,
        adapter: colorMode === 'full_color' ? 'brother_vc500w' : 'ipp',
        model: colorMode === 'full_color' ? 'VC-500W' : 'Generic',
        enabled: true,
        status: 'ready',
        color_capability: colorMode,
      };
      const host = {
        getPrintCapabilities: async () => ({
          native: false,
          adapter: 'ipp',
          model: 'Generic',
          modes: [],
          fields: {},
        }),
        previewPrint: async (req) => {
          capturedRequests.push(req);
          return {
            source_pages: (req.pages_base64 || []).map((png) => ({ png_base64: png, width: 1, height: 1 })),
            output_order: [0],
            cut_after: [true],
            half_cut_after: [false],
            profile: { id: 'standard', head_dpi: dpi, feed_dpi: dpi, printable_height_points: 600 },
            warnings: [],
          };
        },
        submitNativeJob: async () => ({ created: true, job: { id: 'j1' } }),
        convertMonochromeImage: async (req) => convertMonoThreshold(req.payload_base64),
      };
      return { printer, host };
    };

    globalThis.__R3C_UTIL__ = {
      decodePng,
      blobToBase64,
      diffRgba,
      findInkBbox,
      diffInkBbox,
      snapMmToPx,
      convertMonoThreshold,
      renderSyntheticBarcode,
      makeMockServices,
      makePreviewHost,
    };
  });

  return session;
}
