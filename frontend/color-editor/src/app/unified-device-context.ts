import {
  type DeviceSupplyColorTarget,
  resolveDeviceColorMode,
} from "../features/color-mode/index.ts";
import type { CoreDeviceSupplyContext } from "../features/inspector/index.ts";
import type { UnifiedPrintDraftSettings } from "../features/print-dialog/index.ts";
import type { TopBarDeviceStatus } from "../features/shell/index.ts";
import type { StatusIssueInput } from "../features/status-bar/index.ts";
import {
  type DeviceSemanticState,
  type DeviceStateInfo,
  filterEditorPrinters,
  formatSupplyRemain,
  hasRegisteredWidthMismatch,
  printerHealthScore,
  resolveDeviceStateInfo,
  sortPrintersForPicker,
} from "../host/printer-status.ts";
import { projectPrinterSummary } from "../host/printer-sync.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import {
  type CreateDefaultUnifiedDocumentOptions,
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedDocument,
} from "../model/index.ts";
import type { LengthUnit } from "../shared-mono/editor-page.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile as SharedPrintModeProfile,
} from "../shared-mono/index.ts";
import type { UnifiedCanvasUpdatePatch, UnifiedMediaCatalogModel } from "../store/index.ts";
import {
  buildLayoutMediaContext,
  buildMarginContext,
  buildTapePreviewInput,
  formatSupplySummary,
} from "./unified-host-media.ts";
import {
  computeDevicePaperSyncResult,
  evaluatePaperMismatch,
  extractLoadedLengthMm,
  extractLoadedNominalWidthMm,
  FULL_COLOR_BLEED_MAX_CROSS_MM,
  FULL_COLOR_DEFAULT_BLEED_MM,
  formatTargetMediaMeta,
  type PaperSyncOptions,
  resolveEffectivePrintProfile,
  resolveFullColorBleedMm,
  supportsFullColorBleed,
} from "./unified-paper-sync-helpers.ts";

export {
  buildLayoutMediaContext,
  buildMarginContext,
  buildTapePreviewInput,
  type DeviceSemanticState,
  type DeviceStateInfo,
  FULL_COLOR_BLEED_MAX_CROSS_MM,
  FULL_COLOR_DEFAULT_BLEED_MM,
  filterEditorPrinters,
  formatSupplyRemain,
  formatSupplySummary,
  printerHealthScore,
  resolveDeviceStateInfo,
  resolveFullColorBleedMm,
  sortPrintersForPicker,
  supportsFullColorBleed,
};

/** Extracts the active print mode profile from printer capabilities and optional print draft. */
export function resolveActivePrintProfile(
  capabilities: PrinterPrintCapabilities | null,
  draft?: Partial<UnifiedPrintDraftSettings> | null,
  printer?: PrinterSummary | null,
  supplyCatalog?: unknown,
): SharedPrintModeProfile | null {
  return resolveEffectivePrintProfile(capabilities, draft, printer, supplyCatalog);
}

/** Extracts loaded physical tape/roll width (mm) from live media, capabilities, or printer summary. */
export function resolveLoadedWidthMm(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): number | null {
  return extractLoadedNominalWidthMm(printer, capabilities, media);
}

/** Extracts loaded die-cut length (mm) when present (null for continuous tape/roll). */
export function resolveLoadedLengthMm(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): number | null {
  return extractLoadedLengthMm(printer, capabilities, media);
}

/** Maps a printer + capabilities + live media response into `DeviceSupplyColorTarget`. */
export function buildDeviceSupplyColorTarget(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): DeviceSupplyColorTarget | null {
  if (!printer) return null;
  const projected = projectPrinterSummary(printer);
  const capColor = capabilities?.color_capability ?? projected.colorCapability;
  const rawRollKind =
    media?.roll_media_kind ?? capabilities?.roll_media_kind ?? projected.rollMediaKind;
  const rollMediaKind =
    rawRollKind === "dk_2251_bicolor" || rawRollKind === "dk_2205_mono" ? rawRollKind : "unknown";
  const rollMediaConfirmable =
    media?.roll_media_confirmable ??
    capabilities?.roll_media_confirmable ??
    projected.rollMediaConfirmable;

  let supplyColorMode: UnifiedColorMode | null = null;
  if (media?.two_color_detected === true) {
    supplyColorMode = "bicolor_black_red";
  } else if (rollMediaKind === "dk_2205_mono") {
    supplyColorMode = "monochrome";
  } else if (
    capColor === "bicolor_black_red" &&
    rollMediaConfirmable &&
    rollMediaKind !== "dk_2251_bicolor"
  ) {
    supplyColorMode = "monochrome";
  }

  return {
    id: printer.id,
    name: printer.name,
    colorCapability: capColor,
    rollMediaKind,
    rollMediaConfirmable,
    supplyColorMode,
  };
}

