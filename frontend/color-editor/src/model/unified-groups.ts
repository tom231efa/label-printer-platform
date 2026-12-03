import {
  UNIFIED_MAX_GROUP_COUNT,
  UNIFIED_MAX_GROUP_DEPTH,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableGroup,
} from "./unified-schema.ts";

export interface GroupZBand {
  minIndex: number;
  maxIndex: number;
  count: number;
}

export type GroupTreeViolationCode =
  | "GROUP_COUNT_EXCEEDED"
  | "GROUP_ID_DUPLICATE"
  | "GROUP_PARENT_NOT_FOUND"
  | "GROUP_CYCLE_DETECTED"
  | "GROUP_MAX_DEPTH_EXCEEDED"
  | "OBJECT_PARENT_NOT_FOUND"
  | "GROUP_Z_BAND_NOT_CONTIGUOUS";

export interface GroupTreeViolation {
  code: GroupTreeViolationCode;
  groupId?: string;
  objectId?: string;
  depth?: number;
}

export interface GroupMutationResult {
  groups: UnifiedGroupNode[];
  objects: UnifiedObject[];
}

export type LayerTreeNode =
  | {
      kind: "group";
      group: UnifiedGroupNode;
      depth: number;
      memberCount: number;
      zMin: number;
      zMax: number;
      children: LayerTreeNode[];
    }
  | {
      kind: "table";
      table: UnifiedTableGroup;
      depth: number;
      zMin: number;
      zMax: number;
      objectIds: string[];
    }
  | {
      kind: "object";
      object: UnifiedObject;
      depth: number;
      zIndex: number;
    };

export type GroupZOrderDirection = "front" | "back" | "forward" | "backward";

type GroupDocSlice = Pick<UnifiedDocument, "groups" | "objects">;

export function buildGroupMap(groups: readonly UnifiedGroupNode[]): Map<string, UnifiedGroupNode> {
  const map = new Map<string, UnifiedGroupNode>();
  for (const g of groups) {
    map.set(g.id, g);
  }
  return map;
}

/**
 * Returns the 1-based nesting depth of `groupId` (`1` for a top-level group),
 * or `-1` if `groupId` does not exist or has a cyclic/broken parent chain.
 */
export function getGroupDepth(groups: readonly UnifiedGroupNode[], groupId: string): number {
  const byId = buildGroupMap(groups);
  const visited = new Set<string>();
  let current: string | null = groupId;
  let depth = 0;
  while (current !== null) {
    if (visited.has(current)) return -1;
    const node = byId.get(current);
    if (!node) return -1;
    visited.add(current);
    depth += 1;
    current = node.parent_id;
  }
  return depth;
}

/**
 * Returns ancestor groups ordered from direct parent to top-level root.
 * Stops safely if a broken link or cycle is encountered.
 */
export function getGroupAncestors(
  groups: readonly UnifiedGroupNode[],
  parentId: string | null,
): UnifiedGroupNode[] {
  const byId = buildGroupMap(groups);
  const ancestors: UnifiedGroupNode[] = [];
  const visited = new Set<string>();
  let current = parentId;
  while (current !== null) {
    if (visited.has(current)) break;
    const node = byId.get(current);
    if (!node) break;
    visited.add(current);
    ancestors.push(node);
    current = node.parent_id;
  }
  return ancestors;
}

export function isGroupDescendant(
  groups: readonly UnifiedGroupNode[],
  candidateId: string,
  ancestorId: string,
): boolean {
  if (candidateId === ancestorId) return true;
  const byId = buildGroupMap(groups);
  const node = byId.get(candidateId);
  if (!node) return false;
  return getGroupAncestors(groups, node.parent_id).some((g) => g.id === ancestorId);
}

/** Effective visibility: item and all ancestor groups must be visible. */
export function isEffectivelyVisible(
  doc: GroupDocSlice,
  item: Pick<UnifiedObject | UnifiedGroupNode, "visible" | "parent_id">,
): boolean {
  if (!item.visible) return false;
  return getGroupAncestors(doc.groups, item.parent_id).every((g) => g.visible);
}

/** Effective lock state: locked if item or any ancestor group is locked. */
export function isEffectivelyLocked(
  doc: GroupDocSlice,
  item: Pick<UnifiedObject | UnifiedGroupNode, "locked" | "parent_id">,
): boolean {
  if (item.locked) return true;
  return getGroupAncestors(doc.groups, item.parent_id).some((g) => g.locked);
}

