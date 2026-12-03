import { clone, uuid } from './editor-model.js';
import { formatLabelLength, formatLabelLengthWithUnit, formatLabelLengthWithUnitCeil } from './editor-page.js';
import {
  QUICK_PRINT_BW_SETTINGS,
  applyPreviewLeadingPad,
  computeLiveQuickPreCutPad,
  preCutBadgeDescriptor,
} from './epson-precut-ui.js';
import { mountPrintSettings, printSettingsSummary, base64Bytes, jobName } from './print-settings.js';
import { prepareNativeJob, nativeDisplayPage, nativePreviewUsageSummary, pageCutStatus, cutStatusBadge, createNativeSubmission } from './editor-native-print.js';
import { editorRouteForPrinter, monoEditorPrinterSupport, preferredMonoPrinter } from './editor-routing.js';
import { mountPrintPool, poolPreviewHtml, canSubmitNative } from './print-pool.js';
import { PRIMARY_VARIANT_ID, prepareQuickVariants, splitPlanHtml, variantTabsHtml } from './print-pool-variants.js';
import {
  preferredPrinter, previewTargetLabel, quickContinuousLengthRestore,
  quickPrinterHint, sortPrintersForSelect,
} from './printer-linkage.js';
import { AUTO_QUERY_AGE, emptyState, isNative, printerDeviceIssues, printerStatusBadge } from './app-common.js';
import { setIssues } from './issues.js';
import { command, confirmBox, info, mountArtSelect, noticeSource, setFormError, setMessage, switchRow, tip } from './ui.js';

export function quickContentHints(source, filename = '') { return { bitmap_images: source === 'file' && /\.png$/i.test(filename) ? 1 : 0 }; }
export function nativeImageSize(width, height, profile) {
  if (profile?.upright_bitmap) {
    const maxW = profile.max_bitmap_width_dots || profile.printable_height_points;
    const maxH = profile.max_bitmap_height_dots || profile.max_length_dots;
    const dpmm = profile.dots_per_mm || (profile.head_dpi === 600 ? 24 : profile.head_dpi === 300 ? 12 : 8);
    if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width < 1 || width > maxW || height < 1 || height > maxH || width > 20000 || height > 20000 || width * height > 16000000) {
      console.debug('[quick-print] upright image size out of bounds', { width, height, maxW, maxH });
      throw new Error('图片尺寸超出范围');
    }
    return { width_mm: width / dpmm, height_mm: height / dpmm };
  }
  if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width < profile.min_length_dots || width > profile.max_length_dots || height !== profile.printable_height_points || width > 20000 || height > 20000 || width * height > 16000000) {
    console.debug('[quick-print] image size mismatch', { width, height, expectedHeight: profile.printable_height_points, minLen: profile.min_length_dots, maxLen: profile.max_length_dots });
    throw new Error('图片尺寸与设备不符');
  }
  return { width_mm: width / profile.feed_dpi * 25.4, height_mm: height / profile.head_dpi * 25.4 };
}
export function renderQuickText(canvas, { text, length_mm, font_mm, align, profile }) {
  if (profile?.upright_bitmap) {
    if (!Number.isFinite(font_mm) || font_mm < 1 || font_mm > 60 || !['left', 'center', 'right'].includes(align)) throw new Error('字号或对齐设置无效');
    const dpmm = profile.dots_per_mm || (profile.head_dpi === 600 ? 24 : profile.head_dpi === 300 ? 12 : 8);
    const width = profile.max_bitmap_width_dots || profile.printable_height_points;
    const height = profile.max_bitmap_height_dots || profile.max_length_dots;
    const physical = nativeImageSize(width, height, profile);
    canvas.width = width; canvas.height = height;
    const ctx = canvas.getContext('2d');
    ctx.fillStyle = '#fff'; ctx.fillRect(0, 0, width, height);
    const font = font_mm * dpmm, lineHeight = font * 1.2, padding = Math.max(8, Math.round(dpmm * 1.5)), lines = String(text).trim().split(/\r?\n/);
    ctx.font = `${font}px "Microsoft YaHei", "PingFang SC", sans-serif`; ctx.fillStyle = '#000'; ctx.textAlign = align; ctx.textBaseline = 'middle';
    const overflow = lines.length * lineHeight > height - 2 * padding || lines.some((line) => ctx.measureText(line).width > width - 2 * padding);
    const x = align === 'left' ? padding : align === 'right' ? width - padding : width / 2;
    lines.forEach((line, index) => ctx.fillText(line, x, height / 2 + (index - (lines.length - 1) / 2) * lineHeight));
    return { width, height, ...physical, overflow };
  }
  if (![length_mm, font_mm, profile.feed_dpi, profile.head_dpi].every(Number.isFinite) || length_mm < 1 || length_mm > 1000 || font_mm < 1 || font_mm > 24 || !['left', 'center', 'right'].includes(align)) throw new Error('长度、字号或对齐设置无效');
  const width = Math.round(length_mm / 25.4 * profile.feed_dpi), height = profile.printable_height_points;
  const physical = nativeImageSize(width, height, profile);
  canvas.width = width; canvas.height = height;
  const ctx = canvas.getContext('2d'), factor = profile.feed_dpi / profile.head_dpi, logicalWidth = width / factor;
  ctx.fillStyle = '#fff'; ctx.fillRect(0, 0, width, height); ctx.save(); ctx.scale(factor, 1);
  const font = font_mm / 25.4 * profile.head_dpi, lineHeight = font * 1.2, padding = 10, lines = String(text).trim().split(/\r?\n/);
  ctx.font = `${font}px "Microsoft YaHei", "PingFang SC", sans-serif`; ctx.fillStyle = '#000'; ctx.textAlign = align; ctx.textBaseline = 'middle';
  const overflow = lines.length * lineHeight > height - 2 * padding || lines.some((line) => ctx.measureText(line).width > logicalWidth - 2 * padding);
  const x = align === 'left' ? padding : align === 'right' ? logicalWidth - padding : logicalWidth / 2;
  lines.forEach((line, index) => ctx.fillText(line, x, height / 2 + (index - (lines.length - 1) / 2) * lineHeight)); ctx.restore();
  return { width, height, ...physical, overflow };
}
export function nativeJobDescription(job) {
  if (!job.native) return null;
  let summary; try { summary = printSettingsSummary(job.native.settings); } catch { summary = '参数记录无法解析'; }
  return { label: '标签任务', quantity: `${job.native.source_pages} 张 / 共打印 ${job.native.output_pages} 张`, summary };
}
export async function submitLegacyQuickJob(api, request) {
  if (!request || Object.hasOwn(request, 'pages_base64') || Object.hasOwn(request, 'settings') || !['image/png', 'application/pdf', 'application/octet-stream'].includes(request.document_format) || typeof request.payload_base64 !== 'string') throw new Error('请求格式不匹配');
  return api('/api/jobs', 'POST', clone(request));
}

