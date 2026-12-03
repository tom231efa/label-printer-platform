// Pure shape/line geometry, 1-bit monochrome fill patterns, endpoints and Canvas2D drawing.
// All geometry functions are DOM-free for deterministic Node unit testing.
//
// Supports Brother P-touch Editor & Epson Label Editor shape primitives:
// - Shapes: line, rect, rounded rect (independent horizontal/vertical radius_mm / radius_y_mm),
//   regular polygon/star (3–60 sides, 0–100% inner ratio), ellipse, and arc (pie / chord / open).
// - Stroke width 0.1–5.0 mm (legacy 0.05–10 mm kept valid), 6 line styles (solid / dash / dot /
//   dash_dot / dash_dot_dot / double), 5 endpoint markers (angle 1–80 deg, length 0.1–8.0 mm),
//   and 10 pure 1-bit monochrome fill patterns.

import {
  TABLE_LINE_STYLES,
  computeRegionalAxisBands,
  drawTableGrid,
  normalizeTableLineStyle,
  tableCellPixelGeometry,
  tableGridGeometryMap,
  tableGridPixelGeometry,
  tableGroupBoundsMap,
} from './editor-table-grid.js';

export {
  TABLE_LINE_STYLES,
  computeRegionalAxisBands,
  drawTableGrid,
  normalizeTableLineStyle,
  tableCellPixelGeometry,
  tableGridGeometryMap,
  tableGridPixelGeometry,
  tableGroupBoundsMap,
};

export const SHAPE_TYPES = new Set(['rect', 'ellipse', 'line', 'polygon', 'arc']);

export const LINE_STYLES = [
  { id: 'solid', label: '实线' },
  { id: 'dash', label: '虚线' },
  { id: 'dot', label: '点线' },
  { id: 'dash_dot', label: '点划线' },
  { id: 'dash_dot_dot', label: '双点划线' },
  { id: 'double', label: '双实线' },
];
export const LINE_STYLE_IDS = new Set(LINE_STYLES.map((s) => s.id));

export const LINE_ENDPOINTS = [
  { id: 'none', label: '无' },
  { id: 'arrow_filled', label: '实心箭头' },
  { id: 'arrow_open', label: '空心箭头' },
  { id: 'circle', label: '圆形端点' },
  { id: 'diamond', label: '菱形端点' },
  { id: 'square', label: '方形端点' },
];
const LINE_ENDPOINT_IDS = new Set(LINE_ENDPOINTS.map((e) => e.id));

export const FILL_PATTERNS = [
  { id: 'none', label: '无填充' },
  { id: 'solid', label: '纯色填充' },
  { id: 'horizontal', label: '横线图案' },
  { id: 'vertical', label: '竖线图案' },
  { id: 'diag_right', label: '右斜线图案' },
  { id: 'diag_left', label: '左斜线图案' },
  { id: 'cross', label: '网格图案' },
  { id: 'diag_cross', label: '斜网格图案' },
  { id: 'dots_light', label: '稀疏点状' },
  { id: 'dots_dense', label: '棋盘格' },
];
const FILL_PATTERN_IDS = new Set(FILL_PATTERNS.map((p) => p.id));

export const ARC_KINDS = [
  { id: 'pie', label: '扇形' },
  { id: 'chord', label: '弓形' },
  { id: 'open', label: '圆弧' },
];
const ARC_KIND_IDS = new Set(ARC_KINDS.map((k) => k.id));

export function effectiveFillPattern(object) {
  if (object?.type === 'line' || (object?.type === 'arc' && object?.arc_kind === 'open')) return 'none';
  if (FILL_PATTERN_IDS.has(object?.fill_pattern)) return object.fill_pattern;
  return object?.fill && object.fill !== 'none' ? 'solid' : 'none';
}

