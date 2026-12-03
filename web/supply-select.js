// Manufacturer-scoped consumable catalog dropdown builder, width filter, effective profile
// calculation, and loaded-media mismatch checks. Uses only server catalogue data (GET /api/supplies).
import { KIND_TEXT, describeColours, describeLook, lookFrom, lookOfCombination, supplyArt } from './supply-art.js';

export const AUTO_SUPPLY_VALUE = '';
export const LOADED_SUPPLY_VALUE = '__loaded__';
export const OTHER_GROUP_LABEL = '其他类型';

const KIND_ORDER = {
  flexible: 0,
  fabric: 1,
  ribbon: 2,
  tube: 3,
  flag: 4,
  folder: 5,
  self_laminating: 6,
  pvc_tube: 7,
  die_cut: 8,
  stencil: 9,
};

const EPS_MM = 0.05;

export function formatWidthMm(mm) {
  if (!Number.isFinite(mm)) return '';
  return `${Number(mm.toFixed(2))} mm`;
}

/** Current physical width (mm) reported or registered for a native printer. */
export function deviceWidthMm(capabilities, printer) {
  const fromAppearance = Number(capabilities?.loaded_media?.appearance?.width_mm);
  if (Number.isFinite(fromAppearance) && fromAppearance > 0) return fromAppearance;
  const fromLoaded = Number(capabilities?.loaded_media?.width_mm);
  if (Number.isFinite(fromLoaded) && fromLoaded > 0) return fromLoaded;
  const fromPrinterPaper = Number(printer?.tape_width_mm);
  if (Number.isFinite(fromPrinterPaper) && fromPrinterPaper > 0) return fromPrinterPaper;
  const raw = Number(printer?.media_width_mm);
  if (!Number.isFinite(raw) || raw <= 0) return null;
  if ((capabilities?.adapter || printer?.adapter) === 'brother_raster') {
    if (raw === 4) return 3.5;
    if (raw === 5) return 5.2;
    if (raw === 11) return 11.2;
  }
  return raw;
}

function sameWidth(a, b) {
  return Number.isFinite(a) && Number.isFinite(b) && Math.abs(a - b) <= EPS_MM;
}

function orderEpsonTapeColors(colors) {
  const distinct = colors.filter((c, idx, all) => all.findIndex((other) => other.rgb === c.rgb) === idx);
  const white = distinct.filter((c) => c.rgb === '#ffffff');
  const rest = distinct.filter((c) => c.rgb !== '#ffffff');
  return [...white, ...rest];
}

function findMatchingCatalogItem(items, loadedLook, loadedMediaType, loadedWidthMm) {
  if (!Number.isInteger(loadedMediaType) || !Number.isFinite(loadedWidthMm)) return null;
  const sameTypeAndWidth = items.filter((item) => !item.pinned && item.expectedMediaType === loadedMediaType && sameWidth(item.widthMm, loadedWidthMm));
  if (!sameTypeAndWidth.length) return null;
  if (loadedLook?.tape?.code != null) {
    const exact = sameTypeAndWidth.find((item) =>
      item.look?.tape?.code === loadedLook.tape.code
      && (loadedLook.text?.code == null || item.look?.text?.code === loadedLook.text.code));
    if (exact) return exact;
    const byRgb = sameTypeAndWidth.find((item) =>
      item.look?.tape?.rgb === loadedLook.tape.rgb
      && (!loadedLook.text?.rgb || item.look?.text?.rgb === loadedLook.text.rgb));
    if (byRgb) return byRgb;
  }
  return sameTypeAndWidth[0];
}

/**
 * Builds the vendor-scoped supply dropdown model from `GET /api/supplies` and device capabilities:
 * - Pinned top items: "自动" (default) and "当前装载" (when device reported loaded media).
 * - Ordinary continuous tape items grouped by width in ascending order.
 * - Non-tape ("其他类型") items placed in one group at the bottom, sorted by width ascending.
 * - Width filter bar covering all standard widths of the manufacturer (plus any special loaded width
 *   and an "其他" pill for remaining special widths), with "全部" first.
 */
