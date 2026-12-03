import test from 'node:test';
import assert from 'node:assert/strict';
import {
  change, createState, fitSelectionToPrintArea, historyStep,
  moveSelectionWithSnap, newDocument, resizeSelectionFromCorner,
  scaleObjectsInBounds, selected, selectionBounds, translateObjects, validateDocument,
} from '../web/editor-model.js';
import {
  defaultTableSpec, generateTableObjects, mergeCells, splitTableCells,
  syncTableFromDocument, tableCells, updateTableLineProperties,
} from '../web/editor-layouts.js';
import {
  TABLE_BORDER_PRESETS, applyBorderPreset, applyRegionalBorderEdit,
  computeTableDimensionsForGridChange, isObjectSizeLocked, isSelectionSizeLocked,
  matchingBorderPresetId, renderTableBordersPanelHtml, resolveTableBorders,
  setTableBorderRegion,
} from '../web/editor-table-borders.js';
import {
  applyCellBarcodeEdit, applyDateTimeCellEdit, normalizeCellDateTime, normalizeCellImage,
  renderCellContentEditorHtml, renderCellGridPreviewHtml, setCellKind,
} from '../web/editor-table-cell-content.js';
import {
  computeRegionalAxisBands, drawTableGrid, tableGridGeometryMap, tableGridPixelGeometry,
} from '../web/editor-table-grid.js';
import { MM_PER_INCH, prepareOutputDocument } from '../web/editor-page.js';
import { renderDocument } from '../web/editor-canvas.js';
import { autoMatchColumnsToDocument, syncRenamedColumnInDocument } from '../web/editor-data-ops.js';

