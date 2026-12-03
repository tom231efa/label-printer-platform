import type * as M from "../model/index.ts";
import {
  commitUnifiedMutation,
  generateUnifiedId,
  type UnifiedMutationResult,
  type UnifiedSetState,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";

export interface UnifiedGuideSliceActions {
  addGuide: (axis: "x" | "y", posMm: number, id?: string) => UnifiedMutationResult<M.GuideLineSpec>;
  updateGuide: (id: string, posMm: number) => UnifiedMutationResult<M.GuideLineSpec>;
  removeGuide: (id: string) => UnifiedMutationResult;
  clearGuides: () => UnifiedMutationResult;
  setGuidesLocked: (locked: boolean) => UnifiedMutationResult;
  setGuideRegions: (regions: readonly M.GuideRegionSpec[]) => UnifiedMutationResult;
}

export function createUnifiedGuideActions(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
): UnifiedGuideSliceActions {
  const edit = <T = void>(fn: (draft: M.UnifiedDocument) => UnifiedMutationResult<T> | undefined) =>
    commitUnifiedMutation<T>(get, set, fn, { skipAutoLength: true });

  return {
    addGuide(axis, posMm, id) {
      return edit<M.GuideLineSpec>((d) => {
        const g: M.GuideLineSpec = {
          id:
            id ??
            generateUnifiedId(
              d.guides.map((x) => x.id),
              "guide",
            ),
          axis,
          pos_mm: posMm,
        };
        d.guides.push(g);
        return unifiedOk({ ...g });
      });
    },

    updateGuide(id, posMm) {
      return edit<M.GuideLineSpec>((d) => {
        const g = d.guides.find((x) => x.id === id);
        if (!g) return unifiedFail("GUIDE_NOT_FOUND");
        g.pos_mm = posMm;
        return unifiedOk({ ...g });
      });
    },

    removeGuide(id) {
      return edit((d) => {
        if (!d.guides.some((x) => x.id === id)) return unifiedFail("GUIDE_NOT_FOUND");
        d.guides = d.guides.filter((x) => x.id !== id);
        return undefined;
      });
    },

    clearGuides() {
      return edit((d) => {
        d.guides = [];
        return undefined;
      });
    },

    setGuidesLocked(locked) {
      return edit((d) => {
        d.guides_locked = locked;
        return undefined;
      });
    },

    setGuideRegions(regions) {
      return edit((d) => {
        d.guide_regions = regions.map((r) => ({ ...r }));
        return undefined;
      });
    },
  };
}
