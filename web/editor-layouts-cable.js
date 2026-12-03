// Professional cable & low-voltage layout geometry builders.
// All generated elements are ordinary editable objects (`text`, `line`, `rect`) in true millimetres,
// constrained strictly inside the active document/device content box without touching canvas rendering.
import { clone, createObject } from './editor-model.js';
import { contentBox, defaultMarginsForDevice, deviceMarginSpec, documentOrientation } from './editor-page.js';
import {
  BROTHER_AWG_PRESETS, BROTHER_CABLE_PRESETS, EPSON_WIRE_PRESETS, FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS, PANEL_SEPARATORS, PUNCHDOWN_BLOCK_TYPES, PUNCHDOWN_SEQUENCES,
  SELF_LAMINATING_PRESETS, TEXT_DIRECTIONS, WIRE_GAUGE_PRESETS,
  findSelfLamPreset, findTubePreset, findWirePreset,
} from './label-style-params.js';

export {
  BROTHER_AWG_PRESETS, BROTHER_CABLE_PRESETS, EPSON_WIRE_PRESETS, FLAG_LAYOUTS,
  HEAT_SHRINK_PRESETS, PANEL_SEPARATORS, PUNCHDOWN_BLOCK_TYPES, PUNCHDOWN_SEQUENCES,
  SELF_LAMINATING_PRESETS, TEXT_DIRECTIONS, WIRE_GAUGE_PRESETS,
  findSelfLamPreset, findTubePreset, findWirePreset,
};

const round2 = (v) => Math.round(v * 100) / 100;

// Brother FLe 21x45 mm pre-cut flag official 360 dpi geometry:
// 45x21 mm flag folded horizontally across the 21 mm width into two 45x10.5 mm faces,
// printable area 35.00x17.92 mm (496x254 dots) + 70-dot (4.94 mm) fixed feed margin per end
// = 44.87 mm total canvas length, plus an independent 7x40 mm non-printable wrap tail.
// Future shape-contract integration: read fold axis, printable area, and wrap-tail dims from PrintProfile.
const FLE_DIECUT_FLAG = Object.freeze({
  physicalWidthMm: 45,
  physicalHeightMm: 21,
  printableWidthMm: 35,
  printableHeightMm: 17.92,
  feedMarginMm: 4.94,
  canvasWidthMm: 44.87,
  canvasHeightMm: 17.92,
  wrapTailWidthMm: 40,
  wrapTailHeightMm: 7,
});

/** Parses optional comma/space-separated non-uniform block multipliers (1.0–9.5 in 0.5 steps). */
export function parseBlockRatios(raw, count) {
  if (!raw || (Array.isArray(raw) && !raw.length)) return Array(count).fill(1);
  const parts = Array.isArray(raw) ? raw : String(raw).split(/[\s,，;；]+/).filter(Boolean);
  if (!parts.length) return Array(count).fill(1);
  const out = [];
  for (let i = 0; i < count; i += 1) {
    const val = i < parts.length ? Number(parts[i]) : 1;
    if (!Number.isFinite(val) || val < 1 || val > 9.5) throw new Error('模块倍率须为 1.0–9.5');
    out.push(Math.round(val * 2) / 2);
  }
  return out;
}

export function orientGeneratedLayoutToPortrait(doc) {
  const oldW = doc.width_mm, oldH = doc.height_mm;
  doc.width_mm = oldH; doc.height_mm = oldW; doc.orientation = 'portrait';
  const nextObjects = [];
  for (const o of doc.objects) {
    const cx = o.x_mm + o.width_mm / 2, cy = o.y_mm + o.height_mm / 2;
    const ncx = oldH - cy, ncy = cx;
    const rot = ((Number(o.rotation) || 0) % 360 + 360) % 360;
    if (o.type === 'rect' && (rot === 0 || rot === 180)) {
      const w = o.width_mm, h = o.height_mm;
      o.width_mm = h; o.height_mm = w;
      o.x_mm = ncx - o.width_mm / 2; o.y_mm = ncy - o.height_mm / 2;
      o.rotation = 0;
      nextObjects.push(o);
    } else if (o.type === 'line' && (rot === 90 || rot === 270)) {
      o.x_mm = ncx - o.width_mm / 2; o.y_mm = ncy - o.height_mm / 2;
      o.rotation = 0;
      nextObjects.push(o);
    } else if (o.type === 'line' && (rot === 0 || rot === 180)) {
      const totalLen = o.width_mm;
      const maxHalf = Math.min(ncx, doc.width_mm - ncx);
      const maxSeg = maxHalf >= 0.3 ? Math.max(0.4, maxHalf * 2 - 0.04) : totalLen;
      const count = Math.max(1, Math.min(16, Math.ceil(totalLen / maxSeg)));
      const segLen = totalLen / count;
      const topY = ncy - totalLen / 2;
      for (let i = 0; i < count; i += 1) {
        const segCy = topY + (i + 0.5) * segLen;
        nextObjects.push(createObject('line', doc, {
          stroke: o.stroke, fill: o.fill, stroke_mm: o.stroke_mm, line_style: o.line_style,
          x_mm: Math.max(0, Math.min(doc.width_mm - segLen, ncx - segLen / 2)),
          y_mm: Math.max(0, segCy - o.height_mm / 2),
          width_mm: segLen, height_mm: o.height_mm, rotation: 90,
        }));
      }
    } else {
      o.x_mm = ncx - o.width_mm / 2; o.y_mm = ncy - o.height_mm / 2;
      o.rotation = (Number(o.rotation) || 0) + 90;
      nextObjects.push(o);
    }
  }
  doc.objects = nextObjects;
  for (const r of doc.guide_regions) {
    const rx = r.x_mm, ry = r.y_mm, rw = r.width_mm, rh = r.height_mm;
    r.x_mm = oldH - ry - rh; r.y_mm = rx; r.width_mm = rh; r.height_mm = rw;
  }
}

