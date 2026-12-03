import { describe, expect, it } from "vitest";
import {
  checkContiguousZBands,
  createDefaultUnifiedDocument,
  getGroupDepth,
  UNIFIED_MAX_GROUP_DEPTH,
  UNIFIED_MAX_OBJECT_COUNT,
  type UnifiedColorMode,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableGroup,
  validateUnifiedDocument,
} from "../model/index.ts";
import { createUnifiedObject, createUnifiedTable } from "./unified-document-slice.ts";
import { serializeUnifiedDocument } from "./unified-history.ts";
import type { UnifiedSnippetPayload } from "./unified-snippet-insert.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedDocument,
  selectUnifiedGroups,
  selectUnifiedHistoryDepth,
  selectUnifiedObjects,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedTableId,
  selectUnifiedTableGroups,
} from "./unified-store.ts";

function buildNestedGroupAndTablePayload(): UnifiedSnippetPayload {
  const srcStore = createUnifiedEditorStore(
    createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 80, heightMm: 40 }),
  );
  srcStore.getState().createAndAddObject("text", {
    id: "src_t1",
    name: "Header",
    content: "Rack A",
    x_mm: 2,
    y_mm: 2,
    color: "#0F6CBD",
    opacity: 0.7,
    color_deco: {
      style: "shadow_outline",
      stroke_color: "#D62828",
      stroke_width_mm: 0.4,
      shadow_color: "#283593",
      shadow_opacity: 0.5,
      shadow_blur_mm: 1,
      shadow_offset_x_mm: 0.5,
      shadow_offset_y_mm: 0.5,
    },
  });
  srcStore.getState().createAndAddObject("barcode", {
    id: "src_bc1",
    content: "900123",
    color: "#1E8449",
    x_mm: 2,
    y_mm: 10,
  });
  srcStore.getState().createAndAddObject("shape", {
    id: "src_sh1",
    fill_color: "#F1C40F",
    stroke_color: "#6C3483",
    opacity: 0.8,
    x_mm: 24,
    y_mm: 2,
  });
  srcStore.getState().createAndAddObject("sticker", {
    id: "src_stk1",
    sticker_id: "symbols-heart",
    palette_overrides: { primary: "#0F6CBD", accent: "#E67E22" },
    x_mm: 36,
    y_mm: 2,
  });
  srcStore.getState().createAndAddObject("image", {
    id: "src_img1",
    asset_id: "asset_snip_photo",
    natural_width: 200,
    natural_height: 100,
    filter: { preset: "vivid", brightness: 15, contrast: 10, saturation: 20 },
    x_mm: 48,
    y_mm: 2,
  });

  srcStore.getState().createGroup(["src_t1", "src_bc1"], { id: "src_g_inner", name: "Inner" });
  srcStore.getState().createGroup(["src_g_inner", "src_sh1", "src_stk1", "src_img1"], {
    id: "src_g_outer",
    name: "Outer",
  });

  srcStore.getState().addTable({
    id: "src_tbl1",
    name: "Spec Table",
    rows: 2,
    columns: 2,
    x_mm: 2,
    y_mm: 22,
    width_mm: 32,
    height_mm: 12,
    line_color: "#0F6CBD",
  });
  srcStore.getState().updateTableCell("src_tbl1", { row: 0, col: 0 }, { text: "Port" });
  srcStore.getState().updateTableCell("src_tbl1", { row: 0, col: 1 }, { text: "A01" });
  srcStore.getState().mergeTableCells("src_tbl1", [
    { row: 1, col: 0 },
    { row: 1, col: 1 },
  ]);

  const doc = srcStore.getState().document;
  return {
    groups: doc.groups,
    objects: doc.objects,
    tableGroups: doc.table_groups,
  };
}

function makeNestedDepthGroupsPayload(depth: number): UnifiedSnippetPayload {
  const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
  const groups: UnifiedGroupNode[] = [];
  for (let i = 1; i <= depth; i += 1) {
    groups.push({
      id: `deep_g_${String(i)}`,
      name: `Depth ${String(i)}`,
      parent_id: i === 1 ? null : `deep_g_${String(i - 1)}`,
      collapsed: false,
      visible: true,
      locked: false,
    });
  }
  const leaf = createUnifiedObject(
    "text",
    doc,
    { id: "deep_leaf", content: "Leaf", parent_id: `deep_g_${String(depth)}` },
    { stagger: false },
  );
  return { groups, objects: [leaf], tableGroups: [] };
}

