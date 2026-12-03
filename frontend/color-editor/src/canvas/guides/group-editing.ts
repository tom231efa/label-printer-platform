import {
  buildGroupMap,
  getGroupAncestors,
  getGroupDescendantGroupIds,
  getGroupObjects,
  isEffectivelyVisible,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
} from "../../model/index.ts";
import { computeRotatedBoxBoundsMm } from "../../store/index.ts";
import type { UnifiedSnapBoxMm } from "./unified-snapping.ts";

type GroupScopeDoc = Pick<UnifiedDocument, "groups" | "objects">;

export interface ClickSelectionResolution {
  readonly ids: readonly string[];
  readonly groupId: string | null;
  readonly exitedScope: boolean;
}

export type DoubleClickGroupAction =
  | {
      readonly kind: "enter-group";
      readonly groupId: string;
      readonly memberIds: readonly string[];
    }
  | {
      readonly kind: "inline-text";
      readonly objectId: string;
    }
  | {
      readonly kind: "none";
    };

/**
 * Finds the child group immediately beneath `editingGroupId` that contains `obj`,
 * or `null` if `obj` is a direct child of `editingGroupId` (or outside `editingGroupId`).
 */
export function findChildGroupInScope(
  doc: GroupScopeDoc,
  obj: Pick<UnifiedObject, "parent_id">,
  editingGroupId: string | null,
): string | null {
  if (obj.parent_id === null || obj.parent_id === editingGroupId) {
    return null;
  }
  const ancestors = getGroupAncestors(doc.groups, obj.parent_id);
  if (ancestors.length === 0) return null;

  if (editingGroupId === null) {
    // Outermost root group is the last item in ancestors (ordered direct parent -> root).
    return ancestors[ancestors.length - 1]?.id ?? null;
  }

  const scopeIdx = ancestors.findIndex((g) => g.id === editingGroupId);
  if (scopeIdx <= 0) return null;
  return ancestors[scopeIdx - 1]?.id ?? null;
}

/** Returns true when `obj` belongs to `editingGroupId` (or any object when at top level). */
export function isObjectInEditingScope(
  doc: GroupScopeDoc,
  obj: Pick<UnifiedObject, "parent_id">,
  editingGroupId: string | null,
): boolean {
  if (editingGroupId === null) return true;
  if (obj.parent_id === null) return false;
  if (obj.parent_id === editingGroupId) return true;
  return getGroupAncestors(doc.groups, obj.parent_id).some((g) => g.id === editingGroupId);
}

/**
 * Resolves a single click on `objectId` respecting group hierarchy and the active
 * group-isolation scope (`editingGroupId`).
 * - At root (`editingGroupId === null`): clicking any member selects its entire top-level group.
 * - Inside a group: clicking a direct member selects only that member; clicking a member of a
 *   nested sub-group selects that sub-group; clicking an object outside the active group exits
 *   isolation and selects that object's root group (or object itself).
 */
export function resolveSelectionForObjectClick(
  doc: GroupScopeDoc,
  objectId: string,
  editingGroupId: string | null,
): ClickSelectionResolution {
  const obj = doc.objects.find((o) => o.id === objectId);
  if (!obj) {
    return { ids: [], groupId: null, exitedScope: false };
  }

  const inScope = isObjectInEditingScope(doc, obj, editingGroupId);
  const effectiveScope = inScope ? editingGroupId : null;
  const childGroupId = findChildGroupInScope(doc, obj, effectiveScope);

  if (childGroupId !== null) {
    const members = getGroupObjects(doc, childGroupId)
      .filter((member) => isEffectivelyVisible(doc, member))
      .map((member) => member.id);
    return {
      ids: members.length > 0 ? members : [obj.id],
      groupId: childGroupId,
      exitedScope: !inScope && editingGroupId !== null,
    };
  }

  return {
    ids: [obj.id],
    groupId: null,
    exitedScope: !inScope && editingGroupId !== null,
  };
}

/**
 * Resolves a double-click on `objectId`:
 * - If the object sits inside a deeper group relative to `editingGroupId`, enters that group
 *   so the user can individually select and fine-tune members (or double-click again into deeper groups).
 * - If the object is a direct text object (or table cell shape) in the current scope, triggers inline text editing.
 */
