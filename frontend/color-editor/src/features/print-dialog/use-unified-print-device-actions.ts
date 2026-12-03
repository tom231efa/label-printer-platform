/**
 * Device sync, roll-media confirmation, auto-configuration, and match-device
 * action callbacks extracted from `unified-print-dialog-hooks.ts`.
 */
import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import { useCallback } from "react";
import { noticeSource } from "../../host/bridge.ts";
import { t } from "../../i18n/index.ts";
import type { LabelShape, UnifiedDocument } from "../../model/index.ts";
import type { AutoConfigTracker } from "../../shared-mono/print-configuration.ts";
import { collectUnifiedContentHints } from "./unified-mono-adapters.ts";
import { type DialogAsyncGuard, resolveMatchDesignSelection } from "./unified-print-actions.ts";
import { toPrintNoticeError } from "./unified-print-devices.ts";
import { buildMatchDesignPayload, coordinateDraftSettings } from "./unified-print-settings.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
  UnifiedPrintNoticeError,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

export interface UndoConfigSnapshot {
  readonly printerId: string;
  readonly settings: UnifiedPrintDraftSettings;
}

export interface UseUnifiedPrintDeviceActionsInput {
  readonly doc: UnifiedDocument;
  readonly docRef: MutableRefObject<UnifiedDocument>;
  readonly labelShape: LabelShape | null | undefined;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly selectedPrinterId: string | null;
  readonly selectedPrinter: UnifiedPrintPrinter | null;
  readonly selectedPrinterRef: MutableRefObject<UnifiedPrintPrinter | null>;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly capabilitiesRef: MutableRefObject<UnifiedPrintCapabilities | null>;
  readonly printerCapsKey: string;
  readonly printerCapsKeyRef: MutableRefObject<string>;
  readonly settings: UnifiedPrintDraftSettings;
  readonly settingsRef: MutableRefObject<UnifiedPrintDraftSettings>;
  readonly host: UnifiedPrintHostServices;
  readonly matchTrackerRef: MutableRefObject<AutoConfigTracker<UndoConfigSnapshot> | null>;
  readonly asyncGuardRef: MutableRefObject<DialogAsyncGuard | null>;
  readonly initialPrinterIdRef: MutableRefObject<string | null>;
  readonly onSelectPrinter: (printerId: string) => void;
  readonly onSettingsChange?: (settings: UnifiedPrintDraftSettings) => void;
  readonly applySettingsPatch: (
    patch: Partial<UnifiedPrintDraftSettings>,
    changedField?: string,
  ) => void;
  readonly invalidateAutoConfig: () => void;
  readonly setSettings: Dispatch<SetStateAction<UnifiedPrintDraftSettings>>;
  readonly setUndoConfigSnapshot: Dispatch<SetStateAction<UndoConfigSnapshot | null>>;
  readonly setSavingRollKind: Dispatch<SetStateAction<boolean>>;
  readonly setMatchingDevice: Dispatch<SetStateAction<boolean>>;
  readonly setSyncing: Dispatch<SetStateAction<boolean>>;
  readonly setActionError: Dispatch<SetStateAction<UnifiedPrintNoticeError | null>>;
  readonly setCapsReloadNonce: Dispatch<SetStateAction<number>>;
  readonly setPreviewNonce: Dispatch<SetStateAction<number>>;
}

