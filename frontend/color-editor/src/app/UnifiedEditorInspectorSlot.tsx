import type { UnifiedCropTarget } from "../features/crop-modal/index.ts";
import { UnifiedInspector } from "../features/inspector/index.ts";
import type { SequenceDialogTab } from "../features/sequence/index.ts";
import { translateUnifiedStoreError } from "../i18n/index.ts";
import type { UnifiedDocument } from "../model/index.ts";
import { formatDocumentMediaLabel, type UnifiedEditorStoreApi } from "../store/index.ts";
import { UnifiedLazyChunk } from "./UnifiedLazyBoundary.tsx";
import { fitObjectToPrintAreaInStore } from "./unified-canvas-actions.ts";
import type { UnifiedHostController, UnifiedHostSnapshot } from "./unified-host-controller.ts";
import type { useUnifiedEditorWiring } from "./use-unified-editor-wiring.ts";

const loadUnifiedPrintQuickPanel = () =>
  import("./UnifiedPrintQuickPanel.tsx").then((m) => ({ default: m.UnifiedPrintQuickPanel }));

export interface UnifiedEditorInspectorSlotProps {
  readonly store: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly hostState: UnifiedHostSnapshot;
  readonly doc: UnifiedDocument;
  readonly wiring: ReturnType<typeof useUnifiedEditorWiring>;
}

export function UnifiedEditorInspectorSlot({
  store,
  controller,
  hostState,
  doc,
  wiring: w,
}: UnifiedEditorInspectorSlotProps) {
  return (
    <UnifiedInspector
      store={store}
      unit={w.unit}
      onUnitChange={w.setUnit}
      overrideMode={w.inspectorOverride}
      renderPrintPanel={() => (
        <UnifiedLazyChunk
          loader={loadUnifiedPrintQuickPanel}
          variant="panel"
          componentProps={{
            doc,
            printer: w.selectedPrinter,
            capabilities: w.unifiedCapabilities,
            deviceName: w.coreDeviceContext.deviceName,
            supplySummary: w.coreDeviceContext.supplySummary,
            editedMediaLabel:
              w.editingMedia.isManual && !w.editingMedia.selectedOption?.isLoaded
                ? formatDocumentMediaLabel(doc, w.editingMedia.selectedOption?.label ?? null)
                : null,
            unit: w.unit,
            pageCount: Math.max(1, w.dataMerge.totalRecords || 1),
            draft: w.printDraft,
            onPatchDraft: w.patchPrintDraft,
            onExitPrintMode: () => w.setInspectorOverride(null),
            onOpenPrintDialog: w.handleOpenPrint,
          }}
        />
      )}
      onExitPrintMode={() => w.setInspectorOverride(null)}
      onOpenPrintDialog={w.handleOpenPrint}
      printSummary={{
        deviceName: w.coreDeviceContext.deviceName,
        supplySummary: w.coreDeviceContext.supplySummary,
        pageCount: Math.max(1, w.dataMerge.totalRecords || 1),
      }}
      deviceContext={w.coreDeviceContext}
      dataFields={w.dataMerge.allFields}
      previewRow={w.dataMerge.canvasDataContext.row}
      customFonts={w.customFontOptions}
      fontActions={w.inspectorFontActions}
      barcodeTypes={hostState.barcodeTypes}
      symbolLibrary={hostState.symbolLibrary}
      onOpenBackgroundPanel={() => w.openAssetDrawer("background")}
      onOpenPageFramePanel={() => w.openAssetDrawer("frames", { frameScope: "page" })}
      onOpenCropModal={(objectId) => {
        const cropTarget: UnifiedCropTarget = { kind: "object", objectId };
        w.setModals((m) => ({ ...m, cropTarget }));
      }}
      onUploadImage={(file) => controller.uploadImageFile(file)}
      onOpenSymbolPicker={(objectId) => w.openAssetDrawer("symbols", { replaceSymbol: objectId })}
      onOpenStickerPicker={(objectId) =>
        w.openAssetDrawer("stickers", { replaceSticker: objectId })
      }
      onOpenBarcodeSequence={(objectId, selection) =>
        w.setModals((m) => ({
          ...m,
          sequenceOpen: true,
          sequenceInitialTab: "barcode" as SequenceDialogTab,
          sequenceBarcodeTargetId: objectId,
          sequenceBarcodeSelection: selection ?? null,
        }))
      }
      onCropCellImage={(tableId, cell) => {
        const cropTarget: UnifiedCropTarget = { kind: "cell", tableId, cell };
        w.setModals((m) => ({ ...m, cropTarget }));
      }}
      onFitToPrintArea={(objectId) => {
        const res = fitObjectToPrintAreaInStore(store, objectId, {
          capabilities: w.editingCapabilities as unknown as typeof hostState.capabilities,
          profile: w.activeProfile,
          settingsMarginMm: w.editingMedia.isManual ? null : w.printDraft.margin_mm,
          previewRow: w.dataMerge.canvasDataContext.row,
          barcodeTypes: hostState.barcodeTypes,
        });
        if (!res.ok) w.reportError(translateUnifiedStoreError(res.code));
      }}
      resolveAssetUrl={controller.resolveAssetUrl}
      onSaveObjectAsDefault={w.handleSaveObjectAsDefault}
      onResetObjectDefaults={w.handleResetObjectDefaults}
      onError={w.reportError}
      onNotice={(msg) => w.reportNotify(msg, "info")}
    />
  );
}