export function lineDashSegments(lineStyle = 'solid', strokePx = 1) {
  const s = Math.max(1, Number(strokePx) || 1);
  switch (lineStyle) {
    case 'dash': return { segments: [s * 4, s * 2.5], isDouble: false };
    case 'dot': return { segments: [s * 1.1, s * 2.2], isDouble: false };
    case 'dash_dot': return { segments: [s * 4.5, s * 2, s * 1.1, s * 2], isDouble: false };
    case 'dash_dot_dot': return { segments: [s * 4.5, s * 1.8, s * 1.1, s * 1.8, s * 1.1, s * 1.8], isDouble: false };
    case 'double': return { segments: [], isDouble: true };
    default: return { segments: [], isDouble: false };
  }
}

/**
 * Pure geometric description of a line endpoint marker at `(tipX, tipY)` pointing along unit vector `(dirX, dirY)`.
 * `angleDeg` (1–80 deg) is the half-opening angle of an arrow; `lengthPx` is marker length.
 */
export function endpointGeometry(capType, tipX, tipY, dirX, dirY, angleDeg = 30, lengthPx = 6) {
  if (!capType || capType === 'none') return { kind: 'none', trimPx: 0 };
  const angle = Math.max(1, Math.min(80, Number(angleDeg) || 30)) * Math.PI / 180;
  const len = Math.max(1, Number(lengthPx) || 6);
  const bx = tipX - dirX * len;
  const by = tipY - dirY * len;
  const perpX = -dirY;
  const perpY = dirX;
  const wing = len * Math.tan(angle);

  if (capType === 'arrow_filled' || capType === 'arrow_open') {
    const p1 = { x: tipX, y: tipY };
    const p2 = { x: bx + perpX * wing, y: by + perpY * wing };
    const p3 = { x: bx - perpX * wing, y: by - perpY * wing };
    return {
      kind: capType,
      points: [p1, p2, p3],
      trimPx: capType === 'arrow_filled' ? len * 0.8 : 0,
    };
  }
  if (capType === 'circle') {
    const r = len / 2;
    return {
      kind: 'circle',
      cx: tipX - dirX * r,
      cy: tipY - dirY * r,
      r,
      trimPx: r,
    };
  }
  if (capType === 'diamond') {
    const half = len / 2;
    const cx = tipX - dirX * half;
    const cy = tipY - dirY * half;
    const side = Math.max(1, half * Math.tan(Math.min(Math.PI / 3, angle)));
    return {
      kind: 'diamond',
      points: [
        { x: tipX, y: tipY },
        { x: cx + perpX * side, y: cy + perpY * side },
        { x: bx, y: by },
        { x: cx - perpX * side, y: cy - perpY * side },
      ],
      trimPx: half,
    };
  }
  if (capType === 'square') {
    const half = len / 2;
    const cx = tipX - dirX * half;
    const cy = tipY - dirY * half;
    return {
      kind: 'square',
      points: [
        { x: tipX + perpX * half, y: tipY + perpY * half },
        { x: tipX - perpX * half, y: tipY - perpY * half },
        { x: bx - perpX * half, y: by - perpY * half },
        { x: bx + perpX * half, y: by + perpY * half },
      ],
      trimPx: half,
    };
  }
  return { kind: 'none', trimPx: 0 };
}

/**
 * Generates ordered vertices for a regular polygon (3–60 sides) or star (0–100% inner ratio).
 */
export function polygonVertices(cx, cy, rx, ry, sides = 5, star = false, starRatioPct = 50) {
  const n = Math.max(3, Math.min(60, Math.round(Number(sides) || 5)));
  const ratio = Math.max(0, Math.min(100, Number(starRatioPct ?? 50))) / 100;
  const count = star ? n * 2 : n;
  const vertices = [];
  for (let i = 0; i < count; i++) {
    const angle = -Math.PI / 2 + (i * Math.PI * 2) / count;
    const factor = star && i % 2 === 1 ? ratio : 1;
    vertices.push({
      x: cx + Math.cos(angle) * rx * factor,
      y: cy + Math.sin(angle) * ry * factor,
    });
  }
  return vertices;
}

/**
 * Pure geometry for sector (pie), chord, or open arc shapes.
 */
