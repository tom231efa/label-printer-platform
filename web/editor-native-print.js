import { clone, esc, uuid } from './editor-model.js';
import { base64Bytes, jobName, normalizePrintSettings } from './print-settings.js';
import { extraCandidateIds, frozenCandidateTargets, printPriority, schedulingStrategy, verifyScheduling } from './print-pool.js';
import { tip } from './ui.js';

function normalizeVariants(variants, expectedPages, primaryBytes) {
  if (!Array.isArray(variants) || !variants.length) return [];
  if (variants.length > 3) throw new Error('多机配置最多 4 组');
  let total = primaryBytes;
  const seen = new Set(['primary']);
  return variants.map((variant) => {
    if (!variant || typeof variant !== 'object') throw new Error('多机配置格式无效');
    const id = variant.variant_id;
    if (typeof id !== 'string' || !/^[A-Za-z0-9_-]{1,64}$/.test(id) || seen.has(id)) throw new Error('多机配置标识无效或重复');
    seen.add(id);
    if (typeof variant.representative_printer_id !== 'string' || !variant.representative_printer_id) throw new Error('多机配置缺少代表设备');
    if (!Array.isArray(variant.pages_base64) || variant.pages_base64.length !== expectedPages) throw new Error('多机配置张数不一致');
    for (const [index, png] of variant.pages_base64.entries()) {
      if (typeof png !== 'string' || !png.length || png.length % 4 !== 0 || !/^[A-Za-z0-9+/]*={0,2}$/.test(png)) throw new Error(`第 ${index + 1} 张图像数据无效`);
      const bytes = base64Bytes(png);
      if (bytes < 1 || bytes > 8 * 1024 * 1024) throw new Error(`第 ${index + 1} 张图像超过 8 MB`);
      total += bytes;
    }
    if (total > 20 * 1024 * 1024) throw new Error('图像总大小超过 20 MB');
    return {
      variant_id: id,
      representative_printer_id: variant.representative_printer_id,
      settings: normalizePrintSettings(variant.settings),
      pages_base64: [...variant.pages_base64],
      ...(Array.isArray(variant.warnings) && variant.warnings.length ? { warnings: variant.warnings.map(String) } : {}),
    };
  });
}

function normalizeSourceRef(sourceRef) {
  if (!sourceRef || typeof sourceRef !== 'object') return null;
  const out = {};
  if (typeof sourceRef.template_id === 'string' && sourceRef.template_id) out.template_id = sourceRef.template_id;
  if (typeof sourceRef.draft_id === 'string' && sourceRef.draft_id) out.draft_id = sourceRef.draft_id;
  if (typeof sourceRef.source_kind === 'string' && sourceRef.source_kind) out.source_kind = sourceRef.source_kind;
  return Object.keys(out).length ? out : null;
}