/** Clamps explicit `margins_mm` proportionally when a new layout paper size is smaller than existing margins. */
export function sanitizeLayoutMargins(doc) {
  if (!doc?.margins_mm || typeof doc.margins_mm !== 'object') return;
  const m = doc.margins_mm;
  const clampPair = (aKey, bKey, axisLen) => {
    const sum = (Number(m[aKey]) || 0) + (Number(m[bKey]) || 0);
    const minClear = Math.min(1, axisLen * 0.5);
    const maxSum = Math.max(0, axisLen - minClear);
    if (sum > maxSum + 1e-6) {
      if (sum <= 0 || maxSum <= 0) { m[aKey] = 0; m[bKey] = 0; }
      else {
        const ratio = maxSum / sum;
        m[aKey] = Math.floor(m[aKey] * ratio * 1000) / 1000;
        m[bKey] = Math.floor(m[bKey] * ratio * 1000) / 1000;
      }
    }
  };
  clampPair('left', 'right', doc.width_mm);
  clampPair('top', 'bottom', doc.height_mm);
}

/** Computes the inside-margin content box intersecting document margins and active device margins. */
export function layoutContentBox(doc, context = null) {
  const plain = contentBox(doc);
  const dev = (context?.capabilities || context?.profile)
    ? contentBox(doc, context.capabilities, context.profile)
    : null;
  if (!dev) {
    return plain.width_mm >= 0.5 && plain.height_mm >= 0.5
      ? plain
      : { x_mm: 0, y_mm: 0, width_mm: Math.max(0.5, doc.width_mm), height_mm: Math.max(0.5, doc.height_mm) };
  }
  const left = Math.max(plain.x_mm, dev.x_mm);
  const top = Math.max(plain.y_mm, dev.y_mm);
  const right = Math.min(plain.x_mm + plain.width_mm, dev.x_mm + dev.width_mm);
  const bottom = Math.min(plain.y_mm + plain.height_mm, dev.y_mm + dev.height_mm);
  if (right - left >= 0.5 && bottom - top >= 0.5) {
    return { x_mm: left, y_mm: top, width_mm: right - left, height_mm: bottom - top };
  }
  return dev.width_mm >= 0.5 && dev.height_mm >= 0.5
    ? dev
    : { x_mm: 0, y_mm: 0, width_mm: Math.max(0.5, doc.width_mm), height_mm: Math.max(0.5, doc.height_mm) };
}

/** Places a text object inside target rect `(tx, ty, tw, th)`, keeping rotated AABB & unrotated coords inside paper. */
function pushOrientedText(doc, tx, ty, tw, th, content, fontSize, direction = 'horizontal', extra = {}) {
  const safeW = Math.max(0.2, tw), safeH = Math.max(0.2, th);
  if (direction === 'vertical1') {
    doc.objects.push(createObject('text', doc, {
      x_mm: tx, y_mm: ty, width_mm: safeW, height_mm: safeH,
      text: content, font_size_mm: Math.max(0.5, fontSize),
      align: 'center', valign: 'middle', vertical: true, rotation: 0, ...extra,
    }));
    return;
  }
  if (direction === 'vertical2' || direction === 'vertical') {
    const cx = tx + safeW / 2, cy = ty + safeH / 2;
    const maxW = Math.max(0.2, Math.min(safeH, 2 * cx, 2 * (doc.width_mm - cx)));
    const maxH = Math.max(0.2, Math.min(safeW, 2 * cy, 2 * (doc.height_mm - cy)));
    const angle = direction === 'vertical' ? 270 : 90;
    doc.objects.push(createObject('text', doc, {
      x_mm: cx - maxW / 2, y_mm: cy - maxH / 2, width_mm: maxW, height_mm: maxH,
      text: content, font_size_mm: Math.max(0.5, Math.min(fontSize, maxH / 1.4)),
      align: 'center', valign: 'middle', rotation: angle, ...extra,
    }));
    return;
  }
  doc.objects.push(createObject('text', doc, {
    x_mm: tx, y_mm: ty, width_mm: safeW, height_mm: safeH,
    text: content, font_size_mm: Math.max(0.5, fontSize),
    align: 'center', valign: 'middle', rotation: 0, ...extra,
  }));
}

