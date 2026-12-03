import test from 'node:test';
import assert from 'node:assert/strict';
import {
  addObject, alignSelection, change, copiedObjects, createObject, createState,
  documentWarnings, duplicateSelection, fitDefaultObject, fitSelectionToPrintArea,
  historyStep, moveSelectionWithSnap, newDocument, resizeSelectionFromCorner,
  scaleObjectsInBounds, selected, selectionBounds, translateObjects, validateDocument,
} from '../web/editor-model.js';
import {
  autoLengthDocument, defaultTableSpec, generateTableObjects, mergeCells,
  ribbonRepeatLayout, splitTableCells, tableCells,
} from '../web/editor-layouts.js';
import {
  applyDevicePaper, contentBox, hasPaperOverflow, MM_PER_INCH,
  prepareOutputDocument, setCrossHeightMm, setFeedLengthMm, setOrientation,
} from '../web/editor-page.js';
import {
  drawTableCellRect, tableCellPixelGeometry, tableGroupBoundsMap,
} from '../web/editor-shapes.js';

const near = (actual, expected, tolerance = 1e-9) => {
  assert.ok(Math.abs(actual - expected) <= tolerance, `${actual} != ${expected} (tol ${tolerance})`);
};

/** Asserts every horizontally and vertically adjacent pair of table cells shares exact edges. */
function assertTableGridAligned(doc, table, tolerance = 1e-9) {
  const rects = doc.objects.filter((o) => o.type === 'rect' && o.table_group === table.id);
  assert.equal(rects.length, table.cells.length, 'every cell must have a rect');
  const byKey = new Map(rects.map((r) => [r.table_cell, r]));
  const cellAt = new Map();
  for (const cell of table.cells) {
    const key = `${cell.row}:${cell.col}`;
    const rect = byKey.get(key);
    assert.ok(rect, `missing rect for cell ${key}`);
    for (let r = cell.row; r < cell.row + cell.rowspan; r++) {
      for (let c = cell.col; c < cell.col + cell.colspan; c++) {
        cellAt.set(`${r}:${c}`, { cell, rect });
      }
    }
  }
  for (let r = 0; r < table.rows; r++) {
    for (let c = 0; c < table.columns; c++) {
      const cur = cellAt.get(`${r}:${c}`);
      assert.ok(cur, `grid gap at ${r}:${c}`);
      if (c + 1 < table.columns) {
        const right = cellAt.get(`${r}:${c + 1}`);
        if (right.rect !== cur.rect) {
          near(cur.rect.x_mm + cur.rect.width_mm, right.rect.x_mm, tolerance);
        }
      }
      if (r + 1 < table.rows) {
        const below = cellAt.get(`${r + 1}:${c}`);
        if (below.rect !== cur.rect) {
          near(cur.rect.y_mm + cur.rect.height_mm, below.rect.y_mm, tolerance);
        }
      }
    }
  }
  // Every cell text/barcode must remain inside its cell rect.
  for (const o of doc.objects.filter((item) => item.table_group === table.id && item.type !== 'rect')) {
    const rect = byKey.get(o.table_cell);
    assert.ok(rect, `missing cell rect for inner ${o.table_cell}`);
    assert.ok(o.x_mm >= rect.x_mm - 1e-9, `inner left overflow on ${o.table_cell}`);
    assert.ok(o.y_mm >= rect.y_mm - 1e-9, `inner top overflow on ${o.table_cell}`);
    assert.ok(o.x_mm + o.width_mm <= rect.x_mm + rect.width_mm + 1e-9, `inner right overflow on ${o.table_cell}`);
    assert.ok(o.y_mm + o.height_mm <= rect.y_mm + rect.height_mm + 1e-9, `inner bottom overflow on ${o.table_cell}`);
  }
}

function makeDoc(widthMm, heightMm, margins = { top: 0, right: 2, bottom: 0, left: 2 }, orientation = 'landscape') {
  return {
    ...newDocument(),
    width_mm: widthMm,
    height_mm: heightMm,
    orientation,
    margins_mm: { ...margins },
  };
}