describe("unified store atomic insertSnippet", () => {
  it("inserts nested groups and tables with fresh IDs, preserves structure & z-order, selects top-level items, and restores completely in 1 undo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 90, heightMm: 50 }),
    );
    // Existing items using the exact same IDs as the snippet to verify collision-free regeneration.
    store.getState().createAndAddObject("text", { id: "src_t1", content: "Existing" });
    store.getState().createGroup(["src_t1"], { id: "src_g_outer", name: "Existing Group" });
    store.getState().addTable({ id: "src_tbl1", rows: 1, columns: 2 });
    store.getState().selectObject("src_t1");

    const beforeJson = serializeUnifiedDocument(selectUnifiedDocument(store.getState()));
    const beforeHistory = selectUnifiedHistoryDepth(store.getState()).past;

    const payload = buildNestedGroupAndTablePayload();
    const res = store.getState().insertSnippet(payload, { offsetMm: { dx: 4, dy: 2 } });
    expect(res.ok).toBe(true);
    if (!res.ok) return;

    const doc = selectUnifiedDocument(store.getState());
    expect(validateUnifiedDocument(doc).valid).toBe(true);
    expect(checkContiguousZBands(doc)).toEqual([]);

    // 1 single undo step recorded
    expect(selectUnifiedHistoryDepth(store.getState()).past).toBe(beforeHistory + 1);

    // All inserted IDs are freshly generated and distinct from payload & existing IDs
    const oldGroupIds = new Set((payload.groups ?? []).map((g) => g.id));
    const oldTableIds = new Set((payload.tableGroups ?? []).map((t) => t.id));
    const oldObjIds = new Set(payload.objects.map((o) => o.id));
    for (const g of res.value.groups) expect(oldGroupIds.has(g.id)).toBe(false);
    for (const t of res.value.tableGroups) expect(oldTableIds.has(t.id)).toBe(false);
    for (const o of res.value.objects) expect(oldObjIds.has(o.id)).toBe(false);

    // Nested group relationship intact (Outer -> Inner -> [text, barcode])
    expect(res.value.groups).toHaveLength(2);
    const outer = res.value.groups.find((g) => g.name === "Outer");
    const inner = res.value.groups.find((g) => g.name === "Inner");
    expect(outer?.parent_id).toBeNull();
    expect(inner?.parent_id).toBe(outer?.id);

    const innerMembers = doc.objects.filter((o) => o.parent_id === inner?.id);
    expect(innerMembers.map((o) => o.type)).toEqual(["text", "barcode"]);

    // Table structure, merged cell, and object table_group / table_cell references intact
    expect(res.value.tableGroups).toHaveLength(1);
    const newTable = res.value.tableGroups[0];
    expect(newTable?.rows).toBe(2);
    expect(newTable?.columns).toBe(2);
    expect(newTable?.cells).toHaveLength(3); // (0,0), (0,1), and merged (1,0 colspan 2)
    expect(newTable?.cells.find((c) => c.row === 1 && c.col === 0)?.colspan).toBe(2);
    const newTableObjs = doc.objects.filter((o) => o.table_group === newTable?.id);
    expect(newTableObjs.length).toBeGreaterThanOrEqual(5); // 3 cell rects + 2 text cells
    expect(newTableObjs.every((o) => o.table_cell !== undefined && o.table_cell !== null)).toBe(
      true,
    );

    // Top-level selection covers the inserted top-level group & table
    expect(res.value.topLevelGroupIds).toEqual([outer?.id]);
    expect(res.value.topLevelTableIds).toEqual([newTable?.id]);
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual([outer?.id]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(res.value.objects.map((o) => o.id));
    expect(selectUnifiedSelectedTableId(store.getState())).toBeNull();

    // Single undo completely restores document to exact prior state
    expect(store.getState().undo().ok).toBe(true);
    expect(serializeUnifiedDocument(selectUnifiedDocument(store.getState()))).toBe(beforeJson);
    expect(selectUnifiedGroups(store.getState())).toHaveLength(1);
    expect(selectUnifiedTableGroups(store.getState())).toHaveLength(1);

    // Single redo restores the entire snippet structure again
    expect(store.getState().redo().ok).toBe(true);
    expect(selectUnifiedGroups(store.getState())).toHaveLength(3);
    expect(selectUnifiedTableGroups(store.getState())).toHaveLength(2);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("selects a single top-level table as selectedTableId when the snippet is a standalone table", () => {
    const store = createUnifiedEditorStore();
    const { table, objects } = createUnifiedTable(store.getState().document, {
      id: "snip_tbl",
      rows: 2,
      columns: 2,
    });
    const res = store.getState().insertSnippet({ groups: [], objects, tableGroups: [table] });
    expect(res.ok).toBe(true);
    if (!res.ok) return;

    const insertedTableId = res.value.tableGroups[0]?.id ?? null;
    expect(insertedTableId).not.toBeNull();
    expect(selectUnifiedSelectedTableId(store.getState())).toBe(insertedTableId);
    expect(selectUnifiedSelectedGroupIds(store.getState())).toEqual([]);
    expect(selectUnifiedSelectedIds(store.getState())).toEqual(res.value.objects.map((o) => o.id));
  });

  it("legalizes snippet colours, opacity, text deco, barcode, image filters, stickers, and tables across all 3 colour modes", () => {
    const payload = buildNestedGroupAndTablePayload();
    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

    for (const mode of modes) {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({ colorMode: mode, widthMm: 90, heightMm: 50 }),
      );
      const res = store.getState().insertSnippet(payload);
      expect(res.ok, `insertSnippet must succeed in ${mode}`).toBe(true);
      if (!res.ok) continue;

      const doc = selectUnifiedDocument(store.getState());
      const validation = validateUnifiedDocument(doc);
      expect(validation.valid, `${mode} issues: ${JSON.stringify(validation.issues)}`).toBe(true);

      if (mode === "monochrome") {
        for (const obj of doc.objects) {
          expect(obj.opacity).toBe(1);
          if (obj.type === "text") {
            expect(obj.color_deco.style).toBe("none");
          } else if (obj.type === "barcode") {
            expect(obj.color).toBe("#000000");
          } else if (obj.type === "sticker") {
            expect(Object.keys(obj.palette_overrides).length).toBeGreaterThanOrEqual(1);
          } else if (obj.type === "image") {
            expect(obj.filter.preset).toBe("none");
          }
        }
      } else if (mode === "bicolor_black_red") {
        for (const obj of doc.objects) {
          expect(obj.opacity).toBe(1);
          if (obj.type === "text") {
            expect(["none", "outline"]).toContain(obj.color_deco.style);
          } else if (obj.type === "barcode") {
            expect(obj.color).toBe("#000000");
          }
        }
      }
    }
  });

  it("fails atomically with GROUP_MAX_DEPTH_EXCEEDED without mutating document or history when exceeding max group depth", () => {
    // 1. Snippet itself exceeds max depth (9 > 8) at root
    const storeRoot = createUnifiedEditorStore();
    storeRoot.getState().createAndAddObject("text", { id: "keep_me", content: "Keep" });
    const snapshotRoot = serializeUnifiedDocument(selectUnifiedDocument(storeRoot.getState()));
    const revRoot = storeRoot.getState().revision;
    const histRoot = selectUnifiedHistoryDepth(storeRoot.getState()).past;

    const tooDeepRoot = makeNestedDepthGroupsPayload(UNIFIED_MAX_GROUP_DEPTH + 1);
    const resRoot = storeRoot.getState().insertSnippet(tooDeepRoot);
    expect(resRoot.ok).toBe(false);
    if (!resRoot.ok) expect(resRoot.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");
    expect(serializeUnifiedDocument(selectUnifiedDocument(storeRoot.getState()))).toBe(
      snapshotRoot,
    );
    expect(storeRoot.getState().revision).toBe(revRoot);
    expect(selectUnifiedHistoryDepth(storeRoot.getState()).past).toBe(histRoot);

    // 2. Existing 6-deep group + 3-deep snippet inserted into it => 9 > 8 fails atomically
    const storeNested = createUnifiedEditorStore();
    const sixDeep = makeNestedDepthGroupsPayload(6);
    const seedRes = storeNested.getState().insertSnippet(sixDeep);
    expect(seedRes.ok).toBe(true);
    if (!seedRes.ok) return;

    const deepestExistingGroup = seedRes.value.groups.find(
      (g) => getGroupDepth(selectUnifiedGroups(storeNested.getState()), g.id) === 6,
    );
    expect(deepestExistingGroup).toBeDefined();
    if (!deepestExistingGroup) return;

    // 2-deep snippet fits (6 + 2 = 8 <= 8)
    const twoDeep = makeNestedDepthGroupsPayload(2);
    const fitRes = storeNested
      .getState()
      .insertSnippet(twoDeep, { parentId: deepestExistingGroup.id });
    expect(fitRes.ok).toBe(true);
    expect(validateUnifiedDocument(selectUnifiedDocument(storeNested.getState())).valid).toBe(true);

    // 3-deep snippet overflows (6 + 3 = 9 > 8) and leaves document completely untouched
    const beforeOverflow = serializeUnifiedDocument(selectUnifiedDocument(storeNested.getState()));
    const revBeforeOverflow = storeNested.getState().revision;
    const histBeforeOverflow = selectUnifiedHistoryDepth(storeNested.getState()).past;

    const threeDeep = makeNestedDepthGroupsPayload(3);
    const overflowRes = storeNested
      .getState()
      .insertSnippet(threeDeep, { parentId: deepestExistingGroup.id });
    expect(overflowRes.ok).toBe(false);
    if (!overflowRes.ok) expect(overflowRes.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");
    expect(serializeUnifiedDocument(selectUnifiedDocument(storeNested.getState()))).toBe(
      beforeOverflow,
    );
    expect(storeNested.getState().revision).toBe(revBeforeOverflow);
    expect(selectUnifiedHistoryDepth(storeNested.getState()).past).toBe(histBeforeOverflow);
  });

  it("keeps document unchanged on empty snippet, cyclic groups, object limit overflow, or invalid payload, and preserves sibling z-order when inserting into a group", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "g_member", content: "InGroup" });
    store.getState().createGroup(["g_member"], { id: "g_host", name: "Host" });
    store.getState().createAndAddObject("shape", { id: "above_host" });

    const snap = serializeUnifiedDocument(selectUnifiedDocument(store.getState()));

    // Empty snippet
    const emptyRes = store.getState().insertSnippet({ objects: [], groups: [], tableGroups: [] });
    expect(emptyRes.ok).toBe(false);
    if (!emptyRes.ok) expect(emptyRes.code).toBe("SNIPPET_EMPTY");

    // Cyclic groups
    const sampleObj = createUnifiedObject("text", store.getState().document, {
      id: "cyc_obj",
      parent_id: "cyc_a",
    });
    const cyclicRes = store.getState().insertSnippet({
      groups: [
        {
          id: "cyc_a",
          name: "A",
          parent_id: "cyc_b",
          collapsed: false,
          visible: true,
          locked: false,
        },
        {
          id: "cyc_b",
          name: "B",
          parent_id: "cyc_a",
          collapsed: false,
          visible: true,
          locked: false,
        },
      ],
      objects: [sampleObj],
      tableGroups: [],
    });
    expect(cyclicRes.ok).toBe(false);
    if (!cyclicRes.ok) expect(cyclicRes.code).toBe("GROUP_CYCLE_DETECTED");

    // Invalid object geometry rejected by validateUnifiedDocument
    const badObj: UnifiedObject = {
      ...createUnifiedObject("shape", store.getState().document, { id: "bad_shape" }),
      width_mm: -5,
    };
    const badRes = store.getState().insertSnippet({ objects: [badObj] });
    expect(badRes.ok).toBe(false);
    expect(serializeUnifiedDocument(selectUnifiedDocument(store.getState()))).toBe(snap);

    // Inserting into g_host keeps above_host at the top (doesn't hoist g_host above siblings)
    const childObj = createUnifiedObject("text", store.getState().document, {
      id: "new_child",
      content: "Child",
    });
    const inGroupRes = store
      .getState()
      .insertSnippet({ objects: [childObj] }, { parentId: "g_host" });
    expect(inGroupRes.ok).toBe(true);
    const objs = selectUnifiedObjects(store.getState());
    expect(objs[objs.length - 1]?.id).toBe("above_host");
    expect(checkContiguousZBands(selectUnifiedDocument(store.getState()))).toEqual([]);

    // Exceeding UNIFIED_MAX_OBJECT_COUNT fails atomically
    const hugeList: UnifiedObject[] = [];
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i += 1) {
      hugeList.push(
        createUnifiedObject(
          "shape",
          store.getState().document,
          { id: `bulk_${String(i)}` },
          { stagger: false },
        ),
      );
    }
    const beforeOverflow = serializeUnifiedDocument(selectUnifiedDocument(store.getState()));
    const tooMany = store.getState().insertSnippet({ objects: hugeList });
    expect(tooMany.ok).toBe(false);
    if (!tooMany.ok) expect(tooMany.code).toBe("OBJECTS_COUNT_EXCEEDED");
    expect(serializeUnifiedDocument(selectUnifiedDocument(store.getState()))).toBe(beforeOverflow);

    // Invalid table reference fails atomically
    const danglingTableObj = createUnifiedObject("shape", store.getState().document, {
      id: "orphan_cell",
      table_group: "missing_tbl",
    });
    const badTbl: UnifiedTableGroup[] = [];
    const danglingRes = store
      .getState()
      .insertSnippet({ objects: [danglingTableObj], tableGroups: badTbl });
    expect(danglingRes.ok).toBe(false);
    if (!danglingRes.ok) expect(danglingRes.code).toBe("TABLE_NOT_FOUND");
    expect(serializeUnifiedDocument(selectUnifiedDocument(store.getState()))).toBe(beforeOverflow);
  });
});
