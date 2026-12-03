import assert from 'node:assert/strict';
import { after, before, describe, it } from 'node:test';
import { openTextFrameSession } from '../../pixel-parity/text-frame-harness.mjs';
import {
  probeAndCaps as probePrinterCaps,
  runCrossModeChromiumMatrix,
  runFrontendExport as runPageExport,
  submitAndCountWireDots,
} from './r3c-wire-ink-helpers.mjs';
import { startIsolatedServer } from './server-harness.mjs';

const SWEEP_SEED = 20261203;

describe('R3C Sweeping Suite A: Allow-Means-Ink across consumables × 3 color modes × placements × auto-length on isolated backend + mock printers', () => {
  let server = null;
  let session = null;

  before(async () => {
    server = await startIsolatedServer();
    session = await openTextFrameSession();
    // Expose isolated backend /api/images/monochrome inside Chromium page
    await session.page.exposeFunction('__r3cConvertMono', async (pngBase64, settings) => {
      const res = await server.apiJson('/api/images/monochrome', {
        method: 'POST',
        body: {
          payload_base64: pngBase64,
          ...(settings ? { settings } : {}),
        },
      });
      if (!res.ok) {
        throw new Error(`monochrome convert failed: ${res.status} ${JSON.stringify(res.data)}`);
      }
      return res.data;
    });
  });

  after(async () => {
    if (session) await session.close();
    if (server) await server.close();
  });

  const runFrontendExport = (cfg) => runPageExport(session.page, cfg);
  const probeAndCaps = (printerId) => probePrinterCaps(server, printerId);

  it(`verifies live wire ink > 0 for every allowed page & fully-clipped warnings across all consumables (seed=${SWEEP_SEED})`, async () => {
    // Deterministic Mulberry32 PRNG
    let rngState = SWEEP_SEED >>> 0;
    const rand = () => {
      rngState = (rngState + 0x6d2b79f5) >>> 0;
      let t = Math.imul(rngState ^ (rngState >>> 15), 1 | rngState);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
    const rRange = (lo, hi) => Math.round((lo + rand() * (hi - lo)) * 20) / 20;

    const stats = {
      seed: SWEEP_SEED,
      liveHardwareSamples: 0,
      liveSubmittedAllowed: 0,
      liveBlocked: 0,
      liveMixedWithWarning: 0,
      minWireDotsObserved: Infinity,
      crossModeMatrixSamples: 0,
      crossModeAllowed: 0,
      crossModeBlocked: 0,
      crossModeMixedWarned: 0,
      byConsumable: {},
    };

    const record = (consumable, allowed, wireDots = null) => {
      if (!stats.byConsumable[consumable]) {
        stats.byConsumable[consumable] = { total: 0, allowed: 0, blocked: 0, minWireDots: Infinity };
      }
      const entry = stats.byConsumable[consumable];
      entry.total += 1;
      if (allowed) {
        entry.allowed += 1;
        if (typeof wireDots === 'number') {
          if (wireDots < entry.minWireDots) entry.minWireDots = wireDots;
          if (wireDots < stats.minWireDotsObserved) stats.minWireDotsObserved = wireDots;
        }
      } else {
        entry.blocked += 1;
      }
    };

    const mkBlock = (id, x, y, w, h, color = '#000000') => ({
      id,
      shape_kind: 'rect',
      x_mm: x,
      y_mm: y,
      width_mm: w,
      height_mm: h,
      fill_pattern: 'solid',
      fill_color: color,
      stroke_width_mm: 0,
    });

    // Helper for running one live hardware sample (frontend Chromium export -> live isolated backend -> mock printer wire dot check)
    async function testLiveSample({
      consumable,
      label,
      printerId,
      adapter,
      caps,
      profile,
      settings,
      colorMode,
      widthMm,
      heightMm,
      lengthMode = 'fixed',
      marginsMm = { top: 0, right: 0, bottom: 0, left: 0 },
      objects,
      tiling = null,
      expectMixedWarning = false,
      expectBlockedRegex = null,
    }) {
      stats.liveHardwareSamples += 1;
      const res = await runFrontendExport({
        colorMode,
        widthMm,
        heightMm,
        dpi: profile.head_dpi || 300,
        lengthMode,
        marginsMm,
        labelShape: profile.label_shape ?? null,
        objects,
        capabilities: caps,
        profile,
        tiling,
        rasterizeMonochrome: colorMode === 'monochrome',
      });

      if (expectBlockedRegex) {
        assert.equal(
          res.allowed,
          false,
          `[${label}] expected BLOCKED matching ${expectBlockedRegex}, but was ALLOWED!`,
        );
        assert.match(res.error ?? '', expectBlockedRegex, `[${label}] unexpected block msg: ${res.error}`);
      } else {
        assert.equal(
          res.allowed,
          true,
          `[${label}] expected ALLOWED, but was BLOCKED: ${res.error ?? ''}`,
        );
      }

      if (res.allowed) {
        assert.ok(res.pagesBase64.length > 0, `[${label}] allowed with 0 pages`);
        if (expectMixedWarning) {
          assert.ok(
            res.warnings.includes('部分对象已完全超出可打印区'),
            `[${label}] expected fully-clipped warning, got ${JSON.stringify(res.warnings)}`,
          );
          stats.liveMixedWithWarning += 1;
        }
        const wire = await submitAndCountWireDots(
          server,
          printerId,
          adapter,
          res.pagesBase64,
          settings,
          label,
        );
        assert.ok(
          wire.minDots > 0,
          `[${label}] FALSE ALLOW! Frontend allowed page(s) but mock printer received 0 wire ink dots: ${JSON.stringify(wire)}`,
        );
        stats.liveSubmittedAllowed += 1;
        record(consumable, true, wire.minDots);
      } else {
        stats.liveBlocked += 1;
        record(consumable, false);
      }
      return res;
    }

    // =========================================================================
    // 1. QL 24 mm round die-cut (24dia) — Audit Case 1 + seeded sweep + auto-length toggle
    // =========================================================================
    server.fleet.ql.setFrame({ widthMm: 24, lengthMm: 24, mediaType: 0x0b, twoColorDetected: false });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.ql.id);
      const spanMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      // Audit Case 1: (1, 1) 1.5x1.5 strictly outside circle -> MUST block
      await testLiveSample({
        consumable: 'ql_24dia_round',
        label: 'audit1-ql-24dia-corner-blocked',
        printerId: server.printers.ql.id,
        adapter: 'brother_ql',
        caps,
        profile,
        settings,
        colorMode: 'monochrome',
        widthMm: spanMm,
        heightMm: spanMm,
        objects: [mkBlock('corner', 1, 1, 1.5, 1.5)],
        expectBlockedRegex: /内容全部超出可打印区/,
      });
      // Seeded sweep: corner no-print, crossing circle edge, strictly inside, mixed (inside + corner) × auto/fixed
      for (const lengthMode of ['fixed', 'auto']) {
        const samples = [
          { name: 'no_print', objs: [mkBlock('o1', rRange(0.2, 0.8), rRange(0.2, 0.8), 1.4, 1.4)], block: /内容全部超出可打印区/ },
          { name: 'crossing', objs: [mkBlock('o1', 1.2, 1.2, 6, 6)] },
          { name: 'inside', objs: [mkBlock('o1', rRange(6, 9), rRange(6, 9), 4, 4)] },
          { name: 'mixed', objs: [mkBlock('ok', 8, 8, 4, 4), mkBlock('lost', 0.4, 0.4, 1.5, 1.5)], mixed: true },
        ];
        for (const s of samples) {
          await testLiveSample({
            consumable: 'ql_24dia_round',
            label: `ql-24dia-${lengthMode}-${s.name}`,
            printerId: server.printers.ql.id,
            adapter: 'brother_ql',
            caps,
            profile,
            settings,
            colorMode: 'monochrome',
            widthMm: spanMm,
            heightMm: spanMm,
            lengthMode,
            objects: s.objs,
            expectMixedWarning: Boolean(s.mixed),
            expectBlockedRegex: s.block ?? null,
          });
        }
      }
    }

    // =========================================================================
    // 2. QL 58 mm CD/DVD round die-cut with 22 mm center hole (58dia)
    // =========================================================================
    server.fleet.ql.setFrame({ widthMm: 58, lengthMm: 58, mediaType: 0x0b, twoColorDetected: false });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.ql.id);
      const spanMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      const mid = spanMm / 2;
      const samples = [
        // Inside 22 mm center hole -> MUST block
        { name: 'inside_center_hole', objs: [mkBlock('hole', mid - 3, mid - 3, 6, 6)], block: /内容全部超出可打印区/ },
        // Outside outer circle corner -> MUST block
        { name: 'outside_outer_corner', objs: [mkBlock('corner', 0.5, 0.5, 4, 4)], block: /内容全部超出可打印区/ },
        // Crossing hole boundary -> allowed, wire ink > 0
        { name: 'crossing_hole', objs: [mkBlock('cross', mid + 8, mid - 2, 8, 4)] },
        // Strictly inside printable annulus -> allowed, wire ink > 0
        { name: 'inside_annulus', objs: [mkBlock('ok', mid + 13, mid - 3, 6, 6)] },
        // Mixed: one in annulus + one strictly inside center hole -> allowed + warning
        { name: 'mixed_hole', objs: [mkBlock('ok', mid + 13, mid - 3, 6, 6), mkBlock('lost', mid - 3, mid - 3, 6, 6)], mixed: true },
      ];
      for (const s of samples) {
        await testLiveSample({
          consumable: 'ql_58dia_cd_dvd',
          label: `ql-58dia-${s.name}`,
          printerId: server.printers.ql.id,
          adapter: 'brother_ql',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: spanMm,
          heightMm: spanMm,
          objects: s.objs,
          expectMixedWarning: Boolean(s.mixed),
          expectBlockedRegex: s.block ?? null,
        });
      }
    }

    // =========================================================================
    // 3. QL 29x90 mm fixed die-cut (mono) × auto/fixed
    // =========================================================================
    server.fleet.ql.setFrame({ widthMm: 29, lengthMm: 90, mediaType: 0x0b, twoColorDetected: false });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.ql.id);
      const wMm = (profile.max_length_dots * 25.4) / profile.feed_dpi;
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      for (const lengthMode of ['fixed', 'auto']) {
        const samples = [
          { name: 'off_paper', objs: [mkBlock('o1', wMm + 5, 4, 8, 6)], block: /内容全部超出可打印区/ },
          { name: 'crossing', objs: [mkBlock('o1', wMm - 3, 4, 10, 6)] },
          { name: 'inside', objs: [mkBlock('o1', rRange(10, 40), rRange(4, 10), 12, 8)] },
          { name: 'mixed', objs: [mkBlock('ok', 12, 6, 10, 8), mkBlock('lost', wMm + 4, 4, 6, 6)], mixed: true },
        ];
        for (const s of samples) {
          await testLiveSample({
            consumable: 'ql_29x90_fixed_diecut',
            label: `ql-29x90-${lengthMode}-${s.name}`,
            printerId: server.printers.ql.id,
            adapter: 'brother_ql',
            caps,
            profile,
            settings,
            colorMode: 'monochrome',
            widthMm: wMm,
            heightMm: hMm,
            lengthMode,
            objects: s.objs,
            expectMixedWarning: Boolean(s.mixed),
            expectBlockedRegex: s.block ?? null,
          });
        }
      }
    }

    // =========================================================================
    // 4. QL 62 mm bicolor DK-2251 continuous + Multi-tile (Audit Case 3)
    // =========================================================================
    server.fleet.ql.setFrame({ widthMm: 62, lengthMm: 0, mediaType: 0x0a, twoColorDetected: false });
    await probeAndCaps(server.printers.ql.id);
    const setBicolor = await server.apiJson(
      `/api/printers/${encodeURIComponent(server.printers.ql.id)}/roll-kind`,
      { method: 'PUT', body: { roll_media_kind: 'dk_2251_bicolor' } },
    );
    assert.equal(setBicolor.ok, true);
    {
      const { caps, profile, settings: baseSettings } = await probeAndCaps(server.printers.ql.id);
      const settings = { ...baseSettings, two_color: true };
      // Continuous bicolor: auto & fixed, red/black/crossing/off-paper/mixed
      for (const lengthMode of ['fixed', 'auto']) {
        await testLiveSample({
          consumable: 'ql_62_bicolor_continuous',
          label: `ql-bi-${lengthMode}-inside-red`,
          printerId: server.printers.ql.id,
          adapter: 'brother_ql',
          caps,
          profile,
          settings,
          colorMode: 'bicolor_black_red',
          widthMm: 50,
          heightMm: 62,
          lengthMode,
          objects: [mkBlock('r1', rRange(6, 20), rRange(12, 30), 12, 12, '#D62828')],
        });
        await testLiveSample({
          consumable: 'ql_62_bicolor_continuous',
          label: `ql-bi-${lengthMode}-off-top-unprintable`,
          printerId: server.printers.ql.id,
          adapter: 'brother_ql',
          caps,
          profile,
          settings,
          colorMode: 'bicolor_black_red',
          widthMm: 50,
          heightMm: 62,
          lengthMode,
          objects: [mkBlock('off', 10, 0.1, 10, 0.8, '#000000')],
          expectBlockedRegex: /内容全部超出可打印区/,
        });
      }
      // Audit Case 3: Multi-tile 120 x printableHeight(58.93mm) -> 2 tiles of 60 x 58.93mm (696 pins)
      const biTileH = (profile.printable_height_points * 25.4) / profile.head_dpi;
      const tile1OnlyObj = [mkBlock('red1', 10, 15, 20, 20, '#D62828')];
      const bothTilesObj = [
        mkBlock('red1', 10, 15, 20, 20, '#D62828'),
        mkBlock('blk2', 75, 18, 20, 20, '#000000'),
      ];
      await testLiveSample({
        consumable: 'ql_62_bicolor_multitile',
        label: 'audit3-tile2-blank-only',
        printerId: server.printers.ql.id,
        adapter: 'brother_ql',
        caps,
        profile,
        settings,
        colorMode: 'bicolor_black_red',
        widthMm: 120,
        heightMm: biTileH,
        objects: tile1OnlyObj,
        tiling: { enabled: true, width_mm: 60, height_mm: biTileH, overlap_mm: 0, selected_tiles: [2] },
        expectBlockedRegex: /第 2 块分片/,
      });
      await testLiveSample({
        consumable: 'ql_62_bicolor_multitile',
        label: 'audit3-tiles-1-and-2-tile2-blank',
        printerId: server.printers.ql.id,
        adapter: 'brother_ql',
        caps,
        profile,
        settings,
        colorMode: 'bicolor_black_red',
        widthMm: 120,
        heightMm: biTileH,
        objects: tile1OnlyObj,
        tiling: { enabled: true, width_mm: 60, height_mm: biTileH, overlap_mm: 0, selected_tiles: [1, 2] },
        expectBlockedRegex: /第 2 块分片/,
      });
      await testLiveSample({
        consumable: 'ql_62_bicolor_multitile',
        label: 'audit3-tile1-selected-ok',
        printerId: server.printers.ql.id,
        adapter: 'brother_ql',
        caps,
        profile,
        settings,
        colorMode: 'bicolor_black_red',
        widthMm: 120,
        heightMm: biTileH,
        objects: tile1OnlyObj,
        tiling: { enabled: true, width_mm: 60, height_mm: biTileH, overlap_mm: 0, selected_tiles: [1] },
      });
      await testLiveSample({
        consumable: 'ql_62_bicolor_multitile',
        label: 'audit3-both-tiles-populated-ok',
        printerId: server.printers.ql.id,
        adapter: 'brother_ql',
        caps,
        profile,
        settings,
        colorMode: 'bicolor_black_red',
        widthMm: 120,
        heightMm: biTileH,
        objects: bothTilesObj,
        tiling: { enabled: true, width_mm: 60, height_mm: biTileH, overlap_mm: 0, selected_tiles: [1, 2] },
      });
    }

    // =========================================================================
    // 5. Epson LW-Z5000 24 mm self-laminating (TR=16) — Audit Case 2 + sweep
    // =========================================================================
    server.fleet.epson.setMedia({ widthCode: 5, mediaType: 16 });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.epson.id);
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      // Audit Case 2: block strictly inside laminate zone (y = 10 mm) -> MUST block
      await testLiveSample({
        consumable: 'epson_24_self_lam',
        label: 'audit2-epson-selflam-laminate-blocked',
        printerId: server.printers.epson.id,
        adapter: 'epson_labelworks',
        caps,
        profile,
        settings,
        colorMode: 'monochrome',
        widthMm: 45,
        heightMm: hMm,
        objects: [mkBlock('lam', 10, 10, 12, 4)],
        expectBlockedRegex: /内容全部超出可打印区/,
      });
      for (const lengthMode of ['fixed', 'auto']) {
        const samples = [
          { name: 'laminate_no_print', objs: [mkBlock('l1', rRange(8, 20), rRange(9, 13), 8, 3)], block: /内容全部超出可打印区/ },
          { name: 'crossing_laminate', objs: [mkBlock('c1', 10, 3, 10, 8)] },
          { name: 'white_zone_inside', objs: [mkBlock('w1', rRange(8, 22), 1.2, 10, 2.5)] },
          { name: 'mixed_laminate', objs: [mkBlock('ok', 10, 1.2, 10, 2.5), mkBlock('lost', 10, 11, 8, 3)], mixed: true },
        ];
        for (const s of samples) {
          await testLiveSample({
            consumable: 'epson_24_self_lam',
            label: `epson-selflam-${lengthMode}-${s.name}`,
            printerId: server.printers.epson.id,
            adapter: 'epson_labelworks',
            caps,
            profile,
            settings,
            colorMode: 'monochrome',
            widthMm: 45,
            heightMm: hMm,
            lengthMode,
            objects: s.objs,
            expectMixedWarning: Boolean(s.mixed),
            expectBlockedRegex: s.block ?? null,
          });
        }
      }
    }

    // =========================================================================
    // 6. Epson LW-Z5000 24 mm continuous (TR=0)
    // =========================================================================
    server.fleet.epson.setMedia({ widthCode: 5, mediaType: 0 });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.epson.id);
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      for (const lengthMode of ['fixed', 'auto']) {
        await testLiveSample({
          consumable: 'epson_24_continuous',
          label: `epson-cont-${lengthMode}-inside`,
          printerId: server.printers.epson.id,
          adapter: 'epson_labelworks',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('b1', rRange(6, 18), rRange(3, 8), 10, 6)],
        });
        await testLiveSample({
          consumable: 'epson_24_continuous',
          label: `epson-cont-${lengthMode}-off-y`,
          printerId: server.printers.epson.id,
          adapter: 'epson_labelworks',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('b1', 10, hMm + 3, 10, 4)],
          expectBlockedRegex: /内容全部超出可打印区/,
        });
      }
    }

    // =========================================================================
    // 7. Brother PT 24 mm continuous, FLe 21x45 Flag (0x13), and 12 mm Tube (0x11)
    // =========================================================================
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.pt.id);
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      for (const lengthMode of ['fixed', 'auto']) {
        await testLiveSample({
          consumable: 'pt_24_continuous',
          label: `pt24-${lengthMode}-inside`,
          printerId: server.printers.pt.id,
          adapter: 'brother_raster',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('b1', rRange(6, 16), rRange(3, 8), 10, 6)],
        });
        await testLiveSample({
          consumable: 'pt_24_continuous',
          label: `pt24-${lengthMode}-in-cropped-device-margin`,
          printerId: server.printers.pt.id,
          adapter: 'brother_raster',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          marginsMm: { top: 0, right: 3, bottom: 0, left: 3 },
          objects: [mkBlock('b1', 0.2, 4, 1.0, 6)],
          expectBlockedRegex: /内容全部超出可打印区/,
        });
      }
    }
    // PT FLe 21x45 Flag (mediaType=0x13) — switch PT printer to 21 mm width & probe
    server.fleet.pt.setFrame({ widthMm: 21, lengthMm: 45, mediaType: 0x13 });
    {
      const ptFlagId = server.printers.pt.id;
      const upd = await server.apiJson(`/api/printers/${encodeURIComponent(ptFlagId)}`, {
        method: 'PUT',
        body: {
          name: 'PT-P950NW 黑白模拟机',
          manufacturer: 'Brother',
          model: 'PT-P950NW',
          location: '测试机位 C',
          adapter: 'brother_raster',
          endpoint: server.fleet.pt.endpoint,
          web_url: null,
          media_width_mm: 21,
          enabled: true,
        },
      });
      assert.equal(upd.ok, true, `update pt width failed: ${upd.status} ${JSON.stringify(upd.data)}`);
      const { caps, profile, settings } = await probeAndCaps(ptFlagId);
      const wMm =
        ((profile.max_length_dots + 2 * (profile.min_margin_dots || 0)) * 25.4) / profile.feed_dpi;
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      await testLiveSample({
        consumable: 'pt_flag_fle',
        label: 'pt-flag-inside',
        printerId: ptFlagId,
        adapter: 'brother_raster',
        caps,
        profile,
        settings,
        colorMode: 'monochrome',
        widthMm: wMm,
        heightMm: hMm,
        objects: [mkBlock('f1', rRange(6, 14), rRange(2, 6), 8, 6)],
      });
      await testLiveSample({
        consumable: 'pt_flag_fle',
        label: 'pt-flag-off-paper',
        printerId: ptFlagId,
        adapter: 'brother_raster',
        caps,
        profile,
        settings,
        colorMode: 'monochrome',
        widthMm: wMm,
        heightMm: hMm,
        objects: [mkBlock('f1', wMm + 4, 4, 6, 6)],
        expectBlockedRegex: /内容全部超出可打印区/,
      });
    }
    // PT 12 mm Heat-shrink tube 2:1 (mediaType=0x11)
    server.fleet.pt12.setFrame({ widthMm: 12, lengthMm: 0, mediaType: 0x11 });
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.pt12.id);
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      for (const lengthMode of ['fixed', 'auto']) {
        await testLiveSample({
          consumable: 'pt_tube_hs',
          label: `pt-tube-${lengthMode}-inside`,
          printerId: server.printers.pt12.id,
          adapter: 'brother_raster',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 45,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('t1', rRange(10, 20), 1.5, 10, 4)],
        });
        await testLiveSample({
          consumable: 'pt_tube_hs',
          label: `pt-tube-${lengthMode}-off-cross`,
          printerId: server.printers.pt12.id,
          adapter: 'brother_raster',
          caps,
          profile,
          settings,
          colorMode: 'monochrome',
          widthMm: 45,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('t1', 15, hMm + 2, 10, 4)],
          expectBlockedRegex: /内容全部超出可打印区/,
        });
      }
    }

    // =========================================================================
    // 8. Brother VC-500W 50 mm Full-Color CZ roll (including #FEFEFE allowed & #FFFFFF blocked!)
    // =========================================================================
    {
      const { caps, profile, settings } = await probeAndCaps(server.printers.vc.id);
      const hMm = (profile.printable_height_points * 25.4) / profile.head_dpi;
      for (const lengthMode of ['fixed', 'auto']) {
        await testLiveSample({
          consumable: 'vc500w_full_color',
          label: `vc-${lengthMode}-fefefe-allowed`,
          printerId: server.printers.vc.id,
          adapter: 'brother_vc500w',
          caps,
          profile,
          settings,
          colorMode: 'full_color',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('fe', 10, 10, 6, 6, '#FEFEFE')],
        });
        await testLiveSample({
          consumable: 'vc500w_full_color',
          label: `vc-${lengthMode}-ffffff-blocked`,
          printerId: server.printers.vc.id,
          adapter: 'brother_vc500w',
          caps,
          profile,
          settings,
          colorMode: 'full_color',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('wh', 10, 10, 6, 6, '#FFFFFF')],
          expectBlockedRegex: /标签没有内容/,
        });
        await testLiveSample({
          consumable: 'vc500w_full_color',
          label: `vc-${lengthMode}-crossing`,
          printerId: server.printers.vc.id,
          adapter: 'brother_vc500w',
          caps,
          profile,
          settings,
          colorMode: 'full_color',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('cr', 36, 10, 10, 10, '#2563EB')],
        });
        await testLiveSample({
          consumable: 'vc500w_full_color',
          label: `vc-${lengthMode}-mixed`,
          printerId: server.printers.vc.id,
          adapter: 'brother_vc500w',
          caps,
          profile,
          settings,
          colorMode: 'full_color',
          widthMm: 40,
          heightMm: hMm,
          lengthMode,
          objects: [mkBlock('ok', 10, 10, 8, 8, '#16A34A'), mkBlock('lost', -10, 10, 5, 5, '#DC2626')],
          expectMixedWarning: true,
        });
      }
    }

    // =========================================================================
    // 9. Cross-mode sweeping matrix in real Chromium:
    //    All 7 consumable shapes (continuous, fixed die-cut, round, oval, self-laminating,
    //    flag/tube, CD/DVD) × 3 color modes × 3 random placements (no-print, crossing, inside)
    //    × 2 auto-length states + mixed fully-clipped warning check
    // =========================================================================
    const matrixReport = await runCrossModeChromiumMatrix(session.page, SWEEP_SEED);

    stats.crossModeMatrixSamples = matrixReport.total;
    stats.crossModeAllowed = matrixReport.allowed;
    stats.crossModeBlocked = matrixReport.blocked;
    stats.crossModeMixedWarned = matrixReport.mixedWarned;

    console.log('[Sweep A] summary:', JSON.stringify(stats, null, 2));
    if (matrixReport.failures.length > 0) {
      console.log('[Sweep A] matrix failures:', JSON.stringify(matrixReport.failures.slice(0, 15), null, 2));
    }

    assert.equal(
      matrixReport.failures.length,
      0,
      `Cross-mode matrix failures: ${JSON.stringify(matrixReport.failures.slice(0, 5))}`,
    );
    assert.ok(stats.liveHardwareSamples >= 40, `expected >= 40 live hardware samples, got ${stats.liveHardwareSamples}`);
    assert.ok(stats.liveSubmittedAllowed >= 24, `expected >= 24 allowed live wire prints, got ${stats.liveSubmittedAllowed}`);
    assert.ok(stats.minWireDotsObserved > 0 && Number.isFinite(stats.minWireDotsObserved));
    assert.equal(matrixReport.total, 168, '7 shapes × 3 modes × 2 auto-length × 4 placements = 168 matrix samples');
    assert.equal(matrixReport.mixedWarned, 42, 'all 42 mixed samples must emit fully-clipped warning');
  });
});
