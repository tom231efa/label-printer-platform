// Real-Chromium pixel-level geometry verification for D1 (checkbox checkmark & indeterminate bar centering):
// Measures the rendered ink bounding box center vs checkbox frame center in CSS px across
// 100%, 125%, and 150% DPR (deviceScaleFactor = 1, 1.25, 1.5) for:
// 1. Unified editor checkbox CSS (DataPreviewBar / DataDatasetPanel / shared ui/Checkbox)
// 2. Native web/editor.css `.row-check` checkbox
// 3. Live unified editor DataPreviewBar, DataDatasetPanel, and native `#data` page
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { after, before, describe, it } from 'node:test';
import { REPO_ROOT, resolveChromiumExecutablePath } from '../../pixel-parity/harness.mjs';
import { loginToWorkspace, openUnifiedEditor } from './browser-harness.mjs';
import { startIsolatedServer } from './server-harness.mjs';

const SCALES = [1, 1.25, 1.5];
const MAX_OFFSET_CSS_PX = 0.5;

function loadPlaywrightChromium() {
  const req = createRequire(path.join(REPO_ROOT, 'frontend', 'color-editor', 'package.json'));
  return req('@playwright/test').chromium;
}

/**
 * Captures a lossless PNG around the checkbox element and computes the rendered ink bounding-box
 * center offset (dx, dy in CSS px) relative to the blue checkbox frame center.
 */
async function measureCheckboxInkOffset(page, selector, scale) {
  const loc = page.locator(selector).first();
  await loc.scrollIntoViewIfNeeded();
  const rect = await loc.boundingBox();
  assert.ok(rect && rect.width > 0 && rect.height > 0, `checkbox ${selector} not visible`);

  const pad = 4;
  const clip = {
    x: Math.max(0, Math.floor(rect.x - pad)),
    y: Math.max(0, Math.floor(rect.y - pad)),
    width: Math.ceil(rect.width + pad * 2),
    height: Math.ceil(rect.height + pad * 2),
  };
  const pngBuffer = await page.screenshot({ clip, animations: 'disabled' });
  const dataUrl = `data:image/png;base64,${pngBuffer.toString('base64')}`;

  return page.evaluate(
    async ({ url, dpr }) => {
      const img = new Image();
      await new Promise((resolve, reject) => {
        img.onload = resolve;
        img.onerror = () => reject(new Error('Failed to decode screenshot PNG'));
        img.src = url;
      });
      const canvas = document.createElement('canvas');
      canvas.width = img.naturalWidth;
      canvas.height = img.naturalHeight;
      const ctx = canvas.getContext('2d');
      ctx.drawImage(img, 0, 0);
      const { data, width, height } = ctx.getImageData(0, 0, canvas.width, canvas.height);

      // Detect blue checkbox box pixels (#0f6cbd => rgb(15, 108, 189)).
      // Works on white (#fff), subtle (#fafafa), and row-tint (#ebf3fc) backgrounds.
      let boxMinX = width;
      let boxMaxX = -1;
      let boxMinY = height;
      let boxMaxY = -1;
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          const i = (y * width + x) * 4;
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          if (b - r >= 70 && b - g >= 30) {
            if (x < boxMinX) boxMinX = x;
            if (x > boxMaxX) boxMaxX = x;
            if (y < boxMinY) boxMinY = y;
            if (y > boxMaxY) boxMaxY = y;
          }
        }
      }
      if (boxMaxX < boxMinX || boxMaxY < boxMinY) {
        return { error: 'blue checkbox box not found in screenshot' };
      }

      // Detect white ink pixels inside the blue box, excluding outer rounded corners.
      const cornerExcl = Math.ceil(2.2 * dpr);
      let inkMinX = width;
      let inkMaxX = -1;
      let inkMinY = height;
      let inkMaxY = -1;
      let inkCount = 0;
      for (let y = boxMinY + 1; y <= boxMaxY - 1; y++) {
        for (let x = boxMinX + 1; x <= boxMaxX - 1; x++) {
          const distLeft = x - boxMinX;
          const distRight = boxMaxX - x;
          const distTop = y - boxMinY;
          const distBottom = boxMaxY - y;
          const nearCorner =
            distLeft + distTop < cornerExcl ||
            distRight + distTop < cornerExcl ||
            distLeft + distBottom < cornerExcl ||
            distRight + distBottom < cornerExcl;
          if (nearCorner) continue;

          const i = (y * width + x) * 4;
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          // Midpoint between blue (#0f6cbd, r=15) and white (#fff, r=255) is r=135 (50% ink).
          if (r >= 135 && g >= 175 && b >= 215) {
            inkCount++;
            if (x < inkMinX) inkMinX = x;
            if (x > inkMaxX) inkMaxX = x;
            if (y < inkMinY) inkMinY = y;
            if (y > inkMaxY) inkMaxY = y;
          }
        }
      }
      if (inkCount === 0) {
        return { error: 'white checkmark/indeterminate ink not found inside checkbox box' };
      }

      const boxCenterX = (boxMinX + boxMaxX) / 2;
      const boxCenterY = (boxMinY + boxMaxY) / 2;
      const inkCenterX = (inkMinX + inkMaxX) / 2;
      const inkCenterY = (inkMinY + inkMaxY) / 2;

      return {
        boxW: Number(((boxMaxX - boxMinX + 1) / dpr).toFixed(3)),
        boxH: Number(((boxMaxY - boxMinY + 1) / dpr).toFixed(3)),
        inkW: Number(((inkMaxX - inkMinX + 1) / dpr).toFixed(3)),
        inkH: Number(((inkMaxY - inkMinY + 1) / dpr).toFixed(3)),
        dx: Number(((inkCenterX - boxCenterX) / dpr).toFixed(3)),
        dy: Number(((inkCenterY - boxCenterY) / dpr).toFixed(3)),
        leftGap: Number(((inkMinX - boxMinX) / dpr).toFixed(3)),
        rightGap: Number(((boxMaxX - inkMaxX) / dpr).toFixed(3)),
        topGap: Number(((inkMinY - boxMinY) / dpr).toFixed(3)),
        bottomGap: Number(((boxMaxY - inkMaxY) / dpr).toFixed(3)),
        inkCount,
      };
    },
    { url: dataUrl, dpr: scale },
  );
}

