import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import {
  COLOR_CAPABILITY,
  COLOR_MODES,
  buildEditorHash,
  canOpenPrinterInEditor,
  colorModeForCapability,
  editorForDocument,
  editorRouteForNewLabel,
  editorRouteForPrinter,
  editorRouteForRecovery,
  monoEditorPrinterSupport,
  monoPrinterOptionLabel,
  parseEditorHashParams,
  preferredMonoPrinter,
  printerColorCapability,
} from '../web/editor-routing.js';
import {
  canonicalizeEditorHash,
  mountUnifiedEditorHost,
  parseUnifiedEditorParams,
  redirectColorEditorHash,
} from '../web/unified-editor-host.js';

const VC500W = {
  id: 'vc-1',
  name: 'VC-500W 彩色机',
  adapter: 'brother_vc500w',
  model: 'VC-500W',
  enabled: true,
  status: 'ready',
  media_width_mm: 50,
  color_capability: 'full_color_rgb24',
};

const QL_BICOLOR = {
  id: 'ql-bi',
  name: 'QL-820NWB 黑红机',
  adapter: 'brother_ql',
  model: 'QL-820NWB',
  enabled: true,
  status: 'ready',
  media_width_mm: 62,
  color_capability: 'bicolor_black_red',
  roll_media_kind: 'dk_2251_bicolor',
  roll_media_confirmable: true,
};

const QL_UNCONFIRMED = {
  id: 'ql-ask',
  name: 'QL-820NWB 待确认',
  adapter: 'brother_ql',
  model: 'QL-820NWB',
  enabled: true,
  status: 'ready',
  media_width_mm: 62,
  color_capability: 'monochrome_1bit',
  roll_media_kind: 'unknown',
  roll_media_confirmable: true,
};

const MONO_PT = {
  id: 'pt-1',
  name: 'PT-P950NW',
  adapter: 'brother_raster',
  model: 'PT-P950NW',
  enabled: true,
  status: 'ready',
  media_width_mm: 24,
  color_capability: 'monochrome_1bit',
};

const RAW_PRINTER = {
  id: 'raw-1',
  name: 'RAW 端口',
  adapter: 'raw_tcp',
  model: 'RAW',
  enabled: true,
  status: 'port_ready',
};

