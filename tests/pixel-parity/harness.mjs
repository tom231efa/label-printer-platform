import { createHash } from 'node:crypto';
import { existsSync, readFileSync, statSync } from 'node:fs';
import http from 'node:http';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { deflateSync } from 'node:zlib';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const REPO_ROOT = path.resolve(__dirname, '..', '..');
export const FIXTURES_ROOT = path.join(REPO_ROOT, 'tests', 'fixtures', 'unified-editor');
export const MANIFEST_PATH = path.join(FIXTURES_ROOT, 'manifest.json');
export const SYNTHETIC_ASSETS_PATH = path.join(FIXTURES_ROOT, 'synthetic-assets.json');

const DEFAULT_FIXED_NOW = '2026-04-15T09:30:00Z';
const MIME_TYPES = Object.freeze({
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
});
const SYSTEM_CHROMIUM_CANDIDATES = Object.freeze([
  '/usr/bin/google-chrome',
  '/usr/bin/google-chrome-stable',
  '/usr/bin/chromium',
  '/usr/bin/chromium-browser',
]);
const TWO_D_SYMBOLOGIES = new Set(['QR_CODE', 'DATA_MATRIX', 'PDF_417', 'AZTEC', 'MAXICODE', 'MICRO_QR', 'RMQR']);

/** Computes lowercase SHA-256 hex digest from bytes or a base64 string. */
export function sha256Hex(input, { encoding = null } = {}) {
  const buf = typeof input === 'string'
    ? Buffer.from(input, encoding || 'utf8')
    : Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  return createHash('sha256').update(buf).digest('hex');
}

/** Loads the golden fixture manifest (`tests/fixtures/unified-editor/manifest.json`). */
export function loadGoldenManifest() {
  return JSON.parse(readFileSync(MANIFEST_PATH, 'utf8'));
}

/** Loads synthetic inline PNG data URLs shared by golden fixtures. */
export function loadSyntheticAssets() {
  return JSON.parse(readFileSync(SYNTHETIC_ASSETS_PATH, 'utf8'));
}

/**
 * Brings raw v1 `image_settings` into the ranges the backend rasterizer accepts, the same way
 * the v1 -> v3 migrator does. Some golden fixtures carry out-of-range values on purpose (to
 * exercise that migration); the legacy editor refuses to print those, so the end-to-end
 * comparison has to run both sides with the legalized settings.
 */
export function legalMonoImageSettings(raw) {
  const next = {};
  if (!raw || typeof raw !== 'object') return next;
  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
  const ranges = {
    threshold: [0, 255], brightness: [-1, 1], contrast: [0.1, 3], gamma: [0.2, 4],
    sharpen: [0, 2], adaptive_window: [3, 101], adaptive_k: [0, 1],
  };
  // The legacy editor only ever sends these keys (web/editor-output-ui.js DEFAULT_SETTINGS).
  const passthrough = ['algorithm', 'invert', 'auto_contrast', 'target_width', 'target_height', 'fit'];
  for (const [key, value] of Object.entries(raw)) {
    const range = ranges[key];
    if (!range) { if (passthrough.includes(key)) next[key] = value; continue; }
    if (!Number.isFinite(value)) continue;
    next[key] = clamp(value, range[0], range[1]);
  }
  if (next.threshold !== undefined) next.threshold = Math.round(next.threshold);
  if (next.adaptive_window !== undefined) {
    const rounded = Math.round(next.adaptive_window);
    next.adaptive_window = rounded % 2 === 1 ? rounded : Math.min(101, rounded + 1);
  }
  return next;
}

/** Loads all 18 v1 monochrome golden fixtures with their deterministic render options. */
export function loadV1GoldenFixtures() {
  const manifest = loadGoldenManifest();
  return manifest.v1.map((entry) => ({
    ...entry,
    doc: JSON.parse(readFileSync(path.join(FIXTURES_ROOT, entry.file), 'utf8')),
    renderOptions: {
      now: DEFAULT_FIXED_NOW,
      ...(entry.render_options || {}),
    },
  }));
}

/** Loads all 12 v2 color / bicolor golden fixtures. */
export function loadV2GoldenFixtures() {
  const manifest = loadGoldenManifest();
  return manifest.v2.map((entry) => ({
    ...entry,
    doc: JSON.parse(readFileSync(path.join(FIXTURES_ROOT, entry.file), 'utf8')),
  }));
}

/**
 * Compares two raw RGBA pixel buffers byte-by-byte and reports exact pixel/byte delta statistics.
 */
