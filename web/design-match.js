import { models, tapeWidthText } from './app-common.js';
import { esc } from './editor-model.js';
import { crossHeightMm, feedLengthMm, feedMargins, hasExplicitMargins } from './editor-page.js';
import { buildEditorHash, canOpenPrinterInEditor, colorModeForCapability, printerColorCapability } from './editor-routing.js';
import { documentContentHints, jobCutStatus, printContentHints } from './print-settings.js';
import { bindFoldState, command, foldAttrs, info, switchRow, tip } from './ui.js';

const UNIFIED_COLOR_MODES = Object.freeze(['monochrome', 'bicolor_black_red', 'full_color']);
const LIMITED_BARCODES = new Set(['CODE_128', 'GS1_128', 'CODE_39', 'EAN_13', 'EAN_8', 'UPC_A', 'UPC_E', 'CODABAR', 'ITF']);

function unwrapDesignDocument(input) {
  if (!input || typeof input !== 'object') return null;
  if (input.snapshot?.document && typeof input.snapshot.document === 'object') return input.snapshot.document;
  if (input.document && typeof input.document === 'object') return input.document;
  return input;
}

function validTapeWidthMm(value) {
  const n = Number(value);
  return Number.isInteger(n) && n >= 1 && n <= 255 ? n : null;
}

function readAxisFeedMargin(margins, verticalAxis) {
  if (!margins || typeof margins !== 'object' || Array.isArray(margins)) return null;
  const start = Number(verticalAxis ? margins.top : margins.left);
  const end = Number(verticalAxis ? margins.bottom : margins.right);
  const a = Number.isFinite(start) && start >= 0 ? start : 0;
  const b = Number.isFinite(end) && end >= 0 ? end : 0;
  return Math.min(a, b);
}

function isNonWhiteSolidColor(color) {
  if (typeof color !== 'string') return false;
  const norm = color.trim().toLowerCase();
  if (!norm || norm === 'none' || norm === 'transparent' || norm === 'white' || norm === '#fff' || norm === '#ffffff') {
    return false;
  }
  return true;
}

/** Detects schema version (1, 2, or 3) of a document or template record. */
function designSchemaVersion(docOrRecord) {
  const doc = unwrapDesignDocument(docOrRecord);
  if (!doc) return 1;
  if (doc.schema_version === 3) return 3;
  if (doc.schema_version === 2) return 2;
  if (doc.canvas && typeof doc.canvas === 'object') {
    if ('length_mm' in doc.canvas && typeof doc.canvas.length_mm === 'number') return 2;
    if ('height_mm' in doc.canvas && typeof doc.canvas.height_mm === 'number') return 3;
  }
  return 1;
}

/** Extracts print content hints from v1, v2, or v3 documents/templates. */
function designContentHints(docOrRecord) {
  const doc = unwrapDesignDocument(docOrRecord);
  if (!doc) return printContentHints({ bitmap_images: 0, solid_fills: 0, limited_barcodes: 0 });
  const version = designSchemaVersion(doc);
  if (version === 1) {
    return Array.isArray(doc.objects)
      ? documentContentHints(doc)
      : printContentHints({ bitmap_images: 0, solid_fills: 0, limited_barcodes: 0 });
  }
  const hints = { bitmap_images: 0, solid_fills: 0, limited_barcodes: 0 };
  if (doc.background?.kind === 'image') hints.bitmap_images += 1;
  for (const object of Array.isArray(doc.objects) ? doc.objects : []) {
    if (!object || object.hidden === true || object.visible === false) continue;
    if (object.type === 'image') hints.bitmap_images += 1;
    if (object.type === 'barcode' && LIMITED_BARCODES.has(object.symbology)) hints.limited_barcodes += 1;
    if (version === 2 && object.type === 'shape' && object.fill?.kind === 'solid' && isNonWhiteSolidColor(object.fill.color)) {
      hints.solid_fills += 1;
    } else if (
      version === 3
      && object.type === 'shape'
      && (!object.fill_pattern || object.fill_pattern === 'solid')
      && isNonWhiteSolidColor(object.fill_color)
    ) {
      hints.solid_fills += 1;
    }
  }
  hints.bitmap_images = Math.min(200, hints.bitmap_images);
  hints.solid_fills = Math.min(200, hints.solid_fills);
  hints.limited_barcodes = Math.min(200, hints.limited_barcodes);
  return printContentHints(hints);
}

