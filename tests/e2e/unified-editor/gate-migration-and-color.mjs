// Gates G3 (legacy v1 mono & v2 color template/draft migration on open, first save creates a new
// unified v3 record while preserving legacy records, plus all 47 built-in templates) and
// G4 (color-mode upgrades, zero-impact shortcut, manual downgrade convert/remove/cancel + 1-step undo,
// device switch downgrade trigger, and supply roll-kind change downgrade trigger).
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { auditSwitchesInPage, openUnifiedEditor } from './browser-harness.mjs';
import { readUnifiedFixture } from './server-harness.mjs';

async function countLayerRows(page) {
  return page.locator('[data-testid="unified-layers-tree"] [data-testid^="layer-row-"]').count();
}

async function clickTopBarMode(page, mode) {
  await page.locator(`[data-testid="topbar-color-mode-slot"] [data-testid="color-mode-option-${mode}"]`).click();
}

export async function runLegacyMigrationGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G3-legacy-migration');
  const checks = [];

  try {
    // Prepare clean v1 monochrome & v2 color documents from official golden fixtures.
    const v1Doc = readUnifiedFixture('v1/01-text-effects-all9.json');
    const v2Doc = readUnifiedFixture('v2/01-fullcolor-solid-bg-text-deco.json');

    // Seed 1 legacy mono template, 1 legacy color template, 1 legacy mono draft, 1 legacy color draft.
    const monoTplRes = await server.apiJson('/api/templates?editor_kind=mono', {
      method: 'POST',
      body: { name: '旧单色门禁模板', document: v1Doc },
    });
    assert.equal(monoTplRes.ok, true, `seed mono template failed: ${monoTplRes.status} ${JSON.stringify(monoTplRes.data)}`);
    const monoTplId = monoTplRes.data.id;

    const colorTplRes = await server.apiJson('/api/templates?editor_kind=color', {
      method: 'POST',
      body: { name: '旧彩色门禁模板', document: v2Doc },
    });
    assert.equal(colorTplRes.ok, true, `seed color template failed: ${colorTplRes.status} ${JSON.stringify(colorTplRes.data)}`);
    const colorTplId = colorTplRes.data.id;

    const monoDraftId = randomUUID();
    const monoDraftRes = await server.apiJson(`/api/drafts/${monoDraftId}?editor_kind=mono`, {
      method: 'PUT',
      body: {
        name: '旧单色门禁草稿',
        revision: 0,
        snapshot: { document: v1Doc, dataset: null },
      },
    });
    assert.equal(monoDraftRes.ok, true, `seed mono draft failed: ${monoDraftRes.status} ${JSON.stringify(monoDraftRes.data)}`);

    const colorDraftId = randomUUID();
    const colorDraftRes = await server.apiJson(`/api/drafts/${colorDraftId}?editor_kind=color`, {
      method: 'PUT',
      body: {
        name: '旧彩色门禁草稿',
        revision: 0,
        snapshot: { document: v2Doc },
      },
    });
    assert.equal(colorDraftRes.ok, true, `seed color draft failed: ${colorDraftRes.status} ${JSON.stringify(colorDraftRes.data)}`);

    // 1. Open unified editor and verify built-in 47 templates catalog (35 mono + 12 color/bicolor).
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      mode: 'full_color',
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-templates"]');
    await page.waitForSelector('[data-testid="template-library-modal"]', { timeout: 8_000 });
    const countBadge = (await page.locator('[data-testid="tpl-builtin-count"]').textContent())?.trim() || '';
    const cardCount = await page.locator('[data-testid^="tpl-builtin-card-"]').count();
    assert.equal(cardCount, 47, `expected 47 built-in templates, found ${cardCount} (badge="${countBadge}")`);
    checks.push({
      name: 'built-in template library exposes all 47 templates (35 mono + 12 color/bicolor)',
      status: 'passed',
      evidence: `cards=${cardCount}, badge=${countBadge}`,
    });

    // Open one built-in template and confirm it loads without error.
    await page.locator('[data-testid^="tpl-builtin-open-"]').first().click();
    await page.waitForSelector('[data-testid="template-library-modal"]', { state: 'detached', timeout: 8_000 });
    assert.ok((await countLayerRows(page)) > 0, 'opening a built-in template should populate canvas layers');
    checks.push({ name: 'built-in template opens cleanly into unified editor', status: 'passed' });

    // 2. Open legacy mono template via Template Library -> verify migration -> save -> new unified created & old mono kept.
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-templates"]');
    await page.waitForSelector('[data-testid="template-library-modal"]', { timeout: 5_000 });
    await page.click('[data-testid="tpl-tab-mine"]');
    await page.waitForSelector(`[data-testid="tpl-user-open-${monoTplId}"]`, { timeout: 8_000 });
    await page.click(`[data-testid="tpl-user-open-${monoTplId}"]`);
    await page.waitForSelector('[data-testid="template-library-modal"]', { state: 'detached', timeout: 8_000 });
    await page.waitForTimeout(200);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
      'migrated v1 mono template should open in monochrome mode',
    );
    assert.ok((await countLayerRows(page)) > 0, 'migrated v1 mono template should render objects in layers tree');

    await page.click('[data-testid="topbar-save"]');
    await page.waitForTimeout(500);
    const tplListAfterMono = await server.apiJson('/api/templates?editor_kind=all');
    assert.equal(tplListAfterMono.ok, true);
    const monoOriginalStillThere = tplListAfterMono.data.find(
      (item) => item.id === monoTplId && item.editor_kind === 'mono',
    );
    const monoMigratedNew = tplListAfterMono.data.find(
      (item) => item.id !== monoTplId && item.editor_kind === 'unified' && item.name === '旧单色门禁模板',
    );
    assert.ok(monoOriginalStillThere, 'original legacy mono template must remain preserved after first save');
    assert.ok(monoMigratedNew, 'first save of migrated mono template must create a new unified v3 template');
    assert.equal(monoMigratedNew.schema_version, 3, 'newly saved unified template must be schema_version=3');
    checks.push({
      name: 'legacy mono v1 template opens migrated and first save creates new unified v3 copy while keeping original',
      status: 'passed',
      evidence: `legacyId=${monoTplId}, newUnifiedId=${monoMigratedNew.id}`,
    });

    // 3. Open legacy color template via URL route parameter -> verify migration -> save -> new unified created & old color kept.
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      template: colorTplId,
    });
    await page.waitForTimeout(300);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'migrated v2 color template should open in full_color mode',
    );
    assert.ok((await countLayerRows(page)) > 0, 'migrated v2 color template should render objects in layers tree');

    await page.click('[data-testid="topbar-save"]');
    await page.waitForTimeout(500);
    const tplListAfterColor = await server.apiJson('/api/templates?editor_kind=all');
    const colorOriginalStillThere = tplListAfterColor.data.find(
      (item) => item.id === colorTplId && item.editor_kind === 'color',
    );
    const colorMigratedNew = tplListAfterColor.data.find(
      (item) => item.id !== colorTplId && item.editor_kind === 'unified' && item.name === '旧彩色门禁模板',
    );
    assert.ok(colorOriginalStillThere, 'original legacy color template must remain preserved after first save');
    assert.ok(colorMigratedNew, 'first save of migrated color template must create a new unified v3 template');
    assert.equal(colorMigratedNew.schema_version, 3, 'newly saved unified color template must be schema_version=3');
    checks.push({
      name: 'legacy color v2 template opens migrated (via route param) and first save creates new unified v3 copy while keeping original',
      status: 'passed',
      evidence: `legacyId=${colorTplId}, newUnifiedId=${colorMigratedNew.id}`,
    });

    // 4. Restore legacy mono draft via DraftsModal -> edit & save draft -> new unified draft created & old mono draft kept.
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-drafts"]');
    await page.waitForSelector(`[data-testid="draft-restore-${monoDraftId}"]`, { timeout: 8_000 });
    await page.click(`[data-testid="draft-restore-${monoDraftId}"]`);
    await page.waitForSelector('[data-testid="drafts-modal"]', { state: 'detached', timeout: 8_000 });
    await page.waitForTimeout(200);
    // Make an edit and explicitly trigger draft save.
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-drafts"]');
    await page.waitForSelector('[data-testid="drafts-save-current"]', { timeout: 5_000 });
    await page.click('[data-testid="drafts-save-current"]');
    await page.waitForTimeout(500);
    await page.click('[data-testid="drafts-modal-close"]');

    const draftsAfterMono = await server.apiJson('/api/drafts?editor_kind=all');
    const monoDraftStillThere = draftsAfterMono.data.find(
      (item) => item.id === monoDraftId && item.editor_kind === 'mono',
    );
    const monoDraftNewUnified = draftsAfterMono.data.find(
      (item) => item.id !== monoDraftId && item.editor_kind === 'unified' && item.name === '旧单色门禁草稿',
    );
    assert.ok(monoDraftStillThere, 'original legacy mono draft must remain preserved');
    assert.ok(monoDraftNewUnified, 'saving restored legacy mono draft must create a new unified v3 draft');
    assert.equal(monoDraftNewUnified.schema_version, 3);
    checks.push({
      name: 'legacy mono v1 draft restores migrated and saves as new unified v3 draft while keeping original',
      status: 'passed',
      evidence: `legacyId=${monoDraftId}, newUnifiedId=${monoDraftNewUnified.id}`,
    });

    // 5. Restore legacy color draft via URL route param -> edit & save draft -> new unified draft created & old color draft kept.
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      draft: colorDraftId,
    });
    await page.waitForTimeout(250);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'restored v2 color draft should open in full_color mode',
    );
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-drafts"]');
    await page.waitForSelector('[data-testid="drafts-save-current"]', { timeout: 5_000 });
    await page.click('[data-testid="drafts-save-current"]');
    await page.waitForTimeout(500);
    await page.click('[data-testid="drafts-modal-close"]');

    const draftsAfterColor = await server.apiJson('/api/drafts?editor_kind=all');
    const colorDraftStillThere = draftsAfterColor.data.find(
      (item) => item.id === colorDraftId && item.editor_kind === 'color',
    );
    const colorDraftNewUnified = draftsAfterColor.data.find(
      (item) => item.id !== colorDraftId && item.editor_kind === 'unified' && item.name === '旧彩色门禁草稿',
    );
    assert.ok(colorDraftStillThere, 'original legacy color draft must remain preserved');
    assert.ok(colorDraftNewUnified, 'saving restored legacy color draft must create a new unified v3 draft');
    assert.equal(colorDraftNewUnified.schema_version, 3);
    checks.push({
      name: 'legacy color v2 draft restores migrated (via route param) and saves as new unified v3 draft while keeping original',
      status: 'passed',
      evidence: `legacyId=${colorDraftId}, newUnifiedId=${colorDraftNewUnified.id}`,
    });

    report.recordGate({
      gateId: 'G3',
      title: '存量迁移（47 内置模板 + 旧单色/旧彩色模板与草稿打开迁移与新条目保存）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G3',
      title: '存量迁移（47 内置模板 + 旧单色/旧彩色模板与草稿打开迁移与新条目保存）',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}

export async function runColorModeDowngradeGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G4-color-mode-downgrade');
  const checks = [];

  try {
    // 1. Silent upgrades: monochrome -> bicolor_black_red -> full_color (no dialog).
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      mode: 'monochrome',
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');

    await clickTopBarMode(page, 'bicolor_black_red');
    await page.waitForTimeout(120);
    assert.equal(await page.locator('[data-testid="color-mode-downgrade-dialog"]').count(), 0);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'bicolor_black_red',
    );

    await clickTopBarMode(page, 'full_color');
    await page.waitForTimeout(120);
    assert.equal(await page.locator('[data-testid="color-mode-downgrade-dialog"]').count(), 0);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
    );
    checks.push({ name: 'silent upgrades monochrome -> bicolor_black_red -> full_color', status: 'passed' });

    // 2. Zero-impact downgrade shortcut: full_color with only black text -> monochrome without dialog.
    await clickTopBarMode(page, 'monochrome');
    await page.waitForTimeout(120);
    assert.equal(
      await page.locator('[data-testid="color-mode-downgrade-dialog"]').count(),
      0,
      'zero-impact downgrade must not show confirmation dialog',
    );
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
    );
    checks.push({ name: 'zero-impact downgrade switches directly without dialog', status: 'passed' });

    // 3. Full-color document with sticker + colored background -> test Cancel / Convert+Undo / Remove+Undo.
    await clickTopBarMode(page, 'full_color');
    await page.click('[data-testid="ribbon-tab-design"]');
    await page.click('[data-testid="ribbon-design-bg-solid"]');
    await page.click('[data-testid="ribbon-design-bg-swatch-0F6CBD"]');
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-sticker"]');
    await page.locator('[data-testid="ribbon-sticker-grid"] [data-testid^="ribbon-insert-sticker-"]').first().click();
    await page.waitForTimeout(150);

    const countBeforeDowngrade = await countLayerRows(page);
    assert.equal(countBeforeDowngrade, 2, 'expected 1 black text + 1 sticker before downgrade');

    // 3a. Cancel
    await clickTopBarMode(page, 'monochrome');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { timeout: 5_000 });
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'unified:modal:color-downgrade', {
        scopeSelector: '[data-testid="color-mode-downgrade-dialog"]',
      }),
    );
    await page.click('[data-testid="color-mode-downgrade-cancel"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'cancel must keep full_color unchanged',
    );
    assert.equal(await countLayerRows(page), countBeforeDowngrade);
    checks.push({ name: 'downgrade cancel preserves full_color and all objects', status: 'passed' });

    // 3b. Convert + 1-step Undo
    await clickTopBarMode(page, 'monochrome');
    await page.waitForSelector('[data-testid="color-mode-downgrade-convert"]', { timeout: 5_000 });
    await page.click('[data-testid="color-mode-downgrade-convert"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
    );
    assert.equal(await countLayerRows(page), countBeforeDowngrade, 'convert must preserve object count');

    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(150);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'single undo must restore full_color mode after convert',
    );
    checks.push({ name: 'downgrade convert + 1-step undo restores mode and content', status: 'passed' });

    // 3c. Remove color elements + 1-step Undo
    await clickTopBarMode(page, 'monochrome');
    await page.waitForSelector('[data-testid="color-mode-downgrade-remove"]', { timeout: 5_000 });
    await page.click('[data-testid="color-mode-downgrade-remove"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
    );
    assert.equal(
      await countLayerRows(page),
      1,
      'remove color elements must delete sticker while keeping pure black text',
    );

    await page.keyboard.press('Control+z');
    await page.waitForTimeout(150);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'Ctrl+Z must restore full_color mode in 1 step',
    );
    assert.equal(
      await countLayerRows(page),
      countBeforeDowngrade,
      'Ctrl+Z must restore deleted sticker in 1 step',
    );
    checks.push({ name: 'downgrade remove color elements + Ctrl+Z 1-step undo restores everything', status: 'passed' });

    // 4. full_color -> bicolor_black_red downgrade dialog + bicolor_black_red -> monochrome downgrade dialog.
    await clickTopBarMode(page, 'bicolor_black_red');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { timeout: 5_000 });
    await page.click('[data-testid="color-mode-downgrade-convert"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'bicolor_black_red',
    );

    await page.click('[data-testid="ribbon-tab-design"]');
    await page.click('[data-testid="ribbon-design-bg-solid"]');
    await page.click('[data-testid="ribbon-design-bg-swatch-D62828"]');
    await clickTopBarMode(page, 'monochrome');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { timeout: 5_000 });
    await page.click('[data-testid="color-mode-downgrade-cancel"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    checks.push({ name: 'all 3 downgrade directions trigger confirmation dialog', status: 'passed' });

    // 5. Device switch downgrade trigger: VC-500W (full_color) -> PT-P950NW (monochrome).
    let deviceCancelReopenedBug = null;
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      mode: 'full_color',
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-sticker"]');
    await page.locator('[data-testid="ribbon-sticker-grid"] [data-testid^="ribbon-insert-sticker-"]').first().click();
    await page.waitForTimeout(150);

    await page.click('[data-testid="topbar-device-picker"]');
    await page.waitForSelector(`[data-testid="device-popover-item-${server.printers.pt.id}"]`, { timeout: 5_000 });
    await page.click(`[data-testid="device-popover-item-${server.printers.pt.id}"]`);
    await page.waitForSelector('[data-testid="color-mode-downgrade-backdrop"][data-trigger="device"]', {
      timeout: 8_000,
    });
    // Cancel device-triggered downgrade -> dialog must close without re-opening; document keeps full_color.
    await page.click('[data-testid="color-mode-downgrade-cancel"]');
    await page.waitForTimeout(450);
    const dialogStillOpen = await page.locator('[data-testid="color-mode-downgrade-dialog"]').isVisible().catch(() => false);
    if (dialogStillOpen) {
      const reopenedTrigger = await page
        .locator('[data-testid="color-mode-downgrade-backdrop"]')
        .getAttribute('data-trigger')
        .catch(() => 'unknown');
      deviceCancelReopenedBug = `Clicking cancel on device-triggered downgrade immediately re-opened dialog with data-trigger="${reopenedTrigger}"`;
      checks.push({
        name: 'device switch cancel closes downgrade dialog without re-opening',
        status: 'failed',
        evidence: deviceCancelReopenedBug,
      });
      report.recordDefect({
        severity: 'high',
        gateId: 'G4',
        title: '换机触发色彩降级弹窗点击“取消”后立刻以 trigger="supply" 二次弹出',
        steps: [
          '打开 #editor?unified=1&printer=<VC-500W>&mode=full_color&new=1 并插入 1 个彩色贴纸',
          '点击顶栏设备选择器切换至单色打印机 PT-P950NW，出现 data-trigger="device" 的降级弹窗',
          '点击“取消”按钮 (color-mode-downgrade-cancel)',
        ],
        expected: '弹窗关闭，切换至目标设备并保留文档 full_color 模式及超出耗材色彩提示，不再重复弹窗',
        actual: `点击“取消”后 cancelDowngrade() 触发 onCommitTarget -> commitSelection()，拉取实时耗材能力后无条件再次调用 requestDeviceOrSupplyChange(liveTarget, { trigger: "supply" })，导致弹窗立刻再次弹出 (data-trigger="${reopenedTrigger}")`,
        files: [
          'frontend/color-editor/src/app/use-unified-editor-wiring.ts',
          'frontend/color-editor/src/features/color-mode/use-color-mode-controller.ts',
        ],
      });
      // Dismiss the spurious second dialog so post-cancel checks and Step 6 (supply downgrade) still run.
      await page.click('[data-testid="color-mode-downgrade-cancel"]');
      await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    } else {
      checks.push({
        name: 'device switch cancel closes downgrade dialog without re-opening',
        status: 'passed',
      });
    }
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'canceling device-triggered downgrade must preserve document full_color mode',
    );
    await page.locator('[data-testid="color-mode-exceeds-supply"]').first().waitFor({ state: 'visible', timeout: 5_000 });
    checks.push({
      name: 'post-cancel state preserves full_color mode and displays exceeds-supply indicator',
      status: 'passed',
    });

    // 6. Supply change downgrade trigger: QL-820NWB roll switched from bicolor (dk_2251_bicolor) to mono (dk_2205_mono).
    // Ensure QL roll starts as dk_2251_bicolor.
    const resetRoll = await server.apiJson(`/api/printers/${encodeURIComponent(server.printers.ql.id)}/roll-kind`, {
      method: 'PUT',
      body: { roll_media_kind: 'dk_2251_bicolor' },
    });
    assert.equal(resetRoll.ok, true);

    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.ql.id,
      mode: 'bicolor_black_red',
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-design"]');
    await page.click('[data-testid="ribbon-design-bg-solid"]');
    await page.click('[data-testid="ribbon-design-bg-swatch-D62828"]');
    await page.waitForTimeout(150);

    await page.click('[data-testid="topbar-device-picker"]');
    await page.waitForSelector('[data-testid="device-popover-roll-mono"]', { timeout: 8_000 });
    await page.click('[data-testid="device-popover-roll-mono"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-backdrop"][data-trigger="supply"]', {
      timeout: 8_000,
    });
    await page.click('[data-testid="color-mode-downgrade-convert"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 5_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
      'confirming supply-triggered downgrade should convert document to monochrome',
    );
    // Single undo restores bicolor_black_red.
    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(150);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'bicolor_black_red',
      'single undo must restore bicolor_black_red after supply downgrade',
    );
    // Restore QL roll back to bicolor for subsequent tests.
    await server.apiJson(`/api/printers/${encodeURIComponent(server.printers.ql.id)}/roll-kind`, {
      method: 'PUT',
      body: { roll_media_kind: 'dk_2251_bicolor' },
    });
    checks.push({
      name: 'supply roll change (bicolor -> mono) triggers supply downgrade dialog with 1-step undo',
      status: 'passed',
    });

    if (deviceCancelReopenedBug) {
      throw new Error(deviceCancelReopenedBug);
    }

    report.recordGate({
      gateId: 'G4',
      title: '色彩模式三态规则、手动/换机/换耗材降级弹窗与一步撤销',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G4',
      title: '色彩模式三态规则、手动/换机/换耗材降级弹窗与一步撤销',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}