export function buildSupplyCatalog({ catalogue, capabilities, printer } = {}) {
  const adapter = capabilities?.adapter || printer?.adapter || '';
  const model = capabilities?.model || printer?.model || '';
  const mediaValues = capabilities?.fields?.expected_media_type?.values || [];
  const supportedCodes = new Set(mediaValues.map((v) => v.value).filter((v) => Number.isInteger(v)));
  const mediaValueLabel = (code, fallback) => mediaValues.find((v) => v.value === code)?.label || fallback;
  const loaded = capabilities?.loaded_media || null;
  const loadedLook = lookFrom(loaded?.appearance);
  const loadedWidthMm = deviceWidthMm(capabilities, printer);
  const loadedMediaType = Number.isInteger(loaded?.media_type) ? loaded.media_type : null;
  const maker = catalogue?.manufacturers?.find((entry) => entry.adapter === adapter) || null;

  const fallbackLook = loadedLook || { kind: 'tape', widthMm: loadedWidthMm || 12, tape: null, text: null };
  const autoOption = {
    value: AUTO_SUPPLY_VALUE,
    label: '自动',
    hint: loadedLook ? describeLook(loadedLook) : (loaded?.media_name || ''),
    art: supplyArt(fallbackLook, { width: 60 }),
    group: '',
    pinned: true,
    disabled: false,
    tip: '',
    isAuto: true,
    isLoaded: false,
    expectedMediaType: null,
    widthMm: null,
    lengthMm: null,
    widthCode: null,
    kind: loadedLook?.kind || 'tape',
    look: null,
    spec: null,
    filterKey: '',
  };

  // Fallback when the catalogue has not been loaded (for example, isolated panel tests).
  if (!maker) {
    const options = [autoOption];
    for (const item of mediaValues) {
      if (item.value === null) continue;
      options.push({
        value: `code:${item.value}`,
        label: item.label || `代码 ${item.value}`,
        hint: (item.limitations || [])[0] || '',
        art: supplyArt({ kind: 'tape', widthMm: loadedWidthMm || 12, tape: null, text: null }, { width: 60 }),
        group: '',
        pinned: true,
        disabled: false,
        tip: '',
        isAuto: false,
        isLoaded: false,
        expectedMediaType: item.value,
        widthMm: null,
        lengthMm: null,
        widthCode: null,
        kind: 'tape',
        look: null,
        spec: null,
        filterKey: '',
      });
    }
    return { adapter, model, hasCatalogue: false, loadedWidthMm, filters: null, options };
  }

  const whiteTape = maker.tape_colors.find((c) => c.rgb === '#ffffff') || null;
  const blackText = maker.text_colors.find((c) => c.rgb === '#000000') || null;
  const whiteText = maker.text_colors.find((c) => c.rgb === '#ffffff') || null;
  const kindNameOf = (code, fallbackKind) => maker.kinds?.find((k) => k.code === code)?.name || KIND_TEXT[fallbackKind] || '';
  const tapeMedia = (maker.media || []).filter((m) => m.kind === 'tape').slice().sort((a, b) => a.width_mm - b.width_mm);
  const tapeMediumForWidth = (w) => tapeMedia.find((m) => sameWidth(m.width_mm, w)) || null;
  const tapeItems = [];
  const otherItems = [];

  if (adapter === 'brother_raster') {
    const tapeCombos = (maker.combinations || []).filter((c) => c.kind === 'tape' && c.family !== '自覆膜 / FLe');
    const laminatedName = kindNameOf(1, 'tape');
    const nonLaminatedName = kindNameOf(3, 'tape');
    for (const m of tapeMedia) {
      const widthLabel = formatWidthMm(m.width_mm);
      const widthSupported = !model || (m.native_models || []).includes(model);
      const spec = (model && m.native_specs?.[model]) || null;
      const widthCode = spec?.width_code ?? (m.width_mm === 3.5 ? 4 : Math.round(m.width_mm));
      for (const c of tapeCombos) {
        const look = { ...lookOfCombination(maker, c, m.width_mm), kindName: laminatedName };
        const enabled = widthSupported && supportedCodes.has(1);
        const disabledReason = !widthSupported
          ? `该机型不支持 ${widthLabel}`
          : (!supportedCodes.has(1) ? '该机型不支持此耗材' : '');
        const colorLabel = describeColours(look) || c.id;
        tapeItems.push({
          value: `brother:tape:${m.width_mm}:${c.id}`,
          label: colorLabel,
          triggerLabel: `${widthLabel} · ${colorLabel}`,
          hint: c.family === '标准' ? laminatedName : `${laminatedName} · ${c.family}`,
          art: supplyArt(look, { width: 60 }),
          group: widthLabel,
          pinned: false,
          disabled: !enabled,
          tip: disabledReason,
          isAuto: false,
          isLoaded: false,
          expectedMediaType: 1,
          widthMm: m.width_mm,
          lengthMm: null,
          widthCode,
          kind: 'tape',
          look,
          spec,
        });
      }
      const nonLamLook = { kind: 'tape', kindName: nonLaminatedName, widthMm: m.width_mm, tape: whiteTape, text: blackText };
      const nonLamEnabled = widthSupported && supportedCodes.has(3);
      const nonLamReason = !widthSupported
        ? `该机型不支持 ${widthLabel}`
        : (!supportedCodes.has(3) ? '该机型不支持此耗材' : '');
      tapeItems.push({
        value: `brother:tape:${m.width_mm}:non_laminated`,
        label: nonLaminatedName,
        triggerLabel: `${widthLabel} · ${nonLaminatedName}`,
        hint: '不支持半切',
        art: supplyArt(nonLamLook, { width: 60 }),
        group: widthLabel,
        pinned: false,
        disabled: !nonLamEnabled,
        tip: nonLamReason,
        isAuto: false,
        isLoaded: false,
        anyColour: true,
        expectedMediaType: 3,
        widthMm: m.width_mm,
        lengthMm: null,
        widthCode,
        kind: 'tape',
        look: nonLamLook,
        spec,
      });
    }

    // Flexible ID (0x14 = 20): uses standard continuous tape widths.
    const flexCombos = (maker.combinations || []).filter((c) => c.kind === 'flexible');
    const flexName = kindNameOf(20, 'flexible');
    for (const m of tapeMedia) {
      const widthLabel = formatWidthMm(m.width_mm);
      const widthSupported = !model || (m.native_models || []).includes(model);
      const spec = (model && m.native_specs?.[model]) || null;
      const widthCode = spec?.width_code ?? (m.width_mm === 3.5 ? 4 : Math.round(m.width_mm));
      for (const c of flexCombos) {
        const look = { ...lookOfCombination(maker, c, m.width_mm), kindName: flexName };
        const enabled = widthSupported && supportedCodes.has(20);
        const reason = !supportedCodes.has(20)
          ? '该机型不支持此耗材'
          : (!widthSupported ? `该机型不支持 ${widthLabel}` : '');
        otherItems.push({
          value: `brother:flexible:${m.width_mm}:${c.id}`,
          label: `${widthLabel} · ${describeColours(look)}`,
          hint: flexName,
          art: supplyArt(look, { width: 60 }),
          group: OTHER_GROUP_LABEL,
          pinned: false,
          disabled: !enabled,
          tip: reason,
          isAuto: false,
          isLoaded: false,
          expectedMediaType: 20,
          widthMm: m.width_mm,
          lengthMm: null,
          widthCode,
          kind: 'flexible',
          look,
          spec,
        });
      }
    }

    // Fabric (0x04 = 4, 12 mm only) and satin ribbon (0x15 = 21, 12 / 24 mm).
    const fabricName = kindNameOf(4, 'fabric');
    const m12 = tapeMediumForWidth(12);
    const spec12 = (model && m12?.native_specs?.[model]) || null;
    for (const c of (maker.combinations || []).filter((entry) => entry.kind === 'fabric')) {
      const look = { ...lookOfCombination(maker, c, 12), kindName: fabricName };
      const enabled = (!model || Boolean(m12?.native_models?.includes(model))) && supportedCodes.has(4);
      otherItems.push({
        value: `brother:fabric:12:${c.id}`,
        label: `12 mm · ${describeColours(look)}`,
        hint: fabricName,
        art: supplyArt(look, { width: 60 }),
        group: OTHER_GROUP_LABEL,
        pinned: false,
        disabled: !enabled,
        tip: enabled ? '' : '该机型不支持此耗材',
        isAuto: false,
        isLoaded: false,
        expectedMediaType: 4,
        widthMm: 12,
        lengthMm: null,
        widthCode: spec12?.width_code ?? 12,
        kind: 'fabric',
        look,
        spec: spec12,
      });
    }

    const ribbonName = kindNameOf(21, 'ribbon');
    for (const w of [12, 24]) {
      const mw = tapeMediumForWidth(w);
      const specW = (model && mw?.native_specs?.[model]) || null;
      for (const c of (maker.combinations || []).filter((entry) => entry.kind === 'ribbon')) {
        const look = { ...lookOfCombination(maker, c, w), kindName: ribbonName };
        const enabled = (!model || Boolean(mw?.native_models?.includes(model))) && supportedCodes.has(21);
        otherItems.push({
          value: `brother:ribbon:${w}:${c.id}`,
          label: `${w} mm · ${describeColours(look)}`,
          hint: ribbonName,
          art: supplyArt(look, { width: 60 }),
          group: OTHER_GROUP_LABEL,
          pinned: false,
          disabled: !enabled,
          tip: enabled ? '' : '该机型不支持此耗材',
          isAuto: false,
          isLoaded: false,
          expectedMediaType: 21,
          widthMm: w,
          lengthMm: null,
          widthCode: specW?.width_code ?? w,
          kind: 'ribbon',
          look,
          spec: specW,
        });
      }
    }

    // Special media from brother::MEDIA: heat-shrink tubes (2:1 / 3:1), FLe flag, SL, PVC tubes.
    const tubeWhite = (maker.combinations || []).find((c) => c.id === 'BlackOnTubeWhite') || null;
    for (const m of (maker.media || []).filter((entry) => entry.kind !== 'tape')) {
      const code = Number.isInteger(m.media_type) ? m.media_type : null;
      const spec = (model && m.native_specs?.[model]) || null;
      const listedForModel = !model || (m.models || []).includes(model);
      const nativeForModel = !model || (m.native_models || []).includes(model);
      const enabled = code !== null && nativeForModel && supportedCodes.has(code);
      const reason = enabled
        ? ''
        : !listedForModel
          ? '该机型不支持此耗材'
          : !(m.native_models || []).length
            ? '暂不支持直接打印'
            : '该机型不支持直接打印';
      const kindLabel = code !== null ? kindNameOf(code, m.kind) : (KIND_TEXT[m.kind] || m.kind);
      const look = m.kind === 'tube' && tubeWhite
        ? { ...lookOfCombination(maker, tubeWhite, m.width_mm), kindName: kindLabel }
        : { kind: m.kind, kindName: kindLabel, widthMm: m.width_mm, tape: whiteTape, text: blackText };
      otherItems.push({
        value: `brother:${m.kind}:${m.id ?? m.name}`,
        label: m.name,
        hint: kindLabel,
        art: supplyArt(look, { width: 60 }),
        group: OTHER_GROUP_LABEL,
        pinned: false,
        disabled: !enabled,
        tip: reason,
        isAuto: false,
        isLoaded: false,
        anyColour: true,
        expectedMediaType: code,
        widthMm: m.width_mm,
        lengthMm: m.length_mm ?? null,
        widthCode: spec?.width_code ?? null,
        kind: m.kind,
        look,
        spec,
      });
    }

    // Stencil cassettes (never natively printed).
    for (const c of (maker.combinations || []).filter((entry) => entry.kind === 'stencil')) {
      const look = { ...lookOfCombination(maker, c, 12), kindName: KIND_TEXT.stencil };
      otherItems.push({
        value: `brother:stencil:${c.id}`,
        label: KIND_TEXT.stencil,
        hint: '暂不支持直接打印',
        art: supplyArt(look, { width: 60 }),
        group: OTHER_GROUP_LABEL,
        pinned: false,
        disabled: true,
        tip: '暂不支持直接打印',
        isAuto: false,
        isLoaded: false,
        expectedMediaType: null,
        widthMm: null,
        lengthMm: null,
        widthCode: null,
        kind: 'stencil',
        look,
        spec: null,
      });
    }
  } else if (adapter === 'epson_labelworks') {
    const tapeColors = orderEpsonTapeColors(maker.tape_colors || []);
    const normalName = kindNameOf(0, 'tape');
    for (const m of tapeMedia) {
      const widthLabel = formatWidthMm(m.width_mm);
      const widthSupported = !model || (m.native_models || []).includes(model);
      const spec = (model && m.native_specs?.[model]) || null;
      const widthCode = spec?.width_code ?? Math.round(m.width_mm);
      for (const color of tapeColors) {
        const text = color.rgb === '#000000' ? whiteText : blackText;
        const look = { kind: 'tape', kindName: normalName, widthMm: m.width_mm, tape: color, text };
        const enabled = widthSupported && supportedCodes.has(0);
        const reason = !widthSupported
          ? `该机型不支持 ${widthLabel}`
          : (!supportedCodes.has(0) ? '该机型不支持此耗材' : '');
        const colorLabel = describeColours(look) || color.name;
        tapeItems.push({
          value: `epson:tape:${m.width_mm}:c${color.code}`,
          label: colorLabel,
          triggerLabel: `${widthLabel} · ${colorLabel}`,
          hint: m.name,
          art: supplyArt(look, { width: 60 }),
          group: widthLabel,
          pinned: false,
          disabled: !enabled,
          tip: reason,
          isAuto: false,
          isLoaded: false,
          expectedMediaType: 0,
          widthMm: m.width_mm,
          lengthMm: null,
          widthCode,
          kind: 'tape',
          look,
          spec,
        });
      }
    }

    // Epson 12 mm ribbon (146) and iron-on fabric (150), opened on extended-status models.
    const m12 = tapeMediumForWidth(12);
    const spec12 = (model && m12?.native_specs?.[model]) || null;
    for (const [code, kind, fallbackLabel] of [
      [146, 'ribbon', '12 mm 缎带'],
      [150, 'fabric', '12 mm 烫印带'],
    ]) {
      const enabled = supportedCodes.has(code);
      const label = mediaValueLabel(code, fallbackLabel);
      const kindLabel = KIND_TEXT[kind] || kind;
      const look = { kind, kindName: kindLabel, widthMm: 12, tape: whiteTape, text: blackText };
      otherItems.push({
        value: `epson:${kind}:12:${code}`,
        label,
        hint: kindLabel,
        art: supplyArt(look, { width: 60 }),
        group: OTHER_GROUP_LABEL,
        pinned: false,
        disabled: !enabled,
        tip: enabled ? '' : '该机型不支持此耗材',
        isAuto: false,
        isLoaded: false,
        anyColour: true,
        expectedMediaType: code,
        widthMm: 12,
        lengthMm: null,
        widthCode: spec12?.width_code ?? 12,
        kind,
        look,
        spec: spec12,
      });
    }

    // Non-tape Epson media (folder, cable self-laminating, tubes, die-cut): catalogued, not natively printed.
    for (const m of (maker.media || []).filter((entry) => entry.kind !== 'tape')) {
      const listedForModel = !model || (m.models || []).includes(model);
      const kindLabel = KIND_TEXT[m.kind] || m.kind;
      const look = { kind: m.kind, kindName: kindLabel, widthMm: m.width_mm, tape: whiteTape, text: blackText };
      otherItems.push({
        value: `epson:${m.kind}:${m.id ?? m.name}`,
        label: m.name,
        hint: kindLabel,
        art: supplyArt(look, { width: 60 }),
        group: OTHER_GROUP_LABEL,
        pinned: false,
        disabled: true,
        tip: listedForModel ? '暂不支持直接打印' : '该机型不支持此耗材',
        isAuto: false,
        isLoaded: false,
        expectedMediaType: null,
        widthMm: m.width_mm,
        lengthMm: m.length_mm ?? null,
        widthCode: null,
        kind: m.kind,
        look,
        spec: null,
      });
    }
  }

  // Sort "其他类型" by width ascending (entries without width last), then kind order.
  otherItems.sort((a, b) => {
    const wa = Number.isFinite(a.widthMm) ? a.widthMm : Number.POSITIVE_INFINITY;
    const wb = Number.isFinite(b.widthMm) ? b.widthMm : Number.POSITIVE_INFINITY;
    if (wa !== wb) return wa - wb;
    return (KIND_ORDER[a.kind] ?? 99) - (KIND_ORDER[b.kind] ?? 99);
  });

  // Width filter buttons: "全部", every standard tape width (plus special loaded width if distinct),
  // and "其他" when remaining special widths exist.
  const filterWidths = [...tapeMedia.map((m) => m.width_mm)];
  if (Number.isFinite(loadedWidthMm) && !filterWidths.some((w) => sameWidth(w, loadedWidthMm))) {
    filterWidths.push(loadedWidthMm);
    filterWidths.sort((a, b) => a - b);
  }
  const assignFilterKey = (item) => {
    const matchedWidth = Number.isFinite(item.widthMm)
      ? filterWidths.find((w) => sameWidth(w, item.widthMm))
      : undefined;
    item.filterKey = matchedWidth !== undefined ? String(matchedWidth) : 'other';
  };
  tapeItems.forEach(assignFilterKey);
  otherItems.forEach(assignFilterKey);
  const hasOtherWidth = otherItems.some((item) => item.filterKey === 'other');
  const filters = [
    { value: 'all', label: '全部' },
    ...filterWidths.map((w) => ({ value: String(w), label: formatWidthMm(w) })),
    ...(hasOtherWidth ? [{ value: 'other', label: '其他' }] : []),
  ];

  // Top pinned items: default Auto, followed by the currently loaded consumable when reported.
  const pinned = [autoOption];
  if (loadedLook && loadedMediaType !== null) {
    const epsonBlocked = capabilities?.material_constraints?.native_material_supported === false;
    const loadedEnabled = supportedCodes.has(loadedMediaType) && !epsonBlocked;
    const kindText = loadedLook.kindName || KIND_TEXT[loadedLook.kind] || '';
    const colours = describeColours(loadedLook);
    const matched = findMatchingCatalogItem([...tapeItems, ...otherItems], loadedLook, loadedMediaType, loadedLook.widthMm);
    const loadedSummary = [formatWidthMm(loadedLook.widthMm), colours || kindText].filter(Boolean).join(' · ');
    pinned.push({
      value: LOADED_SUPPLY_VALUE,
      label: colours || [formatWidthMm(loadedLook.widthMm), kindText].filter(Boolean).join(' · ') || '当前装载',
      triggerLabel: loadedSummary ? `当前装载 · ${loadedSummary}` : '当前装载',
      hint: ['当前装载', formatWidthMm(loadedLook.widthMm), kindText].filter(Boolean).join(' · '),
      art: supplyArt(loadedLook, { width: 60 }),
      group: '',
      pinned: true,
      disabled: !loadedEnabled,
      tip: loadedEnabled ? '' : '当前耗材不支持直接打印',
      isAuto: false,
      isLoaded: true,
      matchedId: matched?.value || null,
      expectedMediaType: loadedMediaType,
      widthMm: loadedLook.widthMm,
      lengthMm: loaded?.length_mm ?? null,
      widthCode: loaded?.media_width_code ?? printer?.media_width_mm ?? null,
      kind: loadedLook.kind,
      look: loadedLook,
      spec: null,
      filterKey: '',
    });
  }

  return {
    adapter,
    model,
    hasCatalogue: true,
    loadedWidthMm,
    filters,
    options: [...pinned, ...tapeItems, ...otherItems],
  };
}

