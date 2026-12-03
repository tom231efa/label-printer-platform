import assert from 'node:assert/strict';

const PAGE_FRAME_SAMPLES = [
  {
    id: 'mono-dotted-12mm',
    colorMode: 'monochrome',
    frameId: 'dotted',
    widthMm: 44,
    heightMm: 10.72,
    dpi: 360,
    margins: { top: 1, right: 1, bottom: 1, left: 1 },
  },
  {
    id: 'mono-stamp-asymmetric',
    colorMode: 'monochrome',
    frameId: 'stamp',
    widthMm: 50,
    heightMm: 18,
    dpi: 360,
    margins: { top: 2, right: 3.5, bottom: 1.5, left: 2.5 },
  },
  {
    id: 'mono-scallop-12mm',
    colorMode: 'monochrome',
    frameId: 'scallop',
    widthMm: 44,
    heightMm: 10.72,
    dpi: 360,
    margins: { top: 1, right: 1, bottom: 1, left: 1 },
  },
  {
    id: 'mono-ornate-24mm',
    colorMode: 'monochrome',
    frameId: 'ornate',
    widthMm: 60,
    heightMm: 22.58,
    dpi: 360,
    margins: { top: 1.5, right: 2, bottom: 1.5, left: 2 },
  },
  {
    id: 'mono-hazard-12mm',
    colorMode: 'monochrome',
    frameId: 'hazard',
    widthMm: 44,
    heightMm: 10.72,
    dpi: 360,
    margins: { top: 1, right: 1, bottom: 1, left: 1 },
  },
  {
    id: 'bicolor-frame-dotted-ql62',
    colorMode: 'bicolor_black_red',
    frameId: 'frame-dotted',
    widthMm: 80,
    heightMm: 62,
    dpi: 300,
    margins: { top: 2, right: 2.5, bottom: 2, left: 2.5 },
  },
  {
    id: 'bicolor-frame-hazard-ql62',
    colorMode: 'bicolor_black_red',
    frameId: 'frame-hazard',
    widthMm: 80,
    heightMm: 62,
    dpi: 300,
    margins: { top: 2, right: 2, bottom: 2, left: 2 },
  },
  {
    id: 'bicolor-frame-dotted-ql62-zero-cross',
    colorMode: 'bicolor_black_red',
    frameId: 'frame-dotted',
    widthMm: 80,
    heightMm: 62,
    dpi: 300,
    margins: { top: 0, right: 2, bottom: 0, left: 2 },
  },
  {
    id: 'bicolor-dotted-mono-style',
    colorMode: 'bicolor_black_red',
    frameId: 'dotted',
    widthMm: 60,
    heightMm: 24,
    dpi: 300,
    margins: { top: 1.5, right: 2, bottom: 1.5, left: 2 },
  },
  {
    id: 'fullcolor-frame-dotted-19mm',
    colorMode: 'full_color',
    frameId: 'frame-dotted',
    widthMm: 50,
    heightMm: 19,
    dpi: 320,
    margins: { top: 1.5, right: 2, bottom: 1.5, left: 2 },
  },
  {
    id: 'fullcolor-frame-stamp-50mm',
    colorMode: 'full_color',
    frameId: 'frame-stamp',
    widthMm: 85,
    heightMm: 50,
    dpi: 320,
    margins: { top: 2, right: 3, bottom: 2, left: 3 },
  },
];

const EDGE_LINE_SAMPLES = [
  {
    id: 'edge-lines-mono-12mm',
    colorMode: 'monochrome',
    widthMm: 44,
    heightMm: 10.72,
    dpi: 360,
    margins: { top: 1, right: 1, bottom: 1, left: 1 },
    color: '#000000',
  },
  {
    id: 'edge-lines-bicolor-ql62-zero-cross',
    colorMode: 'bicolor_black_red',
    widthMm: 60,
    heightMm: 62,
    dpi: 300,
    margins: { top: 0, right: 2, bottom: 0, left: 2 },
    color: '#D62828',
  },
  {
    id: 'edge-lines-fullcolor-19mm',
    colorMode: 'full_color',
    widthMm: 50,
    heightMm: 19,
    dpi: 320,
    margins: { top: 1.5, right: 2, bottom: 1.5, left: 2 },
    color: '#1E40AF',
  },
];

/**
 * Verifies real pixel parity (stage vs export vs backend 1-bit) for page frames and
 * edge-hugging content across ALL 3 color modes (including `bicolor_black_red`), ensuring
 * content neither overflows the physical safe area nor gets clipped by printhead export crop.
 */
