import type {
  UnifiedPreviewVariantResponse,
  UnifiedPrintSettingsPayload,
} from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import {
  formatPreCutPhysicalSizeInfo,
  type OutputPagePreCutInfo,
  resolveOutputPagePreCutInfo,
} from "./unified-epson-precut.ts";
import { formatPrintDisplayLength } from "./unified-print-devices.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPreviewPageView,
  UnifiedPreviewVariantView,
  UnifiedPrintDraftSettings,
} from "./unified-print-types.ts";

export interface ResolvedPreviewOutputPage {
  readonly page: UnifiedPreviewPageView | null;
  readonly profile: PrintModeProfile | null;
  readonly adapter: string | null;
  readonly effectiveSettings: UnifiedPrintSettingsPayload | null;
  readonly cutAfter: boolean;
  readonly cutAfterUncertain: boolean;
  readonly halfCutAfter: boolean | null;
  readonly halfCutAfterUncertain: boolean;
  readonly isSegmentLast: boolean;
  readonly physicalLengthMm: number | null;
  readonly lengthEstimated: boolean;
  readonly preCut: OutputPagePreCutInfo;
}

/** Extracts optional per-variant dynamic uncertainty and length metadata from preview payloads. */
export function mapVariantDynamicMetadata(
  v: Pick<
    UnifiedPreviewVariantResponse,
    | "cut_after_uncertain"
    | "half_cut_after_uncertain"
    | "pre_print_cut_uncertain"
    | "pre_print_cut_estimated"
    | "page_lengths_mm"
    | "total_length_mm"
    | "length_estimated"
  >,
): Pick<
  UnifiedPreviewVariantView,
  | "cutAfterUncertain"
  | "halfCutAfterUncertain"
  | "prePrintCutUncertain"
  | "prePrintCutEstimated"
  | "pageLengthsMm"
  | "totalLengthMm"
  | "lengthEstimated"
> {
  return {
    ...(v.cut_after_uncertain ? { cutAfterUncertain: v.cut_after_uncertain } : {}),
    ...(v.half_cut_after_uncertain ? { halfCutAfterUncertain: v.half_cut_after_uncertain } : {}),
    ...(v.pre_print_cut_uncertain ? { prePrintCutUncertain: v.pre_print_cut_uncertain } : {}),
    ...(typeof v.pre_print_cut_estimated === "boolean"
      ? { prePrintCutEstimated: v.pre_print_cut_estimated }
      : {}),
    ...(v.page_lengths_mm ? { pageLengthsMm: v.page_lengths_mm } : {}),
    ...(typeof v.total_length_mm === "number" ? { totalLengthMm: v.total_length_mm } : {}),
    ...(typeof v.length_estimated === "boolean" ? { lengthEstimated: v.length_estimated } : {}),
  };
}

/**
 * Resolves every visual and mechanical attribute of one output page (bitmap, physical size,
 * device profile, adapter, cut/half-cut status, and pre-print cut padding) from the single actual
 * segment or selected peer variant that will print it.
 */
