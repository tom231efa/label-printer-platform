import { useMemo } from "react";
import type { UnifiedExportFormat } from "../canvas/export/index.ts";
import type { DataMergeController } from "../features/data-merge/index.ts";
import type { UnifiedInspectorOverrideMode } from "../features/inspector/index.ts";
import type { LayoutWizardCategory } from "../features/layouts/index.ts";
import type { UnifiedRibbonActions } from "../features/ribbon/index.ts";
import { UNIFIED_SHELL_DEFAULT_LAYOUT } from "../features/shell/index.ts";
import { type HostToastOptions, noticeSource } from "../host/bridge.ts";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import type { UnifiedEditorStoreApi, UnifiedMediaCatalogModel } from "../store/index.ts";
import { applyAutoLengthToStore } from "./unified-canvas-actions.ts";
import type { UnifiedHostController } from "./unified-host-controller.ts";
import type { useUnifiedModals } from "./use-unified-modals.ts";

export interface UseUnifiedRibbonActionsParams {
  readonly controller: UnifiedHostController;
  readonly store: UnifiedEditorStoreApi;
  readonly modalWiring: ReturnType<typeof useUnifiedModals>;
  readonly mediaCatalog: UnifiedMediaCatalogModel;
  readonly handleSelectMedia: (optionId: string) => void;
  readonly handleSyncPaperFromDevice: () => void;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly activeProfile: PrintModeProfile | null;
  readonly settingsMarginMm: number | null;
  readonly isFixedLengthMedia: boolean;
  readonly tilingDisabledReason: string | null;
  readonly availableLayoutCategories?: readonly LayoutWizardCategory[];
  readonly dataMerge: DataMergeController;
  readonly handleFitCanvas: () => void;
  readonly setLayersOpen: (open: boolean) => void;
  readonly setInspectorOpen: (open: boolean) => void;
  readonly setInspectorOverride: (mode: UnifiedInspectorOverrideMode) => void;
  readonly reportNotify: (
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: HostToastOptions,
  ) => void;
  readonly reportError: (message: string, options?: HostToastOptions) => void;
}

export function useUnifiedRibbonActions({
  controller,
  store,
  modalWiring,
  mediaCatalog,
  handleSelectMedia,
  handleSyncPaperFromDevice,
  capabilities,
  activeProfile,
  settingsMarginMm,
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
}: UseUnifiedRibbonActionsParams): UnifiedRibbonActions {
  return useMemo<UnifiedRibbonActions>(
    () => ({
      onNewDocument: () => controller.newDocument(),
      onOpenTemplates: () => modalWiring.setModals((m) => ({ ...m, templatesOpen: true })),
      onOpenDrafts: () => modalWiring.setModals((m) => ({ ...m, draftsOpen: true })),
      onSaveTemplate: modalWiring.handleSaveTemplate,
      onSaveTemplateAs: () => modalWiring.setModals((m) => ({ ...m, saveAsOpen: true })),
      onImportFile: (file) => modalWiring.openImportWithFile(file),
      onExport: (format: UnifiedExportFormat) =>
        modalWiring.setModals((m) => ({
          ...m,
          exportOpen: true,
          exportInitialFormat: format,
        })),
      onOpenDocumentProperties: () => {
        store.getState().clearSelection();
        setInspectorOverride(null);
        setInspectorOpen(true);
      },
      onUploadImage: (file) => controller.uploadImageFile(file),
      onUploadBackgroundImage: (file) => controller.uploadImageFile(file),
      onOpenBarcodeDecode: () => modalWiring.setModals((m) => ({ ...m, barcodeDecodeOpen: true })),
      onOpenScreenCapture: () => modalWiring.setModals((m) => ({ ...m, screenCaptureOpen: true })),
      onOpenTableWizard: () =>
        modalWiring.setModals((m) => ({
          ...m,
          tableWizardOpen: true,
          tableWizardMode: "auto",
          tableWizardTableId: null,
        })),
      onOpenSymbols: () => modalWiring.openAssetDrawer("symbols"),
      onOpenStickers: () => modalWiring.openAssetDrawer("stickers"),
      mediaCatalog,
      onSelectMedia: handleSelectMedia,
      onSyncPaperFromDevice: handleSyncPaperFromDevice,
      onAutoLength: () => {
        const src = noticeSource("auto-length", "canvas");
        const res = applyAutoLengthToStore(store, {
          capabilities,
          profile: activeProfile,
          settingsMarginMm,
        });
        if (res.ok) reportNotify(t("uApp.toast.autoLengthApplied"), "ok", { source: src });
        else reportError(res.errorMessage, { source: src });
      },
      fixedLengthMedia: isFixedLengthMedia,
      tilingDisabledReason,
      availableLayoutCategories,
      onOpenLayoutWizard: (category?: LayoutWizardCategory) =>
        modalWiring.setModals((m) => ({
          ...m,
          layoutWizardOpen: true,
          layoutWizardCategory: category ?? "all",
        })),
      onOpenTilingSettings: () => {
        if (tilingDisabledReason) {
          reportNotify(tilingDisabledReason, "info", { source: noticeSource("tiling", "canvas") });
          return;
        }
        modalWiring.setModals((m) => ({ ...m, tilingOpen: true }));
      },
      onOpenDatasetManager: () => dataMerge.openDialog("dataset"),
      onOpenDataPage: () => controller.navigateTo("#data"),
      onImportDataset: () => dataMerge.openDialog("dataset"),
      onImportDatasetFile: async (file) => {
        const ok = await dataMerge.importFile(file, "replace");
        if (ok) dataMerge.setDataBarOpen(true);
      },
      onInsertFieldPlaceholder: (fieldName) => {
        dataMerge.insertField(fieldName);
      },
      onOpenSequenceDialog: () =>
        modalWiring.setModals((m) => ({
          ...m,
          sequenceOpen: true,
          sequenceInitialTab: "sequence",
          sequenceBarcodeTargetId: null,
          sequenceBarcodeSelection: null,
        })),
      onOpenDataFilter: () => dataMerge.openDialog("filter"),
      onToggleDataBar: () => dataMerge.toggleDataBar(),
      onFitCanvas: handleFitCanvas,
      onResetLayout: () => {
        setLayersOpen(UNIFIED_SHELL_DEFAULT_LAYOUT.layersOpen);
        setInspectorOpen(UNIFIED_SHELL_DEFAULT_LAYOUT.inspectorOpen);
        setInspectorOverride(null);
        modalWiring.setLeftDrawerOpen(false);
        dataMerge.setDataBarOpen(false);
        handleFitCanvas();
        reportNotify(t("uApp.toast.layoutReset"), "info", {
          source: noticeSource("layout-reset", "workspace"),
        });
      },
      onOpenFontManager: () => modalWiring.setModals((m) => ({ ...m, fontManagerOpen: true })),
      onOpenUserDefaults: () => modalWiring.setModals((m) => ({ ...m, userDefaultsOpen: true })),
      onOpenPrint: modalWiring.handleOpenPrint,
    }),
    [
      controller,
      store,
      modalWiring,
      mediaCatalog,
      handleSelectMedia,
      handleSyncPaperFromDevice,
      capabilities,
      activeProfile,
      settingsMarginMm,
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
    ],
  );
}