function brotherProfile({ pins = 150, tapeWidthMm = 12, feedDpi = 360, headDpi = 360, minLengthDots = 57, maxLengthDots = 14145, minMarginDots = 14, maxMarginDots = 1800, adjustable = true } = {}) {
  const printableHeightMm = pins * MM_PER_INCH / headDpi;
  const crossMinMm = Math.max(0, (tapeWidthMm - printableHeightMm) / 2);
  const minMm = minMarginDots * MM_PER_INCH / feedDpi;
  const maxMm = maxMarginDots * MM_PER_INCH / feedDpi;
  const profile = {
    id: 'standard',
    feed_dpi: feedDpi,
    head_dpi: headDpi,
    printable_height_points: pins,
    min_length_dots: minLengthDots,
    max_length_dots: maxLengthDots,
    total_max_length_dots: maxLengthDots + 2 * minMarginDots,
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
    default_settings: { mode: 'standard', margin_mm: null },
    fields: {
      margin_mm: {
        supported: adjustable,
        adjustable,
        min: minMm,
        max: maxMm,
        cross_min_mm: crossMinMm,
      },
    },
  };
  return { capabilities, profile };
}

test('小纸面与超出纸面的 3×3 表格不逐格夹取，所有相邻单元格边坐标完全一致', () => {
  // Small portrait label (13.6 x 20 mm) matching user-reported case.
  const smallDoc = makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, 'portrait');

  // 1. Default new table fits cleanly inside the content box with aligned grid.
  const defTable = defaultTableSpec(smallDoc, { rows: 3, columns: 3 });
  defTable.cells.find((c) => c.row === 1 && c.col === 1).text = 'hello';
  const box = contentBox(smallDoc);
  assert.ok(defTable.x_mm >= box.x_mm - 1e-9);
  assert.ok(defTable.y_mm >= box.y_mm - 1e-9);
  assert.ok(defTable.x_mm + defTable.width_mm <= box.x_mm + box.width_mm + 1e-9);
  assert.ok(defTable.y_mm + defTable.height_mm <= box.y_mm + box.height_mm + 1e-9);
  smallDoc.table_groups = [defTable];
  smallDoc.objects = generateTableObjects(smallDoc, defTable);
  assert.doesNotThrow(() => validateDocument(smallDoc));
  assertTableGridAligned(smallDoc, defTable);

  // 2. Oversized table extending beyond all four edges of the 13.6 x 20 mm paper is never clamped per cell.
  const bigTable = {
    id: 'oversized-table',
    rows: 3,
    columns: 3,
    x_mm: -3.2,
    y_mm: -2.7,
    width_mm: 20.5,
    height_mm: 26.2,
    font_size_mm: 2.5,
    line_width_mm: 0.2,
    padding_mm: 0.5,
    cells: tableCells(3, 3),
  };
  bigTable.cells.find((c) => c.row === 1 && c.col === 1).text = 'hello';
  const overDoc = makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, 'portrait');
  overDoc.table_groups = [bigTable];
  overDoc.objects = generateTableObjects(overDoc, bigTable);
  assert.doesNotThrow(() => validateDocument(overDoc));
  assertTableGridAligned(overDoc, bigTable);
  const rects = overDoc.objects.filter((o) => o.type === 'rect');
  const outer = selectionBounds(rects);
  near(outer.x_mm, -3.2);
  near(outer.y_mm, -2.7);
  near(outer.width_mm, 20.5);
  near(outer.height_mm, 26.2);
});

