import type { StateCreator } from "zustand/vanilla";
import {
  createGroupFromSelection,
  type GroupZOrderDirection,
  getGroupAncestors,
  getGroupObjects,
  getGroupZBand,
  isGroupDescendant,
  moveGroupZOrder as moveGroupZOrderModel,
  normalizeContiguousZBands,
  reparentItems as reparentItemsModel,
  UNIFIED_MAX_OBJECT_NAME_LENGTH,
  type UnifiedDocument,
  type UnifiedGroupNode,
  ungroupNode,
} from "../model/index.ts";
import type { ZOrderAction } from "./unified-document-helpers.ts";
import {
  commitUnifiedMutation,
  type UnifiedMutationResult,
  type UnifiedStoreErrorCode,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";

export type LayerDropPosition = "above" | "inside" | "below";

export type LayerDropTarget =
  | { readonly kind: "group"; readonly id: string }
  | { readonly kind: "object"; readonly id: string }
  | { readonly kind: "table"; readonly id: string }
  | { readonly kind: "root"; readonly id?: null };

export interface CreateGroupOptions {
  readonly id?: string;
  readonly name?: string;
  readonly select?: boolean;
}

export interface UnifiedGroupsSliceActions {
  createGroup: (
    memberIds: readonly string[],
    options?: CreateGroupOptions,
  ) => UnifiedMutationResult<UnifiedGroupNode>;
  ungroup: (groupId: string) => UnifiedMutationResult<readonly string[]>;
  ungroupSelection: () => UnifiedMutationResult<readonly string[]>;
  renameGroup: (groupId: string, name: string) => UnifiedMutationResult<UnifiedGroupNode>;
  setGroupCollapsed: (
    groupId: string,
    collapsed: boolean,
    options?: { recordHistory?: boolean },
  ) => UnifiedMutationResult;
  toggleGroupCollapsed: (groupId: string) => UnifiedMutationResult<boolean>;
  setGroupVisible: (groupId: string, visible: boolean) => UnifiedMutationResult;
  setGroupLocked: (groupId: string, locked: boolean) => UnifiedMutationResult;
  moveGroupZOrder: (groupId: string, direction: GroupZOrderDirection) => UnifiedMutationResult;
  reorderObjects: (ids: readonly string[], action: ZOrderAction) => UnifiedMutationResult;
  moveObjectToIndex: (id: string, toIndex: number) => UnifiedMutationResult;
  reparentItems: (
    itemIds: readonly string[],
    targetParentId: string | null,
    insertAtObjectIndex?: number,
  ) => UnifiedMutationResult;
  dropLayerItems: (
    sourceIds: readonly string[],
    target: LayerDropTarget,
    position: LayerDropPosition,
  ) => UnifiedMutationResult;
  renameTable: (tableId: string, name: string) => UnifiedMutationResult;
  setTableCollapsed: (
    tableId: string,
    collapsed: boolean,
    options?: { recordHistory?: boolean },
  ) => UnifiedMutationResult;
  setTableVisible: (tableId: string, visible: boolean) => UnifiedMutationResult;
  setTableLocked: (tableId: string, locked: boolean) => UnifiedMutationResult;
}

export type UnifiedGroupsSlice = UnifiedGroupsSliceActions;

const GROUP_MODEL_ERROR_CODES = new Set<UnifiedStoreErrorCode>([
  "GROUP_SELECTION_EMPTY",
  "GROUP_COUNT_EXCEEDED",
  "GROUP_ID_DUPLICATE",
  "GROUP_PARENT_NOT_FOUND",
  "GROUP_CYCLE_DETECTED",
  "GROUP_MAX_DEPTH_EXCEEDED",
]);

function mapGroupModelError(err: unknown): UnifiedStoreErrorCode {
  if (err instanceof Error && GROUP_MODEL_ERROR_CODES.has(err.message as UnifiedStoreErrorCode)) {
    return err.message as UnifiedStoreErrorCode;
  }
  return "GROUP_TREE_INVALID";
}

export function generateUniqueGroupId(
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  prefix = "group",
): string {
  const used = new Set<string>([
    ...doc.groups.map((g) => g.id),
    ...doc.objects.map((o) => o.id),
    ...doc.table_groups.map((t) => t.id),
  ]);
  let counter = doc.groups.length + 1;
  let candidate = `${prefix}_${String(counter)}`;
  while (used.has(candidate)) {
    counter += 1;
    candidate = `${prefix}_${String(counter)}`;
  }
  return candidate;
}

/**
 * Expands any table IDs or partial table member objects in `rawIds` into complete table member
 * object IDs so table cells are never split across different groups or z-positions.
 */
function expandItemIdsWithWholeTables(
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  rawIds: readonly string[],
): string[] {
  const groupIds = new Set(doc.groups.map((g) => g.id));
  const tableIds = new Set(doc.table_groups.map((t) => t.id));
  const objById = new Map(doc.objects.map((o) => [o.id, o]));

  const expanded: string[] = [];
  const seen = new Set<string>();
  const add = (id: string): void => {
    if (!seen.has(id)) {
      seen.add(id);
      expanded.push(id);
    }
  };

  for (const id of rawIds) {
    if (groupIds.has(id)) {
      add(id);
      continue;
    }
    if (tableIds.has(id)) {
      for (const obj of doc.objects) {
        if (obj.table_group === id) add(obj.id);
      }
      continue;
    }
    const obj = objById.get(id);
    if (!obj) continue;
    if (obj.table_group) {
      for (const member of doc.objects) {
        if (member.table_group === obj.table_group) add(member.id);
      }
    } else {
      add(id);
    }
  }
  return expanded;
}

function collectMovedObjectIds(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  itemIds: readonly string[],
): { movedGroupIds: Set<string>; movedObjectIds: Set<string> } {
  const groupIds = new Set(doc.groups.map((g) => g.id));
  const objIds = new Set(doc.objects.map((o) => o.id));
  const movedGroupIds = new Set<string>();
  const movedObjectIds = new Set<string>();

  for (const id of itemIds) {
    if (groupIds.has(id)) {
      movedGroupIds.add(id);
      for (const member of getGroupObjects(doc, id)) {
        movedObjectIds.add(member.id);
      }
    } else if (objIds.has(id)) {
      movedObjectIds.add(id);
    }
  }
  return { movedGroupIds, movedObjectIds };
}

function sanitizeGroupOrTableName(raw: string): string | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0 || trimmed.length > UNIFIED_MAX_OBJECT_NAME_LENGTH) return null;
  for (let i = 0; i < trimmed.length; i++) {
    const code = trimmed.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return null;
  }
  return trimmed;
}