test('按实时 color_capability 与耗材推荐色彩模式，所有设备统一跳 #editor 并携带 mode=', () => {
  assert.deepEqual(COLOR_MODES, ['full_color', 'bicolor_black_red']);

  assert.equal(printerColorCapability(VC500W), COLOR_CAPABILITY.FULL_COLOR);
  assert.equal(printerColorCapability(QL_BICOLOR), COLOR_CAPABILITY.BICOLOR);
  assert.equal(printerColorCapability(QL_UNCONFIRMED), COLOR_CAPABILITY.MONOCHROME);
  assert.equal(printerColorCapability(MONO_PT), COLOR_CAPABILITY.MONOCHROME);
  assert.equal(printerColorCapability(null), COLOR_CAPABILITY.MONOCHROME);

  assert.equal(colorModeForCapability(COLOR_CAPABILITY.FULL_COLOR), 'full_color');
  assert.equal(colorModeForCapability(COLOR_CAPABILITY.BICOLOR), 'bicolor_black_red');
  assert.equal(colorModeForCapability(COLOR_CAPABILITY.MONOCHROME), 'monochrome');
  assert.equal(colorModeForCapability(null), 'monochrome');

  // Supply overrides can downgrade a color printer to monochrome, never upgrade a mono printer.
  assert.equal(editorRouteForPrinter(QL_BICOLOR, { supply: { roll_media_kind: 'dk_2205_mono' } }).colorMode, 'monochrome');
  assert.equal(editorRouteForPrinter(QL_BICOLOR, { supply: { color_mode: 'monochrome' } }).colorMode, 'monochrome');
  assert.equal(editorRouteForPrinter(MONO_PT, { supply: { color_mode: 'full_color' } }).colorMode, 'monochrome');
  assert.equal(editorRouteForPrinter(null).colorMode, 'monochrome');

  assert.deepEqual(editorRouteForPrinter(VC500W), {
    editor: 'unified',
    colorCapability: 'full_color_rgb24',
    colorMode: 'full_color',
    printerId: 'vc-1',
    hash: '#editor?printer=vc-1&mode=full_color',
  });

  assert.deepEqual(editorRouteForPrinter(QL_BICOLOR), {
    editor: 'unified',
    colorCapability: 'bicolor_black_red',
    colorMode: 'bicolor_black_red',
    printerId: 'ql-bi',
    hash: '#editor?printer=ql-bi&mode=bicolor_black_red',
  });

  // Unconfirmed 62 mm QL roll MUST recommend monochrome until user confirms DK-2251.
  assert.deepEqual(editorRouteForPrinter(QL_UNCONFIRMED), {
    editor: 'unified',
    colorCapability: 'monochrome_1bit',
    colorMode: 'monochrome',
    printerId: 'ql-ask',
    hash: '#editor?printer=ql-ask&mode=monochrome',
  });

  // Once confirmed as dk_2251_bicolor and backend reports bicolor_black_red, mode upgrades immediately.
  const confirmedQl = { ...QL_UNCONFIRMED, color_capability: 'bicolor_black_red', roll_media_kind: 'dk_2251_bicolor' };
  assert.equal(editorRouteForPrinter(confirmedQl).hash, '#editor?printer=ql-ask&mode=bicolor_black_red');

  assert.deepEqual(editorRouteForPrinter(MONO_PT), {
    editor: 'unified',
    colorCapability: 'monochrome_1bit',
    colorMode: 'monochrome',
    printerId: 'pt-1',
    hash: '#editor?printer=pt-1&mode=monochrome',
  });

  // RAW TCP and empty device fall back to unified #editor without printer param.
  assert.equal(canOpenPrinterInEditor(RAW_PRINTER), false);
  assert.equal(canOpenPrinterInEditor(VC500W), true);
  assert.equal(editorRouteForPrinter(RAW_PRINTER).hash, '#editor');
  assert.equal(editorRouteForPrinter(null, { startNew: true }).hash, '#editor?new=1');

  // Retired legacyEditor option is ignored; all routes stay on unified #editor.
  assert.equal(
    editorRouteForPrinter(VC500W, { legacyEditor: true }).hash,
    '#editor?printer=vc-1&mode=full_color',
  );
  assert.equal(
    editorRouteForPrinter(MONO_PT, { legacyEditor: true }).hash,
    '#editor?printer=pt-1&mode=monochrome',
  );
});

test('新建标签按首选可用设备推荐色彩模式，统一打开 #editor', () => {
  assert.equal(editorRouteForNewLabel([]).hash, '#editor?new=1');
  assert.equal(editorRouteForNewLabel([RAW_PRINTER]).hash, '#editor?new=1');
  assert.equal(editorRouteForNewLabel([VC500W]).hash, '#editor?printer=vc-1&mode=full_color&new=1');
  assert.equal(editorRouteForNewLabel([QL_BICOLOR]).hash, '#editor?printer=ql-bi&mode=bicolor_black_red&new=1');
  assert.equal(editorRouteForNewLabel([QL_UNCONFIRMED]).hash, '#editor?printer=ql-ask&mode=monochrome&new=1');
  assert.equal(editorRouteForNewLabel([MONO_PT]).hash, '#editor?printer=pt-1&mode=monochrome&new=1');

  // Offline mono printer skipped in favor of ready color printer.
  const offlineMono = { ...MONO_PT, status: 'offline' };
  assert.equal(editorRouteForNewLabel([offlineMono, VC500W]).hash, '#editor?printer=vc-1&mode=full_color&new=1');

  // Explicit preferredPrinterId overrides default ranking when enabled.
  assert.equal(
    editorRouteForNewLabel([MONO_PT, QL_BICOLOR], { preferredPrinterId: 'ql-bi' }).hash,
    '#editor?printer=ql-bi&mode=bicolor_black_red&new=1',
  );
});

