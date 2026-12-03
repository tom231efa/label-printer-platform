import { type ReactNode, useRef } from "react";
import type {
  SymbolLibraryLike,
  UnifiedLibraryPrefs,
  UnifiedSnippetStore,
  UnifiedSymbolLoader,
  UnifiedTemplateLoader,
} from "../assets/unified-catalog.ts";
import {
  loadUnifiedExportDialog,
  type UnifiedBatchPlanInput,
  type UnifiedExportFormat,
  type UnifiedExportServices,
  type UnifiedPageDataContext,
} from "../canvas/export/index.ts";
import {
  type ColorModeController,
  loadColorModeDowngradeDialog,
} from "../features/color-mode/index.ts";
import { loadUnifiedCropModal, type UnifiedCropTarget } from "../features/crop-modal/index.ts";
import { type DataMergeController, loadDataMergeDialog } from "../features/data-merge/index.ts";
import { type CustomFontRegistry, loadFontManagerDialog } from "../features/fonts/index.ts";
import {
  loadBarcodeDecodeModal,
  loadScreenCaptureModal,
  loadUserDefaultsModal,
  type UserDefaultsFontOption,
} from "../features/insert-tools/index.ts";
import type { BarcodeCatalogItem } from "../features/inspector/index.ts";
import {
  type LayoutApplyResult,
  type LayoutBarcodeTypeOption,
  type LayoutMediaContext,
  type LayoutStyleSpec,
  type LayoutWizardCategory,
  loadLayoutWizardDialog,
  loadTableWizardDialog,
} from "../features/layouts/index.ts";
import {
  type DraftRestoredInfo,
  extractTemplateMediaContext,
  type ImportedLabelInfo,
  type LibraryColorModeTransitionRequest,
  loadDraftsModal,
  loadTemplateLibraryModal,
  loadUnifiedLabelImportModal,
  type TemplateLoadedInfo,
} from "../features/library/index.ts";
import type { UnifiedTilingState } from "../features/print-dialog/index.ts";
import { loadSequenceDialog, type SequenceDialogTab } from "../features/sequence/index.ts";
import type { HostToastOptions } from "../host/bridge.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  EditorKind,
  PrinterPrintCapabilities,
  UnifiedDraftListItem,
  UnifiedTemplateListItem,
} from "../host/unified-host-types.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../model/index.ts";
import type { MarginContextLike } from "../shared-mono/editor-model.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";
import { UnifiedLazyChunk } from "./UnifiedLazyBoundary.tsx";
import type {
  UnifiedPrintDialogRenderer,
  UnifiedPrintDialogSlotContext,
} from "./unified-print-slot.ts";

const loadUnifiedTilingModal = () =>
  import("./UnifiedTilingModal.tsx").then((m) => ({ default: m.UnifiedTilingModal }));

const loadUnifiedSaveAsModal = () =>
  import("./UnifiedSaveAsModal.tsx").then((m) => ({ default: m.UnifiedSaveAsModal }));

const loadDefaultUnifiedPrintDialog = () =>
  import("./unified-print-wiring.tsx").then((m) => ({ default: m.DefaultUnifiedPrintDialog }));

export interface UnifiedModalVisibilityState {
  readonly templatesOpen: boolean;
  readonly templatesReturnFocus?: HTMLElement | null;
  readonly draftsOpen: boolean;
  readonly draftsReturnFocus?: HTMLElement | null;
  readonly importOpen: boolean;
  readonly importInitialFile: File | null;
  readonly importReturnFocus?: HTMLElement | null;
  readonly exportOpen: boolean;
  readonly exportInitialFormat: UnifiedExportFormat;
  readonly sequenceOpen: boolean;
  readonly sequenceInitialTab: SequenceDialogTab;
  readonly sequenceBarcodeTargetId: string | null;
  readonly sequenceBarcodeSelection: { readonly start: number; readonly end: number } | null;
  readonly sequenceReturnFocus?: HTMLElement | null;
  readonly layoutWizardOpen: boolean;
  readonly layoutWizardCategory: LayoutWizardCategory;
  readonly layoutWizardReturnFocus?: HTMLElement | null;
  readonly tableWizardOpen: boolean;
  readonly tableWizardMode: "auto" | "create" | "edit";
  readonly tableWizardTableId: string | null;
  readonly tableWizardReturnFocus?: HTMLElement | null;
  readonly fontManagerOpen: boolean;
  readonly cropTarget: UnifiedCropTarget | null;
  readonly barcodeDecodeOpen: boolean;
  readonly screenCaptureOpen: boolean;
  readonly userDefaultsOpen: boolean;
  readonly tilingOpen: boolean;
  readonly tilingReturnFocus?: HTMLElement | null;
  readonly saveAsOpen: boolean;
  readonly saveAsBusy: boolean;
  readonly saveAsReturnFocus?: HTMLElement | null;
}

