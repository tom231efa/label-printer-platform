/**
 * Pure catalog-parsing, loaded-media matching, and option-grouping helpers extracted from
 * `unified-media-catalog.ts`.
 */
import type * as M from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  asMediaPosNum,
  asMediaRec,
  asMediaStr,
  CUSTOM_MEDIA_OPTION_ID,
  closeMediaMm,
  fmtMediaNum,
  type MediaCatalogPrinterLike,
  type UnifiedMediaGroup,
  type UnifiedMediaOption,
} from "./unified-media-catalog-types.ts";

export interface RawSupplyMedium {
  readonly id?: number | string | null;
  readonly code?: string | null;
  readonly name?: string;
  readonly kind?: string;
  readonly shape?: string | null;
  readonly width_mm?: number | null;
  readonly length_mm?: number | null;
  readonly center_hole_no_print_mm?: number | null;
  readonly rfid?: boolean;
  readonly media_type?: number | null;
  readonly native_models?: readonly string[];
  readonly native_specs?: Readonly<Record<string, Readonly<Record<string, unknown>>>>;
}

export interface RawSupplyManufacturer {
  readonly adapter?: string;
  readonly media?: readonly RawSupplyMedium[];
}

export function getManufacturers(supplyCatalog: unknown): readonly RawSupplyManufacturer[] {
  const rec = asMediaRec(supplyCatalog);
  if (!rec || !Array.isArray(rec.manufacturers)) return [];
  return rec.manufacturers as readonly RawSupplyManufacturer[];
}

export function groupLabelForOption(adapter: string, kind: string, isCustom: boolean): string {
  if (isCustom) return "自定义";
  if (adapter === "brother_vc500w") return "彩色连续卷";
  if (adapter === "brother_fbpl") return "标签纸";
  if (kind === "tape") {
    return adapter === "brother_raster" || adapter === "epson_labelworks" ? "标准标签带" : "连续卷";
  }
  if (kind === "die_cut" || kind === "die_cut_round" || kind === "die_cut_oval") return "模切标签";
  if (
    kind === "wristband" ||
    kind === "price_tag" ||
    kind === "glasses" ||
    kind === "self_expiring"
  ) {
    return "特种标签";
  }
  if (kind === "tube" || kind === "pvc_tube") return "热缩管";
  return "特殊耗材";
}

export function pickSpecForModel(
  m: RawSupplyMedium,
  model: string,
): Readonly<Record<string, unknown>> | null {
  const specs = m.native_specs;
  if (!specs) return null;
  if (model && specs[model]) return specs[model] ?? null;
  if (Array.isArray(m.native_models)) {
    for (const candidate of m.native_models) {
      if (specs[candidate]) return specs[candidate] ?? null;
    }
  }
  const firstKey = Object.keys(specs)[0];
  return firstKey ? (specs[firstKey] ?? null) : null;
}

export function normalizeDisplayName(raw: string): string {
  return raw
    .replace(/\s*\(CZ-\d+\)/gi, "")
    .replaceAll("全彩连续卷", "彩色连续卷")
    .trim();
}

export function makeCustomOption(adapter = ""): UnifiedMediaOption {
  return {
    id: CUSTOM_MEDIA_OPTION_ID,
    label: "自定义尺寸",
    group: "自定义",
    adapter,
    kind: "custom",
    widthMm: null,
    lengthMm: null,
    mediaType: null,
    mediaCode: adapter === "brother_tdrj" ? "custom" : null,
    shape: null,
    centerHoleNoPrintMm: null,
    isLoaded: false,
    isCustom: true,
    spec: null,
  };
}

export interface LoadedMediaSignature {
  readonly present: boolean;
  readonly widthMm: number | null;
  readonly lengthMm: number | null;
  readonly mediaType: number | null;
  readonly mediaCode: string | null;
  readonly kind: string | null;
  readonly label: string | null;
}

const EMPTY_LOADED: LoadedMediaSignature = {
  present: false,
  widthMm: null,
  lengthMm: null,
  mediaType: null,
  mediaCode: null,
  kind: null,
  label: null,
};

