/**
 * Single-source-of-truth consumable ("耗材") catalog builder backed directly by
 * `GET /api/supplies` and device `capabilities`.
 */
import * as M from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  findLoadedMatchIndex,
  getManufacturers,
  groupLabelForOption,
  groupOptions,
  makeCustomOption,
  matchManualOptionId,
  normalizeDisplayName,
  pickSpecForModel,
  type RawSupplyManufacturer,
  type RawSupplyMedium,
  readLoadedMediaSignature,
  resolveSavedManualOptionFromCatalog,
} from "./unified-media-catalog-helpers.ts";
import {
  asMediaPosNum,
  asMediaRec,
  asMediaStr,
  type BuildUnifiedMediaCatalogInput,
  CUSTOM_MEDIA_OPTION_ID,
  closeMediaMm,
  fmtMediaNum,
  LOADED_FALLBACK_OPTION_ID,
  type UnifiedMediaCatalogModel,
  type UnifiedMediaOption,
} from "./unified-media-catalog-types.ts";

export * from "./unified-media-catalog-types.ts";
export {
  computePhysicalMarginLimitsAndSummary,
  computeQlBicolorDefaultCrossMarginMm,
  computeQlBicolorPhysicalCrossInsetMm,
  isMonoNativeEditingActive,
  isQlBicolor62Canvas,
  resolveNoMarginFloorPatchForDocument,
  resolveQlBicolorPrintablePins,
  resolveUnifiedPhysicalPrintableAreaMm,
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedEdgeInsetsMm,
  type UnifiedEditingMediaContext,
  type UnifiedPhysicalPrintableAreaMm,
  type UnifiedPrintableAreaOptions,
  type UnifiedSafeAreaBoxMm,
  withUnifiedSafeAreaCanvas,
} from "./unified-media-printable.ts";
export {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  resolveEditingMedia,
  restoreZeroCrossMarginsOnWidthChange,
} from "./unified-media-profile.ts";

function extractSupportedMediaTypeCodes(capabilities: PrintCapabilities | null): Set<number> {
  const out = new Set<number>();
  const values = capabilities?.fields?.expected_media_type?.values;
  if (!Array.isArray(values)) return out;
  for (const item of values) {
    const val = asMediaRec(item)?.value;
    if (typeof val === "number" && Number.isInteger(val)) out.add(val);
  }
  return out;
}

