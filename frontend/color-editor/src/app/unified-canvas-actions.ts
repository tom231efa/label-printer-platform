import { createSnippetFromSelection, type UnifiedSnippetStore } from "../assets/unified-catalog.ts";
import type { CanvasContextMenuActionEvent } from "../canvas/context-menu/index.ts";
import { findChildGroupInScope } from "../canvas/guides/group-editing.ts";
import type { UnifiedInlineTextTarget } from "../canvas/inline-text/index.ts";
import { resolveSnippetErrorMessage } from "../features/library/index.ts";
import {
  evaluateTilingSupport,
  type UnifiedPrintCapabilities,
  type UnifiedPrintDraftSettings,
} from "../features/print-dialog/index.ts";
import type { PrinterSummary } from "../host/unified-host-types.ts";
import { t, translateUnifiedStoreError } from "../i18n/index.ts";
import {
  type GuideLineSpec,
  getGroupObjects,
  isEffectivelyVisible,
  type UnifiedDocument,
} from "../model/index.ts";
import { isFontAvailable } from "../shared-mono/editor-fonts.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile,
} from "../shared-mono/index.ts";
import {
  getAllBarcodeBitmapMetrics,
  resolveAutoFitToggleTarget,
  resolveEffectiveDocumentLayout,
  type UnifiedEditorStoreApi,
  type UnifiedMutationResult,
} from "../store/index.ts";
import {
  type AutoLengthDeviceContext,
  alignToAreaOrTape,
  applyAutoLengthToStore,
  resetSelectionAspectRatio,
} from "./unified-canvas-geometry-actions.ts";

export {
  type AutoLengthDeviceContext,
  type AutoLengthResult,
  applyAutoLengthToStore,
  fitObjectToPrintAreaInStore,
  getRotatedObjectBoundsMm,
  type RotatedBoundsMm,
} from "./unified-canvas-geometry-actions.ts";

export interface CanvasContextActionDeps extends AutoLengthDeviceContext {
  readonly store: UnifiedEditorStoreApi;
  readonly snippetStore: UnifiedSnippetStore;
  readonly onFitCanvas: () => void;
  readonly onEditTable: (tableId: string) => void;
  readonly onNotify: (message: string) => void;
  readonly onError: (message: string) => void;
}

function reportIfFailed(
  result: UnifiedMutationResult<unknown>,
  onError: (message: string) => void,
  ignoreCodes: readonly string[] = [],
): boolean {
  if (result.ok) return true;
  if (ignoreCodes.includes(result.code)) return false;
  onError(translateUnifiedStoreError(result.code));
  return false;
}

