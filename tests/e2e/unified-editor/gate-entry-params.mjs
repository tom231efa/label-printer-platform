// Gate G11: End-to-end headless Chromium verification of unified editor entry parameters,
// route precedence (recovery > draft/template, URL printer > draft snapshot), start-page pass-through,
// non-recoverable job handling, missing draft/template fallback, URL mode downgrade confirmation
// (cancel + confirm + 1-step undo), and native <dialog> + React modal/overlay teardown on leave.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { deflateSync } from 'node:zlib';
import { openUnifiedEditor } from './browser-harness.mjs';
import { readUnifiedFixture } from './server-harness.mjs';

const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

/** Builds a valid 8-bit RGB PNG matching the target printer's exact pixel height and length. */
function makeSolidPngBase64(width, height, rgb = [255, 255, 255]) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 2; // RGB color type
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const rowLen = 1 + width * 3;
  const raw = Buffer.alloc(rowLen * height);
  for (let y = 0; y < height; y += 1) {
    const base = y * rowLen;
    raw[base] = 0; // filter None
    for (let x = 0; x < width; x += 1) {
      const px = base + 1 + x * 3;
      const dark = x >= 8 && x < 24 && y >= 8 && y < Math.min(height - 4, 24);
      raw[px] = dark ? 0 : rgb[0];
      raw[px + 1] = dark ? 0 : rgb[1];
      raw[px + 2] = dark ? 0 : rgb[2];
    }
  }
  const png = Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw)),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
  return png.toString('base64');
}

function extractJobList(data) {
  if (Array.isArray(data)) return data;
  if (Array.isArray(data?.items)) return data.items;
  if (Array.isArray(data?.jobs)) return data.jobs;
  return [];
}

async function pollJobStatus(server, jobId, targetStatuses, timeoutMs = 15_000) {
  const wanted = new Set(Array.isArray(targetStatuses) ? targetStatuses : [targetStatuses]);
  const deadline = Date.now() + timeoutMs;
  let lastStatus = 'unknown';
  while (Date.now() < deadline) {
    const res = await server.apiJson('/api/jobs?limit=50');
    const found = (res.ok ? extractJobList(res.data) : []).find((j) => j.id === jobId);
    if (found) {
      lastStatus = found.status;
      if (wanted.has(found.status)) return found;
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  throw new Error(`Timed out waiting for job ${jobId} to reach [${[...wanted].join(',')}], last=${lastStatus}`);
}

async function submitNativeJob(server, printerId, { name, pageCount, sourceRef }) {
  const capsRes = await server.apiJson(`/api/printers/${encodeURIComponent(printerId)}/print-capabilities`);
  assert.equal(capsRes.ok, true, `print-capabilities failed for ${printerId}: ${capsRes.status}`);
  const caps = capsRes.data;
  const modeId = caps.default_settings?.mode || caps.modes?.[0]?.id;
  const profile = (caps.modes || []).find((m) => m.id === modeId) || caps.modes?.[0];
  assert.ok(profile, `missing print profile for ${printerId}`);
  const height = profile.printable_height_points;
  const minW = (profile.min_length_dots || 120) + 32;
  const maxW = profile.max_length_dots || Math.max(minW, height + 64, 400);
  const width = Math.min(maxW, Math.max(minW, height + 32, 320));
  const pngB64 = makeSolidPngBase64(width, height);
  const pages = Array.from({ length: pageCount }, () => pngB64);

  const baseSettings = caps.default_settings || { mode: modeId };
  const previewRes = await server.apiJson('/api/print/preview', {
    method: 'POST',
    body: {
      printer_id: printerId,
      pages_base64: pages,
      copies: 1,
      settings: baseSettings,
    },
  });
  assert.equal(
    previewRes.ok,
    true,
    `POST /api/print/preview (${name}) failed: ${previewRes.status} ${JSON.stringify(previewRes.data)}`,
  );
  const preview = previewRes.data;

  const res = await server.apiJson('/api/jobs/native', {
    method: 'POST',
    body: {
      printer_id: printerId,
      name,
      pages_base64: pages,
      copies: 1,
      settings: preview.effective_settings || baseSettings,
      media_signature: preview.media_signature ?? null,
      target_fingerprint: preview.target_fingerprint ?? null,
      idempotency_key: randomUUID(),
      source_ref: sourceRef,
    },
  });
  assert.equal(res.ok, true, `POST /api/jobs/native (${name}) failed: ${res.status} ${JSON.stringify(res.data)}`);
  return res.data.job;
}

async function waitForUnifiedActive(page) {
  await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
    timeout: 15_000,
  });
  await page.waitForSelector(
    '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
    { timeout: 15_000 },
  );
  await page.waitForTimeout(300);
}

