// Pure whole-table grid pixel geometry and single-pass Canvas2D drawing.
// Keeps every table border aligned to integer device pixels, distributes remainder dots evenly
// across equal columns/rows (max 1-dot spread), and draws every horizontal/vertical grid run
// strictly once for both solid and dashed styles across arbitrary (feedDpi, headDpi) modes.

export const TABLE_LINE_STYLES = [
  { id: 'solid', label: '实线' },
  { id: 'dash', label: '虚线' },
  { id: 'dot', label: '点线' },
  { id: 'dash_dot', label: '点划线' },
  { id: 'dash_dot_dot', label: '双点划线' },
];
const TABLE_LINE_STYLE_IDS = new Set(TABLE_LINE_STYLES.map((s) => s.id));

const MM_PER_INCH = 25.4;
const EDGE_EPS = 1e-4;

/** Dash/gap multipliers relative to stroke width in millimetres (matching editor-shapes.js). */
function dashRatiosForStyle(style) {
  switch (style) {
    case 'dash': return [4, 2.5];
    case 'dot': return [1.1, 2.2];
    case 'dash_dot': return [4.5, 2, 1.1, 2];
    case 'dash_dot_dot': return [4.5, 1.8, 1.1, 1.8, 1.1, 1.8];
    default: return null;
  }
}

export function normalizeTableLineStyle(style) {
  return TABLE_LINE_STYLE_IDS.has(style) ? style : 'solid';
}

function axisAlignedRectBox(object) {
  const rot = Number(object?.rotation) || 0;
  const q = Math.round(rot / 90);
  if (Math.abs(rot - q * 90) > EDGE_EPS) return null;
  const quarter = ((q % 2) + 2) % 2 === 1;
  const cx = object.x_mm + object.width_mm / 2;
  const cy = object.y_mm + object.height_mm / 2;
  const halfW = (quarter ? object.height_mm : object.width_mm) / 2;
  const halfH = (quarter ? object.width_mm : object.height_mm) / 2;
  return { left: cx - halfW, top: cy - halfH, right: cx + halfW, bottom: cy + halfH };
}

function clusterAxisEdges(values, eps = EDGE_EPS) {
  const sorted = [...values].sort((a, b) => a - b);
  const canonical = [];
  for (const v of sorted) {
    if (!canonical.length || Math.abs(v - canonical.at(-1)) > eps) canonical.push(v);
  }
  return canonical;
}

function canonicalIndex(value, canonical, eps = EDGE_EPS) {
  for (let i = 0; i < canonical.length; i++) {
    if (Math.abs(value - canonical[i]) <= eps) return i;
  }
  let best = 0;
  let bestDist = Infinity;
  for (let i = 0; i < canonical.length; i++) {
    const dist = Math.abs(value - canonical[i]);
    if (dist < bestDist) { bestDist = dist; best = i; }
  }
  return best;
}

/**
 * Maps canonical millimetre grid line coordinates `coords = [c_0, ..., c_N]` to exact integer
 * device-pixel bands `[start, start + strokePx)`.
 * Outer lines flush to `[outerStartPx, outerEndPx)`; equal-width spans distribute remainder
 * dots uniformly so no two equal columns/rows differ by more than 1 dot in pitch or clear interior.
 */
export function computeAxisBands(coords, scale, strokePx) {
  if (!Array.isArray(coords) || coords.length < 2) return [];
  const n = coords.length - 1;
  const outerStartPx = Math.round(coords[0] * scale + 1e-9);
  const rawEndPx = Math.round(coords[n] * scale + 1e-9);
  const totalSpanPx = Math.max(strokePx, rawEndPx - outerStartPx);
  const pitchTotal = Math.max(0, totalSpanPx - strokePx);
  const mmSpan = coords[n] - coords[0];

  const expectedStep = mmSpan / n;
  let allEqual = mmSpan > EDGE_EPS;
  if (allEqual) {
    for (let k = 0; k < n; k++) {
      if (Math.abs((coords[k + 1] - coords[k]) - expectedStep) > EDGE_EPS) {
        allEqual = false;
        break;
      }
    }
  }

  const bands = [];
  const halfN = Math.floor(n / 2);
  for (let i = 0; i <= n; i++) {
    let start;
    if (i === 0) {
      start = outerStartPx;
    } else if (i === n) {
      start = outerStartPx + pitchTotal;
    } else if (allEqual) {
      start = outerStartPx + Math.floor((pitchTotal * i + halfN) / n);
    } else {
      const ratio = mmSpan > EDGE_EPS ? (coords[i] - coords[0]) / mmSpan : i / n;
      const clamped = Math.max(0, Math.min(pitchTotal, Math.round(pitchTotal * ratio)));
      start = outerStartPx + clamped;
    }
    bands.push({ start, end: start + strokePx });
  }
  return bands;
}