function buildBoundOptionsFromCatalog(params: {
  readonly adapter: string;
  readonly model: string;
  readonly maker: RawSupplyManufacturer;
  readonly capabilities: PrintCapabilities | null;
}): UnifiedMediaOption[] {
  const { adapter, model, maker, capabilities } = params;
  const supportedCodes = extractSupportedMediaTypeCodes(capabilities);
  const options: UnifiedMediaOption[] = [];
  const seenIds = new Set<string>();
  const pushOpt = (opt: UnifiedMediaOption) => {
    if (seenIds.has(opt.id)) return;
    seenIds.add(opt.id);
    options.push(opt);
  };

  for (const m of maker.media ?? []) {
    const kind = m.kind ?? "tape";
    if (adapter === "brother_fbpl" && kind === "ribbon") continue;
    if (model && Array.isArray(m.native_models) && !m.native_models.includes(model)) continue;

    const code = asMediaStr(m.code);
    if (adapter === "brother_tdrj" && code === "custom") {
      pushOpt(makeCustomOption("brother_tdrj"));
      continue;
    }

    const mediaType = typeof m.media_type === "number" ? m.media_type : null;
    if (
      (adapter === "brother_raster" || adapter === "epson_labelworks") &&
      kind !== "tape" &&
      mediaType !== null &&
      supportedCodes.size > 0 &&
      !supportedCodes.has(mediaType)
    ) {
      continue;
    }

    const spec = pickSpecForModel(m, model);
    const widthMm =
      adapter === "brother_vc500w"
        ? (asMediaPosNum(spec?.nominal_width_mm) ?? asMediaPosNum(m.width_mm))
        : asMediaPosNum(m.width_mm);
    const lengthMm = asMediaPosNum(m.length_mm);
    const keyPart =
      code ?? (m.id != null ? String(m.id) : `${kind}:${widthMm ?? "free"}:${mediaType ?? ""}`);
    const rawName = asMediaStr(m.name) ?? (widthMm ? `${fmtMediaNum(widthMm)} mm` : kind);

    pushOpt({
      id: `${adapter}:${kind}:${keyPart}`,
      label: normalizeDisplayName(rawName),
      group: groupLabelForOption(adapter, kind, false),
      adapter,
      kind,
      widthMm,
      lengthMm,
      mediaType,
      mediaCode: code,
      shape: asMediaStr(m.shape),
      centerHoleNoPrintMm: asMediaPosNum(m.center_hole_no_print_mm),
      isLoaded: false,
      isCustom: false,
      ...(m.rfid ? { rfid: true } : {}),
      spec,
    });
  }

  if (adapter === "brother_raster" && supportedCodes.size > 0) {
    const tapeByWidth = new Map<number, UnifiedMediaOption>();
    for (const opt of options) {
      if (opt.kind === "tape" && opt.widthMm !== null) tapeByWidth.set(opt.widthMm, opt);
    }
    const tape12 = tapeByWidth.get(12);
    if (supportedCodes.has(4) && tape12) {
      pushOpt({
        ...tape12,
        id: "brother_raster:fabric:12",
        label: "12 mm 布带",
        group: "特殊耗材",
        kind: "fabric",
        mediaType: 4,
      });
    }
    if (supportedCodes.has(21)) {
      for (const w of [12, 24]) {
        const baseW = tapeByWidth.get(w);
        if (!baseW) continue;
        pushOpt({
          ...baseW,
          id: `brother_raster:ribbon:${w}`,
          label: `${w} mm 缎带`,
          group: "特殊耗材",
          kind: "ribbon",
          mediaType: 21,
        });
      }
    }
  } else if (adapter === "epson_labelworks" && supportedCodes.size > 0) {
    const base12 = options.find((o) => o.kind === "tape" && closeMediaMm(o.widthMm, 12));
    if (base12) {
      if (supportedCodes.has(146)) {
        pushOpt({
          ...base12,
          id: "epson_labelworks:ribbon:12",
          label: "12 mm 缎带",
          group: "特殊耗材",
          kind: "ribbon",
          mediaType: 146,
        });
      }
      if (supportedCodes.has(150)) {
        pushOpt({
          ...base12,
          id: "epson_labelworks:fabric:12",
          label: "12 mm 烫印带",
          group: "特殊耗材",
          kind: "fabric",
          mediaType: 150,
        });
      }
    }
  }
  return options;
}

