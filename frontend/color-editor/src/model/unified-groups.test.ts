import { describe, expect, it } from "vitest";
import {
  buildLayerTree,
  checkContiguousZBands,
  createGroupFromSelection,
  getGroupAncestors,
  getGroupDepth,
  getGroupZBand,
  isEffectivelyLocked,
  isEffectivelyVisible,
  moveGroupZOrder,
  normalizeContiguousZBands,
  pruneEmptyGroups,
  reparentItems,
  ungroupNode,
  validateGroupTree,
} from "./unified-groups.ts";
import {
  createDefaultUnifiedTextDeco,
  UNIFIED_MAX_GROUP_DEPTH,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableGroup,
  type UnifiedTextObject,
} from "./unified-schema.ts";

function makeText(
  id: string,
  parentId: string | null = null,
  extra: Partial<UnifiedTextObject> = {},
): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: parentId,
    x_mm: 2,
    y_mm: 2,
    width_mm: 20,
    height_mm: 6,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: id,
    font_family: "Microsoft YaHei",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "clip",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
    ...extra,
  };
}

function makeGroup(
  id: string,
  parentId: string | null = null,
  extra: Partial<UnifiedGroupNode> = {},
): UnifiedGroupNode {
  return {
    id,
    name: id,
    parent_id: parentId,
    collapsed: false,
    visible: true,
    locked: false,
    ...extra,
  };
}