/**
 * Normalizes geometry, margins, tape width, color mode, and content hints for v1, v2, and v3 designs.
 * Accepts either a bare document or a `{ document }` / `{ snapshot: { document } }` record.
 */
function extractDesignSpec(docOrRecord) {
  const doc = unwrapDesignDocument(docOrRecord);
  const version = designSchemaVersion(doc);
  if (!doc) {
    return {
      schemaVersion: 1,
      colorMode: 'monochrome',
      lengthMm: 0,
      heightMm: 0,
      feedMarginMm: null,
      tapeWidthMm: null,
      content: printContentHints({ bitmap_images: 0, solid_fills: 0, limited_barcodes: 0 }),
    };
  }
  if (version === 2) {
    const canvas = doc.canvas || {};
    const vertical = canvas.orientation === 'vertical';
    const lengthMm = Number(canvas.length_mm) || 0;
    const heightMm = Number(canvas.width_mm) || 0;
    const margins = canvas.margin_mm || canvas.margins_mm || null;
    const colorMode = doc.color_mode === 'bicolor_black_red' ? 'bicolor_black_red' : 'full_color';
    return {
      schemaVersion: 2,
      colorMode,
      lengthMm,
      heightMm,
      feedMarginMm: readAxisFeedMargin(margins, vertical),
      tapeWidthMm: validTapeWidthMm(doc.media_width_mm ?? canvas.width_mm),
      content: designContentHints(doc),
    };
  }
  if (version === 3) {
    const canvas = doc.canvas || {};
    const portrait = canvas.orientation === 'portrait';
    const widthMm = Number(canvas.width_mm) || 0;
    const canvasHeightMm = Number(canvas.height_mm) || 0;
    const lengthMm = portrait ? canvasHeightMm : widthMm;
    const heightMm = portrait ? widthMm : canvasHeightMm;
    const margins = canvas.margins_mm || canvas.margin_mm || null;
    const colorMode = UNIFIED_COLOR_MODES.includes(doc.color_mode) ? doc.color_mode : 'monochrome';
    return {
      schemaVersion: 3,
      colorMode,
      lengthMm,
      heightMm,
      feedMarginMm: readAxisFeedMargin(margins, portrait),
      tapeWidthMm: validTapeWidthMm(
        doc.media_width_mm ?? canvas.media_width_mm ?? (colorMode === 'monochrome' ? null : heightMm),
      ),
      content: designContentHints(doc),
    };
  }
  const fm = feedMargins(doc);
  return {
    schemaVersion: 1,
    colorMode: 'monochrome',
    lengthMm: feedLengthMm(doc),
    heightMm: crossHeightMm(doc),
    feedMarginMm: hasExplicitMargins(doc) ? Math.min(fm.start, fm.end) : null,
    tapeWidthMm: validTapeWidthMm(doc.media_width_mm),
    content: designContentHints(doc),
  };
}

/** Builds the strict `POST /api/print/match-design` payload for a v1, v2, or v3 design. */
function designMatchRequirements(
  docOrRecord,
  { width = 'design', family = 'ordinary', mode = '', cutMode = '', requireHalfCut = false } = {},
) {
  const spec = extractDesignSpec(docOrRecord);
  const tape_width_mm = width === 'design' ? spec.tapeWidthMm : width ? Number(width) : null;
  return {
    length_mm: spec.lengthMm,
    ...(spec.feedMarginMm !== null ? { feed_margin_mm: spec.feedMarginMm } : {}),
    height_mm: spec.heightMm,
    tape_width_mm,
    family,
    mode: mode || null,
    cut_mode: cutMode || null,
    require_half_cut: Boolean(requireHalfCut),
    content: spec.content,
  };
}

/** Builds the unified editor hash for opening a matched printer with an optional template or draft. */
function unifiedEditorHashForMatchedDesign(candidateOrPrinter, { templateId = null, draftId = null, colorMode = null } = {}) {
  const printerId = candidateOrPrinter?.printer_id || candidateOrPrinter?.id || null;
  let resolvedMode = UNIFIED_COLOR_MODES.includes(colorMode) ? colorMode : null;
  if (!resolvedMode && candidateOrPrinter && canOpenPrinterInEditor(candidateOrPrinter)) {
    resolvedMode = colorModeForCapability(printerColorCapability(candidateOrPrinter));
  }
  return buildEditorHash('unified', { printerId, colorMode: resolvedMode, draftId, templateId });
}

