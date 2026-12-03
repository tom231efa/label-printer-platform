// Gates G5 (layer group tree: expand/collapse, rename, lock/hide, drag-drop in/out, z-order,
// table drop rejection) and G7 (#data standalone view & bidirectional event-bus sync with unified editor).
import assert from 'node:assert/strict';
import { auditSwitchesInPage, openUnifiedEditor } from './browser-harness.mjs';

/** Dispatches synthetic HTML5 Drag-and-Drop events between two elements at a relative Y ratio. */
async function dragLayerRowToTarget(page, sourceSelector, targetSelector, targetYRatio = 0.5) {
  await page.evaluate(
    ({ srcSel, dstSel, yRatio }) => {
      const src = document.querySelector(srcSel);
      const dst = document.querySelector(dstSel);
      if (!src) throw new Error(`Drag source not found: ${srcSel}`);
      if (!dst) throw new Error(`Drop target not found: ${dstSel}`);
      const dt = new DataTransfer();
      const srcRect = src.getBoundingClientRect();
      const dstRect = dst.getBoundingClientRect();
      const clientX = dstRect.left + dstRect.width / 2;
      const clientY = dstRect.top + dstRect.height * yRatio;

      src.dispatchEvent(
        new DragEvent('dragstart', {
          bubbles: true,
          cancelable: true,
          dataTransfer: dt,
          clientX: srcRect.left + srcRect.width / 2,
          clientY: srcRect.top + srcRect.height / 2,
        }),
      );
      dst.dispatchEvent(
        new DragEvent('dragenter', {
          bubbles: true,
          cancelable: true,
          dataTransfer: dt,
          clientX,
          clientY,
        }),
      );
      dst.dispatchEvent(
        new DragEvent('dragover', {
          bubbles: true,
          cancelable: true,
          dataTransfer: dt,
          clientX,
          clientY,
        }),
      );
      dst.dispatchEvent(
        new DragEvent('drop', {
          bubbles: true,
          cancelable: true,
          dataTransfer: dt,
          clientX,
          clientY,
        }),
      );
      src.dispatchEvent(
        new DragEvent('dragend', {
          bubbles: true,
          cancelable: true,
          dataTransfer: dt,
          clientX,
          clientY,
        }),
      );
    },
    { srcSel: sourceSelector, dstSel: targetSelector, yRatio: targetYRatio },
  );
  await page.waitForTimeout(150);
}

async function listLayerRows(page) {
  return page.evaluate(() => {
    const rows = document.querySelectorAll('[data-testid="unified-layers-tree"] [data-testid^="layer-row-"]');
    return [...rows].map((el) => {
      const testId = el.getAttribute('data-testid') || '';
      const id = testId.replace(/^layer-row-/, '');
      return {
        id,
        testId,
        kind: el.getAttribute('data-layer-kind'),
        depth: Number(el.getAttribute('data-layer-depth') || 0),
        selected: el.getAttribute('aria-selected') === 'true',
        expanded: el.getAttribute('aria-expanded'),
        effectiveVisible: el.getAttribute('data-effective-visible'),
        effectiveLocked: el.getAttribute('data-effective-locked'),
        inheritedHidden: el.getAttribute('data-inherited-hidden'),
        inheritedLocked: el.getAttribute('data-inherited-locked'),
        name: el.querySelector(`[data-testid="layer-name-${CSS.escape(id)}"]`)?.textContent?.trim() || '',
        count: el.querySelector(`[data-testid="layer-count-${CSS.escape(id)}"]`)?.textContent?.trim() || '',
      };
    });
  });
}

