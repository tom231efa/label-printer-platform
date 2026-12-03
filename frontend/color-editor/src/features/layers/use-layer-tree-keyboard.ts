import { type KeyboardEvent, useCallback } from "react";
import type { GroupZOrderDirection } from "../../model/index.ts";
import type { UnifiedEditorStoreApi, UnifiedMutationResult } from "../../store/index.ts";
import type { FlattenedLayerRow } from "./layer-tree-utils.ts";

export interface UseLayerTreeKeyboardParams {
  readonly store: UnifiedEditorStoreApi;
  readonly flatRows: readonly FlattenedLayerRow[];
  readonly editingGroupId: string | null;
  readonly renamingKey: string | null;
  readonly focusRowElement: (key: string) => void;
  readonly setAnchorKey: (key: string) => void;
  readonly selectSingleRow: (row: FlattenedLayerRow) => void;
  readonly toggleRowSelection: (row: FlattenedLayerRow) => void;
  readonly selectRangeToRow: (row: FlattenedLayerRow) => void;
  readonly selectAllInCurrentScope: (focusedRow?: FlattenedLayerRow | null) => void;
  readonly onOpenContextMenu: (row: FlattenedLayerRow) => void;
  readonly startRenameRow: (row: FlattenedLayerRow) => void;
  readonly handleEnterGroupEdit: (groupId: string) => void;
  readonly handleGroupSelection: () => void;
  readonly handleUngroupSelection: () => void;
  readonly handleMoveZOrder: (direction: GroupZOrderDirection) => void;
  readonly handleDeleteSelection: () => void;
  readonly reportFailure: <T>(res: UnifiedMutationResult<T>) => boolean;
}

export function useLayerTreeKeyboard({
  store,
  flatRows,
  editingGroupId,
  renamingKey,
  focusRowElement,
  setAnchorKey,
  selectSingleRow,
  toggleRowSelection,
  selectRangeToRow,
  selectAllInCurrentScope,
  onOpenContextMenu,
  startRenameRow,
  handleEnterGroupEdit,
  handleGroupSelection,
  handleUngroupSelection,
  handleMoveZOrder,
  handleDeleteSelection,
  reportFailure,
}: UseLayerTreeKeyboardParams) {
  return useCallback(
    (row: FlattenedLayerRow, e: KeyboardEvent<HTMLDivElement>) => {
      if (e.defaultPrevented || e.nativeEvent.isComposing) return;
      if (renamingKey !== null) return;
      const idx = flatRows.findIndex((r) => r.key === row.key);
      if (idx < 0) return;
      const mod = e.ctrlKey || e.metaKey;

      if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey && !mod && !e.altKey)) {
        e.preventDefault();
        e.stopPropagation();
        onOpenContextMenu(row);
        return;
      }

      if (mod && e.key.toLowerCase() === "g") {
        e.preventDefault();
        e.stopPropagation();
        if (e.shiftKey) handleUngroupSelection();
        else handleGroupSelection();
        return;
      }

      if (mod && (e.key === "]" || e.key === "[")) {
        e.preventDefault();
        e.stopPropagation();
        const dir: GroupZOrderDirection =
          e.key === "]" ? (e.shiftKey ? "front" : "forward") : e.shiftKey ? "back" : "backward";
        handleMoveZOrder(dir);
        return;
      }

      if (mod && e.key.toLowerCase() === "a") {
        e.preventDefault();
        e.stopPropagation();
        selectAllInCurrentScope(row);
        return;
      }

      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        const nextIdx =
          e.key === "ArrowDown" ? Math.min(flatRows.length - 1, idx + 1) : Math.max(0, idx - 1);
        const nextRow = flatRows[nextIdx];
        if (!nextRow) return;
        focusRowElement(nextRow.key);
        if (e.shiftKey && nextRow.kind !== "table-cell") {
          selectRangeToRow(nextRow);
        } else {
          setAnchorKey(nextRow.key);
          selectSingleRow(nextRow);
        }
        return;
      }

      if (e.key === "Home" || e.key === "End") {
        e.preventDefault();
        e.stopPropagation();
        const target = e.key === "Home" ? flatRows[0] : flatRows[flatRows.length - 1];
        if (!target) return;
        focusRowElement(target.key);
        if (e.shiftKey && target.kind !== "table-cell") {
          selectRangeToRow(target);
        } else {
          setAnchorKey(target.key);
          selectSingleRow(target);
        }
        return;
      }

      if (e.key === "ArrowRight") {
        e.preventDefault();
        e.stopPropagation();
        if (row.kind === "group") {
          if (row.collapsed) {
            reportFailure(store.getState().setGroupCollapsed(row.id, false));
          } else {
            const next = flatRows[idx + 1];
            if (next && next.depth > row.depth) {
              focusRowElement(next.key);
              setAnchorKey(next.key);
              selectSingleRow(next);
            }
          }
        } else if (row.kind === "table") {
          if (row.collapsed) {
            reportFailure(store.getState().setTableCollapsed(row.id, false));
          } else {
            const next = flatRows[idx + 1];
            if (next && next.kind === "table-cell" && next.tableId === row.id) {
              focusRowElement(next.key);
              selectSingleRow(next);
            }
          }
        }
        return;
      }

      if (e.key === "ArrowLeft") {
        e.preventDefault();
        e.stopPropagation();
        if (row.kind === "group" && !row.collapsed) {
          reportFailure(store.getState().setGroupCollapsed(row.id, true));
          return;
        }
        if (row.kind === "table" && !row.collapsed) {
          reportFailure(store.getState().setTableCollapsed(row.id, true));
          return;
        }
        if (row.parentId !== null) {
          const parentKey =
            row.kind === "table-cell" ? `table:${row.tableId}` : `group:${row.parentId}`;
          const parentRow = flatRows.find((r) => r.key === parentKey);
          if (parentRow) {
            focusRowElement(parentRow.key);
            setAnchorKey(parentRow.key);
            selectSingleRow(parentRow);
          }
        }
        return;
      }

      if (e.key === "F2" && !mod && !e.altKey) {
        e.preventDefault();
        e.stopPropagation();
        startRenameRow(row);
        return;
      }

      if (e.key === "Enter" && !mod && !e.altKey) {
        e.preventDefault();
        e.stopPropagation();
        if (row.kind === "group") {
          handleEnterGroupEdit(row.id);
        } else if (row.kind === "table") {
          reportFailure(store.getState().setTableCollapsed(row.id, !row.collapsed));
        } else if (row.kind === "table-cell") {
          selectSingleRow(row);
        }
        return;
      }

      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        if (editingGroupId !== null) store.getState().exitGroupEdit();
        else store.getState().clearSelection();
        return;
      }

      if ((e.key === "Delete" || e.key === "Backspace") && !mod && !e.altKey) {
        e.preventDefault();
        e.stopPropagation();
        handleDeleteSelection();
        return;
      }

      if (e.key === " " && !e.altKey) {
        e.preventDefault();
        e.stopPropagation();
        if (mod) {
          toggleRowSelection(row);
        } else {
          selectSingleRow(row);
        }
      }
    },
    [
      editingGroupId,
      flatRows,
      focusRowElement,
      handleDeleteSelection,
      handleEnterGroupEdit,
      handleGroupSelection,
      handleMoveZOrder,
      handleUngroupSelection,
      onOpenContextMenu,
      renamingKey,
      reportFailure,
      selectAllInCurrentScope,
      selectRangeToRow,
      selectSingleRow,
      setAnchorKey,
      startRenameRow,
      store,
      toggleRowSelection,
    ],
  );
}
