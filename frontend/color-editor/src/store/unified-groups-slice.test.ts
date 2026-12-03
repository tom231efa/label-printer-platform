import { describe, expect, it } from "vitest";
import {
  checkContiguousZBands,
  getGroupDepth,
  getGroupZBand,
  isEffectivelyLocked,
  isEffectivelyVisible,
  UNIFIED_MAX_GROUP_DEPTH,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedDocument,
  selectUnifiedEditingGroupId,
  selectUnifiedGroups,
  selectUnifiedHistoryDepth,
  selectUnifiedLayerTree,
  selectUnifiedObjects,
  selectUnifiedSelectedIds,
} from "./unified-store.ts";

function seedFourObjects() {
  const store = createUnifiedEditorStore();
  for (const id of ["o1", "o2", "o3", "o4"]) {
    const res = store.getState().createAndAddObject("text", { id, content: id });
    expect(res.ok).toBe(true);
  }
  return store;
}

describe("unified groups slice", () => {
  it("groups scattered selections into a contiguous z-band and preserves invariants", () => {
    const store = seedFourObjects();
    const res = store.getState().createGroup(["o1", "o3"], { id: "g1", name: "标题组" });
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.value.name).toBe("标题组");
      expect(res.value.parent_id).toBeNull();
    }

    const doc = selectUnifiedDocument(store.getState());
    expect(doc.objects.map((o) => o.id)).toEqual(["o2", "o1", "o3", "o4"]);
    expect(getGroupZBand(doc, "g1")).toEqual({ minIndex: 1, maxIndex: 2, count: 2 });
    expect(checkContiguousZBands(doc)).toEqual([]);
    expect(validateUnifiedDocument(doc).valid).toBe(true);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o1", "o3"]);
  });

  it("enforces max group depth of 8 and rejects depth 9 on create and reparent", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "leaf", content: "leaf" });

    for (let level = 1; level <= UNIFIED_MAX_GROUP_DEPTH; level++) {
      const targetId = level === 1 ? "leaf" : `g${String(level - 1)}`;
      const res = store.getState().createGroup([targetId], { id: `g${String(level)}` });
      expect(res.ok).toBe(true);
    }

    const docAtMax = selectUnifiedDocument(store.getState());
    expect(getGroupDepth(docAtMax.groups, "g1")).toBe(UNIFIED_MAX_GROUP_DEPTH);
    expect(validateUnifiedDocument(docAtMax).valid).toBe(true);

    const overflowCreate = store
      .getState()
      .createGroup([`g${String(UNIFIED_MAX_GROUP_DEPTH)}`], { id: "g9" });
    expect(overflowCreate.ok).toBe(false);
    if (!overflowCreate.ok) expect(overflowCreate.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");

    store.getState().createAndAddObject("text", { id: "other", content: "other" });
    expect(store.getState().createGroup(["other"], { id: "extra" }).ok).toBe(true);

    const overflowReparent = store
      .getState()
      .reparentItems([`g${String(UNIFIED_MAX_GROUP_DEPTH)}`], "extra");
    expect(overflowReparent.ok).toBe(false);
    if (!overflowReparent.ok) expect(overflowReparent.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");

    const overflowDrop = store
      .getState()
      .dropLayerItems(
        [`g${String(UNIFIED_MAX_GROUP_DEPTH)}`],
        { kind: "group", id: "extra" },
        "inside",
      );
    expect(overflowDrop.ok).toBe(false);
    if (!overflowDrop.ok) expect(overflowDrop.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("preserves single-member groups and auto-prunes empty groups on delete or reparent out", () => {
    const store = seedFourObjects();
    expect(store.getState().createGroup(["o1", "o2"], { id: "g_inner" }).ok).toBe(true);
    expect(store.getState().createGroup(["g_inner"], { id: "g_outer" }).ok).toBe(true);

    // Removing one member leaves 1 member -> both nested groups stay preserved.
    expect(store.getState().removeObjects(["o1"]).ok).toBe(true);
    expect(
      selectUnifiedGroups(store.getState())
        .map((g) => g.id)
        .sort(),
    ).toEqual(["g_inner", "g_outer"]);

    // Removing last member -> empty inner & outer chain auto-pruned.
    expect(store.getState().removeObjects(["o2"]).ok).toBe(true);
    expect(selectUnifiedGroups(store.getState())).toEqual([]);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // Dragging the only member out of a single-member group also prunes the empty group.
    expect(store.getState().createGroup(["o3"], { id: "g_single" }).ok).toBe(true);
    expect(store.getState().dropLayerItems(["o3"], { kind: "object", id: "o4" }, "above").ok).toBe(
      true,
    );
    expect(selectUnifiedGroups(store.getState())).toEqual([]);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual(["o4", "o3"]);
  });

  it("renames, folds without polluting history, and toggles group lock/visibility without mutating children", () => {
    const store = seedFourObjects();
    expect(store.getState().createGroup(["o1", "o2"], { id: "g1", name: "组A" }).ok).toBe(true);
    const depthBeforeFold = selectUnifiedHistoryDepth(store.getState()).past;

    // Rename validates and records history
    expect(store.getState().renameGroup("g1", "   ").ok).toBe(false);
    expect(store.getState().renameGroup("g1", "主内容组").ok).toBe(true);
    expect(selectUnifiedGroups(store.getState())[0]?.name).toBe("主内容组");
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthBeforeFold + 1);

    // Collapse / expand persists in document without adding undo entries by default
    const depthAfterRename = selectUnifiedHistoryDepth(store.getState()).past;
    const toggled = store.getState().toggleGroupCollapsed("g1");
    expect(toggled.ok && toggled.value).toBe(true);
    expect(selectUnifiedGroups(store.getState())[0]?.collapsed).toBe(true);
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(depthAfterRename);

    // Group visible/locked keeps member flags untouched while protecting edits
    expect(store.getState().setGroupVisible("g1", false).ok).toBe(true);
    expect(store.getState().setGroupLocked("g1", true).ok).toBe(true);
    const doc = selectUnifiedDocument(store.getState());
    const child = doc.objects.find((o) => o.id === "o1");
    expect(child?.visible).toBe(true);
    expect(child?.locked).toBe(false);
    expect(child && isEffectivelyVisible(doc, child)).toBe(false);
    expect(child && isEffectivelyLocked(doc, child)).toBe(true);

    // Locked group prevents editing or deleting members and entering group edit
    const editBlocked = store.getState().updateObject("o1", { x_mm: 20 });
    expect(editBlocked.ok).toBe(false);
    if (!editBlocked.ok) expect(editBlocked.code).toBe("OBJECT_LOCKED");

    const delBlocked = store.getState().removeObjects(["o1"]);
    expect(delBlocked.ok).toBe(false);
    if (!delBlocked.ok) expect(delBlocked.code).toBe("OBJECT_LOCKED");

    const enterBlocked = store.getState().enterGroupEdit("g1");
    expect(enterBlocked.ok).toBe(false);
    if (!enterBlocked.ok) expect(enterBlocked.code).toBe("GROUP_LOCKED");

    // selectAll skips members of hidden/locked group
    store.getState().selectAll();
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(["o3", "o4"]);
  });

  it("supports ungroup, ungroupSelection, and parent-scoped z-order movement", () => {
    const store = seedFourObjects();
    expect(store.getState().createGroup(["o1", "o2"], { id: "g1" }).ok).toBe(true);
    expect(store.getState().createGroup(["o3", "o4"], { id: "g2" }).ok).toBe(true);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual([
      "o1",
      "o2",
      "o3",
      "o4",
    ]);

    // Move g1 forward hops cleanly over entire g2 band
    expect(store.getState().moveGroupZOrder("g1", "forward").ok).toBe(true);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual([
      "o3",
      "o4",
      "o1",
      "o2",
    ]);
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // Reordering a child object inside g2 stays within g2 scope and never drags g2 out
    expect(store.getState().reorderObjects(["o4"], "forward").ok).toBe(true);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual([
      "o3",
      "o4",
      "o1",
      "o2",
    ]);
    expect(store.getState().reorderObjects(["o3"], "forward").ok).toBe(true);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual([
      "o4",
      "o3",
      "o1",
      "o2",
    ]);

    // Enter g1 then ungroup lifts editingGroupId back to parent (null)
    expect(store.getState().enterGroupEdit("g1").ok).toBe(true);
    expect(selectUnifiedEditingGroupId(store.getState())).toBe("g1");
    expect(store.getState().ungroup("g1").ok).toBe(true);
    expect(selectUnifiedEditingGroupId(store.getState())).toBeNull();
    expect(selectUnifiedGroups(store.getState()).map((g) => g.id)).toEqual(["g2"]);

    // Root object hops over g2 atomically when moved backward
    expect(store.getState().reorderObjects(["o1"], "backward").ok).toBe(true);
    expect(selectUnifiedObjects(store.getState()).map((o) => o.id)).toEqual([
      "o1",
      "o4",
      "o3",
      "o2",
    ]);

    // ungroupSelection dissolves g2 when its member is selected
    store.getState().setSelectedIds(["o3"]);
    expect(store.getState().ungroupSelection().ok).toBe(true);
    expect(selectUnifiedGroups(store.getState())).toEqual([]);
  });

  it("handles cross-group drag-and-drop, rejects cycles, and blocks dropping external items into tables", () => {
    const store = seedFourObjects();
    expect(store.getState().createGroup(["o1", "o2"], { id: "g1" }).ok).toBe(true);
    expect(store.getState().createGroup(["o3"], { id: "g2" }).ok).toBe(true);
    const tblRes = store.getState().addTable({ id: "tbl_1", rows: 1, columns: 2 });
    expect(tblRes.ok).toBe(true);

    // Reject dropping an external object INSIDE a table or onto a table member cell
    const intoTable = store
      .getState()
      .dropLayerItems(["o4"], { kind: "table", id: "tbl_1" }, "inside");
    expect(intoTable.ok).toBe(false);
    if (!intoTable.ok) expect(intoTable.code).toBe("TABLE_DROP_FORBIDDEN");

    const cellObjId = selectUnifiedObjects(store.getState()).find(
      (o) => o.table_group === "tbl_1",
    )?.id;
    expect(cellObjId).toBeDefined();
    if (cellObjId) {
      const intoCell = store
        .getState()
        .dropLayerItems(["o4"], { kind: "object", id: cellObjId }, "inside");
      expect(intoCell.ok).toBe(false);
      if (!intoCell.ok) expect(intoCell.code).toBe("TABLE_DROP_FORBIDDEN");
    }

    const reparentTable = store.getState().reparentItems(["o4"], "tbl_1");
    expect(reparentTable.ok).toBe(false);
    if (!reparentTable.ok) expect(reparentTable.code).toBe("TABLE_DROP_FORBIDDEN");

    // Dragging g1 above g2 reorders whole groups contiguously
    expect(store.getState().dropLayerItems(["g1"], { kind: "group", id: "g2" }, "above").ok).toBe(
      true,
    );
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // Dragging o4 inside g1 places it inside g1 with contiguous z-band
    expect(store.getState().dropLayerItems(["o4"], { kind: "group", id: "g1" }, "inside").ok).toBe(
      true,
    );
    expect(selectUnifiedObjects(store.getState()).find((o) => o.id === "o4")?.parent_id).toBe("g1");
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // Dragging g2 inside g1 creates nested group, and dropping g1 into g2 rejects cycle
    expect(store.getState().dropLayerItems(["g2"], { kind: "group", id: "g1" }, "inside").ok).toBe(
      true,
    );
    const cycle = store.getState().dropLayerItems(["g1"], { kind: "group", id: "g2" }, "inside");
    expect(cycle.ok).toBe(false);
    if (!cycle.ok) expect(cycle.code).toBe("GROUP_CYCLE_DETECTED");

    const cycleObj = store.getState().dropLayerItems(["g1"], { kind: "object", id: "o3" }, "above");
    expect(cycleObj.ok).toBe(false);
    if (!cycleObj.ok) expect(cycleObj.code).toBe("GROUP_CYCLE_DETECTED");

    // Dragging whole table into g1 moves every table cell atomically
    expect(
      store.getState().dropLayerItems(["tbl_1"], { kind: "group", id: "g1" }, "inside").ok,
    ).toBe(true);
    const tableObjs = selectUnifiedObjects(store.getState()).filter(
      (o) => o.table_group === "tbl_1",
    );
    expect(tableObjs.length).toBe(2);
    expect(tableObjs.every((o) => o.parent_id === "g1")).toBe(true);

    // Layer tree reflects nested group + table node cleanly
    const tree = selectUnifiedLayerTree(store.getState());
    expect(tree).toHaveLength(1);
    expect(tree[0]?.kind).toBe("group");
    if (tree[0]?.kind === "group") {
      expect(tree[0].children.some((n) => n.kind === "table")).toBe(true);
      expect(tree[0].children.some((n) => n.kind === "group")).toBe(true);
    }

    // Undo reverses table drop cleanly
    expect(store.getState().undo().ok).toBe(true);
    expect(
      selectUnifiedObjects(store.getState())
        .filter((o) => o.table_group === "tbl_1")
        .every((o) => o.parent_id === null),
    ).toBe(true);
  });
});