test('表格经网格吸附拖动、四角缩放、属性缩放、复制、合并拆分与撤销重做后仍完全对齐', () => {
  const state = createState();
  state.document = makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, 'portrait');
  const table = {
    id: 'tbl-ops',
    rows: 3,
    columns: 3,
    x_mm: 0,
    y_mm: 0,
    width_mm: 13.6,
    height_mm: 20,
    font_size_mm: 2,
    line_width_mm: 0.2,
    padding_mm: 0.4,
    cells: tableCells(3, 3),
  };
  table.cells.find((c) => c.row === 1 && c.col === 1).text = 'hello';
  state.document.table_groups = [structuredClone(table)];
  state.document.objects = generateTableObjects(state.document, table);
  state.selection = new Set(state.document.objects.map((o) => o.id));

  // 1. Grid-snapped drag (grid_mm = 1) with fractional cell widths (13.6/3 = 4.533, 20/3 = 6.667).
  // Previously snapped each cell independently, breaking the grid with gaps and double lines.
  const beforeDrag = structuredClone(state.document);
  const dragOrig = structuredClone(selected(state, true));
  const dragBounds = selectionBounds(dragOrig);
  change(state, (doc) => {
    moveSelectionWithSnap(doc, dragOrig, dragBounds, -1.23, 0.37, { grid: true, gridMm: 1 });
  });
  assertTableGridAligned(state.document, table);
  const movedCenterText = state.document.objects.find((o) => o.type === 'text' && o.table_cell === '1:1');
  const movedCenterRect = state.document.objects.find((o) => o.type === 'rect' && o.table_cell === '1:1');
  near(movedCenterText.x_mm - movedCenterRect.x_mm, table.padding_mm);
  near(movedCenterText.y_mm - movedCenterRect.y_mm, table.padding_mm);
  near(state.document.table_groups[0].x_mm, selectionBounds(state.document.objects.filter((o) => o.type === 'rect')).x_mm);

  // 2. Corner resize (including shrinking to a very small size and proportional Shift resize).
  const resizeOrig = structuredClone(selected(state, true));
  const resizeBounds = selectionBounds(resizeOrig);
  change(state, (doc) => {
    resizeSelectionFromCorner(doc, resizeOrig, resizeBounds, 'nw', 2.4, -3.1, { proportional: false });
  });
  assertTableGridAligned(state.document, table);

  const tinyOrig = structuredClone(selected(state, true));
  const tinyBounds = selectionBounds(tinyOrig);
  change(state, (doc) => {
    resizeSelectionFromCorner(doc, tinyOrig, tinyBounds, 'se', -50, -50, { proportional: true });
  });
  assertTableGridAligned(state.document, table);

  // 3. Undo & redo restore exact aligned grid states.
  assert.equal(historyStep(state, 'undo'), true);
  assertTableGridAligned(state.document, table);
  assert.equal(historyStep(state, 'undo'), true);
  assertTableGridAligned(state.document, table);
  assert.equal(historyStep(state, 'undo'), true);
  assert.deepEqual(state.document, beforeDrag);
  assert.equal(historyStep(state, 'redo'), true);
  assertTableGridAligned(state.document, table);

  // 4. Property-panel / fitSelectionToPrintArea / align / translate transforms keep grid exact.
  state.selection = new Set(state.document.objects.map((o) => o.id));
  const curObjs = selected(state, true);
  const curBounds = selectionBounds(curObjs);
  change(state, (doc) => {
    scaleObjectsInBounds(doc, curObjs, curBounds, { x_mm: 1.5, y_mm: 2.5, width_mm: 18.7, height_mm: 11.3 });
    translateObjects(doc, curObjs, 0.35, -0.25);
  });
  assertTableGridAligned(state.document, table);
  alignSelection(state, 'center');
  assertTableGridAligned(state.document, table);
  fitSelectionToPrintArea(state, null, { proportional: true });
  assertTableGridAligned(state.document, table);

  // 5. Duplicate / copy keeps original and copied table aligned independently.
  duplicateSelection(state);
  const copyGroupId = selected(state)[0].table_group;
  const copyTable = state.document.table_groups.find((t) => t.id === copyGroupId);
  assert.ok(copyTable && copyTable.id !== table.id);
  assertTableGridAligned(state.document, copyTable);
  const origTable = state.document.table_groups.find((t) => t.id === table.id);
  assertTableGridAligned(state.document, origTable);

  // 6. Merge and split cells keep exact shared borders across spanning and unit cells.
  const mergedTable = structuredClone(table);
  mergeCells(mergedTable, new Set(['0:0', '0:1', '1:0', '1:1']));
  const mergeDoc = makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, 'portrait');
  mergeDoc.table_groups = [mergedTable];
  mergeDoc.objects = generateTableObjects(mergeDoc, mergedTable);
  assertTableGridAligned(mergeDoc, mergedTable);

  splitTableCells(mergedTable, new Set(['0:0']));
  mergeDoc.objects = generateTableObjects(mergeDoc, mergedTable);
  assertTableGridAligned(mergeDoc, mergedTable);

  // 7. copiedObjects preserves grid alignment for partial/full copy.
  const copied = copiedObjects(mergeDoc, mergeDoc.objects);
  const copiedDoc = { ...mergeDoc, objects: copied.objects, table_groups: copied.tableGroups };
  assertTableGridAligned(copiedDoc, copied.tableGroups[0]);
});

