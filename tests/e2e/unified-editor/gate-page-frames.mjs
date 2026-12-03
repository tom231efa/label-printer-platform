// Gate G1-frames: Applies the "圆点" (dotted) page frame in the live unified editor on a 12mm
// narrow tape (Brother PT-P950NW 12mm -> 10.58mm) and full-color media, measures the actual
// rendered pixel outer edge on the Konva content layer against the printable margin box,
// verifies zero overflow across all 4 sides, zero issue-drawer warnings, and automatic re-layout
// when margins/size change.
import assert from 'node:assert/strict';
import { openUnifiedEditor } from './browser-harness.mjs';
import { readUnifiedFixture } from './server-harness.mjs';

function decodePackBitsLine(payload) {
  const out = [];
  let i = 0;
  while (i < payload.length) {
    const raw = payload[i++];
    const header = raw < 128 ? raw : raw - 256;
    if (header >= 0) {
      const count = header + 1;
      for (let k = 0; k < count && i < payload.length; k += 1) out.push(payload[i++]);
    } else if (header >= -127) {
      const count = 1 - header;
      const val = i < payload.length ? payload[i++] : 0;
      for (let k = 0; k < count; k += 1) out.push(val);
    }
  }
  return out;
}

function popcountBytes(bytes) {
  let dots = 0;
  for (const b of bytes) {
    let v = b;
    while (v) {
      dots += v & 1;
      v >>>= 1;
    }
  }
  return dots;
}

/** Parses Brother QL two-color wire bytes (`w 01` black / `w 02` red) and counts ink dots. */
function inspectQlTwoColorWireInk(buf) {
  if (!buf || buf.length === 0) return { blackDots: 0, redDots: 0, lines: 0 };
  let i = 0;
  while (i < buf.length && buf[i] === 0x00) i += 1;
  if (i + 2 <= buf.length && buf[i] === 0x1b && buf[i + 1] === 0x40) i += 2;
  let tiff = false;
  let blackDots = 0;
  let redDots = 0;
  let lines = 0;
  while (i < buf.length) {
    const b = buf[i];
    if (b === 0x1b && i + 2 < buf.length && buf[i + 1] === 0x69) {
      const cmd = buf[i + 2];
      let len = 3;
      if (cmd === 0x7a) len = 13;
      else if (cmd === 0x64) len = 5;
      else if (cmd === 0x61 || cmd === 0x21 || cmd === 0x4d || cmd === 0x41 || cmd === 0x4b) len = 4;
      i += len;
    } else if (b === 0x4d && i + 1 < buf.length) {
      tiff = buf[i + 1] === 0x02;
      i += 2;
    } else if (b === 0x77 && i + 2 < buf.length) {
      const plane = buf[i + 1];
      const n = buf[i + 2];
      const slice = buf.subarray(i + 3, i + 3 + n);
      const decoded = tiff ? decodePackBitsLine(slice) : slice;
      const dots = popcountBytes(decoded);
      if (plane === 0x01) {
        blackDots += dots;
        lines += 1;
      } else if (plane === 0x02) {
        redDots += dots;
      }
      i += 3 + n;
    } else if (b === 0x67 && i + 2 < buf.length) {
      const n = buf[i + 2];
      i += 3 + n;
    } else if (b === 0x0c || b === 0x1a) {
      break;
    } else {
      i += 1;
    }
  }
  return { blackDots, redDots, lines };
}

function makeQl62BicolorEdgeDoc({ marginsMm, bars }) {
  const seed = readUnifiedFixture('v3/golden-v2/10-bicolor-ql62-vertical-solid-red.json');
  const templateShape = seed.objects.find((o) => o.type === 'shape');
  return {
    ...seed,
    canvas: {
      ...seed.canvas,
      width_mm: 60,
      height_mm: 62,
      dpi: 300,
      orientation: 'landscape',
      length_mode: 'fixed',
      margin_preset: 'custom',
      margin_uniform: false,
      margins_mm: marginsMm,
      bleed_mm: 0,
    },
    background: { kind: 'color', color: '#FFFFFF' },
    page_frame: null,
    groups: [],
    objects: bars.map((bar) => ({
      ...templateShape,
      id: bar.id,
      name: bar.name,
      x_mm: bar.x_mm,
      y_mm: bar.y_mm,
      width_mm: bar.width_mm,
      height_mm: bar.height_mm,
      radius_mm: 0,
      fill_color: bar.color,
      fill_pattern: 'solid',
      stroke_color: bar.color,
      stroke_width_mm: 0,
    })),
  };
}