test('草稿、模板与异常恢复统一由 #editor 承接，保留来源快照与设备参数', () => {
  assert.equal(editorForDocument({ editor_kind: 'color' }), 'unified');
  assert.equal(editorForDocument({ editor_kind: 'mono' }), 'unified');
  assert.equal(editorForDocument({ editor_kind: 'unified' }), 'unified');
  assert.equal(editorForDocument({ source_kind: 'color_editor' }), 'unified');
  assert.equal(editorForDocument({ source_kind: 'editor' }), 'unified');
  assert.equal(editorForDocument({ schema_version: 2 }), 'unified');
  assert.equal(editorForDocument({ schema_version: 3 }), 'unified');
  assert.equal(editorForDocument(null), 'unified');

  // Recovery from color editor routes to unified #editor carrying draft/template without overriding color_mode.
  assert.deepEqual(
    editorRouteForRecovery({ sourceKind: 'color_editor', draftId: 'd-1', printerId: 'vc-1' }, VC500W),
    {
      editor: 'unified',
      printerId: 'vc-1',
      hash: '#editor?printer=vc-1&draft=d-1',
    },
  );
  assert.deepEqual(
    editorRouteForRecovery({ sourceKind: 'color_editor', templateId: 't-1', printerId: 'ql-bi' }, QL_BICOLOR),
    {
      editor: 'unified',
      printerId: 'ql-bi',
      hash: '#editor?printer=ql-bi&template=t-1',
    },
  );
  // Recovery from mono editor also routes to unified #editor with its draft so v1 auto-migrates.
  assert.deepEqual(
    editorRouteForRecovery({ sourceKind: 'editor', draftId: 'd-mono', printerId: 'ql-bi' }, QL_BICOLOR),
    {
      editor: 'unified',
      printerId: 'ql-bi',
      hash: '#editor?printer=ql-bi&draft=d-mono',
    },
  );
  // When jobId/recoveryJobId is provided, prefers ?recovery= so UnifiedHostController runs loadRecoveryJob.
  assert.deepEqual(
    editorRouteForRecovery({ jobId: 'job-99', draftId: 'd-mono', printerId: 'pt-1' }, MONO_PT),
    {
      editor: 'unified',
      printerId: 'pt-1',
      recoveryJobId: 'job-99',
      hash: '#editor?printer=pt-1&recovery=job-99',
    },
  );
  // Without draft/template/jobId, recommends printer's color mode.
  assert.deepEqual(
    editorRouteForRecovery({ printerId: 'vc-1' }, VC500W),
    {
      editor: 'unified',
      printerId: 'vc-1',
      hash: '#editor?printer=vc-1&mode=full_color',
    },
  );
});

test('单色链路（快速打印与旧版单色回退）选机兼容性保持并指向统一 #editor', () => {
  const vcSupport = monoEditorPrinterSupport(VC500W);
  assert.equal(vcSupport.canPrint, false);
  assert.equal(vcSupport.switchRequired, true);
  assert.equal(vcSupport.targetEditor, 'unified');
  assert.equal(vcSupport.targetHash, '#editor?printer=vc-1&mode=full_color');
  assert.equal(vcSupport.optionTag, '彩色');
  assert.equal(vcSupport.actionLabel, '去编辑');
  assert.equal(monoPrinterOptionLabel(VC500W, 'VC-500W · 50 mm'), 'VC-500W · 50 mm · 彩色');

  const qlSupport = monoEditorPrinterSupport(QL_BICOLOR);
  assert.equal(qlSupport.canPrint, true);
  assert.equal(qlSupport.switchRequired, false);
  assert.equal(qlSupport.suggestColorEditor, true);
  assert.equal(qlSupport.targetEditor, 'unified');
  assert.equal(qlSupport.targetHash, '#editor?printer=ql-bi&mode=bicolor_black_red');
  assert.equal(qlSupport.optionTag, '黑红');

  const unconfirmedSupport = monoEditorPrinterSupport(QL_UNCONFIRMED);
  assert.equal(unconfirmedSupport.canPrint, true);
  assert.equal(unconfirmedSupport.switchRequired, false);
  assert.equal(unconfirmedSupport.suggestColorEditor, false);
  assert.equal(unconfirmedSupport.optionTag, '');

  const monoSupport = monoEditorPrinterSupport(MONO_PT);
  assert.equal(monoSupport.canPrint, true);
  assert.equal(monoSupport.switchRequired, false);
  assert.equal(monoSupport.suggestColorEditor, false);

  // preferredMonoPrinter avoids full-color VC-500W while keeping mono and QL bicolor eligible.
  assert.equal(preferredMonoPrinter([VC500W, MONO_PT])?.id, 'pt-1');
  assert.equal(preferredMonoPrinter([VC500W, QL_BICOLOR])?.id, 'ql-bi');
  assert.equal(preferredMonoPrinter([VC500W]), null);
});

