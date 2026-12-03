/**
 * Adapter/profile inspection helpers, source reference builder, and device diagnostic evaluation
 * for the unified print dialog.
 */
import {
  hasRegisteredWidthMismatch,
  isRegisteredWidthConflictMessage,
} from "../../host/printer-status.ts";
import { mapPrintPrefModeToBackend } from "../../host/printer-sync.ts";
import { t } from "../../i18n/index.ts";
import { isEffectivelyVisible, type UnifiedDocument } from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import {
  applyCutUiToSettingsSafe,
  asRecord,
  isNativePrinter,
  printCoordination,
  printSettingsBrother,
  recommendationDifferencesSafe,
  toMonoCapabilities,
  toMonoSettings,
} from "./unified-mono-adapters.ts";
import { resolvePrinterBlockingReason } from "./unified-print-devices.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

export function isVc500wAdapter(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): boolean {
  return (capabilities?.adapter || printer?.adapter) === "brother_vc500w";
}

export function isBicolorCapableDevice(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): boolean {
  const cap = capabilities?.color_capability ?? printer?.color_capability;
  if (cap !== "bicolor_black_red") return false;
  const rollKind =
    capabilities?.roll_media_kind ??
    printer?.roll_media_kind ??
    asRecord(printer?.capabilities)?.roll_media_kind;
  return rollKind !== "dk_2205_mono";
}

export function isBicolorPrintActive(
  doc: UnifiedDocument,
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): boolean {
  return doc.color_mode === "bicolor_black_red" && isBicolorCapableDevice(printer, capabilities);
}

export interface RollConfirmInfo {
  readonly confirmable: boolean;
  readonly currentKind: "dk_2251_bicolor" | "dk_2205_mono" | "unknown";
  readonly detectedBicolor: boolean;
  readonly loadedWidthMm: number | null;
}

export function evaluateRollConfirmInfo(
  printer: UnifiedPrintPrinter | null | undefined,
  capabilities?: UnifiedPrintCapabilities | null,
): RollConfirmInfo {
  const loaded = asRecord(
    capabilities?.loaded_media ?? asRecord(printer?.capabilities)?.loaded_media,
  );
  const rawKind =
    capabilities?.roll_media_kind ??
    printer?.roll_media_kind ??
    asRecord(printer?.capabilities)?.roll_media_kind;
  const detectedBicolor = loaded?.two_color_detected === true;
  const currentKind: RollConfirmInfo["currentKind"] =
    rawKind === "dk_2251_bicolor" || detectedBicolor
      ? "dk_2251_bicolor"
      : rawKind === "dk_2205_mono"
        ? "dk_2205_mono"
        : "unknown";
  const confirmable =
    capabilities?.roll_media_confirmable === true ||
    printer?.roll_media_confirmable === true ||
    ((capabilities?.adapter || printer?.adapter) === "brother_ql" &&
      loaded?.two_color_capable === true &&
      loaded?.kind === "continuous" &&
      loaded?.matched_code === "62" &&
      !detectedBicolor);
  const loadedWidthMm =
    typeof loaded?.width_mm === "number"
      ? loaded.width_mm
      : typeof printer?.media_width_mm === "number"
        ? printer.media_width_mm
        : typeof printer?.tape_width_mm === "number"
          ? printer.tape_width_mm
          : null;
  return { confirmable, currentKind, detectedBicolor, loadedWidthMm };
}

export function resolveActiveProfile(
  capabilities: UnifiedPrintCapabilities | null | undefined,
  settings: Partial<UnifiedPrintDraftSettings>,
): PrintModeProfile | null {
  if (
    !capabilities?.native ||
    !Array.isArray(capabilities.modes) ||
    capabilities.modes.length === 0
  ) {
    return null;
  }
  const adapter = capabilities.adapter;
  const rawMode =
    !settings.mode || settings.mode === "default"
      ? typeof capabilities.default_settings?.mode === "string"
        ? capabilities.default_settings.mode
        : capabilities.modes[0]?.id
      : mapPrintPrefModeToBackend(settings.mode);
  const baseProfile =
    capabilities.modes.find((m) => m.id === rawMode) ??
    capabilities.modes.find((m) => m.id === capabilities.default_settings?.mode) ??
    capabilities.modes[0] ??
    null;
  if (!baseProfile) return null;
  if (adapter === "brother_vc500w") {
    return { ...baseProfile, adapter, model: capabilities.model };
  }
  try {
    return printSettingsBrother.effectiveBrotherProfile(
      { ...baseProfile, adapter, model: capabilities.model },
      toMonoCapabilities(capabilities),
      toMonoSettings(settings),
    );
  } catch {
    return { ...baseProfile, adapter, model: capabilities.model };
  }
}

