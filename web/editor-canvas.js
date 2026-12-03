import { bindText, clamp, mmToPx, moveSelectionWithSnap, resizeSelectionFromCorner, selected, selectionBounds, snapshot, remember, expandGroups } from './editor-model.js';
import { barcodeApiPayload, barcodeRenderPlacement } from './editor-barcode.js';
import { resolveDateTimeText } from './editor-datetime.js';
import { getKeyedImageCanvas } from './editor-image-key.js';
import { contentBox } from './editor-page.js';
import { SHAPE_TYPES, drawShape, drawTableCellRect, drawTableGrid, effectiveFillPattern, makeCanvasFillPattern, tableGridGeometryMap, tableGroupBoundsMap } from './editor-shapes.js';
import { isSelectionSizeLocked } from './editor-table-borders.js';
import { drawText } from './editor-text.js';
import { drawFrameObject } from './editor-frames.js';
import { drawSymbolLayers, loadSymbolLibrary } from './editor-symbols.js';
import { overlayPalette } from './editor-overlay-palette.js';
import { paintCanvasWithTapePreview, resolveTapePreview } from './editor-tape-preview.js';
import { drawGuidesOverlay, hitGuide, resolveGuideDrop } from './editor-canvas-guides.js';

const images = new Map(), barcodes = new Map();
export async function loadImage(source) {
  if (images.has(source)) return images.get(source);
  const promise = new Promise((resolve, reject) => { const image = new Image(); image.onload = () => resolve(image); image.onerror = () => reject(new Error('图片无法解码')); image.src = source; });
  images.set(source, promise); if (images.size > 80) images.delete(images.keys().next().value);
  try { return await promise; } catch (error) { images.delete(source); throw error; }
}
async function barcodeImage(object, text, api, { dpi = null, barcodeTypes = [] } = {}) {
  if (!text.trim()) throw new Error('条码内容不能为空');
  if (!object.symbology) throw new Error('请选择条码码制');
  const body = barcodeApiPayload(object, text, { dpi, barcodeTypes });
  const key = JSON.stringify(body);
  if (!barcodes.has(key)) {
    const data = await api('/api/barcodes', 'POST', body);
    barcodes.set(key, {
      src: `data:image/png;base64,${data.png_base64}`,
      effectiveScale: Number(data.effective_scale || body.scale || object.scale || 3),
    });
    if (barcodes.size > 200) barcodes.delete(barcodes.keys().next().value);
  }
  const cached = barcodes.get(key);
  return { image: await loadImage(cached.src), effectiveScale: cached.effectiveScale };
}
function drawPicture(ctx, object, image, w, h) {
  const crop = object.crop || { x: 0, y: 0, width: 1, height: 1 };
  let sx = clamp(Number(crop.x) || 0, 0, 0.99) * image.width, sy = clamp(Number(crop.y) || 0, 0, 0.99) * image.height;
  let sw = Math.min(image.width - sx, Math.max(0.01, Number(crop.width) || 1) * image.width), sh = Math.min(image.height - sy, Math.max(0.01, Number(crop.height) || 1) * image.height);
  let dx = 0, dy = 0, dw = w, dh = h;
  if (object.fit === 'cover') {
    if (sw / sh > w / h) { const next = sh * w / h; sx += (sw - next) / 2; sw = next; } else { const next = sw * h / w; sy += (sh - next) / 2; sh = next; }
  } else if (object.fit !== 'stretch') { const ratio = Math.min(w / sw, h / sh); dw = sw * ratio; dh = sh * ratio; dx = (w - dw) / 2; dy = (h - dh) / 2; }
  ctx.imageSmoothingEnabled = object.type !== 'barcode';
  if (object.transparent_bg) {
    const keyed = getKeyedImageCanvas(image, object.source, { sx, sy, sw, sh });
    ctx.drawImage(keyed, 0, 0, keyed.width, keyed.height, dx, dy, dw, dh);
  } else {
    ctx.drawImage(image, sx, sy, sw, sh, dx, dy, dw, dh);
  }
}
export const CSS_PX_PER_MM = 3.7795275591;
export const EDITOR_MAX_VIEW_SIDE = 8192;
export const EDITOR_MAX_VIEW_PIXELS = 12_000_000;
export const EDITOR_INTERACTIVE_MAX_SIDE = 1600;
export const EDITOR_INTERACTIVE_MAX_PIXELS = 1_000_000;
const INTERACTIVE_SETTLE_MS = 140;
const VIEW_SCALE_EPSILON = 0.005;

function currentDevicePixelRatio(win = globalThis) {
  const dpr = Number(win?.devicePixelRatio);
  return Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
}

