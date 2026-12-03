import { type MouseEvent, type RefObject, useCallback, useMemo, useState } from "react";
import type { GroupZOrderDirection, UnifiedDocument } from "../../model/index.ts";
import {
  resolveAutoFitToggleTarget,
  type UnifiedEditorStoreApi,
  type UnifiedMutationResult,
} from "../../store/index.ts";
import {
  buildSharedContextMenu,
  type CanvasContextMenuActionEvent,
  type ContextMenuCloseReason,
  isNativeEditableElement,
} from "../../ui/context-menu/index.ts";
import type { FlattenedLayerRow } from "./layer-tree-utils.ts";

export interface LayerContextMenuState {
  readonly x: number;
  readonly y: number;
  readonly emptyArea: boolean;
  readonly hitRow: FlattenedLayerRow | null;
  readonly returnFocusKey: string | null;
  readonly openedByKeyboard: boolean;
}

export interface UseLayerContextMenuParams {
  readonly store: UnifiedEditorStoreApi;
  readonly doc: UnifiedDocument;
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly editingGroupId: string | null;
  readonly hasClipboard: boolean;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  readonly effectiveFocusedKey: string | null;
  readonly singleRenameableRow: FlattenedLayerRow | null;
  readonly rowRefs: RefObject<Map<string, HTMLDivElement>>;
  readonly isRowSelected: (row: FlattenedLayerRow) => boolean;
  readonly selectSingleRow: (row: FlattenedLayerRow) => void;
  readonly selectAllInCurrentScope: (focusedRow?: FlattenedLayerRow | null) => void;
  readonly setFocusedKey: (key: string | null) => void;
  readonly setAnchorKey: (key: string | null) => void;
  readonly focusRowElement: (key: string) => void;
  readonly getSelectedTopIds: () => string[];
  readonly startRenameRow: (row: FlattenedLayerRow) => void;
  readonly handleEnterGroupEdit: (groupId: string) => void;
  readonly handleGroupSelection: () => void;
  readonly handleUngroupSelection: () => void;
  readonly handleMoveZOrder: (direction: GroupZOrderDirection) => void;
  readonly handleDeleteSelection: () => void;
  readonly handleSetSelectionLocked: (locked: boolean) => void;
  readonly handleSetSelectionVisible: (visible: boolean) => void;
  readonly reportFailure: <T>(res: UnifiedMutationResult<T>) => boolean;
  readonly onContextAction?: (event: CanvasContextMenuActionEvent) => void;
}