/**
 * Maps canonical millimetre grid line coordinates `coords = [c_0, ..., c_N]` to exact integer
 * device-pixel bands `[start, start + width)` when outer and inner stroke widths may differ
 * (including `outerPx = 0` or `innerPx = 0` when a region's border style is `none`).
 * Equal-width spans keep all cell clear interiors within at most 1 dot of each other.
 */
export function computeRegionalAxisBands(coords, scale, outerPx, innerPx) {
  if (!Array.isArray(coords) || coords.length < 2) return [];
  if (outerPx === innerPx && outerPx > 0) return computeAxisBands(coords, scale, outerPx);
  const n = coords.length - 1;
  const outerStartPx = Math.round(coords[0] * scale + 1e-9);
  const rawEndPx = Math.round(coords[n] * scale + 1e-9);
  const totalSpanPx = Math.max(Math.max(1, outerPx), rawEndPx - outerStartPx);
  const outerEndPx = outerStartPx + totalSpanPx;
  const mmSpan = coords[n] - coords[0];

  const expectedStep = mmSpan / n;
  let allEqual = mmSpan > EDGE_EPS;
  if (allEqual) {
    for (let k = 0; k < n; k++) {
      if (Math.abs((coords[k + 1] - coords[k]) - expectedStep) > EDGE_EPS) {
        allEqual = false;
        break;
      }
    }
  }

  const interiorStart = outerStartPx + outerPx;
  const interiorEnd = Math.max(interiorStart, outerEndPx - outerPx);
  const interiorSpan = interiorEnd - interiorStart;
  const freePx = interiorSpan - (n - 1) * innerPx;
  const halfN = Math.floor(n / 2);

  const bands = [];
  for (let i = 0; i <= n; i++) {
    if (i === 0) {
      bands.push({ start: outerStartPx, end: outerStartPx + outerPx });
    } else if (i === n) {
      bands.push({ start: outerEndPx - outerPx, end: outerEndPx });
    } else if (allEqual && freePx >= 0) {
      const cumClear = Math.floor((freePx * i + halfN) / n);
      const start = interiorStart + cumClear + (i - 1) * innerPx;
      bands.push({ start, end: start + innerPx });
    } else {
      const maxInnerStart = Math.max(interiorStart, interiorEnd - innerPx);
      const ratio = mmSpan > EDGE_EPS ? (coords[i] - coords[0]) / mmSpan : i / n;
      const target = Math.round(outerStartPx + ratio * totalSpanPx - innerPx / 2);
      const start = Math.max(interiorStart, Math.min(maxInnerStart, target));
      bands.push({ start, end: start + innerPx });
    }
  }
  return bands;
}

/**
 * Quantizes a style's dash pattern along one axis (`axisDpi`) from physical millimetre targets so
 * horizontal and vertical lines share consistent physical pitch even on asymmetric DPI printers.
 */
