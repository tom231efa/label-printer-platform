import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const ROOT = path.resolve(import.meta.dirname, '..');
const read = (rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8');

test('V-05: web/style.css 仅把带 role=switch 的复选框画成滑动开关，普通复选框保持复选框样式', () => {
  const styleCss = read('web/style.css');
  const editorCss = read('web/editor.css');

  // Must not apply global sliding-switch rules to bare input[type=checkbox]
  assert.doesNotMatch(
    styleCss,
    /(^|[\n}])input\[type=checkbox\](\s*\{|::before|:checked|:disabled|:focus-visible)/m,
    'web/style.css must not style bare input[type=checkbox] as sliding switches',
  );
  // Must style input[type=checkbox][role=switch] as sliding switch
  assert.match(styleCss, /input\[type=checkbox\]\[role=switch\]\{/);
  assert.match(styleCss, /input\[type=checkbox\]\[role=switch\]::before\{/);
  assert.match(styleCss, /input\[type=checkbox\]\[role=switch\]:checked\{/);
  assert.match(styleCss, /input\[type=checkbox\]\[role=switch\]:checked::before\{/);
  // Must provide low-specificity base styling for ordinary checkboxes
  assert.match(styleCss, /:where\(input\[type=checkbox\]:not\(\[role=switch\]\)\)\{/);
  // .row-check in web/editor.css must own its appearance:none and position:relative
  assert.match(
    editorCss,
    /input\[type=checkbox\]\.row-check,table\.sheet \.mark-col input\[type=checkbox\]\{[^}]*appearance:none[^}]*position:relative/,
  );

  // Audit every literal <input ... type="checkbox"> in web/ to guarantee no native switch degrades.
  const webDir = path.join(ROOT, 'web');
  const files = fs.readdirSync(webDir).filter((f) => f.endsWith('.js') || f.endsWith('.html'));
  const nonSwitchMissingRole = [];
  for (const file of files) {
    const src = fs.readFileSync(path.join(webDir, file), 'utf8');
    const lines = src.split('\n');
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      const matches = [...line.matchAll(/<input\b[^>]*type=["']checkbox["'][^>]*>/g)];
      for (const m of matches) {
        const tag = m[0];
        const isSwitch = /role=["']switch["']/.test(tag);
        const isRowCheck = /class=["'][^"']*row-check/.test(tag);
        const isIconCheck = /class=["']icon-check["']/.test(line);
        const isTileCheck = /data-tile-index=/.test(tag);
        if (!isSwitch && !isRowCheck && !isIconCheck && !isTileCheck) {
          nonSwitchMissingRole.push(`${file}:${i + 1}: ${tag}`);
        }
      }
    }
  }
  assert.deepEqual(nonSwitchMissingRole, [], `untagged native checkbox found: ${nonSwitchMissingRole.join('\n')}`);
});

test('V-13: 原生 button:disabled 具备清晰对比度且不穿透到 React .ce-root', () => {
  const styleCss = read('web/style.css');

  // Must not have unscoped global button:disabled rule that leaks into React .ce-root
  assert.doesNotMatch(
    styleCss,
    /(^|[\n}])button:disabled\{/m,
    'web/style.css must scope button:disabled outside .ce-root',
  );
  assert.doesNotMatch(
    styleCss,
    /(^|[\n}])button:hover:not\(:disabled\)\{/m,
    'web/style.css must scope button:hover outside .ce-root',
  );
  // Native button rules must exclude .ce-root descendants
  assert.match(styleCss, /:where\(button:not\(\.ce-root \*\)\):disabled\{/);
  // Native primary disabled buttons must have explicit disabled styling with visible border
  assert.match(styleCss, /\.primary:disabled,\.cmd\.primary:disabled[^{]*\{[^}]*border-color:/);
  // --disabled token must have sufficient contrast (>= 4.5:1 on #f0f0f0 hover surface)
  const disabledMatch = styleCss.match(/--disabled:(#[0-9a-fA-F]{6})/);
  assert.ok(disabledMatch, 'expected 6-digit hex --disabled token in web/style.css');
  const hex = disabledMatch[1];
  const lum = (h) => {
    const ch = [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) / 255);
    const lin = ch.map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  };
  const ratioOnHover = (lum('#f0f0f0') + 0.05) / (lum(hex) + 0.05);
  assert.ok(ratioOnHover >= 4.5, `--disabled (${hex}) contrast on #f0f0f0 is ${ratioOnHover.toFixed(2)}:1, expected >= 4.5:1`);
});

test('V-15: 原生弹窗按钮顺序统一为取消/次操作在左、主操作在右，关闭图标为无框深灰，输入聚焦为四边蓝框', () => {
  const styleCss = read('web/style.css');
  // Dialog form-actions right-aligned
  assert.match(styleCss, /dialog \.form-actions\{[^}]*justify-content:flex-end/);
  // Close button inside dialog-head / panel-head is frameless muted gray matching React
  assert.match(styleCss, /\.dialog-head \.cmd,\.dialog-heading \.cmd,\.panel-head \.cmd\{[^}]*color:var\(--text-2\)/);
  // Input focus uses four-sided brand ring matching React dialogs (no bottom-only blue bar or double black outline)
  assert.match(styleCss, /:where\(input:not\(\[type=checkbox\]\)[^\n{]+\):focus\{[^}]*border-color:var\(--brand\)[^}]*box-shadow:0 0 0 1px var\(--brand\)[^}]*outline:0/);
  assert.doesNotMatch(styleCss, /:focus\{border-bottom:2px solid var\(--brand\)/);

  // Every native dialog action bar with both Cancel/Back/Sync and Primary must place Primary last (on the right)
  const filesToCheck = [
    'web/ui.js',
    'web/app-printers.js',
    'web/app-agents.js',
    'web/app-jobs.js',
    'web/device-settings.js',
    'web/editor-layouts.js',
    'web/editor-data-ui.js',
    'web/editor-data-dock.js',
    'web/quick-print.js',
  ];
  for (const rel of filesToCheck) {
    const src = read(rel);
    const blocks = [...src.matchAll(/<div class="form-actions">([\s\S]*?)<\/div>/g)];
    for (const m of blocks) {
      const inner = m[1];
      // Skip quick-print page submit bar (outside dialog)
      if (inner.includes('id="submit-job"')) continue;
      const buttons = [...inner.matchAll(/<button\b[^>]*>[\s\S]*?<\/button>|\$\{command\([^}]+\)\}/g)].map((b) => b[0]);
      if (buttons.length < 2) continue;
      const primaryIdx = buttons.findIndex((b) => /\bprimary\b/.test(b));
      if (primaryIdx >= 0) {
        assert.equal(
          primaryIdx,
          buttons.length - 1,
          `${rel}: primary button must be last (rightmost) in dialog .form-actions: ${inner.trim()}`,
        );
      }
    }
  }
  // Also check confirmBox & setPriority button snippets
  assert.match(read('web/ui.js'), /<button[^>]*value="no"[^>]*>[\s\S]*?<\/button><button[^>]*value="yes"[^>]*primary/);
  assert.match(read('web/app-jobs.js'), /buttons:\s*'<button[^>]*>取消<\/button><button[^>]*class="primary"[^>]*>保存<\/button>'/);
});

test('V-18: 原生提示精简且快速打印隐藏 dpi/点数技术细节', () => {
  const dataUi = read('web/editor-data-ui.js');
  assert.match(dataUi, /const MARK_HELP = '勾选打印行';/);
  assert.doesNotMatch(dataUi, /勾选要打印的行/);

  const quickPrint = read('web/quick-print.js');
  assert.doesNotMatch(quickPrint, /preview-scale'\)\.textContent\s*=\s*[^;]*dpi/);
  assert.doesNotMatch(quickPrint, /× \$\{canvasResult\.height\} 点/);
  assert.doesNotMatch(quickPrint, /× \$\{page\.height\} 点/);
});

test('V-20: 顶栏折叠按钮与原生纯图标按钮补齐简短 data-tip 悬停提示', () => {
  const html = read('web/index.html');
  assert.match(html, /id="menu-toggle"[^>]*data-tip="导航"/);
  assert.match(html, /id="help-button"[^>]*data-tip="使用说明"/);
  const issues = read('web/issues.js');
  assert.match(issues, /class="issue-trigger [^"]*"[^>]*\$\{tip\(state\.ariaLabel\)\}/);
});

test('V-26: 设备详情侧栏不重复展示“同步”按钮（收敛至顶栏右上角统一同步）', () => {
  const printers = read('web/app-printers.js');
  assert.doesNotMatch(printers, /data-printer-command="sync"/);
});

test('V-31: 设备详情侧栏区分“编辑标签”与“编辑设备”并带悬停提示', () => {
  const printers = read('web/app-printers.js');
  assert.match(printers, /icon:\s*'edit',\s*text:\s*'编辑设备',\s*tipText:\s*'编辑设备',\s*attrs:\s*`data-printer-command="edit"/);
  assert.match(printers, /label:\s*'编辑设备',\s*icon:\s*'edit'/);
});

test('V-27: 数据页空状态统一“新建”/“导入”文案且全屏仅保留 1 个主色按钮', async () => {
  const { renderDataTableHtml } = await import('../web/editor-data.js');
  const { dataPageMarkup } = await import('../web/editor-data-ui.js');
  const emptyHtml = renderDataTableHtml({ columns: [] });
  assert.match(emptyHtml, />新建</);
  assert.match(emptyHtml, />导入</);
  assert.doesNotMatch(emptyHtml, /新建空表|导入表格/);
  assert.match(emptyHtml, /class="cmd primary"[^>]*data-data-import/);

  // Initial toolbar markup should not give #ed-import-data primary class simultaneously with empty state
  const toolbarHtml = dataPageMarkup();
  const importBtnMatch = toolbarHtml.match(/<button[^>]*id="ed-import-data"[^>]*>/);
  assert.ok(importBtnMatch, 'expected #ed-import-data button in toolbar');
  assert.doesNotMatch(importBtnMatch[0], /\bprimary\b/, 'top bar #ed-import-data should not be primary while empty');
  assert.match(read('web/data-view.js'), /ed-import-data'\)\?\.classList\.toggle\('primary'/);
});

test('V-28: 未入库数据集仅显示“未保存”，不出现语义重复的“未保存 · 已修改”', async () => {
  const mod = await import('../web/editor-data.js');
  assert.equal(typeof mod.formatDatasetVersion, 'function', 'formatDatasetVersion helper should be exported');
  assert.equal(mod.formatDatasetVersion(null, false), '');
  assert.equal(mod.formatDatasetVersion({ id: null, revision: null }, false), '未保存');
  assert.equal(mod.formatDatasetVersion({ id: null, revision: null }, true), '未保存');
  assert.equal(mod.formatDatasetVersion({ id: 'ds-1', revision: 2 }, false), 'v2');
  assert.equal(mod.formatDatasetVersion({ id: 'ds-1', revision: 2 }, true), 'v2 · 已修改');
  assert.match(read('web/data-view.js'), /formatDatasetVersion\(state\.dataset,\s*dirty\)/);
});

test('V-32: 快速打印“自动”开关行对齐相邻输入框底边、间距紧凑且字色与同级标签一致', () => {
  const styleCss = read('web/style.css');
  assert.match(
    styleCss,
    /\.quick-grid \.switch-row\{[^}]*align-self:end[^}]*justify-content:flex-start[^}]*gap:8px[^}]*min-height:32px[^}]*margin:12px 0 4px[^}]*font-weight:600[^}]*color:var\(--text\)/,
  );
  assert.match(
    styleCss,
    /\.quick-grid \.switch-row>\.switch-row-label[^{]*\{[^}]*flex:0 1 auto/,
  );
});

test('UF-33: 快速打印选全彩机时仅留一处“去编辑”入口，禁用输入区并给出简短原因', async () => {
  const quickMod = await import('../web/quick-print.js');
  assert.equal(typeof quickMod.quickSwitchState, 'function', 'quickSwitchState helper should be exported');

  const vc500w = { id: 'p-vc', adapter: 'brother_vc500w', model: 'VC-500W', color_capability: 'full_color_rgb24', enabled: true };
  const qlBi = { id: 'p-ql', adapter: 'brother_ql', model: 'QL-820NWB', color_capability: 'bicolor_black_red', roll_media_kind: 'dk_2251_bicolor', enabled: true };
  const mono = { id: 'p-pt', adapter: 'brother_raster', model: 'PT-P950NW', color_capability: 'monochrome_1bit', enabled: true };

  const vcState = quickMod.quickSwitchState(vc500w);
  assert.equal(vcState.mode, 'required');
  assert.equal(vcState.hideTopEditButton, true);
  assert.equal(vcState.disableBodyInputs, true);
  assert.equal(vcState.actionLabel, '去编辑');
  assert.ok(vcState.bannerText.length > 0 && vcState.bannerText.length <= 16, `bannerText too long: ${vcState.bannerText}`);
  assert.ok(vcState.emptyPreviewText.length > 0 && vcState.emptyPreviewText.length <= 16);

  const biState = quickMod.quickSwitchState(qlBi);
  assert.equal(biState.mode, 'hint');
  assert.equal(biState.hideTopEditButton, false);
  assert.equal(biState.disableBodyInputs, false);

  const monoState = quickMod.quickSwitchState(mono);
  assert.equal(monoState.mode, 'none');
  assert.equal(monoState.hideTopEditButton, false);
  assert.equal(monoState.disableBodyInputs, false);

  const src = read('web/quick-print.js');
  assert.match(src, /<fieldset id="quick-body-inputs" class="plain">/);
  assert.match(src, /\$\('quick-open-editor'\)\.hidden\s*=\s*state\.hideTopEditButton/);
  assert.match(src, /\$\('quick-body-inputs'\)\.disabled\s*=\s*locked \|\| sw\.disableBodyInputs/);
});

test('UF-11: 数据事件总线、删列引用检查与统一编辑器宿主支持双向流水号与 v3 文档引用检查', async () => {
  const { countFieldReferences, deleteColumn } = await import('../web/editor-data-ops.js');
  const { createDataEventBus } = await import('../web/editor-data.js');
  const { createUnifiedHostBridge, mountUnifiedEditorHost } = await import('../web/unified-editor-host.js');

  // 1) v3 UnifiedDocument field references: content, dt_offset_field, partial_sequence, non-mirrored table_groups
  const v3Doc = {
    schema_version: 3,
    objects: [
      { id: 't1', type: 'text', content: '工号：{{编号}}' },
      { id: 'b1', type: 'barcode', content: 'SN-{{编号}}' },
      { id: 'b2', type: 'barcode', content: 'FIXED-001', partial_sequence: { enabled: true, start: 6, length: 3, field: '编号' } },
      { id: 'd1', type: 'datetime', dt_offset_field: '编号' },
      { id: 'c1', type: 'text', content: '{{编号}}', table_group: 'tb-mirrored' },
    ],
    table_groups: [
      { id: 'tb-mirrored', cells: [{ row: 0, col: 0, text: '{{编号}}' }] },
      { id: 'tb-only', cells: [{ row: 0, col: 0, text: '格-{{编号}}' }, { row: 0, col: 1, text: '', datetime: { dt_offset_field: '编号' } }] },
    ],
  };
  // 5 in objects (t1, b1, b2, d1, c1) + 2 in tb-only (tb-mirrored not double-counted) = 7
  assert.equal(countFieldReferences(v3Doc, '编号'), 7);

  const sampleData = { columns: ['编号', '名称'], rows: [['001', '甲']], marked: [true], joint_fields: [] };
  const delRes = deleteColumn(sampleData, 0, { document: v3Doc, documents: [v3Doc] });
  assert.equal(delRes.deletedName, '编号');
  assert.equal(delRes.affectedObjects, 7);

  // 2) createDataEventBus sequence sync & document provider registry
  const bus = createDataEventBus();
  assert.equal(typeof bus.getSequence, 'function');
  assert.equal(typeof bus.setSequence, 'function');
  assert.equal(typeof bus.registerDocumentProvider, 'function');
  assert.equal(typeof bus.getDocuments, 'function');

  const receivedSeq = [];
  const offSeq = bus.on('sequence:changed', (payload) => receivedSeq.push(payload));
  bus.setSequence({ enabled: true, field: '序号', start: 10, step: 2, width: 4 }, 'data-view');
  assert.equal(receivedSeq.length, 1);
  assert.equal(receivedSeq[0].source, 'data-view');
  assert.equal(bus.getSequence()?.enabled, true);
  assert.equal(bus.getSequence()?.start, 10);
  offSeq();

  const unregister = bus.registerDocumentProvider('unified-editor', () => v3Doc);
  assert.equal(bus.getDocuments().length, 1);
  assert.equal(bus.getDocuments()[0], v3Doc);
  unregister();
  assert.equal(bus.getDocuments().length, 0);

  // 3) createUnifiedHostBridge + mountUnifiedEditorHost auto-links getDocument and setSequence
  const bridge = createUnifiedHostBridge({
    sessionFetch: async () => new Response('{}'),
    getPrinters: () => [],
    getDefaultStrategy: () => 'balanced',
    toast: () => {},
    onSubmitted: () => {},
    syncPrinters: async () => {},
    navigateTo: () => {},
    eventBus: bus,
  });
  assert.equal(typeof bridge.getSequence, 'function');
  assert.equal(typeof bridge.setSequence, 'function');
  assert.equal(typeof bridge.registerDocumentProvider, 'function');
  bridge.setSequence({ enabled: true, field: '序号', start: 5, step: 1, width: 3 });
  assert.equal(bus.getSequence()?.start, 5);

  const pushedToInstance = [];
  const fakeContainer = { innerHTML: '', replaceChildren() {}, querySelector() { return null; } };
  const host = mountUnifiedEditorHost({
    sessionFetch: async () => new Response('{}'),
    getPrinters: () => [],
    getDefaultStrategy: () => 'balanced',
    toast: () => {},
    onSubmitted: () => {},
    syncPrinters: async () => {},
    navigateTo: () => {},
    eventBus: bus,
    container: fakeContainer,
    ensureCss: async () => {},
    importEntry: async () => ({
      mountUnifiedEditor: () => ({
        activate() {},
        deactivate() {},
        getDocument: () => v3Doc,
        setSequence: (seq) => pushedToInstance.push(seq),
        disconnect() {},
        unmount() {},
      }),
    }),
  });
  await host.activate('editor', '');
  assert.equal(bus.getDocuments().length, 1);
  assert.equal(bus.getDocuments()[0], v3Doc);
  bus.setSequence({ enabled: true, field: '序号', start: 99, step: 1, width: 3 }, 'data-view');
  assert.equal(pushedToInstance.length, 1);
  assert.equal(pushedToInstance[0]?.start, 99);
  // Events originating from unified editor itself should not echo back
  bus.setSequence({ enabled: false, field: '序号', start: 1, step: 1, width: 3 }, 'editor');
  assert.equal(pushedToInstance.length, 1);
  host.disconnect();
  assert.equal(bus.getDocuments().length, 0);

  // 4) data-view.js hooks bus sequence sync and bus.getDocuments()
  const dataViewSrc = read('web/data-view.js');
  assert.match(dataViewSrc, /bus\.setSequence\?\.\(/);
  assert.match(dataViewSrc, /bus\.on\('sequence:changed'/);
  assert.match(dataViewSrc, /documents:\s*bus\.getDocuments\?\.\(\)/);
});

test('UF-12: 通用请求断网/超时提示“请重试”，仅打印提交接口提示“请检查任务页”', async () => {
  const common = await import('../web/app-common.js');
  assert.equal(typeof common.isPrintSubmitRequest, 'function');
  assert.equal(typeof common.networkErrorMessage, 'function');

  // Print submission endpoints -> check jobs page
  for (const path of ['/api/jobs', '/api/jobs/native', '/api/jobs/batch', '/api/jobs/job-123/recover']) {
    assert.equal(common.isPrintSubmitRequest(path, 'POST'), true, `expected print submit: POST ${path}`);
    assert.equal(common.networkErrorMessage('network', path, 'POST'), '网络中断，请检查任务页');
    assert.equal(common.networkErrorMessage('timeout', path, 'POST'), '请求超时，请检查任务页');
  }

  // Non-print or GET requests -> retry
  const nonPrintCases = [
    ['GET', '/api/jobs'],
    ['GET', '/api/templates'],
    ['POST', '/api/templates'],
    ['PUT', '/api/templates/tpl-1'],
    ['POST', '/api/drafts'],
    ['POST', '/api/datasets'],
    ['POST', '/api/print/preview'],
    ['POST', '/api/printers/p-1/probe'],
    ['POST', '/api/jobs/job-1/cancel'],
    ['GET', '/api/overview'],
  ];
  for (const [method, path] of nonPrintCases) {
    assert.equal(common.isPrintSubmitRequest(path, method), false, `should not be print submit: ${method} ${path}`);
    assert.equal(common.networkErrorMessage('network', path, method), '网络中断，请重试');
    assert.equal(common.networkErrorMessage('timeout', path, method), '请求超时，请重试');
  }

  const appSrc = read('web/app.js');
  assert.match(appSrc, /networkErrorMessage\('timeout',\s*path,\s*method\)/);
  assert.match(appSrc, /networkErrorMessage\('network',\s*path,\s*method\)/);
  assert.doesNotMatch(appSrc, /new Error\('网络中断，请检查任务页'\)/);
  assert.doesNotMatch(appSrc, /new Error\('请求超时，请检查任务页'\)/);
});