/** Default width filter when opening the dropdown: selected supply width, else device width, else "全部". */
export function defaultWidthFilter(catalog, selectedItem = null) {
  if (!catalog?.filters?.length) return '';
  if (selectedItem && !selectedItem.isAuto && !selectedItem.isLoaded && selectedItem.filterKey) {
    if (catalog.filters.some((f) => f.value === selectedItem.filterKey)) return selectedItem.filterKey;
  }
  if (Number.isFinite(catalog.loadedWidthMm)) {
    const match = catalog.filters.find((f) => f.value !== 'all' && f.value !== 'other' && sameWidth(Number(f.value), catalog.loadedWidthMm));
    if (match) return match.value;
  }
  return 'all';
}

/** Resolves a persisted frontend `supplySelection` against the current vendor catalog. */
export function resolveSupplySelection(selection, catalog) {
  if (!selection || !catalog) return null;
  if (selection.adapter && catalog.adapter && selection.adapter !== catalog.adapter) return null;
  if (selection.id === LOADED_SUPPLY_VALUE) {
    const loadedOpt = catalog.options.find((opt) => opt.value === LOADED_SUPPLY_VALUE);
    if (loadedOpt) {
      const sameType = selection.expectedMediaType == null || loadedOpt.expectedMediaType === selection.expectedMediaType;
      const sameW = !Number.isFinite(selection.widthMm) || sameWidth(loadedOpt.widthMm, selection.widthMm);
      if (sameType && sameW) return loadedOpt;
    }
    if (selection.matchedId) {
      const byMatched = catalog.options.find((opt) => opt.value === selection.matchedId);
      if (byMatched) return byMatched;
    }
    return null;
  }
  const direct = catalog.options.find((opt) => opt.value === selection.id);
  if (direct) return direct;
  // Legacy fallback: capabilities-only code selection.
  if (selection.expectedMediaType != null && !catalog.hasCatalogue) {
    return catalog.options.find((opt) => opt.expectedMediaType === selection.expectedMediaType) || null;
  }
  return null;
}