export interface UnifiedSourceRef {
  readonly source_kind: "editor";
  readonly editor_kind: "unified";
  readonly template_id?: string;
  readonly draft_id?: string;
}

export function buildUnifiedSourceRef(params: {
  readonly templateId?: string | null;
  readonly draftId?: string | null;
}): UnifiedSourceRef {
  const templateId = params.templateId?.trim() || undefined;
  const draftId = params.draftId?.trim() || undefined;
  return {
    source_kind: "editor",
    editor_kind: "unified",
    ...(templateId ? { template_id: templateId } : {}),
    ...(draftId ? { draft_id: draftId } : {}),
  };
}

export interface DeviceDiagnosticItem {
  readonly severity: "warn" | "error";
  readonly key?: string;
  readonly text?: string;
  readonly action?: "sync_device";
}

export function evaluateDeviceDiagnostics(params: {
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly doc: UnifiedDocument;
  readonly draft: UnifiedPrintDraftSettings;
}): readonly DeviceDiagnosticItem[] {
  const { printer, capabilities, doc, draft } = params;
  if (!printer) return [];
  const list: DeviceDiagnosticItem[] = [];

  const status = printer.status ?? "unknown";
  const blockingReason = resolvePrinterBlockingReason(printer, capabilities);
  if (status === "offline") {
    list.push({ severity: "warn", key: "uPrint.warn.offline" });
  } else if (blockingReason) {
    list.push({ severity: "error", text: blockingReason });
  } else if (status === "busy") {
    list.push({ severity: "warn", key: "uPrint.warn.busy" });
  } else if (status === "agent_busy") {
    list.push({ severity: "warn", key: "uPrint.warn.agentBusy" });
  }

  const roll = evaluateRollConfirmInfo(printer, capabilities);
  if (
    doc.color_mode === "bicolor_black_red" &&
    (capabilities?.adapter || printer.adapter) === "brother_ql"
  ) {
    if (roll.loadedWidthMm !== null && Math.abs(roll.loadedWidthMm - 62) > 0.6) {
      list.push({ severity: "warn", key: "uPrint.warn.bicolorNeed62" });
    } else if (roll.currentKind === "dk_2205_mono") {
      list.push({ severity: "warn", key: "uPrint.warn.nonBicolorRoll" });
    } else if (roll.confirmable && roll.currentKind === "unknown") {
      list.push({ severity: "warn", key: "uPrint.warn.confirmRoll" });
    }
  }

  const loadedRoll = asRecord(capabilities?.loaded_roll);
  const lowMedia =
    capabilities?.low_media_warning === true ||
    loadedRoll?.low_media_warning === true ||
    asRecord(printer.supply)?.low_media_warning === true;
  if (lowMedia) list.push({ severity: "warn", key: "uPrint.warn.lowMedia" });

  if (capabilities?.native && isNativePrinter(printer)) {
    const activeProfile = resolveActiveProfile(capabilities, draft);
    const loadedWidth =
      typeof loadedRoll?.nominal_width_mm === "number"
        ? loadedRoll.nominal_width_mm
        : typeof capabilities.loaded_media?.width_mm === "number"
          ? (capabilities.loaded_media.width_mm as number)
          : typeof printer.media_width_mm === "number"
            ? printer.media_width_mm
            : null;
    const docCross =
      doc.canvas.orientation === "portrait" ? doc.canvas.width_mm : doc.canvas.height_mm;
    const vc500w = isVc500wAdapter(printer, capabilities);
    const bicolor = isBicolorPrintActive(doc, printer, capabilities);

    if (vc500w) {
      if (loadedWidth !== null && loadedWidth > 0 && Math.abs(loadedWidth - docCross) > 0.5) {
        list.push({ severity: "warn", key: "uPrint.warn.widthMismatch" });
      }
    } else if (bicolor) {
      if (Math.abs(62 - docCross) > 0.5) {
        list.push({ severity: "warn", key: "uPrint.warn.widthMismatch" });
      }
    } else if (activeProfile?.upright_bitmap) {
      const targetW =
        typeof activeProfile.label_width_mm === "number" ? activeProfile.label_width_mm : null;
      const targetH =
        typeof activeProfile.label_length_mm === "number" ? activeProfile.label_length_mm : null;
      if (
        targetW !== null &&
        targetH !== null &&
        (Math.abs(doc.canvas.width_mm - targetW) > 0.5 ||
          Math.abs(doc.canvas.height_mm - targetH) > 0.5)
      ) {
        list.push({ severity: "warn", key: "uPrint.warn.widthMismatch" });
      }
    } else if (
      activeProfile &&
      typeof activeProfile.printable_height_points === "number" &&
      activeProfile.printable_height_points > 0 &&
      typeof activeProfile.head_dpi === "number" &&
      activeProfile.head_dpi > 0
    ) {
      const printableMm = (activeProfile.printable_height_points * 25.4) / activeProfile.head_dpi;
      if (Math.abs(printableMm - docCross) > 0.5) {
        list.push({ severity: "warn", key: "uPrint.warn.widthMismatch" });
      }
    } else if (
      loadedWidth !== null &&
      loadedWidth > 0 &&
      Math.abs(loadedWidth - docCross) > 1.5 &&
      capabilities.adapter !== "brother_fbpl" &&
      capabilities.adapter !== "brother_tdrj"
    ) {
      list.push({ severity: "warn", key: "uPrint.warn.widthMismatch" });
    }

    const diffs = recommendationDifferencesSafe(draft, capabilities);
    if (
      diffs.length > 0 &&
      capabilities.recommendations?.requires_ack_if_overridden &&
      !draft.acknowledge_media_recommendations
    ) {
      for (const reason of capabilities.recommendations.reasons ?? []) {
        if (reason) list.push({ severity: "warn", text: reason });
      }
    }
  }

  const seenTexts = new Set(
    list.map((item) => item.text).filter((text): text is string => Boolean(text)),
  );
  let hasSyncAction = false;
  for (const warning of capabilities?.warnings ?? []) {
    if (warning && !seenTexts.has(warning)) {
      seenTexts.add(warning);
      const isRegConflict = isRegisteredWidthConflictMessage(warning);
      if (isRegConflict) hasSyncAction = true;
      list.push({
        severity: "warn",
        text: warning,
        ...(isRegConflict ? { action: "sync_device" as const } : {}),
      });
    }
  }
  if (!hasSyncAction && hasRegisteredWidthMismatch(printer, capabilities)) {
    list.push({
      severity: "warn",
      key: "uApp.device.issueRegisteredWidthMismatch",
      action: "sync_device",
    });
  }
  return list;
}