function buildBoundFallbackFromCapabilities(
  adapter: string,
  capabilities: PrintCapabilities | null,
  loadedProfile: PrintModeProfile | null,
): UnifiedMediaOption[] {
  const options: UnifiedMediaOption[] = [];
  const mediaValues = capabilities?.fields?.media_code?.values;
  if (Array.isArray(mediaValues) && mediaValues.length > 0) {
    const headDpi = loadedProfile?.head_dpi ?? capabilities?.modes?.[0]?.head_dpi ?? 300;
    const feedDpi = loadedProfile?.feed_dpi ?? capabilities?.modes?.[0]?.feed_dpi ?? headDpi;
    for (const raw of mediaValues) {
      const rec = asMediaRec(raw);
      const code = asMediaStr(rec?.code);
      if (!rec || !code) continue;
      if (adapter === "brother_tdrj" && code === "custom") {
        options.push(makeCustomOption("brother_tdrj"));
        continue;
      }
      const rawKind = asMediaStr(rec.kind) ?? asMediaStr(rec.sensor_mode) ?? "continuous";
      const shape = asMediaStr(rec.shape);
      const kind =
        rawKind === "continuous"
          ? "tape"
          : shape === "round"
            ? "die_cut_round"
            : shape && shape !== "rectangular" && shape !== "rectangle"
              ? shape
              : "die_cut";
      const widthMm = asMediaPosNum(rec.width_mm);
      const lengthMm = asMediaPosNum(rec.length_mm);
      const printablePins =
        asMediaPosNum(rec.printable_pins) ?? asMediaPosNum(rec.printable_height_points);
      const fixedLenDots =
        asMediaPosNum(rec.printable_length_dots_300) ?? asMediaPosNum(rec.printable_length_dots);
      const marginDots =
        asMediaPosNum(rec.fixed_margin_dots_300) ??
        (fixedLenDots ? 0 : (loadedProfile?.min_margin_dots ?? loadedProfile?.margin_dots ?? 0));
      const label =
        asMediaStr(rec.name) ??
        (widthMm && lengthMm
          ? `${fmtMediaNum(widthMm)} × ${fmtMediaNum(lengthMm)} mm`
          : widthMm
            ? `${fmtMediaNum(widthMm)} mm 连续卷`
            : code);
      options.push({
        id: `${adapter}:${kind}:${code}`,
        label: normalizeDisplayName(label),
        group: groupLabelForOption(adapter, kind, false),
        adapter,
        kind,
        widthMm,
        lengthMm,
        mediaType: kind === "tape" ? (adapter === "brother_tdrj" ? 0x4a : 0x0a) : 0x0b,
        mediaCode: code,
        shape,
        centerHoleNoPrintMm: asMediaPosNum(rec.center_hole_no_print_mm),
        isLoaded: false,
        isCustom: false,
        spec: {
          media_code: code,
          head_dpi: headDpi,
          feed_dpi: feedDpi,
          ...(printablePins ? { printable_height_points: printablePins } : {}),
          ...(fixedLenDots
            ? {
                min_length_dots: fixedLenDots,
                max_length_dots: fixedLenDots,
                margin_dots: marginDots,
              }
            : {
                min_length_dots: loadedProfile?.min_length_dots ?? 150,
                max_length_dots: loadedProfile?.max_length_dots ?? 11811,
                margin_dots: marginDots,
              }),
          ...(rec.label_shape ? { label_shape: rec.label_shape } : {}),
        },
      });
    }
    return options;
  }

  if (adapter === "brother_vc500w") {
    for (const roll of M.VC500W_ROLL_SPECS) {
      options.push({
        id: `brother_vc500w:tape:${roll.nominalWidthMm}`,
        label: `${roll.nominalWidthMm} mm 彩色连续卷`,
        group: "彩色连续卷",
        adapter: "brother_vc500w",
        kind: "tape",
        widthMm: roll.nominalWidthMm,
        lengthMm: null,
        mediaType: null,
        mediaCode: roll.cassetteType,
        shape: "continuous",
        centerHoleNoPrintMm: null,
        isLoaded: false,
        isCustom: false,
        spec: {
          cassette_type: roll.cassetteType,
          nominal_width_mm: roll.nominalWidthMm,
          physical_width_mm: Number((roll.inchValue * 25.4).toFixed(2)),
          min_length_mm: roll.minLengthMm,
          max_length_mm: roll.maxLengthMm,
        },
      });
    }
  }
  return options;
}