// The design is still in millimetres. Only the chosen head/feed DPI is used for rendering.
export function nativePieceGeometry(piece, profile) {
  if (!profile) return { width: piece.width, height: piece.height, bottomPadding: 0 };
  if (profile.upright_bitmap) {
    const maxW = profile.max_bitmap_width_dots || profile.printable_height_points;
    const maxH = profile.max_bitmap_height_dots || profile.max_length_dots;
    if (piece.width < 1 || piece.height < 1 || piece.width > maxW || piece.height > maxH) {
      console.debug('piece size exceeds label range', { width: piece.width, height: piece.height, maxW, maxH });
      throw new Error('该张尺寸超出标签范围');
    }
    if (piece.width * piece.height > 16_000_000) {
      console.debug('piece pixels exceed limit', piece.width * piece.height);
      throw new Error('图片尺寸过大，请缩小后重试');
    }
    return { width: piece.width, height: piece.height, bottomPadding: 0 };
  }
  const height = profile.printable_height_points;
  if (piece.height > height || piece.width < profile.min_length_dots || piece.width > profile.max_length_dots) {
    throw new Error('该张尺寸超出范围，请调整标签尺寸');
  }
  if (piece.width * height > 16_000_000) {
    console.debug('piece pixels exceed limit', piece.width * height);
    throw new Error('图片尺寸过大，请缩小后重试');
  }
  return { width: piece.width, height, bottomPadding: height - piece.height };
}

export async function padMonochromePage(result, geometry) {
  if (!geometry.bottomPadding) return result.png_base64;
  const image = new Image();
  image.src = `data:image/png;base64,${result.png_base64}`;
  await image.decode();
  if (image.naturalWidth !== geometry.width || image.naturalHeight !== geometry.height - geometry.bottomPadding) {
    throw new Error('黑白图片与设计尺寸不符');
  }
  const canvas = document.createElement('canvas');
  canvas.width = geometry.width; canvas.height = geometry.height;
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#fff'; ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.imageSmoothingEnabled = false; ctx.drawImage(image, 0, 0);
  return canvas.toDataURL('image/png').split(',')[1];
}