/** Executes any context-menu action emitted by `UnifiedStageCanvas`. */
export function executeCanvasContextAction(
  event: CanvasContextMenuActionEvent,
  deps: CanvasContextActionDeps,
): void {
  const { store, snippetStore, onFitCanvas, onEditTable, onNotify, onError } = deps;
  const state = store.getState();
  const ids = state.selectedIds;

  switch (event.actionId) {
    case "cut":
      reportIfFailed(state.cutObjects(ids), onError);
      return;
    case "copy":
      reportIfFailed(state.copyObjects(ids), onError);
      return;
    case "paste":
      reportIfFailed(state.pasteObjects(), onError);
      return;
    case "paste-at": {
      const clipObjs = state.clipboard.objects;
      if (clipObjs.length === 0 || !event.pointMm) return;
      const ctx = state.textMeasureContext;
      const media = state.editingMediaContext;
      const clipDoc: UnifiedDocument = {
        ...state.document,
        objects: [...clipObjs],
        groups: [...state.clipboard.groups],
        table_groups: [...state.clipboard.tableGroups],
      };
      const clipLayout = resolveEffectiveDocumentLayout(clipDoc, {
        capabilities: media?.capabilities ?? null,
        profile: media?.profile ?? null,
        row: ctx?.row ?? {},
        sequence: ctx?.sequence ?? state.document.sequence,
        index: ctx?.index ?? 0,
        ...(ctx?.now ? { now: ctx.now } : {}),
        barcodeMetricsById: getAllBarcodeBitmapMetrics(),
        layoutDpi: state.document.canvas.dpi,
      });
      const minX = Math.min(...clipLayout.entries.map((entry) => entry.occupiedBounds.left));
      const minY = Math.min(...clipLayout.entries.map((entry) => entry.occupiedBounds.top));
      const offset = {
        dx: Number((event.pointMm.x - minX).toFixed(2)),
        dy: Number((event.pointMm.y - minY).toFixed(2)),
      };
      reportIfFailed(state.pasteObjects(offset), onError);
      return;
    }
    case "duplicate":
      reportIfFailed(state.duplicateObjects(ids), onError);
      return;
    case "add-snippet": {
      try {
        const snippet = createSnippetFromSelection(state.document, ids);
        snippetStore.add(snippet);
        onNotify(t("uApp.toast.snippetAdded"));
      } catch (err) {
        onError(resolveSnippetErrorMessage(err));
      }
      return;
    }
    case "delete":
      reportIfFailed(state.removeObjects(ids), onError);
      return;
    case "select-all":
      state.selectAll();
      return;
    case "undo":
      reportIfFailed(state.undo(), onError, ["HISTORY_EMPTY"]);
      return;
    case "redo":
      reportIfFailed(state.redo(), onError, ["HISTORY_EMPTY"]);
      return;
    case "fit":
      onFitCanvas();
      return;
    case "auto-length": {
      const res = applyAutoLengthToStore(store, {
        capabilities: deps.capabilities,
        profile: deps.profile,
        settingsMarginMm: deps.settingsMarginMm,
      });
      if (res.ok) onNotify(t("uApp.toast.autoLengthApplied"));
      else onError(res.errorMessage);
      return;
    }
    case "edit-text":
      if (event.meta?.objectId) {
        state.setEditingTextId(event.meta.objectId);
      }
      return;
    case "auto-fit": {
      const { targetIds, nextEnabled } = resolveAutoFitToggleTarget(
        state.document,
        ids,
        state.selectedGroupIds,
      );
      if (targetIds.length === 0) return;
      reportIfFailed(state.setObjectsAutoFit(targetIds, nextEnabled), onError);
      return;
    }
    case "rename":
      return;
    case "enter-group":
      if (event.meta?.groupId) {
        reportIfFailed(state.enterGroupEdit(event.meta.groupId), onError);
      }
      return;
    case "exit-group":
      state.exitGroupEdit();
      return;
    case "group":
      reportIfFailed(state.createGroup(ids, { select: true }), onError);
      return;
    case "ungroup":
      if (event.meta?.groupId) {
        reportIfFailed(state.ungroup(event.meta.groupId), onError);
      } else {
        reportIfFailed(state.ungroupSelection(), onError);
      }
      return;
    case "link-content":
      reportIfFailed(state.linkObjects(ids), onError);
      return;
    case "unlink-content":
      reportIfFailed(state.unlinkObjects(ids), onError);
      return;
    case "table-merge":
      if (event.meta?.tableId && event.meta.cells && event.meta.cells.length >= 2) {
        reportIfFailed(state.mergeTableCells(event.meta.tableId, event.meta.cells), onError);
      }
      return;
    case "table-split":
      if (event.meta?.tableId && event.meta.cells && event.meta.cells.length >= 1) {
        reportIfFailed(state.splitTableCells(event.meta.tableId, event.meta.cells), onError);
      }
      return;
    case "table-edit":
      if (event.meta?.tableId) {
        onEditTable(event.meta.tableId);
      }
      return;
    case "order-front":
      reportIfFailed(state.reorderObjects(ids, "front"), onError);
      return;
    case "order-forward":
      reportIfFailed(state.reorderObjects(ids, "forward"), onError);
      return;
    case "order-backward":
      reportIfFailed(state.reorderObjects(ids, "backward"), onError);
      return;
    case "order-back":
      reportIfFailed(state.reorderObjects(ids, "back"), onError);
      return;
    case "align-left":
      reportIfFailed(state.alignObjects(ids, "left"), onError);
      return;
    case "align-center-x":
      reportIfFailed(state.alignObjects(ids, "center_x"), onError);
      return;
    case "align-right":
      reportIfFailed(state.alignObjects(ids, "right"), onError);
      return;
    case "align-top":
      reportIfFailed(state.alignObjects(ids, "top"), onError);
      return;
    case "align-center-y":
      reportIfFailed(state.alignObjects(ids, "center_y"), onError);
      return;
    case "align-bottom":
      reportIfFailed(state.alignObjects(ids, "bottom"), onError);
      return;
    case "distribute-horizontal":
      reportIfFailed(state.distributeObjects(ids, "horizontal"), onError);
      return;
    case "distribute-vertical":
      reportIfFailed(state.distributeObjects(ids, "vertical"), onError);
      return;
    case "align-area-center":
    case "align-area-middle":
    case "align-tape-start":
    case "align-tape-end":
      reportIfFailed(
        alignToAreaOrTape(store, event.actionId, ids, {
          capabilities: deps.capabilities as unknown as MonoPrintCapabilities | null,
          profile: deps.profile,
        }),
        onError,
      );
      return;
    case "flip-h":
      reportIfFailed(state.flipObjects(ids, "x"), onError);
      return;
    case "flip-v":
      reportIfFailed(state.flipObjects(ids, "y"), onError);
      return;
    case "reset-aspect": {
      const res = resetSelectionAspectRatio(store, ids);
      if (reportIfFailed(res, onError) && res.ok) {
        onNotify(res.value ? t("uApp.toast.aspectReset") : t("uApp.toast.aspectAlreadyOriginal"));
      }
      return;
    }
    case "show":
      reportIfFailed(state.setObjectsVisible(ids, true), onError);
      return;
    case "hide":
      reportIfFailed(state.setObjectsVisible(ids, false), onError);
      return;
    case "lock":
    case "unlock": {
      const nextLocked = event.actionId === "lock";
      const groupIds = state.selectedGroupIds;
      if (groupIds.length > 0) {
        const covered = new Set<string>();
        for (const gid of groupIds) {
          for (const m of getGroupObjects(state.document, gid)) covered.add(m.id);
        }
        const standalone = ids.filter((id) => !covered.has(id));
        const totalOps = groupIds.length + (standalone.length > 0 ? 1 : 0);
        if (totalOps > 1) state.beginTransaction("canvas-lock");
        let ok = true;
        for (const gid of groupIds) {
          if (!reportIfFailed(store.getState().setGroupLocked(gid, nextLocked), onError)) {
            ok = false;
            break;
          }
        }
        if (ok && standalone.length > 0) {
          ok = reportIfFailed(store.getState().setObjectsLocked(standalone, nextLocked), onError);
        }
        if (totalOps > 1) {
          if (ok) store.getState().commitTransaction();
          else store.getState().cancelTransaction();
        }
        return;
      }
      reportIfFailed(state.setObjectsLocked(ids, nextLocked), onError);
      return;
    }
    default: {
      const _exhaustive: never = event.actionId;
      void _exhaustive;
    }
  }
}