/** Returns `groupId` together with all nested descendant group IDs. */
export function getGroupDescendantGroupIds(
  groups: readonly UnifiedGroupNode[],
  groupId: string,
): Set<string> {
  const childrenByParent = new Map<string, string[]>();
  for (const g of groups) {
    if (g.parent_id !== null) {
      const list = childrenByParent.get(g.parent_id);
      if (list) list.push(g.id);
      else childrenByParent.set(g.parent_id, [g.id]);
    }
  }
  const result = new Set<string>([groupId]);
  const stack = [groupId];
  while (stack.length > 0) {
    const id = stack.pop();
    if (!id) continue;
    const kids = childrenByParent.get(id);
    if (!kids) continue;
    for (const childId of kids) {
      if (!result.has(childId)) {
        result.add(childId);
        stack.push(childId);
      }
    }
  }
  return result;
}

export function getGroupObjectIndices(doc: GroupDocSlice, groupId: string): number[] {
  const groupIds = getGroupDescendantGroupIds(doc.groups, groupId);
  const indices: number[] = [];
  for (let i = 0; i < doc.objects.length; i++) {
    const obj = doc.objects[i];
    if (obj && obj.parent_id !== null && groupIds.has(obj.parent_id)) {
      indices.push(i);
    }
  }
  return indices;
}

export function getGroupObjects(doc: GroupDocSlice, groupId: string): UnifiedObject[] {
  const groupIds = getGroupDescendantGroupIds(doc.groups, groupId);
  return doc.objects.filter((obj) => obj.parent_id !== null && groupIds.has(obj.parent_id));
}

export function getGroupZBand(doc: GroupDocSlice, groupId: string): GroupZBand | null {
  const indices = getGroupObjectIndices(doc, groupId);
  if (indices.length === 0) return null;
  const minIndex = indices[0] ?? 0;
  const maxIndex = indices[indices.length - 1] ?? 0;
  return { minIndex, maxIndex, count: indices.length };
}

/** Checks that every non-empty group occupies a single contiguous index slice in `objects`. */
export function checkContiguousZBands(doc: GroupDocSlice): string[] {
  const nonContiguous: string[] = [];
  for (const group of doc.groups) {
    const band = getGroupZBand(doc, group.id);
    if (band && band.maxIndex - band.minIndex + 1 !== band.count) {
      nonContiguous.push(group.id);
    }
  }
  return nonContiguous;
}

/** Validates group hierarchy invariants (uniqueness, parent existence, acyclicity, max depth, contiguous z-bands). */
export function validateGroupTree(
  groups: readonly UnifiedGroupNode[],
  objects: readonly UnifiedObject[],
): GroupTreeViolation[] {
  const violations: GroupTreeViolation[] = [];

  if (groups.length > UNIFIED_MAX_GROUP_COUNT) {
    violations.push({ code: "GROUP_COUNT_EXCEEDED" });
  }

  const byId = new Map<string, UnifiedGroupNode>();
  for (const g of groups) {
    if (byId.has(g.id)) {
      violations.push({ code: "GROUP_ID_DUPLICATE", groupId: g.id });
    } else {
      byId.set(g.id, g);
    }
  }

  for (const g of groups) {
    if (g.parent_id !== null && !byId.has(g.parent_id)) {
      violations.push({ code: "GROUP_PARENT_NOT_FOUND", groupId: g.id });
      continue;
    }
    const visited = new Set<string>([g.id]);
    let cur = g.parent_id;
    let depth = 1;
    let hasCycle = false;
    while (cur !== null) {
      if (visited.has(cur)) {
        hasCycle = true;
        break;
      }
      visited.add(cur);
      depth += 1;
      const parent = byId.get(cur);
      if (!parent) break;
      cur = parent.parent_id;
    }
    if (hasCycle) {
      violations.push({ code: "GROUP_CYCLE_DETECTED", groupId: g.id });
    } else if (depth > UNIFIED_MAX_GROUP_DEPTH) {
      violations.push({ code: "GROUP_MAX_DEPTH_EXCEEDED", groupId: g.id, depth });
    }
  }

  for (const obj of objects) {
    if (obj.parent_id !== null && !byId.has(obj.parent_id)) {
      violations.push({ code: "OBJECT_PARENT_NOT_FOUND", objectId: obj.id });
    }
  }

  if (violations.length === 0) {
    const broken = checkContiguousZBands({ groups: [...groups], objects: [...objects] });
    for (const groupId of broken) {
      violations.push({ code: "GROUP_Z_BAND_NOT_CONTIGUOUS", groupId });
    }
  }

  return violations;
}

