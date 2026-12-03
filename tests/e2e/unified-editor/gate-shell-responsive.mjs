// Gate G1-shell-responsive: verifies V-02 (topbar non-overlap & clickability across 3 widths x 2 zooms),
// V-14 (canvas minimum usable width + priority sidebar auto-collapse & overlay mode),
// V-12 (left-aligned layer names & unclipped 1280px layers toolbar),
// V-11 (asset drawer Escape dismissal + trigger focus restoration),
// and V-19 (topbar print-settings styling & Design/Page/View ribbon consistency).
import assert from 'node:assert/strict';
import { openUnifiedEditor } from './browser-harness.mjs';

const VIEWPORT_ZOOM_MATRIX = [
  { name: '1920x1080@100%', width: 1920, height: 1080 },
  { name: '1440x900@100%', width: 1440, height: 900 },
  { name: '1280x800@100%', width: 1280, height: 800 },
  { name: '1024x768@100%', width: 1024, height: 768 },
  { name: '1920x1080@150%', width: 1280, height: 720 },
  { name: '1440x900@150%', width: 960, height: 600 },
  { name: '1280x800@150%', width: 853, height: 533 },
];

const MIN_USABLE_CANVAS_WIDTH_PX = 560;

async function measureTopBarAndCanvas(page) {
  return page.evaluate(() => {
    const header = document.querySelector('[data-testid="unified-top-action-bar"]');
    const shell = document.querySelector('[data-testid="unified-editor-shell"]');
    const canvas = document.querySelector('[data-testid="unified-shell-canvas"]');
    if (!header || !shell || !canvas) {
      return { ok: false, reason: 'missing shell elements' };
    }
    const hRect = header.getBoundingClientRect();
    const hMidY = hRect.top + hRect.height / 2;

    const selectors = [
      '[data-testid="topbar-toggle-layers"]',
      '[data-testid="topbar-doc-title"]',
      '[data-testid="topbar-undo"]',
      '[data-testid="topbar-redo"]',
      '[data-testid="topbar-color-mode-slot"] [data-testid="color-mode-switcher"]',
      '[data-testid="topbar-device-picker"]',
      '[data-testid="topbar-print-quick-settings"]',
      '[data-testid="topbar-save"]',
      '[data-testid="topbar-print"]',
      '[data-testid="topbar-toggle-inspector"]',
    ];

    const items = selectors
      .map((sel) => {
        const el = document.querySelector(sel);
        if (!el) return null;
        const r = el.getBoundingClientRect();
        const cx = Math.min(window.innerWidth - 1, Math.max(0, r.left + r.width / 2));
        const cy = Math.min(window.innerHeight - 1, Math.max(0, r.top + r.height / 2));
        const hit = document.elementFromPoint(cx, cy);
        const hitSelf = Boolean(hit && (hit === el || el.contains(hit)));
        return {
          id: el.getAttribute('data-testid') || sel,
          left: r.left,
          right: r.right,
          top: r.top,
          bottom: r.bottom,
          width: r.width,
          height: r.height,
          midY: r.top + r.height / 2,
          hitSelf,
          hitTarget: hit?.closest('[data-testid]')?.getAttribute('data-testid') || hit?.tagName || 'none',
        };
      })
      .filter(Boolean);

    const overlaps = [];
    for (let i = 0; i < items.length; i += 1) {
      for (let j = i + 1; j < items.length; j += 1) {
        const a = items[i];
        const b = items[j];
        const ox = Math.min(a.right, b.right) - Math.max(a.left, b.left);
        const oy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
        if (ox > 1 && oy > 1) {
          overlaps.push(`${a.id}<->${b.id}(${Math.round(ox)}x${Math.round(oy)})`);
        }
      }
    }

    const clipped = items
      .filter(
        (it) =>
          it.width < 12 ||
          it.left < hRect.left - 1 ||
          it.right > hRect.right + 1 ||
          it.top < hRect.top - 1 ||
          it.bottom > hRect.bottom + 1,
      )
      .map((it) => `${it.id}(${Math.round(it.left)}..${Math.round(it.right)} w=${Math.round(it.width)})`);

    const wrapped = items
      .filter((it) => Math.abs(it.midY - hMidY) > 8)
      .map((it) => `${it.id}(dy=${Math.round(Math.abs(it.midY - hMidY))})`);

    const blocked = items
      .filter((it) => !it.hitSelf)
      .map((it) => `${it.id}<-${it.hitTarget}`);

    // Compute unoccluded canvas width by subtracting any visible overlay panes covering the canvas.
    const cRect = canvas.getBoundingClientRect();
    let visLeft = cRect.left;
    let visRight = cRect.right;
    for (const overlaySel of [
      '[data-testid="unified-shell-layers"]',
      '[data-testid="unified-shell-left-drawer"]',
      '[data-testid="unified-shell-inspector"]',
    ]) {
      const pane = document.querySelector(overlaySel);
      if (!pane) continue;
      const st = getComputedStyle(pane);
      if (st.display === 'none' || st.visibility === 'hidden') continue;
      if (st.position !== 'absolute' && st.position !== 'fixed') continue;
      const pRect = pane.getBoundingClientRect();
      if (pRect.width <= 0) continue;
      if (pRect.left <= cRect.left + 2) {
        visLeft = Math.max(visLeft, pRect.right);
      } else if (pRect.right >= cRect.right - 2) {
        visRight = Math.min(visRight, pRect.left);
      }
    }

    const redoEl = document.querySelector('[data-testid="topbar-redo"]');
    const dividerEl = document.querySelector('[data-testid="topbar-color-mode-divider"]');
    const colorSlotEl = document.querySelector('[data-testid="topbar-color-mode-slot"]');
    const leftGroupEl = header.firstElementChild;
    const redoRect = redoEl?.getBoundingClientRect() ?? null;
    const dividerRect = dividerEl?.getBoundingClientRect() ?? null;
    const colorSlotRect = colorSlotEl?.getBoundingClientRect() ?? null;
    const redoToColorGap =
      redoRect && colorSlotRect ? Math.round(colorSlotRect.left - redoRect.right) : null;
    const dividerBetween = Boolean(
      redoRect &&
        dividerRect &&
        colorSlotRect &&
        dividerRect.left >= redoRect.right - 1 &&
        dividerRect.right <= colorSlotRect.left + 1 &&
        dividerRect.height >= 12,
    );
    const colorInLeftGroup = Boolean(leftGroupEl && colorSlotEl && leftGroupEl.contains(colorSlotEl));
    const focusables = [...header.querySelectorAll('button:not(:disabled), input:not(:disabled)')]
      .filter((el) => el.tabIndex >= 0 && el.getBoundingClientRect().width > 0)
      .map((el) => el.getAttribute('data-testid') || el.tagName);
    const undoIdx = focusables.indexOf('topbar-undo');
    const colorIdx = focusables.findIndex((id) => id.startsWith('color-mode-option-'));
    const deviceIdx = focusables.indexOf('topbar-device-picker');
    const tabOrderOk = undoIdx >= 0 && colorIdx > undoIdx && deviceIdx > colorIdx;

    return {
      ok: true,
      shellWidth: Math.round(shell.getBoundingClientRect().width),
      headerHeight: Math.round(hRect.height),
      headerGroupCount: header.children.length,
      redoToColorGap,
      dividerBetween,
      colorInLeftGroup,
      tabOrderOk,
      layoutTier: shell.getAttribute('data-layout-tier'),
      layersOpen: shell.getAttribute('data-layers-open'),
      inspectorOpen: shell.getAttribute('data-inspector-open'),
      canvasWidth: Math.round(cRect.width),
      unoccludedCanvasWidth: Math.max(0, Math.round(visRight - visLeft)),
      itemCount: items.length,
      overlaps,
      clipped,
      wrapped,
      blocked,
    };
  });
}

export async function runShellResponsiveAndLayoutGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G1-shell-responsive');
  const checks = [];
  const matrixEvidence = [];

  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.pt.id,
      mode: 'monochrome',
      new: '1',
    });

    // Insert text and a 2x2 table so Layers panel displays both object and nested table cell rows.
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.click('[data-testid="ribbon-insert-table"]');
    await page.click('[data-testid="ribbon-insert-table-2x2"]');
    await page.waitForTimeout(150);

    // Use a long document title and full_color on monochrome printer (triggers exceeds-supply warning badge)
    // to stress-test the worst-case top bar width across all 6 viewport x zoom combinations.
    await page.fill('[data-testid="topbar-doc-title"]', '机柜配线架长名称标签模板测试');
    await page.click('[data-testid="topbar-color-mode-slot"] [data-testid="color-mode-option-full_color"]');
    await page.waitForTimeout(150);

    // 1. Verify top bar geometry & canvas minimum usable width across all 6 width x zoom combinations.
    for (const entry of VIEWPORT_ZOOM_MATRIX) {
      await page.setViewportSize({ width: entry.width, height: entry.height });
      await page.waitForTimeout(180);

      const m = await measureTopBarAndCanvas(page);
      assert.equal(m.ok, true, `${entry.name}: shell missing`);
      assert.equal(m.itemCount, 10, `${entry.name}: expected all 10 top bar controls`);
      assert.equal(m.headerGroupCount, 2, `${entry.name}: top bar must have 2 flex groups (no empty center slot)`);
      assert.equal(m.colorInLeftGroup, true, `${entry.name}: color mode slot must sit in left group after undo/redo`);
      assert.equal(m.dividerBetween, true, `${entry.name}: divider must separate redo and color mode switcher`);
      assert.ok(
        typeof m.redoToColorGap === 'number' && m.redoToColorGap >= 4 && m.redoToColorGap <= 28,
        `${entry.name}: redo-to-color gap must be compact, got ${m.redoToColorGap}px`,
      );
      assert.equal(m.tabOrderOk, true, `${entry.name}: Tab order must match visual left-to-right order`);
      assert.ok(m.headerHeight <= 48, `${entry.name}: top bar wrapped (height=${m.headerHeight})`);
      assert.deepEqual(m.overlaps, [], `${entry.name}: top bar overlap detected: ${m.overlaps.join(', ')}`);
      assert.deepEqual(m.clipped, [], `${entry.name}: top bar clipped controls: ${m.clipped.join(', ')}`);
      assert.deepEqual(m.wrapped, [], `${entry.name}: top bar wrapped controls: ${m.wrapped.join(', ')}`);
      assert.deepEqual(m.blocked, [], `${entry.name}: top bar blocked controls: ${m.blocked.join(', ')}`);
      assert.ok(
        m.unoccludedCanvasWidth >= MIN_USABLE_CANVAS_WIDTH_PX,
        `${entry.name}: unoccluded canvas width ${m.unoccludedCanvasWidth}px < ${MIN_USABLE_CANVAS_WIDTH_PX}px`,
      );

      // Verify device picker is genuinely clickable and its dropdown is not clipped.
      await page.click('[data-testid="topbar-device-picker"]');
      await page.waitForSelector('[data-testid="unified-device-popover"]', { timeout: 5_000 });
      const popRect = await page.locator('[data-testid="unified-device-popover"]').boundingBox();
      assert.ok(popRect && popRect.width >= 200 && popRect.height >= 60, `${entry.name}: device popover clipped`);
      await page.keyboard.press('Escape');
      await page.waitForSelector('[data-testid="unified-device-popover"]', { state: 'detached', timeout: 5_000 });

      matrixEvidence.push(`${entry.name}:tier=${m.layoutTier},canvas=${m.unoccludedCanvasWidth}px`);
    }
    checks.push({
      name: 'topbar controls non-overlapping, unclipped, clickable, and canvas >= 560px across 3 widths x 2 zooms',
      status: 'passed',
      evidence: matrixEvidence.join(' | '),
    });

    // 2. Verify V-14 narrow overlay behavior (1440@150% compact & 1280@150% narrow).
    await page.setViewportSize({ width: 960, height: 600 });
    await page.waitForTimeout(180);
    const compactBefore = await measureTopBarAndCanvas(page);
    assert.equal(compactBefore.layoutTier, 'compact');
    assert.equal(compactBefore.layersOpen, 'false', 'layers must auto-collapse at 1440@150%');
    assert.equal(compactBefore.inspectorOpen, 'true', 'inspector stays docked at 1440@150%');

    await page.click('[data-testid="topbar-toggle-layers"]');
    await page.waitForTimeout(100);
    const compactOverlay = await page.evaluate(() => {
      const layers = document.querySelector('[data-testid="unified-shell-layers"]');
      const canvas = document.querySelector('[data-testid="unified-shell-canvas"]');
      return {
        position: layers ? getComputedStyle(layers).position : null,
        canvasWidth: canvas ? Math.round(canvas.getBoundingClientRect().width) : 0,
      };
    });
    assert.equal(compactOverlay.position, 'absolute', 'reopened layers must float as overlay at 1440@150%');
    assert.equal(compactOverlay.canvasWidth, compactBefore.canvasWidth, 'overlay layers must not squeeze canvas');
    await page.click('[data-testid="unified-shell-overlay-scrim"]');
    await page.waitForTimeout(80);
    assert.equal(
      await page.locator('[data-testid="unified-editor-shell"]').getAttribute('data-layers-open'),
      'false',
      'clicking scrim must dismiss overlay layers',
    );

    await page.setViewportSize({ width: 853, height: 533 });
    await page.waitForTimeout(180);
    const narrowBefore = await measureTopBarAndCanvas(page);
    assert.equal(narrowBefore.layoutTier, 'narrow');
    assert.equal(narrowBefore.layersOpen, 'false', 'layers must auto-collapse at 1280@150%');
    assert.equal(narrowBefore.inspectorOpen, 'false', 'inspector must auto-collapse at 1280@150%');

    await page.click('[data-testid="topbar-toggle-layers"]');
    await page.waitForTimeout(80);
    await page.click('[data-testid="topbar-print-quick-settings"]');
    await page.waitForTimeout(100);
    const narrowOverlay = await page.evaluate(() => {
      const shell = document.querySelector('[data-testid="unified-editor-shell"]');
      const inspector = document.querySelector('[data-testid="unified-shell-inspector"]');
      const canvas = document.querySelector('[data-testid="unified-shell-canvas"]');
      return {
        layersOpen: shell?.getAttribute('data-layers-open'),
        inspectorOpen: shell?.getAttribute('data-inspector-open'),
        inspectorPosition: inspector ? getComputedStyle(inspector).position : null,
        canvasWidth: canvas ? Math.round(canvas.getBoundingClientRect().width) : 0,
      };
    });
    assert.equal(narrowOverlay.inspectorOpen, 'true', 'print quick settings opens overlay inspector at 1280@150%');
    assert.equal(narrowOverlay.layersOpen, 'false', 'opening inspector closes layers overlay mutually exclusively');
    assert.equal(narrowOverlay.inspectorPosition, 'absolute', 'inspector must open as overlay at 1280@150%');
    assert.equal(narrowOverlay.canvasWidth, narrowBefore.canvasWidth, 'overlay inspector must not squeeze canvas');
    // Exit print quick-settings override before dismissing the overlay so subsequent gates see normal inspector state.
    await page.click('[data-testid="unified-print-back"]');
    await page.waitForTimeout(80);
    await page.keyboard.press('Escape');
    await page.waitForTimeout(100);
    assert.equal(
      await page.locator('[data-testid="unified-editor-shell"]').getAttribute('data-inspector-open'),
      'false',
      'Escape must dismiss overlay inspector at 1280@150%',
    );
    checks.push({
      name: 'narrow sidebars auto-collapse by priority and reopen as non-squeezing overlays',
      status: 'passed',
    });

    // 3. Verify V-12 (layers left-aligned names & unclipped buttons at 1280x800) + V-11 (asset drawer Esc & focus).
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.waitForTimeout(200);

    const layersMetrics = await page.evaluate(() => {
      const pane = document.querySelector('[data-testid="unified-shell-layers"]');
      const collapse = document.querySelector('[data-testid="layers-collapse-panel"]');
      const del = document.querySelector('[data-testid="layers-action-delete"]');
      const nameBtn = document.querySelector('[data-testid^="layer-name-"]');
      if (!pane || !collapse || !del || !nameBtn) return { ok: false };
      const paneRect = pane.getBoundingClientRect();
      const collapseRect = collapse.getBoundingClientRect();
      const delRect = del.getBoundingClientRect();
      const nameRect = nameBtn.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(nameBtn);
      const textRect = range.getBoundingClientRect();
      return {
        ok: true,
        collapseOverflowPx: Math.round(collapseRect.right - paneRect.right),
        deleteOverflowPx: Math.round(delRect.right - paneRect.right),
        textOffsetFromBtnLeft: Math.round(textRect.left - nameRect.left),
        textAlign: getComputedStyle(nameBtn).textAlign,
      };
    });
    assert.equal(layersMetrics.ok, true, 'layers panel elements must exist at 1280x800');
    assert.ok(layersMetrics.collapseOverflowPx <= 1, `collapse button clipped by ${layersMetrics.collapseOverflowPx}px`);
    assert.ok(layersMetrics.deleteOverflowPx <= 1, `delete button clipped by ${layersMetrics.deleteOverflowPx}px`);
    assert.equal(layersMetrics.textAlign, 'left', 'layer name must be left-aligned');
    assert.ok(
      layersMetrics.textOffsetFromBtnLeft <= 8,
      `layer name text appears centered/offset (${layersMetrics.textOffsetFromBtnLeft}px from button left)`,
    );
    checks.push({
      name: 'layers panel names left-aligned and toolbar unclipped at 1280px',
      status: 'passed',
      evidence: `textOffset=${layersMetrics.textOffsetFromBtnLeft}px`,
    });

    // V-11 & V-14 drawer overlay at 1280x800
    const canvasWidthBeforeDrawer = await page.evaluate(() =>
      Math.round(document.querySelector('[data-testid="unified-shell-canvas"]').getBoundingClientRect().width),
    );
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.locator('[data-testid="ribbon-insert-symbol"]').focus();
    await page.click('[data-testid="ribbon-insert-symbol"]');
    await page.waitForSelector('[data-testid="unified-shell-left-drawer"]', { timeout: 5_000 });
    const canvasWidthWithDrawer = await page.evaluate(() =>
      Math.round(document.querySelector('[data-testid="unified-shell-canvas"]').getBoundingClientRect().width),
    );
    assert.equal(
      canvasWidthWithDrawer,
      canvasWidthBeforeDrawer,
      'asset drawer must float as overlay at 1280px without squeezing canvas',
    );
    await page.keyboard.press('Escape');
    await page.waitForSelector('[data-testid="unified-shell-left-drawer"]', { state: 'detached', timeout: 5_000 });
    const focusedTestId = await page.evaluate(
      () => document.activeElement?.getAttribute?.('data-testid') || null,
    );
    assert.equal(
      focusedTestId,
      'ribbon-insert-symbol',
      `Escape on asset drawer must return focus to trigger button, got ${String(focusedTestId)}`,
    );
    checks.push({
      name: 'asset drawer floats at 1280px, closes on Escape, and restores focus to trigger',
      status: 'passed',
    });

    // 4. Verify V-19 topbar print-settings button & Design / Page / View ribbon tabs at 1440x900.
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.waitForTimeout(150);

    await page.click('[data-testid="ribbon-tab-design"]');
    await page.waitForTimeout(80);
    const v19Design = await page.evaluate(() => {
      const quickBtn = document.querySelector('[data-testid="topbar-print-quick-settings"]');
      const quickStyle = quickBtn ? getComputedStyle(quickBtn) : null;
      const beforeStyle = quickBtn ? getComputedStyle(quickBtn, '::before') : null;
      return {
        designColorModeCount: document.querySelectorAll('[data-testid="ribbon-design-color-mode-group"]').length,
        designTapePreviewCount: document.querySelectorAll('[data-testid="ribbon-design-tape-preview"]').length,
        quickBorderColor: quickStyle?.borderColor || '',
        quickIconWidth: Number.parseFloat(beforeStyle?.width || '0'),
      };
    });
    assert.equal(v19Design.designColorModeCount, 0, 'DesignTab must not duplicate topbar color mode switcher');
    assert.equal(v19Design.designTapePreviewCount, 0, 'DesignTab must not duplicate ViewTab tape preview');
    assert.notEqual(v19Design.quickBorderColor, 'rgba(0, 0, 0, 0)', 'quickPrintBtn must have a visible border');
    assert.ok(v19Design.quickIconWidth >= 12, 'quickPrintBtn must render an icon');

    await page.click('[data-testid="ribbon-tab-view"]');
    await page.waitForTimeout(80);
    const v19View = await page.evaluate(() => ({
      guideRegions: document.querySelector('[data-testid="ribbon-view-guide-regions"]')?.textContent?.trim(),
      tapePreview: document.querySelector('[data-testid="ribbon-view-tape-preview"]')?.textContent?.trim(),
      shortcuts: document.querySelector('[data-testid="ribbon-view-shortcuts"]')?.textContent?.trim(),
    }));
    assert.ok(v19View.guideRegions && v19View.tapePreview && v19View.shortcuts, 'ViewTab controls must show labels');

    await page.click('[data-testid="ribbon-tab-page"]');
    await page.waitForTimeout(80);
    const v19Page = await page.evaluate(() => ({
      landscape: document.querySelector('[data-testid="ribbon-page-landscape"]')?.textContent?.trim(),
      portrait: document.querySelector('[data-testid="ribbon-page-portrait"]')?.textContent?.trim(),
    }));
    assert.ok(v19Page.landscape && v19Page.portrait, 'PageTab orientation controls must show labels');
    checks.push({
      name: 'V-19 topbar quick-print button & Design/Page/View tab consistency verified',
      status: 'passed',
    });

    report.recordGate({
      gateId: 'G1-shell-responsive',
      title: '顶栏响应式不重叠、窄宽侧栏浮层、图层左对齐与素材抽屉焦点回归',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: { matrix: matrixEvidence },
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G1-shell-responsive',
      title: '顶栏响应式不重叠、窄宽侧栏浮层、图层左对齐与素材抽屉焦点回归',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.stack || err),
    });
    throw err;
  } finally {
    await page.setViewportSize({ width: 1440, height: 900 }).catch(() => {});
  }
}