test('哈希参数构建、解析、#color-editor 无损重定向与退役参数丢弃', () => {
  const hash = buildEditorHash('unified', {
    printerId: 'vc-1',
    colorMode: 'full_color',
    draftId: 'd-1',
    templateId: 't-1',
    recoveryJobId: 'j-1',
    startNew: true,
  });
  assert.equal(hash, '#editor?printer=vc-1&mode=full_color&draft=d-1&template=t-1&recovery=j-1&new=1');
  assert.deepEqual(parseEditorHashParams(hash.split('?')[1]), {
    printerId: 'vc-1',
    colorMode: 'full_color',
    draftId: 'd-1',
    templateId: 't-1',
    recoveryJobId: 'j-1',
    startNew: true,
  });
  assert.deepEqual(parseUnifiedEditorParams('printer=pt-1&mode=monochrome&recoveryJob=j-2'), {
    printerId: 'pt-1',
    colorMode: 'monochrome',
    recoveryJobId: 'j-2',
  });
  assert.deepEqual(parseEditorHashParams('?printerId=p-2&mode=invalid&new=0'), {
    printerId: 'p-2',
  });
  assert.deepEqual(parseEditorHashParams(''), {});

  // 1-arg unified convenience and legacy 'color' caller compatibility both produce #editor.
  assert.equal(buildEditorHash({ printerId: 'pt-1', colorMode: 'monochrome' }), '#editor?printer=pt-1&mode=monochrome');
  assert.equal(buildEditorHash('color', { printerId: 'vc-1', colorMode: 'full_color' }), '#editor?printer=vc-1&mode=full_color');

  // #color-editor lossless redirect & alias parameter mapping, dropping legacy_editor & unified.
  assert.equal(redirectColorEditorHash(''), '#editor');
  assert.equal(
    redirectColorEditorHash('printer=vc-1&mode=full_color&draft=d-1'),
    '#editor?printer=vc-1&mode=full_color&draft=d-1',
  );
  assert.equal(
    redirectColorEditorHash('?printerId=ql-bi&colorMode=bicolor_black_red&templateId=t-2&recoveryJobId=j-9&new=true'),
    '#editor?printer=ql-bi&mode=bicolor_black_red&template=t-2&recovery=j-9&new=1',
  );
  assert.equal(
    redirectColorEditorHash('printer=vc-1&printerId=ignored&mode=invalid&unified=1&legacy_editor=1&extra=ok'),
    '#editor?printer=vc-1&extra=ok',
  );
  assert.equal(redirectColorEditorHash('legacy_editor=1'), '#editor');

  // canonicalizeEditorHash strips retired legacy_editor/unified params on #editor bookmarks.
  assert.equal(canonicalizeEditorHash(''), null);
  assert.equal(canonicalizeEditorHash('printer=pt-1&mode=monochrome'), null);
  assert.equal(canonicalizeEditorHash('legacy_editor=1'), '#editor');
  assert.equal(canonicalizeEditorHash('?legacy_editor=true&printer=pt-1'), '#editor?printer=pt-1');
  assert.equal(canonicalizeEditorHash('unified=1&legacy_editor=1&draft=d-9'), '#editor?draft=d-9');
  assert.equal(canonicalizeEditorHash('unified=1'), '#editor');
});

