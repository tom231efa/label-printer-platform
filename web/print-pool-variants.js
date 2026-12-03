// Cross-vendor / cross-resolution pool grouping, settings adaptation, per-group rendering,
// variant preview tabs, and multi-device split plan formatting.
import { clone, esc } from './editor-model.js';
import { base64Bytes, normalizePrintSettings, printProfile, validatePrintSettings } from './print-settings.js';
import {
  adaptPrintSettings,
  applyCutUiToSettings,
  cutUiEndCutSupport,
  cutUiFromSettings,
} from './print-coordination.js';
import {
  crossHeightMm,
  documentOrientation,
  feedLengthMm,
  hasExplicitMargins,
  setCrossHeightMm,
} from './editor-page.js';
import { info, switchRow, tip } from './ui.js';

export const MAX_POOL_VARIANTS = 4;
export const PRIMARY_VARIANT_ID = 'primary';
export const MAX_SOURCE_BYTES = 20 * 1024 * 1024;

function conciseReason(text, fallback = '打印设置不兼容') {
  const clean = String(text || '').replace(/[。；，]+$/g, '').trim();
  if (!clean) return fallback;
  return clean.length > 22 ? `${clean.slice(0, 21)}…` : clean;
}

function effectiveMarginDots(profile, settings) {
  if (!profile) return 0;
  if (profile.adapter === 'brother_raster' && Number.isFinite(settings?.margin_mm)) {
    const minDots = Number.isSafeInteger(profile.margin_dots) ? profile.margin_dots : 0;
    return Math.max(minDots, Math.round(settings.margin_mm / 25.4 * profile.feed_dpi));
  }
  return Number.isSafeInteger(profile.margin_dots) ? profile.margin_dots : 0;
}

function fmtOptMm(value) {
  return Number.isFinite(value) ? (Math.round(value * 100) / 100).toFixed(2) : '';
}

/** Mirrors backend `scheduling_profile::printable_area_signature`. */
export function printableAreaSignature(profile) {
  if (!profile) return '';
  const parts = [];
  const shape = profile.label_shape || null;
  const kindStr = shape?.kind || profile.media_shape || '';
  if (kindStr && kindStr !== 'continuous' && kindStr !== 'rectangular') {
    parts.push(kindStr);
  }
  if (shape) {
    if (Number.isFinite(shape.corner_radius_mm) && shape.corner_radius_mm > 0) {
      parts.push(`r${fmtOptMm(shape.corner_radius_mm)}`);
    }
    if (shape.laminate_zone?.region) {
      const side = shape.laminate_zone.outside_printable ? 'out' : 'in';
      const r = shape.laminate_zone.region;
      parts.push(`lam(${side},${fmtOptMm(r.feed_start_mm)},${fmtOptMm(r.feed_end_mm)},${fmtOptMm(r.cross_start_mm)},${fmtOptMm(r.cross_end_mm)})`);
    }
    if (shape.center_hole) {
      parts.push(`hole(${fmtOptMm(shape.center_hole.diameter_mm)},${fmtOptMm(shape.center_hole.feed_offset_mm)},${fmtOptMm(shape.center_hole.cross_offset_mm)})`);
    }
    if (Array.isArray(shape.keepout_zones)) {
      for (const zone of shape.keepout_zones) {
        const isMask = zone?.enforcement === 'mask'
          || (!zone?.enforcement && (zone?.kind === 'no_print' || zone?.kind === 'cutout'));
        if (!isMask) continue;
        if (zone.rect) {
          parts.push(`mr(${fmtOptMm(zone.rect.feed_start_mm)},${fmtOptMm(zone.rect.feed_end_mm)},${fmtOptMm(zone.rect.cross_start_mm)},${fmtOptMm(zone.rect.cross_end_mm)})`);
        } else if (zone.circle) {
          parts.push(`mc(${fmtOptMm(zone.circle.feed_mm)},${fmtOptMm(zone.circle.cross_mm)},${fmtOptMm(zone.circle.diameter_mm)})`);
        }
      }
    }
    if (Array.isArray(shape.folds) && shape.folds.length) {
      for (const fold of shape.folds) {
        const axis = fold?.position_axis === 'feed' ? 'f' : 'c';
        parts.push(`fold(${axis},${fmtOptMm(fold?.position_mm)},${fmtOptMm(fold?.position_ratio)},${fold?.invert_back_panel ? 1 : 0})`);
      }
    }
    if (shape.multi_column) {
      parts.push(`col(${shape.multi_column.columns},${fmtOptMm(shape.multi_column.cross_gap_mm)})`);
    }
  } else if (Number.isFinite(profile.center_hole_no_print_mm) && profile.center_hole_no_print_mm > 0) {
    parts.push(`hole(${fmtOptMm(profile.center_hole_no_print_mm)},,)`);
  }
  return parts.join(';');
}

