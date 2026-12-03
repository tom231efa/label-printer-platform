// Gates G6 (site-wide switch layout audit across native + unified pages),
// G8 (wording guard, DAG dependency guard, public content scan, 800-line ceiling),
// and G9 (legacy #editor & #color-editor unchanged + zero console/page errors across entire run).
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import { REPO_ROOT } from '../../pixel-parity/harness.mjs';
import { auditSwitchesInPage, openUnifiedEditor } from './browser-harness.mjs';
import { buildCleanChildEnv } from './gate-pixel-parity.mjs';

const execFileAsync = promisify(execFile);

const RUNTIME_FORBIDDEN_COPY = [
  '介质',
  '纸带',
  '胶带',
  '纸卷',
  '作业',
  '源页',
  '本机代理',
  '本地代理',
  '光栅',
  '栅格',
  '移除',
  '改名',
  '暂无',
];

function findOverlongFiles(roots, maxLines = 800) {
  const offenders = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.name === 'node_modules' || entry.name === 'dist' || entry.name === 'target') continue;
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (/\.(?:rs|js|mjs|ts|tsx)$/.test(entry.name)) {
        const lines = readFileSync(full, 'utf8').split('\n').length - 1;
        if (lines > maxLines) {
          offenders.push({ file: path.relative(REPO_ROOT, full), lines });
        }
      }
    }
  };
  for (const rel of roots) {
    const abs = path.join(REPO_ROOT, rel);
    if (statSync(abs).isFile()) {
      const lines = readFileSync(abs, 'utf8').split('\n').length - 1;
      if (lines > maxLines) offenders.push({ file: rel, lines });
    } else {
      walk(abs);
    }
  }
  return offenders;
}