export function resolveDoubleClickGroupAction(
  doc: GroupScopeDoc,
  objectId: string,
  editingGroupId: string | null,
): DoubleClickGroupAction {
  const obj = doc.objects.find((o) => o.id === objectId);
  if (!obj) return { kind: "none" };

  const effectiveScope = isObjectInEditingScope(doc, obj, editingGroupId) ? editingGroupId : null;
  const nextChildGroupId = findChildGroupInScope(doc, obj, effectiveScope);

  if (nextChildGroupId !== null) {
    // Select the clicked member (or its direct subgroup inside `nextChildGroupId`) right away.
    const innerSelection = resolveSelectionForObjectClick(doc, objectId, nextChildGroupId);
    return {
      kind: "enter-group",
      groupId: nextChildGroupId,
      memberIds: innerSelection.ids,
    };
  }

  if (obj.type === "text" || (obj.type === "shape" && obj.table_group && obj.table_cell)) {
    return { kind: "inline-text", objectId: obj.id };
  }

  return { kind: "none" };
}

/**
 * Exits one nesting level of group isolation (`Esc`), returning the parent group ID (or `null` for root)
 * and the selection IDs for the group just exited.
 */
export function exitEditingGroupLevel(
  doc: GroupScopeDoc,
  editingGroupId: string | null,
): { readonly nextEditingGroupId: string | null; readonly selectIds: readonly string[] } {
  if (editingGroupId === null) {
    return { nextEditingGroupId: null, selectIds: [] };
  }
  const byId = buildGroupMap(doc.groups);
  const current = byId.get(editingGroupId);
  if (!current) {
    return { nextEditingGroupId: null, selectIds: [] };
  }
  const selectIds = getGroupObjects(doc, editingGroupId)
    .filter((o) => isEffectivelyVisible(doc, o))
    .map((o) => o.id);
  return {
    nextEditingGroupId: current.parent_id,
    selectIds,
  };
}

/** Returns the breadcrumb path from outermost root group to `editingGroupId`. */
export function getEditingGroupBreadcrumb(
  doc: GroupScopeDoc,
  editingGroupId: string | null,
): readonly UnifiedGroupNode[] {
  if (editingGroupId === null) return [];
  const byId = buildGroupMap(doc.groups);
  const active = byId.get(editingGroupId);
  if (!active) return [];
  const ancestors = getGroupAncestors(doc.groups, active.parent_id);
  return [...ancestors.reverse(), active];
}

/** Computes the union axis-aligned bounding box (mm) of all visible objects inside `groupId`. */
export function getGroupBoundingBoxMm(
  doc: GroupScopeDoc,
  groupId: string,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): UnifiedSnapBoxMm | null {
  const members = getGroupObjects(doc, groupId).filter((o) => isEffectivelyVisible(doc, o));
  if (members.length === 0) return null;
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const m of members) {
    const eff = effectiveObjectsById?.get(m.id) ?? m;
    const b = computeRotatedBoxBoundsMm(eff);
    minX = Math.min(minX, b.left);
    minY = Math.min(minY, b.top);
    maxX = Math.max(maxX, b.right);
    maxY = Math.max(maxY, b.bottom);
  }
  if (!Number.isFinite(minX)) return null;
  return {
    xMm: minX,
    yMm: minY,
    widthMm: Math.max(0, maxX - minX),
    heightMm: Math.max(0, maxY - minY),
  };
}

/**
 * Computes object IDs enclosed by a marquee rectangle inside `editingGroupId`,
 * expanding any hit members to their child-group boundary within the active scope.
 */
export function expandMarqueeSelectionInScope(
  doc: GroupScopeDoc,
  marqueeMm: UnifiedSnapBoxMm,
  editingGroupId: string | null,
  effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>,
): string[] {
  const right = marqueeMm.xMm + marqueeMm.widthMm;
  const bottom = marqueeMm.yMm + marqueeMm.heightMm;
  const result = new Set<string>();
  const allowedGroupIds =
    editingGroupId !== null ? getGroupDescendantGroupIds(doc.groups, editingGroupId) : null;

  for (const obj of doc.objects) {
    if (!isEffectivelyVisible(doc, obj)) continue;
    if (allowedGroupIds && (obj.parent_id === null || !allowedGroupIds.has(obj.parent_id))) {
      continue;
    }
    const eff = effectiveObjectsById?.get(obj.id) ?? obj;
    const b = computeRotatedBoxBoundsMm(eff);
    const inside =
      b.left >= marqueeMm.xMm && b.top >= marqueeMm.yMm && b.right <= right && b.bottom <= bottom;
    if (!inside) continue;

    const resolved = resolveSelectionForObjectClick(doc, obj.id, editingGroupId);
    for (const id of resolved.ids) {
      result.add(id);
    }
  }
  return [...result];
}
