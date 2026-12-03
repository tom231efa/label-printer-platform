import { useCallback, useState } from "react";
import {
  type GroupZOrderDirection,
  getGroupZBand,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { UnifiedEditorStoreApi, UnifiedMutationResult } from "../../store/index.ts";
import {
  type FlattenedLayerRow,
  resolveGroupDisplayName,
  resolveTableDisplayName,
  resolveUnifiedObjectDisplayName,
} from "./layer-tree-utils.ts";
import type { SelectedLayerUnitBreakdown } from "./use-layer-tree-selection.ts";

export interface UseLayerTreeActionsParams {
  readonly store: UnifiedEditorStoreApi;
  readonly doc: UnifiedDocument;
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly getSelectedUnitBreakdown: () => SelectedLayerUnitBreakdown;
  readonly getSelectedTopIds: () => string[];
  readonly reportFailure: <T>(res: UnifiedMutationResult<T>) => boolean;
}

export function useLayerTreeActions({
  store,
  doc,
  selectedIds,
  selectedGroupIds,
  getSelectedUnitBreakdown,
  getSelectedTopIds,
  reportFailure,
}: UseLayerTreeActionsParams) {
  const [renamingKey, setRenamingKey] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [renameInitial, setRenameInitial] = useState("");

  const handleEnterGroupEdit = useCallback(
    (groupId: string) => {
      const res = store.getState().enterGroupEdit(groupId);
      if (reportFailure(res)) {
        const target = store.getState().document.groups.find((g) => g.id === groupId);
        if (target?.collapsed) store.getState().setGroupCollapsed(groupId, false);
      }
    },
    [reportFailure, store],
  );

  const startRenameRow = useCallback((row: FlattenedLayerRow) => {
    if (row.kind === "table-cell") return;
    const initial =
      row.kind === "group"
        ? resolveGroupDisplayName(row.group)
        : row.kind === "table"
          ? resolveTableDisplayName(row.table)
          : resolveUnifiedObjectDisplayName(row.object);
    setRenamingKey(row.key);
    setRenameDraft(initial);
    setRenameInitial(initial);
  }, []);

  const commitRenameRow = useCallback(
    (row: FlattenedLayerRow) => {
      const trimmed = renameDraft.trim();
      setRenamingKey(null);
      if (!trimmed || trimmed === renameInitial) return;
      if (row.kind === "group") reportFailure(store.getState().renameGroup(row.id, trimmed));
      else if (row.kind === "table") reportFailure(store.getState().renameTable(row.id, trimmed));
      else if (row.kind === "object") reportFailure(store.getState().renameObject(row.id, trimmed));
    },
    [renameDraft, renameInitial, reportFailure, store],
  );

  const cancelRenameRow = useCallback(() => {
    setRenamingKey(null);
  }, []);

  const handleDoubleClickRow = useCallback(
    (row: FlattenedLayerRow) => {
      if (row.kind === "group") handleEnterGroupEdit(row.id);
      else if (row.kind === "object" || row.kind === "table") startRenameRow(row);
    },
    [handleEnterGroupEdit, startRenameRow],
  );

  const handleToggleCollapse = useCallback(
    (row: Extract<FlattenedLayerRow, { kind: "group" | "table" }>) => {
      if (row.kind === "group") reportFailure(store.getState().toggleGroupCollapsed(row.id));
      else reportFailure(store.getState().setTableCollapsed(row.id, !row.collapsed));
    },
    [reportFailure, store],
  );

  const handleToggleVisible = useCallback(
    (row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>) => {
      if (row.kind === "group")
        reportFailure(store.getState().setGroupVisible(row.id, !row.ownVisible));
      else if (row.kind === "table") {
        reportFailure(store.getState().setTableVisible(row.id, !row.ownVisible));
      } else reportFailure(store.getState().setObjectsVisible([row.id], !row.ownVisible));
    },
    [reportFailure, store],
  );

  const handleToggleLocked = useCallback(
    (row: Extract<FlattenedLayerRow, { kind: "group" | "table" | "object" }>) => {
      if (row.kind === "group")
        reportFailure(store.getState().setGroupLocked(row.id, !row.ownLocked));
      else if (row.kind === "table") {
        reportFailure(store.getState().setTableLocked(row.id, !row.ownLocked));
      } else reportFailure(store.getState().setObjectsLocked([row.id], !row.ownLocked));
    },
    [reportFailure, store],
  );

  const applySelectionFlag = useCallback(
    (kind: "lock" | "visible", nextValue: boolean) => {
      const { topGroupIds, standaloneTableIds, standaloneObjectIds } = getSelectedUnitBreakdown();
      const totalCalls =
        topGroupIds.length + standaloneTableIds.length + (standaloneObjectIds.length > 0 ? 1 : 0);
      if (totalCalls === 0) return;

      const runMutations = (): boolean => {
        for (const gid of topGroupIds) {
          const res =
            kind === "lock"
              ? store.getState().setGroupLocked(gid, nextValue)
              : store.getState().setGroupVisible(gid, nextValue);
          if (!reportFailure(res)) return false;
        }
        for (const tid of standaloneTableIds) {
          const res =
            kind === "lock"
              ? store.getState().setTableLocked(tid, nextValue)
              : store.getState().setTableVisible(tid, nextValue);
          if (!reportFailure(res)) return false;
        }
        if (standaloneObjectIds.length > 0) {
          const res =
            kind === "lock"
              ? store.getState().setObjectsLocked(standaloneObjectIds, nextValue)
              : store.getState().setObjectsVisible(standaloneObjectIds, nextValue);
          if (!reportFailure(res)) return false;
        }
        return true;
      };

      if (totalCalls === 1) {
        runMutations();
        return;
      }

      store.getState().beginTransaction(kind === "lock" ? "layer-lock" : "layer-visibility");
      if (runMutations()) store.getState().commitTransaction();
      else store.getState().cancelTransaction();
    },
    [getSelectedUnitBreakdown, reportFailure, store],
  );

  const handleSetSelectionLocked = useCallback(
    (locked: boolean) => applySelectionFlag("lock", locked),
    [applySelectionFlag],
  );

  const handleSetSelectionVisible = useCallback(
    (visible: boolean) => applySelectionFlag("visible", visible),
    [applySelectionFlag],
  );

  const handleGroupSelection = useCallback(() => {
    reportFailure(store.getState().createGroup(getSelectedTopIds()));
  }, [getSelectedTopIds, reportFailure, store]);

  const handleUngroupSelection = useCallback(() => {
    reportFailure(store.getState().ungroupSelection());
  }, [reportFailure, store]);

  const handleMoveZOrder = useCallback(
    (direction: GroupZOrderDirection) => {
      const { topGroupIds, standaloneTableIds, standaloneObjectIds } = getSelectedUnitBreakdown();
      const onlyGroups =
        topGroupIds.length > 0 &&
        standaloneTableIds.length === 0 &&
        standaloneObjectIds.length === 0;

      if (onlyGroups && topGroupIds.length === 1 && topGroupIds[0]) {
        reportFailure(store.getState().moveGroupZOrder(topGroupIds[0], direction));
        return;
      }
      if (onlyGroups && topGroupIds.length > 1) {
        const sorted = [...topGroupIds].sort((a, b) => {
          const ba = getGroupZBand(doc, a)?.maxIndex ?? 0;
          const bb = getGroupZBand(doc, b)?.maxIndex ?? 0;
          return direction === "front" || direction === "forward" ? bb - ba : ba - bb;
        });
        store.getState().beginTransaction("layer-zorder");
        let ok = true;
        for (const gid of sorted) {
          const res = store.getState().moveGroupZOrder(gid, direction);
          if (!res.ok) {
            reportFailure(res);
            ok = false;
            break;
          }
        }
        if (ok) store.getState().commitTransaction();
        else store.getState().cancelTransaction();
        return;
      }
      if (selectedIds.length > 0) {
        reportFailure(store.getState().reorderObjects(selectedIds, direction));
      } else if (selectedGroupIds.length === 1 && selectedGroupIds[0]) {
        reportFailure(store.getState().moveGroupZOrder(selectedGroupIds[0], direction));
      }
    },
    [doc, getSelectedUnitBreakdown, reportFailure, selectedGroupIds, selectedIds, store],
  );

  const handleDeleteSelection = useCallback(() => {
    const targets = getSelectedTopIds();
    if (targets.length > 0) reportFailure(store.getState().removeObjects(targets));
  }, [getSelectedTopIds, reportFailure, store]);

  return {
    renamingKey,
    renameDraft,
    setRenameDraft,
    handleEnterGroupEdit,
    startRenameRow,
    commitRenameRow,
    cancelRenameRow,
    handleDoubleClickRow,
    handleToggleCollapse,
    handleToggleVisible,
    handleToggleLocked,
    handleSetSelectionLocked,
    handleSetSelectionVisible,
    handleGroupSelection,
    handleUngroupSelection,
    handleMoveZOrder,
    handleDeleteSelection,
  };
}