export function arcGeometry(w, h, inset, arcKind = 'pie', startAngleDeg = 0, endAngleDeg = 270) {
  const kind = ARC_KIND_IDS.has(arcKind) ? arcKind : 'pie';
  const cx = w / 2;
  const cy = h / 2;
  const rx = Math.max(0.1, (w - inset * 2) / 2);
  const ry = Math.max(0.1, (h - inset * 2) / 2);
  const startRad = (Number(startAngleDeg ?? 0) - 90) * Math.PI / 180;
  let endDeg = Number(endAngleDeg ?? 270);
  if (Math.abs(endDeg - Number(startAngleDeg ?? 0)) < 1e-6) endDeg += 270;
  const endRad = (endDeg - 90) * Math.PI / 180;
  return { kind, cx, cy, rx, ry, startRad, endRad, closed: kind !== 'open' };
}

/**
 * Pure 1-bit monochrome pattern tile generator (no gray / no alpha anti-aliasing).
 * Each cell in `pixels` is either `fg` (`1`), `bg` (`0`), or transparent (`-1`).
 */
export function fillPatternTile(patternId, spacingPx = 8, hasOpaqueBg = true) {
  const size = Math.max(4, Math.min(64, Math.round(Number(spacingPx) || 8)));
  const stroke = Math.max(1, Math.round(size / 6));
  const bgVal = hasOpaqueBg ? 0 : -1;
  const pixels = new Int8Array(size * size).fill(bgVal);
  const set = (x, y) => {
    const wx = ((x % size) + size) % size;
    const wy = ((y % size) + size) % size;
    pixels[wy * size + wx] = 1;
  };
  if (patternId === 'horizontal') {
    for (let y = 0; y < stroke; y++) for (let x = 0; x < size; x++) set(x, y);
  } else if (patternId === 'vertical') {
    for (let y = 0; y < size; y++) for (let x = 0; x < stroke; x++) set(x, y);
  } else if (patternId === 'diag_right') {
    for (let y = 0; y < size; y++) {
      for (let t = 0; t < stroke; t++) set(size - 1 - y + t, y);
    }
  } else if (patternId === 'diag_left') {
    for (let y = 0; y < size; y++) {
      for (let t = 0; t < stroke; t++) set(y + t, y);
    }
  } else if (patternId === 'cross') {
    for (let y = 0; y < stroke; y++) for (let x = 0; x < size; x++) set(x, y);
    for (let y = 0; y < size; y++) for (let x = 0; x < stroke; x++) set(x, y);
  } else if (patternId === 'diag_cross') {
    for (let y = 0; y < size; y++) {
      for (let t = 0; t < stroke; t++) { set(y + t, y); set(size - 1 - y + t, y); }
    }
  } else if (patternId === 'dots_light') {
    const dot = Math.max(1, Math.round(size / 4));
    for (let dy = 0; dy < dot; dy++) for (let dx = 0; dx < dot; dx++) {
      set(dx, dy);
      set(Math.floor(size / 2) + dx, Math.floor(size / 2) + dy);
    }
  } else if (patternId === 'dots_dense') {
    const cell = Math.max(2, Math.round(size / 2));
    for (let y = 0; y < size; y++) {
      for (let x = 0; x < size; x++) {
        if ((Math.floor(x / Math.max(1, Math.floor(cell / 2))) + Math.floor(y / Math.max(1, Math.floor(cell / 2)))) % 2 === 0) {
          set(x, y);
        }
      }
    }
  }
  return { size, pixels };
}

/**
 * Draws a single axis-aligned solid table cell rect directly in device-pixel coordinates.
 * Kept for fallback and direct per-cell testing; renderDocument uses unified drawTableGrid.
 */
