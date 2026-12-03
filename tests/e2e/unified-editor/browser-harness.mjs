// Headless Chromium harness, route helpers, console/pageerror collectors,
// and automated left-label / right-slider switch layout auditor.
import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { REPO_ROOT, resolveChromiumExecutablePath } from '../../pixel-parity/harness.mjs';

function loadPlaywrightChromium() {
  const localPkg = path.join(REPO_ROOT, 'frontend', 'color-editor', 'package.json');
  const req = createRequire(existsSync(localPkg) ? localPkg : import.meta.url);
  for (const pkgName of ['@playwright/test', 'playwright', 'playwright-core']) {
    try {
      const mod = req(pkgName);
      if (mod?.chromium) return mod.chromium;
    } catch {
      // Try next package name.
    }
  }
  throw new Error(
    'Unable to load Playwright (`@playwright/test` / `playwright`). Run `pnpm --dir frontend/color-editor install`.',
  );
}

/**
 * Launches a clean headless Chromium context with global console error & uncaught pageerror tracking.
 */
export async function createGateBrowserSession({ headless = true } = {}) {
  const chromium = loadPlaywrightChromium();
  const executablePath = resolveChromiumExecutablePath(chromium);
  const browser = await chromium.launch({
    headless,
    executablePath,
    args: ['--no-sandbox', '--disable-dev-shm-usage', '--font-render-hinting=none'],
  });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
    locale: 'zh-CN',
    timezoneId: 'Asia/Shanghai',
  });
  const page = await context.newPage();

  const consoleErrors = [];
  const expectedAuthProbes = [];
  const expectedNotFoundProbes = [];
  const activeExpected404Patterns = [];
  const pageErrors = [];
  const failedRequests = [];
  let currentSection = 'init';

  page.on('console', (msg) => {
    if (msg.type() === 'error') {
      const location = msg.location();
      const entry = {
        section: currentSection,
        text: msg.text(),
        location,
        url: page.url(),
      };
      // Pre-login unauthenticated probe (`GET /auth/session` -> 401) is expected before login form submit.
      if (
        currentSection === 'login' &&
        typeof location?.url === 'string' &&
        location.url.endsWith('/auth/session') &&
        entry.text.includes('401')
      ) {
        expectedAuthProbes.push(entry);
        return;
      }
      // Deliberate missing-draft / missing-template fallback probes return 404 by design.
      if (
        activeExpected404Patterns.length > 0 &&
        typeof location?.url === 'string' &&
        entry.text.includes('404') &&
        activeExpected404Patterns.some((pat) => location.url.includes(pat))
      ) {
        expectedNotFoundProbes.push(entry);
        return;
      }
      consoleErrors.push(entry);
    }
  });
  page.on('pageerror', (err) => {
    pageErrors.push({
      section: currentSection,
      message: String(err?.message || err),
      stack: err?.stack ? String(err.stack).split('\n').slice(0, 6).join('\n') : '',
      url: page.url(),
    });
  });
  page.on('response', (res) => {
    if (res.status() >= 500) {
      failedRequests.push({
        section: currentSection,
        status: res.status(),
        url: res.url(),
      });
    }
  });

  // Accept unexpected native browser dialogs automatically while recording them.
  const nativeDialogs = [];
  page.on('dialog', async (dialog) => {
    nativeDialogs.push({
      section: currentSection,
      type: dialog.type(),
      message: dialog.message(),
    });
    await dialog.dismiss().catch(() => {});
  });

  return {
    browser,
    context,
    page,
    setSection: (name) => {
      currentSection = name;
    },
    withExpectedHttp404: async (patterns, fn) => {
      const list = Array.isArray(patterns) ? patterns : [patterns];
      activeExpected404Patterns.push(...list);
      try {
        return await fn();
      } finally {
        for (const p of list) {
          const idx = activeExpected404Patterns.lastIndexOf(p);
          if (idx >= 0) activeExpected404Patterns.splice(idx, 1);
        }
      }
    },
    getDiagnostics: () => ({
      consoleErrors: [...consoleErrors],
      expectedAuthProbes: [...expectedAuthProbes],
      expectedNotFoundProbes: [...expectedNotFoundProbes],
      pageErrors: [...pageErrors],
      failedRequests: [...failedRequests],
      nativeDialogs: [...nativeDialogs],
    }),
    close: async () => {
      await browser.close().catch(() => {});
    },
  };
}