function pushVerticalLine(doc, x, y0, y1, strokeMm, lineStyle = 'solid') {
  const totalH = Math.max(0.2, y1 - y0);
  const t = Math.max(0.2, strokeMm);
  // Editor `line` objects draw horizontally inside `(width_mm, height_mm)` and rotate 90° for vertical.
  // Split into segments whenever full length would push unrotated `x_mm` outside `[0, doc.width_mm]`.
  const maxHalf = Math.min(x, doc.width_mm - x);
  const maxSeg = maxHalf >= 0.3 ? Math.max(0.4, maxHalf * 2 - 0.04) : totalH;
  const count = Math.max(1, Math.min(12, Math.ceil(totalH / maxSeg)));
  const segH = totalH / count;
  for (let i = 0; i < count; i += 1) {
    const sy0 = y0 + i * segH;
    const cy = sy0 + segH / 2;
    const clampedX = Math.max(0, Math.min(doc.width_mm - segH, x - segH / 2));
    doc.objects.push(createObject('line', doc, {
      x_mm: clampedX, y_mm: Math.max(0, cy - t / 2),
      width_mm: segH, height_mm: t, rotation: 90,
      stroke_mm: strokeMm, line_style: lineStyle,
    }));
  }
}

function pushHorizontalLine(doc, x0, x1, y, strokeMm, lineStyle = 'solid') {
  const w = Math.max(0.2, x1 - x0);
  const t = Math.max(0.2, strokeMm);
  doc.objects.push(createObject('line', doc, {
    x_mm: x0, y_mm: Math.max(0, y - t / 2),
    width_mm: w, height_mm: t, rotation: 0,
    stroke_mm: strokeMm, line_style: lineStyle,
  }));
}

function computePanelSegments(count, pitch, ratios, gap1Every, gap1Mm, gap2Every, gap2Mm) {
  const segments = [];
  let cursor = 0;
  const cycle = gap1Every > 0 && gap2Every > 0 ? gap1Every + gap2Every : 0;
  for (let i = 0; i < count; i += 1) {
    const width = pitch * (ratios[i] ?? 1);
    segments.push({ index: i, start: cursor, end: cursor + width, width });
    cursor += width;
    if (i < count - 1) {
      let gap = 0;
      if (cycle > 0) {
        const pos = (i + 1) % cycle;
        if (pos === gap1Every) gap = gap1Mm;
        else if (pos === 0) gap = gap2Mm;
      } else if (gap1Every > 0 && gap1Mm > 0 && (i + 1) % gap1Every === 0) {
        gap = gap1Mm;
      }
      cursor += gap;
    }
  }
  return { segments, totalWidth: cursor };
}

function drawPanelSeparator(doc, style, x, y0, y1) {
  const h = y1 - y0;
  if (style === 'none' || h <= 0.2) return;
  if (style === 'tic') {
    const tick = Math.min(2.2, Math.max(0.5, h * 0.22));
    pushVerticalLine(doc, x, y0, y0 + tick, 0.25, 'solid');
    pushVerticalLine(doc, x, y1 - tick, y1, 0.25, 'solid');
  } else if (style === 'dash') {
    pushVerticalLine(doc, x, y0, y1, 0.25, 'dash');
  } else if (style === 'bold') {
    pushVerticalLine(doc, x, y0, y1, 0.8, 'solid');
  } else if (style === 'line') {
    pushVerticalLine(doc, x, y0, y1, 0.25, 'solid');
  }
}

function buildPanelStyle(doc, box, type, params) {
  const { text, count, pitch, separator, reverse, textDirection, ratios, gap1Every, gap1Mm, gap2Every, gap2Mm } = params;
  const { segments, totalWidth } = computePanelSegments(count, pitch, ratios, gap1Every, gap1Mm, gap2Every, gap2Mm);
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm, bx2 = bx + bw, by2 = by + bh;
  const scaleToBox = (val) => bx + (val / Math.max(0.001, totalWidth)) * bw;
  const usePhysical = segments.length > 0 && segments[0].end > bx + 0.5 && segments[segments.length - 1].start < bx2 - 0.5;
  const insetY = Math.min(0.2, Math.max(0, (bh - 0.5) / 4));
  const sepStyle = PANEL_SEPARATORS.some((s) => s.id === separator) ? separator : 'frame';

  for (let i = 0; i < segments.length; i += 1) {
    const seg = segments[i];
    const bayL = usePhysical ? Math.max(seg.start, bx) : scaleToBox(seg.start);
    const bayR = usePhysical ? Math.min(seg.end, bx2) : scaleToBox(seg.end);
    const bayW = Math.max(0.4, bayR - bayL);
    const insetX = Math.min(0.2, Math.max(0, (bayW - 0.4) / 4));

    if (sepStyle === 'frame') {
      doc.objects.push(createObject('rect', doc, {
        x_mm: bayL + insetX, y_mm: by + insetY,
        width_mm: Math.max(0.2, bayW - insetX * 2), height_mm: Math.max(0.2, bh - insetY * 2),
        stroke_mm: 0.25, line_style: 'solid', fill: 'none',
      }));
    } else if (i > 0) {
      const prevEnd = usePhysical ? Math.min(segments[i - 1].end, bx2) : scaleToBox(segments[i - 1].end);
      const sepX = Math.max(bx + 0.1, Math.min(bx2 - 0.1, (prevEnd + bayL) / 2));
      drawPanelSeparator(doc, sepStyle, sepX, by + insetY, by2 - insetY);
    }

    const portNum = reverse ? (count - i) : (i + 1);
    const padX = Math.min(0.4, Math.max(0, (bayW - 0.4) / 4));
    const tw = Math.max(0.2, bayW - padX * 2);
    const th = Math.min(textDirection === 'horizontal' ? 6 : bh - insetY * 2, Math.max(0.4, bh - insetY * 2));
    const ty = by + (bh - th) / 2;
    const label = `${text}\n${String(portNum).padStart(2, '0')}`;
    const fSize = textDirection === 'horizontal'
      ? Math.min(2.4, tw / 4, th / 2.6)
      : Math.min(2.4, tw / 2.6, th / 4);
    pushOrientedText(doc, bayL + padX, ty, tw, th, label, fSize, textDirection, { name: `单元 ${portNum}` });
  }
}