export function drawTableCellRect(ctx, object, tableBounds, { feedDpi = 360, headDpi = 360 } = {}) {
  const geom = tableCellPixelGeometry(object, tableBounds, { feedDpi, headDpi });
  if (!geom) return false;
  const style = LINE_STYLE_IDS.has(object.line_style) ? object.line_style : 'solid';
  const hasRadius = Number(object.radius_mm || 0) > 0 || Number(object.radius_y_mm || 0) > 0;
  if (style !== 'solid' || hasRadius) return false;

  const { fillRect, bars } = geom;
  const fillMode = effectiveFillPattern(object);
  if (fillMode === 'solid') {
    ctx.fillStyle = object.fill && object.fill !== 'none' ? object.fill : '#000000';
    ctx.fillRect(fillRect.x, fillRect.y, fillRect.w, fillRect.h);
  } else if (fillMode !== 'none') {
    const fg = object.pattern_color || '#000000';
    const bg = object.pattern_bg ?? '#ffffff';
    const spacingPx = Math.max(4, Number(object.pattern_spacing_mm ?? 1.2) * (headDpi / 25.4));
    ctx.fillStyle = makeCanvasFillPattern(ctx, fillMode, fg, bg, spacingPx);
    ctx.fillRect(fillRect.x, fillRect.y, fillRect.w, fillRect.h);
  }

  ctx.fillStyle = object.stroke || '#000000';
  for (const bar of bars) ctx.fillRect(bar.x, bar.y, bar.w, bar.h);
  return true;
}

export function makeCanvasFillPattern(ctx, patternId, fgColor, bgColor, spacingPx) {
  const opaqueBg = bgColor && bgColor !== 'transparent' && bgColor !== 'none';
  const tile = fillPatternTile(patternId, spacingPx, opaqueBg);
  if (typeof ctx.createPattern === 'function' && globalThis.document?.createElement) {
    const off = globalThis.document.createElement('canvas');
    off.width = tile.size;
    off.height = tile.size;
    const octx = off.getContext('2d');
    if (opaqueBg) { octx.fillStyle = bgColor; octx.fillRect(0, 0, tile.size, tile.size); }
    octx.fillStyle = fgColor;
    for (let y = 0; y < tile.size; y++) {
      for (let x = 0; x < tile.size; x++) {
        if (tile.pixels[y * tile.size + x] === 1) octx.fillRect(x, y, 1, 1);
      }
    }
    return ctx.createPattern(off, 'repeat');
  }
  return { __pattern: true, patternId, fgColor, bgColor: opaqueBg ? bgColor : 'transparent', tile };
}

function roundedRectPath(ctx, x, y, w, h, rx, ry) {
  const crx = Math.max(0, Math.min(rx, w / 2));
  const cry = Math.max(0, Math.min(ry, h / 2));
  if (crx <= 0 && cry <= 0) { ctx.rect(x, y, w, h); return; }
  if (Math.abs(crx - cry) < 1e-4 && typeof ctx.roundRect === 'function') {
    ctx.roundRect(x, y, w, h, crx);
    return;
  }
  ctx.moveTo(x + crx, y);
  ctx.lineTo(x + w - crx, y);
  ctx.ellipse(x + w - crx, y + cry, crx, cry, 0, -Math.PI / 2, 0);
  ctx.lineTo(x + w, y + h - cry);
  ctx.ellipse(x + w - crx, y + h - cry, crx, cry, 0, 0, Math.PI / 2);
  ctx.lineTo(x + crx, y + h);
  ctx.ellipse(x + crx, y + h - cry, crx, cry, 0, Math.PI / 2, Math.PI);
  ctx.lineTo(x, y + cry);
  ctx.ellipse(x + crx, y + cry, crx, cry, 0, Math.PI, Math.PI * 1.5);
  ctx.closePath();
}

function traceShapePath(ctx, object, w, h, inset, scale) {
  ctx.beginPath();
  if (object.type === 'rect') {
    const rx = Number(object.radius_mm || 0) * scale;
    const ry = object.radius_y_mm != null ? Number(object.radius_y_mm) * scale : rx;
    roundedRectPath(ctx, inset, inset, Math.max(0.1, w - inset * 2), Math.max(0.1, h - inset * 2), rx, ry);
  } else if (object.type === 'ellipse') {
    ctx.ellipse(w / 2, h / 2, Math.max(0.1, (w - inset * 2) / 2), Math.max(0.1, (h - inset * 2) / 2), 0, 0, Math.PI * 2);
  } else if (object.type === 'polygon') {
    const verts = polygonVertices(
      w / 2, h / 2, Math.max(0.1, (w - inset * 2) / 2), Math.max(0.1, (h - inset * 2) / 2),
      object.sides ?? 5, !!object.star, object.star_ratio ?? 50,
    );
    verts.forEach((v, i) => (i === 0 ? ctx.moveTo(v.x, v.y) : ctx.lineTo(v.x, v.y)));
    ctx.closePath();
  } else if (object.type === 'arc') {
    const g = arcGeometry(w, h, inset, object.arc_kind || 'pie', object.start_angle ?? 0, object.end_angle ?? 270);
    if (g.kind === 'pie') ctx.moveTo(g.cx, g.cy);
    ctx.ellipse(g.cx, g.cy, g.rx, g.ry, 0, g.startRad, g.endRad, false);
    if (g.closed) ctx.closePath();
  }
}