/**
 * Returns false for deterministic document/validation errors (such as an empty canvas
 * with no visible objects) where clicking Retry can never produce a different result.
 */
export function isPreviewErrorRetryable(
  doc: UnifiedDocument,
  error: string | null,
  hasValidationErrors = false,
): boolean {
  if (hasValidationErrors) return false;
  if (!doc.objects.some((obj) => isEffectivelyVisible(doc, obj))) return false;
  if (
    error?.includes("标签没有可见对象") ||
    error?.includes(t("uPrint.err.emptyLabel")) ||
    error?.includes(t("uPrint.err.contentClippedBlank"))
  ) {
    return false;
  }
  return true;
}

export interface CommonPrintOptionVisibility {
  readonly adapter: string;
  readonly isNative: boolean;
  readonly isVc500w: boolean;
  readonly bicolorActive: boolean;
  readonly showDensity: boolean;
  readonly showMirror: boolean;
  readonly showReverse: boolean;
  readonly showCollate: boolean;
  readonly showBicolorDither: boolean;
  readonly showVc500wControls: boolean;
}

/**
 * Single source of truth for common print-option visibility shared by `VendorOptionsPanel`
 * (full print dialog) and `UnifiedPrintQuickPanel` (inspector quick subset view).
 */
export function resolveCommonPrintOptionVisibility(params: {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null | undefined;
  readonly capabilities: UnifiedPrintCapabilities | null | undefined;
}): CommonPrintOptionVisibility {
  const { doc, printer, capabilities } = params;
  const adapter = capabilities?.adapter || printer?.adapter || "";
  const isNative = Boolean(capabilities?.native);
  const isVc500w = isVc500wAdapter(printer, capabilities);
  const bicolorActive = isBicolorPrintActive(doc, printer, capabilities);
  const fields = capabilities?.fields ?? {};

  return {
    adapter,
    isNative,
    isVc500w,
    bicolorActive,
    showDensity:
      isNative &&
      !isVc500w &&
      Boolean(fields.density?.supported) &&
      typeof fields.density?.min === "number" &&
      typeof fields.density?.max === "number",
    showMirror: isNative && !isVc500w && Boolean(fields.mirror?.supported),
    showReverse: isNative && !isVc500w && fields.reverse_order?.supported !== false,
    showCollate: isNative && !isVc500w && fields.collate?.supported !== false,
    showBicolorDither: isNative && bicolorActive,
    showVc500wControls: isNative && isVc500w,
  };
}

