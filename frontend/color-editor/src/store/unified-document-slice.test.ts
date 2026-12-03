import { describe, expect, it } from "vitest";
import {
  createDefaultDocument,
  createDefaultTextObject,
  createDefaultUnifiedDocument,
  serializeDocument,
  UNIFIED_MAX_OBJECT_COUNT,
  validateUnifiedDocument,
} from "../model/index.ts";
import { createUnifiedObject } from "./unified-document-slice.ts";
import { resolveEffectiveDocumentLayout } from "./unified-effective-layout.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedCanvas,
  selectUnifiedDocument,
  selectUnifiedGroups,
  selectUnifiedObjectById,
  selectUnifiedObjects,
  selectUnifiedTableById,
} from "./unified-store.ts";

describe("unified document slice, object factory, tables, clipboard, and migration", () => {
  it("creates all 9 unified object types fitted to normal and narrow canvases with unique IDs", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 60, heightMm: 24 }),
    );
    expect(store.getState().createAndAddObject("text", { content: "Title" }).ok).toBe(true);
    expect(store.getState().createAndAddObject("datetime").ok).toBe(true);
    expect(store.getState().createAndAddObject("barcode", { symbology: "CODE_128" }).ok).toBe(true);
    expect(store.getState().createAndAddObject("barcode", { symbology: "QR_CODE" }).ok).toBe(true);
    expect(
      store.getState().createAndAddObject("image", {
        asset_id: "asset_photo_1",
        natural_width: 800,
        natural_height: 400,
      }).ok,
    ).toBe(true);
    expect(
      store.getState().createAndAddObject("shape", { shape_kind: "polygon", sides: 6 }).ok,
    ).toBe(true);
    expect(store.getState().createAndAddObject("line", { end_cap: "arrow_filled" }).ok).toBe(true);
    expect(store.getState().createAndAddObject("symbol").ok).toBe(true);
    expect(store.getState().createAndAddObject("sticker").ok).toBe(true);
    expect(store.getState().createAndAddObject("frame").ok).toBe(true);

    const doc = selectUnifiedDocument(store.getState());
    expect(doc.objects).toHaveLength(10);
    expect(new Set(doc.objects.map((o) => o.id)).size).toBe(10);
    expect(validateUnifiedDocument(doc).valid).toBe(true);

    // Narrow 6 mm tape fits objects inside margins without overflowing
    const narrowDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 20,
      heightMm: 6,
      marginPreset: "none",
    });
    const narrowText = createUnifiedObject("text", narrowDoc, { content: "A1" });
    expect(narrowText.height_mm).toBeLessThanOrEqual(6);
    expect(narrowText.width_mm).toBeLessThanOrEqual(20);
    const narrowQr = createUnifiedObject("barcode", narrowDoc, { symbology: "QR_CODE" });
    expect(narrowQr.width_mm).toBeCloseTo(narrowQr.height_mm, 3);
    expect(narrowQr.height_mm).toBeLessThanOrEqual(6);
  });

  it("supports text/barcode link sync, rigid alignment/distribution, equalize, rotate, and forbids barcode flip", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", {
      id: "t1",
      content: "SN-001",
      x_mm: 4,
      y_mm: 4,
      width_mm: 10,
      height_mm: 6,
      text_box_mode: "fixed_frame",
      fix_frame_size: true,
    });
    store.getState().createAndAddObject("barcode", {
      id: "b1",
      content: "OLD",
      x_mm: 20,
      y_mm: 10,
      width_mm: 10,
      height_mm: 6,
    });
    store
      .getState()
      .createAndAddObject("shape", { id: "s1", x_mm: 46, y_mm: 6, width_mm: 10, height_mm: 6 });

    // Link text and barcode -> barcode syncs immediately and on future updates
    const linkRes = store.getState().linkObjects(["t1", "b1"]);
    expect(linkRes.ok).toBe(true);
    const bLinked = selectUnifiedObjectById("b1")(store.getState());
    expect(bLinked?.type === "barcode" && bLinked.content).toBe("SN-001");

    expect(store.getState().updateObject("t1", { content: "SN-999" }).ok).toBe(true);
    const bUpdated = selectUnifiedObjectById("b1")(store.getState());
    expect(bUpdated?.type === "barcode" && bUpdated.content).toBe("SN-999");

    // Unlink clears both since fewer than 2 remain
    expect(store.getState().unlinkObjects(["t1"]).ok).toBe(true);
    expect(selectUnifiedObjectById("b1")(store.getState())?.link_id).toBeNull();

    // Align and distribute
    expect(store.getState().alignObjects(["t1", "b1", "s1"], "top", "selection").ok).toBe(true);
    expect(selectUnifiedObjectById("b1")(store.getState())?.y_mm).toBe(4);
    expect(store.getState().distributeObjects(["t1", "b1", "s1"], "horizontal").ok).toBe(true);
    expect(selectUnifiedObjectById("b1")(store.getState())?.x_mm).toBeCloseTo(25, 4);

    // Equalize size & rotate
    store.getState().updateObject("s1", { width_mm: 18, height_mm: 12 });
    expect(store.getState().equalizeObjectSizes(["t1", "s1"], "both").ok).toBe(true);
    expect(selectUnifiedObjectById("s1")(store.getState())?.width_mm).toBe(10);
    expect(store.getState().rotateObjects(["s1"], 270).ok).toBe(true);
    expect(selectUnifiedObjectById("s1")(store.getState())?.rotation_deg).toBe(-90);

    // Flip works on shape, rejected on barcode
    expect(store.getState().flipObjects(["s1"], "x").ok).toBe(true);
    expect(selectUnifiedObjectById("s1")(store.getState())?.flip_x).toBe(true);
    const flipBc = store.getState().flipObjects(["b1"], "x");
    expect(flipBc.ok).toBe(false);
    if (!flipBc.ok) expect(flipBc.code).toBe("BARCODE_FLIP_UNSUPPORTED");
  });

  it("supports full table lifecycle: add, cell edits, merge/split, grid resize, borders, lock, and remove", () => {
    const store = createUnifiedEditorStore();
    const added = store.getState().addTable({ id: "t_main", rows: 2, columns: 3 });
    expect(added.ok).toBe(true);
    expect(selectUnifiedTableById("t_main")(store.getState())?.cells).toHaveLength(6);

    // Edit cell text and barcode content
    expect(
      store.getState().updateTableCell("t_main", { row: 0, col: 0 }, { text: "Port" }).ok,
    ).toBe(true);
    expect(
      store.getState().updateTableCell("t_main", { row: 0, col: 1 }, { text: "A-01" }).ok,
    ).toBe(true);

    // Merge rectangular region (0,0)+(0,1), reject non-rectangular merge
    const merged = store.getState().mergeTableCells("t_main", [
      { row: 0, col: 0 },
      { row: 0, col: 1 },
    ]);
    expect(merged.ok).toBe(true);
    if (merged.ok) {
      expect(merged.value.colspan).toBe(2);
      expect(merged.value.text).toBe("Port\nA-01");
    }

    const badMerge = store.getState().mergeTableCells("t_main", [
      { row: 0, col: 0 },
      { row: 1, col: 2 },
    ]);
    expect(badMerge.ok).toBe(false);
    if (!badMerge.ok) expect(badMerge.code).toBe("TABLE_CELL_INVALID_MERGE");

    // Split merged cell restores 6 cells with text in top-left
    expect(store.getState().splitTableCells("t_main", [{ row: 0, col: 0 }]).ok).toBe(true);
    expect(selectUnifiedTableById("t_main")(store.getState())?.cells).toHaveLength(6);

    // Border region & preset updates
    expect(
      store.getState().updateTableBorders("t_main", "outer", { style: "dash", width_mm: 0.4 }).ok,
    ).toBe(true);
    expect(store.getState().applyTableBorderPreset("t_main", "horizontal_only").ok).toBe(true);
    expect(selectUnifiedTableById("t_main")(store.getState())?.borders?.outer?.style).toBe("none");
    expect(selectUnifiedTableById("t_main")(store.getState())?.borders?.inner_h?.style).toBe(
      "solid",
    );
    expect(selectUnifiedTableById("t_main")(store.getState())?.borders?.inner_v?.style).toBe(
      "none",
    );

    // Grid resize with lock_cell_size scales dimensions proportionally
    const beforeW = selectUnifiedTableById("t_main")(store.getState())?.width_mm ?? 0;
    expect(store.getState().updateTable("t_main", { lock_cell_size: true }).ok).toBe(true);
    expect(store.getState().resizeTableGrid("t_main", 2, 6).ok).toBe(true);
    expect(selectUnifiedTableById("t_main")(store.getState())?.width_mm).toBeCloseTo(
      beforeW * 2,
      3,
    );

    // Lock table prevents removal until unlocked
    expect(store.getState().setTableLocked("t_main", true).ok).toBe(true);
    expect(store.getState().removeTable("t_main").ok).toBe(false);
    expect(store.getState().setTableLocked("t_main", false).ok).toBe(true);
    expect(store.getState().removeTable("t_main").ok).toBe(true);
    expect(selectUnifiedObjects(store.getState())).toHaveLength(0);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("copies, cuts, pastes, and duplicates groups & tables with remapped IDs and cleared links", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "a", content: "A", x_mm: 5, y_mm: 5 });
    store.getState().createAndAddObject("text", { id: "b", content: "B", x_mm: 15, y_mm: 5 });
    store.getState().linkObjects(["a", "b"]);
    store.getState().createGroup(["a", "b"], { id: "g1", name: "组 1" });

    expect(store.getState().pasteObjects().ok).toBe(false);
    expect(store.getState().copyObjects(["g1"]).ok).toBe(true);
    const pasted = store.getState().pasteObjects({ dx: 3, dy: 4 });
    expect(pasted.ok).toBe(true);
    if (pasted.ok) {
      expect(pasted.value).toHaveLength(2);
      expect(pasted.value.every((o) => o.link_id === null)).toBe(true);
      expect(pasted.value[0]?.parent_id).not.toBe("g1");
      expect(pasted.value[0]?.parent_id).not.toBeNull();
      expect(pasted.value[0]?.x_mm).toBeCloseTo(8, 5);
    }
    expect(selectUnifiedGroups(store.getState())).toHaveLength(2);

    // Cut removes original group and puts it on clipboard
    expect(store.getState().cutObjects(["g1"]).ok).toBe(true);
    expect(selectUnifiedGroups(store.getState())).toHaveLength(1);
    expect(
      store.getState().duplicateObjects(selectUnifiedObjects(store.getState()).map((o) => o.id)).ok,
    ).toBe(true);

    // Table copy/paste clones table_group with fresh ID and offset, and rigid align syncs table bounds
    expect(
      store.getState().addTable({
        id: "tbl_cp",
        rows: 1,
        columns: 2,
        x_mm: 5,
        y_mm: 5,
        width_mm: 20,
        height_mm: 8,
      }).ok,
    ).toBe(true);
    expect(store.getState().copyObjects(["tbl_cp"]).ok).toBe(true);
    const pastedTbl = store.getState().pasteObjects({ dx: 4, dy: 3 });
    expect(pastedTbl.ok).toBe(true);
    expect(selectUnifiedDocument(store.getState()).table_groups).toHaveLength(2);
    const clonedTable = selectUnifiedDocument(store.getState()).table_groups.find(
      (t) => t.id !== "tbl_cp",
    );
    expect(clonedTable?.x_mm).toBeCloseTo(9, 4);
    expect(clonedTable?.y_mm).toBeCloseTo(8, 4);

    const origTblObjIds = selectUnifiedObjects(store.getState())
      .filter((o) => o.table_group === "tbl_cp")
      .map((o) => o.id);
    expect(store.getState().alignObjects(origTblObjIds, "left", "canvas").ok).toBe(true);
    expect(selectUnifiedTableById("tbl_cp")(store.getState())?.x_mm).toBeCloseTo(0, 4);

    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("updates canvas orientation/auto-length, guides, enforces max objects, and auto-migrates v1/v2 on load", () => {
    const store = createUnifiedEditorStore();
    // Flipping orientation swaps width/height and rotates asymmetric margins cleanly
    expect(
      store.getState().updateCanvas({ margins_mm: { top: 2, right: 10, bottom: 2, left: 10 } }).ok,
    ).toBe(true);
    expect(store.getState().updateCanvas({ orientation: "portrait" }).ok).toBe(true);
    expect(selectUnifiedCanvas(store.getState()).width_mm).toBe(24);
    expect(selectUnifiedCanvas(store.getState()).height_mm).toBe(60);

    // Auto length expands effective portrait height without mutating stored canvas length (Should-Fix #2)
    expect(store.getState().updateCanvas({ length_mode: "auto" }).ok).toBe(true);
    store.getState().createAndAddObject("shape", { id: "s_auto", y_mm: 50, height_mm: 20 });
    expect(selectUnifiedCanvas(store.getState()).height_mm).toBe(60);
    const effAuto = resolveEffectiveDocumentLayout(store.getState().document);
    expect(effAuto.effectiveDocument.canvas.height_mm).toBeGreaterThanOrEqual(80);

    // Guides CRUD & document settings
    const g = store.getState().addGuide("x", 10);
    expect(g.ok).toBe(true);
    if (g.ok) {
      expect(store.getState().updateGuide(g.value.id, 12).ok).toBe(true);
      expect(store.getState().removeGuide(g.value.id).ok).toBe(true);
    }
    expect(store.getState().setGuidesLocked(true).ok).toBe(true);
    expect(store.getState().setMirrorOutput(true).ok).toBe(true);
    expect(store.getState().updateSequence({ enabled: true, start: 10 }).ok).toBe(true);
    expect(store.getState().updateImageSettings({ algorithm: "floyd_steinberg" }).ok).toBe(true);

    // Auto-migrate legacy v1 monochrome JSON
    const v1Json = JSON.stringify({
      schema_version: 1,
      width_mm: 50,
      height_mm: 18,
      dpi: 360,
      orientation: "landscape",
      length_mode: "fixed",
      margins_mm: { top: 1, right: 1, bottom: 1, left: 1 },
      margin_uniform: true,
      objects: [
        {
          id: "v1_t",
          type: "text",
          text: "Legacy",
          x_mm: 2,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          rotation: 0,
        },
      ],
    });
    expect(store.getState().loadDocument(v1Json).ok).toBe(true);
    expect(selectUnifiedDocument(store.getState()).schema_version).toBe(3);
    expect(selectUnifiedDocument(store.getState()).color_mode).toBe("monochrome");

    // Auto-migrate legacy v2 color JSON
    const v2Doc = createDefaultDocument({ colorMode: "full_color", widthMm: 25, lengthMm: 70 });
    v2Doc.objects.push(createDefaultTextObject("v2_t", { content: "Color" }));
    expect(store.getState().loadDocument(serializeDocument(v2Doc)).ok).toBe(true);
    expect(selectUnifiedDocument(store.getState()).schema_version).toBe(3);
    expect(selectUnifiedDocument(store.getState()).color_mode).toBe("full_color");
    expect(selectUnifiedCanvas(store.getState()).width_mm).toBe(70);

    // Reject broken JSON & enforce max object limit (200)
    const badJson = store.getState().loadDocument("{broken");
    expect(badJson.ok).toBe(false);
    if (!badJson.ok) expect(badJson.code).toBe("JSON_SYNTAX_ERROR");

    const fullDoc = createDefaultUnifiedDocument();
    for (let i = 0; i < UNIFIED_MAX_OBJECT_COUNT; i++) {
      fullDoc.objects.push(
        createUnifiedObject("shape", fullDoc, { id: `obj_${String(i)}` }, { stagger: false }),
      );
    }
    expect(store.getState().loadDocument(fullDoc).ok).toBe(true);
    const overflow = store.getState().createAndAddObject("shape", { id: "obj_overflow" });
    expect(overflow.ok).toBe(false);
    if (!overflow.ok) expect(overflow.code).toBe("OBJECTS_COUNT_EXCEEDED");
  });

  it("separates position lock (locked) and content lock (edit_locked) for editing, linking, sync, and content updates (P-06)", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", {
      id: "t_pos",
      content: "Origin",
      locked: true,
      edit_locked: false,
      x_mm: 2,
      y_mm: 2,
    });
    store.getState().createAndAddObject("barcode", {
      id: "b_pos",
      content: "OldBC",
      locked: true,
      edit_locked: false,
      x_mm: 22,
      y_mm: 2,
    });
    store.getState().createAndAddObject("text", {
      id: "t_content_locked",
      content: "Frozen",
      locked: false,
      edit_locked: true,
      x_mm: 2,
      y_mm: 12,
    });

    // setEditingTextId checks only edit_locked (allows position-locked, blocks edit_locked)
    store.getState().setEditingTextId("t_pos");
    expect(store.getState().editingTextId).toBe("t_pos");
    store.getState().setEditingTextId(null);
    store.getState().setEditingTextId("t_content_locked");
    expect(store.getState().editingTextId).toBeNull();

    // linkObjects works across position-locked objects and syncs content only to !edit_locked members
    const linkRes = store.getState().linkObjects(["t_pos", "b_pos", "t_content_locked"]);
    expect(linkRes.ok).toBe(true);
    expect(selectUnifiedObjectById("b_pos")(store.getState())).toMatchObject({ content: "Origin" });
    expect(selectUnifiedObjectById("t_content_locked")(store.getState())).toMatchObject({
      content: "Frozen",
    });

    // Linked content sync updates position-locked peer (!edit_locked) and skips edit_locked peer
    expect(
      store.getState().updateObject("t_pos", { content: "Synced" }, { allowLocked: true }).ok,
    ).toBe(true);
    expect(selectUnifiedObjectById("b_pos")(store.getState())).toMatchObject({ content: "Synced" });
    expect(selectUnifiedObjectById("t_content_locked")(store.getState())).toMatchObject({
      content: "Frozen",
    });

    // Direct content update on edit_locked object fails with OBJECT_LOCKED even when position is unlocked,
    // while position/transform update on edit_locked object still succeeds.
    const blockedContent = store.getState().updateObject("t_content_locked", { content: "Hack" });
    expect(blockedContent.ok).toBe(false);
    if (!blockedContent.ok) expect(blockedContent.code).toBe("OBJECT_LOCKED");
    expect(store.getState().updateObject("t_content_locked", { x_mm: 8 }).ok).toBe(true);
    expect(selectUnifiedObjectById("t_content_locked")(store.getState())?.x_mm).toBe(8);
  });
});
