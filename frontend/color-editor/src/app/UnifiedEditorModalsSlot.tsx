import type { CustomFontRegistry } from "../features/fonts/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";
import { UnifiedEditorModals } from "./UnifiedEditorModals.tsx";
import type { UnifiedHostController, UnifiedHostSnapshot } from "./unified-host-controller.ts";
import type { UnifiedPrintDialogRenderer } from "./unified-print-slot.ts";
import type { useUnifiedEditorWiring } from "./use-unified-editor-wiring.ts";

export interface UnifiedEditorModalsSlotProps {
  readonly store: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly hostState: UnifiedHostSnapshot;
  readonly doc: UnifiedDocument;
  readonly documentName: string;
  readonly selectedIds: readonly string[];
  readonly fontRegistry: CustomFontRegistry;
  readonly renderPrintDialog?: UnifiedPrintDialogRenderer;
  readonly onOpenImportFromTemplates: () => void;
  readonly wiring: ReturnType<typeof useUnifiedEditorWiring>;
}

export function UnifiedEditorModalsSlot({
  store,
  controller,
  hostState,
  doc,
  documentName,
  selectedIds,
  fontRegistry,
  renderPrintDialog,
  onOpenImportFromTemplates,
  wiring: w,
}: UnifiedEditorModalsSlotProps) {
  return (
    <UnifiedEditorModals
      store={store}
      document={doc}
      documentName={documentName}
      selectedIds={selectedIds}
      modals={w.modals}
      apiClient={controller.apiClient}
      templateLoader={controller.templateLoader}
      symbolLoader={controller.symbolLoader}
      symbolLibrary={hostState.symbolLibrary}
      libraryPrefs={w.libraryPrefs}
      snippetStore={w.snippetStore}
      fontRegistry={fontRegistry}
      colorModeController={w.colorModeController}
      dataMerge={w.dataMerge}
      deviceMaxColorMode={w.deviceMaxColorMode}
      loadedWidthMm={w.loadedWidthMm}
      printableCrossMm={w.printableCrossMm}
      adapter={w.coreDeviceContext.adapter ?? ""}
      capabilities={hostState.capabilities}
      activeProfile={w.activeProfile}
      marginContext={w.marginContext}
      mediaContext={w.mediaContext}
      barcodeTypes={hostState.barcodeTypes}
      labelStyles={hostState.labelStyles}
      exportServices={w.exportServices}
      exportPlanInput={w.exportPlanInput}
      exportDataContext={w.exportDataContext}
      hasLocalBackup={hostState.draft.hasLocalBackup}
      tiling={w.tiling}
      printSlotContext={w.printSlotContext}
      renderPrintDialog={renderPrintDialog}
      loadImageForCrop={(assetId, signal) => controller.apiClient.fetchAssetBlob(assetId, signal)}
      onUploadTableImage={(file) => controller.uploadImageFile(file)}
      onOpenUserTemplate={w.handleOpenUserTemplate}
      onDeleteUserTemplate={w.handleDeleteUserTemplate}
      onRestoreDraft={w.handleRestoreDraftItem}
      onDeleteDraft={w.handleDeleteDraftItem}
      onSaveCurrentDraft={() => controller.saveDraftNow()}
      onSaveCurrentAsTemplate={() => w.setModals((m) => ({ ...m, saveAsOpen: true }))}
      onRecoverLocalBackup={() => controller.recoverLocalBackup()}
      onDiscardLocalBackup={() => controller.discardLocalBackup()}
      onRequestLibraryColorMode={w.handleLibraryColorMode}
      onTemplateLoaded={w.handleTemplateLoaded}
      onDraftRestored={w.handleDraftRestored}
      onImported={w.handleImportedLabel}
      onLayoutApplied={w.handleLayoutApplied}
      onConfirmSaveAs={w.handleConfirmSaveAs}
      onTilingChange={w.setTiling}
      onOpenImportFromTemplates={onOpenImportFromTemplates}
      onCloseTemplates={() => w.setModals((m) => ({ ...m, templatesOpen: false }))}
      onCloseDrafts={() => w.setModals((m) => ({ ...m, draftsOpen: false }))}
      onCloseImport={() =>
        w.setModals((m) => ({ ...m, importOpen: false, importInitialFile: null }))
      }
      onCloseExport={() => w.setModals((m) => ({ ...m, exportOpen: false }))}
      onCloseSequence={() =>
        w.setModals((m) => ({
          ...m,
          sequenceOpen: false,
          sequenceBarcodeTargetId: null,
          sequenceBarcodeSelection: null,
        }))
      }
      onCloseLayoutWizard={() => w.setModals((m) => ({ ...m, layoutWizardOpen: false }))}
      onCloseTableWizard={() =>
        w.setModals((m) => ({ ...m, tableWizardOpen: false, tableWizardTableId: null }))
      }
      onCloseFontManager={() => w.setModals((m) => ({ ...m, fontManagerOpen: false }))}
      onCloseCrop={() => w.setModals((m) => ({ ...m, cropTarget: null }))}
      onCloseBarcodeDecode={() => w.setModals((m) => ({ ...m, barcodeDecodeOpen: false }))}
      onCloseScreenCapture={() => w.setModals((m) => ({ ...m, screenCaptureOpen: false }))}
      onCloseUserDefaults={() => w.setModals((m) => ({ ...m, userDefaultsOpen: false }))}
      onOpenCropForObject={(objectId) =>
        w.setModals((m) => ({ ...m, cropTarget: { kind: "object", objectId } }))
      }
      availableFonts={w.ribbonFontOptions}
      onCloseTiling={() => w.setModals((m) => ({ ...m, tilingOpen: false }))}
      onCloseSaveAs={() => w.setModals((m) => ({ ...m, saveAsOpen: false, saveAsBusy: false }))}
      onNotify={(msg, opts) => w.reportNotify(msg, "ok", opts)}
      onError={w.reportError}
    />
  );
}
