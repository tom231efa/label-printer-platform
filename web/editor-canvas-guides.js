// Custom ruler guides: document validation, hit testing, drag/resize snapping, overlay & ruler rendering,
// and interactive dragging from the top/left rulers. Guides are editor-only and never printed or exported.
import { overlayPalette } from './editor-overlay-palette.js';

export const MAX_GUIDES = 100;
const ROUND_MM = (v) => Math.round(v * 100) / 100;
let fallbackSeq = 0;
function defaultGuideId() {
  if (typeof globalThis.crypto?.randomUUID === 'function') return globalThis.crypto.randomUUID();
  return `guide-${Date.now().toString(36)}-${++fallbackSeq}`;
}

/** Validates optional `doc.guides` and `doc.guides_locked` (legacy docs without them stay valid). */
export function validateDocumentGuides(doc) {
  if (doc.guides_locked != null && typeof doc.guides_locked !== 'boolean') {
    throw new Error('辅助线锁定设置无效');
  }
  if (doc.guides == null) return;
  if (!Array.isArray(doc.guides) || doc.guides.length > MAX_GUIDES) {
    throw new Error('辅助线数量无效（最多 100 条）');
  }
  const ids = new Set();
  for (const g of doc.guides) {
    if (!g || typeof g !== 'object' || Array.isArray(g)) throw new Error('辅助线格式无效');
    if (typeof g.id !== 'string' || !g.id || g.id.length > 128 || ids.has(g.id)) {
      throw new Error('辅助线编号无效或重复');
    }
    ids.add(g.id);
    if (g.axis !== 'x' && g.axis !== 'y') throw new Error('辅助线方向无效');
    if (!Number.isFinite(g.pos_mm) || g.pos_mm < 0 || g.pos_mm > 1000) {
      throw new Error('辅助线位置须为 0–1000 mm');
    }
  }
}

/** Finds the closest guide line within `thresholdMm` of document point `{ x, y }`. */
export function hitGuide(guides, point, thresholdMm) {
  if (!Array.isArray(guides) || !guides.length || !point || !(thresholdMm > 0)) return null;
  let best = null;
  let bestDist = thresholdMm + 1e-9;
  for (const g of guides) {
    const coord = g.axis === 'x' ? point.x : point.y;
    const dist = Math.abs(coord - g.pos_mm);
    if (dist <= bestDist) {
      bestDist = dist;
      best = g;
    }
  }
  return best;
}

/** Finds the closest ruler marker for guides along `axis` ('x' on top ruler, 'y' on left ruler). */
export function hitRulerGuide(guides, axis, posMm, thresholdMm) {
  if (!Array.isArray(guides) || !guides.length || !Number.isFinite(posMm) || !(thresholdMm > 0)) return null;
  let best = null;
  let bestDist = thresholdMm + 1e-9;
  for (const g of guides) {
    if (g.axis !== axis) continue;
    const dist = Math.abs(posMm - g.pos_mm);
    if (dist <= bestDist) {
      bestDist = dist;
      best = g;
    }
  }
  return best;
}

/**
 * Snaps a candidate object rectangle `{ x_mm, y_mm, width_mm, height_mm }` to custom guides
 * (checking left/center/right against `'x'` guides and top/middle/bottom against `'y'` guides).
 */
export function snapRectToGuides(rect, guides, thresholdMm) {
  const result = {
    x: rect.x_mm,
    y: rect.y_mm,
    snappedX: false,
    snappedY: false,
    distX: Infinity,
    distY: Infinity,
    guideX: null,
    guideY: null,
  };
  if (!Array.isArray(guides) || !guides.length || !Number.isFinite(thresholdMm) || thresholdMm <= 0) {
    return result;
  }
  for (const g of guides) {
    if (g.axis === 'x') {
      const candidates = [
        g.pos_mm,
        g.pos_mm - rect.width_mm / 2,
        g.pos_mm - rect.width_mm,
      ];
      for (const targetX of candidates) {
        const dist = Math.abs(rect.x_mm - targetX);
        if (dist <= thresholdMm && dist < result.distX) {
          result.distX = dist;
          result.x = targetX;
          result.snappedX = true;
          result.guideX = g;
        }
      }
    } else if (g.axis === 'y') {
      const candidates = [
        g.pos_mm,
        g.pos_mm - rect.height_mm / 2,
        g.pos_mm - rect.height_mm,
      ];
      for (const targetY of candidates) {
        const dist = Math.abs(rect.y_mm - targetY);
        if (dist <= thresholdMm && dist < result.distY) {
          result.distY = dist;
          result.y = targetY;
          result.snappedY = true;
          result.guideY = g;
        }
      }
    }
  }
  return result;
}

/**
 * Snaps corner-resize deltas `(dx, dy)` to custom guides on the moving horizontal/vertical edges.
 * When `proportional` is true, snaps only the closer axis so the aspect ratio stays exact.
 */