export async function runLayersTreeGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G5-layers-tree');
  const checks = [];

  try {
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.pt.id,
      mode: 'monochrome',
      new: '1',
    });

    // Insert 3 standalone objects + 1 table (2x2).
    await page.click('[data-testid="ribbon-tab-insert"]');
    await page.click('[data-testid="ribbon-insert-text"]');
    await page.click('[data-testid="ribbon-insert-shape"]');
    await page.click('[data-testid="ribbon-insert-shape-rect"]');
    await page.click('[data-testid="ribbon-insert-shape"]');
    await page.click('[data-testid="ribbon-insert-shape-ellipse"]');
    await page.click('[data-testid="ribbon-insert-table"]');
    await page.click('[data-testid="ribbon-insert-table-2x2"]');
    await page.waitForTimeout(150);

    const initialRows = await listLayerRows(page);
    const objRows = initialRows.filter((r) => r.kind === 'object');
    const tableRow = initialRows.find((r) => r.kind === 'table');
    assert.equal(objRows.length, 3, `expected 3 object rows, got ${objRows.length}`);
    assert.ok(tableRow, 'expected a table row in layer tree');
    checks.push({ name: 'create 3 objects + 1 table in layer tree', status: 'passed' });

    // Multi-select first two objects and group them.
    const [objA, objB, objC] = objRows;
    await page.click(`[data-testid="layer-row-${objA.id}"]`);
    await page.click(`[data-testid="layer-row-${objB.id}"]`, { modifiers: ['Control'] });
    await page.click('[data-testid="layers-action-group"]');
    await page.waitForTimeout(150);

    let rows = await listLayerRows(page);
    const groupRow = rows.find((r) => r.kind === 'group');
    assert.ok(groupRow, 'expected group row after grouping');
    assert.equal(groupRow.count, '2', `expected group member count 2, got ${groupRow.count}`);
    assert.equal(groupRow.expanded, 'true', 'new group should be expanded');
    const childrenAfterGroup = rows.filter((r) => r.kind === 'object' && r.depth === 1);
    assert.equal(childrenAfterGroup.length, 2, 'expected 2 nested child rows at depth=1');
    checks.push({ name: 'group creation renders expandable tree node with count=2', status: 'passed' });

    // Collapse & expand group.
    await page.click(`[data-testid="layer-toggle-${groupRow.id}"]`);
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    assert.equal(
      rows.find((r) => r.id === groupRow.id)?.expanded,
      'false',
      'group should collapse on chevron click',
    );
    assert.equal(
      rows.filter((r) => r.kind === 'object' && r.depth === 1).length,
      0,
      'collapsed group children should be hidden from visible rows',
    );
    await page.click(`[data-testid="layer-toggle-${groupRow.id}"]`);
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    assert.equal(
      rows.filter((r) => r.kind === 'object' && r.depth === 1).length,
      2,
      'expanded group children should reappear',
    );
    checks.push({ name: 'group collapse and expand toggle', status: 'passed' });

    // Double-click rename group.
    await page.dblclick(`[data-testid="layer-name-${groupRow.id}"]`);
    const renameInput = page.locator(`[data-testid="layer-rename-input-${groupRow.id}"]`);
    await renameInput.waitFor({ state: 'visible', timeout: 5_000 });
    await renameInput.fill('门禁测试编组');
    await renameInput.press('Enter');
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    assert.equal(
      rows.find((r) => r.id === groupRow.id)?.name,
      '门禁测试编组',
      'group name should update after inline rename',
    );
    checks.push({ name: 'inline group rename', status: 'passed' });

    // Group-level hide/lock preserves children own visibility/lock flags.
    const childId = childrenAfterGroup[0].id;
    await page.click(`[data-testid="layer-vis-${groupRow.id}"]`);
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    const childWhileHidden = rows.find((r) => r.id === childId);
    assert.equal(childWhileHidden?.effectiveVisible, 'false', 'child should inherit hidden state');
    assert.equal(childWhileHidden?.inheritedHidden, 'true', 'child should mark inherited-hidden');
    assert.equal(
      await page.locator(`[data-testid="layer-vis-${childId}"]`).getAttribute('data-own-visible'),
      'true',
      'child own visible flag must remain preserved',
    );
    await page.click(`[data-testid="layer-vis-${groupRow.id}"]`);

    await page.click(`[data-testid="layer-lock-${groupRow.id}"]`);
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    const childWhileLocked = rows.find((r) => r.id === childId);
    assert.equal(childWhileLocked?.effectiveLocked, 'true', 'child should inherit locked state');
    assert.equal(childWhileLocked?.inheritedLocked, 'true', 'child should mark inherited-locked');
    assert.equal(
      await page.locator(`[data-testid="layer-lock-${childId}"]`).getAttribute('data-own-locked'),
      'false',
      'child own lock flag must remain preserved',
    );
    await page.click(`[data-testid="layer-lock-${groupRow.id}"]`);
    checks.push({ name: 'group-level visibility & lock inherit without overwriting child state', status: 'passed' });

    // Drag objC into group (middle 50% -> position "inside").
    await dragLayerRowToTarget(
      page,
      `[data-testid="layer-row-${objC.id}"]`,
      `[data-testid="layer-row-${groupRow.id}"]`,
      0.5,
    );
    rows = await listLayerRows(page);
    const afterDragInGroup = rows.find((r) => r.id === groupRow.id);
    const objCAfterIn = rows.find((r) => r.id === objC.id);
    assert.equal(afterDragInGroup?.count, '3', `expected count 3 after drag into group, got ${afterDragInGroup?.count}`);
    assert.equal(objCAfterIn?.depth, 1, `expected dragged object depth=1, got ${objCAfterIn?.depth}`);
    checks.push({ name: 'drag object into group updates tree depth and count', status: 'passed' });

    // Drag objC out of group to root drop zone.
    await dragLayerRowToTarget(
      page,
      `[data-testid="layer-row-${objC.id}"]`,
      '[data-testid="layer-root-drop-zone"]',
      0.5,
    );
    rows = await listLayerRows(page);
    assert.equal(
      rows.find((r) => r.id === groupRow.id)?.count,
      '2',
      'group count should return to 2 after dragging member out to root',
    );
    assert.equal(
      rows.find((r) => r.id === objC.id)?.depth,
      0,
      'dragged-out object should return to depth=0',
    );
    checks.push({ name: 'drag object out of group to root drop zone', status: 'passed' });

    // Z-order move on top-level object.
    await page.click(`[data-testid="layer-row-${objC.id}"]`);
    const topOrderBefore = (await listLayerRows(page)).filter((r) => r.depth === 0).map((r) => r.id);
    await page.click('[data-testid="layers-action-front"]');
    await page.waitForTimeout(100);
    const topOrderFront = (await listLayerRows(page)).filter((r) => r.depth === 0).map((r) => r.id);
    assert.equal(topOrderFront[0], objC.id, 'moveFront should place selected object at top of layer tree');
    await page.click('[data-testid="layers-action-back"]');
    await page.waitForTimeout(100);
    const topOrderBack = (await listLayerRows(page)).filter((r) => r.depth === 0).map((r) => r.id);
    assert.equal(
      topOrderBack[topOrderBack.length - 1],
      objC.id,
      'moveBack should place selected object at bottom of layer tree',
    );
    checks.push({
      name: 'z-order front/back updates layer tree ordering',
      status: 'passed',
      evidence: `before=${topOrderBefore.length}, front[0]=${topOrderFront[0]}, back[last]=${topOrderBack[topOrderBack.length - 1]}`,
    });

    // Reject dropping external object inside table.
    await dragLayerRowToTarget(
      page,
      `[data-testid="layer-row-${objC.id}"]`,
      `[data-testid="layer-row-${tableRow.id}"]`,
      0.5,
    );
    const feedbackVisible = await page.locator('[data-testid="layers-feedback"]').isVisible().catch(() => false);
    const objCAfterTableDrop = (await listLayerRows(page)).find((r) => r.id === objC.id);
    assert.equal(objCAfterTableDrop?.depth, 0, 'external object must not enter table node');
    checks.push({
      name: 'dropping external object into table is rejected',
      status: 'passed',
      evidence: `feedbackVisible=${feedbackVisible}`,
    });

    // Ungroup.
    await page.click(`[data-testid="layer-row-${groupRow.id}"]`);
    await page.click('[data-testid="layers-action-ungroup"]');
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    assert.equal(rows.filter((r) => r.kind === 'group').length, 0, 'group should disappear after ungroup');
    checks.push({ name: 'ungroup restores members to top level', status: 'passed' });

    // Layers panel context menu: multi-select right-click -> group -> Shift+F10 + Escape focus return -> 1-step undo -> blank-area menu.
    const postUngroupObjs = rows.filter((r) => r.kind === 'object' && r.depth === 0);
    assert.ok(postUngroupObjs.length >= 2, 'expected at least 2 top-level objects after ungroup');
    await page.click(`[data-testid="layer-row-${postUngroupObjs[0].id}"]`);
    await page.click(`[data-testid="layer-row-${postUngroupObjs[1].id}"]`, { modifiers: ['Shift'] });
    await page.waitForTimeout(80);
    await page.click(`[data-testid="layer-row-${postUngroupObjs[1].id}"]`, { button: 'right' });
    await page.waitForSelector('[data-testid="layers-context-menu"]', { timeout: 5_000 });
    const ctxItems = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="layers-context-menu"] [role="menuitem"]')].map((el) =>
        el.getAttribute('data-testid'),
      ),
    );
    assert.ok(ctxItems.includes('ctx-item-group'), `expected ctx-item-group in layers menu: ${ctxItems.join(', ')}`);
    assert.ok(ctxItems.includes('ctx-item-align'), `expected ctx-item-align in layers menu: ${ctxItems.join(', ')}`);
    assert.ok(ctxItems.includes('ctx-item-order'), `expected ctx-item-order in layers menu: ${ctxItems.join(', ')}`);
    await page.click('[data-testid="layers-context-menu"] [data-testid="ctx-item-group"]');
    await page.waitForSelector('[data-testid="layers-context-menu"]', { state: 'detached', timeout: 5_000 });
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    const ctxGroup = rows.find((r) => r.kind === 'group');
    assert.ok(ctxGroup, 'grouping via layers context menu must create a group');

    // Keyboard Shift+F10 opens context menu and Escape restores focus to the originating row.
    const ctxGroupRowLoc = page.locator(`[data-testid="layer-row-${ctxGroup.id}"]`);
    await ctxGroupRowLoc.focus();
    await page.keyboard.press('Shift+F10');
    await page.waitForSelector('[data-testid="layers-context-menu"]', { timeout: 5_000 });
    const hasUngroup = (await page.locator('[data-testid="layers-context-menu"] [data-testid="ctx-item-ungroup"]').count()) > 0;
    assert.equal(hasUngroup, true, 'group context menu must expose ungroup');
    await page.keyboard.press('Escape');
    await page.waitForSelector('[data-testid="layers-context-menu"]', { state: 'detached', timeout: 5_000 });
    const focusedAfterEsc = await page.evaluate(() => document.activeElement?.getAttribute?.('data-testid') || null);
    assert.equal(focusedAfterEsc, `layer-row-${ctxGroup.id}`, 'Escape must return focus to the originating layer row');

    // One-step undo reverses context-menu grouping.
    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(100);
    rows = await listLayerRows(page);
    assert.equal(rows.filter((r) => r.kind === 'group').length, 0, 'one-step undo must reverse layers menu grouping');

    // Blank area right-click shows only selection-independent items.
    await page.click('[data-testid="layer-root-drop-zone"]', { button: 'right' });
    await page.waitForSelector('[data-testid="layers-context-menu"]', { timeout: 5_000 });
    const blankItems = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="layers-context-menu"] [role="menuitem"]')].map((el) =>
        el.getAttribute('data-testid'),
      ),
    );
    assert.ok(blankItems.includes('ctx-item-select-all'), `blank-area menu must include select-all: ${blankItems.join(', ')}`);
    assert.equal(blankItems.includes('ctx-item-delete'), false, 'blank-area menu must not include delete');
    await page.keyboard.press('Escape');
    await page.waitForSelector('[data-testid="layers-context-menu"]', { state: 'detached', timeout: 5_000 });
    checks.push({
      name: 'layers context menu multi-select group, Shift+F10/Esc focus return, 1-step undo, and blank-area menu',
      status: 'passed',
    });

    report.recordGate({
      gateId: 'G5',
      title: '图层编组树（展开折叠、重命名、整组锁隐、拖放进出、层级、禁拖入表）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G5',
      title: '图层编组树（展开折叠、重命名、整组锁隐、拖放进出、层级、禁拖入表）',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}

export async function runDataIntegrationGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G7-data-view-integration');
  const checks = [];

  try {
    // Seed a saved dataset via backend API so we can test #data standalone load + sync.
    const dsCreate = await server.apiJson('/api/datasets', {
      method: 'POST',
      body: {
        name: '门禁联动数据集',
        data: {
          columns: ['设备编号', '机柜位置'],
          rows: [
            ['SW-01', 'A01'],
            ['SW-02', 'A02'],
            ['SW-03', 'B01'],
          ],
        },
      },
    });
    assert.equal(dsCreate.ok, true, `failed to seed dataset: ${dsCreate.status} ${JSON.stringify(dsCreate.data)}`);

    // Navigate directly to #data WITHOUT opening legacy #editor first.
    await page.goto(`${server.origin}/#data`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-data:not([hidden])', { timeout: 15_000 });
    await page.waitForSelector('#ed-new-data', { timeout: 10_000 });
    await page.waitForTimeout(250);

    // Open saved dataset from #data via the "打开" button menu.
    await page.click('#ed-open-data');
    await page.waitForSelector('.menu button', { timeout: 5_000 });
    await page.locator('.menu button', { hasText: '门禁联动数据集' }).first().click();
    await page.waitForTimeout(200);

    const dataCountText = await page.locator('#ed-data-count').textContent();
    assert.ok(
      dataCountText && dataCountText.includes('3'),
      `expected #data count to show 3 rows, got: ${dataCountText}`,
    );
    checks.push({
      name: '#data standalone view loads saved dataset without legacy #editor',
      status: 'passed',
      evidence: dataCountText.trim(),
    });

    // Audit switches inside #data view (including filter card expanded).
    report.recordSwitchAudit(await auditSwitchesInPage(page, 'native:#data', { scopeSelector: '#view-data' }));

    // Switch directly to #editor?unified=1 and verify event-bus shared dataset is immediately visible.
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      mode: 'full_color',
      new: '1',
    });
    await page.click('[data-testid="ribbon-tab-data"]');
    await page.waitForSelector('[data-testid="ribbon-data-active-name"]', { timeout: 10_000 });
    const activeDsName = await page.locator('[data-testid="ribbon-data-active-name"]').textContent();
    assert.ok(
      activeDsName && activeDsName.includes('门禁联动数据集'),
      `expected unified editor to inherit active dataset from #data, got: ${activeDsName}`,
    );
    checks.push({
      name: 'unified editor receives active dataset from #data via shared event bus',
      status: 'passed',
      evidence: activeDsName.trim(),
    });

    // UF-11: bottom data preview bar auto-opens when returning from #data with an active dataset;
    // verify auto-open, toggle round-trip, row stepping, and field placeholder insertion.
    await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 5_000 });
    await page.click('[data-testid="ribbon-data-toggle-bar"]');
    await page.waitForSelector('[data-testid="data-preview-bar"]', { state: 'detached', timeout: 5_000 });
    await page.click('[data-testid="ribbon-data-toggle-bar"]');
    await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 5_000 });
    const summaryText = await page.locator('[data-testid="data-bar-summary"]').first().textContent();
    assert.ok(summaryText && summaryText.includes('3'), `expected data bar summary to show 3 rows, got: ${summaryText}`);

    await page.click('[data-testid="data-bar-next-row"]');
    await page.waitForTimeout(100);
    const rowInputVal = await page.locator('[data-testid="data-bar-row-input"]').inputValue();
    assert.equal(rowInputVal, '2', `expected row input to advance to 2, got ${rowInputVal}`);

    await page.click('[data-testid="ribbon-data-insert-field"]');
    await page.click('[data-testid="ribbon-data-field-设备编号"]');
    await page.waitForTimeout(150);
    const inspectorTarget = await page.locator('[data-testid="unified-inspector"]').getAttribute('data-inspector-target');
    assert.equal(inspectorTarget, 'text', 'inserting field placeholder should create and select a text object');
    checks.push({
      name: 'data preview bar row stepping & field placeholder insertion work in full_color mode',
      status: 'passed',
      evidence: `rowInput=${rowInputVal}, inspector=${inspectorTarget}`,
    });

    // Audit switches inside DataMergeDialog (all 4 tabs).
    await page.click('[data-testid="ribbon-data-dataset"]');
    await page.waitForSelector('[data-testid="data-merge-dialog"]', { timeout: 5_000 });
    for (const tabId of ['dataset', 'filter', 'joint', 'fill']) {
      await page.click(`[data-testid="data-merge-tab-${tabId}"]`);
      await page.waitForTimeout(100);
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, `unified:modal:data-merge:${tabId}`, {
          scopeSelector: '[data-testid="data-merge-dialog"]',
        }),
      );
    }
    await page.click('[data-testid="data-merge-dialog-close"]');
    await page.waitForSelector('[data-testid="data-merge-dialog"]', { state: 'detached', timeout: 5_000 });

    // Jump back to #data via ribbon button and confirm view switches cleanly.
    await page.click('[data-testid="ribbon-data-open-page"]');
    await page.waitForSelector('#view-data:not([hidden])', { timeout: 10_000 });
    const datasetNameInput = await page.locator('#ed-dataset-name').inputValue();
    assert.equal(datasetNameInput, '门禁联动数据集', 'returning to #data should preserve active dataset');
    checks.push({ name: 'ribbon jump back to #data preserves shared dataset', status: 'passed' });

    report.recordGate({
      gateId: 'G7',
      title: '#data 独立可用并与统一编辑器双向联动',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G7',
      title: '#data 独立可用并与统一编辑器双向联动',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}
