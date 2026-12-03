/**
 * Epson LabelWorks "打印前裁切" visibility, capability normalization, serialization, validation,
 * and per-output-page preview padding/badge resolution.
 */
import type { UnifiedPrintSettingsPayload } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { formatPrintDisplayLength, formatPrintDisplayLengthCeil } from "./unified-print-devices.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPreviewVariantView,
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
} from "./unified-print-types.ts";

const EPSON_PRECUT_UNSUPPORTED_MEDIA = new Set([
  84, 85, 86, 87, 88, 96, 97, 98, 146, 147, 150, 151,
]);

function isSelectedMediaPrePrintCutSupported(
  capabilities: UnifiedPrintCapabilities | null | undefined,
  expectedMediaType: number | null | undefined,
): boolean {
  if (expectedMediaType === null || expectedMediaType === undefined) return true;
  const choices = capabilities?.fields?.expected_media_type?.values;
  if (Array.isArray(choices)) {
    for (const item of choices) {
      if (
        item &&
        typeof item === "object" &&
        (item as { value?: unknown }).value === expectedMediaType
      ) {
        const flag = (item as { pre_print_cut_supported?: unknown }).pre_print_cut_supported;
        if (typeof flag === "boolean") return flag;
      }
    }
  }
  return !EPSON_PRECUT_UNSUPPORTED_MEDIA.has(expectedMediaType);
}

export function isEpsonPrePrintCutVisible(
  capabilities: UnifiedPrintCapabilities | null | undefined,
  settings: Pick<UnifiedPrintDraftSettings, "cut_mode"> & {
    readonly expected_media_type?: number | null;
  },
): boolean {
  return (
    capabilities?.adapter === "epson_labelworks" &&
    capabilities.fields?.pre_print_cut?.supported === true &&
    settings.cut_mode !== "none" &&
    isSelectedMediaPrePrintCutSupported(capabilities, settings.expected_media_type)
  );
}

export function normalizePrePrintCutForCapabilities(
  draft: Pick<UnifiedPrintDraftSettings, "cut_mode" | "pre_print_cut"> & {
    readonly expected_media_type?: number | null;
  },
  capabilities: UnifiedPrintCapabilities | null | undefined,
): Pick<UnifiedPrintDraftSettings, "pre_print_cut"> {
  if (!capabilities?.native || !isEpsonPrePrintCutVisible(capabilities, draft)) {
    return { pre_print_cut: true };
  }
  return { pre_print_cut: draft.pre_print_cut !== false };
}

export function serializePrePrintCutForEpson(
  draft: Pick<UnifiedPrintDraftSettings, "cut_mode" | "pre_print_cut"> & {
    readonly expected_media_type?: number | null;
  },
  capabilities: UnifiedPrintCapabilities,
): Partial<Pick<UnifiedPrintSettingsPayload, "pre_print_cut">> {
  if (!isEpsonPrePrintCutVisible(capabilities, draft)) {
    return {};
  }
  return { pre_print_cut: draft.pre_print_cut !== false };
}

export function validatePrePrintCut(
  draft: Pick<UnifiedPrintDraftSettings, "cut_mode" | "pre_print_cut"> & {
    readonly expected_media_type?: number | null;
  },
  capabilities: UnifiedPrintCapabilities | null | undefined,
): readonly string[] {
  if (!capabilities?.native || draft.pre_print_cut !== false) return [];
  if (isEpsonPrePrintCutVisible(capabilities, draft)) return [];
  const reason = capabilities.fields?.pre_print_cut?.reason;
  return [
    typeof reason === "string" && reason.trim()
      ? reason.trim()
      : t("uPrint.epson.prePrintCutUnsupported"),
  ];
}

export interface OutputPagePreCutInfo {
  readonly adapter: string | null;
  readonly localIndex: number;
  readonly leadingPadDots: number;
  readonly leadingPadMm: number;
  readonly prePrintCutBefore: boolean;
  readonly prePrintCutUncertain?: boolean | null;
  readonly estimated?: boolean;
  readonly profile?: PrintModeProfile | null;
  readonly effectiveSettings: UnifiedPrintSettingsPayload | null;
}

export interface PreCutBadgeView {
  readonly label: string;
  readonly tone: "positive" | "neutral";
  readonly tip: string;
}

function isEpsonGroupStart(
  localIndex: number,
  settings: UnifiedPrintSettingsPayload | null | undefined,
): boolean {
  if (!Number.isSafeInteger(localIndex) || localIndex < 0) return false;
  if (localIndex === 0) return true;
  if (
    settings?.cut_mode === "every_n" &&
    typeof settings.cut_every_n === "number" &&
    Number.isSafeInteger(settings.cut_every_n) &&
    settings.cut_every_n >= 1
  ) {
    const n = settings.cut_every_n;
    const first =
      typeof settings.cut_first_group_n === "number" &&
      Number.isSafeInteger(settings.cut_first_group_n) &&
      settings.cut_first_group_n >= 1 &&
      settings.cut_first_group_n < n
        ? settings.cut_first_group_n
        : n;
    return localIndex >= first && (localIndex - first) % n === 0;
  }
  return false;
}