/** Shortest label, in whole millimetres (or fixed printable length for die-cut media), with a 2 mm margin on both ends. */
export function quickAutoLength(context, { text, font_mm, profile }) {
  if (Number.isSafeInteger(profile?.min_length_dots) && profile.min_length_dots === profile.max_length_dots) {
    return Number((profile.min_length_dots / profile.feed_dpi * 25.4).toFixed(3));
  }
  const font = font_mm / 25.4 * profile.head_dpi;
  context.font = `${font}px "Microsoft YaHei", "PingFang SC", sans-serif`;
  const widest = Math.max(0, ...String(text).trim().split(/\r?\n/).map((line) => context.measureText(line).width));
  const needed = Math.ceil((widest + 20) / profile.head_dpi * 25.4 + 4);
  const minimum = Math.ceil(profile.min_length_dots / profile.feed_dpi * 25.4), maximum = Math.floor(Math.min(1000, profile.max_length_dots / profile.feed_dpi * 25.4));
  return Math.max(minimum, 10, Math.min(maximum, needed));
}

export function quickPrinterOptionLabel(printer, baseLabel) {
  const support = monoEditorPrinterSupport(printer);
  const tag = support.switchRequired ? '彩色' : support.suggestColorEditor ? '黑红' : '';
  if (!tag || baseLabel.includes(tag)) return baseLabel;
  return baseLabel ? `${baseLabel} · ${tag}` : tag;
}

export function quickSwitchState(printer) {
  const support = monoEditorPrinterSupport(printer);
  if (support.switchRequired) {
    return {
      mode: 'required',
      hideTopEditButton: true,
      disableBodyInputs: true,
      bannerText: '彩色设备不支持快速打印',
      actionLabel: '去编辑',
      actionClass: 'primary',
      emptyPreviewText: '彩色设备不支持快速打印',
    };
  }
  if (support.suggestColorEditor) {
    return {
      mode: 'hint',
      hideTopEditButton: false,
      disableBodyInputs: false,
      bannerText: '黑红打印请去编辑',
      actionLabel: '去编辑',
      actionClass: 'link',
      emptyPreviewText: '',
    };
  }
  return {
    mode: 'none',
    hideTopEditButton: false,
    disableBodyInputs: false,
    bannerText: '',
    actionLabel: '',
    actionClass: '',
    emptyPreviewText: '',
  };
}

const quickMarkup = () => `
  <div class="page-head"><h1>快速打印</h1><div class="command-bar">${command({ icon: 'label', text: '去编辑', tipText: '在编辑页打开', attrs: 'id="quick-open-editor"' })}</div></div>
  <div class="card flush" id="quick-empty" hidden>${emptyState('', command({ icon: 'add', text: '添加设备', attrs: 'id="quick-add-printer" data-quick-add-printer', className: 'primary' }))}</div>
  <form id="job-form" class="quick-layout">
    <section class="card">
      <fieldset id="quick-inputs" class="plain">
        <div class="device-row"><div id="job-printer-host" class="quick-printer-host"></div><span id="quick-printer-issues" class="issue-host"></span></div>
        <p class="sub" id="printer-format-hint"></p>
        <div id="quick-editor-switch" class="editor-switch-bar" hidden></div>
        <fieldset id="quick-body-inputs" class="plain">
          <div class="pivot" role="tablist" aria-label="内容"><button id="label-tab" type="button" role="tab" aria-selected="true" aria-controls="label-controls" data-source="label">文字</button><button id="file-tab" type="button" role="tab" aria-selected="false" aria-controls="file-controls" tabindex="-1" data-source="file"${tip('发送打印文件')}>文件</button></div>
          <div id="label-controls" role="tabpanel" aria-labelledby="label-tab">
            <textarea id="label-text" rows="3" maxlength="500" placeholder="输入标签文字" aria-label="标签文字"></textarea>
            <div class="quick-grid">
              <label>长度 mm<input id="label-length" type="number" min="5" max="998" step="1" value="50"></label>
              ${switchRow({ id: 'label-auto-length', label: '自动', checked: true, tip: '按内容自动算长' })}
              <label id="label-width-field"${tip('直连自动同步')} >带宽 mm<select id="label-width"><option>4</option><option>6</option><option>9</option><option>12</option><option selected>18</option><option>24</option><option>36</option><option>50</option></select></label>
              <label>字号 mm<input id="label-font" type="number" min="1" max="24" step="0.5" value="4"></label>
              <label>对齐<select id="label-align"><option value="center">居中</option><option value="left">左对齐</option><option value="right">右对齐</option></select></label>
            </div>
          </div>
          <div id="file-controls" role="tabpanel" aria-labelledby="file-tab" hidden><input id="job-file" type="file" accept=".pdf,.png,.prn,.bin" aria-label="文件"><p class="sub" id="quick-file-limit"></p>${switchRow({ id: 'raw-confirm', label: '确认文件与当前型号匹配', tip: '须匹配当前型号', labelAttrs: 'id="raw-confirm-label" hidden' })}</div>
          <div class="quick-grid"><label>份数<input id="job-copies" type="number" min="1" max="1" value="1" required></label><label${tip('留空自动命名')}>任务名<input id="job-name" maxlength="120" placeholder="自动"></label></div>
          <div id="quick-print-settings" class="ed-print-settings" hidden></div>
          <div id="quick-print-pool" hidden></div>
        </fieldset>
      </fieldset>
      <div id="submission-message" class="message error" role="alert" hidden></div>
      <div class="form-actions"><button class="primary" id="submit-job" type="submit">打印</button><span id="quick-pending-issues" class="issue-host"></span></div>
    </section>
    <section class="card quick-preview"><div class="card-head"><h2>预览</h2><span id="preview-scale" class="muted"></span></div>
      <div id="label-stage" class="label-stage"><div id="label-preview-frame" class="precut-preview-frame"><span id="label-lead-pad" class="precut-lead-pad" hidden></span><canvas id="label-canvas" aria-label="标签预览"></canvas></div><span id="empty-preview" class="muted" hidden></span></div>
      <div class="sub" id="label-dimensions"></div><div id="preview-note" class="sub"></div>
    </section>
  </form>`;