export function quantizeDashPatternPx(style, strokeMm, axisDpi, minAxisDpi = axisDpi) {
  const ratios = dashRatiosForStyle(style);
  if (!ratios) return null;
  const baseMm = Math.max(strokeMm, MM_PER_INCH / Math.max(1, minAxisDpi));
  const rawPx = ratios.map((r) => (r * baseMm * axisDpi) / MM_PER_INCH);
  const rawTotal = rawPx.reduce((sum, v) => sum + v, 0);
  const targetTotal = Math.max(ratios.length, Math.round(rawTotal));

  const floorVals = rawPx.map((v) => Math.max(1, Math.floor(v)));
  let currentTotal = floorVals.reduce((sum, v) => sum + v, 0);

  if (currentTotal < targetTotal) {
    const order = rawPx
      .map((v, i) => ({ i, frac: v - floorVals[i] }))
      .sort((a, b) => b.frac - a.frac || a.i - b.i);
    let idx = 0;
    while (currentTotal < targetTotal) {
      floorVals[order[idx % order.length].i] += 1;
      currentTotal += 1;
      idx += 1;
    }
  } else if (currentTotal > targetTotal) {
    const order = rawPx
      .map((v, i) => ({ i, frac: v - floorVals[i] }))
      .sort((a, b) => a.frac - b.frac || a.i - b.i);
    for (const item of order) {
      if (currentTotal <= targetTotal) break;
      if (floorVals[item.i] > 1) {
        floorVals[item.i] -= 1;
        currentTotal -= 1;
      }
    }
  }
  return floorVals;
}

/**
 * Splits a 1D integer pixel span `[start, start + length)` into alternating solid segments that:
 * - start at `start` and end at `start + length` with a solid segment on both ends;
 * - keep every occurrence of the same dash/dot/gap piece within at most 1 pixel of each other;
 * - fall back cleanly to a single solid span when too short to fit at least one gap.
 */
export function buildDashedSpans(start, length, patternPx) {
  if (length <= 0) return [];
  if (!patternPx || !patternPx.length) return [{ start, length }];
  const firstOn = patternPx[0];
  const cycleLen = patternPx.reduce((sum, v) => sum + v, 0);
  const minPiece = Math.min(...patternPx);
  let cycles = Math.round((length - firstOn) / cycleLen);
  if (cycles < 1) {
    // Allow 1 cycle only when the span can comfortably fit two solid ends plus gaps.
    const needed = patternPx.length + 1;
    if (length >= Math.max(needed, Math.round(firstOn * 1.5 + patternPx[1]))) cycles = 1;
    else return [{ start, length }];
  }
  while (cycles > 0) {
    const rawSum = cycles * cycleLen + firstOn;
    const pieceCount = cycles * patternPx.length + 1;
    if (length >= pieceCount && rawSum <= length * minPiece) break;
    cycles -= 1;
  }
  if (cycles < 1) return [{ start, length }];

  const raw = [];
  for (let c = 0; c < cycles; c++) raw.push(...patternPx);
  raw.push(firstOn);
  const rawSum = raw.reduce((sum, v) => sum + v, 0);

  const positions = [0];
  let acc = 0;
  for (let i = 0; i < raw.length; i++) {
    acc += raw[i];
    positions.push(i === raw.length - 1 ? length : Math.round((acc * length) / rawSum));
  }

  const spans = [];
  for (let i = 0; i < raw.length; i += 2) {
    const segStart = positions[i];
    const segEnd = positions[i + 1];
    if (segEnd > segStart) spans.push({ start: start + segStart, length: segEnd - segStart });
  }
  return spans.length ? spans : [{ start, length }];
}

/**
 * Computes per-table outer world-space bounds and canonical grid edge coordinates for all
 * visible axis-aligned table cell rects so adjacent cells map to identical integer pixels.
 */
export function tableGroupBoundsMap(objects) {
  const groups = new Map();
  for (const o of objects || []) {
    if (o.hidden || o.type !== 'rect' || !o.table_group) continue;
    const box = axisAlignedRectBox(o);
    if (!box) continue;
    let entry = groups.get(o.table_group);
    if (!entry) {
      entry = { left: box.left, top: box.top, right: box.right, bottom: box.bottom, xs: [], ys: [] };
      groups.set(o.table_group, entry);
    } else {
      entry.left = Math.min(entry.left, box.left);
      entry.top = Math.min(entry.top, box.top);
      entry.right = Math.max(entry.right, box.right);
      entry.bottom = Math.max(entry.bottom, box.bottom);
    }
    entry.xs.push(box.left, box.right);
    entry.ys.push(box.top, box.bottom);
  }
  for (const entry of groups.values()) {
    entry.xs = clusterAxisEdges(entry.xs);
    entry.ys = clusterAxisEdges(entry.ys);
    entry.left = entry.xs[0];
    entry.right = entry.xs.at(-1);
    entry.top = entry.ys[0];
    entry.bottom = entry.ys.at(-1);
  }
  return groups;
}

