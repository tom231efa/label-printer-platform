// @vitest-environment happy-dom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { CanvasContextMenu } from "./CanvasContextMenu.tsx";
import { buildUnifiedContextMenu } from "./context-menu-builder.ts";

afterEach(() => {
  cleanup();
});

function makeText(id: string): UnifiedTextObject {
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
  };
}

describe("CanvasContextMenu", () => {
  it("opens submenus on hover/click, dispatches selected action, and closes on Escape", () => {
    const doc = createDefaultUnifiedDocument();
    doc.objects = [makeText("t1"), makeText("t2")];
    const entries = buildUnifiedContextMenu({
      document: doc,
      selectedIds: ["t1", "t2"],
      hitObjectId: "t1",
      editingGroupId: null,
      hasClipboard: true,
      canUndo: true,
      canRedo: true,
    });

    const onSelect = vi.fn();
    const onClose = vi.fn();
    const { getByTestId, queryByTestId } = render(
      <CanvasContextMenu
        x={120}
        y={80}
        entries={entries}
        pointMm={{ x: 10, y: 6 }}
        insidePaper
        onSelect={onSelect}
        onClose={onClose}
      />,
    );

    expect(queryByTestId("ctx-submenu-align")).toBeNull();
    fireEvent.click(getByTestId("ctx-item-align"));
    expect(queryByTestId("ctx-submenu-align")).not.toBeNull();

    fireEvent.click(getByTestId("ctx-item-align-left"));
    expect(onSelect).toHaveBeenCalledTimes(1);
    expect(onSelect).toHaveBeenCalledWith(
      expect.objectContaining({
        actionId: "align-left",
        pointMm: { x: 10, y: 6 },
        insidePaper: true,
      }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.keyDown(document, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});
