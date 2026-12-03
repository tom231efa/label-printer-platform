/**
 * Derived device/paper display metrics hook for `UnifiedEditorApp`:
 * unified media catalog, decoupled editing profile/capabilities, printable cross height,
 * nominal-vs-printable metadata, mismatch diagnostics, actual margin summary, and status bar issues.
 */
import { useMemo } from "react";
import type { DeviceSupplyColorTarget } from "../features/color-mode/index.ts";
import type { CoreLengthUnit } from "../features/inspector/index.ts";
import type { UnifiedPrintDraftSettings } from "../features/print-dialog/index.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../model/index.ts";
import { formatActualMarginSummary, inspectMarginGroups } from "../shared-mono/editor-margins.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile as SharedPrintModeProfile,
} from "../shared-mono/index.ts";
import {
  buildUnifiedMediaCatalog,
  computePhysicalMarginLimitsAndSummary,
  projectUnifiedCanvasToMonoDoc,
  resolveEditingMedia,
} from "../store/index.ts";
import {
  buildDeviceStatusIssues,
  buildLayoutMediaContext,
  buildMarginContext,
  buildTapePreviewInput,
  buildTopBarDeviceSummary,
  resolveLoadedWidthMm,
} from "./unified-device-context.ts";
import {
  computeMonoMarginSplit,
  evaluatePaperMismatch,
  formatTargetMediaMeta,
  resolvePrintableCrossMm,
} from "./unified-paper-sync-helpers.ts";

export interface UseUnifiedPaperSyncDisplayParams {
  readonly doc: UnifiedDocument;
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly tapePreviewEnabled: boolean;
  readonly selectedPrinter: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly printerMedia: PrinterMediaResponse | null;
  readonly supplyCatalog: unknown;
  readonly activeDeviceTarget: DeviceSupplyColorTarget | null;
  readonly loadedProfile: SharedPrintModeProfile | null;
  readonly printDraft: UnifiedPrintDraftSettings;
  readonly onSyncPaperFromDevice: () => void;
  readonly onSyncDevice?: () => void;
}

