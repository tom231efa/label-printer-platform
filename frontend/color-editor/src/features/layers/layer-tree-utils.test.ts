import { describe, expect, it } from "vitest";
import { UNIFIED_MAX_GROUP_DEPTH } from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedDocument,
  selectUnifiedLayerTree,
} from "../../store/index.ts";
import {
  buildEditingGroupBreadcrumb,
  flattenVisibleLayerTree,
  groupHasSelectedDescendant,
  isDropVisuallyForbidden,
  resolveDragSourceIds,
  resolveDropPosition,
  resolveTableCellDisplayName,
  resolveUnifiedObjectDisplayName,
  translateUnifiedLayerError,
} from "./layer-tree-utils.ts";

describe("layer-tree-utils", () => {
  it("flattens nested groups, tables, and objects top-to-bottom while tracking inherited lock/visibility", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "机柜 A-01" });
    store.getState().createAndAddObject("barcode", { id: "b1", content: "123456" });
    store.getState().createAndAddObject("shape", { id: "s1", shape_kind: "ellipse" });
    store.getState().createGroup(["t1", "b1"], { id: "g_inner", name: "内组" });
    store.getState().createGroup(["g_inner"], { id: "g_outer", name: "外组" });
    store.getState().addTable({ id: "tbl_1", name: "规格表", rows: 1, columns: 2 });

    store.getState().setGroupVisible("g_outer", false);
    store.getState().setGroupLocked("g_outer", true);

    const doc = selectUnifiedDocument(store.getState());
    const tree = selectUnifiedLayerTree(store.getState());
    const rows = flattenVisibleLayerTree(tree, doc);

    // Highest z-order first: tbl_1 (with 2 cells), s1 (z=2), g_outer (zMax=1) -> g_inner -> b1, t1
    expect(rows.map((r) => `${r.kind}:${r.id}:${String(r.depth)}`)).toEqual([
      "table:tbl_1:0",
      "table-cell:cell:tbl_1:0:0:1",
      "table-cell:cell:tbl_1:0:1:1",
      "object:s1:0",
      "group:g_outer:0",
      "group:g_inner:1",
      "object:b1:2",
      "object:t1:2",
    ]);

    const t1Row = rows.find((r) => r.id === "t1");
    expect(t1Row?.kind).toBe("object");
    if (t1Row?.kind === "object") {
      // Child keeps own visible=true & locked=false while effective flags inherit from g_outer
      expect(t1Row.ownVisible).toBe(true);
      expect(t1Row.ownLocked).toBe(false);
      expect(t1Row.effectiveVisible).toBe(false);
      expect(t1Row.effectiveLocked).toBe(true);
      expect(t1Row.inheritedHidden).toBe(true);
      expect(t1Row.inheritedLocked).toBe(true);
    }

    // Collapsing g_outer hides descendants and collapsing tbl_1 hides cell rows
    store.getState().setGroupCollapsed("g_outer", true);
    store.getState().setTableCollapsed("tbl_1", true);
    const collapsedDoc = selectUnifiedDocument(store.getState());
    const collapsedRows = flattenVisibleLayerTree(
      selectUnifiedLayerTree(store.getState()),
      collapsedDoc,
    );
    expect(collapsedRows.map((r) => r.id)).toEqual(["tbl_1", "s1", "g_outer"]);
  });

  it("resolves drop position zones for groups, tables, table cells, and objects", () => {
    const rect = { top: 100, height: 28 };
    expect(resolveDropPosition("group", 102, rect)).toBe("above");
    expect(resolveDropPosition("group", 114, rect)).toBe("inside");
    expect(resolveDropPosition("group", 126, rect)).toBe("below");

    expect(resolveDropPosition("table", 102, rect)).toBe("above");
    expect(resolveDropPosition("table", 114, rect)).toBe("inside");
    expect(resolveDropPosition("table", 126, rect)).toBe("below");

    expect(resolveDropPosition("object", 105, rect)).toBe("above");
    expect(resolveDropPosition("object", 120, rect)).toBe("below");

    expect(resolveDropPosition("table-cell", 102, rect)).toBe("inside");

    // Unmeasured DOM fallback
    expect(resolveDropPosition("group", 0, { top: 0, height: 0 })).toBe("inside");
    expect(resolveDropPosition("object", 0, { top: 0, height: 0 })).toBe("above");
  });

  it("resolves drag sources for single, multi-select, and dragging a child out of a selected group", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "o1" });
    store.getState().createAndAddObject("text", { id: "o2" });
    store.getState().createAndAddObject("text", { id: "o3" });
    store.getState().createGroup(["o1", "o2"], { id: "g1" });
    const doc = selectUnifiedDocument(store.getState());

    // When g1 is selected, dragging g1 moves g1, while dragging child o1 drags only o1 out
    expect(resolveDragSourceIds("group", "g1", doc, ["o1", "o2"], ["g1"], null)).toEqual(["g1"]);
    expect(resolveDragSourceIds("object", "o1", doc, ["o1", "o2"], ["g1"], null)).toEqual(["o1"]);

    // When multiple standalone objects are selected, dragging one moves all of them
    expect(resolveDragSourceIds("object", "o1", doc, ["o1", "o3"], [], null)).toEqual(["o1", "o3"]);
    // Dragging an unselected object moves only that object
    expect(resolveDragSourceIds("object", "o3", doc, ["o1", "o2"], ["g1"], null)).toEqual(["o3"]);
  });

  it("detects visually forbidden drops (into table, cycle, and max depth overflow)", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "leaf" });
    for (let i = 1; i <= UNIFIED_MAX_GROUP_DEPTH; i++) {
      const target = i === 1 ? "leaf" : `g${String(i - 1)}`;
      store.getState().createGroup([target], { id: `g${String(i)}` });
    }
    store.getState().createAndAddObject("text", { id: "extra" });
    store.getState().createGroup(["extra"], { id: "g_extra" });
    store.getState().addTable({ id: "tbl_1", rows: 1, columns: 1 });
    const doc = selectUnifiedDocument(store.getState());

    expect(isDropVisuallyForbidden(doc, ["extra"], { kind: "table", id: "tbl_1" }, "inside")).toBe(
      true,
    );
    expect(isDropVisuallyForbidden(doc, ["extra"], { kind: "table", id: "tbl_1" }, "above")).toBe(
      false,
    );
    expect(isDropVisuallyForbidden(doc, ["g8"], { kind: "group", id: "g1" }, "inside")).toBe(true);
    expect(isDropVisuallyForbidden(doc, ["g8"], { kind: "group", id: "g_extra" }, "inside")).toBe(
      true,
    );
  });

  it("resolves concise display names, breadcrumbs, descendant selection, and error translations", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "端口编号" });
    store
      .getState()
      .createAndAddObject("text", { id: "t2", name: "自定义标题", content: "Ignored" });
    store.getState().createAndAddObject("shape", { id: "s1", shape_kind: "polygon" });
    store.getState().createGroup(["t1"], { id: "g_in", name: "子组" });
    store.getState().createGroup(["g_in"], { id: "g_out", name: "外组" });
    const doc = selectUnifiedDocument(store.getState());

    const t1 = doc.objects.find((o) => o.id === "t1");
    const t2 = doc.objects.find((o) => o.id === "t2");
    const s1 = doc.objects.find((o) => o.id === "s1");
    expect(t1 && resolveUnifiedObjectDisplayName(t1)).toBe("端口编号");
    expect(t2 && resolveUnifiedObjectDisplayName(t2)).toBe("自定义标题");
    expect(s1 && resolveUnifiedObjectDisplayName(s1)).toBe("多边形");

    expect(resolveTableCellDisplayName({ row: 0, col: 1, rowspan: 1, colspan: 1, text: "" })).toBe(
      "单元格 1,2",
    );
    expect(
      resolveTableCellDisplayName({ row: 0, col: 1, rowspan: 1, colspan: 1, text: "A-01" }),
    ).toBe("A-01");

    expect(buildEditingGroupBreadcrumb(doc.groups, "g_in").map((g) => g.id)).toEqual([
      "g_out",
      "g_in",
    ]);
    expect(groupHasSelectedDescendant(doc, "g_out", new Set(["t1"]), new Set())).toBe(true);
    expect(groupHasSelectedDescendant(doc, "g_out", new Set(["t1"]), new Set(["g_out"]))).toBe(
      false,
    );

    expect(translateUnifiedLayerError("TABLE_DROP_FORBIDDEN")).toBe("不可拖入表格");
    expect(translateUnifiedLayerError("GROUP_CYCLE_DETECTED")).toBe("不能拖入自身子组");
    expect(translateUnifiedLayerError("GROUP_MAX_DEPTH_EXCEEDED")).toBe("编组层级已达上限");
    expect(translateUnifiedLayerError("GROUP_LOCKED")).toBe("编组已锁定，请先解锁");
  });
});