function buildPunchDownStyle(doc, box, params) {
  const { text, blockType, sequenceType, startValue, startValue2 } = params;
  const spec = PUNCHDOWN_BLOCK_TYPES.find((item) => item.id === blockType) || PUNCHDOWN_BLOCK_TYPES[0];
  const groups = spec.pairs > 0 ? Math.floor(25 / spec.pairs) : 1;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm;
  const rowH = bh / 2;
  const colW = bw / groups;
  const insetX = Math.min(0.2, Math.max(0, (colW - 0.4) / 4));
  const insetY = Math.min(0.2, Math.max(0, (rowH - 0.4) / 4));

  pushHorizontalLine(doc, bx, bx + bw, by + rowH, 0.25, 'solid');
  for (let c = 1; c < groups; c += 1) {
    pushVerticalLine(doc, bx + c * colW, by, by + bh, 0.25, 'solid');
  }

  for (let row = 0; row < 2; row += 1) {
    const ry = by + row * rowH;
    for (let col = 0; col < groups; col += 1) {
      const cx0 = bx + col * colW + insetX;
      const cw = Math.max(0.3, colW - insetX * 2);
      const ch = Math.max(0.3, rowH - insetY * 2);
      const cy0 = ry + insetY;
      const fSize = Math.max(0.5, Math.min(2.4, ch / 1.45, cw / 2.4));

      if (sequenceType === 'backbone' && spec.pairs > 0) {
        const base = row === 0
          ? startValue + col * spec.pairs
          : (startValue2 != null ? startValue2 : startValue + groups * spec.pairs) + col * spec.pairs;
        const firstNum = String(base);
        const lastNum = String(base + spec.pairs - 1);
        const halfW = Math.max(0.25, cw / 2 - 0.1);
        const bf = Math.max(0.5, Math.min(2.2, ch / 1.45, halfW / 1.8));
        doc.objects.push(createObject('text', doc, {
          x_mm: cx0, y_mm: cy0, width_mm: halfW, height_mm: ch,
          text: firstNum, font_size_mm: bf, align: 'left', valign: 'middle',
          name: `排${row + 1}组${col + 1}起`,
        }));
        doc.objects.push(createObject('text', doc, {
          x_mm: cx0 + cw - halfW, y_mm: cy0, width_mm: halfW, height_mm: ch,
          text: lastNum, font_size_mm: bf, align: 'right', valign: 'middle',
          name: `排${row + 1}组${col + 1}止`,
        }));
      } else {
        let cellText = '';
        if (sequenceType === 'horizontal') {
          const rowStart = row === 0 ? startValue : (startValue2 != null ? startValue2 : startValue + groups);
          cellText = String(rowStart + col);
        } else {
          cellText = spec.pairs === 0 ? text : `${text} ${row * groups + col + 1}`;
        }
        doc.objects.push(createObject('text', doc, {
          x_mm: cx0, y_mm: cy0, width_mm: cw, height_mm: ch,
          text: cellText, font_size_mm: fSize, align: 'center', valign: 'middle',
          name: `排${row + 1}格${col + 1}`,
        }));
      }
    }
  }
}

function buildWrapStyle(doc, box, params) {
  const { text, wrapLen, overlap, wrapRepeat, repeatCount, wrapOrientation } = params;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm, bx2 = bx + bw;
  const tx0 = bx;
  const tx1 = Math.min(wrapLen, bx2) > tx0 + 0.5 ? Math.min(wrapLen, bx2) : bx2;
  const padX = Math.min(0.5, Math.max(0, (tx1 - tx0 - 1) / 4));
  const tw = Math.max(0.5, tx1 - tx0 - padX * 2);
  const rows = wrapRepeat ? Math.max(2, Math.min(8, repeatCount)) : 1;

  if (wrapOrientation === 'vertical') {
    const colW = Math.max(0.5, tw / rows);
    const fontSize = Math.max(0.5, Math.min(3, colW / 1.4));
    for (let i = 0; i < rows; i += 1) {
      pushOrientedText(doc, tx0 + padX + i * colW, by, colW, bh, text, fontSize, 'vertical', { name: `缠绕文字 ${i + 1}` });
    }
  } else {
    const rowH = Math.max(0.5, bh / rows);
    const fontSize = Math.max(0.5, Math.min(3.2, rowH / 1.35));
    for (let i = 0; i < rows; i += 1) {
      pushOrientedText(doc, tx0 + padX, by + i * rowH, tw, rowH, text, fontSize, 'horizontal', { name: `缠绕文字 ${i + 1}` });
    }
  }
  if (overlap > 0 && wrapLen < doc.width_mm) {
    doc.guide_regions.push({ x_mm: wrapLen, y_mm: 0, width_mm: doc.width_mm - wrapLen, height_mm: doc.height_mm, name: '搭接区' });
  }
}