const CATALOG = [
  { id: 'CODE_128', name: 'Code 128', group: '1d', group_label: '一维条码', two_dimensional: false, supports_bar_height: true, supports_include_text: true, options: [] },
  {
    id: 'CODE_39', name: 'Code 39', group: '1d', group_label: '一维条码', two_dimensional: false, supports_bar_height: true, supports_include_text: true,
    options: [
      { key: 'check_digit', label: '校验位', kind: 'boolean', default: false },
      { key: 'wide_ratio', label: '宽/窄条比', kind: 'select', default: '2.0', choices: [{ value: '2.0', label: '2.0' }, { value: '2.5', label: '2.5' }, { value: '3.0', label: '3.0' }] },
    ],
  },
  {
    id: 'GS1_DATABAR_EXPANDED_STACKED', name: 'GS1 DataBar Expanded Stacked', group: 'databar', group_label: 'GS1 DataBar', two_dimensional: false, supports_bar_height: true, supports_include_text: true,
    options: [
      { key: 'prepend_ai01', label: '加 (01)', kind: 'boolean', default: false },
      { key: 'stacked_segments', label: '水平符号数', kind: 'select', default: '4', choices: [{ value: '2', label: '2 段' }, { value: '4', label: '4 段' }, { value: '6', label: '6 段' }] },
    ],
  },
  {
    id: 'QR_CODE', name: 'QR Code', group: '2d', group_label: '二维条码', two_dimensional: true, supports_bar_height: false, supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: 'L', choices: [{ value: 'L', label: 'L' }, { value: 'H', label: 'H' }] },
      { key: 'qr_version', label: '符号尺寸', kind: 'optional_number', default: null, min: 1, max: 40, step: 1 },
      { key: 'charset', label: '字符编码', kind: 'select', default: 'UTF-8', choices: [{ value: 'UTF-8', label: 'UTF-8' }, { value: 'GB2312', label: 'GB2312' }] },
    ],
  },
  {
    id: 'RMQR_CODE', name: 'rMQR Code', group: '2d', group_label: '二维条码', two_dimensional: true, supports_bar_height: false, supports_include_text: false,
    options: [
      { key: 'qr_ec_level', label: '纠错级别', kind: 'select', default: 'M', choices: [{ value: 'M', label: 'M' }, { value: 'H', label: 'H' }] },
      { key: 'rmqr_size', label: '符号尺寸', kind: 'select', default: '', choices: [{ value: '', label: '自动' }, { value: 'R11x43', label: 'R11x43' }] },
    ],
  },
  {
    id: 'MAXICODE', name: 'MaxiCode', group: '2d', group_label: '二维条码', two_dimensional: true, supports_bar_height: false, supports_include_text: false, narrow_bar_mm_range: [0.5, 25.0],
    options: [
      { key: 'maxicode_mode', label: '模式', kind: 'select', default: '4', choices: [{ value: '2', label: '模式 2' }, { value: '4', label: '模式 4' }] },
      { key: 'maxicode_postal', label: '邮政编码', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
      { key: 'maxicode_country', label: '国家代码', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
      { key: 'maxicode_service', label: '服务类别', kind: 'text', default: '', visible_when: { key: 'maxicode_mode', values: ['2', '3'] } },
    ],
  },
];

const TINY_PNG = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';

function makeBrotherCtx(feedDpi, headDpi) {
  const pins = 234, tapeWidthMm = 18;
  const crossMinMm = Math.max(0, (tapeWidthMm - pins * MM_PER_INCH / headDpi) / 2);
  const minMarginDots = Math.round(14 * feedDpi / 360);
  const minMm = minMarginDots * MM_PER_INCH / feedDpi;
  const profile = {
    id: 't', feed_dpi: feedDpi, head_dpi: headDpi, printable_height_points: pins,
    min_length_dots: Math.round(57 * feedDpi / 360), max_length_dots: Math.round(14145 * feedDpi / 360),
    total_max_length_dots: Math.round(14173 * feedDpi / 360),
    margin_dots: minMarginDots, min_margin_dots: minMarginDots, max_margin_dots: Math.round(1800 * feedDpi / 360),
    actual_margin_mm: minMm, tape_width_mm: tapeWidthMm, cross_min_margin_mm: crossMinMm,
  };
  return {
    profile,
    capabilities: {
      native: true, adapter: 'brother_raster', model: 'PT-P950NW', loaded_media: { width_mm: tapeWidthMm },
      modes: [profile], default_settings: { mode: 't', margin_mm: null },
      fields: { margin_mm: { supported: true, adjustable: true, min: minMm, max: 127, cross_min_mm: crossMinMm } },
    },
  };
}

test('分区域框线 6 种预设以无字小示意图渲染，并支持单区域修改、统一覆盖与校验', () => {
  const doc = newDocument();
  doc.width_mm = 70;
  doc.height_mm = 24;
  const spec = defaultTableSpec(doc, { rows: 3, columns: 4 });
  doc.table_groups = [spec];
  doc.objects = generateTableObjects(doc, spec);

  // Every preset applies cleanly, matches itself, and renders icon-only SVG buttons with matching tip/aria.
  assert.equal(TABLE_BORDER_PRESETS.length, 6);
  const tableRects = doc.objects.filter((o) => o.table_group === spec.id && o.type === 'rect');
  for (const preset of TABLE_BORDER_PRESETS) {
    applyBorderPreset(doc.table_groups[0], preset.id, tableRects);
    assert.equal(matchingBorderPresetId(doc.table_groups[0].borders), preset.id);
    assert.doesNotThrow(() => validateDocument(doc));
    const html = renderTableBordersPanelHtml(doc.table_groups[0], { unit: 'mm' });
    assert.match(html, new RegExp(`data-ed-table-preset="${preset.id}"[^>]*data-tip="${preset.label}"[^>]*aria-label="${preset.label}"[^>]*aria-pressed="true"><svg class="border-preset-art"[^>]*>(?:(?!<\\/button>).)*<\\/svg><\\/button>`));
  }

  // Independent region edits preserve other regions and clear preset match when customized.
  applyRegionalBorderEdit(doc.table_groups[0], 'borders.outer.style', 'solid', { unit: 'mm', rects: tableRects });
  applyRegionalBorderEdit(doc.table_groups[0], 'borders.outer.width_mm', 0.8, { unit: 'mm', isNumber: true, rects: tableRects });
  applyRegionalBorderEdit(doc.table_groups[0], 'borders.inner_h.style', 'dash', { unit: 'mm', rects: tableRects });
  applyRegionalBorderEdit(doc.table_groups[0], 'borders.inner_h.width_mm', 0.25, { unit: 'mm', isNumber: true, rects: tableRects });
  applyRegionalBorderEdit(doc.table_groups[0], 'borders.inner_v.style', 'none', { unit: 'mm', rects: tableRects });
  const resolved = resolveTableBorders(doc.table_groups[0]);
  assert.deepEqual(resolved.outer, { style: 'solid', width_mm: 0.8 });
  assert.deepEqual(resolved.inner_h, { style: 'dash', width_mm: 0.25 });
  assert.equal(resolved.inner_v.style, 'none');
  assert.equal(matchingBorderPresetId(resolved), null);
  assert.doesNotThrow(() => validateDocument(doc));

  // Syncing from live document preserves regional borders.
  const synced = syncTableFromDocument(doc, doc.table_groups[0]);
  assert.deepEqual(synced.borders, doc.table_groups[0].borders);

  // Unified edit updates all regions simultaneously.
  updateTableLineProperties(doc, spec.id, { line_width_mm: 0.4, line_style: 'dot' });
  assert.deepEqual(resolveTableBorders(doc.table_groups[0]), {
    outer: { style: 'dot', width_mm: 0.4 },
    inner_h: { style: 'dot', width_mm: 0.4 },
    inner_v: { style: 'dot', width_mm: 0.4 },
  });

  // Invalid regional borders are rejected.
  assert.throws(() => setTableBorderRegion(doc.table_groups[0], 'outer', { width_mm: 0.01 }), /线宽/);
  assert.throws(() => setTableBorderRegion(doc.table_groups[0], 'inner_h', { style: 'double' }), /线型/);
  assert.throws(() => setTableBorderRegion(doc.table_groups[0], 'diag', { style: 'solid' }), /区域/);
});

test('分区域框线在多 DPI、非方形 DPI、合并单元格与纵向 -90° 输出下精确对齐且不重影', () => {
  const dpiPairs = [[180, 360], [203, 203], [300, 300], [360, 360], [600, 600], [720, 360]];
  const borderConfigs = [
    { name: 'outer_thick', preset: 'outer_thick' },
    { name: 'outer_solid_inner_dash', preset: 'outer_solid_inner_dash' },
    { name: 'horizontal_only', preset: 'horizontal_only' },
    { name: 'outer_only', preset: 'outer_only' },
    { name: 'none', preset: 'none' },
    {
      name: 'custom_mix',
      borders: {
        outer: { style: 'dash', width_mm: 0.6 },
        inner_h: { style: 'solid', width_mm: 0.2 },
        inner_v: { style: 'dot', width_mm: 0.3 },
      },
    },
  ];

  for (const [feedDpi, headDpi] of dpiPairs) {
    for (const cfg of borderConfigs) {
      const doc = newDocument();
      doc.width_mm = 70;
      doc.height_mm = 26;
      const table = {
        id: `tbl-${cfg.name}`, rows: 3, columns: 4, x_mm: 2.3, y_mm: 1.9,
        width_mm: 55.7, height_mm: 19.3, font_size_mm: 2, line_width_mm: 0.2, line_style: 'solid', padding_mm: 0.3,
        cells: tableCells(3, 4),
      };
      if (cfg.preset) applyBorderPreset(table, cfg.preset);
      else table.borders = cfg.borders;
      mergeCells(table, new Set(['0:0', '0:1']));
      doc.table_groups = [table];
      doc.objects = generateTableObjects(doc, table);

      const grid = tableGridPixelGeometry(doc.objects, table.id, { feedDpi, headDpi, tableGroups: doc.table_groups });
      assert.ok(grid, `${feedDpi}x${headDpi} ${cfg.name}`);
      const b = grid.borders;
      const expectedOuterX = b.outer.style === 'none' ? 0 : Math.max(1, Math.round(b.outer.width_mm * feedDpi / MM_PER_INCH));
      const expectedOuterY = b.outer.style === 'none' ? 0 : Math.max(1, Math.round(b.outer.width_mm * headDpi / MM_PER_INCH));
      const expectedInnerHY = b.inner_h.style === 'none' ? 0 : Math.max(1, Math.round(b.inner_h.width_mm * headDpi / MM_PER_INCH));
      const expectedInnerVX = b.inner_v.style === 'none' ? 0 : Math.max(1, Math.round(b.inner_v.width_mm * feedDpi / MM_PER_INCH));

      assert.equal(grid.outerStrokeX, expectedOuterX);
      assert.equal(grid.outerStrokeY, expectedOuterY);
      assert.equal(grid.innerHStrokeY, expectedInnerHY);
      assert.equal(grid.innerVStrokeX, expectedInnerVX);

      // Equal-width column & row clear interiors differ by at most 1 dot even with outerPx !== innerPx.
      const colClears = [];
      for (let i = 0; i < grid.xBands.length - 1; i++) colClears.push(grid.xBands[i + 1].start - grid.xBands[i].end);
      assert.ok(Math.max(...colClears) - Math.min(...colClears) <= 1, `${feedDpi}x${headDpi} ${cfg.name} colClears=${colClears}`);
      const rowClears = [];
      for (let j = 0; j < grid.yBands.length - 1; j++) rowClears.push(grid.yBands[j + 1].start - grid.yBands[j].end);
      assert.ok(Math.max(...rowClears) - Math.min(...rowClears) <= 1, `${feedDpi}x${headDpi} ${cfg.name} rowClears=${rowClears}`);

      // Every bar uses integer coordinates and no segment is drawn twice; inner lines stay inside outer walls.
      const seenH = new Set();
      for (const line of grid.horizontalLines) {
        for (let c = line.colStart; c < line.colEnd; c++) {
          const k = `${line.rowIndex}:${c}`;
          assert.equal(seenH.has(k), false);
          seenH.add(k);
        }
        if (line.region !== 'outer' && b.outer.style !== 'none') {
          assert.ok(line.x0 >= grid.xBands[0].end, `${cfg.name}: inner_h must not poke into left outer border`);
          assert.ok(line.x1 <= grid.xBands.at(-1).start, `${cfg.name}: inner_h must not poke into right outer border`);
        }
        for (const bar of line.bars) {
          assert.equal(Number.isInteger(bar.x) && Number.isInteger(bar.y) && Number.isInteger(bar.w) && Number.isInteger(bar.h), true);
        }
      }
      const seenV = new Set();
      for (const line of grid.verticalLines) {
        for (let r = line.rowStart; r < line.rowEnd; r++) {
          const k = `${line.colIndex}:${r}`;
          assert.equal(seenV.has(k), false);
          seenV.add(k);
        }
        if (line.region !== 'outer' && b.outer.style !== 'none') {
          assert.ok(line.y0 >= grid.yBands[0].end, `${cfg.name}: inner_v must not poke into top outer border`);
          assert.ok(line.y1 <= grid.yBands.at(-1).start, `${cfg.name}: inner_v must not poke into bottom outer border`);
        }
        for (const bar of line.bars) {
          assert.equal(Number.isInteger(bar.x) && Number.isInteger(bar.y) && Number.isInteger(bar.w) && Number.isInteger(bar.h), true);
        }
      }

      if (cfg.name === 'none') {
        const bars = [];
        const ok = drawTableGrid({ fillStyle: '', fillRect(x, y, w, h) { bars.push({ x, y, w, h }); } }, grid);
        assert.equal(ok, true);
        assert.equal(bars.length, 0);
      }
      if (cfg.name === 'outer_only') {
        assert.equal(grid.horizontalLines.length, 2);
        assert.equal(grid.verticalLines.length, 2);
      }
      if (cfg.name === 'horizontal_only') {
        assert.equal(grid.verticalLines.length, 0);
        assert.equal(grid.horizontalLines.length, 2); // 3 rows -> 2 inner horizontal dividers
      }
    }
  }

  // Portrait -90° CCW output swaps inner_h <-> inner_v accurately!
  const { capabilities, profile } = makeBrotherCtx(720, 360);
  const pDoc = { ...newDocument(), orientation: 'portrait', width_mm: 16.51, height_mm: 50, dpi: 360, margins_mm: { top: 2, bottom: 2, left: 1, right: 1 } };
  const pTable = {
    id: 'tbl-port-h', rows: 4, columns: 3, x_mm: 1.5, y_mm: 3.5, width_mm: 13.5, height_mm: 42,
    font_size_mm: 2, line_width_mm: 0.2, line_style: 'solid', padding_mm: 0.2, cells: tableCells(4, 3),
  };
  applyBorderPreset(pTable, 'horizontal_only');
  pDoc.table_groups = [pTable];
  pDoc.objects = generateTableObjects(pDoc, pTable);
  const prepared = prepareOutputDocument(pDoc, capabilities, profile);
  assert.equal(prepared.rotated, true);
  const rotGrid = tableGridGeometryMap(prepared.doc.objects, { feedDpi: 720, headDpi: 360, tableGroups: prepared.doc.table_groups }).get(pTable.id);
  assert.equal(rotGrid.quarterRotated, true);
  assert.equal(rotGrid.horizontalLines.length, 0);
  assert.equal(rotGrid.verticalLines.length, 3); // 4 portrait rows become 3 vertical dividers after -90°!
  assert.ok(rotGrid.verticalLines.every((l) => l.region === 'inner_h'));

  // Direct regional axis band check (outer=8px, inner=2px across 4 cols in 400px).
  const rb = computeRegionalAxisBands([0, 10, 20, 30, 40], 10, 8, 2);
  assert.equal(rb[0].start, 0);
  assert.equal(rb[0].end, 8);
  assert.equal(rb[4].start, 392);
  assert.equal(rb[4].end, 400);
  const clears = [rb[1].start - rb[0].end, rb[2].start - rb[1].end, rb[3].start - rb[2].end, rb[4].start - rb[3].end];
  assert.ok(Math.max(...clears) - Math.min(...clears) <= 1);
});

test('锁定表格尺寸与锁定单元格尺寸阻止缩放但允许移动、改内容，并按规则调整行列尺寸', () => {
  const state = createState();
  state.document.width_mm = 80;
  state.document.height_mm = 30;
  const spec = {
    id: 'tbl-lock', rows: 2, columns: 3, x_mm: 5, y_mm: 4, width_mm: 60, height_mm: 20,
    font_size_mm: 2.5, line_width_mm: 0.2, line_style: 'solid', padding_mm: 0.4,
    cells: tableCells(2, 3),
  };
  spec.cells[0].text = '单元格文字';
  state.document.table_groups = [spec];
  state.document.objects = generateTableObjects(state.document, spec);
  state.selection = new Set(state.document.objects.map((o) => o.id));

  // Lock table size.
  state.document.table_groups[0].lock_table_size = true;
  state.document.objects = generateTableObjects(state.document, state.document.table_groups[0]);
  state.selection = new Set(state.document.objects.map((o) => o.id));
  assert.equal(isSelectionSizeLocked(state.document, selected(state)), true);
  assert.equal(state.document.objects.find((o) => o.type === 'text').fix_frame_size, true);

  // Corner resize, scaleObjectsInBounds, and fitSelectionToPrintArea do NOT alter size!
  const beforeBounds = selectionBounds(selected(state));
  resizeSelectionFromCorner(state.document, structuredClone(selected(state)), beforeBounds, 'se', 15, 8);
  scaleObjectsInBounds(state.document, selected(state), beforeBounds, { x_mm: 5, y_mm: 4, width_mm: 75, height_mm: 28 });
  assert.equal(fitSelectionToPrintArea(state, null), false);
  const afterBlocked = selectionBounds(selected(state));
  assert.equal(afterBlocked.width_mm, beforeBounds.width_mm);
  assert.equal(afterBlocked.height_mm, beforeBounds.height_mm);

  // Moving position remains allowed and keeps exact size.
  moveSelectionWithSnap(state.document, structuredClone(selected(state)), beforeBounds, 4, 2, { grid: false });
  translateObjects(state.document, selected(state), 1, 0);
  const afterMove = selectionBounds(selected(state));
  assert.equal(afterMove.x_mm, 10);
  assert.equal(afterMove.y_mm, 6);
  assert.equal(afterMove.width_mm, 60);
  assert.equal(afterMove.height_mm, 20);

  // Grid row/col resize rules under lock_table_size, lock_cell_size, and both.
  assert.deepEqual(computeTableDimensionsForGridChange(state.document.table_groups[0], 4, 5), { width_mm: 60, height_mm: 20 });

  state.document.table_groups[0].lock_table_size = false;
  state.document.table_groups[0].lock_cell_size = true;
  assert.equal(isObjectSizeLocked(state.document, state.document.objects[0]), true);
  // Cell size is 20x10 -> changing 2x3 to 3x4 yields 80x30!
  assert.deepEqual(computeTableDimensionsForGridChange(state.document.table_groups[0], 3, 4), { width_mm: 80, height_mm: 30 });

  state.document.table_groups[0].lock_table_size = true;
  assert.throws(() => computeTableDimensionsForGridChange(state.document.table_groups[0], 3, 3), /锁定/);
});

test('表格单元格完整支持 27 种条码参数（复用 renderBarcodePropertiesHtml）、图片与日期时间', async () => {
  const doc = newDocument();
  doc.width_mm = 80;
  doc.height_mm = 24;
  const table = {
    id: 'tbl-rich', rows: 2, columns: 2, x_mm: 2, y_mm: 2, width_mm: 76, height_mm: 20,
    font_size_mm: 2.5, line_width_mm: 0.2, line_style: 'solid', padding_mm: 0.4,
    cells: tableCells(2, 2),
  };

  // Cell (0,0): Barcode with full mm-mode + QR options, then switch symbology cleans stale options.
  const c00 = table.cells.find((c) => c.row === 0 && c.col === 0);
  setCellKind(c00, 'barcode', { barcodeTypes: CATALOG });
  applyCellBarcodeEdit(c00, 'text', 'QR-DATA-01', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c00, 'symbology', 'QR_CODE', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c00, 'size_mode', 'mm', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c00, 'narrow_bar_mm', 0.35, { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c00, 'qr_ec_level', 'H', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c00, 'charset', 'GB2312', { barcodeTypes: CATALOG, dpi: 360 });

  // Editor HTML reuses renderBarcodePropertiesHtml (has full catalog options + quant readout + partial seq icon).
  const bcHtml = renderCellContentEditorHtml(c00, { barcodeTypes: CATALOG, dpi: 360 });
  assert.match(bcHtml, /data-cell-bc-prop="symbology"/);
  assert.match(bcHtml, /data-cell-bc-prop="size_mode"/);
  assert.match(bcHtml, /data-cell-bc-prop="narrow_bar_mm"/);
  assert.match(bcHtml, /data-cell-bc-prop="qr_ec_level"/);
  assert.match(bcHtml, /data-cell-bc-prop="charset"/);
  assert.match(bcHtml, /id="ed-cell-barcode-quant"/);
  assert.match(bcHtml, /data-tip="局部流水号"/);

  // Cell (0,1): MaxiCode Mode 2 then switch to CODE_39 strips MaxiCode fields.
  const c01 = table.cells.find((c) => c.row === 0 && c.col === 1);
  setCellKind(c01, 'barcode', { barcodeTypes: CATALOG });
  applyCellBarcodeEdit(c01, 'symbology', 'MAXICODE', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'maxicode_mode', '2', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'maxicode_postal', '99999', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'symbology', 'CODE_39', { barcodeTypes: CATALOG, dpi: 360 });
  assert.equal(c01.barcode.maxicode_mode, undefined);
  assert.equal(c01.barcode.maxicode_postal, undefined);
  applyCellBarcodeEdit(c01, 'text', 'C39-88', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'check_digit', true, { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'wide_ratio', '2.5', { barcodeTypes: CATALOG, dpi: 360 });
  applyCellBarcodeEdit(c01, 'include_text', true, { barcodeTypes: CATALOG, dpi: 360 });

  // Cell (1,0): Image cell.
  const c10 = table.cells.find((c) => c.row === 1 && c.col === 0);
  setCellKind(c10, 'image');
  c10.image = normalizeCellImage({ source: TINY_PNG, fit: 'cover', mirror_x: true, transparent_bg: true, crop: { x: 0.1, y: 0.1, width: 0.8, height: 0.8 } });
  assert.match(renderCellGridPreviewHtml(c10), /ed-cell-thumb/);
  assert.match(renderCellContentEditorHtml(c10), /data-cell-img-act="crop"/);

  // Cell (1,1): DateTime cell with field offset.
  const c11 = table.cells.find((c) => c.row === 1 && c.col === 1);
  setCellKind(c11, 'datetime');
  applyDateTimeCellEdit(c11.datetime, 'dt_format', 'YYYY/MM/DD');
  applyDateTimeCellEdit(c11.datetime, 'dt_update_mode', 'manual');
  applyDateTimeCellEdit(c11.datetime, 'dt_fixed_value', '2026-11-30T09:00:00');
  applyDateTimeCellEdit(c11.datetime, 'dt_offset_field', '保质期');
  assert.match(renderCellGridPreviewHtml(c11, { row: { 保质期: '10' } }), /2026\/12\/10/);
  assert.match(renderCellContentEditorHtml(c11, { fields: ['保质期'], row: { 保质期: '10' } }), /data-cell-dt-prop="dt_format"/);

  // Generate canvas objects, validate, and roundtrip via syncTableFromDocument!
  doc.table_groups = [table];
  doc.objects = generateTableObjects(doc, table);
  assert.doesNotThrow(() => validateDocument(doc));

  const qrObj = doc.objects.find((o) => o.type === 'barcode' && o.table_cell === '0:0');
  assert.equal(qrObj.symbology, 'QR_CODE');
  assert.equal(qrObj.size_mode, 'mm');
  assert.equal(qrObj.narrow_bar_mm, 0.35);
  assert.equal(qrObj.qr_ec_level, 'H');
  assert.equal(qrObj.charset, 'GB2312');

  const c39Obj = doc.objects.find((o) => o.type === 'barcode' && o.table_cell === '0:1');
  assert.equal(c39Obj.check_digit, true);
  assert.equal(c39Obj.wide_ratio, '2.5');
  assert.equal(c39Obj.include_text, true);

  const imgObj = doc.objects.find((o) => o.type === 'image' && o.table_cell === '1:0');
  assert.equal(imgObj.source, TINY_PNG);
  assert.equal(imgObj.fit, 'cover');
  assert.equal(imgObj.mirror_x, true);
  assert.equal(imgObj.transparent_bg, true);

  const dtObj = doc.objects.find((o) => o.type === 'datetime' && o.table_cell === '1:1');
  assert.equal(dtObj.dt_format, 'YYYY/MM/DD');
  assert.equal(dtObj.dt_offset_field, '保质期');
  assert.equal(dtObj.text_box_mode, 'fixed_frame');
  assert.equal(dtObj.fix_frame_size, true);

  const synced = syncTableFromDocument(doc, doc.table_groups[0]);
  assert.equal(synced.cells.find((c) => c.row === 0 && c.col === 0).barcode.qr_ec_level, 'H');
  assert.equal(synced.cells.find((c) => c.row === 0 && c.col === 1).barcode.wide_ratio, '2.5');
  assert.equal(synced.cells.find((c) => c.row === 1 && c.col === 0).image.mirror_x, true);
  assert.equal(synced.cells.find((c) => c.row === 1 && c.col === 1).datetime.dt_offset_field, '保质期');

  // Column rename syncs both live datetime object and table_groups cell datetime offset field.
  const renamed = syncRenamedColumnInDocument(doc, '保质期', '有效期天');
  assert.equal(renamed.changed, true);
  assert.equal(renamed.document.objects.find((o) => o.type === 'datetime').dt_offset_field, '有效期天');
  assert.equal(renamed.document.table_groups[0].cells.find((c) => c.row === 1 && c.col === 1).datetime.dt_offset_field, '有效期天');

  // Auto-match does NOT overwrite image or datetime cells!
  const matched = autoMatchColumnsToDocument(doc, ['列A', '列B', '列C', '列D'], { mode: 'order' });
  assert.equal(matched.document.objects.filter((o) => o.table_cell === '1:0' && o.type === 'text').length, 0);
  assert.equal(matched.document.objects.filter((o) => o.table_cell === '1:1' && o.type === 'text').length, 0);

  // Merge/split rules for rich cells: rich + empty succeeds & preserves payload; rich + rich rejected.
  const mTable = { id: 'm', rows: 1, columns: 3, x_mm: 0, y_mm: 0, width_mm: 30, height_mm: 10, font_size_mm: 2, line_width_mm: 0.2, line_style: 'solid', padding_mm: 0.2, cells: tableCells(1, 3) };
  mTable.cells[0] = { ...mTable.cells[0], kind: 'image', image: normalizeCellImage({ source: TINY_PNG }) };
  mTable.cells[2] = { ...mTable.cells[2], kind: 'datetime', datetime: normalizeCellDateTime({ dt_format: 'YYYY-MM-DD' }) };
  assert.throws(() => mergeCells(mTable, new Set(['0:0', '0:1', '0:2'])), /空白格/);
  const merged = mergeCells(mTable, new Set(['0:0', '0:1']));
  assert.equal(merged.kind, 'image');
  assert.equal(merged.image.source, TINY_PNG);
  splitTableCells(mTable, new Set(['0:0']));
  assert.equal(mTable.cells[0].kind, 'image');
  assert.equal(mTable.cells[1].kind, undefined);
});
