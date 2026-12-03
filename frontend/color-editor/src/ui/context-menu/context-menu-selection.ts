import {
  getGroupAncestors,
  getGroupObjects,
  getGroupZBand,
  isEffectivelyLocked,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableCellRef,
} from "../../model/index.ts";

export interface SelectionUnitsSummary {
  readonly allUnitKeys: Set<string>;
  readonly unlockedUnitKeys: Set<string>;
  readonly childGroupIds: Set<string>;
  readonly allOwnLocked: boolean;
  readonly allOwnHidden: boolean;
}

export interface TableContextSummary {
  readonly tableId: string;
  readonly locked: boolean;
  readonly canMerge: boolean;
  readonly canSplit: boolean;
  readonly cells: readonly UnifiedTableCellRef[];
  readonly mergeTipKey?: string;
  readonly splitTipKey?: string;
  readonly editTipKey?: string;
}

export function findChildGroupInScope(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  obj: Pick<UnifiedObject, "parent_id">,
  editingGroupId: string | null,
): string | null {
  if (obj.parent_id === null || obj.parent_id === editingGroupId) {
    return null;
  }
  const ancestors = getGroupAncestors(doc.groups, obj.parent_id);
  if (ancestors.length === 0) return null;
  if (editingGroupId === null) {
    return ancestors[ancestors.length - 1]?.id ?? null;
  }
  const scopeIdx = ancestors.findIndex((g) => g.id === editingGroupId);
  if (scopeIdx <= 0) return null;
  return ancestors[scopeIdx - 1]?.id ?? null;
}

export function canMoveSelectedZOrder(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  selectedSet: ReadonlySet<string>,
  selectedGroupIds: readonly string[],
  direction: "front" | "forward" | "backward" | "back",
): boolean {
  const { objects } = doc;
  if (objects.length <= 1 || selectedSet.size === 0 || selectedSet.size >= objects.length) {
    return false;
  }
  const indices: number[] = [];
  const parentIds = new Set<string | null>();
  objects.forEach((obj, i) => {
    if (selectedSet.has(obj.id)) {
      indices.push(i);
      parentIds.add(obj.parent_id);
    }
  });
  if (indices.length === 0) return false;
  const minIdx = indices[0] ?? 0;
  const maxIdx = indices[indices.length - 1] ?? 0;

  let boundMin = 0;
  let boundMax = objects.length - 1;
  if (selectedGroupIds.length === 0 && parentIds.size === 1) {
    const singleParent = [...parentIds][0] ?? null;
    if (singleParent !== null) {
      const band = getGroupZBand(doc, singleParent);
      if (band) {
        boundMin = band.minIndex;
        boundMax = band.maxIndex;
      }
    }
  }

  if (direction === "front" || direction === "forward") {
    return maxIdx < boundMax;
  }
  return minIdx > boundMin;
}

export function countCanvasSelectionUnits(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  selectedObjects: readonly UnifiedObject[],
  unlockedObjects: readonly UnifiedObject[],
  editingGroupId: string | null,
): SelectionUnitsSummary {
  const allUnitKeys = new Set<string>();
  const childGroupIds = new Set<string>();
  for (const obj of selectedObjects) {
    const childGroup = findChildGroupInScope(doc, obj, editingGroupId);
    if (childGroup !== null) {
      allUnitKeys.add(`g:${childGroup}`);
      childGroupIds.add(childGroup);
    } else {
      allUnitKeys.add(`o:${obj.id}`);
    }
  }
  const unlockedUnitKeys = new Set<string>();
  for (const obj of unlockedObjects) {
    const childGroup = findChildGroupInScope(doc, obj, editingGroupId);
    unlockedUnitKeys.add(childGroup !== null ? `g:${childGroup}` : `o:${obj.id}`);
  }
  const allOwnLocked = selectedObjects.length > 0 && unlockedObjects.length === 0;
  const allOwnHidden = selectedObjects.length > 0 && selectedObjects.every((o) => !o.visible);
  return { allUnitKeys, unlockedUnitKeys, childGroupIds, allOwnLocked, allOwnHidden };
}