export function nativeRequest({ printer_id, name, pages_base64, copies, settings, idempotency_key, media_signature = null, target_fingerprint = null, plan_fingerprint = null, dispatch_mode = 'fixed', candidate_targets = [], priority = 50, scheduling_strategy = null, variants = [], split = false, source_ref = null, tiled = false }) {
  if (typeof printer_id !== 'string' || !printer_id) throw new Error('请选择设备');
  if (!Array.isArray(pages_base64) || pages_base64.length < 1 || pages_base64.length > 100) throw new Error('单次任务须为 1–100 张');
  if (!Number.isSafeInteger(copies) || copies < 1 || copies > 1000 || pages_base64.length * copies > 1000) throw new Error('份数须为 1–1000，总计不超 1000 张');
  let total = 0;
  for (const [index, png] of pages_base64.entries()) {
    if (typeof png !== 'string' || !png.length || png.length % 4 !== 0 || !/^[A-Za-z0-9+/]*={0,2}$/.test(png)) throw new Error(`第 ${index + 1} 张图像数据无效`);
    const bytes = base64Bytes(png); if (bytes < 1 || bytes > 8 * 1024 * 1024) throw new Error(`第 ${index + 1} 张图像不能为空且不超 8 MB`); total += bytes;
  }
  if (total > 20 * 1024 * 1024) throw new Error('图像总大小超过 20 MB');
  if (typeof idempotency_key !== 'string' || !/^[A-Za-z0-9_-]{8,128}$/.test(idempotency_key)) throw new Error('请求编号无效');
  if (media_signature !== null && (typeof media_signature !== 'string' || !media_signature)) throw new Error('耗材状态已失效，请重新预览');
  if (plan_fingerprint !== null && !/^[a-f0-9]{64}$/.test(plan_fingerprint)) throw new Error('预览方案已失效，请重新预览');
  const strategy = scheduling_strategy != null ? schedulingStrategy(scheduling_strategy) : null;
  const targets = frozenCandidateTargets(candidate_targets);
  if (!['fixed', 'pool'].includes(dispatch_mode) || dispatch_mode === 'fixed' && targets.length || dispatch_mode === 'pool' && !targets.length) throw new Error('候选设备设置不一致，请重新预览');
  if (strategy !== 'width_and_color' && targets.some((target) => target.media_signature !== media_signature)) throw new Error('候选设备耗材不一致，请重新预览');
  const normalizedVariants = normalizeVariants(variants, pages_base64.length, total);
  if (normalizedVariants.length && dispatch_mode !== 'pool') throw new Error('单机打印不支持多组配置');
  if (split && dispatch_mode !== 'pool') throw new Error('单机打印不支持多机拆分');
  const normalizedSourceRef = normalizeSourceRef(source_ref);
  return {
    printer_id,
    name: jobName(name),
    pages_base64: [...pages_base64],
    copies,
    settings: normalizePrintSettings(settings),
    idempotency_key,
    media_signature,
    target_fingerprint,
    ...(plan_fingerprint ? { plan_fingerprint } : {}),
    dispatch_mode,
    candidate_targets: targets,
    priority: printPriority(priority),
    ...(strategy ? { scheduling_strategy: strategy } : {}),
    ...(normalizedVariants.length ? { variants: normalizedVariants } : {}),
    ...(split ? { split: true } : {}),
    ...(normalizedSourceRef ? { source_ref: normalizedSourceRef } : {}),
    ...(tiled ? { tiled: true } : {}),
  };
}

function validateCutArrays(cutAfter, halfCutAfter, expectedLength) {
  if (!Array.isArray(cutAfter) || cutAfter.length !== expectedLength || cutAfter.some((cut) => typeof cut !== 'boolean')) throw new Error('裁切设置不一致，请重试');
  if (!Array.isArray(halfCutAfter) || halfCutAfter.length !== expectedLength || halfCutAfter.some((cut) => cut !== null && typeof cut !== 'boolean')) throw new Error('半切设置不完整，请重试');
}

function validateOptionalBoolArray(arr, expectedLength) {
  if (arr == null) return;
  if (!Array.isArray(arr) || arr.length !== expectedLength || arr.some((flag) => typeof flag !== 'boolean')) {
    throw new Error('裁切设置不一致，请重试');
  }
}

function validateOptionalLengthFields(holder, expectedLength) {
  if (holder.page_lengths_mm != null) {
    if (!Array.isArray(holder.page_lengths_mm) || holder.page_lengths_mm.length !== expectedLength
      || holder.page_lengths_mm.some((n) => typeof n !== 'number' || !Number.isFinite(n) || n <= 0)) {
      throw new Error('预览长度数据无效，请重试');
    }
  }
  if (holder.total_length_mm != null && (typeof holder.total_length_mm !== 'number' || !Number.isFinite(holder.total_length_mm) || holder.total_length_mm < 0)) {
    throw new Error('预览长度数据无效，请重试');
  }
  if (holder.length_estimated != null && typeof holder.length_estimated !== 'boolean') {
    throw new Error('预览数据无效，请重试');
  }
  if (holder.pre_print_cut_estimated != null && typeof holder.pre_print_cut_estimated !== 'boolean') {
    throw new Error('预览数据无效，请重试');
  }
}

