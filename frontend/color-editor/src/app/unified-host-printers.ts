/**
 * Device selection, capability/media caching, catalog loading, and symbol library helpers
 * extracted from `unified-host-controller.ts`.
 */
import type {
  UnifiedAssetRegistry,
  UnifiedSymbolLibrary,
  UnifiedSymbolLoader,
} from "../assets/unified-catalog.ts";
import type { CanvasAssetRegistry } from "../canvas/index.ts";
import type { BarcodeCatalogItem } from "../features/inspector/index.ts";
import type { LayoutStyleSpec } from "../features/layouts/index.ts";
import { formatErrorMessage, type HostToastDetailItem, noticeSource } from "../host/bridge.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  RollMediaKindInput,
  UnifiedEditorHostBridge,
  UnifiedHostEventBus,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { CreateDefaultUnifiedDocumentOptions } from "../model/index.ts";
import { createAsyncGuard } from "../shared-mono/print-configuration.ts";
import type { PaperLengthTracker, UnifiedEditorStoreApi } from "../store/index.ts";
import {
  buildDeviceSupplyColorTarget,
  pickInitialPrinter,
  resolveDeviceStateInfo,
} from "./unified-device-context.ts";
import { fetchCachedPrinterDetails } from "./unified-host-media.ts";
import {
  applyPristineDevicePaperToStore,
  isPristineBlankUnifiedDoc,
} from "./unified-paper-sync-helpers.ts";

function formatUnifiedSyncBatchSummary(remaining: readonly HostToastDetailItem[]): {
  readonly message: string;
  readonly tone: "error" | "warn";
  readonly keepAction: boolean;
} {
  const failedCount = remaining.filter((item) => item.tone === "error").length;
  const warnCount = remaining.filter((item) => item.tone === "warn").length;
  const blockedCount = remaining.filter((item) => item.blocked).length;
  if (failedCount > 0) {
    return {
      message: warnCount
        ? `${failedCount} 台同步失败，${warnCount} 台待更新`
        : `${failedCount} 台同步失败`,
      tone: "error",
      keepAction: blockedCount > 0,
    };
  }
  return {
    message: blockedCount > 0 ? `${warnCount} 台带宽待更新` : `${warnCount} 台状态提醒`,
    tone: "warn",
    keepAction: blockedCount > 0,
  };
}

export interface UnifiedHostDeviceServiceDeps {
  readonly bridge: UnifiedEditorHostBridge;
  readonly store: UnifiedEditorStoreApi;
  readonly apiClient: UnifiedHostApiClient;
  readonly eventBus: UnifiedHostEventBus;
  readonly symbolLoader: UnifiedSymbolLoader;
  readonly paperLengthTracker: PaperLengthTracker;
  readonly hasActiveTemplate: () => boolean;
  readonly onDeviceMediaRefreshed?: (
    printer: PrinterSummary | null,
    capabilities: PrinterPrintCapabilities | null,
    media: PrinterMediaResponse | null,
  ) => void;
  readonly emit: () => void;
}