test('统一编辑器宿主对所有 #editor 参数（含退役参数）均正常激活并离开时停用', async () => {
  const events = [];
  let mountedCount = 0;
  const container = { innerHTML: '', querySelector: () => null, replaceChildren() { this.innerHTML = ''; } };

  const host = mountUnifiedEditorHost({
    container,
    baseUrl: 'https://example.local/assets/deadbeef00112233/unified-editor-host.js',
    sessionFetch: async () => ({ status: 200, ok: true, text: async () => '{}', blob: async () => new Blob() }),
    getPrinters: () => [],
    getDefaultStrategy: () => 'balanced',
    toast: () => {},
    onSubmitted: () => {},
    syncPrinters: async () => {},
    navigateTo: () => {},
    ensureCss: async () => {},
    importEntry: async () => ({
      mountUnifiedEditor() {
        mountedCount++;
        return {
          activate(params) { events.push(['activate', params]); },
          deactivate() { events.push(['deactivate']); },
          refreshPrinters() {},
          printersSynced() {},
          hasUnsaved: () => false,
          hasPending: () => false,
          async preserve() {},
          disconnect() {},
          unmount() {},
        };
      },
    }),
  });

  // Non-editor views never mount the unified editor.
  await host.activate('overview', '');
  await host.activate('jobs', '');
  assert.equal(host.isLoaded(), false);
  assert.equal(mountedCount, 0);

  // Retired ?legacy_editor=1 on #editor still lands in unified editor and ignores the retired flag.
  await host.activate('editor', 'legacy_editor=1&printer=pt-1');
  assert.equal(host.isLoaded(), true);
  assert.equal(mountedCount, 1);
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'pt-1' }]);

  // Default #editor (no ?unified=1) activates unified editor cleanly.
  await host.activate('editor', 'printer=vc-1&mode=full_color');
  assert.equal(mountedCount, 1);
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'vc-1', colorMode: 'full_color' }]);

  // ?unified=1 continues to work identically.
  await host.activate('editor', 'unified=1&printer=pt-1&mode=monochrome');
  assert.equal(mountedCount, 1);
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'pt-1', colorMode: 'monochrome' }]);

  // UF-16: #color-editor redirect without explicit mode carries one-shot preferColorMode intent.
  const redirectedVc = redirectColorEditorHash('printer=vc-1');
  assert.equal(redirectedVc, '#editor?printer=vc-1');
  await host.activate('editor', redirectedVc.split('?')[1] || '');
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'vc-1', preferColorMode: true }]);

  // Subsequent plain #editor?printer=vc-1 activation does NOT reuse stale preferColorMode intent.
  await host.activate('editor', 'printer=vc-1');
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'vc-1' }]);

  // Bare #color-editor (or #color-editor?legacy_editor=1) also carries one-shot preferColorMode intent.
  const redirectedBare = redirectColorEditorHash('legacy_editor=1');
  assert.equal(redirectedBare, '#editor');
  await host.activate('editor', '');
  assert.deepEqual(events.at(-1), ['activate', { preferColorMode: true }]);

  // Explicit mode= or draft= on #color-editor does NOT attach preferColorMode.
  const redirectedExplicit = redirectColorEditorHash('printer=vc-1&mode=monochrome');
  assert.equal(redirectedExplicit, '#editor?printer=vc-1&mode=monochrome');
  await host.activate('editor', redirectedExplicit.split('?')[1] || '');
  assert.deepEqual(events.at(-1), ['activate', { printerId: 'vc-1', colorMode: 'monochrome' }]);

  // Leaving #editor cleanly deactivates unified editor.
  await host.activate('overview', '');
  assert.deepEqual(events.at(-1), ['deactivate']);
});