export function rasterGeometry(doc, { feed_dpi = doc.dpi, head_dpi = doc.dpi, dots_per_mm = null } = {}) {
  if (Number.isSafeInteger(dots_per_mm) && dots_per_mm > 0) {
    const width = Math.max(1, Math.floor((Math.round(doc.width_mm * 100) * dots_per_mm) / 100));
    const height = Math.max(1, Math.floor((Math.round(doc.height_mm * 100) * dots_per_mm) / 100));
    if (width > 20_000 || height > 20_000) { console.debug('canvas edge exceeds limit', { width, height }); throw new Error('标签尺寸过大'); }
    if (width * height > 16_000_000) { console.debug('canvas pixels exceed limit', width * height); throw new Error('标签尺寸过大'); }
    return { width, height, feed_dpi, head_dpi, dots_per_mm };
  }
  if (![feed_dpi, head_dpi].every((value) => Number.isSafeInteger(value) && value > 0)) throw new Error('打印分辨率无效');
  const width = mmToPx(doc.width_mm, feed_dpi), height = mmToPx(doc.height_mm, head_dpi);
  // Match the template API's conservative ceiling budget without changing raster dimensions.
  const budgetWidth = Math.ceil(doc.width_mm * feed_dpi / 25.4), budgetHeight = Math.ceil(doc.height_mm * head_dpi / 25.4);
  if (![width, height, budgetWidth, budgetHeight].every(Number.isFinite) || width < 1 || height < 1 || budgetWidth > 20_000 || budgetHeight > 20_000) { console.debug('canvas budget exceeds edge limit', { width, height, budgetWidth, budgetHeight }); throw new Error('标签尺寸过大'); }
  if (budgetWidth * budgetHeight > 16_000_000) { console.debug('canvas budget exceeds pixel limit', budgetWidth * budgetHeight); throw new Error('标签尺寸过大'); }
  return { width, height, feed_dpi, head_dpi };
}

/**
 * Computes the editor-only display render multiplier relative to the document's base raster size.
 * Targets CSS size * devicePixelRatio, clamps proportionally to pixel caps, and never drops below 1.
 */
export function editorViewScale(
  doc,
  {
    zoom = 1,
    devicePixelRatio = 1,
    feed_dpi = doc.dpi,
    head_dpi = doc.dpi,
    maxSide = EDITOR_MAX_VIEW_SIDE,
    maxPixels = EDITOR_MAX_VIEW_PIXELS,
  } = {},
) {
  const base = rasterGeometry(doc, { feed_dpi, head_dpi });
  const safeZoom = Number.isFinite(Number(zoom)) && Number(zoom) > 0 ? Number(zoom) : 1;
  const safeDpr = Number.isFinite(Number(devicePixelRatio)) && Number(devicePixelRatio) > 0 ? Number(devicePixelRatio) : 1;
  const safeMaxSide = Number.isFinite(Number(maxSide)) && Number(maxSide) >= 1 ? Number(maxSide) : EDITOR_MAX_VIEW_SIDE;
  const safeMaxPixels = Number.isFinite(Number(maxPixels)) && Number(maxPixels) >= 1 ? Number(maxPixels) : EDITOR_MAX_VIEW_PIXELS;

  const cssWidth = Math.max(1, doc.width_mm * CSS_PX_PER_MM * safeZoom);
  const cssHeight = Math.max(1, doc.height_mm * CSS_PX_PER_MM * safeZoom);
  const desiredScale = Math.max((cssWidth * safeDpr) / base.width, (cssHeight * safeDpr) / base.height);
  const sideCap = Math.min(safeMaxSide / base.width, safeMaxSide / base.height);
  const areaCap = Math.sqrt(safeMaxPixels / (base.width * base.height));
  let scale = Math.min(desiredScale, sideCap, areaCap);
  if (!Number.isFinite(scale) || scale <= 1) return 1;

  // Guard against Math.round pushing scaled dimensions slightly over caps when the base fits within caps.
  const roundedW = Math.max(1, Math.round(base.width * scale));
  const roundedH = Math.max(1, Math.round(base.height * scale));
  if (roundedW > safeMaxSide || roundedH > safeMaxSide || roundedW * roundedH > safeMaxPixels) {
    scale = Math.max(1, Math.min(
      (safeMaxSide - 0.5) / base.width,
      (safeMaxSide - 0.5) / base.height,
      Math.sqrt(safeMaxPixels / ((base.width + 0.5) * (base.height + 0.5))),
    ));
  }
  return scale;
}

/** Observes window.devicePixelRatio changes (monitor moves and browser zoom). */
export function watchDevicePixelRatio(onDprChange, win = globalThis.window) {
  if (!win) return () => {};
  let currentDpr = currentDevicePixelRatio(win);
  let mql = null;
  let disposed = false;

  const unbindMedia = () => {
    if (!mql) return;
    if (typeof mql.removeEventListener === 'function') mql.removeEventListener('change', check);
    else if (typeof mql.removeListener === 'function') mql.removeListener(check);
    mql = null;
  };
  const bindMedia = () => {
    unbindMedia();
    if (typeof win.matchMedia !== 'function') return;
    mql = win.matchMedia(`(resolution: ${currentDpr}dppx)`);
    if (typeof mql.addEventListener === 'function') mql.addEventListener('change', check);
    else if (typeof mql.addListener === 'function') mql.addListener(check);
  };
  function check() {
    if (disposed) return;
    const next = currentDevicePixelRatio(win);
    if (next !== currentDpr) {
      currentDpr = next;
      bindMedia();
      onDprChange(next);
    }
  }

  bindMedia();
  win.addEventListener?.('resize', check);
  return () => {
    disposed = true;
    unbindMedia();
    win.removeEventListener?.('resize', check);
  };
}

