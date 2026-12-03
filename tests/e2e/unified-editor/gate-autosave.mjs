// Gate G12: End-to-end headless Chromium verification for UF-01 (debounced draft autosave,
// blank-canvas zero-write guard, replace-document protection, unsaved print source_ref + #jobs jump-back),
// UF-03 (truthful status bar save states & clickable draft restore entry), and UF-16
// (legacy #color-editor?printer=... redirect honoring color mode when a monochrome doc is open).
import assert from 'node:assert/strict';
import path from 'node:path';
import { openUnifiedEditor } from './browser-harness.mjs';

function extractList(data) {
  if (Array.isArray(data)) return data;
  if (Array.isArray(data?.items)) return data.items;
  if (Array.isArray(data?.jobs)) return data.jobs;
  return [];
}

async function clearAllServerDrafts(server) {
  const listRes = await server.apiJson('/api/drafts?editor_kind=all');
  if (!listRes.ok) return;
  for (const item of extractList(listRes.data)) {
    const kind = item.editor_kind || 'unified';
    await server.apiJson(
      `/api/drafts/${encodeURIComponent(item.id)}?revision=${encodeURIComponent(item.revision)}&editor_kind=${encodeURIComponent(kind)}`,
      { method: 'DELETE' },
    );
  }
}

async function maybeShot(page, name) {
  const dir = process.env.UF_VISUAL_SCREENSHOT_DIR;
  if (!dir) return;
  await page.screenshot({ path: path.join(dir, name), fullPage: false });
}