test('editor-routing.js 与单一导航入口在 web_assets_files.rs、index.html 与 app.js 正确登记', () => {
  const assetsRs = fs.readFileSync(new URL('../src/web_assets_files.rs', import.meta.url), 'utf8');
  const indexHtml = fs.readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
  const appJs = fs.readFileSync(new URL('../web/app.js', import.meta.url), 'utf8');
  assert.match(assetsRs, /"editor-routing\.js"/);
  assert.match(indexHtml, /<link rel="modulepreload" href="\/editor-routing\.js">/);
  assert.match(indexHtml, /<a href="#editor" data-view="editor" data-icon="label">编辑<\/a>/);
  assert.doesNotMatch(indexHtml, /<a href="#color-editor"/);
  assert.doesNotMatch(indexHtml, /id="view-editor"/);
  assert.doesNotMatch(indexHtml, /id="view-color-editor"/);
  assert.match(appJs, /redirectColorEditorHash/);
  assert.match(appJs, /canonicalizeEditorHash/);
  assert.doesNotMatch(appJs, /legacy_editor/);
});

test('壳层全部入口均挂接统一分流模块且任务恢复携带来源类型与设备编号', async () => {
  const { buildEditorResumeRequest } = await import('../web/job-recovery.js');
  const colorResume = buildEditorResumeRequest({
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 4,
    total_pages: 4,
    source_ref: { source_kind: 'color_editor', draft_id: 'd-color-1' },
    job: { id: 'j-1', printer_id: 'vc-1', copies: 2, native: { source_pages: 2, output_pages: 4 } },
  }, 2);
  assert.equal(colorResume.sourceKind, 'color_editor');
  assert.equal(colorResume.printerId, 'vc-1');
  // A resume request carries its job, so the route names the job and the editor restores the source from it.
  assert.equal(colorResume.jobId, 'j-1');
  assert.equal(colorResume.startPage, 2);
  assert.equal(editorRouteForRecovery(colorResume, VC500W).hash, '#editor?printer=vc-1&recovery=j-1&resume_page=2');
  assert.equal(editorRouteForRecovery({ ...colorResume, jobId: undefined }, VC500W).hash, '#editor?printer=vc-1&draft=d-color-1');

  const monoResume = buildEditorResumeRequest({
    default_resume_page: 2,
    page_start_global: 1,
    page_end_global: 4,
    total_pages: 4,
    source_ref: { source_kind: 'editor', draft_id: 'd-mono-1' },
    job: { id: 'j-2', printer_id: 'ql-bi', copies: 1, native: { source_pages: 4, output_pages: 4 } },
  }, 2);
  assert.equal(monoResume.sourceKind, 'editor');
  assert.equal(monoResume.startPage, 2);
  assert.equal(editorRouteForRecovery(monoResume, QL_BICOLOR).hash, '#editor?printer=ql-bi&recovery=j-2&resume_page=2');

  const appJs = fs.readFileSync(new URL('../web/app.js', import.meta.url), 'utf8');
  const printersJs = fs.readFileSync(new URL('../web/app-printers.js', import.meta.url), 'utf8');
  const quickJs = fs.readFileSync(new URL('../web/quick-print.js', import.meta.url), 'utf8');
  assert.match(appJs, /editorRouteForNewLabel/);
  assert.match(appJs, /editorRouteForPrinter/);
  assert.match(appJs, /editorRouteForRecovery/);
  assert.match(printersJs, /data-printer-command="edit-label"/);
  assert.match(quickJs, /id="quick-open-editor"/);
  assert.match(quickJs, /monoEditorPrinterSupport/);
});