function verifySplitPlan(preview, selection = null) {
  const plan = preview.split_plan;
  if (plan == null) return;
  const totalPages = preview.output_order.length;
  if (!plan || typeof plan !== 'object' || !Array.isArray(plan.segments) || plan.total_pages !== totalPages) {
    throw new Error('拆分预览数据无效，请重试');
  }
  if (plan.split_active != null && typeof plan.split_active !== 'boolean') {
    throw new Error('拆分预览数据无效，请重试');
  }
  const splitActive = plan.segments.length > 1
    && preview.split !== false
    && (preview.split === true || plan.split_active === true || selection?.split === true);
  let expectedStart = 1;
  for (const seg of plan.segments) {
    if (!seg || typeof seg !== 'object'
      || !Number.isSafeInteger(seg.page_start) || !Number.isSafeInteger(seg.page_end) || !Number.isSafeInteger(seg.page_count)
      || seg.page_start !== expectedStart || seg.page_count < 1 || seg.page_end !== seg.page_start + seg.page_count - 1 || seg.page_end > totalPages) {
      throw new Error('拆分预览分段无效，请重试');
    }
    expectedStart = seg.page_end + 1;
    const hasCutData = seg.cut_after !== undefined || seg.half_cut_after !== undefined || seg.effective_settings !== undefined;
    if (splitActive || hasCutData) {
      validateCutArrays(seg.cut_after, seg.half_cut_after, seg.page_count);
      if (seg.effective_settings !== undefined) {
        normalizePrintSettings(seg.effective_settings);
      }
    }
    if (seg.page_lengths_mm !== undefined) {
      if (!Array.isArray(seg.page_lengths_mm) || seg.page_lengths_mm.length !== seg.page_count
        || seg.page_lengths_mm.some((n) => typeof n !== 'number' || !Number.isFinite(n) || n <= 0)) {
        throw new Error('拆分预览长度无效，请重试');
      }
    }
  }
  if (plan.segments.length > 0 && expectedStart - 1 !== totalPages) {
    throw new Error('拆分预览分段不完整，请重试');
  }
}

export function verifyNativePreview(preview, sourceCount, copies, selection = null) {
  if (!preview || !Array.isArray(preview.source_pages) || preview.source_pages.length !== sourceCount) throw new Error('预览张数不一致，请重试');
  const settings = normalizePrintSettings(preview.effective_settings);
  if (settings.mode === 'default') throw new Error('未获取打印模式，请同步后重试');
  if (!Array.isArray(preview.output_order) || preview.output_order.length !== sourceCount * copies || preview.output_order.length > 1000) throw new Error('预览输出张数不一致');
  const counts = Array(sourceCount).fill(0);
  for (const index of preview.output_order) { if (!Number.isSafeInteger(index) || index < 0 || index >= sourceCount) throw new Error('预览张号无效'); counts[index]++; }
  if (counts.some((count) => count !== copies)) throw new Error('预览份数与请求不符');
  validateCutArrays(preview.cut_after, preview.half_cut_after, preview.output_order.length);
  if (typeof preview.half_cut_requested !== 'boolean') throw new Error('半切设置不完整，请重试');
  for (const page of preview.source_pages) {
    if (!page || typeof page.png_base64 !== 'string' || !page.png_base64 || !Number.isSafeInteger(page.width) || !Number.isSafeInteger(page.height) || page.width < 1 || page.height < 1 || page.width > 20000 || page.height > 20000 || page.width * page.height > 16000000) throw new Error('预览图无效，请重试');
  }
  if (!preview.profile || typeof preview.profile !== 'object') throw new Error('未获取打印配置，请重试');
  if (!/^[a-f0-9]{64}$/.test(preview.target_fingerprint || '')) throw new Error('设备配置缺失，请同步后重试');
  if (preview.plan_fingerprint != null && !/^[a-f0-9]{64}$/.test(preview.plan_fingerprint)) throw new Error('预览方案校验无效，请重新预览');
  if (preview.media_signature !== null && (typeof preview.media_signature !== 'string' || !preview.media_signature)) throw new Error('耗材状态无效，请同步后重试');
  if (selection && preview.priority !== selection.priority) throw new Error('预览优先级不一致，请重新预览');
  if (preview.variants != null) {
    if (!Array.isArray(preview.variants) || preview.variants.length > 4) throw new Error('多机预览数据无效');
    for (const variant of preview.variants) {
      if (!variant || typeof variant.variant_id !== 'string' || typeof variant.eligible !== 'boolean') throw new Error('多机预览数据不完整');
      if (variant.eligible && !variant.use_primary_pages) {
        if (!Array.isArray(variant.source_pages) || variant.source_pages.length !== sourceCount) throw new Error('多机预览张数不一致');
        normalizePrintSettings(variant.effective_settings);
        if (variant.cut_after !== undefined || variant.half_cut_after !== undefined) {
          validateCutArrays(variant.cut_after, variant.half_cut_after, preview.output_order.length);
        }
        validateOptionalBoolArray(variant.cut_after_uncertain, preview.output_order.length);
        validateOptionalBoolArray(variant.half_cut_after_uncertain, preview.output_order.length);
        validateOptionalBoolArray(variant.pre_print_cut_uncertain, preview.output_order.length);
        validateOptionalLengthFields(variant, preview.output_order.length);
      }
    }
  }
  if (preview.auto_distribute != null && typeof preview.auto_distribute !== 'boolean') throw new Error('预览数据无效，请重试');
  validateOptionalBoolArray(preview.cut_after_uncertain, preview.output_order.length);
  validateOptionalBoolArray(preview.half_cut_after_uncertain, preview.output_order.length);
  validateOptionalBoolArray(preview.pre_print_cut_uncertain, preview.output_order.length);
  validateOptionalLengthFields(preview, preview.output_order.length);
  if (preview.selected_profile != null && typeof preview.selected_profile !== 'object') throw new Error('预览配置无效，请重试');
  if (preview.selected_settings != null) normalizePrintSettings(preview.selected_settings);
  verifySplitPlan(preview, selection);
  return { ...clone(preview), effective_settings: settings, scheduling: verifyScheduling(preview, selection) };
}

