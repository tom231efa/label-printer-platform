import { type SetStateAction, useCallback, useState } from "react";
import { getUnifiedTemplateMeta, type UnifiedFrameScope } from "../assets/unified-catalog.ts";
import type { ColorModeController, DeviceSupplyColorTarget } from "../features/color-mode/index.ts";
import type { DataMergeController } from "../features/data-merge/index.ts";
import type { LayoutApplyResult } from "../features/layouts/index.ts";
import type {
  AssetLibraryTabId,
  DraftRestoredInfo,
  ImportedLabelInfo,
  LibraryColorModeTransitionRequest,
  TemplateLoadedInfo,
} from "../features/library/index.ts";
import { formatErrorMessage, type HostToastOptions, noticeSource } from "../host/bridge.ts";
import type {
  EditorKind,
  UnifiedDraftListItem,
  UnifiedTemplateListItem,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { UnifiedModalVisibilityState } from "./UnifiedEditorModals.tsx";
import type { UnifiedHostController } from "./unified-host-controller.ts";

export const INITIAL_UNIFIED_MODALS: UnifiedModalVisibilityState = {
  templatesOpen: false,
  draftsOpen: false,
  importOpen: false,
  importInitialFile: null,
  exportOpen: false,
  exportInitialFormat: "png",
  sequenceOpen: false,
  sequenceInitialTab: "sequence",
  sequenceBarcodeTargetId: null,
  sequenceBarcodeSelection: null,
  layoutWizardOpen: false,
  layoutWizardCategory: "all",
  tableWizardOpen: false,
  tableWizardMode: "auto",
  tableWizardTableId: null,
  fontManagerOpen: false,
  cropTarget: null,
  barcodeDecodeOpen: false,
  screenCaptureOpen: false,
  userDefaultsOpen: false,
  tilingOpen: false,
  saveAsOpen: false,
  saveAsBusy: false,
};

export interface UseUnifiedModalsParams {
  readonly controller: UnifiedHostController;
  readonly colorModeController: ColorModeController;
  readonly dataMerge: DataMergeController;
  readonly activeDeviceTarget: DeviceSupplyColorTarget | null;
  readonly loadedWidthMm?: number | null;
  readonly onMatchBuiltinTemplatePaper?: () => void;
  readonly onFitCanvas: () => void;
  readonly onSetAutoRowLength: (enabled: boolean) => void;
  readonly onNotify: (
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: HostToastOptions,
  ) => void;
  readonly onError: (message: string, options?: HostToastOptions) => void;
}

export function useUnifiedModals({
  controller,
  colorModeController,
  dataMerge,
  activeDeviceTarget,
  loadedWidthMm = null,
  onMatchBuiltinTemplatePaper,
  onFitCanvas,
  onSetAutoRowLength,
  onNotify,
  onError,
}: UseUnifiedModalsParams) {
  const [modals, setModalsRaw] = useState<UnifiedModalVisibilityState>(INITIAL_UNIFIED_MODALS);
  const setModals = useCallback((updater: SetStateAction<UnifiedModalVisibilityState>) => {
    // Capture trigger focus synchronously before RibbonButton returns focus to canvas or lazy chunk loads.
    const active =
      typeof document !== "undefined" && document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    setModalsRaw((prev) => {
      const next = typeof updater === "function" ? updater(prev) : updater;
      const trackFocus = (
        wasOpen: boolean,
        isOpen: boolean,
        nextFocus: HTMLElement | null | undefined,
        prevFocus: HTMLElement | null | undefined,
      ): HTMLElement | null =>
        !wasOpen && isOpen ? active : isOpen ? (nextFocus ?? prevFocus ?? null) : null;

      const templatesReturnFocus = trackFocus(
        prev.templatesOpen,
        next.templatesOpen,
        next.templatesReturnFocus,
        prev.templatesReturnFocus,
      );
      const draftsReturnFocus = trackFocus(
        prev.draftsOpen,
        next.draftsOpen,
        next.draftsReturnFocus,
        prev.draftsReturnFocus,
      );
      const importReturnFocus = trackFocus(
        prev.importOpen,
        next.importOpen,
        next.importReturnFocus,
        prev.importReturnFocus,
      );
      const sequenceReturnFocus = trackFocus(
        prev.sequenceOpen,
        next.sequenceOpen,
        next.sequenceReturnFocus,
        prev.sequenceReturnFocus,
      );
      const layoutWizardReturnFocus = trackFocus(
        prev.layoutWizardOpen,
        next.layoutWizardOpen,
        next.layoutWizardReturnFocus,
        prev.layoutWizardReturnFocus,
      );
      const tableWizardReturnFocus = trackFocus(
        prev.tableWizardOpen,
        next.tableWizardOpen,
        next.tableWizardReturnFocus,
        prev.tableWizardReturnFocus,
      );
      const saveAsReturnFocus = trackFocus(
        prev.saveAsOpen,
        next.saveAsOpen,
        next.saveAsReturnFocus,
        prev.saveAsReturnFocus,
      );
      const tilingReturnFocus = trackFocus(
        prev.tilingOpen,
        next.tilingOpen,
        next.tilingReturnFocus,
        prev.tilingReturnFocus,
      );

      if (
        templatesReturnFocus === (next.templatesReturnFocus ?? null) &&
        draftsReturnFocus === (next.draftsReturnFocus ?? null) &&
        importReturnFocus === (next.importReturnFocus ?? null) &&
        sequenceReturnFocus === (next.sequenceReturnFocus ?? null) &&
        layoutWizardReturnFocus === (next.layoutWizardReturnFocus ?? null) &&
        tableWizardReturnFocus === (next.tableWizardReturnFocus ?? null) &&
        saveAsReturnFocus === (next.saveAsReturnFocus ?? null) &&
        tilingReturnFocus === (next.tilingReturnFocus ?? null)
      ) {
        return next;
      }
      return {
        ...next,
        templatesReturnFocus,
        draftsReturnFocus,
        importReturnFocus,
        sequenceReturnFocus,
        layoutWizardReturnFocus,
        tableWizardReturnFocus,
        saveAsReturnFocus,
        tilingReturnFocus,
      };
    });
  }, []);
  const [leftDrawerOpen, setLeftDrawerOpen] = useState(false);
  const [leftDrawerTab, setLeftDrawerTab] = useState<AssetLibraryTabId>("symbols");
  const [frameInitialScope, setFrameInitialScope] = useState<UnifiedFrameScope>("page");
  const [replaceStickerId, setReplaceStickerId] = useState<string | null>(null);
  const [replaceSymbolId, setReplaceSymbolId] = useState<string | null>(null);
  const [devicePopoverOpen, setDevicePopoverOpen] = useState(false);
  const [printDialogOpen, setPrintDialogOpen] = useState(false);

  const openAssetDrawer = useCallback(
    (
      tab: AssetLibraryTabId,
      opts?: {
        readonly frameScope?: UnifiedFrameScope;
        readonly replaceSticker?: string | null;
        readonly replaceSymbol?: string | null;
      },
    ) => {
      if (tab === "symbols") void controller.ensureSymbolLibraryLoaded();
      setLeftDrawerTab(tab);
      setFrameInitialScope(opts?.frameScope ?? "page");
      setReplaceStickerId(opts?.replaceSticker ?? null);
      setReplaceSymbolId(opts?.replaceSymbol ?? null);
      setLeftDrawerOpen(true);
    },
    [controller],
  );

  const handleOpenPrint = useCallback(() => {
    setPrintDialogOpen(true);
  }, []);

  const openImportWithFile = useCallback(
    (file?: File | null) => {
      setModals((prev) => ({
        ...prev,
        templatesOpen: false,
        importOpen: true,
        importInitialFile: file ?? null,
      }));
    },
    [setModals],
  );

  const handleSaveTemplate = useCallback(async () => {
    const target = controller.getState().activeTemplate?.id ?? "current";
    try {
      await controller.saveTemplate();
    } catch (err) {
      onError(formatErrorMessage(err, t("host.error.requestFailed")), {
        source: noticeSource("template-save", target),
      });
    }
  }, [controller, onError]);

  const handleConfirmSaveAs = useCallback(
    async (name: string) => {
      setModals((prev) => ({ ...prev, saveAsBusy: true }));
      try {
        await controller.saveTemplate({ name, saveAsCopy: true });
        setModals((prev) => ({ ...prev, saveAsOpen: false, saveAsBusy: false }));
      } catch (err) {
        setModals((prev) => ({ ...prev, saveAsBusy: false }));
        onError(formatErrorMessage(err, t("host.error.requestFailed")), {
          source: noticeSource("template-save", name || "copy"),
        });
      }
    },
    [controller, onError, setModals],
  );

  const handleLibraryColorMode = useCallback(
    (request: LibraryColorModeTransitionRequest) => {
      if (request.source === "drawer") {
        colorModeController.requestColorMode(request.targetMode);
        return;
      }
      if (request.exceedsDevice && activeDeviceTarget) {
        colorModeController.requestDeviceOrSupplyChange(activeDeviceTarget, {
          trigger: request.source,
        });
      }
    },
    [colorModeController, activeDeviceTarget],
  );

  const handleOpenUserTemplate = useCallback(
    async (item: UnifiedTemplateListItem) => (await controller.openTemplate(item.id)).document,
    [controller],
  );

  const handleDeleteUserTemplate = useCallback(
    async (item: UnifiedTemplateListItem, editorKind: EditorKind) => {
      await controller.apiClient.deleteTemplate(item.id, item.revision, editorKind);
      onNotify(t("host.toast.templateDeleted"), "ok");
    },
    [controller, onNotify],
  );

  const handleRestoreDraftItem = useCallback(
    async (item: UnifiedDraftListItem) => (await controller.restoreDraft(item.id)).document,
    [controller],
  );

  const handleDeleteDraftItem = useCallback(
    async (item: UnifiedDraftListItem, editorKind: EditorKind) => {
      await controller.draftManager.deleteDraft(item.id, item.revision, editorKind);
      onNotify(t("host.toast.draftDeleted"), "ok");
    },
    [controller, onNotify],
  );

  const handleTemplateLoaded = useCallback(
    (info: TemplateLoadedInfo) => {
      if (info.kind === "builtin") {
        controller.onExternalDocumentLoaded({ name: info.name, keepTemplate: false });
        const meta = getUnifiedTemplateMeta(info.id);
        if (
          meta &&
          meta.colorMode === "monochrome" &&
          meta.tapeWidthMm !== null &&
          loadedWidthMm !== null &&
          meta.tapeWidthMm === loadedWidthMm
        ) {
          onMatchBuiltinTemplatePaper?.();
        }
      }
      onFitCanvas();
    },
    [controller, loadedWidthMm, onMatchBuiltinTemplatePaper, onFitCanvas],
  );

  const handleDraftRestored = useCallback(
    (_info: DraftRestoredInfo) => {
      onFitCanvas();
    },
    [onFitCanvas],
  );

  const handleImportedLabel = useCallback(
    (info: ImportedLabelInfo) => {
      const baseName = info.filename.replace(/\.[^.]+$/, "");
      controller.onExternalDocumentLoaded({ name: baseName || undefined, keepTemplate: false });
      onFitCanvas();
    },
    [controller, onFitCanvas],
  );

  const handleLayoutApplied = useCallback(
    (result: LayoutApplyResult) => {
      if (result.dataset) {
        dataMerge.restoreDraftSnapshot({ dataset: result.dataset, preview_row: 0 });
      }
      onSetAutoRowLength(Boolean(result.enableAutoRowLength));
      if (result.openDataImport) dataMerge.openDialog("dataset");
      onFitCanvas();
    },
    [dataMerge, onFitCanvas, onSetAutoRowLength],
  );

  const anyModalOpen =
    modals.templatesOpen ||
    modals.draftsOpen ||
    modals.importOpen ||
    modals.exportOpen ||
    modals.sequenceOpen ||
    modals.layoutWizardOpen ||
    modals.tableWizardOpen ||
    modals.fontManagerOpen ||
    modals.cropTarget !== null ||
    modals.barcodeDecodeOpen ||
    modals.screenCaptureOpen ||
    modals.userDefaultsOpen ||
    modals.tilingOpen ||
    modals.saveAsOpen ||
    dataMerge.dialogOpen ||
    colorModeController.pendingDowngrade !== null ||
    printDialogOpen ||
    devicePopoverOpen;

  const closeTopmostModal = useCallback(() => {
    if (colorModeController.pendingDowngrade) {
      colorModeController.cancelDowngrade();
      return;
    }
    if (devicePopoverOpen) {
      setDevicePopoverOpen(false);
      return;
    }
    if (printDialogOpen) {
      setPrintDialogOpen(false);
      return;
    }
    if (dataMerge.dialogOpen) {
      dataMerge.closeDialog();
      return;
    }
    setModals(INITIAL_UNIFIED_MODALS);
  }, [colorModeController, devicePopoverOpen, printDialogOpen, dataMerge, setModals]);

  const closeAllOverlays = useCallback(() => {
    setModals(INITIAL_UNIFIED_MODALS);
    setLeftDrawerOpen(false);
    setReplaceStickerId(null);
    setReplaceSymbolId(null);
    setDevicePopoverOpen(false);
    setPrintDialogOpen(false);
    dataMerge.closeDialog();
    colorModeController.dismissDowngrade();
  }, [colorModeController, dataMerge, setModals]);

  return {
    modals,
    setModals,
    leftDrawerOpen,
    setLeftDrawerOpen,
    leftDrawerTab,
    setLeftDrawerTab,
    frameInitialScope,
    replaceStickerId,
    setReplaceStickerId,
    replaceSymbolId,
    setReplaceSymbolId,
    devicePopoverOpen,
    setDevicePopoverOpen,
    printDialogOpen,
    setPrintDialogOpen,
    anyModalOpen,
    closeTopmostModal,
    closeAllOverlays,
    openAssetDrawer,
    openImportWithFile,
    handleOpenPrint,
    handleSaveTemplate,
    handleConfirmSaveAs,
    handleLibraryColorMode,
    handleOpenUserTemplate,
    handleDeleteUserTemplate,
    handleRestoreDraftItem,
    handleDeleteDraftItem,
    handleTemplateLoaded,
    handleDraftRestored,
    handleImportedLabel,
    handleLayoutApplied,
  };
}