export async function runPageFrameAndEdgePixelParity(page, backendOrigin) {
  const { frameResults, edgeResults } = await page.evaluate(
    async ({ frameSamples, edgeSamples, verifyBackend }) => {
      const parity = globalThis.__UNIFIED_PARITY__;
      const assets = parity.createUnifiedAssets();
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

      const measureNonWhiteBox = (canvas) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
        let minX = canvas.width;
        let minY = canvas.height;
        let maxX = -1;
        let maxY = -1;
        let count = 0;
        for (let y = 0; y < canvas.height; y += 1) {
          const rowOff = y * canvas.width * 4;
          for (let x = 0; x < canvas.width; x += 1) {
            const idx = rowOff + x * 4;
            if (data[idx] < 250 || data[idx + 1] < 250 || data[idx + 2] < 250) {
              count += 1;
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, minY, maxX, maxY, count };
      };

      const countPixelDiffs = (canvasA, canvasB) => {
        const a = canvasA.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, canvasA.width, canvasA.height).data;
        const b = canvasB.getContext('2d', { willReadFrequently: true }).getImageData(0, 0, canvasB.width, canvasB.height).data;
        let diff = 0;
        for (let i = 0; i < a.length; i += 4) {
          if (a[i] !== b[i] || a[i + 1] !== b[i + 1] || a[i + 2] !== b[i + 2] || a[i + 3] !== b[i + 3]) {
            diff += 1;
          }
        }
        return diff;
      };

      const decodePngToCanvas = (b64) =>
        new Promise((resolve, reject) => {
          const img = new Image();
          img.onload = () => {
            const c = document.createElement('canvas');
            c.width = img.naturalWidth || img.width;
            c.height = img.naturalHeight || img.height;
            c.getContext('2d').drawImage(img, 0, 0);
            resolve(c);
          };
          img.onerror = () => reject(new Error('PNG_DECODE_FAILED'));
          img.src = `data:image/png;base64,${b64}`;
        });

      const outFrames = [];
      for (const s of frameSamples) {
        const doc = parity.createDefaultUnifiedDocument({
          colorMode: s.colorMode,
          widthMm: s.widthMm,
          heightMm: s.heightMm,
          dpi: s.dpi,
        });
        doc.canvas.margins_mm = { ...s.margins };
        doc.page_frame = parity.createPageFrameSpec(s.frameId, s.colorMode);
        const safeArea = parity.resolveUnifiedSafeAreaBoxMm(doc);
        const box = parity.resolvePageFrameBoxMm({
          widthMm: doc.canvas.width_mm,
          heightMm: doc.canvas.height_mm,
          marginsMm: safeArea.guide,
          labelShape: doc.canvas.label_shape ?? null,
          orientation: doc.canvas.orientation,
          insetMm: doc.page_frame.inset_mm,
        });
        const expectedBounds = {
          left: box.xMm,
          top: box.yMm,
          right: box.xMm + box.widthMm,
          bottom: box.yMm + box.heightMm,
        };

        const exported = await parity.exportUnifiedPage(
          doc,
          {
            rasterizeMonochrome: verifyBackend && s.colorMode === 'monochrome',
            simulateBicolor: s.colorMode === 'bicolor_black_red',
            encodePng: verifyBackend && s.colorMode === 'monochrome',
          },
          {},
          { api: verifyBackend ? api : undefined, assets },
        );

        const stageCanvas = document.createElement('canvas');
        stageCanvas.width = exported.widthPx;
        stageCanvas.height = exported.heightPx;
        const sCtx = stageCanvas.getContext('2d', { willReadFrequently: true });
        sCtx.fillStyle = '#FFFFFF';
        sCtx.fillRect(0, 0, stageCanvas.width, stageCanvas.height);
        sCtx.save();
        sCtx.translate(exported.geometry.offsetXpx, exported.geometry.offsetYpx);
        parity.drawUnifiedPageFrameOnContext(
          sCtx,
          doc.page_frame,
          doc.color_mode,
          exported.geometry.canvasWidthMm,
          exported.geometry.canvasHeightMm,
          exported.geometry.pxPerMm,
          assets,
          { marginsMm: safeArea.guide, orientation: doc.canvas.orientation },
        );
        sCtx.restore();
        if (s.colorMode === 'bicolor_black_red') {
          parity.applyBicolorSimulationToCanvas(stageCanvas, 'threshold');
        }

        const exportBoxPx = measureNonWhiteBox(exported.canvas);
        const stageBoxPx = measureNonWhiteBox(stageCanvas);
        const pxPerMm = exported.geometry.pxPerMm;
        const ox = exported.geometry.offsetXpx;
        const oy = exported.geometry.offsetYpx;
        const stageDiffPx = countPixelDiffs(exported.canvas, stageCanvas);

        let backendBoxMm = null;
        if (verifyBackend && s.colorMode === 'monochrome' && exported.monochromePngBase64) {
          const monoCanvas = await decodePngToCanvas(exported.monochromePngBase64);
          const mb = measureNonWhiteBox(monoCanvas);
          backendBoxMm = {
            left: (mb.minX - ox) / pxPerMm,
            top: (mb.minY - oy) / pxPerMm,
            right: (mb.maxX + 1 - ox) / pxPerMm,
            bottom: (mb.maxY + 1 - oy) / pxPerMm,
            count: mb.count,
          };
        }

        outFrames.push({
          id: s.id,
          colorMode: s.colorMode,
          pxPerMm,
          stageDiffPx,
          expectedBounds,
          exportBoxMm: {
            left: (exportBoxPx.minX - ox) / pxPerMm,
            top: (exportBoxPx.minY - oy) / pxPerMm,
            right: (exportBoxPx.maxX + 1 - ox) / pxPerMm,
            bottom: (exportBoxPx.maxY + 1 - oy) / pxPerMm,
            count: exportBoxPx.count,
          },
          stageBoxMm: {
            left: (stageBoxPx.minX - ox) / pxPerMm,
            top: (stageBoxPx.minY - oy) / pxPerMm,
            right: (stageBoxPx.maxX + 1 - ox) / pxPerMm,
            bottom: (stageBoxPx.maxY + 1 - oy) / pxPerMm,
            count: stageBoxPx.count,
          },
          backendBoxMm,
        });
      }

      const outEdges = [];
      for (const s of edgeSamples) {
        const doc = parity.createDefaultUnifiedDocument({
          colorMode: s.colorMode,
          widthMm: s.widthMm,
          heightMm: s.heightMm,
          dpi: s.dpi,
        });
        doc.canvas.margins_mm = { ...s.margins };
        const safe = parity.resolveUnifiedSafeAreaBoxMm(doc);
        const barThickMm = 0.4;
        const gapMm = 0.08;
        const topBar = parity.createUnifiedObject(
          'shape',
          doc,
          {
            id: `${s.id}-top`,
            shape_kind: 'rect',
            x_mm: safe.x_mm + 1,
            y_mm: Number((safe.y_mm + gapMm).toFixed(3)),
            width_mm: Math.max(4, safe.width_mm - 2),
            height_mm: barThickMm,
            fill_color: s.color,
            fill_pattern: 'solid',
            stroke_color: s.color,
            stroke_width_mm: 0,
          },
          { stagger: false },
        );
        const botBar = parity.createUnifiedObject(
          'shape',
          doc,
          {
            id: `${s.id}-bot`,
            shape_kind: 'rect',
            x_mm: safe.x_mm + 1,
            y_mm: Number((safe.y_mm + safe.height_mm - gapMm - barThickMm).toFixed(3)),
            width_mm: Math.max(4, safe.width_mm - 2),
            height_mm: barThickMm,
            fill_color: s.color,
            fill_pattern: 'solid',
            stroke_color: s.color,
            stroke_width_mm: 0,
          },
          { stagger: false },
        );
        doc.objects.push(topBar, botBar);

        const exported = await parity.exportUnifiedPage(
          doc,
          {
            rasterizeMonochrome: false,
            simulateBicolor: s.colorMode === 'bicolor_black_red',
            encodePng: false,
          },
          {},
          { assets },
        );
        const ctx = exported.canvas.getContext('2d', { willReadFrequently: true });
        const { data } = ctx.getImageData(0, 0, exported.widthPx, exported.heightPx);
        const midY = Math.floor(exported.heightPx / 2);
        let topInk = 0;
        let botInk = 0;
        for (let y = 0; y < exported.heightPx; y += 1) {
          const rowOff = y * exported.widthPx * 4;
          for (let x = 0; x < exported.widthPx; x += 1) {
            const idx = rowOff + x * 4;
            if (data[idx] < 250 || data[idx + 1] < 250 || data[idx + 2] < 250) {
              if (y < midY) topInk += 1;
              else botInk += 1;
            }
          }
        }
        const exportBoxPx = measureNonWhiteBox(exported.canvas);
        const pxPerMm = exported.geometry.pxPerMm;
        const ox = exported.geometry.offsetXpx;
        const oy = exported.geometry.offsetYpx;
        outEdges.push({
          id: s.id,
          colorMode: s.colorMode,
          pxPerMm,
          safe,
          topInk,
          botInk,
          exportBoxMm: {
            left: (exportBoxPx.minX - ox) / pxPerMm,
            top: (exportBoxPx.minY - oy) / pxPerMm,
            right: (exportBoxPx.maxX + 1 - ox) / pxPerMm,
            bottom: (exportBoxPx.maxY + 1 - oy) / pxPerMm,
          },
        });
      }

      return { frameResults: outFrames, edgeResults: outEdges };
    },
    { frameSamples: PAGE_FRAME_SAMPLES, edgeSamples: EDGE_LINE_SAMPLES, verifyBackend: Boolean(backendOrigin) },
  );

  assert.equal(frameResults.length, PAGE_FRAME_SAMPLES.length);
  for (const r of frameResults) {
    const pxTolMm = 1.05 / r.pxPerMm;
    const clipTolMm = Math.max(0.35, pxTolMm * 2);
    assert.ok(r.exportBoxMm.count > 0, `${r.id}: exported frame blank`);
    // Real pixel comparison across ALL 3 color modes including bicolor_black_red!
    assert.equal(r.stageDiffPx, 0, `${r.id} (${r.colorMode}): stage vs export pixel diff=${r.stageDiffPx}`);
    assert.equal(
      r.exportBoxMm.count,
      r.stageBoxMm.count,
      `${r.id} (${r.colorMode}): ink pixel count mismatch (export=${r.exportBoxMm.count}, stage=${r.stageBoxMm.count})`,
    );

    for (const [label, box] of [
      ['export', r.exportBoxMm],
      ['stage', r.stageBoxMm],
      ...(r.backendBoxMm ? [['backend-1bit', r.backendBoxMm]] : []),
    ]) {
      // Must NOT overflow printable box
      assert.ok(box.left >= r.expectedBounds.left - pxTolMm, `${r.id} (${label}): left overflow`);
      assert.ok(box.top >= r.expectedBounds.top - pxTolMm, `${r.id} (${label}): top overflow`);
      assert.ok(box.right <= r.expectedBounds.right + pxTolMm, `${r.id} (${label}): right overflow`);
      assert.ok(box.bottom <= r.expectedBounds.bottom + pxTolMm, `${r.id} (${label}): bottom overflow`);
      // Must NOT be clipped inward on any edge
      assert.ok(
        Math.abs(box.left - r.expectedBounds.left) <= clipTolMm,
        `${r.id} (${label}): left edge clipped (${box.left.toFixed(3)} vs ${r.expectedBounds.left.toFixed(3)})`,
      );
      assert.ok(
        Math.abs(box.top - r.expectedBounds.top) <= clipTolMm,
        `${r.id} (${label}): top edge clipped (${box.top.toFixed(3)} vs ${r.expectedBounds.top.toFixed(3)})`,
      );
      assert.ok(
        Math.abs(box.right - r.expectedBounds.right) <= clipTolMm,
        `${r.id} (${label}): right edge clipped (${box.right.toFixed(3)} vs ${r.expectedBounds.right.toFixed(3)})`,
      );
      assert.ok(
        Math.abs(box.bottom - r.expectedBounds.bottom) <= clipTolMm,
        `${r.id} (${label}): bottom edge clipped (${box.bottom.toFixed(3)} vs ${r.expectedBounds.bottom.toFixed(3)})`,
      );
    }
  }

  assert.equal(edgeResults.length, EDGE_LINE_SAMPLES.length);
  for (const e of edgeResults) {
    const pxTolMm = 1.05 / e.pxPerMm;
    assert.ok(e.topInk > 20, `${e.id}: top edge-hugging bar lost/clipped (topInk=${e.topInk})`);
    assert.ok(e.botInk > 20, `${e.id}: bottom edge-hugging bar lost/clipped (botInk=${e.botInk})`);
    assert.ok(
      e.exportBoxMm.top >= e.safe.y_mm - pxTolMm,
      `${e.id}: top bar overflowed safe top (${e.exportBoxMm.top.toFixed(3)} < ${e.safe.y_mm.toFixed(3)})`,
    );
    assert.ok(
      e.exportBoxMm.bottom <= e.safe.y_mm + e.safe.height_mm + pxTolMm,
      `${e.id}: bottom bar overflowed safe bottom (${e.exportBoxMm.bottom.toFixed(3)} > ${(e.safe.y_mm + e.safe.height_mm).toFixed(3)})`,
    );
  }
}