export function useUnifiedPrintDeviceActions(input: UseUnifiedPrintDeviceActionsInput) {
  const {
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
  } = input;

  const handleConfirmRollKind = useCallback(
    async (kind: "dk_2251_bicolor" | "dk_2205_mono") => {
      if (!selectedPrinter || !host.setPrinterRollMediaKind || !asyncGuardRef.current) return;
      const isAlive = asyncGuardRef.current.beginOp("rollKind");
      setSavingRollKind(true);
      setActionError(null);
      try {
        await host.setPrinterRollMediaKind(selectedPrinter.id, kind);
        if (!isAlive()) return;
        invalidateAutoConfig();
        setCapsReloadNonce((n) => n + 1);
        setPreviewNonce((n) => n + 1);
      } catch (err) {
        if (!isAlive()) return;
        setActionError(toPrintNoticeError(err, t("uPrint.err.submitFailed")));
      } finally {
        if (isAlive()) setSavingRollKind(false);
      }
    },
    [
      selectedPrinter,
      host,
      asyncGuardRef,
      invalidateAutoConfig,
      setSavingRollKind,
      setActionError,
      setCapsReloadNonce,
      setPreviewNonce,
    ],
  );

  const handleAutoConfigure = useCallback(
    async (source: string) => {
      if (!selectedPrinter || !host.proposePrintConfiguration || !matchTrackerRef.current) return;
      const tracker = matchTrackerRef.current;
      const guard = asyncGuardRef.current;
      const requestPrinterId = selectedPrinter.id;
      const requestCapsKey = printerCapsKey;
      const token = tracker.begin(requestPrinterId, requestCapsKey);
      const beforeSettings = structuredClone(settingsRef.current);
      setActionError(null);
      try {
        const proposal = await host.proposePrintConfiguration(requestPrinterId, {
          source,
          settings: { ...beforeSettings },
          content: collectUnifiedContentHints(docRef.current),
        });
        if (
          !guard?.isMounted() ||
          !tracker.isCurrent(token, selectedPrinterRef.current?.id, printerCapsKeyRef.current)
        ) {
          return;
        }
        if (!proposal.apply_allowed) {
          setActionError({
            message: proposal.warnings[0] ?? t("uPrint.err.settingsInvalid"),
            category: "settings_conflict",
          });
          return;
        }
        const proposed = proposal.proposed_settings as Partial<UnifiedPrintDraftSettings>;
        const patch: Partial<UnifiedPrintDraftSettings> = {
          ...proposed,
          die_cut_width_offset: proposed.die_cut_width_offset ?? null,
          die_cut_length_offset: proposed.die_cut_length_offset ?? null,
        };
        const coordinated = coordinateDraftSettings(
          { ...beforeSettings, ...patch },
          selectedPrinterRef.current,
          capabilitiesRef.current,
          docRef.current,
        );
        const hasChanges = JSON.stringify(coordinated) !== JSON.stringify(beforeSettings);
        const committed = tracker.commit(token, {
          printerId: requestPrinterId,
          contextKey: requestCapsKey,
          hasChanges,
          snapshot: { printerId: requestPrinterId, settings: beforeSettings },
        });
        if (committed.stale || !committed.applied || !guard.isMounted()) {
          return;
        }
        setUndoConfigSnapshot(committed.undo);
        applySettingsPatch(patch);
        host.onToast?.(t("uPrint.vendor.cfgApplied"), {
          kind: "ok",
          source: noticeSource("match", requestPrinterId),
        });
      } catch (err) {
        if (
          !guard?.isMounted() ||
          !tracker.isCurrent(token, selectedPrinterRef.current?.id, printerCapsKeyRef.current)
        ) {
          return;
        }
        setActionError(toPrintNoticeError(err, t("uPrint.err.settingsInvalid")));
      }
    },
    [
      selectedPrinter,
      printerCapsKey,
      host,
      matchTrackerRef,
      asyncGuardRef,
      settingsRef,
      docRef,
      selectedPrinterRef,
      printerCapsKeyRef,
      capabilitiesRef,
      setActionError,
      setUndoConfigSnapshot,
      applySettingsPatch,
    ],
  );

  const handleMatchDevice = useCallback(async () => {
    if (!host.matchDesign || !asyncGuardRef.current) return;
    const isAlive = asyncGuardRef.current.beginOp("matchDevice");
    setMatchingDevice(true);
    setActionError(null);
    try {
      const result = await host.matchDesign(
        buildMatchDesignPayload(doc, capabilities, settings, labelShape),
      );
      if (!isAlive()) return;
      const { matchedId, targetName } = resolveMatchDesignSelection(result, printers, doc);
      if (matchedId) {
        initialPrinterIdRef.current = null;
        if (matchedId === selectedPrinterId) {
          setCapsReloadNonce((n) => n + 1);
        } else {
          onSelectPrinter(matchedId);
        }
        host.onToast?.(
          targetName
            ? t("uPrint.matchAppliedNamed", { name: targetName })
            : t("uPrint.matchApplied"),
          { kind: "ok", source: noticeSource("match-device", matchedId) },
        );
      } else {
        host.onToast?.(t("uPrint.matchNone"), {
          kind: "info",
          source: noticeSource("match-device", selectedPrinterId ?? "design"),
        });
      }
    } catch (err) {
      if (!isAlive()) return;
      setActionError(toPrintNoticeError(err, t("uPrint.matchNone")));
    } finally {
      if (isAlive()) setMatchingDevice(false);
    }
  }, [
    host,
    doc,
    labelShape,
    capabilities,
    settings,
    printers,
    selectedPrinterId,
    onSelectPrinter,
    asyncGuardRef,
    initialPrinterIdRef,
    setMatchingDevice,
    setActionError,
    setCapsReloadNonce,
  ]);

  const handleSync = useCallback(async () => {
    if (!host.syncPrinters || !asyncGuardRef.current) return;
    const isAlive = asyncGuardRef.current.beginOp("sync");
    const signal = asyncGuardRef.current.beginSyncSignal();
    setSyncing(true);
    setActionError(null);
    try {
      await host.syncPrinters(selectedPrinter?.id ?? undefined, { signal });
      if (!isAlive()) return;
      setCapsReloadNonce((n) => n + 1);
      setPreviewNonce((n) => n + 1);
    } catch (err) {
      if (!isAlive()) return;
      setActionError(toPrintNoticeError(err, t("uPrint.capsError")));
    } finally {
      if (isAlive()) setSyncing(false);
    }
  }, [
    host,
    selectedPrinter?.id,
    asyncGuardRef,
    setSyncing,
    setActionError,
    setCapsReloadNonce,
    setPreviewNonce,
  ]);

  const undoAutoConfig = useCallback(() => {
    const taken = matchTrackerRef.current?.takeUndo(selectedPrinter?.id) ?? null;
    if (!taken) {
      setUndoConfigSnapshot(null);
      return;
    }
    const snap = structuredClone(taken.settings);
    setUndoConfigSnapshot(null);
    setSettings(snap);
    onSettingsChange?.(snap);
  }, [matchTrackerRef, selectedPrinter?.id, setUndoConfigSnapshot, setSettings, onSettingsChange]);

  return {
    handleConfirmRollKind,
    handleAutoConfigure,
    handleMatchDevice,
    handleSync,
    undoAutoConfig,
  };
}