async function readCanvasPaperAndMargins(page) {
  const widthMm = Number(await page.locator('[data-testid="unified-page-width"]').inputValue());
  const heightMm = Number(await page.locator('[data-testid="unified-page-height"]').inputValue());
  const uniformInput = page.locator('[data-testid="unified-page-margin-all"]');
  if ((await uniformInput.count()) > 0) {
    const v = Number(await uniformInput.inputValue());
    return { widthMm, heightMm, margins: { top: v, right: v, bottom: v, left: v } };
  }
  return {
    widthMm,
    heightMm,
    margins: {
      top: Number(await page.locator('[data-testid="unified-page-margin-top"]').inputValue()),
      right: Number(await page.locator('[data-testid="unified-page-margin-right"]').inputValue()),
      bottom: Number(await page.locator('[data-testid="unified-page-margin-bottom"]').inputValue()),
      left: Number(await page.locator('[data-testid="unified-page-margin-left"]').inputValue()),
    },
  };
}

/**
 * Measures the rendered outer pixel bounding box of the page frame on the Konva content layer
 * (canvas index 1) relative to the white paper rectangle on the background layer (canvas index 0),
 * mapping rendered pixels directly back into logical document millimetres.
 */
async function measureRenderedPageFrameMm(page, widthMm, heightMm) {
  return page.evaluate(
    ({ paperW, paperH }) => {
      const root = document.querySelector('[data-testid="unified-stage-root"]');
      if (!root) throw new Error('unified-stage-root not found');
      const canvases = Array.from(root.querySelectorAll('.konvajs-content canvas'));
      if (canvases.length < 2) {
        throw new Error(`Expected >= 2 Konva canvases, found ${canvases.length}`);
      }

      const alphaBBox = (canvas, minAlpha) => {
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
        let minX = canvas.width;
        let minY = canvas.height;
        let maxX = -1;
        let maxY = -1;
        let count = 0;
        for (let y = 0; y < canvas.height; y += 1) {
          const rowOff = y * canvas.width * 4;
          for (let x = 0; x < canvas.width; x += 1) {
            if (data[rowOff + x * 4 + 3] >= minAlpha) {
              count += 1;
              if (x < minX) minX = x;
              if (x > maxX) maxX = x;
              if (y < minY) minY = y;
              if (y > maxY) maxY = y;
            }
          }
        }
        return { minX, minY, maxX, maxY, count, width: canvas.width, height: canvas.height };
      };

      const bgBox = alphaBBox(canvases[0], 200);
      const contentBox = alphaBBox(canvases[1], 16);
      if (bgBox.count === 0) throw new Error('Background layer canvas is blank');
      if (contentBox.count === 0) throw new Error('Content layer canvas has no rendered page frame');

      const paperPxW = bgBox.maxX - bgBox.minX + 1;
      const paperPxH = bgBox.maxY - bgBox.minY + 1;
      const pxPerMmX = paperPxW / paperW;
      const pxPerMmY = paperPxH / paperH;

      return {
        canvasCount: canvases.length,
        paperPxW,
        paperPxH,
        pxPerMmX,
        pxPerMmY,
        contentPixels: contentBox.count,
        leftMm: (contentBox.minX - bgBox.minX) / pxPerMmX,
        topMm: (contentBox.minY - bgBox.minY) / pxPerMmY,
        rightMm: (contentBox.maxX + 1 - bgBox.minX) / pxPerMmX,
        bottomMm: (contentBox.maxY + 1 - bgBox.minY) / pxPerMmY,
      };
    },
    { paperW: widthMm, paperH: heightMm },
  );
}

function assertFrameInsidePrintable(measured, paper, label) {
  const printableLeft = paper.margins.left;
  const printableTop = paper.margins.top;
  const printableRight = paper.widthMm - paper.margins.right;
  const printableBottom = paper.heightMm - paper.margins.bottom;
  // Allow up to 1.5 screen pixels of canvas anti-aliasing / rounding tolerance
  const tolX = 1.5 / measured.pxPerMmX;
  const tolY = 1.5 / measured.pxPerMmY;

  assert.ok(
    measured.leftMm >= printableLeft - tolX,
    `${label}: left outer edge ${measured.leftMm.toFixed(3)}mm overflows printable left ${printableLeft.toFixed(3)}mm`,
  );
  assert.ok(
    measured.topMm >= printableTop - tolY,
    `${label}: top outer edge ${measured.topMm.toFixed(3)}mm overflows printable top ${printableTop.toFixed(3)}mm`,
  );
  assert.ok(
    measured.rightMm <= printableRight + tolX,
    `${label}: right outer edge ${measured.rightMm.toFixed(3)}mm overflows printable right ${printableRight.toFixed(3)}mm`,
  );
  assert.ok(
    measured.bottomMm <= printableBottom + tolY,
    `${label}: bottom outer edge ${measured.bottomMm.toFixed(3)}mm overflows printable bottom ${printableBottom.toFixed(3)}mm`,
  );
  // Also confirm frame actually sits flush to printable box rather than collapsed inward
  assert.ok(
    Math.abs(measured.leftMm - printableLeft) <= Math.max(0.35, tolX * 2),
    `${label}: left outer edge ${measured.leftMm.toFixed(3)}mm too far from printable ${printableLeft.toFixed(3)}mm`,
  );
  assert.ok(
    Math.abs(measured.topMm - printableTop) <= Math.max(0.35, tolY * 2),
    `${label}: top outer edge ${measured.topMm.toFixed(3)}mm too far from printable ${printableTop.toFixed(3)}mm`,
  );
}

