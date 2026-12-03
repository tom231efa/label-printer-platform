import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  isAutoFitActive,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../model/index.ts";
import { resolveEffectiveDocumentLayout } from "./unified-effective-layout.ts";
import { createUnifiedEditorStore } from "./unified-store.ts";
import {
  computeAutoFitTextLayout,
  resolveAutoFitObjectsInDocument,
  resolveEffectiveAutoFitTextObject,
} from "./unified-text-autofit.ts";
import {
  computeRotatedObjectBoundsMm,
  evaluateDocumentBoundsIssues,
} from "./unified-text-bounds.ts";
import { resolveTextResizeModePatch, type TextSizeMeasureOptions } from "./unified-text-sizing.ts";

function getText(
  store: ReturnType<typeof createUnifiedEditorStore>,
  id: string,
): UnifiedTextObject {
  const obj = store.getState().document.objects.find((o) => o.id === id);
  if (obj?.type !== "text") throw new Error(`Expected text object ${id}`);
  return obj;
}

function getEffectiveText(
  store: ReturnType<typeof createUnifiedEditorStore>,
  id: string,
  dataCtx?: TextSizeMeasureOptions,
): UnifiedTextObject {
  const doc = store.getState().document;
  const layout = resolveEffectiveDocumentLayout(doc, dataCtx ?? {});
  const obj = layout.objectsById.get(id)?.effectiveObject;
  if (obj?.type !== "text") throw new Error(`Expected effective text object ${id}`);
  return obj;
}

function getEffectiveDateTime(
  store: ReturnType<typeof createUnifiedEditorStore>,
  id: string,
  dataCtx?: TextSizeMeasureOptions,
): UnifiedDateTimeObject {
  const doc = store.getState().document;
  const layout = resolveEffectiveDocumentLayout(doc, dataCtx ?? {});
  const obj = layout.objectsById.get(id)?.effectiveObject;
  if (obj?.type !== "datetime") throw new Error(`Expected effective datetime object ${id}`);
  return obj;
}