/**
 * Derives the effective design/preview PrintProfile for a selected catalogue supply.
 * Keeps the device profile unchanged when no supply is selected or when no alternate geometry applies.
 */
export function effectiveSupplyProfile(baseProfile, selectedItem) {
  if (!baseProfile || !selectedItem || selectedItem.isAuto || !selectedItem.spec) {
    return baseProfile;
  }
  if (
    selectedItem.isLoaded
    && Number.isFinite(selectedItem.widthMm)
    && Number.isFinite(baseProfile.tape_width_mm)
    && sameWidth(selectedItem.widthMm, baseProfile.tape_width_mm)
  ) {
    return baseProfile;
  }
  const spec = selectedItem.spec;
  const headDpi = spec.head_dpi || baseProfile.head_dpi;
  const printablePts = spec.printable_height_points || baseProfile.printable_height_points;
  const tapeMm = Number.isFinite(selectedItem.widthMm) ? selectedItem.widthMm : baseProfile.tape_width_mm;
  const printableMm = printablePts * 25.4 / headDpi;
  const crossMinMm = Number.isFinite(tapeMm) ? Math.max(0, (tapeMm - printableMm) / 2) : (baseProfile.cross_min_margin_mm ?? 0);

  if (selectedItem.kind === 'flag') {
    const feedDpi = spec.feed_dpi || baseProfile.feed_dpi;
    const marginDots = spec.margin_dots ?? baseProfile.margin_dots ?? 0;
    return {
      ...baseProfile,
      feed_dpi: feedDpi,
      head_dpi: headDpi,
      printable_height_points: printablePts,
      min_length_dots: spec.min_length_dots,
      max_length_dots: spec.max_length_dots,
      total_max_length_dots: spec.max_length_dots + 2 * marginDots,
      margin_dots: marginDots,
      min_margin_dots: marginDots,
      max_margin_dots: marginDots,
      actual_margin_mm: marginDots * 25.4 / feedDpi,
      tape_width_mm: tapeMm,
      cross_min_margin_mm: crossMinMm,
    };
  }

  if (selectedItem.kind === 'tube') {
    const feedDpi = spec.feed_dpi || baseProfile.feed_dpi;
    const marginDots = spec.margin_dots ?? baseProfile.margin_dots ?? 0;
    return {
      ...baseProfile,
      feed_dpi: feedDpi,
      head_dpi: headDpi,
      printable_height_points: printablePts,
      min_length_dots: spec.min_length_dots,
      max_length_dots: spec.max_length_dots,
      total_max_length_dots: spec.max_length_dots + 2 * marginDots,
      margin_dots: marginDots,
      min_margin_dots: marginDots,
      actual_margin_mm: marginDots * 25.4 / feedDpi,
      tape_width_mm: tapeMm,
      cross_min_margin_mm: crossMinMm,
    };
  }

  // Continuous tape / flexible / fabric / ribbon: keep active feed DPI unless base was fixed-length FLe.
  const baseWasFixed = baseProfile.min_length_dots === baseProfile.max_length_dots;
  if (baseWasFixed && spec.min_length_dots !== spec.max_length_dots) {
    const feedDpi = spec.feed_dpi || baseProfile.feed_dpi;
    const marginDots = spec.margin_dots ?? 0;
    return {
      ...baseProfile,
      feed_dpi: feedDpi,
      head_dpi: headDpi,
      printable_height_points: printablePts,
      min_length_dots: spec.min_length_dots,
      max_length_dots: spec.max_length_dots,
      total_max_length_dots: spec.max_length_dots + 2 * marginDots,
      margin_dots: marginDots,
      min_margin_dots: marginDots,
      actual_margin_mm: marginDots * 25.4 / feedDpi,
      tape_width_mm: tapeMm,
      cross_min_margin_mm: crossMinMm,
    };
  }

  return {
    ...baseProfile,
    head_dpi: headDpi,
    printable_height_points: printablePts,
    tape_width_mm: tapeMm,
    cross_min_margin_mm: crossMinMm,
  };
}