export function resolveActivePreviewOutputPage(
  preview: UnifiedPreparedPreview | null,
  activeVariant: UnifiedPreviewVariantView | null,
  outputIdx: number,
): ResolvedPreviewOutputPage {
  const preCut = resolveOutputPagePreCutInfo(preview, activeVariant, outputIdx);
  if (!preview || outputIdx < 0) {
    return {
      page: null,
      profile: null,
      adapter: null,
      effectiveSettings: null,
      cutAfter: false,
      cutAfterUncertain: false,
      halfCutAfter: false,
      halfCutAfterUncertain: false,
      isSegmentLast: false,
      physicalLengthMm: null,
      lengthEstimated: false,
      preCut,
    };
  }
  const splitActive = Boolean(
    preview.kind === "native" &&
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
      const localIdx = pageNum - seg.page_start;
      const segVariant =
        activeVariant ??
        (seg.variant_id && seg.variant_id !== "primary"
          ? (preview.variants.find(
              (v) => v.variantId === seg.variant_id && v.eligible && v.pages.length > 0,
            ) ?? null)
          : null);
      const order = segVariant?.outputOrder ?? preview.outputOrder;
      const srcIdx = order[outputIdx] ?? preview.outputOrder[outputIdx] ?? 0;
      const pages = segVariant ? segVariant.pages : preview.pages;
      const fallbackCut = segVariant ? segVariant.cutAfter : preview.cutAfter;
      const fallbackHalf = segVariant ? segVariant.halfCutAfter : preview.halfCutAfter;
      const segLen = Array.isArray(seg.page_lengths_mm) ? seg.page_lengths_mm[localIdx] : undefined;
      const segProfile = seg.profile ?? segVariant?.profile ?? preview.profile ?? null;
      return {
        page: pages[srcIdx] ?? pages[0] ?? null,
        profile: segProfile,
        adapter:
          typeof segProfile?.adapter === "string"
            ? segProfile.adapter
            : segVariant
              ? preCut.adapter
              : preview.adapter,
        effectiveSettings:
          seg.effective_settings ??
          segVariant?.effectiveSettings ??
          preview.effectiveSettings ??
          null,
        cutAfter: Array.isArray(seg.cut_after)
          ? Boolean(seg.cut_after[localIdx])
          : Boolean(fallbackCut[outputIdx]),
        cutAfterUncertain: false,
        halfCutAfter: Array.isArray(seg.half_cut_after)
          ? (seg.half_cut_after[localIdx] ?? null)
          : outputIdx < fallbackHalf.length
            ? (fallbackHalf[outputIdx] ?? null)
            : false,
        halfCutAfterUncertain: false,
        isSegmentLast: pageNum === seg.page_end,
        physicalLengthMm: typeof segLen === "number" && Number.isFinite(segLen) ? segLen : null,
        lengthEstimated: false,
        preCut,
      };
    }
  }
  if (activeVariant) {
    const order = activeVariant.outputOrder;
    const srcIdx = order[outputIdx] ?? 0;
    const variantLen = activeVariant.pageLengthsMm?.[outputIdx];
    return {
      page: activeVariant.pages[srcIdx] ?? activeVariant.pages[0] ?? null,
      profile: activeVariant.profile ?? preview.profile ?? null,
      adapter:
        typeof activeVariant.profile?.adapter === "string"
          ? activeVariant.profile.adapter
          : preCut.adapter,
      effectiveSettings: activeVariant.effectiveSettings ?? preview.effectiveSettings ?? null,
      cutAfter: Boolean(activeVariant.cutAfter[outputIdx]),
      cutAfterUncertain: Boolean(activeVariant.cutAfterUncertain?.[outputIdx]),
      halfCutAfter:
        outputIdx < activeVariant.halfCutAfter.length
          ? (activeVariant.halfCutAfter[outputIdx] ?? null)
          : false,
      halfCutAfterUncertain: Boolean(activeVariant.halfCutAfterUncertain?.[outputIdx]),
      isSegmentLast: outputIdx === order.length - 1,
      physicalLengthMm:
        typeof variantLen === "number" && Number.isFinite(variantLen) ? variantLen : null,
      lengthEstimated: Boolean(activeVariant.lengthEstimated),
      preCut,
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
    const order = selectedPeerVariant.outputOrder;
    const srcIdx = order[outputIdx] ?? preview.outputOrder[outputIdx] ?? 0;
    const resolvedProfile =
      preview.selectedProfile ?? selectedPeerVariant.profile ?? preview.profile ?? null;
    const backendLen = preview.pageLengthsMm?.[outputIdx];
    return {
      page: selectedPeerVariant.pages[srcIdx] ?? selectedPeerVariant.pages[0] ?? null,
      profile: resolvedProfile,
      adapter:
        typeof resolvedProfile?.adapter === "string" ? resolvedProfile.adapter : preCut.adapter,
      effectiveSettings:
        preview.selectedSettings ??
        selectedPeerVariant.effectiveSettings ??
        preview.effectiveSettings ??
        null,
      cutAfter: Boolean((preview.cutAfter ?? selectedPeerVariant.cutAfter)[outputIdx]),
      cutAfterUncertain: false,
      halfCutAfter:
        outputIdx < preview.halfCutAfter.length
          ? (preview.halfCutAfter[outputIdx] ?? null)
          : (selectedPeerVariant.halfCutAfter[outputIdx] ?? false),
      halfCutAfterUncertain: false,
      isSegmentLast: outputIdx === preview.outputOrder.length - 1,
      physicalLengthMm:
        typeof backendLen === "number" && Number.isFinite(backendLen) ? backendLen : null,
      lengthEstimated: false,
      preCut,
    };
  }
  const srcIdx = preview.outputOrder[outputIdx] ?? 0;
  const useSelected = !preview.autoDistribute;
  const resolvedProfile = (useSelected && preview.selectedProfile) || preview.profile || null;
  const resolvedSettings =
    (useSelected && preview.selectedSettings) || preview.effectiveSettings || null;
  const backendLen = preview.pageLengthsMm?.[outputIdx];
  return {
    page: preview.pages[srcIdx] ?? preview.pages[0] ?? null,
    profile: resolvedProfile,
    adapter:
      typeof resolvedProfile?.adapter === "string" ? resolvedProfile.adapter : preview.adapter,
    effectiveSettings: resolvedSettings,
    cutAfter: Boolean(preview.cutAfter[outputIdx]),
    cutAfterUncertain: Boolean(preview.cutAfterUncertain?.[outputIdx]),
    halfCutAfter:
      outputIdx < preview.halfCutAfter.length ? (preview.halfCutAfter[outputIdx] ?? null) : false,
    halfCutAfterUncertain: Boolean(preview.halfCutAfterUncertain?.[outputIdx]),
    isSegmentLast: outputIdx === preview.outputOrder.length - 1,
    physicalLengthMm:
      typeof backendLen === "number" && Number.isFinite(backendLen) ? backendLen : null,
    lengthEstimated: Boolean(preview.lengthEstimated),
    preCut,
  };
}

