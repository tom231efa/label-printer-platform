# Monochrome Pixel-Parity Harness & Golden Fixtures

This directory holds the headless Chromium pixel-parity harness used to guarantee **zero-pixel drift** between the legacy monochrome Canvas2D renderer (`web/editor-canvas.js::renderDocument`) and the unified editor's monochrome export pipeline.

## Directory Layout

- `tests/pixel-parity/harness.mjs`: Reusable Playwright + ephemeral HTTP server harness for rendering golden v1 documents, comparing raw RGBA `ImageData.data` byte-for-byte, and optionally verifying 1-bit PNG SHA-256 parity through `POST /api/images/monochrome`.
- `tests/fixtures/unified-editor/manifest.json`: Index of all 18 v1 monochrome golden fixtures and 10 v2 color/bicolor golden fixtures, along with deterministic render parameters (`now`, `row`, `sequence`, `index`, `feed_dpi`, `head_dpi`, `mirror_output`).
- `tests/fixtures/unified-editor/v1/`: 18 valid schema v1 documents covering:
  - all 11 monochrome object types (`text`, `datetime`, `barcode`, `image`, `rect`, `round_rect`, `ellipse`, `line`, `polygon`, `frame`, `symbol`);
  - all 9 text effects (`normal`, `bold`, `outline`, `shadow`, `shadow_outline`, `italic`, `strike`, `underline`, `invert`), 6 text box modes, vertical text, CJK/Latin scaling, and arc text;
  - all 10 shape fill patterns, stroke styles, line end caps, and rounded/arc shapes;
  - all 20 built-in monochrome frames across two fixture sheets;
  - representative symbols from all 10 monochrome symbol packs;
  - cropped + background-keyed + mirrored bitmap images;
  - 1D/2D barcodes in both `px` and `mm` sizing modes with 90-degree rotation;
  - merged tables with per-region border styles, pattern fills, and multi-kind cell content;
  - cable wrap and cable flag layouts with auxiliary `guides` and `layout_meta`;
  - mirrored output, portrait auto-length, and asymmetric DPI (`feed_dpi = 720, head_dpi = 360`).
- `tests/fixtures/unified-editor/v2/`: 10 valid schema v2 documents covering `full_color` and `bicolor_black_red`, all 3 background kinds (`color`, `pattern`, `image`), page frames, multi-slot stickers, all 8 image trim masks, all 6 filter presets with custom adjustments, mixed colors for downgrade testing, and narrow-roll zero-impact documents.
- `tests/fixtures/unified-editor/synthetic-assets.json`: Original programmatically synthesized inline PNG data URLs shared by image fixtures.
- `tests/fixtures/unified-editor/fixtures.test.mjs`: Node test verifying all 28 golden documents against the v1 and v2 validators, feature coverage completeness, and dependency boundary rules.

## Quick Verification

Validate all 28 golden fixtures:

```bash
node --test tests/fixtures/unified-editor/fixtures.test.mjs
```

Run the headless Chromium baseline self-check (renders all 18 v1 golden fixtures through `web/editor-canvas.js::renderDocument` with `draft: false` and checks deterministic zero-diff RGBA output):

```bash
node tests/pixel-parity/harness.mjs --baseline-self-check
```

Run with a live backend instance to additionally verify real `/api/barcodes` generation and `POST /api/images/monochrome` 1-bit PNG SHA-256 parity:

```bash
PIXEL_PARITY_BACKEND_URL=http://127.0.0.1:18089 \
  node tests/pixel-parity/harness.mjs --baseline-self-check
```

## Integrating the Unified Exporter (`run-pixel-parity.test.mjs`)

Downstream monochrome export tests import `createPixelParitySession` from `./harness.mjs` and pass a candidate renderer callback to `runV1ParitySuite`:

```js
import assert from 'node:assert/strict';
import { createPixelParitySession } from './harness.mjs';

const session = await createPixelParitySession({
  backendOrigin: process.env.PIXEL_PARITY_BACKEND_URL || null,
});
try {
  const summary = await session.runV1ParitySuite(async (fixture, helpers) => {
    return helpers.renderCandidateInPage(
      async ({ docInput, optsInput, catalog }) => {
        // 1. Migrate v1 -> v3 using the unified model migrator
        // 2. Render v3 via exportUnifiedPage(...)
        // 3. Return { width, height, feed_dpi, head_dpi, warnings, pngBase64, rgbaBase64 }
      },
      { docInput: fixture.doc, optsInput: fixture.renderOptions, catalog: helpers.barcodeTypes },
    );
  });
  assert.equal(summary.failed, 0);
  for (const item of summary.results) {
    assert.equal(item.rgbaDiff.diffPixels, 0, `${item.id}: expected 0 RGBA pixel diffs`);
    if (item.monochrome) {
      assert.equal(item.monochrome.equal, true, `${item.id}: 1-bit PNG SHA-256 mismatch`);
    }
  }
} finally {
  await session.close();
}
```

## Notes on Environment & Determinism

- The harness binds its local static server to `127.0.0.1` on an ephemeral port (`0`) and never touches any pre-existing host service.
- Chromium is launched with a fixed viewport (`1280x800`), `deviceScaleFactor: 1`, `locale: 'zh-CN'`, `timezoneId: 'Asia/Shanghai'`, and `--font-render-hinting=none`.
- Every `datetime` fixture uses a fixed timestamp (`2026-04-15T09:30:00Z`) from `manifest.json` so date formatting is deterministic across runs.
- If Playwright's bundled browser binary is not installed, `resolveChromiumExecutablePath()` automatically falls back to `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` or a local system Chrome/Chromium binary.