test('表格栅格渲染在任意 DPI、半像素边界、非方形 DPI 与纵向旋转输出下共用同一整数像素线且线宽一致', () => {
  const cases = [
    { name: '360x360 small portrait 13.6x20', feedDpi: 360, headDpi: 360, x: -1.3, y: -0.9, w: 16.4, h: 22.1, stroke: 0.2, rotated: false },
    { name: '254x254 exact half-pixel edge', feedDpi: 254, headDpi: 254, x: 0.05, y: 0.05, w: 13.5, h: 13.5, stroke: 0.2, rotated: false },
    { name: '203x203 low dpi', feedDpi: 203, headDpi: 203, x: 1.1, y: 1.2, w: 15.7, h: 19.3, stroke: 0.2, rotated: false },
    { name: '720x360 Brother HighRes', feedDpi: 720, headDpi: 360, x: 2.0, y: 0.5, w: 40.0, h: 15.0, stroke: 0.25, rotated: false },
    { name: '180x360 Brother Fast portrait rotated -90', feedDpi: 180, headDpi: 360, x: 0.5, y: 2.0, w: 12.6, h: 16.0, stroke: 0.2, rotated: true },
  ];

  for (const tc of cases) {
    const doc = makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, tc.rotated ? 'portrait' : 'landscape');
    const table = {
      id: 'tbl-px',
      rows: 3,
      columns: 3,
      x_mm: tc.x,
      y_mm: tc.y,
      width_mm: tc.w,
      height_mm: tc.h,
      font_size_mm: 2,
      line_width_mm: tc.stroke,
      padding_mm: 0.3,
      cells: tableCells(3, 3),
    };
    mergeCells(table, new Set(['0:0', '0:1']));
    doc.table_groups = [table];
    doc.objects = generateTableObjects(doc, table);

    let renderDoc = doc;
    if (tc.rotated) {
      const { capabilities, profile } = brotherProfile({ feedDpi: tc.feedDpi, headDpi: tc.headDpi, pins: 192, tapeWidthMm: 18 });
      renderDoc = prepareOutputDocument(doc, capabilities, profile).doc;
    }

    const boundsMap = tableGroupBoundsMap(renderDoc.objects);
    const tb = boundsMap.get(table.id);
    assert.ok(tb, `${tc.name}: table bounds computed`);

    const rects = renderDoc.objects.filter((o) => o.type === 'rect' && o.table_group === table.id);
    const geoms = new Map();
    const drawnBars = [];
    const mockCtx = {
      fillStyle: '',
      fillRect(x, y, w, h) { drawnBars.push({ x, y, w, h }); },
    };
    for (const r of rects) {
      const g = tableCellPixelGeometry(r, tb, { feedDpi: tc.feedDpi, headDpi: tc.headDpi });
      assert.ok(g, `${tc.name}: geometry for ${r.table_cell}`);
      assert.equal(Number.isInteger(g.left.start) && Number.isInteger(g.right.start), true);
      assert.equal(Number.isInteger(g.top.start) && Number.isInteger(g.bottom.start), true);
      // Uniform stroke width across every outer and inner edge.
      assert.equal(g.left.end - g.left.start, g.strokeX);
      assert.equal(g.right.end - g.right.start, g.strokeX);
      assert.equal(g.top.end - g.top.start, g.strokeY);
      assert.equal(g.bottom.end - g.bottom.start, g.strokeY);
      geoms.set(r.table_cell, g);
      assert.equal(drawTableCellRect(mockCtx, r, tb, { feedDpi: tc.feedDpi, headDpi: tc.headDpi }), true);
    }
    assert.equal(drawnBars.length, rects.length * 4);

    // Every pair of touching edges in world space must resolve to identical integer pixel bands.
    if (!tc.rotated) {
      // Merged cell 0:0 (cols 0..2) right edge === cell 0:2 left edge.
      assert.deepEqual(geoms.get('0:0').right, geoms.get('0:2').left, `${tc.name}: 0:0|0:2`);
      // Merged cell 0:0 bottom edge === cells 1:0 and 1:1 top edge.
      assert.deepEqual(geoms.get('0:0').bottom, geoms.get('1:0').top, `${tc.name}: 0:0/1:0`);
      assert.deepEqual(geoms.get('0:0').bottom, geoms.get('1:1').top, `${tc.name}: 0:0/1:1`);
      // Interior dividers between row 1 & 2, col 0 & 1, col 1 & 2.
      assert.deepEqual(geoms.get('1:0').right, geoms.get('1:1').left, `${tc.name}: 1:0|1:1`);
      assert.deepEqual(geoms.get('1:1').right, geoms.get('1:2').left, `${tc.name}: 1:1|1:2`);
      assert.deepEqual(geoms.get('1:1').bottom, geoms.get('2:1').top, `${tc.name}: 1:1/2:1`);
    } else {
      // After -90° CCW rotation, original row axis becomes X and original col axis becomes inverted Y.
      assert.deepEqual(geoms.get('0:0').right, geoms.get('1:0').left, `${tc.name}: rotated row 0|1`);
      assert.deepEqual(geoms.get('1:0').right, geoms.get('2:0').left, `${tc.name}: rotated row 1|2`);
      assert.deepEqual(geoms.get('1:0').top, geoms.get('1:1').bottom, `${tc.name}: rotated col 0/1`);
      assert.deepEqual(geoms.get('1:1').top, geoms.get('1:2').bottom, `${tc.name}: rotated col 1/2`);
    }
  }
});

