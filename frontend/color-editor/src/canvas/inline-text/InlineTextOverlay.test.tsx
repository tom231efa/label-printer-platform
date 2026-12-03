// @vitest-environment happy-dom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { InlineTextOverlay } from "./InlineTextOverlay.tsx";

afterEach(() => {
  cleanup();
});

function makeDocWithText(): { doc: ReturnType<typeof createDefaultUnifiedDocument>; id: string } {
  const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
  const text: UnifiedTextObject = {
    id: "txt-1",
    type: "text",
    name: "Title",
    parent_id: null,
    x_mm: 5,
    y_mm: 5,
    width_mm: 30,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Initial",
    font_family: "sans-serif",
    font_size_mm: 4,
    bold: true,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "center",
    valign: "middle",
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
  doc.objects = [text];
  return { doc, id: text.id };
}

describe("InlineTextOverlay", () => {
  it("commits updated text on Ctrl+Enter and cancels without committing on Escape", () => {
    const { doc, id } = makeDocWithText();
    const onCommit = vi.fn();
    const onCancel = vi.fn();
    const target = { kind: "text" as const, objectId: id, tableGroupId: null, tableCell: null };

    const { getByTestId, unmount } = render(
      <InlineTextOverlay
        document={doc}
        target={target}
        panX={40}
        panY={40}
        zoom={1}
        pxPerMm={4}
        tapePreview={null}
        onCommit={onCommit}
        onCancel={onCancel}
      />,
    );

    const textarea = getByTestId("unified-inline-text-editor") as HTMLTextAreaElement;
    expect(textarea.value).toBe("Initial");

    fireEvent.change(textarea, { target: { value: "Line 1\nLine 2" } });
    fireEvent.keyDown(textarea, { key: "Enter", ctrlKey: true });

    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(onCommit).toHaveBeenCalledWith(target, "Line 1\nLine 2");
    unmount();

    const onCommit2 = vi.fn();
    const onCancel2 = vi.fn();
    const view2 = render(
      <InlineTextOverlay
        document={doc}
        target={target}
        panX={40}
        panY={40}
        zoom={1}
        pxPerMm={4}
        tapePreview={null}
        onCommit={onCommit2}
        onCancel={onCancel2}
      />,
    );
    const textarea2 = view2.getByTestId("unified-inline-text-editor");
    fireEvent.change(textarea2, { target: { value: "Discarded" } });
    fireEvent.keyDown(textarea2, { key: "Escape" });

    expect(onCommit2).not.toHaveBeenCalled();
    expect(onCancel2).toHaveBeenCalledTimes(1);
  });

  it("commits on blur only when text actually changed", () => {
    const { doc, id } = makeDocWithText();
    const onCommit = vi.fn();
    const onCancel = vi.fn();
    const target = { kind: "text" as const, objectId: id, tableGroupId: null, tableCell: null };

    const { getByTestId } = render(
      <InlineTextOverlay
        document={doc}
        target={target}
        panX={40}
        panY={40}
        zoom={1}
        pxPerMm={4}
        tapePreview={null}
        onCommit={onCommit}
        onCancel={onCancel}
      />,
    );

    // Unchanged blur calls onCancel without creating an empty undo step
    fireEvent.blur(getByTestId("unified-inline-text-editor"));
    expect(onCommit).not.toHaveBeenCalled();
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