/** Matches backend `scheduling::profile_key` so same-raster & same-printable-area devices share one variant. */
export function profileKey(profile, settings = null) {
  if (!profile) return '';
  const marginDots = effectiveMarginDots(profile, settings);
  const base = [
    profile.adapter || '',
    profile.feed_dpi,
    profile.head_dpi,
    profile.printable_height_points,
    marginDots,
    profile.min_length_dots,
    profile.max_length_dots,
  ].join('|');
  const area = printableAreaSignature(profile);
  return area ? `${base}|area(${area})` : base;
}

/**
 * Adapts the primary printer's settings to a target candidate's capabilities while preserving
 * semantic cut intent (full / interval / half / none + end cut) across vendors and models.
 */
export function adaptGroupSettings(baseSettings, baseCapabilities, targetCapabilities) {
  if (!targetCapabilities?.native) return { ok: false, reason: '设备不支持或未就绪' };
  let base;
  try {
    base = normalizePrintSettings(baseSettings);
  } catch (error) {
    return { ok: false, reason: conciseReason(error.message) };
  }
  const adapted = adaptPrintSettings(base, targetCapabilities).settings;
  if (targetCapabilities.adapter !== baseCapabilities?.adapter) {
    adapted.expected_media_type = null;
  } else if (
    adapted.expected_media_type !== null
    && Number.isInteger(targetCapabilities.loaded_media?.media_type)
    && adapted.expected_media_type !== targetCapabilities.loaded_media.media_type
  ) {
    adapted.expected_media_type = null;
  }

  const baseUi = cutUiFromSettings(base, baseCapabilities);
  const support = cutUiEndCutSupport(targetCapabilities, baseUi.style, adapted);
  if (!support.canEndCut && !support.canEndKeep) {
    return { ok: false, reason: '不支持当前切割方式' };
  }
  const remapped = applyCutUiToSettings(adapted, targetCapabilities, {
    style: baseUi.style,
    endCut: baseUi.endCut,
    everyN: base.cut_every_n,
  }).settings;
  if (remapped.mode === 'default' && targetCapabilities.default_settings?.mode) {
    remapped.mode = targetCapabilities.default_settings.mode;
  }
  if (targetCapabilities.adapter === 'epson_labelworks' && targetCapabilities.recommendations?.requires_ack_if_overridden) {
    remapped.acknowledge_media_recommendations = true;
  }
  let profile;
  try {
    profile = printProfile(targetCapabilities, remapped);
  } catch (error) {
    return { ok: false, reason: conciseReason(error.message, '打印模式不兼容') };
  }
  const errors = validatePrintSettings(remapped, targetCapabilities, { requireAcknowledgement: false });
  if (errors.length) {
    return { ok: false, reason: conciseReason(errors[0], '打印设置与耗材冲突') };
  }
  return { ok: true, settings: remapped, profile };
}

/**
 * Pure candidate grouping by raster configuration. Devices sharing the primary raster config
 * reuse `"primary"` without extra rendering; up to `MAX_POOL_VARIANTS - 1` extra groups are
 * created (`v1`, `v2`, `v3`), and overflow or incompatible candidates are recorded in `groupRejections`.
 */
