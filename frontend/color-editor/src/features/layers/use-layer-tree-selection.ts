import { type MouseEvent, type RefObject, useCallback, useMemo, useState } from "react";
import { getGroupAncestors, getGroupObjects, type UnifiedDocument } from "../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import { type FlattenedLayerRow, makeTableCellRowKey } from "./layer-tree-utils.ts";

export interface SelectedLayerUnitBreakdown {
  readonly topGroupIds: readonly string[];
  readonly standaloneTableIds: readonly string[];
  readonly standaloneObjectIds: readonly string[];
}

export interface UseLayerTreeSelectionParams {
  readonly store: UnifiedEditorStoreApi;
  readonly doc: UnifiedDocument;
  readonly flatRows: readonly FlattenedLayerRow[];
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly editingGroupId: string | null;
  readonly selectedTableId: string | null;
  readonly selectedTableCell: { readonly row: number; readonly col: number } | null;
  readonly rowRefs: RefObject<Map<string, HTMLDivElement>>;
}

/**
 * Applies a mixed layer selection of top-level groups and standalone objects to the unified store
 * without losing `selectedGroupIds`.
 */
export function applyLayerSelection(
  store: UnifiedEditorStoreApi,
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  rawGroupIds: readonly string[],
  rawStandaloneIds: readonly string[],
): void {
  const existingGroupIds = new Set(doc.groups.map((g) => g.id));
  const uniqueGroups: string[] = [];
  const seenGroups = new Set<string>();
  for (const gid of rawGroupIds) {
    if (existingGroupIds.has(gid) && !seenGroups.has(gid)) {
      seenGroups.add(gid);
      uniqueGroups.push(gid);
    }
  }
  const topGroups = uniqueGroups.filter((gid) => {
    const g = doc.groups.find((node) => node.id === gid);
    return g
      ? !getGroupAncestors(doc.groups, g.parent_id).some((a) => seenGroups.has(a.id))
      : false;
  });

  const coveredObjIds = new Set<string>();
  for (const gid of topGroups) {
    for (const member of getGroupObjects(doc, gid)) {
      coveredObjIds.add(member.id);
    }
  }

  const existingObjIds = new Set(doc.objects.map((o) => o.id));
  const standalone: string[] = [];
  const seenObjs = new Set<string>();
  for (const oid of rawStandaloneIds) {
    if (existingObjIds.has(oid) && !coveredObjIds.has(oid) && !seenObjs.has(oid)) {
      seenObjs.add(oid);
      standalone.push(oid);
    }
  }

  const state = store.getState();
  if (topGroups.length === 0 && standalone.length === 0) {
    state.clearSelection();
    return;
  }
  if (topGroups.length === 0) {
    state.setSelectedIds(standalone);
    return;
  }

  const [firstGroup, ...restGroups] = topGroups;
  if (firstGroup) state.selectGroup(firstGroup);
  for (const gid of restGroups) {
    store.getState().selectGroup(gid, { additive: true });
  }
  for (const oid of standalone) {
    store.getState().selectObject(oid, { additive: true });
  }
}

