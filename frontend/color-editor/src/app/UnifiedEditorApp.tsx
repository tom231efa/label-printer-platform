import {
  type ChangeEvent,
  useCallback,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import type { UnifiedCanvasObjectRenderProps } from "../canvas/guides/unified-stage-helpers.ts";
import type { CanvasRenderIssue } from "../canvas/nodes/node-render-fallback.ts";
import { UnifiedObjectNode } from "../canvas/nodes/UnifiedObjectNode.tsx";
import { UnifiedStageCanvas } from "../canvas/UnifiedStageCanvas.tsx";
import { ColorModeSwitcher, type ColorModeSwitcherHandle } from "../features/color-mode/index.ts";
import { loadDataPreviewBar } from "../features/data-merge/index.ts";
import {
  ACCEPTED_FONT_EXTENSIONS,
  type CustomFontRegistry,
  customFontRegistry,
} from "../features/fonts/index.ts";
import { computePagePaperConstraints } from "../features/inspector/index.ts";
import { UnifiedLayersPanel } from "../features/layers/index.ts";
import { loadAssetLibraryDrawer, UNIFIED_LABEL_IMPORT_ACCEPT } from "../features/library/index.ts";
import { UnifiedRibbon } from "../features/ribbon/index.ts";
import { UnifiedEditorShell } from "../features/shell/index.ts";
import { type StatusIssueInput, UnifiedStatusBar } from "../features/status-bar/index.ts";
import { formatErrorMessage, noticeSource } from "../host/bridge.ts";
import { t, translateUnifiedStoreError } from "../i18n/index.ts";
import type { MonoBarcodeSpec, SymbolLibrary } from "../shared-mono/index.ts";
import {
  getAllBarcodeBitmapMetrics,
  getBarcodeMetricsRevision,
  resolveEffectiveDocumentLayout,
  selectUnifiedCanRedo,
  selectUnifiedCanUndo,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedDocumentName,
  selectUnifiedEditingGroupId,
  selectUnifiedIsDirty,
  selectUnifiedSelectedCutLineId,
  selectUnifiedSelectedIds,
  selectUnifiedZoom,
  subscribeBarcodeMetricsRevision,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../store/index.ts";
import { NoticeBanner } from "../ui/index.ts";
import { UnifiedDevicePopover } from "./UnifiedDevicePopover.tsx";
import styles from "./UnifiedEditorApp.module.css";
import { UnifiedEditorInspectorSlot } from "./UnifiedEditorInspectorSlot.tsx";
import { UnifiedEditorModalsSlot } from "./UnifiedEditorModalsSlot.tsx";
import { UnifiedLazyChunk } from "./UnifiedLazyBoundary.tsx";
import {
  commitGuidesToStore,
  commitInlineTextToStore,
  executeCanvasContextAction,
  syncCanvasSelectionToStore,
} from "./unified-canvas-actions.ts";
import type { UnifiedHostController } from "./unified-host-controller.ts";
import {
  collectUnifiedSpecialSupplyIssues,
  resolveUnifiedCanvasShape,
} from "./unified-label-shape.ts";
import type { UnifiedPrintDialogRenderer } from "./unified-print-slot.ts";
import { useUnifiedEditorWiring } from "./use-unified-editor-wiring.ts";

export interface UnifiedEditorAppProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly fontRegistry?: CustomFontRegistry;
  /** Optional override for the P5-2 `UnifiedPrintDialog` slot; defaults to the built-in renderer. */
  readonly renderPrintDialog?: UnifiedPrintDialogRenderer;
  readonly className?: string;
}

export function UnifiedEditorApp({
  store: externalStore,
  controller,
  fontRegistry = customFontRegistry,
  renderPrintDialog,
  className,
}: UnifiedEditorAppProps) {
  const store = externalStore ?? controller.store;
  const stageRef = useRef<HTMLDivElement | null>(null);
  const sharedImportInputRef = useRef<HTMLInputElement | null>(null);
  const sharedFontUploadInputRef = useRef<HTMLInputElement | null>(null);
  const topBarColorModeRef = useRef<ColorModeSwitcherHandle | null>(null);

  const hostState = useSyncExternalStore(
    controller.subscribe,
    controller.getState,
    controller.getState,
  );

  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const documentName = useUnifiedEditorStore(selectUnifiedDocumentName, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedCutLineId = useUnifiedEditorStore(selectUnifiedSelectedCutLineId, store);
  const editingGroupId = useUnifiedEditorStore(selectUnifiedEditingGroupId, store);
  const zoom = useUnifiedEditorStore(selectUnifiedZoom, store);
  const panX = useUnifiedEditorStore((s) => s.panX, store);
  const panY = useUnifiedEditorStore((s) => s.panY, store);
  const canUndo = useUnifiedEditorStore(selectUnifiedCanUndo, store);
  const canRedo = useUnifiedEditorStore(selectUnifiedCanRedo, store);
  const isDirty = useUnifiedEditorStore(selectUnifiedIsDirty, store);
  const hasClipboard = useUnifiedEditorStore((s) => s.clipboard.objects.length > 0, store);
  const showRulers = useUnifiedEditorStore((s) => s.showRulers, store);
  const showGrid = useUnifiedEditorStore((s) => s.showGrid, store);
  const gridStepMm = useUnifiedEditorStore((s) => s.gridStepMm, store);
  const showSafeArea = useUnifiedEditorStore((s) => s.showSafeArea, store);
  const showBleed = useUnifiedEditorStore((s) => s.showBleed, store);
  const showGuides = useUnifiedEditorStore((s) => s.showGuides, store);
  const showGuideRegions = useUnifiedEditorStore((s) => s.showGuideRegions, store);
  const snapEnabled = useUnifiedEditorStore((s) => s.snapEnabled, store);
  const bicolorSimulation = useUnifiedEditorStore((s) => s.bicolorSimulation, store);

  const w = useUnifiedEditorWiring({
    store,
    controller,
    hostState,
    fontRegistry,
    stageRef,
    fontUploadInputRef: sharedFontUploadInputRef,
  });

  const assetRegistry = controller.getAssetRegistry();

  const [canvasIssuesByObject, setCanvasIssuesByObject] = useState<
    Readonly<Record<string, CanvasRenderIssue>>
  >({});
  const [canvasMediaTick, setCanvasMediaTick] = useState(0);

  const handleCanvasMediaLoaded = useCallback(() => {
    setCanvasMediaTick((n) => n + 1);
  }, []);

  const tapePreviewInputForStage = useMemo(() => {
    void canvasMediaTick;
    void w.fontLoadTick;
    void w.liveNow;
    return w.tapePreviewInput ? { ...w.tapePreviewInput } : null;
  }, [w.tapePreviewInput, canvasMediaTick, w.fontLoadTick, w.liveNow]);

  // Refresh dataContext identity when a font finishes loading or live datetime clock ticks.
  const canvasDataContextForNodes = useMemo(() => {
    void w.fontLoadTick;
    return {
      ...w.dataMerge.canvasDataContext,
      ...(w.liveNow ? { now: w.liveNow } : {}),
    };
  }, [w.dataMerge.canvasDataContext, w.fontLoadTick, w.liveNow]);

  const handleCanvasRenderIssue = useCallback(
    (objectId: string, issue: CanvasRenderIssue | null) => {
      setCanvasIssuesByObject((prev) => {
        const existing = prev[objectId];
        if (!issue) {
          if (!existing) return prev;
          const next = { ...prev };
          delete next[objectId];
          return next;
        }
        if (
          existing &&
          existing.code === issue.code &&
          existing.severity === issue.severity &&
          existing.message === issue.message &&
          existing.targetObjectId === issue.targetObjectId
        ) {
          return prev;
        }
        return { ...prev, [objectId]: issue };
      });
    },
    [],
  );

  const canvasStatusIssues = useMemo<StatusIssueInput[]>(() => {
    const presentIds = new Set(doc.objects.map((o) => o.id));
    const list: StatusIssueInput[] = [];
    for (const [objectId, issue] of Object.entries(canvasIssuesByObject)) {
      if (!presentIds.has(objectId)) continue;
      list.push({
        id: `canvas:${objectId}:${issue.code}`,
        code: issue.code,
        severity: issue.severity,
        source: "document",
        message: issue.message,
        targetObjectId: issue.targetObjectId,
      });
    }
    return list;
  }, [canvasIssuesByObject, doc.objects]);

  const canvasShape = useMemo(
    () =>
      resolveUnifiedCanvasShape({
        profile: w.activeProfile,
        adapter:
          w.editingCapabilities?.adapter ??
          hostState.capabilities?.adapter ??
          w.selectedPrinter?.adapter,
        document: doc,
      }),
    [
      w.activeProfile,
      w.editingCapabilities?.adapter,
      hostState.capabilities?.adapter,
      w.selectedPrinter?.adapter,
      doc,
    ],
  );
  const ribbonActions = useMemo(
    () => ({
      ...w.ribbonActions,
      pageConstraints: computePagePaperConstraints({
        doc,
        adapter: w.editingCapabilities?.adapter ?? w.selectedPrinter?.adapter,
        capabilities: w.editingCapabilities,
        profile: w.activeProfile,
        unit: w.unit,
      }),
    }),
    [
      w.ribbonActions,
      doc,
      w.selectedPrinter?.adapter,
      w.editingCapabilities,
      w.activeProfile,
      w.unit,
    ],
  );
  const externalStatusIssues = useMemo<StatusIssueInput[]>(
    () => [
      ...canvasStatusIssues,
      ...collectUnifiedSpecialSupplyIssues({
        document: doc,
        capabilities: hostState.capabilities,
      }),
    ],
    [canvasStatusIssues, doc, hostState.capabilities],
  );

  const barcodeMetricsTick = useSyncExternalStore(
    subscribeBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
  );

  const effectiveStageLayout = useMemo(() => {
    void w.fontLoadTick;
    void barcodeMetricsTick;
    return resolveEffectiveDocumentLayout(doc, {
      capabilities: w.editingCapabilities,
      profile: w.activeProfile,
      row: canvasDataContextForNodes.row,
      sequence: canvasDataContextForNodes.sequence,
      index: canvasDataContextForNodes.index,
      now: canvasDataContextForNodes.now,
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    });
  }, [
    doc,
    w.editingCapabilities,
    w.activeProfile,
    canvasDataContextForNodes,
    w.fontLoadTick,
    barcodeMetricsTick,
  ]);

  const effectiveStageDoc = useMemo(() => {
    if (effectiveStageLayout.effectiveDocument.canvas === doc.canvas) return doc;
    return {
      ...doc,
      canvas: effectiveStageLayout.effectiveDocument.canvas,
    };
  }, [doc, effectiveStageLayout]);

  const effectiveStageObjectsById = useMemo(() => {
    const map = new Map<string, (typeof doc.objects)[number]>();
    for (const [id, entry] of effectiveStageLayout.objectsById) {
      map.set(id, entry.effectiveObject);
    }
    return map;
  }, [effectiveStageLayout]);

  const stageCanvasSpec = useMemo(
    () => ({
      ...effectiveStageLayout.effectiveDocument.canvas,
      margins_mm: { ...effectiveStageLayout.safeArea.guide },
    }),
    [effectiveStageLayout],
  );

  const renderCanvasObjectNode = useCallback(
    (props: UnifiedCanvasObjectRenderProps) => {
      const effEntry = effectiveStageLayout.objectsById.get(props.object.id);
      return (
        <UnifiedObjectNode
          object={props.object}
          effectiveObject={effEntry?.effectiveObject}
          barcodeExceedsCanvas={effEntry?.barcodeExceedsCanvas}
          colorMode={colorMode}
          pxPerMm={props.pxPerMm}
          interactive={props.interactive}
          groups={doc.groups}
          assets={assetRegistry}
          imageCache={controller.imageCache}
          imageLoader={controller.imageLoader}
          inlineDecoder={controller.inlineDecoder}
          barcodeLoader={controller.barcodeLoader}
          barcodeTypes={hostState.barcodeTypes as unknown as MonoBarcodeSpec[]}
          symbolLibrary={hostState.symbolLibrary as unknown as SymbolLibrary | null}
          dpi={doc.canvas.dpi}
          feedDpi={w.activeProfile?.feed_dpi}
          headDpi={w.activeProfile?.head_dpi}
          canvasSpec={stageCanvasSpec}
          bicolorSimulation={bicolorSimulation}
          dataContext={canvasDataContextForNodes}
          documentObjects={doc.objects}
          tableGroups={doc.table_groups}
          onImageLoaded={handleCanvasMediaLoaded}
          onRenderIssue={handleCanvasRenderIssue}
          onSelect={props.onSelect}
          onCellSelect={(tableId, cell) => store.getState().selectTableCell(tableId, cell)}
          onDragStart={props.onDragStart}
          onDragMove={props.onDragMove}
          onDragEnd={props.onDragEnd}
          onDoubleClick={props.onDoubleClick}
          registerNodeRef={props.registerNodeRef}
        />
      );
    },
    [
      effectiveStageLayout,
      colorMode,
      doc.groups,
      doc.canvas.dpi,
      stageCanvasSpec,
      doc.objects,
      doc.table_groups,
      assetRegistry,
      controller.imageCache,
      controller.imageLoader,
      controller.inlineDecoder,
      controller.barcodeLoader,
      hostState.barcodeTypes,
      hostState.symbolLibrary,
      w.activeProfile?.feed_dpi,
      w.activeProfile?.head_dpi,
      bicolorSimulation,
      canvasDataContextForNodes,
      handleCanvasMediaLoaded,
      handleCanvasRenderIssue,
      store,
    ],
  );

  const noticeBanner = useMemo(() => {
    if (hostState.sessionExpired) {
      return (
        <NoticeBanner
          tone="warning"
          fullBleed
          role="status"
          message={t("uApp.notice.sessionExpired")}
          testId="unified-session-notice"
        />
      );
    }
    if (hostState.draft.hasLocalBackup) {
      return (
        <div className={styles.noticeBar} role="status" data-testid="unified-recovery-notice">
          <span>{t("uApp.notice.localBackup")}</span>
          <div className={styles.noticeActions}>
            <button
              type="button"
              className={`${styles.noticeBtn} ${styles.noticeBtnPrimary}`}
              data-testid="unified-recovery-restore"
              onClick={() => controller.recoverLocalBackup()}
            >
              {t("uApp.notice.restoreBackup")}
            </button>
            <button
              type="button"
              className={styles.noticeBtn}
              data-testid="unified-recovery-discard"
              onClick={() => controller.discardLocalBackup()}
            >
              {t("uApp.notice.discardBackup")}
            </button>
          </div>
        </div>
      );
    }
    return null;
  }, [hostState.sessionExpired, hostState.draft.hasLocalBackup, controller]);

  const handleSharedImportInputChange = useCallback(
    (event: ChangeEvent<HTMLInputElement>) => {
      const file = event.target.files?.[0];
      event.target.value = "";
      if (!file) return;
      w.openImportWithFile(file);
    },
    [w.openImportWithFile],
  );

  const handleTriggerImportFromTemplates = useCallback(() => {
    sharedImportInputRef.current?.click();
  }, []);

  const handleContextAction = useCallback(
    (event: Parameters<typeof executeCanvasContextAction>[0]) =>
      executeCanvasContextAction(event, {
        store,
        snippetStore: w.snippetStore,
        capabilities: w.editingCapabilities as unknown as typeof hostState.capabilities,
        profile: w.activeProfile,
        settingsMarginMm: w.editingMedia.isManual ? null : w.printDraft.margin_mm,
        onFitCanvas: w.handleFitCanvas,
        onEditTable: (tableId) =>
          w.setModals((m) => ({
            ...m,
            tableWizardOpen: true,
            tableWizardMode: "edit",
            tableWizardTableId: tableId,
          })),
        onNotify: (msg) => w.reportNotify(msg, "ok"),
        onError: w.reportError,
      }),
    [
      store,
      w.activeProfile,
      w.editingCapabilities,
      w.editingMedia.isManual,
      w.handleFitCanvas,
      w.printDraft.margin_mm,
      w.reportError,
      w.reportNotify,
      w.setModals,
      w.snippetStore,
    ],
  );

  const rootClass = [styles.appRoot, className ?? ""].filter(Boolean).join(" ");

  return (
    <div
      className={rootClass}
      data-testid="unified-editor-app"
      data-unified-editor-ready="true"
      data-host-active={String(hostState.active)}
      data-color-mode={colorMode}
      data-print-slot="ready"
    >
      <input
        ref={sharedImportInputRef}
        type="file"
        accept={UNIFIED_LABEL_IMPORT_ACCEPT}
        className={styles.hiddenInput}
        data-testid="unified-import-file-input"
        onChange={handleSharedImportInputChange}
      />
      <input
        ref={sharedFontUploadInputRef}
        type="file"
        accept={ACCEPTED_FONT_EXTENSIONS.join(",")}
        multiple
        className={styles.hiddenInput}
        data-testid="unified-font-upload-input"
        onChange={w.handleFontUploadInputChange}
      />
      <UnifiedEditorShell
        store={store}
        stageRef={stageRef}
        documentTitle={documentName}
        onDocumentTitleChange={(name) => controller.setDocumentName(name)}
        isDirty={isDirty}
        colorModeSlot={
          <ColorModeSwitcher
            size="compact"
            value={colorMode}
            deviceMaxMode={w.deviceMaxColorMode}
            controlRef={topBarColorModeRef}
            onSelectMode={w.colorModeController.requestColorMode}
          />
        }
        deviceSlot={
          <UnifiedDevicePopover
            open={w.devicePopoverOpen}
            onOpenChange={w.setDevicePopoverOpen}
            printers={hostState.printers}
            selectedPrinter={w.selectedPrinter}
            capabilities={hostState.capabilities}
            printerMedia={hostState.printerMedia}
            printableMeta={w.printableMeta}
            summary={w.topBarDevice.summary}
            status={w.topBarDevice.status}
            syncing={hostState.syncingPrinters}
            printQuickActive={w.inspectorOverride === "print"}
            onTogglePrintQuick={() => {
              w.setInspectorOverride((prev) => (prev === "print" ? null : "print"));
              w.setInspectorOpen(true);
            }}
            onSelectPrinter={(id) => {
              void w.handleSelectPrinter(id);
            }}
            onSyncPrinters={() => {
              void controller.syncPrinters();
            }}
            onManagePrinters={() => controller.navigateTo("#printers")}
            onMatchPaperFromDevice={w.handleSyncPaperFromDevice}
            onConfirmRollMediaKind={(id, kind) => {
              void w.handleConfirmRollMediaKind(id, kind);
            }}
          />
        }
        onSave={w.handleSaveTemplate}
        onPrint={w.handleOpenPrint}
        printDisabled={false}
        layersOpen={w.layersOpen}
        onLayersOpenChange={w.setLayersOpen}
        inspectorOpen={w.inspectorOpen}
        onInspectorOpenChange={w.setInspectorOpen}
        dataBarOpen={w.dataMerge.dataBarOpen}
        leftDrawerOpen={w.leftDrawerOpen}
        onLeftDrawerClose={() => {
          w.setLeftDrawerOpen(false);
          w.setReplaceStickerId(null);
          w.setReplaceSymbolId(null);
        }}
        noticeBanner={noticeBanner}
        errorMessage={w.errorBanner}
        onDismissError={() => w.setErrorBanner(null)}
        onError={w.reportError}
        slots={{
          ribbon: (
            <UnifiedRibbon
              store={store}
              actions={ribbonActions}
              activeTab={w.activeTab}
              onActiveTabChange={w.setActiveTab}
              availableFonts={w.ribbonFontOptions}
              datasetFields={w.dataMerge.fieldOptions}
              activeDatasetName={w.dataMerge.dataset?.name ?? null}
              dataBarOpen={w.dataMerge.dataBarOpen}
              labelShape={canvasShape.labelShape}
              bindGlobalShortcuts={hostState.active}
              isModalOpen={() => w.anyModalOpenRef.current}
              onCloseModal={w.closeTopmostModal}
              onError={w.reportError}
              onNotify={(msg) => w.reportNotify(msg, "info")}
            />
          ),
          layers: (
            <UnifiedLayersPanel
              store={store}
              onNotify={(msg) => w.reportNotify(msg, "info")}
              onContextAction={handleContextAction}
              onRequestAddObject={() => {
                store.getState().createAndAddObject("text", undefined, { select: true });
              }}
            />
          ),
          leftDrawer: w.leftDrawerOpen ? (
            <UnifiedLazyChunk
              loader={loadAssetLibraryDrawer}
              variant="panel"
              componentProps={{
                store,
                activeTab: w.leftDrawerTab,
                onActiveTabChange: w.setLeftDrawerTab,
                frameInitialScope: w.frameInitialScope,
                unit: w.unit,
                labelShape: canvasShape.labelShape,
                replaceStickerObjectId: w.replaceStickerId,
                replaceSymbolObjectId: w.replaceSymbolId,
                symbolLoader: controller.symbolLoader,
                symbolLibrary: hostState.symbolLibrary,
                onUploadBackgroundImage: (file) => controller.uploadImageFile(file),
                onRequestColorModeChange: w.handleLibraryColorMode,
                onAssetApplied: () => {
                  w.setReplaceStickerId(null);
                  w.setReplaceSymbolId(null);
                },
                onError: w.reportError,
              }}
            />
          ) : null,
          canvas: (
            <UnifiedStageCanvas
              document={effectiveStageDoc}
              effectiveObjectsById={effectiveStageObjectsById}
              selectedIds={selectedIds}
              selectedCutLineId={selectedCutLineId}
              editingGroupId={editingGroupId}
              onEditingGroupChange={(groupId) => {
                if (groupId) store.getState().enterGroupEdit(groupId);
                else store.getState().exitAllGroupEdits();
              }}
              viewport={{ zoom, panX, panY }}
              onViewportChange={(vp) => store.getState().setViewport(vp)}
              unit={w.unit}
              onUnitChange={w.setUnit}
              headDpi={w.activeProfile?.head_dpi}
              feedDpi={w.activeProfile?.feed_dpi}
              editingCapabilities={w.editingCapabilities}
              editingProfile={w.activeProfile}
              barcodeTypes={hostState.barcodeTypes}
              showRulers={showRulers}
              showGrid={showGrid}
              gridStepMm={gridStepMm}
              showSafeArea={showSafeArea}
              showBleed={showBleed}
              showGuides={showGuides}
              showGuideRegions={showGuideRegions}
              snapEnabled={snapEnabled}
              snapToGrid={showGrid && snapEnabled}
              tapePreview={tapePreviewInputForStage}
              labelShape={canvasShape.labelShape}
              uprightBitmap={canvasShape.uprightBitmap}
              mediaShape={canvasShape.mediaShape}
              centerHoleNoPrintMm={canvasShape.centerHoleNoPrintMm}
              assets={assetRegistry}
              imageCache={controller.imageCache}
              imageLoader={controller.imageLoader}
              renderObjectNode={renderCanvasObjectNode}
              hasClipboard={hasClipboard}
              canUndo={canUndo}
              canRedo={canRedo}
              fixedLength={w.isFixedLengthMedia}
              onSelectIds={(ids) => syncCanvasSelectionToStore(store, ids)}
              onSelectCutLine={(id) => store.getState().selectCutLine(id)}
              onUpdateCutLine={(id, patch) => {
                const res = store.getState().updateCutLine(id, patch);
                if (!res.ok) w.reportError(translateUnifiedStoreError(res.code));
              }}
              onRemoveCutLine={(id) => {
                const res = store.getState().removeCutLine(id);
                if (!res.ok) w.reportError(translateUnifiedStoreError(res.code));
              }}
              onBeginTransaction={(label) => store.getState().beginTransaction(label)}
              onCommitTransaction={() => store.getState().commitTransaction()}
              onUpdateObjects={(updates) => {
                const res = store
                  .getState()
                  .updateObjects(updates.map((u) => ({ id: u.id, patch: { ...u.patch } })));
                if (!res.ok) w.reportError(translateUnifiedStoreError(res.code));
              }}
              onCommitGuides={(guides) => commitGuidesToStore(store, guides, w.reportError)}
              onCommitInlineText={(target, nextText) =>
                commitInlineTextToStore(store, target, nextText, w.reportError)
              }
              onContextAction={handleContextAction}
              onNotify={(msg) => w.reportNotify(msg, "info")}
            />
          ),
          inspector: (
            <UnifiedEditorInspectorSlot
              store={store}
              controller={controller}
              hostState={hostState}
              doc={doc}
              wiring={w}
            />
          ),
          dataBar: w.dataMerge.dataBarOpen ? (
            <UnifiedLazyChunk
              loader={loadDataPreviewBar}
              variant="bar"
              componentProps={{
                controller: w.dataMerge,
                onClose: () => w.dataMerge.setDataBarOpen(false),
              }}
            />
          ) : null,
          statusBar: (
            <UnifiedStatusBar
              store={store}
              unit={w.unit}
              onUnitChange={w.setUnit}
              printableMeta={w.printableMeta}
              actualMarginSummary={w.actualMarginSummary}
              paperMismatch={w.paperMismatch}
              onSyncPaperFromDevice={w.handleSyncPaperFromDevice}
              draftState={hostState.draft}
              onForkDraft={() => {
                const targetId = hostState.draft.draftId ?? "current";
                void controller.forkDraft().catch((err) => {
                  w.reportError(formatErrorMessage(err, t("host.error.requestFailed")), {
                    source: noticeSource("draft-fork", targetId),
                  });
                });
              }}
              onOpenDrafts={() => w.setModals((m) => ({ ...m, draftsOpen: true }))}
              onFitCanvas={w.handleFitCanvas}
              onColorModeClick={() => topBarColorModeRef.current?.focus()}
              showBicolorToggle={colorMode === "bicolor_black_red"}
              colorCompatibilityIssue={w.colorModeController.compatibility.issue}
              onResolveColorMismatch={() => {
                const targetMode = w.colorModeController.compatibility.targetMode;
                if (targetMode) w.colorModeController.requestColorMode(targetMode);
              }}
              deviceIssues={w.deviceIssues}
              externalIssues={externalStatusIssues}
              missingFonts={w.missingFonts}
              onUploadMissingFont={w.handleUploadMissingFont}
              validationIssues={w.validationIssues}
              labelShape={canvasShape.labelShape}
              uprightBitmap={canvasShape.uprightBitmap}
              editingCapabilities={w.editingCapabilities}
              editingProfile={w.activeProfile}
              effectiveLayout={effectiveStageLayout}
              effectiveCanvas={effectiveStageLayout.effectiveDocument.canvas}
              dataContext={canvasDataContextForNodes}
              onSelectIssueTarget={(objectId) => {
                const state = store.getState();
                if ((state.document.canvas.cut_lines ?? []).some((c) => c.id === objectId)) {
                  state.selectCutLine(objectId);
                } else {
                  state.setSelectedIds([objectId]);
                }
                w.setInspectorOverride(null);
                w.setInspectorOpen(true);
              }}
            />
          ),
          modal: (
            <UnifiedEditorModalsSlot
              store={store}
              controller={controller}
              hostState={hostState}
              doc={doc}
              documentName={documentName}
              selectedIds={selectedIds}
              fontRegistry={fontRegistry}
              renderPrintDialog={renderPrintDialog}
              onOpenImportFromTemplates={handleTriggerImportFromTemplates}
              wiring={w}
            />
          ),
        }}
      />
    </div>
  );
}