export async function runPageFramesBoundsGate({ page, server, session, report }) {
  const started = Date.now();
  session.setSection('G1-frames');
  const checks = [];

  try {
    // 1. Open unified editor on Brother PT-P950NW 12mm (10.58mm printable height) monochrome
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.pt12.id,
      mode: 'monochrome',
      new: '1',
    });
    await page.waitForSelector('[data-testid="unified-page-width"]', { timeout: 10_000 });
    await page.waitForTimeout(300);

    // Ensure non-zero printable margins (medium preset = 2mm, or small = 1mm)
    const smallMarginBtn = page.locator('[data-testid="unified-page-margin-small"]');
    if (await smallMarginBtn.isVisible().catch(() => false)) {
      await smallMarginBtn.click();
      await page.waitForTimeout(200);
    }
    const paperBefore = await readCanvasPaperAndMargins(page);
    assert.ok(paperBefore.margins.left > 0 && paperBefore.margins.top > 0, 'expected non-zero margins on 12mm tape');

    // Open Frames drawer from Page inspector and apply "圆点" (dotted) frame
    const openFrameBtn = page.locator('[data-testid="unified-page-open-frame"]');
    await openFrameBtn.waitFor({ state: 'visible', timeout: 8_000 });
    await openFrameBtn.click();
    await page.waitForSelector('[data-testid="drawer-frames"]', { timeout: 8_000 });
    await page.click('[data-testid="drawer-frame-page-dotted"]');
    await page.waitForTimeout(300);

    // Close drawer so canvas fits cleanly without occlusion
    const closeDrawer = page.locator('[data-testid="unified-shell-left-drawer-close"]');
    if (await closeDrawer.isVisible().catch(() => false)) {
      await closeDrawer.click();
      await page.waitForTimeout(250);
    }

    const dottedMeasured = await measureRenderedPageFrameMm(
      page,
      paperBefore.widthMm,
      paperBefore.heightMm,
    );
    assertFrameInsidePrintable(dottedMeasured, paperBefore, 'pt12-dotted-initial');

    // Verify status bar reports zero issues after applying dotted frame
    const issuesBadge = page.locator('[data-testid="status-bar-issues-trigger"]');
    const issuesVisible = await issuesBadge.isVisible().catch(() => false);
    const issuesText = issuesVisible ? ((await issuesBadge.textContent())?.trim() || '') : '0';
    assert.equal(
      issuesVisible && !issuesText.includes('0'),
      false,
      `Applying dotted page frame triggered unexpected status issues: ${issuesText}`,
    );

    checks.push({
      name: 'PT-P950NW 12mm dotted page frame outer edge stays strictly inside printable area with 0 issues',
      status: 'passed',
      evidence:
        `paper=${paperBefore.widthMm.toFixed(2)}x${paperBefore.heightMm.toFixed(2)}mm, ` +
        `margins=(L:${paperBefore.margins.left},T:${paperBefore.margins.top},R:${paperBefore.margins.right},B:${paperBefore.margins.bottom}), ` +
        `measured=(L:${dottedMeasured.leftMm.toFixed(2)},T:${dottedMeasured.topMm.toFixed(2)},R:${dottedMeasured.rightMm.toFixed(2)},B:${dottedMeasured.bottomMm.toFixed(2)})`,
    });

    // 2. Increase margins (medium preset) and verify dotted frame reflows inward automatically
    const medMarginBtn = page.locator('[data-testid="unified-page-margin-medium"]');
    if (await medMarginBtn.isVisible().catch(() => false)) {
      await medMarginBtn.click();
      await page.waitForTimeout(300);
      const paperAfter = await readCanvasPaperAndMargins(page);
      const reflowed = await measureRenderedPageFrameMm(
        page,
        paperAfter.widthMm,
        paperAfter.heightMm,
      );
      assertFrameInsidePrintable(reflowed, paperAfter, 'pt12-dotted-after-margin-change');
      assert.ok(
        reflowed.leftMm >= dottedMeasured.leftMm - 0.1,
        'expected dotted frame to move inward after increasing margins',
      );
      checks.push({
        name: 'dotted page frame reflows automatically when margins change',
        status: 'passed',
        evidence:
          `margins=(L:${paperAfter.margins.left},T:${paperAfter.margins.top}), ` +
          `measured=(L:${reflowed.leftMm.toFixed(2)},T:${reflowed.topMm.toFixed(2)},R:${reflowed.rightMm.toFixed(2)},B:${reflowed.bottomMm.toFixed(2)})`,
      });
    }

    // 3. Verify bicolor_black_red (Brother QL 62mm) two-tone dotted frame ("frame-dotted") stays inside printable area
    await openUnifiedEditor(page, server.origin, {
      printer: server.printers.ql.id,
      mode: 'bicolor_black_red',
      new: '1',
    });
    await page.waitForSelector('[data-testid="unified-page-width"]', { timeout: 10_000 });
    await page.waitForTimeout(250);
    const qlPaper = await readCanvasPaperAndMargins(page);
    const qlOpenFrame = page.locator('[data-testid="unified-page-open-frame"]');
    await qlOpenFrame.waitFor({ state: 'visible', timeout: 8_000 });
    await qlOpenFrame.click();
    await page.waitForSelector('[data-testid="drawer-frames"]', { timeout: 8_000 });
    await page.click('[data-testid="drawer-frame-page-frame-dotted"]');
    await page.waitForTimeout(300);
    if (await closeDrawer.isVisible().catch(() => false)) {
      await closeDrawer.click();
      await page.waitForTimeout(200);
    }
    const qlMeasured = await measureRenderedPageFrameMm(page, qlPaper.widthMm, qlPaper.heightMm);
    assertFrameInsidePrintable(qlMeasured, qlPaper, 'ql-bicolor-frame-dotted');
    checks.push({
      name: 'QL 62mm bicolor two-tone dotted frame outer edge stays strictly inside printable area',
      status: 'passed',
      evidence:
        `paper=${qlPaper.widthMm.toFixed(2)}x${qlPaper.heightMm.toFixed(2)}mm, ` +
        `margins=(L:${qlPaper.margins.left},T:${qlPaper.margins.top},R:${qlPaper.margins.right},B:${qlPaper.margins.bottom}), ` +
        `measured=(L:${qlMeasured.leftMm.toFixed(2)},T:${qlMeasured.topMm.toFixed(2)},R:${qlMeasured.rightMm.toFixed(2)},B:${qlMeasured.bottomMm.toFixed(2)})`,
    });

    // Undo the frame addition so the editor returns to a clean state
    await page.click('[data-testid="topbar-undo"]');
    await page.waitForTimeout(200);

    // 4. Blocker 1 cutover gate: Brother QL 62 mm black/red physical printable boundary (1.54..60.46 mm)
    //    4a) Thin red/black bars placed just INSIDE the top/bottom dashed guides report 0 overflow
    //        AND transmit real black + red ink dots over TCP wire to the QL mock printer.
    const insideDoc = makeQl62BicolorEdgeDoc({
      marginsMm: { top: 1.54, right: 2, bottom: 1.54, left: 2 },
      bars: [
        { id: 'ql-inside-top', name: '上边贴线', x_mm: 6, y_mm: 1.65, width_mm: 48, height_mm: 0.4, color: '#D62828' },
        { id: 'ql-inside-bot', name: '下边贴线', x_mm: 6, y_mm: 59.95, width_mm: 48, height_mm: 0.4, color: '#000000' },
      ],
    });
    const insideTplRes = await server.apiJson('/api/templates?editor_kind=unified', {
      method: 'POST',
      body: { name: 'QL62黑红边界内侧门禁', document: insideDoc },
    });
    assert.equal(insideTplRes.ok, true, `seed inside QL62 template failed: ${insideTplRes.status}`);

    await openUnifiedEditor(page, server.origin, {
      template: insideTplRes.data.id,
      printer: server.printers.ql.id,
      mode: 'bicolor_black_red',
    });
    await page.waitForSelector('[data-testid="unified-page-width"]', { timeout: 10_000 });
    await page.waitForTimeout(300);

    const insideIssueVisible = await issuesBadge.isVisible().catch(() => false);
    const insideIssueText = insideIssueVisible ? ((await issuesBadge.textContent())?.trim() || '') : '0';
    assert.equal(
      insideIssueVisible && !insideIssueText.includes('0'),
      false,
      `QL 62mm bicolor inside-guide bars triggered unexpected overflow issue: ${insideIssueText}`,
    );

    const pagesBefore = server.fleet.ql.getPagesPrinted();
    await page.click('[data-testid="topbar-print"]');
    await page.waitForSelector('[data-testid="unified-print-dialog"]', { timeout: 10_000 });
    await page.waitForSelector('[data-testid="unified-preview-image"]', { timeout: 15_000 });
    await page.waitForFunction(
      () => {
        const btn = document.querySelector('[data-testid="uprint-submit-btn"]');
        return Boolean(btn && !btn.disabled);
      },
      null,
      { timeout: 10_000 },
    );
    await page.click('[data-testid="uprint-submit-btn"]');

    const wireDeadline = Date.now() + 25_000;
    while (Date.now() < wireDeadline && server.fleet.ql.getPagesPrinted() <= pagesBefore) {
      await new Promise((r) => setTimeout(r, 120));
    }
    assert.ok(
      server.fleet.ql.getPagesPrinted() > pagesBefore,
      'QL 62mm bicolor inside-guide job did not reach mock printer wire',
    );
    const wireInk = inspectQlTwoColorWireInk(server.fleet.ql.getLastPageBytes());
    assert.ok(
      wireInk.redDots > 100 && wireInk.blackDots > 100,
      `QL 62mm bicolor inside-guide bars lost ink on wire: ${JSON.stringify(wireInk)}`,
    );
    if (await page.locator('[data-testid="unified-print-dialog"]').isVisible().catch(() => false)) {
      await page.click('[data-testid="unified-print-close-btn"]');
      await page.waitForSelector('[data-testid="unified-print-dialog"]', { state: 'detached', timeout: 5_000 });
    }
    checks.push({
      name: 'QL 62mm bicolor bars just inside top/bottom dashed guide have 0 overflow and transmit black+red ink dots on wire',
      status: 'passed',
      evidence: `wireLines=${wireInk.lines}, blackDots=${wireInk.blackDots}, redDots=${wireInk.redDots}`,
    });

    //    4b) A thin bar placed just OUTSIDE the physical top dashed line (y=0.60 mm < 1.54 mm),
    //        even when user margin is 0, must raise an overflow warning in the status bar.
    const outsideDoc = makeQl62BicolorEdgeDoc({
      marginsMm: { top: 0, right: 2, bottom: 0, left: 2 },
      bars: [
        { id: 'ql-outside-top', name: '上边越界线', x_mm: 6, y_mm: 0.6, width_mm: 48, height_mm: 0.4, color: '#D62828' },
      ],
    });
    const outsideTplRes = await server.apiJson('/api/templates?editor_kind=unified', {
      method: 'POST',
      body: { name: 'QL62黑红边界外侧门禁', document: outsideDoc },
    });
    assert.equal(outsideTplRes.ok, true, `seed outside QL62 template failed: ${outsideTplRes.status}`);

    await openUnifiedEditor(page, server.origin, {
      template: outsideTplRes.data.id,
      printer: server.printers.ql.id,
      mode: 'bicolor_black_red',
    });
    await page.waitForSelector('[data-testid="unified-page-width"]', { timeout: 10_000 });
    await page.waitForTimeout(300);

    await issuesBadge.waitFor({ state: 'visible', timeout: 8_000 });
    const outsideIssueText = ((await issuesBadge.textContent()) || '').trim();
    assert.ok(
      /[1-9]/.test(outsideIssueText),
      `QL 62mm bicolor bar outside physical printable boundary (y=0.6mm < 1.54mm) must trigger status issue, got "${outsideIssueText}"`,
    );
    checks.push({
      name: 'QL 62mm bicolor bar just outside physical dashed guide (y=0.60mm < 1.54mm) triggers overflow alert',
      status: 'passed',
      evidence: `statusIssuesBadge="${outsideIssueText}"`,
    });

    report.recordGate({
      gateId: 'G1-frames',
      title: '圆点页面边框与 QL 62mm 黑红物理可打印边界（内外侧墨点与溢出告警）',
      status: 'passed',
      durationMs: Date.now() - started,
      checks,
      evidence: { paperBefore, dottedMeasured, qlPaper, qlMeasured, wireInk, outsideIssueText },
    });
  } catch (err) {
    report.recordGate({
      gateId: 'G1-frames',
      title: '圆点页面边框最外沿严格落在可打印范围内且随边距自动重排',
      status: 'failed',
      durationMs: Date.now() - started,
      checks,
      error: String(err?.message || err),
    });
    throw err;
  }
}