/**
 * Computes exact integer device-pixel bands for a single table cell's four borders using the
 * shared uniform-axis band distribution.
 */
export function tableCellPixelGeometry(object, tableBounds, { feedDpi = 360, headDpi = 360 } = {}) {
  const box = axisAlignedRectBox(object);
  if (!box || !tableBounds || !tableBounds.xs?.length || !tableBounds.ys?.length) return null;
  const scaleX = feedDpi / MM_PER_INCH;
  const scaleY = headDpi / MM_PER_INCH;
  const strokeMm = Math.max(0.05, Number(object.stroke_mm) || 0.2);
  const strokeX = Math.max(1, Math.round(strokeMm * scaleX));
  const strokeY = Math.max(1, Math.round(strokeMm * scaleY));

  const xBands = computeAxisBands(tableBounds.xs, scaleX, strokeX);
  const yBands = computeAxisBands(tableBounds.ys, scaleY, strokeY);
  const c0 = canonicalIndex(box.left, tableBounds.xs);
  const c1 = canonicalIndex(box.right, tableBounds.xs);
  const r0 = canonicalIndex(box.top, tableBounds.ys);
  const r1 = canonicalIndex(box.bottom, tableBounds.ys);

  const left = xBands[c0];
  const right = xBands[c1];
  const top = yBands[r0];
  const bottom = yBands[r1];
  if (!left || !right || !top || !bottom) return null;

  return {
    left, right, top, bottom, strokeX, strokeY,
    fillRect: { x: left.start, y: top.start, w: Math.max(0, right.end - left.start), h: Math.max(0, bottom.end - top.start) },
    bars: [
      { x: left.start, y: top.start, w: Math.max(strokeX, right.end - left.start), h: strokeY },
      { x: left.start, y: bottom.start, w: Math.max(strokeX, right.end - left.start), h: strokeY },
      { x: left.start, y: top.start, w: strokeX, h: Math.max(strokeY, bottom.end - top.start) },
      { x: right.start, y: top.start, w: strokeX, h: Math.max(strokeY, bottom.end - top.start) },
    ],
  };
}

/**
 * Computes complete unified whole-table grid geometry in integer device pixels.
 * Supports optional regional `borders` (`outer`, `inner_h`, `inner_v`, each with style incl. `none`
 * and independent width_mm) from `tableGroups`, and maps `inner_h`/`inner_v` automatically under
 * quarter-turn (±90°) portrait output rotation.
 * Returns null if any cell rect is non-axis-aligned, rounded, uses an unsupported style (e.g. double),
 * or mixes incompatible stroke widths/styles/colors across cells without regional borders.
 */