describe("unified-groups", () => {
  it("groups scattered selections into a contiguous z-band at the topmost member", () => {
    const objects: UnifiedObject[] = [
      makeText("o1"),
      makeText("o2"),
      makeText("o3"),
      makeText("o4"),
    ];
    const res = createGroupFromSelection({ groups: [], objects }, ["o1", "o3"], "g1", "Header");

    expect(res.groups).toHaveLength(1);
    expect(res.groups[0]?.name).toBe("Header");
    expect(res.objects.map((o) => o.id)).toEqual(["o2", "o1", "o3", "o4"]);
    expect(getGroupZBand(res, "g1")).toEqual({ minIndex: 1, maxIndex: 2, count: 2 });
    expect(validateGroupTree(res.groups, res.objects)).toEqual([]);
  });

  it("supports single-object groups and preserves 1-member groups during pruneEmptyGroups", () => {
    const objects: UnifiedObject[] = [makeText("o1"), makeText("o2")];
    const res = createGroupFromSelection({ groups: [], objects }, ["o1"], "g-single");
    expect(res.groups.map((g) => g.id)).toEqual(["g-single"]);

    const withEmpty: UnifiedGroupNode[] = [...res.groups, makeGroup("g-empty")];
    const pruned = pruneEmptyGroups(withEmpty, res.objects);
    expect(pruned.map((g) => g.id)).toEqual(["g-single"]);
  });

  it("enforces max group depth (8 allowed, 9 rejected) on create and reparent", () => {
    let groups: UnifiedGroupNode[] = [];
    let objects: UnifiedObject[] = [makeText("leaf")];
    for (let level = 1; level <= UNIFIED_MAX_GROUP_DEPTH; level++) {
      const targetId = level === 1 ? "leaf" : `g${String(level - 1)}`;
      const res = createGroupFromSelection({ groups, objects }, [targetId], `g${String(level)}`);
      groups = res.groups;
      objects = res.objects;
    }
    expect(getGroupDepth(groups, "g1")).toBe(UNIFIED_MAX_GROUP_DEPTH);
    expect(validateGroupTree(groups, objects)).toEqual([]);

    expect(() =>
      createGroupFromSelection({ groups, objects }, [`g${String(UNIFIED_MAX_GROUP_DEPTH)}`], "g9"),
    ).toThrow("GROUP_MAX_DEPTH_EXCEEDED");

    const extraRoot = makeGroup("extra");
    const extraObj = makeText("other", "extra");
    expect(() =>
      reparentItems(
        { groups: [...groups, extraRoot], objects: [...objects, extraObj] },
        [`g${String(UNIFIED_MAX_GROUP_DEPTH)}`],
        "extra",
      ),
    ).toThrow("GROUP_MAX_DEPTH_EXCEEDED");
  });

  it("ungroups only one level, lifting child groups and objects to parent", () => {
    const groups = [makeGroup("outer"), makeGroup("inner", "outer")];
    const objects: UnifiedObject[] = [makeText("a", "inner"), makeText("b", "outer")];

    const res = ungroupNode({ groups, objects }, "outer");
    expect(res.groups.map((g) => g.id)).toEqual(["inner"]);
    expect(res.groups[0]?.parent_id).toBeNull();
    expect(res.objects.find((o) => o.id === "a")?.parent_id).toBe("inner");
    expect(res.objects.find((o) => o.id === "b")?.parent_id).toBeNull();
    expect(validateGroupTree(res.groups, res.objects)).toEqual([]);
  });

  it("reparents items and rejects cycles", () => {
    const groups = [makeGroup("g1"), makeGroup("g2", "g1")];
    const objects: UnifiedObject[] = [makeText("a", "g2"), makeText("b")];

    expect(() => reparentItems({ groups, objects }, ["g1"], "g2")).toThrow("GROUP_CYCLE_DETECTED");
    expect(() => reparentItems({ groups, objects }, ["g1"], "g1")).toThrow("GROUP_CYCLE_DETECTED");

    const moved = reparentItems({ groups, objects }, ["b"], "g2");
    expect(moved.objects.find((o) => o.id === "b")?.parent_id).toBe("g2");
    expect(validateGroupTree(moved.groups, moved.objects)).toEqual([]);
  });

  it("moves group z-order as a contiguous slice across front/back/forward/backward", () => {
    const groups = [makeGroup("g1"), makeGroup("g2")];
    const objects: UnifiedObject[] = [
      makeText("o0"),
      makeText("a1", "g1"),
      makeText("a2", "g1"),
      makeText("b1", "g2"),
      makeText("b2", "g2"),
      makeText("o5"),
    ];

    const fwd = moveGroupZOrder({ groups, objects }, "g1", "forward");
    expect(fwd.map((o) => o.id)).toEqual(["o0", "b1", "b2", "a1", "a2", "o5"]);
    expect(checkContiguousZBands({ groups, objects: fwd })).toEqual([]);

    const front = moveGroupZOrder({ groups, objects }, "g1", "front");
    expect(front.map((o) => o.id)).toEqual(["o0", "b1", "b2", "o5", "a1", "a2"]);

    const back = moveGroupZOrder({ groups, objects }, "g2", "back");
    expect(back.map((o) => o.id)).toEqual(["b1", "b2", "o0", "a1", "a2", "o5"]);

    const bwd = moveGroupZOrder({ groups, objects }, "g2", "backward");
    expect(bwd.map((o) => o.id)).toEqual(["o0", "b1", "b2", "a1", "a2", "o5"]);
  });

  it("computes effective visibility and lock without mutating member flags", () => {
    const groups = [
      makeGroup("outer", null, { visible: false, locked: true }),
      makeGroup("inner", "outer", { visible: true, locked: false }),
    ];
    const member = makeText("m1", "inner", { visible: true, locked: false });

    expect(getGroupAncestors(groups, "inner").map((g) => g.id)).toEqual(["inner", "outer"]);
    expect(isEffectivelyVisible({ groups, objects: [member] }, member)).toBe(false);
    expect(isEffectivelyLocked({ groups, objects: [member] }, member)).toBe(true);
    expect(member.visible).toBe(true);
    expect(member.locked).toBe(false);
  });

  it("detects duplicate IDs, missing parents, cycles, depth overflow, and split z-bands", () => {
    const badGroups: UnifiedGroupNode[] = [
      makeGroup("dup"),
      makeGroup("dup"),
      makeGroup("orphan", "missing-parent"),
      makeGroup("c1", "c2"),
      makeGroup("c2", "c1"),
      makeGroup("split"),
    ];
    const badObjects: UnifiedObject[] = [
      makeText("s1", "split"),
      makeText("mid", null),
      makeText("s2", "split"),
      makeText("bad-ref", "no-such-group"),
    ];

    const violations = validateGroupTree(badGroups, badObjects);
    const codes = new Set(violations.map((v) => v.code));
    expect(codes.has("GROUP_ID_DUPLICATE")).toBe(true);
    expect(codes.has("GROUP_PARENT_NOT_FOUND")).toBe(true);
    expect(codes.has("GROUP_CYCLE_DETECTED")).toBe(true);
    expect(codes.has("OBJECT_PARENT_NOT_FOUND")).toBe(true);

    // On a structurally acyclic tree, split z-band is reported and fixed by normalizeContiguousZBands.
    const splitOnly = [makeGroup("split")];
    const splitObjs = badObjects.slice(0, 3);
    expect(validateGroupTree(splitOnly, splitObjs).map((v) => v.code)).toEqual([
      "GROUP_Z_BAND_NOT_CONTIGUOUS",
    ]);
    const fixedObjects = normalizeContiguousZBands(splitOnly, splitObjs);
    expect(checkContiguousZBands({ groups: splitOnly, objects: fixedObjects })).toEqual([]);
    expect(validateGroupTree(splitOnly, fixedObjects)).toEqual([]);
  });

  it("builds top-to-bottom layer tree folding table member objects into table nodes", () => {
    const table: UnifiedTableGroup = {
      id: "tbl-1",
      name: "表格 1",
      rows: 1,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 40,
      height_mm: 10,
      font_size_mm: 3.5,
      line_width_mm: 0.25,
      line_style: "solid",
      padding_mm: 1,
      cells: [
        { row: 0, col: 0, rowspan: 1, colspan: 1, text: "A" },
        { row: 0, col: 1, rowspan: 1, colspan: 1, text: "B" },
      ],
    };
    const groups = [makeGroup("g1")];
    const objects: UnifiedObject[] = [
      makeText("bottom"),
      makeText("t-cell-0", null, { table_group: "tbl-1", table_cell: { row: 0, col: 0 } }),
      makeText("t-cell-1", null, { table_group: "tbl-1", table_cell: { row: 0, col: 1 } }),
      makeText("in-g1", "g1"),
      makeText("top"),
    ];

    const tree = buildLayerTree({ groups, objects, table_groups: [table] });
    expect(tree.map((n) => n.kind)).toEqual(["object", "group", "table", "object"]);
    expect(tree[0]?.kind === "object" && tree[0].object.id).toBe("top");
    expect(tree[2]?.kind === "table" && tree[2].objectIds).toEqual(["t-cell-0", "t-cell-1"]);
    expect(tree[3]?.kind === "object" && tree[3].object.id).toBe("bottom");
  });
});
