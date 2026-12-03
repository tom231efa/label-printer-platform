/**
 * State & side-effect controller hook for `UnifiedPrintDialog`.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import {
  type AutoConfigTracker,
  createAutoConfigTracker,
} from "../../shared-mono/print-configuration.ts";
import {
  evaluateTilingSupport,
  isNativePrinter,
  needsColorDowngrade,
  resolveMaxCopies,
  resolvePrinterMaxColorMode,
  toUnifiedCapabilities,
} from "./unified-mono-adapters.ts";
import {
  buildDefaultRange,
  buildDefaultTiling,
  computeEditorResumePatch,
  createDialogAsyncGuard,
  type DialogAsyncGuard,
  invalidatesResumeCutPhase,
  mergeResumeSeedSettings,
} from "./unified-print-actions.ts";
import {
  hasNominalWidthConflict,
  isPrintableInDialog,
  toPrintNoticeError,
} from "./unified-print-devices.ts";
import { evaluatePrintMediaMismatch } from "./unified-print-media-check.ts";
import {
  applyDocumentPrintSettingsToDraft,
  buildInitialDraftSettings,
  coordinateDraftSettings,
  DEFAULT_UNIFIED_DRAFT_SETTINGS,
  documentPrintSettingsKey,
  evaluateDeviceDiagnostics,
  resolveActiveProfile,
  validateDraftSettings,
} from "./unified-print-settings.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPoolState,
  UnifiedPrintCapabilities,
  UnifiedPrintDialogProps,
  UnifiedPrintDraftSettings,
  UnifiedPrintNoticeError,
  UnifiedPrintRangeState,
  UnifiedResumeRequest,
  UnifiedTilingState,
} from "./unified-print-types.ts";
import {
  type UndoConfigSnapshot,
  useUnifiedPrintDeviceActions,
} from "./use-unified-print-device-actions.ts";
import { useUnifiedPrintPreview } from "./use-unified-print-preview.ts";
import { useUnifiedPrintSubmit } from "./use-unified-print-submit.ts";

export type { UndoConfigSnapshot };

export function useUnifiedPrintDialogController(props: UnifiedPrintDialogProps) {
  const {
    open,
    document: doc,
    labelShape,
    title,
    printers,
    selectedPrinterId,
    onSelectPrinter,
    host,
    exportServices,
    dataInput = null,
    sequenceInput = null,
    templateId = null,
    draftId = null,
    initialSettings = null,
    initialRange = null,
    initialTiling = null,
    tiling: controlledTiling = null,
    onTilingChange,
    initialPool = null,
    initialResumeRequest = null,
    onRequestColorDowngrade,
    onSettingsChange,
    onPendingChange,
    onSubmitted,
    onClose,
  } = props;

  const [capsById, setCapsById] = useState<Map<string, UnifiedPrintCapabilities>>(() => new Map());
  const [loadingCaps, setLoadingCaps] = useState(false);
  const [capsError, setCapsError] = useState<UnifiedPrintNoticeError | null>(null);
  const [capsReloadNonce, setCapsReloadNonce] = useState(0);
  const [supplyCatalog, setSupplyCatalog] = useState<unknown>(null);

  const [settings, setSettings] = useState<UnifiedPrintDraftSettings>(
    DEFAULT_UNIFIED_DRAFT_SETTINGS,
  );
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const matchTrackerRef = useRef<AutoConfigTracker<UndoConfigSnapshot> | null>(null);
  if (!matchTrackerRef.current) {
    matchTrackerRef.current = createAutoConfigTracker<UndoConfigSnapshot>();
  }
  const asyncGuardRef = useRef<DialogAsyncGuard | null>(null);
  if (!asyncGuardRef.current) {
    asyncGuardRef.current = createDialogAsyncGuard();
  }
  const [undoConfigSnapshot, setUndoConfigSnapshot] = useState<UndoConfigSnapshot | null>(null);
  const invalidateAutoConfig = useCallback(() => {
    matchTrackerRef.current?.invalidate();
    setUndoConfigSnapshot(null);
  }, []);
  const invalidatePendingOps = useCallback(() => {
    asyncGuardRef.current?.invalidateAll();
    setSyncing(false);
    setSavingRollKind(false);
    setMatchingDevice(false);
  }, []);

  useEffect(() => {
    asyncGuardRef.current?.markMounted();
    return () => {
      asyncGuardRef.current?.markUnmounted();
      matchTrackerRef.current?.invalidate();
    };
  }, []);
  const activeSequence = sequenceInput?.sequence ?? doc.sequence ?? null;
  const [range, setRange] = useState<UnifiedPrintRangeState>(() =>
    buildDefaultRange(title, initialRange, activeSequence),
  );
  const [localTiling, setLocalTiling] = useState<UnifiedTilingState>(() =>
    buildDefaultTiling(
      doc.canvas.width_mm,
      doc.canvas.height_mm,
      controlledTiling ?? initialTiling,
    ),
  );
  const tiling = controlledTiling ?? localTiling;
  const setTiling = useCallback(
    (updater: UnifiedTilingState | ((prev: UnifiedTilingState) => UnifiedTilingState)) => {
      const next = typeof updater === "function" ? updater(tiling) : updater;
      setLocalTiling(next);
      onTilingChange?.(next);
    },
    [tiling, onTilingChange],
  );
  const [pool, setPool] = useState<UnifiedPoolState>(() => ({
    strategy: initialPool?.strategy ?? host.getDefaultStrategy?.() ?? "model_and_media",
    candidateIds: initialPool?.candidateIds ?? [],
    priority: initialPool?.priority ?? 50,
    split: initialPool?.split ?? false,
  }));

  const [previewNonce, setPreviewNonce] = useState(0);
  const [monoCompareEnabled, setMonoCompareEnabled] = useState(false);

  const [activeResume, setActiveResume] = useState<UnifiedActiveResumeState | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [savingRollKind, setSavingRollKind] = useState(false);
  const [matchingDevice, setMatchingDevice] = useState(false);
  const [actionError, setActionError] = useState<UnifiedPrintNoticeError | null>(null);
  const [submitAfterDowngrade, setSubmitAfterDowngrade] = useState(false);

  const selectedPrinter = useMemo(
    () => printers.find((p) => p.id === selectedPrinterId && isPrintableInDialog(p)) ?? null,
    [printers, selectedPrinterId],
  );
  const capabilities = selectedPrinterId ? (capsById.get(selectedPrinterId) ?? null) : null;
  const capabilitiesRef = useRef(capabilities);
  capabilitiesRef.current = capabilities;
  const activeProfile = useMemo(
    () => resolveActiveProfile(capabilities, settings),
    [capabilities, settings],
  );
  const maxCopies = useMemo(
    () => resolveMaxCopies(selectedPrinter, capabilities),
    [selectedPrinter, capabilities],
  );
  const targetMaxColorMode = useMemo(
    () => (selectedPrinter ? resolvePrinterMaxColorMode(selectedPrinter, capabilities) : null),
    [selectedPrinter, capabilities],
  );
  const downgradeTargetMode =
    targetMaxColorMode && needsColorDowngrade(doc.color_mode, targetMaxColorMode)
      ? targetMaxColorMode
      : null;
  const dualColorWidthConflict = useMemo(
    () =>
      Boolean(downgradeTargetMode && hasNominalWidthConflict(doc, selectedPrinter, capabilities)),
    [downgradeTargetMode, doc, selectedPrinter, capabilities],
  );

  const tilingSupport = useMemo(
    () =>
      evaluateTilingSupport({
        printer: selectedPrinter,
        capabilities,
        profile: activeProfile,
        settings,
      }),
    [selectedPrinter, capabilities, activeProfile, settings],
  );
  const diagnostics = useMemo(
    () =>
      evaluateDeviceDiagnostics({ printer: selectedPrinter, capabilities, doc, draft: settings }),
    [selectedPrinter, capabilities, doc, settings],
  );
  const validationErrors = useMemo(
    () => validateDraftSettings(settings, selectedPrinter, capabilities, doc),
    [settings, selectedPrinter, capabilities, doc],
  );
  const mediaMismatch = useMemo(
    () =>
      evaluatePrintMediaMismatch({
        doc,
        printer: selectedPrinter,
        capabilities,
        settings,
        tiling: tilingSupport.supported ? tiling : { ...tiling, enabled: false },
        pool,
        printers,
        capabilitiesById: capsById,
        supplyCatalog,
      }),
    [
      doc,
      selectedPrinter,
      capabilities,
      settings,
      tilingSupport.supported,
      tiling,
      pool,
      printers,
      capsById,
      supplyCatalog,
    ],
  );
  const applyEditorResumeRequest = useCallback(
    (req: UnifiedResumeRequest) => {
      if (req.printerId && req.printerId !== selectedPrinterId) {
        onSelectPrinter(req.printerId);
      }
      const res = computeEditorResumePatch({
        req,
        doc,
        dataInput,
        sequenceInput,
        capabilities,
        maxCopies,
      });
      if (!res.ok) {
        setActionError({ message: res.message });
        return;
      }
      setRange((prev) => ({ ...prev, ...res.rangePatch }));
      setSettings((prev) => ({ ...prev, ...res.settingsPatch }));
      invalidateAutoConfig();
      setActiveResume(res.activeResume);
      setActionError(null);
    },
    [
      selectedPrinterId,
      onSelectPrinter,
      doc,
      dataInput,
      sequenceInput,
      capabilities,
      maxCopies,
      invalidateAutoConfig,
    ],
  );

  const prevOpenRef = useRef(false);
  const prevPrinterIdRef = useRef<string | null>(selectedPrinterId);
  const initialPrinterIdRef = useRef<string | null>(selectedPrinterId);
  const docRef = useRef(doc);
  docRef.current = doc;
  const initialSettingsRef = useRef(initialSettings);
  initialSettingsRef.current = initialSettings;
  const activeResumeRef = useRef(activeResume);
  activeResumeRef.current = activeResume;

  useEffect(() => {
    if (prevPrinterIdRef.current === selectedPrinterId) return;
    prevPrinterIdRef.current = selectedPrinterId;
    invalidateAutoConfig();
    invalidatePendingOps();
    setPool((prev) =>
      prev.candidateIds.length > 0 || prev.split
        ? { ...prev, candidateIds: [], split: false }
        : prev,
    );
  }, [selectedPrinterId, invalidateAutoConfig, invalidatePendingOps]);

  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    const justClosed = !open && prevOpenRef.current;
    prevOpenRef.current = open;
    if (justClosed) {
      setCapsById(new Map());
      invalidateAutoConfig();
      invalidatePendingOps();
      return;
    }
    if (!justOpened) return;
    initialPrinterIdRef.current = selectedPrinterId;
    setActionError(null);
    invalidateAutoConfig();
    setSubmitAfterDowngrade(false);
    setRange(buildDefaultRange(title, initialRange, activeSequence));
    setPool((prev) => ({
      strategy: initialPool?.strategy ?? host.getDefaultStrategy?.() ?? prev.strategy,
      candidateIds: initialPool?.candidateIds ?? [],
      priority: initialPool?.priority ?? 50,
      split: initialPool?.split ?? false,
    }));
    if (!controlledTiling) {
      setLocalTiling(
        buildDefaultTiling(doc.canvas.width_mm, doc.canvas.height_mm, initialTiling, activeProfile),
      );
    }
    if (initialResumeRequest) applyEditorResumeRequest(initialResumeRequest);
    else setActiveResume(null);
    if (selectedPrinterId && host.syncPrinters) {
      const signal = asyncGuardRef.current?.beginSyncSignal();
      void Promise.resolve(
        host.syncPrinters(selectedPrinterId, { silent: true, ...(signal ? { signal } : {}) }),
      ).catch(() => {});
    }
  }, [
    open,
    selectedPrinterId,
    title,
    initialRange,
    initialPool,
    host,
    activeSequence,
    controlledTiling,
    initialTiling,
    initialResumeRequest,
    doc.canvas.width_mm,
    doc.canvas.height_mm,
    activeProfile,
    applyEditorResumeRequest,
    invalidateAutoConfig,
    invalidatePendingOps,
  ]);

  useEffect(() => {
    if (!open || !host.getSupplyCatalog) return;
    let cancelled = false;
    host
      .getSupplyCatalog()
      .then((res) => {
        if (!cancelled) setSupplyCatalog(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, host]);

  const selectedPrinterRef = useRef(selectedPrinter);
  selectedPrinterRef.current = selectedPrinter;
  const onSettingsChangeRef = useRef(onSettingsChange);
  onSettingsChangeRef.current = onSettingsChange;
  const printerCapsKey =
    selectedPrinter && isNativePrinter(selectedPrinter)
      ? [
          selectedPrinter.id,
          selectedPrinter.adapter ?? "",
          selectedPrinter.model ?? "",
          selectedPrinter.media_signature ?? "",
          selectedPrinter.roll_media_kind ?? "",
          String(selectedPrinter.media_width_mm ?? ""),
        ].join("|")
      : "";
  const printerCapsKeyRef = useRef(printerCapsKey);
  printerCapsKeyRef.current = printerCapsKey;

  useEffect(() => {
    const activePrinter = selectedPrinterRef.current;
    if (capsReloadNonce < 0 || !open || !printerCapsKey || !activePrinter) {
      setLoadingCaps(false);
      setCapsError(null);
      return;
    }
    let cancelled = false;
    invalidateAutoConfig();
    setLoadingCaps(true);
    setCapsError(null);
    host
      .getPrintCapabilities(activePrinter.id)
      .then((rawCaps) => {
        if (cancelled) return;
        const caps = toUnifiedCapabilities(rawCaps);
        setCapsById((prev) => {
          const next = new Map(prev);
          next.set(activePrinter.id, caps);
          return next;
        });
        const baseInitial =
          activePrinter.id === initialPrinterIdRef.current ? initialSettingsRef.current : null;
        const initializedBase = buildInitialDraftSettings(
          activePrinter,
          caps,
          docRef.current,
          baseInitial,
        );
        const resumeSeed = mergeResumeSeedSettings(null, activeResumeRef.current);
        const initialized = resumeSeed
          ? coordinateDraftSettings(
              { ...initializedBase, ...resumeSeed },
              activePrinter,
              caps,
              docRef.current,
              "cut_mode",
            )
          : initializedBase;
        invalidateAutoConfig();
        setSettings(initialized);
        onSettingsChangeRef.current?.(initialized);
      })
      .catch((err) => {
        if (!cancelled) setCapsError(toPrintNoticeError(err, t("uPrint.capsError")));
      })
      .finally(() => {
        if (!cancelled) setLoadingCaps(false);
      });
    return () => {
      cancelled = true;
    };
  }, [open, printerCapsKey, host, capsReloadNonce, invalidateAutoConfig]);

  useEffect(() => {
    if (!open || pool.strategy !== "width_and_color" || pool.candidateIds.length === 0) return;
    const missing = pool.candidateIds.filter((id) => !capsById.has(id));
    if (missing.length === 0) return;
    let cancelled = false;
    Promise.all(
      missing.map((id) =>
        host
          .getPrintCapabilities(id)
          .then((c) => [id, toUnifiedCapabilities(c)] as const)
          .catch(() => null),
      ),
    ).then((entries) => {
      if (cancelled) return;
      setCapsById((prev) => {
        const next = new Map(prev);
        for (const entry of entries) {
          if (entry) next.set(entry[0], entry[1]);
        }
        return next;
      });
    });
    return () => {
      cancelled = true;
    };
  }, [open, pool.strategy, pool.candidateIds, capsById, host]);

  const docOutputKey = documentPrintSettingsKey(doc);
  const prevDocOutputKeyRef = useRef<string>(docOutputKey);
  const prevDocCutModeRef = useRef(doc.print_prefs.cut_mode);
  useEffect(() => {
    const keyChanged = prevDocOutputKeyRef.current !== docOutputKey;
    const cutModeChanged = prevDocCutModeRef.current !== doc.print_prefs.cut_mode;
    prevDocOutputKeyRef.current = docOutputKey;
    prevDocCutModeRef.current = doc.print_prefs.cut_mode;
    if (!keyChanged || !open || !capabilities?.native) return;
    setSettings((prev) =>
      applyDocumentPrintSettingsToDraft(prev, doc, selectedPrinter, capabilities, {
        preserveNonNoneBicolorCutMode: !cutModeChanged,
        syncCanvasGeometry: false,
      }),
    );
  }, [open, doc, docOutputKey, selectedPrinter, capabilities]);

  useEffect(() => {
    if (!tilingSupport.supported && tiling.enabled) {
      setTiling((prev) => ({ ...prev, enabled: false }));
    }
  }, [tilingSupport.supported, tiling.enabled, setTiling]);

  const clearSubmitAfterDowngrade = useCallback(() => setSubmitAfterDowngrade(false), []);
  const {
    preview,
    previewedDoc,
    previewLoading,
    previewError,
    previewErrorDetail,
    monoComparePair,
  } = useUnifiedPrintPreview({
    open,
    doc,
    selectedPrinter,
    printers,
    capabilities,
    capsById,
    loadingCaps,
    validationErrors,
    settings,
    range,
    tiling,
    tilingSupported: tilingSupport.supported,
    pool,
    dataInput,
    sequenceInput,
    activeResume,
    host,
    exportServices,
    templateId,
    draftId,
    downgradeTargetMode,
    mediaMismatch,
    previewNonce,
    monoCompareEnabled,
    onPreviewFailure: clearSubmitAfterDowngrade,
  });

  const applySettingsPatch = useCallback(
    (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => {
      setActionError(null);
      const invalidatesCutPhase = invalidatesResumeCutPhase(changedField);
      if (invalidatesCutPhase && activeResume?.cutFirstGroupN != null) {
        setActiveResume((prev) => (prev ? { ...prev, cutFirstGroupN: null } : null));
      }
      setSettings((prev) => {
        const merged = { ...prev, ...patch };
        if (invalidatesCutPhase) merged.cut_first_group_n = null;
        const coordinated = coordinateDraftSettings(
          merged,
          selectedPrinter,
          capabilities,
          doc,
          changedField,
        );
        onSettingsChange?.(coordinated);
        return coordinated;
      });
    },
    [selectedPrinter, capabilities, doc, activeResume, onSettingsChange],
  );

  const handleSettingsPatch = useCallback(
    (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => {
      invalidateAutoConfig();
      applySettingsPatch(patch, changedField);
    },
    [invalidateAutoConfig, applySettingsPatch],
  );

  const {
    handleConfirmRollKind,
    handleAutoConfigure,
    handleMatchDevice,
    handleSync,
    undoAutoConfig,
  } = useUnifiedPrintDeviceActions({
    doc,
    docRef,
    labelShape,
    printers,
    selectedPrinterId,
    selectedPrinter,
    selectedPrinterRef,
    capabilities,
    capabilitiesRef,
    printerCapsKey,
    printerCapsKeyRef,
    settings,
    settingsRef,
    host,
    matchTrackerRef,
    asyncGuardRef,
    initialPrinterIdRef,
    onSelectPrinter,
    onSettingsChange,
    applySettingsPatch,
    invalidateAutoConfig,
    setSettings,
    setUndoConfigSnapshot,
    setSavingRollKind,
    setMatchingDevice,
    setSyncing,
    setActionError,
    setCapsReloadNonce,
    setPreviewNonce,
  });

  const refreshPreview = useCallback(() => setPreviewNonce((n) => n + 1), []);
  const {
    hasPending,
    submitting,
    exporting,
    triggerColorDowngrade,
    handlePrintClick,
    handleRetryPending,
    handleDiscardPending,
    handleExport,
  } = useUnifiedPrintSubmit({
    doc,
    title,
    selectedPrinter,
    capabilities,
    activeProfile,
    settings,
    range,
    tiling,
    tilingSupported: tilingSupport.supported,
    dataInput,
    sequenceInput,
    activeSequence,
    activeResume,
    host,
    exportServices,
    preview,
    previewedDoc,
    previewLoading,
    downgradeTargetMode,
    dualColorWidthConflict,
    mediaMismatch,
    submitAfterDowngrade,
    setSubmitAfterDowngrade,
    setActionError,
    onRequestColorDowngrade,
    onRefreshPreview: refreshPreview,
    onPendingChange,
    onSubmitted,
    onClose,
  });
  const busy = submitting || exporting || savingRollKind;

  const canUndoConfig = Boolean(
    undoConfigSnapshot && selectedPrinter && undoConfigSnapshot.printerId === selectedPrinter.id,
  );

  return {
    selectedPrinter,
    capabilities,
    activeProfile,
    loadingCaps,
    capsError,
    supplyCatalog,
    settings,
    undoConfigSnapshot,
    canUndoConfig,
    range,
    tiling,
    tilingSupport,
    pool,
    preview,
    previewLoading,
    previewError,
    previewErrorDetail,
    monoComparePair,
    activeResume,
    maxCopies,
    downgradeTargetMode,
    dualColorWidthConflict,
    diagnostics,
    validationErrors,
    mediaMismatch,
    hasPending,
    syncing,
    savingRollKind,
    matchingDevice,
    submitting,
    exporting,
    busy,
    actionError,
    setRange,
    setTiling,
    setPool,
    setMonoCompareEnabled,
    setActionError,
    reloadCapabilities: () => setCapsReloadNonce((n) => n + 1),
    refreshPreview,
    applyEditorResumeRequest,
    clearResume: () => {
      setActiveResume(null);
      invalidateAutoConfig();
      setSettings((prev) => ({ ...prev, cut_first_group_n: null }));
    },
    undoAutoConfig,
    handleSettingsPatch,
    handleConfirmRollKind,
    handleAutoConfigure,
    handleMatchDevice,
    handleSync,
    handlePrintClick,
    triggerColorDowngrade,
    handleRetryPending,
    handleDiscardPending,
    handleExport,
  };
}
