// Real-Chromium geometry & interaction verification for print dialog (P1–P5):
// - P3: ToggleSwitch thumb centering across 100%, 125%, 150% DPR (OFF/ON × enabled/disabled)
// - P1/P2/P4/P5: Live UnifiedPrintDialog auto-config menu, inline pool reasons, custom device
//   status tags (with Escape layering), and vertical center alignment <= 0.5 CSS px across 100/125/150%.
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

describe('P3: ToggleSwitch thumb centering across 100%, 125%, 150% DPR', () => {
  for (const scale of [1, 1.25, 1.5]) {
    it(`centers thumb vertically and equalizes end gaps at ${Math.round(scale * 100)}% scale (DPR ${scale})`, async () => {
      const tokensCss = readFileSync(
        path.join(REPO_ROOT, 'frontend/color-editor/src/ui/tokens.css'),
        'utf8',
      );
      const switchCss = readFileSync(
        path.join(REPO_ROOT, 'frontend/color-editor/src/ui/ToggleSwitch.module.css'),
        'utf8',
      );
      const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<style>${tokensCss}\n${switchCss}</style>
</head>
<body class="ce-root" style="margin:0;padding:16px;background:#fff;">
  <div style="width:320px;display:flex;flex-direction:column;gap:8px;">
    <label class="row"><span class="label">关·可用</span><button type="button" role="switch" aria-checked="false" data-testid="sw-off-en" class="track"><span class="thumb" aria-hidden="true"></span></button></label>
    <label class="row"><span class="label">开·可用</span><button type="button" role="switch" aria-checked="true" data-testid="sw-on-en" class="track"><span class="thumb" aria-hidden="true"></span></button></label>
    <label class="row disabled"><span class="label">关·禁用</span><button type="button" role="switch" aria-checked="false" disabled data-testid="sw-off-dis" class="track"><span class="thumb" aria-hidden="true"></span></button></label>
    <label class="row disabled"><span class="label">开·禁用</span><button type="button" role="switch" aria-checked="true" disabled data-testid="sw-on-dis" class="track"><span class="thumb" aria-hidden="true"></span></button></label>
  </div>
</body>
</html>`;

      const chromium = loadPlaywrightChromium();
      const executablePath = resolveChromiumExecutablePath(chromium);
      const browser = await chromium.launch({
        headless: true,
        executablePath,
        args: [
          '--no-sandbox',
          '--disable-dev-shm-usage',
          '--font-render-hinting=none',
          `--force-device-scale-factor=${scale}`,
        ],
      });
      try {
        const context = await browser.newContext({ viewport: { width: 640, height: 320 } });
        const page = await context.newPage();
        await page.setContent(html, { waitUntil: 'load' });
        await page.waitForTimeout(50);

        const metrics = await page.evaluate(() => {
          const out = {};
          for (const id of ['sw-off-en', 'sw-on-en', 'sw-off-dis', 'sw-on-dis']) {
            const track = document.querySelector(`[data-testid="${id}"]`);
            const thumb = track.firstElementChild;
            const tr = track.getBoundingClientRect();
            const th = thumb.getBoundingClientRect();
            out[id] = {
              trackW: tr.width,
              trackH: tr.height,
              thumbW: th.width,
              thumbH: th.height,
              dyCenter: (th.top + th.height / 2) - (tr.top + tr.height / 2),
              topGap: th.top - tr.top,
              bottomGap: tr.bottom - th.bottom,
              leftGap: th.left - tr.left,
              rightGap: tr.right - th.right,
            };
          }
          return out;
        });

        for (const [id, m] of Object.entries(metrics)) {
          assert.ok(
            Math.abs(m.dyCenter) <= 0.1,
            `scale=${scale} ${id}: vertical center offset ${m.dyCenter.toFixed(4)}px exceeds 0.1px (top=${m.topGap.toFixed(4)}, bottom=${m.bottomGap.toFixed(4)})`,
          );
          assert.ok(
            Math.abs(m.topGap - m.bottomGap) <= 0.1,
            `scale=${scale} ${id}: topGap(${m.topGap.toFixed(4)}) != bottomGap(${m.bottomGap.toFixed(4)})`,
          );
        }

        // End gaps must match between OFF (leftGap) and ON (rightGap) for both enabled and disabled.
        assert.ok(
          Math.abs(metrics['sw-off-en'].leftGap - metrics['sw-on-en'].rightGap) <= 0.1,
          `scale=${scale} enabled end gap mismatch: off.left=${metrics['sw-off-en'].leftGap.toFixed(4)} vs on.right=${metrics['sw-on-en'].rightGap.toFixed(4)}`,
        );
        assert.ok(
          Math.abs(metrics['sw-off-dis'].leftGap - metrics['sw-on-dis'].rightGap) <= 0.1,
          `scale=${scale} disabled end gap mismatch: off.left=${metrics['sw-off-dis'].leftGap.toFixed(4)} vs on.right=${metrics['sw-on-dis'].rightGap.toFixed(4)}`,
        );
        // End gap must also equal vertical gap so thumb sits symmetrically inside rounded end-cap.
        assert.ok(
          Math.abs(metrics['sw-off-en'].leftGap - metrics['sw-off-en'].topGap) <= 0.1,
          `scale=${scale} off end gap (${metrics['sw-off-en'].leftGap.toFixed(4)}) != topGap (${metrics['sw-off-en'].topGap.toFixed(4)})`,
        );
        assert.ok(
          Math.abs(metrics['sw-on-en'].rightGap - metrics['sw-on-en'].topGap) <= 0.1,
          `scale=${scale} on end gap (${metrics['sw-on-en'].rightGap.toFixed(4)}) != topGap (${metrics['sw-on-en'].topGap.toFixed(4)})`,
        );
      } finally {
        await browser.close();
      }
    });
  }
});

describe('P1/P2/P4/P5: Live UnifiedPrintDialog vertical alignment & overlay checks across 100%, 125%, 150% DPR', () => {
  let server;
  before(async () => {
    server = await startIsolatedServer();
  });
  after(async () => {
    if (server) await server.close();
  });

  for (const scale of [1, 1.25, 1.5]) {
    it(`keeps every dialog row vertically centered within 0.5 CSS px at ${Math.round(scale * 100)}% scale (DPR ${scale})`, async () => {
      const chromium = loadPlaywrightChromium();
      const executablePath = resolveChromiumExecutablePath(chromium);
      const browser = await chromium.launch({
        headless: true,
        executablePath,
        args: [
          '--no-sandbox',
          '--disable-dev-shm-usage',
          '--font-render-hinting=none',
          `--force-device-scale-factor=${scale}`,
        ],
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

        await page.click('[data-testid="ribbon-tab-insert"]');
        await page.click('[data-testid="ribbon-insert-text"]');
        await page.click('[data-testid="topbar-print"]');
        await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
        await page.waitForSelector('[data-testid="vendor-options-epson_labelworks"]', { timeout: 10_000 });
        await page.waitForTimeout(300);

        // P1 + Escape layering: auto-config popover shows readable items and Escape closes ONLY the menu.
        if (scale === 1) {
          await page.click('[data-testid="auto-config-trigger-btn"]');
          await page.waitForSelector('[data-testid="auto-config-menu"]', { timeout: 3000 });
          const menuTexts = await page.locator('[data-testid="auto-config-menu"] [role="menuitem"]').allTextContents();
          assert.ok(menuTexts.length >= 2, `expected auto-config menu items, got ${menuTexts.length}`);
          assert.ok(menuTexts.every((t) => t.trim().length > 0), 'auto-config menu item must not be blank');
          await page.keyboard.press('Escape');
          assert.equal(await page.locator('[data-testid="auto-config-menu"]').count(), 0);
          assert.equal(await page.locator('[data-testid="unified-print-dialog"]').count(), 1, 'Escape on menu must keep dialog open');

          // P4 + Escape layering: device combobox shows name + tag without parentheses and Escape closes ONLY listbox.
          const triggerText = await page.locator('[data-testid="uprint-device-select"]').textContent();
          assert.doesNotMatch(triggerText || '', /[()（）]/, 'device trigger must not use parentheses');
          await page.click('[data-testid="uprint-device-select"]');
          await page.waitForSelector('[data-testid="uprint-device-listbox"]', { timeout: 3000 });
          const listText = await page.locator('[data-testid="uprint-device-listbox"]').textContent();
          assert.doesNotMatch(listText || '', /[()（）]/, 'device listbox must not use parentheses');
          await page.keyboard.press('Escape');
          assert.equal(await page.locator('[data-testid="uprint-device-listbox"]').count(), 0);
          assert.equal(await page.locator('[data-testid="unified-print-dialog"]').count(), 1, 'Escape on listbox must keep dialog open');
        }

        // Measure vertical center alignment across all key rows in UnifiedPrintDialog.
        const rows = await page.evaluate(() => {
          const dialog = document.querySelector('[data-testid="unified-print-dialog"]');
          const rect = (el) => {
            if (!el) return null;
            const r = el.getBoundingClientRect();
            return r.width > 0 && r.height > 0 ? { mid: r.top + r.height / 2, h: r.height } : null;
          };
          const textRect = (el) => {
            if (!el) return null;
            const range = document.createRange();
            range.selectNodeContents(el);
            const r = range.getBoundingClientRect();
            return r.width > 0 && r.height > 0 ? { mid: r.top + r.height / 2, h: r.height } : rect(el);
          };
          const out = [];
          const check = (name, a, b, modeA = 'box', modeB = 'box') => {
            const ma = modeA === 'text' ? textRect(a) : rect(a);
            const mb = modeB === 'text' ? textRect(b) : rect(b);
            if (!ma || !mb) return;
            out.push({ name, dy: Number((ma.mid - mb.mid).toFixed(3)) });
          };

          const header = dialog.querySelector('header');
          const titleIcon = header?.querySelector('svg');
          const titleEl = header?.querySelector('h2');
          const closeBtn = dialog.querySelector('[data-testid="unified-print-close-btn"]');
          check('header: icon vs title', titleIcon, titleEl);
          check('header: title vs closeBtn', titleEl, closeBtn);
          check('header: closeBtn svg vs btn', closeBtn?.querySelector('svg'), closeBtn);

          const devTrigger = dialog.querySelector('[data-testid="uprint-device-select"]');
          const devName = devTrigger?.querySelector('[class*="deviceName"]');
          const devStatus = dialog.querySelector('[data-testid="uprint-device-select-status"]');
          const devCaret = devTrigger?.querySelector('svg');
          check('deviceRow: name(box) vs statusTag(box)', devName, devStatus);
          check('deviceRow: name(text) vs statusTag(text)', devName, devStatus, 'text', 'text');
          check('deviceRow: statusTag vs caret', devStatus, devCaret);

          const autoBtn = dialog.querySelector('[data-testid="auto-config-trigger-btn"]');
          const settingsTitle = autoBtn?.parentElement?.querySelector('h3, [class*="sectionTitle"]');
          check('settingsHead: title vs autoConfigBtn', settingsTitle, autoBtn);
          check('autoConfigBtn: svg vs span(box)', autoBtn?.querySelector('svg'), autoBtn?.querySelector('span'));
          check('autoConfigBtn: svg vs span(text)', autoBtn?.querySelector('svg'), autoBtn?.querySelector('span'), 'box', 'text');

          const supplyField = dialog.querySelector('[data-testid="vendor-supply-select"]');
          const supplySelect = supplyField?.querySelector('select');
          const swatchBox = supplyField?.querySelector('[class*="supplyArtBox"]');
          check('supplyRow: swatchBox vs select', swatchBox, supplySelect);
          const rects = swatchBox ? Array.from(swatchBox.querySelectorAll('svg rect')) : [];
          if (rects.length >= 3) {
            const rOuter = rects[0].getBoundingClientRect();
            const rBar1 = rects[1].getBoundingClientRect();
            const rBar2 = rects[2].getBoundingClientRect();
            out.push({
              name: 'supplyRow: svgInnerBars vs svgOuterRect',
              dy: Number((((rBar1.top + rBar2.bottom) / 2) - (rOuter.top + rOuter.height / 2)).toFixed(3)),
            });
          }

          for (const track of dialog.querySelectorAll('button[role="switch"]')) {
            const id = track.getAttribute('data-testid') || 'switch';
            const labelEl = track.closest('label')?.querySelector('[class*="label"]');
            check(`switch(${id}): label(box) vs track`, labelEl, track);
            check(`switch(${id}): label(text) vs track`, labelEl, track, 'text', 'box');
            check(`switch(${id}): thumb vs track`, track.firstElementChild, track);
          }

          for (const tid of ['vendor-more-toggle', 'mono-convert-toggle', 'pool-panel-toggle']) {
            const btn = dialog.querySelector(`[data-testid="${tid}"]`);
            if (!btn || btn.children.length < 2) continue;
            check(`fold(${tid}): left(box) vs right(box)`, btn.children[0], btn.children[1]);
            check(`fold(${tid}): left(text) vs right(text)`, btn.children[0], btn.children[1], 'text', 'text');
          }

          for (const tid of ['preview-mono-compare-btn', 'open-tiling-modal-btn', 'match-device-btn', 'uprint-submit-btn']) {
            const btn = dialog.querySelector(`[data-testid="${tid}"]`);
            if (!btn) continue;
            check(`btn(${tid}): svg vs span(box)`, btn.querySelector('svg'), btn.querySelector('span'));
            check(`btn(${tid}): svg vs span(text)`, btn.querySelector('svg'), btn.querySelector('span'), 'box', 'text');
          }

          const counter = dialog.querySelector('[data-testid="preview-page-counter"]');
          if (counter?.previousElementSibling) {
            check('previewPager: prevBtn vs counter(text)', counter.previousElementSibling, counter, 'box', 'text');
          }
          return out;
        });

        assert.ok(rows.length >= 20, `expected >= 20 alignment checks, got ${rows.length}`);
        for (const r of rows) {
          assert.ok(
            Math.abs(r.dy) <= 0.5,
            `scale=${scale} ${r.name}: vertical center offset ${r.dy}px exceeds 0.5 CSS px`,
          );
        }
      } finally {
        await browser.close();
      }
    });
  }
});
