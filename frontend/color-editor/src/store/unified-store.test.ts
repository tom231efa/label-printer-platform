import { describe, expect, it } from "vitest";
import { UNIFIED_HISTORY_LIMIT } from "./unified-history.ts";
import { UNIFIED_MAX_VIEWPORT_ZOOM, UNIFIED_MIN_VIEWPORT_ZOOM } from "./unified-selection-slice.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedCanRedo,
  selectUnifiedCanUndo,
  selectUnifiedCanvasDisplayOptions,
  selectUnifiedColorModeCapabilities,
  selectUnifiedEditingGroupId,
  selectUnifiedEditingTextId,
  selectUnifiedHistoryDepth,
  selectUnifiedInspectorTarget,
  selectUnifiedIsDirty,
  selectUnifiedIsInTransaction,
  selectUnifiedObjectById,
  selectUnifiedPan,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSingleSelectedGroup,
  selectUnifiedSingleSelectedObject,
  selectUnifiedZoom,
} from "./unified-store.ts";

describe("unified store history transactions, selection isolation, selectors, and v2 coexistence", () => {
  it("caps undo history at 50 steps and merges transaction updates into 1 step", () => {
    const store = createUnifiedEditorStore();
    expect(selectUnifiedCanUndo(store.getState())).toBe(false);
    expect(selectUnifiedCanRedo(store.getState())).toBe(false);
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);

    store.getState().createAndAddObject("shape", { id: "box", x_mm: 1 });
    expect(selectUnifiedIsDirty(store.getState())).toBe(true);
    store.getState().markSaved();
    expect(selectUnifiedIsDirty(store.getState())).toBe(false);

    // Transaction merges rapid pointer moves into 1 undo step
    expect(store.getState().beginTransaction("drag").ok).toBe(true);
    expect(selectUnifiedIsInTransaction(store.getState())).toBe(true);
    expect(store.getState().beginTransaction("nested").ok).toBe(false);
    expect(store.getState().undo().ok).toBe(false);

    for (let x = 2; x <= 10; x++) {
      expect(store.getState().updateObject("box", { x_mm: x }).ok).toBe(true);
    }
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(1);
    expect(store.getState().commitTransaction().ok).toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(2);
    expect(selectUnifiedObjectById("box")(store.getState())?.x_mm).toBe(10);

    expect(store.getState().undo().ok).toBe(true);
    expect(selectUnifiedObjectById("box")(store.getState())?.x_mm).toBe(1);

    // Cancel rolls back changes without pushing history
    expect(store.getState().beginTransaction("cancel_me").ok).toBe(true);
    store.getState().updateObject("box", { x_mm: 40 });
    expect(store.getState().cancelTransaction().ok).toBe(true);
    expect(selectUnifiedObjectById("box")(store.getState())?.x_mm).toBe(1);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(1);

    // Exceeding UNIFIED_HISTORY_LIMIT caps past stack at 50
    for (let step = 2; step <= UNIFIED_HISTORY_LIMIT + 10; step++) {
      store.getState().updateObject("box", { x_mm: step });
    }
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(UNIFIED_HISTORY_LIMIT);
  });

  it("supports group isolation edit mode, top-group resolution, inspector target routing, and viewport controls", () => {
    const store = createUnifiedEditorStore();
    expect(selectUnifiedInspectorTarget(store.getState())).toBe("page");

    store.getState().createAndAddObject("text", { id: "t1", content: "One" });
    store.getState().createAndAddObject("shape", { id: "s1" });
    store.getState().createAndAddObject("line", { id: "l1" });
    store.getState().createGroup(["t1", "s1"], { id: "g1" });

    // Single click with resolveTopGroup selects the whole group
    store.getState().clearSelection();
    store.getState().selectObject("t1", { resolveTopGroup: true });
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1", "s1"]);
    expect(selectUnifiedInspectorTarget(store.getState())).toBe("group");
    expect(selectUnifiedSingleSelectedGroup(store.getState())?.id).toBe("g1");

    // Double-click enters group edit -> selecting member selects only that object; selectAll scoped to g1
    expect(store.getState().enterGroupEdit("g1").ok).toBe(true);
    expect(selectUnifiedEditingGroupId(store.getState())).toBe("g1");
    store.getState().selectObject("t1", { resolveTopGroup: true });
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1"]);
    expect(selectUnifiedSingleSelectedObject(store.getState())?.id).toBe("t1");
    expect(selectUnifiedInspectorTarget(store.getState())).toBe("text");

    store.getState().setEditingTextId("t1");
    expect(selectUnifiedEditingTextId(store.getState())).toBe("t1");

    store.getState().selectAll();
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["t1", "s1"]);
    expect(selectUnifiedInspectorTarget(store.getState())).toBe("multi");

    // Exit group edit re-selects g1
    store.getState().exitGroupEdit();
    expect(selectUnifiedEditingGroupId(store.getState())).toBeNull();
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual(["g1"]);

    // Table selection routes inspector to "table"
    store.getState().addTable({ id: "tbl", rows: 1, columns: 2 });
    expect(selectUnifiedInspectorTarget(store.getState())).toBe("table");

    // Viewport & display options
    store.getState().setZoom(99);
    expect(selectUnifiedZoom(store.getState())).toBe(UNIFIED_MAX_VIEWPORT_ZOOM);
    store.getState().setZoom(0.001);
    expect(selectUnifiedZoom(store.getState())).toBe(UNIFIED_MIN_VIEWPORT_ZOOM);
    store.getState().setPan(15, -20);
    expect(selectUnifiedPan(store.getState())).toEqual({ panX: 15, panY: -20 });
    store
      .getState()
      .setCanvasDisplayOptions({ showGrid: true, gridStepMm: 2, tapePreviewEnabled: false });
    expect(selectUnifiedCanvasDisplayOptions(store.getState())).toMatchObject({
      showGrid: true,
      gridStepMm: 2,
      tapePreviewEnabled: false,
    });
    expect(selectUnifiedColorModeCapabilities(store.getState()).supportsStickers).toBe(false);
  });
});