export async function prepareNativeJob({ api, printer_id, name, pages_base64, copies, settings, candidate_printer_ids = [], priority = 50, scheduling_strategy = null, variants = [], split = null, group_rejections = null, source_ref = null, tiled = false, idFactory = uuid }) {
  const strategy = scheduling_strategy != null ? schedulingStrategy(scheduling_strategy) : null;
  const candidates = extraCandidateIds(printer_id, candidate_printer_ids);
  const request = nativeRequest({
    printer_id,
    name,
    pages_base64,
    copies,
    settings,
    priority,
    scheduling_strategy: strategy,
    source_ref,
    tiled: Boolean(tiled),
    idempotency_key: idFactory(),
  });
  const selection = { printer_id, candidate_printer_ids: candidates, priority: request.priority, ...(strategy ? { scheduling_strategy: strategy } : {}) };
  const body = {
    ...selection,
    pages_base64: request.pages_base64,
    copies: request.copies,
    settings: request.settings,
    ...(Array.isArray(variants) && variants.length ? { variants } : {}),
    ...(typeof split === 'boolean' ? { split } : {}),
    ...(group_rejections && Object.keys(group_rejections).length ? { group_rejections } : {}),
    ...(tiled ? { tiled: true } : {}),
  };
  const result = await api('/api/print/preview', 'POST', body);
  const preview = verifyNativePreview(
    result,
    request.pages_base64.length,
    request.copies,
    { ...selection, ...(typeof split === 'boolean' ? { split } : {}) },
  );
  // source_pages are already mirrored for display. Keep original source bytes here.
  request.settings = clone(preview.effective_settings);
  request.media_signature = preview.media_signature;
  request.target_fingerprint = preview.target_fingerprint;
  if (preview.plan_fingerprint) request.plan_fingerprint = preview.plan_fingerprint;
  request.dispatch_mode = preview.dispatch_mode;
  request.candidate_targets = frozenCandidateTargets(preview.scheduling.targets);
  const resolvedStrategy = preview.scheduling?.strategy ?? preview.scheduling_strategy ?? strategy;
  if (resolvedStrategy) request.scheduling_strategy = schedulingStrategy(resolvedStrategy);
  if (Array.isArray(variants) && variants.length && Array.isArray(preview.variants)) {
    const usedVariantIds = new Set(request.candidate_targets.map((t) => t.variant_id).filter((id) => id && id !== 'primary'));
    const frozen = [];
    for (const inputVar of variants) {
      if (!usedVariantIds.has(inputVar.variant_id)) continue;
      const pv = preview.variants.find((item) => item.variant_id === inputVar.variant_id && item.eligible);
      if (!pv) continue;
      frozen.push({
        variant_id: inputVar.variant_id,
        representative_printer_id: inputVar.representative_printer_id,
        settings: clone(normalizePrintSettings(pv.effective_settings)),
        pages_base64: [...inputVar.pages_base64],
      });
    }
    if (frozen.length) request.variants = frozen;
  }
  if (!preview.auto_distribute && split === true && preview.dispatch_mode === 'pool' && preview.split_plan?.segments?.length > 1) {
    request.split = true;
  }
  return { request, preview };
}

