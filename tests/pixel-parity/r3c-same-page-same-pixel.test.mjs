// Comprehensive pixel-parity suite ("同一张同一像素") for Round 3 Package 3 (Blockers 4 & 5).
// Verifies in real Chromium Canvas2D across all 3 color modes × 4 output paths
// (full-page PNG, selected-only PNG, batch page, print-preview request page) × first/middle/last record.
import assert from 'node:assert/strict';
import { after, describe, it } from 'node:test';
import { openSamePagePixelSession } from './r3c-same-page-harness.mjs';

describe('R3c 同一张同一像素: dynamic objects × 3 color modes × 4 paths × first/middle/last records', { timeout: 180_000 }, async () => {
  const session = await openSamePagePixelSession();

  after(async () => {
    await session.close();
  });

  it('Blocker 4A & 4B: monochrome, bicolor, and full_color single PNG matches 009 & BOX-009 (never 001 or unbound)', async () => {
    const result = await session.page.evaluate(async () => {
      const H = globalThis.__R3C_PIXEL__;
      const U = globalThis.__R3C_UTIL__;
      const fixedNow = new Date(2026, 5, 15, 10, 20, 30);
      const report = [];

      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const dpi = colorMode === 'full_color' ? 320 : 300;
        const heightMm = colorMode === 'bicolor_black_red' ? 62 : 24;
        const baseDoc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm,
          dpi,
          marginPreset: 'small',
          bleedMm: 0,
        });
        baseDoc.sequence = {
          ...baseDoc.sequence,
          enabled: true,
          field: '打印序号',
          mode: 'numeric',
          radix: 10,
          start: 1,
          start_text: '1',
          step: 1,
          digits: 3,
          zero_fill: true,
          repeat: 1,
        };
        const objA = H.createUnifiedObject('text', baseDoc, {
          id: 'seq-only',
          content: '{{打印序号}}',
          x_mm: 4,
          y_mm: 4,
          width_mm: 24,
          height_mm: 8,
          font_size_mm: 5,
          color: '#000000',
        });
        const objB = H.createUnifiedObject('text', baseDoc, {
          id: 'mix-field-seq',
          content: '{{v}}-{{打印序号}}',
          x_mm: 4,
          y_mm: 13,
          width_mm: 46,
          height_mm: 8,
          font_size_mm: 5,
          color: '#000000',
        });
        baseDoc.objects.push(objA, objB);

        const services = U.makeMockServices();
        const targetSpec = { dpiOverride: dpi, includeBleed: false, rasterizeMonochrome: false };

        // Current record index=8 -> serial 009, v=BOX
        const pngActual = await H.exportUnifiedPng(baseDoc, {
          useDeviceResolution: false,
          targetSpec,
          dataContext: { row: { v: 'BOX' }, index: 8, sequence: baseDoc.sequence, now: fixedNow },
          services,
        });
        const actualImg = await U.decodePng(await U.blobToBase64(pngActual.blob));

        // Reference with literal "009" and "BOX-009"
        const ref009 = structuredClone(baseDoc);
        ref009.sequence.enabled = false;
        ref009.objects[0].content = '009';
        ref009.objects[1].content = 'BOX-009';
        const pngRef009 = await H.exportUnifiedPng(ref009, {
          useDeviceResolution: false,
          targetSpec,
          dataContext: { now: fixedNow },
          services,
        });
        const ref009Img = await U.decodePng(await U.blobToBase64(pngRef009.blob));

        // Negative control: literal "001" and "BOX-001"
        const ref001 = structuredClone(baseDoc);
        ref001.sequence.enabled = false;
        ref001.objects[0].content = '001';
        ref001.objects[1].content = 'BOX-001';
        const pngRef001 = await H.exportUnifiedPng(ref001, {
          useDeviceResolution: false,
          targetSpec,
          dataContext: { now: fixedNow },
          services,
        });
        const ref001Img = await U.decodePng(await U.blobToBase64(pngRef001.blob));

        const vs009 = U.diffRgba(actualImg, ref009Img);
        const vs001 = U.diffRgba(actualImg, ref001Img);
        report.push({
          colorMode,
          vs009Diff: vs009.diffPixels,
          vs001Diff: vs001.diffPixels,
          warnings: pngActual.warnings,
        });
      }
      return report;
    });

    for (const row of result) {
      assert.equal(row.vs009Diff, 0, `${row.colorMode}: single PNG must match 009/BOX-009 exactly`);
      assert.ok(row.vs001Diff > 50, `${row.colorMode}: single PNG must differ from 001/BOX-001 (got ${row.vs001Diff})`);
      assert.ok(!row.warnings.some((w) => w.includes('未绑定')), `${row.colorMode}: unexpected unbound warning ${row.warnings}`);
    }
  });

  it('Blocker 5A/5B/5C: selected-only datetime PNG matches June 17 (never June 19) and passes all 23 DATETIME_FORMATS across all 3 color modes', async () => {
    const result = await session.page.evaluate(async () => {
      const H = globalThis.__R3C_PIXEL__;
      const U = globalThis.__R3C_UTIL__;
      const fixedNow = new Date(2026, 5, 15, 14, 25, 36);
      const services = U.makeMockServices();
      const failures = [];
      let checkedPresets = 0;

      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const dpi = colorMode === 'full_color' ? 320 : 300;
        const heightMm = colorMode === 'bicolor_black_red' ? 62 : 24;
        const targetSpec = { dpiOverride: dpi, includeBleed: false, rasterizeMonochrome: false };

        // 5A: Fixed 2026-06-15 + 2 days -> must render 2026-06-17 in BOTH full-page and selected-only PNG (never 2026-06-19)
        const doc = H.createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm,
          dpi,
          marginPreset: 'small',
          bleedMm: 0,
        });
        doc.objects.push(
          H.createUnifiedObject('datetime', doc, {
            id: 'dt-plus2',
            x_mm: 5,
            y_mm: 6,
            width_mm: 40,
            height_mm: 8,
            font_size_mm: 5,
            dt_update_mode: 'manual',
            dt_fixed_value: '2026-06-15',
            dt_format: 'YYYY-MM-DD',
            dt_offset: { years: 0, months: 0, weeks: 0, days: 2, hours: 0, minutes: 0 },
            color: '#000000',
          }),
        );
        const selPlus2 = await H.exportUnifiedPng(doc, {
          selectedOnly: true,
          selectedIds: ['dt-plus2'],
          useDeviceResolution: false,
          targetSpec,
          dataContext: { now: fixedNow },
          services,
        });
        const selImg = await U.decodePng(await U.blobToBase64(selPlus2.blob));

        // Reference zero-offset datetime for "2026-06-17" vs buggy double-offset "2026-06-19"
        const makeRefSel = async (fixedDate) => {
          const refDoc = structuredClone(doc);
          refDoc.objects[0] = H.createUnifiedObject('datetime', refDoc, {
            id: 'dt-plus2',
            x_mm: 5,
            y_mm: 6,
            width_mm: 40,
            height_mm: 8,
            font_size_mm: 5,
            dt_update_mode: 'manual',
            dt_fixed_value: fixedDate,
            dt_format: 'YYYY-MM-DD',
            dt_offset: { years: 0, months: 0, weeks: 0, days: 0, hours: 0, minutes: 0 },
            color: '#000000',
          });
          const res = await H.exportUnifiedPng(refDoc, {
            selectedOnly: true,
            selectedIds: ['dt-plus2'],
            useDeviceResolution: false,
            targetSpec,
            dataContext: { now: fixedNow },
            services,
          });
          return U.decodePng(await U.blobToBase64(res.blob));
        };
        const ref17 = await makeRefSel('2026-06-17');
        const ref19 = await makeRefSel('2026-06-19');
        const d17 = U.diffRgba(selImg, ref17);
        const d19 = U.diffRgba(selImg, ref19);
        if (!d17.equal || d19.diffPixels === 0) {
          failures.push(`5A ${colorMode}: vs17=${JSON.stringify(d17)} vs19=${JSON.stringify(d19)}`);
        }

        // 5B/5C + ALL 23 DATETIME_FORMATS presets (with positive & negative offsets):
        // full-page PNG vs selected-only PNG must have 0 ink pixel diff and 0 errors!
        for (let pi = 0; pi < H.DATETIME_FORMATS.length; pi += 1) {
          const preset = H.DATETIME_FORMATS[pi];
          const pDoc = H.createDefaultUnifiedDocument({
            colorMode,
            widthMm: 90,
            heightMm,
            dpi,
            marginPreset: 'small',
            bleedMm: 0,
          });
          const offset = pi % 2 === 0
            ? { years: 0, months: 0, weeks: 0, days: 2, hours: 3, minutes: 0 }
            : { years: 0, months: 0, weeks: 0, days: -3, hours: -2, minutes: 0 };
          pDoc.objects.push(
            H.createUnifiedObject('datetime', pDoc, {
              id: 'dt-preset',
              x_mm: U.snapMmToPx(4, dpi),
              y_mm: U.snapMmToPx(5, dpi),
              width_mm: 80,
              height_mm: 10,
              font_size_mm: 4.5,
              dt_update_mode: 'manual',
              dt_fixed_value: '2026-06-15T14:25:36',
              dt_format: preset.pattern,
              dt_offset: offset,
              color: '#000000',
            }),
          );
          try {
            const fullPng = await H.exportUnifiedPng(pDoc, {
              selectedOnly: false,
              useDeviceResolution: false,
              targetSpec,
              dataContext: { now: fixedNow },
              services,
            });
            const selPng = await H.exportUnifiedPng(pDoc, {
              selectedOnly: true,
              selectedIds: ['dt-preset'],
              useDeviceResolution: false,
              targetSpec,
              dataContext: { now: fixedNow },
              services,
            });
            const fImg = await U.decodePng(await U.blobToBase64(fullPng.blob));
            const sImg = await U.decodePng(await U.blobToBase64(selPng.blob));
            const cmp = U.diffInkBbox(
              fImg,
              { x0: 0, y0: 0, x1: fImg.width, y1: fImg.height },
              sImg,
              { strictRgba: colorMode !== 'full_color' },
            );
            if (!cmp.equal) {
              failures.push(`preset ${colorMode} [${preset.pattern}]: ${JSON.stringify(cmp)}`);
            }
            checkedPresets += 1;
          } catch (err) {
            failures.push(`preset ${colorMode} [${preset.pattern}] threw: ${String(err?.message || err)}`);
          }
        }
      }
      return { totalPresets: H.DATETIME_FORMATS.length, checkedPresets, failures };
    });

    assert.equal(result.failures.length, 0, `DateTime preset failures:\n${result.failures.join('\n')}`);
    assert.equal(result.checkedPresets, result.totalPresets * 3);
  });

  it('Full dynamic matrix: data + all sequence modes + datetime offsets + linked text + dynamic Code128/QR × 3 color modes × 4 paths × first/middle/last record', async () => {
    const result = await session.page.evaluate(async () => {
      const H = globalThis.__R3C_PIXEL__;
      const U = globalThis.__R3C_UTIL__;
      const fixedNow = new Date(2026, 5, 15, 10, 20, 30);
      const services = U.makeMockServices({ withMonoConvert: true });
      const rows = [
        { code: 'A1', v: 'BOX', delta: '2' },
        { code: 'B2', v: 'BAG', delta: '-1' },
        { code: 'C3', v: 'PAL', delta: '5' },
        { code: 'D4', v: 'KIT', delta: '-4' },
        { code: 'E5', v: 'LOT', delta: '7' },
      ];
      const dataView = {
        allRows: rows,
        visibleRows: rows.map((row, sourceIndex) => ({ sourceIndex, row, copies: 1 })),
        visibleIndices: [0, 1, 2, 3, 4],
        selectedIndices: [],
        totalRows: 5,
        visibleCount: 5,
        selectedCount: 0,
      };
      const recordIndices = [0, 2, 4]; // first, middle, last

      const sequenceVariants = [
        {
          name: 'dec-zerofill',
          patch: { enabled: true, field: '打印序号', mode: 'numeric', radix: 10, start: 1, start_text: '1', step: 2, digits: 3, zero_fill: true, repeat: 1 },
        },
        {
          name: 'hex-zerofill',
          patch: { enabled: true, field: '打印序号', mode: 'numeric', radix: 16, start: 10, start_text: 'A', step: 3, digits: 3, zero_fill: true, repeat: 1 },
        },
        {
          name: 'alpha-repeat2',
          patch: { enabled: true, field: '打印序号', mode: 'alphabetic', alpha_start: 'Y', step: 1, repeat: 2 },
        },
        {
          name: 'segments',
          patch: {
            enabled: true,
            field: '打印序号',
            mode: 'segments',
            segments: [
              { kind: 'string', text: 'S' },
              { kind: 'numeric', radix: 10, start: 5, start_text: '5', step: 1, repeat: 1, digits: 2, zero_fill: true, thousand_sep: false, limit: '', format: '' },
              { kind: 'alphabetic', alpha_start: 'A', step: 1, repeat: 1, limit: '' },
            ],
          },
        },
      ];

      const failures = [];
      let totalChecks = 0;

      for (const colorMode of ['monochrome', 'bicolor_black_red', 'full_color']) {
        const dpi = colorMode === 'full_color' ? 320 : 300;
        const pxPerMm = dpi / 25.4;
        const targetSpec = {
          ...(colorMode === 'bicolor_black_red' ? {} : { dpiOverride: dpi }),
          includeBleed: false,
          rasterizeMonochrome: colorMode === 'monochrome',
        };
        const heightMm = colorMode === 'bicolor_black_red' ? 62 : 48;

        for (const seqVar of sequenceVariants) {
          const doc = H.createDefaultUnifiedDocument({
            colorMode,
            widthMm: 90,
            heightMm,
            dpi,
            marginPreset: 'none',
            bleedMm: 0,
          });
          doc.sequence = { ...doc.sequence, ...seqVar.patch };

          // Place 6 well-separated dynamic objects at pixel-aligned origins; link obj-linked to obj-data-seq
          const objects = [
            H.createUnifiedObject('text', doc, {
              id: 'obj-data-seq',
              content: '{{v}}-{{打印序号}}',
              x_mm: U.snapMmToPx(3, dpi),
              y_mm: U.snapMmToPx(3, dpi),
              width_mm: 40,
              height_mm: 7,
              font_size_mm: 4,
              color: '#000000',
            }),
            H.createUnifiedObject('text', doc, {
              id: 'obj-linked',
              content: 'initial-placeholder',
              x_mm: U.snapMmToPx(46, dpi),
              y_mm: U.snapMmToPx(3, dpi),
              width_mm: 40,
              height_mm: 7,
              font_size_mm: 4,
              color: '#000000',
            }),
            H.createUnifiedObject('datetime', doc, {
              id: 'obj-dt-field',
              x_mm: U.snapMmToPx(3, dpi),
              y_mm: U.snapMmToPx(13, dpi),
              width_mm: 40,
              height_mm: 7,
              font_size_mm: 4,
              dt_update_mode: 'manual',
              dt_fixed_value: '2026-06-15',
              dt_format: 'YYYY/MM/DD',
              dt_offset: { years: 0, months: 0, weeks: 0, days: 0, hours: 0, minutes: 0 },
              dt_offset_field: 'delta',
              dt_offset_field_unit: 'days',
              color: '#000000',
            }),
            H.createUnifiedObject('datetime', doc, {
              id: 'obj-dt-time',
              x_mm: U.snapMmToPx(46, dpi),
              y_mm: U.snapMmToPx(13, dpi),
              width_mm: 36,
              height_mm: 7,
              font_size_mm: 4,
              dt_update_mode: 'manual',
              dt_fixed_value: '2026-06-15T09:15:45',
              dt_format: 'HH:mm:ss',
              dt_offset: { years: 0, months: 0, weeks: 0, days: 0, hours: -2, minutes: 10 },
              color: '#000000',
            }),
            H.createUnifiedObject('barcode', doc, {
              id: 'obj-bc128',
              symbology: 'CODE128',
              content: '{{v}}-{{打印序号}}',
              x_mm: U.snapMmToPx(3, dpi),
              y_mm: U.snapMmToPx(24, dpi),
              width_mm: 36,
              height_mm: 14,
              include_text: false,
            }),
            H.createUnifiedObject('barcode', doc, {
              id: 'obj-qr',
              symbology: 'QR_CODE',
              content: '{{code}}|{{打印序号}}',
              x_mm: U.snapMmToPx(52, dpi),
              y_mm: U.snapMmToPx(24, dpi),
              width_mm: 16,
              height_mm: 16,
              include_text: false,
            }),
          ];
          doc.objects.push(...objects);
          const linkStore = H.createUnifiedEditorStore(doc);
          linkStore.getState().linkObjects(['obj-data-seq', 'obj-linked']);
          const linkedDoc = linkStore.getState().document;
          const linkedObjects = linkedDoc.objects;

          // Path (c): Batch export of all 5 records
          const batch = await H.exportUnifiedPages(
            linkedDoc,
            { dataView, sequence: linkedDoc.sequence, now: fixedNow },
            targetSpec,
            services,
          );

          // Path (d): Print preview request (uses prepareUnifiedPreview on IPP path to capture exact rendered page)
          const captured = [];
          const { printer, host } = U.makePreviewHost(captured, colorMode);
          const previewResult = await H.prepareUnifiedPreview({
            doc: linkedDoc,
            printer,
            printers: [printer],
            capabilities: { native: false, adapter: 'ipp', model: 'Generic', modes: [], fields: {} },
            capabilitiesById: new Map(),
            settings: { ...H.DEFAULT_UNIFIED_DRAFT_SETTINGS },
            range: {
              range_mode: 'all',
              row_start: 1,
              row_end: 5,
              copies: 1,
              copies_column: '',
              job_title: 'ParityCheck',
              auto_row_length: false,
              reset_after_print: true,
              reset_per_record: false,
            },
            tiling: { enabled: false, width_mm: 90, height_mm: heightMm, overlap_mm: 0, selected_tiles: null },
            pool: { strategy: 'first_available', candidateIds: [], split: false },
            dataInput: { dataView, columns: ['code', 'v', 'delta'], currentRow: rows[0], previewRow: 0 },
            sequenceInput: { sequence: linkedDoc.sequence },
            host,
            exportServices: services,
          });

          for (const recIdx of recordIndices) {
            const row = rows[recIdx];
            const tag = `${colorMode}/${seqVar.name}/rec#${recIdx}`;

            // Path (a): Single full-page PNG for this record
            const fullPng = await H.exportUnifiedPng(linkedDoc, {
              selectedOnly: false,
              useDeviceResolution: false,
              targetSpec,
              dataContext: { row, index: recIdx, sequence: linkedDoc.sequence, now: fixedNow },
              services,
            });
            const fullB64 = await U.blobToBase64(fullPng.blob);
            const fullImg = await U.decodePng(fullB64);

            // Compare Path (a) vs Path (c) batch page[recIdx]
            const batchPage = batch.pages[recIdx];
            if (!batchPage) {
              failures.push(`${tag}: missing batch page`);
              continue;
            }
            const batchImg = await U.decodePng(batchPage.pngBase64);
            const cmpBatch = U.diffRgba(fullImg, batchImg);
            if (!cmpBatch.equal) {
              failures.push(`${tag} full vs batch: ${JSON.stringify(cmpBatch)}`);
            }
            totalChecks += 1;

            // Compare Path (a) vs Path (d) print preview page[recIdx]
            const previewPage = previewResult.pages[recIdx];
            if (!previewPage) {
              failures.push(`${tag}: missing print preview page`);
            } else {
              const prevImg = await U.decodePng(previewPage.pngBase64);
              const cmpPrev = U.diffRgba(fullImg, prevImg);
              if (!cmpPrev.equal) {
                failures.push(`${tag} full vs print-preview: ${JSON.stringify(cmpPrev)}`);
              }
              totalChecks += 1;
            }

            // Path (b): Selected-only PNG for EVERY dynamic object (on primary variant + every record)
            const objIdsToCheck = seqVar.name === 'dec-zerofill'
              ? linkedObjects.map((o) => o.id)
              : ['obj-data-seq', 'obj-linked', 'obj-bc128'];
            for (const objId of objIdsToCheck) {
              const obj = linkedObjects.find((o) => o.id === objId);
              const selPng = await H.exportUnifiedPng(linkedDoc, {
                selectedOnly: true,
                selectedIds: [objId],
                useDeviceResolution: false,
                targetSpec,
                dataContext: { row, index: recIdx, sequence: linkedDoc.sequence, now: fixedNow },
                services,
              });
              if (selPng.warnings.some((w) => w.includes('未绑定') || w.includes('无效'))) {
                failures.push(`${tag}/${objId} warnings: ${selPng.warnings.join('; ')}`);
              }
              const selImg = await U.decodePng(await U.blobToBase64(selPng.blob));
              // Note: for QL 62mm bicolor full-page, vertical printable area is centered by
              // `(696 - 62*300/25.4)/2 = -18 px` (1.54 mm physical top margin crop), so shift y region accordingly.
              const yOffsetPx = colorMode === 'bicolor_black_red' ? (fullImg.height - heightMm * pxPerMm) / 2 : 0;
              const region = {
                x0: Math.max(0, (obj.x_mm - 1.5) * pxPerMm),
                y0: Math.max(0, (obj.y_mm - 1.5) * pxPerMm + yOffsetPx),
                x1: Math.min(fullImg.width, (obj.x_mm + obj.width_mm + 1.5) * pxPerMm),
                y1: Math.min(fullImg.height, (obj.y_mm + obj.height_mm + 1.5) * pxPerMm + yOffsetPx),
              };
              const cmpSel = U.diffInkBbox(fullImg, region, selImg, {
                strictRgba: colorMode !== 'full_color',
              });
              if (!cmpSel.equal) {
                failures.push(`${tag}/${objId} full vs selectedOnly: ${JSON.stringify(cmpSel)}`);
              }
              totalChecks += 1;
            }
          }
        }
      }
      return { totalChecks, failures };
    });

    assert.equal(result.failures.length, 0, `Dynamic matrix pixel diffs:\n${result.failures.join('\n')}`);
    assert.ok(result.totalChecks >= 150, `Expected >= 150 checks, ran ${result.totalChecks}`);
  });
});