test('代理 USB 接入的 Brother QL-8xx 与 QL-21xx 色彩推荐与局域网机型完全一致', () => {
  const agentQl800Unconfirmed = {
    id: 'agent-ql800-ask',
    name: '代理 QL-800',
    adapter: 'brother_ql',
    model: 'QL-800',
    endpoint: 'agent://agent-1/04f9-209b-sn-1',
    enabled: true,
    status: 'ready',
    media_width_mm: 62,
    color_capability: 'monochrome_1bit',
    roll_media_kind: 'unknown',
    roll_media_confirmable: true,
  };
  const agentQl800Bicolor = {
    ...agentQl800Unconfirmed,
    id: 'agent-ql800-bi',
    color_capability: 'bicolor_black_red',
    roll_media_kind: 'dk_2251_bicolor',
  };
  const agentQl820Bicolor = {
    ...QL_BICOLOR,
    id: 'agent-ql820-bi',
    endpoint: 'agent://agent-1/04f9-209d-sn-1',
  };
  const agentQl2110Bicolor = {
    id: 'agent-ql2110-bi',
    name: '代理 QL-2110',
    adapter: 'brother_ql2',
    model: 'QL-2110',
    endpoint: 'agent://agent-1/04f9-2228-sn-1',
    enabled: true,
    status: 'ready',
    media_width_mm: 62,
    color_capability: 'bicolor_black_red',
  };
  const agentQl2110Mono = {
    ...agentQl2110Bicolor,
    id: 'agent-ql2110-mono',
    color_capability: 'monochrome_1bit',
  };

  assert.equal(editorRouteForPrinter(agentQl800Unconfirmed).hash, '#editor?printer=agent-ql800-ask&mode=monochrome');
  assert.equal(
    editorRouteForPrinter(agentQl800Bicolor).hash,
    '#editor?printer=agent-ql800-bi&mode=bicolor_black_red',
  );
  assert.equal(
    editorRouteForPrinter(agentQl820Bicolor).editor,
    editorRouteForPrinter(QL_BICOLOR).editor,
  );
  assert.equal(
    editorRouteForPrinter(agentQl820Bicolor).colorMode,
    editorRouteForPrinter(QL_BICOLOR).colorMode,
  );
  assert.equal(
    editorRouteForPrinter(agentQl2110Bicolor).hash,
    '#editor?printer=agent-ql2110-bi&mode=bicolor_black_red',
  );
  assert.equal(editorRouteForPrinter(agentQl2110Mono).hash, '#editor?printer=agent-ql2110-mono&mode=monochrome');

  const ql800Support = monoEditorPrinterSupport(agentQl800Bicolor);
  assert.equal(ql800Support.canPrint, true);
  assert.equal(ql800Support.suggestColorEditor, true);
  assert.equal(ql800Support.optionTag, '黑红');

  const ql2110Support = monoEditorPrinterSupport(agentQl2110Bicolor);
  assert.equal(ql2110Support.canPrint, true);
  assert.equal(ql2110Support.suggestColorEditor, true);
  assert.equal(ql2110Support.optionTag, '黑红');
});

