// Gate G1-paper-sync: End-to-end verification of device/supply printable-height paper sync,
// preview & print job completion across all simulated native printer families (including
// real-hardware regression cases Epson LW-Z5000 24mm -> 20.32mm and Brother PT-P950NW 12mm -> 10.58mm),
// retired rollback URL handling, and non-pristine protection + 1-step undo.
import assert from 'node:assert/strict';
import { openUnifiedEditor } from './browser-harness.mjs';

function extractJobList(data) {
  if (Array.isArray(data)) return data;
  if (Array.isArray(data?.items)) return data.items;
  if (Array.isArray(data?.jobs)) return data.jobs;
  return [];
}

async function pollJobCompleted(server, jobId, timeoutMs = 15_000) {
  const deadline = Date.now() + timeoutMs;
  let lastStatus = 'unknown';
  let lastError = null;
  while (Date.now() < deadline) {
    const res = await server.apiJson('/api/jobs?limit=50');
    const list = res.ok ? extractJobList(res.data) : [];
    const found = list.find((j) => j.id === jobId);
    if (found) {
      lastStatus = found.status;
      lastError = found.last_error || found.detail || null;
      if (found.status === 'completed') return found;
      if (found.status === 'failed' || found.status === 'needs_review' || found.status === 'cancelled') {
        throw new Error(`Job ${jobId} ended in ${found.status}: ${lastError || 'no detail'}`);
      }
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for job ${jobId} to complete (last=${lastStatus}, err=${lastError})`);
}

async function readUnifiedPaperState(page) {
  const widthMm = Number(await page.locator('[data-testid="unified-page-width"]').inputValue());
  const heightMm = Number(await page.locator('[data-testid="unified-page-height"]').inputValue());
  const dpiVisible = (await page.locator('[data-testid="unified-page-dpi"]').count()) > 0;
  const allMarginLoc = page.locator('[data-testid="unified-page-margin-all"]');
  let marginV = null;
  let marginH = null;
  if ((await allMarginLoc.count()) > 0) {
    const v = Number(await allMarginLoc.inputValue());
    marginV = v;
    marginH = v;
  } else {
    marginV = Number(await page.locator('[data-testid="unified-page-margin-top"]').inputValue());
    marginH = Number(await page.locator('[data-testid="unified-page-margin-left"]').inputValue());
  }
  const pixelsVisible = (await page.locator('[data-testid="status-bar-pixels"]').count()) > 0;
  const sizeText = (await page.locator('[data-testid="status-bar-size"]').textContent())?.trim() || '';
  const mismatchVisible = await page.locator('[data-testid="status-bar-paper-mismatch"]').isVisible().catch(() => false);
  return {
    widthMm,
    heightMm,
    dpiVisible,
    marginV,
    marginH,
    pixelsVisible,
    sizeText,
    mismatchVisible,
  };
}

export async function runDevicePaperSyncGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G1-paper-sync');
  const checks = [];
  const parityRows = [];

  try {
    // 1. End-to-end "new -> select device -> insert text -> preview succeeds -> submit completes"
    //    across all simulated native devices, including real-hardware regression cases where
    //    nominal tape width > printable height (Epson LW 24mm -> 20.32mm, PT 12mm -> 10.58mm).
    const deviceMatrix = [
      {
        key: 'epson',
        label: 'Epson LW-Z5000 (24mm -> 20.32mm)',
        expectedHeightMm: 20.32,
        expectedHeightPx: 240,
        expectedDpi: 300,
        compareLegacy: true,
      },
      {
        key: 'pt12',
        label: 'Brother PT-P950NW (12mm -> 10.58mm)',
        expectedHeightMm: (150 * 25.4) / 360,
        expectedHeightPx: 150,
        expectedDpi: 360,
        compareLegacy: true,
      },
      {
        key: 'pt',
        label: 'Brother PT-P950NW (24mm -> 22.58mm)',
        expectedHeightMm: (320 * 25.4) / 360,
        expectedHeightPx: 320,
        expectedDpi: 360,
        compareLegacy: true,
      },
      {
        key: 'ql',
        label: 'Brother QL-820NWB (62mm bicolor)',
        expectedHeightMm: 62,
        expectedHeightPx: null,
        expectedDpi: 300,
        compareLegacy: false,
      },
      {
        key: 'ql2',
        label: 'Brother QL-2150NWB (62mm -> 59.01mm)',
        expectedHeightMm: (697 * 25.4) / 300,
        expectedHeightPx: 697,
        expectedDpi: 300,
        compareLegacy: true,
      },
      {
        key: 'tdrj',
        label: 'Brother TD-4550DNWB (58mm)',
        expectedHeightMm: null,
        expectedHeightPx: null,
        expectedDpi: 300,
        compareLegacy: true,
      },
      {
        key: 'fbpl',
        label: 'Brother TD-4420TN (upright FBPL)',
        expectedWidthMm: 60,
        expectedHeightMm: 40,
        expectedHeightPx: 320,
        expectedDpi: 203,
        compareLegacy: false,
      },
      {
        key: 'vc',
        label: 'Brother VC-500W (50mm full_color)',
        expectedHeightMm: 50,
        expectedHeightPx: null,
        expectedDpi: 320,
        compareLegacy: false,
      },
    ];

    for (const item of deviceMatrix) {
      const printer = server.printers[item.key];
      assert.ok(printer, `Missing simulated printer ${item.key}`);

      const jobsBeforeRes = await server.apiJson('/api/jobs?limit=50');
      const existingJobIds = new Set(extractJobList(jobsBeforeRes.data).map((j) => j.id));

      await openUnifiedEditor(page, server.origin, {
        printer: printer.id,
        new: '1',
      });
      await page.waitForTimeout(350);

      const state = await readUnifiedPaperState(page);
      assert.equal(
        state.mismatchVisible,
        false,
        `${item.label}: fresh synced blank canvas must not show paper mismatch`,
      );
      if (item.expectedWidthMm !== undefined && item.expectedWidthMm !== null) {
        assert.ok(
          Math.abs(state.widthMm - item.expectedWidthMm) < 0.05,
          `${item.label}: expected synced width ~${item.expectedWidthMm.toFixed(2)} mm, got ${state.widthMm}`,
        );
      }
      if (item.expectedHeightMm !== null) {
        assert.ok(
          Math.abs(state.heightMm - item.expectedHeightMm) < 0.05,
          `${item.label}: expected synced height ~${item.expectedHeightMm.toFixed(2)} mm, got ${state.heightMm}`,
        );
      }
      assert.equal(state.dpiVisible, false, `${item.label}: DPI input must be hidden when bound to a device`);
      assert.equal(state.pixelsVisible, false, `${item.label}: status bar must hide pixel dimensions`);

      // Insert text object, open print dialog, wait for preview image & zero errors, then submit.
      await page.click('[data-testid="ribbon-tab-insert"]');
      await page.click('[data-testid="ribbon-insert-text"]');
      await page.waitForTimeout(150);

      await page.click('[data-testid="topbar-print"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
      await page.waitForSelector('[data-testid="unified-preview-image"]', { timeout: 15_000 });

      const previewErrCount = await page.locator('[data-testid="preview-error"]').count();
      assert.equal(previewErrCount, 0, `${item.label}: print preview must succeed without error`);

      const diagLoc = page.locator('[data-testid="preview-diagnostics"]');
      const diagText = (await diagLoc.count()) > 0 ? ((await diagLoc.textContent()) || '') : '';
      assert.equal(
        diagText.includes('宽度') && diagText.includes('不一致'),
        false,
        `${item.label}: synced canvas must not trigger false width-mismatch diagnostic (${diagText})`,
      );

      const submitBtn = page.locator('[data-testid="uprint-submit-btn"]');
      await page.waitForFunction(
        () => {
          const btn = document.querySelector('[data-testid="uprint-submit-btn"]');
          return Boolean(btn && !btn.disabled);
        },
        null,
        { timeout: 10_000 },
      );
      await submitBtn.click();

      // Wait for new job to be created & completed on the backend worker.
      let createdJobId = null;
      // Generous bound: export plus submit can take several seconds on a loaded machine.
      const findDeadline = Date.now() + 30_000;
      while (Date.now() < findDeadline && !createdJobId) {
        const res = await server.apiJson('/api/jobs?limit=50');
        const list = res.ok ? extractJobList(res.data) : [];
        const added = list.find((j) => !existingJobIds.has(j.id) && j.printer_id === printer.id);
        if (added) createdJobId = added.id;
        if (!createdJobId) await new Promise((r) => setTimeout(r, 120));
      }
      if (!createdJobId) {
        const errLoc = page.locator('[data-testid="unified-print-action-error"]');
        const actionErr = (await errLoc.count()) > 0 ? ((await errLoc.textContent()) || '') : '';
        throw new Error(`${item.label}: clicking submit did not create a backend print job (actionError="${actionErr.trim()}")`);
      }
      const completed = await pollJobCompleted(server, createdJobId, 15_000);

      // Ensure print dialog is closed before next iteration.
      if (await page.locator('[data-testid="unified-print-dialog"]').isVisible().catch(() => false)) {
        await page.click('[data-testid="unified-print-close-btn"]');
        await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });
      }

      checks.push({
        name: `${item.label}: sync -> text -> preview -> submit completed`,
        status: 'passed',
        evidence: `canvas=${state.widthMm}x${state.heightMm}mm (${state.sizeText}), job=${completed.id}`,
      });
    }

    // 2. Retired `#editor?legacy_editor=1&printer=...&new=1` bookmark lands directly in unified
    //    editor, drops `legacy_editor`, and still syncs paper dimensions from the device.
    for (const item of deviceMatrix.filter((d) => d.compareLegacy)) {
      const printer = server.printers[item.key];
      await page.goto(
        `${server.origin}/#editor?legacy_editor=1&printer=${encodeURIComponent(printer.id)}&new=1`,
        { waitUntil: 'domcontentloaded' },
      );
      await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
        timeout: 15_000,
      });
      await page.waitForSelector(
        '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
        { timeout: 15_000 },
      );
      await page.waitForTimeout(350);
      const currentHash = await page.evaluate(() => location.hash);
      assert.equal(
        currentHash.includes('legacy_editor'),
        false,
        `${item.label}: legacy_editor parameter must be dropped, got ${currentHash}`,
      );
      const unified = await readUnifiedPaperState(page);
      if (item.expectedHeightMm !== null) {
        assert.ok(
          Math.abs(unified.heightMm - item.expectedHeightMm) <= 0.05,
          `${item.label}: expected synced height ~${item.expectedHeightMm.toFixed(2)} mm via retired URL, got ${unified.heightMm}`,
        );
      }
      assert.equal(unified.dpiVisible, false, `${item.label}: DPI input must be hidden via retired URL`);
      assert.equal(unified.pixelsVisible, false, `${item.label}: status bar must hide pixels via retired URL`);
      parityRows.push({
        device: item.label,
        unified: `${unified.widthMm}×${unified.heightMm}mm, margin V:${unified.marginV}/H:${unified.marginH}mm (${unified.sizeText})`,
      });
    }
    checks.push({
      name: `retired #editor?legacy_editor=1 routes land in unified editor and sync paper across ${parityRows.length} mono families`,
      status: 'passed',
      evidence: parityRows.map((r) => `${r.device}: ${r.unified}`).join(' | '),
    });

    // 3. Non-pristine switch protection -> mismatch chip -> one-click match -> 1-step undo.
    await openUnifiedEditor(page, server.origin, { printer: server.printers.epson.id, new: '1' });
    await page.waitForTimeout(300);
    const epsonHeight = Number(await page.locator('[data-testid="unified-page-height"]').inputValue());
    assert.ok(Math.abs(epsonHeight - 20.32) < 0.05);

    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.waitForTimeout(120);

    await page.click('[data-testid="topbar-device-picker"]');
    await page.waitForSelector(`[data-testid="device-popover-item-${server.printers.pt12.id}"]`, { timeout: 5_000 });
    await page.click(`[data-testid="device-popover-item-${server.printers.pt12.id}"]`);
    await page.waitForSelector('[data-testid="status-bar-match-paper"]', { timeout: 8_000 });

    const readStatusHeightMm = async () => {
      const txt = (await page.locator('[data-testid="status-bar-size"]').textContent())?.trim() || '';
      const m = txt.match(/×\s*([\d.]+)\s*mm/i);
      assert.ok(m, `Could not parse height from status-bar-size "${txt}"`);
      return Number(m[1]);
    };

    const heightBeforeMatch = await readStatusHeightMm();
    assert.ok(
      Math.abs(heightBeforeMatch - epsonHeight) < 0.05,
      'switching device on non-pristine doc must not overwrite canvas height',
    );

    await page.click('[data-testid="status-bar-match-paper"]');
    await page.waitForTimeout(200);
    const heightAfterMatch = await readStatusHeightMm();
    assert.ok(Math.abs(heightAfterMatch - 10.58) < 0.05, `expected ~10.58 mm after match, got ${heightAfterMatch}`);

    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(200);
    const heightAfterUndo = await readStatusHeightMm();
    assert.ok(Math.abs(heightAfterUndo - epsonHeight) < 0.05, `1-step undo must restore ${epsonHeight} mm, got ${heightAfterUndo}`);

    checks.push({
      name: 'non-pristine switch preserves canvas, shows mismatch chip, and matches/undoes in 1 step',
      status: 'passed',
      evidence: `${epsonHeight}mm -> match ${heightAfterMatch}mm -> undo ${heightAfterUndo}mm`,
    });

    // 4. Switching tape width keeps cross-axis printable boundaries, avoids bogus "固定 0 mm"
    //    feed locks on Epson, keeps status-bar printable meta synced, and undoes in 1 step.
    const readStageSafeArea = async () => {
      const root = page.locator('[data-testid="unified-stage-root"]');
      const numAttr = async (name) => Number(await root.getAttribute(name));
      const visible = (await root.getAttribute('data-safe-area-visible')) === 'true';
      const actualMarginLoc = page.locator('[data-testid="unified-page-actual-margin"]');
      const actualMargin = (await actualMarginLoc.count()) > 0
        ? ((await actualMarginLoc.textContent()) || '').trim()
        : '';
      const printableMetaLoc = page.locator('[data-testid="status-bar-printable-meta"]');
      const statusPrintableMeta = (await printableMetaLoc.count()) > 0
        ? ((await printableMetaLoc.textContent()) || '').trim()
        : '';
      const allMarginLoc = page.locator('[data-testid="unified-page-margin-all"]');
      const leftMarginLoc = page.locator('[data-testid="unified-page-margin-left"]');
      const feedInputDisabled = (await allMarginLoc.count()) > 0
        ? await allMarginLoc.isDisabled()
        : await leftMarginLoc.isDisabled();
      return {
        visible,
        canvasH: await numAttr('data-canvas-h'),
        safeY: await numAttr('data-safe-area-y'),
        safeH: await numAttr('data-safe-area-h'),
        marginTop: await numAttr('data-margin-top'),
        marginBottom: await numAttr('data-margin-bottom'),
        marginLeft: await numAttr('data-margin-left'),
        marginRight: await numAttr('data-margin-right'),
        actualMargin,
        statusPrintableMeta,
        feedInputDisabled,
      };
    };

    const selectMediaByWidth = async (widthMm) => {
      const targetVal = await page.evaluate((w) => {
        const sel = document.querySelector('[data-testid="unified-page-media-select"]');
        if (!sel) return null;
        for (const opt of sel.options) {
          const txt = (opt.textContent || '').trim();
          const m = txt.match(/(?:^|\s)(\d+(?:\.\d+)?)\s*mm/i);
          if (
            m &&
            Math.abs(Number(m[1]) - w) < 0.05 &&
            !/×|热缩|文件夹|线缆|缎带|烫印|旗帜|模切/.test(txt)
          ) {
            return opt.value;
          }
        }
        return null;
      }, widthMm);
      assert.ok(targetVal, `Could not find ${widthMm} mm tape option in media selector`);
      await page.selectOption('[data-testid="unified-page-media-select"]', targetVal);
      await page.waitForTimeout(250);
    };

    // 4a. Built-in 0-cross tape template (safety-extinguisher-9) on Epson LW-Z5000
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.epson.id,
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-templates"]');
    await page.waitForSelector('[data-testid="template-library-modal"]', { timeout: 8_000 });
    await page.locator('[data-testid="tpl-builtin-open-safety-extinguisher-9"]').click();
    await page.waitForSelector('[data-testid="template-library-modal"]', {
      state: 'detached',
      timeout: 8_000,
    });
    await page.waitForTimeout(300);

    await selectMediaByWidth(12);
    const tpl12 = await readStageSafeArea();
    assert.ok(Math.abs(tpl12.canvasH - 10.16) < 0.05, `template->Epson 12mm height expected 10.16, got ${tpl12.canvasH}`);
    assert.equal(tpl12.visible, true, 'template->Epson 12mm must render visible safe-area boundary');
    assert.ok(tpl12.marginTop > 0.5 && tpl12.marginBottom > 0.5, `template->Epson 12mm cross boundary missing: top=${tpl12.marginTop}, bottom=${tpl12.marginBottom}`);
    assert.ok(tpl12.safeY > 0.5 && tpl12.safeH < tpl12.canvasH - 1, `template->Epson 12mm safe-area box stuck to edge: y=${tpl12.safeY}, h=${tpl12.safeH}/${tpl12.canvasH}`);
    assert.equal(tpl12.feedInputDisabled, false, 'template->Epson 12mm feed margin must stay editable');
    assert.equal(tpl12.actualMargin.includes('固定'), false, `template->Epson 12mm must not report fixed margin: ${tpl12.actualMargin}`);
    assert.ok(tpl12.statusPrintableMeta.includes('10.16'), `status bar printable meta must show 10.16, got "${tpl12.statusPrintableMeta}"`);

    await selectMediaByWidth(36);
    const tpl36 = await readStageSafeArea();
    const epson36H = (361 * 25.4) / 300;
    assert.ok(Math.abs(tpl36.canvasH - epson36H) < 0.05, `template->Epson 36mm height expected ${epson36H.toFixed(2)}, got ${tpl36.canvasH}`);
    assert.ok(tpl36.marginTop > 0.5 && tpl36.marginBottom > 0.5, `template->Epson 36mm cross boundary missing: top=${tpl36.marginTop}, bottom=${tpl36.marginBottom}`);

    await selectMediaByWidth(24);
    const tpl24 = await readStageSafeArea();
    assert.ok(Math.abs(tpl24.canvasH - 20.32) < 0.05, `template->Epson 24mm height expected 20.32, got ${tpl24.canvasH}`);
    assert.ok(tpl24.marginTop > 0.5 && tpl24.marginBottom > 0.5, `template->Epson 24mm cross boundary missing: top=${tpl24.marginTop}, bottom=${tpl24.marginBottom}`);

    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(200);
    const tplUndo = await readStageSafeArea();
    assert.ok(Math.abs(tplUndo.canvasH - epson36H) < 0.05, `1-step undo after switching back to 24mm must restore ${epson36H.toFixed(2)}mm, got ${tplUndo.canvasH}`);

    // 4b. Blank Epson LW-Z5000 switching 24 -> 12 -> 4 -> 24 never locks feed margin to fixed 0 mm
    await openUnifiedEditor(page, server.origin, { printer: server.printers.epson.id, new: '1' });
    await page.waitForTimeout(300);
    for (const [w, expectedH] of [[12, 10.16], [4, (36 * 25.4) / 300], [24, 20.32]]) {
      await selectMediaByWidth(w);
      const s = await readStageSafeArea();
      assert.ok(Math.abs(s.canvasH - expectedH) < 0.05, `blank Epson ${w}mm height expected ${expectedH.toFixed(2)}, got ${s.canvasH}`);
      assert.equal(s.visible, true, `blank Epson ${w}mm safe-area must be visible`);
      assert.ok(s.marginTop > 0.5 && s.marginBottom > 0.5, `blank Epson ${w}mm cross margin missing: top=${s.marginTop}, bottom=${s.marginBottom}`);
      assert.ok(Math.abs(s.marginLeft - 1) < 0.05 && Math.abs(s.marginRight - 1) < 0.05, `blank Epson ${w}mm feed margin expected 1mm, got L=${s.marginLeft}/R=${s.marginRight}`);
      assert.equal(s.feedInputDisabled, false, `blank Epson ${w}mm feed margin input must not be disabled`);
      assert.equal(s.actualMargin.includes('固定'), false, `blank Epson ${w}mm must not show fixed margin (${s.actualMargin})`);
    }

    // 4c. Brother PT-P950NW switching 24 -> 12 -> 36 -> 24 preserves cross & feed boundaries
    await openUnifiedEditor(page, server.origin, { printer: server.printers.pt.id, new: '1' });
    await page.waitForTimeout(300);
    for (const [w, expectedH] of [[12, (150 * 25.4) / 360], [36, (454 * 25.4) / 360], [24, (320 * 25.4) / 360]]) {
      await selectMediaByWidth(w);
      const s = await readStageSafeArea();
      assert.ok(Math.abs(s.canvasH - expectedH) < 0.05, `PT ${w}mm height expected ${expectedH.toFixed(2)}, got ${s.canvasH}`);
      assert.equal(s.visible, true, `PT ${w}mm safe-area must be visible`);
      assert.ok(s.marginTop > 0.5 && s.marginBottom > 0.5, `PT ${w}mm cross margin missing: top=${s.marginTop}, bottom=${s.marginBottom}`);
      assert.ok(s.marginLeft >= 0.98 && s.marginRight >= 0.98, `PT ${w}mm feed margin below floor: L=${s.marginLeft}/R=${s.marginRight}`);
    }

    checks.push({
      name: 'media width switching preserves cross-axis boundaries and editable margins across template, Epson, and Brother PT',
      status: 'passed',
      evidence: `tpl12(h=${tpl12.canvasH}, top=${tpl12.marginTop}, safeH=${tpl12.safeH}) -> tpl36(h=${tpl36.canvasH}) -> tpl24(h=${tpl24.canvasH}) -> undo(h=${tplUndo.canvasH})`,
    });

    report.recordGate({
      gateId: 'G1-paper-sync',
      title: '全协议族设备耗材可打印高度同步、预览提交完成、旧编辑器对等与一步撤销',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: { parityRows },
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G1-paper-sync',
      title: '全协议族设备耗材可打印高度同步、预览提交完成、旧编辑器对等与一步撤销',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}
