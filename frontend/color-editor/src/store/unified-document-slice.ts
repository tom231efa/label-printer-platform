import { produce } from "immer";
import type { StateCreator } from "zustand/vanilla";
import * as M from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { getAllBarcodeBitmapMetrics } from "./barcode-metrics-registry.ts";
import {
  createUnifiedArrangeActions,
  type UnifiedArrangeSliceActions,
} from "./unified-document-arrange.ts";
import {
  createUnifiedCutLineActions,
  type UnifiedCutLineSliceActions,
} from "./unified-document-cutlines.ts";
import {
  createUnifiedGuideActions,
  type UnifiedGuideSliceActions,
} from "./unified-document-guides.ts";
import {
  applyCanvasUpdateToDraft,
  applyObjectPatch,
  isCanvasMarginsEqual,
  isPatchBlockedByContentLock,
  removeUnifiedObjectsFromDraft,
  resetMetaForNewDoc,
  syncLinkedContentInDraft,
  syncTargetTextAfterPatchInDraft,
} from "./unified-document-helpers.ts";
import {
  createUnifiedTableActions,
  type UnifiedTableSliceActions,
} from "./unified-document-tables.ts";
import {
  cloneUnifiedDocument,
  cloneUnifiedObject,
  commitUnifiedMutation,
  computeUnifiedDocumentFingerprint,
  deserializeUnifiedDocument,
  syncUnifiedTableBounds,
  type UnifiedMutationResult,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import {
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedEditingMediaContext,
} from "./unified-media-printable.ts";
import {
  type CreateUnifiedDocumentSliceOptions,
  resolveUnifiedNewObjectOverrides,
  type UnifiedNewObjectDefaultsResolver,
} from "./unified-new-object-defaults.ts";
import { type CreateUnifiedObjectOptions, createUnifiedObject } from "./unified-object-factory.ts";
import { applyCanvasPaperSyncToDraft, hasCanvasSyncDiff } from "./unified-paper-sync.ts";
import {
  executeInsertUnifiedSnippet,
  type InsertUnifiedSnippetOptions,
  type InsertUnifiedSnippetResult,
  type UnifiedSnippetPayload,
} from "./unified-snippet-insert.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";
import {
  type AutoFitTextOptions,
  applyCallbackAutoFitSyncInDraft,
  bakeAutoFitBeforeDisableInDraft,
  ensureAutoFitAnchorInDraft,
  normalizeAutoFitDesignInDraft,
  normalizeDocumentAutoFitDesignsInDraft,
  snapshotAutoFitState,
} from "./unified-text-autofit.ts";
import {
  resolveCallbackAutoTextSync,
  snapshotTextMetricValues,
  syncAutoTextObjectInDraft,
  type TextSizeMeasureOptions,
} from "./unified-text-sizing.ts";

export type {
  UnifiedCutLinePatch,
  UnifiedCutLineSliceActions,
} from "./unified-document-cutlines.ts";
export type {
  UnifiedTableSliceActions,
  UnifiedTableUpdatePatch,
} from "./unified-document-tables.ts";
export type { CreateUnifiedObjectOptions } from "./unified-object-factory.ts";
export { createUnifiedObject } from "./unified-object-factory.ts";
export type { CreateUnifiedTableOptions } from "./unified-table-factory.ts";
export { createUnifiedTable } from "./unified-table-factory.ts";

export type UnifiedObjectPatch = Partial<Omit<M.UnifiedObject, "id" | "type">> &
  Record<string, unknown>;

export interface UnifiedObjectBatchUpdate {
  readonly id: string;
  readonly patch: UnifiedObjectPatch;
}

export interface UnifiedCanvasUpdatePatch extends Partial<Omit<M.UnifiedCanvasSpec, "margins_mm">> {
  readonly margins_mm?: Partial<M.CanvasMarginsMm>;
}

export interface UnifiedDocumentSliceState {
  readonly document: M.UnifiedDocument;
  readonly documentName: string;
  readonly savedFingerprint: string;
  readonly revision: number;
  readonly newObjectDefaultsResolver: UnifiedNewObjectDefaultsResolver | null;
  readonly textMeasureContext: TextSizeMeasureOptions | null;
  readonly editingMediaContext: UnifiedEditingMediaContext | null;
  readonly builtinTemplateMarginBaseline: M.CanvasMarginsMm | null;
}

export interface UnifiedDocumentSliceActions
  extends UnifiedArrangeSliceActions,
    UnifiedTableSliceActions,
    UnifiedCutLineSliceActions,
    UnifiedGuideSliceActions {
  setNewObjectDefaultsResolver: (resolver: UnifiedNewObjectDefaultsResolver | null) => void;
  setTextMeasureContext: (context: TextSizeMeasureOptions | null) => void;
  setEditingMediaContext: (context: UnifiedEditingMediaContext | null) => void;
  isUntouchedBuiltinTemplateMargins: () => boolean;
  newDocument: (
    options?: M.CreateDefaultUnifiedDocumentOptions,
  ) => UnifiedMutationResult<M.UnifiedDocument>;
  loadDocument: (
    docOrJson: unknown,
    options?: { readonly fromBuiltinTemplate?: boolean },
  ) => UnifiedMutationResult<M.UnifiedDocument>;
  markSaved: () => void;
  setDocumentName: (name: string) => void;
  addObject: (
    object: M.UnifiedObject,
    options?: { select?: boolean; index?: number },
  ) => UnifiedMutationResult<M.UnifiedObject>;
  createAndAddObject: <T extends M.UnifiedObjectType>(
    type: T,
    overrides?: Partial<Omit<Extract<M.UnifiedObject, { type: T }>, "type">>,
    options?: CreateUnifiedObjectOptions & { select?: boolean; index?: number },
  ) => UnifiedMutationResult<Extract<M.UnifiedObject, { type: T }>>;
  insertSnippet: (
    payload: UnifiedSnippetPayload,
    options?: InsertUnifiedSnippetOptions,
  ) => UnifiedMutationResult<InsertUnifiedSnippetResult>;
  updateObject: (
    id: string,
    patch: UnifiedObjectPatch | ((draft: M.UnifiedObject) => void),
    options?: { allowLocked?: boolean },
  ) => UnifiedMutationResult<M.UnifiedObject>;
  updateObjects: (
    updates: readonly UnifiedObjectBatchUpdate[],
    options?: { allowLocked?: boolean },
  ) => UnifiedMutationResult;
  renameObject: (id: string, name: string) => UnifiedMutationResult<M.UnifiedObject>;
  removeObjects: (ids: readonly string[]) => UnifiedMutationResult<readonly string[]>;
  updateCanvas: (patch: UnifiedCanvasUpdatePatch) => UnifiedMutationResult;
  applyDevicePaperSync: (
    patch: UnifiedCanvasUpdatePatch,
    options?: {
      readonly silentPristine?: boolean;
      readonly colorMode?: M.UnifiedColorMode;
      readonly recenterCrossAxis?: boolean;
      readonly capabilities?: PrintCapabilities | null;
      readonly profile?: PrintModeProfile | null;
    },
  ) => UnifiedMutationResult<boolean>;
  setBackground: (background: M.UnifiedBackgroundSpec) => UnifiedMutationResult;
  setPageFrame: (pageFrame: M.UnifiedPageFrameSpec | null) => UnifiedMutationResult;
  updateImageSettings: (patch: Partial<M.MonoImageSettings>) => UnifiedMutationResult;
  updateSequence: (patch: Partial<M.SequenceSpec>) => UnifiedMutationResult;
  setMirrorOutput: (mirror: boolean) => UnifiedMutationResult;
  updatePrintPrefs: (patch: Partial<M.UnifiedPrintPrefs>) => UnifiedMutationResult;
  setObjectsAutoFit: (ids: readonly string[], enabled: boolean) => UnifiedMutationResult<boolean>;
}

export type UnifiedDocumentSlice = UnifiedDocumentSliceState & UnifiedDocumentSliceActions;

export function createUnifiedDocumentSlice(
  initialDocument?: M.UnifiedDocument,
  sliceOptions?: CreateUnifiedDocumentSliceOptions,
): StateCreator<UnifiedEditorStore, [], [], UnifiedDocumentSlice> {
  const seed = initialDocument
    ? cloneUnifiedDocument(initialDocument)
    : M.createDefaultUnifiedDocument();
  const startDoc = M.validateUnifiedDocument(seed).valid ? seed : M.createDefaultUnifiedDocument();

  return (set, get) => {
    const edit = <T = void>(
      fn: (draft: M.UnifiedDocument) => UnifiedMutationResult<T> | undefined,
      skipAutoLength = true,
      mediaContext?: UnifiedEditingMediaContext | null,
    ) => commitUnifiedMutation<T>(get, set, fn, { skipAutoLength, mediaContext });

    const activeTextMeasureOpts = (
      draft: M.UnifiedDocument,
      mediaOverride?: UnifiedEditingMediaContext | null,
    ): AutoFitTextOptions => {
      const state = get();
      const ctx = state.textMeasureContext;
      const media = mediaOverride !== undefined ? mediaOverride : state.editingMediaContext;
      const safeArea = resolveUnifiedSafeAreaBoxMm(draft, media?.capabilities, media?.profile);
      return {
        row: ctx?.row ?? {},
        sequence: ctx?.sequence ?? draft.sequence,
        index: ctx?.index ?? 0,
        colorMode: draft.color_mode,
        ...(ctx?.now ? { now: ctx.now } : {}),
        safeAreaMarginsMm: safeArea.guide,
        capabilities: media?.capabilities ?? null,
        profile: media?.profile ?? null,
      };
    };

    return {
      document: startDoc,
      documentName: "",
      savedFingerprint: computeUnifiedDocumentFingerprint(startDoc),
      revision: 0,
      newObjectDefaultsResolver: sliceOptions?.newObjectDefaultsResolver ?? null,
      textMeasureContext: null,
      editingMediaContext: null,
      builtinTemplateMarginBaseline: null,

      setNewObjectDefaultsResolver(resolver) {
        set({ newObjectDefaultsResolver: resolver });
      },

      setTextMeasureContext(context) {
        set({ textMeasureContext: context });
      },

      setEditingMediaContext(context) {
        set({ editingMediaContext: context });
      },

      isUntouchedBuiltinTemplateMargins() {
        const s = get();
        return (
          s.builtinTemplateMarginBaseline !== null &&
          s.document.canvas.margin_preset !== "none" &&
          isCanvasMarginsEqual(s.document.canvas.margins_mm, s.builtinTemplateMarginBaseline)
        );
      },

      newDocument(options) {
        const doc = M.createDefaultUnifiedDocument(options);
        const v = M.validateUnifiedDocument(doc);
        if (!v.valid) return unifiedFail(v.issues[0]?.code ?? "VALIDATION_FAILED", v.issues);
        set((s) => ({
          ...resetMetaForNewDoc(doc, s.revision),
          documentName: "",
          builtinTemplateMarginBaseline: null,
        }));
        return unifiedOk(doc);
      },

      loadDocument(docOrJson, options) {
        const parsed = deserializeUnifiedDocument(docOrJson);
        if (!parsed.ok) return unifiedFail(parsed.code, parsed.issues);
        // Valid v3 documents are loaded verbatim without mutating barcode or object designs (Principle 4).
        const loadedDoc =
          parsed.migratedFrom === 3
            ? parsed.document
            : M.normalizeBarcodeObjectsInDocument(parsed.document).document;
        const baseline = options?.fromBuiltinTemplate ? { ...loadedDoc.canvas.margins_mm } : null;
        set((s) => ({
          ...resetMetaForNewDoc(loadedDoc, s.revision),
          builtinTemplateMarginBaseline: baseline,
        }));
        return unifiedOk(loadedDoc);
      },

      markSaved() {
        set({ savedFingerprint: computeUnifiedDocumentFingerprint(get().document) });
      },

      setDocumentName(name) {
        set({ documentName: name.slice(0, 120) });
      },

      addObject(object, options) {
        const copy = cloneUnifiedObject(object);
        return commitUnifiedMutation<M.UnifiedObject>(
          get,
          set,
          (draft) => {
            if (M.isAutoFitActive(copy)) {
              normalizeAutoFitDesignInDraft(copy);
            }
            if (options?.index !== undefined) {
              if (
                !Number.isInteger(options.index) ||
                options.index < 0 ||
                options.index > draft.objects.length
              ) {
                return unifiedFail("INDEX_OUT_OF_RANGE");
              }
              draft.objects.splice(options.index, 0, copy);
            } else {
              draft.objects.push(copy);
            }
            if (draft.groups.length > 0) {
              draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
            }
            return unifiedOk(cloneUnifiedObject(copy));
          },
          options?.select
            ? {
                selection: {
                  selectedIds: [copy.id],
                  selectedGroupIds: [],
                  selectedTableId: copy.table_group ?? null,
                  selectedTableCell: copy.table_cell ?? null,
                  editingTextId: null,
                  selectedCutLineId: null,
                },
              }
            : undefined,
        );
      },

      createAndAddObject(type, overrides, options) {
        const state = get();
        const effectiveOverrides = resolveUnifiedNewObjectOverrides(
          type,
          state.document,
          overrides,
          options,
          state.newObjectDefaultsResolver,
        );
        const created = createUnifiedObject(type, state.document, effectiveOverrides, options);
        return get().addObject(created, {
          select: options?.select ?? true,
          index: options?.index,
        }) as UnifiedMutationResult<Extract<M.UnifiedObject, { type: typeof type }>>;
      },

      insertSnippet(payload, options) {
        return executeInsertUnifiedSnippet(get, set, payload, options);
      },

      updateObject(id, patch, options) {
        const res = edit<M.UnifiedObject>((draft) => {
          const target = draft.objects.find((o) => o.id === id);
          if (!target) return unifiedFail("OBJECT_NOT_FOUND");
          if (typeof patch !== "function" && isPatchBlockedByContentLock(target, patch)) {
            return unifiedFail("OBJECT_LOCKED");
          }
          if (M.isEffectivelyLocked(draft, target) && !options?.allowLocked) {
            return unifiedFail("OBJECT_LOCKED");
          }
          const prev = target.type === "text" || target.type === "barcode" ? target.content : null;
          const measureOpts = activeTextMeasureOpts(draft);
          if (typeof patch === "function") {
            const beforeMetrics = snapshotTextMetricValues(target);
            const beforeAutoFit = snapshotAutoFitState(target);
            const beforeAfObj = M.isAutoFitActive(target) ? cloneUnifiedObject(target) : null;
            patch(target);
            const syncedAf = applyCallbackAutoFitSyncInDraft(
              target,
              beforeAutoFit,
              beforeAfObj,
              draft.canvas,
              measureOpts,
            );
            if (!syncedAf && !M.isAutoFitActive(target)) {
              const syncCheck = resolveCallbackAutoTextSync(target, beforeMetrics);
              if (syncCheck.shouldSync) {
                syncAutoTextObjectInDraft(target, draft.canvas.dpi, {
                  skipWidth: syncCheck.skipWidth,
                  skipHeight: syncCheck.skipHeight,
                });
              }
            }
          } else {
            const beforeAfObj = M.isAutoFitActive(target) ? cloneUnifiedObject(target) : null;
            applyObjectPatch(target, patch);
            syncTargetTextAfterPatchInDraft(draft, target, beforeAfObj, patch, measureOpts);
          }
          if ((target.type === "text" || target.type === "barcode") && target.content !== prev) {
            syncLinkedContentInDraft(draft, target);
          }
          if (target.table_group) syncUnifiedTableBounds(draft, new Set([target.table_group]));
          return unifiedOk(cloneUnifiedObject(target));
        }, false);
        return res;
      },

      updateObjects(updates, options) {
        if (updates.length === 0) return unifiedFail("EMPTY_SELECTION");
        return edit((draft) => {
          const byId = new Map(draft.objects.map((o) => [o.id, o]));
          for (const u of updates) {
            const t = byId.get(u.id);
            if (!t) return unifiedFail("OBJECT_NOT_FOUND");
            if (isPatchBlockedByContentLock(t, u.patch)) {
              return unifiedFail("OBJECT_LOCKED");
            }
            if (M.isEffectivelyLocked(draft, t) && !options?.allowLocked) {
              return unifiedFail("OBJECT_LOCKED");
            }
          }
          const touched = new Set<string>();
          const measureOpts = activeTextMeasureOpts(draft);
          for (const u of updates) {
            const t = byId.get(u.id);
            if (!t) continue;
            const prev = t.type === "text" || t.type === "barcode" ? t.content : null;
            const beforeAfObj = M.isAutoFitActive(t) ? cloneUnifiedObject(t) : null;
            applyObjectPatch(t, u.patch);
            syncTargetTextAfterPatchInDraft(draft, t, beforeAfObj, u.patch, measureOpts);
            if ((t.type === "text" || t.type === "barcode") && t.content !== prev) {
              syncLinkedContentInDraft(draft, t);
            }
            if (t.table_group) touched.add(t.table_group);
          }
          if (touched.size > 0) syncUnifiedTableBounds(draft, touched);
          return undefined;
        }, false);
      },

      renameObject(id, name) {
        return get().updateObject(id, { name: name.trim() }, { allowLocked: true });
      },

      removeObjects(ids) {
        if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
        return edit<readonly string[]>((draft) => {
          const res = removeUnifiedObjectsFromDraft(draft, ids);
          return res.ok ? unifiedOk(res.removedIds) : unifiedFail(res.code);
        }, false);
      },

      ...createUnifiedArrangeActions(get, set),
      ...createUnifiedTableActions(get, set),
      ...createUnifiedCutLineActions(get, set),
      ...createUnifiedGuideActions(get, set),

      updateCanvas(patch) {
        const prevBaseline = get().builtinTemplateMarginBaseline;
        const res = edit((draft) => {
          applyCanvasUpdateToDraft(draft, patch);
          normalizeDocumentAutoFitDesignsInDraft(draft);
          return undefined;
        }, false);
        if (res.ok && prevBaseline !== null) {
          const touchedMargins =
            patch.margins_mm !== undefined ||
            patch.margin_preset !== undefined ||
            patch.margin_uniform !== undefined;
          if (touchedMargins) {
            set({ builtinTemplateMarginBaseline: null });
          } else if (patch.orientation !== undefined) {
            set({ builtinTemplateMarginBaseline: { ...get().document.canvas.margins_mm } });
          }
        }
        return res;
      },

      applyDevicePaperSync(patch, options) {
        const state = get();
        const nextMedia: UnifiedEditingMediaContext | null | undefined =
          options?.capabilities !== undefined || options?.profile !== undefined
            ? {
                capabilities: options.capabilities ?? null,
                profile: options.profile ?? null,
              }
            : undefined;
        if (!hasCanvasSyncDiff(state.document, patch, options?.colorMode)) {
          if (nextMedia !== undefined) {
            set({ editingMediaContext: nextMedia });
          }
          return unifiedOk(false);
        }
        if (options?.silentPristine) {
          const candidate = produce(state.document, (draft) => {
            applyCanvasPaperSyncToDraft(draft, patch, options.colorMode);
            for (const obj of draft.objects) {
              ensureAutoFitAnchorInDraft(obj);
            }
          });
          const check = M.validateUnifiedDocument(candidate);
          if (!check.valid) {
            return unifiedFail(check.issues[0]?.code ?? "VALIDATION_FAILED", check.issues);
          }
          set({
            document: candidate,
            savedFingerprint: computeUnifiedDocumentFingerprint(candidate),
            revision: state.revision + 1,
            ...(nextMedia !== undefined ? { editingMediaContext: nextMedia } : {}),
          });
          return unifiedOk(true);
        }
        const res = edit<boolean>(
          (draft) => {
            const media = nextMedia !== undefined ? nextMedia : state.editingMediaContext;
            const ctx = state.textMeasureContext;
            const changed = applyCanvasPaperSyncToDraft(draft, patch, options?.colorMode, {
              recenterCrossAxis: options?.recenterCrossAxis,
              autoFitOptions: {
                row: ctx?.row ?? {},
                sequence: ctx?.sequence ?? draft.sequence,
                index: ctx?.index ?? 0,
                colorMode: options?.colorMode ?? draft.color_mode,
                ...(ctx?.now ? { now: ctx.now } : {}),
              },
              capabilities: media?.capabilities ?? null,
              profile: media?.profile ?? null,
              barcodeMetricsById: getAllBarcodeBitmapMetrics(),
            });
            for (const obj of draft.objects) {
              ensureAutoFitAnchorInDraft(obj);
            }
            return unifiedOk(changed);
          },
          false,
          nextMedia !== undefined ? nextMedia : state.editingMediaContext,
        );
        if (res.ok && nextMedia !== undefined) {
          set({ editingMediaContext: nextMedia });
        }
        return res;
      },

      setBackground(bg) {
        return edit((d) => {
          d.background = JSON.parse(JSON.stringify(bg)) as M.UnifiedBackgroundSpec;
          return undefined;
        });
      },

      setPageFrame(pf) {
        return edit((d) => {
          d.page_frame = pf ? (JSON.parse(JSON.stringify(pf)) as M.UnifiedPageFrameSpec) : null;
          return undefined;
        });
      },

      updateImageSettings(patch) {
        return edit((d) => {
          Object.assign(d.image_settings, patch);
          return undefined;
        });
      },

      updateSequence(patch) {
        return edit((d) => {
          Object.assign(d.sequence, patch);
          return undefined;
        }, false);
      },

      setMirrorOutput(mirror) {
        return edit((d) => {
          d.mirror_output = mirror;
          return undefined;
        });
      },

      updatePrintPrefs(patch) {
        return edit((d) => {
          Object.assign(d.print_prefs, patch);
          return undefined;
        });
      },

      setObjectsAutoFit(ids, enabled) {
        if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
        const idSet = new Set(ids);
        return edit<boolean>((draft) => {
          const matched = draft.objects.filter(
            (o) => idSet.has(o.id) && M.isAutoFitEligibleTextObject(o),
          );
          if (matched.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
          const targets = matched.filter((o) => !M.isEffectivelyLocked(draft, o));
          if (targets.length === 0) return unifiedFail("OBJECT_LOCKED");
          const measureOpts = activeTextMeasureOpts(draft);
          let changed = false;
          for (const target of targets) {
            if (!M.isAutoFitEligibleTextObject(target)) continue;
            if (enabled) {
              if (target.auto_fit !== true) {
                target.auto_fit = true;
                changed = true;
              }
              if (normalizeAutoFitDesignInDraft(target)) {
                changed = true;
              }
            } else if (target.auto_fit === true) {
              const before = cloneUnifiedObject(target);
              bakeAutoFitBeforeDisableInDraft(target, before, {}, draft.canvas, measureOpts);
              target.auto_fit = false;
              changed = true;
            }
          }
          return unifiedOk(changed);
        }, false);
      },
    };
  };
}