export async function runAutosaveStatusAndColorRedirectGate({ page, server, session, report }) {
  const started = Date.now();
  const checks = [];
  const check = async (name, fn) => {
    const t0 = Date.now();
    await fn();
    checks.push({ name, passed: true, durationMs: Date.now() - t0 });
  };

  session.setSection('G12-autosave-status-uf16');
  const ptId = server.printers.pt.id;
  const vcId = server.printers.vc.id;

  let firstDraftId = '';
  let printedJobId = '';

  try {
    await check('UF-01/UF-03: blank untouched canvas shows 未存为模板 and writes 0 drafts', async () => {
      await clearAllServerDrafts(server);
      await openUnifiedEditor(page, server.origin, {
        printer: ptId,
        mode: 'monochrome',
        new: '1',
      });

      const draftText = page.getByTestId('status-bar-draft-text');
      await draftText.waitFor({ state: 'visible', timeout: 10_000 });
      assert.equal((await draftText.textContent())?.trim(), '未存为模板');
      assert.equal(await page.getByTestId('status-bar-open-drafts').count(), 0);
      await maybeShot(page, '01-blank-no-drafts.png');

      // Wait longer than the 1500ms autosave debounce: untouched blank canvas must stay at 0 drafts.
      await page.waitForTimeout(2100);
      const listRes = await server.apiJson('/api/drafts?editor_kind=all');
      assert.equal(listRes.ok, true);
      assert.equal(extractList(listRes.data).length, 0, 'blank untouched doc must not create drafts');
    });

    await check('UF-01/UF-03: editing shows 未保存 then auto-saves after 1500ms to 草稿已保存 HH:MM', async () => {
      await page.getByTestId('ribbon-tab-insert').click();
      await page.getByTestId('ribbon-insert-text').click();

      const draftText = page.getByTestId('status-bar-draft-text');
      assert.equal((await draftText.textContent())?.trim(), '未保存');

      await page.waitForFunction(
        () => {
          const el = document.querySelector('[data-testid="status-bar-draft-text"]');
          return /^草稿已保存 \d{2}:\d{2}$/.test((el?.textContent || '').trim());
        },
        null,
        { timeout: 6000 },
      );
      await maybeShot(page, '02-draft-autosaved.png');

      const listRes = await server.apiJson('/api/drafts?editor_kind=all');
      assert.equal(listRes.ok, true);
      const drafts = extractList(listRes.data);
      assert.equal(drafts.length, 1, 'expected exactly 1 autosaved unified draft');
      assert.equal(drafts[0].editor_kind, 'unified');
      firstDraftId = drafts[0].id;
    });

    await check('UF-01: restoring same dirty draft prompts confirm dialog without overwriting draft', async () => {
      // Trigger a fresh unsaved edit and open DraftsModal before 1500ms debounce fires.
      await page.getByTestId('ribbon-tab-insert').click();
      await page.getByTestId('ribbon-insert-text').click();
      assert.equal((await page.getByTestId('status-bar-draft-text').textContent())?.trim(), '未保存');

      await page.getByTestId('ribbon-tab-file').click();
      await page.getByTestId('ribbon-file-drafts').click();
      await page.getByTestId('drafts-modal').waitFor({ state: 'visible', timeout: 8000 });

      const restoreBtn = page.getByTestId(`draft-restore-${firstDraftId}`);
      await restoreBtn.waitFor({ state: 'visible', timeout: 8000 });
      await restoreBtn.click();

      const askDialog = page.locator('dialog.ask-dialog[open]');
      await askDialog.waitFor({ state: 'visible', timeout: 5000 });
      assert.match((await askDialog.textContent()) || '', /当前修改未保存，恢复将覆盖/);
      await maybeShot(page, '03-same-draft-confirm-dialog.png');

      // Cancel keeps edits intact and closes confirm dialog.
      await askDialog.locator('button[value="no"]').click();
      await askDialog.waitFor({ state: 'hidden', timeout: 5000 });
      await page.getByTestId('drafts-modal-close').click();
      await page.getByTestId('drafts-modal').waitFor({ state: 'hidden', timeout: 5000 });
    });

    await check('UF-01/UF-03: 新建 silently preserves dirty doc to draft and status bar shows 1 份草稿 + 恢复', async () => {
      // Make sure there is unsaved work right before clicking 新建.
      await page.getByTestId('ribbon-tab-insert').click();
      await page.getByTestId('ribbon-insert-text').click();
      await page.getByTestId('ribbon-tab-file').click();
      await page.getByTestId('ribbon-file-new').click();

      await page.waitForFunction(
        () => {
          const el = document.querySelector('[data-testid="status-bar-draft-text"]');
          return /^\d+ 份草稿$/.test((el?.textContent || '').trim());
        },
        null,
        { timeout: 6000 },
      );
      const restoreBtn = page.getByTestId('status-bar-open-drafts');
      await restoreBtn.waitFor({ state: 'visible', timeout: 5000 });
      assert.equal((await restoreBtn.textContent())?.trim(), '恢复');
      await maybeShot(page, '04-blank-with-drafts-restore.png');

      // Clicking 恢复 opens DraftsModal.
      await restoreBtn.click();
      await page.getByTestId('drafts-modal').waitFor({ state: 'visible', timeout: 6000 });
      await page.getByTestId('drafts-modal-close').click();
      await page.getByTestId('drafts-modal').waitFor({ state: 'hidden', timeout: 5000 });
    });

    await check('UF-01: printing unsaved doc attaches draft_id + editor_kind=unified and #jobs 编辑 reopens it', async () => {
      const beforeJobsRes = await server.apiJson('/api/jobs?limit=30');
      const beforeIds = new Set(extractList(beforeJobsRes.data).map((j) => j.id));

      // Add a text object and immediately print without waiting for 1500ms autosave.
      await page.getByTestId('ribbon-tab-insert').click();
      await page.getByTestId('ribbon-insert-text').click();
      assert.equal((await page.getByTestId('status-bar-draft-text').textContent())?.trim(), '未保存');

      await page.getByTestId('topbar-print').click();
      const printDialog = page.getByTestId('unified-print-dialog');
      await printDialog.waitFor({ state: 'visible', timeout: 10_000 });
      const submitBtn = page.getByTestId('uprint-submit-btn');
      await page.waitForFunction(
        () => {
          const btn = document.querySelector('[data-testid="uprint-submit-btn"]');
          return Boolean(btn && !btn.hasAttribute('disabled'));
        },
        null,
        { timeout: 15_000 },
      );
      await submitBtn.click();
      await printDialog.waitFor({ state: 'hidden', timeout: 15_000 });

      // Verify backend job recorded source_ref with draft_id and editor_kind="unified".
      let newJob = null;
      const deadline = Date.now() + 10_000;
      while (Date.now() < deadline && !newJob) {
        const jobsRes = await server.apiJson('/api/jobs?limit=30');
        const created = extractList(jobsRes.data).find((j) => !beforeIds.has(j.id));
        if (created) newJob = created;
        else await page.waitForTimeout(150);
      }
      assert.ok(newJob, 'expected native print job to be created');
      printedJobId = newJob.id;
      const sourceRef = newJob.native?.source_ref || newJob.source_ref;
      assert.ok(sourceRef?.draft_id, `expected source_ref.draft_id on job ${printedJobId}, got ${JSON.stringify(sourceRef)}`);
      assert.equal(sourceRef.editor_kind, 'unified');

      // Navigate to #jobs and verify 编辑 button is present and jumps back to the saved draft.
      await page.evaluate(() => {
        location.hash = '#jobs';
      });
      await page.waitForSelector('#view-jobs:not([hidden])', { timeout: 10_000 });
      const editBtn = page.locator(`[data-job-command="edit"][data-id="${printedJobId}"]`);
      await editBtn.waitFor({ state: 'visible', timeout: 10_000 });
      await maybeShot(page, '05-jobs-edit-button.png');

      await editBtn.click();
      await page.waitForSelector(
        '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
        { timeout: 15_000 },
      );
      await page.waitForFunction(
        () => {
          const el = document.querySelector('[data-testid="status-bar-draft-text"]');
          return /^草稿已保存 \d{2}:\d{2}$/.test((el?.textContent || '').trim());
        },
        null,
        { timeout: 8000 },
      );
    });

    await check('UF-03: saving as template updates bottom status bar cleanly to 已保存', async () => {
      await page.getByTestId('topbar-save').click();
      await page.waitForFunction(
        () => {
          const el = document.querySelector('[data-testid="status-bar-draft-text"]');
          return (el?.textContent || '').trim() === '已保存';
        },
        null,
        { timeout: 8000 },
      );
      await maybeShot(page, '06-template-saved.png');
    });

    await check('UF-16: #color-editor?printer={vcId} upgrades open monochrome doc to full_color losslessly', async () => {
      const appRoot = page.getByTestId('unified-editor-app');
      assert.equal(await appRoot.getAttribute('data-color-mode'), 'monochrome');

      // Navigate to legacy #color-editor?printer={vcId} while non-blank monochrome doc is open.
      await page.evaluate((targetVcId) => {
        location.hash = `#color-editor?printer=${encodeURIComponent(targetVcId)}`;
      }, vcId);

      await page.waitForFunction(
        () => {
          const root = document.querySelector('[data-testid="unified-editor-app"]');
          return root?.getAttribute('data-color-mode') === 'full_color';
        },
        null,
        { timeout: 10_000 },
      );
      assert.equal(
        await page.evaluate(() => location.hash),
        `#editor?printer=${encodeURIComponent(vcId)}`,
      );
      assert.equal((await page.getByTestId('status-bar-color-mode').textContent())?.trim(), '彩色');
      await maybeShot(page, '07-uf16-color-redirect.png');
    });

    report.recordGate({
      gateId: 'G12',
      title: '自动草稿保存、防丢稿保护、真实状态栏文案与 #color-editor 彩色意图回归（UF-01/UF-03/UF-16）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G12',
      title: '自动草稿保存、防丢稿保护、真实状态栏文案与 #color-editor 彩色意图回归（UF-01/UF-03/UF-16）',
      status: 'failed',
      durationMs: Date.now() - started,
      error: String(err?.message || err),
      checks,
    });
    throw err;
  }
}
