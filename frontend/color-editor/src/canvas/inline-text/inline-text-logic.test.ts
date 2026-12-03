import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { resolveUnifiedTapePreview } from "../guides/tape-preview.ts";
import {
  computeInlineEditorGeometry,
  computeInlineEditorStyle,
  normalizeInlineTextValue,
  resolveUnifiedInlineTargetByObjectId,
  resolveUnifiedInlineTargetForSelection,
  resolveUnifiedInlineTextTarget,
} from "./inline-text-logic.ts";

function makeText(id: string, overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 10,
    y_mm: 5,
    width_mm: 20,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Hello",
    font_family: "sans-serif",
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
    ...overrides,
  };
}

function makeTableCellRect(
  id: string,
  tableId: string,
  row: number,
  col: number,
): UnifiedShapeObject {
  return {
    id,
    type: "shape",
    name: id,
    parent_id: null,
    x_mm: 5 + col * 15,
    y_mm: 4 + row * 8,
    width_mm: 15,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    table_group: tableId,
    table_cell: { row, col },
    shape_kind: "rect",
    radius_mm: 0,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "none",
    fill_pattern: "none",
    stroke_color: "#000000",
    stroke_width_mm: 0.3,
    line_style: "solid",
    dash: [],
  };
}

describe("inline-text-logic", () => {
  it("resolves standalone text, locked text, and empty table cells", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
    doc.table_groups = [
      {
        id: "tbl-1",
        rows: 1,
        columns: 2,
        x_mm: 5,
        y_mm: 4,
        width_mm: 30,
        height_mm: 8,
        font_size_mm: 3,
        line_width_mm: 0.3,
        line_style: "solid",
        padding_mm: 0.5,
        cells: [
          { row: 0, col: 0, rowspan: 1, colspan: 1, text: "", kind: "text" },
          { row: 0, col: 1, rowspan: 1, colspan: 1, text: "123", kind: "barcode" },
        ],
      },
    ];
    doc.objects = [
      makeTableCellRect("cell-0-0", "tbl-1", 0, 0),
      makeTableCellRect("cell-0-1", "tbl-1", 0, 1),
      makeText("txt-1", { x_mm: 38, y_mm: 5, width_mm: 18, height_mm: 8 }),
      makeText("txt-locked", { x_mm: 38, y_mm: 15, width_mm: 18, height_mm: 6, edit_locked: true }),
    ];
    const moveLocked = makeText("txt-move-locked", {
      x_mm: 38,
      y_mm: 23,
      width_mm: 18,
      height_mm: 4,
      locked: true,
    });
    doc.objects.push(moveLocked);
    expect(resolveUnifiedInlineTargetByObjectId(doc, "txt-move-locked")).toEqual({
      kind: "text",
      objectId: "txt-move-locked",
      tableGroupId: null,
      tableCell: null,
    });

    expect(resolveUnifiedInlineTextTarget(doc, { x: 42, y: 8 })).toEqual({
      kind: "text",
      objectId: "txt-1",
      tableGroupId: null,
      tableCell: null,
    });

    expect(resolveUnifiedInlineTextTarget(doc, { x: 42, y: 17 })).toEqual({
      kind: "locked",
      objectId: "txt-locked",
      reasonKey: "canvas.inlineText.editLocked",
    });

    expect(resolveUnifiedInlineTextTarget(doc, { x: 10, y: 7 })).toEqual({
      kind: "table-cell-empty",
      shapeId: "cell-0-0",
      tableGroupId: "tbl-1",
      tableCell: { row: 0, col: 0 },
    });

    // Barcode cell is skipped
    expect(resolveUnifiedInlineTextTarget(doc, { x: 25, y: 7 })).toBeNull();

    // Selection target for F2
    expect(resolveUnifiedInlineTargetForSelection(doc, ["txt-1"])?.kind).toBe("text");
    expect(resolveUnifiedInlineTargetByObjectId(doc, "cell-0-0")?.kind).toBe("table-cell-empty");
  });

  it("computes mirrored geometry, tape-aware colors, and validates text length", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
    doc.mirror_output = true;
    const textObj = makeText("txt-m", { x_mm: 10, y_mm: 4, width_mm: 20, height_mm: 8 });
    const geom = computeInlineEditorGeometry(textObj, doc, {
      panX: 50,
      panY: 30,
      zoom: 1,
      pxPerMm: 4,
    });
    // Mirrored visual left = 60 - (10 + 20) = 30 mm -> center x = 50 + 40 * 4 = 210
    expect(geom.left + geom.width / 2).toBeCloseTo(210, 0);

    const blackTape = resolveUnifiedTapePreview(
      { enabled: true, presetId: "black_white" },
      "monochrome",
    );
    const darkStyle = computeInlineEditorStyle(textObj, "monochrome", blackTape);
    expect(darkStyle.isDarkSurface).toBe(true);
    expect(darkStyle.color.toLowerCase()).toBe("#ffffff");

    expect(normalizeInlineTextValue("a\r\nb")).toEqual({ ok: true, value: "a\nb" });
    expect(normalizeInlineTextValue("x".repeat(10_001))).toEqual({
      ok: false,
      errorKey: "canvas.inlineText.tooLong",
    });
  });
});