export function countLayerSelectionUnits(
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  selectedObjects: readonly UnifiedObject[],
  rawSelectedGroupIds: readonly string[],
): SelectionUnitsSummary {
  const groupSet = new Set(rawSelectedGroupIds);
  const topGroups = rawSelectedGroupIds.filter((gid) => {
    const g = doc.groups.find((node) => node.id === gid);
    return g ? !getGroupAncestors(doc.groups, g.parent_id).some((a) => groupSet.has(a.id)) : false;
  });

  const coveredObjIds = new Set<string>();
  const allUnitKeys = new Set<string>();
  const unlockedUnitKeys = new Set<string>();
  const childGroupIds = new Set<string>(topGroups);
  const unitOwnLocked: boolean[] = [];
  const unitOwnHidden: boolean[] = [];

  for (const gid of topGroups) {
    const g = doc.groups.find((node) => node.id === gid);
    if (!g) continue;
    allUnitKeys.add(`g:${gid}`);
    const members = getGroupObjects(doc, gid);
    for (const m of members) coveredObjIds.add(m.id);
    if (!isEffectivelyLocked(doc, g)) {
      unlockedUnitKeys.add(`g:${gid}`);
    }
    unitOwnLocked.push(g.locked);
    unitOwnHidden.push(!g.visible);
  }

  const seenTables = new Set<string>();
  for (const obj of selectedObjects) {
    if (coveredObjIds.has(obj.id)) continue;
    if (obj.table_group) {
      if (seenTables.has(obj.table_group)) continue;
      seenTables.add(obj.table_group);
      allUnitKeys.add(`t:${obj.table_group}`);
      const tableMembers = doc.objects.filter((o) => o.table_group === obj.table_group);
      const anyUnlocked = tableMembers.some((o) => !isEffectivelyLocked(doc, o));
      if (anyUnlocked) unlockedUnitKeys.add(`t:${obj.table_group}`);
      unitOwnLocked.push(tableMembers.length > 0 && tableMembers.every((o) => o.locked));
      unitOwnHidden.push(tableMembers.length > 0 && tableMembers.every((o) => !o.visible));
    } else {
      allUnitKeys.add(`o:${obj.id}`);
      if (!isEffectivelyLocked(doc, obj)) unlockedUnitKeys.add(`o:${obj.id}`);
      unitOwnLocked.push(obj.locked);
      unitOwnHidden.push(!obj.visible);
    }
  }

  return {
    allUnitKeys,
    unlockedUnitKeys,
    childGroupIds,
    allOwnLocked: unitOwnLocked.length > 0 && unitOwnLocked.every(Boolean),
    allOwnHidden: unitOwnHidden.length > 0 && unitOwnHidden.every(Boolean),
  };
}

export function inspectTableContext(
  doc: UnifiedDocument,
  selectedObjects: readonly UnifiedObject[],
  hitObject: UnifiedObject | null,
  explicitTableId: string | null,
): TableContextSummary | null {
  const tableId = explicitTableId ?? hitObject?.table_group ?? null;
  if (!tableId) return null;
  const table = doc.table_groups.find((entry) => entry.id === tableId);
  if (!table || selectedObjects.length === 0) return null;
  if (!selectedObjects.every((o) => o.table_group === tableId)) return null;

  const tableObjects = doc.objects.filter((o) => o.table_group === tableId);
  const locked = tableObjects.some((o) => isEffectivelyLocked(doc, o));
  const rotated = tableObjects.some((o) => Math.abs(o.rotation_deg % 360) > 1e-4);

  const cellKeySet = new Set<string>();
  const cells: UnifiedTableCellRef[] = [];
  for (const obj of selectedObjects) {
    if (!obj.table_cell) continue;
    const key = `${String(obj.table_cell.row)}:${String(obj.table_cell.col)}`;
    if (cellKeySet.has(key)) continue;
    cellKeySet.add(key);
    cells.push(obj.table_cell);
  }

  const canMerge = !locked && !rotated && cells.length >= 2;
  const splitTargetCells =
    cells.length > 0 ? cells : hitObject?.table_cell ? [hitObject.table_cell] : [];
  const canSplit =
    !locked &&
    !rotated &&
    table.cells.some(
      (cell) =>
        splitTargetCells.some((ref) => ref.row === cell.row && ref.col === cell.col) &&
        (cell.rowspan > 1 || cell.colspan > 1),
    );

  return {
    tableId,
    locked,
    canMerge,
    canSplit,
    cells: splitTargetCells,
    mergeTipKey: canMerge
      ? undefined
      : locked
        ? "canvas.menu.tableLockedTip"
        : rotated
          ? "canvas.menu.tableRotatedTip"
          : "canvas.menu.tableSelectCellsTip",
    splitTipKey: canSplit
      ? undefined
      : locked
        ? "canvas.menu.tableLockedTip"
        : rotated
          ? "canvas.menu.tableRotatedTip"
          : "canvas.menu.tableNotMergedTip",
    editTipKey: locked ? "canvas.menu.tableLockedTip" : undefined,
  };
}