function drawCap(ctx, geom, strokeColor, strokePx) {
  if (!geom || geom.kind === 'none') return;
  ctx.save();
  ctx.setLineDash?.([]);
  ctx.fillStyle = strokeColor;
  ctx.strokeStyle = strokeColor;
  ctx.lineWidth = Math.max(1, strokePx);
  ctx.beginPath();
  if (geom.kind === 'circle') {
    ctx.arc(geom.cx, geom.cy, geom.r, 0, Math.PI * 2);
    ctx.fill();
  } else if (geom.kind === 'arrow_open') {
    ctx.moveTo(geom.points[1].x, geom.points[1].y);
    ctx.lineTo(geom.points[0].x, geom.points[0].y);
    ctx.lineTo(geom.points[2].x, geom.points[2].y);
    ctx.stroke();
  } else if (geom.points) {
    geom.points.forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
    ctx.closePath();
    ctx.fill();
  }
  ctx.restore();
}

export function drawShape(ctx, object, w, h, scale) {
  const stroke = Math.max(0.1, Number(object.stroke_mm) * scale || 1);
  const strokeColor = object.stroke || '#000000';
  const style = LINE_STYLE_IDS.has(object.line_style) ? object.line_style : 'solid';
  const dash = lineDashSegments(style, stroke);

  if (object.type === 'line') {
    const capAngle = Number(object.cap_angle ?? 30);
    const capLenPx = Math.max(stroke * 2, Number(object.cap_length_mm ?? 2.0) * scale);
    const startCap = endpointGeometry(object.line_start_cap || 'none', 0, h / 2, -1, 0, capAngle, capLenPx);
    const endCap = endpointGeometry(object.line_end_cap || 'none', w, h / 2, 1, 0, capAngle, capLenPx);
    const x1 = Math.min(w / 2, Math.max(stroke / 2, startCap.trimPx));
    const x2 = Math.max(w / 2, Math.min(w - stroke / 2, w - endCap.trimPx));
    ctx.strokeStyle = strokeColor;
    if (dash.isDouble) {
      const sub = Math.max(1, stroke * 0.42);
      const offset = Math.max(1, stroke * 0.65);
      ctx.lineWidth = sub;
      ctx.setLineDash?.([]);
      ctx.beginPath();
      ctx.moveTo(x1, h / 2 - offset); ctx.lineTo(x2, h / 2 - offset);
      ctx.moveTo(x1, h / 2 + offset); ctx.lineTo(x2, h / 2 + offset);
      ctx.stroke();
    } else {
      ctx.lineWidth = stroke;
      ctx.setLineDash?.(dash.segments);
      ctx.beginPath();
      ctx.moveTo(x1, h / 2); ctx.lineTo(x2, h / 2);
      ctx.stroke();
    }
    drawCap(ctx, startCap, strokeColor, stroke);
    drawCap(ctx, endCap, strokeColor, stroke);
    return;
  }

  const inset = dash.isDouble ? stroke * 1.15 : stroke / 2;
  const fillMode = effectiveFillPattern(object);
  traceShapePath(ctx, object, w, h, inset, scale);
  if (fillMode === 'solid') {
    ctx.fillStyle = object.fill && object.fill !== 'none' ? object.fill : '#000000';
    ctx.fill();
  } else if (fillMode !== 'none') {
    const fg = object.pattern_color || '#000000';
    const bg = object.pattern_bg ?? '#ffffff';
    const spacingPx = Math.max(4, Number(object.pattern_spacing_mm ?? 1.2) * scale);
    ctx.fillStyle = makeCanvasFillPattern(ctx, fillMode, fg, bg, spacingPx);
    ctx.fill();
  }

  ctx.strokeStyle = strokeColor;
  if (dash.isDouble) {
    const sub = Math.max(1, stroke * 0.42);
    ctx.lineWidth = sub;
    ctx.setLineDash?.([]);
    traceShapePath(ctx, object, w, h, sub / 2, scale);
    ctx.stroke();
    const innerInset = Math.min(Math.min(w, h) / 2 - 0.2, sub * 2.5);
    if (innerInset > sub) {
      traceShapePath(ctx, object, w, h, innerInset, scale);
      ctx.stroke();
    }
  } else {
    ctx.lineWidth = stroke;
    ctx.setLineDash?.(dash.segments);
    traceShapePath(ctx, object, w, h, inset, scale);
    ctx.stroke();
  }
}