export function readLoadedMediaSignature(
  printer: MediaCatalogPrinterLike | null,
  capabilities: PrintCapabilities | null,
  media: Readonly<Record<string, unknown>> | null | undefined,
  loadedProfile: PrintModeProfile | null | undefined,
): LoadedMediaSignature {
  const adapter = capabilities?.adapter ?? printer?.adapter ?? "";
  if (adapter === "brother_fbpl") return EMPTY_LOADED;
  const capLoaded = asMediaRec(capabilities?.loaded_media);
  const capRoll = asMediaRec((capabilities as Record<string, unknown> | null)?.loaded_roll);
  const printerCaps = asMediaRec(printer?.capabilities);
  const printerRoll = asMediaRec(printerCaps?.loaded_roll);
  const printerLoaded = asMediaRec(printerCaps?.loaded_media);
  const supply = asMediaRec(printer?.supply);

  if (
    media?.kind === "no_media" ||
    capLoaded?.kind === "no_media" ||
    capRoll?.present === false ||
    printerRoll?.present === false ||
    (media?.media_type === 0 && (media.width_mm === 0 || media.width_mm == null)) ||
    (capLoaded?.media_type === 0 && (capLoaded.width_mm === 0 || capLoaded.width_mm == null))
  ) {
    return EMPTY_LOADED;
  }

  const widthMm =
    asMediaPosNum(media?.width_mm) ??
    asMediaPosNum(capLoaded?.width_mm) ??
    asMediaPosNum(capRoll?.nominal_width_mm) ??
    asMediaPosNum(printerRoll?.nominal_width_mm) ??
    asMediaPosNum(printerLoaded?.width_mm) ??
    asMediaPosNum(supply?.width_mm) ??
    asMediaPosNum(printer?.tape_width_mm) ??
    asMediaPosNum(printer?.media_width_mm) ??
    asMediaPosNum(loadedProfile?.tape_width_mm);
  if (adapter === "brother_tdrj" && widthMm === null) return EMPTY_LOADED;

  const lengthMm =
    asMediaPosNum(media?.length_mm) ??
    asMediaPosNum(capLoaded?.length_mm) ??
    asMediaPosNum(printerLoaded?.length_mm) ??
    asMediaPosNum(supply?.length_mm) ??
    asMediaPosNum(loadedProfile?.label_length_mm);
  const rawType = media?.media_type ?? capLoaded?.media_type ?? printerCaps?.media_type;
  const mediaType = typeof rawType === "number" && Number.isInteger(rawType) ? rawType : null;
  const mediaCode =
    asMediaStr(media?.matched_code) ??
    asMediaStr(capLoaded?.matched_code) ??
    asMediaStr(capRoll?.part_number) ??
    asMediaStr(printerRoll?.part_number) ??
    asMediaStr(supply?.media_code) ??
    asMediaStr(loadedProfile?.media_code);
  const kind =
    asMediaStr(asMediaRec(media?.appearance)?.kind) ??
    asMediaStr(media?.kind) ??
    asMediaStr(asMediaRec(capLoaded?.appearance)?.kind) ??
    asMediaStr(capLoaded?.kind) ??
    asMediaStr(supply?.kind);
  const rawLabel =
    asMediaStr(media?.media_name) ??
    asMediaStr(capLoaded?.display_name) ??
    asMediaStr(capLoaded?.media_name) ??
    asMediaStr(supply?.kind_name);

  if (widthMm === null && !mediaCode) return EMPTY_LOADED;
  const fallbackLabel =
    widthMm !== null && lengthMm !== null
      ? `${fmtMediaNum(widthMm)} × ${fmtMediaNum(lengthMm)} mm`
      : widthMm !== null
        ? `${fmtMediaNum(widthMm)} mm`
        : (mediaCode ?? "当前耗材");
  return {
    present: true,
    widthMm,
    lengthMm,
    mediaType,
    mediaCode,
    kind,
    label: rawLabel ? normalizeDisplayName(rawLabel) : fallbackLabel,
  };
}