export function snapResizeDeltaToGuides(bounds, corner, dx, dy, guides, thresholdMm, { proportional = false } = {}) {
  const snappedGuides = [];
  if (!bounds || !Array.isArray(guides) || !guides.length || !Number.isFinite(thresholdMm) || thresholdMm <= 0) {
    return { dx, dy, snappedGuides };
  }
  const left = corner.includes('w');
  const top = corner.includes('n');
  const rawEdgeX = left ? bounds.x_mm + dx : bounds.x_mm + bounds.width_mm + dx;
  const rawEdgeY = top ? bounds.y_mm + dy : bounds.y_mm + bounds.height_mm + dy;

  let bestX = null;
  let bestDistX = thresholdMm + 1e-9;
  let bestY = null;
  let bestDistY = thresholdMm + 1e-9;

  for (const g of guides) {
    if (g.axis === 'x') {
      const dist = Math.abs(rawEdgeX - g.pos_mm);
      if (dist <= bestDistX) { bestDistX = dist; bestX = g; }
    } else if (g.axis === 'y') {
      const dist = Math.abs(rawEdgeY - g.pos_mm);
      if (dist <= bestDistY) { bestDistY = dist; bestY = g; }
    }
  }

  let nextDx = dx;
  let nextDy = dy;
  if (proportional && bestX && bestY) {
    if (bestDistX <= bestDistY) bestY = null;
    else bestX = null;
  }
  if (bestX) {
    nextDx = left ? bestX.pos_mm - bounds.x_mm : bestX.pos_mm - (bounds.x_mm + bounds.width_mm);
    snappedGuides.push(bestX);
  }
  if (bestY) {
    nextDy = top ? bestY.pos_mm - bounds.y_mm : bestY.pos_mm - (bounds.y_mm + bounds.height_mm);
    snappedGuides.push(bestY);
  }
  return { dx: nextDx, dy: nextDy, snappedGuides };
}

/** Applies a guide drop result: returns `{ action: 'add'|'move'|'delete'|'noop', guides }`. */
export function resolveGuideDrop(guides, { id = null, axis, posMm, maxMm, createId = defaultGuideId }) {
  const list = Array.isArray(guides) ? guides.map((g) => ({ ...g })) : [];
  const inside = Number.isFinite(posMm) && posMm >= 0 && posMm <= maxMm;
  if (!inside) {
    if (!id) return { action: 'noop', guides: list };
    const filtered = list.filter((g) => g.id !== id);
    return { action: filtered.length !== list.length ? 'delete' : 'noop', guides: filtered };
  }
  const rounded = ROUND_MM(posMm);
  if (id) {
    const existing = list.find((g) => g.id === id);
    if (!existing) return { action: 'noop', guides: list };
    if (Math.abs(existing.pos_mm - rounded) < 1e-6) return { action: 'noop', guides: list };
    existing.pos_mm = rounded;
    return { action: 'move', guides: list };
  }
  if (list.length >= MAX_GUIDES) {
    throw new Error(`单个标签最多 ${MAX_GUIDES} 条辅助线`);
  }
  list.push({ id: createId(), axis, pos_mm: rounded });
  return { action: 'add', guides: list };
}

/** Draws custom guides and any live preview/snapped guide highlights onto the editor overlay canvas. */
export function drawGuidesOverlay(ctx, doc, { factor, visible = true, previewGuide = null, activeGuides = [], palette = null } = {}) {
  if (!visible && !previewGuide) return;
  const pal = palette || overlayPalette(null);
  const activeIds = new Set((activeGuides || []).map((g) => g?.id).filter(Boolean));
  const locked = Boolean(doc.guides_locked);
  const items = visible ? [...(doc.guides || [])] : [];

  const drawOne = (g, { preview = false, snapped = false } = {}) => {
    ctx.save();
    ctx.lineWidth = (snapped || preview ? 1.5 : 1) / factor;
    ctx.strokeStyle = preview
      ? (pal.rulerGuidePreview || pal.selection)
      : snapped
        ? (pal.rulerGuideActive || pal.selection)
        : locked
          ? (pal.rulerGuideLocked || pal.locked)
          : (pal.rulerGuide || pal.marginStroke);
    ctx.setLineDash(snapped ? [] : [5 / factor, 3 / factor]);
    ctx.beginPath();
    if (g.axis === 'x') {
      ctx.moveTo(g.pos_mm, 0);
      ctx.lineTo(g.pos_mm, doc.height_mm);
    } else {
      ctx.moveTo(0, g.pos_mm);
      ctx.lineTo(doc.width_mm, g.pos_mm);
    }
    ctx.stroke();
    ctx.restore();
  };

  for (const g of items) {
    if (previewGuide?.id && previewGuide.id === g.id) continue;
    drawOne(g, { snapped: activeIds.has(g.id) });
  }
  if (previewGuide && previewGuide.inside) {
    drawOne(previewGuide, { preview: true });
  }
}