/**
 * Synchronizes canvas object-ID selection into the unified store while lifting any completely
 * selected child groups in the active `editingGroupId` scope into `selectedGroupIds`.
 */
export function syncCanvasSelectionToStore(
  store: UnifiedEditorStoreApi,
  ids: readonly string[],
): void {
  const state = store.getState();
  if (ids.length === 0) {
    state.clearSelection();
    return;
  }
  const doc = state.document;
  const idSet = new Set(ids);
  const candidateGroups = new Set<string>();
  for (const obj of doc.objects) {
    if (!idSet.has(obj.id)) continue;
    const childGroup = findChildGroupInScope(doc, obj, state.editingGroupId);
    if (childGroup !== null) candidateGroups.add(childGroup);
  }

  const wholeGroups: string[] = [];
  const coveredObjIds = new Set<string>();
  for (const gid of candidateGroups) {
    const members = getGroupObjects(doc, gid);
    const visibleMembers = members.filter((m) => isEffectivelyVisible(doc, m));
    const checkList = visibleMembers.length > 0 ? visibleMembers : members;
    if (checkList.length > 0 && checkList.every((m) => idSet.has(m.id))) {
      wholeGroups.push(gid);
      for (const m of members) coveredObjIds.add(m.id);
    }
  }

  if (wholeGroups.length === 0) {
    state.setSelectedIds(ids);
    return;
  }

  const standalone = ids.filter((id) => !coveredObjIds.has(id));
  const [firstGroup, ...restGroups] = wholeGroups;
  if (firstGroup) state.selectGroup(firstGroup);
  for (const gid of restGroups) {
    store.getState().selectGroup(gid, { additive: true });
  }
  for (const oid of standalone) {
    store.getState().selectObject(oid, { additive: true });
  }
}