export function findLoadedMatchIndex(
  options: readonly UnifiedMediaOption[],
  loaded: LoadedMediaSignature,
): number {
  if (!loaded.present) return -1;
  if (loaded.mediaCode) {
    const byCode = options.findIndex((o) => !o.isCustom && o.mediaCode === loaded.mediaCode);
    if (byCode >= 0) return byCode;
  }
  if (loaded.widthMm !== null) {
    const lengthOk = (o: UnifiedMediaOption) =>
      loaded.lengthMm === null ? o.lengthMm === null : closeMediaMm(o.lengthMm, loaded.lengthMm);
    if (loaded.mediaType !== null) {
      const idx = options.findIndex(
        (o) =>
          !o.isCustom &&
          o.mediaType === loaded.mediaType &&
          closeMediaMm(o.widthMm, loaded.widthMm) &&
          lengthOk(o),
      );
      if (idx >= 0) return idx;
    }
    if (loaded.kind) {
      const idx = options.findIndex(
        (o) =>
          !o.isCustom &&
          o.kind === loaded.kind &&
          closeMediaMm(o.widthMm, loaded.widthMm) &&
          lengthOk(o),
      );
      if (idx >= 0) return idx;
    }
    const bySize = options.findIndex(
      (o) =>
        !o.isCustom &&
        closeMediaMm(o.widthMm, loaded.widthMm) &&
        (loaded.lengthMm === null
          ? o.lengthMm === null && o.kind === "tape"
          : closeMediaMm(o.lengthMm, loaded.lengthMm)),
    );
    if (bySize >= 0) return bySize;
    return options.findIndex((o) => !o.isCustom && closeMediaMm(o.widthMm, loaded.widthMm));
  }
  return -1;
}

export function groupOptions(options: readonly UnifiedMediaOption[]): UnifiedMediaGroup[] {
  const byKey = new Map<string, { label: string; items: UnifiedMediaOption[] }>();
  for (const opt of options) {
    const key = opt.isLoaded ? "loaded" : opt.isCustom ? "custom" : opt.group;
    const label = opt.isLoaded ? "当前装载" : opt.group;
    const bucket = byKey.get(key);
    if (bucket) bucket.items.push(opt);
    else byKey.set(key, { label, items: [opt] });
  }
  return Array.from(byKey.entries()).map(([key, { label, items }]) => ({
    key,
    label,
    options: items,
  }));
}

export function matchManualOptionId(
  sel: M.UnifiedMediaSelection,
  options: readonly UnifiedMediaOption[],
): string | null {
  if (sel.custom) {
    return options.some((o) => o.id === CUSTOM_MEDIA_OPTION_ID) ? CUSTOM_MEDIA_OPTION_ID : null;
  }
  if (sel.media_id) {
    const exact = options.find((o) => o.id === sel.media_id);
    if (exact) return exact.id;
  }
  if (sel.media_code) {
    const byCode = options.find(
      (o) =>
        !o.isCustom &&
        o.mediaCode === sel.media_code &&
        (!sel.adapter || o.adapter === sel.adapter),
    );
    if (byCode) return byCode.id;
  }
  if (typeof sel.width_mm === "number") {
    const bySpec = options.find(
      (o) =>
        !o.isCustom &&
        (!sel.adapter || o.adapter === sel.adapter) &&
        closeMediaMm(o.widthMm, sel.width_mm) &&
        (sel.length_mm == null ? o.lengthMm === null : closeMediaMm(o.lengthMm, sel.length_mm)) &&
        (!sel.kind || o.kind === sel.kind) &&
        (sel.media_type == null || o.mediaType == null || o.mediaType === sel.media_type),
    );
    if (bySpec) return bySpec.id;
  }
  return null;
}

/**
 * Resolves a saved manual `media_selection` against the full `/api/supplies` catalog even when
 * the document is reopened on a different printer family or while unbound, preserving its real
 * `native_specs` printable height and margin bounds.
 */
