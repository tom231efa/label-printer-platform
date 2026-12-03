import type Konva from "konva";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Stage } from "react-konva";
import { t } from "../i18n/index.ts";
import {
  type BarcodeSymbologyLike,
  type GuideLineSpec,
  isEffectivelyVisible,
  type LabelShape,
  type ManualCutLineItem,
  type UnifiedDocument,
  type UnifiedObject,
} from "../model/index.ts";
import { parseHexRgb, rgbLuminance } from "../shared-mono/editor-overlay-palette.ts";
import type { LengthUnit } from "../shared-mono/editor-page.ts";
import type { TapePreviewState } from "../shared-mono/editor-tape-preview.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { computeRotatedBoxBoundsMm, resolveUnifiedSafeAreaBoxMm } from "../store/index.ts";
import { LP_FONTS_CHANGED_EVENT } from "../store/unified-text-sizing.ts";
import { type CanvasAssetRegistry, EMPTY_ASSET_REGISTRY } from "./asset-registry.ts";
import { CanvasContextMenu, type CanvasContextMenuActionEvent } from "./context-menu/index.ts";
import { DEFAULT_SCREEN_PX_PER_MM, mmToStagePx } from "./coordinates.ts";
import { getEditingGroupBreadcrumb, getGroupBoundingBoxMm } from "./guides/group-editing.ts";
import {
  getUnifiedOverlayPalette,
  resolveUnifiedTapePreview,
  type TapePreviewInput,
} from "./guides/tape-preview.ts";
import { UnifiedCutLinesLayer } from "./guides/UnifiedCutLinesLayer.tsx";
import { UnifiedGuidesLayer } from "./guides/UnifiedGuidesLayer.tsx";
import { resolveCanvasEffectiveLabelShape } from "./guides/UnifiedLabelShapeGuides.tsx";
import { UnifiedSelectionLayer } from "./guides/UnifiedSelectionLayer.tsx";
import { UnifiedStageContentLayers } from "./guides/UnifiedStageContentLayers.tsx";
import { UnifiedStageHud } from "./guides/UnifiedStageHud.tsx";
import {
  computeUnifiedFitViewport,
  getUnifiedEffectiveBleedMm,
  type UnifiedCanvasObjectRenderProps,
  type UnifiedObjectBatchUpdate,
  type UnifiedViewport,
} from "./guides/unified-stage-helpers.ts";
import { useStageContextMenu } from "./guides/use-stage-context-menu.ts";
import { useTapePreviewCanvas } from "./guides/use-tape-preview-canvas.ts";
import { useUnifiedStageInteractions } from "./guides/use-unified-stage-interactions.ts";
import { type AssetImageLoader, ImageCache } from "./image-cache.ts";
import {
  InlineTextOverlay,
  resolveUnifiedInlineTargetByObjectId,
  resolveUnifiedInlineTargetForSelection,
  type UnifiedInlineTextTarget,
} from "./inline-text/index.ts";
import {
  type GuideDragPreview,
  UNIFIED_RULER_THICKNESS_PX,
  UnifiedRulers,
} from "./rulers/index.ts";
import styles from "./UnifiedStageCanvas.module.css";
import { useAssetImage } from "./use-asset-image.ts";

export type {
  UnifiedCanvasObjectRenderProps,
  UnifiedObjectBatchUpdate,
  UnifiedObjectTransformPatch,
  UnifiedViewport,
} from "./guides/unified-stage-helpers.ts";