function buildFlagStyle(doc, box, params) {
  const { text, textB, flagLength, flagWrap, flagLayout, flagSeparator } = params;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm, bx2 = bx + bw, by2 = by + bh;
  const l0 = bx;
  const l1 = Math.min(flagLength, bx2) > l0 + 0.5 ? Math.min(flagLength, bx2) : bx + bw * 0.4;
  const r0 = Math.max(flagLength + flagWrap, bx) < bx2 - 0.5 ? Math.max(flagLength + flagWrap, bx) : bx + bw * 0.6;
  const r1 = bx2;
  const lPad = Math.min(0.5, Math.max(0, (l1 - l0 - 1) / 4));
  const rPad = Math.min(0.5, Math.max(0, (r1 - r0 - 1) / 4));
  const th = Math.min(6, bh);
  const ty = by + (bh - th) / 2;
  const fontSize = Math.max(0.5, Math.min(3, th / 1.4));

  const rightText = (flagLayout === 'ab' || flagLayout === 'ab_invert') ? (textB || `${text}-B`) : text;
  const rightRot = (flagLayout === 'aa_invert' || flagLayout === 'ab_invert') ? 180 : 0;

  doc.objects.push(createObject('text', doc, {
    x_mm: l0 + lPad, y_mm: ty, width_mm: Math.max(0.4, l1 - l0 - lPad * 2), height_mm: th,
    text, font_size_mm: fontSize, align: 'center', valign: 'middle', rotation: 0, name: '左旗帜面',
  }));
  doc.objects.push(createObject('text', doc, {
    x_mm: r0 + rPad, y_mm: ty, width_mm: Math.max(0.4, r1 - r0 - rPad * 2), height_mm: th,
    text: rightText, font_size_mm: fontSize, align: 'center', valign: 'middle', rotation: rightRot, name: '右旗帜面',
  }));

  if (flagSeparator && flagSeparator !== 'none') {
    const insetY = Math.min(0.3, Math.max(0, (bh - 0.6) / 4));
    if (l1 > bx + 0.2 && l1 < bx2 - 0.2) drawPanelSeparator(doc, flagSeparator, l1, by + insetY, by2 - insetY);
    if (r0 > l1 + 0.2 && r0 < bx2 - 0.2) drawPanelSeparator(doc, flagSeparator, r0, by + insetY, by2 - insetY);
  }
  if (flagWrap > 0) {
    doc.guide_regions.push({ x_mm: flagLength, y_mm: 0, width_mm: flagWrap, height_mm: doc.height_mm, name: '中间绕线区' });
  }
}

/**
 * Builds Brother FLe 21x45 mm pre-cut flag layout:
 * folds horizontally along y = height / 2 (top front face + bottom back face, optional 180 deg invert)
 * inside the 35x17.92 mm printable area, with an independent 7x40 mm non-printable wrap tail guide.
 */
function buildDiecutFlagStyle(doc, box, params) {
  const { text, textB, flagLayout, flagSeparator } = params;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm;
  const foldY = by + bh / 2;
  const padX = Math.min(0.8, Math.max(0, (bw - 2) / 8));
  const padY = Math.min(0.35, Math.max(0, (bh / 2 - 1) / 6));
  const sepGap = flagSeparator && flagSeparator !== 'none' ? Math.min(0.45, Math.max(0.2, bh * 0.03)) : 0.15;
  const tw = Math.max(0.4, bw - padX * 2);
  const topH = Math.max(0.5, bh / 2 - padY - sepGap);
  const botY = foldY + sepGap;
  const botH = Math.max(0.5, by + bh - botY - padY);
  const fontSize = Math.max(0.5, Math.min(3.6, Math.min(topH, botH) / 1.45));

  const backText = (flagLayout === 'ab' || flagLayout === 'ab_invert') ? (textB || `${text}-B`) : text;
  const backRot = (flagLayout === 'aa_invert' || flagLayout === 'ab_invert') ? 180 : 0;

  doc.objects.push(createObject('text', doc, {
    x_mm: round2(bx + padX), y_mm: round2(by + padY), width_mm: round2(tw), height_mm: round2(topH),
    text, font_size_mm: round2(fontSize), align: 'center', valign: 'middle', rotation: 0, name: '正面旗帜',
  }));
  doc.objects.push(createObject('text', doc, {
    x_mm: round2(bx + padX), y_mm: round2(botY), width_mm: round2(tw), height_mm: round2(botH),
    text: backText, font_size_mm: round2(fontSize), align: 'center', valign: 'middle', rotation: backRot, name: '背面旗帜',
  }));

  if (flagSeparator && flagSeparator !== 'none' && tw > 0.6) {
    const x0 = bx + padX;
    const x1 = bx + bw - padX;
    if (flagSeparator === 'tic') {
      const tick = Math.min(2.5, tw * 0.14);
      pushHorizontalLine(doc, x0, x0 + tick, foldY, 0.25, 'solid');
      pushHorizontalLine(doc, x1 - tick, x1, foldY, 0.25, 'solid');
    } else if (flagSeparator === 'dash') {
      pushHorizontalLine(doc, x0, x1, foldY, 0.25, 'dash');
    } else if (flagSeparator === 'line') {
      pushHorizontalLine(doc, x0, x1, foldY, 0.25, 'solid');
    }
  }

  doc.guide_regions.push({
    x_mm: round2(bx),
    y_mm: round2(Math.max(0, foldY - 0.15)),
    width_mm: round2(Math.max(0.2, bw)),
    height_mm: 0.3,
    name: '水平折痕',
  });
  const tailH = round2(Math.min(FLE_DIECUT_FLAG.wrapTailHeightMm, Math.max(1, doc.height_mm)));
  doc.guide_regions.push({
    x_mm: round2(doc.width_mm),
    y_mm: round2(Math.max(0, (doc.height_mm - tailH) / 2)),
    width_mm: FLE_DIECUT_FLAG.wrapTailWidthMm,
    height_mm: tailH,
    name: '非打印绕线尾',
  });
}