/**
 * Checks whether the selected catalogue supply mismatches the device's actually loaded consumable.
 * Width or media-type differences block printing with a concise error; colour-only differences
 * produce a non-blocking warning when the device reports colours.
 */
export function supplyMismatchStatus(selectedItem, capabilities, printer) {
  if (!selectedItem || selectedItem.isAuto) return { blockingError: '', colourWarning: '' };
  const loaded = capabilities?.loaded_media || null;
  const loadedWidth = deviceWidthMm(capabilities, printer);
  const loadedType = Number.isInteger(loaded?.media_type) ? loaded.media_type : null;
  const loadedLook = lookFrom(loaded?.appearance);

  const widthDiffers = Number.isFinite(selectedItem.widthMm) && Number.isFinite(loadedWidth) && !sameWidth(selectedItem.widthMm, loadedWidth);
  const typeDiffers = Number.isInteger(selectedItem.expectedMediaType) && loadedType !== null && selectedItem.expectedMediaType !== loadedType;
  if (widthDiffers || typeDiffers) {
    return { blockingError: '装载耗材与所选不符', colourWarning: '' };
  }
  if (selectedItem.anyColour) return { blockingError: '', colourWarning: '' };

  const selTape = selectedItem.look?.tape;
  const actTape = loadedLook?.tape;
  const selText = selectedItem.look?.text;
  const actText = loadedLook?.text;
  const tapeDiffers = Boolean(selTape?.rgb && actTape?.rgb && selTape.finish !== 'other' && actTape.finish !== 'other' && selTape.rgb !== actTape.rgb);
  const textDiffers = Boolean(selText?.rgb && actText?.rgb && selText.finish !== 'other' && actText.finish !== 'other' && selText.rgb !== actText.rgb);
  if (tapeDiffers || textDiffers) {
    return { blockingError: '', colourWarning: '装载带色与所选不同' };
  }
  return { blockingError: '', colourWarning: '' };
}