function buildUnboundCatalogOptions(
  supplyCatalog: unknown,
  colorMode: M.UnifiedColorMode,
): UnifiedMediaOption[] {
  const byAdapter = new Map<string, RawSupplyManufacturer>();
  for (const maker of getManufacturers(supplyCatalog)) {
    if (maker.adapter) byAdapter.set(maker.adapter, maker);
  }
  const options: UnifiedMediaOption[] = [];
  const seenKey = new Set<string>();

  const order: readonly {
    adapter: string;
    filter: (m: RawSupplyMedium) => boolean;
    group: string;
  }[] =
    colorMode === "full_color"
      ? [
          { adapter: "brother_vc500w", filter: () => true, group: "彩色连续卷" },
          { adapter: "brother_raster", filter: (m) => m.kind === "tape", group: "标准标签带" },
          { adapter: "brother_ql", filter: (m) => m.kind === "tape", group: "连续卷" },
          { adapter: "brother_ql", filter: (m) => m.kind !== "tape", group: "模切标签" },
        ]
      : colorMode === "bicolor_black_red"
        ? [
            { adapter: "brother_ql", filter: (m) => m.kind === "tape", group: "连续卷" },
            { adapter: "brother_ql", filter: (m) => m.kind !== "tape", group: "模切标签" },
            { adapter: "brother_raster", filter: (m) => m.kind === "tape", group: "标准标签带" },
            { adapter: "brother_vc500w", filter: () => true, group: "彩色连续卷" },
          ]
        : [
            {
              adapter: "brother_raster",
              filter: (m) => m.kind === "tape",
              group: "Brother 标签带",
            },
            {
              adapter: "epson_labelworks",
              filter: (m) => m.kind === "tape",
              group: "Epson 标签带",
            },
            { adapter: "brother_ql", filter: (m) => m.kind === "tape", group: "连续卷" },
            { adapter: "brother_ql", filter: (m) => m.kind !== "tape", group: "模切标签" },
            { adapter: "brother_vc500w", filter: () => true, group: "彩色连续卷" },
            {
              adapter: "brother_raster",
              filter: (m) => m.kind === "tube" || m.kind === "flag",
              group: "特殊耗材",
            },
          ];

  for (const step of order) {
    const maker = byAdapter.get(step.adapter);
    if (!maker) continue;
    const sorted = (maker.media ?? [])
      .filter(step.filter)
      .slice()
      .sort((a, b) => (a.width_mm ?? 999) - (b.width_mm ?? 999));
    for (const m of sorted) {
      const kind = m.kind ?? "tape";
      const code = asMediaStr(m.code);
      if (step.adapter === "brother_tdrj" && code === "custom") continue;
      const spec = pickSpecForModel(m, "");
      const widthMm =
        step.adapter === "brother_vc500w"
          ? (asMediaPosNum(spec?.nominal_width_mm) ?? asMediaPosNum(m.width_mm))
          : asMediaPosNum(m.width_mm);
      if (widthMm === null) continue;
      const lengthMm = asMediaPosNum(m.length_mm);
      const mediaType = typeof m.media_type === "number" ? m.media_type : null;
      const dedup = `${step.adapter}:${step.group}:${kind}:${Math.round(widthMm * 10)}:${lengthMm ? Math.round(lengthMm * 10) : 0}`;
      if (seenKey.has(dedup)) continue;
      seenKey.add(dedup);
      const keyPart =
        code ?? (m.id != null ? String(m.id) : `${kind}:${widthMm ?? "free"}:${mediaType ?? ""}`);
      const label = normalizeDisplayName(
        asMediaStr(m.name) ??
          (lengthMm
            ? `${fmtMediaNum(widthMm)} × ${fmtMediaNum(lengthMm)} mm`
            : `${fmtMediaNum(widthMm)} mm`),
      );
      options.push({
        id: `${step.adapter}:${kind}:${keyPart}`,
        label,
        group: step.group,
        adapter: step.adapter,
        kind,
        widthMm,
        lengthMm,
        mediaType,
        mediaCode: code,
        shape: asMediaStr(m.shape),
        centerHoleNoPrintMm: asMediaPosNum(m.center_hole_no_print_mm),
        isLoaded: false,
        isCustom: false,
        spec,
      });
    }
  }

  options.push(makeCustomOption(""));
  return options;
}