export function groupPoolCandidates({
  primaryPrinter,
  primaryCapabilities,
  primarySettings,
  primaryProfile,
  candidates = [],
  candidateCapabilities = new Map(),
}) {
  const primaryKey = profileKey(primaryProfile, primarySettings);
  const groups = [];
  const byKey = new Map();
  const groupRejections = {};

  for (const printer of candidates) {
    if (!printer || printer.id === primaryPrinter?.id) continue;
    const cap = candidateCapabilities instanceof Map
      ? candidateCapabilities.get(printer.id)
      : candidateCapabilities?.[printer.id];
    if (!cap || cap.error) {
      groupRejections[printer.id] = conciseReason(cap?.error, '无法读取设备状态');
      continue;
    }
    const adapted = adaptGroupSettings(primarySettings, primaryCapabilities, cap);
    if (!adapted.ok) {
      groupRejections[printer.id] = adapted.reason;
      continue;
    }
    const key = profileKey(adapted.profile, adapted.settings);
    if (key === primaryKey) continue;
    const existing = byKey.get(key);
    if (existing) {
      existing.printer_ids.push(printer.id);
      continue;
    }
    if (groups.length + 1 >= MAX_POOL_VARIANTS) {
      groupRejections[printer.id] = `超过 ${MAX_POOL_VARIANTS} 组不同设备参数上限`;
      continue;
    }
    const group = {
      variant_id: `v${groups.length + 1}`,
      representative: printer,
      capabilities: cap,
      settings: adapted.settings,
      profile: adapted.profile,
      profile_key: key,
      printer_ids: [printer.id],
    };
    byKey.set(key, group);
    groups.push(group);
  }
  return { primaryKey, groups, groupRejections };
}

/**
 * Clones `doc` for a target raster group: keeps label feed length in mm identical and adjusts
 * only cross-tape printable height without scaling any object geometry or fonts.
 */
export function prepareGroupDocument(doc, profile, targetPrinter = null) {
  const next = clone(doc);
  const targetCrossMm = profile.printable_height_points * 25.4 / profile.head_dpi;
  setCrossHeightMm(next, targetCrossMm);
  next.dpi = profile.head_dpi;
  if (Number.isFinite(targetPrinter?.media_width_mm)) {
    next.media_width_mm = targetPrinter.media_width_mm;
  }
  if (hasExplicitMargins(next)) {
    const landscape = documentOrientation(next) !== 'portrait';
    const crossLimit = Math.max(0, crossHeightMm(next) - 0.5);
    const a = landscape ? 'top' : 'left';
    const b = landscape ? 'bottom' : 'right';
    if (next.margins_mm[a] + next.margins_mm[b] >= crossLimit) {
      const ratio = crossLimit > 0 ? crossLimit / (next.margins_mm[a] + next.margins_mm[b]) : 0;
      next.margins_mm[a] = Number((next.margins_mm[a] * ratio).toFixed(3));
      next.margins_mm[b] = Number((next.margins_mm[b] * ratio).toFixed(3));
    }
  }
  const overflow = (next.objects || [])
    .filter((o) => !o.hidden)
    .some((o) => o.x_mm < 0 || o.y_mm < 0 || o.x_mm + o.width_mm > next.width_mm + 0.01 || o.y_mm + o.height_mm > next.height_mm + 0.01);
  return {
    doc: next,
    overflow,
    feed_length_mm: feedLengthMm(next),
    cross_height_mm: crossHeightMm(next),
  };
}

async function fetchCandidateCapabilities(api, candidatePrinters) {
  const map = new Map();
  const settled = await Promise.allSettled(
    candidatePrinters.map(async (printer) => {
      const cap = await api(`/api/printers/${encodeURIComponent(printer.id)}/print-capabilities`);
      return { id: printer.id, cap };
    }),
  );
  settled.forEach((entry, index) => {
    const id = candidatePrinters[index].id;
    if (entry.status === 'fulfilled') map.set(id, entry.value.cap);
    else map.set(id, { error: entry.reason?.message || '无法读取设备状态' });
  });
  return map;
}