/**
 * Reorders `objects` with minimal displacement so every group occupies a contiguous z-band
 * while keeping relative order within each group and positioning each group at its topmost member.
 */
export function normalizeContiguousZBands(
  groups: readonly UnifiedGroupNode[],
  objects: readonly UnifiedObject[],
): UnifiedObject[] {
  if (groups.length === 0 || objects.length <= 1) return [...objects];

  const byId = buildGroupMap(groups);
  const childGroupsByParent = new Map<string | null, UnifiedGroupNode[]>();
  for (const g of groups) {
    const p = g.parent_id !== null && byId.has(g.parent_id) ? g.parent_id : null;
    const list = childGroupsByParent.get(p);
    if (list) list.push(g);
    else childGroupsByParent.set(p, [g]);
  }

  const indexOf = new Map<string, number>();
  objects.forEach((obj, i) => {
    indexOf.set(obj.id, i);
  });

  const collectOrderedForParent = (
    parentId: string | null,
    visited: Set<string>,
  ): { maxIdx: number; items: UnifiedObject[] } => {
    const entries: { maxIdx: number; items: UnifiedObject[] }[] = [];

    for (const obj of objects) {
      const effectiveParent =
        obj.parent_id !== null && byId.has(obj.parent_id) ? obj.parent_id : null;
      if (effectiveParent === parentId) {
        entries.push({ maxIdx: indexOf.get(obj.id) ?? -1, items: [obj] });
      }
    }

    for (const childGroup of childGroupsByParent.get(parentId) ?? []) {
      if (visited.has(childGroup.id)) continue;
      visited.add(childGroup.id);
      const sub = collectOrderedForParent(childGroup.id, visited);
      if (sub.items.length > 0) {
        entries.push(sub);
      }
    }

    entries.sort((a, b) => a.maxIdx - b.maxIdx);
    const items: UnifiedObject[] = [];
    let maxIdx = -1;
    for (const entry of entries) {
      if (entry.maxIdx > maxIdx) maxIdx = entry.maxIdx;
      for (const obj of entry.items) items.push(obj);
    }
    return { maxIdx, items };
  };

  return collectOrderedForParent(null, new Set<string>()).items;
}

/**
 * Removes empty groups (0 descendant objects) bottom-up.
 * Single-member groups are intentionally preserved per design invariant §4.4 #3.
 */
export function pruneEmptyGroups(
  groups: readonly UnifiedGroupNode[],
  objects: readonly UnifiedObject[],
): UnifiedGroupNode[] {
  const nonEmpty = new Set<string>();
  const byId = buildGroupMap(groups);

  for (const obj of objects) {
    let cur = obj.parent_id;
    const seen = new Set<string>();
    while (cur !== null && !seen.has(cur)) {
      seen.add(cur);
      nonEmpty.add(cur);
      cur = byId.get(cur)?.parent_id ?? null;
    }
  }

  return groups.filter((g) => nonEmpty.has(g.id));
}

function getSubtreeMaxDepth(groups: readonly UnifiedGroupNode[], groupId: string): number {
  let maxChild = 0;
  for (const g of groups) {
    if (g.parent_id === groupId) {
      maxChild = Math.max(maxChild, getSubtreeMaxDepth(groups, g.id));
    }
  }
  return 1 + maxChild;
}

function nextDefaultGroupName(groups: readonly UnifiedGroupNode[]): string {
  const taken = new Set(groups.map((g) => g.name));
  for (let i = 1; i <= groups.length + 100; i++) {
    const candidate = `编组 ${String(i)}`;
    if (!taken.has(candidate)) return candidate;
  }
  return `编组 ${String(groups.length + 1)}`;
}

/**
 * Creates a new group from selected object and/or group IDs (`Ctrl+G`).
 * Converges members to the topmost selected member position while preserving relative order,
 * enforces `UNIFIED_MAX_GROUP_DEPTH`, and maintains contiguous z-bands.
 */