function activeSplitSegment(prepared, physicalIndex) {
  if (!prepared?.request?.split) return null;
  const segments = prepared?.preview?.split_plan?.segments;
  if (!Array.isArray(segments) || segments.length <= 1) return null;
  const pageNumber = physicalIndex + 1;
  const seg = segments.find((item) => pageNumber >= item.page_start && pageNumber <= item.page_end);
  if (!seg || !Array.isArray(seg.cut_after) || !Array.isArray(seg.half_cut_after)) return null;
  return { seg, localIndex: pageNumber - seg.page_start };
}

function resolvePagePreCut(splitHit, splitVariant, source, index) {
  const localIndex = splitHit ? splitHit.localIndex : index;
  const useSeg = Boolean(splitHit && Array.isArray(splitHit.seg.leading_pad_dots));
  const holder = useSeg ? splitHit.seg : (splitHit && splitVariant ? splitVariant : source);
  const idx = useSeg ? localIndex : index;
  return {
    segment_local_index: localIndex,
    leading_pad_dots: Array.isArray(holder?.leading_pad_dots) ? (holder.leading_pad_dots[idx] ?? 0) : 0,
    leading_pad_mm: Array.isArray(holder?.leading_pad_mm) ? (holder.leading_pad_mm[idx] ?? 0) : 0,
    pre_print_cut_before: Array.isArray(holder?.pre_print_cut_before) ? Boolean(holder.pre_print_cut_before[idx]) : false,
  };
}

function selectedNonPrimaryVariant(prepared) {
  const preview = prepared?.preview;
  if (!preview || preview.dispatch_mode !== 'pool' || preview.auto_distribute) return null;
  if (!Array.isArray(preview.variants) || !preview.variants.length) return null;
  const selectedId = preview.scheduling?.selected_printer_id;
  if (!selectedId) return null;
  const cand = Array.isArray(preview.scheduling?.candidates)
    ? preview.scheduling.candidates.find((c) => c.printer_id === selectedId)
    : null;
  const vid = cand?.variant_id;
  if (!vid || vid === 'primary') return null;
  return preview.variants.find((item) => item.variant_id === vid && item.eligible && !item.use_primary_pages && Array.isArray(item.source_pages)) || null;
}