export function tableGridPixelGeometry(objects, tableId, { feedDpi = 360, headDpi = 360, tableGroups = null } = {}) {
  const rects = (objects || []).filter((o) => !o.hidden && o.type === 'rect' && o.table_group === tableId);
  if (!rects.length) return null;

  const tableSpec = Array.isArray(tableGroups) ? tableGroups.find((t) => t.id === tableId) || null : null;
  const hasRegionalBorders = Boolean(tableSpec?.borders && typeof tableSpec.borders === 'object');
  const first = rects[0];
  const style = first.line_style || 'solid';
  if (!hasRegionalBorders && !TABLE_LINE_STYLE_IDS.has(style)) return null;
  const fallbackStyle = TABLE_LINE_STYLE_IDS.has(style) ? style : 'solid';
  const strokeMm = Math.max(0.05, Number(first.stroke_mm) || 0.2);
  const strokeColor = first.stroke || '#000000';
  const firstQuarter = ((Math.round((Number(first.rotation) || 0) / 90) % 2) + 2) % 2 === 1;

  const boxes = [];
  const xsRaw = [];
  const ysRaw = [];
  for (const rect of rects) {
    const hasRadius = Number(rect.radius_mm || 0) > 0 || Number(rect.radius_y_mm || 0) > 0;
    if (hasRadius) return null;
    const rectColor = rect.stroke || '#000000';
    if (rectColor !== strokeColor) return null;
    if (!hasRegionalBorders) {
      const rectStyle = rect.line_style || 'solid';
      const rectStroke = Math.max(0.05, Number(rect.stroke_mm) || 0.2);
      if (rectStyle !== style || Math.abs(rectStroke - strokeMm) > 1e-6) return null;
    }
    const box = axisAlignedRectBox(rect);
    if (!box) return null;
    boxes.push({ rect, box });
    xsRaw.push(box.left, box.right);
    ysRaw.push(box.top, box.bottom);
  }

  const pickRegion = (key) => {
    const raw = hasRegionalBorders ? tableSpec.borders[key] : null;
    if (!raw || typeof raw !== 'object') return { style: fallbackStyle, width_mm: strokeMm };
    const rStyle = raw.style == null ? fallbackStyle : raw.style;
    if (rStyle !== 'none' && !TABLE_LINE_STYLE_IDS.has(rStyle)) return null;
    const w = raw.width_mm != null ? Number(raw.width_mm) : strokeMm;
    return { style: rStyle, width_mm: Number.isFinite(w) && w >= 0.05 ? w : strokeMm };
  };
  const outerSpec = pickRegion('outer');
  const innerHSpec = pickRegion('inner_h');
  const innerVSpec = pickRegion('inner_v');
  if (!outerSpec || !innerHSpec || !innerVSpec) return null;

  const xs = clusterAxisEdges(xsRaw);
  const ys = clusterAxisEdges(ysRaw);
  if (xs.length < 2 || ys.length < 2) return null;

  const cols = xs.length - 1;
  const rows = ys.length - 1;
  const scaleX = feedDpi / MM_PER_INCH;
  const scaleY = headDpi / MM_PER_INCH;
  // When rotated ±90° (e.g. portrait output), table row dividers run vertically and column dividers horizontally.
  const effOuter = outerSpec;
  const effInnerH = firstQuarter ? innerVSpec : innerHSpec;
  const effInnerV = firstQuarter ? innerHSpec : innerVSpec;
  const outerVisible = effOuter.style !== 'none';
  const innerHVisible = effInnerH.style !== 'none';
  const innerVVisible = effInnerV.style !== 'none';
  const outerStrokeX = outerVisible ? Math.max(1, Math.round(effOuter.width_mm * scaleX)) : 0;
  const outerStrokeY = outerVisible ? Math.max(1, Math.round(effOuter.width_mm * scaleY)) : 0;
  const innerHStrokeY = innerHVisible ? Math.max(1, Math.round(effInnerH.width_mm * scaleY)) : 0;
  const innerVStrokeX = innerVVisible ? Math.max(1, Math.round(effInnerV.width_mm * scaleX)) : 0;
  const isUniform = outerVisible && innerHVisible && innerVVisible
    && effOuter.style === effInnerH.style && effOuter.style === effInnerV.style
    && Math.abs(effOuter.width_mm - effInnerH.width_mm) <= 1e-6
    && Math.abs(effOuter.width_mm - effInnerV.width_mm) <= 1e-6;

  const xBands = isUniform
    ? computeAxisBands(xs, scaleX, outerStrokeX)
    : computeRegionalAxisBands(xs, scaleX, outerStrokeX, innerVStrokeX);
  const yBands = isUniform
    ? computeAxisBands(ys, scaleY, outerStrokeY)
    : computeRegionalAxisBands(ys, scaleY, outerStrokeY, innerHStrokeY);

  const horizPresent = Array.from({ length: rows + 1 }, () => Array(cols).fill(false));
  const vertPresent = Array.from({ length: cols + 1 }, () => Array(rows).fill(false));
  const cells = [];

  for (const { rect, box } of boxes) {
    const c0 = canonicalIndex(box.left, xs);
    const c1 = canonicalIndex(box.right, xs);
    const r0 = canonicalIndex(box.top, ys);
    const r1 = canonicalIndex(box.bottom, ys);
    if (c1 <= c0 || r1 <= r0) return null;
    for (let c = c0; c < c1; c++) {
      horizPresent[r0][c] = true;
      horizPresent[r1][c] = true;
    }
    for (let r = r0; r < r1; r++) {
      vertPresent[c0][r] = true;
      vertPresent[c1][r] = true;
    }
    const left = xBands[c0];
    const right = xBands[c1];
    const top = yBands[r0];
    const bottom = yBands[r1];
    cells.push({
      object: rect,
      c0, c1, r0, r1,
      left, right, top, bottom,
      fillRect: { x: left.start, y: top.start, w: Math.max(0, right.end - left.start), h: Math.max(0, bottom.end - top.start) },
    });
  }

  const minDpi = Math.min(feedDpi, headDpi);
  const outerHorizPatternPx = outerVisible ? quantizeDashPatternPx(effOuter.style, effOuter.width_mm, feedDpi, minDpi) : null;
  const outerVertPatternPx = outerVisible ? quantizeDashPatternPx(effOuter.style, effOuter.width_mm, headDpi, minDpi) : null;
  const innerHPatternPx = innerHVisible ? quantizeDashPatternPx(effInnerH.style, effInnerH.width_mm, feedDpi, minDpi) : null;
  const innerVPatternPx = innerVVisible ? quantizeDashPatternPx(effInnerV.style, effInnerV.width_mm, headDpi, minDpi) : null;

  const horizontalLines = [];
  for (let r = 0; r <= rows; r++) {
    const isOuter = r === 0 || r === rows;
    if (isOuter ? !outerVisible : !innerHVisible) continue;
    const thickness = isOuter ? outerStrokeY : innerHStrokeY;
    const patternPx = isOuter ? outerHorizPatternPx : innerHPatternPx;
    const lineStyle = isOuter ? effOuter.style : effInnerH.style;
    const region = isOuter ? 'outer' : (firstQuarter ? 'inner_v' : 'inner_h');
    let c = 0;
    while (c < cols) {
      if (!horizPresent[r][c]) { c += 1; continue; }
      const cStart = c;
      while (c < cols && horizPresent[r][c]) c += 1;
      const cEnd = c;
      const x0 = (isUniform || isOuter) ? xBands[cStart].start : (cStart === 0 && outerVisible ? xBands[0].end : xBands[cStart].start);
      const x1 = (isUniform || isOuter) ? xBands[cEnd].end : (cEnd === cols && outerVisible ? xBands[cols].start : xBands[cEnd].end);
      if (x1 <= x0) continue;
      const y = yBands[r].start;
      const len = isOuter ? Math.max(outerStrokeX || 1, x1 - x0) : (x1 - x0);
      const spans = buildDashedSpans(x0, len, patternPx);
      horizontalLines.push({
        rowIndex: r,
        colStart: cStart,
        colEnd: cEnd,
        region,
        style: lineStyle,
        x0,
        x1,
        y,
        thickness,
        bars: spans.map((s) => ({ x: s.start, y, w: s.length, h: thickness })),
      });
    }
  }

  const verticalLines = [];
  for (let c = 0; c <= cols; c++) {
    const isOuter = c === 0 || c === cols;
    if (isOuter ? !outerVisible : !innerVVisible) continue;
    const thickness = isOuter ? outerStrokeX : innerVStrokeX;
    const patternPx = isOuter ? outerVertPatternPx : innerVPatternPx;
    const lineStyle = isOuter ? effOuter.style : effInnerV.style;
    const region = isOuter ? 'outer' : (firstQuarter ? 'inner_h' : 'inner_v');
    let r = 0;
    while (r < rows) {
      if (!vertPresent[c][r]) { r += 1; continue; }
      const rStart = r;
      while (r < rows && vertPresent[c][r]) r += 1;
      const rEnd = r;
      const y0 = (isUniform || isOuter) ? yBands[rStart].start : (rStart === 0 && outerVisible ? yBands[0].end : yBands[rStart].start);
      const y1 = (isUniform || isOuter) ? yBands[rEnd].end : (rEnd === rows && outerVisible ? yBands[rows].start : yBands[rEnd].end);
      if (y1 <= y0) continue;
      const x = xBands[c].start;
      const len = isOuter ? Math.max(outerStrokeY || 1, y1 - y0) : (y1 - y0);
      const spans = buildDashedSpans(y0, len, patternPx);
      verticalLines.push({
        colIndex: c,
        rowStart: rStart,
        rowEnd: rEnd,
        region,
        style: lineStyle,
        x,
        y0,
        y1,
        thickness,
        bars: spans.map((s) => ({ x, y: s.start, w: thickness, h: s.length })),
      });
    }
  }

  const repWidth = outerVisible ? effOuter.width_mm : (innerHVisible ? effInnerH.width_mm : (innerVVisible ? effInnerV.width_mm : strokeMm));
  const repStyle = outerVisible ? effOuter.style : (innerHVisible ? effInnerH.style : (innerVVisible ? effInnerV.style : 'none'));
  return {
    tableId,
    style: repStyle,
    strokeMm: repWidth,
    strokeColor,
    borders: { outer: outerSpec, inner_h: innerHSpec, inner_v: innerVSpec },
    isUniform,
    quarterRotated: firstQuarter,
    feedDpi,
    headDpi,
    strokeX: outerStrokeX,
    strokeY: outerStrokeY,
    outerStrokeX,
    outerStrokeY,
    innerHStrokeY,
    innerVStrokeX,
    xs,
    ys,
    xBands,
    yBands,
    outerRect: {
      left: xBands[0].start,
      right: xBands[cols].end,
      top: yBands[0].start,
      bottom: yBands[rows].end,
    },
    horizPatternPx: outerHorizPatternPx,
    vertPatternPx: outerVertPatternPx,
    innerHPatternPx,
    innerVPatternPx,
    cells,
    horizontalLines,
    verticalLines,
  };
}

