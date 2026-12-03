import test from 'node:test';
import assert from 'node:assert/strict';
import {
  change, copiedObjects, createState, duplicateSelection, historyStep,
  moveSelectionWithSnap, newDocument, resizeSelectionFromCorner,
  scaleObjectsInBounds, selected, selectionBounds, validateDocument,
} from '../web/editor-model.js';
import {
  defaultTableSpec, generateTableObjects, mergeCells, splitTableCells,
  syncTableFromDocument, tableCells, updateTableLineProperties,
} from '../web/editor-layouts.js';
import { MM_PER_INCH, prepareOutputDocument } from '../web/editor-page.js';
import { renderDocument } from '../web/editor-canvas.js';
import {
  TABLE_LINE_STYLES, buildDashedSpans, computeAxisBands, drawTableGrid,
  tableGridGeometryMap, tableGridPixelGeometry,
} from '../web/editor-table-grid.js';

const near = (actual, expected, tolerance = 1e-6) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} (tol ${tolerance})`);
};

function makeBrotherCtx({ feedDpi = 360, headDpi = 360, pins = 234, tapeWidthMm = 18 } = {}) {
  const printableHeightMm = pins * MM_PER_INCH / headDpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const minMarginDots = Math.round(14 * feedDpi / 360);
  const minMm = minMarginDots * MM_PER_INCH / feedDpi;
  const maxMarginDots = Math.round(1800 * feedDpi / 360);
  const maxMm = maxMarginDots * MM_PER_INCH / feedDpi;
  const profile = {
    id: 'test',
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    printable_height_points: pins,
    min_length_dots: Math.round(57 * feedDpi / 360),
    max_length_dots: Math.round(14145 * feedDpi / 360),
    total_max_length_dots: Math.round(14173 * feedDpi / 360),
    margin_dots: minMarginDots,
    min_margin_dots: minMarginDots,
    max_margin_dots: maxMarginDots,
    actual_margin_mm: minMm,
    tape_width_mm: tapeWidthMm,
    cross_min_margin_mm: crossMinMm,
  };
  const capabilities = {
    native: true,
    adapter: 'brother_raster',
    model: 'PT-P950NW',
    loaded_media: { width_mm: tapeWidthMm },
    modes: [profile],
    default_settings: { mode: 'test', margin_mm: null },
    fields: { margin_mm: { supported: true, adjustable: true, min: minMm, max: maxMm, cross_min_mm: crossMinMm } },
  };
  return { capabilities, profile };
}

function createRecordingCanvasHarness() {
  const canvases = [];
  const prevDocument = globalThis.document;
  const makeMatrix = (a = 1, b = 0, c = 0, d = 1, e = 0, f = 0) => ({ a, b, c, d, e, f });
  const mul = (m, n) => ({
    a: m.a * n.a + m.c * n.b,
    b: m.b * n.a + m.d * n.b,
    c: m.a * n.c + m.c * n.d,
    d: m.b * n.c + m.d * n.d,
    e: m.a * n.e + m.c * n.f + m.e,
    f: m.b * n.e + m.d * n.f + m.f,
  });
  const applyPt = (m, x, y) => ({ x: m.a * x + m.c * y + m.e, y: m.b * x + m.d * y + m.f });

  function makeCanvas() {
    const ops = [];
    const stack = [];
    let matrix = makeMatrix();
    const ctx = {
      fillStyle: '#000',
      strokeStyle: '#000',
      lineWidth: 1,
      imageSmoothingEnabled: true,
      save() { stack.push({ matrix: { ...matrix }, fillStyle: this.fillStyle }); },
      restore() {
        const prev = stack.pop();
        if (prev) { matrix = prev.matrix; this.fillStyle = prev.fillStyle; }
      },
      scale(x, y) { matrix = mul(matrix, makeMatrix(x, 0, 0, y, 0, 0)); },
      translate(x, y) { matrix = mul(matrix, makeMatrix(1, 0, 0, 1, x, y)); },
      rotate(rad) {
        const c = Math.cos(rad), s = Math.sin(rad);
        matrix = mul(matrix, makeMatrix(c, s, -s, c, 0, 0));
      },
      fillRect(x, y, w, h) {
        ops.push({
          op: 'fillRect', x, y, w, h, fillStyle: this.fillStyle,
          p0: applyPt(matrix, x, y), p1: applyPt(matrix, x + w, y + h),
        });
      },
      beginPath() {},
      closePath() {},
      rect() {},
      clip() {},
      measureText: (ch) => ({ width: String(ch).length * 8 }),
      fillText() {},
      drawImage(img, ...args) { ops.push({ op: 'drawImage', img, args, matrix: { ...matrix } }); },
    };
    const canvas = {
      width: 0, height: 0, ops,
      getContext: () => ctx,
      toDataURL: () => 'data:image/png;base64,AQ==',
    };
    canvases.push(canvas);
    return canvas;
  }

  globalThis.document = { createElement: () => makeCanvas() };
  return {
    canvases,
    restore() {
      if (prevDocument === undefined) delete globalThis.document;
      else globalThis.document = prevDocument;
    },
  };
}

/** Asserts every uniform-grid invariant on a computed `tableGridPixelGeometry`. */
function assertUniformTableGrid(grid, { expectEqualCols = true, expectEqualRows = true, label = '' } = {}) {
  assert.ok(grid, `${label}: grid must exist`);
  const { strokeX, strokeY, xBands, yBands, outerRect, horizontalLines, verticalLines, feedDpi, headDpi, strokeMm } = grid;

  // 1. Stroke dots: positive integers matching physical thickness as closely as each DPI allows.
  assert.equal(Number.isInteger(strokeX) && strokeX >= 1, true, `${label}: strokeX >= 1`);
  assert.equal(Number.isInteger(strokeY) && strokeY >= 1, true, `${label}: strokeY >= 1`);
  assert.equal(strokeX, Math.max(1, Math.round(strokeMm * feedDpi / MM_PER_INCH)));
  assert.equal(strokeY, Math.max(1, Math.round(strokeMm * headDpi / MM_PER_INCH)));
  if (strokeMm * feedDpi / MM_PER_INCH >= 1) {
    assert.ok(Math.abs(strokeX * MM_PER_INCH / feedDpi - strokeMm) <= 0.5 * MM_PER_INCH / feedDpi + 1e-6);
  }
  if (strokeMm * headDpi / MM_PER_INCH >= 1) {
    assert.ok(Math.abs(strokeY * MM_PER_INCH / headDpi - strokeMm) <= 0.5 * MM_PER_INCH / headDpi + 1e-6);
  }

  // 2. Column widths & row heights uniform within 1 dot (pitch and clear interior).
  if (expectEqualCols && xBands.length >= 3) {
    const colPitches = [];
    for (let i = 0; i < xBands.length - 1; i++) colPitches.push(xBands[i + 1].start - xBands[i].start);
    assert.ok(Math.max(...colPitches) - Math.min(...colPitches) <= 1, `${label}: col pitches ${colPitches} spread > 1`);
  }
  if (expectEqualRows && yBands.length >= 3) {
    const rowPitches = [];
    for (let j = 0; j < yBands.length - 1; j++) rowPitches.push(yBands[j + 1].start - yBands[j].start);
    assert.ok(Math.max(...rowPitches) - Math.min(...rowPitches) <= 1, `${label}: row pitches ${rowPitches} spread > 1`);
  }

  // 3. Every horizontal line has identical thickness strokeY, flush ends, no overlaps, solid ends.
  const seenH = new Set();
  for (const line of horizontalLines) {
    assert.equal(line.thickness, strokeY);
    assert.equal(line.x0, xBands[line.colStart].start);
    assert.equal(line.x1, xBands[line.colEnd].end);
    for (let c = line.colStart; c < line.colEnd; c++) {
      const segKey = `${line.rowIndex}:${c}`;
      assert.equal(seenH.has(segKey), false, `${label}: duplicate horizontal segment ${segKey}`);
      seenH.add(segKey);
    }
    assert.ok(line.bars.length >= 1);
    assert.equal(line.bars[0].x, line.x0, `${label}: H line must start with solid bar at x0`);
    assert.equal(line.bars.at(-1).x + line.bars.at(-1).w, line.x1, `${label}: H line must end with solid bar at x1`);
    for (let b = 0; b < line.bars.length; b++) {
      const bar = line.bars[b];
      assert.equal(bar.h, strokeY);
      assert.equal(Number.isInteger(bar.x) && Number.isInteger(bar.y) && Number.isInteger(bar.w), true);
      assert.ok(bar.w >= 1);
      if (b > 0) assert.ok(bar.x > line.bars[b - 1].x + line.bars[b - 1].w, `${label}: H dash gap must be positive`);
    }
    if (grid.style === 'dash' || grid.style === 'dot') {
      const dashLens = line.bars.map((b) => b.w);
      assert.ok(Math.max(...dashLens) - Math.min(...dashLens) <= 1, `${label}: H dash lengths ${dashLens} uneven`);
      if (line.bars.length >= 3) {
        const gaps = [];
        for (let b = 1; b < line.bars.length; b++) gaps.push(line.bars[b].x - (line.bars[b - 1].x + line.bars[b - 1].w));
        assert.ok(Math.max(...gaps) - Math.min(...gaps) <= 1, `${label}: H gap lengths ${gaps} uneven`);
      }
    }
  }

  // 4. Every vertical line has identical thickness strokeX, flush ends, no overlaps, solid ends.
  const seenV = new Set();
  for (const line of verticalLines) {
    assert.equal(line.thickness, strokeX);
    assert.equal(line.y0, yBands[line.rowStart].start);
    assert.equal(line.y1, yBands[line.rowEnd].end);
    for (let r = line.rowStart; r < line.rowEnd; r++) {
      const segKey = `${line.colIndex}:${r}`;
      assert.equal(seenV.has(segKey), false, `${label}: duplicate vertical segment ${segKey}`);
      seenV.add(segKey);
    }
    assert.ok(line.bars.length >= 1);
    assert.equal(line.bars[0].y, line.y0, `${label}: V line must start with solid bar at y0`);
    assert.equal(line.bars.at(-1).y + line.bars.at(-1).h, line.y1, `${label}: V line must end with solid bar at y1`);
    for (let b = 0; b < line.bars.length; b++) {
      const bar = line.bars[b];
      assert.equal(bar.w, strokeX);
      assert.equal(Number.isInteger(bar.x) && Number.isInteger(bar.y) && Number.isInteger(bar.h), true);
      assert.ok(bar.h >= 1);
      if (b > 0) assert.ok(bar.y > line.bars[b - 1].y + line.bars[b - 1].h, `${label}: V dash gap must be positive`);
    }
    if (grid.style === 'dash' || grid.style === 'dot') {
      const dashLens = line.bars.map((b) => b.h);
      assert.ok(Math.max(...dashLens) - Math.min(...dashLens) <= 1, `${label}: V dash lengths ${dashLens} uneven`);
      if (line.bars.length >= 3) {
        const gaps = [];
        for (let b = 1; b < line.bars.length; b++) gaps.push(line.bars[b].y - (line.bars[b - 1].y + line.bars[b - 1].h));
        assert.ok(Math.max(...gaps) - Math.min(...gaps) <= 1, `${label}: V gap lengths ${gaps} uneven`);
      }
    }
  }

  // 5. All four outer corners are complete right angles flush to outerRect.
  const topLine = horizontalLines.find((l) => l.rowIndex === 0 && l.colStart === 0 && l.colEnd === xBands.length - 1);
  const bottomLine = horizontalLines.find((l) => l.rowIndex === yBands.length - 1 && l.colStart === 0 && l.colEnd === xBands.length - 1);
  const leftLine = verticalLines.find((l) => l.colIndex === 0 && l.rowStart === 0 && l.rowEnd === yBands.length - 1);
  const rightLine = verticalLines.find((l) => l.colIndex === xBands.length - 1 && l.rowStart === 0 && l.rowEnd === yBands.length - 1);
  assert.ok(topLine && bottomLine && leftLine && rightLine, `${label}: outer perimeter lines complete`);
  assert.equal(topLine.x0, outerRect.left);
  assert.equal(topLine.x1, outerRect.right);
  assert.equal(bottomLine.x0, outerRect.left);
  assert.equal(bottomLine.x1, outerRect.right);
  assert.equal(leftLine.y0, outerRect.top);
  assert.equal(leftLine.y1, outerRect.bottom);
  assert.equal(rightLine.y0, outerRect.top);
  assert.equal(rightLine.y1, outerRect.bottom);

  // 6. Dashed horizontal and vertical physical cycle pitch match within 1 dot of the coarser axis.
  if (grid.horizPatternPx && grid.vertPatternPx) {
    const hPitchMm = grid.horizPatternPx.reduce((s, v) => s + v, 0) * MM_PER_INCH / feedDpi;
    const vPitchMm = grid.vertPatternPx.reduce((s, v) => s + v, 0) * MM_PER_INCH / headDpi;
    const tolMm = MM_PER_INCH / Math.min(feedDpi, headDpi) + 1e-6;
    assert.ok(Math.abs(hPitchMm - vPitchMm) <= tolMm, `${label}: dash pitch H=${hPitchMm} vs V=${vPitchMm}`);
  }
}

test('表格线宽与线型在新建、格式窗格修改、增删行列、缩放、合并拆分、复制粘贴、撤销重做及保存加载中保持一致', () => {
  const state = createState();
  state.document.width_mm = 70;
  state.document.height_mm = 24;

  // 1. Create table with explicit line width and dashed style.
  const spec = defaultTableSpec(state.document, { rows: 3, columns: 4, line_width_mm: 0.35, line_style: 'dash' });
  spec.cells.find((c) => c.row === 0 && c.col === 0).text = '品名';
  spec.cells.find((c) => c.row === 1 && c.col === 2).text = 'A-01';
  spec.cells.find((c) => c.row === 2 && c.col === 3).kind = 'barcode';
  spec.cells.find((c) => c.row === 2 && c.col === 3).text = 'BC123';
  spec.cells.find((c) => c.row === 2 && c.col === 3).barcode = { symbology: 'CODE_128', scale: 2, height: 40 };

  state.document.table_groups = [structuredClone(spec)];
  state.document.objects = generateTableObjects(state.document, spec);
  state.selection = new Set(state.document.objects.map((o) => o.id));
  assert.doesNotThrow(() => validateDocument(state.document));
  assert.ok(state.document.objects.filter((o) => o.type === 'rect').every((r) => r.stroke_mm === 0.35 && r.line_style === 'dash'));

  // 2. Live table line width/style updates keep rects, table_groups, and syncTableFromDocument consistent.
  assert.equal(state.document.table_groups[0].line_width_mm, 0.35);
  assert.equal(state.document.table_groups[0].line_style, 'dash');
  assert.ok(TABLE_LINE_STYLES.length >= 3);

  change(state, (doc) => {
    updateTableLineProperties(doc, spec.id, { line_width_mm: 0.6, line_style: 'dash_dot' });
  });
  const rectsAfterEdit = state.document.objects.filter((o) => o.type === 'rect');
  assert.ok(rectsAfterEdit.every((r) => r.stroke_mm === 0.6 && r.line_style === 'dash_dot'));
  assert.equal(state.document.table_groups[0].line_width_mm, 0.6);
  assert.equal(state.document.table_groups[0].line_style, 'dash_dot');
  // Re-opening table dialog via syncTableFromDocument sees exact same values and cell contents.
  const synced = syncTableFromDocument(state.document, state.document.table_groups[0]);
  assert.equal(synced.line_width_mm, 0.6);
  assert.equal(synced.line_style, 'dash_dot');
  assert.equal(synced.cells.find((c) => c.row === 0 && c.col === 0).text, '品名');
  assert.equal(synced.cells.find((c) => c.row === 2 && c.col === 3).kind, 'barcode');

  // 3. Subsequent resize (drag, corner resize, format-pane scale) keeps line width/style and alignment.
  const orig = structuredClone(selected(state, true));
  const bounds = selectionBounds(orig);
  change(state, (doc) => {
    moveSelectionWithSnap(doc, orig, bounds, 1.5, -0.5, { grid: false });
    resizeSelectionFromCorner(doc, structuredClone(selected(state, true)), selectionBounds(selected(state, true)), 'se', 8, 2);
    scaleObjectsInBounds(doc, selected(state, true), selectionBounds(selected(state, true)), { x_mm: 3, y_mm: 2, width_mm: 52, height_mm: 18 });
  });
  assert.ok(state.document.objects.filter((o) => o.type === 'rect').every((r) => r.stroke_mm === 0.6 && r.line_style === 'dash_dot'));

  // 4. Table cell merge & split keep line width and style.
  change(state, (doc) => {
    const t = syncTableFromDocument(doc, doc.table_groups[0]);
    mergeCells(t, new Set(['0:0', '0:1']));
    doc.table_groups[0] = t;
    doc.objects = generateTableObjects(doc, t);
  });
  assert.ok(state.document.objects.filter((o) => o.type === 'rect').every((r) => r.stroke_mm === 0.6 && r.line_style === 'dash_dot'));
  change(state, (doc) => {
    const t = syncTableFromDocument(doc, doc.table_groups[0]);
    splitTableCells(t, new Set(['0:0']));
    doc.table_groups[0] = t;
    doc.objects = generateTableObjects(doc, t);
  });
  assert.ok(state.document.objects.filter((o) => o.type === 'rect').every((r) => r.stroke_mm === 0.6 && r.line_style === 'dash_dot'));

  // 5. Changing rows/columns preserves existing content by (row, col) and preserves line style & width.
  const resized = syncTableFromDocument(state.document, state.document.table_groups[0]);
  resized.cells = tableCells(2, 3, resized.cells);
  resized.rows = 2;
  resized.columns = 3;
  assert.equal(resized.cells.find((c) => c.row === 0 && c.col === 0).text, '品名');
  assert.equal(resized.cells.find((c) => c.row === 1 && c.col === 2).text, 'A-01');
  const resizedObjs = generateTableObjects(state.document, resized);
  assert.ok(resizedObjs.filter((o) => o.type === 'rect').every((r) => r.stroke_mm === 0.6 && r.line_style === 'dash_dot'));

  // 6. Undo / redo preserves line width and style.
  assert.equal(historyStep(state, 'undo'), true); // back before split
  assert.equal(historyStep(state, 'undo'), true); // back before merge
  assert.equal(historyStep(state, 'undo'), true); // back before resize
  assert.equal(historyStep(state, 'undo'), true); // back to initial 0.35 / dash
  assert.equal(state.document.table_groups[0].line_width_mm, 0.35);
  assert.equal(state.document.table_groups[0].line_style, 'dash');
  assert.equal(historyStep(state, 'redo'), true); // forward to 0.6 / dash_dot
  assert.equal(state.document.table_groups[0].line_width_mm, 0.6);
  assert.equal(state.document.table_groups[0].line_style, 'dash_dot');

  // 7. Duplicate and JSON save/load roundtrip preserve line width & style.
  state.selection = new Set(state.document.objects.map((o) => o.id));
  duplicateSelection(state);
  const dupId = selected(state)[0].table_group;
  assert.equal(state.document.table_groups.find((t) => t.id === dupId).line_style, 'dash_dot');
  assert.equal(state.document.table_groups.find((t) => t.id === dupId).line_width_mm, 0.6);

  const roundtripped = validateDocument(JSON.parse(JSON.stringify(state.document)));
  assert.equal(roundtripped.table_groups[0].line_width_mm, 0.6);
  assert.equal(roundtripped.table_groups[0].line_style, 'dash_dot');

  // 8. Legacy table without `line_style` remains valid and defaults to 'solid'; bad values rejected.
  const legacyDoc = newDocument();
  const legacyTable = { id: 'old-tbl', rows: 2, columns: 2, x_mm: 2, y_mm: 2, width_mm: 30, height_mm: 12, font_size_mm: 2, line_width_mm: 0.2, padding_mm: 0.4, cells: tableCells(2, 2) };
  legacyDoc.table_groups = [legacyTable];
  legacyDoc.objects = generateTableObjects(legacyDoc, legacyTable);
  legacyDoc.objects.filter((o) => o.type === 'rect').forEach((r) => { delete r.line_style; });
  assert.doesNotThrow(() => validateDocument(legacyDoc));
  assert.equal(syncTableFromDocument(legacyDoc, legacyTable).line_style, 'solid');

  const badStyle = structuredClone(legacyDoc);
  badStyle.table_groups[0].line_style = 'zigzag';
  assert.throws(() => validateDocument(badStyle), /表格线型/);

  const badWidth = structuredClone(legacyDoc);
  badWidth.table_groups[0].line_width_mm = 0.01;
  assert.throws(() => validateDocument(badWidth), /线宽/);

  // 9. Rejects invalid updateTableLineProperties arguments.
  assert.throws(() => updateTableLineProperties(legacyDoc, 'old-tbl', { line_width_mm: 20 }), /线宽/);
  assert.throws(() => updateTableLineProperties(legacyDoc, 'old-tbl', { line_style: 'double' }), /线型/);
});

test('表驱动验证：多种 DPI × 行列数 × 线宽 × 实线/虚线均满足线粗一致、端点齐平、列宽均匀与每条线只画一次', () => {
  const dpiPairs = [
    [203, 203],
    [300, 300],
    [360, 360],
    [600, 600],
    [720, 360],
    [180, 360],
  ];
  const gridConfigs = [
    { rows: 2, cols: 2, w: 30.3, h: 12.7, merges: [] },
    { rows: 3, cols: 3, w: 41.9, h: 17.3, merges: [] },
    { rows: 3, cols: 5, w: 53.7, h: 19.1, merges: [['0:0', '0:1'], ['1:3', '2:3']] },
    { rows: 4, cols: 7, w: 62.5, h: 21.4, merges: [['0:0', '0:1', '1:0', '1:1']] },
  ];
  const widths = [0.1, 0.2, 0.25, 0.5];
  const styles = ['solid', 'dash', 'dot', 'dash_dot', 'dash_dot_dot'];

  for (const [feedDpi, headDpi] of dpiPairs) {
    for (const cfg of gridConfigs) {
      for (const stroke of widths) {
        for (const style of styles) {
          const doc = newDocument();
          doc.width_mm = 80;
          doc.height_mm = 30;
          const table = {
            id: 'tbl-matrix',
            rows: cfg.rows,
            columns: cfg.cols,
            x_mm: 2.13,
            y_mm: 1.77,
            width_mm: cfg.w,
            height_mm: cfg.h,
            font_size_mm: 2,
            line_width_mm: stroke,
            line_style: style,
            padding_mm: 0.2,
            cells: tableCells(cfg.rows, cfg.cols),
          };
          for (const merge of cfg.merges) mergeCells(table, new Set(merge));
          doc.table_groups = [table];
          doc.objects = generateTableObjects(doc, table);

          const label = `${feedDpi}x${headDpi} ${cfg.rows}x${cfg.cols} ${stroke}mm ${style}`;
          const grid = tableGridPixelGeometry(doc.objects, table.id, { feedDpi, headDpi });
          assertUniformTableGrid(grid, { label });

          // Solid unmerged table draws exact (rows + 1) + (cols + 1) bars — once per grid line!
          if (style === 'solid' && !cfg.merges.length) {
            const bars = [];
            drawTableGrid({ fillStyle: '', fillRect(x, y, w, h) { bars.push({ x, y, w, h }); } }, grid);
            assert.equal(bars.length, (cfg.rows + 1) + (cfg.cols + 1), `${label}: solid single-pass draw count`);
          }
        }
      }
    }
  }

  // Direct check on uniform axis remainder distribution (previously outer cols lost strokePx/2).
  const bands3 = computeAxisBands([0, 10, 20, 30], 10, 4); // 0..300, stroke=4 -> pitchTotal=296 -> 99, 98, 99
  assert.equal(bands3[0].start, 0);
  assert.equal(bands3[3].end, 300);
  const p3 = [bands3[1].start - bands3[0].start, bands3[2].start - bands3[1].start, bands3[3].start - bands3[2].start];
  assert.ok(Math.max(...p3) - Math.min(...p3) <= 1);
  // Clear interiors also differ by at most 1.
  const clear3 = [bands3[1].start - bands3[0].end, bands3[2].start - bands3[1].end, bands3[3].start - bands3[2].end];
  assert.ok(Math.max(...clear3) - Math.min(...clear3) <= 1);

  // Short span dash fallback produces single solid segment with no broken micro-gap.
  assert.deepEqual(buildDashedSpans(10, 8, [12, 8]), [{ start: 10, length: 8 }]);
});

test('编辑视图（viewScale > 1）、纵向 -90° 旋转输出与镜像输出下实线与虚线表格保持一致对齐', async () => {
  const harness = createRecordingCanvasHarness();
  try {
    for (const style of ['solid', 'dash', 'dash_dot']) {
      // 1. Edit view (viewScale = 2.5) matches output (viewScale = 1) in bar count & normalized coords.
      const doc = newDocument();
      doc.width_mm = 60;
      doc.height_mm = 24;
      doc.dpi = 360;
      const table = {
        id: `tbl-view-${style}`,
        rows: 3,
        columns: 4,
        x_mm: 4.15,
        y_mm: 3.25,
        width_mm: 51.7,
        height_mm: 17.5,
        font_size_mm: 2,
        line_width_mm: 0.25,
        line_style: style,
        padding_mm: 0.3,
        cells: tableCells(3, 4),
      };
      mergeCells(table, new Set(['0:0', '0:1']));
      doc.table_groups = [table];
      doc.objects = generateTableObjects(doc, table);

      harness.canvases.length = 0;
      const out = await renderDocument(doc, { draft: true, encodePng: false });
      const outBars = harness.canvases[0].ops.filter((o) => o.op === 'fillRect' && o.fillStyle !== '#fff');

      harness.canvases.length = 0;
      const scaled = await renderDocument(doc, { draft: true, viewScale: 2.5, encodePng: false });
      const scaledBars = harness.canvases[0].ops.filter((o) => o.op === 'fillRect' && o.fillStyle !== '#fff');

      assert.equal(scaledBars.length, outBars.length, `${style}: edit view must draw same grid bars once`);
      for (let i = 0; i < outBars.length; i++) {
        near(scaledBars[i].p0.x / scaled.width, outBars[i].p0.x / out.width, 1e-6);
        near(scaledBars[i].p1.x / scaled.width, outBars[i].p1.x / out.width, 1e-6);
        near(scaledBars[i].p0.y / scaled.height, outBars[i].p0.y / out.height, 1e-6);
        near(scaledBars[i].p1.y / scaled.height, outBars[i].p1.y / out.height, 1e-6);
      }

      // 2. Mirror output flips the unified grid cleanly without redrawing duplicate cell strokes.
      harness.canvases.length = 0;
      const mirroredDoc = { ...doc, mirror_output: true };
      const mirrored = await renderDocument(mirroredDoc, { draft: true, encodePng: false });
      const mirroredBars = harness.canvases[0].ops.filter((o) => o.op === 'fillRect' && o.fillStyle !== '#fff');
      assert.equal(mirroredBars.length, outBars.length);
      assert.equal(mirrored.width, out.width);
      assert.equal(mirrored.height, out.height);

      // 3. Portrait -90° CCW output on asymmetric DPI (720×360 and 180×360).
      for (const [feedDpi, headDpi] of [[720, 360], [180, 360]]) {
        const { capabilities, profile } = makeBrotherCtx({ feedDpi, headDpi, pins: 234, tapeWidthMm: 18 });
        const pDoc = {
          ...newDocument(),
          orientation: 'portrait',
          width_mm: 16.51,
          height_mm: 50,
          dpi: headDpi,
          margins_mm: { top: 2, bottom: 2, left: 1, right: 1 },
        };
        const pTable = {
          id: `tbl-port-${style}-${feedDpi}`,
          rows: 4,
          columns: 3,
          x_mm: 1.5,
          y_mm: 3.5,
          width_mm: 13.5,
          height_mm: 42,
          font_size_mm: 2,
          line_width_mm: 0.25,
          line_style: style,
          padding_mm: 0.2,
          cells: tableCells(4, 3),
        };
        mergeCells(pTable, new Set(['0:0', '0:1']));
        pDoc.table_groups = [pTable];
        pDoc.objects = generateTableObjects(pDoc, pTable);

        const prepared = prepareOutputDocument(pDoc, capabilities, profile);
        assert.equal(prepared.rotated, true);
        const gridMap = tableGridGeometryMap(prepared.doc.objects, { feedDpi, headDpi });
        const grid = gridMap.get(pTable.id);
        assertUniformTableGrid(grid, { label: `portrait -90 ${style} ${feedDpi}x${headDpi}` });
      }
    }
  } finally {
    harness.restore();
  }
});