export async function runSitewideSwitchesAndLegacyRoutesGate({ page, server, session, report }) {
  // --- Part A: Legacy #editor and #color-editor regression + native site-wide switch audit ---
  const g9Started = Date.now();
  session.setSection('G9-legacy-routes-and-switches');
  const legacyChecks = [];

  try {
    // Verify top navigation exposes a single "编辑" (#editor) entry without "#color-editor".
    await page.goto(`${server.origin}/#overview`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-overview:not([hidden])', { timeout: 10_000 });
    const navLinks = await page.evaluate(() =>
      [...document.querySelectorAll('.rail a[data-view]')].map((a) => ({
        view: a.dataset.view,
        href: a.getAttribute('href'),
        text: a.textContent.trim(),
      })),
    );
    assert.ok(
      navLinks.some((n) => n.view === 'editor' && n.href === '#editor' && n.text === '编辑'),
      'single #editor nav link missing',
    );
    assert.equal(
      navLinks.some((n) => n.view === 'color-editor' || n.href === '#color-editor'),
      false,
      'retired #color-editor nav link must not appear in rail navigation',
    );
    legacyChecks.push({ name: 'navigation exposes single #editor entry without #color-editor', status: 'passed' });
    report.recordSwitchAudit(await auditSwitchesInPage(page, 'native:#overview', { scopeSelector: '#view-overview' }));

    // Audit #printers list + add printer dialog + side panel.
    await page.goto(`${server.origin}/#printers`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-printers:not([hidden])', { timeout: 10_000 });
    await page.waitForTimeout(250);
    report.recordSwitchAudit(await auditSwitchesInPage(page, 'native:#printers', { scopeSelector: '#view-printers' }));

    const addBtn = page.locator('[data-action="add-printer"]').first();
    if (await addBtn.isVisible().catch(() => false)) {
      await addBtn.click();
      await page.waitForSelector('#printer-dialog[open]', { timeout: 5_000 });
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, 'native:#printers:add-dialog', { scopeSelector: '#printer-dialog' }),
      );
      await page.keyboard.press('Escape');
      await page.waitForTimeout(100);
    }

    // Open side detail panel for PT printer.
    const ptRow = page.locator(`[data-open-printer="${server.printers.pt.id}"]`).first();
    if (await ptRow.isVisible().catch(() => false)) {
      await ptRow.click();
      await page.waitForSelector('#printer-panel:not([hidden])', { timeout: 5_000 });
      await page.waitForTimeout(200);
      report.recordSwitchAudit(
        await auditSwitchesInPage(page, 'native:#printers:detail-panel', {
          scopeSelector: '#printer-panel',
          expandDetails: true,
        }),
      );
      await page.keyboard.press('Escape');
      await page.waitForTimeout(100);
    }

    // Audit #compose (quick print), including switches inside collapsed <details> groups.
    await page.goto(`${server.origin}/#compose`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-compose:not([hidden])', { timeout: 10_000 });
    await page.waitForTimeout(350);
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'native:#compose', {
        scopeSelector: '#view-compose',
        expandDetails: true,
      }),
    );

    // Audit #jobs.
    await page.goto(`${server.origin}/#jobs`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-jobs:not([hidden])', { timeout: 10_000 });
    await page.waitForTimeout(200);
    report.recordSwitchAudit(
      await auditSwitchesInPage(page, 'native:#jobs', {
        scopeSelector: '#view-jobs',
        expandDetails: true,
      }),
    );

    // Default #editor (without ?unified=1) must mount the unified editor, and retired legacy containers are gone.
    await page.goto(`${server.origin}/#editor`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
      timeout: 20_000,
    });
    await page.waitForSelector(
      '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
      { timeout: 20_000 },
    );
    await page.waitForTimeout(250);
    assert.equal(await page.locator('#view-editor').count(), 0, 'retired #view-editor container must be removed');
    assert.equal(await page.locator('#view-color-editor').count(), 0, 'retired #view-color-editor container must be removed');
    legacyChecks.push({ name: 'default #editor mounts unified editor with retired containers removed', status: 'passed' });

    // Legacy #color-editor must redirect losslessly to unified #editor with mapped query params.
    await page.goto(
      `${server.origin}/#color-editor?printerId=${encodeURIComponent(server.printers.vc.id)}&colorMode=full_color&new=1`,
      { waitUntil: 'domcontentloaded' },
    );
    await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
      timeout: 15_000,
    });
    await page.waitForSelector(
      '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
      { timeout: 15_000 },
    );
    await page.waitForTimeout(250);
    const redirectedHash = await page.evaluate(() => location.hash);
    assert.ok(redirectedHash.startsWith('#editor?'), `expected #color-editor to redirect to #editor?, got ${redirectedHash}`);
    assert.ok(redirectedHash.includes(`printer=${encodeURIComponent(server.printers.vc.id)}`), `printer param lost in ${redirectedHash}`);
    assert.ok(redirectedHash.includes('mode=full_color'), `mode param lost in ${redirectedHash}`);
    assert.equal(redirectedHash.includes('new='), false, `new=1 should be stripped after activation: ${redirectedHash}`);
    const redirectedColorMode = await page.locator('[data-testid="unified-editor-app"]').getAttribute('data-color-mode');
    assert.equal(redirectedColorMode, 'full_color', 'redirected #color-editor should activate full_color mode');
    legacyChecks.push({ name: '#color-editor redirects losslessly to unified #editor', status: 'passed' });

    // Retired #editor?legacy_editor=1 must land in unified editor and drop the legacy_editor parameter cleanly.
    await page.goto(`${server.origin}/#editor?legacy_editor=1&printer=${encodeURIComponent(server.printers.pt.id)}`, {
      waitUntil: 'domcontentloaded',
    });
    await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
      timeout: 15_000,
    });
    await page.waitForSelector(
      '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
      { timeout: 15_000 },
    );
    await page.waitForTimeout(250);
    const legacyMonoHash = await page.evaluate(() => location.hash);
    assert.equal(
      legacyMonoHash.includes('legacy_editor'),
      false,
      `legacy_editor must be stripped from #editor hash, got ${legacyMonoHash}`,
    );
    assert.ok(
      legacyMonoHash.includes(`printer=${encodeURIComponent(server.printers.pt.id)}`),
      `printer param must be preserved when stripping legacy_editor, got ${legacyMonoHash}`,
    );
    legacyChecks.push({ name: '#editor?legacy_editor=1 lands in unified editor and drops retired param', status: 'passed' });

    // Retired #color-editor?legacy_editor=1 must also redirect to unified #editor and drop legacy_editor cleanly.
    await page.goto(`${server.origin}/#color-editor?legacy_editor=1`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
      timeout: 15_000,
    });
    await page.waitForSelector(
      '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
      { timeout: 15_000 },
    );
    await page.waitForTimeout(250);
    const legacyColorHash = await page.evaluate(() => location.hash);
    assert.equal(legacyColorHash, '#editor', `#color-editor?legacy_editor=1 must redirect to #editor, got ${legacyColorHash}`);
    legacyChecks.push({ name: '#color-editor?legacy_editor=1 redirects to unified #editor cleanly', status: 'passed' });

    // Retired #editor?unified=1 continues to work and deactivates cleanly when leaving to #overview.
    await openUnifiedEditor(page, server.origin, { unified: '1', printer: server.printers.pt.id, mode: 'monochrome' });
    const unifiedCleanHash = await page.evaluate(() => location.hash);
    assert.equal(unifiedCleanHash.includes('unified='), false, `unified=1 should be normalized away: ${unifiedCleanHash}`);
    await page.goto(`${server.origin}/#overview`, { waitUntil: 'domcontentloaded' });
    await page.waitForSelector('#view-overview:not([hidden])', { timeout: 10_000 });
    const hostActiveAfterLeave = await page
      .locator('[data-testid="unified-editor-app"]')
      .getAttribute('data-host-active');
    assert.equal(hostActiveAfterLeave, 'false', 'unified editor should deactivate when navigating away to #overview');
    legacyChecks.push({ name: '#editor?unified=1 lands in unified editor and deactivates cleanly on leave', status: 'passed' });

    // Record Gate G6 (aggregated switch audit across unified editor + all native views).
    const switchSummary = report.getSwitchSummary();
    const g6Status = switchSummary.totalViolations === 0 && switchSummary.totalChecked > 0 ? 'passed' : 'failed';
    if (switchSummary.totalViolations > 0) {
      for (const v of switchSummary.violations) {
        report.recordDefect({
          severity: 'medium',
          gateId: 'G6',
          title: `开关布局违规 (${v.context} · ${v.control})`,
          steps: [`打开 ${v.context}`, `检查开关 ${v.control} ("${v.labelText}")`],
          expected: '名称在左、36x18 滑动开关在右且带 role="switch" 与 aria-checked',
          actual: v.issues.join('; '),
          files: [],
        });
      }
    }
    report.recordGate({
      gateId: 'G6',
      title: '全站与统一编辑器全部布尔开关名称在左、滑动开关在右',
      status: g6Status,
      durationMs: 0,
      checks: [
        {
          name: `scanned ${switchSummary.contextsScanned} UI views/modals (${switchSummary.totalChecked} switches)`,
          status: g6Status,
          evidence: `violations=${switchSummary.totalViolations}`,
        },
      ],
      evidence: switchSummary,
      error: g6Status === 'failed' ? `${switchSummary.totalViolations} switch layout violation(s)` : null,
    });

    // Gate G8: Static wording guard + DAG deps + public content + 800-line ceiling + runtime copy check.
    await runWordingAndGuardsGate({ page, server, session, report });

    // Gate G9: Finalize legacy route regression + zero console errors / uncaught page errors check.
    const diag = session.getDiagnostics();
    const zeroRuntimeErrors = diag.consoleErrors.length === 0 && diag.pageErrors.length === 0;
    legacyChecks.push({
      name: 'zero console errors and zero uncaught page errors across entire session',
      status: zeroRuntimeErrors ? 'passed' : 'failed',
      evidence: `consoleErrors=${diag.consoleErrors.length}, pageErrors=${diag.pageErrors.length}, 5xx=${diag.failedRequests.length}`,
    });
    if (!zeroRuntimeErrors) {
      for (const ce of diag.consoleErrors) {
        const isCropCsp =
          ce.text.includes("style-src 'self'") &&
          typeof ce.location?.url === 'string' &&
          ce.location.url.includes('vendor-state');
        report.recordDefect({
          severity: 'high',
          gateId: 'G9',
          title: isCropCsp
            ? 'UnifiedCropModal 未传 disableAutomaticStylesInjection 触发 CSP style-src 报错'
            : `控制台报错 (${ce.section})`,
          steps: isCropCsp
            ? [
                `在阶段 ${ce.section} 访问 ${ce.url}`,
                '插入图片并在图片检查器点击“裁剪”打开 unified-crop-modal',
                '观察浏览器控制台输出',
              ]
            : [`在阶段 ${ce.section} 访问 ${ce.url}`],
          expected: '全程零控制台报错（react-easy-crop 已通过静态 CSS 导入，不应再动态注入内联 <style>）',
          actual: `${ce.text} (${ce.location?.url || ''}:${ce.location?.lineNumber ?? ''})`,
          files: isCropCsp
            ? ['frontend/color-editor/src/app/UnifiedCropModal.tsx', 'src/api.rs']
            : [],
        });
      }
      for (const pe of diag.pageErrors) {
        report.recordDefect({
          severity: 'high',
          gateId: 'G9',
          title: `未捕获页面异常 (${pe.section})`,
          steps: [`在阶段 ${pe.section} 访问 ${pe.url}`],
          expected: '全程零未捕获异常',
          actual: pe.message,
          files: [],
        });
      }
    }

    report.recordGate({
      gateId: 'G9',
      title: '单一导航、旧地址落入统一编辑器与全程零报错',
      status: zeroRuntimeErrors ? 'passed' : 'failed',
      durationMs: Date.now() - g9Started,
      checks: legacyChecks,
      evidence: {
        consoleErrorsCount: diag.consoleErrors.length,
        pageErrorsCount: diag.pageErrors.length,
        server5xxCount: diag.failedRequests.length,
      },
      error: zeroRuntimeErrors
        ? null
        : `consoleErrors=${diag.consoleErrors.length}, pageErrors=${diag.pageErrors.length}`,
    });

    assert.equal(switchSummary.totalViolations, 0, `Switch layout violations: ${JSON.stringify(switchSummary.violations, null, 2)}`);
    assert.equal(diag.consoleErrors.length, 0, `Console errors: ${JSON.stringify(diag.consoleErrors, null, 2)}`);
    assert.equal(diag.pageErrors.length, 0, `Uncaught page errors: ${JSON.stringify(diag.pageErrors, null, 2)}`);
  } catch (err) {
    // Only record G9 failure if not already recorded.
    const existing = report.buildSummary(session.getDiagnostics()).gates.some((g) => g.gateId === 'G9');
    if (!existing) {
      report.recordGate({
        gateId: 'G9',
        title: '单一导航、旧地址落入统一编辑器与全程零报错',
        status: 'failed',
        durationMs: Date.now() - g9Started,
        checks: legacyChecks,
        error: String(err?.message || err),
      });
    }
    throw err;
  }
}

