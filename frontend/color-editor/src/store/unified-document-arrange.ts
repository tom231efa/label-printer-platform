import * as M from "../model/index.ts";
import { getAllBarcodeBitmapMetrics, getBarcodeBitmapMetrics } from "./barcode-metrics-registry.ts";
import {
  type AlignmentKind,
  type AlignmentTarget,
  alignUnifiedObjectsInDraft,
  type DistributionAxis,
  distributeUnifiedObjectsInDraft,
  type FlipAxis,
  normalizeRotationDeg,
} from "./unified-document-helpers.ts";
import {
  resolveEffectiveDocumentLayout,
  resolveEffectiveObjectLayout,
} from "./unified-effective-layout.ts";
import {
  commitUnifiedMutation,
  generateUnifiedId,
  syncUnifiedTableBounds,
  type UnifiedMutationResult,
  type UnifiedSetState,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";
import { normalizeAutoFitDesignInDraft } from "./unified-text-autofit.ts";
import { resolveTextResizeModePatch, syncAutoTextObjectInDraft } from "./unified-text-sizing.ts";

export interface UnifiedArrangeSliceActions {
  alignObjects: (
    ids: readonly string[],
    alignment: AlignmentKind,
    target?: AlignmentTarget,
  ) => UnifiedMutationResult;
  distributeObjects: (ids: readonly string[], axis: DistributionAxis) => UnifiedMutationResult;
  equalizeObjectSizes: (
    ids: readonly string[],
    mode: "width" | "height" | "both",
  ) => UnifiedMutationResult;
  rotateObjects: (ids: readonly string[], deltaDeg: number) => UnifiedMutationResult;
  flipObjects: (ids: readonly string[], axis: FlipAxis) => UnifiedMutationResult;
  setObjectsLocked: (ids: readonly string[], locked: boolean) => UnifiedMutationResult;
  setObjectsVisible: (ids: readonly string[], visible: boolean) => UnifiedMutationResult;
  linkObjects: (ids: readonly string[]) => UnifiedMutationResult<string>;
  unlinkObjects: (ids: readonly string[]) => UnifiedMutationResult;
}

export function createUnifiedArrangeActions(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
): UnifiedArrangeSliceActions {
  const edit = <T = void>(
    fn: (draft: M.UnifiedDocument) => UnifiedMutationResult<T> | undefined,
    skipAutoLength = true,
  ) => commitUnifiedMutation<T>(get, set, fn, { skipAutoLength });

  const mutateUnlocked = (
    ids: readonly string[],
    requireAll: boolean,
    fn: (draft: M.UnifiedDocument, targets: M.UnifiedObject[]) => UnifiedMutationResult | undefined,
  ) => {
    if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
    const idSet = new Set(ids);
    return edit((draft) => {
      const matched = draft.objects.filter((o) => idSet.has(o.id));
      if (matched.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
      if (requireAll && matched.some((o) => M.isEffectivelyLocked(draft, o))) {
        return unifiedFail("OBJECT_LOCKED");
      }
      const targets = requireAll
        ? matched
        : matched.filter((o) => !M.isEffectivelyLocked(draft, o));
      if (targets.length === 0) return unifiedFail("OBJECT_LOCKED");
      const res = fn(draft, targets);
      const touched = new Set(
        targets.map((o) => o.table_group).filter((v): v is string => Boolean(v)),
      );
      if (touched.size > 0) syncUnifiedTableBounds(draft, touched);
      return res;
    }, false);
  };

  const resolveEffectiveLayoutForDraft = (draft: M.UnifiedDocument) => {
    const state = get();
    const ctx = state.textMeasureContext;
    const media = state.editingMediaContext;
    return resolveEffectiveDocumentLayout(draft, {
      capabilities: media?.capabilities ?? null,
      profile: media?.profile ?? null,
      row: ctx?.row ?? {},
      sequence: ctx?.sequence ?? draft.sequence,
      index: ctx?.index ?? 0,
      ...(ctx?.now ? { now: ctx.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: draft.canvas.dpi,
    });
  };

  return {
    alignObjects(ids, alignment, target) {
      return mutateUnlocked(ids, false, (draft, targets) => {
        const effectiveLayout = resolveEffectiveLayoutForDraft(draft);
        const res = alignUnifiedObjectsInDraft(
          draft,
          targets,
          alignment,
          target,
          effectiveLayout.safeArea,
          effectiveLayout,
        );
        if (res && !res.ok) return res;
        for (const o of targets) {
          if (M.isAutoFitActive(o)) {
            normalizeAutoFitDesignInDraft(o);
          }
        }
        return res;
      });
    },

    distributeObjects(ids, axis) {
      return mutateUnlocked(ids, false, (draft, targets) => {
        const effectiveLayout = resolveEffectiveLayoutForDraft(draft);
        const res = distributeUnifiedObjectsInDraft(draft, targets, axis, effectiveLayout);
        if (res && !res.ok) return res;
        for (const o of targets) {
          if (M.isAutoFitActive(o)) {
            normalizeAutoFitDesignInDraft(o);
          }
        }
        return res;
      });
    },

    equalizeObjectSizes(ids, mode) {
      return mutateUnlocked(ids, false, (draft, targets) => {
        if (targets.length < 2) return unifiedFail("INSUFFICIENT_SELECTION");
        const ref = targets[0];
        if (!ref) return undefined;
        const effectiveLayout = resolveEffectiveLayoutForDraft(draft);
        const refEff = effectiveLayout.objectsById.get(ref.id)?.effectiveObject ?? ref;
        const refW = refEff.width_mm;
        const refH = refEff.height_mm;
        const changeW = mode === "width" || mode === "both";
        const changeH = mode === "height" || mode === "both";
        for (let i = 1; i < targets.length; i++) {
          const t = targets[i];
          if (!t) continue;
          const tEff = effectiveLayout.objectsById.get(t.id)?.effectiveObject ?? t;
          if (t.type === "barcode" && !t.table_group) {
            const metrics = getBarcodeBitmapMetrics(t.id);
            const effBarcode = tEff.type === "barcode" ? tEff : t;
            const solved = M.solveBarcodeResize(
              effBarcode,
              metrics,
              {
                widthMm: changeW ? refW : effBarcode.width_mm,
                heightMm: changeH ? refH : effBarcode.height_mm,
                changeWidth: changeW,
                changeHeight: changeH,
                anchor: "top-left",
              },
              {
                canvas: draft.canvas,
                headDpi: metrics?.headDpi ?? draft.canvas.dpi,
                feedDpi: metrics?.feedDpi ?? draft.canvas.dpi,
              },
            );
            Object.assign(t, solved);
            continue;
          }
          if (t.type === "text" || t.type === "datetime") {
            const widthChanged = changeW && Math.abs(refW - tEff.width_mm) >= 0.005;
            const heightChanged = changeH && Math.abs(refH - tEff.height_mm) >= 0.005;
            const modePatch = resolveTextResizeModePatch(t, {
              widthChanged,
              heightChanged,
            });
            Object.assign(t, modePatch);
            if (modePatch.auto_fit === false) {
              if (tEff.type === "text" || tEff.type === "datetime") {
                t.font_size_mm = tEff.font_size_mm;
                t.x_mm = tEff.x_mm;
                t.y_mm = tEff.y_mm;
                t.width_mm = tEff.width_mm;
                t.height_mm = tEff.height_mm;
              }
              delete t.auto_fit_anchor;
            }
            if (changeW) {
              t.x_mm = tEff.x_mm;
              t.width_mm = refW;
            }
            if (changeH) {
              t.y_mm = tEff.y_mm;
              t.height_mm = refH;
            }
            syncAutoTextObjectInDraft(t, draft.canvas.dpi, {
              skipWidth: changeW,
              skipHeight: changeH,
            });
            continue;
          }
          if (changeW) t.width_mm = refW;
          if (changeH) t.height_mm = refH;
        }
        return undefined;
      });
    },

    rotateObjects(ids, deltaDeg) {
      if (!Number.isFinite(deltaDeg)) return unifiedFail("OBJECT_ROTATION_OUT_OF_RANGE");
      return mutateUnlocked(ids, true, (draft, targets) => {
        const beforeLayout = resolveEffectiveLayoutForDraft(draft);
        const ctx = get().textMeasureContext;
        const dataContext = {
          row: ctx?.row ?? {},
          sequence: ctx?.sequence ?? draft.sequence,
          index: ctx?.index ?? 0,
          ...(ctx?.now ? { now: ctx.now } : {}),
        };
        const round3 = (v: number): number => Math.round(v * 1000) / 1000;
        for (const o of targets) {
          const beforeEff = beforeLayout.objectsById.get(o.id)?.effectiveObject ?? o;
          const beforeCx = beforeEff.x_mm + beforeEff.width_mm / 2;
          const beforeCy = beforeEff.y_mm + beforeEff.height_mm / 2;

          o.rotation_deg =
            o.type === "barcode"
              ? M.normalizeBarcodeRotation90(o.rotation_deg + deltaDeg)
              : normalizeRotationDeg(o.rotation_deg + deltaDeg);

          if (M.isAutoFitActive(o)) {
            normalizeAutoFitDesignInDraft(o);
            continue;
          }

          if (o.type === "barcode") {
            const origCx = o.x_mm + o.width_mm / 2;
            const origCy = o.y_mm + o.height_mm / 2;
            const dx = beforeCx - origCx;
            const dy = beforeCy - origCy;
            if (Math.abs(dx) > 1e-4 || Math.abs(dy) > 1e-4) {
              o.x_mm = round3(o.x_mm + dx);
              o.y_mm = round3(o.y_mm + dy);
            }
            continue;
          }

          // Re-resolve after rotation and shift design anchor so visible center stays invariant.
          const afterEff = resolveEffectiveObjectLayout(o, draft.canvas, draft.color_mode, {
            dataContext,
            skipAutoFit: true,
            layoutDpi: draft.canvas.dpi,
          }).effectiveObject;
          const afterCx = afterEff.x_mm + afterEff.width_mm / 2;
          const afterCy = afterEff.y_mm + afterEff.height_mm / 2;
          const dx = beforeCx - afterCx;
          const dy = beforeCy - afterCy;
          if (Math.abs(dx) > 1e-4 || Math.abs(dy) > 1e-4) {
            o.x_mm = round3(o.x_mm + dx);
            o.y_mm = round3(o.y_mm + dy);
          }
        }
        return undefined;
      });
    },

    flipObjects(ids, axis) {
      return mutateUnlocked(ids, true, (_draft, targets) => {
        if (targets.some((o) => o.type === "barcode")) {
          return unifiedFail("BARCODE_FLIP_UNSUPPORTED");
        }
        for (const o of targets) {
          if (axis === "x") o.flip_x = !o.flip_x;
          else o.flip_y = !o.flip_y;
        }
        return undefined;
      });
    },

    setObjectsLocked(ids, locked) {
      if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
      const idSet = new Set(ids);
      return edit((draft) => {
        const matched = draft.objects.filter((o) => idSet.has(o.id));
        if (matched.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
        for (const o of matched) o.locked = locked;
        return undefined;
      });
    },

    setObjectsVisible(ids, visible) {
      if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
      const idSet = new Set(ids);
      return edit((draft) => {
        const matched = draft.objects.filter((o) => idSet.has(o.id));
        if (matched.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
        for (const o of matched) o.visible = visible;
        return undefined;
      }, false);
    },

    linkObjects(ids) {
      if (ids.length < 2) return unifiedFail("INSUFFICIENT_SELECTION");
      const idSet = new Set(ids);
      return edit<string>((draft) => {
        const targets = draft.objects.filter(
          (o) => idSet.has(o.id) && (o.type === "text" || o.type === "barcode"),
        );
        if (targets.length < 2) return unifiedFail("INSUFFICIENT_SELECTION");
        const used = new Set(
          draft.objects.map((o) => o.link_id).filter((v): v is string => Boolean(v)),
        );
        const linkId = targets.find((o) => o.link_id)?.link_id ?? generateUnifiedId(used, "link");
        const first = targets[0];
        const src =
          first && (first.type === "text" || first.type === "barcode") ? first.content : "";
        for (const o of targets) {
          o.link_id = linkId;
          if (!o.edit_locked && (o.type === "text" || o.type === "barcode") && o.content !== src) {
            o.content = src;
            if (o.type === "text") {
              if (M.isAutoFitActive(o)) {
                normalizeAutoFitDesignInDraft(o);
              } else {
                syncAutoTextObjectInDraft(o, draft.canvas.dpi);
              }
            }
          }
        }
        return unifiedOk(linkId);
      });
    },

    unlinkObjects(ids) {
      if (ids.length === 0) return unifiedFail("EMPTY_SELECTION");
      const idSet = new Set(ids);
      return edit((draft) => {
        const targets = draft.objects.filter((o) => idSet.has(o.id) && o.link_id);
        if (targets.length === 0) return unifiedFail("OBJECT_NOT_FOUND");
        for (const o of targets) o.link_id = null;
        const counts = new Map<string, number>();
        for (const o of draft.objects) {
          if (o.link_id) counts.set(o.link_id, (counts.get(o.link_id) ?? 0) + 1);
        }
        for (const o of draft.objects) {
          if (o.link_id && (counts.get(o.link_id) ?? 0) < 2) o.link_id = null;
        }
        return undefined;
      });
    },
  };
}
