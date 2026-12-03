// R3c Suite 2 ("设置跟随" + 应修 #10 同步设备 + 应修 #5 PNG 摘要):
// Runs against a real isolated backend, loopback TCP/UDP printer simulators, and real headless Chromium.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { after, before, describe, it } from 'node:test';
import { createGateBrowserSession, loginToWorkspace, openUnifiedEditor } from './browser-harness.mjs';
import { startIsolatedServer } from './server-harness.mjs';
import {
  b64ToBytes,
  getSettingsFollowBundle,
  makeAsymmetricFDoc,
  orientWireToCanvas,
  parsePngIhdr,
  pollJobCompleted,
} from './settings-follow-harness.mjs';
import {
  bitmapDiff,
  bitmapInkStats,
  decodeBrotherPtWire,
  decodeBrotherQlWire,
  decodeEpsonWire,
  decodeVc500wWire,
  flipBitmapHorizontal,
  flipRgbHorizontal,
  rgbInkStats,
  stripLeadingBlankColumns,
} from './wire-decoders.mjs';

const PT24_WIRE = { printablePins: 320, rightMargin: 128, lineBytes: 70 };

describe('R3c 设置跟随与同步设备 (real isolated backend + loopback simulators + Chromium)', () => {
  let server;
  let session;
  let harnessPage;
  const capsByKey = {};

  before(async () => {
    server = await startIsolatedServer();
    session = await createGateBrowserSession({ headless: true });

    harnessPage = await session.context.newPage();
    await harnessPage.exposeFunction('__r3cApiFetch', async ({ url, method, adminToken, body }) => {
      const res = await fetch(url, {
        method,
        headers: {
          authorization: `Bearer ${adminToken}`,
          ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
        },
        body: body !== undefined ? JSON.stringify(body) : undefined,
      });
      const text = await res.text();
      let data = null;
      try {
        data = text ? JSON.parse(text) : null;
      } catch {
        data = { raw: text };
      }
      return { ok: res.ok, status: res.status, data };
    });
    await harnessPage.setContent('<div id="root"></div>');
    const bundle = await getSettingsFollowBundle();
    await harnessPage.addScriptTag({ type: 'module', content: bundle });
    await harnessPage.waitForFunction(() => Boolean(globalThis.__R3C_SETTINGS_FOLLOW__));

    for (const key of ['epson', 'pt', 'pt12', 'ql', 'vc', 'fbpl', 'tdrj']) {
      const res = await server.apiJson(
        `/api/printers/${encodeURIComponent(server.printers[key].id)}/print-capabilities`,
      );
      assert.equal(res.ok, true, `print-capabilities failed for ${key}: ${res.status}`);
      capsByKey[key] = res.data;
    }
  });

  after(async () => {
    if (harnessPage) await harnessPage.close().catch(() => {});
    if (session) await session.close();
    if (server) await server.close();
  });

  async function runAndWait(printerKey, doc, opts = {}) {
    const printer = server.printers[printerKey];
    const capabilities = opts.capabilities ?? capsByKey[printerKey];
    const res = await harnessPage.evaluate(
      (payload) => globalThis.__R3C_SETTINGS_FOLLOW__.runPreviewAndSubmit(payload),
      {
        origin: server.origin,
        adminToken: server.adminToken,
        printer,
        capabilities,
        doc,
        draftOverrides: opts.draftOverrides ?? {},
        submit: opts.submit !== false,
        decodeMode: opts.decodeMode ?? 'binary',
        decodeThreshold: opts.decodeThreshold ?? 140,
      },
    );
    if (opts.submit !== false) {
      assert.ok(res.jobId, `expected jobId for ${printerKey}`);
      await pollJobCompleted(server, res.jobId);
    }
    return res;
  }

  async function setQlRollKind(rollKind) {
    const id = server.printers.ql.id;
    const put = await server.apiJson(`/api/printers/${encodeURIComponent(id)}/roll-kind`, {
      method: 'PUT',
      body: { roll_media_kind: rollKind },
    });
    assert.equal(put.ok, true, `setQlRollKind(${rollKind}) failed: ${put.status}`);
    const caps = await server.apiJson(`/api/printers/${encodeURIComponent(id)}/print-capabilities`);
    assert.equal(caps.ok, true);
    return caps.data;
  }

  it('Blocker 3 Review Example: LW-Z5000 shadowed F (landscape & portrait) + live UI mirror sync', async () => {
    const { page } = session;
    session.setSection('login');
    await loginToWorkspace(page, server.origin, server.adminToken);
    session.setSection('blocker3-ui-sync');
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.epson.id,
      mode: 'monochrome',
    });

    // 1. Live UI bidirectional binding: Page Inspector <-> Print Dialog <-> /api/print/preview
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.keyboard.press('Escape');
    const pageMirror = page.locator('[data-testid="unified-page-mirror"]');
    await pageMirror.waitFor({ state: 'visible', timeout: 10_000 });
    assert.equal(await pageMirror.getAttribute('aria-checked'), 'false');

    await pageMirror.click();
    assert.equal(await pageMirror.getAttribute('aria-checked'), 'true');

    const previewPayloads = [];
    const onReq = (req) => {
      if (req.method() === 'POST' && req.url().includes('/api/print/preview')) {
        try {
          previewPayloads.push(JSON.parse(req.postData() || '{}'));
        } catch {
          // ignore
        }
      }
    };
    page.on('request', onReq);
    try {
      await page.click('[data-testid="topbar-print"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
      await page.waitForSelector('[data-testid="vendor-more-toggle"]', { timeout: 10_000 });
      await page.click('[data-testid="vendor-more-toggle"]');
      const dialogMirror = page.locator('[data-testid="vendor-mirror-toggle"]');
      await dialogMirror.waitFor({ state: 'visible', timeout: 10_000 });
      assert.equal(await dialogMirror.getAttribute('aria-checked'), 'true');
      await page.waitForFunction(
        () => !!document.querySelector('[data-testid="preview-page-counter"]')?.textContent?.includes('1 / 1'),
        null,
        { timeout: 15_000 },
      );
      assert.ok(previewPayloads.length >= 1, 'expected /api/print/preview request');
      assert.equal(previewPayloads[previewPayloads.length - 1]?.settings?.mirror, true);

      await dialogMirror.click();
      assert.equal(await dialogMirror.getAttribute('aria-checked'), 'false');
      await page.click('[data-testid="unified-print-close-btn"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });
      assert.equal(await pageMirror.getAttribute('aria-checked'), 'false');
    } finally {
      page.off('request', onReq);
    }

    // 2. Exact review example: LW-Z5000 shadowed 'F', landscape & portrait, mirror OFF vs ON
    for (const orientation of ['landscape', 'portrait']) {
      const base = { colorMode: 'monochrome', widthMm: 45, heightMm: 20.32, orientation, dpi: 300, withShadow: true };
      const runOff = await runAndWait('epson', makeAsymmetricFDoc({ ...base, mirrorOutput: false }), {
        draftOverrides: { pre_print_cut: true },
      });
      const wireOffRaw = decodeEpsonWire(server.fleet.epson.getLastJobBytes());
      const runOn = await runAndWait('epson', makeAsymmetricFDoc({ ...base, mirrorOutput: true }), {
        draftOverrides: { pre_print_cut: true },
      });
      const wireOnRaw = decodeEpsonWire(server.fleet.epson.getLastJobBytes());

      assert.equal(runOff.previewRequest.settings.mirror, false, `epson ${orientation} OFF preview`);
      assert.equal(runOff.submitRequest.settings.mirror, false, `epson ${orientation} OFF submit`);
      assert.equal(runOn.previewRequest.settings.mirror, true, `epson ${orientation} ON preview`);
      assert.equal(runOn.submitRequest.settings.mirror, true, `epson ${orientation} ON submit`);

      const stripOff = stripLeadingBlankColumns(
        wireOffRaw.bitmap,
        wireOffRaw.width,
        wireOffRaw.height,
        Math.max(0, wireOffRaw.width - runOff.preparedMeta.pageWidthPx),
      );
      const stripOn = stripLeadingBlankColumns(
        wireOnRaw.bitmap,
        wireOnRaw.width,
        wireOnRaw.height,
        Math.max(0, wireOnRaw.width - runOn.preparedMeta.pageWidthPx),
      );
      assert.equal(stripOff.padInk, 0);
      assert.equal(stripOn.padInk, 0);

      const wireOff = orientWireToCanvas(stripOff.bitmap, stripOff.width, stripOff.height, orientation, 'mono');
      const wireOn = orientWireToCanvas(stripOn.bitmap, stripOn.width, stripOn.height, orientation, 'mono');
      const prevOff = orientWireToCanvas(
        b64ToBytes(runOff.backendPreviewDecoded.bitmapBase64),
        runOff.backendPreviewDecoded.width,
        runOff.backendPreviewDecoded.height,
        orientation,
        'mono',
      );
      const prevOn = orientWireToCanvas(
        b64ToBytes(runOn.backendPreviewDecoded.bitmapBase64),
        runOn.backendPreviewDecoded.width,
        runOn.backendPreviewDecoded.height,
        orientation,
        'mono',
      );

      assert.equal(
        bitmapDiff(wireOn.bitmap, flipBitmapHorizontal(wireOff.bitmap, wireOff.width, wireOff.height)).diffPixels,
        0,
        `epson ${orientation}: wire(ON) must equal FlipX(wire(OFF)) pixel-for-pixel`,
      );
      assert.ok(bitmapDiff(wireOn.bitmap, wireOff.bitmap).diffPixels > 400);
      assert.equal(bitmapDiff(prevOff.bitmap, wireOff.bitmap).diffPixels, 0);
      assert.equal(bitmapDiff(prevOn.bitmap, wireOn.bitmap).diffPixels, 0);

      const statsOff = bitmapInkStats(wireOff.bitmap, wireOff.width, wireOff.height);
      const statsOn = bitmapInkStats(wireOn.bitmap, wireOn.width, wireOn.height);
      const cOff = bitmapInkStats(b64ToBytes(runOff.canvasDecoded.bitmapBase64), runOff.canvasDecoded.width, runOff.canvasDecoded.height);
      const cOn = bitmapInkStats(b64ToBytes(runOn.canvasDecoded.bitmapBase64), runOn.canvasDecoded.width, runOn.canvasDecoded.height);
      assert.ok(statsOff.leftHalfInk > statsOff.rightHalfInk * 2 && cOff.leftHalfInk > cOff.rightHalfInk * 2);
      assert.ok(statsOn.rightHalfInk > statsOn.leftHalfInk * 2 && cOn.rightHalfInk > cOn.leftHalfInk * 2);
      if (wireOn.width === runOn.canvasDecoded.width && wireOn.height === runOn.canvasDecoded.height) {
        assert.ok(bitmapDiff(wireOn.bitmap, b64ToBytes(runOn.canvasDecoded.bitmapBase64)).diffRatio < 0.005);
      }
    }
  });

  it('Settings-Follow Matrix: all audited page settings × PT/Epson/QL(mono+bicolor)/VC-500W × landscape & portrait', async () => {
    const orientations = ['landscape', 'portrait'];

    // --- A. mirror_output (OFF vs ON) across PT, QL bicolor, QL mono, VC-500W × 2 orientations ---
    for (const orientation of orientations) {
      // 1) Brother PT-P950NW (24 mm, hardware ESC i M bit 7)
      const ptBase = { colorMode: 'monochrome', widthMm: 45, heightMm: 22.58, orientation, dpi: 360 };
      const ptOff = await runAndWait('pt', makeAsymmetricFDoc({ ...ptBase, mirrorOutput: false }));
      const ptWOff = decodeBrotherPtWire(server.fleet.pt.getLastPageBytes(), PT24_WIRE);
      const ptOn = await runAndWait('pt', makeAsymmetricFDoc({ ...ptBase, mirrorOutput: true }));
      const ptWOn = decodeBrotherPtWire(server.fleet.pt.getLastPageBytes(), PT24_WIRE);
      assert.equal(ptOff.previewRequest.settings.mirror, false);
      assert.equal(ptOff.submitRequest.settings.mirror, false);
      assert.equal(ptWOff.hardwareMirror, false);
      assert.equal(ptOn.previewRequest.settings.mirror, true);
      assert.equal(ptOn.submitRequest.settings.mirror, true);
      assert.equal(ptWOn.hardwareMirror, true);
      const ptPOff = orientWireToCanvas(ptWOff.physicalBitmap, ptWOff.width, ptWOff.height, orientation, 'mono');
      const ptPOn = orientWireToCanvas(ptWOn.physicalBitmap, ptWOn.width, ptWOn.height, orientation, 'mono');
      assert.equal(bitmapDiff(ptPOn.bitmap, flipBitmapHorizontal(ptPOff.bitmap, ptPOff.width, ptPOff.height)).diffPixels, 0);
      const ptSOn = bitmapInkStats(ptPOn.bitmap, ptPOn.width, ptPOn.height);
      assert.ok(ptSOn.rightHalfInk > ptSOn.leftHalfInk * 2, `pt ${orientation} ON ink on right`);

      // 2) Brother QL-820NWB bicolor (black + red software mirror)
      const qlBiCaps = await setQlRollKind('dk_2251_bicolor');
      const qlBiBase = { colorMode: 'bicolor_black_red', widthMm: 70, heightMm: 58.93, orientation, dpi: 300, withRedAccent: true };
      const qlBiOff = await runAndWait('ql', makeAsymmetricFDoc({ ...qlBiBase, mirrorOutput: false }), { capabilities: qlBiCaps, decodeMode: 'bicolor' });
      const qlBiWOff = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes());
      const qlBiOn = await runAndWait('ql', makeAsymmetricFDoc({ ...qlBiBase, mirrorOutput: true }), { capabilities: qlBiCaps, decodeMode: 'bicolor' });
      const qlBiWOn = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes());
      assert.equal(qlBiOff.previewRequest.settings.mirror, false);
      assert.equal(qlBiOn.previewRequest.settings.mirror, true);
      assert.equal(qlBiOn.submitRequest.settings.mirror, true);
      assert.equal(qlBiWOn.twoColor, true);
      const bkOff = orientWireToCanvas(qlBiWOff.blackBitmap, qlBiWOff.width, qlBiWOff.height, orientation, 'ql_bicolor');
      const bkOn = orientWireToCanvas(qlBiWOn.blackBitmap, qlBiWOn.width, qlBiWOn.height, orientation, 'ql_bicolor');
      const rdOff = orientWireToCanvas(qlBiWOff.redBitmap, qlBiWOff.width, qlBiWOff.height, orientation, 'ql_bicolor');
      const rdOn = orientWireToCanvas(qlBiWOn.redBitmap, qlBiWOn.width, qlBiWOn.height, orientation, 'ql_bicolor');
      assert.equal(bitmapDiff(bkOn.bitmap, flipBitmapHorizontal(bkOff.bitmap, bkOff.width, bkOff.height)).diffPixels, 0);
      assert.equal(bitmapDiff(rdOn.bitmap, flipBitmapHorizontal(rdOff.bitmap, rdOff.width, rdOff.height)).diffPixels, 0);
      assert.ok(bitmapInkStats(rdOn.bitmap, rdOn.width, rdOn.height).rightHalfInk > bitmapInkStats(rdOn.bitmap, rdOn.width, rdOn.height).leftHalfInk * 2);

      // 3) Brother QL-820NWB monochrome
      const qlMonoCaps = await setQlRollKind('dk_2205_mono');
      const qlMBase = { colorMode: 'monochrome', widthMm: 70, heightMm: 58.93, orientation, dpi: 300 };
      const qlMOff = await runAndWait('ql', makeAsymmetricFDoc({ ...qlMBase, mirrorOutput: false }), { capabilities: qlMonoCaps });
      const qlMWOff = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes());
      const qlMOn = await runAndWait('ql', makeAsymmetricFDoc({ ...qlMBase, mirrorOutput: true }), { capabilities: qlMonoCaps });
      const qlMWOn = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes());
      assert.equal(qlMOff.previewRequest.settings.mirror, false);
      assert.equal(qlMOn.previewRequest.settings.mirror, true);
      const mOff = orientWireToCanvas(qlMWOff.blackBitmap, qlMWOff.width, qlMWOff.height, orientation, 'mono');
      const mOn = orientWireToCanvas(qlMWOn.blackBitmap, qlMWOn.width, qlMWOn.height, orientation, 'mono');
      assert.equal(bitmapDiff(mOn.bitmap, flipBitmapHorizontal(mOff.bitmap, mOff.width, mOff.height)).diffPixels, 0);

      // 4) Brother VC-500W (frontend bitmap mirror, NO backend mirror flag)
      const vcBase = { colorMode: 'full_color', widthMm: 60, heightMm: 50, orientation, dpi: 320, withRedAccent: true };
      await runAndWait('vc', makeAsymmetricFDoc({ ...vcBase, mirrorOutput: false }), { decodeMode: 'rgb' });
      const vcWOff = decodeVc500wWire(server.fleet.vc.getLastPrintJob());
      const vcOn = await runAndWait('vc', makeAsymmetricFDoc({ ...vcBase, mirrorOutput: true }), { decodeMode: 'rgb' });
      const vcWOn = decodeVc500wWire(server.fleet.vc.getLastPrintJob());
      assert.equal(vcOn.effective.backendMirror, false);
      assert.equal(vcOn.effective.bitmapMirror, true);
      assert.equal(vcOn.previewRequest.settings.mirror, undefined);
      const vcCOff = orientWireToCanvas(vcWOff.rgb, vcWOff.width, vcWOff.height, orientation, 'vc500w');
      const vcCOn = orientWireToCanvas(vcWOn.rgb, vcWOn.width, vcWOn.height, orientation, 'vc500w');
      const vcSOff = rgbInkStats(vcCOff.rgb, vcCOff.width, vcCOff.height);
      const vcSOn = rgbInkStats(vcCOn.rgb, vcCOn.width, vcCOn.height);
      assert.ok(vcSOff.leftHalfInk > vcSOff.rightHalfInk * 2 && vcSOn.rightHalfInk > vcSOn.leftHalfInk * 2);
      const vcFlip = flipRgbHorizontal(vcCOff.rgb, vcCOff.width, vcCOff.height);
      let vcDiff = 0;
      for (let i = 0; i < vcCOn.rgb.length; i += 3) {
        if (Math.abs(vcCOn.rgb[i] - vcFlip[i]) > 18 || Math.abs(vcCOn.rgb[i + 1] - vcFlip[i + 1]) > 18 || Math.abs(vcCOn.rgb[i + 2] - vcFlip[i + 2]) > 18) {
          vcDiff += 1;
        }
      }
      assert.ok(vcDiff / (vcCOn.width * vcCOn.height) < 0.005, `vc ${orientation} RGB mirror diff=${vcDiff}`);
    }

    // --- B. margins_mm (3mm vs 10mm) × PT & QL mono × 2 orientations ---
    const qlMonoCaps = await setQlRollKind('dk_2205_mono');
    for (const orientation of orientations) {
      for (const spec of [
        { key: 'pt', caps: capsByKey.pt, w: 60, h: 22.58, dpi: 360, decode: (b) => decodeBrotherPtWire(b, PT24_WIRE) },
        { key: 'ql', caps: qlMonoCaps, w: 70, h: 58.93, dpi: 300, decode: (b) => decodeBrotherQlWire(b) },
      ]) {
        const narrow = await runAndWait(spec.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: spec.w, heightMm: spec.h, orientation, dpi: spec.dpi, marginMm: 3 }), { capabilities: spec.caps });
        const wN = spec.decode(server.fleet[spec.key].getLastPageBytes());
        const wide = await runAndWait(spec.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: spec.w, heightMm: spec.h, orientation, dpi: spec.dpi, marginMm: 10 }), { capabilities: spec.caps });
        const wW = spec.decode(server.fleet[spec.key].getLastPageBytes());
        assert.ok(wide.previewRequest.settings.margin_mm > narrow.previewRequest.settings.margin_mm);
        assert.ok(wW.marginDots > wN.marginDots, `${spec.key} ${orientation} marginDots ${wN.marginDots} -> ${wW.marginDots}`);
      }
    }

    // --- C. length_mode (fixed 75mm vs auto) × Epson, PT, QL mono, VC-500W × 2 orientations ---
    for (const orientation of orientations) {
      const targets = [
        { key: 'epson', mode: 'monochrome', w: 75, h: 20.32, dpi: 300, caps: capsByKey.epson, getLen: () => decodeEpsonWire(server.fleet.epson.getLastJobBytes()).width },
        { key: 'pt', mode: 'monochrome', w: 75, h: 22.58, dpi: 360, caps: capsByKey.pt, getLen: () => decodeBrotherPtWire(server.fleet.pt.getLastPageBytes(), PT24_WIRE).width },
        { key: 'ql', mode: 'monochrome', w: 75, h: 58.93, dpi: 300, caps: qlMonoCaps, getLen: () => decodeBrotherQlWire(server.fleet.ql.getLastPageBytes()).width },
        { key: 'vc', mode: 'full_color', w: 75, h: 50, dpi: 320, caps: capsByKey.vc, getLen: () => decodeVc500wWire(server.fleet.vc.getLastPrintJob()).height },
      ];
      for (const t of targets) {
        const opts = { capabilities: t.caps, draftOverrides: t.key === 'epson' ? { pre_print_cut: true } : {}, decodeMode: t.mode === 'full_color' ? 'rgb' : 'binary' };
        await runAndWait(t.key, makeAsymmetricFDoc({ colorMode: t.mode, widthMm: t.w, heightMm: t.h, orientation, dpi: t.dpi, lengthMode: 'fixed' }), opts);
        const fixedLen = t.getLen();
        await runAndWait(t.key, makeAsymmetricFDoc({ colorMode: t.mode, widthMm: t.w, heightMm: t.h, orientation, dpi: t.dpi, lengthMode: 'auto' }), opts);
        const autoLen = t.getLen();
        assert.ok(autoLen < fixedLen * 0.8, `${t.key} ${orientation}: auto (${autoLen}) < 0.8 * fixed (${fixedLen})`);
      }
    }

    // --- D. image_settings.invert, page_frame, cut_lines × Epson, PT, QL mono × 2 orientations ---
    for (const orientation of orientations) {
      const monoSpecs = [
        { key: 'epson', w: 45, h: 20.32, dpi: 300, caps: capsByKey.epson, getBm: () => decodeEpsonWire(server.fleet.epson.getLastJobBytes()) },
        { key: 'pt', w: 45, h: 22.58, dpi: 360, caps: capsByKey.pt, getBm: () => { const d = decodeBrotherPtWire(server.fleet.pt.getLastPageBytes(), PT24_WIRE); return { bitmap: d.physicalBitmap, width: d.width, height: d.height }; } },
        { key: 'ql', w: 60, h: 58.93, dpi: 300, caps: qlMonoCaps, getBm: () => { const d = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes()); return { bitmap: d.blackBitmap, width: d.width, height: d.height }; } },
      ];
      for (const s of monoSpecs) {
        const ov = s.key === 'epson' ? { pre_print_cut: true } : {};
        await runAndWait(s.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: s.w, heightMm: s.h, orientation, dpi: s.dpi, invert: false }), { capabilities: s.caps, draftOverrides: ov });
        const norm = s.getBm();
        const normSt = bitmapInkStats(norm.bitmap, norm.width, norm.height);

        await runAndWait(s.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: s.w, heightMm: s.h, orientation, dpi: s.dpi, invert: true }), { capabilities: s.caps, draftOverrides: ov });
        const inv = s.getBm();
        const invSt = bitmapInkStats(inv.bitmap, inv.width, inv.height);
        assert.ok(normSt.inkCount / normSt.totalPixels < 0.35 && invSt.inkCount / invSt.totalPixels > 0.65, `${s.key} ${orientation} invert`);

        await runAndWait(s.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: s.w, heightMm: s.h, orientation, dpi: s.dpi, pageFrame: { frame_id: 'single', primary_color: '#000000', secondary_color: '#000000', inset_mm: 1, stroke_scale: 1.5 } }), { capabilities: s.caps, draftOverrides: ov });
        const fr = s.getBm();
        const frO = orientWireToCanvas(fr.bitmap, fr.width, fr.height, orientation, 'mono');
        const baseO = orientWireToCanvas(norm.bitmap, norm.width, norm.height, orientation, 'mono');
        const frSt = bitmapInkStats(frO.bitmap, frO.width, frO.height);
        const baseSt = bitmapInkStats(baseO.bitmap, baseO.width, baseO.height);
        assert.ok(
          frSt.inkCount > baseSt.inkCount + 200 && frSt.rightHalfInk > baseSt.rightHalfInk + 100,
          `${s.key} ${orientation} page_frame (ink ${baseSt.inkCount}->${frSt.inkCount}, right ${baseSt.rightHalfInk}->${frSt.rightHalfInk})`,
        );

        const isP = orientation === 'portrait';
        const docW = isP ? s.h : s.w;
        const docH = isP ? s.w : s.h;
        const cl = { id: 'cl-1', shape: 'rectangle', x_mm: Number((docW * 0.68).toFixed(2)), y_mm: Number((docH * 0.2).toFixed(2)), width_mm: Number((docW * 0.22).toFixed(2)), height_mm: Number((docH * 0.55).toFixed(2)), printable: true };
        await runAndWait(s.key, makeAsymmetricFDoc({ colorMode: 'monochrome', widthMm: s.w, heightMm: s.h, orientation, dpi: s.dpi, cutLines: [cl] }), { capabilities: s.caps, draftOverrides: ov });
        const cutO = orientWireToCanvas(s.getBm().bitmap, s.getBm().width, s.getBm().height, orientation, 'mono');
        assert.ok(bitmapInkStats(cutO.bitmap, cutO.width, cutO.height).rightHalfInk > baseSt.rightHalfInk + 80, `${s.key} ${orientation} cut_lines`);
      }
    }

    // --- E. background color (QL bicolor red + VC-500W blue) & VC-500W print_prefs × 2 orientations ---
    const qlBiCaps = await setQlRollKind('dk_2251_bicolor');
    for (const orientation of orientations) {
      await runAndWait('ql', makeAsymmetricFDoc({ colorMode: 'bicolor_black_red', widthMm: 60, heightMm: 58.93, orientation, dpi: 300, background: { kind: 'color', color: '#D62828' } }), { capabilities: qlBiCaps, decodeMode: 'bicolor' });
      const qlRed = decodeBrotherQlWire(server.fleet.ql.getLastPageBytes());
      const rSt = bitmapInkStats(qlRed.redBitmap, qlRed.width, qlRed.height);
      assert.ok(rSt.inkCount / rSt.totalPixels > 0.4, `ql_bicolor ${orientation} red bg`);

      const vcRun = await runAndWait('vc', makeAsymmetricFDoc({ colorMode: 'full_color', widthMm: 60, heightMm: 50, orientation, dpi: 320, background: { kind: 'color', color: '#2563EB' }, printPrefs: { mode: 'color', brightness: 2, color_balance: [1, 0, -1], cut_mode: 'half' } }), { decodeMode: 'rgb' });
      const vcW = decodeVc500wWire(server.fleet.vc.getLastPrintJob());
      assert.equal(vcRun.previewRequest.settings.mode, 'standard');
      assert.equal(vcRun.previewRequest.settings.half_cut, true);
      assert.equal(vcRun.submitRequest.settings.brightness, 2);
      assert.equal(vcW.mode, 'color');
      assert.equal(vcW.cutmode, 'half');
      assert.equal(vcW.brightness, '0.33');
      const vcBg = rgbInkStats(vcW.rgb, vcW.width, vcW.height);
      assert.ok(vcBg.blueDominantCount / vcBg.totalPixels > 0.4, `vc ${orientation} blue bg`);
    }

    // --- F. rotate_180 (Print-Dialog-only setting on FBPL / TD-RJ, omitted on unsupported devices) ---
    const rot = await harnessPage.evaluate(
      ({ fbplCaps, epsonCaps, doc }) => {
        const api = globalThis.__R3C_SETTINGS_FOLLOW__;
        return {
          fbplOn: api.resolveEffectivePrintSettings({ doc, draft: { rotate_180: true }, capabilities: fbplCaps }).rotate180,
          fbplOff: api.resolveEffectivePrintSettings({ doc, draft: { rotate_180: false }, capabilities: fbplCaps }).rotate180,
          epsonOn: api.resolveEffectivePrintSettings({ doc, draft: { rotate_180: true }, capabilities: epsonCaps }).rotate180,
          fbplPayload: api.serializeSettingsForBackend(
            { ...api.buildInitialDraftSettings(null, fbplCaps, doc), rotate_180: true },
            null,
            fbplCaps,
            doc,
          ),
        };
      },
      { fbplCaps: capsByKey.fbpl, epsonCaps: capsByKey.epson, doc: makeAsymmetricFDoc() },
    );
    assert.equal(rot.fbplOn, true);
    assert.equal(rot.fbplOff, false);
    assert.equal(rot.epsonOn, false);
    assert.equal(rot.fbplPayload.rotate_180, true);
  });

  it('Should-fix #10: registered width conflict offers 同步设备 in Print Dialog & Status Bar and restores preview/print', async () => {
    const { page } = session;
    session.setSection('should-fix-10-sync');

    server.fleet.epson.setMedia({ widthCode: 3 }); // 12 mm loaded while DB has 24 mm
    try {
      const probeRes = await server.apiJson(`/api/printers/${encodeURIComponent(server.printers.epson.id)}/probe`, { method: 'POST' });
      assert.equal(probeRes.ok, true);
      assert.equal(probeRes.data.media_width_mm, 24);

      // Hard-reload the web shell so cached overview/capabilities pick up the newly probed 12 mm tape (DB still 24 mm)
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.waitForSelector('#workspace:not([hidden])', { timeout: 15_000 });
      await openUnifiedEditor(page, server.origin, { printer: server.printers.epson.id, mode: 'monochrome' });
      await page.click('[data-testid="ribbon-tab-insert"]');
      await page.click('[data-testid="ribbon-insert-text"]');
      await page.keyboard.press('Escape');

      const syncPaperBtn = page.locator('[data-testid="unified-page-sync-paper"]');
      if (await syncPaperBtn.isVisible().catch(() => false)) {
        await syncPaperBtn.click();
        await page.waitForTimeout(250);
      }

      await page.click('[data-testid="topbar-print"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
      const diagSyncBtn = page.locator('[data-testid="uprint-sync-registered-width-btn"]');
      await diagSyncBtn.waitFor({ state: 'visible', timeout: 10_000 });
      assert.equal((await diagSyncBtn.textContent())?.trim(), '同步设备');

      const matchLoadedBtn = page.locator('[data-testid="uprint-match-loaded-media"]');
      if (await matchLoadedBtn.isVisible().catch(() => false)) {
        await matchLoadedBtn.click();
        await page.waitForTimeout(300);
      }
      await page.waitForFunction(
        () => !document.querySelector('[data-testid="preview-loading"]'),
        null,
        { timeout: 10_000 },
      );
      await page.waitForTimeout(400);
      const beforeSync = await page.evaluate(() => ({
        err: document.querySelector('[data-testid="preview-error"]')?.textContent?.trim() || null,
        hasErrSync: Boolean(document.querySelector('[data-testid="preview-error-sync-device-btn"]')),
        mismatch: document.querySelector('[data-testid="uprint-media-mismatch-prompt"]')?.textContent?.trim() || null,
        counter: document.querySelector('[data-testid="preview-page-counter"]')?.textContent?.trim() || null,
        diag: document.querySelector('[data-testid="preview-diagnostics"]')?.textContent?.trim() || null,
        submitDisabled: Boolean(document.querySelector('[data-testid="uprint-submit-btn"]')?.disabled),
      }));
      assert.equal(beforeSync.submitDisabled, true, `Expected disabled submit before sync: ${JSON.stringify(beforeSync)}`);
      assert.ok(
        beforeSync.diag?.includes('装载与登记带宽不符') && beforeSync.diag?.includes('同步设备'),
        `Expected registered width diagnostic with 同步设备 before sync: ${JSON.stringify(beforeSync)}`,
      );
      if (beforeSync.err) {
        assert.equal(beforeSync.hasErrSync, true, `Expected preview-error-sync-device-btn for error: ${JSON.stringify(beforeSync)}`);
      } else {
        assert.equal(beforeSync.counter, '共 0 张', `Expected 0 preview pages before sync: ${JSON.stringify(beforeSync)}`);
      }

      // Click 同步设备 -> wait for sync + caps refresh + preview recovery!
      await diagSyncBtn.click();
      await page.waitForFunction(
        () =>
          Boolean(document.querySelector('[data-testid="preview-page-counter"]')?.textContent?.includes('1 / 1')) &&
          !document.querySelector('[data-testid="uprint-sync-registered-width-btn"]') &&
          !document.querySelector('[data-testid="preview-error-sync-device-btn"]') &&
          document.querySelector('[data-testid="uprint-submit-btn"]')?.disabled === false,
        null,
        { timeout: 15_000 },
      );

      const listAfter12 = await server.apiJson('/api/printers');
      const updated = (Array.isArray(listAfter12.data) ? listAfter12.data : []).find(
        (p) => p.id === server.printers.epson.id,
      );
      assert.equal(updated?.media_width_mm, 12);
      await page.click('[data-testid="unified-print-close-btn"]');

      // Switch simulator back to 24 mm -> hard-reload shell -> Status Bar Issue Drawer must also recover via 同步设备!
      server.fleet.epson.setMedia({ widthCode: 5 });
      await server.apiJson(`/api/printers/${encodeURIComponent(server.printers.epson.id)}/probe`, { method: 'POST' });
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.waitForSelector('#workspace:not([hidden])', { timeout: 15_000 });
      await openUnifiedEditor(page, server.origin, { printer: server.printers.epson.id, mode: 'monochrome' });
      const trigger = page.locator('[data-testid="status-bar-issues-trigger"]');
      await trigger.waitFor({ state: 'visible', timeout: 10_000 });
      await trigger.click();
      const drawerSyncBtn = page.locator('[data-testid="status-bar-issue-action-sync-device"]');
      await drawerSyncBtn.waitFor({ state: 'visible', timeout: 10_000 });
      await drawerSyncBtn.click();
      await page.waitForFunction(
        async ({ url, token, id }) => {
          const r = await fetch(url, { headers: { authorization: `Bearer ${token}` } });
          const list = await r.json();
          return Array.isArray(list) && list.find((p) => p.id === id)?.media_width_mm === 24;
        },
        { url: `${server.origin}/api/printers`, token: server.adminToken, id: server.printers.epson.id },
        { timeout: 15_000 },
      );
    } finally {
      if (await page.locator('[data-testid="unified-print-close-btn"]').isVisible().catch(() => false)) {
        await page.click('[data-testid="unified-print-close-btn"]').catch(() => {});
      }
      server.fleet.epson.setMedia({ widthCode: 5 });
      await server.apiJson(`/api/printers/${encodeURIComponent(server.printers.epson.id)}/probe`, { method: 'POST' });
    }
  });

  it('Should-fix #5: Export Dialog PNG pixel summary matches actual downloaded PNG IHDR (auto/fixed × device-res ON/OFF)', async () => {
    const { page } = session;
    session.setSection('should-fix-5-export-summary');

    await openUnifiedEditor(page, server.origin, { printer: server.printers.pt12.id, mode: 'monochrome' });
    await page.keyboard.press('Escape');
    const syncPt12 = page.locator('[data-testid="unified-page-sync-paper"]');
    if (await syncPt12.isVisible().catch(() => false)) {
      await syncPt12.click();
      await page.waitForTimeout(200);
    }
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.keyboard.press('Escape');

    for (const autoLength of [true, false]) {
      const autoToggle = page.locator('[data-testid="unified-page-auto-length"]');
      await autoToggle.waitFor({ state: 'visible', timeout: 10_000 });
      if (((await autoToggle.getAttribute('aria-checked')) === 'true') !== autoLength) {
        await autoToggle.click();
        await page.waitForTimeout(150);
      }

      for (const deviceRes of [true, false]) {
        await page.click('[data-testid="ribbon-tab-file"]');
        await page.click('[data-testid="ribbon-file-export"]');
        await page.click('[data-testid="ribbon-file-export-png"]');
        await page.waitForSelector('[data-testid="unified-export-dialog"]', { timeout: 10_000 });

        const devToggle = page.locator('[data-testid="export-toggle-device-res"]');
        await devToggle.waitFor({ state: 'visible', timeout: 5_000 });
        if (((await devToggle.getAttribute('aria-checked')) === 'true') !== deviceRes) {
          await devToggle.click();
          await page.waitForTimeout(100);
        }

        const dialogDiag = await page.evaluate(() => ({
          size: document.querySelector('[data-testid="export-size-summary"]')?.textContent?.trim() || null,
          px: document.querySelector('[data-testid="export-pixel-summary"]')?.textContent?.trim() || null,
          pngSel: document.querySelector('[data-testid="export-format-png"]')?.getAttribute('aria-selected'),
          devRes: document.querySelector('[data-testid="export-toggle-device-res"]')?.getAttribute('aria-checked'),
        }));
        const summaryText = dialogDiag.px || '';
        const match = summaryText.match(/(\d+)\s*[×x]\s*(\d+)\s*px/i);
        assert.ok(match, `auto=${autoLength} devRes=${deviceRes}: expected W × H px summary, got ${JSON.stringify(dialogDiag)}`);

        const [download] = await Promise.all([
          page.waitForEvent('download', { timeout: 15_000 }),
          page.click('[data-testid="export-confirm-btn"]'),
        ]);
        const dlPath = await download.path();
        assert.ok(dlPath);
        const ihdr = parsePngIhdr(readFileSync(dlPath));
        assert.equal(ihdr.width, Number(match[1]), `auto=${autoLength} devRes=${deviceRes} width`);
        assert.equal(ihdr.height, Number(match[2]), `auto=${autoLength} devRes=${deviceRes} height`);

        if (await page.locator('[data-testid="unified-export-dialog"]').isVisible().catch(() => false)) {
          await page.keyboard.press('Escape');
          await page.waitForSelector('[data-testid="unified-export-dialog"]', { state: 'detached', timeout: 5_000 });
        }
      }
    }
  });
});