/** Builds unified grid geometry for every eligible table group in `objects`. */
export function tableGridGeometryMap(objects, { feedDpi = 360, headDpi = 360, tableGroups = null } = {}) {
  const tableIds = new Set();
  for (const o of objects || []) {
    if (!o.hidden && o.type === 'rect' && o.table_group) tableIds.add(o.table_group);
  }
  const map = new Map();
  for (const tableId of tableIds) {
    const geom = tableGridPixelGeometry(objects, tableId, { feedDpi, headDpi, tableGroups });
    if (geom) map.set(tableId, geom);
  }
  return map;
}

/**
 * Draws an entire table's cell fills and unified grid lines in a single pass so every border
 * segment is drawn strictly once with exact integer device-pixel alignment.
 */
export function drawTableGrid(ctx, grid, { effectiveFill, makeFillPattern } = {}) {
  if (!grid) return false;
  for (const cell of grid.cells) {
    const o = cell.object;
    const fillMode = effectiveFill ? effectiveFill(o) : (o.fill && o.fill !== 'none' ? 'solid' : 'none');
    if (fillMode === 'solid') {
      ctx.fillStyle = o.fill && o.fill !== 'none' ? o.fill : '#000000';
      ctx.fillRect(cell.fillRect.x, cell.fillRect.y, cell.fillRect.w, cell.fillRect.h);
    } else if (fillMode !== 'none' && makeFillPattern) {
      const fg = o.pattern_color || '#000000';
      const bg = o.pattern_bg ?? '#ffffff';
      const spacingPx = Math.max(4, Number(o.pattern_spacing_mm ?? 1.2) * (grid.headDpi / MM_PER_INCH));
      ctx.fillStyle = makeFillPattern(ctx, fillMode, fg, bg, spacingPx);
      ctx.fillRect(cell.fillRect.x, cell.fillRect.y, cell.fillRect.w, cell.fillRect.h);
    }
  }
  ctx.fillStyle = grid.strokeColor || '#000000';
  for (const line of grid.horizontalLines) {
    for (const bar of line.bars) ctx.fillRect(bar.x, bar.y, bar.w, bar.h);
  }
  for (const line of grid.verticalLines) {
    for (const bar of line.bars) ctx.fillRect(bar.x, bar.y, bar.w, bar.h);
  }
  return true;
}
