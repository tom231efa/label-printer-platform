import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedDocument,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  exitEditingGroupLevel,
  expandMarqueeSelectionInScope,
  getEditingGroupBreadcrumb,
  getGroupBoundingBoxMm,
  isObjectInEditingScope,
  resolveDoubleClickGroupAction,
  resolveSelectionForObjectClick,
} from "./group-editing.ts";

function makeText(id: string, parentId: string | null, xMm: number): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: parentId,
    x_mm: xMm,
    y_mm: 4,
    width_mm: 12,
    height_mm: 6,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: id,
    font_family: "sans-serif",
    font_size_mm: 3.5,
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
    arc_radius_mm: 20,
    text_box_mode: "free_size",
    wrap_text: true,
    fix_frame_size: false,
    keep_aspect: false,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
  };
}

function makeNestedGroupDoc(): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ widthMm: 80, heightMm: 30 });
  doc.groups = [
    {
      id: "g-outer",
      name: "Outer",
      parent_id: null,
      collapsed: false,
      visible: true,
      locked: false,
    },
    {
      id: "g-inner",
      name: "Inner",
      parent_id: "g-outer",
      collapsed: false,
      visible: true,
      locked: false,
    },
  ];
  doc.objects = [
    makeText("t-loose", null, 2),
    makeText("t-outer", "g-outer", 20),
    makeText("t-inner-1", "g-inner", 36),
    makeText("t-inner-2", "g-inner", 52),
  ];
  return doc;
}

describe("group-editing", () => {
  it("selects entire top-level group on root click and enters group on double-click", () => {
    const doc = makeNestedGroupDoc();

    // At root: clicking nested member selects entire outer group
    const rootClick = resolveSelectionForObjectClick(doc, "t-inner-1", null);
    expect(rootClick.groupId).toBe("g-outer");
    expect(rootClick.ids).toEqual(["t-outer", "t-inner-1", "t-inner-2"]);
    expect(rootClick.exitedScope).toBe(false);

    // Double-clicking t-outer enters g-outer and selects t-outer directly
    const enterOuter = resolveDoubleClickGroupAction(doc, "t-outer", null);
    expect(enterOuter).toEqual({
      kind: "enter-group",
      groupId: "g-outer",
      memberIds: ["t-outer"],
    });

    // Inside g-outer: clicking t-outer selects just t-outer; clicking t-inner-1 selects g-inner
    expect(resolveSelectionForObjectClick(doc, "t-outer", "g-outer")).toEqual({
      ids: ["t-outer"],
      groupId: null,
      exitedScope: false,
    });
    expect(resolveSelectionForObjectClick(doc, "t-inner-1", "g-outer")).toEqual({
      ids: ["t-inner-1", "t-inner-2"],
      groupId: "g-inner",
      exitedScope: false,
    });

    // Double-clicking t-outer inside g-outer now opens inline text editor!
    expect(resolveDoubleClickGroupAction(doc, "t-outer", "g-outer")).toEqual({
      kind: "inline-text",
      objectId: "t-outer",
    });

    // Double-clicking t-inner-1 inside g-outer drills down into g-inner
    expect(resolveDoubleClickGroupAction(doc, "t-inner-1", "g-outer")).toEqual({
      kind: "enter-group",
      groupId: "g-inner",
      memberIds: ["t-inner-1"],
    });
  });

  it("exits nested group editing level by level on Escape and builds breadcrumb path", () => {
    const doc = makeNestedGroupDoc();
    expect(getEditingGroupBreadcrumb(doc, "g-inner").map((g) => g.id)).toEqual([
      "g-outer",
      "g-inner",
    ]);

    const exit1 = exitEditingGroupLevel(doc, "g-inner");
    expect(exit1.nextEditingGroupId).toBe("g-outer");
    expect(exit1.selectIds).toEqual(["t-inner-1", "t-inner-2"]);

    const exit2 = exitEditingGroupLevel(doc, "g-outer");
    expect(exit2.nextEditingGroupId).toBeNull();
    expect(exit2.selectIds).toEqual(["t-outer", "t-inner-1", "t-inner-2"]);

    // Clicking an object outside g-outer exits group scope
    const clickOutside = resolveSelectionForObjectClick(doc, "t-loose", "g-outer");
    expect(clickOutside.exitedScope).toBe(true);
    expect(clickOutside.ids).toEqual(["t-loose"]);
  });

  it("computes group scope membership, bounding box, and marquee selection within scope", () => {
    const doc = makeNestedGroupDoc();
    const looseObj = doc.objects[0];
    const innerObj = doc.objects[2];
    expect(looseObj).toBeDefined();
    expect(innerObj).toBeDefined();
    if (looseObj && innerObj) {
      expect(isObjectInEditingScope(doc, looseObj, "g-outer")).toBe(false);
      expect(isObjectInEditingScope(doc, innerObj, "g-outer")).toBe(true);
    }

    const bounds = getGroupBoundingBoxMm(doc, "g-inner");
    expect(bounds).toEqual({ xMm: 36, yMm: 4, widthMm: 28, heightMm: 6 });

    // Marquee inside g-outer ignores t-loose outside g-outer
    const marqueeIds = expandMarqueeSelectionInScope(
      doc,
      { xMm: 0, yMm: 0, widthMm: 40, heightMm: 20 },
      "g-outer",
    );
    expect(marqueeIds).toEqual(["t-outer"]);
  });
});
