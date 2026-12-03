import { ImageCache } from "../canvas/index.ts";
import type { BarcodeImageResult } from "../canvas/mono-bridge/index.ts";
import { noticeSource } from "../host/bridge.ts";
import { normalizeResourceName } from "../host/encoding.ts";
import { createInlineAssetMigrator } from "../host/inline-asset-migrator.ts";
import {
  createUnifiedAssetLoaders,
  createUnifiedHostApiClient,
} from "../host/unified-api-client.ts";
import { createUnifiedDraftManager } from "../host/unified-draft-manager.ts";
import {
  createUnifiedHostEventBus,
  type UnifiedActiveTemplateRef,
  type UnifiedEditorActivateParams,
  type UnifiedEditorHostBridge,
  type UnifiedEventSource,
  type UnifiedHostEventBus,
  type UploadedAssetSummary,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import { extractUnifiedAssetReferences, type UnifiedDocument } from "../model/index.ts";
import {
  createPaperLengthTracker,
  resetPaperLengthTracker,
  type UnifiedEditorStoreApi,
} from "../store/index.ts";
import type {
  CreateUnifiedHostControllerOptions,
  UnifiedDataSnapshotAccessor,
  UnifiedHostController,
  UnifiedHostSnapshot,
} from "./unified-host-controller-types.ts";
import {
  createUnifiedHostDocumentOps,
  createUnifiedHostSequenceSync,
} from "./unified-host-document-ops.ts";
import {
  createEnsureDraftForPrint,
  createReplaceDocumentGuard,
  registerStoreDraftHook,
} from "./unified-host-draft-bridge.ts";
import {
  buildUnifiedExportServices,
  createUnifiedBarcodeLoader,
  createUnifiedImageLoader,
  decodeDataUrlImage,
  downloadBase64Payload,
  getDefaultHostStorage,
  triggerBlobDownload,
} from "./unified-host-media.ts";
import { createUnifiedHostDeviceService } from "./unified-host-printers.ts";
import {
  executeUnifiedEntryActivation,
  type UnifiedPendingRecovery,
} from "./unified-host-recovery.ts";
import { isPristineBlankUnifiedDoc } from "./unified-paper-sync-helpers.ts";

export {
  type CreateUnifiedHostControllerOptions,
  decodeDataUrlImage,
  downloadBase64Payload,
  triggerBlobDownload,
  type UnifiedDataSnapshotAccessor,
  type UnifiedHostController,
  type UnifiedHostSnapshot,
  type UnifiedPendingRecovery,
};

export function createUnifiedHostController(
  bridge: UnifiedEditorHostBridge,
  store: UnifiedEditorStoreApi,
  options: CreateUnifiedHostControllerOptions = {},
): UnifiedHostController {
  const listeners = new Set<() => void>();
  const activeControllers = new Set<AbortController>();
  const barcodeCache = new Map<string, BarcodeImageResult>();
  const paperLengthTracker = createPaperLengthTracker();

  const eventBus: UnifiedHostEventBus = bridge.eventBus ?? createUnifiedHostEventBus();
  const imageCache = options.imageCache ?? new ImageCache();
  const storage = options.storage !== undefined ? options.storage : getDefaultHostStorage();

  let active = false;
  let sessionExpired = false;
  let activeTemplate: UnifiedActiveTemplateRef | null = null;
  let cleanDocumentName = normalizeResourceName(store.getState().documentName);
  let datasetDirty = false;
  let suppressStoreScheduleDepth = 0;
  let availableDraftCount = 0;
  let draftCountEpoch = 0;
  let dataAccessor: UnifiedDataSnapshotAccessor | null = null;
  let snapshot: UnifiedHostSnapshot | null = null;

  const emit = () => {
    snapshot = null;
    for (const listener of [...listeners]) {
      try {
        listener();
      } catch {
        // Ignore subscriber failure.
      }
    }
  };

  const handleUnauthorized = () => {
    if (sessionExpired) return;
    sessionExpired = true;
    draftManager.onSessionExpired();
    eventBus.emit("session:expired", { source: "host" });
    emit();
  };

  const syncCleanMetadata = () => {
    cleanDocumentName = normalizeResourceName(store.getState().documentName);
    datasetDirty = false;
  };
  const isMetadataDirty = () =>
    normalizeResourceName(store.getState().documentName) !== cleanDocumentName || datasetDirty;
  const withSuppressedSchedule = <T>(fn: () => T): T => {
    suppressStoreScheduleDepth += 1;
    try {
      return fn();
    } finally {
      suppressStoreScheduleDepth -= 1;
    }
  };
  const withSuppressedScheduleAsync = async <T>(fn: () => Promise<T>): Promise<T> => {
    suppressStoreScheduleDepth += 1;
    try {
      return await fn();
    } finally {
      suppressStoreScheduleDepth -= 1;
    }
  };

  const baseApiClient = createUnifiedHostApiClient(bridge, {
    onUnauthorized: handleUnauthorized,
    staticAssetBasePath: bridge.staticAssetBasePath,
  });
  const assetLoaders = createUnifiedAssetLoaders({
    bridge,
    basePath: bridge.staticAssetBasePath,
    onUnauthorized: handleUnauthorized,
  });
  const inlineMigrator = createInlineAssetMigrator({
    uploadAsset: (file, opts) => baseApiClient.uploadAsset(file, opts),
  });

  const refreshAvailableDraftCount = async (): Promise<void> => {
    const reqEpoch = ++draftCountEpoch;
    try {
      const items = await baseApiClient.listDrafts("all");
      if (reqEpoch !== draftCountEpoch) return;
      const nextCount = Array.isArray(items) ? items.length : 0;
      if (availableDraftCount !== nextCount) {
        availableDraftCount = nextCount;
        emit();
      }
    } catch {
      // Non-blocking: draft restore hint remains best-effort.
    }
  };

  let pendingDraftPrinterTask: Promise<unknown> | null = null;

  const draftManager = createUnifiedDraftManager({
    apiClient: baseApiClient,
    store,
    inlineMigrator,
    eventBus,
    getDocumentName: () => store.getState().documentName,
    setDocumentName: (name) => {
      withSuppressedSchedule(() => store.getState().setDocumentName(name));
      emit();
    },
    getActiveTemplate: () => activeTemplate,
    setActiveTemplate: (tpl) => {
      activeTemplate = tpl;
      emit();
    },
    getSelectedPrinterId: () => deviceService.getSelectedPrinterId(),
    setSelectedPrinterId: (printerId) => {
      if (
        printerId &&
        printerId !== deviceService.getSelectedPrinterId() &&
        deviceService.getPrinters().some((p) => p.id === printerId && p.enabled !== false)
      ) {
        pendingDraftPrinterTask = deviceService.selectPrinter(printerId);
      }
    },
    getActiveDataset: () => dataAccessor?.getDataset() ?? eventBus.getActiveDataset(),
    setActiveDataset: (dataset, view, previewRow) => {
      withSuppressedSchedule(() => {
        dataAccessor?.setDataset(dataset, view, previewRow);
        eventBus.setActiveDataset(dataset, { view: view ?? null, source: "host" });
        if (typeof previewRow === "number") eventBus.setPreviewRow(previewRow, "host");
      });
    },
    getDatasetView: () => dataAccessor?.getView() ?? eventBus.getDatasetView(),
    getPreviewRow: () => dataAccessor?.getPreviewRow() ?? eventBus.getPreviewRow(),
    isMetadataDirty,
    storage,
    autoSaveDelayMs: options.autoSaveDelayMs,
    onStateChange: emit,
    onDraftMutated: () => {
      void refreshAvailableDraftCount();
    },
    onLocalBackupRestored: () => {
      bridge.toast(t("host.toast.localBackupRestored"), "ok", {
        source: noticeSource("draft-backup", "local"),
      });
      emit();
    },
  });

  const replaceGuard = createReplaceDocumentGuard({
    hasUnsavedWork: () => draftManager.hasUnsavedWork(),
    getCurrentDraftId: () => draftManager.getState().draftId,
    getWorkSignature: () => {
      const s = store.getState();
      return `${s.revision}|${s.documentName}|${draftManager.getState().draftId ?? ""}|${datasetDirty ? "1" : "0"}`;
    },
    preserve: () => draftManager.preserve(),
    confirm: bridge.confirm,
    toast: (message, kind, opts) => bridge.toast(message, kind, opts),
  });

  const apiClient = {
    ...baseApiClient,
    async deleteDraft(
      id: string,
      revision: number,
      editorKind?: Parameters<typeof baseApiClient.deleteDraft>[2],
    ) {
      await baseApiClient.deleteDraft(id, revision, editorKind);
      void refreshAvailableDraftCount();
    },
    prepareReplaceDocument: replaceGuard.prepareReplaceDocument,
  };

  const imageLoader = createUnifiedImageLoader({
    apiClient,
    isSessionExpired: () => sessionExpired,
    activeControllers,
  });
  const barcodeLoader = createUnifiedBarcodeLoader(apiClient, barcodeCache);
  const deviceService = createUnifiedHostDeviceService({
    bridge,
    store,
    apiClient,
    eventBus,
    symbolLoader: assetLoaders.symbolLoader,
    paperLengthTracker,
    hasActiveTemplate: () => activeTemplate !== null,
    onDeviceMediaRefreshed: options.onDeviceMediaRefreshed,
    emit,
  });

  const pruneUnusedImages = (doc: UnifiedDocument): void => {
    imageCache.pruneUnused(new Set(extractUnifiedAssetReferences(doc)));
  };

  const maybeLoadSymbolsForDoc = (doc: UnifiedDocument): void => {
    if (doc.objects.some((obj) => obj.type === "symbol")) {
      void deviceService.ensureSymbolLibraryLoaded();
    }
  };

  const {
    openTemplate,
    saveTemplate,
    restoreDraft,
    resetToBlankDocument,
    openBlankForCurrentPrinter,
    newDocument,
  } = createUnifiedHostDocumentOps({
    bridge,
    store,
    baseApiClient,
    draftManager,
    inlineMigrator,
    deviceService,
    paperLengthTracker,
    prepareReplaceDocument: replaceGuard.prepareReplaceDocument,
    getActiveTemplate: () => activeTemplate,
    setActiveTemplate: (tpl) => {
      activeTemplate = tpl;
    },
    takePendingDraftPrinterTask: () => {
      const task = pendingDraftPrinterTask;
      pendingDraftPrinterTask = null;
      return task;
    },
    clearPendingDraftPrinterTask: () => {
      pendingDraftPrinterTask = null;
    },
    withSuppressedSchedule,
    withSuppressedScheduleAsync,
    syncCleanMetadata,
    maybeLoadSymbolsForDoc,
    pruneUnusedImages,
    bumpDocumentSessionNonce: () => {
      documentSessionNonce += 1;
    },
    emit,
  });

  const ensureDraftForPrint = createEnsureDraftForPrint({
    draftManager,
    hasActiveTemplate: () => activeTemplate !== null,
  });
  const unregisterPrintDraftHook = registerStoreDraftHook(store, ensureDraftForPrint);

  let hasPendingPrint = false;
  let pendingRecovery: UnifiedPendingRecovery | null = null;
  let recoveryNonce = 0;
  let activationEpoch = 0;
  let documentSessionNonce = 0;

  const activate = async (params: UnifiedEditorActivateParams = {}): Promise<void> => {
    activationEpoch += 1;
    const epoch = activationEpoch;
    const isStale = () => epoch !== activationEpoch;

    active = true;
    if (sessionExpired) {
      sessionExpired = false;
      imageCache.clear();
      draftManager.recoverAfterLogin();
      eventBus.emit("session:restored", { source: "host" });
    }
    draftManager.setActive(true);
    const printers = deviceService.reloadPrintersFromBridge();

    const catalogTask = deviceService.loadCatalogsOnce();
    void refreshAvailableDraftCount();
    await executeUnifiedEntryActivation(params, {
      store,
      apiClient,
      printers,
      isStale,
      hasActiveTemplate: () => activeTemplate !== null,
      getSelectedPrinterId: () => deviceService.getSelectedPrinterId(),
      selectInitialPrinter: (printerId) => deviceService.setInitialPrinter(printerId),
      fetchPrinterDetails: deviceService.fetchPrinterDetails,
      selectPrinter: async (printerId) => {
        await deviceService.selectPrinter(printerId);
      },
      restoreDraft,
      openTemplate,
      openBlankDocument: openBlankForCurrentPrinter,
      createBlankDocument: (printer, caps, media, requestedColorMode) => {
        resetToBlankDocument(
          printer,
          caps,
          media,
          requestedColorMode ? { colorMode: requestedColorMode } : undefined,
        );
      },
      setPendingRecovery: (next) => {
        if (!next) {
          if (pendingRecovery !== null) {
            pendingRecovery = null;
            emit();
          }
          return;
        }
        recoveryNonce += 1;
        pendingRecovery = { ...next, nonce: recoveryNonce };
        emit();
      },
      prepareReplaceDocument: replaceGuard.prepareReplaceDocument,
      toast: (message, kind, opts) => bridge.toast(message, kind, opts),
    });

    await catalogTask;
    if (!isStale()) {
      if (draftManager.hasUnsavedWork() || draftManager.getState().hasPending) {
        draftManager.schedule();
      }
      emit();
    }
  };

  const handleDatasetActivity = (source: UnifiedEventSource) => {
    if (source === "host" || source === "shell" || suppressStoreScheduleDepth > 0) return;
    const blankUntouched =
      isPristineBlankUnifiedDoc(store, activeTemplate !== null) &&
      draftManager.getState().draftId === null &&
      !isMetadataDirty();
    if (blankUntouched) return;
    datasetDirty = true;
    draftManager.schedule();
    emit();
  };
  const unsubscribeDatasetChanged = eventBus.on("dataset:changed", (payload) => {
    handleDatasetActivity(payload.source);
  });
  const unsubscribeDatasetRow = eventBus.on("dataset:preview-row", (payload) => {
    handleDatasetActivity(payload.source);
  });

  const getDocument = () => store.getState().document;
  const unregisterDocProvider =
    bridge.registerDocumentProvider?.(getDocument) ??
    eventBus.registerDocumentProvider?.("unified-editor", getDocument) ??
    (() => {});

  const sequenceSync = createUnifiedHostSequenceSync({
    bridge,
    eventBus,
    store,
    withSuppressedSchedule,
  });

  const unsubscribeStore = store.subscribe((nextState, prevState) => {
    const docChanged = nextState.revision !== prevState.revision;
    const nameChanged = nextState.documentName !== prevState.documentName;
    sequenceSync.handleStoreSequenceChange(
      nextState.document.sequence,
      prevState.document.sequence,
    );
    if (docChanged || nameChanged) {
      maybeLoadSymbolsForDoc(nextState.document);
      if (
        docChanged &&
        suppressStoreScheduleDepth === 0 &&
        nextState.savedFingerprint === prevState.savedFingerprint
      ) {
        draftManager.schedule();
      }
      emit();
    }
  });

  const getState = (): UnifiedHostSnapshot => {
    if (snapshot) return snapshot;
    const selectedCtx = deviceService.getSelectedContext();
    const rawDraft = draftManager.getState();
    const hasUnsaved = draftManager.hasUnsavedWork();
    const isBlank =
      isPristineBlankUnifiedDoc(store, activeTemplate !== null) &&
      rawDraft.draftId === null &&
      !hasUnsaved;
    snapshot = {
      active,
      sessionExpired,
      documentName: store.getState().documentName,
      activeTemplate,
      draft: {
        ...rawDraft,
        hasUnsaved,
        hasSavedTemplate: activeTemplate !== null,
        isBlank,
        draftCount: availableDraftCount,
      },
      printers: deviceService.getPrinters(),
      selectedPrinterId: deviceService.getSelectedPrinterId(),
      capabilities: selectedCtx.capabilities,
      printerMedia: selectedCtx.media,
      syncingPrinters: deviceService.getSyncingPrinters(),
      barcodeTypes: deviceService.getBarcodeTypes(),
      labelStyles: deviceService.getLabelStyles(),
      supplyCatalog: deviceService.getSupplyCatalog(),
      symbolLibrary: deviceService.getSymbolLibrary(),
      hasPendingPrint,
      pendingRecovery,
      noticeMessage: sessionExpired ? t("uApp.notice.sessionExpired") : null,
      documentSessionNonce,
    };
    return snapshot;
  };

  return {
    store,
    bridge,
    apiClient,
    eventBus,
    draftManager,
    inlineMigrator,
    templateLoader: assetLoaders.templateLoader,
    symbolLoader: assetLoaders.symbolLoader,
    imageCache,
    imageLoader,
    barcodeLoader,
    inlineDecoder: decodeDataUrlImage,
    paperLengthTracker,
    getState,
    getDocument,
    setSequence: sequenceSync.applyInboundSequence,
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    setDataAccessor(accessor) {
      dataAccessor = accessor;
    },
    getAssetRegistry: () => deviceService.getAssetRegistry(),
    buildExportServices: () =>
      buildUnifiedExportServices({
        bridge,
        apiClient,
        imageCache,
        imageLoader,
        assets: deviceService.getAssetRegistry(),
        symbolLibrary: deviceService.getSymbolLibrary(),
        ensureSymbolLibraryLoaded: deviceService.ensureSymbolLibraryLoaded,
        barcodeTypes: deviceService.getBarcodeTypes(),
      }),
    resolveAssetUrl: (assetId) => `/api/editor/assets/${encodeURIComponent(assetId)}`,
    ensureSymbolLibraryLoaded: deviceService.ensureSymbolLibraryLoaded,
    activate,
    deactivate() {
      if (!active) return;
      activationEpoch += 1;
      active = false;
      pendingRecovery = null;
      store.getState().dismissPendingColorDowngrade();
      if (
        draftManager.hasUnsavedWork() &&
        draftManager.getState().autoSaveEnabled &&
        !sessionExpired &&
        !draftManager.getState().hasConflict
      ) {
        void draftManager.saveNow({ manual: false }).catch(() => {});
      }
      draftManager.setActive(false);
      emit();
    },
    refreshPrinters: deviceService.refreshPrinters,
    printersSynced: deviceService.printersSynced,
    hasUnsaved: () => draftManager.hasUnsavedWork(),
    hasPending: () => draftManager.getState().hasPending || hasPendingPrint,
    preserve: () => draftManager.preserve(),
    disconnect() {
      activationEpoch += 1;
      draftCountEpoch += 1;
      availableDraftCount = 0;
      active = false;
      pendingRecovery = null;
      replaceGuard.clearAuthorization();
      store.getState().dismissPendingColorDowngrade();
      draftManager.disconnect();
      syncCleanMetadata();
      for (const ctrl of activeControllers) ctrl.abort();
      activeControllers.clear();
      imageCache.clear();
      barcodeCache.clear();
      deviceService.clearCaches();
      emit();
    },
    dispose() {
      activationEpoch += 1;
      unsubscribeStore();
      unsubscribeDatasetChanged();
      unsubscribeDatasetRow();
      sequenceSync.dispose();
      unregisterDocProvider();
      unregisterPrintDraftHook();
      active = false;
      draftManager.dispose();
      for (const ctrl of activeControllers) ctrl.abort();
      activeControllers.clear();
      deviceService.dispose();
      imageCache.clear();
      barcodeCache.clear();
      listeners.clear();
    },
    setDocumentName(name) {
      store.getState().setDocumentName(name);
      draftManager.schedule();
      emit();
    },
    newDocument,
    openTemplate,
    saveTemplate,
    restoreDraft,
    async saveDraftNow() {
      const targetId = draftManager.getState().draftId ?? "current";
      await draftManager.saveNow({ manual: true });
      const savedId = draftManager.getState().draftId ?? targetId;
      bridge.toast(t("host.toast.draftSaved"), "ok", {
        source: noticeSource("draft-save", savedId),
        clearsSources: [noticeSource("draft-save", targetId)],
      });
      emit();
    },
    ensureDraftForPrint,
    async forkDraft() {
      const targetId = draftManager.getState().draftId ?? "current";
      await draftManager.forkAndSave();
      bridge.toast(t("host.toast.draftSaved"), "ok", {
        source: noticeSource("draft-fork", targetId),
      });
      emit();
    },
    recoverLocalBackup: () => draftManager.recoverLocalBackup(),
    discardLocalBackup: () => {
      draftManager.discardLocalBackup();
      emit();
    },
    onExternalDocumentLoaded(loadedOpts) {
      withSuppressedSchedule(() => {
        resetPaperLengthTracker(paperLengthTracker);
        if (loadedOpts?.name) store.getState().setDocumentName(loadedOpts.name);
        if (!loadedOpts?.keepTemplate) {
          activeTemplate = null;
          draftManager.detachForNewDocument();
        }
        syncCleanMetadata();
        maybeLoadSymbolsForDoc(store.getState().document);
        pruneUnusedImages(store.getState().document);
      });
      emit();
    },
    async uploadImageFile(file: File) {
      const uploaded: UploadedAssetSummary = await apiClient.uploadAsset(file);
      bridge.toast(t("host.toast.imageUploaded"), "ok", {
        source: noticeSource("image-upload", file.name || "file"),
      });
      return {
        assetId: uploaded.asset_id,
        naturalWidth: uploaded.width,
        naturalHeight: uploaded.height,
      };
    },
    selectPrinter: deviceService.selectPrinter,
    syncPrinters: deviceService.syncPrinters,
    confirmRollMediaKind: deviceService.confirmRollMediaKind,
    clearPendingRecovery() {
      if (!pendingRecovery) return;
      pendingRecovery = null;
      emit();
    },
    setHasPendingPrint(pending) {
      if (hasPendingPrint === pending) return;
      hasPendingPrint = pending;
      emit();
    },
    toast: (message, kind, opts) => bridge.toast(message, kind, opts),
    navigateTo: (hash) => bridge.navigateTo(hash),
    getDefaultStrategy: () => bridge.getDefaultStrategy(),
  };
}