export interface UnifiedEditorModalsProps {
  readonly store: UnifiedEditorStoreApi;
  readonly document: UnifiedDocument;
  readonly documentName: string;
  readonly selectedIds: readonly string[];
  readonly modals: UnifiedModalVisibilityState;
  readonly apiClient: UnifiedHostApiClient;
  readonly templateLoader: UnifiedTemplateLoader;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly libraryPrefs: UnifiedLibraryPrefs;
  readonly snippetStore: UnifiedSnippetStore;
  readonly fontRegistry: CustomFontRegistry;
  readonly colorModeController: ColorModeController;
  readonly dataMerge: DataMergeController;
  readonly deviceMaxColorMode: UnifiedColorMode | null;
  readonly loadedWidthMm: number | null;
  readonly printableCrossMm?: number | null;
  readonly adapter: string;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly activeProfile: PrintModeProfile | null;
  readonly marginContext: MarginContextLike | null;
  readonly mediaContext: LayoutMediaContext | null;
  readonly barcodeTypes: readonly BarcodeCatalogItem[];
  readonly labelStyles: readonly LayoutStyleSpec[];
  readonly exportServices: UnifiedExportServices;
  readonly exportPlanInput: UnifiedBatchPlanInput;
  readonly exportDataContext: UnifiedPageDataContext;
  readonly hasLocalBackup: boolean;
  readonly tiling: UnifiedTilingState;
  readonly printSlotContext: UnifiedPrintDialogSlotContext;
  readonly renderPrintDialog?: UnifiedPrintDialogRenderer;
  readonly loadImageForCrop: (assetId: string, signal?: AbortSignal) => Promise<Blob>;
  readonly onUploadTableImage: (file: File) => Promise<{
    readonly assetId: string;
    readonly naturalWidth: number;
    readonly naturalHeight: number;
  }>;
  readonly onOpenUserTemplate: (
    item: UnifiedTemplateListItem,
  ) => Promise<UnifiedDocument | null | undefined>;
  readonly onDeleteUserTemplate: (
    item: UnifiedTemplateListItem,
    editorKind: EditorKind,
  ) => Promise<void>;
  readonly onRestoreDraft: (
    item: UnifiedDraftListItem,
  ) => Promise<UnifiedDocument | null | undefined>;
  readonly onDeleteDraft: (item: UnifiedDraftListItem, editorKind: EditorKind) => Promise<void>;
  readonly onSaveCurrentDraft: () => Promise<void>;
  readonly onSaveCurrentAsTemplate: () => void | Promise<void>;
  readonly onRecoverLocalBackup: () => boolean;
  readonly onDiscardLocalBackup: () => void;
  readonly onRequestLibraryColorMode: (request: LibraryColorModeTransitionRequest) => void;
  readonly onTemplateLoaded: (info: TemplateLoadedInfo) => void;
  readonly onDraftRestored: (info: DraftRestoredInfo) => void;
  readonly onImported: (info: ImportedLabelInfo) => void;
  readonly onLayoutApplied: (result: LayoutApplyResult) => void;
  readonly onConfirmSaveAs: (name: string) => Promise<void>;
  readonly onTilingChange: (next: UnifiedTilingState) => void;
  readonly onOpenImportFromTemplates: () => void;
  readonly onCloseTemplates: () => void;
  readonly onCloseDrafts: () => void;
  readonly onCloseImport: () => void;
  readonly onCloseExport: () => void;
  readonly onCloseSequence: () => void;
  readonly onCloseLayoutWizard: () => void;
  readonly onCloseTableWizard: () => void;
  readonly onCloseFontManager: () => void;
  readonly onCloseCrop: () => void;
  readonly onCloseBarcodeDecode?: () => void;
  readonly onCloseScreenCapture?: () => void;
  readonly onCloseUserDefaults?: () => void;
  readonly onOpenCropForObject?: (objectId: string) => void;
  readonly availableFonts?: readonly UserDefaultsFontOption[];
  readonly onCloseTiling: () => void;
  readonly onCloseSaveAs: () => void;
  readonly onNotify: (message: string, options?: HostToastOptions) => void;
  readonly onError: (message: string, options?: HostToastOptions) => void;
}