/**
 * Computes total physical tape usage (including device margins and leading pad) for multi-page
 * previews, preferring backend `pageLengthsMm` / `totalLengthMm` / `lengthEstimated`.
 */
export function computeUnifiedEstimatedUsage(
  preview: UnifiedPreparedPreview | null,
  activeVariant: UnifiedPreviewVariantView | null,
  totalOut: number,
): { readonly totalMm: number; readonly estimated: boolean } | null {
  if (!preview || totalOut <= 1) return null;
  const splitActive = Boolean(
    preview.kind === "native" &&
      preview.nativeRequest?.split === true &&
      preview.splitPlan &&
      preview.splitPlan.segments.length > 1,
  );
  if (
    !splitActive &&
    preview.kind === "native" &&
    activeVariant &&
    Array.isArray(activeVariant.pageLengthsMm) &&
    activeVariant.pageLengthsMm.length === totalOut
  ) {
    const totalMm =
      typeof activeVariant.totalLengthMm === "number" &&
      Number.isFinite(activeVariant.totalLengthMm) &&
      activeVariant.totalLengthMm > 0
        ? activeVariant.totalLengthMm
        : activeVariant.pageLengthsMm.reduce((sum, len) => sum + len, 0);
    if (totalMm <= 0) return null;
    return {
      totalMm,
      estimated: Boolean(activeVariant.lengthEstimated || activeVariant.prePrintCutEstimated),
    };
  }
  if (
    !activeVariant &&
    !splitActive &&
    preview.kind === "native" &&
    Array.isArray(preview.pageLengthsMm) &&
    preview.pageLengthsMm.length === totalOut
  ) {
    const totalMm =
      typeof preview.totalLengthMm === "number" &&
      Number.isFinite(preview.totalLengthMm) &&
      preview.totalLengthMm > 0
        ? preview.totalLengthMm
        : preview.pageLengthsMm.reduce((sum, len) => sum + len, 0);
    if (totalMm <= 0) return null;
    return {
      totalMm,
      estimated: Boolean(preview.lengthEstimated || preview.prePrintCutEstimated),
    };
  }
  const pageLenFromView = (
    pg: UnifiedPreviewPageView | null,
    profile: PrintModeProfile | null,
    padMm: number,
  ): number => {
    const feedDpi = profile?.feed_dpi ?? 0;
    const base = Number.isFinite(pg?.finalLengthMm)
      ? (pg?.finalLengthMm as number)
      : Number.isFinite(pg?.widthMm)
        ? (pg?.widthMm as number)
        : pg && feedDpi > 0
          ? (pg.widthPx * 25.4) / feedDpi
          : 0;
    return base > 0 ? base + (Number.isFinite(padMm) && padMm > 0 ? padMm : 0) : 0;
  };
  const dynamicVariants =
    preview.autoDistribute && !activeVariant
      ? preview.variants.filter((v) => v.eligible && v.pages.length > 0)
      : [];
  let totalMm = 0;
  let estimated = false;
  for (let i = 0; i < totalOut; i += 1) {
    const item = resolveActivePreviewOutputPage(preview, activeVariant, i);
    if (item.physicalLengthMm !== null && item.physicalLengthMm > 0) {
      totalMm += item.physicalLengthMm;
      if (item.lengthEstimated || (item.preCut.estimated && item.preCut.leadingPadMm > 0)) {
        estimated = true;
      }
      continue;
    }
    const baseLen = pageLenFromView(item.page, item.profile, item.preCut.leadingPadMm);
    if (baseLen <= 0) return null;
    let maxLen = baseLen;
    let minLen = baseLen;
    if (item.preCut.estimated && item.preCut.leadingPadMm > 0) estimated = true;
    for (const v of dynamicVariants) {
      const srcIdx = v.outputOrder[i] ?? preview.outputOrder[i] ?? 0;
      const vLen = pageLenFromView(
        v.pages[srcIdx] ?? v.pages[0] ?? null,
        v.profile,
        v.leadingPadMm?.[i] ?? 0,
      );
      if (vLen > 0) {
        if (vLen > maxLen) maxLen = vLen;
        if (vLen < minLen) minLen = vLen;
      }
    }
    if (maxLen - minLen > 1e-4) estimated = true;
    totalMm += maxLen;
  }
  return totalMm > 0 ? { totalMm, estimated } : null;
}

