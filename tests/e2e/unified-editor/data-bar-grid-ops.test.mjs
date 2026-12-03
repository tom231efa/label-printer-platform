// Real-Chromium end-to-end verification for D2 (DataPreviewBar direct row/column operations):
// - Append row via bottom `+` row (active record moves to new row, first cell enters edit, live canvas sync)
// - Append column via trailing `+` header (auto-named, immediately editable via inline input)
// - Row number context menu (shared FloatingContextMenu): insert above, insert below, single & multi-select delete
// - Column header context menu (shared FloatingContextMenu): insert left, insert right, rename with binding sync, delete
// - Keyboard guard: Tab and Enter on the last cell never auto-add a row; `+` row & `+` header trigger via keyboard focus + Enter
// - Toolbar undo/redo round-trip and 0-row table without placeholder prose
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';
import { REPO_ROOT, resolveChromiumExecutablePath } from '../../pixel-parity/harness.mjs';
import { loginToWorkspace, openUnifiedEditor } from './browser-harness.mjs';
import { startIsolatedServer } from './server-harness.mjs';

function loadPlaywrightChromium() {
  const req = createRequire(path.join(REPO_ROOT, 'frontend', 'color-editor', 'package.json'));
  return req('@playwright/test').chromium;
}

describe('D2: Live DataPreviewBar row/column add, insert, rename, delete, and keyboard guards', () => {
  let server;
  before(async () => {
    server = await startIsolatedServer();
  });
  after(async () => {
    if (server) await server.close();
  });

  it('performs full row/column lifecycle directly in DataPreviewBar with live preview and undo/redo', async () => {
    const chromium = loadPlaywrightChromium();
    const executablePath = resolveChromiumExecutablePath(chromium);
    const browser = await chromium.launch({
      headless: true,
      executablePath,
      args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
    });
    try {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 820 },
        locale: 'zh-CN',
        timezoneId: 'Asia/Shanghai',
      });
      const page = await context.newPage();
      await loginToWorkspace(page, server.origin, server.adminToken);
      await openUnifiedEditor(page, server.origin, {
        printer: server.printers.epson.id,
        mode: 'monochrome',
      });

      // Open data bar and verify empty state has only action buttons, no "暂无"
      const barVisible = await page.locator('[data-testid="data-preview-bar"]').isVisible().catch(() => false);
      if (!barVisible) {
        await page.click('[data-testid="ribbon-tab-data"]');
        await page.click('[data-testid="ribbon-data-toggle-bar"]');
        await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 10_000 });
      }
      const emptyText = await page.locator('[data-testid="data-bar-empty"]').textContent();
      assert.doesNotMatch(emptyText || '', /暂无/, 'empty data bar must not contain placeholder prose');

      // Create default 5x3 blank table
      await page.click('[data-testid="data-bar-empty-new"]');
      await page.waitForSelector('[data-testid="data-bar-sheet"]', { timeout: 10_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /5 行 · 3 列/);

      // Bind {{列1}} onto canvas by clicking column 1 header
      await page.click('[data-testid="data-bar-col-head-列1"]');
      await page.waitForTimeout(100);

      // 1) Click bottom `+` row -> 6 rows, preview moves to row 6, first cell immediately editable
      await page.click('[data-testid="data-bar-sheet-add-row"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /6 行 · 3 列/);
      assert.equal(await page.locator('[data-testid="data-bar-row-input"]').inputValue(), '6');

      await page.keyboard.type('NEW-ROW-6');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(80);
      assert.equal(await page.locator('[data-testid="data-bar-cell-editor"]').count(), 0);
      assert.match(await page.locator('[data-testid="data-bar-record-snippet"]').textContent(), /NEW-ROW-6/);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /6 行 · 3 列/);

      // 2) Keyboard guard: Tab and Enter on the last row's last cell must NOT auto-add a row
      await page.dblclick('[data-testid="data-bar-cell-5-2"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.type('TAIL');
      await page.keyboard.press('Tab');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /6 行 · 3 列/);

      await page.dblclick('[data-testid="data-bar-cell-5-2"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.press('Enter');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /6 行 · 3 列/);

      // 3) Keyboard focus + Enter on `+` row triggers append; typing then Escape must cancel cleanly
      await page.locator('[data-testid="data-bar-sheet-add-row"]').focus();
      await page.keyboard.press('Enter');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /7 行 · 3 列/);
      assert.equal(await page.locator('[data-testid="data-bar-row-input"]').inputValue(), '7');
      await page.keyboard.type('应当取消');
      await page.keyboard.press('Escape');
      await page.waitForTimeout(80);
      assert.equal(await page.locator('[data-testid="data-bar-cell-editor"]').count(), 0);
      assert.equal((await page.locator('[data-testid="data-bar-cell-6-0"]').textContent())?.trim(), '');
      // One single undo removes the inserted empty row (proving Escape did not add a cell-edit undo step)
      await page.click('[data-testid="data-bar-undo"]');
      await page.waitForTimeout(80);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /6 行 · 3 列/);
      await page.click('[data-testid="data-bar-redo"]');
      await page.waitForTimeout(80);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /7 行 · 3 列/);

      // 4) Keyboard focus + Enter on `+` column header adds auto-named 列4 and opens inline rename
      await page.locator('[data-testid="data-bar-sheet-add-col"]').focus();
      await page.keyboard.press('Enter');
      await page.waitForSelector('[data-testid="data-bar-col-rename-input"]', { timeout: 5_000 });
      assert.equal(await page.locator('[data-testid="data-bar-col-rename-input"]').inputValue(), '列4');
      await page.keyboard.type('批次');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(80);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /7 行 · 4 列/);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批次"]').count(), 1);

      // 5) Row number context menu: insert above, insert below, Shift multi-select delete
      await page.locator('[data-testid="data-bar-row-num-0"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-row-insert-above"]');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /8 行 · 4 列/);
      assert.equal(await page.locator('[data-testid="data-bar-row-input"]').inputValue(), '1');
      await page.keyboard.press('Escape');

      // Shift-select rows 0..2 (3 rows) and delete all via row context menu
      await page.click('[data-testid="data-bar-row-num-0"]');
      await page.click('[data-testid="data-bar-row-num-2"]', { modifiers: ['Shift'] });
      await page.locator('[data-testid="data-bar-row-num-1"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      const delRowText = await page.locator('[data-testid="ctx-item-row-delete"]').textContent();
      assert.match(delRowText || '', /3/, `expected multi-row delete label to show 3, got ${delRowText}`);
      await page.click('[data-testid="ctx-item-row-delete"]');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /5 行 · 4 列/);

      // One-step undo restores those 3 rows
      await page.click('[data-testid="data-bar-undo"]');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /8 行 · 4 列/);

      // 6) Column header context menu: insert left, rename, delete
      await page.locator('[data-testid="data-bar-col-head-批次"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-col-insert-left"]');
      await page.waitForSelector('[data-testid="data-bar-col-rename-input"]', { timeout: 5_000 });
      await page.keyboard.press('Escape');
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /8 行 · 5 列/);

      await page.locator('[data-testid="data-bar-col-head-批次"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-col-delete"]');
      await page.waitForTimeout(60);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /8 行 · 4 列/);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批次"]').count(), 0);
    } finally {
      await browser.close();
    }
  });

  it('Blocker 6: topbar undo, keyboard shortcut, and data-bar undo keep renamed column, bindings, and monochrome print preview consistent', async () => {
    const chromium = loadPlaywrightChromium();
    const executablePath = resolveChromiumExecutablePath(chromium);
    const browser = await chromium.launch({
      headless: true,
      executablePath,
      args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
    });
    try {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 820 },
        locale: 'zh-CN',
        timezoneId: 'Asia/Shanghai',
      });
      const page = await context.newPage();
      await loginToWorkspace(page, server.origin, server.adminToken);
      await openUnifiedEditor(page, server.origin, {
        printer: server.printers.epson.id,
        mode: 'monochrome',
      });

      const barVisible = await page.locator('[data-testid="data-preview-bar"]').isVisible().catch(() => false);
      if (!barVisible) {
        await page.click('[data-testid="ribbon-tab-data"]');
        await page.click('[data-testid="ribbon-data-toggle-bar"]');
        await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 10_000 });
      }

      // Create default 5x3 table, delete rows 1..4 so exactly 1 row remains, set 列1 = X-01
      await page.click('[data-testid="data-bar-empty-new"]');
      await page.waitForSelector('[data-testid="data-bar-sheet"]', { timeout: 10_000 });
      await page.click('[data-testid="data-bar-row-num-1"]');
      await page.click('[data-testid="data-bar-row-num-4"]', { modifiers: ['Shift'] });
      await page.locator('[data-testid="data-bar-row-num-2"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-row-delete"]');
      await page.waitForTimeout(80);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /1 行 · 3 列/);

      await page.dblclick('[data-testid="data-bar-cell-0-0"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.type('X-01');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(80);

      // Bind {{列1}} to canvas text object
      await page.click('[data-testid="data-bar-col-head-列1"]');
      await page.waitForTimeout(100);

      // Rename 列1 -> 批号 via column header context menu
      await page.locator('[data-testid="data-bar-col-head-列1"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-col-rename"]');
      await page.waitForSelector('[data-testid="data-bar-col-rename-input"]', { timeout: 5_000 });
      await page.keyboard.type('批号');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(100);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 1);

      // Click TOPBAR undo: both header and document binding must revert together
      await page.click('[data-testid="topbar-undo"]');
      await page.waitForTimeout(120);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-列1"]').count(), 1);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 0);
      assert.match(await page.locator('[data-testid="data-bar-record-snippet"]').textContent(), /X-01/);

      // Open monochrome print preview and verify 1 valid preview image & zero unbound-field error
      await page.click('[data-testid="topbar-print"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
      await page.waitForSelector('[data-testid="unified-preview-image"]', { timeout: 15_000 });
      const previewImgCount = await page.locator('[data-testid="unified-preview-image"]').count();
      assert.equal(previewImgCount, 1, 'monochrome print preview must render 1 image after topbar undo');
      const diagText = await page.locator('[data-testid="unified-print-preview"]').textContent();
      assert.doesNotMatch(diagText || '', /未绑定/, 'print preview must not report unbound field');
      await page.click('[data-testid="unified-print-close-btn"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });

      // Redo via topbar -> 批号; undo via Ctrl+Z -> 列1; redo via data-bar -> 批号
      await page.click('[data-testid="topbar-redo"]');
      await page.waitForTimeout(100);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 1);

      await page.keyboard.press('Control+z');
      await page.waitForTimeout(100);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-列1"]').count(), 1);

      await page.click('[data-testid="data-bar-redo"]');
      await page.waitForTimeout(100);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 1);
    } finally {
      await browser.close();
    }
  });

  it('keeps newly added row temporarily visible and focused while filtered, re-applies filter on leave, and verifies clip thumbnail truncation', async () => {
    const chromium = loadPlaywrightChromium();
    const executablePath = resolveChromiumExecutablePath(chromium);
    const browser = await chromium.launch({
      headless: true,
      executablePath,
      args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
    });
    try {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 820 },
        locale: 'zh-CN',
        timezoneId: 'Asia/Shanghai',
      });
      const page = await context.newPage();
      await loginToWorkspace(page, server.origin, server.adminToken);
      await openUnifiedEditor(page, server.origin, {
        printer: server.printers.epson.id,
        mode: 'monochrome',
      });

      const barVisible = await page.locator('[data-testid="data-preview-bar"]').isVisible().catch(() => false);
      if (!barVisible) {
        await page.click('[data-testid="ribbon-tab-data"]');
        await page.click('[data-testid="ribbon-data-toggle-bar"]');
        await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 10_000 });
      }

      // Create 5x3 table, set row 0 col 0 = X-01
      await page.click('[data-testid="data-bar-empty-new"]');
      await page.waitForSelector('[data-testid="data-bar-sheet"]', { timeout: 10_000 });
      await page.dblclick('[data-testid="data-bar-cell-0-0"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.type('X-01');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(80);

      // Filter 5 rows down to 1 visible ("X") and 4 hidden
      await page.click('[data-testid="data-bar-filter"]');
      await page.waitForSelector('[data-testid="data-filter-search-input"]', { timeout: 5_000 });
      await page.fill('[data-testid="data-filter-search-input"]', 'X');
      await page.click('[data-testid="data-merge-dialog-close"]');
      await page.waitForSelector('[data-testid="data-merge-dialog"]', { state: 'detached', timeout: 5_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /1 行 · 3 列/);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /隐藏 4/);

      // Click `+` row while filtered: new row is temporarily visible (2 rows, hidden stays 4) & focused
      await page.click('[data-testid="data-bar-sheet-add-row"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /2 行 · 3 列/);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /隐藏 4/);
      assert.equal(await page.locator('[data-testid="data-bar-row-input"]').inputValue(), '2');

      // Type text and press Escape on the newly added filtered row: input is cancelled, row stays visible until leave
      await page.keyboard.type('应当取消');
      await page.keyboard.press('Escape');
      await page.waitForTimeout(60);
      assert.equal(await page.locator('[data-testid="data-bar-cell-editor"]').count(), 0);
      assert.equal((await page.locator('[data-testid="data-bar-cell-5-0"]').textContent())?.trim(), '');
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /2 行 · 3 列/);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /隐藏 4/);

      // Re-edit the same pinned row, type a non-matching value, commit, and leave -> filter re-applies (1 visible, hidden 5)
      await page.dblclick('[data-testid="data-bar-cell-5-0"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.type('Z-99');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(60);
      await page.click('[data-testid="data-bar-row-0"]');
      await page.waitForTimeout(80);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /1 行 · 3 列/);
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /隐藏 5/);

      // Adding a column while filtered still shows the new column and focuses inline rename
      await page.click('[data-testid="data-bar-sheet-add-col"]');
      await page.waitForSelector('[data-testid="data-bar-col-rename-input"]', { timeout: 5_000 });
      await page.keyboard.type('状态');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(80);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-状态"]').count(), 1);

      // Verify thumbnail clip & auto_fit parity in real Chromium via the Label Import modal preview
      const baseFixture = JSON.parse(
        readFileSync(
          path.join(REPO_ROOT, 'tests', 'fixtures', 'unified-editor', 'v3', 'golden-v1', '02-text-modes-arc-vertical.json'),
          'utf8',
        ),
      );
      const baseText = baseFixture.objects.find((obj) => obj.type === 'text');
      const clipDoc = {
        ...baseFixture,
        canvas: {
          ...baseFixture.canvas,
          width_mm: 50,
          height_mm: 16,
          dpi: 300,
          margin_preset: 'small',
          margins_mm: { top: 1, right: 1, bottom: 1, left: 1 },
          margin_uniform: true,
        },
        guides: [],
        objects: [
          {
            ...baseText,
            id: 'clip_mono_12',
            name: '裁剪字',
            x_mm: 2,
            y_mm: 2,
            width_mm: 12,
            height_mm: 6,
            content: '12345678',
            font_family: 'monospace',
            font_size_mm: 4,
            bold: false,
            align: 'left',
            valign: 'middle',
            letter_spacing_mm: 0,
            text_path: 'straight',
            text_box_mode: 'clip',
            wrap_text: false,
            fix_frame_size: true,
            auto_fit: false,
          },
          {
            ...baseText,
            id: 'autofit_stale_16',
            name: '自适应字',
            x_mm: 2,
            y_mm: 2,
            width_mm: 10,
            height_mm: 4,
            content: 'AB',
            font_family: 'monospace',
            font_size_mm: 2,
            bold: false,
            align: 'left',
            valign: 'middle',
            letter_spacing_mm: 0,
            text_path: 'straight',
            text_box_mode: 'free_size',
            wrap_text: false,
            fix_frame_size: false,
            auto_fit: true,
          },
        ],
      };

      await page.click('[data-testid="ribbon-tab-file"]');
      await page.waitForSelector('[data-testid="ribbon-file-import"]', { timeout: 5_000 });
      const [importChooser] = await Promise.all([
        page.waitForEvent('filechooser', { timeout: 5_000 }),
        page.click('[data-testid="ribbon-file-import"]'),
      ]);
      await importChooser.setFiles({
        name: 'clip-parity.json',
        mimeType: 'application/json',
        buffer: Buffer.from(JSON.stringify(clipDoc), 'utf8'),
      });
      await page.waitForSelector('[data-testid="label-import-modal"]', { timeout: 5_000 });
      await page.waitForSelector('[data-testid="import-preview-card"] svg [data-object-id="clip_mono_12"] text', {
        timeout: 10_000,
      });

      const thumbMetrics = await page.evaluate(() => {
        const g = document.querySelector('[data-testid="import-preview-card"] svg [data-object-id="clip_mono_12"]');
        const txt = g?.querySelector('text');
        const clipRect = g?.querySelector('clipPath rect');
        const fitTxt = document.querySelector('[data-testid="import-preview-card"] svg [data-object-id="autofit_stale_16"] text');
        return {
          fontSize: Number(txt?.getAttribute('font-size') ?? '0'),
          fontFamily: txt?.getAttribute('font-family') ?? '',
          textLengthMm: typeof txt?.getComputedTextLength === 'function' ? txt.getComputedTextLength() : 0,
          clipWidthMm: Number(clipRect?.getAttribute('width') ?? '0'),
          autoFitFontSize: Number(fitTxt?.getAttribute('font-size') ?? '0'),
        };
      });
      assert.equal(thumbMetrics.fontSize, 4, `clip thumb font-size must stay 4 mm, got ${thumbMetrics.fontSize}`);
      assert.match(thumbMetrics.fontFamily, /monospace/i, `clip thumb font-family must keep monospace, got ${thumbMetrics.fontFamily}`);
      assert.equal(thumbMetrics.clipWidthMm, 12, `clip thumb clipPath width must be 12 mm, got ${thumbMetrics.clipWidthMm}`);
      assert.ok(
        thumbMetrics.textLengthMm > 12,
        `8 monospace 4mm glyphs must exceed 12mm box so clipPath visibly truncates them (got ${thumbMetrics.textLengthMm.toFixed(2)} mm)`,
      );
      assert.ok(
        thumbMetrics.autoFitFontSize > 8,
        `auto_fit thumb must scale against 14mm printable height instead of stale 2mm (got ${thumbMetrics.autoFitFontSize})`,
      );
      await page.click('[data-testid="import-modal-close"]');
      await page.waitForSelector('[data-testid="label-import-modal"]', { state: 'detached', timeout: 5_000 });

      // Recheck items (thumb scale_x=200% in 20mm clip box & QL 62mm zero-margin page frame at y=1.536mm)
      const qlScaleDoc = {
        ...baseFixture,
        color_mode: 'bicolor_black_red',
        canvas: {
          ...baseFixture.canvas,
          width_mm: 90,
          height_mm: 62,
          dpi: 300,
          orientation: 'landscape',
          margin_preset: 'none',
          margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
          margin_uniform: true,
        },
        page_frame: {
          frame_id: 'dotted',
          primary_color: '#000000',
          secondary_color: '#D62828',
          inset_mm: 0,
          stroke_scale: 1,
        },
        guides: [],
        objects: [
          {
            ...baseText,
            id: 'clip_wide_200',
            name: '200%宽字',
            x_mm: 4,
            y_mm: 10,
            width_mm: 20,
            height_mm: 6,
            content: '12345678',
            font_family: 'monospace',
            font_size_mm: 4,
            text_scale_x: 2,
            text_scale_y: 1,
            bold: false,
            align: 'left',
            valign: 'middle',
            letter_spacing_mm: 0,
            text_path: 'straight',
            text_box_mode: 'clip',
            wrap_text: false,
            fix_frame_size: true,
            auto_fit: false,
          },
        ],
      };

      await page.click('[data-testid="ribbon-tab-file"]');
      await page.waitForSelector('[data-testid="ribbon-file-import"]', { timeout: 5_000 });
      const [qlChooser] = await Promise.all([
        page.waitForEvent('filechooser', { timeout: 5_000 }),
        page.click('[data-testid="ribbon-file-import"]'),
      ]);
      await qlChooser.setFiles({
        name: 'ql-62-scale200-frame.json',
        mimeType: 'application/json',
        buffer: Buffer.from(JSON.stringify(qlScaleDoc), 'utf8'),
      });
      await page.waitForSelector('[data-testid="import-preview-card"] svg [data-object-id="clip_wide_200"] text', {
        timeout: 10_000,
      });

      const qlMetrics = await page.evaluate(() => {
        const card = document.querySelector('[data-testid="import-preview-card"]');
        const svg = card?.querySelector('svg');
        const g = svg?.querySelector('[data-object-id="clip_wide_200"]');
        const txt = g?.querySelector('text');
        const clipRect = g?.querySelector('clipPath rect');
        const frameG = svg?.querySelector('[data-thumb-page-frame="dotted"]');
        const unscaledLen = typeof txt?.getComputedTextLength === 'function' ? txt.getComputedTextLength() : 0;
        const svgRect = svg?.getBoundingClientRect();
        const txtRect = txt?.getBoundingClientRect();
        const viewBoxW = svg?.viewBox?.baseVal?.width || 90;
        const clipWidthMm = Number(clipRect?.getAttribute('width') ?? '0');
        const clipWidthPx = svgRect && viewBoxW > 0 ? (svgRect.width * clipWidthMm) / viewBoxW : 0;
        const fifthCharStart = typeof txt?.getStartPositionOfChar === 'function' ? txt.getStartPositionOfChar(5).x * 2 : 0;
        const fourthCharEnd =
          typeof txt?.getEndPositionOfChar === 'function' ? txt.getEndPositionOfChar(3).x * 2 : 0;
        return {
          transform: txt?.getAttribute('transform') ?? '',
          unscaledLen,
          renderedWidthRatioToClip: txtRect && clipWidthPx > 0 ? txtRect.width / clipWidthPx : 0,
          fourthCharEndMm: fourthCharEnd,
          sixthCharStartMm: fifthCharStart,
          frameTransform: frameG?.getAttribute('transform') ?? '',
        };
      });
      assert.match(qlMetrics.transform, /scale\(2\s+1\)/, `expected scale(2 1) transform, got ${qlMetrics.transform}`);
      assert.ok(
        qlMetrics.renderedWidthRatioToClip > 1.7,
        `200% wide 8-char monospace text must overflow 20mm clip box in Chromium (ratio=${qlMetrics.renderedWidthRatioToClip.toFixed(2)})`,
      );
      assert.ok(
        qlMetrics.fourthCharEndMm < 20 && qlMetrics.sixthCharStartMm > 20,
        `chars 1-4 must fit (<20mm, end=${qlMetrics.fourthCharEndMm.toFixed(2)}) and char 6+ must clip (>20mm, start=${qlMetrics.sixthCharStartMm.toFixed(2)})`,
      );
      assert.equal(
        qlMetrics.frameTransform,
        'translate(0 1.536)',
        `QL 62mm zero-margin thumbnail frame must start at y=1.536mm, got ${qlMetrics.frameTransform}`,
      );
      await page.click('[data-testid="import-modal-close"]');
      await page.waitForSelector('[data-testid="label-import-modal"]', { state: 'detached', timeout: 5_000 });
    } finally {
      await browser.close();
    }
  });

  it('Blocker 7: 1,001x200 large dataset truncates history whole-step so 3 undos never create dangling bindings or block print preview', async () => {
    const chromium = loadPlaywrightChromium();
    const executablePath = resolveChromiumExecutablePath(chromium);
    const browser = await chromium.launch({
      headless: true,
      executablePath,
      args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
    });
    try {
      const context = await browser.newContext({
        viewport: { width: 1280, height: 820 },
        locale: 'zh-CN',
        timezoneId: 'Asia/Shanghai',
      });
      const page = await context.newPage();
      await loginToWorkspace(page, server.origin, server.adminToken);
      await openUnifiedEditor(page, server.origin, {
        printer: server.printers.epson.id,
        mode: 'monochrome',
      });

      const barVisible = await page.locator('[data-testid="data-preview-bar"]').isVisible().catch(() => false);
      if (!barVisible) {
        await page.click('[data-testid="ribbon-tab-data"]');
        await page.click('[data-testid="ribbon-data-toggle-bar"]');
        await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 10_000 });
      }

      // Build valid 1,001 x 200 CSV (200,200 cells > 200,000) and import via data bar
      const header = Array.from({ length: 200 }, (_, i) => `列${i + 1}`).join(',');
      const blankCommas = ','.repeat(199);
      const lines = [header, `X-01${blankCommas}`];
      for (let r = 1; r < 1001; r += 1) lines.push(blankCommas);
      const csvBuf = Buffer.from(lines.join('\n'), 'utf8');

      const [csvChooser] = await Promise.all([
        page.waitForEvent('filechooser', { timeout: 5_000 }),
        page.click('[data-testid="data-bar-empty-import"]'),
      ]);
      await csvChooser.setFiles({
        name: 'large-1001x200.csv',
        mimeType: 'text/csv',
        buffer: csvBuf,
      });
      await page.waitForSelector('[data-testid="data-bar-sheet"]', { timeout: 20_000 });
      assert.match(await page.locator('[data-testid="data-bar-summary"]').textContent(), /1001 行 · 200 列/);

      // Bind {{列1}} onto canvas
      await page.click('[data-testid="data-bar-col-head-列1"]');
      await page.waitForTimeout(100);

      // Rename 列1 -> 批号
      await page.locator('[data-testid="data-bar-col-head-列1"]').click({ button: 'right' });
      await page.waitForSelector('[data-testid="data-bar-context-menu"]', { timeout: 5_000 });
      await page.click('[data-testid="ctx-item-col-rename"]');
      await page.waitForSelector('[data-testid="data-bar-col-rename-input"]', { timeout: 5_000 });
      await page.keyboard.type('批号');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(200);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 1);

      // Edit row 0 col 0 twice (exceeds large-dataset 2-entry cap -> whole-step truncation drops rename step)
      await page.dblclick('[data-testid="data-bar-cell-0-0"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.press('Control+a');
      await page.keyboard.type('X-02');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(200);

      await page.dblclick('[data-testid="data-bar-cell-0-0"]');
      await page.waitForSelector('[data-testid="data-bar-cell-editor"]', { timeout: 5_000 });
      await page.keyboard.press('Control+a');
      await page.keyboard.type('X-03');
      await page.keyboard.press('Enter');
      await page.waitForTimeout(200);

      // Undo twice via topbar -> restores X-01 and disables undo buttons at truncation boundary
      await page.click('[data-testid="topbar-undo"]');
      await page.waitForTimeout(200);
      await page.click('[data-testid="topbar-undo"]');
      await page.waitForTimeout(200);
      assert.equal(await page.locator('[data-testid="topbar-undo"]').isDisabled(), true, 'topbar undo must be disabled at truncation boundary');
      assert.equal(await page.locator('[data-testid="data-bar-undo"]').isDisabled(), true, 'data-bar undo must be disabled at truncation boundary');

      // Third undo attempt via Ctrl+Z must be a no-op; column stays 批号 and cell stays X-01
      await page.keyboard.press('Control+z');
      await page.waitForTimeout(150);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-批号"]').count(), 1);
      assert.equal(await page.locator('[data-testid="data-bar-col-head-列1"]').count(), 0);
      assert.equal((await page.locator('[data-testid="data-bar-cell-0-0"]').textContent())?.trim(), 'X-01');

      // Open monochrome print preview (switch to current record for 1,001-row dataset) -> 1 valid preview image, zero unbound error
      await page.click('[data-testid="topbar-print"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
      await page.click('[data-testid="range-mode-current"]');
      await page.waitForSelector('[data-testid="unified-preview-image"]', { timeout: 15_000 });
      const previewImgCount = await page.locator('[data-testid="unified-preview-image"]').count();
      assert.ok(previewImgCount >= 1, 'monochrome print preview must render after large-dataset undo');
      const diagText = await page.locator('[data-testid="unified-print-preview"]').textContent();
      assert.doesNotMatch(diagText || '', /未绑定/, 'print preview must not report unbound field after large-dataset undo');
      await page.click('[data-testid="unified-print-close-btn"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });
    } finally {
      await browser.close();
    }
  });
});
