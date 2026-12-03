import * as M from "../model/index.ts";
import type { OffsetMm } from "./unified-document-helpers.ts";
import {
  cloneUnifiedObject,
  commitUnifiedMutation,
  generateUnifiedId,
  type UnifiedMutationResult,
  type UnifiedSetState,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";
import {
  normalizeAutoFitDesignInDraft,
  shiftAutoFitAnchorInDraft,
} from "./unified-text-autofit.ts";

/**
 * Payload accepted by `insertSnippet`, structurally compatible with
 * `PlacedSnippetResult`, `UnifiedSnippet`, and `UnifiedClipboardPayload`.
 */
export interface UnifiedSnippetPayload {
  readonly objects: readonly M.UnifiedObject[];
  readonly groups?: readonly M.UnifiedGroupNode[];
  readonly tableGroups?: readonly M.UnifiedTableGroup[];
  readonly table_groups?: readonly M.UnifiedTableGroup[];
}

export interface InsertUnifiedSnippetOptions {
  /** Target parent group ID (`null` for canvas root; omit to follow `editingGroupId`). */
  readonly parentId?: string | null;
  /** Whether to select the newly inserted top-level items (default: `true`). */
  readonly select?: boolean;
  /** Optional translation offset applied to inserted objects and tables. */
  readonly offsetMm?: OffsetMm;
  /** Optional colour-downgrade hints forwarded to `convertDocumentToColorMode`. */
  readonly downgradeOptions?: M.ColorDowngradeOptions;
}

export interface InsertUnifiedSnippetResult {
  readonly objects: readonly M.UnifiedObject[];
  readonly groups: readonly M.UnifiedGroupNode[];
  readonly tableGroups: readonly M.UnifiedTableGroup[];
  readonly topLevelIds: readonly string[];
  readonly topLevelGroupIds: readonly string[];
  readonly topLevelTableIds: readonly string[];
  readonly topLevelObjectIds: readonly string[];
}

function analyzeSnippetGroupHierarchy(groups: readonly M.UnifiedGroupNode[]):
  | { readonly ok: true; readonly byId: Map<string, M.UnifiedGroupNode>; readonly maxDepth: number }
  | {
      readonly ok: false;
      readonly code: "GROUP_ID_DUPLICATE" | "GROUP_PARENT_NOT_FOUND" | "GROUP_CYCLE_DETECTED";
    } {
  const byId = new Map<string, M.UnifiedGroupNode>();
  for (const g of groups) {
    if (byId.has(g.id)) {
      return { ok: false, code: "GROUP_ID_DUPLICATE" };
    }
    byId.set(g.id, g);
  }

  let maxDepth = 0;
  for (const g of groups) {
    if (g.parent_id !== null && !byId.has(g.parent_id)) {
      return { ok: false, code: "GROUP_PARENT_NOT_FOUND" };
    }
    const visited = new Set<string>([g.id]);
    let depth = 1;
    let cur = g.parent_id;
    while (cur !== null) {
      if (visited.has(cur)) {
        return { ok: false, code: "GROUP_CYCLE_DETECTED" };
      }
      visited.add(cur);
      depth += 1;
      const parent = byId.get(cur);
      if (!parent) {
        return { ok: false, code: "GROUP_PARENT_NOT_FOUND" };
      }
      cur = parent.parent_id;
    }
    if (depth > maxDepth) maxDepth = depth;
  }

  return { ok: true, byId, maxDepth };
}

function legalizeSnippetForColorMode(
  draft: M.UnifiedDocument,
  groups: M.UnifiedGroupNode[],
  objects: M.UnifiedObject[],
  tables: M.UnifiedTableGroup[],
  downgradeOptions?: M.ColorDowngradeOptions,
): {
  groups: M.UnifiedGroupNode[];
  objects: M.UnifiedObject[];
  tableGroups: M.UnifiedTableGroup[];
} {
  if (draft.color_mode === "full_color") {
    return { groups, objects, tableGroups: tables };
  }
  const tempDoc = M.createDefaultUnifiedDocument({
    colorMode: "full_color",
    widthMm: draft.canvas.width_mm,
    heightMm: draft.canvas.height_mm,
    dpi: draft.canvas.dpi,
    marginPreset: "none",
  });
  tempDoc.groups = groups;
  tempDoc.objects = objects;
  tempDoc.table_groups = tables;
  const converted = M.convertDocumentToColorMode(tempDoc, draft.color_mode, downgradeOptions);
  return {
    groups: converted.document.groups,
    objects: converted.document.objects,
    tableGroups: converted.document.table_groups,
  };
}

/**
 * Atomically inserts a snippet (objects, nested groups, and tables) in a single undo step,
 * regenerating all IDs, enforcing group depth & contiguous z-band invariants, legalizing
 * colours/properties for the active colour mode, and selecting the inserted top-level items.
 */
export function executeInsertUnifiedSnippet(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
  payload: UnifiedSnippetPayload,
  options?: InsertUnifiedSnippetOptions,
): UnifiedMutationResult<InsertUnifiedSnippetResult> {
  const sourceObjects = payload.objects;
  if (sourceObjects.length === 0) {
    return unifiedFail("SNIPPET_EMPTY");
  }

  const dx = options?.offsetMm?.dx ?? 0;
  const dy = options?.offsetMm?.dy ?? 0;
  if (!Number.isFinite(dx) || !Number.isFinite(dy)) {
    return unifiedFail("OBJECT_GEOMETRY_INVALID");
  }

  const sourceGroups = payload.groups ?? [];
  const sourceTables = payload.tableGroups ?? payload.table_groups ?? [];
  const targetParentId = options?.parentId !== undefined ? options.parentId : get().editingGroupId;
  const shouldSelect = options?.select !== false;

  return commitUnifiedMutation<InsertUnifiedSnippetResult>(
    get,
    set,
    (draft) => {
      let baseDepth = 0;
      if (targetParentId !== null) {
        const parentGroup = draft.groups.find((g) => g.id === targetParentId);
        if (!parentGroup) return unifiedFail("GROUP_PARENT_NOT_FOUND");
        if (M.isEffectivelyLocked(draft, parentGroup)) return unifiedFail("GROUP_LOCKED");
        baseDepth = M.getGroupDepth(draft.groups, targetParentId);
        if (baseDepth < 0) return unifiedFail("GROUP_PARENT_NOT_FOUND");
      }

      if (draft.objects.length + sourceObjects.length > M.UNIFIED_MAX_OBJECT_COUNT) {
        return unifiedFail("OBJECTS_COUNT_EXCEEDED");
      }
      if (draft.groups.length + sourceGroups.length > M.UNIFIED_MAX_GROUP_COUNT) {
        return unifiedFail("GROUP_COUNT_EXCEEDED");
      }
      if (draft.table_groups.length + sourceTables.length > M.UNIFIED_MAX_TABLE_GROUP_COUNT) {
        return unifiedFail("TABLE_GROUPS_INVALID");
      }

      const groupCheck = analyzeSnippetGroupHierarchy(sourceGroups);
      if (!groupCheck.ok) {
        return unifiedFail(groupCheck.code);
      }
      if (baseDepth + groupCheck.maxDepth > M.UNIFIED_MAX_GROUP_DEPTH) {
        return unifiedFail("GROUP_MAX_DEPTH_EXCEEDED");
      }

      const sourceTableIds = new Set<string>();
      for (const table of sourceTables) {
        if (sourceTableIds.has(table.id)) {
          return unifiedFail("TABLE_GROUPS_INVALID");
        }
        sourceTableIds.add(table.id);
      }

      for (const obj of sourceObjects) {
        if (obj.parent_id !== null && !groupCheck.byId.has(obj.parent_id)) {
          return unifiedFail("GROUP_PARENT_NOT_FOUND");
        }
        if (obj.table_group && !sourceTableIds.has(obj.table_group)) {
          return unifiedFail("TABLE_NOT_FOUND");
        }
      }

      const usedIds = new Set<string>([
        ...draft.objects.map((o) => o.id),
        ...draft.groups.map((g) => g.id),
        ...draft.table_groups.map((t) => t.id),
      ]);
      const nextId = (prefix: string): string => {
        const id = generateUnifiedId(usedIds, prefix);
        usedIds.add(id);
        return id;
      };

      const groupIdMap = new Map<string, string>();
      for (const g of sourceGroups) {
        groupIdMap.set(g.id, nextId("group"));
      }

      const tableIdMap = new Map<string, string>();
      const remappedTables: M.UnifiedTableGroup[] = [];
      for (const table of sourceTables) {
        const newTid = nextId("table");
        tableIdMap.set(table.id, newTid);
        const cloned = JSON.parse(JSON.stringify(table)) as M.UnifiedTableGroup;
        cloned.id = newTid;
        cloned.x_mm += dx;
        cloned.y_mm += dy;
        remappedTables.push(cloned);
      }

      const remappedGroups: M.UnifiedGroupNode[] = [];
      for (const g of sourceGroups) {
        const mappedId = groupIdMap.get(g.id);
        if (!mappedId) continue;
        const mappedParent = g.parent_id !== null ? (groupIdMap.get(g.parent_id) ?? null) : null;
        remappedGroups.push({
          ...g,
          id: mappedId,
          parent_id: mappedParent,
        });
      }

      const remappedObjects: M.UnifiedObject[] = [];
      for (const src of sourceObjects) {
        const copy = cloneUnifiedObject(src);
        copy.id = nextId(src.type);
        if (M.isAutoFitActive(copy)) {
          shiftAutoFitAnchorInDraft(copy, dx, dy);
        }
        copy.x_mm += dx;
        copy.y_mm += dy;
        if (copy.link_id) copy.link_id = null;
        copy.parent_id = src.parent_id !== null ? (groupIdMap.get(src.parent_id) ?? null) : null;
        if (src.table_group) {
          copy.table_group = tableIdMap.get(src.table_group) ?? null;
        }
        remappedObjects.push(copy);
      }

      const legalized = legalizeSnippetForColorMode(
        draft,
        remappedGroups,
        remappedObjects,
        remappedTables,
        options?.downgradeOptions,
      );

      const topLevelGroupIds = legalized.groups
        .filter((g) => g.parent_id === null)
        .map((g) => g.id);

      const insertedTableIds = new Set(legalized.tableGroups.map((t) => t.id));
      const topLevelTableIds: string[] = [];
      const seenTopTables = new Set<string>();
      const topLevelObjectIds: string[] = [];
      for (const obj of legalized.objects) {
        if (obj.parent_id !== null) continue;
        if (obj.table_group && insertedTableIds.has(obj.table_group)) {
          if (!seenTopTables.has(obj.table_group)) {
            seenTopTables.add(obj.table_group);
            topLevelTableIds.push(obj.table_group);
          }
        } else {
          topLevelObjectIds.push(obj.id);
        }
      }
      const topLevelIds = [...topLevelGroupIds, ...topLevelTableIds, ...topLevelObjectIds];

      if (targetParentId !== null) {
        for (const g of legalized.groups) {
          if (g.parent_id === null) g.parent_id = targetParentId;
        }
        for (const obj of legalized.objects) {
          if (obj.parent_id === null) obj.parent_id = targetParentId;
        }
      }

      const targetBand = targetParentId !== null ? M.getGroupZBand(draft, targetParentId) : null;
      const insertAt = targetBand ? targetBand.maxIndex + 1 : draft.objects.length;

      draft.table_groups.push(...legalized.tableGroups);
      draft.groups.push(...legalized.groups);
      draft.objects.splice(insertAt, 0, ...legalized.objects);

      for (const obj of legalized.objects) {
        if (M.isAutoFitActive(obj)) {
          normalizeAutoFitDesignInDraft(obj);
        }
      }

      if (draft.groups.length > 0) {
        draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
      }

      const insertedObjSet = new Set(legalized.objects.map((o) => o.id));
      const finalObjects = draft.objects
        .filter((o) => insertedObjSet.has(o.id))
        .map((o) => cloneUnifiedObject(o));
      const finalGroups = legalized.groups.map((g) => ({ ...g }));
      const finalTables = legalized.tableGroups.map(
        (t) => JSON.parse(JSON.stringify(t)) as M.UnifiedTableGroup,
      );

      return unifiedOk({
        objects: finalObjects,
        groups: finalGroups,
        tableGroups: finalTables,
        topLevelIds,
        topLevelGroupIds,
        topLevelTableIds,
        topLevelObjectIds,
      });
    },
    shouldSelect
      ? {
          selection: (result) => {
            const singleTopTable =
              result.topLevelGroupIds.length === 0 &&
              result.topLevelObjectIds.length === 0 &&
              result.topLevelTableIds.length === 1
                ? (result.topLevelTableIds[0] ?? null)
                : null;
            return {
              selectedIds: result.objects.map((o) => o.id),
              selectedGroupIds: result.topLevelGroupIds,
              selectedTableId: singleTopTable,
              selectedTableCell: null,
              editingTextId: null,
            };
          },
        }
      : undefined,
  );
}
