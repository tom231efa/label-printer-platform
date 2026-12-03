import type Konva from "konva";
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import {
  isEffectivelyLocked,
  isEffectivelyVisible,
  type ManualCutLineItem,
  type UnifiedDocument,
  type UnifiedObject,
} from "../../model/index.ts";
import { computeRotatedBoxBoundsMm } from "../../store/index.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import {
  exitEditingGroupLevel,
  expandMarqueeSelectionInScope,
  resolveDoubleClickGroupAction,
  resolveSelectionForObjectClick,
} from "./group-editing.ts";
import type { LineBoxPatch } from "./line-endpoints.ts";
import {
  computeUnifiedBoxSnap,
  getUnifiedMarginBoxMm,
  type UnifiedSnapBoxMm,
  type UnifiedSnapGuide,
} from "./unified-snapping.ts";
import {
  UNIFIED_MAX_ZOOM,
  UNIFIED_MIN_ZOOM,
  type UnifiedObjectBatchUpdate,
  type UnifiedViewport,
} from "./unified-stage-helpers.ts";

const SNAP_THRESHOLD_SCREEN_PX = 6;

export interface UseUnifiedStageInteractionsParams {
  readonly document: UnifiedDocument;
  readonly effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>;
  readonly selectedIds: readonly string[];
  readonly selectedCutLineId?: string | null;
  readonly editingGroupId: string | null;
  readonly viewport: UnifiedViewport;
  readonly pxPerMm: number;
  readonly snapEnabled: boolean;
  readonly snapToGrid: boolean;
  readonly gridStepMm: number;
  readonly showGuides: boolean;
  readonly marginBox?: UnifiedSnapBoxMm | null;
  readonly inlineEditingActive: boolean;
  readonly contextMenuOpen: boolean;
  readonly nodeMapRef: RefObject<Map<string, Konva.Group>>;
  readonly onViewportChange: (viewport: UnifiedViewport) => void;
  readonly onSelectIds: (ids: readonly string[]) => void;
  readonly onSelectCutLine?: (id: string | null) => void;
  readonly onUpdateCutLine?: (id: string, patch: Partial<Omit<ManualCutLineItem, "id">>) => void;
  readonly onRemoveCutLine?: (id: string) => void;
  readonly onEditingGroupChange: (groupId: string | null) => void;
  readonly onBeginTransaction?: (label: string) => void;
  readonly onCommitTransaction?: () => void;
  readonly onUpdateObjects?: (updates: readonly UnifiedObjectBatchUpdate[]) => void;
  readonly onOpenInlineTextByObjectId: (objectId: string) => void;
  readonly onOpenInlineTextForSelection: () => void;
  readonly onCloseContextMenu: () => void;
  readonly onVisualChange?: () => void;
}

function isEditableEventTarget(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== "function") return false;
  const el = target as Element;
  if ((el as HTMLElement).isContentEditable) return true;
  return Boolean(el.closest("input, textarea, select, [contenteditable]"));
}

function isOwnKeyboardRegionTarget(target: EventTarget | null): boolean {
  if (!target || typeof (target as Element).closest !== "function") return false;
  return Boolean(
    (target as Element).closest(
      '[data-testid="unified-layers-panel"], [role="tree"], [role="treeitem"], [role="dialog"], [aria-modal="true"], [role="menu"], [role="menuitem"], [role="menubar"], [role="listbox"], [role="tablist"], [role="tab"]',
    ),
  );
}

