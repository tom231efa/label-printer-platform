import { useCallback, useEffect, useMemo, useRef } from "react";
import type {
  DeviceSupplyColorTarget,
  useColorModeController,
} from "../features/color-mode/index.ts";
import type { DataMergeController } from "../features/data-merge/index.ts";
import type { CoreLengthUnit } from "../features/inspector/index.ts";
import { formatErrorMessage, type HostToastOptions, noticeSource } from "../host/bridge.ts";
import type { PrinterSummary, RollMediaKindInput } from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { SequenceSpec, UnifiedDocument } from "../model/index.ts";
import { type AsyncGuard, createAsyncGuard } from "../shared-mono/print-configuration.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";
import { buildDeviceSupplyColorTarget } from "./unified-device-context.ts";
import type { UnifiedHostController, UnifiedHostSnapshot } from "./unified-host-controller.ts";
import {
  applyPristineDevicePaperToStore,
  isPristineBlankUnifiedDoc,
} from "./unified-paper-sync-helpers.ts";
import type { UnifiedPrintDialogSlotContext } from "./unified-print-slot.ts";
import type { UnifiedPrintStateHandle } from "./use-unified-print-state.ts";

export interface UseUnifiedDeviceActionsParams {
  readonly store: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly hostState: UnifiedHostSnapshot;
  readonly doc: UnifiedDocument;
  readonly documentName: string;
  readonly unit: CoreLengthUnit;
  readonly selectedPrinter: PrinterSummary | null;
  readonly activeDeviceTarget: DeviceSupplyColorTarget | null;
  readonly colorModeController: ReturnType<typeof useColorModeController>;
  readonly dataMerge: DataMergeController;
  readonly sequence: SequenceSpec;
  readonly autoRowLength: boolean;
  readonly printState: UnifiedPrintStateHandle;
  readonly exportServices: UnifiedPrintDialogSlotContext["exportServices"];
  readonly printDialogOpen: boolean;
  readonly setPrintDialogOpen: (open: boolean) => void;
  readonly onSyncPaperFromDevice?: () => void;
  readonly handleFitCanvas: () => void;
  readonly reportNotify: (
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: HostToastOptions,
  ) => void;
  readonly reportError: (message: string, options?: HostToastOptions) => void;
}