function drawBarcodeImage(ctx, image, q, left, top, spanX, spanY) {
  ctx.imageSmoothingEnabled = false;
  if (q === 0) ctx.drawImage(image, left, top, spanX, spanY);
  else if (q === 1) { ctx.translate(left + spanX, top); ctx.rotate(Math.PI / 2); ctx.drawImage(image, 0, 0, spanY, spanX); }
  else if (q === 2) { ctx.translate(left + spanX, top + spanY); ctx.rotate(Math.PI); ctx.drawImage(image, 0, 0, spanX, spanY); }
  else { ctx.translate(left, top + spanY); ctx.rotate(-Math.PI / 2); ctx.drawImage(image, 0, 0, spanY, spanX); }
}

export async function renderDocument(
  doc,
  {
    api,
    row = {},
    sequence = null,
    index = 0,
    now = new Date(),
    draft = false,
    feed_dpi = doc.dpi,
    head_dpi = doc.dpi,
    dots_per_mm = null,
    mirror_output = doc.mirror_output,
    barcodeTypes = [],
    viewScale = 1,
    encodePng = true,
  } = {},
) {
  const base = rasterGeometry(doc, { feed_dpi, head_dpi, dots_per_mm });
  const scaleFactor = viewScale == null ? 1 : Number(viewScale);
  if (!Number.isFinite(scaleFactor) || scaleFactor < 1) throw new Error('viewScale must be a finite number >= 1');
  const isScaledView = scaleFactor > 1;
  const width = isScaledView ? Math.max(1, Math.round(base.width * scaleFactor)) : base.width;
  const height = isScaledView ? Math.max(1, Math.round(base.height * scaleFactor)) : base.height;
  if (isScaledView && (width > 20_000 || height > 20_000 || width * height > 16_000_000)) {
    throw new Error('viewScale exceeds canvas pixel budget');
  }
  const viewScaleX = isScaledView ? width / base.width : 1;
  const viewScaleY = isScaledView ? height / base.height : 1;

  const canvas = document.createElement('canvas'); canvas.width = width; canvas.height = height;
  const ctx = canvas.getContext('2d', { willReadFrequently: true }); ctx.fillStyle = '#fff'; ctx.fillRect(0, 0, width, height);
  const effectiveDpi = base.dots_per_mm ? base.dots_per_mm * 25.4 : head_dpi;
  const scale = base.dots_per_mm || head_dpi / 25.4, warnings = [];
  const symbols = doc.objects.some((o) => o.type === 'symbol' && !o.hidden)
    ? await loadSymbolLibrary().catch((error) => { if (!draft) throw error; warnings.push(error.message); return null; })
    : null;
  const tableGrids = tableGridGeometryMap(doc.objects, { feedDpi: base.dots_per_mm ? effectiveDpi : feed_dpi, headDpi: effectiveDpi, tableGroups: doc.table_groups });
  const drawnTables = new Set();
  const tableBounds = tableGroupBoundsMap(doc.objects);
  ctx.save();
  const axisRatio = base.dots_per_mm ? 1 : feed_dpi / head_dpi;
  ctx.scale(isScaledView ? axisRatio * viewScaleX : axisRatio, isScaledView ? viewScaleY : 1);
  for (const object of doc.objects) {
    if (object.hidden) continue;
    if (object.type === 'rect' && object.table_group) {
      if (tableGrids.has(object.table_group)) {
        if (!drawnTables.has(object.table_group)) {
          drawnTables.add(object.table_group);
          ctx.save();
          if (feed_dpi !== head_dpi) ctx.scale(head_dpi / feed_dpi, 1);
          if (isScaledView) ctx.imageSmoothingEnabled = false;
          drawTableGrid(ctx, tableGrids.get(object.table_group), {
            effectiveFill: effectiveFillPattern,
            makeFillPattern: makeCanvasFillPattern,
          });
          ctx.restore();
        }
        continue;
      }
      if (tableBounds.has(object.table_group)) {
        ctx.save();
        if (feed_dpi !== head_dpi) ctx.scale(head_dpi / feed_dpi, 1);
        const drawn = drawTableCellRect(ctx, object, tableBounds.get(object.table_group), { feedDpi: feed_dpi, headDpi: head_dpi });
        ctx.restore();
        if (drawn) continue;
      }
    }
    const w = object.width_mm * scale, h = object.height_mm * scale, x = object.x_mm * scale, y = object.y_mm * scale;
    if (object.type === 'barcode') {
      ctx.save();
      try {
        const { image, effectiveScale } = await barcodeImage(object, bindText(object.text, row, sequence, index), api, { dpi: head_dpi, barcodeTypes });
        const place = barcodeRenderPlacement(object, image.width, image.height, {
          sizeMode: object.size_mode === 'mm' ? 'mm' : 'px',
          effectiveScale: effectiveScale || object.scale || 3,
          feedDpi: feed_dpi,
          headDpi: head_dpi,
        });
        const ratioX = feed_dpi / head_dpi;
        if (isScaledView) {
          // Reset to integer output canvas pixels so nearest-neighbor scaling keeps barcode edges crisp without gray fringes.
          if (typeof ctx.setTransform === 'function') ctx.setTransform(1, 0, 0, 1, 0, 0);
          else ctx.scale(1 / (ratioX * viewScaleX), 1 / viewScaleY);
          const clipLeft = Math.floor((place.cxDev - place.boxSpanX / 2) * viewScaleX);
          const clipTop = Math.floor((place.cyDev - place.boxSpanY / 2) * viewScaleY);
          const clipRight = Math.ceil((place.cxDev + place.boxSpanX / 2) * viewScaleX);
          const clipBottom = Math.ceil((place.cyDev + place.boxSpanY / 2) * viewScaleY);
          ctx.beginPath(); ctx.rect(clipLeft, clipTop, Math.max(0, clipRight - clipLeft), Math.max(0, clipBottom - clipTop)); ctx.clip();
          const left = Math.round(place.leftDev * viewScaleX);
          const top = Math.round(place.topDev * viewScaleY);
          const spanX = Math.max(1, Math.round(place.spanX * viewScaleX));
          const spanY = Math.max(1, Math.round(place.spanY * viewScaleY));
          drawBarcodeImage(ctx, image, place.q, left, top, spanX, spanY);
        } else {
          if (ratioX !== 1) ctx.scale(1 / ratioX, 1);
          ctx.beginPath(); ctx.rect(place.cxDev - place.boxSpanX / 2, place.cyDev - place.boxSpanY / 2, place.boxSpanX, place.boxSpanY); ctx.clip();
          drawBarcodeImage(ctx, image, place.q, place.leftDev, place.topDev, place.spanX, place.spanY);
        }
      } catch (error) {
        if (!draft) throw error;
        warnings.push(error.message);
        ctx.translate(x + w / 2, y + h / 2); ctx.rotate(object.rotation * Math.PI / 180); ctx.translate(-w / 2, -h / 2);
        ctx.beginPath(); ctx.rect(0, 0, w, h); ctx.clip();
        ctx.strokeStyle = '#777'; ctx.lineWidth = 1; ctx.strokeRect(1, 1, Math.max(1, w - 2), Math.max(1, h - 2));
        ctx.font = `${Math.max(10, 2.5 * scale)}px sans-serif`; ctx.fillStyle = '#777'; ctx.fillText('条码待配置', 3, h / 2);
      } finally { ctx.restore(); }
      continue;
    }
    ctx.save(); ctx.translate(x + w / 2, y + h / 2); ctx.rotate(object.rotation * Math.PI / 180); ctx.translate(-w / 2, -h / 2);
    try {
      const expandableText = (object.type === 'text' || object.type === 'datetime')
        && !object.fix_frame_size
        && (['free_size', 'auto_length', 'long_text'].includes(object.text_box_mode) || object.drag_box?.variable_length);
      if (!expandableText) { ctx.beginPath(); ctx.rect(0, 0, w, h); ctx.clip(); }
      if (object.mirror_x || object.mirror_y) {
        ctx.translate(object.mirror_x ? w : 0, object.mirror_y ? h : 0);
        ctx.scale(object.mirror_x ? -1 : 1, object.mirror_y ? -1 : 1);
      }
      // Disable pattern interpolation in scaled edit view so 1-bit monochrome text/shape patterns stay crisp.
      if (isScaledView && object.type !== 'image') ctx.imageSmoothingEnabled = false;
      if (object.type === 'text' || object.type === 'datetime') {
        let content;
        if (object.type === 'datetime') {
          const dt = resolveDateTimeText(object, { now, row, strict: !draft });
          content = dt.text;
          if (dt.warning) warnings.push(dt.warning);
        } else {
          content = bindText(object.text, row, sequence, index);
        }
        const textResult = drawText(ctx, object, content, w, h, scale);
        if (!textResult.fits) {
          const label = object.name || String(content).slice(0, 16);
          const message = textResult.reason || `文字超出范围：${label}`;
          if (!draft) throw new Error(message);
          warnings.push(message);
        }
      }
      if (object.type === 'image') drawPicture(ctx, object, await loadImage(object.source), w, h);
      if (SHAPE_TYPES.has(object.type)) drawShape(ctx, object, w, h, scale);
      if (object.type === 'frame') drawFrameObject(ctx, object, w, h, scale);
      if (object.type === 'symbol') {
        const symbol = symbols?.byId.get(object.symbol_id);
        if (symbol) drawSymbolLayers(ctx, symbol.layers, w, h);
        else if (!draft) throw new Error('符号不存在');
        else warnings.push('符号不存在');
      }
    } finally { ctx.restore(); }
  }
  ctx.restore();
  if (mirror_output) { const buffer = document.createElement('canvas'); buffer.width = width; buffer.height = height; buffer.getContext('2d').drawImage(canvas, 0, 0); ctx.save(); ctx.translate(width, 0); ctx.scale(-1, 1); ctx.drawImage(buffer, 0, 0); ctx.restore(); }
  return { canvas, png_base64: encodePng ? canvas.toDataURL('image/png').split(',')[1] : null, width, height, feed_dpi, head_dpi, warnings };
}
function localPoint(point, object) {
  const cx = object.x_mm + object.width_mm / 2, cy = object.y_mm + object.height_mm / 2, angle = -object.rotation * Math.PI / 180;
  const dx = point.x - cx, dy = point.y - cy;
  return { x: dx * Math.cos(angle) - dy * Math.sin(angle) + object.width_mm / 2, y: dx * Math.sin(angle) + dy * Math.cos(angle) + object.height_mm / 2 };
}
export function hitObject(doc, point) {
  return [...doc.objects].reverse().find((object) => { if (object.hidden) return false; const p = localPoint(point, object); return p.x >= 0 && p.y >= 0 && p.x <= object.width_mm && p.y <= object.height_mm; });
}
/** Converts viewport pointer coordinates to document millimetres using the overlay rect (accounts for zoom, scroll and mirror). */
export function clientToDocumentPoint(clientX, clientY, rect, doc) {
  if (!rect || !doc || !Number.isFinite(rect.width) || !Number.isFinite(rect.height) || rect.width <= 0 || rect.height <= 0) {
    return null;
  }
  const x = (clientX - rect.left) / rect.width * doc.width_mm;
  return {
    x: doc.mirror_output ? doc.width_mm - x : x,
    y: (clientY - rect.top) / rect.height * doc.height_mm,
  };
}
export function createCanvasEditor({ state, canvas, overlay, onChange, onSelection, onDprChange, onDoubleClick, api, getRow, getMarginContext, win = globalThis.window }) {
  let renderId = 0, dragging = null, latestImage = null, requestedViewScale = null, settleTimer = null, interactiveFrame = null, interactivePending = false, previewGuide = null;
  const marginBox = () => { const mc = getMarginContext?.() || {}; return contentBox(state.document, mc.capabilities, mc.profile); };
  const currentTapePreview = () => { const mc = getMarginContext?.() || {}; return resolveTapePreview({ printer: mc.printer, capabilities: mc.capabilities, enabled: state.tapePreview !== false }); };
  const clientToPoint = (event) => clientToDocumentPoint(event.clientX, event.clientY, overlay.getBoundingClientRect(), state.document);
  const point = (event) => clientToPoint(event) || { x: 0, y: 0 };
  const getDpr = () => currentDevicePixelRatio(win || globalThis);
  function cancelScheduled() {
    if (settleTimer !== null) { clearTimeout(settleTimer); settleTimer = null; }
    if (interactiveFrame !== null) {
      if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(interactiveFrame);
      interactiveFrame = null;
    }
    interactivePending = false;
  }
  function targetViewScale(interactive = false) {
    const limits = interactive
      ? { maxSide: EDITOR_INTERACTIVE_MAX_SIDE, maxPixels: EDITOR_INTERACTIVE_MAX_PIXELS }
      : { maxSide: EDITOR_MAX_VIEW_SIDE, maxPixels: EDITOR_MAX_VIEW_PIXELS };
    return editorViewScale(state.document, { zoom: state.zoom, devicePixelRatio: getDpr(), ...limits });
  }
  function scheduleSettle() {
    if (settleTimer !== null) clearTimeout(settleTimer);
    settleTimer = setTimeout(() => { settleTimer = null; redraw({ interactive: false }); }, INTERACTIVE_SETTLE_MS);
  }
  function dimensions() {
    const dpr = getDpr(), factor = CSS_PX_PER_MM * state.zoom, width = Math.max(1, state.document.width_mm * factor), height = Math.max(1, state.document.height_mm * factor);
    [canvas, overlay].forEach((c) => { c.style.width = `${width}px`; c.style.height = `${height}px`; });
    overlay.width = Math.max(1, Math.round(width * dpr)); overlay.height = Math.max(1, Math.round(height * dpr));
    if (overlay.parentElement) { overlay.parentElement.style.width = `${width}px`; overlay.parentElement.style.height = `${height}px`; }
  }
  function drawOverlay() {
    dimensions(); const dpr = getDpr(), ctx = overlay.getContext('2d'), factor = overlay.width / state.document.width_mm, pal = overlayPalette(currentTapePreview());
    ctx.clearRect(0, 0, overlay.width, overlay.height); ctx.save(); ctx.scale(factor, factor); if (state.document.mirror_output) { ctx.translate(state.document.width_mm, 0); ctx.scale(-1, 1); }
    if (state.grid && state.grid_mm > 0) {
      ctx.strokeStyle = pal.grid; ctx.lineWidth = 0.6 / factor; ctx.beginPath();
      for (let x = state.grid_mm; x < state.document.width_mm; x += state.grid_mm) { ctx.moveTo(x, 0); ctx.lineTo(x, state.document.height_mm); }
      for (let y = state.grid_mm; y < state.document.height_mm; y += state.grid_mm) { ctx.moveTo(0, y); ctx.lineTo(state.document.width_mm, y); } ctx.stroke();
    }
    const box = marginBox();
    if (box.guide.left > 1e-4 || box.guide.right > 1e-4 || box.guide.top > 1e-4 || box.guide.bottom > 1e-4) {
      ctx.save();
      ctx.fillStyle = pal.marginMask;
      if (box.guide.left > 0) ctx.fillRect(0, 0, box.x_mm, state.document.height_mm);
      if (box.guide.right > 0) ctx.fillRect(box.x_mm + box.width_mm, 0, state.document.width_mm - box.x_mm - box.width_mm, state.document.height_mm);
      if (box.guide.top > 0) ctx.fillRect(box.x_mm, 0, box.width_mm, box.y_mm);
      if (box.guide.bottom > 0) ctx.fillRect(box.x_mm, box.y_mm + box.height_mm, box.width_mm, state.document.height_mm - box.y_mm - box.height_mm);
      ctx.setLineDash([4 / factor, 3 / factor]); ctx.strokeStyle = pal.marginStroke; ctx.lineWidth = 1 / factor;
      ctx.strokeRect(box.x_mm, box.y_mm, box.width_mm, box.height_mm);
      ctx.restore();
    }
    const activeProfile = getMarginContext?.()?.profile;
    if (activeProfile?.media_shape === 'round') {
      const cx = state.document.width_mm / 2, cy = state.document.height_mm / 2;
      const r = Math.min(state.document.width_mm, state.document.height_mm) / 2;
      ctx.save();
      ctx.fillStyle = pal.marginMask;
      ctx.beginPath();
      ctx.rect(0, 0, state.document.width_mm, state.document.height_mm);
      ctx.arc(cx, cy, r, 0, Math.PI * 2, true);
      ctx.fill('evenodd');
      ctx.setLineDash([4 / factor, 3 / factor]); ctx.strokeStyle = pal.marginStroke; ctx.lineWidth = 1 / factor;
      ctx.beginPath(); ctx.arc(cx, cy, r, 0, Math.PI * 2); ctx.stroke();
      const holeMm = Number(activeProfile.center_hole_no_print_mm);
      if (Number.isFinite(holeMm) && holeMm > 0) {
        const hr = Math.min(r * 0.9, holeMm / 2);
        ctx.fillStyle = 'rgba(180,83,9,0.09)';
        ctx.beginPath(); ctx.arc(cx, cy, hr, 0, Math.PI * 2); ctx.fill();
        ctx.strokeStyle = '#b4530999'; ctx.stroke();
        ctx.fillStyle = '#92400e'; ctx.font = `${9 * dpr / factor}px sans-serif`;
        ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
        ctx.fillText('中心禁打区', cx, cy);
      }
      ctx.restore();
    }
    for (const region of state.document.guide_regions || []) {
      if (![region.x_mm, region.y_mm, region.width_mm, region.height_mm].every(Number.isFinite)) continue;
      ctx.save(); ctx.setLineDash([3 / factor, 3 / factor]); ctx.strokeStyle = pal.guideStroke; ctx.lineWidth = 1 / factor; ctx.strokeRect(region.x_mm, region.y_mm, region.width_mm, region.height_mm);
      ctx.fillStyle = pal.guideText; ctx.font = `${10 * dpr / factor}px sans-serif`; ctx.fillText(String(region.name || ''), region.x_mm + 2 / factor, region.y_mm + 12 * dpr / factor); ctx.restore();
    }
    drawGuidesOverlay(ctx, state.document, {
      factor,
      visible: state.guidesVisible !== false,
      previewGuide: dragging?.kind === 'guide' ? dragging.preview : previewGuide,
      activeGuides: dragging?.snappedGuides || [],
      palette: pal,
    });
    for (const o of selected(state)) {
      ctx.save(); ctx.translate(o.x_mm + o.width_mm / 2, o.y_mm + o.height_mm / 2); ctx.rotate(o.rotation * Math.PI / 180);
      ctx.strokeStyle = o.locked ? pal.locked : pal.selection; ctx.lineWidth = 1.5 / factor; ctx.setLineDash(o.locked ? [3 / factor, 3 / factor] : []); ctx.strokeRect(-o.width_mm / 2, -o.height_mm / 2, o.width_mm, o.height_mm); ctx.restore();
    }
    const unlockedSel = selected(state, true);
    const bounds = selectionBounds(unlockedSel);
    if (bounds) {
      const { x_mm: x, y_mm: y, width_mm: w, height_mm: h } = bounds, size = 7 * dpr / factor;
      const sizeLocked = isSelectionSizeLocked(state.document, unlockedSel);
      ctx.strokeStyle = pal.selection; ctx.fillStyle = '#fff'; ctx.lineWidth = 1.3 / factor; ctx.setLineDash([]);
      if (!sizeLocked) {
        [[x, y], [x + w, y], [x, y + h], [x + w, y + h]].forEach(([hx, hy]) => { ctx.fillRect(hx - size / 2, hy - size / 2, size, size); ctx.strokeRect(hx - size / 2, hy - size / 2, size, size); });
      }
      ctx.beginPath(); ctx.moveTo(x + w / 2, y); ctx.lineTo(x + w / 2, y - size * 2); ctx.stroke(); ctx.beginPath(); ctx.arc(x + w / 2, y - size * 2, size / 2, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
    }
    if (dragging?.kind === 'marquee') { const p = dragging.current; ctx.fillStyle = pal.marqueeFill; ctx.strokeStyle = pal.selection; ctx.lineWidth = 1 / factor; ctx.fillRect(dragging.start.x, dragging.start.y, p.x - dragging.start.x, p.y - dragging.start.y); ctx.strokeRect(dragging.start.x, dragging.start.y, p.x - dragging.start.x, p.y - dragging.start.y); }
    ctx.restore();
  }
  async function redraw({ interactive = false } = {}) {
    if (settleTimer !== null) { clearTimeout(settleTimer); settleTimer = null; }
    const id = ++renderId; drawOverlay();
    try {
      const fullScale = targetViewScale(false);
      const viewScale = interactive ? Math.min(fullScale, targetViewScale(true)) : fullScale;
      requestedViewScale = viewScale;
      const result = await renderDocument(state.document, { api, ...getRow(), draft: true, barcodeTypes: state.barcodeTypes, viewScale, encodePng: false });
      if (id !== renderId) return;
      const preview = currentTapePreview();
      const cssWidth = parseFloat(canvas.style?.width) || state.document.width_mm * CSS_PX_PER_MM * state.zoom;
      paintCanvasWithTapePreview(canvas, result.canvas, preview, { cssWidth });
      canvas.setAttribute?.('aria-label', preview.active && preview.label ? `标签画布（${preview.label}）` : '标签画布');
      latestImage = result; drawOverlay();
      onChange?.({ previewOnly: true, warnings: result.warnings });
      if (interactive && viewScale < fullScale - 1e-3) scheduleSettle();
    } catch (error) {
      if (id === renderId) {
        requestedViewScale = null;
        onChange?.({ previewOnly: true, error: error.message });
      }
    }
  }
  function scheduleInteractiveRedraw() {
    drawOverlay();
    if (typeof requestAnimationFrame !== 'function') { redraw({ interactive: true }); return; }
    if (interactivePending) return;
    interactivePending = true;
    interactiveFrame = requestAnimationFrame(() => {
      interactiveFrame = null;
      interactivePending = false;
      redraw({ interactive: true });
    });
  }
  function syncView({ interactive = false } = {}) {
    drawOverlay();
    let fullScale;
    try { fullScale = targetViewScale(false); }
    catch { if (!interactive) redraw({ interactive: false }); return; }
    if (requestedViewScale !== null && Math.abs(fullScale - requestedViewScale) <= VIEW_SCALE_EPSILON) {
      if (settleTimer !== null) { clearTimeout(settleTimer); settleTimer = null; }
      return;
    }
    if (interactive) scheduleSettle();
    else redraw({ interactive: false });
  }
  const stopWatchingDpr = watchDevicePixelRatio(() => {
    if (state.active === false) return;
    onDprChange?.();
    syncView({ interactive: false });
  }, win);
  overlay.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return; overlay.focus(); const p = point(event), objects = selected(state, true), bounds = selectionBounds(objects), hitSize = 9 / (3.7795 * state.zoom);
    let kind = 'move', corner = null;
    if (bounds) {
      const x = bounds.x_mm, y = bounds.y_mm, w = bounds.width_mm, h = bounds.height_mm;
      if (!isSelectionSizeLocked(state.document, objects)) {
        corner = [['nw', x, y], ['ne', x + w, y], ['sw', x, y + h], ['se', x + w, y + h]].find(([, hx, hy]) => Math.hypot(p.x - hx, p.y - hy) < hitSize);
      }
      if (corner) kind = 'resize';
      else if (Math.hypot(p.x - x - w / 2, p.y - y + hitSize * 14 / 9) < hitSize) kind = 'rotate';
    }
    if (!corner && kind !== 'rotate') {
      const hit = hitObject(state.document, p);
      if (hit) {
        const group = expandGroups(state, new Set([hit.id]));
        if (event.shiftKey) { const remove = state.selection.has(hit.id); group.forEach((id) => remove ? state.selection.delete(id) : state.selection.add(id)); }
        else if (!state.selection.has(hit.id)) state.selection = group;
        if (hit.locked) { onSelection(); drawOverlay(); return; }
      } else {
        const guideHit = state.guidesVisible !== false && !state.document.guides_locked
          ? hitGuide(state.document.guides, p, 5 / (CSS_PX_PER_MM * state.zoom))
          : null;
        if (guideHit) {
          dragging = { kind: 'guide', guideId: guideHit.id, axis: guideHit.axis, preview: { ...guideHit, inside: true }, before: snapshot(state) };
          overlay.setPointerCapture(event.pointerId); drawOverlay(); onDprChange?.(); return;
        }
        if (!event.shiftKey) state.selection.clear(); kind = 'marquee';
      }
    }
    dragging = { kind, corner: corner?.[0], start: p, current: p, before: snapshot(state), original: structuredClone(selected(state, true)), bounds: selectionBounds(selected(state, true)), priorSelection: new Set(state.selection), snappedGuides: [] };
    overlay.setPointerCapture(event.pointerId); onSelection(); drawOverlay();
  });
  overlay.addEventListener('pointermove', (event) => {
    const p = point(event);
    if (!dragging) {
      const g = state.guidesVisible !== false && !state.document.guides_locked && !hitObject(state.document, p)
        ? hitGuide(state.document.guides, p, 5 / (CSS_PX_PER_MM * state.zoom))
        : null;
      overlay.style.cursor = g ? (g.axis === 'x' ? 'ew-resize' : 'ns-resize') : '';
      return;
    }
    const d = dragging; d.current = p;
    if (d.kind === 'guide') {
      const pos = d.axis === 'x' ? p.x : p.y, max = d.axis === 'x' ? state.document.width_mm : state.document.height_mm;
      d.preview = { id: d.guideId, axis: d.axis, pos_mm: pos, inside: Number.isFinite(pos) && pos >= 0 && pos <= max };
      drawOverlay(); onDprChange?.(); return;
    }
    if (d.kind === 'marquee') { drawOverlay(); return; }
    const dx = p.x - d.start.x, dy = p.y - d.start.y, b = d.bounds; if (!b) return;
    const activeGuides = !event.altKey && state.guidesVisible !== false ? (state.document.guides || []) : [];
    const snapThreshold = 5 / (CSS_PX_PER_MM * state.zoom);
    d.snappedGuides = [];
    if (d.kind === 'move') {
      const moved = moveSelectionWithSnap(state.document, d.original, b, dx, dy, {
        grid: state.grid && !event.altKey,
        gridMm: state.grid_mm,
        marginBox: !event.altKey ? marginBox() : null,
        marginThresholdMm: snapThreshold,
        guides: activeGuides,
        guideThresholdMm: snapThreshold,
      });
      d.snappedGuides = moved.snappedGuides || [];
    } else if (d.kind === 'resize') {
      const resized = resizeSelectionFromCorner(state.document, d.original, b, d.corner, dx, dy, {
        proportional: event.shiftKey,
        guides: activeGuides,
        guideThresholdMm: snapThreshold,
      });
      d.snappedGuides = resized?.snappedGuides || [];
    } else if (d.kind === 'rotate') {
      const cx = b.x_mm + b.width_mm / 2, cy = b.y_mm + b.height_mm / 2;
      const delta = (Math.atan2(p.y - cy, p.x - cx) - Math.atan2(d.start.y - cy, d.start.x - cx)) * 180 / Math.PI;
      const applied = event.shiftKey ? Math.round(delta / 15) * 15 : delta, radians = applied * Math.PI / 180;
      for (const old of d.original) {
        const object = state.document.objects.find((o) => o.id === old.id); if (!object) continue;
        const ox = old.x_mm + old.width_mm / 2 - cx, oy = old.y_mm + old.height_mm / 2 - cy;
        object.x_mm = cx + ox * Math.cos(radians) - oy * Math.sin(radians) - old.width_mm / 2; object.y_mm = cy + ox * Math.sin(radians) + oy * Math.cos(radians) - old.height_mm / 2; object.rotation = old.rotation + applied;
      }
    }
    scheduleInteractiveRedraw(); onSelection(true);
  });
  function finish(event, cancel = false) {
    if (!dragging) return; const d = dragging; dragging = null;
    cancelScheduled();
    if (d.kind === 'guide') {
      if (!cancel) {
        const res = resolveGuideDrop(state.document.guides, {
          id: d.guideId,
          axis: d.axis,
          posMm: d.preview?.pos_mm,
          maxMm: d.axis === 'x' ? state.document.width_mm : state.document.height_mm,
        });
        if (res.action !== 'noop') {
          state.document.guides = res.guides;
          remember(state, d.before);
          onChange?.({ noRender: true });
        }
      }
      if (overlay.hasPointerCapture(event.pointerId)) overlay.releasePointerCapture(event.pointerId);
      drawOverlay(); onDprChange?.(); return;
    }
    if (cancel) state.document = d.before.document;
    else if (d.kind === 'marquee') {
      const left = Math.min(d.start.x, d.current.x), top = Math.min(d.start.y, d.current.y), right = Math.max(d.start.x, d.current.x), bottom = Math.max(d.start.y, d.current.y);
      state.document.objects.forEach((o) => { if (!o.hidden && o.x_mm >= left && o.y_mm >= top && o.x_mm + o.width_mm <= right && o.y_mm + o.height_mm <= bottom) state.selection.add(o.id); }); state.selection = expandGroups(state, state.selection);
    } else if (JSON.stringify(d.before.document) !== JSON.stringify(state.document)) remember(state, d.before);
    if (overlay.hasPointerCapture(event.pointerId)) overlay.releasePointerCapture(event.pointerId); onSelection(); onChange?.({ commit: true }); redraw({ interactive: false });
  }
  overlay.addEventListener('pointerup', (event) => finish(event)); overlay.addEventListener('pointercancel', (event) => finish(event, true));
  overlay.addEventListener('dblclick', (event) => { if (event.button === 0) onDoubleClick?.(point(event), event); });
  function setPreviewGuide(guide) { previewGuide = guide; drawOverlay(); onDprChange?.(); }
  function getPreviewGuide() { return dragging?.kind === 'guide' ? dragging.preview : previewGuide; }
  function dispose() { cancelScheduled(); stopWatchingDpr(); }
  return { redraw, drawOverlay, syncView, getLatest: () => latestImage, getTapePreview: () => currentTapePreview(), clientToPoint, setPreviewGuide, getPreviewGuide, dispose };
}
