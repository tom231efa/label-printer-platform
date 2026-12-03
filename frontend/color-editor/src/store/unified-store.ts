import { useStore } from "zustand";
import { createStore, type StoreApi } from "zustand/vanilla";
import {
  buildLayerTree,
  type ColorModeCapabilities,
  type GuideLineSpec,
  type GuideRegionSpec,
  getModeCapabilities,
  type LayerTreeNode,
  type ManualCutLineItem,
  type MonoImageSettings,
  type SequenceSpec,
  type UnifiedBackgroundSpec,
  type UnifiedCanvasSpec,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedObjectType,
  type UnifiedPageFrameSpec,
  type UnifiedPrintPrefs,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../model/index.ts";
import {
  type ColorCapabilityMismatch,
  createUnifiedColorModeSlice,
  type PendingColorDowngrade,
  type UnifiedColorModeSlice,
} from "./unified-color-mode-slice.ts";
import { createUnifiedDocumentSlice, type UnifiedDocumentSlice } from "./unified-document-slice.ts";
import { createUnifiedGroupsSlice, type UnifiedGroupsSlice } from "./unified-groups-slice.ts";
import {
  computeUnifiedDocumentFingerprint,
  createUnifiedHistorySlice,
  type UnifiedHistorySlice,
} from "./unified-history.ts";
import type {
  CreateUnifiedDocumentSliceOptions,
  UnifiedNewObjectDefaultsResolver,
} from "./unified-new-object-defaults.ts";
import {
  createUnifiedSelectionSlice,
  type UnifiedCanvasDisplayOptions,
  type UnifiedSelectionSlice,
} from "./unified-selection-slice.ts";
import { registerStoreForFontLoadSync } from "./unified-text-sizing.ts";

export type UnifiedEditorStore = UnifiedDocumentSlice &
  UnifiedGroupsSlice &
  UnifiedColorModeSlice &
  UnifiedHistorySlice &
  UnifiedSelectionSlice;

export type UnifiedEditorStoreApi = StoreApi<UnifiedEditorStore>;

export type UnifiedInspectorTargetKind = "page" | "table" | "group" | "multi" | UnifiedObjectType;

export interface CreateUnifiedEditorStoreOptions extends CreateUnifiedDocumentSliceOptions {
  readonly newObjectDefaultsResolver?: UnifiedNewObjectDefaultsResolver | null;
}

export function createUnifiedEditorStore(
  initialDocument?: UnifiedDocument,
  options?: CreateUnifiedEditorStoreOptions,
): UnifiedEditorStoreApi {
  const store = createStore<UnifiedEditorStore>()((...args) => ({
    ...createUnifiedDocumentSlice(initialDocument, options)(...args),
    ...createUnifiedGroupsSlice(...args),
    ...createUnifiedColorModeSlice(...args),
    ...createUnifiedHistorySlice(...args),
    ...createUnifiedSelectionSlice(...args),
  }));
  registerStoreForFontLoadSync(store);
  return store;
}

export const unifiedEditorStore: UnifiedEditorStoreApi = createUnifiedEditorStore();

export function useUnifiedEditorStore<T>(
  selector: (state: UnifiedEditorStore) => T,
  store: UnifiedEditorStoreApi = unifiedEditorStore,
): T {
  return useStore(store, selector);
}

function getStoreCacheKey(state: UnifiedEditorStore): object {
  return typeof state.newDocument === "function" ? state.newDocument : state;
}

function createStoreMemoSelector<Deps extends readonly unknown[], Result>(
  getDeps: (state: UnifiedEditorStore) => Deps,
  compute: (state: UnifiedEditorStore) => Result,
  isResultEqual?: (prev: Result, next: Result) => boolean,
): (state: UnifiedEditorStore) => Result {
  const cache = new WeakMap<object, { deps: Deps; result: Result }>();
  return (state: UnifiedEditorStore): Result => {
    const key = getStoreCacheKey(state);
    const deps = getDeps(state);
    const entry = cache.get(key);
    if (entry && entry.deps.length === deps.length) {
      let same = true;
      for (let i = 0; i < deps.length; i += 1) {
        if (!Object.is(entry.deps[i], deps[i])) {
          same = false;
          break;
        }
      }
      if (same) return entry.result;
    }
    const next = compute(state);
    if (entry && isResultEqual?.(entry.result, next)) {
      cache.set(key, { deps, result: entry.result });
      return entry.result;
    }
    cache.set(key, { deps, result: next });
    return next;
  };
}

const documentFingerprintCache = new WeakMap<UnifiedDocument, string>();

function getCachedDocumentFingerprint(doc: UnifiedDocument): string {
  const cached = documentFingerprintCache.get(doc);
  if (cached !== undefined) return cached;
  const fp = computeUnifiedDocumentFingerprint(doc);
  documentFingerprintCache.set(doc, fp);
  return fp;
}

export const selectUnifiedDocument = (state: UnifiedEditorStore): UnifiedDocument => state.document;
export const selectUnifiedDocumentName = (state: UnifiedEditorStore): string => state.documentName;
export const selectUnifiedCanvas = (state: UnifiedEditorStore): UnifiedCanvasSpec =>
  state.document.canvas;
export const selectUnifiedColorMode = (state: UnifiedEditorStore): UnifiedColorMode =>
  state.document.color_mode;
export const selectUnifiedColorModeCapabilities = (
  state: UnifiedEditorStore,
): ColorModeCapabilities => getModeCapabilities(state.document.color_mode);
export const selectUnifiedBackground = (state: UnifiedEditorStore): UnifiedBackgroundSpec =>
  state.document.background;
export const selectUnifiedPageFrame = (state: UnifiedEditorStore): UnifiedPageFrameSpec | null =>
  state.document.page_frame;
export const selectUnifiedObjects = (state: UnifiedEditorStore): readonly UnifiedObject[] =>
  state.document.objects;
export const selectUnifiedGroups = (state: UnifiedEditorStore): readonly UnifiedGroupNode[] =>
  state.document.groups;
export const selectUnifiedTableGroups = (state: UnifiedEditorStore): readonly UnifiedTableGroup[] =>
  state.document.table_groups;
export const selectUnifiedGuides = (state: UnifiedEditorStore): readonly GuideLineSpec[] =>
  state.document.guides;
export const selectUnifiedGuideRegions = (state: UnifiedEditorStore): readonly GuideRegionSpec[] =>
  state.document.guide_regions;
export const selectUnifiedSequence = (state: UnifiedEditorStore): SequenceSpec =>
  state.document.sequence;
export const selectUnifiedImageSettings = (state: UnifiedEditorStore): MonoImageSettings =>
  state.document.image_settings;
export const selectUnifiedPrintPrefs = (state: UnifiedEditorStore): UnifiedPrintPrefs =>
  state.document.print_prefs;

export const selectUnifiedLayerTree: (state: UnifiedEditorStore) => LayerTreeNode[] =
  createStoreMemoSelector(
    (state) => [state.document.groups, state.document.objects, state.document.table_groups],
    (state) => buildLayerTree(state.document),
  );

export const selectUnifiedObjectById =
  (id: string) =>
  (state: UnifiedEditorStore): UnifiedObject | undefined =>
    state.document.objects.find((obj) => obj.id === id);

export const selectUnifiedGroupById =
  (id: string) =>
  (state: UnifiedEditorStore): UnifiedGroupNode | undefined =>
    state.document.groups.find((g) => g.id === id);

export const selectUnifiedTableById =
  (id: string) =>
  (state: UnifiedEditorStore): UnifiedTableGroup | undefined =>
    state.document.table_groups.find((t) => t.id === id);

export const selectUnifiedSelectedIds = (state: UnifiedEditorStore): readonly string[] =>
  state.selectedIds;
export const selectUnifiedSelectedGroupIds = (state: UnifiedEditorStore): readonly string[] =>
  state.selectedGroupIds;
export const selectUnifiedEditingGroupId = (state: UnifiedEditorStore): string | null =>
  state.editingGroupId;
export const selectUnifiedSelectedTableId = (state: UnifiedEditorStore): string | null =>
  state.selectedTableId;
export const selectUnifiedSelectedTableCell = (
  state: UnifiedEditorStore,
): UnifiedTableCellRef | null => state.selectedTableCell;
export const selectUnifiedEditingTextId = (state: UnifiedEditorStore): string | null =>
  state.editingTextId;
export const selectUnifiedSelectedCutLineId = (state: UnifiedEditorStore): string | null =>
  state.selectedCutLineId;
export const selectUnifiedSelectedCutLine = (
  state: UnifiedEditorStore,
): ManualCutLineItem | null => {
  if (state.selectedCutLineId === null) return null;
  return (
    (state.document.canvas.cut_lines ?? []).find((c) => c.id === state.selectedCutLineId) ?? null
  );
};

export const selectUnifiedSelectedObjects: (state: UnifiedEditorStore) => UnifiedObject[] =
  createStoreMemoSelector(
    (state) => [state.selectedIds, state.document.objects],
    (state) => {
      if (state.selectedIds.length === 0) return [];
      const idSet = new Set(state.selectedIds);
      return state.document.objects.filter((o) => idSet.has(o.id));
    },
    (prev, next) =>
      prev.length === next.length && prev.every((item, index) => Object.is(item, next[index])),
  );

export const selectUnifiedSingleSelectedObject = (
  state: UnifiedEditorStore,
): UnifiedObject | null => {
  if (state.selectedGroupIds.length > 0 || state.selectedTableId !== null) return null;
  if (state.selectedIds.length !== 1) return null;
  const targetId = state.selectedIds[0];
  return state.document.objects.find((o) => o.id === targetId) ?? null;
};

export const selectUnifiedSingleSelectedGroup = (
  state: UnifiedEditorStore,
): UnifiedGroupNode | null => {
  if (state.selectedGroupIds.length !== 1) return null;
  const targetId = state.selectedGroupIds[0];
  return state.document.groups.find((g) => g.id === targetId) ?? null;
};

export const selectUnifiedActiveTable = (state: UnifiedEditorStore): UnifiedTableGroup | null => {
  if (state.selectedTableId === null) return null;
  return state.document.table_groups.find((t) => t.id === state.selectedTableId) ?? null;
};

export const selectUnifiedInspectorTarget = (
  state: UnifiedEditorStore,
): UnifiedInspectorTargetKind => {
  if (state.selectedTableId !== null) return "table";
  if (state.selectedGroupIds.length === 1) return "group";
  if (state.selectedGroupIds.length > 1) return "multi";
  if (state.selectedIds.length === 0) return "page";
  if (state.selectedIds.length === 1) {
    const obj = state.document.objects.find((o) => o.id === state.selectedIds[0]);
    return obj ? obj.type : "page";
  }
  return "multi";
};

export const selectUnifiedCanUndo = (state: UnifiedEditorStore): boolean =>
  state.transactionSnapshot === null && state.past.length > 0;
export const selectUnifiedCanRedo = (state: UnifiedEditorStore): boolean =>
  state.transactionSnapshot === null && state.future.length > 0;
export const selectUnifiedIsInTransaction = (state: UnifiedEditorStore): boolean =>
  state.transactionSnapshot !== null;
export const selectUnifiedHistoryDepth: (state: UnifiedEditorStore) => {
  past: number;
  future: number;
} = createStoreMemoSelector(
  (state) => [state.past.length, state.future.length],
  (state) => ({
    past: state.past.length,
    future: state.future.length,
  }),
);
export const selectUnifiedIsDirty = (state: UnifiedEditorStore): boolean =>
  getCachedDocumentFingerprint(state.document) !== state.savedFingerprint;

export const selectUnifiedPendingColorDowngrade = (
  state: UnifiedEditorStore,
): PendingColorDowngrade | null => state.pendingColorDowngrade;
export const selectUnifiedColorCapabilityMismatch = (
  state: UnifiedEditorStore,
): ColorCapabilityMismatch | null => state.colorCapabilityMismatch;

export const selectUnifiedZoom = (state: UnifiedEditorStore): number => state.zoom;
export const selectUnifiedPan: (state: UnifiedEditorStore) => { panX: number; panY: number } =
  createStoreMemoSelector(
    (state) => [state.panX, state.panY],
    (state) => ({
      panX: state.panX,
      panY: state.panY,
    }),
  );
export const selectUnifiedCanvasDisplayOptions: (
  state: UnifiedEditorStore,
) => UnifiedCanvasDisplayOptions = createStoreMemoSelector(
  (state) => [
    state.showGrid,
    state.gridStepMm,
    state.showRulers,
    state.showSafeArea,
    state.showBleed,
    state.showGuides,
    state.showGuideRegions,
    state.snapEnabled,
    state.tapePreviewEnabled,
    state.bicolorSimulation,
  ],
  (state) => ({
    showGrid: state.showGrid,
    gridStepMm: state.gridStepMm,
    showRulers: state.showRulers,
    showSafeArea: state.showSafeArea,
    showBleed: state.showBleed,
    showGuides: state.showGuides,
    showGuideRegions: state.showGuideRegions,
    snapEnabled: state.snapEnabled,
    tapePreviewEnabled: state.tapePreviewEnabled,
    bicolorSimulation: state.bicolorSimulation,
  }),
);