export function createGroupFromSelection(
  doc: GroupDocSlice,
  memberIds: readonly string[],
  newGroupId: string,
  name?: string,
): GroupMutationResult {
  const uniqueIds = Array.from(new Set(memberIds));
  if (uniqueIds.length === 0) {
    throw new Error("GROUP_SELECTION_EMPTY");
  }
  if (doc.groups.length >= UNIFIED_MAX_GROUP_COUNT) {
    throw new Error("GROUP_COUNT_EXCEEDED");
  }
  const byId = buildGroupMap(doc.groups);
  if (byId.has(newGroupId)) {
    throw new Error("GROUP_ID_DUPLICATE");
  }

  const objById = new Map(doc.objects.map((o) => [o.id, o]));
  const selectedGroupIds = new Set<string>();
  const selectedObjectIds = new Set<string>();

  for (const id of uniqueIds) {
    if (byId.has(id)) selectedGroupIds.add(id);
    else if (objById.has(id)) selectedObjectIds.add(id);
  }

  // Drop items whose ancestor is already selected so nesting stays clean.
  const topMembers: { kind: "group" | "object"; id: string; parentId: string | null }[] = [];
  for (const gid of selectedGroupIds) {
    const g = byId.get(gid);
    if (!g) continue;
    const ancestorSelected = getGroupAncestors(doc.groups, g.parent_id).some((a) =>
      selectedGroupIds.has(a.id),
    );
    if (!ancestorSelected) {
      topMembers.push({ kind: "group", id: gid, parentId: g.parent_id });
    }
  }
  for (const oid of selectedObjectIds) {
    const o = objById.get(oid);
    if (!o) continue;
    const ancestorSelected = getGroupAncestors(doc.groups, o.parent_id).some((a) =>
      selectedGroupIds.has(a.id),
    );
    if (!ancestorSelected) {
      topMembers.push({ kind: "object", id: oid, parentId: o.parent_id });
    }
  }

  if (topMembers.length === 0) {
    throw new Error("GROUP_SELECTION_EMPTY");
  }

  // Shared parent if all top members share the same parent; otherwise attach to top-level (null).
  const firstParent = topMembers[0]?.parentId ?? null;
  const targetParentId = topMembers.every((m) => m.parentId === firstParent) ? firstParent : null;

  const targetParentDepth = targetParentId === null ? 0 : getGroupDepth(doc.groups, targetParentId);
  if (targetParentDepth < 0) {
    throw new Error("GROUP_PARENT_NOT_FOUND");
  }

  let maxMemberSubtreeDepth = 0;
  for (const m of topMembers) {
    if (m.kind === "group") {
      maxMemberSubtreeDepth = Math.max(maxMemberSubtreeDepth, getSubtreeMaxDepth(doc.groups, m.id));
    }
  }
  if (targetParentDepth + 1 + maxMemberSubtreeDepth > UNIFIED_MAX_GROUP_DEPTH) {
    throw new Error("GROUP_MAX_DEPTH_EXCEEDED");
  }

  const newGroup: UnifiedGroupNode = {
    id: newGroupId,
    name: name?.trim() ? name.trim() : nextDefaultGroupName(doc.groups),
    parent_id: targetParentId,
    collapsed: false,
    visible: true,
    locked: false,
  };

  const directGroupSet = new Set(topMembers.filter((m) => m.kind === "group").map((m) => m.id));
  const directObjectSet = new Set(topMembers.filter((m) => m.kind === "object").map((m) => m.id));

  const nextGroups: UnifiedGroupNode[] = [
    ...doc.groups.map((g) => (directGroupSet.has(g.id) ? { ...g, parent_id: newGroupId } : g)),
    newGroup,
  ];
  const nextObjects = doc.objects.map((o) =>
    directObjectSet.has(o.id) ? { ...o, parent_id: newGroupId } : o,
  );

  const normalized = normalizeContiguousZBands(nextGroups, nextObjects);
  const pruned = pruneEmptyGroups(nextGroups, normalized);
  return { groups: pruned, objects: normalized };
}

/** Ungroups a single group level (`Ctrl+Shift+G`), lifting direct children to its parent. */
export function ungroupNode(doc: GroupDocSlice, groupId: string): GroupMutationResult {
  const target = doc.groups.find((g) => g.id === groupId);
  if (!target) {
    return { groups: [...doc.groups], objects: [...doc.objects] };
  }
  const liftedParent = target.parent_id;
  const nextGroups = doc.groups
    .filter((g) => g.id !== groupId)
    .map((g) => (g.parent_id === groupId ? { ...g, parent_id: liftedParent } : g));
  const nextObjects = doc.objects.map((o) =>
    o.parent_id === groupId ? { ...o, parent_id: liftedParent } : o,
  );
  return {
    groups: pruneEmptyGroups(nextGroups, nextObjects),
    objects: normalizeContiguousZBands(nextGroups, nextObjects),
  };
}

