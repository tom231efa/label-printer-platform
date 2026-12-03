// Pure object arrangement operations: 4-level layer ordering, relative-to-print-area and
// tape-edge alignment, general horizontal/vertical flip, original aspect restoration, and step resize.
import {
  change, clamp, remember, scaleObjectsInBounds, selected, selectionBounds, snapshot,
  syncTableGroups, translateObjects,
} from './editor-model.js';
import { contentBox, documentOrientation } from './editor-page.js';

export const LAYER_DIRECTIONS = Object.freeze(['front', 'forward', 'backward', 'back']);
export const PRINT_AREA_ALIGN_DIRECTIONS = Object.freeze([
  'area-center', 'area-middle', 'tape-start', 'tape-end',
]);
const SQUARE_2D_SYMBOLOGIES = new Set([
  'QR_CODE', 'MICRO_QR_CODE', 'QR_CODE_MODEL_1', 'DATA_MATRIX', 'MAXICODE', 'AZTEC',
]);

/** Returns true when `direction` ('front'|'forward'|'backward'|'back') would actually move any selected object. */
export function canMoveLayerOrder(objects, selectedIds, direction) {
  if (!Array.isArray(objects) || !selectedIds?.size) return false;
  const chosenCount = objects.reduce((sum, o) => sum + (selectedIds.has(o.id) ? 1 : 0), 0);
  if (chosenCount === 0 || chosenCount === objects.length) return false;
  if (direction === 'front' || direction === 'forward') {
    for (let i = objects.length - chosenCount; i < objects.length; i += 1) {
      if (!selectedIds.has(objects[i].id)) return true;
    }
    return false;
  }
  if (direction === 'back' || direction === 'backward') {
    for (let i = 0; i < chosenCount; i += 1) {
      if (!selectedIds.has(objects[i].id)) return true;
    }
    return false;
  }
  return false;
}

/**
 * Pure 4-level z-order reorder for `objects` (`[bottom .. top]`):
 * - `front`: move selected to top, preserving relative order
 * - `back`: move selected to bottom, preserving relative order
 * - `forward`: move each selected block up by 1 slot toward top
 * - `backward`: move each selected block down by 1 slot toward bottom
 */
export function reorderObjectsByLayer(objects, selectedIds, direction) {
  if (!Array.isArray(objects) || !selectedIds?.size) return [...(objects || [])];
  if (direction === 'front') {
    const chosen = objects.filter((o) => selectedIds.has(o.id));
    const rest = objects.filter((o) => !selectedIds.has(o.id));
    return [...rest, ...chosen];
  }
  if (direction === 'back') {
    const chosen = objects.filter((o) => selectedIds.has(o.id));
    const rest = objects.filter((o) => !selectedIds.has(o.id));
    return [...chosen, ...rest];
  }
  const next = [...objects];
  if (direction === 'forward') {
    for (let i = next.length - 2; i >= 0; i -= 1) {
      if (selectedIds.has(next[i].id) && !selectedIds.has(next[i + 1].id)) {
        [next[i], next[i + 1]] = [next[i + 1], next[i]];
      }
    }
  } else if (direction === 'backward') {
    for (let i = 1; i < next.length; i += 1) {
      if (selectedIds.has(next[i].id) && !selectedIds.has(next[i - 1].id)) {
        [next[i - 1], next[i]] = [next[i], next[i - 1]];
      }
    }
  }
  return next;
}

function printableBox(doc, context = null) {
  const inner = contentBox(doc, context?.capabilities, context?.profile);
  return inner.width_mm > 0 && inner.height_mm > 0
    ? inner
    : { x_mm: 0, y_mm: 0, width_mm: doc.width_mm, height_mm: doc.height_mm };
}

/**
 * Computes the uniform `(dx, dy)` delta that aligns a selection's combined bounding box
 * relative to the document's printable area or feed-axis tape ends (respecting landscape/portrait).
 */