export function nativeDisplayPage(prepared, physicalIndex, variantId = 'primary') {
  if (!prepared || !Number.isSafeInteger(physicalIndex) || physicalIndex < 0 || physicalIndex >= prepared.preview.output_order.length) throw new Error('预览张号无效');
  const splitHit = activeSplitSegment(prepared, physicalIndex);
  const splitVariantId = splitHit?.seg?.variant_id || null;
  const splitVariant = splitVariantId && Array.isArray(prepared.preview.variants)
    ? prepared.preview.variants.find((item) => item.variant_id === splitVariantId)
    : null;
  const explicitVariant = variantId && variantId !== 'primary' && Array.isArray(prepared.preview.variants)
    ? prepared.preview.variants.find((item) => item.variant_id === variantId && item.eligible && !item.use_primary_pages && Array.isArray(item.source_pages))
    : null;
  const segmentVariant = !explicitVariant && splitHit && splitVariantId && splitVariantId !== 'primary'
    && splitVariant && splitVariant.eligible && !splitVariant.use_primary_pages && Array.isArray(splitVariant.source_pages)
    ? splitVariant
    : null;
  const selectedPeerVariant = !explicitVariant && !splitHit ? selectedNonPrimaryVariant(prepared) : null;
  const mediaVariant = explicitVariant || segmentVariant || selectedPeerVariant;

  if (mediaVariant) {
    const order = Array.isArray(mediaVariant.output_order) ? mediaVariant.output_order : prepared.preview.output_order;
    const sourceIndex = order[physicalIndex] ?? prepared.preview.output_order[physicalIndex];
    const matchingSplitHit = splitHit && (!explicitVariant || splitHit.seg.variant_id === explicitVariant.variant_id)
      ? splitHit
      : null;
    const useSelected = Boolean(selectedPeerVariant && !matchingSplitHit);
    const effSettings = matchingSplitHit?.seg.effective_settings
      ?? (useSelected ? prepared.preview.selected_settings : null)
      ?? mediaVariant.effective_settings;
    const resolvedProfile = matchingSplitHit?.seg.profile
      ?? ((useSelected && prepared.preview.selected_profile) || mediaVariant.profile);
    const segVariantId = matchingSplitHit?.seg.variant_id || mediaVariant.variant_id;
    const adapter = resolvedProfile?.adapter
      ?? prepared.variantMeta?.[segVariantId]?.printer?.adapter
      ?? null;
    const preCutSource = selectedPeerVariant ? prepared.preview : mediaVariant;
    const cutSource = selectedPeerVariant ? prepared.preview : mediaVariant;
    const physicalLengthMm = matchingSplitHit && Array.isArray(matchingSplitHit.seg.page_lengths_mm)
      ? matchingSplitHit.seg.page_lengths_mm[matchingSplitHit.localIndex]
      : (Array.isArray(cutSource.page_lengths_mm)
        ? cutSource.page_lengths_mm[physicalIndex]
        : null);
    const variantEstimated = matchingSplitHit
      ? false
      : typeof preCutSource.pre_print_cut_estimated === 'boolean'
        ? preCutSource.pre_print_cut_estimated
        : Boolean(prepared.preview.auto_distribute && adapter === 'epson_labelworks');
    return {
      ...(mediaVariant.source_pages[sourceIndex] ?? mediaVariant.source_pages[0]),
      source_index: sourceIndex,
      physical_index: physicalIndex,
      cut_after: matchingSplitHit ? matchingSplitHit.seg.cut_after[matchingSplitHit.localIndex] : cutSource.cut_after[physicalIndex],
      cut_after_uncertain: matchingSplitHit ? false : Boolean(cutSource.cut_after_uncertain?.[physicalIndex]),
      half_cut_after: matchingSplitHit ? matchingSplitHit.seg.half_cut_after[matchingSplitHit.localIndex] : cutSource.half_cut_after[physicalIndex],
      half_cut_after_uncertain: matchingSplitHit ? false : Boolean(cutSource.half_cut_after_uncertain?.[physicalIndex]),
      half_cut_requested: Boolean(effSettings?.half_cut || effSettings?.half_cut_continuous),
      ...resolvePagePreCut(matchingSplitHit, splitVariant, preCutSource, physicalIndex),
      pre_print_cut_uncertain: matchingSplitHit
        ? false
        : (Array.isArray(preCutSource.pre_print_cut_uncertain)
          ? Boolean(preCutSource.pre_print_cut_uncertain[physicalIndex])
          : null),
      pre_print_cut_estimated: variantEstimated,
      physical_length_mm: Number.isFinite(physicalLengthMm) ? physicalLengthMm : null,
      length_estimated: matchingSplitHit ? false : Boolean(cutSource.length_estimated),
      segment_is_last: matchingSplitHit ? physicalIndex + 1 === matchingSplitHit.seg.page_end : physicalIndex === prepared.preview.output_order.length - 1,
      adapter,
      segment_variant_id: segVariantId,
      profile: resolvedProfile,
      settings: effSettings,
    };
  }
  const sourceIndex = prepared.preview.output_order[physicalIndex];
  const useSelected = !splitHit && !prepared.preview.auto_distribute;
  const resolvedProfile = splitHit?.seg.profile ?? ((useSelected && prepared.preview.selected_profile) || prepared.preview.profile);
  const effSettings = splitHit?.seg.effective_settings
    ?? (useSelected ? prepared.preview.selected_settings : null)
    ?? prepared.request?.settings
    ?? prepared.preview.effective_settings;
  const segVariantId = splitVariantId || 'primary';
  const adapter = (splitHit && segVariantId !== 'primary'
    ? (splitVariant?.profile?.adapter ?? prepared.variantMeta?.[segVariantId]?.printer?.adapter)
    : null)
    ?? resolvedProfile?.adapter
    ?? prepared.printer?.adapter
    ?? null;
  const halfCutRequested = splitHit
    ? Boolean(effSettings?.half_cut || effSettings?.half_cut_continuous)
    : Boolean(prepared.preview.half_cut_requested || effSettings?.half_cut || effSettings?.half_cut_continuous);
  const estimated = splitHit
    ? false
    : typeof prepared.preview.pre_print_cut_estimated === 'boolean'
      ? prepared.preview.pre_print_cut_estimated
      : Boolean(prepared.preview.auto_distribute && adapter === 'epson_labelworks');
  const physicalLengthMm = splitHit && Array.isArray(splitHit.seg.page_lengths_mm)
    ? splitHit.seg.page_lengths_mm[splitHit.localIndex]
    : (Array.isArray(prepared.preview.page_lengths_mm) ? prepared.preview.page_lengths_mm[physicalIndex] : null);
  return {
    ...prepared.preview.source_pages[sourceIndex],
    source_index: sourceIndex,
    physical_index: physicalIndex,
    cut_after: splitHit ? splitHit.seg.cut_after[splitHit.localIndex] : prepared.preview.cut_after[physicalIndex],
    cut_after_uncertain: splitHit ? false : Boolean(prepared.preview.cut_after_uncertain?.[physicalIndex]),
    half_cut_after: splitHit ? splitHit.seg.half_cut_after[splitHit.localIndex] : prepared.preview.half_cut_after[physicalIndex],
    half_cut_after_uncertain: splitHit ? false : Boolean(prepared.preview.half_cut_after_uncertain?.[physicalIndex]),
    half_cut_requested: halfCutRequested,
    ...resolvePagePreCut(splitHit, splitVariant, prepared.preview, physicalIndex),
    pre_print_cut_uncertain: splitHit
      ? false
      : (Array.isArray(prepared.preview.pre_print_cut_uncertain)
        ? Boolean(prepared.preview.pre_print_cut_uncertain[physicalIndex])
        : null),
    pre_print_cut_estimated: estimated,
    physical_length_mm: Number.isFinite(physicalLengthMm) ? physicalLengthMm : null,
    length_estimated: splitHit ? false : Boolean(prepared.preview.length_estimated),
    segment_is_last: splitHit ? physicalIndex + 1 === splitHit.seg.page_end : physicalIndex === prepared.preview.output_order.length - 1,
    adapter,
    segment_variant_id: segVariantId,
    profile: resolvedProfile,
    settings: effSettings,
  };
}

