import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import {
  EPSON_CAPS_24,
  EPSON_PROFILE_24,
  FULL_CATALOG,
} from "./unified-media-boundary-fixtures.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
  resolveEditingMedia,
  resolveUnifiedSafeAreaBoxMm,
} from "./unified-media-catalog.ts";
import { createUnifiedEditorStore } from "./unified-store.ts";
import { resolveEffectiveAutoFitTextObject } from "./unified-text-autofit.ts";
import { evaluateDocumentBoundsIssues } from "./unified-text-bounds.ts";

describe("cross-tape recentering on consumable width change (1 atomic undoable step)", () => {
  it("recenters landscape template content (including locked, rotated, table, guide_region, cut_line) and restores everything in 1 undo step", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44,
      heightMm: 7,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 0, right: 2, bottom: 0, left: 2 };
    doc.canvas.margin_uniform = false;
    doc.canvas.margin_preset = "custom";
    doc.guide_regions = [{ x_mm: 2, y_mm: 0.3, width_mm: 40, height_mm: 6.4, name: "safe" }];
    doc.canvas.cut_lines = [
      { id: "cut-1", shape: "rectangle", x_mm: 4, y_mm: 0.5, width_mm: 36, height_mm: 6 },
    ];

    const store = createUnifiedEditorStore(doc);
    store.getState().createAndAddObject("text", {
      x_mm: 9.2,
      y_mm: 0.3,
      width_mm: 17,
      height_mm: 6.4,
      font_size_mm: 3.6,
      content: "灭火器",
    });
    store.getState().createAndAddObject("shape", {
      x_mm: 28,
      y_mm: 1.5,
      width_mm: 4,
      height_mm: 4,
      rotation_deg: 45,
      locked: true,
    });
    store.getState().addTable({ rows: 1, columns: 2, x_mm: 2, y_mm: 1, width_mm: 6, height_mm: 5 });

    const beforeDoc = store.getState().document;
    const beforePast = store.getState().past.length;
    const beforeObjs = beforeDoc.objects.map((o) => ({
      id: o.id,
      x: o.x_mm,
      y: o.y_mm,
      w: o.width_mm,
      h: o.height_mm,
    }));
    const beforeTable = { ...beforeDoc.table_groups[0] };

    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: beforeDoc,
    });
    const opt24 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 24);
    if (!opt24) throw new Error("expected Epson 24 mm");
    const patch24 = buildCanvasPatchForMediaOption({
      doc: beforeDoc,
      option: opt24,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: true,
    });

    const applied = store.getState().applyDevicePaperSync(patch24, { recenterCrossAxis: true });
    expect(applied.ok).toBe(true);
    expect(store.getState().past.length).toBe(beforePast + 1);

    const afterDoc = store.getState().document;
    expect(afterDoc.canvas.height_mm).toBeCloseTo(20.32, 2);
    expect(afterDoc.canvas.margins_mm).toEqual({ top: 1, right: 2, bottom: 1, left: 2 });

    // Original content span in Y: min=0.3, max=6.7 (center=3.5).
    // New safe area center in Y: 1 + (20.32 - 2)/2 = 10.16 -> deltaY = +6.66 mm.
    const expectedDeltaY = 20.32 / 2 - 3.5;
    for (let i = 0; i < beforeObjs.length; i += 1) {
      const prev = beforeObjs[i];
      const next = afterDoc.objects[i];
      if (!prev || !next) continue;
      expect(next.x_mm).toBeCloseTo(prev.x, 3);
      expect(next.width_mm).toBeCloseTo(prev.w, 3);
      expect(next.height_mm).toBeCloseTo(prev.h, 3);
      expect(next.y_mm).toBeCloseTo(prev.y + expectedDeltaY, 2);
    }
    expect(afterDoc.table_groups[0]?.x_mm).toBeCloseTo(beforeTable.x_mm ?? 0, 3);
    expect(afterDoc.table_groups[0]?.y_mm).toBeCloseTo((beforeTable.y_mm ?? 0) + expectedDeltaY, 2);
    expect(afterDoc.guide_regions[0]?.y_mm).toBeCloseTo(0.3 + expectedDeltaY, 2);
    expect(afterDoc.canvas.cut_lines?.[0]?.y_mm).toBeCloseTo(0.5 + expectedDeltaY, 2);

    // 1-step Undo restores BOTH canvas geometry/margins AND exact pre-switch coordinates
    const undoRes = store.getState().undo();
    expect(undoRes.ok).toBe(true);
    const undoneDoc = store.getState().document;
    expect(undoneDoc.canvas.height_mm).toBeCloseTo(7, 2);
    expect(undoneDoc.canvas.margins_mm).toEqual({ top: 0, right: 2, bottom: 0, left: 2 });
    for (let i = 0; i < beforeObjs.length; i += 1) {
      expect(undoneDoc.objects[i]?.y_mm).toBeCloseTo(beforeObjs[i]?.y ?? 0, 3);
      expect(undoneDoc.objects[i]?.x_mm).toBeCloseTo(beforeObjs[i]?.x ?? 0, 3);
    }
    expect(undoneDoc.guide_regions[0]?.y_mm).toBeCloseTo(0.3, 3);

    // 1-step Redo re-applies BOTH
    const redoRes = store.getState().redo();
    expect(redoRes.ok).toBe(true);
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(20.32, 2);
    expect(store.getState().document.objects[0]?.y_mm).toBeCloseTo(
      (beforeObjs[0]?.y ?? 0) + expectedDeltaY,
      2,
    );
  });

  it("recenters portrait documents along X while keeping feed Y untouched", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 10.16,
      heightMm: 60,
      dpi: 300,
      orientation: "portrait",
    });
    doc.canvas.margins_mm = { top: 2, right: 1, bottom: 2, left: 1 };

    const store = createUnifiedEditorStore(doc);
    store.getState().createAndAddObject("text", {
      x_mm: 1.5,
      y_mm: 12,
      width_mm: 7,
      height_mm: 15,
      content: "竖排",
    });

    const curDoc = store.getState().document;
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: curDoc,
    });
    const opt24 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 24);
    if (!opt24) throw new Error("expected Epson 24 mm");
    const patch24 = buildCanvasPatchForMediaOption({
      doc: curDoc,
      option: opt24,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: true,
    });

    const res = store.getState().applyDevicePaperSync(patch24, { recenterCrossAxis: true });
    expect(res.ok).toBe(true);

    const next = store.getState().document;
    expect(next.canvas.width_mm).toBeCloseTo(20.32, 2);
    expect(next.canvas.height_mm).toBeCloseTo(60, 2);
    // Original X span [1.5, 8.5] (center 5.0); new X center 10.16 -> deltaX = +5.16 -> x = 6.66
    expect(next.objects[0]?.x_mm).toBeCloseTo(6.66, 2);
    expect(next.objects[0]?.y_mm).toBeCloseTo(12, 3);
    expect(next.objects[0]?.width_mm).toBeCloseTo(7, 3);
    expect(next.objects[0]?.height_mm).toBeCloseTo(15, 3);
  });

  it("recomputes auto_fit text against the corrected printable safe area after switching tape width and restores in 1 undo step", () => {
    // 1. Built-in 0-cross template with auto_fit text switched to Epson 12 mm & 36 mm
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44,
      heightMm: 7,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 0, right: 2, bottom: 0, left: 2 };
    doc.canvas.margin_uniform = false;
    doc.canvas.margin_preset = "custom";

    const store = createUnifiedEditorStore(doc);
    const created = store.getState().createAndAddObject("text", {
      content: "灭火器",
      font_size_mm: 3.5,
    });
    if (!created.ok) throw new Error("failed to add text");
    store.getState().setObjectsAutoFit([created.value.id], true);

    const beforeDoc = store.getState().document;
    const beforeText = beforeDoc.objects[0];
    if (beforeText?.type !== "text") throw new Error("expected text");
    const beforeFont = beforeText.font_size_mm;
    const beforeAnchor = beforeText.auto_fit_anchor ? { ...beforeText.auto_fit_anchor } : undefined;

    const epsonCat = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: beforeDoc,
    });
    const opt12 = epsonCat.options.find((o) => o.kind === "tape" && o.widthMm === 12);
    const opt36 = epsonCat.options.find((o) => o.kind === "tape" && o.widthMm === 36);
    if (!opt12 || !opt36) throw new Error("expected Epson 12/36 mm");

    const patch12 = buildCanvasPatchForMediaOption({
      doc: beforeDoc,
      option: opt12,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: true,
    });
    store.getState().applyDevicePaperSync(patch12, { recenterCrossAxis: true });

    const doc12 = store.getState().document;
    const text12 = doc12.objects[0];
    if (text12?.type !== "text") throw new Error("expected text after 12mm");
    const cat12 = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: doc12,
    });
    const resolved12 = resolveEditingMedia({
      doc: doc12,
      catalog: cat12,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
    });
    const safe12 = resolveUnifiedSafeAreaBoxMm(
      doc12,
      resolved12.editingCapabilities,
      resolved12.editingProfile,
    );
    expect(safe12.y_mm).toBeCloseTo(1, 2);
    expect(safe12.height_mm).toBeCloseTo(8.16, 2);
    // Anchor model: tape switch updates auto_fit_anchor without overwriting stored font/box,
    // and the effective resolved layout fits strictly inside [2..42] x [1..9.16].
    expect(text12.font_size_mm).toBeCloseTo(beforeFont, 3);
    expect(text12.auto_fit_anchor?.y_mm).toBeCloseTo(safe12.y_mm + safe12.height_mm / 2, 2);
    const eff12 = resolveEffectiveAutoFitTextObject(text12, doc12.canvas, {
      safeAreaMarginsMm: safe12.guide,
      colorMode: doc12.color_mode,
    });
    expect(eff12.y_mm).toBeGreaterThanOrEqual(safe12.y_mm - 0.05);
    expect(eff12.y_mm + eff12.height_mm).toBeLessThanOrEqual(safe12.y_mm + safe12.height_mm + 0.05);
    expect(eff12.x_mm).toBeGreaterThanOrEqual(safe12.x_mm - 0.05);
    expect(eff12.x_mm + eff12.width_mm).toBeLessThanOrEqual(safe12.x_mm + safe12.width_mm + 0.05);
    expect(evaluateDocumentBoundsIssues(doc12).marginOverflowIds.size).toBe(0);

    // Widen to 36 mm (printable 30.48 mm, safe height 28.48 mm) -> effective font grows strictly inside safe area
    const patch36 = buildCanvasPatchForMediaOption({
      doc: doc12,
      option: opt36,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
    });
    store.getState().applyDevicePaperSync(patch36, { recenterCrossAxis: true });
    const doc36 = store.getState().document;
    const text36 = doc36.objects[0];
    if (text36?.type !== "text") throw new Error("expected text after 36mm");
    expect(text36.font_size_mm).toBeCloseTo(beforeFont, 3);
    expect(text36.auto_fit_anchor?.y_mm).toBeCloseTo(15.24, 2);
    const eff36 = resolveEffectiveAutoFitTextObject(text36, doc36.canvas, {
      colorMode: doc36.color_mode,
    });
    expect(eff36.font_size_mm).toBeGreaterThan(eff12.font_size_mm);
    expect(eff36.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(eff36.y_mm + eff36.height_mm).toBeLessThanOrEqual(29.48 + 0.05);
    expect(evaluateDocumentBoundsIssues(doc36).marginOverflowIds.size).toBe(0);

    // 2. Switch to Brother QL 29 mm (25.91 mm height, 2.97 mm hardware feed floor) -> honors feed floor
    const qlCat = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 62 },
      capabilities: { native: true, adapter: "brother_ql", model: "QL-820NWB" },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc: doc36,
    });
    const ql29 = qlCat.options.find((o) => o.mediaCode === "29");
    if (!ql29) throw new Error("expected QL 29 mm");
    const patchQl29 = buildCanvasPatchForMediaOption({
      doc: doc36,
      option: ql29,
      capabilities: { native: true, adapter: "brother_ql", model: "QL-820NWB" },
      loadedProfile: null,
      colorMode: "monochrome",
    });
    store.getState().applyDevicePaperSync(patchQl29, { recenterCrossAxis: true });
    const docQl29 = store.getState().document;
    const textQl29 = docQl29.objects[0];
    if (textQl29?.type !== "text") throw new Error("expected text after QL 29mm");
    expect(docQl29.canvas.margins_mm.left).toBeCloseTo(2.97, 2);
    const effQl29 = resolveEffectiveAutoFitTextObject(textQl29, docQl29.canvas, {
      colorMode: docQl29.color_mode,
    });
    expect(effQl29.x_mm).toBeGreaterThanOrEqual(2.97 - 0.05);
    expect(effQl29.x_mm + effQl29.width_mm).toBeLessThanOrEqual(
      docQl29.canvas.width_mm - 2.97 + 0.05,
    );
    expect(evaluateDocumentBoundsIssues(docQl29).marginOverflowIds.size).toBe(0);

    // 3. Undo steps restore previous states cleanly (QL 29 -> Epson 36 -> Epson 12 -> original 7mm)
    store.getState().undo();
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(30.48, 2);
    store.getState().undo();
    expect(store.getState().document.canvas.height_mm).toBeCloseTo(10.16, 2);
    store.getState().undo();
    const restored = store.getState().document;
    expect(restored.canvas.height_mm).toBeCloseTo(7, 2);
    const restoredText = restored.objects[0];
    if (restoredText?.type !== "text") throw new Error("expected restored text");
    expect(restoredText.font_size_mm).toBeCloseTo(beforeFont, 3);
    expect(restoredText.auto_fit_anchor).toEqual(beforeAnchor);
  });

  function switchEpsonTapeWidth(
    store: ReturnType<typeof createUnifiedEditorStore>,
    widthMm: number,
  ) {
    const curDoc = store.getState().document;
    const cat = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: curDoc,
    });
    const opt = cat.options.find((o) => o.kind === "tape" && o.widthMm === widthMm);
    if (!opt) throw new Error(`expected Epson ${String(widthMm)} mm`);
    const built = buildProfileForMediaOption({
      option: opt,
      capabilities: EPSON_CAPS_24,
      baseProfile: EPSON_PROFILE_24,
      doc: curDoc,
    });
    const patch = buildCanvasPatchForMediaOption({
      doc: curDoc,
      option: opt,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
    });
    return store.getState().applyDevicePaperSync(patch, {
      recenterCrossAxis: true,
      capabilities: built.capabilities,
      profile: built.profile,
    });
  }

  function makeEpson24Store() {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 360,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.canvas.margin_uniform = true;
    doc.canvas.margin_preset = "small";
    const store = createUnifiedEditorStore(doc);
    store.getState().setEditingMediaContext({
      capabilities: EPSON_CAPS_24,
      profile: EPSON_PROFILE_24,
    });
    return store;
  }

  it("Blocker 2 repro: auto-fit text + small shape (y=2, h=3) on 24 mm -> 12 mm keeps shape inside [1..9.16] with 1-step undo/redo", () => {
    const store = makeEpson24Store();
    const textRes = store.getState().createAndAddObject("text", {
      content: "ABC",
      x_mm: 10,
      y_mm: 2,
      font_size_mm: 6,
    });
    if (!textRes.ok) throw new Error("failed to add text");
    store.getState().setObjectsAutoFit([textRes.value.id], true);
    const shapeRes = store.getState().createAndAddObject("shape", {
      x_mm: 2,
      y_mm: 2,
      width_mm: 4,
      height_mm: 3,
      shape_kind: "rect",
    });
    if (!shapeRes.ok) throw new Error("failed to add shape");

    const beforePast = store.getState().past.length;
    const beforeShapeY = store
      .getState()
      .document.objects.find((o) => o.id === shapeRes.value.id)?.y_mm;
    const beforeFont = (
      store.getState().document.objects.find((o) => o.id === textRes.value.id) as {
        font_size_mm?: number;
      }
    )?.font_size_mm;

    const switched = switchEpsonTapeWidth(store, 12);
    expect(switched.ok).toBe(true);
    expect(store.getState().past.length).toBe(beforePast + 1);

    const doc12 = store.getState().document;
    const shape12 = doc12.objects.find((o) => o.id === shapeRes.value.id);
    const text12 = doc12.objects.find((o) => o.id === textRes.value.id);
    expect(shape12).toBeDefined();
    expect(text12).toBeDefined();
    if (!shape12 || !text12) return;

    // Safe area on 12 mm Epson tape with 1 mm margins is y in [1.0, 9.16]
    expect(shape12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(shape12.y_mm + shape12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
    expect(text12.type === "text" && text12.font_size_mm).toBeCloseTo(beforeFont ?? 0, 3);
    const effText12 = resolveEffectiveAutoFitTextObject(text12, doc12.canvas, {
      colorMode: doc12.color_mode,
    });
    expect(effText12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(effText12.y_mm + effText12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
    expect(evaluateDocumentBoundsIssues(doc12).paperOverflowIds.size).toBe(0);
    expect(evaluateDocumentBoundsIssues(doc12).marginOverflowIds.size).toBe(0);

    // 1-step Undo restores exact pre-switch state
    expect(store.getState().undo().ok).toBe(true);
    const undone = store.getState().document;
    expect(undone.canvas.height_mm).toBeCloseTo(20.32, 2);
    expect(undone.objects.find((o) => o.id === shapeRes.value.id)?.y_mm).toBeCloseTo(
      beforeShapeY ?? 0,
      3,
    );
    expect(
      (undone.objects.find((o) => o.id === textRes.value.id) as { font_size_mm?: number })
        ?.font_size_mm,
    ).toBeCloseTo(beforeFont ?? 0, 3);

    // 1-step Redo reproduces exact 12 mm state
    expect(store.getState().redo().ok).toBe(true);
    const redoneShape = store.getState().document.objects.find((o) => o.id === shapeRes.value.id);
    expect(redoneShape?.y_mm).toBeCloseTo(shape12.y_mm, 3);
  });

  it("Blocker 2: covers bottom-placed shape + auto-fit, shapes only, spread shapes, shape + normal text, multiple auto-fit texts, narrow->wide, locked/grouped/rotated, tables, and oversized overflow", () => {
    // 1. Auto-fit text + shape near bottom (y=15, h=3) on 24 mm -> 12 mm -> 24 mm
    {
      const store = makeEpson24Store();
      const t = store.getState().createAndAddObject("text", { content: "HI", font_size_mm: 5 });
      if (!t.ok) throw new Error("add text");
      store.getState().setObjectsAutoFit([t.value.id], true);
      const s = store.getState().createAndAddObject("shape", {
        x_mm: 40,
        y_mm: 15,
        width_mm: 5,
        height_mm: 3,
      });
      if (!s.ok) throw new Error("add shape");

      switchEpsonTapeWidth(store, 12);
      const d12 = store.getState().document;
      const s12 = d12.objects.find((o) => o.id === s.value.id);
      expect(s12).toBeDefined();
      if (!s12) throw new Error("missing s12");
      expect(s12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(s12.y_mm + s12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
      expect(evaluateDocumentBoundsIssues(d12).marginOverflowIds.size).toBe(0);

      // Narrow -> wide (12 mm -> 36 mm) keeps both centered inside [1..29.48]
      switchEpsonTapeWidth(store, 36);
      const d36 = store.getState().document;
      const s36 = d36.objects.find((o) => o.id === s.value.id);
      expect(s36).toBeDefined();
      if (!s36) throw new Error("missing s36");
      expect(s36.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(s36.y_mm + s36.height_mm).toBeLessThanOrEqual(29.48 + 0.05);
      expect(evaluateDocumentBoundsIssues(d36).marginOverflowIds.size).toBe(0);
    }

    // 2. Shapes only: two widely spread 2 mm shapes (y=2..4 & y=16..18) + oversized 14 mm shape
    {
      const store = makeEpson24Store();
      const sTop = store.getState().createAndAddObject("shape", {
        x_mm: 4,
        y_mm: 2,
        width_mm: 4,
        height_mm: 2,
      });
      const sBot = store.getState().createAndAddObject("shape", {
        x_mm: 14,
        y_mm: 16,
        width_mm: 4,
        height_mm: 2,
      });
      const sBig = store.getState().createAndAddObject("shape", {
        x_mm: 26,
        y_mm: 3,
        width_mm: 6,
        height_mm: 14,
      });
      if (!sTop.ok || !sBot.ok || !sBig.ok) throw new Error("add shapes");

      switchEpsonTapeWidth(store, 12);
      const d12 = store.getState().document;
      const top12 = d12.objects.find((o) => o.id === sTop.value.id);
      const bot12 = d12.objects.find((o) => o.id === sBot.value.id);
      if (!top12 || !bot12) throw new Error("missing top12/bot12");
      expect(top12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(top12.y_mm + top12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
      expect(bot12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(bot12.y_mm + bot12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
      // Oversized 14 mm shape truthfully reports overflow while small shapes do NOT
      const eval12 = evaluateDocumentBoundsIssues(d12);
      expect(eval12.paperOverflowIds.has(sBig.value.id)).toBe(true);
      expect(eval12.paperOverflowIds.has(sTop.value.id)).toBe(false);
      expect(eval12.marginOverflowIds.has(sTop.value.id)).toBe(false);
      expect(eval12.paperOverflowIds.has(sBot.value.id)).toBe(false);
      expect(eval12.marginOverflowIds.has(sBot.value.id)).toBe(false);
    }

    // 3. Shape + normal text + multiple auto-fit texts (one short cross-filling, one long X-filling)
    {
      const store = makeEpson24Store();
      const af1 = store.getState().createAndAddObject("text", { content: "A", font_size_mm: 5 });
      const af2 = store.getState().createAndAddObject("text", {
        content: "VERY LONG PRODUCT LABEL CODE 987654321",
        font_size_mm: 3,
      });
      const normalTxt = store.getState().createAndAddObject("text", {
        content: "Note",
        x_mm: 4,
        y_mm: 14,
        font_size_mm: 2.5,
      });
      const sh = store.getState().createAndAddObject("shape", {
        x_mm: 40,
        y_mm: 2,
        width_mm: 4,
        height_mm: 3,
      });
      if (!af1.ok || !af2.ok || !normalTxt.ok || !sh.ok) throw new Error("add mixed");
      store.getState().setObjectsAutoFit([af1.value.id, af2.value.id], true);

      switchEpsonTapeWidth(store, 12);
      const d12 = store.getState().document;
      const eval12 = evaluateDocumentBoundsIssues(d12);
      expect(eval12.paperOverflowIds.size).toBe(0);
      expect(eval12.marginOverflowIds.size).toBe(0);
    }

    // 4. Locked, grouped, rotated (45° 4x4 mm -> span 5.66 <= 8.16), and fitting table
    {
      const store = makeEpson24Store();
      const locked = store.getState().createAndAddObject("shape", {
        x_mm: 2,
        y_mm: 14,
        width_mm: 4,
        height_mm: 3,
        locked: true,
      });
      const g1 = store.getState().createAndAddObject("shape", {
        x_mm: 10,
        y_mm: 2,
        width_mm: 4,
        height_mm: 2,
      });
      const g2 = store.getState().createAndAddObject("shape", {
        x_mm: 10,
        y_mm: 5,
        width_mm: 4,
        height_mm: 2,
      });
      const rot = store.getState().createAndAddObject("shape", {
        x_mm: 20,
        y_mm: 12,
        width_mm: 4,
        height_mm: 4,
        rotation_deg: 45,
      });
      const tbl = store.getState().addTable({
        rows: 1,
        columns: 2,
        x_mm: 30,
        y_mm: 2,
        width_mm: 12,
        height_mm: 5,
      });
      if (!locked.ok || !g1.ok || !g2.ok || !rot.ok || !tbl.ok) throw new Error("add complex");
      store.getState().createGroup([g1.value.id, g2.value.id]);

      switchEpsonTapeWidth(store, 12);
      const d12 = store.getState().document;
      const eval12 = evaluateDocumentBoundsIssues(d12);
      expect(eval12.paperOverflowIds.size).toBe(0);
      expect(eval12.marginOverflowIds.size).toBe(0);
      // Group internal vertical gap (3 mm center-to-center) is preserved intact
      const ng1 = d12.objects.find((o) => o.id === g1.value.id);
      const ng2 = d12.objects.find((o) => o.id === g2.value.id);
      if (!ng1 || !ng2) throw new Error("missing group members");
      expect(ng2.y_mm - ng1.y_mm).toBeCloseTo(3, 2);
      // Table group and its cells stay aligned
      const nt = d12.table_groups[0];
      if (!nt) throw new Error("missing table group");
      const cellRects = d12.objects.filter(
        (o) => o.table_group === nt.id && o.type === "shape" && o.shape_kind === "rect",
      );
      expect(cellRects.length).toBeGreaterThan(0);
      for (const c of cellRects) {
        expect(c.y_mm).toBeGreaterThanOrEqual(nt.y_mm - 0.05);
        expect(c.y_mm + c.height_mm).toBeLessThanOrEqual(nt.y_mm + nt.height_mm + 0.05);
      }
    }

    // 5. Portrait: auto-fit text + small shape on 24 mm -> 12 mm keeps shape inside cross X safe area
    {
      const store = makeEpson24Store();
      store.getState().updateCanvas({ orientation: "portrait" });
      const txt = store.getState().createAndAddObject("text", {
        content: "PORTRAIT",
        x_mm: 2,
        y_mm: 8,
        font_size_mm: 4,
      });
      const sh = store.getState().createAndAddObject("shape", {
        x_mm: 2,
        y_mm: 36,
        width_mm: 3,
        height_mm: 4,
      });
      if (!txt.ok || !sh.ok) throw new Error("add portrait objects");
      store.getState().setObjectsAutoFit([txt.value.id], true);

      switchEpsonTapeWidth(store, 12);
      const d12 = store.getState().document;
      const sh12 = d12.objects.find((o) => o.id === sh.value.id);
      if (!sh12) throw new Error("missing portrait shape");
      expect(sh12.x_mm).toBeGreaterThanOrEqual(1 - 0.05);
      expect(sh12.x_mm + sh12.width_mm).toBeLessThanOrEqual(9.16 + 0.05);
      expect(evaluateDocumentBoundsIssues(d12).marginOverflowIds.size).toBe(0);
    }
  });
});
