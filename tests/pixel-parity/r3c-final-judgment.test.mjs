import assert from 'node:assert/strict';
import { after, before, describe, it } from 'node:test';
import { openTextFrameSession } from './text-frame-harness.mjs';

describe('R3C Blocker 1 (final output page judgment), Should-Fix 8 (asymmetric contour raster), & Should-Fix 9 (#FEFEFE) in Chromium', () => {
  let session = null;

  before(async () => {
    session = await openTextFrameSession();
  });

  after(async () => {
    if (session) await session.close();
  });

  it('Should-Fix 9: #FEFEFE is allowed in full_color across PNG/single/batch while #FFFFFF and bicolor #FEFEFE are blocked', async () => {
    const report = await session.page.evaluate(async () => {
      const {
        createDefaultUnifiedDocument,
        createUnifiedObject,
        exportUnifiedPage,
        exportUnifiedPages,
        exportUnifiedPng,
        countCanvasInkPixels,
      } = globalThis.__UI3_TEXT__;

      const decodeBlobNonWhite = async (blob) => {
        const url = URL.createObjectURL(blob);
        try {
          const img = new Image();
          img.src = url;
          await img.decode();
          const c = document.createElement('canvas');
          c.width = img.naturalWidth;
          c.height = img.naturalHeight;
          const ctx = c.getContext('2d', { willReadFrequently: true });
          ctx.drawImage(img, 0, 0);
          return countCanvasInkPixels(c, 'full_color').inkPixels;
        } finally {
          URL.revokeObjectURL(url);
        }
      };

      const makeDoc = (colorMode, fillColor) => {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 20,
          heightMm: 10,
          dpi: 300,
        });
        doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
        doc.objects.push(
          createUnifiedObject('shape', doc, {
            id: 'pale-rect',
            shape_kind: 'rect',
            x_mm: 2,
            y_mm: 2,
            width_mm: 4,
            height_mm: 4,
            fill_pattern: 'solid',
            fill_color: fillColor,
            stroke_width_mm: 0,
          }),
        );
        return doc;
      };

      const captureErr = async (fn) => {
        try {
          await fn();
          return null;
        } catch (err) {
          return err instanceof Error ? err.message : String(err);
        }
      };

      // 1. full_color #FEFEFE allowed across single, batch, and PNG
      const docFefefe = makeDoc('full_color', '#FEFEFE');
      const single = await exportUnifiedPage(docFefefe, { dpiOverride: 300 });
      const batch = await exportUnifiedPages(docFefefe, {}, { dpiOverride: 300 });
      const png = await exportUnifiedPng(docFefefe, { targetSpec: { dpiOverride: 300 } });
      const singleNonWhite = countCanvasInkPixels(single.canvas, 'full_color').inkPixels;
      const pngNonWhite = await decodeBlobNonWhite(png.blob);

      // 2. full_color #FFFFFF blocked across all 3
      const docWhite = makeDoc('full_color', '#FFFFFF');
      const whiteErrs = {
        single: await captureErr(() => exportUnifiedPage(docWhite, { dpiOverride: 300 })),
        batch: await captureErr(() => exportUnifiedPages(docWhite, {}, { dpiOverride: 300 })),
        png: await captureErr(() => exportUnifiedPng(docWhite, { targetSpec: { dpiOverride: 300 } })),
      };

      // 3. bicolor_black_red image filled with #FEFEFE passes schema, separates to 0 black & 0 red dots -> blocked across all 3
      const feCanvas = document.createElement('canvas');
      feCanvas.width = 16;
      feCanvas.height = 16;
      const feCtx = feCanvas.getContext('2d');
      feCtx.fillStyle = '#FEFEFE';
      feCtx.fillRect(0, 0, 16, 16);
      const feDataUrl = feCanvas.toDataURL('image/png');
      const docBiFaint = createDefaultUnifiedDocument({
        colorMode: 'bicolor_black_red',
        widthMm: 20,
        heightMm: 10,
        dpi: 300,
      });
      docBiFaint.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      docBiFaint.objects.push(
        createUnifiedObject('image', docBiFaint, {
          id: 'bi-fefefe-img',
          x_mm: 2,
          y_mm: 2,
          width_mm: 6,
          height_mm: 6,
          asset_id: null,
          inline_source: feDataUrl,
          natural_width: 16,
          natural_height: 16,
        }),
      );
      const biErrs = {
        single: await captureErr(() => exportUnifiedPage(docBiFaint, { dpiOverride: 300 })),
        batch: await captureErr(() => exportUnifiedPages(docBiFaint, {}, { dpiOverride: 300 })),
        png: await captureErr(() => exportUnifiedPng(docBiFaint, { targetSpec: { dpiOverride: 300 } })),
      };

      return {
        singleNonWhite,
        pngNonWhite,
        batchPages: batch.pages.length,
        whiteErrs,
        biErrs,
      };
    });

    assert.ok(report.singleNonWhite > 2000, `expected >2000 #FEFEFE non-white px, got ${report.singleNonWhite}`);
    assert.equal(report.pngNonWhite, report.singleNonWhite, 'PNG blob must retain exact #FEFEFE non-white pixel count');
    assert.equal(report.batchPages, 1);
    assert.equal(report.whiteErrs.single, '标签没有内容');
    assert.equal(report.whiteErrs.batch, '标签没有内容');
    assert.equal(report.whiteErrs.png, '标签没有内容');
    assert.equal(report.biErrs.single, '标签没有内容');
    assert.equal(report.biErrs.batch, '标签没有内容');
    assert.equal(report.biErrs.png, '标签没有内容');
  });

  it('Blocker 1: real-pixel Chromium verification of all 3 audit cases + mixed object warning', async () => {
    const report = await session.page.evaluate(async () => {
      const {
        createDefaultUnifiedDocument,
        createUnifiedObject,
        exportUnifiedPage,
        exportUnifiedPages,
        exportUnifiedPng,
        compileFinalOutputMask,
        countCanvasInkPixels,
      } = globalThis.__UI3_TEXT__;

      const captureErr = async (fn) => {
        try {
          await fn();
          return null;
        } catch (err) {
          return err instanceof Error ? err.message : String(err);
        }
      };

      const QL_CAPS = { adapter: 'brother_ql', native: true };
      const EPSON_CAPS = { adapter: 'epson', native: true };

      // Case 1: QL 24 mm round (236x236 @ 300 dpi), 1.5x1.5 black block at (1,1)
      const QL_24DIA_SHAPE = { kind: 'round' };
      const QL_24DIA_PROFILE = {
        id: 'dk_1219_24dia',
        label: 'DK-1219 24mm 圆形',
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 236,
        tape_width_mm: 24,
        min_length_dots: 236,
        max_length_dots: 236,
        min_margin_dots: 0,
        max_margin_dots: 0,
        margin_dots: 0,
        media_shape: 'die_cut',
        upright_bitmap: false,
        label_shape: QL_24DIA_SHAPE,
      };
      const spanMm = (236 * 25.4) / 300;
      const docRound = createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: spanMm,
        heightMm: spanMm,
        dpi: 300,
      });
      docRound.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      docRound.canvas.label_shape = QL_24DIA_SHAPE;
      const cornerBlock = createUnifiedObject('shape', docRound, {
        id: 'corner-1p5',
        shape_kind: 'rect',
        x_mm: 1,
        y_mm: 1,
        width_mm: 1.5,
        height_mm: 1.5,
        fill_pattern: 'solid',
        fill_color: '#000000',
      });
      docRound.objects.push(cornerBlock);

      const roundTarget = { capabilities: QL_CAPS, profile: QL_24DIA_PROFILE, rasterizeMonochrome: false };
      const case1Blocked = {
        single: await captureErr(() => exportUnifiedPage(docRound, roundTarget)),
        batch: await captureErr(() => exportUnifiedPages(docRound, {}, roundTarget)),
        png: await captureErr(() => exportUnifiedPng(docRound, { targetSpec: roundTarget })),
      };

      // Move inside circle -> succeeds and has real masked ink > 0
      cornerBlock.x_mm = 9;
      cornerBlock.y_mm = 9;
      const roundOkPage = await exportUnifiedPage(docRound, roundTarget);
      const roundMask = compileFinalOutputMask({
        wireWidthPx: roundOkPage.widthPx,
        wireHeightPx: roundOkPage.heightPx,
        widthMm: roundOkPage.widthMm,
        heightMm: roundOkPage.heightMm,
        orientation: 'landscape',
        feedDpi: 300,
        headDpi: 300,
        profile: QL_24DIA_PROFILE,
        capabilities: QL_CAPS,
      });
      const roundOkInk = countCanvasInkPixels(roundOkPage.canvas, 'monochrome', { mask: roundMask }).inkPixels;

      // Mixed: add a second corner block outside -> allowed with fully-clipped warning
      docRound.objects.push(
        createUnifiedObject('shape', docRound, {
          id: 'corner-extra',
          shape_kind: 'rect',
          x_mm: 0.5,
          y_mm: 0.5,
          width_mm: 1.5,
          height_mm: 1.5,
          fill_pattern: 'solid',
          fill_color: '#000000',
        }),
      );
      const mixedBatch = await exportUnifiedPages(docRound, {}, roundTarget);

      // Case 2: Epson 24 mm self-laminating (TR=16, white strip 0..8.4 mm), block at y=10 mm
      const EPSON_LAM_SHAPE = {
        kind: 'self_laminating',
        laminate_zone: {
          region: { cross_start_mm: 8.4 },
          outside_printable: false,
        },
      };
      const EPSON_LAM_PROFILE = {
        id: 'epson-24-selflam',
        label: 'Epson 24mm 覆膜',
        feed_dpi: 180,
        head_dpi: 180,
        printable_height_points: 128,
        tape_width_mm: 24,
        min_length_dots: 32,
        max_length_dots: 4000,
        min_margin_dots: 0,
        max_margin_dots: 0,
        margin_dots: 0,
        upright_bitmap: false,
        label_shape: EPSON_LAM_SHAPE,
      };
      const docLam = createDefaultUnifiedDocument({
        colorMode: 'monochrome',
        widthMm: 50,
        heightMm: (128 * 25.4) / 180,
        dpi: 180,
      });
      docLam.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      docLam.canvas.label_shape = EPSON_LAM_SHAPE;
      const lamBlock = createUnifiedObject('shape', docLam, {
        id: 'lam-blk',
        shape_kind: 'rect',
        x_mm: 10,
        y_mm: 10,
        width_mm: 10,
        height_mm: 4,
        fill_pattern: 'solid',
        fill_color: '#000000',
      });
      docLam.objects.push(lamBlock);
      const lamTarget = { capabilities: EPSON_CAPS, profile: EPSON_LAM_PROFILE, rasterizeMonochrome: false };
      const case2Blocked = {
        single: await captureErr(() => exportUnifiedPage(docLam, lamTarget)),
        batch: await captureErr(() => exportUnifiedPages(docLam, {}, lamTarget)),
        png: await captureErr(() => exportUnifiedPng(docLam, { targetSpec: lamTarget })),
      };
      lamBlock.y_mm = 2;
      const lamOk = await exportUnifiedPages(docLam, {}, lamTarget);

      // Case 3: QL 62 mm bicolor multi-tile, block only in tile 1
      const QL_BI_PROFILE = {
        mode_key: '62-bicolor',
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 696,
        min_length_dots: 150,
        max_length_dots: 11811,
        upright_bitmap: false,
        color_mode: 'bicolor_black_red',
      };
      const docBiTile = createDefaultUnifiedDocument({
        colorMode: 'bicolor_black_red',
        widthMm: 120,
        heightMm: 62,
        dpi: 300,
      });
      docBiTile.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
      docBiTile.objects.push(
        createUnifiedObject('shape', docBiTile, {
          id: 'red-tile-1',
          shape_kind: 'rect',
          x_mm: 10,
          y_mm: 15,
          width_mm: 20,
          height_mm: 20,
          fill_pattern: 'solid',
          fill_color: '#D62828',
        }),
      );
      const biBase = { capabilities: QL_CAPS, profile: QL_BI_PROFILE };
      const case3Tile2Only = await captureErr(() =>
        exportUnifiedPages(docBiTile, {}, {
          ...biBase,
          tiling: { enabled: true, width_mm: 60, height_mm: 62, overlap_mm: 0, selected_tiles: [2] },
        }),
      );
      const case3BothTiles = await captureErr(() =>
        exportUnifiedPages(docBiTile, {}, {
          ...biBase,
          tiling: { enabled: true, width_mm: 60, height_mm: 62, overlap_mm: 0, selected_tiles: [1, 2] },
        }),
      );
      const case3Tile1Ok = await exportUnifiedPages(docBiTile, {}, {
        ...biBase,
        tiling: { enabled: true, width_mm: 60, height_mm: 62, overlap_mm: 0, selected_tiles: [1] },
      });

      return {
        case1Blocked,
        roundOkInk,
        mixedWarnings: mixedBatch.warnings,
        case2Blocked,
        lamOkPages: lamOk.pages.length,
        case3Tile2Only,
        case3BothTiles,
        case3Tile1Pages: case3Tile1Ok.pages.length,
      };
    });

    assert.equal(report.case1Blocked.single, '内容全部超出可打印区');
    assert.equal(report.case1Blocked.batch, '内容全部超出可打印区');
    assert.equal(report.case1Blocked.png, '内容全部超出可打印区');
    assert.ok(report.roundOkInk > 200, `expected >200 masked ink px inside 24dia, got ${report.roundOkInk}`);
    assert.ok(
      report.mixedWarnings.includes('部分对象已完全超出可打印区'),
      `expected fully-clipped warning, got ${JSON.stringify(report.mixedWarnings)}`,
    );

    assert.equal(report.case2Blocked.single, '内容全部超出可打印区');
    assert.equal(report.case2Blocked.batch, '内容全部超出可打印区');
    assert.equal(report.case2Blocked.png, '内容全部超出可打印区');
    assert.equal(report.lamOkPages, 1);

    assert.match(report.case3Tile2Only ?? '', /第 2 块分片/);
    assert.match(report.case3BothTiles ?? '', /第 2 块分片/);
    assert.equal(report.case3Tile1Pages, 1);
  });

  it('Should-Fix 8: asymmetric-margin round & oval contour page frames render 0 pixels outside label outline in Chromium', async () => {
    const report = await session.page.evaluate(async () => {
      const {
        createDefaultUnifiedDocument,
        createUnifiedAssetRegistry,
        UNIFIED_FRAMES,
        exportUnifiedPage,
        compileFinalOutputMask,
        countCanvasInkPixels,
      } = globalThis.__UI3_TEXT__;

      const assets = createUnifiedAssetRegistry();
      const frameId = UNIFIED_FRAMES[0].id;

      // 1. QL 24 mm round with left margin 9 mm + page frame inset 1 mm
      const roundDoc = createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 24,
        heightMm: 24,
        dpi: 300,
      });
      roundDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 9 };
      roundDoc.canvas.label_shape = { kind: 'round' };
      roundDoc.page_frame = {
        frame_id: frameId,
        primary_color: '#111111',
        secondary_color: '#111111',
        inset_mm: 1,
        stroke_scale: 1,
      };
      const roundPage = await exportUnifiedPage(
        roundDoc,
        { dpiOverride: 300, draft: true },
        {},
        { assets },
      );
      const roundMask = compileFinalOutputMask({
        wireWidthPx: roundPage.widthPx,
        wireHeightPx: roundPage.heightPx,
        widthMm: roundPage.widthMm,
        heightMm: roundPage.heightMm,
        orientation: 'landscape',
        labelShape: roundDoc.canvas.label_shape,
      });
      const roundInk = countCanvasInkPixels(roundPage.canvas, 'full_color', { mask: roundMask });

      // 2. Epson 38.1 x 25.4 mm oval with top margin 12 mm + page frame inset 1 mm
      const ovalDoc = createDefaultUnifiedDocument({
        colorMode: 'full_color',
        widthMm: 38.1,
        heightMm: 25.4,
        dpi: 300,
      });
      ovalDoc.canvas.margins_mm = { top: 12, right: 1, bottom: 1, left: 1 };
      ovalDoc.canvas.label_shape = { kind: 'oval' };
      ovalDoc.page_frame = {
        frame_id: frameId,
        primary_color: '#111111',
        secondary_color: '#111111',
        inset_mm: 1,
        stroke_scale: 1,
      };
      const ovalPage = await exportUnifiedPage(
        ovalDoc,
        { dpiOverride: 300, draft: true },
        {},
        { assets },
      );
      const ovalMask = compileFinalOutputMask({
        wireWidthPx: ovalPage.widthPx,
        wireHeightPx: ovalPage.heightPx,
        widthMm: ovalPage.widthMm,
        heightMm: ovalPage.heightMm,
        orientation: 'landscape',
        labelShape: ovalDoc.canvas.label_shape,
      });
      const ovalInk = countCanvasInkPixels(ovalPage.canvas, 'full_color', { mask: ovalMask });

      return {
        roundInside: roundInk.inkPixels,
        roundOutside: roundInk.unmaskedInkPixels - roundInk.inkPixels,
        ovalInside: ovalInk.inkPixels,
        ovalOutside: ovalInk.unmaskedInkPixels - ovalInk.inkPixels,
      };
    });

    assert.ok(report.roundInside > 200, `expected round contour frame to draw >200 px inside, got ${report.roundInside}`);
    assert.equal(report.roundOutside, 0, `round asymmetric contour frame must have 0 px outside outline, got ${report.roundOutside}`);
    assert.ok(report.ovalInside > 200, `expected oval contour frame to draw >200 px inside, got ${report.ovalInside}`);
    assert.equal(report.ovalOutside, 0, `oval asymmetric contour frame must have 0 px outside outline, got ${report.ovalOutside}`);
  });
});