export function validateShapeObject(o) {
  if (o.stroke_mm != null && (!Number.isFinite(Number(o.stroke_mm)) || Number(o.stroke_mm) < 0.05 || Number(o.stroke_mm) > 10)) {
    throw new Error('线宽须为 0.05–10 mm');
  }
  if (o.line_style != null && !LINE_STYLE_IDS.has(o.line_style)) {
    throw new Error('线条样式无效');
  }
  for (const capKey of ['line_start_cap', 'line_end_cap']) {
    if (o[capKey] != null && !LINE_ENDPOINT_IDS.has(o[capKey])) {
      throw new Error('端点样式无效');
    }
  }
  if (o.cap_angle != null && (!Number.isFinite(Number(o.cap_angle)) || Number(o.cap_angle) < 1 || Number(o.cap_angle) > 80)) {
    throw new Error('标记角度须为 1–80°');
  }
  if (o.cap_length_mm != null && (!Number.isFinite(Number(o.cap_length_mm)) || Number(o.cap_length_mm) < 0.1 || Number(o.cap_length_mm) > 8.0)) {
    throw new Error('标记长度须为 0.1–8.0 mm');
  }
  if (o.fill_pattern != null && !FILL_PATTERN_IDS.has(o.fill_pattern)) {
    throw new Error('填充图案无效');
  }
  if (o.pattern_spacing_mm != null && (!Number.isFinite(Number(o.pattern_spacing_mm)) || Number(o.pattern_spacing_mm) < 0.4 || Number(o.pattern_spacing_mm) > 20)) {
    throw new Error('图案间距须为 0.4–20 mm');
  }
  for (const rk of ['radius_mm', 'radius_y_mm']) {
    if (o[rk] != null && (!Number.isFinite(Number(o[rk])) || Number(o[rk]) < 0 || Number(o[rk]) > 200)) {
      throw new Error('圆角半径须为 0–200 mm');
    }
  }
  if (o.type === 'polygon') {
    if (o.sides != null && (!Number.isInteger(Number(o.sides)) || Number(o.sides) < 3 || Number(o.sides) > 60)) {
      throw new Error('边数须为 3–60 的整数');
    }
    if (o.star != null && typeof o.star !== 'boolean') throw new Error('星形设置无效');
    if (o.star_ratio != null && (!Number.isFinite(Number(o.star_ratio)) || Number(o.star_ratio) < 0 || Number(o.star_ratio) > 100)) {
      throw new Error('星形比率须为 0–100%');
    }
  }
  if (o.type === 'arc') {
    if (o.arc_kind != null && !ARC_KIND_IDS.has(o.arc_kind)) throw new Error('圆弧形态无效');
    for (const ak of ['start_angle', 'end_angle']) {
      if (o[ak] != null && (!Number.isFinite(Number(o[ak])) || Number(o[ak]) < -360 || Number(o[ak]) > 720)) {
        throw new Error('圆弧角度超出范围');
      }
    }
  }
}