export function resolveOutputPagePreCutInfo(
  preview: UnifiedPreparedPreview | null,
  activeVariant: UnifiedPreviewVariantView | null,
  outputIdx: number,
): OutputPagePreCutInfo {
  if (preview?.kind !== "native" || outputIdx < 0) {
    return {
      adapter: null,
      localIndex: outputIdx,
      leadingPadDots: 0,
      leadingPadMm: 0,
      prePrintCutBefore: false,
      effectiveSettings: null,
    };
  }
  const splitActive = Boolean(
    preview.nativeRequest?.split === true &&
      preview.splitPlan &&
      preview.splitPlan.segments.length > 1,
  );
  if (splitActive && preview.splitPlan) {
    const pageNum = outputIdx + 1;
    const seg = preview.splitPlan.segments.find(
      (item) => pageNum >= item.page_start && pageNum <= item.page_end,
    );
    if (seg && (!activeVariant || seg.variant_id === activeVariant.variantId)) {
      const localIndex = pageNum - seg.page_start;
      const segVariant =
        seg.variant_id && seg.variant_id !== "primary"
          ? (preview.variants.find((v) => v.variantId === seg.variant_id) ?? null)
          : null;
      const segProfile = seg.profile ?? segVariant?.profile ?? preview.profile;
      const adapter =
        typeof segProfile?.adapter === "string"
          ? segProfile.adapter
          : segVariant
            ? null
            : preview.adapter;
      const hasSegPad = Array.isArray(seg.leading_pad_dots);
      return {
        adapter,
        localIndex,
        leadingPadDots: hasSegPad ? (seg.leading_pad_dots?.[localIndex] ?? 0) : 0,
        leadingPadMm: Array.isArray(seg.leading_pad_mm) ? (seg.leading_pad_mm[localIndex] ?? 0) : 0,
        prePrintCutBefore: Array.isArray(seg.pre_print_cut_before)
          ? Boolean(seg.pre_print_cut_before[localIndex])
          : false,
        prePrintCutUncertain: false,
        estimated: false,
        profile: segProfile,
        effectiveSettings:
          seg.effective_settings ?? segVariant?.effectiveSettings ?? preview.effectiveSettings,
      };
    }
  }
  if (activeVariant) {
    const adapter =
      typeof activeVariant.profile?.adapter === "string" ? activeVariant.profile.adapter : null;
    const estimated =
      typeof activeVariant.prePrintCutEstimated === "boolean"
        ? activeVariant.prePrintCutEstimated
        : Boolean(preview.autoDistribute && adapter === "epson_labelworks");
    return {
      adapter,
      localIndex: outputIdx,
      leadingPadDots: activeVariant.leadingPadDots?.[outputIdx] ?? 0,
      leadingPadMm: activeVariant.leadingPadMm?.[outputIdx] ?? 0,
      prePrintCutBefore: Boolean(activeVariant.prePrintCutBefore?.[outputIdx]),
      prePrintCutUncertain: Array.isArray(activeVariant.prePrintCutUncertain)
        ? Boolean(activeVariant.prePrintCutUncertain[outputIdx])
        : null,
      estimated,
      profile: activeVariant.profile,
      effectiveSettings: activeVariant.effectiveSettings ?? preview.effectiveSettings,
    };
  }
  const selectedPeerVariant =
    !preview.autoDistribute &&
    preview.dispatchMode === "pool" &&
    preview.selectedVariantId &&
    preview.selectedVariantId !== "primary"
      ? (preview.variants.find(
          (v) => v.variantId === preview.selectedVariantId && v.eligible && v.pages.length > 0,
        ) ?? null)
      : null;
  if (selectedPeerVariant) {
    const resolvedProfile = preview.selectedProfile ?? selectedPeerVariant.profile;
    const adapter =
      typeof resolvedProfile?.adapter === "string"
        ? resolvedProfile.adapter
        : typeof selectedPeerVariant.profile?.adapter === "string"
          ? selectedPeerVariant.profile.adapter
          : null;
    return {
      adapter,
      localIndex: outputIdx,
      leadingPadDots:
        preview.leadingPadDots?.[outputIdx] ?? selectedPeerVariant.leadingPadDots?.[outputIdx] ?? 0,
      leadingPadMm:
        preview.leadingPadMm?.[outputIdx] ?? selectedPeerVariant.leadingPadMm?.[outputIdx] ?? 0,
      prePrintCutBefore: Boolean(
        preview.prePrintCutBefore?.[outputIdx] ??
          selectedPeerVariant.prePrintCutBefore?.[outputIdx],
      ),
      estimated: false,
      profile: resolvedProfile,
      effectiveSettings:
        preview.selectedSettings ??
        selectedPeerVariant.effectiveSettings ??
        preview.effectiveSettings,
    };
  }
  const useSelected = !preview.autoDistribute;
  const resolvedProfile = (useSelected && preview.selectedProfile) || preview.profile;
  const resolvedSettings = (useSelected && preview.selectedSettings) || preview.effectiveSettings;
  const resolvedAdapter =
    typeof resolvedProfile?.adapter === "string" ? resolvedProfile.adapter : preview.adapter;
  const estimated =
    typeof preview.prePrintCutEstimated === "boolean"
      ? preview.prePrintCutEstimated
      : Boolean(preview.autoDistribute && resolvedAdapter === "epson_labelworks");
  return {
    adapter: resolvedAdapter,
    localIndex: outputIdx,
    leadingPadDots: preview.leadingPadDots?.[outputIdx] ?? 0,
    leadingPadMm: preview.leadingPadMm?.[outputIdx] ?? 0,
    prePrintCutBefore: Boolean(preview.prePrintCutBefore?.[outputIdx]),
    prePrintCutUncertain: Array.isArray(preview.prePrintCutUncertain)
      ? Boolean(preview.prePrintCutUncertain[outputIdx])
      : null,
    estimated,
    profile: resolvedProfile,
    effectiveSettings: resolvedSettings,
  };
}