function buildSelfLaminatingStyle(doc, box, params) {
  const { text, printableRatio, wrapRepeat } = params;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm, by2 = by + bh;
  const area = doc.height_mm * printableRatio / 100;
  const ty0 = by;
  const ty1 = Math.min(area, by2) > ty0 + 0.5 ? Math.min(area, by2) : by2;
  const padX = Math.min(0.5, Math.max(0, (bw - 1) / 4));
  const padY = Math.min(0.4, Math.max(0, (ty1 - ty0 - 0.8) / 4));
  const tw = Math.max(0.5, bw - padX * 2);
  const availH = Math.max(0.5, ty1 - ty0 - padY * 2);
  const rows = wrapRepeat && availH >= 3 ? 2 : 1;
  const rowH = availH / rows;
  const fSize = Math.max(0.5, Math.min(3, rowH / 1.35));
  for (let i = 0; i < rows; i += 1) {
    doc.objects.push(createObject('text', doc, {
      x_mm: bx + padX, y_mm: ty0 + padY + i * rowH, width_mm: tw, height_mm: rowH,
      text, font_size_mm: fSize, align: 'center', valign: 'middle', name: `可打印区 ${i + 1}`,
    }));
  }
  if (area < doc.height_mm) {
    doc.guide_regions.push({ x_mm: 0, y_mm: area, width_mm: doc.width_mm, height_mm: doc.height_mm - area, name: '透明覆膜区' });
  }
}

function buildHeatShrinkStyle(doc, box, params) {
  const { text, tubeAutoLength } = params;
  const bx = box.x_mm, by = box.y_mm, bw = box.width_mm, bh = box.height_mm;
  const padX = Math.min(1, Math.max(0, (bw - 1) / 4));
  const padY = Math.min(0.5, Math.max(0, (bh - 1) / 4));
  const tw = Math.max(0.5, bw - padX * 2);
  const th = Math.max(0.5, bh - padY * 2);
  doc.length_mode = tubeAutoLength ? 'auto' : 'fixed';
  doc.objects.push(createObject('text', doc, {
    x_mm: bx + padX, y_mm: by + padY, width_mm: tw, height_mm: th,
    text, font_size_mm: Math.max(0.5, Math.min(4, th / 1.4)),
    align: 'center', valign: 'middle',
    ...(tubeAutoLength ? { text_box_mode: 'auto_length' } : {}),
    name: '套管标识',
  }));
}

/**
 * Generates an editable cable/low-voltage label document with complete Brother & Epson parameters.
 * Returns `null` when `type.layout` is not a cable/low-voltage layout.
 */
