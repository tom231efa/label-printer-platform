import { getUnifiedSticker } from "../../assets/unified-catalog.ts";
import { t, translateStoreError } from "../../i18n/index.ts";
import {
  getGroupAncestors,
  getGroupDepth,
  getGroupObjects,
  isEffectivelyLocked,
  isEffectivelyVisible,
  isGroupDescendant,
  type LayerTreeNode,
  UNIFIED_MAX_GROUP_DEPTH,
  UNIFIED_OBJECT_DEFAULT_NAMES,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableCell,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import type {
  LayerDropPosition,
  LayerDropTarget,
  StoreErrorCode,
  UnifiedStoreErrorCode,
} from "../../store/index.ts";

export type FlattenedLayerRow =
  | {
      readonly key: string;
      readonly kind: "group";
      readonly id: string;
      readonly depth: number;
      readonly parentId: string | null;
      readonly group: UnifiedGroupNode;
      readonly memberCount: number;
      readonly collapsed: boolean;
      readonly ownVisible: boolean;
      readonly ownLocked: boolean;
      readonly effectiveVisible: boolean;
      readonly effectiveLocked: boolean;
      readonly inheritedHidden: boolean;
      readonly inheritedLocked: boolean;
    }
  | {
      readonly key: string;
      readonly kind: "table";
      readonly id: string;
      readonly depth: number;
      readonly parentId: string | null;
      readonly table: UnifiedTableGroup;
      readonly objectIds: readonly string[];
      readonly collapsed: boolean;
      readonly ownVisible: boolean;
      readonly ownLocked: boolean;
      readonly effectiveVisible: boolean;
      readonly effectiveLocked: boolean;
      readonly inheritedHidden: boolean;
      readonly inheritedLocked: boolean;
    }
  | {
      readonly key: string;
      readonly kind: "table-cell";
      readonly id: string;
      readonly tableId: string;
      readonly depth: number;
      readonly parentId: string;
      readonly cell: UnifiedTableCell;
      readonly effectiveVisible: boolean;
      readonly effectiveLocked: boolean;
    }
  | {
      readonly key: string;
      readonly kind: "object";
      readonly id: string;
      readonly depth: number;
      readonly parentId: string | null;
      readonly object: UnifiedObject;
      readonly ownVisible: boolean;
      readonly ownLocked: boolean;
      readonly effectiveVisible: boolean;
      readonly effectiveLocked: boolean;
      readonly inheritedHidden: boolean;
      readonly inheritedLocked: boolean;
    };

export interface DropIndicatorState {
  readonly rowKey: string;
  readonly target: LayerDropTarget;
  readonly position: LayerDropPosition;
  readonly forbidden: boolean;
}

const LEGACY_ENGLISH_DEFAULT_NAMES = new Set([
  "Text",
  "Image",
  "Shape",
  "Line",
  "Sticker",
  "Barcode",
  "DateTime",
  "Symbol",
  "Frame",
]);

function isUntouchedDefaultObjectName(obj: UnifiedObject): boolean {
  const trimmed = obj.name.trim();
  if (trimmed.length === 0) return true;
  if (LEGACY_ENGLISH_DEFAULT_NAMES.has(trimmed)) return true;
  if (trimmed === UNIFIED_OBJECT_DEFAULT_NAMES[obj.type]) return true;
  return trimmed === t(`layers.type.${obj.type}`);
}

/** Resolves a concise display name for an object row without extra descriptive suffixes. */
export function resolveUnifiedObjectDisplayName(obj: UnifiedObject): string {
  const raw = obj.name.trim();
  if (!isUntouchedDefaultObjectName(obj)) {
    return raw;
  }
  if (obj.type === "text") {
    const snippet = obj.content.replace(/\s+/g, " ").trim();
    return snippet.length > 0 ? snippet : t("layers.type.text");
  }
  if (obj.type === "barcode") {
    const snippet = obj.content.replace(/\s+/g, " ").trim();
    return snippet.length > 0 ? snippet : t("layers.type.barcode");
  }
  if (obj.type === "datetime") {
    const snippet = (obj.dt_fixed_value || obj.dt_format).trim();
    return snippet.length > 0 ? snippet : t("layers.type.datetime");
  }
  if (obj.type === "sticker") {
    const def = getUnifiedSticker(obj.sticker_id);
    return def ? t(def.labelKey) : t("layers.type.sticker");
  }
  if (obj.type === "shape") {
    return t(`layers.type.shape.${obj.shape_kind}`);
  }
  return t(`layers.type.${obj.type}`);
}

export function resolveGroupDisplayName(group: UnifiedGroupNode): string {
  const raw = group.name.trim();
  return raw.length > 0 ? raw : t("layers.defaultGroupName");
}

export function resolveTableDisplayName(table: UnifiedTableGroup): string {
  const raw = table.name?.trim() ?? "";
  return raw.length > 0 ? raw : t("layers.defaultTableName");
}

export function resolveTableCellDisplayName(cell: UnifiedTableCell): string {
  const snippet = cell.text.replace(/\s+/g, " ").trim();
  if (snippet.length > 0) return snippet;
  return t("layers.tableCell", { row: cell.row + 1, col: cell.col + 1 });
}

export function makeTableCellRowKey(tableId: string, row: number, col: number): string {
  return `cell:${tableId}:${String(row)}:${String(col)}`;
}

/**
 * Flattens visible nodes from `selectUnifiedLayerTree` in exact top-to-bottom order,
 * respecting group and table collapsed states and computing inherited lock/visibility flags.
 */
export function flattenVisibleLayerTree(
  nodes: readonly LayerTreeNode[],
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
): FlattenedLayerRow[] {
  const objById = new Map(doc.objects.map((o) => [o.id, o]));
  const rows: FlattenedLayerRow[] = [];

  const visit = (list: readonly LayerTreeNode[]): void => {
    for (const node of list) {
      if (node.kind === "group") {
        const g = node.group;
        const ancestors = getGroupAncestors(doc.groups, g.parent_id);
        const ancestorHidden = ancestors.some((a) => !a.visible);
        const ancestorLocked = ancestors.some((a) => a.locked);
        const effectiveVisible = g.visible && !ancestorHidden;
        const effectiveLocked = g.locked || ancestorLocked;

        rows.push({
          key: `group:${g.id}`,
          kind: "group",
          id: g.id,
          depth: node.depth,
          parentId: g.parent_id,
          group: g,
          memberCount: node.memberCount,
          collapsed: g.collapsed,
          ownVisible: g.visible,
          ownLocked: g.locked,
          effectiveVisible,
          effectiveLocked,
          inheritedHidden: ancestorHidden,
          inheritedLocked: ancestorLocked,
        });

        if (!g.collapsed) {
          visit(node.children);
        }
        continue;
      }

      if (node.kind === "table") {
        const members = node.objectIds
          .map((id) => objById.get(id))
          .filter((o): o is UnifiedObject => Boolean(o));
        const parentId = members[0]?.parent_id ?? null;
        const ownVisible = members.length > 0 ? members.some((o) => o.visible) : true;
        const ownLocked = members.length > 0 ? members.every((o) => o.locked) : false;
        const ancestors = getGroupAncestors(doc.groups, parentId);
        const ancestorHidden = ancestors.some((a) => !a.visible);
        const ancestorLocked = ancestors.some((a) => a.locked);
        const effectiveVisible = ownVisible && !ancestorHidden;
        const effectiveLocked = ownLocked || ancestorLocked;
        const collapsed = Boolean(node.table.collapsed);

        rows.push({
          key: `table:${node.table.id}`,
          kind: "table",
          id: node.table.id,
          depth: node.depth,
          parentId,
          table: node.table,
          objectIds: node.objectIds,
          collapsed,
          ownVisible,
          ownLocked,
          effectiveVisible,
          effectiveLocked,
          inheritedHidden: ancestorHidden,
          inheritedLocked: ancestorLocked,
        });

        if (!collapsed) {
          for (const cell of node.table.cells) {
            const cellKey = makeTableCellRowKey(node.table.id, cell.row, cell.col);
            rows.push({
              key: cellKey,
              kind: "table-cell",
              id: cellKey,
              tableId: node.table.id,
              depth: node.depth + 1,
              parentId: node.table.id,
              cell,
              effectiveVisible,
              effectiveLocked,
            });
          }
        }
        continue;
      }

      const obj = node.object;
      const effectiveVisible = isEffectivelyVisible(doc, obj);
      const effectiveLocked = isEffectivelyLocked(doc, obj);
      const inheritedHidden = obj.visible && !effectiveVisible;
      const inheritedLocked = !obj.locked && effectiveLocked;

      rows.push({
        key: `object:${obj.id}`,
        kind: "object",
        id: obj.id,
        depth: node.depth,
        parentId: obj.parent_id,
        object: obj,
        ownVisible: obj.visible,
        ownLocked: obj.locked,
        effectiveVisible,
        effectiveLocked,
        inheritedHidden,
        inheritedLocked,
      });
    }
  };

  visit(nodes);
  return rows;
}

/**
 * Computes the minimal set of IDs (group/table/object) that should move together when dragging `draggedId`.
 */
export function resolveDragSourceIds(
  draggedKind: "group" | "table" | "object",
  draggedId: string,
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  selectedIds: readonly string[],
  selectedGroupIds: readonly string[],
  selectedTableId: string | null,
): string[] {
  const selectedIdSet = new Set(selectedIds);
  const selectedGroupSet = new Set(selectedGroupIds);

  // Keep highest-level selected groups first so dragging a descendant inside a selected group
  // drags only that descendant (allowing drag-out) instead of dragging the ancestor group.
  const topGroups = selectedGroupIds.filter((gid) => {
    const g = doc.groups.find((node) => node.id === gid);
    if (!g) return false;
    return !getGroupAncestors(doc.groups, g.parent_id).some((a) => selectedGroupSet.has(a.id));
  });
  const topGroupSet = new Set(topGroups);

  const coveredObjectIds = new Set<string>();
  for (const gid of topGroups) {
    for (const member of getGroupObjects(doc, gid)) {
      coveredObjectIds.add(member.id);
    }
  }

  const isDraggedPartOfSelection =
    (draggedKind === "group" && topGroupSet.has(draggedId)) ||
    (draggedKind === "table" &&
      (selectedTableId === draggedId ||
        doc.objects.some(
          (o) =>
            o.table_group === draggedId && selectedIdSet.has(o.id) && !coveredObjectIds.has(o.id),
        ))) ||
    (draggedKind === "object" && selectedIdSet.has(draggedId) && !coveredObjectIds.has(draggedId));

  if (!isDraggedPartOfSelection) {
    return [draggedId];
  }

  const result: string[] = [...topGroups];
  const addedTables = new Set<string>();

  for (const objId of selectedIds) {
    if (coveredObjectIds.has(objId)) continue;
    const obj = doc.objects.find((o) => o.id === objId);
    if (!obj) continue;
    if (obj.table_group) {
      if (!addedTables.has(obj.table_group)) {
        addedTables.add(obj.table_group);
        result.push(obj.table_group);
      }
    } else {
      result.push(obj.id);
    }
  }

  return result.length > 0 ? result : [draggedId];
}

/**
 * Resolves drop zone (`"above" | "inside" | "below"`) from cursor Y relative to a row's bounding rect.
 * Groups and tables expose top 25% ("above"), middle 50% ("inside"), bottom 25% ("below").
 * Objects expose top 50% ("above") and bottom 50% ("below").
 * Table cells always resolve to `"inside"` their owning table so store rejects with `TABLE_DROP_FORBIDDEN`.
 */
export function resolveDropPosition(
  rowKind: FlattenedLayerRow["kind"],
  clientY: number,
  rect: Pick<DOMRectReadOnly, "top" | "height">,
): LayerDropPosition {
  if (rowKind === "table-cell") return "inside";
  if (!Number.isFinite(clientY) || rect.height <= 0) {
    return rowKind === "group" || rowKind === "table" ? "inside" : "above";
  }
  const ratio = (clientY - rect.top) / rect.height;
  if (rowKind === "group" || rowKind === "table") {
    if (ratio < 0.25) return "above";
    if (ratio > 0.75) return "below";
    return "inside";
  }
  return ratio < 0.5 ? "above" : "below";
}

function getGroupSubtreeMaxDepth(groups: readonly UnifiedGroupNode[], groupId: string): number {
  let maxChild = 0;
  for (const g of groups) {
    if (g.parent_id === groupId) {
      maxChild = Math.max(maxChild, getGroupSubtreeMaxDepth(groups, g.id));
    }
  }
  return 1 + maxChild;
}

/**
 * Predicts whether a drop indicator should render as visually forbidden (e.g. inside a table,
 * cyclic group drop, or exceeding max group depth). Actual enforcement still runs via `dropLayerItems`.
 */
export function isDropVisuallyForbidden(
  doc: Pick<UnifiedDocument, "groups" | "objects" | "table_groups">,
  sourceIds: readonly string[],
  target: LayerDropTarget,
  position: LayerDropPosition,
): boolean {
  if (sourceIds.length === 0) return false;
  if (target.kind === "table" && position === "inside") return true;

  const groupIdSet = new Set(doc.groups.map((g) => g.id));
  const movedGroupIds = sourceIds.filter((id) => groupIdSet.has(id));

  if (target.kind === "group") {
    for (const gid of movedGroupIds) {
      if (isGroupDescendant(doc.groups, target.id, gid)) return true;
    }
    const targetGroup = doc.groups.find((g) => g.id === target.id);
    if (!targetGroup) return false;
    const parentId = position === "inside" ? targetGroup.id : targetGroup.parent_id;
    const parentDepth = parentId === null ? 0 : getGroupDepth(doc.groups, parentId);
    if (parentDepth < 0) return true;
    for (const gid of movedGroupIds) {
      if (parentDepth + getGroupSubtreeMaxDepth(doc.groups, gid) > UNIFIED_MAX_GROUP_DEPTH) {
        return true;
      }
    }
    return false;
  }

  if (target.kind === "object") {
    if (sourceIds.includes(target.id)) return true;
    const targetObj = doc.objects.find((o) => o.id === target.id);
    if (!targetObj) return false;
    if (targetObj.parent_id !== null) {
      for (const gid of movedGroupIds) {
        if (isGroupDescendant(doc.groups, targetObj.parent_id, gid)) return true;
      }
      const parentDepth = getGroupDepth(doc.groups, targetObj.parent_id);
      for (const gid of movedGroupIds) {
        if (parentDepth + getGroupSubtreeMaxDepth(doc.groups, gid) > UNIFIED_MAX_GROUP_DEPTH) {
          return true;
        }
      }
    }
    return false;
  }

  if (target.kind === "table" && sourceIds.includes(target.id)) {
    return true;
  }

  return false;
}

/** Returns group ancestor breadcrumb ordered from outermost group to `editingGroupId`. */
export function buildEditingGroupBreadcrumb(
  groups: readonly UnifiedGroupNode[],
  editingGroupId: string | null,
): readonly UnifiedGroupNode[] {
  if (editingGroupId === null) return [];
  const active = groups.find((g) => g.id === editingGroupId);
  if (!active) return [];
  const ancestors = getGroupAncestors(groups, active.parent_id);
  return [...ancestors.reverse(), active];
}

/** Checks whether any descendant object of `groupId` is in `selectedIdSet`. */
export function groupHasSelectedDescendant(
  doc: Pick<UnifiedDocument, "groups" | "objects">,
  groupId: string,
  selectedIdSet: ReadonlySet<string>,
  selectedGroupSet: ReadonlySet<string>,
): boolean {
  if (selectedGroupSet.has(groupId)) return false;
  return getGroupObjects(doc, groupId).some((o) => selectedIdSet.has(o.id));
}

/** Translates a `UnifiedStoreErrorCode` into a concise user-facing Chinese hint. */
export function translateUnifiedLayerError(code: UnifiedStoreErrorCode): string {
  const key = `layers.error.${code}`;
  const localized = t(key);
  if (localized !== key) return localized;
  return translateStoreError(code as StoreErrorCode);
}