/** Prepares extra raster variants for editor multi-device / cross-vendor pool dispatch. */
export async function prepareEditorVariants({
  api,
  primaryPrinter,
  primaryCapabilities,
  primarySettings,
  primaryProfile,
  primaryBytes,
  candidatePrinters,
  doc,
  renderGroupPages,
  clampMargin,
}) {
  if (!candidatePrinters.length) return { variants: [], variantMeta: {}, groupRejections: {} };
  const capMap = await fetchCandidateCapabilities(api, candidatePrinters);
  const { groups, groupRejections } = groupPoolCandidates({
    primaryPrinter,
    primaryCapabilities,
    primarySettings,
    primaryProfile,
    candidates: candidatePrinters,
    candidateCapabilities: capMap,
  });
  const variants = [];
  const variantMeta = {};
  let totalBytes = primaryBytes;

  for (const group of groups) {
    try {
      const preparedDoc = prepareGroupDocument(doc, group.profile, group.representative);
      const rendered = await renderGroupPages(preparedDoc.doc, group.profile, group.capabilities, group.settings);
      const pagesBase64 = rendered.pages.map((page) => page.png_base64);
      const groupBytes = pagesBase64.reduce((sum, png) => sum + base64Bytes(png), 0);
      if (totalBytes + groupBytes > MAX_SOURCE_BYTES) {
        for (const id of group.printer_ids) groupRejections[id] = '多机图片总大小超过 20 MB';
        continue;
      }
      totalBytes += groupBytes;
      const settings = clone(group.settings);
      if (rendered.deviceMarginMm !== null && clampMargin) {
        const clamped = clampMargin(group.capabilities, rendered.deviceMarginMm);
        if (clamped !== null) settings.margin_mm = clamped;
      }
      const warnings = [...(rendered.warnings || [])];
      if (preparedDoc.overflow && !warnings.some((w) => w.includes('超出纸面'))) {
        warnings.push(`${group.representative.model} 纸面较窄，部分内容会被裁切`);
      }
      variants.push({
        variant_id: group.variant_id,
        representative_printer_id: group.representative.id,
        settings,
        pages_base64: pagesBase64,
        warnings,
      });
      variantMeta[group.variant_id] = {
        pages: rendered.pages,
        capabilities: group.capabilities,
        printer: group.representative,
        profile: group.profile,
      };
    } catch (error) {
      const reason = conciseReason(error.message, '渲染失败');
      for (const id of group.printer_ids) groupRejections[id] = reason;
    }
  }
  return { variants, variantMeta, groupRejections };
}

/** Prepares extra raster variants for Quick Print text mode under `width_and_color`. */
export async function prepareQuickVariants({
  api,
  primaryPrinter,
  primaryCapabilities,
  primarySettings,
  primaryProfile,
  primaryBytes,
  candidatePrinters,
  renderGroupText,
  bwSettings,
}) {
  if (!candidatePrinters.length) return { variants: [], variantMeta: {}, groupRejections: {} };
  const capMap = await fetchCandidateCapabilities(api, candidatePrinters);
  const { groups, groupRejections } = groupPoolCandidates({
    primaryPrinter,
    primaryCapabilities,
    primarySettings,
    primaryProfile,
    candidates: candidatePrinters,
    candidateCapabilities: capMap,
  });
  const variants = [];
  const variantMeta = {};
  let totalBytes = primaryBytes;

  for (const group of groups) {
    try {
      const rendered = renderGroupText(group.profile, group.representative);
      const bw = await api('/api/images/monochrome', 'POST', {
        payload_base64: rendered.payload,
        settings: bwSettings,
      });
      const bytes = base64Bytes(bw.png_base64);
      if (totalBytes + bytes > MAX_SOURCE_BYTES) {
        for (const id of group.printer_ids) groupRejections[id] = '多机图片总大小超过 20 MB';
        continue;
      }
      totalBytes += bytes;
      const warnings = [...(bw.warnings || [])];
      if (rendered.overflow) {
        warnings.push(`${group.representative.model} 可打印区较窄，文字超出范围`);
      }
      variants.push({
        variant_id: group.variant_id,
        representative_printer_id: group.representative.id,
        settings: clone(group.settings),
        pages_base64: [bw.png_base64],
        warnings,
      });
      variantMeta[group.variant_id] = {
        capabilities: group.capabilities,
        printer: group.representative,
        profile: group.profile,
        requested_length_mm: rendered.requested_length_mm,
      };
    } catch (error) {
      const reason = conciseReason(error.message, '渲染失败');
      for (const id of group.printer_ids) groupRejections[id] = reason;
    }
  }
  return { variants, variantMeta, groupRejections };
}