/**
 * Summarizes backend-planned total physical tape usage (including device margins and leading pad)
 * for confirmation dialogs. Returns `null` if the preview payload predates per-page lengths.
 */
export function nativePreviewUsageSummary(prepared, variantId = 'primary') {
  const preview = prepared?.preview;
  const totalPages = preview?.output_order?.length || 0;
  if (!preview || totalPages < 1) return null;
  const splitActive = Boolean(prepared?.request?.split && preview.split_plan?.segments?.length > 1);
  if (!splitActive && variantId === 'primary' && Array.isArray(preview.page_lengths_mm) && preview.page_lengths_mm.length === totalPages) {
    const totalMm = Number.isFinite(preview.total_length_mm) && preview.total_length_mm > 0
      ? preview.total_length_mm
      : preview.page_lengths_mm.reduce((sum, len) => sum + len, 0);
    return {
      totalMm,
      estimated: Boolean(preview.length_estimated || preview.pre_print_cut_estimated),
      pageLengthsMm: preview.page_lengths_mm,
    };
  }
  if (!splitActive && variantId !== 'primary' && Array.isArray(preview.variants)) {
    const variant = preview.variants.find((item) => item.variant_id === variantId && item.eligible);
    if (variant && Array.isArray(variant.page_lengths_mm) && variant.page_lengths_mm.length === totalPages) {
      const totalMm = Number.isFinite(variant.total_length_mm) && variant.total_length_mm > 0
        ? variant.total_length_mm
        : variant.page_lengths_mm.reduce((sum, len) => sum + len, 0);
      return {
        totalMm,
        estimated: Boolean(variant.length_estimated || variant.pre_print_cut_estimated),
        pageLengthsMm: variant.page_lengths_mm,
      };
    }
  }
  const pageLengthsMm = [];
  let totalMm = 0;
  let estimated = false;
  for (let i = 0; i < totalPages; i += 1) {
    const page = nativeDisplayPage(prepared, i, variantId);
    if (!Number.isFinite(page.physical_length_mm) || page.physical_length_mm <= 0) return null;
    pageLengthsMm.push(page.physical_length_mm);
    totalMm += page.physical_length_mm;
    if (page.length_estimated || (page.pre_print_cut_estimated && page.leading_pad_mm > 0)) estimated = true;
  }
  return { totalMm, estimated, pageLengthsMm };
}