/** Builds the unified `"耗材"` selector model from `/api/supplies` + device `capabilities`. */
export function buildUnifiedMediaCatalog(
  input: BuildUnifiedMediaCatalogInput,
): UnifiedMediaCatalogModel {
  const {
    printer,
    capabilities,
    media,
    supplyCatalog,
    colorMode,
    loadedProfile = null,
    doc,
  } = input;
  const adapter = capabilities?.adapter ?? printer?.adapter ?? "";
  const model = capabilities?.model ?? printer?.model ?? "";
  const isNativeBound = Boolean(printer && adapter !== "ipp" && adapter !== "raw_tcp");
  const makers = getManufacturers(supplyCatalog);

  let options: UnifiedMediaOption[];
  if (isNativeBound) {
    const maker = makers.find((m) => m.adapter === adapter) ?? null;
    options = maker
      ? buildBoundOptionsFromCatalog({ adapter, model, maker, capabilities })
      : buildBoundFallbackFromCapabilities(adapter, capabilities, loadedProfile);
  } else {
    options = buildUnboundCatalogOptions(supplyCatalog, colorMode);
  }

  let loadedOptionId: string | null = null;
  let loadedLabel: string | null = null;

  if (isNativeBound) {
    const loaded = readLoadedMediaSignature(printer, capabilities, media, loadedProfile);
    if (loaded.present) {
      const idx = findLoadedMatchIndex(options, loaded);
      const hit = idx >= 0 ? options[idx] : undefined;
      if (hit) {
        const marked: UnifiedMediaOption = { ...hit, isLoaded: true };
        options.splice(idx, 1);
        options.unshift(marked);
        loadedOptionId = marked.id;
        loadedLabel = marked.label;
      } else {
        const synthesized: UnifiedMediaOption = {
          id: LOADED_FALLBACK_OPTION_ID,
          label: loaded.label ?? "当前耗材",
          group: "当前装载",
          adapter,
          kind: loaded.kind ?? "tape",
          widthMm: loaded.widthMm,
          lengthMm: loaded.lengthMm,
          mediaType: loaded.mediaType,
          mediaCode: loaded.mediaCode,
          shape: asMediaStr(loadedProfile?.media_shape),
          centerHoleNoPrintMm: asMediaPosNum(loadedProfile?.center_hole_no_print_mm),
          isLoaded: true,
          isCustom: false,
          spec: loadedProfile ? (loadedProfile as unknown as Record<string, unknown>) : null,
        };
        options.unshift(synthesized);
        loadedOptionId = synthesized.id;
        loadedLabel = synthesized.label;
      }
    }
  }

  const sel = doc?.canvas.media_selection;
  const isManual = sel?.mode === "manual";
  const isCustom = isManual && sel.custom === true;
  let selectedOptionId: string | null = null;

  if (isManual && sel) {
    selectedOptionId = matchManualOptionId(sel, options);
    if (!selectedOptionId && isCustom) {
      options.push(makeCustomOption(adapter));
      selectedOptionId = CUSTOM_MEDIA_OPTION_ID;
    } else if (!selectedOptionId) {
      const fromCatalog = resolveSavedManualOptionFromCatalog({
        sel,
        makers,
        boundAdapter: adapter,
        boundModel: model,
      });
      if (fromCatalog) {
        options.push(fromCatalog);
        selectedOptionId = fromCatalog.id;
      } else if (sel.media_id) {
        options.push({
          id: sel.media_id,
          label: sel.label ?? (sel.width_mm ? `${fmtMediaNum(sel.width_mm)} mm` : "已选耗材"),
          group: groupLabelForOption(sel.adapter ?? adapter, sel.kind ?? "tape", false),
          adapter: sel.adapter ?? adapter,
          kind: sel.kind ?? "tape",
          widthMm: sel.width_mm ?? null,
          lengthMm: sel.length_mm ?? null,
          mediaType: sel.media_type ?? null,
          mediaCode: sel.media_code ?? null,
          shape: null,
          centerHoleNoPrintMm: null,
          isLoaded: false,
          isCustom: false,
          spec: null,
        });
        selectedOptionId = sel.media_id;
      }
    }
  }

  if (!selectedOptionId) {
    if (loadedOptionId) {
      selectedOptionId = loadedOptionId;
    } else if (!isNativeBound) {
      selectedOptionId = CUSTOM_MEDIA_OPTION_ID;
    } else {
      selectedOptionId = options[0]?.id ?? CUSTOM_MEDIA_OPTION_ID;
    }
  }

  return {
    bound: Boolean(printer),
    adapter,
    model,
    loadedOptionId,
    loadedLabel,
    selectedOptionId,
    isManual,
    isCustom,
    options,
    groups: groupOptions(options),
  };
}