export function diffRgbaBuffers(baseline, candidate, width, height) {
  const expectedLength = width * height * 4;
  if (baseline.length !== expectedLength || candidate.length !== expectedLength) {
    throw new Error(
      `RGBA buffer length mismatch: expected ${expectedLength} (${width}x${height}x4), got baseline=${baseline.length}, candidate=${candidate.length}`,
    );
  }
  let diffPixels = 0;
  let diffBytes = 0;
  let maxChannelDelta = 0;
  let firstDiff = null;
  for (let p = 0, off = 0; off < expectedLength; p += 1, off += 4) {
    const dr = Math.abs(baseline[off] - candidate[off]);
    const dg = Math.abs(baseline[off + 1] - candidate[off + 1]);
    const db = Math.abs(baseline[off + 2] - candidate[off + 2]);
    const da = Math.abs(baseline[off + 3] - candidate[off + 3]);
    if (dr || dg || db || da) {
      diffPixels += 1;
      if (dr) diffBytes += 1;
      if (dg) diffBytes += 1;
      if (db) diffBytes += 1;
      if (da) diffBytes += 1;
      const localMax = Math.max(dr, dg, db, da);
      if (localMax > maxChannelDelta) maxChannelDelta = localMax;
      if (!firstDiff) {
        firstDiff = {
          x: p % width,
          y: Math.floor(p / width),
          baseline: [baseline[off], baseline[off + 1], baseline[off + 2], baseline[off + 3]],
          candidate: [candidate[off], candidate[off + 1], candidate[off + 2], candidate[off + 3]],
        };
      }
    }
  }
  return {
    equal: diffPixels === 0 && diffBytes === 0,
    width,
    height,
    totalPixels: width * height,
    diffPixels,
    diffBytes,
    maxChannelDelta,
    firstDiff,
  };
}

// --- Pure-JS deterministic PNG encoder (used for offline /api/barcodes parity stub) ---
const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crc]);
}

function encodeRgbPng(width, height, rgb) {
  const stride = width * 3;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (stride + 1)] = 0;
    rgb.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([
    sig,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw, { level: 6 })),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

/**
 * Generates a deterministic monochrome PNG response matching `POST /api/barcodes`
 * when running pixel-parity checks offline without a live Rust backend.
 */
export function synthesizeDeterministicBarcodePng(body = {}) {
  const symbology = String(body.symbology || 'CODE_128');
  const text = String(body.text ?? '');
  const is2d = TWO_D_SYMBOLOGIES.has(symbology);
  const dpi = Number.isFinite(Number(body.dpi)) && Number(body.dpi) > 0 ? Number(body.dpi) : 360;
  const effectiveScale = body.narrow_bar_mm != null
    ? Math.max(1, Math.round((Number(body.narrow_bar_mm) * dpi) / 25.4))
    : Math.max(1, Math.round(Number(body.scale) || 2));
  const digest = createHash('sha256').update(JSON.stringify({ symbology, text, opts: body })).digest();

  if (is2d) {
    const grid = symbology === 'DATA_MATRIX' ? 18 : 25;
    const quiet = 2;
    const total = grid + quiet * 2;
    const size = total * effectiveScale;
    const rgb = Buffer.alloc(size * size * 3, 255);
    const paintCell = (gx, gy) => {
      const sx = (gx + quiet) * effectiveScale;
      const sy = (gy + quiet) * effectiveScale;
      for (let dy = 0; dy < effectiveScale; dy += 1) {
        for (let dx = 0; dx < effectiveScale; dx += 1) {
          const off = ((sy + dy) * size + (sx + dx)) * 3;
          rgb[off] = 0; rgb[off + 1] = 0; rgb[off + 2] = 0;
        }
      }
    };
    for (let gy = 0; gy < grid; gy += 1) {
      for (let gx = 0; gx < grid; gx += 1) {
        const border = gx === 0 || gy === 0 || gx === grid - 1 || gy === grid - 1;
        const finder = (gx < 5 && gy < 5) || (gx >= grid - 5 && gy < 5) || (gx < 5 && gy >= grid - 5);
        const bitIndex = (gy * grid + gx) % (digest.length * 8);
        const bit = (digest[bitIndex >> 3] >> (bitIndex & 7)) & 1;
        if (border || (finder && (gx % 2 === 0 || gy % 2 === 0)) || bit) paintCell(gx, gy);
      }
    }
    const png = encodeRgbPng(size, size, rgb);
    return {
      png_base64: png.toString('base64'),
      width: size,
      height: size,
      effective_scale: effectiveScale,
      effective_height: size,
      hri_text: '',
      warnings: [],
    };
  }

  const barHeight = body.bar_height_mm != null
    ? Math.max(16, Math.round((Number(body.bar_height_mm) * dpi) / 25.4))
    : Math.max(16, Math.round(Number(body.height) || 50));
  const dataModules = Math.min(72, 24 + text.length * 4);
  const quiet = 6;
  const totalModules = dataModules + quiet * 2;
  const width = totalModules * effectiveScale;
  const hriPad = body.include_text ? Math.max(8, effectiveScale * 4) : 0;
  const height = barHeight + hriPad;
  const rgb = Buffer.alloc(width * height * 3, 255);
  for (let m = 0; m < dataModules; m += 1) {
    const bitIndex = m % (digest.length * 8);
    const guard = m === 0 || m === 2 || m === dataModules - 1 || m === dataModules - 3;
    const dark = guard || (((digest[bitIndex >> 3] >> (bitIndex & 7)) & 1) === 1);
    if (!dark) continue;
    const x0 = (quiet + m) * effectiveScale;
    for (let y = 0; y < barHeight; y += 1) {
      for (let dx = 0; dx < effectiveScale; dx += 1) {
        const off = (y * width + x0 + dx) * 3;
        rgb[off] = 0; rgb[off + 1] = 0; rgb[off + 2] = 0;
      }
    }
  }
  const png = encodeRgbPng(width, height, rgb);
  return {
    png_base64: png.toString('base64'),
    width,
    height,
    effective_scale: effectiveScale,
    effective_height: barHeight,
    hri_text: body.include_text ? text : '',
    warnings: [],
  };
}

function readRequestBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    req.on('data', (chunk) => chunks.push(chunk));
    req.on('end', () => resolve(Buffer.concat(chunks)));
    req.on('error', reject);
  });
}

async function proxyToBackend(backendOrigin, backendHeaders, pathname, method, rawBody, res) {
  const target = new URL(pathname, backendOrigin);
  const response = await fetch(target, {
    method,
    headers: {
      ...(method === 'POST' ? { 'content-type': 'application/json' } : {}),
      ...(backendHeaders || {}),
    },
    body: method === 'POST' ? rawBody : undefined,
  });
  const text = await response.text();
  res.writeHead(response.status, {
    'content-type': response.headers.get('content-type') || 'application/json; charset=utf-8',
  });
  res.end(text);
}

/**
 * Starts an ephemeral `127.0.0.1` HTTP server serving repository ESM modules and
 * `/api/barcodes` + `/api/images/monochrome` (proxied to `backendOrigin` if given,
 * or deterministically stubbed for offline barcode rendering).
 */
export async function startParityServer({
  repoRoot = REPO_ROOT,
  backendOrigin = process.env.PIXEL_PARITY_BACKEND_URL || null,
  backendHeaders = {},
} = {}) {
  const rootResolved = path.resolve(repoRoot);
  const server = http.createServer(async (req, res) => {
    try {
      const url = new URL(req.url || '/', 'http://127.0.0.1');
      const pathname = decodeURIComponent(url.pathname);
      if (pathname === '/__pixel_parity__.html') {
        res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
        res.end('<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>pixel-parity</title></head><body></body></html>');
        return;
      }
      if (pathname === '/api/barcodes' && req.method === 'POST') {
        const rawBody = await readRequestBody(req);
        if (backendOrigin) {
          await proxyToBackend(backendOrigin, backendHeaders, pathname, 'POST', rawBody, res);
        } else {
          const payload = JSON.parse(rawBody.toString('utf8'));
          res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
          res.end(JSON.stringify(synthesizeDeterministicBarcodePng(payload)));
        }
        return;
      }
      if (pathname === '/api/barcodes' && req.method === 'GET') {
        if (backendOrigin) {
          await proxyToBackend(backendOrigin, backendHeaders, pathname, 'GET', null, res);
        } else {
          res.writeHead(200, { 'content-type': 'application/json; charset=utf-8' });
          res.end('[]');
        }
        return;
      }
      if (pathname === '/api/images/monochrome' && req.method === 'POST') {
        if (!backendOrigin) {
          res.writeHead(501, { 'content-type': 'application/json; charset=utf-8' });
          res.end(JSON.stringify({ error: 'backendOrigin is required for /api/images/monochrome' }));
          return;
        }
        const rawBody = await readRequestBody(req);
        await proxyToBackend(backendOrigin, backendHeaders, pathname, 'POST', rawBody, res);
        return;
      }

      const filePath = path.resolve(rootResolved, `.${pathname}`);
      if (!filePath.startsWith(`${rootResolved}${path.sep}`) && filePath !== rootResolved) {
        res.writeHead(403);
        res.end('Forbidden');
        return;
      }
      if (!existsSync(filePath) || !statSync(filePath).isFile()) {
        res.writeHead(404);
        res.end('Not Found');
        return;
      }
      const ext = path.extname(filePath).toLowerCase();
      res.writeHead(200, {
        'content-type': MIME_TYPES[ext] || 'application/octet-stream',
        'cache-control': 'no-store',
      });
      res.end(readFileSync(filePath));
    } catch (error) {
      res.writeHead(500, { 'content-type': 'application/json; charset=utf-8' });
      res.end(JSON.stringify({ error: String(error?.message || error) }));
    }
  });

  await new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', resolve);
  });
  const addr = server.address();
  const origin = `http://127.0.0.1:${addr.port}`;
  return {
    origin,
    baseUrl: `${origin}/__pixel_parity__.html`,
    close: () => new Promise((resolve) => server.close(() => resolve())),
  };
}