test('统一默认大小适配在大纸面保持原默认值，在小纸面按内容区缩小且保持符号/图片/二维码/多边形宽高比', () => {
  const assertInsideBox = (doc, placement, label) => {
    const box = contentBox(doc);
    assert.ok(placement.x_mm >= box.x_mm - 1e-9, `${label}: x_mm ${placement.x_mm} < ${box.x_mm}`);
    assert.ok(placement.y_mm >= box.y_mm - 1e-9, `${label}: y_mm ${placement.y_mm} < ${box.y_mm}`);
    assert.ok(placement.x_mm + placement.width_mm <= box.x_mm + box.width_mm + 1e-9, `${label}: right overflow`);
    assert.ok(placement.y_mm + placement.height_mm <= box.y_mm + box.height_mm + 1e-9, `${label}: bottom overflow`);
  };

  // 1. Large paper (120 x 60 mm, 2 mm margins -> 116 x 56 content box): keep exact defaults, never stretch.
  const largeDoc = makeDoc(120, 60, { top: 2, right: 2, bottom: 2, left: 2 });
  const lgText = createObject('text', largeDoc);
  near(lgText.width_mm, 30); near(lgText.height_mm, 8); near(lgText.font_size_mm, 4);
  assertInsideBox(largeDoc, lgText, 'large text');

  const lgDt = createObject('datetime', largeDoc);
  near(lgDt.width_mm, 30); near(lgDt.height_mm, 8); near(lgDt.font_size_mm, 3.5);
  assertInsideBox(largeDoc, lgDt, 'large datetime');

  const lgSym = fitDefaultObject(largeDoc, 'symbol', { text: '⚡' });
  near(lgSym.width_mm, 12); near(lgSym.height_mm, 10); near(lgSym.font_size_mm, 6);
  assertInsideBox(largeDoc, lgSym, 'large symbol');

  const lgPoly = createObject('polygon', largeDoc);
  near(lgPoly.width_mm, 16); near(lgPoly.height_mm, 16);
  assertInsideBox(largeDoc, lgPoly, 'large polygon');

  const lgLine = createObject('line', largeDoc);
  near(lgLine.width_mm, 30); near(lgLine.height_mm, 2);
  assertInsideBox(largeDoc, lgLine, 'large line');

  const lg1d = createObject('barcode', largeDoc, { symbology: 'CODE_128' });
  near(lg1d.width_mm, 32); near(lg1d.height_mm, 16);
  assertInsideBox(largeDoc, lg1d, 'large 1d barcode');

  const lgQr = createObject('barcode', largeDoc, { symbology: 'QR_CODE' });
  near(lgQr.width_mm, 16); near(lgQr.height_mm, 16);
  assertInsideBox(largeDoc, lgQr, 'large qr');

  const lgImgWide = fitDefaultObject(largeDoc, 'image', { aspectRatio: 2 });
  near(lgImgWide.width_mm, 45); near(lgImgWide.height_mm, 22.5);
  assertInsideBox(largeDoc, lgImgWide, 'large wide image');

  const lgTable = defaultTableSpec(largeDoc, { rows: 3, columns: 3 });
  near(lgTable.width_mm, 60); near(lgTable.height_mm, 24); near(lgTable.font_size_mm, 2.5);
  assertInsideBox(largeDoc, lgTable, 'large table');

  // 2. Small papers: 12 mm tape (~10.58 mm printable), 6 mm tape (~4.52 mm), and 13.6 x 20 mm portrait.
  const smallCases = [
    { name: '12mm tape', doc: makeDoc(60, 10.583, { top: 0.71, bottom: 0.71, left: 2, right: 2 }) },
    { name: '6mm tape', doc: makeDoc(50, 4.516, { top: 0, bottom: 0, left: 1, right: 1 }) },
    { name: '13.6x20 portrait', doc: makeDoc(13.6, 20, { top: 2, bottom: 2, left: 0.5, right: 0.5 }, 'portrait') },
  ];

  for (const { name, doc } of smallCases) {
    const box = contentBox(doc);

    const text = createObject('text', doc);
    assertInsideBox(doc, text, `${name} text`);
    assert.ok(text.font_size_mm * text.line_height + 0.1 <= box.height_mm + 1e-6, `${name} single-line text fits height`);

    const dt = createObject('datetime', doc);
    assertInsideBox(doc, dt, `${name} datetime`);
    assert.ok(dt.font_size_mm * dt.line_height + 0.1 <= box.height_mm + 1e-6, `${name} single-line datetime fits height`);

    const sym = fitDefaultObject(doc, 'symbol', { text: '⚠' });
    assertInsideBox(doc, sym, `${name} symbol`);
    near(sym.width_mm / sym.height_mm, 12 / 10, 1e-4);
    assert.ok(sym.font_size_mm * 1.2 + 0.1 <= box.height_mm + 1e-6, `${name} symbol font fits height`);

    for (const shapeType of ['rect', 'ellipse', 'line', 'polygon', 'arc']) {
      const shape = createObject(shapeType, doc);
      assertInsideBox(doc, shape, `${name} ${shapeType}`);
      if (shapeType === 'polygon' || shapeType === 'arc') {
        near(shape.width_mm, shape.height_mm, 1e-6);
      }
    }

    const bc1d = createObject('barcode', doc, { symbology: 'CODE_128' });
    assertInsideBox(doc, bc1d, `${name} 1d barcode`);

    const qr = createObject('barcode', doc, { symbology: 'QR_CODE' });
    assertInsideBox(doc, qr, `${name} qr`);
    near(qr.width_mm, qr.height_mm, 1e-6);

    for (const ratio of [2, 1, 0.5]) {
      const img = fitDefaultObject(doc, 'image', { aspectRatio: ratio });
      assertInsideBox(doc, img, `${name} image ratio=${ratio}`);
      near(img.width_mm / img.height_mm, ratio, 1e-4);
    }

    const tbl = defaultTableSpec(doc, { rows: 3, columns: 3 });
    assertInsideBox(doc, tbl, `${name} table`);
    assert.ok(tbl.font_size_mm >= 0.5);
  }
});