async function countLayers(page) {
  return page.locator('[data-testid="unified-layers-tree"] [data-testid^="layer-row-"]').count();
}

async function readDocTitle(page) {
  return (await page.locator('[data-testid="topbar-doc-title"]').inputValue()).trim();
}

async function readDevicePickerText(page) {
  return ((await page.locator('[data-testid="topbar-device-picker"]').textContent()) || '').trim();
}

async function readToastText(page) {
  return ((await page.locator('#toast').textContent()) || '').trim();
}

async function openJobsAndLocate(page, origin, selector) {
  await page.goto(`${origin}/#jobs`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#view-jobs:not([hidden])', { timeout: 10_000 });
  await page.waitForSelector(selector, { timeout: 10_000 });
  return page.locator(selector).first();
}

async function createRecoverableJob(server, fleetSim, printerId, jobOpts) {
  fleetSim.setNextJobFailAfterPages(1);
  try {
    const job = await submitNativeJob(server, printerId, jobOpts);
    const failed = await pollJobStatus(server, job.id, ['failed', 'needs_review']);
    const recRes = await server.apiJson(`/api/jobs/${encodeURIComponent(job.id)}/recovery`);
    assert.equal(recRes.ok, true, `GET recovery options failed for ${job.id}`);
    assert.equal(recRes.data.can_recover, true, `expected ${job.id} to be recoverable`);
    return { job: failed, recovery: recRes.data };
  } finally {
    fleetSim.setNextJobFailAfterPages(null);
    await server.apiJson(`/api/printers/${encodeURIComponent(printerId)}/probe`, { method: 'POST' });
  }
}

export async function runEntryParamsGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G11-entry-params-and-routing');
  const checks = [];

  try {
    const pt = server.printers.pt;
    const pt12 = server.printers.pt12;
    const ql = server.printers.ql;
    const vc = server.printers.vc;

    // --- Seed v1 mono, v2 color, and v3 unified templates & drafts ---
    const v1Doc = readUnifiedFixture('v1/01-text-effects-all9.json');
    const v2Doc = readUnifiedFixture('v2/01-fullcolor-solid-bg-text-deco.json');
    const v3BicolorDoc = readUnifiedFixture('v3/golden-v2/10-bicolor-ql62-vertical-solid-red.json');
    const v3ColorDoc = readUnifiedFixture('v3/golden-v2/01-fullcolor-solid-bg-text-deco.json');

    const seedTemplate = async (editorKind, name, document) => {
      const res = await server.apiJson(`/api/templates?editor_kind=${editorKind}`, {
        method: 'POST',
        body: { name, document },
      });
      assert.equal(res.ok, true, `seed template (${editorKind}/${name}) failed: ${res.status} ${JSON.stringify(res.data)}`);
      return res.data;
    };
    const seedDraft = async (editorKind, id, name, snapshot) => {
      const res = await server.apiJson(`/api/drafts/${id}?editor_kind=${editorKind}`, {
        method: 'PUT',
        body: { name, revision: 0, snapshot: { dataset: null, ...snapshot } },
      });
      assert.equal(res.ok, true, `seed draft (${editorKind}/${name}) failed: ${res.status} ${JSON.stringify(res.data)}`);
      return res.data;
    };

    const tplMono = await seedTemplate('mono', '入口单色模板', v1Doc);
    const tplColor = await seedTemplate('color', '入口彩色模板', v2Doc);
    const tplUnified = await seedTemplate('unified', '入口双色模板', v3BicolorDoc);
    const tplFallbackAlive = await seedTemplate('unified', '草稿回退模板', v3BicolorDoc);
    const tplBothMissing = await seedTemplate('unified', '即将删除模板', v3BicolorDoc);

    const draftMonoId = randomUUID();
    await seedDraft('mono', draftMonoId, '入口单色草稿', { name: '入口单色草稿', document: v1Doc, printer_id: pt.id });

    const draftColorId = randomUUID();
    await seedDraft('color', draftColorId, '入口彩色草稿', { name: '入口彩色草稿', document: v2Doc, printer_id: vc.id });

    const draftUnifiedId = randomUUID();
    await seedDraft('unified', draftUnifiedId, '入口双色草稿', {
      name: '入口双色草稿',
      document: v3BicolorDoc,
      printer_id: ql.id,
    });

    const draftVcColorId = randomUUID();
    await seedDraft('unified', draftVcColorId, '全彩设备草稿', {
      name: '全彩设备草稿',
      document: v3ColorDoc,
      printer_id: vc.id,
    });

    const draftMissingForTplId = randomUUID();
    const draftMissingForTplRec = await seedDraft('unified', draftMissingForTplId, '待清草稿一', {
      name: '待清草稿一',
      document: v3BicolorDoc,
      printer_id: pt12.id,
    });

    const draftMissingBothId = randomUUID();
    const draftMissingBothRec = await seedDraft('unified', draftMissingBothId, '待清草稿二', {
      name: '待清草稿二',
      document: v3BicolorDoc,
      printer_id: pt12.id,
    });

    // --- Create real backend jobs across all 3 sources ---
    const jobMonoDone = await submitNativeJob(server, pt.id, {
      name: '单色已完成任务',
      pageCount: 1,
      sourceRef: { source_kind: 'editor', editor_kind: 'mono', draft_id: draftMonoId, template_id: tplMono.id },
    });
    await pollJobStatus(server, jobMonoDone.id, 'completed');

    const { job: jobMonoFail } = await createRecoverableJob(server, server.fleet.pt, pt.id, {
      name: '单色待续打任务',
      pageCount: 4,
      sourceRef: { source_kind: 'editor', editor_kind: 'mono', draft_id: draftMonoId, template_id: tplMono.id },
    });

    const { job: jobColorFail } = await createRecoverableJob(server, server.fleet.vc, vc.id, {
      name: '彩色待续打任务',
      pageCount: 4,
      sourceRef: { source_kind: 'color_editor', editor_kind: 'color', draft_id: draftColorId, template_id: tplColor.id },
    });

    const { job: jobUnifiedFail } = await createRecoverableJob(server, server.fleet.ql, ql.id, {
      name: '统一待续打任务',
      pageCount: 4,
      sourceRef: { source_kind: 'unified_editor', editor_kind: 'unified', draft_id: draftUnifiedId, template_id: tplUnified.id },
    });

    const { job: jobFallbackTpl } = await createRecoverableJob(server, server.fleet.pt12, pt12.id, {
      name: '草稿已清回退模板任务',
      pageCount: 3,
      sourceRef: {
        source_kind: 'unified_editor',
        editor_kind: 'unified',
        draft_id: draftMissingForTplId,
        template_id: tplFallbackAlive.id,
      },
    });

    // Delete draft for Defect #4b template-fallback verification.
    const delDraft1 = await server.apiJson(
      `/api/drafts/${draftMissingForTplId}?editor_kind=unified&revision=${draftMissingForTplRec.revision}`,
      { method: 'DELETE' },
    );
    assert.equal(delDraft1.ok, true, `failed deleting draftMissingForTpl: ${delDraft1.status}`);

    // --- 1. Three sources (mono / color / unified): "回到编辑" & "续打" from #jobs ---
    const sourceCases = [
      { label: 'mono', job: jobMonoFail, expectedTitle: '入口单色草稿', expectedMode: 'monochrome' },
      { label: 'color', job: jobColorFail, expectedTitle: '入口彩色草稿', expectedMode: 'full_color' },
      { label: 'unified', job: jobUnifiedFail, expectedTitle: '入口双色草稿', expectedMode: 'bicolor_black_red' },
    ];
    for (const sc of sourceCases) {
      // "回到编辑"
      const editBtn = await openJobsAndLocate(page, server.origin, `[data-job-command="edit"][data-id="${sc.job.id}"]`);
      await editBtn.click();
      await waitForUnifiedActive(page);
      const editHash = await page.evaluate(() => location.hash);
      assert.equal(editHash.includes('unified=1'), false, `${sc.label} edit route must omit unified=1: ${editHash}`);
      assert.equal(editHash.includes('mode='), false, `${sc.label} edit route must not force mode=: ${editHash}`);
      assert.equal(await readDocTitle(page), sc.expectedTitle, `${sc.label} edit should restore draft title`);
      assert.equal(
        await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
        sc.expectedMode,
        `${sc.label} edit should preserve color_mode`,
      );
      assert.ok((await countLayers(page)) > 0, `${sc.label} edit should render layers`);
      assert.equal(await page.locator('[data-testid="resume-cut-modal"]').count(), 0, `${sc.label} edit must not open resume modal`);

      // Row "续打"
      const resumeBtn = await openJobsAndLocate(
        page,
        server.origin,
        `[data-job-command="resume-editor"][data-id="${sc.job.id}"]`,
      );
      await resumeBtn.click();
      await waitForUnifiedActive(page);
      const resumeHash = await page.evaluate(() => location.hash);
      assert.equal(resumeHash.includes('unified=1'), false, `${sc.label} resume route must omit unified=1: ${resumeHash}`);
      assert.ok(resumeHash.includes(`recovery=${sc.job.id}`), `${sc.label} resume route must carry recovery=`);
      await page.waitForSelector('[data-testid="resume-cut-modal"]', { timeout: 10_000 });
      assert.equal(await readDocTitle(page), sc.expectedTitle, `${sc.label} resume should restore draft title`);
    }
    checks.push({
      name: 'all 3 sources (mono/color/unified) open cleanly via #jobs edit and resume without unified=1',
      status: 'passed',
    });

    // --- 2. Defect #4a: Recovery dialog start page pass-through (`resume_page=`) ---
    const recDialogBtn = await openJobsAndLocate(page, server.origin, `[data-job-command="recover"][data-id="${jobMonoFail.id}"]`);
    await recDialogBtn.click();
    await page.waitForSelector('dialog[open] #rec-start-page', { timeout: 8_000 });
    await page.fill('dialog[open] #rec-start-page', '3');
    await page.locator('dialog[open] #rec-start-page').dispatchEvent('change');
    await page.click('dialog[open] [data-rec-open-editor]');
    await waitForUnifiedActive(page);
    const passHash = await page.evaluate(() => location.hash);
    assert.ok(passHash.includes(`recovery=${jobMonoFail.id}`), `expected recovery= in ${passHash}`);
    assert.ok(passHash.includes('resume_page=3'), `expected resume_page=3 in ${passHash}`);
    assert.equal(passHash.includes('unified=1'), false, `recovery dialog route must omit unified=1: ${passHash}`);
    await page.waitForSelector('[data-testid="resume-start-page-input"]', { timeout: 10_000 });
    assert.equal(
      await page.locator('[data-testid="resume-start-page-input"]').inputValue(),
      '3',
      'ResumeCutModal start page input must reflect resume_page=3',
    );
    checks.push({ name: 'Defect 4a: #jobs recovery dialog passes resume_page=3 into ResumeCutModal', status: 'passed' });

    // --- 3. Defect #1: `recovery=` takes precedence over coexisting `draft=` / `template=` ---
    await openUnifiedEditor(page, server.origin, {
      recovery: jobMonoFail.id,
      draft: draftColorId,
      template: tplColor.id,
    });
    await page.waitForSelector('[data-testid="resume-cut-modal"]', { timeout: 10_000 });
    assert.equal(await readDocTitle(page), '入口单色草稿', 'recovery= source_ref must win over URL draft=/template=');
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
    );
    checks.push({ name: 'Defect 1: recovery= takes priority over coexisting draft=/template=', status: 'passed' });

    // --- 4. Defect #2: Non-recoverable job opens source doc without popping resume modal + <=15-char toast ---
    await openUnifiedEditor(page, server.origin, { recovery: jobMonoDone.id });
    await page.waitForTimeout(300);
    assert.equal(await readDocTitle(page), '入口单色草稿', 'non-recoverable job must still open source draft');
    assert.equal(await page.locator('[data-testid="resume-cut-modal"]').count(), 0, 'non-recoverable job must not open resume modal');
    assert.equal(await page.locator('[data-testid="unified-print-dialog"]').count(), 0, 'non-recoverable job must not open print dialog');
    const nonRecToast = await readToastText(page);
    assert.ok(nonRecToast.length > 0 && nonRecToast.length <= 15, `expected concise <=15-char toast, got "${nonRecToast}"`);
    checks.push({
      name: 'Defect 2: non-recoverable job skips modal, opens source doc, and shows concise toast',
      status: 'passed',
      evidence: `toast="${nonRecToast}" (${nonRecToast.length} chars)`,
    });

    // --- 5. Defect #4b & #4c: Deleted draft falls back to template; both missing opens blank + toast ---
    await session.withExpectedHttp404([draftMissingForTplId], async () => {
      await openUnifiedEditor(page, server.origin, { recovery: jobFallbackTpl.id });
      await page.waitForSelector('[data-testid="resume-cut-modal"]', { timeout: 10_000 });
      assert.equal(await readDocTitle(page), '草稿回退模板', 'deleted draft must fall back to alive template');
      assert.ok((await countLayers(page)) > 0, 'fallback template must populate layers');
      const fallbackToast = await readToastText(page);
      assert.ok(fallbackToast.length > 0 && fallbackToast.length <= 15, `expected fallback toast, got "${fallbackToast}"`);
    });

    // Release pt12 queue hold by abandoning jobFallbackTpl, then verify both-missing blank fallback.
    const abandonRes = await server.apiJson(`/api/jobs/${encodeURIComponent(jobFallbackTpl.id)}/recover`, {
      method: 'POST',
      body: { action: 'abandon', idempotency_key: randomUUID() },
    });
    assert.equal(abandonRes.ok, true, `failed abandoning jobFallbackTpl: ${abandonRes.status}`);
    const { job: jobBothMissing } = await createRecoverableJob(server, server.fleet.pt12, pt12.id, {
      name: '双缺失空白回退任务',
      pageCount: 3,
      sourceRef: {
        source_kind: 'unified_editor',
        editor_kind: 'unified',
        draft_id: draftMissingBothId,
        template_id: tplBothMissing.id,
      },
    });
    const delDraft2 = await server.apiJson(
      `/api/drafts/${draftMissingBothId}?editor_kind=unified&revision=${draftMissingBothRec.revision}`,
      { method: 'DELETE' },
    );
    assert.equal(delDraft2.ok, true, `failed deleting draftMissingBoth: ${delDraft2.status}`);
    const delTpl2 = await server.apiJson(
      `/api/templates/${tplBothMissing.id}?editor_kind=unified&revision=${tplBothMissing.revision}`,
      { method: 'DELETE' },
    );
    assert.equal(delTpl2.ok, true, `failed deleting tplBothMissing: ${delTpl2.status}`);

    await session.withExpectedHttp404([draftMissingBothId, tplBothMissing.id], async () => {
      await openUnifiedEditor(page, server.origin, { recovery: jobBothMissing.id });
      await page.waitForSelector('[data-testid="resume-cut-modal"]', { timeout: 10_000 });
      assert.equal(await countLayers(page), 0, 'missing draft and template must fall back to blank doc');
      const blankToast = await readToastText(page);
      assert.ok(blankToast.length > 0 && blankToast.length <= 15, `expected blank fallback toast, got "${blankToast}"`);
    });
    checks.push({
      name: 'Defect 4b/4c: deleted draft falls back to template, both missing opens blank with toast',
      status: 'passed',
    });

    // --- 6. Defect #5: URL `printer=` overrides draft snapshot printer_id; omitting `printer=` uses draft's ---
    await openUnifiedEditor(page, server.origin, { printer: pt.id, draft: draftVcColorId });
    const deviceWithUrl = await readDevicePickerText(page);
    assert.ok(deviceWithUrl.includes(pt.name), `URL printer= must override draft printer_id, got "${deviceWithUrl}"`);

    await openUnifiedEditor(page, server.origin, { draft: draftVcColorId });
    const deviceFromDraft = await readDevicePickerText(page);
    assert.ok(deviceFromDraft.includes(vc.name), `without URL printer=, draft printer_id must apply, got "${deviceFromDraft}"`);
    checks.push({
      name: 'Defect 5: URL printer= wins over draft snapshot printer_id; omitted printer= restores draft device',
      status: 'passed',
    });

    // --- 7. Defect #3 & #7: Non-blank colored doc downgraded via URL `mode=monochrome` (cancel + confirm + 1-step undo) ---
    await openUnifiedEditor(page, server.origin, { draft: draftVcColorId, mode: 'monochrome' });
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { timeout: 10_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'document must remain full_color while downgrade confirmation is pending',
    );
    const layersBeforeCancel = await countLayers(page);
    await page.click('[data-testid="color-mode-downgrade-cancel"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 8_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      'canceling URL downgrade must keep full_color unchanged',
    );
    assert.equal(await countLayers(page), layersBeforeCancel, 'canceling URL downgrade must preserve objects');

    // Confirm downgrade via URL `mode=monochrome` -> convert -> 1-step undo restores full_color.
    await page.evaluate((hash) => {
      location.hash = hash;
    }, `#editor?printer=${encodeURIComponent(pt.id)}&mode=monochrome`);
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { timeout: 10_000 });
    await page.click('[data-testid="color-mode-downgrade-convert"]');
    await page.waitForSelector('[data-testid="color-mode-downgrade-dialog"]', { state: 'detached', timeout: 8_000 });
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'monochrome',
      'confirming URL downgrade must convert to monochrome',
    );
    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(200);
    assert.equal(
      await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode'),
      'full_color',
      '1-step undo must restore full_color after URL downgrade confirmation',
    );
    checks.push({
      name: 'Defect 3 & 7: URL mode= downgrade uses unified confirmation (cancel keeps doc, confirm is 1-step undoable)',
      status: 'passed',
    });

    // --- 8. Defect #6: Leaving editor closes native <dialog> AND all unified editor modals/overlays ---
    await page.click('[data-testid="ribbon-tab-file"]');
    await page.click('[data-testid="ribbon-file-templates"]');
    await page.waitForSelector('[data-testid="template-library-modal"]', { timeout: 8_000 });
    await page.evaluate(() => {
      document.getElementById('help-button')?.click();
    });
    await page.waitForSelector('#help-dialog[open]', { timeout: 5_000 });

    // Navigate away from #editor to #jobs while both native <dialog> and React modal are open.
    await page.evaluate(() => {
      location.hash = '#jobs';
    });
    await page.waitForSelector('#view-jobs:not([hidden])', { timeout: 10_000 });
    await page.waitForTimeout(250);

    const openNativeDialogs = await page.evaluate(() => document.querySelectorAll('dialog[open]').length);
    assert.equal(openNativeDialogs, 0, 'leaving editor must close all native <dialog[open]> elements');
    assert.equal(await page.locator('[data-testid="template-library-modal"]').count(), 0, 'template modal must close on leave');
    assert.equal(await page.locator('[data-testid="color-mode-downgrade-dialog"]').count(), 0, 'downgrade modal must close on leave');
    assert.equal(await page.locator('[data-testid="unified-print-dialog"]').count(), 0, 'print dialog must close on leave');
    assert.equal(await page.locator('[data-testid="unified-device-popover"]').count(), 0, 'device popover must close on leave');

    // Verify [data-action="new-label"] on #jobs routes via editor-routing.js without unified=1 and modals stay closed.
    await page.locator('#view-jobs [data-action="new-label"]').first().click();
    await waitForUnifiedActive(page);
    const newLabelHash = await page.evaluate(() => location.hash);
    assert.equal(newLabelHash.includes('unified=1'), false, `new-label route must omit unified=1: ${newLabelHash}`);
    assert.equal(await page.locator('[data-testid="template-library-modal"]').count(), 0, 'modals stay closed on re-entry');
    checks.push({
      name: 'Defect 6 & routing cleanup: leaving editor closes native <dialog> and unified overlays; new-label omits unified=1',
      status: 'passed',
    });

    report.recordGate({
      gateId: 'G11',
      title: '统一编辑器入口参数优先级、续打透传、回退降级与离页关窗端到端回归',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G11',
      title: '统一编辑器入口参数优先级、续打透传、回退降级与离页关窗端到端回归',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err).slice(0, 1000),
    });
    throw err;
  }
}