export function computePrintAreaAlignDelta(doc, bounds, direction, context = null) {
  if (!doc || !bounds) return { dx: 0, dy: 0 };
  const box = printableBox(doc, context);
  const portrait = documentOrientation(doc) === 'portrait';
  if (direction === 'area-center') {
    return { dx: box.x_mm + (box.width_mm - bounds.width_mm) / 2 - bounds.x_mm, dy: 0 };
  }
  if (direction === 'area-middle') {
    return { dx: 0, dy: box.y_mm + (box.height_mm - bounds.height_mm) / 2 - bounds.y_mm };
  }
  if (direction === 'tape-start') {
    return portrait
      ? { dx: 0, dy: box.y_mm - bounds.y_mm }
      : { dx: box.x_mm - bounds.x_mm, dy: 0 };
  }
  if (direction === 'tape-end') {
    return portrait
      ? { dx: 0, dy: box.y_mm + box.height_mm - bounds.height_mm - bounds.y_mm }
      : { dx: box.x_mm + box.width_mm - bounds.width_mm - bounds.x_mm, dy: 0 };
  }
  return { dx: 0, dy: 0 };
}

/**
 * Aligns the unlocked selection as one rigid block relative to the printable area:
 * `area-center`, `area-middle`, `tape-start`, `tape-end`.
 */
export function alignSelectionToPrintArea(state, direction, context = null) {
  if (!PRINT_AREA_ALIGN_DIRECTIONS.includes(direction)) return false;
  const objects = selected(state, true);
  if (!objects.length) return false;
  const bounds = selectionBounds(objects);
  if (!bounds) return false;
  const { dx, dy } = computePrintAreaAlignDelta(state.document, bounds, direction, context);
  if (Math.abs(dx) < 1e-9 && Math.abs(dy) < 1e-9) return false;
  change(state, (doc) => {
    const live = doc.objects.filter((o) => objects.some((sel) => sel.id === o.id));
    translateObjects(doc, live, dx, dy);
  });
  return true;
}

/** Barcodes must never be mirrored; every other object type supports horizontal and vertical flip. */
export function canFlipObject(object) {
  return Boolean(object && object.type !== 'barcode');
}

export function canFlipSelection(objects) {
  return Array.isArray(objects) && objects.some(canFlipObject);
}

const cleanZero = (n) => (Object.is(n, -0) || Math.abs(n) < 1e-12 ? 0 : n);

/**
 * Flips unlocked non-barcode objects horizontally (`axis === 'x'`) or vertically (`axis === 'y'`).
 * - Single object: toggles `mirror_x` or `mirror_y` in place.
 * - Multi-object selection: reflects every unlocked object's center across the selection center,
 *   negates its rotation, and toggles `mirror_x`/`mirror_y` on non-barcode members (involution).
 */
export function flipSelection(state, axis) {
  if (axis !== 'x' && axis !== 'y') return false;
  const objects = selected(state, true);
  if (!objects.length) return false;
  if (objects.length === 1 && !canFlipObject(objects[0])) {
    throw new Error('条码不支持翻转');
  }
  if (!canFlipSelection(objects)) {
    throw new Error('条码不支持翻转');
  }
  const key = axis === 'x' ? 'mirror_x' : 'mirror_y';
  change(state, (doc) => {
    const live = doc.objects.filter((o) => objects.some((sel) => sel.id === o.id));
    if (live.length === 1) {
      live[0][key] = !live[0][key];
      return;
    }
    const bounds = selectionBounds(live);
    if (!bounds) return;
    const cx = bounds.x_mm + bounds.width_mm / 2;
    const cy = bounds.y_mm + bounds.height_mm / 2;
    for (const o of live) {
      if (axis === 'x') o.x_mm = 2 * cx - (o.x_mm + o.width_mm);
      else o.y_mm = 2 * cy - (o.y_mm + o.height_mm);
      if (canFlipObject(o)) {
        o.rotation = cleanZero(-(Number(o.rotation) || 0));
        o[key] = !o[key];
      }
    }
    syncTableGroups(doc, live);
  });
  return true;
}

/**
 * Restores a single object to its natural/original aspect ratio while keeping its center fixed
 * and fitting within its current bounding box so it never jumps outside the label.
 * Returns true if any property changed.
 */