export function useUnifiedPaperSyncDisplay({
  doc,
  colorMode,
  unit,
  tapePreviewEnabled,
  selectedPrinter,
  capabilities,
  printerMedia,
  supplyCatalog,
  activeDeviceTarget,
  loadedProfile,
  printDraft,
  onSyncPaperFromDevice,
  onSyncDevice,
}: UseUnifiedPaperSyncDisplayParams) {
  const monoCapabilities = (capabilities as unknown as MonoPrintCapabilities | null) ?? null;

  const mediaCatalog = useMemo(
    () =>
      buildUnifiedMediaCatalog({
        printer: selectedPrinter,
        capabilities: monoCapabilities,
        media: printerMedia as Readonly<Record<string, unknown>> | null,
        supplyCatalog,
        colorMode,
        loadedProfile,
        doc,
      }),
    [selectedPrinter, monoCapabilities, printerMedia, supplyCatalog, colorMode, loadedProfile, doc],
  );

  const editingMedia = useMemo(
    () =>
      resolveEditingMedia({
        doc,
        catalog: mediaCatalog,
        capabilities: monoCapabilities,
        loadedProfile,
      }),
    [doc, mediaCatalog, monoCapabilities, loadedProfile],
  );

  const editingProfile = editingMedia.editingProfile;
  const editingCapabilities = editingMedia.editingCapabilities;
  const editingRawCaps = editingCapabilities as unknown as PrinterPrintCapabilities | null;

  const loadedWidthMm = useMemo(
    () => resolveLoadedWidthMm(selectedPrinter, capabilities, printerMedia),
    [selectedPrinter, capabilities, printerMedia],
  );
  const editingWidthMm = editingMedia.isManual
    ? (editingMedia.selectedOption?.widthMm ?? null)
    : loadedWidthMm;

  const printableCrossMm = useMemo(
    () =>
      (editingCapabilities?.adapter ?? capabilities?.adapter ?? selectedPrinter?.adapter) ===
      "brother_vc500w"
        ? null
        : resolvePrintableCrossMm(editingProfile),
    [editingProfile, editingCapabilities?.adapter, capabilities?.adapter, selectedPrinter?.adapter],
  );
  const printableMeta = useMemo(
    () =>
      formatTargetMediaMeta({
        printer: selectedPrinter,
        capabilities: editingRawCaps,
        media: editingMedia.isManual ? null : printerMedia,
        profile: editingProfile,
        colorMode,
        loadedWidthMm: editingWidthMm,
        unit,
      }),
    [
      selectedPrinter,
      editingRawCaps,
      editingMedia.isManual,
      printerMedia,
      editingProfile,
      colorMode,
      editingWidthMm,
      unit,
    ],
  );
  const effectiveLoadedProfile = editingMedia.isManual ? loadedProfile : editingProfile;
  const paperMismatch = useMemo(
    () =>
      evaluatePaperMismatch({
        printer: selectedPrinter,
        capabilities,
        media: printerMedia,
        doc,
        profile: effectiveLoadedProfile,
        colorTarget: activeDeviceTarget,
        loadedWidthMm,
        unit,
      }),
    [
      selectedPrinter,
      capabilities,
      printerMedia,
      doc,
      effectiveLoadedProfile,
      activeDeviceTarget,
      loadedWidthMm,
      unit,
    ],
  );
  const actualMarginSummary = useMemo(() => {
    const split = computeMonoMarginSplit(
      doc,
      editingRawCaps,
      editingProfile,
      editingMedia.isManual ? null : printDraft.margin_mm,
    );
    if (split) {
      const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
      return formatActualMarginSummary(split, unit, inspectMarginGroups(monoDoc)) || null;
    }
    const physical = computePhysicalMarginLimitsAndSummary({
      doc,
      capabilities: editingCapabilities,
      profile: editingProfile,
      unit,
    });
    return physical.actualMarginSummary || null;
  }, [
    doc,
    editingRawCaps,
    editingCapabilities,
    editingProfile,
    editingMedia.isManual,
    printDraft.margin_mm,
    unit,
  ]);

  const marginContext = useMemo(
    () => buildMarginContext(selectedPrinter, capabilities, printerMedia, printDraft, editingMedia),
    [selectedPrinter, capabilities, printerMedia, printDraft, editingMedia],
  );
  const mediaContext = useMemo(
    () =>
      buildLayoutMediaContext(
        selectedPrinter,
        capabilities,
        printerMedia,
        printDraft,
        editingMedia,
      ),
    [selectedPrinter, capabilities, printerMedia, printDraft, editingMedia],
  );
  const tapePreviewInput = useMemo(() => {
    const isDifferentManual =
      editingMedia.isManual &&
      Boolean(editingMedia.selectedOption && !editingMedia.selectedOption.isLoaded);
    return buildTapePreviewInput(
      tapePreviewEnabled && !isDifferentManual,
      capabilities,
      printerMedia,
    );
  }, [tapePreviewEnabled, editingMedia, capabilities, printerMedia]);
  const topBarDevice = useMemo(
    () => buildTopBarDeviceSummary(selectedPrinter, capabilities, printerMedia),
    [selectedPrinter, capabilities, printerMedia],
  );
  const deviceIssues = useMemo(
    () =>
      buildDeviceStatusIssues(selectedPrinter, capabilities, printerMedia, doc, {
        draft: printDraft,
        unit,
        effectiveLoadedProfile,
        onSyncPaperFromDevice,
        onSyncDevice,
      }),
    [
      selectedPrinter,
      capabilities,
      printerMedia,
      doc,
      printDraft,
      unit,
      effectiveLoadedProfile,
      onSyncPaperFromDevice,
      onSyncDevice,
    ],
  );

  return {
    mediaCatalog,
    editingMedia,
    editingProfile,
    editingCapabilities,
    loadedWidthMm,
    printableCrossMm,
    printableMeta,
    paperMismatch,
    actualMarginSummary,
    marginContext,
    mediaContext,
    tapePreviewInput,
    topBarDevice,
    deviceIssues,
  };
}
