import assert from 'node:assert/strict';
import { after, before, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

const SWEEP_SEED = 20261203;

describe('R3C Sweeping Suite B: Canvas == Output == Occupied Bounds across 10 object types × styles × 3 color modes × 2 orientations', () => {
  let session = null;

  before(async () => {
    session = await openTextFrameSession();
  });

  after(async () => {
    if (session) await session.close();
  });

  it(`verifies <= 1 px outer ink edge parity across all 10 object types (seed=${SWEEP_SEED})`, async () => {
    const report = await session.page.evaluate(async (seed) => {
      const {
        React,
        createRoot,
        createDefaultUnifiedDocument,
        createUnifiedEditorStore,
        createUnifiedObject,
        UnifiedStageCanvas,
        UnifiedObjectNode,
        createUnifiedAssetRegistry,
        ImageCache,
        exportUnifiedPage,
        resolveEffectiveDocumentLayout,
      } = globalThis.__UI3_TEXT__;

      const assets = createUnifiedAssetRegistry();

      // Deterministic PRNG (Mulberry32)
      let rngState = seed >>> 0;
      const rand = () => {
        rngState = (rngState + 0x6d2b79f5) >>> 0;
        let t = Math.imul(rngState ^ (rngState >>> 15), 1 | rngState);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
      };
      const randRange = (lo, hi) => Math.round((lo + rand() * (hi - lo)) * 10) / 10;

      // Deterministic dark-bordered inline PNG image so ink fills exact [0, w] x [0, h]
      const makeTestImageDataUrl = (w, h, color) => {
        const c = document.createElement('canvas');
        c.width = w;
        c.height = h;
        const ctx = c.getContext('2d');
        ctx.fillStyle = '#FFFFFF';
        ctx.fillRect(0, 0, w, h);
        ctx.fillStyle = color;
        ctx.fillRect(0, 0, w, 4);
        ctx.fillRect(0, h - 4, w, 4);
        ctx.fillRect(0, 0, 4, h);
        ctx.fillRect(w - 4, 0, 4, h);
        ctx.fillRect(Math.floor(w / 4), Math.floor(h / 4), Math.floor(w / 2), Math.floor(h / 2));
        return c.toDataURL('image/png');
      };

      // Deterministic barcode bitmap generator shared between Konva stage and export
      const makeBarcodeCanvasAndBase64 = (wPx, hPx) => {
        const c = document.createElement('canvas');
        c.width = wPx;
        c.height = hPx;
        const ctx = c.getContext('2d');
        ctx.fillStyle = '#FFFFFF';
        ctx.fillRect(0, 0, wPx, hPx);
        ctx.fillStyle = '#000000';
        const bars = [0, 3, 7, 12, 16, 22, 27, 31, 36, 42, 47, 52, 58];
        for (let x = 0; x < wPx; x++) {
          const slot = Math.floor((x / wPx) * 60);
          if (x < 4 || x >= wPx - 4 || bars.includes(slot)) {
            ctx.fillRect(x, 0, 1, hPx);
          }
        }
        return {
          canvas: c,
          pngBase64: c.toDataURL('image/png').split(',')[1],
          width: wPx,
          height: hPx,
        };
      };

      const fixedBarcode = makeBarcodeCanvasAndBase64(160, 64);
      const barcodeImg = new Image();
      barcodeImg.src = `data:image/png;base64,${fixedBarcode.pngBase64}`;
      await barcodeImg.decode();

      const barcodeLoader = async () => ({
        image: barcodeImg,
        width: fixedBarcode.width,
        height: fixedBarcode.height,
        effectiveScale: 2,
        effectiveHeight: fixedBarcode.height,
      });

      const generateBarcode = async () => ({
        png_base64: fixedBarcode.pngBase64,
        width: fixedBarcode.width,
        height: fixedBarcode.height,
      });

      const findInkBounds = (canvas) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { data, width, height } = ctx.getImageData(0, 0, canvas.width, canvas.height);
        let minX = width;
        let maxX = -1;
        let minY = height;
        let maxY = -1;
        let inkCount = 0;
        for (let y = 0; y < height; y++) {
          for (let x = 0; x < width; x++) {
            const i = (y * width + x) * 4;
            const a = data[i + 3];
            const r = Math.round((data[i] * a + 255 * (255 - a)) / 255);
            const g = Math.round((data[i + 1] * a + 255 * (255 - a)) / 255);
            const b = Math.round((data[i + 2] * a + 255 * (255 - a)) / 255);
            if (r < 245 || g < 245 || b < 245) {
              inkCount++;
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, maxX, minY, maxY, inkCount, width, height };
      };

      const renderKonvaPaper = async (doc) => {
        const host = document.getElementById('root');
        host.innerHTML = '';
        const cache = new ImageCache();
        const pxPerMmStage = 4;
        const pxPerMmTarget = doc.canvas.dpi / 25.4;
        const zoom = pxPerMmTarget / pxPerMmStage;
        const paperW = Math.round(doc.canvas.width_mm * pxPerMmTarget);
        const paperH = Math.round(doc.canvas.height_mm * pxPerMmTarget);
        let asyncLoaded = 0;
        const root = createRoot(host);
        const handledTableIds = new Set();
        root.render(
          React.createElement(UnifiedStageCanvas, {
            document: doc,
            selectedIds: [],
            width: paperW + 80,
            height: paperH + 80,
            viewport: { zoom, panX: 20, panY: 20 },
            autoFitOnMount: false,
            showRulers: false,
            showSafeArea: false,
            showBleed: false,
            showGuides: false,
            assets,
            imageCache: cache,
            renderObjectNode: (props) =>
              React.createElement(UnifiedObjectNode, {
                object: props.object,
                colorMode: doc.color_mode,
                pxPerMm: props.pxPerMm,
                interactive: false,
                groups: doc.groups,
                assets,
                imageCache: cache,
                barcodeLoader,
                dpi: doc.canvas.dpi,
                feedDpi: doc.canvas.dpi,
                headDpi: doc.canvas.dpi,
                canvasSpec: doc.canvas,
                documentObjects: doc.objects,
                tableGroups: doc.table_groups,
                handledTableIds,
                onImageLoaded: () => {
                  asyncLoaded += 1;
                },
                onSelect: () => {},
                onDragStart: () => {},
                onDragMove: () => {},
                onDragEnd: () => {},
                registerNodeRef: () => {},
              }),
          }),
        );
        // Wait for React effects, lazy UnifiedBarcodeNode import, and inline image decode
        const needsAsyncWait = doc.objects.some((o) => o.type === 'barcode' || o.type === 'image');
        const maxWait = needsAsyncWait ? 12 : 4;
        for (let i = 0; i < maxWait; i++) {
          await new Promise((r) => requestAnimationFrame(r));
          if (needsAsyncWait && i >= 3 && asyncLoaded > 0) break;
        }
        await new Promise((r) => setTimeout(r, needsAsyncWait ? 30 : 5));
        await new Promise((r) => requestAnimationFrame(r));

        const stage = window.Konva?.stages?.[window.Konva.stages.length - 1];
        if (!stage) {
          root.unmount();
          throw new Error('Konva stage not mounted');
        }
        const layers = stage.getLayers();
        const objLayer = layers[1] ?? layers[0];
        const raw = objLayer.toCanvas({ x: 20, y: 20, width: paperW, height: paperH, pixelRatio: 1 });
        const white = document.createElement('canvas');
        white.width = paperW;
        white.height = paperH;
        const wctx = white.getContext('2d', { willReadFrequently: true });
        wctx.fillStyle = '#FFFFFF';
        wctx.fillRect(0, 0, paperW, paperH);
        wctx.drawImage(raw, 0, 0);
        const bounds = findInkBounds(white);
        root.unmount();
        return bounds;
      };

      const colorModes = ['monochrome', 'bicolor_black_red', 'full_color'];
      const orientations = ['landscape', 'portrait'];
      const objectKinds = [
        'rect',
        'rounded_rect',
        'ellipse',
        'line',
        'polygon_star',
        'text',
        'barcode',
        'image',
        'table',
        'frame',
      ];
      const styleVariants = ['none', 'thin_stroke', 'thick_stroke', 'shadow'];

      const modeColor = (colorMode) =>
        colorMode === 'monochrome'
          ? '#000000'
          : colorMode === 'bicolor_black_red'
            ? '#D62828'
            : '#1E40AF';

      const imgUrls = {
        monochrome: makeTestImageDataUrl(48, 36, '#000000'),
        bicolor_black_red: makeTestImageDataUrl(48, 36, '#D62828'),
        full_color: makeTestImageDataUrl(48, 36, '#1E40AF'),
      };

      const buildCaseDoc = (kind, style, colorMode, orientation) => {
        const dpi = 200; // crisp ~7.87 px/mm, fast canvas scan across ~240 samples
        const widthMm = orientation === 'landscape' ? 46 : 30;
        const heightMm = orientation === 'landscape' ? 30 : 46;
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm,
          heightMm,
          dpi,
        });
        doc.canvas.orientation = orientation;
        doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };

        const inkColor = modeColor(colorMode);
        const ox = randRange(5, 9);
        const oy = randRange(5, 9);

        if (kind === 'rect' || kind === 'rounded_rect' || kind === 'ellipse' || kind === 'polygon_star') {
          const isStar = kind === 'polygon_star' && (style === 'thick_stroke' || style === 'shadow');
          const shapeKind =
            kind === 'ellipse' ? 'ellipse' : kind === 'polygon_star' ? 'polygon' : 'rect';
          const strokeWidth =
            style === 'none' ? 0 : style === 'thin_stroke' ? 0.35 : style === 'thick_stroke' ? 2.4 : 1.0;
          const fillPattern = style === 'none' || style === 'shadow' ? 'solid' : 'none';
          const obj = createUnifiedObject('shape', doc, {
            id: 'obj-1',
            shape_kind: shapeKind,
            x_mm: ox,
            y_mm: oy,
            width_mm: 14,
            height_mm: 10,
            radius_mm: kind === 'rounded_rect' ? 2.2 : 0,
            sides: 5,
            star: isStar,
            star_ratio: 50,
            fill_pattern: fillPattern,
            fill_color: fillPattern === 'solid' ? inkColor : 'none',
            stroke_color: strokeWidth > 0 ? inkColor : 'none',
            stroke_width_mm: strokeWidth,
          });
          doc.objects.push(obj);
          return { doc, checkOccupiedExact: kind !== 'polygon_star' };
        }

        if (kind === 'line') {
          const strokeWidth =
            style === 'none' ? 0.4 : style === 'thin_stroke' ? 0.35 : style === 'thick_stroke' ? 2.4 : 1.2;
          const obj = createUnifiedObject('line', doc, {
            id: 'obj-1',
            x_mm: ox,
            y_mm: oy,
            width_mm: 16,
            height_mm: style === 'shadow' ? 8 : 4,
            stroke_color: inkColor,
            stroke_width_mm: strokeWidth,
            start_cap: 'none',
            end_cap: 'none',
          });
          doc.objects.push(obj);
          return { doc, checkOccupiedExact: false }; // line ink inside box depends on stroke thickness vs box height
        }

        if (kind === 'text') {
          const base = {
            id: 'obj-1',
            content: 'AB12',
            x_mm: ox,
            y_mm: oy,
            width_mm: 18,
            height_mm: 10,
            font_size_mm: 4.5,
            text_box_mode: 'fixed_frame',
            color: inkColor,
            align: 'center',
            valign: 'middle',
          };
          if (style === 'thin_stroke') {
            if (colorMode === 'monochrome') {
              Object.assign(base, { mono_effect: 'outline', outline_width_mm: 0.3 });
            } else {
              Object.assign(base, { stroke_width_mm: 0.3, stroke_color: '#000000' });
            }
          } else if (style === 'thick_stroke') {
            if (colorMode === 'monochrome') {
              Object.assign(base, { mono_effect: 'outline', outline_width_mm: 1.0 });
            } else {
              Object.assign(base, { stroke_width_mm: 1.0, stroke_color: '#000000' });
            }
          } else if (style === 'shadow') {
            if (colorMode === 'monochrome') {
              Object.assign(base, { mono_shadow: true, mono_shadow_x_mm: 1.2, mono_shadow_y_mm: 1.2 });
            } else {
              Object.assign(base, {
                shadow_offset_x_mm: 1.2,
                shadow_offset_y_mm: 1.2,
                shadow_blur_mm: 0,
                shadow_color: '#000000',
                shadow_opacity: 0.9,
              });
            }
          }
          doc.objects.push(createUnifiedObject('text', doc, base));
          return { doc, checkOccupiedExact: false }; // text ink is glyph ascent/bearing strictly inside occupied box
        }

        if (kind === 'barcode') {
          const obj = createUnifiedObject('barcode', doc, {
            id: 'obj-1',
            content: '12345678',
            symbology: 'CODE_128',
            x_mm: ox,
            y_mm: oy,
            width_mm: Number(((fixedBarcode.width * 25.4) / dpi).toFixed(4)),
            height_mm: Number(((fixedBarcode.height * 25.4) / dpi).toFixed(4)),
            scale: 2,
            bar_height: 64,
            include_text: false,
            color: '#000000',
          });
          doc.objects.push(obj);
          return { doc, checkOccupiedExact: true };
        }

        if (kind === 'image') {
          const obj = createUnifiedObject('image', doc, {
            id: 'obj-1',
            x_mm: ox,
            y_mm: oy,
            width_mm: 14,
            height_mm: 10.5,
            asset_id: null,
            inline_source: imgUrls[colorMode],
            natural_width: 48,
            natural_height: 36,
            fit: 'contain',
          });
          doc.objects.push(obj);
          return { doc, checkOccupiedExact: true };
        }

        if (kind === 'table') {
          const store = createUnifiedEditorStore(doc);
          const lw =
            style === 'none' ? 0.25 : style === 'thin_stroke' ? 0.35 : style === 'thick_stroke' ? 1.6 : 0.8;
          store.getState().addTable({
            id: 'tbl-1',
            rows: 2,
            columns: 2,
            x_mm: ox,
            y_mm: oy,
            width_mm: 16,
            height_mm: 10,
            line_width_mm: lw,
            line_color: inkColor,
          });
          return { doc: store.getState().document, checkOccupiedExact: true };
        }

        // kind === 'frame'
        const strokeMm =
          style === 'none' ? 0.4 : style === 'thin_stroke' ? 0.3 : style === 'thick_stroke' ? 2.0 : 1.0;
        const obj = createUnifiedObject('frame', doc, {
          id: 'obj-1',
          frame_id: 'single',
          x_mm: ox,
          y_mm: oy,
          width_mm: 14,
          height_mm: 10,
          stroke_mm: strokeMm,
          color: inkColor,
        });
        doc.objects.push(obj);
        return { doc, checkOccupiedExact: true };
      };

      const failures = [];
      let totalSamples = 0;
      let maxCanvasVsExportDelta = 0;
      let maxInkVsOccupiedDelta = 0;
      const byKindStats = {};

      for (const kind of objectKinds) {
        byKindStats[kind] = { samples: 0, maxCanvasExportPx: 0, maxOccupiedPx: 0 };
        for (const style of styleVariants) {
          for (const colorMode of colorModes) {
            for (const orientation of orientations) {
              const { doc, checkOccupiedExact } = buildCaseDoc(kind, style, colorMode, orientation);
              totalSamples += 1;
              byKindStats[kind].samples += 1;

              const pxPerMm = doc.canvas.dpi / 25.4;
              const canvasBounds = await renderKonvaPaper(doc);
              const exportPage = await exportUnifiedPage(
                doc,
                {
                  dpiOverride: doc.canvas.dpi,
                  rasterizeMonochrome: false,
                  skipAutoFit: true,
                },
                {},
                { assets, generateBarcode },
              );
              const rawExportBounds = findInkBounds(exportPage.canvas);
              const offX = Math.round(exportPage.geometry?.offsetXpx ?? 0);
              const offY = Math.round(exportPage.geometry?.offsetYpx ?? 0);
              const exportBounds = {
                ...rawExportBounds,
                minX: rawExportBounds.minX - offX,
                maxX: rawExportBounds.maxX - offX,
                minY: rawExportBounds.minY - offY,
                maxY: rawExportBounds.maxY - offY,
              };

              const layout = resolveEffectiveDocumentLayout(doc, {
                layoutDpi: doc.canvas.dpi,
                skipAutoFit: true,
              });
              let occLeft = Infinity;
              let occTop = Infinity;
              let occRight = -Infinity;
              let occBottom = -Infinity;
              for (const entry of layout.entries) {
                const b = entry.occupiedBounds;
                if (b.left < occLeft) occLeft = b.left;
                if (b.top < occTop) occTop = b.top;
                if (b.right > occRight) occRight = b.right;
                if (b.bottom > occBottom) occBottom = b.bottom;
              }
              const occMinX = Math.floor(occLeft * pxPerMm);
              const occMaxX = Math.ceil(occRight * pxPerMm) - 1;
              const occMinY = Math.floor(occTop * pxPerMm);
              const occMaxY = Math.ceil(occBottom * pxPerMm) - 1;

              const ceDelta = Math.max(
                Math.abs(canvasBounds.minX - exportBounds.minX),
                Math.abs(canvasBounds.maxX - exportBounds.maxX),
                Math.abs(canvasBounds.minY - exportBounds.minY),
                Math.abs(canvasBounds.maxY - exportBounds.maxY),
              );
              if (ceDelta > maxCanvasVsExportDelta) maxCanvasVsExportDelta = ceDelta;
              if (ceDelta > byKindStats[kind].maxCanvasExportPx) {
                byKindStats[kind].maxCanvasExportPx = ceDelta;
              }

              // Check ink vs occupied bounds:
              // - Ink MUST NEVER protrude past occupied bounds by > 1 px (for ALL 10 object types).
              // - For exact box-filling objects, occupied bounds must ALSO hug ink outer edges within <= 1 px.
              const protrudeLeft = occMinX - exportBounds.minX;
              const protrudeRight = exportBounds.maxX - occMaxX;
              const protrudeTop = occMinY - exportBounds.minY;
              const protrudeBottom = exportBounds.maxY - occMaxY;
              const maxProtrude = Math.max(0, protrudeLeft, protrudeRight, protrudeTop, protrudeBottom);

              const occEdgeDelta = checkOccupiedExact
                ? Math.max(
                    Math.abs(exportBounds.minX - occMinX),
                    Math.abs(exportBounds.maxX - occMaxX),
                    Math.abs(exportBounds.minY - occMinY),
                    Math.abs(exportBounds.maxY - occMaxY),
                  )
                : maxProtrude;
              if (occEdgeDelta > maxInkVsOccupiedDelta) maxInkVsOccupiedDelta = occEdgeDelta;
              if (occEdgeDelta > byKindStats[kind].maxOccupiedPx) {
                byKindStats[kind].maxOccupiedPx = occEdgeDelta;
              }

              if (
                canvasBounds.inkCount === 0 ||
                exportBounds.inkCount === 0 ||
                ceDelta > 1 ||
                occEdgeDelta > 1
              ) {
                failures.push({
                  kind,
                  style,
                  colorMode,
                  orientation,
                  ceDelta,
                  occEdgeDelta,
                  canvasBounds,
                  exportBounds,
                  occPx: { minX: occMinX, maxX: occMaxX, minY: occMinY, maxY: occMaxY },
                });
              }
            }
          }
        }
      }

      return {
        seed,
        totalSamples,
        maxCanvasVsExportDelta,
        maxInkVsOccupiedDelta,
        byKindStats,
        failures,
      };
    }, SWEEP_SEED);

    console.log(
      `[Sweep B] seed=${report.seed}, totalSamples=${report.totalSamples}, maxCanvasVsExport=${report.maxCanvasVsExportDelta}px, maxInkVsOccupied=${report.maxInkVsOccupiedDelta}px, failures=${report.failures.length}`,
    );
    console.log('[Sweep B] per-kind stats:', JSON.stringify(report.byKindStats));
    if (report.failures.length > 0) {
      console.log('[Sweep B] first 12 failures:', JSON.stringify(report.failures.slice(0, 12), null, 2));
    }

    assert.equal(report.totalSamples, 240, '10 object types × 4 styles × 3 modes × 2 orientations = 240 samples');
    assert.equal(
      report.failures.length,
      0,
      `Expected 0 failures >1px across 240 samples, found ${report.failures.length}: ${JSON.stringify(report.failures.slice(0, 5))}`,
    );
  });
});