export function useLayerContextMenu({
  store,
  doc,
  selectedIds,
  selectedGroupIds,
  editingGroupId,
  hasClipboard,
  canUndo,
  canRedo,
  effectiveFocusedKey,
  singleRenameableRow,
  rowRefs,
  isRowSelected,
  selectSingleRow,
  selectAllInCurrentScope,
  setFocusedKey,
  setAnchorKey,
  focusRowElement,
  getSelectedTopIds,
  startRenameRow,
  handleEnterGroupEdit,
  handleGroupSelection,
  handleUngroupSelection,
  handleMoveZOrder,
  handleDeleteSelection,
  handleSetSelectionLocked,
  handleSetSelectionVisible,
  reportFailure,
  onContextAction,
}: UseLayerContextMenuParams) {
  const [contextMenu, setContextMenu] = useState<LayerContextMenuState | null>(null);

  const closeContextMenu = useCallback(
    (reason?: ContextMenuCloseReason) => {
      setContextMenu((prev) => {
        if (prev && reason === "escape" && prev.returnFocusKey) {
          focusRowElement(prev.returnFocusKey);
        }
        return null;
      });
    },
    [focusRowElement],
  );

  const handleRowContextMenu = useCallback(
    (row: FlattenedLayerRow, e: MouseEvent<HTMLDivElement>) => {
      if (isNativeEditableElement(e.target)) return;
      e.preventDefault();
      e.stopPropagation();
      setFocusedKey(row.key);
      if (!isRowSelected(row)) {
        setAnchorKey(row.key);
        selectSingleRow(row);
      }
      setContextMenu({
        x: e.clientX,
        y: e.clientY,
        emptyArea: false,
        hitRow: row,
        returnFocusKey: row.key,
        openedByKeyboard: false,
      });
    },
    [isRowSelected, selectSingleRow, setAnchorKey, setFocusedKey],
  );

  const handleEmptyContextMenu = useCallback(
    (e: MouseEvent<HTMLElement>) => {
      if (isNativeEditableElement(e.target)) return;
      if ((e.target as HTMLElement | null)?.closest?.('[role="treeitem"]')) return;
      e.preventDefault();
      e.stopPropagation();
      setContextMenu({
        x: e.clientX,
        y: e.clientY,
        emptyArea: true,
        hitRow: null,
        returnFocusKey: effectiveFocusedKey,
        openedByKeyboard: false,
      });
    },
    [effectiveFocusedKey],
  );

  const openContextMenuFromKeyboard = useCallback(
    (row: FlattenedLayerRow) => {
      setFocusedKey(row.key);
      if (!isRowSelected(row)) {
        setAnchorKey(row.key);
        selectSingleRow(row);
      }
      const rect = rowRefs.current.get(row.key)?.getBoundingClientRect();
      const x = rect && rect.width > 0 ? rect.left + Math.min(rect.width - 16, 48) : 40;
      const y = rect && rect.height > 0 ? rect.bottom : 80;
      setContextMenu({
        x,
        y,
        emptyArea: false,
        hitRow: row,
        returnFocusKey: row.key,
        openedByKeyboard: true,
      });
    },
    [isRowSelected, rowRefs, selectSingleRow, setAnchorKey, setFocusedKey],
  );

  const contextMenuEntries = useMemo(() => {
    if (!contextMenu) return [];
    const hitRow = contextMenu.hitRow;
    const hitObjectId = hitRow?.kind === "object" ? hitRow.id : null;
    const hitTableId =
      hitRow?.kind === "table" ? hitRow.id : hitRow?.kind === "table-cell" ? hitRow.tableId : null;
    const hasAppHandler = Boolean(onContextAction);

    return buildSharedContextMenu({
      surface: "layers",
      document: doc,
      selectedIds,
      selectedGroupIds,
      hitObjectId,
      hitTargetKind: hitRow?.kind ?? null,
      hitTableId,
      emptyArea: contextMenu.emptyArea,
      editingGroupId,
      hasClipboard,
      canUndo,
      canRedo,
      canAddSnippet: hasAppHandler,
      canEditTable: hasAppHandler,
      canAlignArea: hasAppHandler,
      canResetAspect: hasAppHandler,
    });
  }, [
    canRedo,
    canUndo,
    contextMenu,
    doc,
    editingGroupId,
    hasClipboard,
    onContextAction,
    selectedGroupIds,
    selectedIds,
  ]);

  const handleContextMenuSelect = useCallback(
    (event: CanvasContextMenuActionEvent) => {
      const state = store.getState();
      const topIds = getSelectedTopIds();
      const ids = state.selectedIds;

      switch (event.actionId) {
        case "cut":
          reportFailure(state.cutObjects(topIds));
          return;
        case "copy":
          reportFailure(state.copyObjects(topIds));
          return;
        case "paste":
        case "paste-at":
          reportFailure(state.pasteObjects());
          return;
        case "duplicate":
          reportFailure(state.duplicateObjects(topIds));
          return;
        case "delete":
          handleDeleteSelection();
          return;
        case "select-all":
          selectAllInCurrentScope(contextMenu?.emptyArea ? null : contextMenu?.hitRow);
          return;
        case "undo": {
          const res = state.undo();
          if (!res.ok && res.code !== "HISTORY_EMPTY") reportFailure(res);
          return;
        }
        case "redo": {
          const res = state.redo();
          if (!res.ok && res.code !== "HISTORY_EMPTY") reportFailure(res);
          return;
        }
        case "rename": {
          const target =
            singleRenameableRow ??
            (contextMenu?.hitRow && contextMenu.hitRow.kind !== "table-cell"
              ? contextMenu.hitRow
              : null);
          if (target) startRenameRow(target);
          return;
        }
        case "auto-fit": {
          const { targetIds, nextEnabled } = resolveAutoFitToggleTarget(
            state.document,
            ids,
            state.selectedGroupIds,
          );
          if (targetIds.length === 0) return;
          reportFailure(state.setObjectsAutoFit(targetIds, nextEnabled));
          return;
        }
        case "enter-group":
          if (event.meta?.groupId) handleEnterGroupEdit(event.meta.groupId);
          return;
        case "exit-group":
          state.exitGroupEdit();
          return;
        case "group":
          handleGroupSelection();
          return;
        case "ungroup":
          if (event.meta?.groupId) reportFailure(state.ungroup(event.meta.groupId));
          else handleUngroupSelection();
          return;
        case "link-content":
          reportFailure(state.linkObjects(ids));
          return;
        case "unlink-content":
          reportFailure(state.unlinkObjects(ids));
          return;
        case "order-front":
          handleMoveZOrder("front");
          return;
        case "order-forward":
          handleMoveZOrder("forward");
          return;
        case "order-backward":
          handleMoveZOrder("backward");
          return;
        case "order-back":
          handleMoveZOrder("back");
          return;
        case "align-left":
          reportFailure(state.alignObjects(ids, "left"));
          return;
        case "align-center-x":
          reportFailure(state.alignObjects(ids, "center_x"));
          return;
        case "align-right":
          reportFailure(state.alignObjects(ids, "right"));
          return;
        case "align-top":
          reportFailure(state.alignObjects(ids, "top"));
          return;
        case "align-center-y":
          reportFailure(state.alignObjects(ids, "center_y"));
          return;
        case "align-bottom":
          reportFailure(state.alignObjects(ids, "bottom"));
          return;
        case "distribute-horizontal":
          reportFailure(state.distributeObjects(ids, "horizontal"));
          return;
        case "distribute-vertical":
          reportFailure(state.distributeObjects(ids, "vertical"));
          return;
        case "flip-h":
          reportFailure(state.flipObjects(ids, "x"));
          return;
        case "flip-v":
          reportFailure(state.flipObjects(ids, "y"));
          return;
        case "show":
          handleSetSelectionVisible(true);
          return;
        case "hide":
          handleSetSelectionVisible(false);
          return;
        case "lock":
          handleSetSelectionLocked(true);
          return;
        case "unlock":
          handleSetSelectionLocked(false);
          return;
        case "add-snippet":
        case "table-merge":
        case "table-split":
        case "table-edit":
        case "align-area-center":
        case "align-area-middle":
        case "align-tape-start":
        case "align-tape-end":
        case "reset-aspect":
        case "edit-text":
        case "fit":
        case "auto-length":
          onContextAction?.(event);
          return;
        default: {
          const _exhaustive: never = event.actionId;
          void _exhaustive;
        }
      }
    },
    [
      contextMenu,
      getSelectedTopIds,
      handleDeleteSelection,
      handleEnterGroupEdit,
      handleGroupSelection,
      handleMoveZOrder,
      handleSetSelectionLocked,
      handleSetSelectionVisible,
      handleUngroupSelection,
      onContextAction,
      reportFailure,
      selectAllInCurrentScope,
      singleRenameableRow,
      startRenameRow,
      store,
    ],
  );

  return {
    contextMenu,
    contextMenuEntries,
    closeContextMenu,
    handleRowContextMenu,
    handleEmptyContextMenu,
    openContextMenuFromKeyboard,
    handleContextMenuSelect,
  };
}