/** Returns true when a printer can be auto-selected on cold start without blocking faults (UF-09). */
export function isColdStartSelectablePrinter(printer: PrinterSummary): boolean {
  if (!printer || printer.enabled === false || printer.adapter === "raw_tcp") return false;
  return !resolveDeviceStateInfo(printer).blocking;
}

/** Builds `CoreDeviceSupplyContext` for the right-hand Page inspector. */
export function buildCoreDeviceSupplyContext(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  colorMode: UnifiedColorMode,
  onOpenSupplyPicker: () => void,
  options?: {
    readonly draft?: Partial<UnifiedPrintDraftSettings> | null;
    readonly unit?: LengthUnit;
    readonly mediaCatalog?: UnifiedMediaCatalogModel | null;
    readonly editingProfile?: SharedPrintModeProfile | null;
    readonly editingCapabilities?: MonoPrintCapabilities | null;
    readonly printableMeta?: string | null;
    readonly onSelectMedia?: (optionId: string) => void;
    readonly onSyncPaperFromDevice?: () => void;
    readonly onSyncDeviceMarginMm?: (marginMm: number | null) => void;
  },
): CoreDeviceSupplyContext {
  const loadedProfile = resolveActivePrintProfile(capabilities, options?.draft, printer);
  const effectiveProfile =
    options && "editingProfile" in options ? (options.editingProfile ?? null) : loadedProfile;
  const effectiveCaps =
    options && "editingCapabilities" in options
      ? (options.editingCapabilities ?? null)
      : ((capabilities as unknown as MonoPrintCapabilities | null) ?? null);
  const loadedWidth = resolveLoadedWidthMm(printer, capabilities, media);
  const printableMeta =
    options && "printableMeta" in options
      ? options.printableMeta
      : formatTargetMediaMeta({
          printer,
          capabilities,
          media,
          profile: effectiveProfile,
          colorMode,
          loadedWidthMm: loadedWidth,
          unit: options?.unit ?? "mm",
        });
  return {
    deviceName: printer?.name,
    supplySummary: formatSupplySummary(printer, capabilities, media),
    printableMeta: printableMeta ?? undefined,
    adapter: effectiveCaps?.adapter ?? capabilities?.adapter ?? printer?.adapter,
    capabilities: effectiveCaps,
    profile: effectiveProfile,
    loadedWidthMm: loadedWidth,
    mediaCatalog: options?.mediaCatalog ?? null,
    onSelectMedia: options?.onSelectMedia,
    onOpenSupplyPicker,
    onSyncPaperFromDevice: options?.onSyncPaperFromDevice,
    onSyncDeviceMarginMm: options?.onSyncDeviceMarginMm,
  };
}

/** Summarizes device name, loaded width, and status dot for `TopActionBar`. */
export function buildTopBarDeviceSummary(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): { readonly summary: string | null; readonly status: TopBarDeviceStatus } {
  if (!printer) return { summary: null, status: "none" };
  const width = resolveLoadedWidthMm(printer, capabilities, media);
  const summary =
    width !== null ? `${printer.name} · ${Number(width.toFixed(1))} mm` : printer.name;
  const stateInfo = resolveDeviceStateInfo(printer, capabilities, media);
  return { summary, status: stateInfo.topBarStatus };
}

export { hasRegisteredWidthMismatch };

/** Collects concise device/supply warnings surfaced in the status bar `!` issue drawer. */
export function buildDeviceStatusIssues(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  doc: UnifiedDocument,
  options?: {
    readonly draft?: Partial<UnifiedPrintDraftSettings> | null;
    readonly unit?: LengthUnit;
    readonly effectiveLoadedProfile?: SharedPrintModeProfile | null;
    readonly onSyncPaperFromDevice?: () => void;
    readonly onSyncDevice?: () => void;
  },
): StatusIssueInput[] {
  if (!printer) return [];
  const issues: StatusIssueInput[] = [];
  const projected = projectPrinterSummary(printer);
  const stateInfo = resolveDeviceStateInfo(printer, capabilities, media);

  if (stateInfo.issueId && stateInfo.issueMessage) {
    issues.push({
      id: stateInfo.issueId,
      code: stateInfo.issueCode ?? undefined,
      category: stateInfo.issueCategory ?? undefined,
      action: stateInfo.issueAction ?? undefined,
      severity: "warning",
      source: "device",
      message: stateInfo.issueMessage,
    });
  }

  if (projected.lowMediaWarning) {
    issues.push({
      id: "device-low-remain",
      severity: "warning",
      source: "device",
      message: t("uApp.device.issueLowRemain"),
    });
  }

  const confirmable =
    media?.roll_media_confirmable ??
    capabilities?.roll_media_confirmable ??
    projected.rollMediaConfirmable;
  const rollKind =
    media?.roll_media_kind ?? capabilities?.roll_media_kind ?? projected.rollMediaKind;
  if (confirmable && rollKind !== "dk_2251_bicolor" && rollKind !== "dk_2205_mono") {
    issues.push({
      id: "device-roll-confirm",
      severity: "warning",
      source: "device",
      message: t("uApp.device.issueConfirmRoll"),
    });
  }

  if (hasRegisteredWidthMismatch(printer, capabilities, media)) {
    issues.push({
      id: "device-registered-width-mismatch",
      code: "registered_width_mismatch",
      category: "media_mismatch",
      severity: "warning",
      source: "device",
      message: t("uApp.device.issueRegisteredWidthMismatch"),
      ...(options?.onSyncDevice
        ? {
            actions: [
              {
                id: "sync-device",
                label: t("uApp.device.sync"),
                icon: "sync",
                onClick: options.onSyncDevice,
              },
            ],
          }
        : {}),
    });
  }

  const profile =
    options?.effectiveLoadedProfile ??
    resolveActivePrintProfile(capabilities, options?.draft, printer);
  const loadedWidthMm = resolveLoadedWidthMm(printer, capabilities, media);
  const colorTarget = buildDeviceSupplyColorTarget(printer, capabilities, media);
  const mismatch = evaluatePaperMismatch({
    printer,
    capabilities,
    media,
    doc,
    profile,
    colorTarget,
    loadedWidthMm,
    unit: options?.unit ?? "mm",
  });
  if (mismatch) {
    issues.push({
      id: "device-width-mismatch",
      severity: "warning",
      source: "device",
      message: mismatch.issueMessage,
      ...(options?.onSyncPaperFromDevice
        ? {
            actions: [
              {
                id: "sync-paper-from-device",
                label: t("uPaper.matchAction"),
                onClick: options.onSyncPaperFromDevice,
              },
            ],
          }
        : {}),
    });
  }

  return issues;
}