/** Logs into the isolated server UI via the login screen and waits for `#workspace`. */
export async function loginToWorkspace(page, origin, adminToken) {
  await page.goto(`${origin}/#overview`, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#login-screen:not([hidden])', { timeout: 15_000 });
  await page.fill('#admin-token', adminToken);
  await page.click('#login-form button[type="submit"]');
  await page.waitForSelector('#workspace:not([hidden])', { timeout: 15_000 });
}

/** Navigates to `#editor?...` (canonical route without redundant `unified=1`) and waits for ready state. */
export async function openUnifiedEditor(page, origin, params = {}) {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null && v !== '') qs.set(k, String(v));
  }
  const serialized = qs.toString();
  const targetHash = serialized ? `#editor?${serialized}` : '#editor';
  const targetUrl = `${origin}/${targetHash}`;
  const currentUrl = page.url();
  if (currentUrl === targetUrl) {
    await page.evaluate((hash) => {
      location.hash = '#overview';
      setTimeout(() => {
        location.hash = hash;
      }, 20);
    }, targetHash);
  } else {
    await page.goto(targetUrl, { waitUntil: 'domcontentloaded' });
    if (await page.locator('#login-screen:not([hidden])').isVisible().catch(() => false)) {
      throw new Error('Unexpected login screen while navigating to unified editor');
    }
  }
  await page.waitForSelector('#view-unified-editor:not([hidden]) [data-unified-editor-mounted="true"]', {
    timeout: 20_000,
  });
  await page.waitForSelector(
    '[data-testid="unified-editor-app"][data-unified-editor-ready="true"][data-host-active="true"]',
    { timeout: 20_000 },
  );
  // Wait briefly for initial async printer capabilities/catalog hydration.
  await page.waitForTimeout(250);
  const appRoot = page.locator('[data-testid="unified-editor-app"]');
  return {
    colorMode: await appRoot.getAttribute('data-color-mode'),
    printSlot: await appRoot.getAttribute('data-print-slot'),
    hostActive: await appRoot.getAttribute('data-host-active'),
  };
}

/**
 * Audits every visible boolean toggle switch on the current page or within an optional CSS scope:
 * 1. Checks React `ToggleSwitch` (`button[role="switch"]`) and native `switchRow` (`input[type="checkbox"][role="switch"]`)
 *    for strict left-label / right-slider geometry, vertical alignment, non-overlap, and `aria-checked`.
 * 2. Detects stray visible `<input type="checkbox">` controls outside documented non-switch exclusions
 *    (`.row-check`, `.icon-check`, `.tile-cell`, `[data-mark-row]`, `#ed-mark-all-box`, data row checkboxes).
 */
