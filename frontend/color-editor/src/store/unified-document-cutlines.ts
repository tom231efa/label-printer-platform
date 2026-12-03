import type * as M from "../model/index.ts";
import { normalizeRotationDeg } from "./unified-document-helpers.ts";
import {
  commitUnifiedMutation,
  generateUnifiedId,
  type UnifiedMutationResult,
  type UnifiedSetState,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";

export type UnifiedCutLinePatch = Partial<Omit<M.ManualCutLineItem, "id">>;

export interface UnifiedCutLineSliceActions {
  addCutLine: (
    item: Omit<M.ManualCutLineItem, "id"> & { readonly id?: string },
    options?: { readonly select?: boolean },
  ) => UnifiedMutationResult<M.ManualCutLineItem>;
  updateCutLine: (
    id: string,
    patch: UnifiedCutLinePatch,
  ) => UnifiedMutationResult<M.ManualCutLineItem>;
  removeCutLine: (id: string) => UnifiedMutationResult;
  setCutLines: (items: readonly M.ManualCutLineItem[]) => UnifiedMutationResult;
  clearCutLines: () => UnifiedMutationResult;
}

function roundMm(value: number): number {
  return Number(value.toFixed(3));
}

function sanitizeCutLineItem(item: M.ManualCutLineItem): M.ManualCutLineItem {
  const width = Math.max(0, roundMm(Number.isFinite(item.width_mm) ? item.width_mm : 0));
  const height = Math.max(0, roundMm(Number.isFinite(item.height_mm) ? item.height_mm : 0));
  const cleaned: M.ManualCutLineItem = {
    id: item.id,
    shape: item.shape,
    x_mm: roundMm(Number.isFinite(item.x_mm) ? item.x_mm : 0),
    y_mm: roundMm(Number.isFinite(item.y_mm) ? item.y_mm : 0),
    width_mm: width,
    height_mm: height,
  };
  if (item.shape === "rounded_rectangle" && item.corner_radius_mm !== undefined) {
    const maxR = Math.min(width, height) / 2;
    const rawR = Number.isFinite(item.corner_radius_mm) ? item.corner_radius_mm : 0;
    cleaned.corner_radius_mm = roundMm(Math.max(0, Math.min(rawR, maxR)));
  }
  if (item.rotation_deg !== undefined && Number.isFinite(item.rotation_deg)) {
    const rot = normalizeRotationDeg(item.rotation_deg);
    if (Math.abs(rot) > 1e-6) cleaned.rotation_deg = rot;
  }
  if (item.printable !== undefined) {
    cleaned.printable = item.printable;
  }
  return cleaned;
}

export function createUnifiedCutLineActions(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
): UnifiedCutLineSliceActions {
  return {
    addCutLine(item, options) {
      return commitUnifiedMutation<M.ManualCutLineItem>(
        get,
        set,
        (draft) => {
          const existing = draft.canvas.cut_lines ?? [];
          const id =
            item.id && !existing.some((c) => c.id === item.id)
              ? item.id
              : generateUnifiedId(
                  existing.map((c) => c.id),
                  "cut",
                );
          const nextItem = sanitizeCutLineItem({ ...item, id });
          draft.canvas.cut_lines = [...existing, nextItem];
          return unifiedOk({ ...nextItem });
        },
        {
          skipAutoLength: true,
          selection: options?.select
            ? (created) => ({
                selectedIds: [],
                selectedGroupIds: [],
                selectedTableId: null,
                selectedTableCell: null,
                editingTextId: null,
                selectedCutLineId: created.id,
              })
            : undefined,
        },
      );
    },

    updateCutLine(id, patch) {
      return commitUnifiedMutation<M.ManualCutLineItem>(
        get,
        set,
        (draft) => {
          const existing = draft.canvas.cut_lines ?? [];
          const idx = existing.findIndex((c) => c.id === id);
          if (idx === -1) return unifiedFail("OBJECT_NOT_FOUND");
          const current = existing[idx];
          if (!current) return unifiedFail("OBJECT_NOT_FOUND");
          const merged: M.ManualCutLineItem = {
            ...current,
            ...patch,
            id: current.id,
          };
          const cleaned = sanitizeCutLineItem(merged);
          const next = [...existing];
          next[idx] = cleaned;
          draft.canvas.cut_lines = next;
          return unifiedOk({ ...cleaned });
        },
        { skipAutoLength: true },
      );
    },

    removeCutLine(id) {
      return commitUnifiedMutation(
        get,
        set,
        (draft) => {
          const existing = draft.canvas.cut_lines ?? [];
          if (!existing.some((c) => c.id === id)) return unifiedFail("OBJECT_NOT_FOUND");
          const remaining = existing.filter((c) => c.id !== id);
          if (remaining.length > 0) {
            draft.canvas.cut_lines = remaining;
          } else {
            delete draft.canvas.cut_lines;
          }
          return undefined;
        },
        { skipAutoLength: true },
      );
    },

    setCutLines(items) {
      return commitUnifiedMutation(
        get,
        set,
        (draft) => {
          const cleaned = items.map((item) => sanitizeCutLineItem(item));
          if (cleaned.length > 0) {
            draft.canvas.cut_lines = cleaned;
          } else {
            delete draft.canvas.cut_lines;
          }
          return undefined;
        },
        { skipAutoLength: true },
      );
    },

    clearCutLines() {
      return commitUnifiedMutation(
        get,
        set,
        (draft) => {
          delete draft.canvas.cut_lines;
          return undefined;
        },
        {
          skipAutoLength: true,
          selection: { selectedCutLineId: null },
        },
      );
    },
  };
}