/**
 * Computes live visual filter for VC-500W brightness & RGB balance adjustments
 * without mutating the PNG submitted to the printer.
 */
export function buildVc500wTintStyle(settings: UnifiedPrintDraftSettings): {
  readonly filter?: string;
  readonly overlayBg?: string;
} {
  const brightnessDelta = settings.brightness * 0.06;
  const [r, g, b] = settings.color_balance;
  const filter =
    settings.brightness !== 0 ? `brightness(${(1 + brightnessDelta).toFixed(2)})` : undefined;
  const maxAbs = Math.max(Math.abs(r), Math.abs(g), Math.abs(b));
  if (maxAbs === 0) return { filter };
  const red = Math.max(0, Math.min(255, Math.round(128 + r * 36)));
  const green = Math.max(0, Math.min(255, Math.round(128 + g * 36)));
  const blue = Math.max(0, Math.min(255, Math.round(128 + b * 36)));
  const alpha = (maxAbs * 0.06).toFixed(2);
  return {
    filter,
    overlayBg: `rgba(${red}, ${green}, ${blue}, ${alpha})`,
  };
}

export function buildPhysicalSizeInfo(params: {
  readonly currentPage: UnifiedPreviewPageView | null;
  readonly leadingPadMm: number;
  readonly estimated?: boolean;
  readonly canvas: UnifiedDocument["canvas"];
  readonly tilingEnabled: boolean;
  readonly unit: LengthUnit;
}): { readonly label: string; readonly title: string | undefined } {
  const { currentPage, leadingPadMm, estimated = false, canvas, tilingEnabled, unit } = params;
  const pageW = Number.isFinite(currentPage?.widthMm)
    ? (currentPage?.widthMm as number)
    : canvas.width_mm;
  const pageH = Number.isFinite(currentPage?.heightMm)
    ? (currentPage?.heightMm as number)
    : canvas.height_mm;
  const preCutSize = formatPreCutPhysicalSizeInfo(pageW, pageH, leadingPadMm, unit, estimated);
  if (preCutSize) return preCutSize;

  const width = formatPrintDisplayLength(pageW, unit);
  const height = formatPrintDisplayLength(pageH, unit);
  const unitLabel = unit === "in" ? "in" : "mm";

  const marginMm = currentPage?.deviceMarginMm;
  const finalLenMm = currentPage?.finalLengthMm;
  const isAutoLength = canvas.length_mode === "auto";
  const isPortrait = canvas.orientation === "portrait";
  const pageDynamicFeedMm =
    typeof finalLenMm === "number" && Number.isFinite(finalLenMm) && finalLenMm > 0
      ? finalLenMm
      : isPortrait && Math.abs(pageH - canvas.width_mm) <= 0.15
        ? pageW
        : isPortrait
          ? pageH
          : pageW;
  const nomW = isAutoLength && !isPortrait && currentPage ? pageDynamicFeedMm : canvas.width_mm;
  const nomH = isAutoLength && isPortrait && currentPage ? pageDynamicFeedMm : canvas.height_mm;
  const matchesNormal = Math.abs(pageW - nomW) <= 0.15 && Math.abs(pageH - nomH) <= 0.15;
  const matchesRotated =
    isPortrait && Math.abs(pageW - nomH) <= 0.15 && Math.abs(pageH - nomW) <= 0.15;
  const hasMarginTrim = Boolean(
    currentPage?.hasDeviceMargin &&
      typeof marginMm === "number" &&
      Number.isFinite(marginMm) &&
      marginMm > 0 &&
      typeof finalLenMm === "number" &&
      Number.isFinite(finalLenMm) &&
      Math.abs(finalLenMm - pageW) > 0.15,
  );
  const differsFromCanvas = Boolean(
    currentPage && !tilingEnabled && ((!matchesNormal && !matchesRotated) || hasMarginTrim),
  );

  if (!differsFromCanvas) {
    return {
      label: t(unit === "in" ? "uPrint.preview.sizeIn" : "uPrint.preview.sizeMm", {
        width,
        height,
      }),
      title: undefined,
    };
  }

  const title = hasMarginTrim
    ? t("uPrint.preview.printAreaTipMargin", {
        total: `${formatPrintDisplayLength(finalLenMm as number, unit)} ${unitLabel}`,
        margin: `${formatPrintDisplayLength(marginMm as number, unit)} ${unitLabel}`,
      })
    : t("uPrint.preview.printAreaTipCanvas", {
        width: formatPrintDisplayLength(nomW, unit),
        height: `${formatPrintDisplayLength(nomH, unit)} ${unitLabel}`,
      });

  return {
    label: t(unit === "in" ? "uPrint.preview.printAreaIn" : "uPrint.preview.printAreaMm", {
      width,
      height,
    }),
    title,
  };
}