const finalMarkup = () => `<div class="dialog-head"><h2>打印预览</h2>${command({ icon: 'close', tipText: '关闭', attrs: 'id="quick-final-close"' })}</div>
  <p class="print-summary"><span id="quick-final-summary"></span> <span id="quick-final-detail"></span> <span id="quick-final-issues" class="issue-host"></span></p>
  <section id="quick-final-pool" class="print-pool-preview" hidden></section>
  <div id="quick-final-variants" hidden></div>
  <div class="ed-final-image"><div id="quick-final-frame" class="precut-preview-frame"><span id="quick-final-lead-pad" class="precut-lead-pad" hidden></span><img id="quick-final-image" alt="最终黑白预览"></div></div>
  <div class="print-nav">${command({ icon: 'chevronLeft', tipText: '上一张', attrs: 'id="quick-final-prev"' })}<span id="quick-final-page"></span>${command({ icon: 'chevronRight', tipText: '下一张', attrs: 'id="quick-final-next"' })}<label class="jump">第<input id="quick-final-jump" type="number" min="1" step="1" value="1" aria-label="张号">张</label></div>
  <div class="preview-meta"><span id="quick-final-page-length"></span><span id="quick-final-cut"></span></div>
  <div id="quick-final-error" class="form-message" role="alert"></div>
  <div class="form-actions"><button type="button" id="quick-final-back">返回</button><button type="button" id="quick-final-send" class="primary">打印</button></div>`;