function assertCentered(label, scale, m) {
  assert.ok(!m.error, `scale=${scale} ${label}: ${m.error}`);
  assert.ok(
    Math.abs(m.dx) <= MAX_OFFSET_CSS_PX && Math.abs(m.dy) <= MAX_OFFSET_CSS_PX,
    `scale=${scale} ${label}: ink center offset (dx=${m.dx}px, dy=${m.dy}px) exceeds ${MAX_OFFSET_CSS_PX} CSS px ` +
      `(gaps L=${m.leftGap} R=${m.rightGap} T=${m.topGap} B=${m.bottomGap}, box=${m.boxW}x${m.boxH}, ink=${m.inkW}x${m.inkH})`,
  );
}

describe('D1: Checkbox checkmark & indeterminate bar centering in CSS across 100%, 125%, 150% DPR', () => {
  const tokensCss = readFileSync(
    path.join(REPO_ROOT, 'frontend/color-editor/src/ui/tokens.css'),
    'utf8',
  );
  const editorCheckboxCss = readFileSync(
    path.join(REPO_ROOT, 'frontend/color-editor/src/ui/Checkbox.module.css'),
    'utf8',
  );
  const editorCheckboxClass = 'checkbox';
  const webStyleCss = readFileSync(path.join(REPO_ROOT, 'web/style.css'), 'utf8');
  const webEditorCss = readFileSync(path.join(REPO_ROOT, 'web/editor.css'), 'utf8');

  for (const scale of SCALES) {
    it(`centers unified editor & native web checkboxes within ${MAX_OFFSET_CSS_PX} CSS px at ${Math.round(scale * 100)}% scale (DPR ${scale})`, async () => {
      const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<style>
${webStyleCss}
${webEditorCss}
${tokensCss}
${editorCheckboxCss}
body { margin: 0; padding: 24px; background: #ffffff; }
.row { display: flex; align-items: center; gap: 24px; margin-bottom: 20px; }
</style>
</head>
<body>
  <div class="ce-root row">
    <input type="checkbox" class="${editorCheckboxClass}" id="ed-checked" checked />
    <input type="checkbox" class="${editorCheckboxClass}" id="ed-indet" />
  </div>
  <div class="row">
    <input type="checkbox" class="row-check" id="web-checked" checked />
    <input type="checkbox" class="row-check" id="web-indet" />
  </div>
  <script>
    document.getElementById('ed-indet').indeterminate = true;
    document.getElementById('web-indet').indeterminate = true;
  </script>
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
        const context = await browser.newContext({
          viewport: { width: 480, height: 240 },
          deviceScaleFactor: scale,
        });
        const page = await context.newPage();
        await page.setContent(html, { waitUntil: 'load' });
        await page.waitForTimeout(40);

        const targets = [
          ['editor:checked', '#ed-checked'],
          ['editor:indeterminate', '#ed-indet'],
          ['web:checked', '#web-checked'],
          ['web:indeterminate', '#web-indet'],
        ];
        const results = {};
        for (const [label, sel] of targets) {
          results[label] = await measureCheckboxInkOffset(page, sel, scale);
        }
        console.log(`[D1 CSS scale=${scale}]`, JSON.stringify(results));
        for (const [label] of targets) {
          assertCentered(label, scale, results[label]);
        }
      } finally {
        await browser.close();
      }
    });
  }
});