test('编辑过程中改变纸张尺寸、方向或匹配设备时不缩放或移动已有对象，并保留超出提示与合法校验', () => {
  const doc = makeDoc(60, 24, { top: 4, bottom: 4, left: 2, right: 2 });
  const textObj = createObject('text', doc, { x_mm: 10, y_mm: 5, width_mm: 36, height_mm: 10, font_size_mm: 6, text: '保持不变' });
  const rectObj = createObject('rect', doc, { x_mm: 40, y_mm: 12, width_mm: 16, height_mm: 10 });
  const tbl = {
    id: 'tbl-fixed', rows: 2, columns: 2, x_mm: 4, y_mm: 3, width_mm: 24, height_mm: 16,
    font_size_mm: 2.5, line_width_mm: 0.2, padding_mm: 0.4, cells: tableCells(2, 2),
  };
  tbl.cells[0].text = 'A1';
  doc.table_groups = [tbl];
  doc.objects = [textObj, rectObj, ...generateTableObjects(doc, tbl)];
  const beforeObjects = structuredClone(doc.objects);

  // 1. Manual feed length & cross height shrink leaves every object's position, size, and font identical.
  setFeedLengthMm(doc, 25);
  setCrossHeightMm(doc, 10.583);
  assert.deepEqual(doc.objects, beforeObjects);
  assert.equal(hasPaperOverflow(doc), true);
  assert.ok(documentWarnings(doc).some((w) => w.includes('超出纸面')));
  assert.doesNotThrow(() => validateDocument(doc));
  assertTableGridAligned(doc, tbl);

  // 2. Orientation switch leaves objects unchanged.
  const portrait = setOrientation(doc, 'portrait');
  assert.deepEqual(portrait.objects, beforeObjects);
  assert.doesNotThrow(() => validateDocument(portrait));

  // 3. Matching a narrower native device (9 mm tape, ~7.48 mm printable height) shrinks margins if
  // needed to stay valid, but NEVER scales or moves any object.
  const narrow = brotherProfile({ pins: 106, tapeWidthMm: 9 });
  applyDevicePaper(doc, narrow.capabilities, narrow.profile, 9);
  near(doc.height_mm, 106 * MM_PER_INCH / 360);
  assert.deepEqual(doc.objects, beforeObjects);
  assert.ok(doc.margins_mm.top + doc.margins_mm.bottom < doc.height_mm);
  assert.doesNotThrow(() => validateDocument(doc));
  assert.equal(hasPaperOverflow(doc), true);

  // 4. Matching a fixed-length consumable (FLe) updates feed length without touching objects.
  const fle = brotherProfile({ pins: 254, tapeWidthMm: 21, minLengthDots: 496, maxLengthDots: 496, minMarginDots: 70, maxMarginDots: 70, adjustable: false });
  applyDevicePaper(doc, fle.capabilities, fle.profile, 21);
  assert.deepEqual(doc.objects, beforeObjects);
  assert.doesNotThrow(() => validateDocument(doc));

  // 5. Explicit exceptions still work: ribbonRepeatLayout re-lays out for style, autoLengthDocument sizes to content.
  const styled = ribbonRepeatLayout(doc, { id: 'ribbon_repeat', layout: 'ribbon', width_mm: 50, height_mm: 10.583 }, { text: '新版式', totalLengthMm: 50, intervalMm: 10 });
  assert.ok(styled.objects.length >= 1);
  near(styled.width_mm, 50);

  const autoDoc = makeDoc(25, 24, { top: 0, bottom: 0, left: 2, right: 2 });
  autoDoc.objects = [createObject('rect', autoDoc, { x_mm: 5, y_mm: 4, width_mm: 30, height_mm: 8 })];
  const autoFitted = autoLengthDocument(autoDoc);
  near(autoFitted.width_mm, 34);
  near(autoFitted.objects[0].width_mm, 30);
});