export function mountDesignMatch({ container, api, getDocument, onSelect, isLocked, getTemplateId = null, getDraftId = null }) {
  container.innerHTML = `<details class="fold" ${foldAttrs('ed-match:match')}><summary>匹配适用设备 ${info('按尺寸与耗材筛选设备，按排队排序')}</summary>
    <div class="pane-grid">
      <label>耗材<select data-dm="family"><option value="ordinary">普通标签带</option><option value="ribbon">缎带</option><option value="iron_on">布带 / 烫印带</option></select></label>
      <label>带宽<select data-dm="width"><option value="design">按纸面设定</option><option value="">不限</option>${[4,6,9,12,18,24,36,50,62].map(w=>`<option value="${w}">${w} mm</option>`).join('')}</select></label>
      <label>速度与品质<select data-dm="mode"><option value="">自动</option><option value="slow">低速</option><option value="medium">中速</option><option value="fast">高速</option><option value="high_quality">高品质</option><option value="high_resolution">高分辨率</option></select></label>
      <label>切割方式<select data-dm="cut"><option value="">自动</option><option value="each_label">全切</option><option value="after_job">结束后切断</option><option value="none">不切割</option></select></label>
    </div>
    ${switchRow({ label: '需要半切', attrs: 'data-dm="half"' })}
    <div class="pane-actions">${command({ icon: 'search', text: '重新匹配', attrs: 'data-dm="find"' })}</div>
    <p class="sub" data-dm="message" role="status"></p><div data-dm="rows"></div></details>`;
  bindFoldState(container);
  const field = name => container.querySelector(`[data-dm="${name}"]`);
  let rows = [], reviewed = '', chosen = null, version = 0;
  function requirements() {
    return designMatchRequirements(getDocument(), {
      width: field('width').value,
      family: field('family').value,
      mode: field('mode').value,
      cutMode: field('cut').value,
      requireHalfCut: field('half').checked,
    });
  }
  function render(items, selectedId) {
    if (!items.length) return '<p class="sub">无已登记设备</p>';
    const html = items.map((row, index) => {
      if (!row.eligible) return `<li${tip(row.reasons.join('\n'))}><div class="list-main"><strong>${esc(row.name)}</strong><span class="sub">不适用</span></div></li>`;
      const { profile } = row;
      const cut = jobCutStatus(row.settings);
      const detail = `${row.model} · ${profile.label}\n${profile.feed_dpi} × ${profile.head_dpi} dpi\n${cut}`;
      return `<li${tip(detail)}><div class="list-main"><strong>${esc(row.name)}${row.printer_id === selectedId ? ' · 推荐' : ''}</strong><span class="sub">${esc(tapeWidthText({ ...row, adapter: row.profile?.adapter }))} mm · 排队 ${row.queue_pages} 张</span></div>
      <button type="button" data-match-choice="${index}">选用</button></li>`;
    }).join('');
    return `<ul class="list">${html}</ul>`;
  }
  async function find() {
    const ticket = ++version;
    field('find').classList.add('spinning'); field('rows').replaceChildren();
    try {
      if (isLocked?.()) throw new Error('请先处理未确认的打印请求');
      const body = requirements();
      const context = JSON.stringify(body);
      const result = await api('/api/print/match-design', 'POST', body);
      if (ticket !== version || context !== JSON.stringify(requirements())) return;
      reviewed = context; rows = result.candidates;
      field('rows').innerHTML = render(rows, result.selected_printer_id);
      field('message').textContent = result.selected_printer_id ? '' : '无适用设备';
    } catch (error) { if (ticket === version) field('message').textContent = error.message; }
    finally { if (ticket === version) field('find').classList.remove('spinning'); }
  }
  function refreshWidthLabels() {
    const native = models().filter((m) => m.native && Array.isArray(m.widths));
    if (!native.length) return;
    for (const option of field('width').options) {
      const code = Number(option.value);
      if (!Number.isFinite(code) || code <= 0) continue;
      const labels = [...new Set(native.filter((m) => m.widths.includes(code)).map((m) => tapeWidthText(m, code)))];
      if (labels.length) option.textContent = `${labels.sort((a, b) => Number(a) - Number(b)).join(' / ')} mm`;
    }
  }
  // Criteria changes search again by themselves; opening the section runs the first search.
  for (const input of container.querySelectorAll('select,input')) input.addEventListener('change', find);
  container.querySelector('details').addEventListener('toggle', (event) => { if (event.target.open) { refreshWidthLabels(); find(); } });
  field('find').onclick = find;
  field('rows').onclick = async event => {
    const button = event.target.closest('button[data-match-choice]');
    if (!button || button.disabled) return;
    button.disabled = true;
    try {
      const row = rows[Number(button.dataset.matchChoice)];
      if (isLocked?.() || !row?.eligible || reviewed !== JSON.stringify(requirements())) { await find(); throw new Error('条件已变化，已重新匹配，请重选'); }
      const selectTicket = version;
      if (onSelect) {
        await onSelect(row);
        if (selectTicket !== version) return;
      } else if (typeof location !== 'undefined') {
        const spec = extractDesignSpec(getDocument());
        location.hash = unifiedEditorHashForMatchedDesign(row, {
          templateId: getTemplateId?.() || null,
          draftId: getDraftId?.() || null,
          colorMode: spec.colorMode,
        });
      }
      chosen = { id: row.printer_id, signature: row.media_signature, target: row.target_fingerprint, context: JSON.stringify(requirements()) };
      field('message').textContent = `已选用 ${row.name}`;
    } catch (error) { field('message').textContent = error.message; }
    finally { button.disabled = false; }
  };
  const details = () => container.querySelector('details');
  return {
    isOpen: () => Boolean(details()?.open),
    refreshIfOpen({ force = false } = {}) {
      if (!details()?.open) { reviewed = ''; return; }
      if (isLocked?.()) return;
      const context = JSON.stringify(requirements());
      if (force || context !== reviewed) find();
    },
    reset() {
      ++version; rows = []; reviewed = ''; chosen = null;
      field('find')?.classList.remove('spinning');
      field('rows')?.replaceChildren();
      if (field('message')) field('message').textContent = '';
    },
    clearSelection() { chosen = null; },
    selected() { return chosen?.id ?? null; },
    validateSelected({ printer_id, media_signature, target_fingerprint }) {
      if (chosen && (printer_id !== chosen.id || media_signature !== chosen.signature || target_fingerprint !== chosen.target || chosen.context !== JSON.stringify(requirements()))) {
        throw new Error('设备或耗材已变化，请重新匹配');
      }
    },
  };
}

Object.assign(mountDesignMatch, {
  designSchemaVersion,
  designContentHints,
  extractDesignSpec,
  designMatchRequirements,
  unifiedEditorHashForMatchedDesign,
});