export function useLayerTreeSelection({
  store,
  doc,
  flatRows,
  selectedIds,
  selectedGroupIds,
  editingGroupId,
  selectedTableId,
  selectedTableCell,
  rowRefs,
}: UseLayerTreeSelectionParams) {
  const [focusedKey, setFocusedKey] = useState<string | null>(null);
  const [anchorKey, setAnchorKey] = useState<string | null>(null);

  const selectedIdSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const selectedGroupSet = useMemo(() => new Set(selectedGroupIds), [selectedGroupIds]);

  const ancestorSelectedObjIds = useMemo(() => {
    const covered = new Set<string>();
    for (const gid of selectedGroupIds) {
      for (const obj of getGroupObjects(doc, gid)) {
        covered.add(obj.id);
      }
    }
    return covered;
  }, [doc, selectedGroupIds]);

  const isRowSelected = useCallback(
    (row: FlattenedLayerRow): boolean => {
      if (row.kind === "group") return selectedGroupSet.has(row.id);
      if (row.kind === "table") {
        if (selectedTableId === row.id && selectedTableCell === null) return true;
        return (
          row.objectIds.length > 0 &&
          row.objectIds.every((id) => selectedIdSet.has(id)) &&
          !row.objectIds.every((id) => ancestorSelectedObjIds.has(id)) &&
          selectedTableCell === null
        );
      }
      if (row.kind === "table-cell") {
        return (
          selectedTableId === row.tableId &&
          selectedTableCell !== null &&
          selectedTableCell.row === row.cell.row &&
          selectedTableCell.col === row.cell.col
        );
      }
      return selectedIdSet.has(row.id) && !ancestorSelectedObjIds.has(row.id);
    },
    [selectedGroupSet, selectedIdSet, selectedTableId, selectedTableCell, ancestorSelectedObjIds],
  );

  const isRowAncestorSelected = useCallback(
    (row: FlattenedLayerRow): boolean => {
      if (row.kind === "group") {
        return getGroupAncestors(doc.groups, row.parentId).some((a) => selectedGroupSet.has(a.id));
      }
      if (row.kind === "object") return ancestorSelectedObjIds.has(row.id);
      if (row.kind === "table") {
        return (
          row.objectIds.length > 0 && row.objectIds.every((id) => ancestorSelectedObjIds.has(id))
        );
      }
      return selectedTableId === row.tableId && selectedTableCell === null;
    },
    [doc.groups, selectedGroupSet, ancestorSelectedObjIds, selectedTableId, selectedTableCell],
  );

  const primarySelectedRowKey = useMemo(() => {
    if (selectedTableId && selectedTableCell) {
      const cellKey = makeTableCellRowKey(
        selectedTableId,
        selectedTableCell.row,
        selectedTableCell.col,
      );
      if (flatRows.some((r) => r.key === cellKey)) return cellKey;
    }
    if (selectedTableId && flatRows.some((r) => r.key === `table:${selectedTableId}`)) {
      return `table:${selectedTableId}`;
    }
    if (selectedGroupIds[0] && flatRows.some((r) => r.key === `group:${selectedGroupIds[0]}`)) {
      return `group:${selectedGroupIds[0]}`;
    }
    if (selectedIds[0] && flatRows.some((r) => r.key === `object:${selectedIds[0]}`)) {
      return `object:${selectedIds[0]}`;
    }
    return flatRows[0]?.key ?? null;
  }, [flatRows, selectedGroupIds, selectedIds, selectedTableCell, selectedTableId]);

  const effectiveFocusedKey =
    focusedKey && flatRows.some((r) => r.key === focusedKey) ? focusedKey : primarySelectedRowKey;

  const focusRowElement = useCallback(
    (key: string) => {
      setFocusedKey(key);
      rowRefs.current.get(key)?.focus();
    },
    [rowRefs],
  );

  const exitEditingScopeIfOutside = useCallback(
    (parentId: string | null) => {
      if (editingGroupId === null || parentId === editingGroupId) return;
      if (
        parentId !== null &&
        getGroupAncestors(doc.groups, parentId).some((a) => a.id === editingGroupId)
      ) {
        return;
      }
      store.getState().exitAllGroupEdits();
    },
    [doc.groups, editingGroupId, store],
  );

  const selectSingleRow = useCallback(
    (row: FlattenedLayerRow) => {
      if (row.kind === "table-cell") {
        store.getState().selectTableCell(row.tableId, { row: row.cell.row, col: row.cell.col });
        return;
      }
      exitEditingScopeIfOutside(row.parentId);
      if (row.kind === "group") {
        store.getState().selectGroup(row.id);
      } else if (row.kind === "table") {
        store.getState().selectTable(row.id);
      } else {
        store.getState().selectObject(row.id);
      }
    },
    [exitEditingScopeIfOutside, store],
  );

  const selectRangeToRow = useCallback(
    (targetRow: FlattenedLayerRow) => {
      const anchor = anchorKey ?? effectiveFocusedKey;
      const startIdx = flatRows.findIndex((r) => r.key === anchor);
      const endIdx = flatRows.findIndex((r) => r.key === targetRow.key);
      if (startIdx < 0 || endIdx < 0) return;

      const slice = flatRows
        .slice(Math.min(startIdx, endIdx), Math.max(startIdx, endIdx) + 1)
        .filter((r) => r.kind !== "table-cell");
      if (slice.length === 0) return;

      const groupIds: string[] = [];
      const standaloneIds: string[] = [];
      for (const item of slice) {
        if (item.kind === "group") {
          groupIds.push(item.id);
        } else if (item.kind === "table") {
          standaloneIds.push(...item.objectIds);
        } else if (item.kind === "object") {
          standaloneIds.push(item.id);
        }
      }
      applyLayerSelection(store, doc, groupIds, standaloneIds);
    },
    [anchorKey, doc, effectiveFocusedKey, flatRows, store],
  );

  const toggleRowSelection = useCallback(
    (row: FlattenedLayerRow) => {
      if (row.kind === "table-cell") {
        store.getState().selectTableCell(row.tableId, { row: row.cell.row, col: row.cell.col });
        return;
      }

      const currentStandalone = selectedIds.filter((id) => !ancestorSelectedObjIds.has(id));

      if (row.kind === "group") {
        if (selectedGroupSet.has(row.id)) {
          const remainingGroups = selectedGroupIds.filter((id) => id !== row.id);
          applyLayerSelection(store, doc, remainingGroups, currentStandalone);
        } else {
          applyLayerSelection(store, doc, [...selectedGroupIds, row.id], currentStandalone);
        }
        return;
      }

      if (row.kind === "table") {
        const allSelected =
          row.objectIds.length > 0 &&
          row.objectIds.every((id) => selectedIdSet.has(id) && !ancestorSelectedObjIds.has(id));
        if (allSelected) {
          const drop = new Set(row.objectIds);
          applyLayerSelection(
            store,
            doc,
            selectedGroupIds,
            currentStandalone.filter((id) => !drop.has(id)),
          );
        } else {
          applyLayerSelection(store, doc, selectedGroupIds, [
            ...currentStandalone,
            ...row.objectIds,
          ]);
        }
        return;
      }

      if (ancestorSelectedObjIds.has(row.id)) {
        // Object is covered by a selected ancestor group: deselect covering groups and keep siblings.
        const ancestors = new Set(getGroupAncestors(doc.groups, row.parentId).map((a) => a.id));
        const coveringGroups = selectedGroupIds.filter((gid) => ancestors.has(gid));
        const remainingGroups = selectedGroupIds.filter((gid) => !ancestors.has(gid));
        const expandedSiblings: string[] = [];
        for (const gid of coveringGroups) {
          for (const member of getGroupObjects(doc, gid)) {
            if (member.id !== row.id) expandedSiblings.push(member.id);
          }
        }
        applyLayerSelection(store, doc, remainingGroups, [
          ...currentStandalone,
          ...expandedSiblings,
        ]);
        return;
      }

      if (selectedIdSet.has(row.id)) {
        applyLayerSelection(
          store,
          doc,
          selectedGroupIds,
          currentStandalone.filter((id) => id !== row.id),
        );
      } else {
        applyLayerSelection(store, doc, selectedGroupIds, [...currentStandalone, row.id]);
      }
    },
    [
      ancestorSelectedObjIds,
      doc,
      selectedGroupIds,
      selectedGroupSet,
      selectedIds,
      selectedIdSet,
      store,
    ],
  );

  const handleSelectRow = useCallback(
    (row: FlattenedLayerRow, e: MouseEvent) => {
      setFocusedKey(row.key);
      const isToggle = e.ctrlKey || e.metaKey;
      if (e.shiftKey && row.kind !== "table-cell") {
        selectRangeToRow(row);
        return;
      }
      setAnchorKey(row.key);
      if (isToggle) {
        toggleRowSelection(row);
        return;
      }
      selectSingleRow(row);
    },
    [selectRangeToRow, selectSingleRow, toggleRowSelection],
  );

  const selectAllInCurrentScope = useCallback(
    (focusedRow?: FlattenedLayerRow | null) => {
      const scopeParentId =
        editingGroupId !== null
          ? editingGroupId
          : focusedRow && focusedRow.kind !== "table-cell"
            ? focusedRow.parentId
            : null;
      const groupIds = doc.groups.filter((g) => g.parent_id === scopeParentId).map((g) => g.id);
      const standaloneIds = doc.objects
        .filter((o) => o.parent_id === scopeParentId)
        .map((o) => o.id);
      applyLayerSelection(store, doc, groupIds, standaloneIds);
    },
    [doc, editingGroupId, store],
  );

  const getSelectedUnitBreakdown = useCallback((): SelectedLayerUnitBreakdown => {
    const topGroupIds = selectedGroupIds.filter((gid) => {
      const g = doc.groups.find((node) => node.id === gid);
      return g
        ? !getGroupAncestors(doc.groups, g.parent_id).some((a) => selectedGroupSet.has(a.id))
        : false;
    });
    const standaloneTableIds: string[] = [];
    const standaloneObjectIds: string[] = [];
    const seenTables = new Set<string>();
    for (const id of selectedIds) {
      if (ancestorSelectedObjIds.has(id)) continue;
      const obj = doc.objects.find((o) => o.id === id);
      if (!obj) continue;
      if (obj.table_group) {
        if (!seenTables.has(obj.table_group)) {
          seenTables.add(obj.table_group);
          standaloneTableIds.push(obj.table_group);
        }
      } else {
        standaloneObjectIds.push(id);
      }
    }
    return { topGroupIds, standaloneTableIds, standaloneObjectIds };
  }, [
    ancestorSelectedObjIds,
    doc.groups,
    doc.objects,
    selectedGroupIds,
    selectedGroupSet,
    selectedIds,
  ]);

  const getSelectedTopIds = useCallback((): string[] => {
    const { topGroupIds, standaloneTableIds, standaloneObjectIds } = getSelectedUnitBreakdown();
    return [...topGroupIds, ...standaloneTableIds, ...standaloneObjectIds];
  }, [getSelectedUnitBreakdown]);

  const singleRenameableRow = useMemo((): FlattenedLayerRow | null => {
    if (
      selectedGroupIds.length === 1 &&
      selectedIds.every((id) => ancestorSelectedObjIds.has(id))
    ) {
      return flatRows.find((r) => r.kind === "group" && r.id === selectedGroupIds[0]) ?? null;
    }
    if (selectedTableId && selectedTableCell === null && selectedGroupIds.length === 0) {
      return flatRows.find((r) => r.kind === "table" && r.id === selectedTableId) ?? null;
    }
    if (selectedIds.length === 1 && selectedGroupIds.length === 0 && selectedTableId === null) {
      return flatRows.find((r) => r.kind === "object" && r.id === selectedIds[0]) ?? null;
    }
    return null;
  }, [
    ancestorSelectedObjIds,
    flatRows,
    selectedGroupIds,
    selectedIds,
    selectedTableCell,
    selectedTableId,
  ]);

  return {
    selectedIdSet,
    selectedGroupSet,
    ancestorSelectedObjIds,
    effectiveFocusedKey,
    setFocusedKey,
    setAnchorKey,
    focusRowElement,
    isRowSelected,
    isRowAncestorSelected,
    selectSingleRow,
    toggleRowSelection,
    selectRangeToRow,
    handleSelectRow,
    selectAllInCurrentScope,
    getSelectedUnitBreakdown,
    getSelectedTopIds,
    singleRenameableRow,
  };
}
