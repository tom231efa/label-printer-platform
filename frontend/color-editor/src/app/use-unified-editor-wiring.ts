import { type RefObject, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createUnifiedLibraryPrefs, createUnifiedSnippetStore } from "../assets/unified-catalog.ts";
import type { UnifiedBatchPlanInput, UnifiedPageDataContext } from "../canvas/export/index.ts";
import { resolveDeviceColorMode, useColorModeController } from "../features/color-mode/index.ts";
import { useDataMergeController } from "../features/data-merge/index.ts";
import type { CustomFontRegistry } from "../features/fonts/index.ts";
import type { CoreLengthUnit, UnifiedInspectorOverrideMode } from "../features/inspector/index.ts";
import { resolveAvailableLayoutCategories } from "../features/layouts/index.ts";
import type { UnifiedRibbonTabId } from "../features/ribbon/index.ts";
import {
  computeUnifiedViewportToFit,
  UNIFIED_SHELL_DEFAULT_LAYOUT,
} from "../features/shell/index.ts";
import { type HostToastOptions, noticeSource } from "../host/bridge.ts";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import { t, translateUnifiedStoreError } from "../i18n/index.ts";
import { validateUnifiedDocument } from "../model/index.ts";
import {
  deviceMarginSpec,
  getUnitPreference,
  setUnitPreference,
} from "../shared-mono/editor-page.ts";
import type {
  MonoDataView,
  PrintCapabilities as MonoPrintCapabilities,
} from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  restoreZeroCrossMarginsOnWidthChange,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedDocumentName,
  selectUnifiedSequence,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../store/index.ts";
import {
  collectMissingUnifiedFonts,
  resolveTilingDisabledReason,
} from "./unified-canvas-actions.ts";
import {
  buildCoreDeviceSupplyContext,
  buildDeviceSupplyColorTarget,
  computeSyncPaperCanvasPatch,
} from "./unified-device-context.ts";
import {
  downloadBase64Payload,
  type UnifiedHostController,
  type UnifiedHostSnapshot,
} from "./unified-host-controller.ts";
import { resolveVc500wResolution } from "./unified-paper-sync-helpers.ts";
import { useUnifiedUserDefaultsWiring } from "./unified-user-defaults-wiring.ts";
import { useLiveDateTimeClock } from "./use-live-datetime-clock.ts";
import { useUnifiedDeviceActions } from "./use-unified-device-actions.ts";
import { useUnifiedFontsWiring } from "./use-unified-fonts-wiring.ts";
import { useUnifiedModals } from "./use-unified-modals.ts";
import { useUnifiedPaperSyncDisplay } from "./use-unified-paper-sync-display.ts";
import { useUnifiedPrintState } from "./use-unified-print-state.ts";
import { useUnifiedRibbonActions } from "./use-unified-ribbon-actions.ts";

export interface UseUnifiedEditorWiringParams {
  readonly store: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly hostState: UnifiedHostSnapshot;
  readonly fontRegistry: CustomFontRegistry;
  readonly stageRef: RefObject<HTMLDivElement | null>;
  readonly fontUploadInputRef: RefObject<HTMLInputElement | null>;
}