/**
 * Computes a canvas patch matching the active device's paper geometry, delegating monochrome
 * native adapters directly to `shared-mono/editor-page.ts` (`applyDevicePaper` /
 * `defaultMarginsForDevice` / `splitMargins`).
 */
export function computeSyncPaperCanvasPatch(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  doc: UnifiedDocument,
  options?: PaperSyncOptions,
): UnifiedCanvasUpdatePatch | null {
  const colorTarget = buildDeviceSupplyColorTarget(printer, capabilities, media);
  const loadedWidthMm = resolveLoadedWidthMm(printer, capabilities, media);
  const res = computeDevicePaperSyncResult({
    printer,
    capabilities,
    media,
    doc,
    colorTarget,
    loadedWidthMm,
    options,
  });
  return res ? res.patch : null;
}

/** Chooses the initial printer from the list (honoring explicit requested ID when enabled). */
export function pickInitialPrinter(
  printers: readonly PrinterSummary[],
  requestedPrinterId?: string | null,
): PrinterSummary | null {
  const usable = filterEditorPrinters(printers);
  if (usable.length === 0) return null;
  if (requestedPrinterId) {
    const exact = usable.find((p) => p.id === requestedPrinterId);
    if (exact) return exact;
  }
  return sortPrintersForPicker(usable).find((p) => isColdStartSelectablePrinter(p)) ?? null;
}

/** Computes initial `CreateDefaultUnifiedDocumentOptions` from device/supply context. */
export function resolveAutoNewDocumentOptions(
  target: DeviceSupplyColorTarget | null,
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  requestedColorMode?: UnifiedColorMode,
): CreateDefaultUnifiedDocumentOptions {
  const colorMode = requestedColorMode ?? resolveDeviceColorMode(target);
  const seed = createDefaultUnifiedDocument({ colorMode });
  const loadedWidthMm = resolveLoadedWidthMm(printer, capabilities, media);
  const syncRes = computeDevicePaperSyncResult({
    printer,
    capabilities,
    media,
    doc: seed,
    colorTarget: target,
    loadedWidthMm,
    options: { pristine: true, targetColorMode: colorMode },
  });
  if (syncRes) {
    const widthMm = syncRes.patch.width_mm ?? seed.canvas.width_mm;
    const heightMm = syncRes.patch.height_mm ?? seed.canvas.height_mm;
    const orientation = syncRes.patch.orientation ?? seed.canvas.orientation;
    return {
      colorMode,
      widthMm,
      heightMm,
      dpi: syncRes.patch.dpi ?? seed.canvas.dpi,
      orientation,
      bleedMm:
        colorMode === "full_color"
          ? resolveFullColorBleedMm(widthMm, heightMm, syncRes.patch.bleed_mm, orientation)
          : 0,
    };
  }
  return {
    colorMode,
    widthMm: colorMode === "full_color" ? 85 : colorMode === "bicolor_black_red" ? 100 : 60,
    heightMm: colorMode === "full_color" ? 50 : colorMode === "bicolor_black_red" ? 62 : 24,
    dpi: colorMode === "full_color" ? 320 : colorMode === "bicolor_black_red" ? 300 : 360,
    bleedMm: colorMode === "full_color" ? 0 : 0,
  };
}