export function useUnifiedStageInteractions({
  document: doc,
  effectiveObjectsById,
  selectedIds,
  selectedCutLineId = null,
  editingGroupId,
  viewport,
  pxPerMm,
  snapEnabled,
  snapToGrid,
  gridStepMm,
  showGuides,
  marginBox = null,
  inlineEditingActive,
  contextMenuOpen,
  nodeMapRef,
  onViewportChange,
  onSelectIds,
  onSelectCutLine,
  onUpdateCutLine,
  onRemoveCutLine,
  onEditingGroupChange,
  onBeginTransaction,
  onCommitTransaction,
  onUpdateObjects,
  onOpenInlineTextByObjectId,
  onOpenInlineTextForSelection,
  onCloseContextMenu,
  onVisualChange,
}: UseUnifiedStageInteractionsParams) {
  const [snapGuides, setSnapGuides] = useState<readonly UnifiedSnapGuide[]>([]);
  const [activeGuideIds, setActiveGuideIds] = useState<readonly string[]>([]);
  const [marqueeRectMm, setMarqueeRectMm] = useState<UnifiedSnapBoxMm | null>(null);
  const [spaceHeld, setSpaceHeld] = useState(false);
  const [isPanning, setIsPanning] = useState(false);
  const [cursorDocPoint, setCursorDocPoint] = useState<{ x: number; y: number } | null>(null);

  const altHeldRef = useRef(false);

  const panRef = useRef({
    active: false,
    startClientX: 0,
    startClientY: 0,
    originPanX: 0,
    originPanY: 0,
  });

  const marqueeOriginRef = useRef<{ x: number; y: number } | null>(null);

  const dragOriginRef = useRef<{
    leadId: string;
    leadStartX: number;
    leadStartY: number;
    peers: Array<{ id: string; startX: number; startY: number }>;
  } | null>(null);

  // Track Alt modifier in capture phase so dragging objects with Alt held
  // temporarily bypasses snapping (matching the mono editor) even when Alt
  // is toggled mid-drag.
  useEffect(() => {
    const onAltKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Alt" || e.altKey) altHeldRef.current = true;
    };
    const onAltKeyUp = (e: KeyboardEvent) => {
      if (e.key === "Alt" || !e.altKey) altHeldRef.current = false;
    };
    const onPointerAltSync = (e: MouseEvent) => {
      altHeldRef.current = e.altKey;
    };
    const onWindowBlur = () => {
      altHeldRef.current = false;
    };
    window.addEventListener("keydown", onAltKeyDown, true);
    window.addEventListener("keyup", onAltKeyUp, true);
    window.addEventListener("mousedown", onPointerAltSync, true);
    window.addEventListener("mousemove", onPointerAltSync, true);
    window.addEventListener("blur", onWindowBlur);
    return () => {
      window.removeEventListener("keydown", onAltKeyDown, true);
      window.removeEventListener("keyup", onAltKeyUp, true);
      window.removeEventListener("mousedown", onPointerAltSync, true);
      window.removeEventListener("mousemove", onPointerAltSync, true);
      window.removeEventListener("blur", onWindowBlur);
    };
  }, []);

  // Space-to-pan and Escape / F2 keyboard handling.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.isComposing) return;
      if (inlineEditingActive) return;
      if (isEditableEventTarget(e.target)) return;
      if (isOwnKeyboardRegionTarget(e.target)) return;

      if (e.key === "Escape") {
        if (contextMenuOpen) {
          e.preventDefault();
          onCloseContextMenu();
          return;
        }
        if (editingGroupId !== null) {
          e.preventDefault();
          const exited = exitEditingGroupLevel(doc, editingGroupId);
          onEditingGroupChange(exited.nextEditingGroupId);
          onSelectIds(exited.selectIds);
        }
        return;
      }

      if (e.key === "F2" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) {
        e.preventDefault();
        onOpenInlineTextForSelection();
        return;
      }

      if ((e.code === "Space" || e.key === " ") && !e.ctrlKey && !e.metaKey && !e.altKey) {
        const target = e.target as Element | null;
        if (
          target &&
          typeof target.closest === "function" &&
          target.closest("button, a, summary")
        ) {
          return;
        }
        e.preventDefault();
        setSpaceHeld(true);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (e.code === "Space" || e.key === " ") {
        setSpaceHeld(false);
      }
    };

    const onBlur = () => setSpaceHeld(false);

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [
    contextMenuOpen,
    doc,
    editingGroupId,
    inlineEditingActive,
    onCloseContextMenu,
    onEditingGroupChange,
    onOpenInlineTextForSelection,
    onSelectIds,
  ]);

  // Capture-phase keyboard handling (Delete/Backspace, Arrow nudge, Escape) when a single cut line
  // is selected on the canvas so it matches ordinary object keyboard ergonomics without conflicting
  // with global object shortcuts.
  useEffect(() => {
    if (!selectedCutLineId || selectedIds.length > 0) return;

    const onCutLineKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || inlineEditingActive || contextMenuOpen) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (isEditableEventTarget(e.target) || isOwnKeyboardRegionTarget(e.target)) return;
      if (
        typeof document !== "undefined" &&
        document.querySelector('[role="dialog"], [aria-modal="true"]') !== null
      ) {
        return;
      }
      const target = e.target as Element | null;
      const inInteractive = Boolean(
        target &&
          typeof target.closest === "function" &&
          target.closest("button, a, summary, [role='button']"),
      );

      const cutLine = (doc.canvas.cut_lines ?? []).find((c) => c.id === selectedCutLineId);
      if (!cutLine) return;

      if (e.key === "Escape") {
        e.preventDefault();
        onSelectCutLine?.(null);
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && !inInteractive) {
        e.preventDefault();
        onRemoveCutLine?.(cutLine.id);
        return;
      }

      if (
        !inInteractive &&
        (e.key === "ArrowLeft" ||
          e.key === "ArrowRight" ||
          e.key === "ArrowUp" ||
          e.key === "ArrowDown")
      ) {
        e.preventDefault();
        const step = e.shiftKey ? 1 : 0.1;
        const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
        const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
        onUpdateCutLine?.(cutLine.id, {
          x_mm: Number((cutLine.x_mm + dx).toFixed(3)),
          y_mm: Number((cutLine.y_mm + dy).toFixed(3)),
        });
      }
    };

    window.addEventListener("keydown", onCutLineKeyDown, true);
    return () => window.removeEventListener("keydown", onCutLineKeyDown, true);
  }, [
    contextMenuOpen,
    doc.canvas.cut_lines,
    inlineEditingActive,
    onRemoveCutLine,
    onSelectCutLine,
    onUpdateCutLine,
    selectedCutLineId,
    selectedIds.length,
  ]);

  const handleSelectObject = useCallback(
    (objectId: string, additive: boolean) => {
      const resolved = resolveSelectionForObjectClick(doc, objectId, editingGroupId);
      if (resolved.exitedScope) {
        onEditingGroupChange(null);
      }
      if (additive) {
        const next = new Set(selectedIds);
        const allPresent = resolved.ids.every((id) => next.has(id));
        for (const id of resolved.ids) {
          if (allPresent) next.delete(id);
          else next.add(id);
        }
        onSelectIds([...next]);
      } else {
        const alreadySame =
          resolved.ids.length > 0 && resolved.ids.every((id) => selectedIds.includes(id));
        if (!alreadySame) {
          onSelectIds(resolved.ids);
        }
      }
    },
    [doc, editingGroupId, onEditingGroupChange, onSelectIds, selectedIds],
  );

  const handleDoubleClickObject = useCallback(
    (objectId: string) => {
      const action = resolveDoubleClickGroupAction(doc, objectId, editingGroupId);
      if (action.kind === "enter-group") {
        onEditingGroupChange(action.groupId);
        onSelectIds(action.memberIds);
        return;
      }
      if (action.kind === "inline-text") {
        onOpenInlineTextByObjectId(action.objectId);
      }
    },
    [doc, editingGroupId, onEditingGroupChange, onOpenInlineTextByObjectId, onSelectIds],
  );

  const handleDragStart = useCallback(
    (id: string, node: Konva.Node) => {
      let activeIds = selectedIds;
      if (!selectedIds.includes(id)) {
        const resolved = resolveSelectionForObjectClick(doc, id, editingGroupId);
        if (resolved.exitedScope) onEditingGroupChange(null);
        activeIds = resolved.ids;
        onSelectIds(resolved.ids);
      }
      onBeginTransaction?.("drag");

      const peers: Array<{ id: string; startX: number; startY: number }> = [];
      for (const peerId of activeIds) {
        if (peerId === id) continue;
        const peerObj = doc.objects.find((o) => o.id === peerId);
        const peerNode = nodeMapRef.current.get(peerId);
        if (peerObj && !isEffectivelyLocked(doc, peerObj) && peerNode) {
          peers.push({ id: peerId, startX: peerNode.x(), startY: peerNode.y() });
        }
      }

      dragOriginRef.current = {
        leadId: id,
        leadStartX: node.x(),
        leadStartY: node.y(),
        peers,
      };
    },
    [
      doc,
      editingGroupId,
      nodeMapRef,
      onBeginTransaction,
      onEditingGroupChange,
      onSelectIds,
      selectedIds,
    ],
  );

  const handleDragMove = useCallback(
    (id: string, node: Konva.Node) => {
      const obj = doc.objects.find((o) => o.id === id);
      if (!obj) return;

      const effObj = effectiveObjectsById?.get(id) ?? obj;
      const nodeW = typeof node.width === "function" ? node.width() : 0;
      const nodeH = typeof node.height === "function" ? node.height() : 0;
      const boxW = nodeW > 0 ? stagePxToMm(nodeW, pxPerMm) : effObj.width_mm;
      const boxH = nodeH > 0 ? stagePxToMm(nodeH, pxPerMm) : effObj.height_mm;
      const rawXMm = stagePxToMm(node.x(), pxPerMm) - boxW / 2;
      const rawYMm = stagePxToMm(node.y(), pxPerMm) - boxH / 2;

      if (snapEnabled && !altHeldRef.current) {
        const excluded = new Set([id, ...(dragOriginRef.current?.peers.map((p) => p.id) ?? [])]);
        const otherBoxes = doc.objects
          .filter((o) => isEffectivelyVisible(doc, o) && !excluded.has(o.id))
          .map((o) => {
            const b = computeRotatedBoxBoundsMm(effectiveObjectsById?.get(o.id) ?? o);
            return {
              xMm: b.left,
              yMm: b.top,
              widthMm: Math.max(0, b.right - b.left),
              heightMm: Math.max(0, b.bottom - b.top),
            };
          });

        const snap = computeUnifiedBoxSnap(
          { xMm: rawXMm, yMm: rawYMm, widthMm: boxW, heightMm: boxH },
          {
            canvasWidthMm: doc.canvas.width_mm,
            canvasHeightMm: doc.canvas.height_mm,
            marginBox: marginBox ?? getUnifiedMarginBoxMm(doc.canvas),
            customGuides: showGuides ? doc.guides : [],
            otherBoxes,
            gridStepMm,
            snapToGrid,
            thresholdMm: SNAP_THRESHOLD_SCREEN_PX / Math.max(0.1, pxPerMm * viewport.zoom),
          },
        );
        node.x(mmToStagePx(snap.snappedXMm + boxW / 2, pxPerMm));
        node.y(mmToStagePx(snap.snappedYMm + boxH / 2, pxPerMm));
        setSnapGuides(snap.guides);
        setActiveGuideIds(snap.snappedGuideIds);
      } else {
        setSnapGuides([]);
        setActiveGuideIds([]);
      }

      const origin = dragOriginRef.current;
      if (origin && origin.leadId === id && origin.peers.length > 0) {
        const deltaX = node.x() - origin.leadStartX;
        const deltaY = node.y() - origin.leadStartY;
        for (const peer of origin.peers) {
          const peerNode = nodeMapRef.current.get(peer.id);
          if (peerNode) {
            peerNode.x(peer.startX + deltaX);
            peerNode.y(peer.startY + deltaY);
          }
        }
      }
      onVisualChange?.();
    },
    [
      doc,
      effectiveObjectsById,
      gridStepMm,
      marginBox,
      nodeMapRef,
      onVisualChange,
      pxPerMm,
      showGuides,
      snapEnabled,
      snapToGrid,
      viewport.zoom,
    ],
  );

  const handleDragEnd = useCallback(
    (id: string, node: Konva.Node) => {
      setSnapGuides([]);
      setActiveGuideIds([]);
      const leadObj = doc.objects.find((o) => o.id === id);
      const updates: UnifiedObjectBatchUpdate[] = [];

      const origin = dragOriginRef.current;
      if (leadObj && !isEffectivelyLocked(doc, leadObj)) {
        const nextPos =
          origin && origin.leadId === id
            ? {
                x_mm: leadObj.x_mm + stagePxToMm(node.x() - origin.leadStartX, pxPerMm),
                y_mm: leadObj.y_mm + stagePxToMm(node.y() - origin.leadStartY, pxPerMm),
              }
            : {
                x_mm:
                  stagePxToMm(node.x(), pxPerMm) -
                  (typeof node.width === "function" && node.width() > 0
                    ? stagePxToMm(node.width(), pxPerMm)
                    : leadObj.width_mm) /
                    2,
                y_mm:
                  stagePxToMm(node.y(), pxPerMm) -
                  (typeof node.height === "function" && node.height() > 0
                    ? stagePxToMm(node.height(), pxPerMm)
                    : leadObj.height_mm) /
                    2,
              };
        updates.push({ id, patch: nextPos });
      }

      if (origin && origin.leadId === id) {
        const deltaXMm = stagePxToMm(node.x() - origin.leadStartX, pxPerMm);
        const deltaYMm = stagePxToMm(node.y() - origin.leadStartY, pxPerMm);
        for (const peer of origin.peers) {
          const peerObj = doc.objects.find((o) => o.id === peer.id);
          const peerNode = nodeMapRef.current.get(peer.id);
          if (peerObj && !isEffectivelyLocked(doc, peerObj) && peerNode) {
            updates.push({
              id: peer.id,
              patch: {
                x_mm: peerObj.x_mm + deltaXMm,
                y_mm: peerObj.y_mm + deltaYMm,
              },
            });
          }
        }
      }
      dragOriginRef.current = null;

      if (updates.length > 0) {
        onUpdateObjects?.(updates);
      }
      onCommitTransaction?.();
      onVisualChange?.();
    },
    [doc, nodeMapRef, onCommitTransaction, onUpdateObjects, onVisualChange, pxPerMm],
  );

  const handleTransformStart = useCallback(() => {
    onBeginTransaction?.("transform");
  }, [onBeginTransaction]);

  const handleTransformMove = useCallback(() => {
    onVisualChange?.();
  }, [onVisualChange]);

  const handleTransformCommit = useCallback(
    (updates: readonly UnifiedObjectBatchUpdate[]) => {
      if (updates.length > 0) {
        onUpdateObjects?.(updates);
      }
      onCommitTransaction?.();
      onVisualChange?.();
    },
    [onCommitTransaction, onUpdateObjects, onVisualChange],
  );

  const handleLineEndpointDragStart = useCallback(() => {
    onBeginTransaction?.("line-endpoint");
  }, [onBeginTransaction]);

  const handleLineEndpointSnapChange = useCallback(
    (guides: readonly UnifiedSnapGuide[], guideIds: readonly string[]) => {
      setSnapGuides(guides);
      setActiveGuideIds(guideIds);
    },
    [],
  );

  const handleLineEndpointCommit = useCallback(
    (lineId: string, patch: LineBoxPatch) => {
      onUpdateObjects?.([{ id: lineId, patch }]);
      onCommitTransaction?.();
      onVisualChange?.();
    },
    [onCommitTransaction, onUpdateObjects, onVisualChange],
  );

  const handleWheel = useCallback(
    (e: Konva.KonvaEventObject<WheelEvent>) => {
      e.evt.preventDefault();
      const stage = e.target.getStage();
      const pointer = stage?.getPointerPosition();
      if (!pointer) return;

      if (e.evt.shiftKey && !e.evt.ctrlKey && !e.evt.metaKey) {
        onViewportChange({
          zoom: viewport.zoom,
          panX: viewport.panX - e.evt.deltaX,
          panY: viewport.panY - e.evt.deltaY,
        });
        return;
      }

      const scaleFactor = e.evt.deltaY > 0 ? 0.9 : 1.1;
      const nextZoom = Math.min(
        UNIFIED_MAX_ZOOM,
        Math.max(UNIFIED_MIN_ZOOM, viewport.zoom * scaleFactor),
      );
      const worldX = (pointer.x - viewport.panX) / viewport.zoom;
      const worldY = (pointer.y - viewport.panY) / viewport.zoom;
      onViewportChange({
        zoom: nextZoom,
        panX: pointer.x - worldX * nextZoom,
        panY: pointer.y - worldY * nextZoom,
      });
    },
    [onViewportChange, viewport],
  );

  const pointerToDocMm = useCallback(
    (stage: Konva.Stage): { x: number; y: number } | null => {
      const pointer = stage.getPointerPosition();
      if (!pointer) return null;
      const worldX = stagePxToMm(
        (pointer.x - viewport.panX) / Math.max(0.01, viewport.zoom),
        pxPerMm,
      );
      const worldY = stagePxToMm(
        (pointer.y - viewport.panY) / Math.max(0.01, viewport.zoom),
        pxPerMm,
      );
      return {
        x: doc.mirror_output ? doc.canvas.width_mm - worldX : worldX,
        y: worldY,
      };
    },
    [doc.canvas.width_mm, doc.mirror_output, pxPerMm, viewport],
  );

  const handleStageMouseDown = useCallback(
    (e: Konva.KonvaEventObject<MouseEvent>) => {
      if (e.evt.button === 1 || (e.evt.button === 0 && spaceHeld)) {
        panRef.current = {
          active: true,
          startClientX: e.evt.clientX,
          startClientY: e.evt.clientY,
          originPanX: viewport.panX,
          originPanY: viewport.panY,
        };
        setIsPanning(true);
        return;
      }

      if (e.evt.button !== 0) return;
      const stage = e.target.getStage();
      if (e.target === stage) {
        if (editingGroupId !== null) {
          onEditingGroupChange(null);
        }
        onSelectCutLine?.(null);
        onSelectIds([]);
        const pt = pointerToDocMm(stage);
        if (pt) {
          marqueeOriginRef.current = pt;
          setMarqueeRectMm({ xMm: pt.x, yMm: pt.y, widthMm: 0, heightMm: 0 });
        }
      }
    },
    [
      editingGroupId,
      onEditingGroupChange,
      onSelectCutLine,
      onSelectIds,
      pointerToDocMm,
      spaceHeld,
      viewport,
    ],
  );

  const handleStageMouseMove = useCallback(
    (e: Konva.KonvaEventObject<MouseEvent>) => {
      const stage = e.target.getStage();
      if (stage) {
        setCursorDocPoint(pointerToDocMm(stage));
      }

      const pan = panRef.current;
      if (pan.active) {
        onViewportChange({
          zoom: viewport.zoom,
          panX: pan.originPanX + (e.evt.clientX - pan.startClientX),
          panY: pan.originPanY + (e.evt.clientY - pan.startClientY),
        });
        return;
      }

      if (marqueeOriginRef.current && stage) {
        const pt = pointerToDocMm(stage);
        if (pt) {
          const origin = marqueeOriginRef.current;
          setMarqueeRectMm({
            xMm: Math.min(origin.x, pt.x),
            yMm: Math.min(origin.y, pt.y),
            widthMm: Math.abs(pt.x - origin.x),
            heightMm: Math.abs(pt.y - origin.y),
          });
        }
      }
    },
    [onViewportChange, pointerToDocMm, viewport.zoom],
  );

  const handleStageMouseUp = useCallback(() => {
    if (panRef.current.active) {
      panRef.current.active = false;
      setIsPanning(false);
    }
    if (marqueeOriginRef.current && marqueeRectMm) {
      if (marqueeRectMm.widthMm > 0.5 || marqueeRectMm.heightMm > 0.5) {
        const ids = expandMarqueeSelectionInScope(
          doc,
          marqueeRectMm,
          editingGroupId,
          effectiveObjectsById,
        );
        if (ids.length > 0) onSelectIds(ids);
      }
    }
    marqueeOriginRef.current = null;
    setMarqueeRectMm(null);
  }, [doc, editingGroupId, effectiveObjectsById, marqueeRectMm, onSelectIds]);

  const handleStageMouseLeave = useCallback(() => {
    setCursorDocPoint(null);
    handleStageMouseUp();
  }, [handleStageMouseUp]);

  return {
    snapGuides,
    activeGuideIds,
    marqueeRectMm,
    spaceHeld,
    isPanning,
    cursorDocPoint,
    handleSelectObject,
    handleDoubleClickObject,
    handleDragStart,
    handleDragMove,
    handleDragEnd,
    handleTransformStart,
    handleTransformMove,
    handleTransformCommit,
    handleLineEndpointDragStart,
    handleLineEndpointSnapChange,
    handleLineEndpointCommit,
    handleWheel,
    handleStageMouseDown,
    handleStageMouseMove,
    handleStageMouseUp,
    handleStageMouseLeave,
  };
}