/** Draws small triangular guide handles along the top ('x') or left ('y') ruler canvas. */
export function drawRulerGuideMarkers(ctx, doc, { vertical = false, factor, visible = true, previewGuide = null } = {}) {
  if (!visible && !previewGuide) return;
  const axis = vertical ? 'y' : 'x';
  const locked = Boolean(doc.guides_locked);
  const drawMark = (posMm, preview) => {
    const visualMm = !vertical && doc.mirror_output ? doc.width_mm - posMm : posMm;
    const p = visualMm * factor;
    ctx.save();
    ctx.fillStyle = preview ? '#0f6cbd' : locked ? '#8a8886' : '#0ea5e9';
    ctx.beginPath();
    if (vertical) {
      ctx.moveTo(20, p);
      ctx.lineTo(13, p - 4);
      ctx.lineTo(13, p + 4);
    } else {
      ctx.moveTo(p, 20);
      ctx.lineTo(p - 4, 13);
      ctx.lineTo(p + 4, 13);
    }
    ctx.closePath();
    ctx.fill();
    ctx.restore();
  };
  if (visible) {
    for (const g of doc.guides || []) {
      if (g.axis !== axis || (previewGuide?.id && previewGuide.id === g.id)) continue;
      drawMark(g.pos_mm, false);
    }
  }
  if (previewGuide && previewGuide.axis === axis && previewGuide.inside) {
    drawMark(previewGuide.pos_mm, true);
  }
}

/** Attaches pointer-drag guide creation/movement on `#ed-ruler-top` and `#ed-ruler-left`. */
export function attachRulerGuideDrag({
  rulerTop,
  rulerLeft,
  state,
  canvasEditor,
  isVisible,
  onPreview,
  onCommitGuides,
  onChange,
  showError,
  toast,
}) {
  let drag = null;
  const maxFor = (axis) => (axis === 'x' ? state.document.width_mm : state.document.height_mm);
  const posFromEvent = (event, axis) => {
    const p = canvasEditor.clientToPoint(event);
    if (!p) return NaN;
    return axis === 'x' ? p.x : p.y;
  };

  function startRulerDrag(event, ruler, defaultAxis) {
    if (event.button !== 0 || !state.active) return;
    if (state.document.guides_locked) {
      toast?.('辅助线已锁定');
      return;
    }
    const existingAxis = defaultAxis === 'y' ? 'x' : 'y';
    const hitPos = posFromEvent(event, existingAxis);
    const threshold = 6 / (3.7795275591 * state.zoom);
    const hitExisting = isVisible() ? hitRulerGuide(state.document.guides, existingAxis, hitPos, threshold) : null;
    const axis = hitExisting ? existingAxis : defaultAxis;
    const id = hitExisting ? hitExisting.id : null;
    const pos = posFromEvent(event, axis);
    const max = maxFor(axis);
    drag = { id, axis, ruler, pointerId: event.pointerId };
    try { ruler.setPointerCapture(event.pointerId); } catch { /* synthetic events */ }
    onPreview({ id, axis, pos_mm: pos, inside: Number.isFinite(pos) && pos >= 0 && pos <= max });
  }

  function onMove(event) {
    if (!drag) return;
    const pos = posFromEvent(event, drag.axis);
    const max = maxFor(drag.axis);
    onPreview({ id: drag.id, axis: drag.axis, pos_mm: pos, inside: Number.isFinite(pos) && pos >= 0 && pos <= max });
  }

  function finish(event, cancel = false) {
    if (!drag) return;
    const current = drag;
    drag = null;
    if (current.ruler.hasPointerCapture?.(current.pointerId)) {
      try { current.ruler.releasePointerCapture(current.pointerId); } catch { /* ignore */ }
    }
    onPreview(null);
    if (cancel) return;
    try {
      const pos = posFromEvent(event, current.axis);
      const res = resolveGuideDrop(state.document.guides, {
        id: current.id,
        axis: current.axis,
        posMm: pos,
        maxMm: maxFor(current.axis),
      });
      if (res.action !== 'noop') {
        onCommitGuides(res.guides);
        onChange();
      }
    } catch (e) {
      showError?.(e.message);
    }
  }

  const topDown = (e) => startRulerDrag(e, rulerTop, 'y');
  const leftDown = (e) => startRulerDrag(e, rulerLeft, 'x');
  const up = (e) => finish(e, false);
  const cancel = (e) => finish(e, true);

  rulerTop.addEventListener('pointerdown', topDown);
  rulerLeft.addEventListener('pointerdown', leftDown);
  window.addEventListener('pointermove', onMove);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  return () => {
    rulerTop.removeEventListener('pointerdown', topDown);
    rulerLeft.removeEventListener('pointerdown', leftDown);
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('pointercancel', cancel);
  };
}
