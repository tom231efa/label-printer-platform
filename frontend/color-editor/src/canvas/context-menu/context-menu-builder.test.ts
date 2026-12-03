import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedBarcodeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { createUnifiedObject } from "../../store/unified-object-factory.ts";
import {
  buildUnifiedContextMenu,
  type CanvasContextMenuEntry,
  type CanvasContextMenuItem,
  resolveContextMenuSelection,
} from "./context-menu-builder.ts";

function flattenIds(entries: readonly CanvasContextMenuEntry[]): string[] {
  const ids: string[] = [];
  for (const entry of entries) {
    if (entry.kind !== "item") continue;
    ids.push(entry.id);
    if (entry.children) {
      ids.push(...flattenIds(entry.children));
    }
  }
  return ids;
}

function findItem(
  entries: readonly CanvasContextMenuEntry[],
  id: string,
): CanvasContextMenuItem | null {
  for (const entry of entries) {
    if (entry.kind !== "item") continue;
    if (entry.id === id) return entry;
    if (entry.children) {
      const found = findItem(entry.children, id);
      if (found) return found;
    }
  }
  return null;
}

function makeText(id: string, overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id,
    type: "text",
    name: id,
    parent_id: null,
    x_mm: 5,
    y_mm: 4,
    width_mm: 15,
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
    ...overrides,
  };
}

function makeBarcode(
  id: string,
  overrides: Partial<UnifiedBarcodeObject> = {},
): UnifiedBarcodeObject {
  return {
    id,
    type: "barcode",
    name: id,
    parent_id: null,
    x_mm: 25,
    y_mm: 4,
    width_mm: 20,
    height_mm: 12,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "123456",
    symbology: "code128",
    size_mode: "px",
    scale: 2,
    bar_height: 40,
    include_text: true,
    color: "#000000",
    options: {},
    ...overrides,
  };
}

