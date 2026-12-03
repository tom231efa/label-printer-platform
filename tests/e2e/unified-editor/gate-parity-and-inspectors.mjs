// Gate G1 (feature parity matrix reachability: topbar, 7 ribbon tabs, color-mode visibility rules,
// all 14 inspector states, asset library drawer, all modals, status bar issue drawer) and
// Gate G1-print (UnifiedPrintDialog verification when print slot is ready, or explicit skipped status
// when data-print-slot="disabled").
import assert from 'node:assert/strict';
import { deflateSync } from 'node:zlib';
import { auditSwitchesInPage, openUnifiedEditor } from './browser-harness.mjs';

const RIBBON_TABS = ['file', 'home', 'insert', 'page', 'design', 'data', 'view'];

/** Generates a tiny valid 8x8 RGBA PNG buffer in memory for image upload tests. */
function makeTinyPngBuffer(r = 214, g = 40, b = 40) {
  const width = 8;
  const height = 8;
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (stride + 1)] = 0;
    for (let x = 0; x < width; x += 1) {
      const off = y * (stride + 1) + 1 + x * 4;
      raw[off] = r;
      raw[off + 1] = g;
      raw[off + 2] = b;
      raw[off + 3] = 255;
    }
  }
  const crcTable = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crcTable[n] = c >>> 0;
  }
  const crc32 = (buf) => {
    let c = 0xffffffff;
    for (let i = 0; i < buf.length; i += 1) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length, 0);
    const typeBuf = Buffer.from(type, 'ascii');
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
    return Buffer.concat([len, typeBuf, data, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6; // RGBA
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

async function expectInspectorTarget(page, expected, report) {
  await page.waitForFunction(
    (target) =>
      document.querySelector('[data-testid="unified-inspector"]')?.getAttribute('data-inspector-target') === target,
    expected,
    { timeout: 8_000 },
  );
  await page.waitForTimeout(80);
  report.recordSwitchAudit(
    await auditSwitchesInPage(page, `unified:inspector:${expected}`, {
      scopeSelector: '[data-testid="unified-inspector"]',
      expandDetails: true,
    }),
  );
}

async function clickTopBarColorMode(page, mode) {
  await page.locator(`[data-testid="topbar-color-mode-slot"] [data-testid="color-mode-option-${mode}"]`).click();
  await page.waitForTimeout(150);
}

export async function runFeatureParityAndInspectorsGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G1-feature-parity-and-14-inspectors');
  const checks = [];

  try {
    // Open unified editor bound to monochrome PT-P950NW first to verify monochrome visibility gating.
    const meta = await openUnifiedEditor(page, server.origin, {
      printer: server.printers.pt.id,
      mode: 'monochrome',
      new: '1',
    });
    report.setPrintSlotState(meta.printSlot || 'unknown');
    assert.equal(meta.colorMode, 'monochrome', `expected initial monochrome mode, got ${meta.colorMode}`);

    // 1. Verify top action bar controls.
    for (const testId of [
      'topbar-doc-title',
      'topbar-undo',
      'topbar-redo',
      'topbar-color-mode-slot',
      'topbar-device-picker',
      'topbar-print-quick-settings',
      'topbar-save',
      'topbar-print',
    ]) {
      await page.locator(`[data-testid="${testId}"]`).waitFor({ state: 'visible', timeout: 5_000 });
    }
    checks.push({
      name: 'top action bar controls visible',
      status: 'passed',
      evidence: `printSlot=${meta.printSlot}`,
    });

    // 2. Verify all 7 ribbon tabs + monochrome hiding of color-only controls.
    for (const tabId of RIBBON_TABS) {
      await page.click(`[data-testid="ribbon-tab-${tabId}"]`);
      await page.waitForSelector(`[data-testid="ribbon-panel-${tabId}"]`, { timeout: 5_000 });
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, `unified:ribbon:${tabId}:monochrome`, {
          scopeSelector: '[data-testid="unified-ribbon"]',
        }),
      );
    }

    await page.click('[data-testid="ribbon-tab-insert"]');
    assert.equal(
      await page.locator('[data-testid="ribbon-insert-sticker"]').count(),
      0,
      'sticker insert button must be hidden in monochrome mode',
    );
    await page.click('[data-testid="ribbon-tab-design"]');
    assert.equal(
      await page.locator('[data-testid="ribbon-design-bg-group"]').count(),
      0,
      'color background controls must be hidden in monochrome mode',
    );
    await page.click('[data-testid="ribbon-tab-page"]');
    assert.equal(
      await page.locator('[data-testid="ribbon-page-bleed"]').count(),
      0,
      'bleed toggle must be hidden in monochrome mode',
    );
    checks.push({ name: 'all 7 ribbon tabs reachable and monochrome hides color-only entries', status: 'passed' });

    // 3. Upgrade to bicolor & full_color and verify progressive feature unlock.
    await clickTopBarColorMode(page, 'bicolor_black_red');
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'bicolor_black_red',
    );
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.locator('[data-testid="ribbon-insert-sticker"]').waitFor({ state: 'visible', timeout: 5_000 });
    await page.click('[data-testid="ribbon-tab-design"]');
    await page.locator('[data-testid="ribbon-design-bg-solid"]').waitFor({ state: 'visible', timeout: 5_000 });
    await page.locator('[data-testid="ribbon-design-bg-pattern"]').waitFor({ state: 'visible', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="ribbon-design-bg-photo"]').count(),
      0,
      'photo background must remain hidden in bicolor_black_red mode',
    );

    await clickTopBarColorMode(page, 'full_color');
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
    );
    await page.locator('[data-testid="ribbon-design-bg-photo"]').waitFor({ state: 'visible', timeout: 5_000 });
    await page.click('[data-testid="ribbon-tab-page"]');
    await page.locator('[data-testid="ribbon-page-bleed"]').waitFor({ state: 'visible', timeout: 5_000 });
    checks.push({ name: 'color mode progressively unlocks bicolor and full_color ribbon controls', status: 'passed' });

    // 4. Exercise all 14 inspector states + switch audit in every state.
    const reachedStates = [];

    // State 1: page
    await expectInspectorTarget(page, 'page', report);
    reachedStates.push('page');
    // Also audit page inspector in monochrome & bicolor modes.
    await clickTopBarColorMode(page, 'monochrome');
    await expectInspectorTarget(page, 'page', report);
    await clickTopBarColorMode(page, 'full_color');

    // State 2: text
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await expectInspectorTarget(page, 'text', report);
    reachedStates.push('text');

    // State 3: datetime
    await page.click('[data-testid="ribbon-insert-datetime"]');
    await expectInspectorTarget(page, 'datetime', report);
    reachedStates.push('datetime');

    // State 4: barcode (and verify qrcode button also works)
    await page.click('[data-testid="ribbon-insert-barcode"]');
    await expectInspectorTarget(page, 'barcode', report);
    reachedStates.push('barcode');
    await page.click('[data-testid="ribbon-insert-qrcode"]');
    await expectInspectorTarget(page, 'barcode', report);

    // State 5: image (real upload via hidden file input -> /api/editor/assets + crop modal)
    const pngBuffer = makeTinyPngBuffer();
    await page.locator('[data-testid="unified-ribbon-image-input"]').setInputFiles({
      name: 'gate-sample.png',
      mimeType: 'image/png',
      buffer: pngBuffer,
    });
    await expectInspectorTarget(page, 'image', report);
    reachedStates.push('image');

    // Open & audit crop modal from image inspector.
    await page.click('[data-testid="unified-image-crop-btn"]');
    await page.waitForSelector('[data-testid="unified-crop-modal"]', { timeout: 8_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:crop', {
        scopeSelector: '[data-testid="unified-crop-modal"]',
      }),
    );
    await page.click('[data-testid="unified-crop-cancel"]');
    await page.waitForSelector('[data-testid="unified-crop-modal"]', { state: 'detached', timeout: 5_000 });

    // State 6: shape
    await page.click('[data-testid="ribbon-insert-shape"]');
    await page.click('[data-testid="ribbon-insert-shape-rect"]');
    await expectInspectorTarget(page, 'shape', report);
    reachedStates.push('shape');

    // State 7: line
    await page.click('[data-testid="ribbon-insert-line"]');
    await page.click('[data-testid="ribbon-insert-line-arrow"]');
    await expectInspectorTarget(page, 'line', report);
    reachedStates.push('line');

    // State 8: symbol (via asset library drawer; also audit all 4 drawer tabs)
    await page.click('[data-testid="ribbon-insert-symbol"]');
    await page.waitForSelector('[data-testid="asset-library-drawer"]', { timeout: 8_000 });
    for (const drawerTab of ['symbols', 'frames', 'stickers', 'background']) {
      await page.click(`[data-testid="asset-drawer-tab-${drawerTab}"]`);
      await page.waitForTimeout(150);
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, `unified:drawer:${drawerTab}`, {
          scopeSelector: '[data-testid="asset-library-drawer"]',
        }),
      );
    }
    await page.click('[data-testid="asset-drawer-tab-symbols"]');
    const firstSymbol = page.locator('[data-testid="drawer-symbol-grid"] [data-testid^="drawer-symbol-"]').first();
    await firstSymbol.waitFor({ state: 'visible', timeout: 8_000 });
    await firstSymbol.click();
    await expectInspectorTarget(page, 'symbol', report);
    reachedStates.push('symbol');
    await page.click('[data-testid="unified-shell-left-drawer-close"]');

    // State 9: sticker
    await page.click('[data-testid="ribbon-insert-sticker"]');
    const firstSticker = page
      .locator('[data-testid="ribbon-sticker-grid"] [data-testid^="ribbon-insert-sticker-"]')
      .first();
    await firstSticker.waitFor({ state: 'visible', timeout: 5_000 });
    await firstSticker.click();
    await expectInspectorTarget(page, 'sticker', report);
    reachedStates.push('sticker');

    // State 10: frame (object frame)
    await page.click('[data-testid="ribbon-insert-object-frame"]');
    const firstFrame = page
      .locator('[data-testid="ribbon-object-frame-grid"] [data-testid^="ribbon-insert-frame-"]')
      .first();
    await firstFrame.waitFor({ state: 'visible', timeout: 5_000 });
    await firstFrame.click();
    await expectInspectorTarget(page, 'frame', report);
    reachedStates.push('frame');

    // State 11: table
    await page.click('[data-testid="ribbon-insert-table"]');
    await page.click('[data-testid="ribbon-insert-table-2x2"]');
    await expectInspectorTarget(page, 'table', report);
    reachedStates.push('table');

    // State 12: multi (select 2 object rows in layers tree)
    const objectRowTestIds = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="unified-layers-tree"] [data-layer-kind="object"]')]
        .slice(0, 2)
        .map((el) => el.getAttribute('data-testid')),
    );
    assert.equal(objectRowTestIds.length, 2, 'need at least 2 object rows for multi-selection test');
    await page.click(`[data-testid="${objectRowTestIds[0]}"]`);
    await page.click(`[data-testid="${objectRowTestIds[1]}"]`, { modifiers: ['Control'] });
    await expectInspectorTarget(page, 'multi', report);
    reachedStates.push('multi');

    // State 13: group (group the 2 selected objects)
    await page.click('[data-testid="layers-action-group"]');
    await expectInspectorTarget(page, 'group', report);
    reachedStates.push('group');

    // State 14: print quick settings
    await page.click('[data-testid="topbar-print-quick-settings"]');
    await expectInspectorTarget(page, 'print', report);
    reachedStates.push('print');
    await page.click('[data-testid="unified-print-back"]');
    await page.waitForTimeout(100);

    assert.equal(reachedStates.length, 14, `expected all 14 inspector states, reached ${reachedStates.length}`);
    checks.push({
      name: 'all 14 inspector states reachable and switch-audited',
      status: 'passed',
      evidence: reachedStates.join(', '),
    });

    // 5. Open & audit all remaining modals, device popover, and status bar issues drawer.
    // Device popover
    await page.click('[data-testid="topbar-device-picker"]');
    await page.waitForSelector('[data-testid="unified-device-popover"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:popover:device', {
        scopeSelector: '[data-testid="unified-device-popover"]',
      }),
    );
    await page.keyboard.press('Escape');

    // File tab modals: templates, import (from templates header), drafts, save-as, export
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-templates"]');
    await page.waitForSelector('[data-testid="template-library-modal"]', { timeout: 5_000 });
    const builtinCountText = await page.locator('[data-testid="tpl-builtin-count"]').textContent();
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:templates', {
        scopeSelector: '[data-testid="template-library-modal"]',
      }),
    );
    const [importChooser] = await Promise.all([
      page.waitForEvent('filechooser', { timeout: 5_000 }),
      page.click('[data-testid="tpl-header-import"]'),
    ]);
    await importChooser.setFiles({
      name: 'gate-import-sample.json',
      mimeType: 'application/json',
      buffer: Buffer.from(
        JSON.stringify({
          schema_version: 1,
          width_mm: 60,
          height_mm: 24,
          dpi: 360,
          objects: [],
          table_groups: [],
          image_settings: {},
        }),
      ),
    });
    await page.waitForSelector('[data-testid="label-import-modal"]', { timeout: 5_000 });
    await page.waitForSelector('[data-testid="import-preview-card"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:import', {
        scopeSelector: '[data-testid="label-import-modal"]',
      }),
    );
    await page.click('[data-testid="import-modal-close"]');
    await page.waitForSelector('[data-testid="label-import-modal"]', { state: 'detached', timeout: 5_000 });

    await page.click('[data-testid="ribbon-file-drafts"]');
    await page.waitForSelector('[data-testid="drafts-modal"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:drafts', {
        scopeSelector: '[data-testid="drafts-modal"]',
      }),
    );
    await page.click('[data-testid="drafts-modal-close"]');

    await page.click('[data-testid="ribbon-file-save-as"]');
    await page.waitForSelector('[data-testid="unified-save-as-modal"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:save-as', {
        scopeSelector: '[data-testid="unified-save-as-modal"]',
      }),
    );
    await page.click('[data-testid="unified-save-as-cancel"]');

    await page.click('[data-testid="ribbon-file-export"]');
    await page.click('[data-testid="ribbon-file-export-png"]');
    await page.waitForSelector('[data-testid="unified-export-dialog"]', { timeout: 5_000 });
    for (const fmt of ['png', 'pdf', 'json']) {
      await page.click(`[data-testid="export-format-${fmt}"]`);
      await page.waitForTimeout(80);
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, `unified:modal:export:${fmt}`, {
          scopeSelector: '[data-testid="unified-export-dialog"]',
        }),
      );
    }
    await page.keyboard.press('Escape');
    await page.waitForSelector('[data-testid="unified-export-dialog"]', { state: 'detached', timeout: 5_000 });

    // Page tab modals: layout wizard + tiling
    await page.click('[data-testid="ribbon-tab-page"]');
    await page.click('[data-testid="ribbon-page-layout-wizard"]');
    await page.click('[data-testid="ribbon-page-layout-all"]');
    await page.waitForSelector('[data-testid="layout-wizard-dialog"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:layout-wizard', {
        scopeSelector: '[data-testid="layout-wizard-dialog"]',
      }),
    );
    await page.click('[data-testid="layout-wizard-close"]');

    await page.click('[data-testid="ribbon-page-tiling"]');
    await page.waitForSelector('[data-testid="tile-select-modal"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:tiling', {
        scopeSelector: '[data-testid="tile-select-modal"]',
      }),
    );
    await page.keyboard.press('Escape');
    await page.waitForSelector('[data-testid="tile-select-modal"]', { state: 'detached', timeout: 5_000 });

    // Insert tab custom table wizard modal
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-table"]');
    await page.click('[data-testid="ribbon-insert-table-custom"]');
    await page.waitForSelector('[data-testid="table-wizard-dialog"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:table-wizard', {
        scopeSelector: '[data-testid="table-wizard-dialog"]',
      }),
    );
    await page.click('[data-testid="table-wizard-close"]');

    // Data tab sequence dialog
    await page.click('[data-testid="ribbon-tab-data"]');
    await page.click('[data-testid="ribbon-data-sequence"]');
    await page.waitForSelector('[data-testid="sequence-dialog"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:sequence', {
        scopeSelector: '[data-testid="sequence-dialog"]',
      }),
    );
    await page.click('[data-testid="sequence-dialog-close"]');

    // View tab font manager dialog
    await page.click('[data-testid="ribbon-tab-view"]');
    await page.click('[data-testid="ribbon-view-fonts"]');
    await page.waitForSelector('[data-testid="font-manager-dialog"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:fonts', {
        scopeSelector: '[data-testid="font-manager-dialog"]',
      }),
    );
    await page.click('[data-testid="font-manager-close"]');

    // Status bar and issues drawer
    await page.locator('[data-testid="unified-status-bar"]').waitFor({ state: 'visible', timeout: 5_000 });
    const issuesTrigger = page.locator('[data-testid="status-bar-issues-trigger"]');
    if (await issuesTrigger.isVisible().catch(() => false)) {
      await issuesTrigger.click();
      await page.waitForSelector('[data-testid="status-bar-issues-drawer"]', { timeout: 5_000 });
      await page.click('[data-testid="status-bar-issues-close"]');
    }
    checks.push({
      name: 'all modals, asset drawer, device popover, and status bar reachable',
      status: 'passed',
      evidence: `builtinTemplateBadge=${builtinCountText?.trim() || 'N/A'}`,
    });

    report.recordGate({
      gateId: 'G1',
      title: '功能对等清单逐项可达（顶栏、7 页签、14 态检查器、素材抽屉与全部弹窗）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: { reachedInspectorStates: reachedStates },
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G1',
      title: '功能对等清单逐项可达（顶栏、7 页签、14 态检查器、素材抽屉与全部弹窗）',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}

/**
 * Gate G1-print: Verifies UnifiedPrintDialog when `data-print-slot="ready"`.
 * When `data-print-slot="disabled"` (print wiring pending), marks the gate as explicitly skipped
 * (neither passed nor failed) and records it separately in the structured report.
 */
export async function runUnifiedPrintDialogGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G1-print-dialog');
  const checks = [];

  await openUnifiedEditor(page, server.origin, {
    printer: server.printers.pt.id,
    mode: 'monochrome',
    new: '1',
  });
  const printSlot = await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-print-slot');
  report.setPrintSlotState(printSlot || 'unknown');

  if (printSlot === 'disabled') {
    const disabled = await page.locator('[data-testid="topbar-print"]').isDisabled();
    assert.equal(disabled, true, 'topbar-print must be disabled when data-print-slot="disabled"');
    const reason = '待接线，跳过（当前提交中 data-print-slot="disabled"，打印弹窗尚未接进 UnifiedEditorApp）';
    report.recordGate({
      gateId: 'G1-print',
      title: '统一打印预览弹窗（全厂商设置、打印池、分片拼接与打印前色彩降级）',
      status: 'skipped',
      durationMs: Date.now() - started,
      skipReason: reason,
      checks: [{ name: 'topbar-print disabled while print slot is unmounted', status: 'passed' }],
      evidence: { printSlot },
    });
    return { skipped: true, reason };
  }

  try {
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.click('[data-testid="topbar-print"]');
    await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
    await page.waitForSelector('[data-testid="unified-print-settings"]', { timeout: 5_000 });
    await page.waitForSelector('[data-testid="unified-print-range-section"]', { timeout: 5_000 });
    await page.waitForSelector('[data-testid="uprint-device-select"]', { timeout: 5_000 });
    await page.waitForSelector('[data-testid="uprint-submit-btn"]', { timeout: 5_000 });
    await page.waitForTimeout(400);

    // Audit all toggle switches inside UnifiedPrintDialog.
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:print-dialog', {
        scopeSelector: '[data-testid="unified-print-dialog"]',
      }),
    );
    checks.push({ name: 'UnifiedPrintDialog opens with settings, preview & export controls', status: 'passed' });

    // Check vendor options for PT, QL, VC-500W.
    const select = page.locator('[data-testid="uprint-device-select"]');
    for (const [label, printer] of [
      ['PT-P950NW', server.printers.pt],
      ['QL-820NWB', server.printers.ql],
      ['VC-500W', server.printers.vc],
    ]) {
      await select.click();
      await page.click(`[data-testid="uprint-device-option-${printer.id}"]`);
      await page.waitForTimeout(350);
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, `unified:modal:print-dialog:${label}`, {
          scopeSelector: '[data-testid="unified-print-dialog"]',
        }),
      );
      checks.push({ name: `vendor options & switch audit for ${label}`, status: 'passed' });
    }

    await page.click('[data-testid="unified-print-close-btn"]');
    await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });

    report.recordGate({
      gateId: 'G1-print',
      title: '统一打印预览弹窗（全厂商设置、打印池、分片拼接与打印前色彩降级）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: { printSlot },
    });
    return { skipped: false };
  } catch (err) {
    report.recordGate({
      gateId: 'G1-print',
      title: '统一打印预览弹窗（全厂商设置、打印池、分片拼接与打印前色彩降级）',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}
