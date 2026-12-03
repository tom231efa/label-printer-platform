import { type DragEvent, useCallback, useMemo, useRef, useState } from "react";
import type { UnifiedDocument } from "../../model/index.ts";
import type {
  LayerDropPosition,
  LayerDropTarget,
  UnifiedEditorStoreApi,
  UnifiedMutationResult,
} from "../../store/index.ts";
import {
  type DropIndicatorState,
  type FlattenedLayerRow,
  isDropVisuallyForbidden,
  resolveDragSourceIds,
  resolveDropPosition,
} from "./layer-tree-utils.ts";

export interface UseLayerTreeDndParams {
  readonly store: UnifiedEditorStoreApi;
  readonly doc: UnifiedDocument;
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly selectedTableId: string | null;
  readonly reportFailure: <T>(res: UnifiedMutationResult<T>) => boolean;
}

function parseDraggedIdsFromTransfer(e: DragEvent): string[] {
  try {
    const raw = e.dataTransfer?.getData("text/plain");
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.every((item) => typeof item === "string")) {
      return parsed;
    }
    return [raw];
  } catch {
    const raw = e.dataTransfer?.getData("text/plain") ?? "";
    return raw ? [raw] : [];
  }
}

export function useLayerTreeDnd({
  store,
  doc,
  selectedIds,
  selectedGroupIds,
  selectedTableId,
  reportFailure,
}: UseLayerTreeDndParams) {
  const [dragSourceIds, setDragSourceIds] = useState<readonly string[]>([]);
  const [dropIndicator, setDropIndicator] = useState<DropIndicatorState | null>(null);
  const [rootDropActive, setRootDropActive] = useState(false);
  const dragSourceIdsRef = useRef<readonly string[]>([]);

  const dragSourceSet = useMemo(() => new Set(dragSourceIds), [dragSourceIds]);

  const clearDragState = useCallback(() => {
    dragSourceIdsRef.current = [];
    setDragSourceIds([]);
    setDropIndicator(null);
    setRootDropActive(false);
  }, []);

  const handleDragStart = useCallback(
    (
      row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>,
      e: DragEvent<HTMLDivElement>,
    ) => {
      const sourceIds = resolveDragSourceIds(
        row.kind,
        row.id,
        doc,
        selectedIds,
        selectedGroupIds,
        selectedTableId,
      );
      dragSourceIdsRef.current = sourceIds;
      setDragSourceIds(sourceIds);
      if (e.dataTransfer) {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", JSON.stringify(sourceIds));
      }
    },
    [doc, selectedGroupIds, selectedIds, selectedTableId],
  );

  const computeDropForRow = useCallback(
    (
      row: FlattenedLayerRow,
      e: DragEvent<HTMLDivElement>,
    ): { target: LayerDropTarget; position: LayerDropPosition; sourceIds: readonly string[] } => {
      const sourceIds =
        dragSourceIdsRef.current.length > 0
          ? dragSourceIdsRef.current
          : parseDraggedIdsFromTransfer(e);
      const rect = e.currentTarget.getBoundingClientRect();
      const position = resolveDropPosition(row.kind, e.clientY, rect);
      const target: LayerDropTarget =
        row.kind === "group"
          ? { kind: "group", id: row.id }
          : row.kind === "table"
            ? { kind: "table", id: row.id }
            : row.kind === "table-cell"
              ? { kind: "table", id: row.tableId }
              : { kind: "object", id: row.id };
      return { target, position, sourceIds };
    },
    [],
  );

  const executeLayerDrop = useCallback(
    (sourceIds: readonly string[], target: LayerDropTarget, position: LayerDropPosition) => {
      clearDragState();
      if (sourceIds.length === 0) return;
      const res = store.getState().dropLayerItems(sourceIds, target, position);
      if (reportFailure(res) && position === "inside" && target.kind === "group") {
        const targetGroup = store.getState().document.groups.find((g) => g.id === target.id);
        if (targetGroup?.collapsed) {
          store.getState().setGroupCollapsed(target.id, false);
        }
      }
    },
    [clearDragState, reportFailure, store],
  );

  const handleDragOverRow = useCallback(
    (row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => {
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
      const { target, position, sourceIds } = computeDropForRow(row, e);
      const forbidden = isDropVisuallyForbidden(doc, sourceIds, target, position);
      setRootDropActive(false);
      setDropIndicator((prev) =>
        prev &&
        prev.rowKey === row.key &&
        prev.position === position &&
        prev.forbidden === forbidden
          ? prev
          : { rowKey: row.key, target, position, forbidden },
      );
    },
    [computeDropForRow, doc],
  );

  const handleDragLeaveRow = useCallback((row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => {
    const related = e.relatedTarget as Node | null;
    if (related && e.currentTarget.contains(related)) return;
    setDropIndicator((prev) => (prev?.rowKey === row.key ? null : prev));
  }, []);

  const handleDropOnRow = useCallback(
    (row: FlattenedLayerRow, e: DragEvent<HTMLDivElement>) => {
      e.preventDefault();
      e.stopPropagation();
      const { target, position, sourceIds } = computeDropForRow(row, e);
      executeLayerDrop(sourceIds, target, position);
    },
    [computeDropForRow, executeLayerDrop],
  );

  const handleDragOverRoot = useCallback((e: DragEvent<HTMLElement>) => {
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    setDropIndicator(null);
    setRootDropActive(true);
  }, []);

  const handleDragLeaveRoot = useCallback(() => {
    setRootDropActive(false);
  }, []);

  const handleDropOnRoot = useCallback(
    (e: DragEvent<HTMLElement>) => {
      e.preventDefault();
      e.stopPropagation();
      const sourceIds =
        dragSourceIdsRef.current.length > 0
          ? dragSourceIdsRef.current
          : parseDraggedIdsFromTransfer(e);
      executeLayerDrop(sourceIds, { kind: "root" }, "below");
    },
    [executeLayerDrop],
  );

  return {
    dragSourceSet,
    dropIndicator,
    rootDropActive,
    clearDragState,
    handleDragStart,
    handleDragOverRow,
    handleDragLeaveRow,
    handleDropOnRow,
    handleDragOverRoot,
    handleDragLeaveRoot,
    handleDropOnRoot,
  };
}