test('续打起始张参数、历史任务路由与全站路由收口（零手拼 #editor?、零多余 unified=1）', async () => {
  assert.equal(buildEditorHash.RECOVERY_START_PAGE_PARAM, 'resume_page');

  // buildEditorHash & parseEditorHashParams & redirectColorEditorHash support resume_page cleanly.
  const recHash = buildEditorHash('unified', {
    printerId: 'pt-1',
    recoveryJobId: 'job-7',
    recoveryStartPage: 4,
  });
  assert.equal(recHash, '#editor?printer=pt-1&recovery=job-7&resume_page=4');
  assert.deepEqual(parseEditorHashParams(recHash.split('?')[1]), {
    printerId: 'pt-1',
    recoveryJobId: 'job-7',
    recoveryStartPage: 4,
  });
  // Without recoveryJobId, resume_page is omitted when building.
  assert.equal(buildEditorHash('unified', { printerId: 'pt-1', recoveryStartPage: 4 }), '#editor?printer=pt-1');
  // Invalid start page values are ignored on both build and parse.
  assert.equal(buildEditorHash('unified', { recoveryJobId: 'job-7', recoveryStartPage: 0 }), '#editor?recovery=job-7');
  assert.deepEqual(parseEditorHashParams('recovery=job-7&resume_page=0'), { recoveryJobId: 'job-7' });
  assert.deepEqual(parseEditorHashParams('recovery=job-7&resume_page=-3'), { recoveryJobId: 'job-7' });
  assert.deepEqual(parseEditorHashParams('recovery=job-7&resume_page=abc'), { recoveryJobId: 'job-7' });
  assert.deepEqual(parseEditorHashParams('recovery=job-7&resumePage=3'), {
    recoveryJobId: 'job-7',
    recoveryStartPage: 3,
  });
  assert.equal(
    redirectColorEditorHash('recoveryJobId=job-7&resumePage=5&unified=1'),
    '#editor?recovery=job-7&resume_page=5',
  );

  // Batch segment resume uses 1-based job-local resumeStartPage rather than global startPage.
  const { buildEditorResumeRequest } = await import('../web/job-recovery.js');
  const segReq = buildEditorResumeRequest({
    default_resume_page: 2,
    page_start_global: 11,
    page_end_global: 15,
    total_pages: 5,
    source_ref: { source_kind: 'unified_editor', editor_kind: 'unified', draft_id: 'd-seg' },
    job: { id: 'j-seg', printer_id: 'pt-1', copies: 1, native: { source_pages: 5, output_pages: 5 } },
  }, 3);
  assert.equal(segReq.startPage, 13);
  assert.equal(segReq.resumeStartPage, 3);
  assert.equal(editorRouteForRecovery(segReq, MONO_PT).hash, '#editor?printer=pt-1&recovery=j-seg&resume_page=3');

  // Historical job edit (`{ recovery: false }`) preserves source without forcing mode= or unified=1.
  const jobRoute = editorRouteForRecovery(
    { id: 'j-old', printer_id: 'vc-1', native: { source_ref: { draft_id: 'd-old', template_id: 't-old' } } },
    VC500W,
    { recovery: false },
  );
  assert.equal(jobRoute.hash, '#editor?printer=vc-1&draft=d-old&template=t-old');

  // Retired legacyEditor option is ignored by buildEditorHash; routes stay on #editor.
  assert.equal(
    buildEditorHash('mono', { legacyEditor: true, extraParams: [['printer', 'pt-1']] }),
    '#editor?printer=pt-1',
  );
  assert.equal(buildEditorHash('mono', { legacyEditor: true }), '#editor');

  // Static audit: NO file in web/ outside web/editor-routing.js hand-builds `#editor?` or emits `unified=1`.
  const webDir = new URL('../web/', import.meta.url);
  for (const entry of fs.readdirSync(webDir, { withFileTypes: true })) {
    if (!entry.isFile() || !entry.name.endsWith('.js')) continue;
    if (entry.name === 'editor-routing.js') continue;
    const src = fs.readFileSync(new URL(entry.name, webDir), 'utf8');
    // Strip comments so docstrings describing legacy compatibility do not false-positive.
    const code = src.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:])\/\/.*$/gm, '$1');
    assert.doesNotMatch(
      code,
      /`#editor\?|'#editor\?|"#editor\?/,
      `web/${entry.name} must delegate #editor?... route construction to web/editor-routing.js`,
    );
    assert.doesNotMatch(
      code,
      /params\.set\(\s*['"]unified['"]\s*,\s*['"]1['"]\s*\)/,
      `web/${entry.name} must not emit redundant unified=1`,
    );
  }

  // web/app-jobs.js must no longer preemptively intercept [data-action="new-label"] clicks.
  const appJobsJs = fs.readFileSync(new URL('../web/app-jobs.js', import.meta.url), 'utf8');
  assert.doesNotMatch(appJobsJs, /stopImmediatePropagation/);

  // web/app.js must close open native <dialog> elements on route change.
  const appJs = fs.readFileSync(new URL('../web/app.js', import.meta.url), 'utf8');
  assert.match(appJs, /closeOpenDialogs\(/);
});
