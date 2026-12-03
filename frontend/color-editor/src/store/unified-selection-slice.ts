import type { StateCreator } from "zustand/vanilla";
import {
  getGroupAncestors,
  getGroupDepth,
  getGroupDescendantGroupIds,
  getGroupObjects,
  isAutoFitActive,
  isEffectivelyLocked,
  isEffectivelyVisible,
  normalizeContiguousZBands,
  UNIFIED_MAX_GROUP_DEPTH,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../model/index.ts";
import type { OffsetMm } from "./unified-document-helpers.ts";
import {
  cloneUnifiedObject,
  commitUnifiedMutation,
  generateUnifiedId,
  type UnifiedMutationResult,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";
import { shiftAutoFitAnchorInDraft } from "./unified-text-autofit.ts";

export const UNIFIED_MIN_VIEWPORT_ZOOM = 0.1;
export const UNIFIED_MAX_VIEWPORT_ZOOM = 8;

const DEFAULT_PASTE_OFFSET_MM: OffsetMm = { dx: 2, dy: 2 };

export interface UnifiedClipboardPayload {
  readonly objects: readonly UnifiedObject[];
  readonly groups: readonly UnifiedGroupNode[];
  readonly tableGroups: readonly UnifiedTableGroup[];
}

export interface UnifiedCanvasDisplayOptions {
  readonly showGrid: boolean;
  readonly gridStepMm: number;
  readonly showRulers: boolean;
  readonly showSafeArea: boolean;
  readonly showBleed: boolean;
  readonly showGuides: boolean;
  readonly showGuideRegions: boolean;
  readonly snapEnabled: boolean;
  readonly tapePreviewEnabled: boolean;
  readonly bicolorSimulation: boolean;
}

export interface UnifiedSelectionSliceState extends UnifiedCanvasDisplayOptions {
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly editingGroupId: string | null;
  readonly selectedTableId: string | null;
  readonly selectedTableCell: UnifiedTableCellRef | null;
  readonly editingTextId: string | null;
  readonly selectedCutLineId: string | null;
  readonly clipboard: UnifiedClipboardPayload;
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
}

export interface UnifiedSelectionSliceActions {
  setSelectedIds: (ids: readonly string[]) => void;
  selectObject: (id: string, options?: { additive?: boolean; resolveTopGroup?: boolean }) => void;
  toggleObjectSelection: (id: string) => void;
  selectGroup: (groupId: string, options?: { additive?: boolean }) => void;
  selectTable: (tableId: string, cell?: UnifiedTableCellRef | null) => void;
  selectTableCell: (tableId: string, cell: UnifiedTableCellRef | null) => void;
  selectCutLine: (id: string | null) => void;
  selectAll: () => void;
  clearSelection: () => void;
  enterGroupEdit: (groupId: string) => UnifiedMutationResult;
  exitGroupEdit: () => void;
  exitAllGroupEdits: () => void;
  setEditingTextId: (id: string | null) => void;
  copyObjects: (ids: readonly string[]) => UnifiedMutationResult<number>;
  cutObjects: (ids: readonly string[]) => UnifiedMutationResult<readonly string[]>;
  pasteObjects: (
    offsetMm?: OffsetMm,
    options?: { parentId?: string | null },
  ) => UnifiedMutationResult<readonly UnifiedObject[]>;
  duplicateObjects: (
    ids: readonly string[],
    offsetMm?: OffsetMm,
  ) => UnifiedMutationResult<readonly UnifiedObject[]>;
  setZoom: (zoom: number) => void;
  setPan: (panX: number, panY: number) => void;
  setViewport: (viewport: { zoom?: number; panX?: number; panY?: number }) => void;
  resetViewport: () => void;
  setCanvasDisplayOptions: (patch: Partial<UnifiedCanvasDisplayOptions>) => void;
  resetSelectionState: () => void;
}

export type UnifiedSelectionSlice = UnifiedSelectionSliceState & UnifiedSelectionSliceActions;

export const DEFAULT_UNIFIED_SELECTION_STATE: UnifiedSelectionSliceState = {
  selectedIds: [],
  selectedGroupIds: [],
  editingGroupId: null,
  selectedTableId: null,
  selectedTableCell: null,
  editingTextId: null,
  selectedCutLineId: null,
  clipboard: { objects: [], groups: [], tableGroups: [] },
  zoom: 1,
  panX: 0,
  panY: 0,
  showGrid: false,
  gridStepMm: 1,
  showRulers: true,
  showSafeArea: true,
  showBleed: true,
  showGuides: true,
  showGuideRegions: true,
  snapEnabled: true,
  tapePreviewEnabled: true,
  bicolorSimulation: false,
};

function clampZoom(value: number): number {
  if (!Number.isFinite(value)) return 1;
  return Math.max(UNIFIED_MIN_VIEWPORT_ZOOM, Math.min(UNIFIED_MAX_VIEWPORT_ZOOM, value));
}

function sanitizeFinite(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

function dedupeIds(ids: readonly string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const id of ids) {
    if (!seen.has(id)) {
      seen.add(id);
      out.push(id);
    }
  }
  return out;
}

function resolveTopSelectableGroup(
  groups: UnifiedDocument["groups"],
  parentId: string | null,
  scopeGroupId: string | null,
): string | null {
  if (parentId === null || parentId === scopeGroupId) return null;
  const ancestors = getGroupAncestors(groups, parentId);
  if (scopeGroupId === null) return ancestors[ancestors.length - 1]?.id ?? null;
  const scopeIdx = ancestors.findIndex((g) => g.id === scopeGroupId);
  if (scopeIdx === -1) return ancestors[ancestors.length - 1]?.id ?? null;
  return scopeIdx > 0 ? (ancestors[scopeIdx - 1]?.id ?? null) : null;
}

function buildClipboardPayload(
  doc: UnifiedDocument,
  rawIds: readonly string[],
): UnifiedClipboardPayload | null {
  const groupSet = new Set<string>();
  const objSet = new Set<string>();
  const groupById = new Map(doc.groups.map((g) => [g.id, g]));
  const tableIds = new Set(doc.table_groups.map((t) => t.id));

  for (const id of rawIds) {
    if (groupById.has(id)) {
      groupSet.add(id);
      for (const m of getGroupObjects(doc, id)) objSet.add(m.id);
    } else if (tableIds.has(id)) {
      for (const o of doc.objects) if (o.table_group === id) objSet.add(o.id);
    } else {
      const obj = doc.objects.find((o) => o.id === id);
      if (!obj) continue;
      if (obj.table_group) {
        for (const o of doc.objects) if (o.table_group === obj.table_group) objSet.add(o.id);
      } else {
        objSet.add(obj.id);
      }
    }
  }

  const objects = doc.objects.filter((o) => objSet.has(o.id)).map((o) => cloneUnifiedObject(o));
  if (objects.length === 0) return null;

  for (const g of doc.groups) {
    if (getGroupAncestors(doc.groups, g.parent_id).some((a) => groupSet.has(a.id))) {
      groupSet.add(g.id);
    }
  }
  const groups = doc.groups.filter((g) => groupSet.has(g.id)).map((g) => ({ ...g }));
  const usedTableIds = new Set(
    objects.map((o) => o.table_group).filter((v): v is string => Boolean(v)),
  );
  const tableGroups = doc.table_groups
    .filter((t) => usedTableIds.has(t.id))
    .map((t) => JSON.parse(JSON.stringify(t)) as UnifiedTableGroup);

  return { objects, groups, tableGroups };
}

function maxPayloadGroupDepth(groups: readonly UnifiedGroupNode[]): number {
  if (groups.length === 0) return 0;
  const ids = new Set(groups.map((g) => g.id));
  const depthOf = (groupId: string, seen: Set<string>): number => {
    const node = groups.find((g) => g.id === groupId);
    if (!node || seen.has(groupId)) return 0;
    seen.add(groupId);
    if (node.parent_id !== null && ids.has(node.parent_id)) {
      return 1 + depthOf(node.parent_id, seen);
    }
    return 1;
  };
  let best = 0;
  for (const g of groups) {
    best = Math.max(best, depthOf(g.id, new Set()));
  }
  return best;
}

function appendClipboardToDraft(
  draft: UnifiedDocument,
  payload: UnifiedClipboardPayload,
  offsetMm: OffsetMm,
  pasteParentId: string | null = null,
): UnifiedMutationResult<UnifiedObject[]> {
  let baseDepth = 0;
  if (pasteParentId !== null) {
    if (!draft.groups.some((g) => g.id === pasteParentId)) {
      return unifiedFail("GROUP_PARENT_NOT_FOUND");
    }
    baseDepth = getGroupDepth(draft.groups, pasteParentId);
    if (baseDepth < 0) return unifiedFail("GROUP_PARENT_NOT_FOUND");
  }
  if (baseDepth + maxPayloadGroupDepth(payload.groups) > UNIFIED_MAX_GROUP_DEPTH) {
    return unifiedFail("GROUP_MAX_DEPTH_EXCEEDED");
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

  const payloadGroupIds = new Set(payload.groups.map((g) => g.id));
  const groupIdMap = new Map<string, string>();
  for (const g of payload.groups) groupIdMap.set(g.id, nextId("group"));

  const tableIdMap = new Map<string, string>();
  for (const t of payload.tableGroups) {
    const newTid = nextId("table");
    tableIdMap.set(t.id, newTid);
    const clonedTable = JSON.parse(JSON.stringify(t)) as UnifiedTableGroup;
    clonedTable.id = newTid;
    clonedTable.x_mm += offsetMm.dx;
    clonedTable.y_mm += offsetMm.dy;
    draft.table_groups.push(clonedTable);
  }

  for (const g of payload.groups) {
    const mappedId = groupIdMap.get(g.id);
    if (!mappedId) continue;
    const mappedParent =
      g.parent_id !== null && payloadGroupIds.has(g.parent_id)
        ? (groupIdMap.get(g.parent_id) ?? null)
        : pasteParentId;
    draft.groups.push({ ...g, id: mappedId, parent_id: mappedParent, locked: false });
  }

  const created: UnifiedObject[] = [];
  for (const src of payload.objects) {
    const copy = cloneUnifiedObject(src);
    copy.id = nextId(src.type);
    if (isAutoFitActive(copy)) {
      shiftAutoFitAnchorInDraft(copy, offsetMm.dx, offsetMm.dy);
    }
    copy.x_mm += offsetMm.dx;
    copy.y_mm += offsetMm.dy;
    copy.locked = false;
    copy.link_id = null;
    copy.parent_id =
      src.parent_id !== null && payloadGroupIds.has(src.parent_id)
        ? (groupIdMap.get(src.parent_id) ?? pasteParentId)
        : pasteParentId;
    if (src.table_group && tableIdMap.has(src.table_group)) {
      copy.table_group = tableIdMap.get(src.table_group) ?? null;
    }
    draft.objects.push(copy);
    created.push(cloneUnifiedObject(copy));
  }

  if (draft.groups.length > 0) {
    draft.objects = normalizeContiguousZBands(draft.groups, draft.objects);
  }
  return unifiedOk(created);
}

export const createUnifiedSelectionSlice: StateCreator<
  UnifiedEditorStore,
  [],
  [],
  UnifiedSelectionSlice
> = (set, get) => ({
  ...DEFAULT_UNIFIED_SELECTION_STATE,

  setSelectedIds(ids) {
    const doc = get().document;
    const objById = new Map(doc.objects.map((o) => [o.id, o]));
    const unique = dedupeIds(ids).filter((id) => objById.has(id));
    const tableIds = new Set(
      unique
        .map((id) => objById.get(id)?.table_group ?? null)
        .filter((v): v is string => v !== null),
    );
    const sameTable =
      unique.length > 0 &&
      tableIds.size === 1 &&
      unique.every((id) => objById.get(id)?.table_group === [...tableIds][0]);
    const selectedTableId = sameTable ? ([...tableIds][0] ?? null) : null;
    const firstObj = unique.length === 1 ? objById.get(unique[0] ?? "") : undefined;
    set({
      selectedIds: unique,
      selectedGroupIds: [],
      selectedTableId,
      selectedTableCell:
        selectedTableId && firstObj?.table_cell ? { ...firstObj.table_cell } : null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  selectObject(id, options) {
    const state = get();
    const doc = state.document;
    const obj = doc.objects.find((o) => o.id === id);
    if (!obj) return;

    if (options?.resolveTopGroup) {
      const topGroupId = resolveTopSelectableGroup(doc.groups, obj.parent_id, state.editingGroupId);
      if (topGroupId !== null) {
        get().selectGroup(topGroupId, { additive: options.additive });
        return;
      }
    }

    if (options?.additive) {
      if (state.selectedIds.includes(id)) return;
      set({
        selectedIds: [...state.selectedIds, id],
        selectedTableId: null,
        selectedTableCell: null,
        editingTextId: null,
        selectedCutLineId: null,
      });
      return;
    }

    if (obj.table_group) {
      const tableIds = doc.objects
        .filter((o) => o.table_group === obj.table_group)
        .map((o) => o.id);
      set({
        selectedIds: tableIds,
        selectedGroupIds: [],
        selectedTableId: obj.table_group,
        selectedTableCell: obj.table_cell ? { ...obj.table_cell } : null,
        editingTextId: null,
        selectedCutLineId: null,
      });
      return;
    }

    set({
      selectedIds: [id],
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  toggleObjectSelection(id) {
    const state = get();
    if (!state.document.objects.some((o) => o.id === id)) return;
    set({
      selectedIds: state.selectedIds.includes(id)
        ? state.selectedIds.filter((item) => item !== id)
        : [...state.selectedIds, id],
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  selectGroup(groupId, options) {
    const state = get();
    const doc = state.document;
    if (!doc.groups.some((g) => g.id === groupId)) return;
    const memberIds = getGroupObjects(doc, groupId).map((o) => o.id);
    if (options?.additive) {
      set({
        selectedIds: dedupeIds([...state.selectedIds, ...memberIds]),
        selectedGroupIds: state.selectedGroupIds.includes(groupId)
          ? state.selectedGroupIds
          : [...state.selectedGroupIds, groupId],
        selectedTableId: null,
        selectedTableCell: null,
        editingTextId: null,
        selectedCutLineId: null,
      });
      return;
    }
    set({
      selectedIds: memberIds,
      selectedGroupIds: [groupId],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  selectTable(tableId, cell = null) {
    const doc = get().document;
    const table = doc.table_groups.find((t) => t.id === tableId);
    if (!table) return;
    const memberIds = doc.objects.filter((o) => o.table_group === tableId).map((o) => o.id);
    const validCell =
      cell && table.cells.some((c) => c.row === cell.row && c.col === cell.col)
        ? { row: cell.row, col: cell.col }
        : null;
    set({
      selectedIds: memberIds,
      selectedGroupIds: [],
      selectedTableId: tableId,
      selectedTableCell: validCell,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  selectTableCell(tableId, cell) {
    const doc = get().document;
    const table = doc.table_groups.find((t) => t.id === tableId);
    if (!table) return;
    if (cell === null) {
      get().selectTable(tableId, null);
      return;
    }
    if (!table.cells.some((c) => c.row === cell.row && c.col === cell.col)) return;
    const cellObjIds = doc.objects
      .filter(
        (o) =>
          o.table_group === tableId &&
          o.table_cell?.row === cell.row &&
          o.table_cell?.col === cell.col,
      )
      .map((o) => o.id);
    set({
      selectedIds:
        cellObjIds.length > 0
          ? cellObjIds
          : doc.objects.filter((o) => o.table_group === tableId).map((o) => o.id),
      selectedGroupIds: [],
      selectedTableId: tableId,
      selectedTableCell: { row: cell.row, col: cell.col },
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  selectCutLine(id) {
    if (id === null) {
      if (get().selectedCutLineId !== null) set({ selectedCutLineId: null });
      return;
    }
    const cutLines = get().document.canvas.cut_lines ?? [];
    if (!cutLines.some((c) => c.id === id)) return;
    set({
      selectedIds: [],
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: id,
    });
  },

  selectAll() {
    const state = get();
    const doc = state.document;
    const scopeGroupIds =
      state.editingGroupId !== null
        ? getGroupDescendantGroupIds(doc.groups, state.editingGroupId)
        : null;
    const ids = doc.objects
      .filter((o) => {
        if (scopeGroupIds !== null && (o.parent_id === null || !scopeGroupIds.has(o.parent_id))) {
          return false;
        }
        return isEffectivelyVisible(doc, o) && !isEffectivelyLocked(doc, o);
      })
      .map((o) => o.id);
    set({
      selectedIds: ids,
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  clearSelection() {
    set({
      selectedIds: [],
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
      selectedCutLineId: null,
    });
  },

  enterGroupEdit(groupId) {
    const state = get();
    const group = state.document.groups.find((g) => g.id === groupId);
    if (!group) return unifiedFail("GROUP_NOT_FOUND");
    if (isEffectivelyLocked(state.document, group)) return unifiedFail("GROUP_LOCKED");
    const allowedIds = new Set(getGroupObjects(state.document, groupId).map((o) => o.id));
    set({
      editingGroupId: groupId,
      selectedIds: state.selectedIds.filter((id) => allowedIds.has(id)),
      selectedGroupIds: [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
    });
    return unifiedOk();
  },

  exitGroupEdit() {
    const state = get();
    if (state.editingGroupId === null) return;
    const current = state.document.groups.find((g) => g.id === state.editingGroupId);
    const parentId = current?.parent_id ?? null;
    const memberIds = current ? getGroupObjects(state.document, current.id).map((o) => o.id) : [];
    set({
      editingGroupId: parentId,
      selectedIds: memberIds,
      selectedGroupIds: current ? [current.id] : [],
      selectedTableId: null,
      selectedTableCell: null,
      editingTextId: null,
    });
  },

  exitAllGroupEdits() {
    if (get().editingGroupId !== null) set({ editingGroupId: null });
  },

  setEditingTextId(id) {
    if (id === null) {
      set({ editingTextId: null });
      return;
    }
    const doc = get().document;
    const obj = doc.objects.find((o) => o.id === id);
    if (obj?.type !== "text" || obj.edit_locked) return;
    set({
      editingTextId: id,
      selectedIds: [id],
      selectedGroupIds: [],
      selectedTableId: obj.table_group ?? null,
      selectedTableCell: obj.table_cell ? { ...obj.table_cell } : null,
      selectedCutLineId: null,
    });
  },

  copyObjects(ids) {
    if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
    const payload = buildClipboardPayload(get().document, ids);
    if (!payload) return unifiedFail("OBJECT_NOT_FOUND");
    set({ clipboard: payload });
    return unifiedOk(payload.objects.length);
  },

  cutObjects(ids) {
    if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
    const payload = buildClipboardPayload(get().document, ids);
    if (!payload) return unifiedFail("OBJECT_NOT_FOUND");
    const res = get().removeObjects(payload.objects.map((o) => o.id));
    if (!res.ok) return res;
    set({ clipboard: payload });
    return res;
  },

  pasteObjects(offsetMm = DEFAULT_PASTE_OFFSET_MM, options) {
    const payload = get().clipboard;
    if (payload.objects.length === 0) return unifiedFail("CLIPBOARD_EMPTY");
    return commitUnifiedMutation<readonly UnifiedObject[]>(
      get,
      set,
      (draft) =>
        appendClipboardToDraft(
          draft,
          payload,
          offsetMm,
          options?.parentId !== undefined ? options.parentId : get().editingGroupId,
        ),
      {
        selection: (created) => ({
          selectedIds: created.map((o) => o.id),
          selectedGroupIds: [],
          selectedTableId: null,
          selectedTableCell: null,
          editingTextId: null,
          selectedCutLineId: null,
        }),
      },
    );
  },

  duplicateObjects(ids, offsetMm = DEFAULT_PASTE_OFFSET_MM) {
    if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
    const payload = buildClipboardPayload(get().document, ids);
    if (!payload) return unifiedFail("OBJECT_NOT_FOUND");
    return commitUnifiedMutation<readonly UnifiedObject[]>(
      get,
      set,
      (draft) => appendClipboardToDraft(draft, payload, offsetMm, null),
      {
        selection: (created) => ({
          selectedIds: created.map((o) => o.id),
          selectedGroupIds: [],
          selectedTableId: null,
          selectedTableCell: null,
          editingTextId: null,
          selectedCutLineId: null,
        }),
      },
    );
  },

  setZoom(zoom) {
    set({ zoom: clampZoom(zoom) });
  },

  setPan(panX, panY) {
    const state = get();
    set({
      panX: sanitizeFinite(panX, state.panX),
      panY: sanitizeFinite(panY, state.panY),
    });
  },

  setViewport(viewport) {
    const state = get();
    set({
      zoom: viewport.zoom !== undefined ? clampZoom(viewport.zoom) : state.zoom,
      panX: viewport.panX !== undefined ? sanitizeFinite(viewport.panX, state.panX) : state.panX,
      panY: viewport.panY !== undefined ? sanitizeFinite(viewport.panY, state.panY) : state.panY,
    });
  },

  resetViewport() {
    set({ zoom: 1, panX: 0, panY: 0 });
  },

  setCanvasDisplayOptions(patch) {
    set((state) => ({
      showGrid: patch.showGrid ?? state.showGrid,
      gridStepMm:
        patch.gridStepMm !== undefined && Number.isFinite(patch.gridStepMm) && patch.gridStepMm > 0
          ? patch.gridStepMm
          : state.gridStepMm,
      showRulers: patch.showRulers ?? state.showRulers,
      showSafeArea: patch.showSafeArea ?? state.showSafeArea,
      showBleed: patch.showBleed ?? state.showBleed,
      showGuides: patch.showGuides ?? state.showGuides,
      showGuideRegions: patch.showGuideRegions ?? state.showGuideRegions,
      snapEnabled: patch.snapEnabled ?? state.snapEnabled,
      tapePreviewEnabled: patch.tapePreviewEnabled ?? state.tapePreviewEnabled,
      bicolorSimulation: patch.bicolorSimulation ?? state.bicolorSimulation,
    }));
  },

  resetSelectionState() {
    set({ ...DEFAULT_UNIFIED_SELECTION_STATE });
  },
});