export function resetObjectAspectRatio(object, { naturalWidth = null, naturalHeight = null, syncAutoTextBox = null } = {}) {
  if (!object || object.locked) return false;
  if (object.type === 'text' || object.type === 'datetime') {
    const sx = Number(object.text_scale_x ?? 1);
    const sy = Number(object.text_scale_y ?? 1);
    if (Math.abs(sx - 1) < 1e-6 && Math.abs(sy - 1) < 1e-6) return false;
    object.text_scale_x = 1;
    object.text_scale_y = 1;
    syncAutoTextBox?.(object);
    return true;
  }
  if (object.type === 'image') {
    if (!Number.isFinite(naturalWidth) || !Number.isFinite(naturalHeight) || naturalWidth <= 0 || naturalHeight <= 0) {
      return false;
    }
    const crop = object.crop || { x: 0, y: 0, width: 1, height: 1 };
    const cw = Math.max(0.01, Math.min(1, Number(crop.width) || 1));
    const ch = Math.max(0.01, Math.min(1, Number(crop.height) || 1));
    const ratio = (naturalWidth * cw) / (naturalHeight * ch);
    const curW = object.width_mm;
    const curH = object.height_mm;
    let newW = curW;
    let newH = curH;
    if (curW / curH > ratio) newW = Math.max(0.3, curH * ratio);
    else newH = Math.max(0.3, curW / ratio);
    const fitChanged = object.fit === 'stretch';
    if (!fitChanged && Math.abs(newW - curW) < 1e-4 && Math.abs(newH - curH) < 1e-4) return false;
    const cx = object.x_mm + curW / 2;
    const cy = object.y_mm + curH / 2;
    object.width_mm = Math.round(newW * 1000) / 1000;
    object.height_mm = Math.round(newH * 1000) / 1000;
    object.x_mm = cx - object.width_mm / 2;
    object.y_mm = cy - object.height_mm / 2;
    if (fitChanged) object.fit = 'contain';
    return true;
  }
  const squareType = ['symbol', 'ellipse', 'polygon', 'arc'].includes(object.type)
    || (object.type === 'barcode' && SQUARE_2D_SYMBOLOGIES.has(object.symbology));
  if (squareType) {
    const side = Math.max(0.3, Math.min(object.width_mm, object.height_mm));
    if (Math.abs(object.width_mm - side) < 1e-4 && Math.abs(object.height_mm - side) < 1e-4) return false;
    const cx = object.x_mm + object.width_mm / 2;
    const cy = object.y_mm + object.height_mm / 2;
    object.width_mm = Math.round(side * 1000) / 1000;
    object.height_mm = Math.round(side * 1000) / 1000;
    object.x_mm = cx - object.width_mm / 2;
    object.y_mm = cy - object.height_mm / 2;
    return true;
  }
  return false;
}

/** Restores original proportions for all unlocked selected objects in a single undo step. */
export async function resetSelectionAspectRatio(state, { getImageDimensions = null, syncAutoTextBox = null } = {}) {
  const targets = selected(state, true);
  if (!targets.length) return false;
  const dims = new Map();
  for (const o of targets) {
    if (o.type === 'image' && typeof getImageDimensions === 'function') {
      try {
        const size = await getImageDimensions(o);
        if (size) dims.set(o.id, size);
      } catch { /* ignore unreadable image */ }
    }
  }
  const before = snapshot(state);
  let changed = false;
  const live = state.document.objects.filter((o) => targets.some((t) => t.id === o.id));
  for (const o of live) {
    const size = dims.get(o.id) || {};
    if (resetObjectAspectRatio(o, { naturalWidth: size.width, naturalHeight: size.height, syncAutoTextBox })) {
      changed = true;
    }
  }
  if (changed) {
    syncTableGroups(state.document, live);
    remember(state, before);
  }
  return changed;
}

/** Scales unlocked selected objects proportionally around their center by `factor` (e.g. 1.1 or 1/1.1). */
export function stepResizeSelection(state, factor) {
  if (!Number.isFinite(factor) || factor <= 0 || Math.abs(factor - 1) < 1e-6) return false;
  const objects = selected(state, true);
  if (!objects.length) return false;
  const bounds = selectionBounds(objects);
  if (!bounds || bounds.width_mm <= 0 || bounds.height_mm <= 0) return false;
  const nextW = clamp(bounds.width_mm * factor, 0.5, 1000);
  const nextH = clamp(bounds.height_mm * factor, 0.5, 1000);
  const ratio = Math.min(nextW / bounds.width_mm, nextH / bounds.height_mm);
  const finalW = bounds.width_mm * ratio;
  const finalH = bounds.height_mm * ratio;
  const cx = bounds.x_mm + bounds.width_mm / 2;
  const cy = bounds.y_mm + bounds.height_mm / 2;
  change(state, (doc) => {
    const live = doc.objects.filter((o) => objects.some((sel) => sel.id === o.id));
    scaleObjectsInBounds(
      doc,
      live,
      bounds,
      { x_mm: cx - finalW / 2, y_mm: cy - finalH / 2, width_mm: finalW, height_mm: finalH },
      { scaleFonts: true, minSizeMm: 0.3 },
    );
  });
  return true;
}