describe('D1: Live unified editor (DataPreviewBar & DataDatasetPanel) + native #data page checkboxes across 100%, 125%, 150% DPR', () => {
  let server;
  before(async () => {
    server = await startIsolatedServer();
  });
  after(async () => {
    if (server) await server.close();
  });

  for (const scale of SCALES) {
    it(`centers live checkboxes across DataPreviewBar, DataDatasetPanel, and native #data at ${Math.round(scale * 100)}% scale (DPR ${scale})`, async () => {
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
          deviceScaleFactor: scale,
          locale: 'zh-CN',
          timezoneId: 'Asia/Shanghai',
        });
        const page = await context.newPage();
        await loginToWorkspace(page, server.origin, server.adminToken);
        await openUnifiedEditor(page, server.origin, {
          printer: server.printers.epson.id,
          mode: 'monochrome',
        });

        // Open data bar if closed, then create a blank table (5 rows x 3 cols)
        const barVisible = await page.locator('[data-testid="data-preview-bar"]').isVisible().catch(() => false);
        if (!barVisible) {
          await page.click('[data-testid="ribbon-tab-data"]');
          await page.click('[data-testid="ribbon-data-toggle-bar"]');
          await page.waitForSelector('[data-testid="data-preview-bar"]', { timeout: 10_000 });
        }
        if (await page.locator('[data-testid="data-bar-empty-new"]').isVisible().catch(() => false)) {
          await page.click('[data-testid="data-bar-empty-new"]');
        }
        await page.waitForSelector('[data-testid="data-bar-sheet"]', { timeout: 10_000 });

        // Mark row 0 only -> row 0 is checked, header mark-all is indeterminate
        await page.click('[data-testid="data-bar-mark-row-0"]');
        await page.waitForTimeout(80);

        const barChecked = await measureCheckboxInkOffset(page, '[data-testid="data-bar-mark-row-0"]', scale);
        const barIndet = await measureCheckboxInkOffset(page, '[data-testid="data-bar-mark-all"]', scale);

        // Open DataMergeDialog (DataDatasetPanel) and measure its checkboxes too
        await page.click('[data-testid="data-bar-manage"]');
        await page.waitForSelector('[data-testid="data-panel-table"]', { timeout: 10_000 });
        await page.waitForTimeout(80);

        const panelChecked = await measureCheckboxInkOffset(page, '[data-testid="data-panel-mark-row-0"]', scale);
        const panelIndet = await measureCheckboxInkOffset(page, '[data-testid="data-panel-mark-all"]', scale);

        // Close dialog and navigate to native #data page to measure web/editor.css `.row-check`
        await page.keyboard.press('Escape');
        await page.waitForTimeout(60);
        await page.click('[data-testid="data-bar-open-data-page"]');
        await page.waitForSelector('#ed-mark-all-box', { timeout: 10_000 });
        await page.waitForTimeout(100);

        const nativeChecked = await measureCheckboxInkOffset(page, 'input.row-check[data-mark-row="0"]', scale);
        const nativeIndet = await measureCheckboxInkOffset(page, '#ed-mark-all-box', scale);

        const summary = {
          barChecked,
          barIndet,
          panelChecked,
          panelIndet,
          nativeChecked,
          nativeIndet,
        };
        console.log(`[D1 LIVE scale=${scale}]`, JSON.stringify(summary));

        assertCentered('live:data-bar:checked', scale, barChecked);
        assertCentered('live:data-bar:indeterminate', scale, barIndet);
        assertCentered('live:data-panel:checked', scale, panelChecked);
        assertCentered('live:data-panel:indeterminate', scale, panelIndet);
        assertCentered('live:native-data:checked', scale, nativeChecked);
        assertCentered('live:native-data:indeterminate', scale, nativeIndet);
      } finally {
        await browser.close();
      }
    });
  }
});