/** Renders variant group switcher tabs when a pool preview contains multiple raster configs. */
export function variantTabsHtml(prepared, activeVariantId = PRIMARY_VARIANT_ID) {
  const variants = prepared?.preview?.variants;
  if (!Array.isArray(variants) || variants.length <= 1) return '';
  const buttons = variants.map((variant) => {
    const active = variant.variant_id === activeVariantId;
    const prof = variant.profile;
    const dpiText = prof ? `${prof.feed_dpi}×${prof.head_dpi} dpi` : '';
    const firstDim = variant.use_primary_pages
      ? prepared.preview.source_pages?.[0]
      : variant.source_pages?.[0];
    const pxText = firstDim ? `${firstDim.width}×${firstDim.height}` : '';
    const countText = Array.isArray(variant.printer_ids) ? `${variant.printer_ids.length} 台` : '';
    const label = variant.eligible
      ? `${variant.model || variant.variant_id} · ${dpiText}${countText ? ` (${countText})` : ''}`
      : `${variant.variant_id} · 不可用`;
    const tipText = variant.eligible
      ? `${variant.model || ''} ${dpiText}${pxText ? ` · ${pxText} 点` : ''}`
      : (variant.error || '该配置组不可用');
    return `<button type="button" role="tab" class="variant-tab${variant.eligible ? '' : ' is-invalid'}" aria-selected="${active}" data-variant-tab="${esc(variant.variant_id)}" ${variant.eligible ? '' : 'disabled'}${tip(tipText)}>${esc(label)}</button>`;
  }).join('');
  return `<div class="variant-tabs" role="tablist" aria-label="不同机型预览">${buttons}</div>`;
}

/** Renders the multi-device split plan summary and toggle inside the print preview dialog. */
export function splitPlanHtml(prepared, { splitEnabled = true, toggleId = '' } = {}) {
  const preview = prepared?.preview;
  if (!preview || preview.dispatch_mode !== 'pool') return '';
  if (preview.auto_distribute) {
    return `<div class="split-plan"><p class="sub">按整份自动分配至多台设备 ${info('按份分配多机，故障自动改派')}</p></div>`;
  }
  const plan = preview.split_plan;
  const eligibleCount = (preview.scheduling?.candidates || []).filter((c) => c.eligible).length;
  const totalPages = preview.output_order?.length || 0;
  if (eligibleCount <= 1 || totalPages <= 1 || !plan?.segments?.length) return '';
  const chosen = preview.scheduling.candidates.find((c) => c.printer_id === preview.scheduling.selected_printer_id);
  const toggleHtml = toggleId
    ? switchRow({ id: toggleId, labelHtml: `多机拆分并行打印 ${info('按排队量分段并行；不选则交最空闲设备')}`, checked: Boolean(splitEnabled), className: 'split-toggle', attrs: 'data-split-toggle' })
    : '';
  if (!splitEnabled || plan.segments.length <= 1) {
    return `<div class="split-plan">${toggleHtml}<p class="sub">不拆分，共 ${totalPages} 张，设备：${esc(chosen?.name || '自动')}</p></div>`;
  }
  const rows = plan.segments.map((seg) => (
    `<li><strong>${esc(seg.name)}</strong><span>第 ${seg.page_start}–${seg.page_end} 张（共 ${seg.page_count} 张）</span><span class="sub">原排队 ${seg.queue_pages_before} 张</span></li>`
  )).join('');
  return `<div class="split-plan">${toggleHtml}<ul class="split-segments">${rows}</ul></div>`;
}