export async function auditSwitchesInPage(
  page,
  contextLabel,
  { scopeSelector = 'body', expandDetails = false } = {},
) {
  return page.evaluate(
    ({ label, scopeSel, shouldExpand }) => {
      const scope = document.querySelector(scopeSel) || document.body;
      const expandedDetails = [];
      if (shouldExpand) {
        for (const details of scope.querySelectorAll('details:not([open])')) {
          details.open = true;
          expandedDetails.push(details);
        }
      }
      const restoreDetails = () => {
        for (const details of expandedDetails) details.open = false;
      };
      try {
      const isVisible = (el) => {
        if (!el || !el.isConnected) return false;
        let cur = el;
        while (cur && cur !== document.documentElement) {
          if (cur.hidden) return false;
          const style = getComputedStyle(cur);
          if (style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') {
            return false;
          }
          cur = cur.parentElement;
        }
        const r = el.getBoundingClientRect();
        return r.width > 0.5 && r.height > 0.5;
      };

      const isExcludedCheckbox = (input) => {
        if (input.classList.contains('row-check')) return true;
        if (input.classList.contains('tile-cell')) return true;
        if (input.id === 'ed-mark-all-box') return true;
        if (input.hasAttribute('data-mark-row')) return true;
        const testId = input.getAttribute('data-testid') || '';
        if (testId.startsWith('data-select-row-') || testId.startsWith('data-mark-')) return true;
        if (input.closest('.icon-check, .tile-cell, [data-testid="tile-grid"], th, td')) {
          return true;
        }
        return false;
      };

      const describeEl = (el) => {
        const tag = el.tagName.toLowerCase();
        const id = el.id ? `#${el.id}` : '';
        const testId = el.getAttribute('data-testid') ? `[data-testid="${el.getAttribute('data-testid')}"]` : '';
        const cls = typeof el.className === 'string' && el.className.trim()
          ? `.${el.className.trim().split(/\s+/).slice(0, 2).join('.')}`
          : '';
        return `${tag}${id}${testId}${cls}`;
      };

      const switches = [];
      const violations = [];
      const seen = new Set();

      const switchControls = scope.querySelectorAll(
        'button[role="switch"], input[type="checkbox"][role="switch"]',
      );

      for (const ctrl of switchControls) {
        if (!isVisible(ctrl)) continue;
        seen.add(ctrl);
        const ctrlRect = ctrl.getBoundingClientRect();
        const ariaChecked = ctrl.getAttribute('aria-checked');
        const labelWrapper = ctrl.closest('label');
        let textEl = null;
        const labelledBy = ctrl.getAttribute('aria-labelledby');
        if (labelledBy) {
          textEl = document.getElementById(labelledBy);
        }
        if (!textEl && labelWrapper) {
          textEl = labelWrapper.querySelector('span');
        }
        const labelText = (textEl?.textContent || labelWrapper?.textContent || '').trim();
        const labelRect = textEl ? textEl.getBoundingClientRect() : null;

        const entry = {
          context: label,
          control: describeEl(ctrl),
          labelText,
          ariaChecked,
          controlRect: {
            left: Math.round(ctrlRect.left),
            right: Math.round(ctrlRect.right),
            width: Math.round(ctrlRect.width),
            height: Math.round(ctrlRect.height),
          },
          labelRect: labelRect
            ? {
                left: Math.round(labelRect.left),
                right: Math.round(labelRect.right),
                width: Math.round(labelRect.width),
                height: Math.round(labelRect.height),
              }
            : null,
        };
        switches.push(entry);

        const issues = [];
        if (ariaChecked !== 'true' && ariaChecked !== 'false') {
          issues.push(`missing valid aria-checked (got ${String(ariaChecked)})`);
        }
        if (!textEl || !labelRect || labelRect.width <= 0 || !labelText) {
          issues.push('missing visible left label text element');
        } else {
          if (!(labelRect.left < ctrlRect.left)) {
            issues.push(`label not left of switch (label.left=${Math.round(labelRect.left)}, ctrl.left=${Math.round(ctrlRect.left)})`);
          }
          if (labelRect.right > ctrlRect.left + 2) {
            issues.push(`label overlaps or passes switch (label.right=${Math.round(labelRect.right)}, ctrl.left=${Math.round(ctrlRect.left)})`);
          }
          const labelMidY = labelRect.top + labelRect.height / 2;
          const ctrlMidY = ctrlRect.top + ctrlRect.height / 2;
          const maxDeltaY = Math.max(labelRect.height, ctrlRect.height) / 2 + 8;
          if (Math.abs(labelMidY - ctrlMidY) > maxDeltaY) {
            issues.push(`label and switch not vertically aligned (dy=${Math.round(Math.abs(labelMidY - ctrlMidY))})`);
          }
        }
        if (ctrlRect.width < 28 || ctrlRect.width > 48 || ctrlRect.height < 14 || ctrlRect.height > 26) {
          issues.push(`unexpected slider dimensions (${Math.round(ctrlRect.width)}x${Math.round(ctrlRect.height)})`);
        }
        if (issues.length > 0) {
          violations.push({ ...entry, issues });
        }
      }

      // Detect unmigrated boolean checkboxes that are neither switches nor excluded table/icon checkboxes.
      const allCheckboxes = scope.querySelectorAll('input[type="checkbox"]');
      for (const cb of allCheckboxes) {
        if (seen.has(cb) || !isVisible(cb) || isExcludedCheckbox(cb)) continue;
        const wrapper = cb.closest('label');
        const labelText = (wrapper?.textContent || cb.getAttribute('aria-label') || '').trim();
        const cbRect = cb.getBoundingClientRect();
        violations.push({
          context: label,
          control: describeEl(cb),
          labelText,
          ariaChecked: cb.getAttribute('aria-checked'),
          controlRect: {
            left: Math.round(cbRect.left),
            right: Math.round(cbRect.right),
            width: Math.round(cbRect.width),
            height: Math.round(cbRect.height),
          },
          labelRect: null,
          issues: ['visible boolean checkbox is not a role="switch" left-label/right-slider toggle'],
        });
      }

      return {
        context: label,
        checkedCount: switches.length,
        violationCount: violations.length,
        switches,
        violations,
      };
      } finally {
        restoreDetails();
      }
    },
    { label: contextLabel, scopeSel: scopeSelector, shouldExpand: expandDetails },
  );
}