export interface UnifiedStageCanvasProps {
  readonly document: UnifiedDocument;
  readonly effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>;
  readonly selectedIds: readonly string[];
  readonly selectedCutLineId?: string | null;
  readonly editingGroupId?: string | null;
  readonly onEditingGroupChange?: (groupId: string | null) => void;
  readonly viewport?: UnifiedViewport;
  readonly onViewportChange?: (viewport: UnifiedViewport) => void;
  readonly unit?: LengthUnit;
  readonly onUnitChange?: (unit: LengthUnit) => void;
  readonly pxPerMm?: number;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly editingCapabilities?: PrintCapabilities | null;
  readonly editingProfile?: PrintModeProfile | null;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly width?: number;
  readonly height?: number;
  readonly autoFitOnMount?: boolean;
  readonly showRulers?: boolean;
  readonly showGrid?: boolean;
  readonly gridStepMm?: number;
  readonly showSafeArea?: boolean;
  readonly showBleed?: boolean;
  readonly showGuides?: boolean;
  readonly showGuideRegions?: boolean;
  readonly snapEnabled?: boolean;
  readonly snapToGrid?: boolean;
  readonly tapePreview?: TapePreviewInput | TapePreviewState | null;
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly mediaShape?: "rect" | "round";
  readonly centerHoleNoPrintMm?: number | null;
  readonly assets?: CanvasAssetRegistry;
  readonly imageCache?: ImageCache;
  readonly imageLoader?: AssetImageLoader;
  readonly renderObjectNode?: (props: UnifiedCanvasObjectRenderProps) => ReactNode;
  readonly simulationOverlayCanvas?: HTMLCanvasElement | null;
  readonly hasClipboard?: boolean;
  readonly canUndo?: boolean;
  readonly canRedo?: boolean;
  readonly fixedLength?: boolean;
  readonly className?: string;
  readonly onSelectIds?: (ids: readonly string[]) => void;
  readonly onSelectCutLine?: (id: string | null) => void;
  readonly onUpdateCutLine?: (id: string, patch: Partial<Omit<ManualCutLineItem, "id">>) => void;
  readonly onRemoveCutLine?: (id: string) => void;
  readonly onBeginTransaction?: (label: string) => void;
  readonly onCommitTransaction?: () => void;
  readonly onUpdateObjects?: (updates: readonly UnifiedObjectBatchUpdate[]) => void;
  readonly onCommitGuides?: (guides: readonly GuideLineSpec[]) => void;
  readonly onCommitInlineText?: (target: UnifiedInlineTextTarget, nextText: string) => void;
  readonly onContextAction?: (event: CanvasContextMenuActionEvent) => void;
  readonly onNotify?: (message: string) => void;
}