describe("context-menu-builder", () => {
  it("builds empty-canvas menu with paste, select-all, undo/redo, fit, auto-length, and exit-group", () => {
    const doc = createDefaultUnifiedDocument();
    doc.objects = [makeText("t1")];
    const entries = buildUnifiedContextMenu({
      document: doc,
      selectedIds: [],
      hitObjectId: null,
      editingGroupId: "g1",
      hasClipboard: true,
      canUndo: true,
      canRedo: false,
      fixedLength: false,
    });

    const ids = flattenIds(entries);
    expect(ids).toEqual([
      "paste-at",
      "select-all",
      "undo",
      "redo",
      "exit-group",
      "fit",
      "auto-length",
    ]);
    expect(findItem(entries, "paste-at")?.disabled).toBe(false);
    expect(findItem(entries, "redo")?.disabled).toBe(true);
  });

  it("covers cut/copy/paste/group/ungroup/order/lock/delete/link/quick-align for multi-selected linkable items", () => {
    const doc = createDefaultUnifiedDocument();
    doc.groups = [
      { id: "g1", name: "G1", parent_id: null, collapsed: false, visible: true, locked: false },
    ];
    doc.objects = [
      makeText("t1", { parent_id: "g1", link_id: "lnk-1" }),
      makeText("t2", { parent_id: "g1" }),
      makeBarcode("b1"),
      makeText("t3"),
    ];

    const entries = buildUnifiedContextMenu({
      document: doc,
      selectedIds: ["t1", "t2", "b1", "t3"],
      hitObjectId: "b1",
      editingGroupId: null,
      hasClipboard: true,
      canUndo: false,
      canRedo: false,
    });

    const ids = flattenIds(entries);
    for (const required of [
      "cut",
      "copy",
      "paste",
      "duplicate",
      "delete",
      "group",
      "ungroup",
      "link-content",
      "unlink-content",
      "order-front",
      "order-forward",
      "order-backward",
      "order-back",
      "align-left",
      "align-center-x",
      "align-right",
      "align-top",
      "align-center-y",
      "align-bottom",
      "distribute-horizontal",
      "distribute-vertical",
      "align-area-center",
      "align-area-middle",
      "lock",
    ]) {
      expect(ids, `missing menu item ${required}`).toContain(required);
    }

    expect(findItem(entries, "group")?.disabled).toBe(false);
    expect(findItem(entries, "ungroup")?.disabled).toBe(false);
    expect(findItem(entries, "link-content")?.disabled).toBe(false);
    expect(findItem(entries, "unlink-content")?.disabled).toBe(false);
  });

  it("shows enter-group on single group selection and unlock on locked selection", () => {
    const doc = createDefaultUnifiedDocument();
    doc.groups = [
      { id: "g1", name: "G1", parent_id: null, collapsed: false, visible: true, locked: true },
    ];
    doc.objects = [makeText("t1", { parent_id: "g1" }), makeText("t2", { parent_id: "g1" })];

    const sel = resolveContextMenuSelection(doc, [], "t1", null);
    expect(sel.selectedIds).toEqual(["t1", "t2"]);

    const entries = buildUnifiedContextMenu({
      document: doc,
      selectedIds: sel.selectedIds,
      hitObjectId: "t1",
      editingGroupId: null,
      hasClipboard: false,
      canUndo: false,
      canRedo: false,
    });
    expect(findItem(entries, "enter-group")?.meta?.groupId).toBe("g1");
    expect(findItem(entries, "unlock")?.disabled).toBe(false);
    expect(findItem(entries, "cut")?.disabled).toBe(true);
    expect(findItem(entries, "delete")?.disabled).toBe(true);
  });

  it("shows reset-aspect only for image, sticker, and symbol selections (V-24)", () => {
    const doc = createDefaultUnifiedDocument();
    const textObj = createUnifiedObject("text", doc, { id: "obj_text" });
    const dtObj = createUnifiedObject("datetime", doc, { id: "obj_dt" });
    const barcodeObj = createUnifiedObject("barcode", doc, { id: "obj_bc" });
    const shapeObj = createUnifiedObject("shape", doc, { id: "obj_shape" });
    const lineObj = createUnifiedObject("line", doc, { id: "obj_line" });
    const frameObj = createUnifiedObject("frame", doc, { id: "obj_frame" });
    const imageObj = createUnifiedObject("image", doc, { id: "obj_img" });
    const stickerObj = createUnifiedObject("sticker", doc, { id: "obj_stk" });
    const symbolObj = createUnifiedObject("symbol", doc, { id: "obj_sym" });
    const lockedImageObj = createUnifiedObject("image", doc, {
      id: "obj_img_locked",
      locked: true,
    });
    doc.objects = [
      textObj,
      dtObj,
      barcodeObj,
      shapeObj,
      lineObj,
      frameObj,
      imageObj,
      stickerObj,
      symbolObj,
      lockedImageObj,
    ];

    const menuFor = (ids: readonly string[]) =>
      buildUnifiedContextMenu({
        document: doc,
        selectedIds: ids,
        hitObjectId: ids[0] ?? null,
        editingGroupId: null,
        hasClipboard: false,
        canUndo: false,
        canRedo: false,
      });

    for (const nonAspectId of [
      "obj_text",
      "obj_dt",
      "obj_bc",
      "obj_shape",
      "obj_line",
      "obj_frame",
    ]) {
      expect(
        findItem(menuFor([nonAspectId]), "reset-aspect"),
        `reset-aspect must not appear for ${nonAspectId}`,
      ).toBeNull();
    }

    for (const aspectId of ["obj_img", "obj_stk", "obj_sym"]) {
      const item = findItem(menuFor([aspectId]), "reset-aspect");
      expect(item, `reset-aspect must appear for ${aspectId}`).not.toBeNull();
      expect(item?.disabled).toBe(false);
    }

    // Mixed selection with unlocked text + locked image: item shown, but disabled because no unlocked aspect target.
    const mixedLocked = findItem(menuFor(["obj_text", "obj_img_locked"]), "reset-aspect");
    expect(mixedLocked).not.toBeNull();
    expect(mixedLocked?.disabled).toBe(true);

    // Table-cell image has grid-owned dimensions -> reset-aspect hidden.
    const tableCellImage = createUnifiedObject("image", doc, {
      id: "obj_tbl_img",
      table_group: "tbl_1",
      table_cell: { row: 0, col: 0 },
    });
    doc.groups = [
      {
        id: "grp_lk",
        name: "Locked",
        parent_id: null,
        collapsed: false,
        visible: true,
        locked: true,
      },
    ];
    const groupLockedSticker = createUnifiedObject("sticker", doc, {
      id: "obj_stk_grp_lk",
      parent_id: "grp_lk",
    });
    doc.objects.push(tableCellImage, groupLockedSticker);

    expect(findItem(menuFor(["obj_tbl_img"]), "reset-aspect")).toBeNull();
    const grpLockedItem = findItem(menuFor(["obj_stk_grp_lk"]), "reset-aspect");
    expect(grpLockedItem).not.toBeNull();
    expect(grpLockedItem?.disabled).toBe(true);
  });

  it("checks content lock independently of position lock for edit-text, link-content, and unlink-content (P-06)", () => {
    const doc = createDefaultUnifiedDocument();
    doc.objects = [
      makeText("t_pos_locked", { locked: true, edit_locked: false, link_id: "lnk-a" }),
      makeBarcode("b_pos_locked", { locked: true, edit_locked: false, link_id: "lnk-a" }),
      makeText("t_edit_locked", { locked: false, edit_locked: true }),
      makeBarcode("b_edit_locked", { locked: false, edit_locked: true }),
    ];

    const menuFor = (ids: readonly string[]) =>
      buildUnifiedContextMenu({
        document: doc,
        selectedIds: ids,
        hitObjectId: ids[0] ?? null,
        editingGroupId: null,
        hasClipboard: false,
        canUndo: false,
        canRedo: false,
      });

    // Position-locked single text with content unlocked: edit-text enabled, delete disabled.
    const posLockedSingle = menuFor(["t_pos_locked"]);
    expect(findItem(posLockedSingle, "edit-text")?.disabled).toBe(false);
    expect(findItem(posLockedSingle, "edit-text")?.tipKey).toBeUndefined();
    expect(findItem(posLockedSingle, "delete")?.disabled).toBe(true);

    // Content-locked single text with position unlocked: edit-text disabled with editLocked tip, delete enabled.
    const editLockedSingle = menuFor(["t_edit_locked"]);
    expect(findItem(editLockedSingle, "edit-text")?.disabled).toBe(true);
    expect(findItem(editLockedSingle, "edit-text")?.tipKey).toBe("canvas.inlineText.editLocked");
    expect(findItem(editLockedSingle, "delete")?.disabled).toBe(false);

    // Position-locked linkable pair with content unlocked: link-content & unlink-content enabled.
    const posLockedPair = menuFor(["t_pos_locked", "b_pos_locked"]);
    expect(findItem(posLockedPair, "link-content")?.disabled).toBe(false);
    expect(findItem(posLockedPair, "unlink-content")?.disabled).toBe(false);

    // All linkable targets content-locked: link-content disabled.
    const editLockedPair = menuFor(["t_edit_locked", "b_edit_locked"]);
    expect(findItem(editLockedPair, "link-content")?.disabled).toBe(true);
    expect(findItem(editLockedPair, "link-content")?.tipKey).toBe("canvas.inlineText.editLocked");
  });

  it("shows auto-fit with checkmark state only for eligible standalone straight text/datetime on canvas and layers", () => {
    const doc = createDefaultUnifiedDocument();
    const textOff = createUnifiedObject("text", doc, { id: "t_off", auto_fit: false });
    const textOn = createUnifiedObject("text", doc, { id: "t_on", auto_fit: true });
    const dtOn = createUnifiedObject("datetime", doc, { id: "dt_on", auto_fit: true });
    const textLockedOn = createUnifiedObject("text", doc, {
      id: "t_locked_on",
      auto_fit: true,
      locked: true,
    });
    const arcText = createUnifiedObject("text", doc, { id: "t_arc", text_path: "arc" });
    const cellText = createUnifiedObject("text", doc, {
      id: "t_cell",
      table_group: "tbl_1",
      table_cell: { row: 0, col: 0 },
    });
    const barcode = createUnifiedObject("barcode", doc, { id: "bc_1" });
    const shape = createUnifiedObject("shape", doc, { id: "shp_1" });
    const image = createUnifiedObject("image", doc, { id: "img_1" });
    doc.objects = [textOff, textOn, dtOn, textLockedOn, arcText, cellText, barcode, shape, image];

    const menuFor = (ids: readonly string[], surface: "canvas" | "layers" = "canvas") =>
      buildUnifiedContextMenu({
        surface,
        document: doc,
        selectedIds: ids,
        hitObjectId: ids[0] ?? null,
        editingGroupId: null,
        hasClipboard: false,
        canUndo: false,
        canRedo: false,
      });

    for (const ineligible of ["t_arc", "t_cell", "bc_1", "shp_1", "img_1"]) {
      expect(findItem(menuFor([ineligible], "canvas"), "auto-fit")).toBeNull();
      expect(findItem(menuFor([ineligible], "layers"), "auto-fit")).toBeNull();
    }

    for (const surface of ["canvas", "layers"] as const) {
      const offItem = findItem(menuFor(["t_off"], surface), "auto-fit");
      expect(offItem?.labelKey).toBe("canvas.menu.autoFit");
      expect(offItem?.icon).toBeUndefined();
      expect(offItem?.disabled).toBe(false);

      const onItem = findItem(menuFor(["t_on"], surface), "auto-fit");
      expect(onItem?.icon).toBe("check");
      expect(onItem?.disabled).toBe(false);

      const dtItem = findItem(menuFor(["dt_on"], surface), "auto-fit");
      expect(dtItem?.icon).toBe("check");

      // Multi-select: all ON -> checked; mixed ON+OFF -> unchecked
      expect(findItem(menuFor(["t_on", "dt_on"], surface), "auto-fit")?.icon).toBe("check");
      expect(findItem(menuFor(["t_on", "t_off"], surface), "auto-fit")?.icon).toBeUndefined();

      // Mixed eligible + ineligible -> shown & checks only eligible targets
      expect(findItem(menuFor(["t_on", "bc_1"], surface), "auto-fit")?.icon).toBe("check");

      // Locked eligible target -> shown & disabled, still preserves checked icon
      const lockedItem = findItem(menuFor(["t_locked_on"], surface), "auto-fit");
      expect(lockedItem?.disabled).toBe(true);
      expect(lockedItem?.icon).toBe("check");
    }
  });
});