export function useUnifiedEditorWiring({
  store,
  controller,
  hostState,
  fontRegistry,
  stageRef,
  fontUploadInputRef,
}: UseUnifiedEditorWiringParams) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const documentName = useUnifiedEditorStore(selectUnifiedDocumentName, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const sequence = useUnifiedEditorStore(selectUnifiedSequence, store);
  const tapePreviewEnabled = useUnifiedEditorStore((s) => s.tapePreviewEnabled, store);

  const [activeTab, setActiveTab] = useState<UnifiedRibbonTabId>(() =>
    store.getState().document.objects.length > 0 ? "home" : "insert",
  );
  const lastDocSessionNonceRef = useRef(hostState.documentSessionNonce);
  useEffect(() => {
    if (hostState.documentSessionNonce === lastDocSessionNonceRef.current) return;
    lastDocSessionNonceRef.current = hostState.documentSessionNonce;
    setActiveTab(store.getState().document.objects.length > 0 ? "home" : "insert");
    setErrorBanner(null);
  }, [hostState.documentSessionNonce, store]);
  const [unit, setUnitState] = useState<CoreLengthUnit>(() => getUnitPreference());
  const setUnit = useCallback((next: CoreLengthUnit) => {
    setUnitState(setUnitPreference(next));
  }, []);
  const [layersOpen, setLayersOpen] = useState<boolean>(UNIFIED_SHELL_DEFAULT_LAYOUT.layersOpen);
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(
    UNIFIED_SHELL_DEFAULT_LAYOUT.inspectorOpen,
  );
  const [inspectorOverride, setInspectorOverride] = useState<UnifiedInspectorOverrideMode>(null);
  const [autoRowLength, setAutoRowLength] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);

  const libraryPrefs = useMemo(() => createUnifiedLibraryPrefs(), []);
  const snippetStore = useMemo(() => createUnifiedSnippetStore(), []);

  const lastErrorToastRef = useRef<{ message: string; source: string; at: number }>({
    message: "",
    source: "",
    at: 0,
  });
  const reportError = useCallback(
    (message: string, options?: HostToastOptions) => {
      const now = Date.now();
      const source = options?.source ?? "";
      if (
        lastErrorToastRef.current.message === message &&
        lastErrorToastRef.current.source === source &&
        now - lastErrorToastRef.current.at < 300
      ) {
        return;
      }
      lastErrorToastRef.current = { message, source, at: now };
      controller.toast(message, "error", options);
    },
    [controller],
  );
  const reportNotify = useCallback(
    (
      message: string,
      kind: "info" | "ok" | "error" | "warn" = "info",
      options?: HostToastOptions,
    ) => {
      if (kind === "error") {
        reportError(message, options);
        return;
      }
      controller.toast(message, kind, options);
    },
    [controller, reportError],
  );

  const selectedPrinter = useMemo(
    () => hostState.printers.find((p) => p.id === hostState.selectedPrinterId) ?? null,
    [hostState.printers, hostState.selectedPrinterId],
  );
  const activeDeviceTarget = useMemo(
    () =>
      buildDeviceSupplyColorTarget(selectedPrinter, hostState.capabilities, hostState.printerMedia),
    [selectedPrinter, hostState.capabilities, hostState.printerMedia],
  );
  const deviceMaxColorMode = useMemo(
    () => (activeDeviceTarget ? resolveDeviceColorMode(activeDeviceTarget) : null),
    [activeDeviceTarget],
  );
  const handleFitCanvas = useCallback(() => {
    const el = stageRef.current;
    const width = el && el.clientWidth > 0 ? el.clientWidth : 640;
    const height = el && el.clientHeight > 0 ? el.clientHeight : 400;
    const next = computeUnifiedViewportToFit(
      store.getState().document,
      width,
      height,
      store.getState().showRulers,
    );
    store.getState().setViewport(next);
  }, [stageRef, store]);

  const printState = useUnifiedPrintState({
    store,
    doc,
    selectedPrinter,
    capabilities: hostState.capabilities,
    printerMedia: hostState.printerMedia,
    hasActiveTemplate: hostState.activeTemplate !== null,
    documentSessionNonce: hostState.documentSessionNonce,
    paperLengthTracker: controller.paperLengthTracker,
    onFitCanvas: handleFitCanvas,
  });

  const loadedProfile = printState.activeProfile;

  const handleSyncPaperFromDevice = useCallback(() => {
    const paperSource = noticeSource("paper-sync", selectedPrinter?.id ?? "current");
    const curDoc = store.getState().document;
    const rawPatch = computeSyncPaperCanvasPatch(
      selectedPrinter,
      hostState.capabilities,
      hostState.printerMedia,
      curDoc,
      { draft: printState.printDraft, pristine: false, tracker: controller.paperLengthTracker },
    );
    if (!rawPatch) {
      reportNotify(t("uApp.device.noSupplySize"), "info", { source: paperSource });
      return;
    }
    const monoCaps = hostState.capabilities as unknown as MonoPrintCapabilities | null;
    const patch = restoreZeroCrossMarginsOnWidthChange({
      doc: curDoc,
      patch: rawPatch,
      capabilities: monoCaps,
      profile: loadedProfile,
      colorMode: curDoc.color_mode,
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    const res = store
      .getState()
      .applyDevicePaperSync(
        { ...patch, media_selection: { mode: "follow_loaded" } },
        { recenterCrossAxis: true, capabilities: monoCaps, profile: loadedProfile },
      );
    if (!res.ok) {
      reportError(translateUnifiedStoreError(res.code), { source: paperSource });
      return;
    }
    printState.syncMarginFromDocument();
    handleFitCanvas();
    reportNotify(t("uApp.device.paperSynced"), "ok", { source: paperSource });
  }, [
    selectedPrinter,
    hostState.capabilities,
    hostState.printerMedia,
    loadedProfile,
    controller.paperLengthTracker,
    store,
    printState,
    handleFitCanvas,
    reportError,
    reportNotify,
  ]);

  const handleSyncDevice = useCallback(() => {
    void controller.syncPrinters(selectedPrinter?.id ?? undefined);
  }, [controller, selectedPrinter?.id]);

  const {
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
  } = useUnifiedPaperSyncDisplay({
    doc,
    colorMode,
    unit,
    tapePreviewEnabled,
    selectedPrinter,
    capabilities: hostState.capabilities,
    printerMedia: hostState.printerMedia,
    supplyCatalog: hostState.supplyCatalog,
    activeDeviceTarget,
    loadedProfile,
    printDraft: printState.printDraft,
    onSyncPaperFromDevice: handleSyncPaperFromDevice,
    onSyncDevice: handleSyncDevice,
  });

  const activeProfile = editingProfile;
  const editingRawCaps = editingCapabilities as unknown as PrinterPrintCapabilities | null;

  useEffect(() => {
    store.getState().setEditingMediaContext({
      capabilities: editingCapabilities,
      profile: editingProfile,
    });
  }, [store, editingCapabilities, editingProfile]);

  const isFixedLengthMedia = useMemo(() => {
    return Boolean(deviceMarginSpec(editingCapabilities, editingProfile).fixedLength);
  }, [editingCapabilities, editingProfile]);
  const tilingDisabledReason = useMemo(
    () =>
      resolveTilingDisabledReason({
        printer: selectedPrinter,
        capabilities: printState.unifiedCapabilities,
        profile: editingProfile ?? loadedProfile,
        settings: printState.printDraft,
      }),
    [
      selectedPrinter,
      printState.unifiedCapabilities,
      editingProfile,
      loadedProfile,
      printState.printDraft,
    ],
  );

  useEffect(() => {
    if (tilingDisabledReason && printState.tiling.enabled) {
      printState.setTiling({ ...printState.tiling, enabled: false });
    }
  }, [tilingDisabledReason, printState.tiling, printState.setTiling]);

  const handleSelectMedia = useCallback(
    (optionId: string) => {
      const option = mediaCatalog.options.find((o) => o.id === optionId);
      if (!option) return;
      const monoCaps = hostState.capabilities as unknown as MonoPrintCapabilities | null;
      const vcRes = resolveVc500wResolution(hostState.capabilities, printState.printDraft.mode);
      const curDoc = store.getState().document;
      const builtTarget = buildProfileForMediaOption({
        option,
        capabilities: monoCaps,
        baseProfile: loadedProfile,
        doc: curDoc,
      });
      const patch = buildCanvasPatchForMediaOption({
        doc: curDoc,
        option,
        capabilities: monoCaps,
        loadedProfile,
        colorMode,
        vc500wResolution: vcRes,
        tracker: controller.paperLengthTracker,
        restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
      });
      const res = store.getState().applyDevicePaperSync(patch, {
        recenterCrossAxis: true,
        capabilities: option.isLoaded && monoCaps ? monoCaps : builtTarget.capabilities,
        profile: option.isLoaded && loadedProfile ? loadedProfile : builtTarget.profile,
      });
      if (!res.ok) {
        reportError(translateUnifiedStoreError(res.code));
        return;
      }
      if (option.isLoaded) {
        printState.syncMarginFromDocument();
      }
      handleFitCanvas();
    },
    [
      mediaCatalog.options,
      hostState.capabilities,
      printState,
      loadedProfile,
      colorMode,
      controller.paperLengthTracker,
      store,
      handleFitCanvas,
      reportError,
    ],
  );

  const colorModeController = useColorModeController({
    store,
    document: doc,
    activeTarget: activeDeviceTarget,
    onNotify: (message, kind) => reportNotify(message, kind),
  });

  const dataMerge = useDataMergeController({
    store,
    hostApi: controller.apiClient,
    eventBus: controller.eventBus,
    documentSessionKey: hostState.documentSessionNonce,
    onOpenDataPage: () => controller.navigateTo("#data"),
    onDownloadFile: downloadBase64Payload,
    onNotify: (msg, kind = "ok") =>
      reportNotify(msg, kind, { source: noticeSource("data-merge", "workspace") }),
    onError: (msg) => reportError(msg, { source: noticeSource("data-merge", "workspace") }),
  });

  const liveNow = useLiveDateTimeClock(doc, { enabled: hostState.active });
  const latestLiveNowRef = useRef(liveNow);
  latestLiveNowRef.current = liveNow;

  const dataContextSyncKey = useMemo(
    () =>
      JSON.stringify({
        row: dataMerge.canvasDataContext.row,
        index: dataMerge.canvasDataContext.index,
        sequence: dataMerge.canvasDataContext.sequence,
      }),
    [
      dataMerge.canvasDataContext.row,
      dataMerge.canvasDataContext.index,
      dataMerge.canvasDataContext.sequence,
    ],
  );
  const latestDataContextRef = useRef(dataMerge.canvasDataContext);
  latestDataContextRef.current = dataMerge.canvasDataContext;
  useEffect(() => {
    void dataContextSyncKey;
    const ctx = latestDataContextRef.current;
    const curNow = latestLiveNowRef.current;
    store.getState().setTextMeasureContext({
      row: ctx.row,
      sequence: ctx.sequence,
      index: ctx.index,
      ...(curNow ? { now: curNow } : {}),
    });
  }, [store, dataContextSyncKey]);

  // Keep store text measure clock aligned with live datetime ticks without mutating document/history.
  useEffect(() => {
    const ctx = latestDataContextRef.current;
    store.getState().setTextMeasureContext({
      row: ctx.row,
      sequence: ctx.sequence,
      index: ctx.index,
      ...(liveNow ? { now: liveNow } : {}),
    });
  }, [store, liveNow]);

  const dataMergeRef = useRef(dataMerge);
  dataMergeRef.current = dataMerge;
  useEffect(() => {
    controller.setDataAccessor({
      getDataset: () => dataMergeRef.current.getDraftSnapshot().dataset,
      setDataset: (dataset, view, previewRow) => {
        dataMergeRef.current.restoreDraftSnapshot({
          dataset: dataset ?? null,
          ...(view ? { data_view: view } : {}),
          preview_row: typeof previewRow === "number" ? previewRow : 0,
        });
      },
      getView: () => dataMergeRef.current.getDraftSnapshot().data_view,
      getPreviewRow: () => dataMergeRef.current.previewRow,
    });
    return () => controller.setDataAccessor(null);
  }, [controller]);

  const handleMatchBuiltinTemplatePaper = useCallback(() => {
    const patch = computeSyncPaperCanvasPatch(
      selectedPrinter,
      hostState.capabilities,
      hostState.printerMedia,
      store.getState().document,
      { draft: printState.printDraft, pristine: false },
    );
    if (!patch) return;
    store.getState().applyDevicePaperSync(patch, { silentPristine: true });
    printState.syncMarginFromDocument();
  }, [selectedPrinter, hostState.capabilities, hostState.printerMedia, store, printState]);

  const modalWiring = useUnifiedModals({
    controller,
    colorModeController,
    dataMerge,
    activeDeviceTarget,
    loadedWidthMm,
    onMatchBuiltinTemplatePaper: handleMatchBuiltinTemplatePaper,
    onFitCanvas: handleFitCanvas,
    onSetAutoRowLength: setAutoRowLength,
    onNotify: reportNotify,
    onError: reportError,
  });

  const lastRecoveryNonceRef = useRef(0);
  const hadPendingRecoveryRef = useRef(false);
  useEffect(() => {
    const nonce = hostState.pendingRecovery?.nonce ?? 0;
    if (nonce > 0 && nonce !== lastRecoveryNonceRef.current) {
      lastRecoveryNonceRef.current = nonce;
      hadPendingRecoveryRef.current = true;
      modalWiring.setPrintDialogOpen(true);
    } else if (nonce === 0 && hadPendingRecoveryRef.current) {
      hadPendingRecoveryRef.current = false;
      modalWiring.setPrintDialogOpen(false);
    }
  }, [hostState.pendingRecovery?.nonce, modalWiring.setPrintDialogOpen]);

  const prevHostActiveRef = useRef(hostState.active);
  useEffect(() => {
    const wasActive = prevHostActiveRef.current;
    prevHostActiveRef.current = hostState.active;
    if (wasActive !== hostState.active) {
      setErrorBanner(null);
    }
    if (wasActive && !hostState.active) {
      modalWiring.closeAllOverlays();
    }
  }, [hostState.active, modalWiring.closeAllOverlays]);

  const coreDeviceContext = useMemo(
    () =>
      buildCoreDeviceSupplyContext(
        selectedPrinter,
        hostState.capabilities,
        hostState.printerMedia,
        colorMode,
        () => modalWiring.setDevicePopoverOpen(true),
        {
          draft: printState.printDraft,
          unit,
          mediaCatalog,
          editingProfile,
          editingCapabilities,
          printableMeta,
          onSelectMedia: handleSelectMedia,
          onSyncPaperFromDevice: handleSyncPaperFromDevice,
          onSyncDeviceMarginMm: printState.syncMarginFromDocument,
        },
      ),
    [
      selectedPrinter,
      hostState.capabilities,
      hostState.printerMedia,
      colorMode,
      modalWiring.setDevicePopoverOpen,
      printState.printDraft,
      printState.syncMarginFromDocument,
      unit,
      mediaCatalog,
      editingProfile,
      editingCapabilities,
      printableMeta,
      handleSelectMedia,
      handleSyncPaperFromDevice,
    ],
  );

  const anyModalOpenRef = useRef(modalWiring.anyModalOpen);
  anyModalOpenRef.current = modalWiring.anyModalOpen;

  const availableLayoutCategories = useMemo(
    () =>
      resolveAvailableLayoutCategories({
        styles: hostState.labelStyles.length > 0 ? hostState.labelStyles : undefined,
        adapter:
          editingMedia.isManual && editingMedia.selectedOption
            ? editingMedia.selectedOption.adapter || null
            : (selectedPrinter?.adapter ?? hostState.capabilities?.adapter ?? null),
        marginContext,
        mediaContext,
      }),
    [
      hostState.labelStyles,
      editingMedia.isManual,
      editingMedia.selectedOption,
      selectedPrinter?.adapter,
      hostState.capabilities?.adapter,
      marginContext,
      mediaContext,
    ],
  );

  const handleOpenFontManager = useCallback(() => {
    modalWiring.setModals((m) => ({ ...m, fontManagerOpen: true }));
  }, [modalWiring.setModals]);

  const fontsWiring = useUnifiedFontsWiring({
    store,
    controller,
    doc,
    fontRegistry,
    fontUploadInputRef,
    onOpenFontManager: handleOpenFontManager,
    reportNotify,
    reportError,
  });

  const baseRibbonActions = useUnifiedRibbonActions({
    controller,
    store,
    modalWiring,
    mediaCatalog,
    handleSelectMedia,
    handleSyncPaperFromDevice,
    capabilities: editingRawCaps,
    activeProfile: editingProfile,
    settingsMarginMm: editingMedia.isManual ? null : printState.printDraft.margin_mm,
    isFixedLengthMedia,
    tilingDisabledReason,
    availableLayoutCategories,
    dataMerge,
    handleFitCanvas,
    setLayersOpen,
    setInspectorOpen,
    setInspectorOverride,
    reportNotify,
    reportError,
  });

  const ribbonActions = useMemo(
    () => ({
      ...baseRibbonActions,
      ...fontsWiring.ribbonFontActions,
    }),
    [baseRibbonActions, fontsWiring.ribbonFontActions],
  );

  const exportServices = useMemo(
    () => ({
      ...controller.buildExportServices(),
      symbolLibrary: hostState.symbolLibrary as unknown as ReturnType<
        UnifiedHostController["buildExportServices"]
      >["symbolLibrary"],
      barcodeTypes: hostState.barcodeTypes as unknown as ReturnType<
        UnifiedHostController["buildExportServices"]
      >["barcodeTypes"],
    }),
    [controller, hostState.symbolLibrary, hostState.barcodeTypes],
  );

  const { handleSaveObjectAsDefault, handleResetObjectDefaults } = useUnifiedUserDefaultsWiring({
    store,
    customFontFamilySet: fontsWiring.availableFontFamilySet,
    onNotify: reportNotify,
  });
  const missingFonts = useMemo(
    () => collectMissingUnifiedFonts(doc, fontsWiring.availableFontFamilySet),
    [doc, fontsWiring.availableFontFamilySet],
  );
  const validationIssues = useMemo(() => validateUnifiedDocument(doc).issues, [doc]);

  const exportPlanInput = useMemo<UnifiedBatchPlanInput>(
    () => ({
      dataView: dataMerge.dataset ? (dataMerge.dataView as unknown as MonoDataView) : null,
      sequence,
      currentRow: dataMerge.canvasDataContext.row,
      currentIndex: dataMerge.canvasDataContext.index,
    }),
    [
      dataMerge.dataset,
      dataMerge.dataView,
      dataMerge.canvasDataContext.row,
      dataMerge.canvasDataContext.index,
      sequence,
    ],
  );
  const exportDataContext = useMemo<UnifiedPageDataContext>(
    () => ({
      row: dataMerge.canvasDataContext.row,
      sequence,
      index: dataMerge.canvasDataContext.index,
    }),
    [dataMerge.canvasDataContext.row, dataMerge.canvasDataContext.index, sequence],
  );

  const { handleSelectPrinter, handleConfirmRollMediaKind, printSlotContext } =
    useUnifiedDeviceActions({
      store,
      controller,
      hostState,
      doc,
      documentName,
      unit,
      selectedPrinter,
      activeDeviceTarget,
      colorModeController,
      dataMerge,
      sequence,
      autoRowLength,
      printState,
      exportServices,
      printDialogOpen: modalWiring.printDialogOpen,
      setPrintDialogOpen: modalWiring.setPrintDialogOpen,
      onSyncPaperFromDevice: handleSyncPaperFromDevice,
      handleFitCanvas,
      reportNotify,
      reportError,
    });

  return {
    activeTab,
    setActiveTab,
    unit,
    setUnit,
    layersOpen,
    setLayersOpen,
    inspectorOpen,
    setInspectorOpen,
    inspectorOverride,
    setInspectorOverride,
    printDraft: printState.printDraft,
    unifiedCapabilities: printState.unifiedCapabilities,
    patchPrintDraft: printState.patchPrintDraft,
    tiling: printState.tiling,
    setTiling: printState.setTiling,
    errorBanner,
    setErrorBanner,
    libraryPrefs,
    snippetStore,
    liveNow,
    fontLoadTick: fontsWiring.fontLoadTick,
    ribbonFontOptions: fontsWiring.ribbonFontOptions,
    customFontOptions: fontsWiring.customFontOptions,
    inspectorFontActions: fontsWiring.inspectorFontActions,
    handleFontUploadInputChange: fontsWiring.handleFontUploadInputChange,
    handleUploadMissingFont: fontsWiring.handleUploadMissingFont,
    reportError,
    reportNotify,
    selectedPrinter,
    deviceMaxColorMode,
    activeProfile,
    editingCapabilities,
    editingMedia,
    mediaCatalog,
    isFixedLengthMedia,
    loadedWidthMm,
    printableCrossMm,
    printableMeta,
    paperMismatch,
    actualMarginSummary,
    coreDeviceContext,
    marginContext,
    mediaContext,
    tapePreviewInput,
    topBarDevice,
    deviceIssues,
    colorModeController,
    dataMerge,
    anyModalOpenRef,
    ribbonActions,
    exportServices,
    missingFonts,
    validationIssues,
    exportPlanInput,
    exportDataContext,
    printSlotContext,
    handleFitCanvas,
    handleSelectPrinter,
    handleConfirmRollMediaKind,
    handleSyncPaperFromDevice,
    handleSelectMedia,
    handleSaveObjectAsDefault,
    handleResetObjectDefaults,
    ...modalWiring,
  };
}