export function cableLayout(document, type, rawOptions = {}) {
  if (!type || !['panel', 'terminal', 'wrap', 'flag', 'self_laminating', 'heat_shrink'].includes(type.layout)) {
    return null;
  }
  const opts = rawOptions || {};
  const text = opts.text || '标签文字';
  const context = opts.context || null;
  const wasPortrait = documentOrientation(document) === 'portrait';
  const doc = clone(document);
  doc.orientation = 'landscape';
  doc.length_mode = 'fixed';
  doc.width_mm = type.width_mm;
  doc.height_mm = type.height_mm;
  doc.type_id = type.id;
  doc.objects = [];
  doc.table_groups = [];
  doc.guide_regions = [];

  if (wasPortrait && doc.margins_mm) {
    const m = doc.margins_mm;
    doc.margins_mm = { left: m.top, right: m.bottom, top: m.right, bottom: m.left };
  }

  const wirePreset = findWirePreset(opts.wirePreset);
  const wrapMode = opts.wrapMode || 'diameter';
  const diameter = wirePreset ? wirePreset.diameterMm : Number(opts.diameter ?? 8);
  const circumference = wirePreset ? wirePreset.circumferenceMm : Number(opts.circumference ?? 25.13);
  const overlap = opts.overlap !== undefined && opts.overlap !== ''
    ? Number(opts.overlap)
    : (wirePreset ? wirePreset.overlapMm : 3);
  const wrapRepeat = opts.wrapRepeat !== undefined ? Boolean(opts.wrapRepeat) : true;
  const repeatCount = Number(opts.repeatCount ?? 3);
  const wrapOrientation = opts.wrapOrientation === 'vertical' ? 'vertical' : 'horizontal';

  const isDiecutFlag = type.id === 'diecut_flag';
  const flagLayout = FLAG_LAYOUTS.some((f) => f.id === opts.flagLayout) ? opts.flagLayout : 'aa';
  const flagSeparator = opts.flagSeparator || 'none';
  const textB = typeof opts.textB === 'string' && opts.textB.trim() ? opts.textB : `${text}-B`;
  const flagLength = isDiecutFlag ? FLE_DIECUT_FLAG.printableWidthMm : Number(opts.flagLength ?? 25);
  const flagWrap = isDiecutFlag
    ? 0
    : (opts.flagWrap !== undefined && opts.flagWrap !== ''
      ? Number(opts.flagWrap)
      : (wirePreset ? round2(wirePreset.diameterMm * Math.PI + (wirePreset.vendor === 'brother' ? 4 : 0)) : 20));

  const count = Number(opts.count ?? (type.id === 'faceplate' ? 4 : 6));
  const pitch = Number(opts.pitch ?? 12);
  const separator = opts.separator || 'frame';
  const reverse = Boolean(opts.reverse);
  const textDirection = TEXT_DIRECTIONS.some((d) => d.id === opts.textDirection) ? opts.textDirection : 'horizontal';
  const gap1Every = Number(opts.gap1Every ?? 0);
  const gap1Mm = Number(opts.gap1Mm ?? 0);
  const gap2Every = Number(opts.gap2Every ?? 0);
  const gap2Mm = Number(opts.gap2Mm ?? 0);

  const isPunchDown = type.id === 'punchdown_block';
  const blockType = opts.blockType || '4pair';
  const sequenceType = opts.sequenceType || 'horizontal';
  const startValue = Number(opts.startValue ?? 1);
  const startValue2 = opts.startValue2 !== undefined && opts.startValue2 !== '' && opts.startValue2 !== null
    ? Number(opts.startValue2)
    : null;
  const moduleWidth = Number(opts.moduleWidth ?? (opts.count && opts.pitch ? count * pitch : type.width_mm || 100));

  const slPreset = findSelfLamPreset(opts.selfLamPreset);
  const printableRatio = opts.printableRatio !== undefined && opts.printableRatio !== ''
    ? Number(opts.printableRatio)
    : (slPreset?.printableRatio ?? 45);
  const slLengthMm = Number(opts.slLengthMm ?? slPreset?.widthMm ?? type.width_mm);

  const tubePreset = findTubePreset(opts.tubePreset);
  const tubeLength = Number(opts.tubeLength ?? tubePreset?.widthMm ?? type.width_mm);
  const tubeAutoLength = Boolean(opts.tubeAutoLength);

  // Validate active layout parameters.
  let ratios = [];
  if (isPunchDown) {
    if (!Number.isFinite(moduleWidth) || moduleWidth < 20 || moduleWidth > 1000) throw new Error('模块宽度须为 20–1000 mm');
    if (!Number.isInteger(startValue) || startValue < 1 || startValue > 999) throw new Error('起始编号须为 1–999');
    if (startValue2 !== null && (!Number.isInteger(startValue2) || startValue2 < 1 || startValue2 > 999)) throw new Error('下排起始编号须为 1–999');
    doc.width_mm = moduleWidth;
  } else if (['panel', 'terminal'].includes(type.layout)) {
    if (!Number.isInteger(count) || count < 1 || count > 48 || !Number.isFinite(pitch) || pitch < 2 || pitch > 100) {
      throw new Error('单元数或节距超出范围');
    }
    if (![gap1Every, gap1Mm, gap2Every, gap2Mm].every(Number.isFinite) || gap1Every < 0 || gap2Every < 0 || gap1Mm < 0 || gap2Mm < 0 || !Number.isInteger(gap1Every) || !Number.isInteger(gap2Every)) {
      throw new Error('间隔参数无效');
    }
    ratios = parseBlockRatios(opts.ratios, count);
    doc.width_mm = computePanelSegments(count, pitch, ratios, gap1Every, gap1Mm, gap2Every, gap2Mm).totalWidth;
  } else if (type.layout === 'wrap') {
    if (![diameter, circumference, overlap, repeatCount].every(Number.isFinite) || diameter <= 0 || diameter > 300 || circumference <= 0 || circumference > 990 || overlap < 0 || overlap > 100 || !Number.isInteger(repeatCount) || repeatCount < 1 || repeatCount > 8) {
      throw new Error('缠绕参数超出范围');
    }
    const wrapLen = wirePreset
      ? wirePreset.circumferenceMm
      : (wrapMode === 'circumference' ? circumference : diameter * Math.PI);
    doc.width_mm = wrapLen + overlap;
  } else if (isDiecutFlag) {
    const devSpec = (context?.capabilities && context?.profile)
      ? deviceMarginSpec(context.capabilities, context.profile)
      : null;
    if (devSpec?.native && devSpec.fixedLength && devSpec.fixedFinalLengthMm > 0) {
      doc.width_mm = round2(devSpec.fixedFinalLengthMm);
      if (devSpec.printableHeightMm > 0) doc.height_mm = round2(devSpec.printableHeightMm);
      doc.margins_mm = defaultMarginsForDevice(context.capabilities, context.profile, 'landscape');
      doc.margin_uniform = false;
    } else {
      doc.width_mm = FLE_DIECUT_FLAG.canvasWidthMm;
      // Map nominal 21 mm / legacy 24 mm catalog heights to the 17.92 mm FLe printable height,
      // while preserving explicit device-override heights passed by callers/tests.
      if (Math.abs(type.height_mm - 21) < 0.05 || Math.abs(type.height_mm - 24) < 0.05) {
        doc.height_mm = FLE_DIECUT_FLAG.canvasHeightMm;
      }
      if (doc.margins_mm) {
        doc.margins_mm = {
          top: doc.margins_mm.top,
          bottom: doc.margins_mm.bottom,
          left: Math.max(Number(doc.margins_mm.left) || 0, FLE_DIECUT_FLAG.feedMarginMm),
          right: Math.max(Number(doc.margins_mm.right) || 0, FLE_DIECUT_FLAG.feedMarginMm),
        };
        doc.margin_uniform = false;
      }
    }
  } else if (type.layout === 'flag') {
    if (![flagLength, flagWrap].every(Number.isFinite) || flagLength < 5 || flagLength > 400 || flagWrap < 0 || flagWrap > 200) {
      throw new Error('旗帜尺寸超出范围');
    }
    doc.width_mm = flagLength * 2 + flagWrap;
  } else if (type.layout === 'self_laminating') {
    if (!Number.isFinite(printableRatio) || printableRatio < 10 || printableRatio > 90 || !Number.isFinite(slLengthMm) || slLengthMm < 10 || slLengthMm > 1000) {
      throw new Error('自覆膜参数超出范围');
    }
    doc.width_mm = slLengthMm;
  } else if (type.layout === 'heat_shrink') {
    if (!Number.isFinite(tubeLength) || tubeLength < 10 || tubeLength > 1000) {
      throw new Error('套管长度须为 10–1000 mm');
    }
    doc.width_mm = tubeLength;
  }

  if (doc.width_mm > 1000 || doc.width_mm < 1) throw new Error('标签长度超出 1–1000 mm');
  sanitizeLayoutMargins(doc);
  const box = layoutContentBox(doc, context);

  if (isPunchDown) {
    buildPunchDownStyle(doc, box, { text, blockType, sequenceType, startValue, startValue2 });
  } else if (['panel', 'terminal'].includes(type.layout)) {
    buildPanelStyle(doc, box, type, { text, count, pitch, separator, reverse, textDirection, ratios, gap1Every, gap1Mm, gap2Every, gap2Mm });
  } else if (type.layout === 'wrap') {
    const wrapLen = wirePreset
      ? wirePreset.circumferenceMm
      : (wrapMode === 'circumference' ? circumference : diameter * Math.PI);
    buildWrapStyle(doc, box, { text, wrapLen, overlap, wrapRepeat, repeatCount, wrapOrientation });
  } else if (isDiecutFlag) {
    buildDiecutFlagStyle(doc, box, { text, textB, flagLayout, flagSeparator });
  } else if (type.layout === 'flag') {
    buildFlagStyle(doc, box, { text, textB, flagLength, flagWrap, flagLayout, flagSeparator });
  } else if (type.layout === 'self_laminating') {
    buildSelfLaminatingStyle(doc, box, { text, printableRatio, wrapRepeat: Boolean(opts.wrapRepeat) });
  } else if (type.layout === 'heat_shrink') {
    buildHeatShrinkStyle(doc, box, { text, tubeAutoLength });
  }

  if (wasPortrait) {
    orientGeneratedLayoutToPortrait(doc);
    if (doc.margins_mm) {
      const m = doc.margins_mm;
      doc.margins_mm = { top: m.left, bottom: m.right, left: m.bottom, right: m.top };
    }
    sanitizeLayoutMargins(doc);
  }

  doc.layout_parameters = {
    wirePreset: wirePreset?.id || 'custom',
    count, pitch, separator, reverse, textDirection, ratios,
    gap1Every, gap1Mm, gap2Every, gap2Mm,
    diameter, circumference, wrapMode, overlap, wrapRepeat, repeatCount, wrapOrientation,
    flagLength, flagWrap, flagLayout, flagSeparator,
    blockType, sequenceType, startValue, startValue2, moduleWidth,
    selfLamPreset: slPreset?.id || 'sl_custom', printableRatio,
    tubePreset: tubePreset?.id || 'tube_custom', tubeLength, tubeAutoLength,
  };
  return doc;
}