/**
 * Normalizes a backend `half_cut_after` value (`true | false | null | undefined`) before
 * rendering cut status badges. Only Epson LabelWorks uses `null` to signal "half-cut requested
 * without per-page feedback"; QL, TD/RJ, and non-partial-cutter FBPL return `null` to mean
 * "not applicable", which must resolve to `false` so cut badges never falsely show "半切".
 */
export function resolveEffectiveHalfCut(raw, {
  settings = null,
  adapter = null,
  capabilities = null,
  halfCutRequested = false,
} = {}) {
  if (raw === true) return true;
  if (raw === false) return false;
  if (capabilities?.fields?.half_cut?.supported === false) return false;
  const requested = Boolean(settings?.half_cut || settings?.half_cut_continuous || halfCutRequested);
  if (!requested) return false;
  const resolvedAdapter = adapter || capabilities?.adapter || null;
  if (resolvedAdapter && resolvedAdapter !== 'epson_labelworks') return false;
  return null;
}

/**
 * Maps a preview page's planned cut action to a single concise status badge descriptor.
 * Labels use the unified UI terms ("全切", "间隔", "半切", "不切割", "智能感应裁切").
 */
export function pageCutStatus(page, { settings = null, isLast = false, adapter = null, capabilities = null } = {}) {
  const effectiveSettings = settings ?? page?.settings ?? null;
  if (effectiveSettings?.special_tape_no_cut) {
    return { label: '不切割', tone: 'off', tip: '特殊色带（不剪切）' };
  }
  if (page?.cut_after_uncertain === true || page?.half_cut_after_uncertain === true) {
    return { label: '待定', tone: 'pending', tip: '按分配定' };
  }
  const effectiveHalfCut = resolveEffectiveHalfCut(page?.half_cut_after, {
    settings: effectiveSettings,
    adapter: adapter ?? page?.adapter ?? page?.profile?.adapter ?? null,
    capabilities,
    halfCutRequested: Boolean(page?.half_cut_requested),
  });
  const halfCutActive = effectiveHalfCut === true || effectiveHalfCut === null;
  const everyTip = effectiveSettings?.cut_mode === 'every_n' && effectiveSettings?.cut_every_n
    ? `间隔（每 ${effectiveSettings.cut_every_n} 张）`
    : '';
  if (!page?.cut_after) {
    if (isLast && effectiveSettings?.chain_print && !halfCutActive) {
      return { label: '不切割', tone: 'off', tip: '结束后不切断' };
    }
    if (halfCutActive) {
      return { label: '半切', tone: 'busy', tip: everyTip };
    }
    return { label: '不切割', tone: 'off', tip: everyTip };
  }
  if (effectiveSettings?.drop_stop) {
    return { label: '智能感应裁切', tone: 'good', tip: '' };
  }
  if (halfCutActive) {
    return { label: '全切 · 半切', tone: 'good', tip: everyTip };
  }
  return { label: '全切', tone: 'good', tip: everyTip };
}

/** Renders a page cut status descriptor using the shared status badge styling. */
export function cutStatusBadge(status) {
  if (!status?.label) return '';
  return `<span class="status ${esc(status.tone || '')}"${tip(status.tip || '')}>${esc(status.label)}</span>`;
}

/** Retains the exact request until the server confirms it, including after a lost response. */
export function createNativeSubmission(api) {
  let pending = null, flight = null;
  return {
    hasPending: () => pending !== null,
    discard() { if (flight) throw new Error('正在提交，暂时不能放弃'); pending = null; },
    send(request) {
      if (flight) return flight;
      if (!pending) {
        const frozen = nativeRequest(request);
        if (!/^[a-f0-9]{64}$/.test(frozen.target_fingerprint || '')) throw new Error('请先生成打印预览');
        pending = frozen;
      }
      flight = Promise.resolve().then(() => api('/api/jobs/native', 'POST', clone(pending))).then((response) => {
        const hasJob = Boolean(response?.job && typeof response.job.id === 'string' && response.job.id);
        const hasBatch = Boolean(response?.batch && typeof response.batch.batch_id === 'string' && response.batch.batch_id);
        if ((!hasJob && !hasBatch) || typeof response.created !== 'boolean') throw new Error('未收到任务确认，请重试');
        pending = null; return response;
      }).catch((error) => {
        if (error?.category === 'plan_changed') pending = null;
        throw error;
      }).finally(() => { flight = null; });
      return flight;
    },
  };
}