/**
 * Reparents one or more objects/groups into `targetParentId` (`null` for top level),
 * optionally inserting their contiguous slice at `insertAtObjectIndex`.
 * Rejects cycles, exceeding `UNIFIED_MAX_GROUP_DEPTH`, and dropping non-table items into tables.
 */
export function reparentItems(
  doc: GroupDocSlice,
  itemIds: readonly string[],
  targetParentId: string | null,
  insertAtObjectIndex?: number,
): GroupMutationResult {
  const byId = buildGroupMap(doc.groups);
  if (targetParentId !== null && !byId.has(targetParentId)) {
    throw new Error("GROUP_PARENT_NOT_FOUND");
  }
  const targetDepth = targetParentId === null ? 0 : getGroupDepth(doc.groups, targetParentId);
  if (targetDepth < 0) throw new Error("GROUP_PARENT_NOT_FOUND");

  const uniqueIds = Array.from(new Set(itemIds));
  const movedGroupIds = new Set<string>();
  const movedDirectObjIds = new Set<string>();

  for (const id of uniqueIds) {
    if (byId.has(id)) {
      if (targetParentId !== null && isGroupDescendant(doc.groups, targetParentId, id)) {
        throw new Error("GROUP_CYCLE_DETECTED");
      }
      const subDepth = getSubtreeMaxDepth(doc.groups, id);
      if (targetDepth + subDepth > UNIFIED_MAX_GROUP_DEPTH) {
        throw new Error("GROUP_MAX_DEPTH_EXCEEDED");
      }
      movedGroupIds.add(id);
    } else if (doc.objects.some((o) => o.id === id)) {
      movedDirectObjIds.add(id);
    }
  }

  const allMovedObjIds = new Set<string>(movedDirectObjIds);
  for (const gid of movedGroupIds) {
    for (const obj of getGroupObjects(doc, gid)) {
      allMovedObjIds.add(obj.id);
    }
  }

  const nextGroups = doc.groups.map((g) =>
    movedGroupIds.has(g.id) ? { ...g, parent_id: targetParentId } : g,
  );

  let nextObjects = doc.objects.map((o) =>
    movedDirectObjIds.has(o.id) ? { ...o, parent_id: targetParentId } : o,
  );

  if (insertAtObjectIndex !== undefined && allMovedObjIds.size > 0) {
    const moved = nextObjects.filter((o) => allMovedObjIds.has(o.id));
    const remaining = nextObjects.filter((o) => !allMovedObjIds.has(o.id));
    const clampedIdx = Math.max(0, Math.min(remaining.length, Math.trunc(insertAtObjectIndex)));
    nextObjects = [...remaining.slice(0, clampedIdx), ...moved, ...remaining.slice(clampedIdx)];
  }

  const normalized = normalizeContiguousZBands(nextGroups, nextObjects);
  const pruned = pruneEmptyGroups(nextGroups, normalized);
  return { groups: pruned, objects: normalized };
}

