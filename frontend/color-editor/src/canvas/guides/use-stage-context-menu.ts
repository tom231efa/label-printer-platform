import type Konva from "konva";
import {
  type MouseEvent as ReactMouseEvent,
  type RefObject,
  useCallback,
  useMemo,
  useState,
} from "react";
import type { UnifiedDocument, UnifiedObject } from "../../model/index.ts";
import {
  buildUnifiedContextMenu,
  type CanvasContextMenuActionEvent,
  isNativeEditableElement,
  resolveContextMenuSelection,
} from "../context-menu/index.ts";
import { stagePxToMm } from "../coordinates.ts";
import { clientPointToDocMm } from "../rulers/index.ts";
import {
  hitTestUnifiedObject,
  isPointInsideUnifiedPaper,
  type UnifiedViewport,
} from "./unified-stage-helpers.ts";

export interface StageContextMenuState {
  readonly x: number;
  readonly y: number;
  readonly hitObjectId: string | null;
  readonly pointMm: { readonly x: number; readonly y: number };
  readonly insidePaper: boolean;
}

export interface UseStageContextMenuParams {
  readonly containerRef: RefObject<HTMLDivElement | null>;
  readonly nodeMapRef?: RefObject<Map<string, Konva.Group>>;
  readonly document: UnifiedDocument;
  readonly effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>;
  readonly selectedIds: readonly string[];
  readonly editingGroupId: string | null;
  readonly viewport: UnifiedViewport;
  readonly pxPerMm: number;
  readonly hasClipboard: boolean;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly fixedLength: boolean;
  readonly onSelectIds?: (ids: readonly string[]) => void;
  readonly setEditingGroupId: (next: string | null) => void;
  readonly openInlineByObjectId: (objectId: string) => void;
  readonly fitViewport: () => void;
  readonly onContextAction?: (event: CanvasContextMenuActionEvent) => void;
}

function buildEffectiveHitDocument(
  doc: UnifiedDocument,
  pxPerMm: number,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
  nodeMap?: Map<string, Konva.Group>,
): UnifiedDocument {
  let changed = false;
  const objects = doc.objects.map((obj) => {
    const eff = effectiveObjectsById?.get(obj.id);
    if (eff) {
      if (eff !== obj) changed = true;
      return eff;
    }
    const node = nodeMap?.get(obj.id);
    if (node && pxPerMm > 0) {
      const nodeW = typeof node.width === "function" ? node.width() : 0;
      const nodeH = typeof node.height === "function" ? node.height() : 0;
      if (nodeW > 0 && nodeH > 0) {
        const widthMm = stagePxToMm(nodeW, pxPerMm);
        const heightMm = stagePxToMm(nodeH, pxPerMm);
        const xMm = stagePxToMm(node.x(), pxPerMm) - widthMm / 2;
        const yMm = stagePxToMm(node.y(), pxPerMm) - heightMm / 2;
        if (
          Math.abs(xMm - obj.x_mm) > 1e-3 ||
          Math.abs(yMm - obj.y_mm) > 1e-3 ||
          Math.abs(widthMm - obj.width_mm) > 1e-3 ||
          Math.abs(heightMm - obj.height_mm) > 1e-3
        ) {
          changed = true;
          return {
            ...obj,
            x_mm: xMm,
            y_mm: yMm,
            width_mm: widthMm,
            height_mm: heightMm,
          };
        }
      }
    }
    return obj;
  });
  return changed ? { ...doc, objects } : doc;
}

export function useStageContextMenu({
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
}: UseStageContextMenuParams) {
  const [contextMenu, setContextMenu] = useState<StageContextMenuState | null>(null);

  const closeContextMenu = useCallback(() => {
    setContextMenu(null);
  }, []);

  const handleContextMenu = useCallback(
    (e: ReactMouseEvent<HTMLDivElement>) => {
      if (isNativeEditableElement(e.target)) return;
      const rect = containerRef.current?.getBoundingClientRect();
      if (!rect) return;
      e.preventDefault();

      const pointMm = clientPointToDocMm({
        clientX: e.clientX,
        clientY: e.clientY,
        stageRect: rect,
        panX: viewport.panX,
        panY: viewport.panY,
        zoom: viewport.zoom,
        pxPerMm,
        canvasWidthMm: doc.canvas.width_mm,
        mirrorOutput: doc.mirror_output,
      });
      const insidePaper = isPointInsideUnifiedPaper(pointMm, doc);
      const hitDoc = insidePaper
        ? buildEffectiveHitDocument(doc, pxPerMm, effectiveObjectsById, nodeMapRef?.current)
        : doc;
      const hitObj = insidePaper ? hitTestUnifiedObject(hitDoc, pointMm, editingGroupId) : null;

      if (hitObj) {
        const res = resolveContextMenuSelection(doc, selectedIds, hitObj.id, editingGroupId);
        if (res.exitedScope) setEditingGroupId(null);
        if (res.changed) onSelectIds?.(res.selectedIds);
      }

      setContextMenu({
        x: e.clientX,
        y: e.clientY,
        hitObjectId: hitObj?.id ?? null,
        pointMm,
        insidePaper,
      });
    },
    [
      containerRef,
      doc,
      editingGroupId,
      effectiveObjectsById,
      nodeMapRef,
      onSelectIds,
      pxPerMm,
      selectedIds,
      setEditingGroupId,
      viewport,
    ],
  );

  const contextMenuEntries = useMemo(() => {
    if (!contextMenu) return [];
    return buildUnifiedContextMenu({
      document: doc,
      selectedIds,
      hitObjectId: contextMenu.hitObjectId,
      editingGroupId,
      hasClipboard,
      canUndo,
      canRedo,
      fixedLength,
    });
  }, [canRedo, canUndo, contextMenu, doc, editingGroupId, fixedLength, hasClipboard, selectedIds]);

  const handleContextMenuSelect = useCallback(
    (event: CanvasContextMenuActionEvent) => {
      if (event.actionId === "edit-text") {
        const targetId = event.meta?.objectId ?? selectedIds[0];
        if (targetId) openInlineByObjectId(targetId);
        return;
      }
      if (event.actionId === "enter-group" && event.meta?.groupId) {
        setEditingGroupId(event.meta.groupId);
        return;
      }
      if (event.actionId === "exit-group") {
        setEditingGroupId(null);
        return;
      }
      if (event.actionId === "fit") {
        fitViewport();
        return;
      }
      onContextAction?.(event);
    },
    [fitViewport, onContextAction, openInlineByObjectId, selectedIds, setEditingGroupId],
  );

  return {
    contextMenu,
    closeContextMenu,
    handleContextMenu,
    contextMenuEntries,
    handleContextMenuSelect,
  };
}