function loadPlaywrightChromium() {
  const localPkg = path.join(REPO_ROOT, 'frontend', 'color-editor', 'package.json');
  const req = createRequire(existsSync(localPkg) ? localPkg : import.meta.url);
  for (const pkgName of ['@playwright/test', 'playwright', 'playwright-core']) {
    try {
      const mod = req(pkgName);
      if (mod?.chromium) return mod.chromium;
    } catch {
      // Try next candidate package.
    }
  }
  throw new Error(
    'Unable to load Playwright (`@playwright/test` / `playwright`). Run `pnpm --dir frontend/color-editor install` first.',
  );
}

/** Resolves Chromium binary: env override -> Playwright bundled binary -> system Chrome/Chromium. */
export function resolveChromiumExecutablePath(chromium = null) {
  if (process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH) {
    return process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH;
  }
  if (chromium && typeof chromium.executablePath === 'function') {
    try {
      const bundled = chromium.executablePath();
      if (bundled && existsSync(bundled)) return bundled;
    } catch {
      // Fall back to system binaries.
    }
  }
  for (const candidate of SYSTEM_CHROMIUM_CANDIDATES) {
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

function normalizeRenderPayload(raw) {
  const rgba = Buffer.from(raw.rgbaBase64, 'base64');
  let nonWhitePixels = 0;
  for (let i = 0; i < rgba.length; i += 4) {
    if (rgba[i] !== 255 || rgba[i + 1] !== 255 || rgba[i + 2] !== 255 || rgba[i + 3] !== 255) {
      nonWhitePixels += 1;
    }
  }
  return {
    width: raw.width,
    height: raw.height,
    feed_dpi: raw.feed_dpi,
    head_dpi: raw.head_dpi,
    warnings: raw.warnings || [],
    rgba,
    rgbaSha256: sha256Hex(rgba),
    pngBase64: raw.pngBase64 || null,
    pngSha256: raw.pngBase64 ? sha256Hex(raw.pngBase64, { encoding: 'base64' }) : null,
    nonWhitePixels,
  };
}

/**
 * Opens a deterministic headless Chromium session paired with an ephemeral local parity server.
 * Consumers (e.g. `run-pixel-parity.test.mjs`) use `renderV1Baseline`, `renderCandidateInPage`,
 * `convertMonochrome`, `compareRenders`, and `runV1ParitySuite`, then call `close()`.
 */
export async function createPixelParitySession({
  repoRoot = REPO_ROOT,
  backendOrigin = process.env.PIXEL_PARITY_BACKEND_URL || null,
  backendHeaders = {},
  executablePath = null,
  headless = true,
} = {}) {
  const server = await startParityServer({ repoRoot, backendOrigin, backendHeaders });
  const chromium = loadPlaywrightChromium();
  const resolvedExecutable = executablePath || resolveChromiumExecutablePath(chromium);
  let browser = null;
  try {
    browser = await chromium.launch({
      headless,
      executablePath: resolvedExecutable,
      args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
    });
    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      deviceScaleFactor: 1,
      locale: 'zh-CN',
      timezoneId: 'Asia/Shanghai',
    });
    const page = await context.newPage();
    await page.goto(server.baseUrl, { waitUntil: 'load' });

    let barcodeTypes = [];
    if (backendOrigin) {
      const catalogRes = await fetch(new URL('/api/barcodes', backendOrigin), { headers: backendHeaders });
      if (catalogRes.ok) {
        const json = await catalogRes.json();
        barcodeTypes = Array.isArray(json) ? json : (json.types || []);
      }
    }

    async function renderV1Baseline(doc, renderOptions = {}) {
      const payload = await page.evaluate(
        async ({ docInput, optsInput, catalog }) => {
          const mod = await import('/web/editor-canvas.js');
          const api = async (url, method = 'GET', body = null) => {
            const res = await fetch(url, {
              method,
              headers: body ? { 'content-type': 'application/json' } : undefined,
              body: body ? JSON.stringify(body) : undefined,
            });
            const data = await res.json();
            if (!res.ok) throw new Error(data?.error || `HTTP ${res.status}`);
            return data;
          };
          const result = await mod.renderDocument(docInput, {
            api,
            row: optsInput.row || {},
            sequence: optsInput.sequence ?? docInput.sequence ?? null,
            index: optsInput.index ?? 0,
            now: new Date(optsInput.now || '2026-04-15T09:30:00Z'),
            draft: optsInput.draft ?? false,
            feed_dpi: optsInput.feed_dpi ?? docInput.dpi,
            head_dpi: optsInput.head_dpi ?? docInput.dpi,
            dots_per_mm: optsInput.dots_per_mm ?? null,
            mirror_output: optsInput.mirror_output ?? docInput.mirror_output,
            barcodeTypes: catalog,
            encodePng: true,
          });
          const ctx = result.canvas.getContext('2d', { willReadFrequently: true });
          const imageData = ctx.getImageData(0, 0, result.width, result.height);
          const bytes = new Uint8Array(imageData.data.buffer, imageData.data.byteOffset, imageData.data.byteLength);
          let binary = '';
          const chunk = 0x8000;
          for (let i = 0; i < bytes.length; i += chunk) {
            binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
          }
          return {
            width: result.width,
            height: result.height,
            feed_dpi: result.feed_dpi,
            head_dpi: result.head_dpi,
            warnings: result.warnings || [],
            pngBase64: result.png_base64,
            rgbaBase64: btoa(binary),
          };
        },
        { docInput: doc, optsInput: renderOptions, catalog: barcodeTypes },
      );
      return normalizeRenderPayload(payload);
    }

    async function renderCandidateInPage(pageFn, arg) {
      const payload = await page.evaluate(pageFn, arg);
      return normalizeRenderPayload(payload);
    }

    async function convertMonochrome(pngBase64, imageSettings = {}) {
      if (!backendOrigin) {
        throw new Error('convertMonochrome requires a live `backendOrigin` (or PIXEL_PARITY_BACKEND_URL)');
      }
      const res = await fetch(new URL('/api/images/monochrome', backendOrigin), {
        method: 'POST',
        headers: { 'content-type': 'application/json', ...backendHeaders },
        body: JSON.stringify({ payload_base64: pngBase64, settings: imageSettings || {} }),
      });
      const data = await res.json();
      if (!res.ok) throw new Error(data?.error || `/api/images/monochrome failed with HTTP ${res.status}`);
      return {
        width: data.width,
        height: data.height,
        blackRatio: data.black_ratio,
        pngBase64: data.png_base64,
        sha256: sha256Hex(data.png_base64, { encoding: 'base64' }),
        warnings: data.warnings || [],
      };
    }

    async function compareRenders(baseline, candidate, { imageSettings = {}, verifyMonochrome = Boolean(backendOrigin) } = {}) {
      const dimensionMismatch = baseline.width !== candidate.width || baseline.height !== candidate.height;
      const rgbaDiff = dimensionMismatch
        ? null
        : diffRgbaBuffers(baseline.rgba, candidate.rgba, baseline.width, baseline.height);
      let monochrome = null;
      if (verifyMonochrome) {
        const [baseMono, candMono] = await Promise.all([
          convertMonochrome(baseline.pngBase64, imageSettings),
          convertMonochrome(candidate.pngBase64, imageSettings),
        ]);
        monochrome = {
          equal: baseMono.sha256 === candMono.sha256,
          baselineSha256: baseMono.sha256,
          candidateSha256: candMono.sha256,
          width: baseMono.width,
          height: baseMono.height,
        };
      }
      const pass = !dimensionMismatch
        && Boolean(rgbaDiff?.equal)
        && (!monochrome || monochrome.equal);
      return {
        pass,
        dimensionMismatch,
        baselineSize: { width: baseline.width, height: baseline.height },
        candidateSize: { width: candidate.width, height: candidate.height },
        rgbaDiff,
        baselineRgbaSha256: baseline.rgbaSha256,
        candidateRgbaSha256: candidate.rgbaSha256,
        monochrome,
      };
    }

    async function runV1ParitySuite(renderCandidate, { fixtureIds = null, verifyMonochrome = Boolean(backendOrigin) } = {}) {
      const allFixtures = loadV1GoldenFixtures();
      const selected = fixtureIds
        ? allFixtures.filter((item) => fixtureIds.includes(item.id))
        : allFixtures;
      const results = [];
      for (const fixture of selected) {
        const baseline = await renderV1Baseline(fixture.doc, fixture.renderOptions);
        const candidate = await renderCandidate(fixture, {
          page,
          origin: server.origin,
          barcodeTypes,
          renderV1Baseline,
          renderCandidateInPage,
        });
        const comparison = await compareRenders(baseline, candidate, {
          imageSettings: legalMonoImageSettings(fixture.doc.image_settings),
          verifyMonochrome,
        });
        results.push({
          id: fixture.id,
          file: fixture.file,
          baselineWarnings: baseline.warnings,
          candidateWarnings: candidate.warnings,
          baselineNonWhitePixels: baseline.nonWhitePixels,
          candidateNonWhitePixels: candidate.nonWhitePixels,
          ...comparison,
        });
      }
      const passed = results.filter((r) => r.pass).length;
      return {
        total: results.length,
        passed,
        failed: results.length - passed,
        results,
      };
    }

    return {
      origin: server.origin,
      page,
      barcodeTypes,
      renderV1Baseline,
      renderCandidateInPage,
      convertMonochrome,
      compareRenders,
      runV1ParitySuite,
      close: async () => {
        await browser?.close().catch(() => {});
        await server.close();
      },
    };
  } catch (error) {
    await browser?.close().catch(() => {});
    await server.close();
    throw error;
  }
}