function isFixedLengthProfile(profile: PrintModeProfile | null | undefined): boolean {
  if (!profile) return false;
  if (typeof profile.label_length_mm === "number" && profile.label_length_mm > 0) return true;
  return (
    typeof profile.min_length_dots === "number" &&
    typeof profile.max_length_dots === "number" &&
    profile.min_length_dots > 0 &&
    profile.min_length_dots === profile.max_length_dots
  );
}

export function resolvePreCutBadge(
  info: OutputPagePreCutInfo,
  unit: LengthUnit = "mm",
): PreCutBadgeView | null {
  if (info.adapter !== "epson_labelworks") return null;
  const eff = info.effectiveSettings;
  if (eff?.cut_mode === "none") return null;
  if (isFixedLengthProfile(info.profile)) return null;
  const expectedMedia = eff?.expected_media_type;
  if (typeof expectedMedia === "number" && EPSON_PRECUT_UNSUPPORTED_MEDIA.has(expectedMedia)) {
    return null;
  }
  const estimated = Boolean(info.estimated);
  const preCutUncertain =
    typeof info.prePrintCutUncertain === "boolean" ? info.prePrintCutUncertain : estimated;
  if (!preCutUncertain && info.prePrintCutBefore) {
    return {
      label: t("uPrint.preview.preCutOn"),
      tone: "positive",
      tip: t("uPrint.preview.preCutOnTip"),
    };
  }
  if (preCutUncertain && eff?.pre_print_cut !== false) {
    return {
      label: t("uPrint.preview.preCutSettingOn"),
      tone: "neutral",
      tip: t("uPrint.preview.preCutSettingOnTip"),
    };
  }
  const unitLabel = unit === "in" ? "in" : "mm";
  if (info.leadingPadDots > 0 && info.leadingPadMm > 0) {
    const padStr = estimated
      ? formatPrintDisplayLengthCeil(info.leadingPadMm, unit)
      : formatPrintDisplayLength(info.leadingPadMm, unit);
    return {
      label: t("uPrint.preview.preCutOff"),
      tone: "neutral",
      tip: t(estimated ? "uPrint.preview.preCutPadMaxTip" : "uPrint.preview.preCutPadTip", {
        pad: `${padStr} ${unitLabel}`,
      }),
    };
  }
  if (preCutUncertain || isEpsonGroupStart(info.localIndex, eff)) {
    return {
      label: t("uPrint.preview.preCutOff"),
      tone: "neutral",
      tip: t("uPrint.preview.preCutNoPadTip"),
    };
  }
  return null;
}

export function formatPreCutPhysicalSizeInfo(
  pageW: number,
  pageH: number,
  leadingPadMm: number,
  unit: LengthUnit,
  estimated = false,
): { readonly label: string; readonly title: string } | null {
  if (!Number.isFinite(leadingPadMm) || leadingPadMm <= 0) return null;
  const unitLabel = unit === "in" ? "in" : "mm";
  const sizeKey = estimated
    ? unit === "in"
      ? "uPrint.preview.sizeInMax"
      : "uPrint.preview.sizeMmMax"
    : unit === "in"
      ? "uPrint.preview.sizeIn"
      : "uPrint.preview.sizeMm";
  const tipKey = estimated
    ? "uPrint.preview.printAreaTipPreCutPadMax"
    : "uPrint.preview.printAreaTipPreCutPad";
  const formatBound = estimated ? formatPrintDisplayLengthCeil : formatPrintDisplayLength;
  return {
    label: t(sizeKey, {
      width: formatBound(pageW + leadingPadMm, unit),
      height: formatPrintDisplayLength(pageH, unit),
    }),
    title: t(tipKey, {
      image: `${formatPrintDisplayLength(pageW, unit)} ${unitLabel}`,
      pad: `${formatBound(leadingPadMm, unit)} ${unitLabel}`,
    }),
  };
}