export function mountQuickPrint({ api, getPrinters, getDefaultStrategy, toast, onSubmitted, syncPrinters, onEditLabel, onAddPrinter }) {
  const $ = (id) => document.getElementById(id);
  $('view-compose').innerHTML = quickMarkup();
  const form = $('job-form');
  let source = 'label', pendingLegacy = null, nativeSubmission = createNativeSubmission(api), prepared = null, activePage = 0, activeVariant = PRIMARY_VARIANT_ID, splitEnabled = true, busy = false, generation = 0, canvasResult = null, lastOptionsKey = '', lastPrintersKey = '', selectedPrinterId = '', printerSelect = null;
  const quickLengthLock = { fromFixed: false, savedLength: null };
  const target = () => getPrinters().find((printer) => printer.id === selectedPrinterId);
  const file = () => $('job-file').files[0];
  const hasPending = () => !!pendingLegacy || nativeSubmission.hasPending();
  const errorContext = () => {
    const p = target();
    return p ? { deviceName: p.name || '', deviceState: p.capabilities?.device_state?.label || '' } : null;
  };
  const showError = (message, actions = [], error = null) => setMessage($('submission-message'), message || '', { actions, error, context: errorContext() });
  const formats = (printer) => isNative(printer) ? ['image/png'] : printer?.adapter === 'raw_tcp' ? ['application/octet-stream'] : printer?.capabilities?.document_formats || [];
  function updateHint() {
    const p = target();
    let mode = null;
    if (isNative(p) && settingsPanel.capability()?.native) {
      try { mode = settingsPanel.profile(); } catch { mode = null; }
    }
    $('printer-format-hint').textContent = quickPrinterHint({
      printer: p, profile: mode, capabilities: settingsPanel.capability(), rawSettings: settingsPanel.rawValue(), formats: formats(p),
    });
  }
  const settingsPanel = mountPrintSettings({ container: $('quick-print-settings'), api, prefix: 'quick-ps', getContentHints: () => quickContentHints(source, file()?.name), onChange: () => { updateHint(); renderCanvas(); updateControls(); } });
  const pool = mountPrintPool({ container: $('quick-print-pool'), getPrinters, getTarget: target, getDefaultStrategy, canRerender: () => source === 'label', prefix: 'quick-pool', onChange: () => { prepared = null; updateControls(); } });
  const dialog = document.createElement('dialog'); dialog.id = 'quick-final-dialog'; dialog.className = 'print-dialog'; dialog.innerHTML = finalMarkup(); document.body.append(dialog);
  function selectionContext() { const p = target(); return JSON.stringify([p?.id, p?.adapter, p?.model, p?.media_width_mm, p?.endpoint, settingsPanel.rawValue(), pool.value()]); }
  async function discardPending() {
    if (busy || !await confirmBox({ title: '放弃未确认提交？', message: '重打会重复出纸，先核对任务', confirm: '确认放弃', danger: true })) return;
    nativeSubmission.discard(); pendingLegacy = null; prepared = null; dialog.close(); updateControls(); syncTarget();
  }
  function updateControls() {
    const p = target(), native = isNative(p), locked = busy || hasPending(), supported = formats(p), sw = quickSwitchState(p);
    let fixedLength = false, upright = false;
    if (native && settingsPanel.capability()?.native) {
      try { const mode = profile(); upright = Boolean(mode.upright_bitmap); fixedLength = upright || mode.min_length_dots === mode.max_length_dots; } catch { /* ignore */ }
    }
    $('quick-inputs').disabled = locked;
    printerSelect?.setDisabled(locked);
    $('quick-body-inputs').disabled = locked || sw.disableBodyInputs;
    $('label-width-field').hidden = native;
    $('label-auto-length').disabled = fixedLength;
    $('label-length').step = fixedLength ? 'any' : '1';
    $('label-length').disabled = fixedLength || $('label-auto-length').checked;
    $('job-copies').max = native ? Math.min(1000, settingsPanel.capability()?.copies?.max || 1000, settingsPanel.capability()?.copies?.max_output_pages || 1000) : p?.adapter === 'ipp' ? Math.max(1, p.capabilities?.copies_max || 1) : 1;
    $('submit-job').textContent = hasPending() ? '重试' : '打印';
    $('submit-job').disabled = busy || (!hasPending() && (!p || sw.disableBodyInputs || (source === 'label' && !native && !supported.includes('image/png'))));
    setIssues($('quick-pending-issues'), hasPending() ? [{
      text: '上次提交未确认，可安全重试',
      severity: 'error',
      actions: busy ? [] : [{ label: '放弃', run: () => discardPending() }],
    }] : []);
    $('quick-final-send').disabled = busy || (!hasPending() && !canSubmitNative(prepared));
    $('quick-final-back').disabled = busy; $('quick-final-close').disabled = busy;
  }
  function profile() {
    if (isNative(target())) return settingsPanel.profile();
    return { feed_dpi: 360, head_dpi: 360, printable_height_points: Math.round(Number($('label-width').value) / 25.4 * 360), min_length_dots: 1, max_length_dots: 14145 };
  }
  function quickTotalLength(imageMm, mode, printer) {
    const margin = ['brother_raster', 'brother_ql', 'brother_ql2', 'brother_tdrj'].includes(printer?.adapter) && Number.isFinite(mode?.actual_margin_mm) && mode.actual_margin_mm > 0 ? mode.actual_margin_mm : 0;
    return { totalMm: imageMm + 2 * margin, marginMm: margin };
  }
  function physicalRatio(element, ratio, maxHeight) { element.style.width = '100%'; element.style.height = 'auto'; element.style.aspectRatio = String(ratio); element.style.maxWidth = `min(100%, ${maxHeight * ratio}px)`; element.style.maxHeight = 'none'; element.style.objectFit = 'fill'; }
  function renderCanvas() {
    const canvas = $('label-canvas'), p = target(), sw = quickSwitchState(p); canvasResult = null;
    if (sw.disableBodyInputs) {
      $('label-stage').hidden = false; $('label-lead-pad').hidden = true; $('label-preview-frame')?.classList.remove('has-pad');
      canvas.hidden = true; canvas.parentElement.hidden = false;
      $('empty-preview').hidden = !sw.emptyPreviewText; $('empty-preview').textContent = sw.emptyPreviewText;
      $('label-dimensions').textContent = ''; $('preview-scale').textContent = ''; $('preview-note').textContent = '';
      return;
    }
    canvas.hidden = source === 'file'; canvas.parentElement.hidden = source === 'file';
    $('empty-preview').textContent = '';
    $('empty-preview').hidden = true;
    $('label-stage').hidden = source === 'file';
    if (source === 'file') { $('label-lead-pad').hidden = true; $('label-preview-frame')?.classList.remove('has-pad'); }
    $('preview-note').classList.remove('warn');
    if (source === 'file') {
      $('label-dimensions').textContent = file()?.name || ''; $('preview-scale').textContent = '';
      $('preview-note').textContent = isNative(p) ? 'PNG 须与打印尺寸一致' : p?.adapter === 'raw_tcp' ? '文件原样发送，份数切割随文件' : '';
      return;
    }
    try {
      const mode = profile(), font = Number($('label-font').value);
      const upright = Boolean(mode.upright_bitmap);
      const fixedLength = !upright && mode.min_length_dots === mode.max_length_dots;
      const fixedMm = fixedLength ? mode.min_length_dots / mode.feed_dpi * 25.4 : null;
      const restored = quickContinuousLengthRestore({
        tracker: quickLengthLock,
        currentValue: $('label-length').value,
        fixedLength: upright || fixedLength,
        minMm: mode.min_length_dots / mode.feed_dpi * 25.4,
        maxMm: Math.min(1000, mode.max_length_dots / mode.feed_dpi * 25.4),
      });
      if (restored !== null) $('label-length').value = String(restored);
      if (upright) $('label-length').value = formatLabelLength(mode.label_length_mm);
      else if (fixedLength) $('label-length').value = formatLabelLength(fixedMm);
      else if ($('label-auto-length').checked && $('label-text').value.trim() && Number.isFinite(font) && font >= 1 && font <= 24) $('label-length').value = quickAutoLength(canvas.getContext('2d'), { text: $('label-text').value, font_mm: font, profile: mode });
      const requestedMm = upright ? mode.label_length_mm : fixedLength ? fixedMm : Number($('label-length').value);
      canvasResult = renderQuickText(canvas, { text: $('label-text').value, length_mm: requestedMm, font_mm: font, align: $('label-align').value, profile: mode });
      const livePad = isNative(p) ? computeLiveQuickPreCutPad({ canvas, capabilities: settingsPanel.capability(), settings: settingsPanel.rawValue(), profile: mode, bwSettings: QUICK_PRINT_BW_SETTINGS }) : { padDots: 0, padMm: 0 };
      applyPreviewLeadingPad({
        frame: $('label-preview-frame'), padEl: $('label-lead-pad'), mediaEl: canvas,
        padDots: livePad.padDots, padMm: livePad.padMm,
        imageWidthPx: canvasResult.width, imageHeightPx: canvasResult.height,
        feedDpi: mode.feed_dpi, headDpi: mode.head_dpi, maxHeight: 200, upright,
      });
      const { totalMm, marginMm } = quickTotalLength(requestedMm, mode, p);
      const displayMm = totalMm + livePad.padMm;
      $('label-dimensions').textContent = upright
        ? `${formatLabelLength(mode.label_width_mm)} × ${formatLabelLengthWithUnit(mode.label_length_mm)}`
        : `长度 ${formatLabelLengthWithUnit(displayMm)}`;
      $('label-dimensions').dataset.tip = livePad.padMm > 0
        ? `图像 ${formatLabelLengthWithUnit(requestedMm)} + 前端补空白 ${formatLabelLengthWithUnit(livePad.padMm)}`
        : marginMm > 0
          ? `图像 ${formatLabelLengthWithUnit(requestedMm)} + 两端边距 ${formatLabelLengthWithUnit(2 * marginMm)}`
          : '';
      $('preview-scale').textContent = '';
      $('preview-note').textContent = canvasResult.overflow ? '文字超出，请缩小字号或加长标签' : '';
      $('preview-note').classList.toggle('warn', canvasResult.overflow);
    } catch (error) { canvas.hidden = true; $('label-lead-pad').hidden = true; $('label-preview-frame')?.classList.remove('has-pad'); $('label-dimensions').textContent = ''; $('preview-scale').textContent = ''; $('preview-note').textContent = error.message; }
  }
  function selectSource(value) {
    if (busy || hasPending() || quickSwitchState(target()).disableBodyInputs) return; source = value; prepared = null;
    $('label-controls').hidden = source !== 'label'; $('file-controls').hidden = source !== 'file';
    form.querySelectorAll('[data-source]').forEach((button) => { button.setAttribute('aria-selected', String(button.dataset.source === source)); button.tabIndex = button.dataset.source === source ? 0 : -1; });
    pool.refresh();
    settingsPanel.contentChanged(); renderCanvas(); updateControls();
  }
  function renderQuickSwitch(state) {
    $('quick-open-editor').hidden = state.hideTopEditButton;
    const bar = $('quick-editor-switch');
    if (!bar) return;
    if (state.mode === 'required' || state.mode === 'hint') {
      bar.hidden = false;
      bar.className = `editor-switch-bar is-${state.mode}`;
      bar.innerHTML = `<span>${state.bannerText}</span><button type="button" class="${state.actionClass}" data-quick-switch-editor>${state.actionLabel}</button>`;
    } else {
      bar.hidden = true;
      bar.replaceChildren();
    }
  }
  function syncEmptyState(all = getPrinters()) {
    const empty = !Array.isArray(all) || all.length === 0;
    $('quick-empty').hidden = !empty;
    form.hidden = empty;
  }
  function refreshPrinters() {
    if (busy || hasPending()) return;
    const all = getPrinters(), enabled = sortPrintersForSelect(all.filter((p) => p.enabled));
    syncEmptyState(all);
    const nextId = enabled.some((p) => p.id === selectedPrinterId) ? selectedPrinterId : (preferredMonoPrinter(enabled) || preferredPrinter(enabled) || enabled[0])?.id || '';
    selectedPrinterId = nextId;
    const options = enabled.length
      ? enabled.map((p) => ({ value: p.id, label: quickPrinterOptionLabel(p, p.name), badgeHtml: printerStatusBadge(p) }))
      : [{ value: '', label: '无可用设备', disabled: true }];
    const optionsKey = JSON.stringify(options.map((opt) => [opt.value, opt.label, opt.badgeHtml, opt.disabled]));
    if (optionsKey !== lastOptionsKey || !printerSelect) {
      lastOptionsKey = optionsKey;
      printerSelect?.destroy();
      printerSelect = mountArtSelect({
        host: $('job-printer-host'),
        id: 'job-printer',
        label: '设备',
        className: 'device-select',
        options,
        value: nextId,
        disabled: busy || hasPending(),
        onChange: (value) => {
          selectedPrinterId = value;
          prepared = null;
          syncTarget();
          queryTarget();
        },
      });
    } else if (printerSelect.value() !== nextId) {
      printerSelect.setValue(nextId);
    }
    const printersKey = JSON.stringify([selectedPrinterId, all, getDefaultStrategy()]);
    if (printersKey === lastPrintersKey) return;
    lastPrintersKey = printersKey;
    syncTarget();
  }
  function syncTarget() {
    lastPrintersKey = JSON.stringify([selectedPrinterId, getPrinters(), getDefaultStrategy()]);
    const p = target(), native = isNative(p), raw = p?.adapter === 'raw_tcp', sw = quickSwitchState(p);
    const quickIssues = [];
    if (p?.last_error) quickIssues.push({ text: p.last_error, severity: 'error' });
    quickIssues.push(...printerDeviceIssues(p));
    setIssues($('quick-printer-issues'), quickIssues);
    renderQuickSwitch(sw);
    if (sw.disableBodyInputs) {
      $('printer-format-hint').textContent = '';
      $('raw-confirm-label').hidden = true;
      pool.refresh();
      settingsPanel.setPrinter(null).catch(() => {});
      renderCanvas(); updateControls();
      return;
    }
    updateHint();
    $('raw-confirm-label').hidden = !raw; if (native && Number.isFinite(p.media_width_mm)) $('label-width').value = p.media_width_mm;
    $('job-file').accept = raw ? '.prn,.bin' : native ? '.png' : '.pdf,.png'; $('quick-file-limit').textContent = native ? 'PNG，8 MB 以内' : raw ? '打印文件，10 MB 以内' : 'PDF 或 PNG，10 MB 以内';
    if (raw && source === 'label') selectSource('file');
    pool.refresh();
    const id = p?.id; settingsPanel.setPrinter(p).then(() => { if (target()?.id === id) { updateHint(); renderCanvas(); updateControls(); } }).catch((error) => { if (target()?.id === id) $('printer-format-hint').textContent = error.message; });
    renderCanvas(); updateControls();
  }
  async function readBase64(value) {
    return new Promise((resolve, reject) => { const reader = new FileReader(); reader.onload = () => resolve(String(reader.result).split(',')[1]); reader.onerror = () => reject(new Error('文件读取失败')); reader.readAsDataURL(value); });
  }
  async function sourcePayload(printer, native) {
    if (source === 'label') { renderCanvas(); if (!$('label-text').value.trim()) throw new Error('请输入标签文字'); if (!canvasResult || canvasResult.overflow) throw new Error('文字超出，请缩小字号或加长标签'); return { payload: $('label-canvas').toDataURL('image/png').split(',')[1], format: 'image/png' }; }
    const selectedFile = file(), maxBytes = (native ? 8 : 10) * 1024 * 1024;
    if (!selectedFile || !selectedFile.size || selectedFile.size > maxBytes) throw new Error(`文件须在 ${native ? 8 : 10} MB 以内`);
    const extension = selectedFile.name.split('.').pop().toLowerCase(), format = ({ png: 'image/png', pdf: 'application/pdf', prn: 'application/octet-stream', bin: 'application/octet-stream' })[extension];
    if (!formats(printer).includes(format)) throw new Error('该设备不支持此文件格式');
    if (printer.adapter === 'raw_tcp' && (!$('raw-confirm').checked || !['prn', 'bin'].includes(extension))) throw new Error('请先确认文件与当前型号匹配');
    if (native) { const header = new Uint8Array(await selectedFile.slice(0, 8).arrayBuffer()); if ([137, 80, 78, 71, 13, 10, 26, 10].some((byte, i) => header[i] !== byte)) throw new Error('不是有效的 PNG 文件'); }
    return { payload: await readBase64(selectedFile), format };
  }
  function defaultName() { return $('job-name').value.trim() || (source === 'label' ? $('label-text').value.trim().split(/\r?\n/)[0].slice(0, 40) : file()?.name) || '快速打印'; }
  function renderQuickPoolPreview() {
    if (!prepared) return;
    const splitHtml = splitPlanHtml(prepared, { splitEnabled, toggleId: 'quick-split-toggle' });
    $('quick-final-pool').innerHTML = poolPreviewHtml(prepared, { splitHtml });
    $('quick-final-pool').hidden = prepared.preview.dispatch_mode !== 'pool';
    const tabs = variantTabsHtml(prepared, activeVariant);
    $('quick-final-variants').innerHTML = tabs;
    $('quick-final-variants').hidden = !tabs;
  }
  function showPage() {
    if (!prepared) return;
    const page = nativeDisplayPage(prepared, activePage, activeVariant), total = prepared.preview.output_order.length;
    const mode = page.profile || prepared.preview.profile;
    const segVariantId = page.segment_variant_id || activeVariant;
    const segMeta = segVariantId !== PRIMARY_VARIANT_ID ? prepared.variantMeta?.[segVariantId] : null;
    const estimated = Boolean(page.pre_print_cut_estimated);
    $('quick-final-image').src = `data:image/png;base64,${page.png_base64}`;
    const padDots = Number.isSafeInteger(page.leading_pad_dots) && page.leading_pad_dots > 0 ? page.leading_pad_dots : 0;
    const padMm = Number.isFinite(page.leading_pad_mm) && page.leading_pad_mm > 0 ? page.leading_pad_mm : 0;
    applyPreviewLeadingPad({
      frame: $('quick-final-frame'), padEl: $('quick-final-lead-pad'), mediaEl: $('quick-final-image'),
      padDots, padMm, estimated, imageWidthPx: page.width, imageHeightPx: page.height,
      feedDpi: mode.feed_dpi, headDpi: mode.head_dpi, maxHeight: 320, upright: Boolean(mode.upright_bitmap),
    });
    $('quick-final-page').textContent = `${activePage + 1} / ${total}`;
    $('quick-final-page').dataset.tip = '';
    $('quick-final-jump').max = total; $('quick-final-jump').value = activePage + 1;
    $('quick-final-prev').disabled = activePage === 0; $('quick-final-next').disabled = activePage === total - 1;
    const imageLenMm = segMeta?.requested_length_mm ?? (segVariantId === PRIMARY_VARIANT_ID ? prepared.requested_length_mm : null) ?? (mode.upright_bitmap ? mode.label_length_mm : page.width / mode.feed_dpi * 25.4);
    const { totalMm, marginMm } = quickTotalLength(imageLenMm, mode, segMeta?.printer || prepared.printer);
    const hasBackendLen = Number.isFinite(page.physical_length_mm) && page.physical_length_mm > 0;
    const displayMm = hasBackendLen ? page.physical_length_mm : totalMm + padMm;
    const lenEstimated = Boolean(page.length_estimated || (estimated && padMm > 0));
    const lenEl = $('quick-final-page-length');
    lenEl.textContent = mode.upright_bitmap
      ? `${formatLabelLength(mode.label_width_mm)} × ${formatLabelLengthWithUnit(mode.label_length_mm)}`
      : `${lenEstimated ? '长度最多 ' : '长度 '}${lenEstimated ? formatLabelLengthWithUnitCeil(displayMm) : formatLabelLengthWithUnit(displayMm)}`;
    lenEl.dataset.tip = padMm > 0
      ? `图像 ${formatLabelLengthWithUnit(imageLenMm)} + ${estimated ? '前端最多补空白' : '前端补空白'} ${estimated ? formatLabelLengthWithUnitCeil(padMm) : formatLabelLengthWithUnit(padMm)}`
      : marginMm > 0
        ? `图像 ${formatLabelLengthWithUnit(imageLenMm)} + 两端边距 ${formatLabelLengthWithUnit(2 * marginMm)}`
        : '';
    const pageAdapter = page.adapter || mode?.adapter || segMeta?.printer?.adapter || prepared.printer?.adapter || null;
    const pageCaps = segMeta?.capabilities || (segVariantId === PRIMARY_VARIANT_ID ? prepared.capabilities : null);
    const preCutBadge = cutStatusBadge(preCutBadgeDescriptor(page, {
      settings: page.settings || prepared.request.settings,
      adapter: pageAdapter,
      capabilities: pageCaps,
    }));
    const endCutBadge = cutStatusBadge(pageCutStatus(page, {
      settings: page.settings || prepared.request.settings,
      isLast: page.segment_is_last ?? (activePage === total - 1),
      adapter: pageAdapter,
      capabilities: pageCaps,
    }));
    $('quick-final-cut').innerHTML = `${preCutBadge}${endCutBadge}`;
  }
  async function prepare() {
    await queryTarget();
    const p = clone(target()), epoch = generation; if (!p?.enabled) throw new Error('请先选择设备');
    if (monoEditorPrinterSupport(p).switchRequired) throw new Error('彩色设备请去编辑');
    const native = isNative(p), cap = native ? await settingsPanel.ready() : null;
    if (native) await settingsPanel.repair();
    const settings = native ? settingsPanel.value() : null, mode = native ? settingsPanel.profile() : null;
    if (p.id !== target()?.id || epoch !== generation) throw new Error('设备已切换，请重试');
    const choice = native ? pool.value() : null, inputContext = native ? selectionContext() : null;
    const name = jobName(defaultName()), copies = Number($('job-copies').value), max = native ? Math.min(1000, cap.copies.max, cap.copies.max_output_pages) : p.adapter === 'ipp' ? Math.max(1, p.capabilities?.copies_max || 1) : 1;
    if (!Number.isSafeInteger(copies) || copies < 1 || copies > max) throw new Error(`份数须在 1–${max} 之间`);
    const input = await sourcePayload(p, native);
    if (!formats(p).includes(input.format)) throw new Error('设备不支持此格式，请先同步');
    if (!native) { if (base64Bytes(input.payload) > 10 * 1024 * 1024) throw new Error('文件超过 10 MB'); return { kind: 'legacy', request: { printer_id: p.id, name, document_format: input.format, copies, payload_base64: input.payload, idempotency_key: uuid() } }; }
    const requestedLengthMm = source === 'label' ? (mode.upright_bitmap ? mode.label_length_mm : mode.min_length_dots === mode.max_length_dots ? mode.min_length_dots / mode.feed_dpi * 25.4 : Number($('label-length').value)) : null;
    const bw = await api('/api/images/monochrome', 'POST', { payload_base64: input.payload, settings: { ...QUICK_PRINT_BW_SETTINGS } }); nativeImageSize(bw.width, bw.height, mode);
    let extra = { variants: [], variantMeta: {}, groupRejections: {} };
    if (choice.candidate_printer_ids.length) {
      await syncPrinters(choice.candidate_printer_ids, { quiet: true, staleAfter: AUTO_QUERY_AGE }).catch(() => []);
      if (source === 'label' && choice.scheduling_strategy === 'width_and_color') {
        const candPrinters = choice.candidate_printer_ids.map((id) => getPrinters().find((item) => item.id === id)).filter(Boolean);
        const text = $('label-text').value, font_mm = Number($('label-font').value), align = $('label-align').value;
        extra = await prepareQuickVariants({
          api, primaryPrinter: p, primaryCapabilities: cap, primarySettings: settings, primaryProfile: mode,
          primaryBytes: base64Bytes(bw.png_base64), candidatePrinters: candPrinters, bwSettings: { ...QUICK_PRINT_BW_SETTINGS },
          renderGroupText: (gProf) => {
            const offscreen = document.createElement('canvas');
            const fixedLen = gProf.min_length_dots === gProf.max_length_dots ? gProf.min_length_dots / gProf.feed_dpi * 25.4 : requestedLengthMm;
            const rendered = renderQuickText(offscreen, { text, length_mm: fixedLen, font_mm, align, profile: gProf });
            return { payload: offscreen.toDataURL('image/png').split(',')[1], overflow: rendered.overflow, requested_length_mm: fixedLen };
          },
        });
      }
    }
    const wantSplit = false;
    const result = await prepareNativeJob({
      api, printer_id: p.id, name, pages_base64: [bw.png_base64], copies, settings, ...choice,
      variants: extra.variants, group_rejections: extra.groupRejections,
      source_ref: { source_kind: source === 'label' ? 'quick_text' : 'quick_file' },
    });
    if (selectionContext() !== inputContext) throw new Error('设置已变化，请重试');
    for (const key of ['feed_dpi', 'head_dpi', 'printable_height_points']) if (result.preview.profile[key] !== mode[key]) throw new Error('设备状态已变，请先同步');
    if (result.preview.source_pages[0].width !== bw.width || result.preview.source_pages[0].height !== bw.height) throw new Error('预览图不一致，请重试');
    const warnings = [...(bw.warnings || []), ...(result.preview.warnings || []), ...(result.preview.variants || []).flatMap((v) => v.warnings || [])];
    return { kind: 'native', ...result, variantMeta: extra.variantMeta, wantSplit, printer: p, warnings, capabilities: cap, input_context: inputContext, requested_length_mm: requestedLengthMm };
  }
  function showConfirmDialog(result, noticeMessage = '', noticeMeta = null) {
    prepared = result; activePage = 0; activeVariant = PRIMARY_VARIANT_ID;
    splitEnabled = Boolean(result.wantSplit && result.preview.split_plan?.segments?.length > 1);
    const totalPages = result.preview.output_order.length;
    const firstPage = nativeDisplayPage(result, 0, PRIMARY_VARIANT_ID);
    const firstMode = firstPage.profile || result.preview.profile;
    const usage = nativePreviewUsageSummary(result, PRIMARY_VARIANT_ID);
    let totalUsageMm = usage ? usage.totalMm : 0, totalPadMm = 0, anyEstimated = Boolean(usage?.estimated);
    for (let i = 0; i < totalPages; i++) {
      const pg = i === 0 ? firstPage : nativeDisplayPage(result, i, PRIMARY_VARIANT_ID);
      const pgPadMm = Number.isFinite(pg.leading_pad_mm) && pg.leading_pad_mm > 0 ? pg.leading_pad_mm : 0;
      totalPadMm += pgPadMm;
      if (pg.pre_print_cut_estimated && pgPadMm > 0) anyEstimated = true;
      if (!usage) {
        const pm = pg.profile || result.preview.profile;
        const vid = pg.segment_variant_id || PRIMARY_VARIANT_ID;
        const sm = vid !== PRIMARY_VARIANT_ID ? result.variantMeta?.[vid] : null;
        const imgLen = sm?.requested_length_mm ?? (vid === PRIMARY_VARIANT_ID ? result.requested_length_mm : null) ?? (pm.upright_bitmap ? pm.label_length_mm : pg.width / pm.feed_dpi * 25.4);
        const { totalMm: pgTotalMm } = quickTotalLength(imgLen, pm, sm?.printer || result.printer);
        totalUsageMm += pgTotalMm + pgPadMm;
      }
    }
    renderQuickPoolPreview();
    const targetHeading = previewTargetLabel(result.printer, result.preview);
    const showTotalUsage = totalPages > 1 && (totalPadMm > 0 || anyEstimated || Boolean(result.preview.auto_distribute));
    const sizeText = firstMode.upright_bitmap && Number.isFinite(firstMode.label_width_mm) && Number.isFinite(firstMode.label_length_mm)
      ? `${formatLabelLength(firstMode.label_width_mm)} × ${formatLabelLengthWithUnit(firstMode.label_length_mm)}`
      : showTotalUsage
        ? `${anyEstimated ? '预计耗材最多 ' : '预计耗材 '}${anyEstimated ? formatLabelLengthWithUnitCeil(totalUsageMm) : formatLabelLengthWithUnit(totalUsageMm)}`
        : `${anyEstimated ? '长度最多 ' : '长度 '}${anyEstimated ? formatLabelLengthWithUnitCeil(totalPages === 1 ? totalUsageMm : totalUsageMm / totalPages) : formatLabelLengthWithUnit(totalPages === 1 ? totalUsageMm : totalUsageMm / totalPages)}`;
    $('quick-final-summary').textContent = `${targetHeading} · ${result.request.copies} 份 = ${totalPages} 张 · ${sizeText}`;
    $('quick-final-detail').innerHTML = info(printSettingsSummary(result.request.settings, result.capabilities));
    const previewIssues = [...new Set(result.warnings)].map((text) => ({ text, severity: 'warn' }));
    if (!canSubmitNative(result)) previewIssues.push({ text: '无可用设备，无法打印', severity: 'error' });
    setFormError($('quick-final-error'), noticeMessage, noticeMessage ? { ...(errorContext() || {}), ...(noticeMeta || {}) } : {});
    showPage();
    if (!dialog.open) dialog.showModal();
    setIssues($('quick-final-issues'), previewIssues);
  }
  async function sendNative() {
    const epoch = generation;
    if (!nativeSubmission.hasPending()) {
      if (!prepared || !canSubmitNative(prepared)) throw new Error('请先生成预览');
      if (prepared.input_context !== selectionContext()) throw new Error('设置已变化，请重新预览');
      if (!getPrinters().some((p) => p.id === prepared.printer.id && p.enabled)) throw new Error('设备已停用或删除');
    }
    const promise = nativeSubmission.send(prepared?.request); updateControls();
    let result;
    try {
      result = await promise;
    } catch (error) {
      if (epoch !== generation) return;
      if (error?.category === 'plan_changed') {
        prepared = null;
        const noticeMeta = { category: error.category, http: error.http, occurredAt: error.occurredAt };
        const noticeText = error.message || '设备状态已变，请重新确认';
        try {
          const refreshed = await prepare();
          if (epoch !== generation) return;
          if (refreshed.kind === 'native') {
            showConfirmDialog(refreshed, noticeText, noticeMeta);
            return;
          }
        } catch (refreshError) {
          if (epoch !== generation) return;
          const detail = refreshError?.message ? `（${refreshError.message}）` : '';
          setFormError($('quick-final-error'), `${noticeText}${detail}`, { ...(errorContext() || {}), ...noticeMeta });
          return;
        }
      }
      throw error;
    }
    if (epoch !== generation) return;
    prepared = null; dialog.close();
    const count = result.jobs ? result.jobs.length : (result.job ? 1 : 0);
    const assigned = count === 1 && result.job && getPrinters().find((p) => p.id === result.job.printer_id);
    const message = result.batch?.dynamic
      ? (result.created ? '已加入自动分配队列' : '批次已在队列中')
      : count > 1 && result.batch
        ? `已拆分为 ${count} 个任务${result.created ? '加入队列' : '（未重复）'}`
        : `任务${result.created ? '已加入队列' : '已在队列中'}${assigned ? `（${assigned.name}）` : ''}`;
    const submitTarget = result.job?.printer_id || target()?.id || 'queue';
    toast(message, { tone: 'success', source: noticeSource('print-submit', submitTarget) });
    await onSubmitted?.();
  }
  async function sendLegacy() {
    const epoch = generation, result = await submitLegacyQuickJob(api, pendingLegacy); if (epoch !== generation) return;
    pendingLegacy = null;
    toast(`“${result.name}”已加入队列`, { tone: 'success', source: noticeSource('print-submit', result.printer_id || target()?.id || 'queue') });
    await onSubmitted?.();
  }
  async function run(action, onError = showError) {
    if (busy) return; busy = true; const epoch = generation; onError(''); updateControls();
    try { await action(); }
    catch (error) {
      if (epoch !== generation) return;
      if (pendingLegacy && error.http && error.http < 500 && error.http !== 401) pendingLegacy = null;
      onError(error.message + (hasPending() ? '（点重试可继续）' : ''), !hasPending() && isNative(target()) ? [{ label: '匹配耗材', run: () => run(applySuggested) }] : [], error);
    } finally { if (epoch === generation) { busy = false; updateControls(); } }
  }
  /** Automatic query of the chosen printer when its last answer is not recent; never changes print settings. */
  function queryTarget() { const p = target(); return p ? syncPrinters([p.id], { quiet: true, staleAfter: AUTO_QUERY_AGE }).catch(() => []) : Promise.resolve([]); }
  /** Applies the settings suggested for the loaded tape. Separate from the device query on purpose. */
  async function applySuggested() {
    const changed = await settingsPanel.autoConfigure('device');
    if (changed === null) return;
    const targetId = target()?.id || 'default';
    toast(
      changed.length ? `已匹配耗材：${changed.join('、')}` : '当前设置已匹配',
      { tone: changed.length ? 'success' : 'info', source: noticeSource('match', targetId) },
    );
  }
  form.onsubmit = (event) => { event.preventDefault(); run(async () => {
    if (nativeSubmission.hasPending()) return sendNative(); if (pendingLegacy) return sendLegacy();
    const epoch = generation, result = await prepare(); if (epoch !== generation) return;
    if (result.kind === 'legacy') { pendingLegacy = result.request; updateControls(); return sendLegacy(); }
    showConfirmDialog(result);
  }); };
  $('quick-final-variants').addEventListener('click', (event) => {
    const tab = event.target.closest('[data-variant-tab]');
    if (!tab || tab.disabled || !prepared) return;
    activeVariant = tab.dataset.variantTab;
    renderQuickPoolPreview(); showPage();
  });
  $('quick-final-pool').addEventListener('change', (event) => {
    if (!event.target.matches('[data-split-toggle]') || !prepared || hasPending()) return;
    splitEnabled = event.target.checked;
    if (splitEnabled && prepared.preview.split_plan?.segments?.length > 1) prepared.request.split = true;
    else delete prepared.request.split;
    delete prepared.request.plan_fingerprint;
    renderQuickPoolPreview();
    showPage();
  });
  $('quick-final-send').onclick = () => run(sendNative, (message, _actions, err) => { setFormError($('quick-final-error'), message, { ...(errorContext() || {}), category: err?.category, http: err?.http, occurredAt: err?.occurredAt }); });
  $('quick-final-close').onclick = $('quick-final-back').onclick = () => { if (!busy) dialog.close(); };
  dialog.addEventListener('cancel', (event) => { if (busy) event.preventDefault(); });
  $('quick-final-prev').onclick = () => { activePage--; showPage(); }; $('quick-final-next').onclick = () => { activePage++; showPage(); };
  $('quick-final-jump').onchange = () => { const page = Number($('quick-final-jump').value); if (prepared && Number.isSafeInteger(page) && page >= 1 && page <= prepared.preview.output_order.length) activePage = page - 1; showPage(); };
  const openTargetInEditor = () => {
    const p = target() || null;
    if (onEditLabel) onEditLabel(p);
    else if (typeof location !== 'undefined') location.hash = editorRouteForPrinter(p).hash;
  };
  $('quick-open-editor').onclick = openTargetInEditor;
  $('quick-empty').onclick = (event) => {
    if (!event.target.closest('[data-quick-add-printer]')) return;
    if (onAddPrinter) onAddPrinter();
    else if (typeof location !== 'undefined') location.hash = 'printers';
  };
  $('quick-editor-switch').onclick = (event) => { if (event.target.closest('[data-quick-switch-editor]')) openTargetInEditor(); };
  form.querySelectorAll('[data-source]').forEach((button) => { button.onclick = () => selectSource(button.dataset.source); });
  form.querySelector('.pivot').onkeydown = (event) => { if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key) && !busy && !hasPending() && !quickSwitchState(target()).disableBodyInputs) { event.preventDefault(); selectSource(event.key === 'Home' ? 'label' : event.key === 'End' ? 'file' : source === 'label' ? 'file' : 'label'); $(`${source}-tab`).focus(); } };
  for (const id of ['label-text', 'label-length', 'label-auto-length', 'label-width', 'label-font', 'label-align', 'job-file']) $(id).addEventListener('input', () => { if (!busy && !hasPending()) { prepared = null; settingsPanel.contentChanged(); renderCanvas(); updateControls(); } });
  syncEmptyState(); renderQuickSwitch(quickSwitchState(target())); renderCanvas(); updateControls();
  async function printersSynced(ids) {
    pool.refresh();
    const p = target();
    if (p && ids.includes(p.id) && !hasPending() && !busy) {
      if (!monoEditorPrinterSupport(p).switchRequired) { try { await settingsPanel.setPrinter(p, true); } catch { /* shown in the settings panel */ } }
      syncTarget();
    }
  }
  return { refreshPrinters, refreshPool: () => pool.refresh(), hasPending, printersSynced, isBusy: () => busy, reset() { generation++; pendingLegacy = null; prepared = null; lastOptionsKey = ''; lastPrintersKey = ''; selectedPrinterId = ''; printerSelect?.destroy(); printerSelect = null; quickLengthLock.fromFixed = false; quickLengthLock.savedLength = null; nativeSubmission = createNativeSubmission(api); busy = false; dialog.close(); settingsPanel.setPrinter(null).catch(() => {}); pool.restore(); syncEmptyState(); renderQuickSwitch(quickSwitchState(target())); updateControls(); } };
}