export function UnifiedEditorModals({
  store,
  document: doc,
  documentName,
  selectedIds,
  modals,
  apiClient,
  templateLoader,
  symbolLoader = null,
  symbolLibrary = null,
  libraryPrefs,
  snippetStore,
  fontRegistry,
  colorModeController,
  dataMerge,
  deviceMaxColorMode,
  loadedWidthMm,
  printableCrossMm = null,
  adapter,
  capabilities,
  activeProfile,
  marginContext,
  mediaContext,
  barcodeTypes,
  labelStyles,
  exportServices,
  exportPlanInput,
  exportDataContext,
  hasLocalBackup,
  tiling,
  printSlotContext,
  renderPrintDialog,
  loadImageForCrop,
  onUploadTableImage,
  onOpenUserTemplate,
  onDeleteUserTemplate,
  onRestoreDraft,
  onDeleteDraft,
  onSaveCurrentDraft,
  onSaveCurrentAsTemplate,
  onRecoverLocalBackup,
  onDiscardLocalBackup,
  onRequestLibraryColorMode,
  onTemplateLoaded,
  onDraftRestored,
  onImported,
  onLayoutApplied,
  onConfirmSaveAs,
  onTilingChange,
  onOpenImportFromTemplates,
  onCloseTemplates,
  onCloseDrafts,
  onCloseImport,
  onCloseExport,
  onCloseSequence,
  onCloseLayoutWizard,
  onCloseTableWizard,
  onCloseFontManager,
  onCloseCrop,
  onCloseBarcodeDecode,
  onCloseScreenCapture,
  onCloseUserDefaults,
  onOpenCropForObject,
  availableFonts,
  onCloseTiling,
  onCloseSaveAs,
  onNotify,
  onError,
}: UnifiedEditorModalsProps): ReactNode {
  const prevDataMergeOpenRef = useRef(false);
  const dataMergeReturnFocusRef = useRef<HTMLElement | null>(null);
  if (dataMerge.dialogOpen && !prevDataMergeOpenRef.current) {
    dataMergeReturnFocusRef.current =
      typeof document !== "undefined" && document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
  } else if (!dataMerge.dialogOpen && prevDataMergeOpenRef.current) {
    dataMergeReturnFocusRef.current = null;
  }
  prevDataMergeOpenRef.current = dataMerge.dialogOpen;

  const activeDatasetSnapshot = dataMerge.dataset
    ? {
        id: dataMerge.dataset.id,
        revision: dataMerge.dataset.revision,
        name: dataMerge.dataset.name,
        data: dataMerge.dataset.data,
        dirty: dataMerge.dirty,
      }
    : null;

  const previewRowRecord = dataMerge.canvasDataContext.row ?? {};
  const layoutBarcodeOptions = barcodeTypes as unknown as readonly LayoutBarcodeTypeOption[];
  const templateMedia = extractTemplateMediaContext({
    mediaContext,
    marginContext,
    capabilities,
    activeProfile,
  });
  const shouldMountDefaultPrint =
    !renderPrintDialog && (printSlotContext.open || Boolean(printSlotContext.pendingRecovery));

  return (
    <>
      {colorModeController.pendingDowngrade && (
        <UnifiedLazyChunk
          loader={loadColorModeDowngradeDialog}
          variant="modal"
          onDismiss={() => colorModeController.cancelDowngrade()}
          componentProps={{
            pending: colorModeController.pendingDowngrade,
            onConvert: () => {
              colorModeController.confirmConvert();
            },
            onRemoveColorElements: () => {
              colorModeController.confirmRemoveColorElements();
            },
            onCancel: () => {
              colorModeController.cancelDowngrade();
            },
          }}
        />
      )}

      {modals.templatesOpen && (
        <UnifiedLazyChunk
          loader={loadTemplateLibraryModal}
          variant="modal"
          onDismiss={onCloseTemplates}
          componentProps={{
            open: modals.templatesOpen,
            onClose: onCloseTemplates,
            store,
            templateHost: apiClient,
            templateLoader,
            symbolLoader,
            symbolLibrary,
            libraryPrefs,
            snippetStore,
            deviceMaxColorMode,
            loadedTapeMm: loadedWidthMm,
            printableCrossMm,
            loadedMediaKind: templateMedia.loadedMediaKind,
            loadedMediaShape: templateMedia.loadedMediaShape,
            hasCenterHole: templateMedia.hasCenterHole,
            returnFocusTo: modals.templatesReturnFocus ?? null,
            onOpenUserTemplate,
            onDeleteUserTemplate,
            onSaveCurrentAsTemplate,
            onOpenImport: onOpenImportFromTemplates,
            onRequestColorModeChange: onRequestLibraryColorMode,
            onTemplateLoaded,
            onError,
            onNotice: onNotify,
          }}
        />
      )}

      {modals.draftsOpen && (
        <UnifiedLazyChunk
          loader={loadDraftsModal}
          variant="modal"
          onDismiss={onCloseDrafts}
          componentProps={{
            open: modals.draftsOpen,
            onClose: onCloseDrafts,
            store,
            draftHost: apiClient,
            deviceMaxColorMode,
            hasLocalBackup,
            returnFocusTo: modals.draftsReturnFocus ?? null,
            onRecoverLocalBackup,
            onDiscardLocalBackup,
            onRestoreDraft,
            onDeleteDraft,
            onSaveCurrentDraft,
            onRequestColorModeChange: onRequestLibraryColorMode,
            onDraftRestored,
            onError,
            onNotice: onNotify,
          }}
        />
      )}

      {modals.importOpen && (
        <UnifiedLazyChunk
          loader={loadUnifiedLabelImportModal}
          variant="modal"
          onDismiss={onCloseImport}
          componentProps={{
            open: modals.importOpen,
            onClose: onCloseImport,
            store,
            importHost: apiClient,
            symbolLoader,
            symbolLibrary,
            initialFile: modals.importInitialFile,
            deviceMaxColorMode,
            returnFocusTo: modals.importReturnFocus ?? null,
            onRequestColorModeChange: onRequestLibraryColorMode,
            onImported,
            onError,
            onNotice: onNotify,
          }}
        />
      )}

      {modals.exportOpen && (
        <UnifiedLazyChunk
          loader={loadUnifiedExportDialog}
          variant="modal"
          onDismiss={onCloseExport}
          componentProps={{
            open: modals.exportOpen,
            document: doc,
            title: documentName,
            initialFormat: modals.exportInitialFormat,
            selectedIds,
            deviceProfile: activeProfile,
            capabilities: capabilities as unknown as PrintCapabilities | null,
            planInput: exportPlanInput,
            dataContext: exportDataContext,
            services: exportServices,
            onClose: onCloseExport,
          }}
        />
      )}

      {dataMerge.dialogOpen && (
        <UnifiedLazyChunk
          loader={loadDataMergeDialog}
          variant="modal"
          onDismiss={dataMerge.closeDialog}
          componentProps={{
            controller: dataMerge,
            returnFocusTo: dataMergeReturnFocusRef.current,
          }}
        />
      )}

      {modals.sequenceOpen && (
        <UnifiedLazyChunk
          loader={loadSequenceDialog}
          variant="modal"
          onDismiss={onCloseSequence}
          componentProps={{
            open: modals.sequenceOpen,
            onClose: onCloseSequence,
            store,
            initialTab: modals.sequenceInitialTab,
            barcodeTargetId: modals.sequenceBarcodeTargetId,
            barcodeSelection: modals.sequenceBarcodeSelection,
            existingFields: dataMerge.allFields,
            previewRow: previewRowRecord,
            adapter,
            returnFocusTo: modals.sequenceReturnFocus ?? null,
            onBatchFillColumn: () => {
              onCloseSequence();
              dataMerge.openDialog("fill");
            },
            onNotice: onNotify,
            onError,
          }}
        />
      )}

      {modals.layoutWizardOpen && (
        <UnifiedLazyChunk
          loader={loadLayoutWizardDialog}
          variant="modal"
          onDismiss={onCloseLayoutWizard}
          componentProps={{
            open: modals.layoutWizardOpen,
            store,
            initialCategory: modals.layoutWizardCategory,
            styles: labelStyles.length > 0 ? labelStyles : undefined,
            barcodeTypes: layoutBarcodeOptions.length > 0 ? layoutBarcodeOptions : undefined,
            adapter,
            marginContext,
            mediaContext,
            unit: printSlotContext.unit,
            activeDataset: activeDatasetSnapshot,
            returnFocusTo: modals.layoutWizardReturnFocus ?? null,
            onClose: onCloseLayoutWizard,
            onApplied: onLayoutApplied,
            onNotify,
            onError,
          }}
        />
      )}

      {modals.tableWizardOpen && (
        <UnifiedLazyChunk
          loader={loadTableWizardDialog}
          variant="modal"
          onDismiss={onCloseTableWizard}
          componentProps={{
            open: modals.tableWizardOpen,
            store,
            mode: modals.tableWizardMode,
            tableId: modals.tableWizardTableId,
            barcodeTypes: layoutBarcodeOptions.length > 0 ? layoutBarcodeOptions : undefined,
            adapter,
            marginContext,
            unit: printSlotContext.unit,
            previewRow: previewRowRecord,
            returnFocusTo: modals.tableWizardReturnFocus ?? null,
            onUploadImage: onUploadTableImage,
            onClose: onCloseTableWizard,
            onNotify,
            onError,
          }}
        />
      )}

      {modals.fontManagerOpen && (
        <UnifiedLazyChunk
          loader={loadFontManagerDialog}
          variant="modal"
          onDismiss={onCloseFontManager}
          componentProps={{
            open: modals.fontManagerOpen,
            store,
            registry: fontRegistry,
            onClose: onCloseFontManager,
            onNotify,
            onError,
          }}
        />
      )}

      {modals.cropTarget && (
        <UnifiedLazyChunk
          loader={loadUnifiedCropModal}
          variant="modal"
          onDismiss={onCloseCrop}
          componentProps={{
            target: modals.cropTarget,
            store,
            loadImage: loadImageForCrop,
            onClose: onCloseCrop,
            onError,
          }}
        />
      )}

      {modals.barcodeDecodeOpen && onCloseBarcodeDecode && (
        <UnifiedLazyChunk
          loader={loadBarcodeDecodeModal}
          variant="modal"
          onDismiss={onCloseBarcodeDecode}
          componentProps={{
            open: modals.barcodeDecodeOpen,
            store,
            decodeBarcode: (payloadBase64, reqOpts) =>
              apiClient.decodeBarcode(payloadBase64, reqOpts),
            loadImageBlob: loadImageForCrop,
            barcodeTypes,
            selectedIds,
            onClose: onCloseBarcodeDecode,
            onNotify,
            onError,
          }}
        />
      )}

      {modals.screenCaptureOpen && onCloseScreenCapture && (
        <UnifiedLazyChunk
          loader={loadScreenCaptureModal}
          variant="modal"
          onDismiss={onCloseScreenCapture}
          componentProps={{
            open: modals.screenCaptureOpen,
            store,
            onUploadImage: onUploadTableImage,
            onOpenCropForObject: onOpenCropForObject ?? (() => {}),
            onClose: onCloseScreenCapture,
            onNotify,
            onError,
          }}
        />
      )}

      {modals.userDefaultsOpen && onCloseUserDefaults && (
        <UnifiedLazyChunk
          loader={loadUserDefaultsModal}
          variant="modal"
          onDismiss={onCloseUserDefaults}
          componentProps={{
            open: modals.userDefaultsOpen,
            store,
            unit: printSlotContext.unit,
            adapter,
            availableFonts,
            onClose: onCloseUserDefaults,
            onNotify,
          }}
        />
      )}

      {modals.tilingOpen && (
        <UnifiedLazyChunk
          loader={loadUnifiedTilingModal}
          variant="modal"
          onDismiss={onCloseTiling}
          componentProps={{
            open: modals.tilingOpen,
            document: doc,
            printer: printSlotContext.selectedPrinter,
            capabilities,
            profile: activeProfile,
            settings: printSlotContext.printDraft,
            value: tiling,
            returnFocusTo: modals.tilingReturnFocus ?? null,
            onChange: onTilingChange,
            onClose: onCloseTiling,
          }}
        />
      )}

      {modals.saveAsOpen && (
        <UnifiedLazyChunk
          loader={loadUnifiedSaveAsModal}
          variant="modal"
          onDismiss={onCloseSaveAs}
          componentProps={{
            open: modals.saveAsOpen,
            initialName: documentName,
            busy: modals.saveAsBusy,
            returnFocusTo: modals.saveAsReturnFocus ?? null,
            onConfirm: onConfirmSaveAs,
            onClose: onCloseSaveAs,
          }}
        />
      )}

      {renderPrintDialog
        ? renderPrintDialog(printSlotContext)
        : shouldMountDefaultPrint && (
            <UnifiedLazyChunk
              loader={loadDefaultUnifiedPrintDialog}
              variant="modal"
              onDismiss={() => {
                printSlotContext.onClearRecovery();
                printSlotContext.onClose();
              }}
              componentProps={{ ctx: printSlotContext }}
            />
          )}
    </>
  );
}
