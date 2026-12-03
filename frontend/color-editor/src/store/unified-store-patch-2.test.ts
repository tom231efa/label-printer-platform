import { describe, expect, it } from "vitest";
import { translateUnifiedStoreError } from "../i18n/unified-p3-5.ts";
import {
  createDefaultUnifiedDocument,
  getGroupDepth,
  UNIFIED_MAX_GROUP_DEPTH,
  type UnifiedBarcodeObject,
  type UnifiedDateTimeObject,
  type UnifiedImageObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../model/index.ts";
import { TABLE_BORDER_PRESETS } from "../shared-mono/editor-table-borders.ts";
import {
  createUnifiedEditorStore,
  selectUnifiedDocument,
  selectUnifiedGroups,
  selectUnifiedObjects,
  selectUnifiedTableById,
} from "./index.ts";

const TINY_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

describe("unified store patch 2 regressions", () => {
  it("aligns all 6 table border presets with monochrome editor, syncs legacy fields, preserves colors, and undoes in 1 step", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red", widthMm: 90, heightMm: 40 }),
    );
    expect(store.getState().addTable({ id: "tbl_p", rows: 2, columns: 2 }).ok).toBe(true);
    expect(
      store.getState().updateTableBorders("tbl_p", "outer", { style: "solid", color: "#D62828" })
        .ok,
    ).toBe(true);
    expect(
      store.getState().updateTableBorders("tbl_p", "inner_h", { style: "solid", color: "#000000" })
        .ok,
    ).toBe(true);
    expect(
      store.getState().updateTableBorders("tbl_p", "inner_v", { style: "solid", color: "#D62828" })
        .ok,
    ).toBe(true);

    for (const preset of TABLE_BORDER_PRESETS) {
      const pastBefore = store.getState().past.length;
      const beforeTable = structuredClone(selectUnifiedTableById("tbl_p")(store.getState()));
      const res = store.getState().applyTableBorderPreset("tbl_p", preset.id);
      expect(res.ok, `preset ${preset.id}`).toBe(true);
      expect(store.getState().past.length).toBe(pastBefore + 1);

      const tbl = selectUnifiedTableById("tbl_p")(store.getState());
      expect(tbl?.borders?.outer?.style).toBe(preset.borders.outer.style);
      expect(tbl?.borders?.outer?.width_mm).toBe(preset.borders.outer.width_mm);
      expect(tbl?.borders?.outer?.color).toBe("#D62828");
      expect(tbl?.borders?.inner_h?.style).toBe(preset.borders.inner_h.style);
      expect(tbl?.borders?.inner_h?.width_mm).toBe(preset.borders.inner_h.width_mm);
      expect(tbl?.borders?.inner_h?.color).toBe("#000000");
      expect(tbl?.borders?.inner_v?.style).toBe(preset.borders.inner_v.style);
      expect(tbl?.borders?.inner_v?.width_mm).toBe(preset.borders.inner_v.width_mm);
      expect(tbl?.borders?.inner_v?.color).toBe("#D62828");

      const rep = [preset.borders.outer, preset.borders.inner_h, preset.borders.inner_v].find(
        (b) => b.style !== "none",
      );
      if (rep) {
        expect(tbl?.line_style).toBe(rep.style);
        expect(tbl?.line_width_mm).toBe(rep.width_mm);
        const cellRects = selectUnifiedObjects(store.getState()).filter(
          (o): o is UnifiedShapeObject =>
            o.type === "shape" && o.shape_kind === "rect" && o.table_group === "tbl_p",
        );
        expect(cellRects.length).toBe(4);
        for (const r of cellRects) {
          expect(r.line_style).toBe(rep.style);
          expect(r.stroke_width_mm).toBe(rep.width_mm);
        }
      }
      expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

      // Single undo restores the prior border state cleanly
      expect(store.getState().undo().ok).toBe(true);
      expect(selectUnifiedTableById("tbl_p")(store.getState())).toEqual(beforeTable);
      expect(store.getState().redo().ok).toBe(true);
    }

    // Legacy removed preset IDs must fail without mutating document or history
    const docSnap = structuredClone(selectUnifiedDocument(store.getState()));
    const pastSnap = store.getState().past.length;
    for (const obsoleteId of ["outer", "inner", "horizontal", "vertical"]) {
      const bad = store.getState().applyTableBorderPreset("tbl_p", obsoleteId);
      expect(bad.ok).toBe(false);
      if (!bad.ok) expect(bad.code).toBe("TABLE_GROUPS_INVALID");
    }
    expect(selectUnifiedDocument(store.getState())).toEqual(docSnap);
    expect(store.getState().past.length).toBe(pastSnap);
  });

  it("projects all 4 table cell kinds (including mm-mode barcode narrow_bar_mm & bar_height_mm) accurately", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 90,
        heightMm: 40,
        dpi: 360,
      }),
    );
    expect(
      store.getState().addTable({
        id: "tbl_4",
        rows: 2,
        columns: 3,
        x_mm: 3,
        y_mm: 3,
        width_mm: 84,
        height_mm: 32,
        font_size_mm: 2.8,
        padding_mm: 0.8,
      }).ok,
    ).toBe(true);

    // 1) Barcode cell in mm mode (1D CODE_128 with narrow_bar_mm, bar_height_mm, omitted bar_height, options)
    expect(
      store.getState().updateTableCell(
        "tbl_4",
        { row: 0, col: 0 },
        {
          kind: "barcode",
          text: "MM-CODE-128",
          barcode: {
            symbology: "CODE_128",
            size_mode: "mm",
            narrow_bar_mm: 0.25,
            bar_height_mm: 7.5,
            include_text: true,
            options: { check_digit: true, charset: "UTF-8" },
          },
        },
      ).ok,
    ).toBe(true);

    // 2) Barcode cell in mm mode (2D QR_CODE with narrow_bar_mm and qr_ec_level)
    expect(
      store.getState().updateTableCell(
        "tbl_4",
        { row: 0, col: 1 },
        {
          kind: "barcode",
          text: "QR-MM",
          barcode: {
            symbology: "QR_CODE",
            size_mode: "mm",
            scale: 3,
            bar_height: 48,
            narrow_bar_mm: 0.35,
            include_text: false,
            options: { qr_ec_level: "Q", qr_version: 3 },
          },
        },
      ).ok,
    ).toBe(true);

    // 3) Image cell (inline + original + crop + flips + transparent_bg)
    expect(
      store.getState().updateTableCell(
        "tbl_4",
        { row: 0, col: 2 },
        {
          kind: "image",
          text: "",
          image: {
            asset_id: null,
            inline_source: TINY_PNG,
            inline_original: TINY_PNG,
            fit: "cover",
            flip_x: true,
            flip_y: false,
            transparent_bg: true,
            crop_rect: { x: 0.1, y: 0.2, w: 0.8, h: 0.7 },
          },
        },
      ).ok,
    ).toBe(true);

    // 4) DateTime cell (all 8 datetime fields)
    expect(
      store.getState().updateTableCell(
        "tbl_4",
        { row: 1, col: 0 },
        {
          kind: "datetime",
          text: "",
          datetime: {
            dt_format: "YYYY/MM/DD HH:mm",
            dt_update_mode: "manual",
            dt_fixed_value: "2026-06-15T09:30:00",
            dt_half_width: false,
            dt_offset: { years: 1, months: 2, weeks: 0, days: 3, hours: 4, minutes: 5 },
            dt_offset_field: "shelf_days",
            dt_offset_field_unit: "days",
            dt_offset_field_sign: -1,
          },
        },
      ).ok,
    ).toBe(true);

    // 5) Text cell (unlocked table still emits text_box_mode='clip' + fix_frame_size=true)
    expect(
      store
        .getState()
        .updateTableCell("tbl_4", { row: 1, col: 1 }, { kind: "text", text: "单元格文本" }).ok,
    ).toBe(true);

    // Rebuild once more via border preset to verify table rebuild preserves every cell field
    expect(store.getState().applyTableBorderPreset("tbl_4", "outer_thick").ok).toBe(true);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    const objs = selectUnifiedObjects(store.getState());
    const findCellObj = <T extends (typeof objs)[number]["type"]>(
      row: number,
      col: number,
      type: T,
    ) =>
      objs.find(
        (o): o is Extract<(typeof objs)[number], { type: T }> =>
          o.table_group === "tbl_4" &&
          o.table_cell?.row === row &&
          o.table_cell?.col === col &&
          o.type === type,
      );

    // Verify 1D mm barcode
    const bc1d = findCellObj(0, 0, "barcode") as UnifiedBarcodeObject;
    expect(bc1d).toBeDefined();
    expect(bc1d.content).toBe("MM-CODE-128");
    expect(bc1d.symbology).toBe("CODE_128");
    expect(bc1d.size_mode).toBe("mm");
    expect(bc1d.scale).toBe(2);
    expect(bc1d.bar_height).toBe(60);
    expect(bc1d.narrow_bar_mm).toBe(0.25);
    expect(bc1d.bar_height_mm).toBe(7.5);
    expect(bc1d.include_text).toBe(true);
    expect(bc1d.options).toEqual({ check_digit: true, charset: "UTF-8" });
    expect(bc1d.flip_x).toBe(false);
    expect(bc1d.flip_y).toBe(false);

    // Verify 2D mm barcode
    const bc2d = findCellObj(0, 1, "barcode") as UnifiedBarcodeObject;
    expect(bc2d.symbology).toBe("QR_CODE");
    expect(bc2d.size_mode).toBe("mm");
    expect(bc2d.scale).toBe(3);
    expect(bc2d.bar_height).toBe(48);
    expect(bc2d.narrow_bar_mm).toBe(0.35);
    expect(bc2d.bar_height_mm).toBeUndefined();
    expect(bc2d.options).toEqual({ qr_ec_level: "Q", qr_version: 3 });

    // Verify image cell
    const imgObj = findCellObj(0, 2, "image") as UnifiedImageObject;
    expect(imgObj.asset_id).toBeNull();
    expect(imgObj.inline_source).toBe(TINY_PNG);
    expect(imgObj.inline_original).toBe(TINY_PNG);
    expect(imgObj.natural_width).toBe(0);
    expect(imgObj.natural_height).toBe(0);
    expect(imgObj.fit).toBe("cover");
    expect(imgObj.flip_x).toBe(true);
    expect(imgObj.flip_y).toBe(false);
    expect(imgObj.transparent_bg).toBe(true);
    expect(imgObj.crop_rect).toEqual({ x: 0.1, y: 0.2, w: 0.8, h: 0.7 });

    // Verify datetime cell
    const dtObj = findCellObj(1, 0, "datetime") as UnifiedDateTimeObject;
    expect(dtObj.dt_format).toBe("YYYY/MM/DD HH:mm");
    expect(dtObj.dt_update_mode).toBe("manual");
    expect(dtObj.dt_fixed_value).toBe("2026-06-15T09:30:00");
    expect(dtObj.dt_half_width).toBe(false);
    expect(dtObj.dt_offset).toEqual({
      years: 1,
      months: 2,
      weeks: 0,
      days: 3,
      hours: 4,
      minutes: 5,
    });
    expect(dtObj.dt_offset_field).toBe("shelf_days");
    expect(dtObj.dt_offset_field_unit).toBe("days");
    expect(dtObj.dt_offset_field_sign).toBe(-1);
    expect(dtObj.font_size_mm).toBe(2.8);
    expect(dtObj.line_height).toBe(1.1);
    expect(dtObj.align).toBe("center");
    expect(dtObj.valign).toBe("middle");
    expect(dtObj.text_box_mode).toBe("fixed_frame");
    expect(dtObj.fix_frame_size).toBe(true);

    // Verify text cell & empty cell (1,2)
    const txtObj = findCellObj(1, 1, "text") as UnifiedTextObject;
    expect(txtObj.content).toBe("单元格文本");
    expect(txtObj.font_size_mm).toBe(2.8);
    expect(txtObj.line_height).toBe(1.1);
    expect(txtObj.align).toBe("center");
    expect(txtObj.valign).toBe("middle");
    expect(txtObj.text_box_mode).toBe("clip");
    expect(txtObj.fix_frame_size).toBe(true);
    expect(findCellObj(1, 2, "text")).toBeUndefined();

    // Verify asset_id image cell sets natural_width/natural_height = 1 and validates cleanly
    expect(
      store.getState().updateTableCell(
        "tbl_4",
        { row: 1, col: 2 },
        {
          kind: "image",
          text: "",
          image: {
            asset_id: "asset_cell_99",
            inline_source: null,
            inline_original: null,
            fit: "stretch",
            flip_x: false,
            flip_y: true,
            transparent_bg: false,
            crop_rect: { x: 0, y: 0, w: 1, h: 1 },
          },
        },
      ).ok,
    ).toBe(true);
    const assetImgObj = selectUnifiedObjects(store.getState()).find(
      (o): o is UnifiedImageObject =>
        o.table_group === "tbl_4" &&
        o.table_cell?.row === 1 &&
        o.table_cell?.col === 2 &&
        o.type === "image",
    );
    expect(assetImgObj?.asset_id).toBe("asset_cell_99");
    expect(assetImgObj?.natural_width).toBe(1);
    expect(assetImgObj?.natural_height).toBe(1);
    expect(assetImgObj?.fit).toBe("stretch");
    expect(assetImgObj?.flip_y).toBe(true);
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);
  });

  it("returns TABLE_SIZE_LOCKED / TABLE_SIZE_OUT_OF_RANGE without throwing when resizing locked tables", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 400, heightMm: 200 }),
    );
    expect(
      store
        .getState()
        .addTable({ id: "tbl_lk", rows: 2, columns: 2, width_mm: 300, height_mm: 100 }).ok,
    ).toBe(true);
    expect(
      store.getState().updateTable("tbl_lk", { lock_table_size: true, lock_cell_size: true }).ok,
    ).toBe(true);

    const docBefore = structuredClone(selectUnifiedDocument(store.getState()));
    const pastBefore = store.getState().past.length;
    const revBefore = store.getState().revision;

    // Both size locks on + changed rows/cols -> TABLE_SIZE_LOCKED, no throw, no state mutation
    const rowRes = store.getState().resizeTableGrid("tbl_lk", 3, 2);
    expect(rowRes.ok).toBe(false);
    if (!rowRes.ok) expect(rowRes.code).toBe("TABLE_SIZE_LOCKED");

    const colRes = store.getState().resizeTableGrid("tbl_lk", 2, 4);
    expect(colRes.ok).toBe(false);
    if (!colRes.ok) expect(colRes.code).toBe("TABLE_SIZE_LOCKED");

    expect(selectUnifiedDocument(store.getState())).toEqual(docBefore);
    expect(store.getState().past.length).toBe(pastBefore);
    expect(store.getState().revision).toBe(revBefore);

    // Unchanged rows & cols still succeeds even when both locks are active
    expect(store.getState().resizeTableGrid("tbl_lk", 2, 2).ok).toBe(true);

    // Only lock_cell_size on -> scaling past 1000mm returns TABLE_SIZE_OUT_OF_RANGE without throwing
    expect(store.getState().updateTable("tbl_lk", { lock_table_size: false }).ok).toBe(true);
    const pastBeforeOor = store.getState().past.length;
    const revBeforeOor = store.getState().revision;
    const docBeforeOor = structuredClone(selectUnifiedDocument(store.getState()));

    const tooWide = store.getState().resizeTableGrid("tbl_lk", 2, 10);
    expect(tooWide.ok).toBe(false);
    if (!tooWide.ok) expect(tooWide.code).toBe("TABLE_SIZE_OUT_OF_RANGE");
    expect(selectUnifiedDocument(store.getState())).toEqual(docBeforeOor);
    expect(store.getState().past.length).toBe(pastBeforeOor);
    expect(store.getState().revision).toBe(revBeforeOor);

    // Only lock_cell_size on -> scaling below 1mm also returns TABLE_SIZE_OUT_OF_RANGE
    expect(
      store.getState().addTable({ id: "tbl_sm", rows: 2, columns: 8, width_mm: 4, height_mm: 10 })
        .ok,
    ).toBe(true);
    expect(store.getState().updateTable("tbl_sm", { lock_cell_size: true }).ok).toBe(true);
    const tooNarrow = store.getState().resizeTableGrid("tbl_sm", 2, 1);
    expect(tooNarrow.ok).toBe(false);
    if (!tooNarrow.ok) expect(tooNarrow.code).toBe("TABLE_SIZE_OUT_OF_RANGE");

    // Verify concise Chinese error translations
    expect(translateUnifiedStoreError("TABLE_SIZE_LOCKED")).toBe("表格与单元格尺寸均已锁定");
    expect(translateUnifiedStoreError("TABLE_SIZE_OUT_OF_RANGE")).toBe("表格尺寸超出范围");
  });

  it("allows pasting into nested groups up to exact UNIFIED_MAX_GROUP_DEPTH and rejects depth > 8 atomically", () => {
    const store = createUnifiedEditorStore();
    expect(store.getState().createAndAddObject("text", { id: "leaf_txt", content: "L8" }).ok).toBe(
      true,
    );

    // Build nested group chain: g8 (root, depth 1) -> ... -> g1 (innermost, depth 8)
    let targetId = "leaf_txt";
    for (let i = 1; i <= UNIFIED_MAX_GROUP_DEPTH; i++) {
      const gid = `g${String(i)}`;
      expect(store.getState().createGroup([targetId], { id: gid }).ok).toBe(true);
      targetId = gid;
    }

    const groups = selectUnifiedGroups(store.getState());
    const depthOf = (id: string) => getGroupDepth(groups, id);
    const gAtDepth = (d: number) => groups.find((g) => depthOf(g.id) === d)?.id ?? "";
    expect(gAtDepth(6)).toBe("g3");
    expect(gAtDepth(7)).toBe("g2");
    expect(gAtDepth(8)).toBe("g1");

    // Prepare 1 plain object, 1-deep group, 2-deep group, and 3-deep group as clipboard payloads
    expect(store.getState().createAndAddObject("text", { id: "plain_src", content: "P" }).ok).toBe(
      true,
    );
    expect(store.getState().createAndAddObject("text", { id: "d1_src", content: "D1" }).ok).toBe(
      true,
    );
    expect(store.getState().createGroup(["d1_src"], { id: "clip_d1" }).ok).toBe(true);

    expect(store.getState().createAndAddObject("text", { id: "d2_src", content: "D2" }).ok).toBe(
      true,
    );
    expect(store.getState().createGroup(["d2_src"], { id: "clip_d2_in" }).ok).toBe(true);
    expect(store.getState().createGroup(["clip_d2_in"], { id: "clip_d2_out" }).ok).toBe(true);

    expect(store.getState().createAndAddObject("text", { id: "d3_src", content: "D3" }).ok).toBe(
      true,
    );
    expect(store.getState().createGroup(["d3_src"], { id: "clip_d3_1" }).ok).toBe(true);
    expect(store.getState().createGroup(["clip_d3_1"], { id: "clip_d3_2" }).ok).toBe(true);
    expect(store.getState().createGroup(["clip_d3_2"], { id: "clip_d3_3" }).ok).toBe(true);

    // 1) Plain object into depth-8 group (8 + 0 = 8) -> succeeds
    expect(store.getState().copyObjects(["plain_src"]).ok).toBe(true);
    const pastePlainInto8 = store.getState().pasteObjects({ dx: 1, dy: 1 }, { parentId: "g1" });
    expect(pastePlainInto8.ok).toBe(true);
    if (pastePlainInto8.ok) expect(pastePlainInto8.value[0]?.parent_id).toBe("g1");
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // 2) 1-deep group into depth-7 group (7 + 1 = 8) -> succeeds and reaches exact max depth 8
    expect(store.getState().copyObjects(["clip_d1"]).ok).toBe(true);
    const pasteD1Into7 = store.getState().pasteObjects({ dx: 1, dy: 1 }, { parentId: "g2" });
    expect(pasteD1Into7.ok).toBe(true);
    if (pasteD1Into7.ok) {
      const pastedParentId = pasteD1Into7.value[0]?.parent_id ?? "";
      expect(getGroupDepth(selectUnifiedGroups(store.getState()), pastedParentId)).toBe(
        UNIFIED_MAX_GROUP_DEPTH,
      );
    }
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // 3) 2-deep group into depth-6 group (6 + 2 = 8) -> succeeds and reaches exact max depth 8
    expect(store.getState().copyObjects(["clip_d2_out"]).ok).toBe(true);
    const pasteD2Into6 = store.getState().pasteObjects({ dx: 1, dy: 1 }, { parentId: "g3" });
    expect(pasteD2Into6.ok).toBe(true);
    if (pasteD2Into6.ok) {
      const deepestId = pasteD2Into6.value[0]?.parent_id ?? "";
      expect(getGroupDepth(selectUnifiedGroups(store.getState()), deepestId)).toBe(
        UNIFIED_MAX_GROUP_DEPTH,
      );
    }
    expect(validateUnifiedDocument(selectUnifiedDocument(store.getState())).valid).toBe(true);

    // 4) 1-deep group into depth-8 group (8 + 1 = 9 > 8) -> fails atomically
    const docSnap = structuredClone(selectUnifiedDocument(store.getState()));
    const pastSnap = store.getState().past.length;
    expect(store.getState().copyObjects(["clip_d1"]).ok).toBe(true);
    const overflow1 = store.getState().pasteObjects({ dx: 1, dy: 1 }, { parentId: "g1" });
    expect(overflow1.ok).toBe(false);
    if (!overflow1.ok) expect(overflow1.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");
    expect(selectUnifiedDocument(store.getState())).toEqual(docSnap);
    expect(store.getState().past.length).toBe(pastSnap);

    // 5) 3-deep group into depth-6 group (6 + 3 = 9 > 8) -> fails atomically
    expect(store.getState().copyObjects(["clip_d3_3"]).ok).toBe(true);
    const overflow3 = store.getState().pasteObjects({ dx: 1, dy: 1 }, { parentId: "g3" });
    expect(overflow3.ok).toBe(false);
    if (!overflow3.ok) expect(overflow3.code).toBe("GROUP_MAX_DEPTH_EXCEEDED");
    expect(selectUnifiedDocument(store.getState())).toEqual(docSnap);
    expect(store.getState().past.length).toBe(pastSnap);

    // 6) Explicit `{ parentId: null }` overrides active `editingGroupId` to paste at canvas root
    expect(store.getState().enterGroupEdit("g2").ok).toBe(true);
    expect(store.getState().copyObjects(["plain_src"]).ok).toBe(true);
    const pasteAtRoot = store.getState().pasteObjects({ dx: 2, dy: 2 }, { parentId: null });
    expect(pasteAtRoot.ok).toBe(true);
    if (pasteAtRoot.ok) expect(pasteAtRoot.value[0]?.parent_id).toBeNull();
  });
});