async function runCli() {
  const args = process.argv.slice(2);
  const selfCheck = args.includes('--baseline-self-check');
  const backendIdx = args.indexOf('--backend');
  const backendOrigin = backendIdx >= 0 ? args[backendIdx + 1] : (process.env.PIXEL_PARITY_BACKEND_URL || null);
  const fixtureIdx = args.indexOf('--fixture');
  const fixtureIds = fixtureIdx >= 0 ? [args[fixtureIdx + 1]] : null;

  if (!selfCheck) {
    console.log('Usage: node tests/pixel-parity/harness.mjs --baseline-self-check [--backend http://127.0.0.1:<port>] [--fixture <id>]');
    return;
  }

  const session = await createPixelParitySession({ backendOrigin });
  try {
    const summary = await session.runV1ParitySuite(
      (fixture, helpers) => helpers.renderV1Baseline(fixture.doc, fixture.renderOptions),
      { fixtureIds, verifyMonochrome: Boolean(backendOrigin) },
    );
    let hasIssue = false;
    for (const item of summary.results) {
      const ok = item.pass && item.baselineWarnings.length === 0 && item.baselineNonWhitePixels > 0;
      if (!ok) hasIssue = true;
      const monoInfo = item.monochrome ? ` monoSha=${item.monochrome.baselineSha256.slice(0, 12)}` : '';
      console.log(
        `${ok ? 'PASS' : 'FAIL'} ${item.id} (${item.baselineSize.width}x${item.baselineSize.height}, nonWhite=${item.baselineNonWhitePixels}, diffPx=${item.rgbaDiff?.diffPixels ?? 'N/A'}, warnings=${item.baselineWarnings.length}${monoInfo})`,
      );
      if (item.baselineWarnings.length > 0) console.error('  warnings:', item.baselineWarnings);
      if (item.rgbaDiff && !item.rgbaDiff.equal) console.error('  firstDiff:', item.rgbaDiff.firstDiff);
    }
    console.log(`Baseline self-check: ${summary.passed}/${summary.total} passed.`);
    if (hasIssue || summary.failed > 0) process.exitCode = 1;
  } finally {
    await session.close();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  runCli().catch((error) => {
    console.error(error?.stack || error);
    process.exitCode = 1;
  });
}
