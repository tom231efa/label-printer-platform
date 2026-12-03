import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  resolveTextResizeModePatch,
  selectUnifiedObjectById,
} from "../../store/index.ts";
import {
  buildTextTransformUpdate,
  resolveLivePreviewTextObject,
} from "./text-transform-helpers.ts";

function makeText(overrides: Record<string, unknown> = {}) {
  const doc = createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 20 });
  const store = createUnifiedEditorStore(doc);
  const res = store.getState().createAndAddObject("text", {
    x_mm: 5,
    y_mm: 4,
    width_mm: 20,
    height_mm: 8,
    font_size_mm: 5,
    content: "标签文字",
    ...overrides,
  });
  if (!res.ok) throw new Error("failed to create text");
  return { store, obj: res.value };
}

function makeDateTime(overrides: Record<string, unknown> = {}) {
  const doc = createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 20 });
  const store = createUnifiedEditorStore(doc);
  const res = store.getState().createAndAddObject("datetime", {
    x_mm: 5,
    y_mm: 4,
    width_mm: 24,
    height_mm: 8,
    font_size_mm: 4,
    dt_format: "YYYY-MM-DD",
    ...overrides,
  });
  if (!res.ok) throw new Error("failed to create datetime");
  return { store, obj: res.value };
}

describe("text-transform-helpers & resolveTextResizeModePatch (T1)", () => {
  it("converts default free_size text/datetime to fixed clip without altering font size or scale", () => {
    const { obj } = makeText();
    expect(obj.text_box_mode).toBe("free_size");
    expect(obj.fix_frame_size).toBe(false);

    const anchors = [
      "top-left",
      "top-center",
      "top-right",
      "middle-left",
      "middle-right",
      "bottom-left",
      "bottom-center",
      "bottom-right",
    ];
    for (const anchor of anchors) {
      const isHorizontalEdge = anchor === "middle-left" || anchor === "middle-right";
      const isVerticalEdge = anchor === "top-center" || anchor === "bottom-center";
      const update = buildTextTransformUpdate({
        obj,
        baseWidthMm: obj.width_mm,
        baseHeightMm: obj.height_mm,
        scaleX: isVerticalEdge ? 1 : 1.5,
        scaleY: isHorizontalEdge ? 1 : 1.4,
        centerXMm: 20,
        centerYMm: 10,
        rotationDeg: 0,
        isSingleSelection: true,
        activeAnchor: anchor,
      });
      expect(update.patch.text_box_mode).toBe("clip");
      expect(update.patch.fix_frame_size).toBe(true);
      expect("font_size_mm" in update.patch).toBe(false);
      expect("text_scale_x" in update.patch).toBe(false);
      expect("text_scale_y" in update.patch).toBe(false);
    }

    const { obj: dt } = makeDateTime();
    const dtUpdate = buildTextTransformUpdate({
      obj: dt,
      baseWidthMm: dt.width_mm,
      baseHeightMm: dt.height_mm,
      scaleX: 0.7,
      scaleY: 1,
      centerXMm: 14,
      centerYMm: 8,
      rotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "middle-right",
    });
    expect(dtUpdate.patch.text_box_mode).toBe("clip");
    expect(dtUpdate.patch.fix_frame_size).toBe(true);
    expect("font_size_mm" in dtUpdate.patch).toBe(false);
  });

  it("preserves text_box_mode on pure rotation or zero-delta handle click", () => {
    const { obj } = makeText();
    const rotUpdate = buildTextTransformUpdate({
      obj,
      baseWidthMm: obj.width_mm,
      baseHeightMm: obj.height_mm,
      scaleX: 1,
      scaleY: 1,
      centerXMm: obj.x_mm + obj.width_mm / 2,
      centerYMm: obj.y_mm + obj.height_mm / 2,
      rotationDeg: 30,
      isSingleSelection: true,
      activeAnchor: "rotater",
    });
    expect(rotUpdate.patch).toEqual({ rotation_deg: 30 });

    const noopClick = buildTextTransformUpdate({
      obj,
      baseWidthMm: obj.width_mm,
      baseHeightMm: obj.height_mm,
      scaleX: 1,
      scaleY: 1,
      centerXMm: obj.x_mm + obj.width_mm / 2,
      centerYMm: obj.y_mm + obj.height_mm / 2,
      rotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "middle-right",
    });
    expect(noopClick.patch).toEqual({ rotation_deg: 0 });
  });

  it("handles all explicit inspector text_box_modes cleanly on resize", () => {
    // fixed_frame & fixed_frame_wrap retain shrink semantics and ensure fix_frame_size: true
    const { obj: ff } = makeText({ text_box_mode: "fixed_frame", fix_frame_size: true });
    expect(resolveTextResizeModePatch(ff, { widthChanged: true, heightChanged: true })).toEqual({});

    const { obj: ffw } = makeText({ text_box_mode: "fixed_frame_wrap", fix_frame_size: false });
    expect(resolveTextResizeModePatch(ffw, { widthChanged: true, heightChanged: false })).toEqual({
      fix_frame_size: true,
    });

    // auto_length (horizontal): height-only keeps auto_length; width switches to fixed clip
    const { obj: al } = makeText({ text_box_mode: "auto_length", fix_frame_size: false });
    expect(resolveTextResizeModePatch(al, { widthChanged: false, heightChanged: true })).toEqual(
      {},
    );
    expect(resolveTextResizeModePatch(al, { widthChanged: true, heightChanged: false })).toEqual({
      text_box_mode: "clip",
      fix_frame_size: true,
    });

    // auto_length (vertical): width-only keeps auto_length; height switches to fixed clip
    const { obj: alv } = makeText({
      text_box_mode: "auto_length",
      vertical: true,
      fix_frame_size: false,
    });
    expect(resolveTextResizeModePatch(alv, { widthChanged: true, heightChanged: false })).toEqual(
      {},
    );
    expect(resolveTextResizeModePatch(alv, { widthChanged: false, heightChanged: true })).toEqual({
      text_box_mode: "clip",
      fix_frame_size: true,
    });

    // long_text (horizontal): width-only keeps long_text and omits height_mm so height reflows
    const { obj: lt } = makeText({
      text_box_mode: "long_text",
      wrap_text: true,
      fix_frame_size: false,
    });
    const ltWidthUpdate = buildTextTransformUpdate({
      obj: lt,
      baseWidthMm: lt.width_mm,
      baseHeightMm: lt.height_mm,
      scaleX: 0.6,
      scaleY: 1,
      centerXMm: 12,
      centerYMm: 8,
      rotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "middle-right",
    });
    expect(ltWidthUpdate.patch.text_box_mode).toBeUndefined();
    expect(ltWidthUpdate.patch.width_mm).toBeCloseTo(lt.width_mm * 0.6, 2);
    expect(ltWidthUpdate.patch.height_mm).toBeUndefined();

    // long_text (horizontal): dragging height converts to fixed clip with wrap_text preserved
    expect(resolveTextResizeModePatch(lt, { widthChanged: false, heightChanged: true })).toEqual({
      text_box_mode: "clip",
      fix_frame_size: true,
      wrap_text: true,
    });

    // clears drag_box.variable_length when locking to fixed box
    const { obj: vl } = makeText({
      text_box_mode: "clip",
      fix_frame_size: true,
      drag_box: { variable_length: true, max_font_size_mm: 8 },
    });
    expect(resolveTextResizeModePatch(vl, { widthChanged: true, heightChanged: false })).toEqual({
      drag_box: { max_font_size_mm: 8 },
    });

    // arc text keeps mode untouched
    const { obj: arc } = makeText({ text_path: "arc", text_box_mode: "free_size" });
    expect(resolveTextResizeModePatch(arc, { widthChanged: true, heightChanged: true })).toEqual(
      {},
    );
  });

  it("previews live transform in target mode mid-drag without mutating original object", () => {
    const { obj } = makeText();
    const unchanged = resolveLivePreviewTextObject(obj, { absScaleX: 1, absScaleY: 1 });
    expect(unchanged).toBe(obj);

    const preview = resolveLivePreviewTextObject(obj, { absScaleX: 0.5, absScaleY: 1 });
    expect(preview.text_box_mode).toBe("clip");
    expect(preview.fix_frame_size).toBe(true);
    expect(preview.font_size_mm).toBe(obj.font_size_mm);
    expect(obj.text_box_mode).toBe("free_size");
  });

  it("commits drag resize in a single undo/redo transaction and keeps user size on subsequent edits", () => {
    const { store, obj } = makeText();
    const origW = obj.width_mm;

    store.getState().beginTransaction("transform");
    const update = buildTextTransformUpdate({
      obj,
      baseWidthMm: obj.width_mm,
      baseHeightMm: obj.height_mm,
      scaleX: 0.5,
      scaleY: 1.5,
      centerXMm: 10,
      centerYMm: 10,
      rotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "bottom-right",
    });
    expect(store.getState().updateObjects([{ id: update.id, patch: { ...update.patch } }]).ok).toBe(
      true,
    );
    store.getState().commitTransaction();

    const resized = selectUnifiedObjectById(obj.id)(store.getState());
    expect(resized?.type).toBe("text");
    if (resized?.type === "text") {
      expect(resized.text_box_mode).toBe("clip");
      expect(resized.fix_frame_size).toBe(true);
      expect(resized.font_size_mm).toBe(5);
      expect(resized.text_scale_x).toBe(1);
      expect(resized.text_scale_y).toBe(1);
      expect(resized.width_mm).toBeCloseTo(origW * 0.5, 2);
    }

    // Editing content after drag keeps user-set fixed box size
    store.getState().updateObject(obj.id, { content: "超长内容不会反弹撑开" });
    expect(selectUnifiedObjectById(obj.id)(store.getState())?.width_mm).toBeCloseTo(origW * 0.5, 2);

    // Undo content edit, then 1 single undo restores pre-drag free_size & original width
    store.getState().undo();
    store.getState().undo();
    const undone = selectUnifiedObjectById(obj.id)(store.getState());
    expect(undone?.type === "text" && undone.text_box_mode).toBe("free_size");
    expect(undone?.type === "text" && undone.fix_frame_size).toBe(false);
    expect(undone?.width_mm).toBeCloseTo(origW, 2);

    // 1 single redo restores fixed clip box
    store.getState().redo();
    const redone = selectUnifiedObjectById(obj.id)(store.getState());
    expect(redone?.type === "text" && redone.text_box_mode).toBe("clip");
    expect(redone?.width_mm).toBeCloseTo(origW * 0.5, 2);
  });
});