export type QuickCutStyle = "full" | "half" | "none";

export interface QuickCutOptionItem {
  readonly value: QuickCutStyle;
  readonly labelKey: string;
}

export interface QuickCutUiState {
  readonly activeValue: QuickCutStyle;
  readonly options: readonly QuickCutOptionItem[];
  readonly buildPatch: (value: QuickCutStyle) => {
    readonly patch: Partial<UnifiedPrintDraftSettings>;
    readonly changedField: string;
  };
}

const QUICK_CUT_LABEL_KEYS: Readonly<Record<QuickCutStyle, string>> = {
  full: "uPrint.cut.full",
  half: "uPrint.cut.half",
  none: "uPrint.cut.none",
};

/**
 * Resolves quick-panel cut options using the exact same `printCoordination.cutUiCapabilities`
 * and `applyCutUiToSettingsSafe` rules used by `VendorOptionsPanel`.
 */
export function resolveQuickCutUi(params: {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null | undefined;
  readonly capabilities: UnifiedPrintCapabilities | null | undefined;
  readonly settings: UnifiedPrintDraftSettings;
}): QuickCutUiState | null {
  const { doc, printer, capabilities, settings } = params;
  if (!capabilities?.native) return null;
  const adapter = capabilities.adapter || printer?.adapter || "";
  const isVc500w = isVc500wAdapter(printer, capabilities);
  if (isVc500w) {
    return {
      activeValue: settings.half_cut ? "half" : "full",
      options: [
        { value: "full", labelKey: "uPrint.cut.full" },
        { value: "half", labelKey: "uPrint.cut.half" },
      ],
      buildPatch: (value) => ({
        patch: { cut_mode: "each_label", half_cut: value === "half" },
        changedField: "half_cut",
      }),
    };
  }
  if (adapter === "brother_fbpl" || adapter === "brother_tdrj") return null;
  if (capabilities.fields?.cut_mode?.supported === false) return null;

  let supportedStyles: QuickCutStyle[] = [];
  let activeValue: QuickCutStyle =
    settings.cut_mode === "none" ? "none" : settings.half_cut ? "half" : "full";
  let currentEndCut = false;
  try {
    const monoCaps = toMonoCapabilities(capabilities);
    const monoSettings = toMonoSettings(settings);
    const cutCaps = printCoordination.cutUiCapabilities(monoCaps, monoSettings);
    const cutUi = printCoordination.cutUiFromSettings(monoSettings, monoCaps);
    if (cutUi) {
      currentEndCut = Boolean(cutUi.endCut);
      if (cutUi.style === "full" || cutUi.style === "half" || cutUi.style === "none") {
        activeValue = cutUi.style;
      }
    }
    const rawStyles = Array.isArray(cutCaps?.styles) ? cutCaps.styles : [];
    for (const style of rawStyles) {
      if (style === "full" || style === "half" || style === "none") {
        if (doc.color_mode === "bicolor_black_red" && style === "half") continue;
        supportedStyles.push(style);
      }
    }
  } catch {
    supportedStyles = [];
  }
  if (supportedStyles.length === 0) return null;

  return {
    activeValue,
    options: supportedStyles.map((value) => ({
      value,
      labelKey: QUICK_CUT_LABEL_KEYS[value],
    })),
    buildPatch: (value) => ({
      patch: applyCutUiToSettingsSafe(settings, capabilities, {
        style: value,
        endCut: currentEndCut,
      }),
      changedField: "cut_mode",
    }),
  };
}
