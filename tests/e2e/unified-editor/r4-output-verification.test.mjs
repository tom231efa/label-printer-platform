import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';
import { createPixelParitySession, REPO_ROOT } from '../../pixel-parity/harness.mjs';
import {
  probeAndCaps,
  submitAndCountWireDots,
} from './r3c-wire-ink-helpers.mjs';
import { startIsolatedServer } from './server-harness.mjs';

const VIRTUAL_ENTRY_ID = 'virtual:r4-output-verification-entry';
const RESOLVED_VIRTUAL_ID = `\0${VIRTUAL_ENTRY_ID}`;

async function bundleR4Harness() {
  const pkgRoot = path.join(REPO_ROOT, 'frontend', 'color-editor');
  const webRoot = path.join(REPO_ROOT, 'web');
  const req = createRequire(path.join(pkgRoot, 'package.json'));
  const { build } = req('vite');

  const entrySource = [
    `import React from 'react';`,
    `import { createRoot } from 'react-dom/client';`,
    `import { createDefaultUnifiedDocument } from ${JSON.stringify(path.join(pkgRoot, 'src/model/index.ts'))};`,
    `import { clearBarcodeBitmapMetrics, createUnifiedObject, registerBarcodeBitmapMetrics, resolveEffectiveDocumentLayout } from ${JSON.stringify(path.join(pkgRoot, 'src/store/index.ts'))};`,
    `import { EMPTY_ASSET_REGISTRY } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/asset-registry.ts'))};`,
    `import { computeUnifiedExportPreviewSummary, exportUnifiedPages, exportUnifiedPng } from ${JSON.stringify(path.join(pkgRoot, 'src/canvas/export/index.ts'))};`,
    `import { DocumentThumbSvg } from ${JSON.stringify(path.join(pkgRoot, 'src/features/library/TemplateThumbSvg.tsx'))};`,
    'globalThis.__R4_OUT__ = {',
    '  React,',
    '  createRoot,',
    '  createDefaultUnifiedDocument,',
    '  clearBarcodeBitmapMetrics,',
    '  createUnifiedObject,',
    '  registerBarcodeBitmapMetrics,',
    '  resolveEffectiveDocumentLayout,',
    '  EMPTY_ASSET_REGISTRY,',
    '  computeUnifiedExportPreviewSummary,',
    '  exportUnifiedPages,',
    '  exportUnifiedPng,',
    '  DocumentThumbSvg,',
    '};',
  ].join('\n');

  const output = await build({
    configFile: false,
    logLevel: 'silent',
    root: pkgRoot,
    plugins: [
      {
        name: 'virtual-r4-output-verification',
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
  throw new Error('Failed to bundle R4 output verification harness');
}

/**
 * Independent analytical check for a round CD/DVD annulus (outer diameter = spanMm, hole diameter = 22 mm).
 * Never calls production mask functions.
 */
function independentAnnulusHasInk(spanMm, holeDiameterMm, rect) {
  const cx = spanMm / 2;
  const cy = spanMm / 2;
  const rOuter = spanMm / 2;
  const rHole = holeDiameterMm / 2;
  let inside = 0;
  for (let sy = 0; sy < 11; sy += 1) {
    const y = rect.y + (rect.h * sy) / 10;
    for (let sx = 0; sx < 11; sx += 1) {
      const x = rect.x + (rect.w * sx) / 10;
      const d = Math.hypot(x - cx, y - cy);
      if (d <= rOuter && d >= rHole) inside += 1;
    }
  }
  return inside > 0;
}

describe('R4 Output Verification: B5-2 literal, B6 CD/QL2 mask parity, B7 barcode selection DPI, SF1 thumb, SF2 selection blank check', () => {
  let server = null;
  let session = null;

  before(async () => {
    const bundleCode = await bundleR4Harness();
    server = await startIsolatedServer();
    session = await createPixelParitySession();
    await session.page.setContent('<div id="root"></div>');
    await session.page.addScriptTag({ type: 'module', content: bundleCode });
    await session.page.waitForFunction(() => Boolean(globalThis.__R4_OUT__));

    await session.page.exposeFunction('__r4ConvertMono', async (pngBase64, settings) => {
      const res = await server.apiJson('/api/images/monochrome', {
        method: 'POST',
        body: { payload_base64: pngBase64, ...(settings ? { settings } : {}) },
      });
      if (!res.ok) throw new Error(`monochrome convert failed: ${res.status}`);
      return res.data;
    });

    await session.page.exposeFunction('__r4GenerateBarcode', async (body) => {
      const res = await server.apiJson('/api/barcodes', { method: 'POST', body });
      if (!res.ok) throw new Error(`barcode generate failed: ${res.status} ${JSON.stringify(res.data)}`);
      return res.data;
    });

    await session.page.evaluate(() => {
      globalThis.__R4_HELPERS__ = {
        services: () => ({
          assets: globalThis.__R4_OUT__.EMPTY_ASSET_REGISTRY,
          convertMonochromeImage: (pngBase64, settings) => globalThis.__r4ConvertMono(pngBase64, settings),
          generateBarcode: (body) => globalThis.__r4GenerateBarcode(body),
        }),
        async blobToBase64(blob) {
          const buf = await blob.arrayBuffer();
          const bytes = new Uint8Array(buf);
          let bin = '';
          for (let i = 0; i < bytes.length; i += 0x8000) {
            bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
          }
          return btoa(bin);
        },
        async decodePng(pngBase64) {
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
          return { width: c.width, height: c.height, data: ctx.getImageData(0, 0, c.width, c.height).data };
        },
        countNonWhite(img) {
          let n = 0;
          for (let i = 0; i < img.data.length; i += 4) {
            const a = img.data[i + 3];
            const r = Math.round((img.data[i] * a + 255 * (255 - a)) / 255);
            const g = Math.round((img.data[i + 1] * a + 255 * (255 - a)) / 255);
            const b = Math.round((img.data[i + 2] * a + 255 * (255 - a)) / 255);
            if (r < 255 || g < 255 || b < 255) n += 1;
          }
          return n;
        },
        cropDiffRgba(whole, crop, ox, oy) {
          let diff = 0;
          for (let y = 0; y < crop.height; y += 1) {
            for (let x = 0; x < crop.width; x += 1) {
              const wi = ((oy + y) * whole.width + (ox + x)) * 4;
              const ci = (y * crop.width + x) * 4;
              if (
                whole.data[wi] !== crop.data[ci] ||
                whole.data[wi + 1] !== crop.data[ci + 1] ||
                whole.data[wi + 2] !== crop.data[ci + 2] ||
                whole.data[wi + 3] !== crop.data[ci + 3]
              ) {
                diff += 1;
              }
            }
          }
          return diff;
        },
      };
    });
  });

  after(async () => {
    if (session) await session.close();
    if (server) await server.close();
  });

  it('B6: QL 58 mm CD template allows annulus (34.5,34.5) & (16.3,16.3) with real loopback wire dots and blocks center hole (28.5,28.5)', async () => {
    const archiveRaw = JSON.parse(
      readFileSync(path.join(REPO_ROOT, 'web', 'templates-archive.json'), 'utf8'),
    );
    const cdTpl = archiveRaw.templates.find((t) => t.id === 'archive-cd-58dia');
    assert.ok(cdTpl, 'archive-cd-58dia template must exist');
    assert.deepEqual(cdTpl.document.guide_regions, [], 'CD template must not carry duplicate 22x22 square guide');
    assert.equal(cdTpl.document.label_shape.center_hole.diameter_mm, 22);

    server.fleet.ql.setFrame({ widthMm: 58, lengthMm: 58, mediaType: 0x0b, twoColorDetected: false });
    const { caps, profile, settings } = await probeAndCaps(server, server.printers.ql.id);
    const spanMm = (profile.printable_height_points * 25.4) / profile.head_dpi;

    const cases = [
      { name: 'annulus-bottom-right', x: 34.5, y: 34.5, expectAllowed: true },
      { name: 'annulus-top-left', x: 16.3, y: 16.3, expectAllowed: true },
      { name: 'inside-center-hole', x: 28.5, y: 28.5, expectAllowed: false },
    ];

    for (const c of cases) {
      const independentAllowed = independentAnnulusHasInk(spanMm, 22, { x: c.x, y: c.y, w: 1, h: 1 });
      assert.equal(independentAllowed, c.expectAllowed, `[${c.name}] independent geometry sanity`);

      const out = await session.page.evaluate(
        async ({ spanMm: sMm, x, y, caps: cObj, profile: pObj, draft }) => {
          const api = globalThis.__R4_OUT__;
          const doc = api.createDefaultUnifiedDocument({
            colorMode: 'monochrome',
            widthMm: sMm,
            heightMm: sMm,
            dpi: pObj.head_dpi || 300,
          });
          doc.canvas.label_shape = pObj.label_shape;
          doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
          doc.objects.push(
            api.createUnifiedObject('shape', doc, {
              id: 'dot',
              x_mm: x,
              y_mm: y,
              width_mm: 1,
              height_mm: 1,
              fill_pattern: 'solid',
              fill_color: '#000000',
              stroke_width_mm: 0,
            }),
          );
          try {
            const batch = await api.exportUnifiedPages(
              doc,
              {},
              { capabilities: cObj, profile: pObj, rasterizeMonochrome: true, draft },
              globalThis.__R4_HELPERS__.services(),
            );
            return { allowed: true, pagesBase64: batch.pages.map((p) => p.pngBase64), error: null };
          } catch (err) {
            return { allowed: false, pagesBase64: [], error: err instanceof Error ? err.message : String(err) };
          }
        },
        { spanMm, x: c.x, y: c.y, caps, profile, draft: false },
      );

      assert.equal(out.allowed, c.expectAllowed, `[${c.name}] frontend allowed mismatch: ${out.error}`);
      if (c.expectAllowed) {
        const wire = await submitAndCountWireDots(
          server,
          server.printers.ql.id,
          'brother_ql',
          out.pagesBase64,
          settings,
          c.name,
        );
        assert.ok(wire.minDots > 0, `[${c.name}] loopback QL simulator must receive > 0 wire dots`);
      } else {
        assert.match(out.error ?? '', /内容全部超出可打印区/);
        // Bypass frontend (draft=true) and verify backend rejects center-hole-only content
        const bypassed = await session.page.evaluate(
          async ({ spanMm: sMm, x, y, caps: cObj, profile: pObj }) => {
            const api = globalThis.__R4_OUT__;
            const doc = api.createDefaultUnifiedDocument({
              colorMode: 'monochrome',
              widthMm: sMm,
              heightMm: sMm,
              dpi: pObj.head_dpi || 300,
            });
            doc.canvas.label_shape = pObj.label_shape;
            doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
            doc.objects.push(
              api.createUnifiedObject('shape', doc, {
                id: 'dot',
                x_mm: x,
                y_mm: y,
                width_mm: 1,
                height_mm: 1,
                fill_pattern: 'solid',
                fill_color: '#000000',
                stroke_width_mm: 0,
              }),
            );
            const batch = await api.exportUnifiedPages(
              doc,
              {},
              { capabilities: cObj, profile: pObj, rasterizeMonochrome: true, draft: true },
              globalThis.__R4_HELPERS__.services(),
            );
            return batch.pages[0].pngBase64;
          },
          { spanMm, x: c.x, y: c.y, caps, profile },
        );
        const previewRes = await server.apiJson('/api/print/preview', {
          method: 'POST',
          body: {
            printer_id: server.printers.ql.id,
            image_base64: bypassed,
            settings,
          },
        });
        assert.equal(previewRes.ok, false, `[${c.name}] backend preview must also reject center-hole-only ink`);
      }
    }
  });

  it('B5-2: literal {{other}} in data row renders identically in whole-page and selection across all 3 color modes (no double eval, no false unbound warning)', async () => {
    const results = await session.page.evaluate(async () => {
      const api = globalThis.__R4_OUT__;
      const h = globalThis.__R4_HELPERS__;
      const svcs = h.services();
      const out = [];

      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const doc = api.createDefaultUnifiedDocument({
          colorMode,
          widthMm: colorMode === 'bicolor_black_red' ? 62 : 50,
          heightMm: 24,
          dpi: 300,
        });
        doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
        // Place on an exact integer pixel grid (2.54 mm = 30.0 px @ 300 dpi) so Canvas2D subpixel
        // hinting matches 1:1 between whole-page and zero-origin cropped selection.
        doc.objects.push(
          api.createUnifiedObject('text', doc, {
            id: 't-lit',
            x_mm: 2.54,
            y_mm: 2.54,
            width_mm: 25.4,
            height_mm: 7.62,
            text_box_mode: 'fixed_frame',
            content: '{{v}}',
            font_size_mm: 4,
            color: '#000000',
          }),
        );
        const wrongDoc = structuredClone(doc);
        wrongDoc.objects[0].content = 'WRONG';
        const literalRefDoc = structuredClone(doc);
        literalRefDoc.objects[0].content = '{{other}}';
        literalRefDoc.objects[0].content_literal = true;

        const dataContext = { row: { v: '{{other}}', other: 'WRONG' }, index: 0 };
        const whole = await api.exportUnifiedPng(doc, {
          selectedOnly: false,
          useDeviceResolution: false,
          dataContext,
          services: svcs,
          targetSpec: { includeBleed: false },
        });
        const sel = await api.exportUnifiedPng(doc, {
          selectedOnly: true,
          selectedIds: ['t-lit'],
          useDeviceResolution: false,
          dataContext,
          services: svcs,
          targetSpec: { includeBleed: false },
        });
        const literalRefSel = await api.exportUnifiedPng(literalRefDoc, {
          selectedOnly: true,
          selectedIds: ['t-lit'],
          useDeviceResolution: false,
          dataContext,
          services: svcs,
          targetSpec: { includeBleed: false },
        });
        const wrongSel = await api.exportUnifiedPng(wrongDoc, {
          selectedOnly: true,
          selectedIds: ['t-lit'],
          useDeviceResolution: false,
          services: svcs,
          targetSpec: { includeBleed: false },
        });

        const wholeImg = await h.decodePng(await h.blobToBase64(whole.blob));
        const selImg = await h.decodePng(await h.blobToBase64(sel.blob));
        const literalRefImg = await h.decodePng(await h.blobToBase64(literalRefSel.blob));
        const wrongImg = await h.decodePng(await h.blobToBase64(wrongSel.blob));

        // Compare selection against the exact cropped occupied bounds on whole page AND static literal ref
        const resolved = api.resolveEffectiveDocumentLayout(doc, {
          ...dataContext,
          layoutDpi: doc.canvas.dpi,
        });
        const bounds = resolved.objectsById.get('t-lit').occupiedBounds;
        const pxPerMm = wholeImg.width / resolved.effectiveDocument.canvas.width_mm;
        const ox = Math.round(bounds.left * pxPerMm);
        const oy = Math.round(bounds.top * pxPerMm);
        const cropDiff = h.cropDiffRgba(wholeImg, selImg, ox, oy);
        const literalRefDiff =
          selImg.width === literalRefImg.width && selImg.height === literalRefImg.height
            ? h.cropDiffRgba(literalRefImg, selImg, 0, 0)
            : -1;
        const diffFromWrong =
          selImg.width === wrongImg.width && selImg.height === wrongImg.height
            ? h.cropDiffRgba(wrongImg, selImg, 0, 0)
            : 1;

        out.push({
          colorMode,
          cropDiff,
          literalRefDiff,
          diffFromWrong,
          selInk: h.countNonWhite(selImg),
        });
      }
      return out;
    });

    for (const r of results) {
      assert.ok(r.selInk > 0, `[${r.colorMode}] selection must have visible ink`);
      assert.ok(r.diffFromWrong > 0, `[${r.colorMode}] selection must NOT evaluate to WRONG`);
      assert.equal(r.literalRefDiff, 0, `[${r.colorMode}] selection PNG must be 0-px identical to static literal {{other}}`);
      assert.equal(r.cropDiff, 0, `[${r.colorMode}] selection PNG must match whole-page crop with 0 pixel diff`);
    }
  });

  it('B7: real /api/barcodes R3D-123 & QR_CODE on 300 dpi doc + 360 dpi PT match summary == PNG and 0-px selection crop parity', async () => {
    const ptProbe = await probeAndCaps(server, server.printers.pt.id);
    const results = await session.page.evaluate(async ({ caps, profile }) => {
      const api = globalThis.__R4_OUT__;
      const h = globalThis.__R4_HELPERS__;
      const svcs = h.services();
      const out = [];

      for (const spec of [
        { symbology: 'CODE_128', content: 'R3D-123', scale: 2, bar_height: 40, w: 5, h: 4 },
        { symbology: 'QR_CODE', content: 'R3D-QR', scale: 3, bar_height: 40, w: 5, h: 5 },
      ]) {
        api.clearBarcodeBitmapMetrics();
        const crossMm = Number(((profile.printable_height_points * 25.4) / profile.head_dpi).toFixed(2));
        const doc = api.createDefaultUnifiedDocument({
          colorMode: 'monochrome',
          widthMm: 20,
          heightMm: crossMm,
          dpi: 300,
          orientation: 'landscape',
        });
        doc.canvas.length_mode = 'auto';
        doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
        doc.objects.push(
          api.createUnifiedObject('barcode', doc, {
            id: 'bc-1',
            x_mm: 2,
            y_mm: 2,
            width_mm: spec.w,
            height_mm: spec.h,
            symbology: spec.symbology,
            content: spec.content,
            size_mode: 'px',
            scale: spec.scale,
            bar_height: spec.bar_height,
          }),
        );

        // Fetch real backend barcode bitmap and register it at live canvas device DPI (360 dpi)
        const payload =
          spec.symbology === 'QR_CODE'
            ? { symbology: spec.symbology, text: spec.content, include_text: false, scale: spec.scale }
            : {
                symbology: spec.symbology,
                text: spec.content,
                include_text: true,
                scale: spec.scale,
                height: spec.bar_height,
              };
        const bcResp = await svcs.generateBarcode(payload);
        api.registerBarcodeBitmapMetrics('bc-1', {
          widthPx: bcResp.width,
          heightPx: bcResp.height,
          effectiveScale: bcResp.effective_scale,
          effectiveHeightPx: bcResp.effective_height,
          headDpi: profile.head_dpi,
          feedDpi: profile.feed_dpi,
        });

        for (const useDeviceResolution of [false, true]) {
          const wholeSummary = api.computeUnifiedExportPreviewSummary({
            doc,
            selectedOnly: false,
            selectedIds: ['bc-1'],
            useDeviceResolution,
            includeBleed: false,
            deviceProfile: profile,
            capabilities: caps,
            services: svcs,
          });
          const wholePng = await api.exportUnifiedPng(doc, {
            selectedOnly: false,
            selectedIds: ['bc-1'],
            useDeviceResolution,
            targetSpec: { profile, capabilities: caps },
            services: svcs,
          });
          const selSummary = api.computeUnifiedExportPreviewSummary({
            doc,
            selectedOnly: true,
            selectedIds: ['bc-1'],
            useDeviceResolution,
            includeBleed: false,
            deviceProfile: profile,
            capabilities: caps,
            services: svcs,
          });
          const selPng = await api.exportUnifiedPng(doc, {
            selectedOnly: true,
            selectedIds: ['bc-1'],
            useDeviceResolution,
            targetSpec: { profile, capabilities: caps },
            services: svcs,
          });

          const wholeImg = await h.decodePng(await h.blobToBase64(wholePng.blob));
          const selImg = await h.decodePng(await h.blobToBase64(selPng.blob));
          let cropDiff = null;
          if (!useDeviceResolution) {
            const targetLayout = api.resolveEffectiveDocumentLayout(doc, {
              barcodeMetricsById: new Map([
                [
                  'bc-1',
                  {
                    widthPx: bcResp.width,
                    heightPx: bcResp.height,
                    effectiveScale: bcResp.effective_scale,
                    headDpi: 300,
                    feedDpi: 300,
                  },
                ],
              ]),
              layoutDpi: 300,
            });
            const b = targetLayout.objectsById.get('bc-1').occupiedBounds;
            const ox = Math.round((b.left * 300) / 25.4);
            const oy = Math.round((b.top * 300) / 25.4);
            cropDiff = h.cropDiffRgba(wholeImg, selImg, ox, oy);
          }

          out.push({
            symbology: spec.symbology,
            useDeviceResolution,
            wholeSummaryW: wholeSummary.widthPx,
            wholeSummaryH: wholeSummary.heightPx,
            wholeFileW: wholeImg.width,
            wholeFileH: wholeImg.height,
            selSummaryW: selSummary.widthPx,
            selSummaryH: selSummary.heightPx,
            selFileW: selImg.width,
            selFileH: selImg.height,
            cropDiff,
          });
        }
      }
      return out;
    }, { caps: ptProbe.caps, profile: ptProbe.profile });

    for (const r of results) {
      const tag = `${r.symbology} devRes=${r.useDeviceResolution}`;
      assert.equal(r.wholeSummaryW, r.wholeFileW, `[${tag}] whole summary W == file W`);
      assert.equal(r.wholeSummaryH, r.wholeFileH, `[${tag}] whole summary H == file H`);
      assert.equal(r.selSummaryW, r.selFileW, `[${tag}] sel summary W == file W`);
      assert.equal(r.selSummaryH, r.selFileH, `[${tag}] sel summary H == file H`);
      if (r.cropDiff !== null) {
        assert.equal(r.cropDiff, 0, `[${tag}] selection barcode pixels must match whole-page crop`);
      }
    }
  });

  it('SF1 & SF2: real Chromium LOT-2300 thumbnail updates across 3 color modes, and white-only selection rejects in real Chromium', async () => {
    const res = await session.page.evaluate(async () => {
      const api = globalThis.__R4_OUT__;
      const h = globalThis.__R4_HELPERS__;
      const svcs = h.services();
      const thumbResults = [];
      const sf2Results = [];

      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        // SF1: auto-length LOT-2300 thumbnail with real /api/barcodes
        api.clearBarcodeBitmapMetrics();
        const tDoc = api.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 40,
          heightMm: 20,
          dpi: 300,
        });
        tDoc.canvas.length_mode = 'auto';
        tDoc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
        tDoc.objects.push(
          api.createUnifiedObject('barcode', tDoc, {
            id: `lot-${colorMode}`,
            x_mm: 2,
            y_mm: 2,
            width_mm: 4,
            height_mm: 4,
            symbology: 'CODE_128',
            content: 'LOT-2300',
            size_mode: 'px',
            scale: 2,
            bar_height: 48,
          }),
        );
        const bcResp = await svcs.generateBarcode({
          symbology: 'CODE_128',
          text: 'LOT-2300',
          include_text: true,
          scale: 2,
          height: 48,
        });
        const expectedW = api.resolveEffectiveDocumentLayout(tDoc, {
          barcodeMetricsById: new Map([
            [
              `lot-${colorMode}`,
              {
                widthPx: bcResp.width,
                heightPx: bcResp.height,
                effectiveScale: bcResp.effective_scale,
                headDpi: 300,
                feedDpi: 300,
              },
            ],
          ]),
          layoutDpi: 300,
        }).effectiveDocument.canvas.width_mm;

        const host = document.createElement('div');
        document.body.appendChild(host);
        const root = api.createRoot(host);
        root.render(
          api.React.createElement(api.DocumentThumbSvg, {
            document: tDoc,
            barcodeLoader: (payload) => svcs.generateBarcode(payload),
          }),
        );
        // Wait for async barcodeLoader -> viewBox update
        let measuredW = 0;
        for (let i = 0; i < 40; i += 1) {
          await new Promise((r) => setTimeout(r, 25));
          const vb = host.querySelector('svg')?.getAttribute('viewBox') ?? '';
          measuredW = Number(vb.split(' ')[2] || 0);
          if (Math.abs(measuredW - expectedW) < 0.05) break;
        }
        root.unmount();
        host.remove();
        thumbResults.push({ colorMode, expectedW, measuredW });

        // SF2: white 8 mm square selection rejected in real Chromium pixel check; black square allowed
        const bDoc = api.createDefaultUnifiedDocument({
          colorMode,
          widthMm: colorMode === 'bicolor_black_red' ? 62 : 50,
          heightMm: 24,
          dpi: 300,
        });
        bDoc.objects.push(
          api.createUnifiedObject('shape', bDoc, {
            id: 'white-sq',
            x_mm: 4,
            y_mm: 4,
            width_mm: 8,
            height_mm: 8,
            fill_pattern: 'solid',
            fill_color: '#FFFFFF',
            stroke_color: '#FFFFFF',
            stroke_width_mm: 0,
          }),
          api.createUnifiedObject('shape', bDoc, {
            id: 'black-sq',
            x_mm: 16,
            y_mm: 4,
            width_mm: 8,
            height_mm: 8,
            fill_pattern: 'solid',
            fill_color: '#000000',
            stroke_width_mm: 0,
          }),
        );
        let whiteError = null;
        try {
          await api.exportUnifiedPng(bDoc, {
            selectedOnly: true,
            selectedIds: ['white-sq'],
            useDeviceResolution: false,
            services: svcs,
          });
        } catch (err) {
          whiteError = err instanceof Error ? err.message : String(err);
        }
        const blackOut = await api.exportUnifiedPng(bDoc, {
          selectedOnly: true,
          selectedIds: ['black-sq'],
          useDeviceResolution: false,
          services: svcs,
        });
        const blackImg = await h.decodePng(await h.blobToBase64(blackOut.blob));
        sf2Results.push({
          colorMode,
          whiteError,
          blackInk: h.countNonWhite(blackImg),
        });
      }

      return { thumbResults, sf2Results };
    });

    for (const r of res.thumbResults) {
      assert.ok(
        Math.abs(r.measuredW - r.expectedW) < 0.05,
        `[${r.colorMode}] LOT-2300 thumb width ${r.measuredW} != expected ${r.expectedW}`,
      );
    }
    for (const r of res.sf2Results) {
      assert.match(r.whiteError ?? '', /没有内容|没有可打印内容|空白/, `[${r.colorMode}] white selection must reject`);
      assert.ok(r.blackInk > 0, `[${r.colorMode}] black selection must have visible ink`);
    }
  });
});