async function runWordingAndGuardsGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G8-wording-and-guards');
  const checks = [];

  try {
    // 1. Static UI wording guard test (strip NODE_TEST* so nested node --test executes).
    const wordingRun = await execFileAsync(
      process.execPath,
      ['--test', '--test-reporter=spec', path.join(REPO_ROOT, 'tests', 'ui-wording-guard.test.mjs')],
      {
        cwd: REPO_ROOT,
        timeout: 60_000,
        env: buildCleanChildEnv(),
      },
    );
    const wordingOut = `${wordingRun.stdout}\n${wordingRun.stderr}`;
    assert.equal(wordingOut.includes('skipping running files'), false, 'nested ui-wording-guard skipped');
    const wordingPass = wordingOut.match(/ℹ\s+pass\s+(\d+)/);
    assert.ok(wordingPass && Number(wordingPass[1]) >= 5, `expected >= 5 wording tests passed, got ${wordingOut}`);
    checks.push({
      name: 'tests/ui-wording-guard.test.mjs',
      status: 'passed',
      evidence: `pass=${wordingPass[1]}`,
    });

    // 2. React DAG layer dependency check.
    await execFileAsync(process.execPath, [path.join(REPO_ROOT, 'scripts', 'check-color-editor-deps.mjs')], {
      cwd: REPO_ROOT,
      timeout: 60_000,
    });
    checks.push({ name: 'scripts/check-color-editor-deps.mjs', status: 'passed' });

    // 3. 800-line file limit across Rust, native JS, React TS/TSX, and tests.
    const overlong = findOverlongFiles(
      ['build.rs', 'src', 'crates', 'web', 'tests', 'frontend/color-editor/src'],
      800,
    );
    assert.deepEqual(overlong, [], `Files exceeding 800 lines: ${JSON.stringify(overlong)}`);
    checks.push({ name: 'single file <= 800 lines check', status: 'passed' });

    // 4. Runtime visible copy check inside unified editor (no forbidden terms, alerts concise).
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.vc.id,
      mode: 'full_color',
      new: '1',
    });
    const runtimeCopyIssues = await page.evaluate((forbidden) => {
      const root = document.querySelector('[data-testid="unified-editor-app"]');
      if (!root) return ['unified-editor-app not mounted'];
      const issues = [];
      const text = root.innerText || '';
      for (const term of forbidden) {
        if (text.includes(term)) {
          issues.push(`visible UI contains forbidden term "${term}"`);
        }
      }
      for (const alertEl of root.querySelectorAll('[role="alert"]')) {
        const msg = (alertEl.textContent || '').trim();
        if (msg.length > 25) {
          issues.push(`alert message too long (${msg.length}): "${msg.slice(0, 60)}"`);
        }
      }
      return issues;
    }, RUNTIME_FORBIDDEN_COPY);

    assert.deepEqual(runtimeCopyIssues, [], `Runtime copy issues: ${JSON.stringify(runtimeCopyIssues)}`);
    checks.push({ name: 'runtime unified editor visible copy & concise alerts check', status: 'passed' });

    report.recordGate({
      gateId: 'G8',
      title: '文案护栏、分层依赖与 800 行代码红线检查',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G8',
      title: '文案护栏、分层依赖与 800 行代码红线检查',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err).slice(0, 1000),
    });
    throw err;
  }
}