export const createUnifiedGroupsSlice: StateCreator<
  UnifiedEditorStore,
  [],
  [],
  UnifiedGroupsSlice
> = (set, get) => ({
  createGroup(memberIds, options) {
    if (memberIds.length === 0) return unifiedFail("GROUP_SELECTION_EMPTY");

    return commitUnifiedMutation<UnifiedGroupNode>(
      get,
      set,
      (draft) => {
        const expanded = expandItemIdsWithWholeTables(draft, memberIds);
        if (expanded.length === 0) return unifiedFail("GROUP_SELECTION_EMPTY");
        const groupId = options?.id ?? generateUniqueGroupId(draft);
        try {
          const result = createGroupFromSelection(draft, expanded, groupId, options?.name);
          draft.groups = result.groups;
          draft.objects = result.objects;
          const created = draft.groups.find((g) => g.id === groupId);
          if (!created) return unifiedFail("GROUP_NOT_FOUND");
          return unifiedOk({ ...created });
        } catch (err) {
          return unifiedFail(mapGroupModelError(err));
        }
      },
      options?.select === false
        ? { skipAutoLength: true }
        : {
            skipAutoLength: true,
            selection: (created, candidate) => ({
              selectedIds: getGroupObjects(candidate, created.id).map((o) => o.id),
              selectedGroupIds: [created.id],
              selectedTableId: null,
              selectedTableCell: null,
              editingTextId: null,
            }),
          },
    );
  },

  ungroup(groupId) {
    let liftedParentId: string | null = null;
    let wasEditing = false;

    return commitUnifiedMutation<readonly string[]>(
      get,
      set,
      (draft) => {
        const target = draft.groups.find((g) => g.id === groupId);
        if (!target) return unifiedFail("GROUP_NOT_FOUND");
        liftedParentId = target.parent_id;
        wasEditing = get().editingGroupId === groupId;

        const memberObjectIds = getGroupObjects(draft, groupId).map((o) => o.id);
        const result = ungroupNode(draft, groupId);
        draft.groups = result.groups;
        draft.objects = result.objects;
        return unifiedOk(memberObjectIds);
      },
      {
        skipAutoLength: true,
        selection: (memberObjectIds, candidate) => ({
          selectedIds: memberObjectIds,
          selectedGroupIds: [],
          editingGroupId: wasEditing
            ? liftedParentId !== null && candidate.groups.some((g) => g.id === liftedParentId)
              ? liftedParentId
              : null
            : get().editingGroupId,
          editingTextId: null,
        }),
      },
    );
  },

  ungroupSelection() {
    const state = get();
    const doc = state.document;
    const targetGroupIds = new Set<string>(state.selectedGroupIds);
    if (targetGroupIds.size === 0) {
      for (const id of state.selectedIds) {
        const obj = doc.objects.find((o) => o.id === id);
        if (obj?.parent_id) targetGroupIds.add(obj.parent_id);
      }
    }
    if (targetGroupIds.size === 0) return unifiedFail("GROUP_SELECTION_EMPTY");

    return commitUnifiedMutation<readonly string[]>(
      get,
      set,
      (draft) => {
        const affectedObjectIds = new Set<string>();
        for (const gid of targetGroupIds) {
          for (const obj of getGroupObjects(draft, gid)) {
            affectedObjectIds.add(obj.id);
          }
          const result = ungroupNode(draft, gid);
          draft.groups = result.groups;
          draft.objects = result.objects;
        }
        return unifiedOk(Array.from(affectedObjectIds));
      },
      {
        skipAutoLength: true,
        selection: (affectedObjectIds) => ({
          selectedIds: affectedObjectIds,
          selectedGroupIds: [],
          editingTextId: null,
        }),
      },
    );
  },

  renameGroup(groupId, name) {
    const cleaned = sanitizeGroupOrTableName(name);
    if (!cleaned) return unifiedFail("GROUPS_INVALID");

    return commitUnifiedMutation<UnifiedGroupNode>(
      get,
      set,
      (draft) => {
        const group = draft.groups.find((g) => g.id === groupId);
        if (!group) return unifiedFail("GROUP_NOT_FOUND");
        group.name = cleaned;
        return unifiedOk({ ...group });
      },
      { skipAutoLength: true },
    );
  },

  setGroupCollapsed(groupId, collapsed, options) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const group = draft.groups.find((g) => g.id === groupId);
        if (!group) return unifiedFail("GROUP_NOT_FOUND");
        group.collapsed = collapsed;
        return undefined;
      },
      { recordHistory: options?.recordHistory ?? false, skipAutoLength: true },
    );
  },

  toggleGroupCollapsed(groupId) {
    return commitUnifiedMutation<boolean>(
      get,
      set,
      (draft) => {
        const group = draft.groups.find((g) => g.id === groupId);
        if (!group) return unifiedFail("GROUP_NOT_FOUND");
        group.collapsed = !group.collapsed;
        return unifiedOk(group.collapsed);
      },
      { recordHistory: false, skipAutoLength: true },
    );
  },

  setGroupVisible(groupId, visible) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const group = draft.groups.find((g) => g.id === groupId);
        if (!group) return unifiedFail("GROUP_NOT_FOUND");
        group.visible = visible;
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  setGroupLocked(groupId, locked) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const group = draft.groups.find((g) => g.id === groupId);
        if (!group) return unifiedFail("GROUP_NOT_FOUND");
        group.locked = locked;
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  moveGroupZOrder(groupId, direction) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        if (!draft.groups.some((g) => g.id === groupId)) return unifiedFail("GROUP_NOT_FOUND");
        draft.objects = moveGroupZOrderModel(draft, groupId, direction);
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  reorderObjects(ids, action) {
    if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
    const idSet = new Set(ids);
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const matched = draft.objects.filter((o) => idSet.has(o.id));
        if (matched.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
        const directSiblingGroup = (
          obj: UnifiedDocument["objects"][number],
          parentScope: string | null,
        ): string | null => {
          if (obj.parent_id === parentScope) return null;
          if (obj.parent_id === null) return null;
          return (
            getGroupAncestors(draft.groups, obj.parent_id).find((g) => g.parent_id === parentScope)
              ?.id ?? null
          );
        };
        const isInScope = (
          obj: UnifiedDocument["objects"][number],
          parentScope: string | null,
        ): boolean =>
          parentScope === null ||
          obj.parent_id === parentScope ||
          directSiblingGroup(obj, parentScope) !== null;

        if (action === "front" || action === "back") {
          const parents = new Set(matched.map((o) => o.parent_id));
          if (parents.size === 1) {
            const scope = [...parents][0] ?? null;
            const band =
              scope !== null
                ? getGroupZBand(draft, scope)
                : { minIndex: 0, maxIndex: draft.objects.length - 1, count: draft.objects.length };
            if (band) {
              const before = draft.objects.slice(0, band.minIndex);
              const slice = draft.objects.slice(band.minIndex, band.maxIndex + 1);
              const after = draft.objects.slice(band.maxIndex + 1);
              const chosen = slice.filter((o) => idSet.has(o.id));
              const rest = slice.filter((o) => !idSet.has(o.id));
              draft.objects =
                action === "front"
                  ? [...before, ...rest, ...chosen, ...after]
                  : [...before, ...chosen, ...rest, ...after];
            }
          } else {
            draft.objects =
              action === "front"
                ? [
                    ...draft.objects.filter((o) => !idSet.has(o.id)),
                    ...draft.objects.filter((o) => idSet.has(o.id)),
                  ]
                : [
                    ...draft.objects.filter((o) => idSet.has(o.id)),
                    ...draft.objects.filter((o) => !idSet.has(o.id)),
                  ];
          }
        } else if (action === "forward") {
          for (let i = draft.objects.length - 2; i >= 0; i--) {
            const curr = draft.objects[i];
            const next = draft.objects[i + 1];
            if (curr && next && idSet.has(curr.id) && !idSet.has(next.id)) {
              if (!isInScope(next, curr.parent_id)) continue;
              const sibGroup = directSiblingGroup(next, curr.parent_id);
              if (sibGroup) {
                const band = getGroupZBand(draft, sibGroup);
                if (band) {
                  const [moved] = draft.objects.splice(i, 1);
                  if (moved) draft.objects.splice(band.maxIndex, 0, moved);
                  continue;
                }
              }
              draft.objects[i] = next;
              draft.objects[i + 1] = curr;
            }
          }
        } else {
          for (let i = 1; i < draft.objects.length; i++) {
            const prev = draft.objects[i - 1];
            const curr = draft.objects[i];
            if (prev && curr && idSet.has(curr.id) && !idSet.has(prev.id)) {
              if (!isInScope(prev, curr.parent_id)) continue;
              const sibGroup = directSiblingGroup(prev, curr.parent_id);
              if (sibGroup) {
                const band = getGroupZBand(draft, sibGroup);
                if (band) {
                  const [moved] = draft.objects.splice(i, 1);
                  if (moved) draft.objects.splice(band.minIndex, 0, moved);
                  continue;
                }
              }
              draft.objects[i - 1] = curr;
              draft.objects[i] = prev;
            }
          }
        }
        if (draft.groups.length > 0) {
          draft.objects = normalizeContiguousZBands(draft.groups, draft.objects);
        }
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  moveObjectToIndex(id, toIndex) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const fromIndex = draft.objects.findIndex((o) => o.id === id);
        if (fromIndex === -1) return unifiedFail("OBJECT_NOT_FOUND");
        if (!Number.isInteger(toIndex) || toIndex < 0 || toIndex >= draft.objects.length) {
          return unifiedFail("INDEX_OUT_OF_RANGE");
        }
        if (fromIndex === toIndex) return undefined;
        const [moved] = draft.objects.splice(fromIndex, 1);
        if (moved) draft.objects.splice(toIndex, 0, moved);
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  reparentItems(itemIds, targetParentId, insertAtObjectIndex) {
    if (itemIds.length === 0) return unifiedFail("EMPTY_SELECTION");

    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        if (targetParentId !== null && draft.table_groups.some((t) => t.id === targetParentId)) {
          return unifiedFail("TABLE_DROP_FORBIDDEN");
        }
        const expanded = expandItemIdsWithWholeTables(draft, itemIds);
        if (expanded.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
        try {
          const result = reparentItemsModel(draft, expanded, targetParentId, insertAtObjectIndex);
          draft.groups = result.groups;
          draft.objects = result.objects;
          return undefined;
        } catch (err) {
          return unifiedFail(mapGroupModelError(err));
        }
      },
      { skipAutoLength: true },
    );
  },

  dropLayerItems(sourceIds, target, position) {
    if (sourceIds.length === 0) return unifiedFail("EMPTY_SELECTION");
    if (target.kind === "table" && position === "inside") {
      return unifiedFail("TABLE_DROP_FORBIDDEN");
    }

    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const expanded = expandItemIdsWithWholeTables(draft, sourceIds);
        if (expanded.length === 0) return unifiedFail("OBJECT_NOT_FOUND");

        const { movedGroupIds, movedObjectIds } = collectMovedObjectIds(draft, expanded);
        const remaining = draft.objects.filter((o) => !movedObjectIds.has(o.id));
        const remainingDoc = { groups: draft.groups, objects: remaining };

        // Normalize target: dropping onto a table member object targets its table node.
        let resolvedTarget: LayerDropTarget = target;
        if (target.kind === "object") {
          const targetObj = draft.objects.find((o) => o.id === target.id);
          if (!targetObj) return unifiedFail("OBJECT_NOT_FOUND");
          if (targetObj.table_group) {
            resolvedTarget = { kind: "table", id: targetObj.table_group };
          } else if (position === "inside") {
            return unifiedFail("GROUP_PARENT_NOT_FOUND");
          }
        }

        let targetParentId: string | null = null;
        let insertAtObjectIndex: number | undefined;

        if (resolvedTarget.kind === "root") {
          targetParentId = null;
          insertAtObjectIndex = position === "below" ? 0 : remaining.length;
        } else if (resolvedTarget.kind === "group") {
          const targetGroup = draft.groups.find((g) => g.id === resolvedTarget.id);
          if (!targetGroup) return unifiedFail("GROUP_NOT_FOUND");

          for (const gid of movedGroupIds) {
            if (isGroupDescendant(draft.groups, targetGroup.id, gid)) {
              return unifiedFail("GROUP_CYCLE_DETECTED");
            }
          }

          const band = getGroupZBand(remainingDoc, targetGroup.id);
          const origBand = band ? null : getGroupZBand(draft, targetGroup.id);
          const fallbackIdx = origBand
            ? draft.objects.slice(0, origBand.minIndex).filter((o) => !movedObjectIds.has(o.id))
                .length
            : remaining.length;
          if (position === "inside") {
            targetParentId = targetGroup.id;
            insertAtObjectIndex = band ? band.maxIndex + 1 : fallbackIdx;
          } else if (position === "above") {
            targetParentId = targetGroup.parent_id;
            insertAtObjectIndex = band ? band.maxIndex + 1 : fallbackIdx;
          } else {
            targetParentId = targetGroup.parent_id;
            insertAtObjectIndex = band ? band.minIndex : fallbackIdx;
          }
        } else if (resolvedTarget.kind === "table") {
          if (position === "inside") return unifiedFail("TABLE_DROP_FORBIDDEN");
          const table = draft.table_groups.find((t) => t.id === resolvedTarget.id);
          if (!table) return unifiedFail("TABLE_NOT_FOUND");

          const tableRemIndices: number[] = [];
          let tableParentId: string | null = null;
          remaining.forEach((obj, idx) => {
            if (obj.table_group === table.id) {
              tableRemIndices.push(idx);
              tableParentId = obj.parent_id;
            }
          });
          if (tableRemIndices.length === 0) {
            return unifiedFail("GROUP_CYCLE_DETECTED");
          }
          const minIdx = tableRemIndices[0] ?? 0;
          const maxIdx = tableRemIndices[tableRemIndices.length - 1] ?? 0;
          targetParentId = tableParentId;
          insertAtObjectIndex = position === "above" ? maxIdx + 1 : minIdx;
        } else {
          if (movedObjectIds.has(resolvedTarget.id)) {
            return unifiedFail("GROUP_CYCLE_DETECTED");
          }
          const remIdx = remaining.findIndex((o) => o.id === resolvedTarget.id);
          if (remIdx === -1) return unifiedFail("OBJECT_NOT_FOUND");
          const targetObj = remaining[remIdx];
          if (!targetObj) return unifiedFail("OBJECT_NOT_FOUND");
          targetParentId = targetObj.parent_id;
          insertAtObjectIndex = position === "above" ? remIdx + 1 : remIdx;
        }

        try {
          const result = reparentItemsModel(draft, expanded, targetParentId, insertAtObjectIndex);
          draft.groups = result.groups;
          draft.objects = result.objects;
          return undefined;
        } catch (err) {
          return unifiedFail(mapGroupModelError(err));
        }
      },
      { skipAutoLength: true },
    );
  },

  renameTable(tableId, name) {
    const cleaned = sanitizeGroupOrTableName(name);
    if (!cleaned) return unifiedFail("TABLE_GROUPS_INVALID");

    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const table = draft.table_groups.find((t) => t.id === tableId);
        if (!table) return unifiedFail("TABLE_NOT_FOUND");
        table.name = cleaned;
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  setTableCollapsed(tableId, collapsed, options) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        const table = draft.table_groups.find((t) => t.id === tableId);
        if (!table) return unifiedFail("TABLE_NOT_FOUND");
        table.collapsed = collapsed;
        return undefined;
      },
      { recordHistory: options?.recordHistory ?? false, skipAutoLength: true },
    );
  },

  setTableVisible(tableId, visible) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        if (!draft.table_groups.some((t) => t.id === tableId)) {
          return unifiedFail("TABLE_NOT_FOUND");
        }
        for (const obj of draft.objects) {
          if (obj.table_group === tableId) obj.visible = visible;
        }
        return undefined;
      },
      { skipAutoLength: true },
    );
  },

  setTableLocked(tableId, locked) {
    return commitUnifiedMutation(
      get,
      set,
      (draft) => {
        if (!draft.table_groups.some((t) => t.id === tableId)) {
          return unifiedFail("TABLE_NOT_FOUND");
        }
        for (const obj of draft.objects) {
          if (obj.table_group === tableId) obj.locked = locked;
        }
        return undefined;
      },
      { skipAutoLength: true },
    );
  },
});