export function createUnifiedHostDeviceService(deps: UnifiedHostDeviceServiceDeps) {
  const { bridge, store, apiClient, eventBus, symbolLoader, paperLengthTracker, emit } = deps;
  const capsCache = new Map<string, PrinterPrintCapabilities>();
  const mediaCache = new Map<string, PrinterMediaResponse>();
  const asyncGuard = createAsyncGuard();

  let printers: PrinterSummary[] = [...(bridge.getPrinters() ?? [])];
  let selectedPrinterId: string | null = eventBus.getSelectedPrinterId();
  let syncingPrinters = false;
  let barcodeTypes: readonly BarcodeCatalogItem[] = [];
  let labelStyles: readonly LayoutStyleSpec[] = [];
  let supplyCatalog: unknown = null;
  let symbolLibrary: UnifiedSymbolLibrary | null = null;
  let symbolLibraryPromise: Promise<UnifiedSymbolLibrary | null> | null = null;
  let loadedAssetRegistry: UnifiedAssetRegistry | null = null;
  let assetRegistryPromise: Promise<UnifiedAssetRegistry | null> | null = null;
  let catalogsLoaded = false;

  const ensureAssetRegistryLoaded = async (): Promise<UnifiedAssetRegistry | null> => {
    if (loadedAssetRegistry) return loadedAssetRegistry;
    if (assetRegistryPromise) return assetRegistryPromise;
    assetRegistryPromise = import("../assets/unified-catalog.ts")
      .then((mod) => {
        loadedAssetRegistry = mod.createUnifiedAssetRegistry(symbolLibrary);
        cachedAssetRegistry = createLazyAssetRegistry();
        emit();
        return loadedAssetRegistry;
      })
      .catch(() => null)
      .finally(() => {
        assetRegistryPromise = null;
      });
    return assetRegistryPromise;
  };

  const createLazyAssetRegistry = (): UnifiedAssetRegistry => ({
    getSticker(id) {
      if (loadedAssetRegistry) return loadedAssetRegistry.getSticker(id);
      if (id) void ensureAssetRegistryLoaded();
      return undefined;
    },
    getPattern(id) {
      if (loadedAssetRegistry) return loadedAssetRegistry.getPattern(id);
      if (id) void ensureAssetRegistryLoaded();
      return undefined;
    },
    getFrame(id) {
      if (loadedAssetRegistry) return loadedAssetRegistry.getFrame(id);
      if (id) void ensureAssetRegistryLoaded();
      return undefined;
    },
    getUnifiedFrame(id) {
      if (loadedAssetRegistry) return loadedAssetRegistry.getUnifiedFrame(id);
      if (id) void ensureAssetRegistryLoaded();
      return undefined;
    },
    getSymbol(id) {
      return symbolLibrary?.byId.get(id);
    },
  });

  let cachedAssetRegistry: CanvasAssetRegistry = createLazyAssetRegistry();

  const ensureSymbolLibraryLoaded = async (): Promise<UnifiedSymbolLibrary | null> => {
    if (symbolLibrary) return symbolLibrary;
    if (symbolLibraryPromise) return symbolLibraryPromise;
    symbolLibraryPromise = symbolLoader
      .loadAll()
      .then((loaded) => {
        symbolLibrary = loaded;
        if (loadedAssetRegistry) {
          const prev = loadedAssetRegistry;
          loadedAssetRegistry = {
            getSticker: prev.getSticker,
            getPattern: prev.getPattern,
            getFrame: prev.getFrame,
            getUnifiedFrame: prev.getUnifiedFrame,
            getSymbol: (id) => loaded.byId.get(id),
          };
        }
        cachedAssetRegistry = createLazyAssetRegistry();
        emit();
        return loaded;
      })
      .catch(() => null)
      .finally(() => {
        symbolLibraryPromise = null;
      });
    return symbolLibraryPromise;
  };

  const loadCatalogsOnce = async (): Promise<void> => {
    if (catalogsLoaded) return;
    catalogsLoaded = true;
    const [bcRes, ltRes, supRes] = await Promise.allSettled([
      apiClient.getBarcodeCatalog(),
      apiClient.getLabelTypeCatalog(),
      apiClient.getSupplyCatalog(),
    ]);
    if (bcRes.status === "fulfilled" && Array.isArray(bcRes.value.items)) {
      barcodeTypes = bcRes.value.items as unknown as readonly BarcodeCatalogItem[];
    }
    if (ltRes.status === "fulfilled" && Array.isArray(ltRes.value.items)) {
      labelStyles = ltRes.value.items as unknown as readonly LayoutStyleSpec[];
    }
    if (supRes.status === "fulfilled" && supRes.value) {
      supplyCatalog = supRes.value;
    }
    emit();
  };

  const fetchPrinterDetails = (printerId: string, force = false) =>
    fetchCachedPrinterDetails({
      printerId,
      printers,
      capsCache,
      mediaCache,
      apiClient,
      force,
      asyncGuard,
    });

  const applyPristinePaperSync = (
    printer: PrinterSummary | null,
    capabilities: PrinterPrintCapabilities | null,
    media: PrinterMediaResponse | null,
    requestedColorMode?: CreateDefaultUnifiedDocumentOptions["colorMode"],
  ) =>
    applyPristineDevicePaperToStore({
      store,
      printer,
      capabilities,
      media,
      colorTarget: buildDeviceSupplyColorTarget(printer, capabilities, media),
      tracker: paperLengthTracker,
      requestedColorMode,
    });

  const selectPrinter = async (printerId: string | null) => {
    const isCurrentSelect = asyncGuard.begin("select");
    const matched = printerId ? (printers.find((p) => p.id === printerId) ?? null) : null;
    selectedPrinterId = matched ? matched.id : null;
    eventBus.selectPrinter(selectedPrinterId, "editor");
    emit();
    if (!matched) return { printer: null, capabilities: null, media: null };
    const { capabilities, media, stale } = await fetchPrinterDetails(matched.id, false);
    if (!isCurrentSelect() || stale || selectedPrinterId !== matched.id) {
      return { printer: null, capabilities: null, media: null };
    }
    if (isPristineBlankUnifiedDoc(store, deps.hasActiveTemplate())) {
      applyPristinePaperSync(matched, capabilities, media);
    }
    emit();
    return { printer: matched, capabilities, media };
  };

  let printersSyncedSeq = 0;
  let inflightPrintersSynced: Promise<void> | null = null;

  const printersSynced = async (): Promise<void> => {
    printersSyncedSeq += 1;
    const isCurrentSynced = asyncGuard.begin("printersSynced");
    const selectVer = asyncGuard.version("select");
    const run = (async () => {
      printers = [...(bridge.getPrinters() ?? [])];
      capsCache.clear();
      mediaCache.clear();
      asyncGuard.invalidatePrefix("caps:");
      asyncGuard.invalidatePrefix("media:");
      eventBus.notifyPrintersSynced({ printers }, "shell");
      if (selectedPrinterId) {
        const targetId = selectedPrinterId;
        const matched = printers.find((p) => p.id === targetId) ?? null;
        if (matched) {
          const { capabilities, media, stale } = await fetchPrinterDetails(matched.id, true);
          if (
            !isCurrentSynced() ||
            stale ||
            selectedPrinterId !== matched.id ||
            asyncGuard.version("select") !== selectVer
          ) {
            return;
          }
          if (isPristineBlankUnifiedDoc(store, deps.hasActiveTemplate())) {
            applyPristinePaperSync(matched, capabilities, media);
          }
          deps.onDeviceMediaRefreshed?.(matched, capabilities, media);
        }
      }
      if (!isCurrentSynced()) return;
      emit();
    })();
    inflightPrintersSynced = run;
    try {
      await run;
    } finally {
      if (inflightPrintersSynced === run) {
        inflightPrintersSynced = null;
      }
    }
  };

  const syncSinglePrinter = async (
    printerId: string,
    options?: { readonly silent?: boolean; readonly signal?: AbortSignal },
  ): Promise<void> => {
    const silent = Boolean(options?.silent);
    const signal = options?.signal;
    const isCurrentSync = asyncGuard.begin(`sync:${printerId}`);
    const source = noticeSource("sync", printerId);
    if (!silent && typeof bridge.syncPrinter === "function") {
      if (signal?.aborted || !isCurrentSync()) return;
      const beforeSeq = printersSyncedSeq;
      try {
        await bridge.syncPrinter(printerId, { silent: false });
      } catch (err) {
        if (signal?.aborted || !isCurrentSync()) return;
        const reason = formatErrorMessage(err, t("uApp.device.syncFailed"));
        const printerName = printers.find((p) => p.id === printerId)?.name || printerId;
        bridge.toast(t("uApp.device.syncFailed"), "error", {
          source,
          sources: source ? [source] : [],
          details: [{ source, title: printerName, detail: reason, tone: "error" }],
          formatBatchSummary: formatUnifiedSyncBatchSummary,
        });
        return;
      }
      if (signal?.aborted || !isCurrentSync()) return;
      if (printersSyncedSeq !== beforeSeq) {
        await inflightPrintersSynced;
        if (signal?.aborted || !isCurrentSync()) return;
        if (selectedPrinterId !== printerId) {
          const matched = printers.find((p) => p.id === printerId) ?? null;
          if (matched) {
            const details = await fetchPrinterDetails(matched.id, true);
            if (signal?.aborted || !isCurrentSync() || details.stale) return;
            deps.onDeviceMediaRefreshed?.(matched, details.capabilities, details.media);
            emit();
          }
        }
        return;
      }
      // Host bridge did not call back into `printersSynced()` — refresh local caches & state.
      const fromBridge = [...(bridge.getPrinters() ?? [])];
      if (fromBridge.length > 0) {
        printers = fromBridge;
      }
      capsCache.delete(printerId);
      mediaCache.delete(printerId);
      asyncGuard.invalidate(`caps:${printerId}`);
      asyncGuard.invalidate(`media:${printerId}`);
      eventBus.notifyPrintersSynced({ printers, printerIds: [printerId] }, "host");
      const matched = printers.find((p) => p.id === printerId) ?? null;
      if (matched) {
        const details = await fetchPrinterDetails(matched.id, true);
        if (signal?.aborted || !isCurrentSync() || details.stale) return;
        if (
          selectedPrinterId === matched.id &&
          isPristineBlankUnifiedDoc(store, deps.hasActiveTemplate())
        ) {
          applyPristinePaperSync(matched, details.capabilities, details.media);
        }
        deps.onDeviceMediaRefreshed?.(matched, details.capabilities, details.media);
      }
      emit();
      return;
    }
    let probeError: string | null = null;
    let listError: string | null = null;
    let detailsError: string | null = null;
    let probed: PrinterSummary | null = null;
    if (signal?.aborted || !isCurrentSync()) return;
    try {
      const res = await bridge.api<PrinterSummary | null>(
        `/api/printers/${encodeURIComponent(printerId)}/probe`,
        { method: "POST", ...(signal ? { signal } : {}) },
      );
      if (res && typeof res === "object" && typeof res.id === "string") {
        probed = res;
      }
    } catch (err) {
      if (signal?.aborted || !isCurrentSync()) return;
      probeError = formatErrorMessage(err, t("uApp.device.syncFailed"));
    }
    if (signal?.aborted || !isCurrentSync()) return;

    try {
      const latest = await apiClient.listPrinters();
      if (signal?.aborted || !isCurrentSync()) return;
      if (Array.isArray(latest) && latest.length > 0) {
        printers = latest;
      } else if (probed) {
        printers = printers.map((p) => (p.id === probed.id ? { ...p, ...probed } : p));
      }
    } catch (err) {
      if (signal?.aborted || !isCurrentSync()) return;
      listError = formatErrorMessage(err, t("uApp.device.syncFailed"));
      if (probed) {
        printers = printers.map((p) => (p.id === probed.id ? { ...p, ...probed } : p));
      }
    }
    if (signal?.aborted || !isCurrentSync()) return;

    capsCache.delete(printerId);
    mediaCache.delete(printerId);
    asyncGuard.invalidate(`caps:${printerId}`);
    asyncGuard.invalidate(`media:${printerId}`);
    eventBus.notifyPrintersSynced({ printers, printerIds: [printerId] }, "host");

    const matched = printers.find((p) => p.id === printerId) ?? probed;
    let capabilities: PrinterPrintCapabilities | null = null;
    let media: PrinterMediaResponse | null = null;
    if (matched) {
      const details = await fetchPrinterDetails(matched.id, true);
      if (signal?.aborted || !isCurrentSync()) return;
      capabilities = details.capabilities;
      media = details.media;
      if (details.capabilitiesError || details.mediaError) {
        detailsError = formatErrorMessage(
          details.capabilitiesError ?? details.mediaError,
          t("uApp.device.syncFailed"),
        );
      }
      if (!details.stale && selectedPrinterId === matched.id) {
        if (isPristineBlankUnifiedDoc(store, deps.hasActiveTemplate())) {
          applyPristinePaperSync(matched, capabilities, media);
        }
        deps.onDeviceMediaRefreshed?.(matched, capabilities, media);
      }
    }

    if (silent || signal?.aborted || !isCurrentSync()) return;
    const printerName = matched?.name || printerId;
    const stepFailure = probeError ?? listError ?? detailsError;
    if (stepFailure) {
      bridge.toast(t("uApp.device.syncFailed"), "error", {
        source,
        sources: source ? [source] : [],
        details: [{ source, title: printerName, detail: stepFailure, tone: "error" }],
        formatBatchSummary: formatUnifiedSyncBatchSummary,
      });
      return;
    }
    const stateInfo = matched ? resolveDeviceStateInfo(matched, capabilities, media) : null;
    if (matched?.last_error || stateInfo?.state === "offline") {
      const reason = matched?.last_error || stateInfo?.issueMessage || t("uApp.device.syncFailed");
      bridge.toast(t("uApp.device.syncFailed"), "error", {
        source,
        sources: source ? [source] : [],
        details: [{ source, title: printerName, detail: reason, tone: "error" }],
        formatBatchSummary: formatUnifiedSyncBatchSummary,
      });
      return;
    }
    if (stateInfo?.state === "stopped") {
      const reason = stateInfo.issueMessage || t("uApp.device.syncFailed");
      const msg = reason.length <= 20 ? reason : t("uApp.device.syncFailed");
      bridge.toast(msg, "warn", {
        source,
        sources: source ? [source] : [],
        details: [{ source, title: printerName, detail: reason, tone: "warn" }],
        formatBatchSummary: formatUnifiedSyncBatchSummary,
      });
    } else {
      bridge.toast(t("uApp.device.syncDone"), "ok", { source });
    }
  };

  const syncPrinters = async (
    targetPrinterId?: string | null,
    options?: { readonly silent?: boolean; readonly signal?: AbortSignal },
  ): Promise<void> => {
    if (syncingPrinters || options?.signal?.aborted) return;
    syncingPrinters = true;
    emit();
    try {
      const effectiveId = targetPrinterId !== undefined ? targetPrinterId : selectedPrinterId;
      if (
        effectiveId &&
        (targetPrinterId !== undefined || printers.some((p) => p.id === effectiveId))
      ) {
        await syncSinglePrinter(effectiveId, options);
      } else {
        try {
          await bridge.syncPrinters();
          if (options?.signal?.aborted) return;
          await printersSynced();
        } catch {
          if (!options?.silent && !options?.signal?.aborted) {
            const enabledPrinters = printers.filter((p) => p.enabled !== false);
            const sources = enabledPrinters.map((p) => noticeSource("sync", p.id)).filter(Boolean);
            const details = enabledPrinters.map((p) => ({
              source: noticeSource("sync", p.id),
              title: p.name || p.id,
              detail: t("uApp.device.syncFailed"),
              tone: "error" as const,
            }));
            bridge.toast(
              details.length > 1 ? `${details.length} 台同步失败` : t("uApp.device.syncFailed"),
              "error",
              {
                ...(sources.length === 1 ? { source: sources[0] } : {}),
                ...(sources.length > 0 ? { sources } : {}),
                ...(details.length > 0 ? { details } : {}),
                formatBatchSummary: formatUnifiedSyncBatchSummary,
              },
            );
          }
        }
      }
    } finally {
      syncingPrinters = false;
      emit();
    }
  };

  const confirmRollMediaKind = async (
    printerId: string,
    kind: RollMediaKindInput,
  ): Promise<PrinterSummary | null> => {
    const isCurrentRoll = asyncGuard.begin(`rollKind:${printerId}`);
    const updated = await apiClient.setPrinterRollMediaKind(printerId, kind);
    if (!isCurrentRoll()) return null;
    printers = printers.map((p) => (p.id === updated.id ? { ...p, ...updated } : p));
    capsCache.delete(printerId);
    mediaCache.delete(printerId);
    asyncGuard.invalidate(`caps:${printerId}`);
    asyncGuard.invalidate(`media:${printerId}`);
    const { capabilities, media, stale } = await fetchPrinterDetails(printerId, true);
    if (!isCurrentRoll()) return null;
    eventBus.setPrinters(printers, "host");
    eventBus.emit("supply:changed", { printerId, media, rollMediaKind: kind, source: "host" });
    const matched = printers.find((p) => p.id === printerId) ?? null;
    if (!stale && matched && selectedPrinterId === matched.id) {
      if (isPristineBlankUnifiedDoc(store, deps.hasActiveTemplate())) {
        applyPristinePaperSync(matched, capabilities, media);
      }
      deps.onDeviceMediaRefreshed?.(matched, capabilities, media);
    }
    bridge.toast(t("uApp.device.rollSaved"), "ok", {
      source: noticeSource("roll-kind", printerId),
    });
    emit();
    return matched;
  };

  const refreshPrinters = (): void => {
    printers = [...(bridge.getPrinters() ?? [])];
    eventBus.setPrinters(printers, "shell");
    if (selectedPrinterId && !printers.some((p) => p.id === selectedPrinterId)) {
      asyncGuard.invalidate("select");
      selectedPrinterId = pickInitialPrinter(printers)?.id ?? null;
      eventBus.selectPrinter(selectedPrinterId, "shell");
    }
    emit();
  };

  const getSelectedContext = () => {
    const selected = selectedPrinterId
      ? (printers.find((p) => p.id === selectedPrinterId) ?? null)
      : null;
    return {
      printer: selected,
      capabilities: selected ? (capsCache.get(selected.id) ?? null) : null,
      media: selected ? (mediaCache.get(selected.id) ?? null) : null,
    };
  };

  return {
    getPrinters: () => printers,
    reloadPrintersFromBridge() {
      printers = [...(bridge.getPrinters() ?? [])];
      eventBus.setPrinters(printers, "shell");
      return printers;
    },
    getSelectedPrinterId: () => selectedPrinterId,
    setInitialPrinter(printerId: string) {
      asyncGuard.invalidate("select");
      selectedPrinterId = printerId;
      eventBus.selectPrinter(printerId, "shell");
    },
    getSelectedContext,
    getSyncingPrinters: () => syncingPrinters,
    getBarcodeTypes: () => barcodeTypes,
    getLabelStyles: () => labelStyles,
    getSupplyCatalog: () => supplyCatalog,
    getSymbolLibrary: () => symbolLibrary,
    getAssetRegistry: () => cachedAssetRegistry,
    clearCaches() {
      asyncGuard.invalidateAll();
      capsCache.clear();
      mediaCache.clear();
    },
    dispose() {
      asyncGuard.markUnmounted();
      capsCache.clear();
      mediaCache.clear();
    },
    ensureAssetRegistryLoaded,
    ensureSymbolLibraryLoaded,
    loadCatalogsOnce,
    fetchPrinterDetails,
    applyPristinePaperSync,
    selectPrinter,
    printersSynced,
    syncPrinters,
    confirmRollMediaKind,
    refreshPrinters,
  };
}