export function UnifiedStageCanvas({
  document: doc,
  effectiveObjectsById,
  selectedIds,
  selectedCutLineId = null,
  editingGroupId: controlledEditingGroupId,
  onEditingGroupChange: controlledOnEditingGroupChange,
  viewport: controlledViewport,
  onViewportChange: controlledOnViewportChange,
  unit: controlledUnit,
  onUnitChange: controlledOnUnitChange,
  pxPerMm = DEFAULT_SCREEN_PX_PER_MM,
  headDpi,
  feedDpi,
  editingCapabilities = null,
  editingProfile = null,
  barcodeTypes,
  width: fixedWidth,
  height: fixedHeight,
  autoFitOnMount = true,
  showRulers = true,
  showGrid = false,
  gridStepMm = 5,
  showSafeArea = true,
  showBleed = true,
  showGuides = true,
  showGuideRegions = true,
  snapEnabled = true,
  snapToGrid = false,
  tapePreview: tapePreviewInput = null,
  labelShape,
  uprightBitmap = false,
  mediaShape,
  centerHoleNoPrintMm = null,
  assets = EMPTY_ASSET_REGISTRY,
  imageCache: externalCache,
  imageLoader,
  renderObjectNode,
  simulationOverlayCanvas = null,
  hasClipboard = false,
  canUndo = false,
  canRedo = false,
  fixedLength = false,
  className,
  onSelectIds,
  onSelectCutLine,
  onUpdateCutLine,
  onRemoveCutLine,
  onBeginTransaction,
  onCommitTransaction,
  onUpdateObjects,
  onCommitGuides,
  onCommitInlineText,
  onContextAction,
  onNotify,
}: UnifiedStageCanvasProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const contentLayerRef = useRef<Konva.Layer | null>(null);
  const nodeMapRef = useRef<Map<string, Konva.Group>>(new Map());
  const lastFittedKeyRef = useRef<string | null>(null);

  const [measured, setMeasured] = useState({
    width: fixedWidth ?? 640,
    height: fixedHeight ?? 400,
  });
  const [internalViewport, setInternalViewport] = useState<UnifiedViewport>({
    zoom: 1,
    panX: 48,
    panY: 48,
  });
  const [internalEditingGroupId, setInternalEditingGroupId] = useState<string | null>(null);
  const [internalUnit, setInternalUnit] = useState<LengthUnit>("mm");
  const [previewGuide, setPreviewGuide] = useState<GuideDragPreview | null>(null);
  const [inlineTarget, setInlineTarget] = useState<UnifiedInlineTextTarget | null>(null);
  const [tapeTick, setTapeTick] = useState(0);

  const viewport = controlledViewport ?? internalViewport;
  const setViewport = useCallback(
    (next: UnifiedViewport) => {
      if (controlledOnViewportChange) controlledOnViewportChange(next);
      else setInternalViewport(next);
    },
    [controlledOnViewportChange],
  );

  const editingGroupId =
    controlledEditingGroupId !== undefined ? controlledEditingGroupId : internalEditingGroupId;
  const setEditingGroupId = useCallback(
    (next: string | null) => {
      if (controlledOnEditingGroupChange) controlledOnEditingGroupChange(next);
      else setInternalEditingGroupId(next);
    },
    [controlledOnEditingGroupChange],
  );

  const unit = controlledUnit ?? internalUnit;
  const toggleUnit = useCallback(() => {
    const next: LengthUnit = unit === "mm" ? "in" : "mm";
    if (controlledOnUnitChange) controlledOnUnitChange(next);
    else setInternalUnit(next);
  }, [controlledOnUnitChange, unit]);

  const stageWidth = fixedWidth ?? measured.width;
  const stageHeight = fixedHeight ?? measured.height;

  const imageCache = useMemo(() => externalCache ?? new ImageCache(), [externalCache]);
  useEffect(() => {
    if (externalCache) return;
    return () => imageCache.clear();
  }, [externalCache, imageCache]);

  const bgAssetId = doc.background.kind === "image" ? doc.background.asset_id : null;
  const { entry: bgEntry } = useAssetImage(bgAssetId, imageCache, imageLoader);

  useEffect(() => {
    if (fixedWidth !== undefined && fixedHeight !== undefined) return;
    const el = containerRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const update = () => {
      const w = el.clientWidth > 0 ? el.clientWidth : 640;
      const h = el.clientHeight > 0 ? el.clientHeight : 400;
      setMeasured((prev) =>
        prev.width === w && prev.height === h ? prev : { width: w, height: h },
      );
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [fixedHeight, fixedWidth]);

  const fitViewport = useCallback(() => {
    setViewport(
      computeUnifiedFitViewport({
        doc,
        containerWidth: stageWidth,
        containerHeight: stageHeight,
        pxPerMm,
        rulerThicknessPx: showRulers ? UNIFIED_RULER_THICKNESS_PX : 0,
      }),
    );
  }, [doc, pxPerMm, setViewport, showRulers, stageHeight, stageWidth]);

  const geometryKey = `${doc.color_mode}:${String(doc.canvas.width_mm)}:${String(doc.canvas.height_mm)}:${doc.canvas.orientation}`;
  useEffect(() => {
    if (!autoFitOnMount || stageWidth <= 0 || stageHeight <= 0) return;
    if (lastFittedKeyRef.current === geometryKey) return;
    lastFittedKeyRef.current = geometryKey;
    fitViewport();
  }, [autoFitOnMount, fitViewport, geometryKey, stageHeight, stageWidth]);

  useEffect(() => {
    if (editingGroupId !== null && !doc.groups.some((g) => g.id === editingGroupId)) {
      setEditingGroupId(null);
    }
  }, [doc.groups, editingGroupId, setEditingGroupId]);

  const bleedMm = useMemo(() => getUnifiedEffectiveBleedMm(doc), [doc]);
  const tapePreview = useMemo(
    () => resolveUnifiedTapePreview(tapePreviewInput, doc.color_mode),
    [doc.color_mode, tapePreviewInput],
  );
  const palette = useMemo(
    () => getUnifiedOverlayPalette(doc.color_mode === "monochrome" ? tapePreview : null),
    [doc.color_mode, tapePreview],
  );
  const isDarkCanvasSurface = useMemo(() => {
    if (doc.color_mode === "monochrome") return tapePreview.darkSurface;
    if (doc.background.kind === "color") {
      const rgb = parseHexRgb(doc.background.color);
      return rgb !== null && rgbLuminance(rgb) < 0.35;
    }
    return false;
  }, [doc.background, doc.color_mode, tapePreview.darkSurface]);
  const effectiveLabelShape = useMemo(
    () =>
      resolveCanvasEffectiveLabelShape({
        labelShape,
        mediaShape,
        centerHoleNoPrintMm,
        documentLabelShape: doc.canvas.label_shape,
      }),
    [centerHoleNoPrintMm, doc.canvas.label_shape, labelShape, mediaShape],
  );

  const canvasWpx = mmToStagePx(doc.canvas.width_mm, pxPerMm);
  const canvasHpx = mmToStagePx(doc.canvas.height_mm, pxPerMm);
  const tintedCanvas = useTapePreviewCanvas({
    document: doc,
    tapePreview,
    contentLayerRef,
    canvasWpx,
    canvasHpx,
    viewport,
    tick: tapeTick,
  });

  const closeContextMenuRef = useRef<() => void>(() => {});
  const openInlineByObjectId = useCallback(
    (objectId: string) => {
      const res = resolveUnifiedInlineTargetByObjectId(doc, objectId);
      if (!res) return;
      if (res.kind === "locked") {
        onNotify?.(t(res.reasonKey));
        return;
      }
      closeContextMenuRef.current();
      setInlineTarget(res);
    },
    [doc, onNotify],
  );

  const openInlineForSelection = useCallback(() => {
    const res = resolveUnifiedInlineTargetForSelection(doc, selectedIds);
    if (!res) return;
    if (res.kind === "locked") {
      onNotify?.(t(res.reasonKey));
      return;
    }
    closeContextMenuRef.current();
    setInlineTarget(res);
  }, [doc, onNotify, selectedIds]);

  const {
    contextMenu,
    closeContextMenu,
    handleContextMenu,
    contextMenuEntries,
    handleContextMenuSelect,
  } = useStageContextMenu({
    containerRef,
    nodeMapRef,
    document: doc,
    effectiveObjectsById,
    selectedIds,
    editingGroupId,
    viewport,
    pxPerMm,
    hasClipboard,
    canUndo,
    canRedo,
    fixedLength,
    onSelectIds,
    setEditingGroupId,
    openInlineByObjectId,
    fitViewport,
    onContextAction,
  });
  closeContextMenuRef.current = closeContextMenu;

  const registerNodeRef = useCallback((id: string, node: Konva.Group | null) => {
    if (node) nodeMapRef.current.set(id, node);
    else nodeMapRef.current.delete(id);
  }, []);

  const triggerVisualRefresh = useCallback(() => {
    if (tapePreview.active) setTapeTick((n) => n + 1);
  }, [tapePreview.active]);

  useEffect(() => {
    const redrawFonts = () => {
      contentLayerRef.current?.batchDraw();
      triggerVisualRefresh();
    };
    const fontSet = typeof document !== "undefined" ? document.fonts : undefined;
    let active = true;
    const onReady = () => {
      if (active) redrawFonts();
    };
    fontSet?.ready?.then(onReady, () => undefined);
    fontSet?.addEventListener?.("loadingdone", redrawFonts);
    if (typeof window !== "undefined") {
      window.addEventListener(LP_FONTS_CHANGED_EVENT, redrawFonts);
    }
    return () => {
      active = false;
      fontSet?.removeEventListener?.("loadingdone", redrawFonts);
      if (typeof window !== "undefined") {
        window.removeEventListener(LP_FONTS_CHANGED_EVENT, redrawFonts);
      }
    };
  }, [triggerVisualRefresh]);

  const safeArea = useMemo(
    () => resolveUnifiedSafeAreaBoxMm(doc, editingCapabilities, editingProfile),
    [doc, editingCapabilities, editingProfile],
  );
  const safeAreaSnapBox = useMemo(
    () => ({
      xMm: safeArea.x_mm,
      yMm: safeArea.y_mm,
      widthMm: safeArea.width_mm,
      heightMm: safeArea.height_mm,
    }),
    [safeArea.height_mm, safeArea.width_mm, safeArea.x_mm, safeArea.y_mm],
  );

  const interactions = useUnifiedStageInteractions({
    document: doc,
    effectiveObjectsById,
    selectedIds,
    selectedCutLineId,
    editingGroupId,
    viewport,
    pxPerMm,
    snapEnabled,
    snapToGrid,
    gridStepMm,
    showGuides,
    marginBox: safeAreaSnapBox,
    inlineEditingActive: inlineTarget !== null,
    contextMenuOpen: contextMenu !== null,
    nodeMapRef,
    onViewportChange: setViewport,
    onSelectIds: (ids) => onSelectIds?.(ids),
    onSelectCutLine,
    onUpdateCutLine,
    onRemoveCutLine,
    onEditingGroupChange: setEditingGroupId,
    onBeginTransaction,
    onCommitTransaction,
    onUpdateObjects,
    onOpenInlineTextByObjectId: openInlineByObjectId,
    onOpenInlineTextForSelection: openInlineForSelection,
    onCloseContextMenu: closeContextMenu,
    onVisualChange: triggerVisualRefresh,
  });

  const lineSnapContext = useMemo(() => {
    const selectedSet = new Set(selectedIds);
    return {
      canvasWidthMm: doc.canvas.width_mm,
      canvasHeightMm: doc.canvas.height_mm,
      marginBox: safeAreaSnapBox,
      customGuides: showGuides ? doc.guides : [],
      otherBoxes: doc.objects
        .filter((o) => isEffectivelyVisible(doc, o) && !selectedSet.has(o.id))
        .map((o) => {
          const b = computeRotatedBoxBoundsMm(effectiveObjectsById?.get(o.id) ?? o);
          return {
            xMm: b.left,
            yMm: b.top,
            widthMm: Math.max(0, b.right - b.left),
            heightMm: Math.max(0, b.bottom - b.top),
          };
        }),
      gridStepMm,
      snapToGrid,
      thresholdMm: 6 / Math.max(0.1, pxPerMm * viewport.zoom),
    };
  }, [
    doc,
    effectiveObjectsById,
    gridStepMm,
    pxPerMm,
    safeAreaSnapBox,
    selectedIds,
    showGuides,
    snapToGrid,
    viewport.zoom,
  ]);

  const editingBreadcrumb = useMemo(
    () => getEditingGroupBreadcrumb(doc, editingGroupId),
    [doc, editingGroupId],
  );
  const editingGroupBoundsMm = useMemo(
    () =>
      editingGroupId ? getGroupBoundingBoxMm(doc, editingGroupId, effectiveObjectsById) : null,
    [doc, editingGroupId, effectiveObjectsById],
  );

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const rootClasses = [
    styles.stageRoot,
    interactions.spaceHeld ? styles.panReady : "",
    interactions.isPanning ? styles.panActive : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <div
      ref={containerRef}
      role="application"
      className={rootClasses}
      data-testid="unified-stage-root"
      data-color-mode={doc.color_mode}
      data-editing-group={editingGroupId ?? ""}
      data-tape-preview-active={String(tapePreview.active)}
      data-tape-rgb={tapePreview.tapeRgb}
      data-ink-rgb={tapePreview.inkRgb}
      data-dark-surface={String(tapePreview.darkSurface)}
      data-label-shape-kind={effectiveLabelShape.shape?.kind ?? ""}
      data-has-center-hole={String(Boolean(effectiveLabelShape.shape?.center_hole))}
      data-canvas-w={String(Number(doc.canvas.width_mm.toFixed(3)))}
      data-canvas-h={String(Number(doc.canvas.height_mm.toFixed(3)))}
      data-safe-area-x={String(Number(safeArea.x_mm.toFixed(3)))}
      data-safe-area-y={String(Number(safeArea.y_mm.toFixed(3)))}
      data-safe-area-w={String(Number(safeArea.width_mm.toFixed(3)))}
      data-safe-area-h={String(Number(safeArea.height_mm.toFixed(3)))}
      data-margin-top={String(Number(safeArea.guide.top.toFixed(3)))}
      data-margin-bottom={String(Number(safeArea.guide.bottom.toFixed(3)))}
      data-margin-left={String(Number(safeArea.guide.left.toFixed(3)))}
      data-margin-right={String(Number(safeArea.guide.right.toFixed(3)))}
      data-safe-area-visible={String(
        showSafeArea &&
          safeArea.hasVisibleMargins &&
          safeArea.width_mm > 0 &&
          safeArea.height_mm > 0,
      )}
      onContextMenu={handleContextMenu}
    >
      {showRulers && (
        <UnifiedRulers
          width={stageWidth}
          height={stageHeight}
          canvasWidthMm={doc.canvas.width_mm}
          canvasHeightMm={doc.canvas.height_mm}
          zoom={viewport.zoom}
          panX={viewport.panX}
          panY={viewport.panY}
          pxPerMm={pxPerMm}
          unit={unit}
          mirrorOutput={doc.mirror_output}
          guides={doc.guides}
          guidesVisible={showGuides}
          guidesLocked={doc.guides_locked}
          previewGuide={previewGuide}
          cursorDocPoint={interactions.cursorDocPoint}
          onToggleUnit={toggleUnit}
          onGuidePreviewChange={setPreviewGuide}
          onCommitGuides={onCommitGuides}
          onLockedGuideAttempt={() => onNotify?.(t("canvas.guide.locked"))}
          onGuideError={onNotify}
        />
      )}

      <UnifiedStageHud
        breadcrumb={editingBreadcrumb}
        tapePreview={tapePreview}
        onSelectGroupScope={setEditingGroupId}
      />

      <Stage
        width={stageWidth}
        height={stageHeight}
        x={viewport.panX}
        y={viewport.panY}
        scaleX={viewport.zoom}
        scaleY={viewport.zoom}
        onWheel={interactions.handleWheel}
        onMouseDown={interactions.handleStageMouseDown}
        onMouseMove={interactions.handleStageMouseMove}
        onMouseUp={interactions.handleStageMouseUp}
        onMouseLeave={interactions.handleStageMouseLeave}
      >
        <UnifiedStageContentLayers
          document={doc}
          bleedMm={bleedMm}
          safeArea={safeArea}
          pxPerMm={pxPerMm}
          canvasWpx={canvasWpx}
          canvasHpx={canvasHpx}
          assets={assets}
          bgEntry={bgEntry}
          labelShape={effectiveLabelShape.shape}
          uprightBitmap={uprightBitmap}
          contentLayerRef={contentLayerRef}
          selectedSet={selectedSet}
          editingGroupId={editingGroupId}
          renderObjectNode={renderObjectNode}
          simulationOverlayCanvas={simulationOverlayCanvas}
          tapePreview={tapePreview}
          tintedCanvas={tintedCanvas}
          onSelectObject={interactions.handleSelectObject}
          onDragStart={interactions.handleDragStart}
          onDragMove={interactions.handleDragMove}
          onDragEnd={interactions.handleDragEnd}
          onDoubleClickObject={interactions.handleDoubleClickObject}
          registerNodeRef={registerNodeRef}
        />

        <UnifiedGuidesLayer
          document={doc}
          bleedMm={bleedMm}
          pxPerMm={pxPerMm}
          zoom={viewport.zoom}
          palette={palette}
          darkSurface={isDarkCanvasSurface}
          showGrid={showGrid}
          gridStepMm={gridStepMm}
          showSafeArea={showSafeArea}
          safeArea={safeArea}
          showBleed={showBleed}
          showGuides={showGuides}
          showGuideRegions={showGuideRegions}
          labelShape={labelShape}
          uprightBitmap={uprightBitmap}
          mediaShape={mediaShape}
          centerHoleNoPrintMm={centerHoleNoPrintMm}
          previewGuide={previewGuide}
          snappedGuides={interactions.snapGuides}
          activeGuideIds={interactions.activeGuideIds}
          editingGroupBoundsMm={editingGroupBoundsMm}
          marqueeRectMm={interactions.marqueeRectMm}
          onGuidePreviewChange={setPreviewGuide}
          onCommitGuides={onCommitGuides}
          skipCutLines={Boolean(onSelectCutLine && onUpdateCutLine)}
        />

        {onSelectCutLine && onUpdateCutLine && (doc.canvas.cut_lines?.length ?? 0) > 0 && (
          <UnifiedCutLinesLayer
            document={doc}
            selectedCutLineId={selectedCutLineId}
            pxPerMm={pxPerMm}
            zoom={viewport.zoom}
            snapEnabled={snapEnabled}
            snapContext={lineSnapContext}
            palette={palette}
            darkSurface={isDarkCanvasSurface}
            onSelectCutLine={onSelectCutLine}
            onBeginTransaction={onBeginTransaction}
            onCommitTransaction={onCommitTransaction}
            onUpdateCutLine={onUpdateCutLine}
            onSnapGuidesChange={interactions.handleLineEndpointSnapChange}
          />
        )}

        <UnifiedSelectionLayer
          document={doc}
          effectiveObjectsById={effectiveObjectsById}
          selectedIds={selectedIds}
          nodeMap={nodeMapRef.current}
          pxPerMm={pxPerMm}
          zoom={viewport.zoom}
          headDpi={headDpi}
          feedDpi={feedDpi}
          barcodeTypes={barcodeTypes}
          snapEnabled={snapEnabled}
          lineSnapContext={lineSnapContext}
          palette={palette}
          onTransformStart={interactions.handleTransformStart}
          onTransformMove={interactions.handleTransformMove}
          onTransformCommit={interactions.handleTransformCommit}
          onLineEndpointDragStart={interactions.handleLineEndpointDragStart}
          onLineEndpointSnapChange={interactions.handleLineEndpointSnapChange}
          onLineEndpointCommit={interactions.handleLineEndpointCommit}
        />
      </Stage>

      {inlineTarget && (
        <InlineTextOverlay
          document={doc}
          target={inlineTarget}
          panX={viewport.panX}
          panY={viewport.panY}
          zoom={viewport.zoom}
          pxPerMm={pxPerMm}
          tapePreview={doc.color_mode === "monochrome" ? tapePreview : null}
          onCommit={(target, nextText) => {
            setInlineTarget(null);
            onCommitInlineText?.(target, nextText);
          }}
          onCancel={() => setInlineTarget(null)}
          onError={onNotify}
        />
      )}

      {contextMenu && (
        <CanvasContextMenu
          x={contextMenu.x}
          y={contextMenu.y}
          entries={contextMenuEntries}
          pointMm={contextMenu.pointMm}
          insidePaper={contextMenu.insidePaper}
          onSelect={handleContextMenuSelect}
          onClose={closeContextMenu}
        />
      )}
    </div>
  );
}