export function useUnifiedDeviceActions({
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
  printDialogOpen,
  setPrintDialogOpen,
  onSyncPaperFromDevice,
  handleFitCanvas,
  reportNotify,
  reportError,
}: UseUnifiedDeviceActionsParams) {
  const asyncGuardRef = useRef<AsyncGuard | null>(null);
  if (!asyncGuardRef.current) {
    asyncGuardRef.current = createAsyncGuard();
  }
  useEffect(() => {
    asyncGuardRef.current?.markMounted();
    return () => {
      asyncGuardRef.current?.markUnmounted();
    };
  }, []);

  const handleSelectPrinter = useCallback(
    async (printerId: string | null) => {
      const isCurrentSelect = asyncGuardRef.current?.begin("select") ?? (() => true);
      if (!printerId) {
        await controller.selectPrinter(null);
        return;
      }
      const nextPrinter = hostState.printers.find((p) => p.id === printerId) ?? null;
      const previewTarget = buildDeviceSupplyColorTarget(nextPrinter, null, null);
      const isEmptyPristine = isPristineBlankUnifiedDoc(store, hostState.activeTemplate !== null);

      // Set when the user dismisses the downgrade prompt: the device is still selected and the
      // document keeps its colour mode, so the same question must not be asked a second time.
      let downgradeDeclined = false;
      const commitSelection = () => {
        if (!isCurrentSelect()) return;
        void controller.selectPrinter(printerId).then(({ printer, capabilities, media }) => {
          if (!isCurrentSelect() || !printer) return;
          const liveTarget = buildDeviceSupplyColorTarget(printer, capabilities, media);
          if (isEmptyPristine) {
            const synced = applyPristineDevicePaperToStore({
              store,
              printer,
              capabilities,
              media,
              colorTarget: liveTarget,
              tracker: controller.paperLengthTracker,
            });
            if (synced) handleFitCanvas();
          } else if (liveTarget && !downgradeDeclined) {
            colorModeController.requestDeviceOrSupplyChange(liveTarget, { trigger: "supply" });
          }
        });
      };

      colorModeController.requestDeviceOrSupplyChange(previewTarget, {
        trigger: "device",
        autoUpgrade: isEmptyPristine,
        onCommitTarget: commitSelection,
        onCancelTarget: () => {
          downgradeDeclined = true;
        },
      });
    },
    [
      controller,
      hostState.printers,
      hostState.activeTemplate,
      store,
      colorModeController,
      handleFitCanvas,
    ],
  );

  const handleConfirmRollMediaKind = useCallback(
    async (printerId: string, kind: RollMediaKindInput) => {
      const isCurrentRoll = asyncGuardRef.current?.begin(`rollKind:${printerId}`) ?? (() => true);
      try {
        const wasPristine = isPristineBlankUnifiedDoc(store, hostState.activeTemplate !== null);
        const updated = await controller.confirmRollMediaKind(printerId, kind);
        if (!isCurrentRoll() || !updated) return null;
        const latest = controller.getState();
        const printer = latest.printers.find((p) => p.id === printerId) ?? updated;
        if (wasPristine) {
          handleFitCanvas();
        } else {
          const target = buildDeviceSupplyColorTarget(
            printer,
            latest.capabilities,
            latest.printerMedia,
          );
          if (target)
            colorModeController.requestDeviceOrSupplyChange(target, { trigger: "supply" });
        }
        return printer;
      } catch (err) {
        if (!isCurrentRoll()) return null;
        reportError(formatErrorMessage(err, t("host.error.requestFailed")), {
          source: noticeSource("roll-kind", printerId),
        });
        return null;
      }
    },
    [
      controller,
      hostState.activeTemplate,
      store,
      colorModeController,
      handleFitCanvas,
      reportError,
    ],
  );

  // Inside UnifiedPrintDialog, selecting a printer syncs selection directly without firing
  // the top-bar `device` downgrade dialog so the print dialog can display its downgrade
  // banner and drive the confirm-then-auto-submit flow via `onRequestColorDowngrade`.
  const handleSelectPrinterInPrintDialog = useCallback(
    async (printerId: string | null) => {
      const isCurrentSelect = asyncGuardRef.current?.begin("select") ?? (() => true);
      const wasPristine = isPristineBlankUnifiedDoc(store, hostState.activeTemplate !== null);
      const { printer, capabilities, media } = await controller.selectPrinter(printerId);
      if (!isCurrentSelect() || !printer) return;
      if (wasPristine) {
        const liveTarget = buildDeviceSupplyColorTarget(printer, capabilities, media);
        const synced = applyPristineDevicePaperToStore({
          store,
          printer,
          capabilities,
          media,
          colorTarget: liveTarget,
          tracker: controller.paperLengthTracker,
        });
        if (synced) handleFitCanvas();
      }
    },
    [controller, hostState.activeTemplate, store, handleFitCanvas],
  );

  const handleRecoveryDone = useCallback(() => {
    controller.clearPendingRecovery();
    setPrintDialogOpen(false);
    controller.bridge.onSubmitted("");
  }, [controller, setPrintDialogOpen]);

  const printSlotContext = useMemo<UnifiedPrintDialogSlotContext>(
    () => ({
      open: printDialogOpen,
      onClose: () => setPrintDialogOpen(false),
      store,
      document: doc,
      documentName,
      unit,
      apiClient: controller.apiClient,
      eventBus: controller.eventBus,
      printers: hostState.printers,
      selectedPrinter,
      selectedPrinterId: hostState.selectedPrinterId,
      capabilities: hostState.capabilities,
      printerMedia: hostState.printerMedia,
      activeDeviceTarget,
      onSelectPrinter: handleSelectPrinterInPrintDialog,
      onSyncPrinters: (printerId, options) => controller.syncPrinters(printerId, options),
      onConfirmRollMediaKind: handleConfirmRollMediaKind,
      onSyncPaperFromDevice,
      dataMerge,
      sequence,
      autoRowLength,
      printDraft: printState.printDraft,
      onPrintDraftChange: printState.replacePrintDraftFromDialog,
      tiling: printState.tiling,
      onTilingChange: printState.setTiling,
      pendingRecovery: hostState.pendingRecovery,
      onClearRecovery: () => controller.clearPendingRecovery(),
      onRecoveryDone: handleRecoveryDone,
      onPendingPrintChange: (pending) => controller.setHasPendingPrint(pending),
      exportServices,
      colorModeController,
      activeTemplate: hostState.activeTemplate,
      draftId: hostState.draft.draftId,
      defaultStrategy: controller.getDefaultStrategy(),
      onSubmitted: (jobId) => controller.bridge.onSubmitted(jobId),
      onNotify: reportNotify,
      onError: reportError,
    }),
    [
      printDialogOpen,
      setPrintDialogOpen,
      store,
      doc,
      documentName,
      unit,
      controller,
      hostState.printers,
      hostState.selectedPrinterId,
      hostState.capabilities,
      hostState.printerMedia,
      hostState.activeTemplate,
      hostState.draft.draftId,
      hostState.pendingRecovery,
      selectedPrinter,
      activeDeviceTarget,
      handleSelectPrinterInPrintDialog,
      handleConfirmRollMediaKind,
      onSyncPaperFromDevice,
      handleRecoveryDone,
      dataMerge,
      sequence,
      autoRowLength,
      printState.printDraft,
      printState.replacePrintDraftFromDialog,
      printState.tiling,
      printState.setTiling,
      exportServices,
      colorModeController,
      reportNotify,
      reportError,
    ],
  );

  return {
    handleSelectPrinter,
    handleConfirmRollMediaKind,
    printSlotContext,
  };
}