/** Shifts a group's entire contiguous z-band up/down/front/back within its parent scope. */
export function moveGroupZOrder(
  doc: GroupDocSlice,
  groupId: string,
  direction: GroupZOrderDirection,
): UnifiedObject[] {
  const band = getGroupZBand(doc, groupId);
  if (!band) return [...doc.objects];
  const group = doc.groups.find((g) => g.id === groupId);
  if (!group) return [...doc.objects];

  const scopeBand =
    group.parent_id !== null
      ? getGroupZBand(doc, group.parent_id)
      : { minIndex: 0, maxIndex: doc.objects.length - 1, count: doc.objects.length };
  if (!scopeBand) return [...doc.objects];

  const slice = doc.objects.slice(band.minIndex, band.maxIndex + 1);
  const before = doc.objects.slice(0, band.minIndex);
  const after = doc.objects.slice(band.maxIndex + 1);

  if (direction === "front") {
    const targetMax = scopeBand.maxIndex;
    if (band.maxIndex >= targetMax) return [...doc.objects];
    const between = doc.objects.slice(band.maxIndex + 1, targetMax + 1);
    const tail = doc.objects.slice(targetMax + 1);
    return [...before, ...between, ...slice, ...tail];
  }
  if (direction === "back") {
    const targetMin = scopeBand.minIndex;
    if (band.minIndex <= targetMin) return [...doc.objects];
    const head = doc.objects.slice(0, targetMin);
    const between = doc.objects.slice(targetMin, band.minIndex);
    return [...head, ...slice, ...between, ...after];
  }

  // Find adjacent sibling unit (object or sibling group) inside the same parent.
  const findUnitBounds = (idx: number): { min: number; max: number } => {
    const obj = doc.objects[idx];
    if (!obj) return { min: idx, max: idx };
    let cur = obj.parent_id;
    let directChildGroup: string | null = null;
    const byId = buildGroupMap(doc.groups);
    while (cur !== null && cur !== group.parent_id) {
      directChildGroup = cur;
      cur = byId.get(cur)?.parent_id ?? null;
    }
    if (directChildGroup) {
      const sibBand = getGroupZBand(doc, directChildGroup);
      if (sibBand) return { min: sibBand.minIndex, max: sibBand.maxIndex };
    }
    return { min: idx, max: idx };
  };

  if (direction === "forward") {
    if (band.maxIndex >= scopeBand.maxIndex) return [...doc.objects];
    const nextUnit = findUnitBounds(band.maxIndex + 1);
    const nextSlice = doc.objects.slice(nextUnit.min, nextUnit.max + 1);
    const tail = doc.objects.slice(nextUnit.max + 1);
    return [...before, ...nextSlice, ...slice, ...tail];
  }

  // backward
  if (band.minIndex <= scopeBand.minIndex) return [...doc.objects];
  const prevUnit = findUnitBounds(band.minIndex - 1);
  const head = doc.objects.slice(0, prevUnit.min);
  const prevSlice = doc.objects.slice(prevUnit.min, prevUnit.max + 1);
  return [...head, ...slice, ...prevSlice, ...after];
}

/**
 * Builds the top-to-bottom (highest z-order first) layer tree for the Photoshop-style layers panel,
 * collapsing table member objects into dedicated table nodes.
 */
export function buildLayerTree(
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
): LayerTreeNode[] {
  const tableById = new Map(doc.table_groups.map((t) => [t.id, t]));
  const indexById = new Map(doc.objects.map((o, idx) => [o.id, idx]));

  const buildLevel = (parentId: string | null, depth: number): LayerTreeNode[] => {
    const nodes: { sortKey: number; node: LayerTreeNode }[] = [];
    const seenTables = new Set<string>();

    // Child groups
    for (const g of doc.groups) {
      if (g.parent_id !== parentId) continue;
      const band = getGroupZBand(doc, g.id);
      const children = buildLevel(g.id, depth + 1);
      const zMin = band?.minIndex ?? -1;
      const zMax = band?.maxIndex ?? -1;
      nodes.push({
        sortKey: zMax,
        node: {
          kind: "group",
          group: g,
          depth,
          memberCount: band?.count ?? 0,
          zMin,
          zMax,
          children,
        },
      });
    }

    // Direct objects (folding table members into table nodes)
    for (const obj of doc.objects) {
      if (obj.parent_id !== parentId) continue;
      const zIdx = indexById.get(obj.id) ?? 0;

      if (obj.table_group && tableById.has(obj.table_group)) {
        if (seenTables.has(obj.table_group)) continue;
        seenTables.add(obj.table_group);
        const table = tableById.get(obj.table_group);
        if (!table) continue;
        const tableObjs = doc.objects.filter(
          (o) => o.table_group === table.id && o.parent_id === parentId,
        );
        const zIndices = tableObjs.map((o) => indexById.get(o.id) ?? 0);
        const zMin = Math.min(...zIndices);
        const zMax = Math.max(...zIndices);
        nodes.push({
          sortKey: zMax,
          node: {
            kind: "table",
            table,
            depth,
            zMin,
            zMax,
            objectIds: tableObjs.map((o) => o.id),
          },
        });
        continue;
      }

      nodes.push({
        sortKey: zIdx,
        node: {
          kind: "object",
          object: obj,
          depth,
          zIndex: zIdx,
        },
      });
    }

    // Highest z-order first (Photoshop layers order)
    nodes.sort((a, b) => b.sortKey - a.sortKey);
    return nodes.map((entry) => entry.node);
  };

  return buildLevel(null, 0);
}