describe("unified-text-autofit", () => {
  it("fills Y on a wide label, preserves original X center when inside, and clamps when near edge", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small", // 1 mm all sides -> safe [1..79] x [1..23]
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "HI",
      font_size_mm: 4,
      x_mm: 48,
      y_mm: 4,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const origCx = created.value.x_mm + created.value.width_mm / 2;

    const toggled = store.getState().setObjectsAutoFit([id], true);
    expect(toggled.ok).toBe(true);
    const design = getText(store, id);
    expect(design.auto_fit).toBe(true);
    expect(design.font_size_mm).toBe(4);
    expect(design.text_box_mode).toBe("free_size");
    expect(design.fix_frame_size).toBe(false);
    expect(design.wrap_text).toBe(false);

    const fitted = getEffectiveText(store, id);
    expect(fitted.font_size_mm).toBeGreaterThan(10);

    const b = computeRotatedObjectBoundsMm(fitted);
    // Y fills [1..23] flush
    expect(b.top).toBeCloseTo(1, 1);
    expect(b.bottom).toBeCloseTo(23, 1);
    // X preserves original center
    expect((b.left + b.right) / 2).toBeCloseTo(origCx, 1);
    expect(b.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b.right).toBeLessThanOrEqual(79 + 0.02);

    // Move near left edge -> X center clamps back inside printable area
    store.getState().updateObject(id, { x_mm: -5 });
    const clamped = getEffectiveText(store, id);
    const cb = computeRotatedObjectBoundsMm(clamped);
    expect(cb.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(cb.left).toBeCloseTo(1, 1);
    expect(cb.top).toBeCloseTo(1, 1);
    expect(cb.bottom).toBeCloseTo(23, 1);
  });

  it("fills X on a narrow label and preserves Y center", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 30,
      heightMm: 60,
      dpi: 300,
      marginPreset: "small", // safe [1..29] x [1..59]
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "VERY WIDE LABEL TEXT",
      font_size_mm: 2,
      x_mm: 5,
      y_mm: 40,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const origCy = created.value.y_mm + created.value.height_mm / 2;

    store.getState().setObjectsAutoFit([id], true);
    const fitted = getEffectiveText(store, id);
    const b = computeRotatedObjectBoundsMm(fitted);
    expect(b.left).toBeCloseTo(1, 1);
    expect(b.right).toBeCloseTo(29, 1);
    expect((b.top + b.bottom) / 2).toBeCloseTo(origCy, 1);
    expect(b.bottom - b.top).toBeLessThan(20);
  });

  it("shrinks oversized text so neither axis overflows the printable area", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 20,
      dpi: 300,
      marginPreset: "small", // safe [1..49] x [1..19]
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "OVERSIZED HEADER",
      font_size_mm: 40,
      x_mm: 2,
      y_mm: 2,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    const fitted = getEffectiveText(store, id);
    expect(fitted.font_size_mm).toBeLessThan(10);
    const b = computeRotatedObjectBoundsMm(fitted);
    expect(b.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b.right).toBeLessThanOrEqual(49 + 0.02);
    expect(b.top).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b.bottom).toBeLessThanOrEqual(19 + 0.02);

    const issues = evaluateDocumentBoundsIssues(store.getState().document);
    expect(issues.paperOverflowIds.size).toBe(0);
    expect(issues.marginOverflowIds.size).toBe(0);
    expect(issues.truncatedTextIds.size).toBe(0);
  });

  it("preserves text_scale_x/y ratios and explicit line breaks without re-wrapping", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 30,
      dpi: 300,
      marginPreset: "small",
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "LINE 1\nLONGER LINE 2",
      font_size_mm: 4,
      text_scale_x: 1.5,
      text_scale_y: 0.8,
      text_box_mode: "fixed_frame_wrap",
      fix_frame_size: true,
      wrap_text: true,
      width_mm: 12,
      height_mm: 10,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    const fitted = getText(store, id);
    expect(fitted.text_scale_x).toBe(1.5);
    expect(fitted.text_scale_y).toBe(0.8);
    expect(fitted.text_box_mode).toBe("free_size");
    expect(fitted.fix_frame_size).toBe(false);
    expect(fitted.wrap_text).toBe(false);
    expect(fitted.content).toBe("LINE 1\nLONGER LINE 2");
  });

  it("fits rotated objects (90 deg and 45 deg) by rotated bounding box inside printable area", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small", // safe [1..79] x [1..23]
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "ROTATE ME",
      font_size_mm: 6,
      x_mm: 30,
      y_mm: 6,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    const designBeforeRotate = getText(store, id);
    const fontAt0 = getEffectiveText(store, id).font_size_mm;

    // Rotate 90 degrees -> effective font shrinks without writing layout back into document
    store.getState().rotateObjects([id], 90);
    const designAt90 = getText(store, id);
    expect(designAt90.auto_fit).toBe(true);
    expect(designAt90.rotation_deg).toBe(90);
    expect(designAt90.font_size_mm).toBe(designBeforeRotate.font_size_mm);
    expect(designAt90.width_mm).toBe(designBeforeRotate.width_mm);
    expect(designAt90.height_mm).toBe(designBeforeRotate.height_mm);
    const at90 = getEffectiveText(store, id);
    expect(at90.font_size_mm).toBeLessThan(fontAt0);
    const b90 = computeRotatedObjectBoundsMm(at90);
    expect(b90.top).toBeCloseTo(1, 1);
    expect(b90.bottom).toBeCloseTo(23, 1);
    expect(b90.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b90.right).toBeLessThanOrEqual(79 + 0.02);

    // Rotate to 45 degrees -> diagonal AABB fits cleanly inside [1..79] x [1..23]
    store.getState().updateObject(id, { rotation_deg: 45 });
    const at45 = getEffectiveText(store, id);
    expect(at45.auto_fit).toBe(true);
    const b45 = computeRotatedObjectBoundsMm(at45);
    expect(b45.top).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b45.bottom).toBeLessThanOrEqual(23 + 0.02);
    expect(b45.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(b45.right).toBeLessThanOrEqual(79 + 0.02);
    expect(evaluateDocumentBoundsIssues(store.getState().document).marginOverflowIds.size).toBe(0);
  });

  it("fills only cross axis on auto-length labels (landscape and portrait) and updates length", () => {
    const landscapeDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small",
    });
    landscapeDoc.canvas.length_mode = "auto";
    const storeL = createUnifiedEditorStore(landscapeDoc);
    const createdL = storeL.getState().createAndAddObject("text", {
      content: "CONTINUOUS TAPE LABEL",
      font_size_mm: 4,
      x_mm: 2,
      y_mm: 5,
    });
    expect(createdL.ok).toBe(true);
    if (!createdL.ok) return;

    storeL.getState().setObjectsAutoFit([createdL.value.id], true);
    const layoutL = resolveEffectiveDocumentLayout(storeL.getState().document);
    const fittedL = layoutL.objectsById.get(createdL.value.id)?.effectiveObject;
    expect(fittedL?.type).toBe("text");
    if (!fittedL) return;
    const bL = computeRotatedObjectBoundsMm(fittedL);
    // Cross axis (Y) fills [1..23]
    expect(bL.top).toBeCloseTo(1, 1);
    expect(bL.bottom).toBeCloseTo(23, 1);
    // Leading edge clamped >= left margin (1mm), effective length auto-expands past 40mm
    expect(bL.left).toBeGreaterThanOrEqual(1 - 0.02);
    expect(layoutL.effectiveDocument.canvas.width_mm).toBeGreaterThan(40);
    expect(evaluateDocumentBoundsIssues(storeL.getState().document).marginOverflowIds.size).toBe(0);

    // Portrait auto-length: cross axis is X, length axis is Y
    const portraitDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 24,
      heightMm: 40,
      dpi: 300,
      marginPreset: "small",
    });
    portraitDoc.canvas.orientation = "portrait";
    portraitDoc.canvas.length_mode = "auto";
    const storeP = createUnifiedEditorStore(portraitDoc);
    const createdP = storeP.getState().createAndAddObject("text", {
      content: "A\nB\nC\nD\nE",
      font_size_mm: 3,
      x_mm: 4,
      y_mm: 2,
    });
    expect(createdP.ok).toBe(true);
    if (!createdP.ok) return;

    storeP.getState().setObjectsAutoFit([createdP.value.id], true);
    const layoutP = resolveEffectiveDocumentLayout(storeP.getState().document);
    const fittedP = layoutP.objectsById.get(createdP.value.id)?.effectiveObject;
    expect(fittedP?.type).toBe("text");
    if (!fittedP) return;
    const bP = computeRotatedObjectBoundsMm(fittedP);
    expect(bP.left).toBeCloseTo(1, 1);
    expect(bP.right).toBeCloseTo(23, 1);
    expect(bP.top).toBeGreaterThanOrEqual(1 - 0.02);
    expect(layoutP.effectiveDocument.canvas.height_mm).toBeGreaterThan(40);
    expect(evaluateDocumentBoundsIssues(storeP.getState().document).marginOverflowIds.size).toBe(0);
  });

  it("recomputes automatically on content, style, canvas, margin, orientation, sequence, datetime, and data-merge changes", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small",
    });
    const store = createUnifiedEditorStore(doc);
    const tRes = store.getState().createAndAddObject("text", {
      content: "{{item}}",
      font_size_mm: 4,
    });
    const dtRes = store.getState().createAndAddObject("datetime", {
      dt_format: "YYYY",
      dt_update_mode: "manual",
      dt_fixed_value: "2026-06-15 00:00:00",
      font_size_mm: 4,
    });
    expect(tRes.ok && dtRes.ok).toBe(true);
    if (!tRes.ok || !dtRes.ok) return;
    const tid = tRes.value.id;
    const dtId = dtRes.value.id;

    const shortCtx = { row: { item: "OK" }, index: 0 };
    store.getState().setTextMeasureContext(shortCtx);
    store.getState().setObjectsAutoFit([tid, dtId], true);
    const shortFont = getEffectiveText(store, tid, shortCtx).font_size_mm;
    const shortDtFont = getEffectiveDateTime(store, dtId, shortCtx).font_size_mm;

    // 1. Switch active data-merge record to a much longer string -> display/export shrinks without mutating document
    const beforeSwitchDoc = JSON.stringify(store.getState().document);
    const longCtx = { row: { item: "LONG MERGED PRODUCT NAME" }, index: 1 };
    store.getState().setTextMeasureContext(longCtx);
    expect(JSON.stringify(store.getState().document)).toBe(beforeSwitchDoc);
    const longEff = getEffectiveText(store, tid, longCtx);
    expect(longEff.font_size_mm).toBeLessThan(shortFont);

    // 2. Datetime format becomes longer -> effective font shrinks
    store.getState().updateObject(dtId, { dt_format: "YYYY-MM-DD HH:mm:ss" });
    expect(getEffectiveDateTime(store, dtId, longCtx).font_size_mm).toBeLessThan(shortDtFont);

    // 3. Letter spacing increase -> shrinks
    const beforeSpace = resolveEffectiveAutoFitTextObject(
      getText(store, tid),
      store.getState().document.canvas,
      longCtx,
    ).font_size_mm;
    store.getState().updateObject(tid, { letter_spacing_mm: 1.5 });
    expect(
      resolveEffectiveAutoFitTextObject(
        getText(store, tid),
        store.getState().document.canvas,
        longCtx,
      ).font_size_mm,
    ).toBeLessThan(beforeSpace);

    // 4. Canvas grows wider -> grows
    const beforeWiden = resolveEffectiveAutoFitTextObject(
      getText(store, tid),
      store.getState().document.canvas,
      longCtx,
    ).font_size_mm;
    store.getState().updateCanvas({ width_mm: 120 });
    expect(
      resolveEffectiveAutoFitTextObject(
        getText(store, tid),
        store.getState().document.canvas,
        longCtx,
      ).font_size_mm,
    ).toBeGreaterThan(beforeWiden);

    // 5. Margins increase -> shrinks
    const beforeMargin = resolveEffectiveAutoFitTextObject(
      getText(store, tid),
      store.getState().document.canvas,
      longCtx,
    ).font_size_mm;
    store.getState().updateCanvas({ margins_mm: { top: 4, bottom: 4, left: 4, right: 4 } });
    expect(
      resolveEffectiveAutoFitTextObject(
        getText(store, tid),
        store.getState().document.canvas,
        longCtx,
      ).font_size_mm,
    ).toBeLessThan(beforeMargin);

    // 6. Orientation flip -> refits inside swapped printable area
    store.getState().updateObject(tid, { letter_spacing_mm: 0 });
    store.getState().updateCanvas({ orientation: "portrait" });
    const flipped = getEffectiveText(store, tid, longCtx);
    const fb = computeRotatedObjectBoundsMm(flipped);
    expect(fb.left).toBeGreaterThanOrEqual(4 - 0.02);
    expect(fb.right).toBeLessThanOrEqual(store.getState().document.canvas.width_mm - 4 + 0.02);

    // 7. Sequence update recomputes effective layout for {{打印序号}} without drifting stored anchor
    store.getState().updateObject(tid, { content: "NO-{{打印序号}}", letter_spacing_mm: 0 });
    store.getState().setTextMeasureContext(null);
    const anchorBeforeSeq = getText(store, tid).auto_fit_anchor;
    store.getState().updateSequence({ enabled: true, start: 1, digits: 2, zero_fill: true });
    const seq2Font = resolveEffectiveAutoFitTextObject(
      getText(store, tid),
      store.getState().document.canvas,
      { sequence: store.getState().document.sequence, index: 0 },
    ).font_size_mm;
    store.getState().updateSequence({ enabled: true, start: 1, digits: 10, zero_fill: true });
    const seq10Font = resolveEffectiveAutoFitTextObject(
      getText(store, tid),
      store.getState().document.canvas,
      { sequence: store.getState().document.sequence, index: 0 },
    ).font_size_mm;
    expect(seq10Font).toBeLessThan(seq2Font);
    expect(getText(store, tid).auto_fit_anchor).toEqual(anchorBeforeSeq);
  });

  it("allows dragging along unfilled axis and snaps back along filled axis", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small", // safe [1..79] x [1..23]
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "AB",
      font_size_mm: 4,
      x_mm: 20,
      y_mm: 5,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    const initial = getText(store, id);
    const initCx = initial.x_mm + initial.width_mm / 2;

    // Drag right along unfilled X axis by +15mm and down along filled Y axis by +8mm
    store.getState().updateObject(id, {
      x_mm: initial.x_mm + 15,
      y_mm: initial.y_mm + 8,
    });
    const moved = getText(store, id);
    expect(moved.auto_fit).toBe(true);
    expect(moved.x_mm + moved.width_mm / 2).toBeCloseTo(initCx + 15, 1);
    // Filled Y axis snapped right back flush to [1..23]
    expect(moved.y_mm).toBeCloseTo(initial.y_mm, 2);
  });

  it("deactivates auto_fit on manual font-size or handle-resize takeover and restores in 1 undo step", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 24,
      dpi: 300,
      marginPreset: "small",
    });
    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "HELLO",
      font_size_mm: 4,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    const fitted = getText(store, id);
    const fittedEff = getEffectiveText(store, id);
    expect(fitted.auto_fit).toBe(true);

    // Manual font-size takeover
    store.getState().updateObject(id, { font_size_mm: 5 });
    const afterFont = getText(store, id);
    expect(afterFont.auto_fit).toBe(false);
    expect(afterFont.font_size_mm).toBe(5);

    // 1-step undo restores auto_fit: true and original effective fitted size
    expect(store.getState().undo().ok).toBe(true);
    const restored1 = getText(store, id);
    const restoredEff1 = getEffectiveText(store, id);
    expect(restored1.auto_fit).toBe(true);
    expect(restoredEff1.font_size_mm).toBe(fittedEff.font_size_mm);

    // Handle-resize takeover (uses resolveTextResizeModePatch) bakes effective font size
    const modePatch = resolveTextResizeModePatch(restored1, {
      widthChanged: true,
      heightChanged: false,
    });
    expect(modePatch.auto_fit).toBe(false);
    expect(modePatch.fix_frame_size).toBe(true);
    store.getState().updateObjects([
      {
        id,
        patch: {
          ...modePatch,
          width_mm: 30,
          height_mm: restoredEff1.height_mm,
        },
      },
    ]);
    const afterResize = getText(store, id);
    expect(afterResize.auto_fit).toBe(false);
    expect(afterResize.width_mm).toBe(30);
    expect(afterResize.font_size_mm).toBe(fittedEff.font_size_mm);

    // 1-step undo restores auto_fit: true
    expect(store.getState().undo().ok).toBe(true);
    const restored2 = getText(store, id);
    expect(restored2.auto_fit).toBe(true);
    expect(getEffectiveText(store, id).width_mm).toBe(fittedEff.width_mm);
  });

  it("clamps cleanly at font size min (0.5mm) and max (200mm / drag_box.max_font_size_mm) without error", () => {
    // Upper limit: 200mm on large valid label
    const giantDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 300,
      heightMm: 300,
      dpi: 150,
      marginPreset: "none",
    });
    const storeG = createUnifiedEditorStore(giantDoc);
    const gRes = storeG.getState().createAndAddObject("text", { content: "A", font_size_mm: 10 });
    expect(gRes.ok).toBe(true);
    if (!gRes.ok) return;
    storeG.getState().setObjectsAutoFit([gRes.value.id], true);
    expect(getEffectiveText(storeG, gRes.value.id).font_size_mm).toBe(200);

    // drag_box.max_font_size_mm limit while stripping conflicting max_text_width_mm
    const cappedDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 80,
      heightMm: 30,
      dpi: 300,
      marginPreset: "small",
    });
    const storeC = createUnifiedEditorStore(cappedDoc);
    const cRes = storeC.getState().createAndAddObject("text", {
      content: "CAP",
      font_size_mm: 4,
      drag_box: { max_font_size_mm: 8, max_text_width_mm: 5, variable_length: true },
    });
    expect(cRes.ok).toBe(true);
    if (!cRes.ok) return;
    storeC.getState().setObjectsAutoFit([cRes.value.id], true);
    const cappedDesign = getText(storeC, cRes.value.id);
    const capped = getEffectiveText(storeC, cRes.value.id);
    expect(capped.font_size_mm).toBe(8);
    expect(cappedDesign.drag_box).toEqual({ max_font_size_mm: 8 });

    // Lower limit: 0.5mm on tiny label with huge string
    const tinyDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 15,
      heightMm: 6,
      dpi: 300,
      marginPreset: "small",
    });
    const storeT = createUnifiedEditorStore(tinyDoc);
    const tRes = storeT.getState().createAndAddObject("text", {
      content: "X".repeat(120),
      font_size_mm: 4,
    });
    expect(tRes.ok).toBe(true);
    if (!tRes.ok) return;
    const res = storeT.getState().setObjectsAutoFit([tRes.value.id], true);
    expect(res.ok).toBe(true);
    expect(getEffectiveText(storeT, tRes.value.id).font_size_mm).toBe(0.5);
  });

  it("resolves per-record auto-fit independently for batch export and excludes arc/table texts", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 20,
      dpi: 300,
      marginPreset: "small",
    });
    const store = createUnifiedEditorStore(doc);
    const tRes = store.getState().createAndAddObject("text", {
      content: "{{sku}}",
      font_size_mm: 4,
      auto_fit: true,
    });
    const arcRes = store.getState().createAndAddObject("text", {
      content: "ARC",
      text_path: "arc",
      font_size_mm: 4,
    });
    expect(tRes.ok && arcRes.ok).toBe(true);
    if (!tRes.ok || !arcRes.ok) return;

    // Arc text is ineligible
    expect(store.getState().setObjectsAutoFit([arcRes.value.id], true).ok).toBe(false);
    expect(isAutoFitActive(getText(store, arcRes.value.id))).toBe(false);
    expect(computeAutoFitTextLayout(getText(store, arcRes.value.id), doc.canvas)).toBeNull();

    const curDoc = store.getState().document;
    const rec0 = resolveAutoFitObjectsInDocument(curDoc, { row: { sku: "A1" }, index: 0 });
    const rec1 = resolveAutoFitObjectsInDocument(curDoc, {
      row: { sku: "SKU-2026-LONGER-ITEM-001" },
      index: 1,
    });
    const o0 = rec0.objects.find((o) => o.id === tRes.value.id) as UnifiedTextObject;
    const o1 = rec1.objects.find((o) => o.id === tRes.value.id) as UnifiedTextObject;
    expect(o0.font_size_mm).toBeGreaterThan(o1.font_size_mm);

    const eff = resolveEffectiveAutoFitTextObject(getText(store, tRes.value.id), curDoc.canvas, {
      row: { sku: "A1" },
      index: 0,
    });
    expect(eff.font_size_mm).toBe(o0.font_size_mm);
  });

  it("B3: browsing data records never mutates document, anchor, dirty state, history, or per-record output", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20,
      dpi: 300,
      marginPreset: "small",
    });
    const store = createUnifiedEditorStore(doc);
    store.getState().setTextMeasureContext({ row: { col: "X" }, index: 0 });
    const created = store.getState().createAndAddObject("text", {
      content: "{{col}}",
      font_size_mm: 4,
      x_mm: 40,
      y_mm: 6,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    store.getState().setObjectsAutoFit([id], true);
    // Position the auto-fit text toward the right on record 0 ("X")
    const afterEnable = getText(store, id);
    store.getState().updateObject(id, { x_mm: 38.045 });
    store.getState().markSaved();

    const baselineDocJson = JSON.stringify(store.getState().document);
    const baselineRevision = store.getState().revision;
    const baselinePastLen = store.getState().past.length;
    const baselineRec0 = resolveEffectiveAutoFitTextObject(
      getText(store, id),
      store.getState().document.canvas,
      { row: { col: "X" }, index: 0 },
    );
    const baselineRec1 = resolveEffectiveAutoFitTextObject(
      getText(store, id),
      store.getState().document.canvas,
      { row: { col: "W".repeat(16) }, index: 1 },
    );

    // Shuffle browsing across long and short records repeatedly
    const sequence = [
      { row: { col: "W".repeat(16) }, index: 1 },
      { row: { col: "X" }, index: 0 },
      { row: { col: "M".repeat(24) }, index: 2 },
      { row: { col: "W".repeat(16) }, index: 1 },
      { row: { col: "X" }, index: 0 },
    ];
    const seenFonts: number[] = [];
    for (const ctx of sequence) {
      store.getState().setTextMeasureContext(ctx);
      const eff = resolveEffectiveDocumentLayout(store.getState().document, ctx).objectsById.get(
        id,
      )?.effectiveObject;
      if (eff?.type === "text") seenFonts.push(eff.font_size_mm);
    }
    expect(seenFonts).toHaveLength(sequence.length);
    // Effective layout varies by record (short "X" > long "W"*16 > longer "M"*24)
    expect(seenFonts[1]).toBeGreaterThan(seenFonts[0] ?? 0);
    expect(seenFonts[0]).toBeGreaterThan(seenFonts[2] ?? 0);

    // Document, revision, dirty state, and undo history must be strictly unchanged
    expect(JSON.stringify(store.getState().document)).toBe(baselineDocJson);
    expect(store.getState().revision).toBe(baselineRevision);
    expect(store.getState().past.length).toBe(baselinePastLen);
    expect(store.getState().savedFingerprint).toBeTruthy();

    // Per-record effective output must be bit-for-bit identical regardless of browse order
    const afterRec0 = resolveEffectiveAutoFitTextObject(
      getText(store, id),
      store.getState().document.canvas,
      { row: { col: "X" }, index: 0 },
    );
    const afterRec1 = resolveEffectiveAutoFitTextObject(
      getText(store, id),
      store.getState().document.canvas,
      { row: { col: "W".repeat(16) }, index: 1 },
    );
    expect(afterRec0.x_mm).toBe(baselineRec0.x_mm);
    expect(afterRec0.y_mm).toBe(baselineRec0.y_mm);
    expect(afterRec0.width_mm).toBe(baselineRec0.width_mm);
    expect(afterRec0.height_mm).toBe(baselineRec0.height_mm);
    expect(afterRec0.font_size_mm).toBe(baselineRec0.font_size_mm);
    expect(afterRec1.x_mm).toBe(baselineRec1.x_mm);
    expect(afterRec1.font_size_mm).toBe(baselineRec1.font_size_mm);
    expect(afterEnable.auto_fit).toBe(true);

    // Dragging along unfilled Y while viewing X-filled long record preserves X anchor for short record
    const longCtx = { row: { col: "W".repeat(16) }, index: 1 };
    store.getState().setTextMeasureContext(longCtx);
    const beforeDrag = getText(store, id);
    const savedAnchorX = beforeDrag.auto_fit_anchor?.x_mm;
    store.getState().updateObject(id, {
      x_mm: beforeDrag.x_mm + 4, // filled X ignores drag
      y_mm: beforeDrag.y_mm + 3, // unfilled Y updates Y anchor
    });
    const afterDrag = getText(store, id);
    expect(afterDrag.auto_fit_anchor?.x_mm).toBe(savedAnchorX);
    const rec0AfterYDrag = resolveEffectiveAutoFitTextObject(
      afterDrag,
      store.getState().document.canvas,
      { row: { col: "X" }, index: 0 },
    );
    expect(rec0AfterYDrag.x_mm).toBe(baselineRec0.x_mm);

    // Disabling auto_fit while viewing long record bakes its active font size and box, undo restores anchor
    const activeLong = resolveEffectiveAutoFitTextObject(
      afterDrag,
      store.getState().document.canvas,
      longCtx,
    );
    store.getState().setObjectsAutoFit([id], false);
    const disabled = getText(store, id);
    expect(disabled.auto_fit).toBe(false);
    expect(disabled.auto_fit_anchor).toBeUndefined();
    expect(disabled.font_size_mm).toBeCloseTo(activeLong.font_size_mm, 3);
    expect(disabled.width_mm).toBeCloseTo(activeLong.width_mm, 2);

    store.getState().undo();
    const restored = getText(store, id);
    expect(restored.auto_fit).toBe(true);
    expect(restored.auto_fit_anchor).toEqual(afterDrag.auto_fit_anchor);
  });
});