/** Commits inline canvas text edits (standalone text object or table cell) to the unified store. */
export function commitInlineTextToStore(
  store: UnifiedEditorStoreApi,
  target: UnifiedInlineTextTarget,
  nextText: string,
  onError: (message: string) => void,
): void {
  const state = store.getState();
  if (target.kind === "text") {
    const res = state.updateObject(target.objectId, { content: nextText }, { allowLocked: true });
    reportIfFailed(res, onError);
    state.setEditingTextId(null);
    return;
  }
  const res = state.updateTableCell(
    target.tableGroupId,
    target.tableCell,
    { text: nextText },
    { allowLocked: true },
  );
  reportIfFailed(res, onError);
  state.setEditingTextId(null);
}

/** Synchronizes a full guide-line array into the unified store inside one undoable transaction. */
export function commitGuidesToStore(
  store: UnifiedEditorStoreApi,
  nextGuides: readonly GuideLineSpec[],
  onError: (message: string) => void,
): void {
  const state = store.getState();
  const prevGuides = state.document.guides;
  const prevById = new Map(prevGuides.map((g) => [g.id, g]));
  const nextById = new Map(nextGuides.map((g) => [g.id, g]));

  state.beginTransaction("guides");
  try {
    for (const prev of prevGuides) {
      if (!nextById.has(prev.id)) {
        reportIfFailed(store.getState().removeGuide(prev.id), onError);
      }
    }
    for (const next of nextGuides) {
      const existing = prevById.get(next.id);
      if (!existing) {
        reportIfFailed(store.getState().addGuide(next.axis, next.pos_mm, next.id), onError);
      } else if (existing.axis !== next.axis) {
        reportIfFailed(store.getState().removeGuide(existing.id), onError);
        reportIfFailed(store.getState().addGuide(next.axis, next.pos_mm, next.id), onError);
      } else if (Math.abs(existing.pos_mm - next.pos_mm) > 1e-4) {
        reportIfFailed(store.getState().updateGuide(next.id, next.pos_mm), onError);
      }
    }
  } finally {
    store.getState().commitTransaction();
  }
}

/** Collects document font families that are missing from both system fonts and uploaded custom fonts. */
export function collectMissingUnifiedFonts(
  doc: UnifiedDocument,
  customFamilySet: ReadonlySet<string>,
): string[] {
  const seen = new Set<string>();
  const missing: string[] = [];
  for (const obj of doc.objects) {
    if (obj.type !== "text" && obj.type !== "datetime") continue;
    const clean = obj.font_family?.trim();
    if (!clean) continue;
    const key = clean.toLowerCase();
    if (seen.has(key) || customFamilySet.has(key)) continue;
    seen.add(key);
    if (!isFontAvailable(clean)) missing.push(clean);
  }
  return missing;
}

/** Resolves a concise Chinese reason when tiling is unsupported on the active printer/media, or null if supported. */
export function resolveTilingDisabledReason(params: {
  readonly printer: PrinterSummary | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly settings: Partial<UnifiedPrintDraftSettings> | null;
}): string | null {
  const verdict = evaluateTilingSupport(params);
  if (verdict.supported) return null;
  return verdict.reasonKey
    ? t(verdict.reasonKey)
    : verdict.rawReason || t("uPrint.tile.unsupported");
}