export function resolveSavedManualOptionFromCatalog(params: {
  readonly sel: M.UnifiedMediaSelection;
  readonly makers: readonly RawSupplyManufacturer[];
  readonly boundAdapter: string;
  readonly boundModel: string;
}): UnifiedMediaOption | null {
  const { sel, makers, boundAdapter, boundModel } = params;
  if (sel.custom || makers.length === 0) return null;
  const candidateMakers = sel.adapter ? makers.filter((m) => m.adapter === sel.adapter) : makers;

  const toOption = (
    makerAdapter: string,
    m: RawSupplyMedium,
    spec: Readonly<Record<string, unknown>> | null,
    overrideKind?: string,
  ): UnifiedMediaOption => {
    const kind = overrideKind ?? m.kind ?? "tape";
    const code = asMediaStr(m.code);
    const mediaType = typeof m.media_type === "number" ? m.media_type : null;
    const widthMm =
      makerAdapter === "brother_vc500w"
        ? (asMediaPosNum(spec?.nominal_width_mm) ?? asMediaPosNum(m.width_mm))
        : asMediaPosNum(m.width_mm);
    const lengthMm = asMediaPosNum(m.length_mm);
    const keyPart =
      code ?? (m.id != null ? String(m.id) : `${kind}:${widthMm ?? "free"}:${mediaType ?? ""}`);
    const fallbackId = `${makerAdapter}:${kind}:${keyPart}`;
    const rawLabel =
      sel.label ??
      asMediaStr(m.name) ??
      (widthMm !== null ? `${fmtMediaNum(widthMm)} mm` : "已选耗材");
    return {
      id: sel.media_id ?? fallbackId,
      label: normalizeDisplayName(rawLabel),
      group: groupLabelForOption(makerAdapter, kind, false),
      adapter: makerAdapter,
      kind,
      widthMm: widthMm ?? sel.width_mm ?? null,
      lengthMm: lengthMm ?? sel.length_mm ?? null,
      mediaType: overrideKind ? (sel.media_type ?? mediaType) : mediaType,
      mediaCode: code ?? sel.media_code ?? null,
      shape: asMediaStr(m.shape),
      centerHoleNoPrintMm: asMediaPosNum(m.center_hole_no_print_mm),
      isLoaded: false,
      isCustom: false,
      ...(m.rfid ? { rfid: true } : {}),
      spec,
    };
  };

  for (const maker of candidateMakers) {
    const makerAdapter = maker.adapter ?? "";
    if (!makerAdapter) continue;
    const modelForSpec = makerAdapter === boundAdapter ? boundModel : "";
    const entries = maker.media ?? [];

    for (const m of entries) {
      const kind = m.kind ?? "tape";
      const code = asMediaStr(m.code);
      const mediaType = typeof m.media_type === "number" ? m.media_type : null;
      const spec = pickSpecForModel(m, modelForSpec);
      const widthMm =
        makerAdapter === "brother_vc500w"
          ? (asMediaPosNum(spec?.nominal_width_mm) ?? asMediaPosNum(m.width_mm))
          : asMediaPosNum(m.width_mm);
      const keyPart =
        code ?? (m.id != null ? String(m.id) : `${kind}:${widthMm ?? "free"}:${mediaType ?? ""}`);
      const optId = `${makerAdapter}:${kind}:${keyPart}`;
      if (sel.media_id && optId === sel.media_id) {
        return toOption(makerAdapter, m, spec);
      }
      if (sel.media_code && code === sel.media_code) {
        return toOption(makerAdapter, m, spec);
      }
    }

    if (typeof sel.width_mm === "number") {
      for (const m of entries) {
        const kind = m.kind ?? "tape";
        const mediaType = typeof m.media_type === "number" ? m.media_type : null;
        const spec = pickSpecForModel(m, modelForSpec);
        const widthMm =
          makerAdapter === "brother_vc500w"
            ? (asMediaPosNum(spec?.nominal_width_mm) ?? asMediaPosNum(m.width_mm))
            : asMediaPosNum(m.width_mm);
        const lengthMm = asMediaPosNum(m.length_mm);
        if (
          closeMediaMm(widthMm, sel.width_mm) &&
          (sel.length_mm == null ? lengthMm === null : closeMediaMm(lengthMm, sel.length_mm)) &&
          (!sel.kind || kind === sel.kind) &&
          (sel.media_type == null || mediaType == null || mediaType === sel.media_type)
        ) {
          return toOption(makerAdapter, m, spec);
        }
      }
      if (sel.kind === "ribbon" || sel.kind === "fabric") {
        for (const m of entries) {
          if ((m.kind ?? "tape") !== "tape") continue;
          const spec = pickSpecForModel(m, modelForSpec);
          const widthMm = asMediaPosNum(m.width_mm);
          if (closeMediaMm(widthMm, sel.width_mm)) {
            return toOption(makerAdapter, m, spec, sel.kind);
          }
        }
      }
    }
  }
  return null;
}
