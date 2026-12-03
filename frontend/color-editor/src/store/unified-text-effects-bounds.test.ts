import { describe, expect, it } from "vitest";
import * as M from "../model/index.ts";
import { resolveEffectiveDocumentLayout } from "./unified-effective-layout.ts";
import { createUnifiedEditorStore } from "./unified-store.ts";
import { computeAutoFitTextLayout } from "./unified-text-autofit.ts";
import { evaluateDocumentBoundsIssues } from "./unified-text-bounds.ts";
import {
  computeTextOccupiedBoundsMm,
  hasExpandingTextEffects,
} from "./unified-text-effects-bounds.ts";

function makeDoc(colorMode: M.UnifiedColorMode): M.UnifiedDocument {
  const doc = M.createDefaultUnifiedDocument({
    colorMode,
    widthMm: 65,
    heightMm: 18,
    dpi: 300,
    marginPreset: "none",
    bleedMm: 0,
  });
  doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
  return doc;
}

describe("unified text effects occupied bounds (auto-fit & overflow parity)", () => {
  it("shrinks auto-fit font to fit 4mm stroke inside printable area in bicolor and full_color", () => {
    for (const colorMode of ["bicolor_black_red", "full_color"] as const) {
      const baseStore = createUnifiedEditorStore(makeDoc(colorMode));
      const plainRes = baseStore.getState().createAndAddObject("text", {
        content: "HH",
        font_size_mm: 10,
        x_mm: 10,
        y_mm: 2,
      });
      expect(plainRes.ok).toBe(true);
      if (!plainRes.ok) return;
      baseStore.getState().setObjectsAutoFit([plainRes.value.id], true);
      const plainObj = resolveEffectiveDocumentLayout(baseStore.getState().document)
        .effectiveDocument.objects[0] as M.UnifiedTextObject;

      const strokeStore = createUnifiedEditorStore(makeDoc(colorMode));
      const strokeRes = strokeStore.getState().createAndAddObject("text", {
        content: "HH",
        font_size_mm: 10,
        x_mm: 10,
        y_mm: 2,
        color_deco: {
          style: "outline",
          stroke_color: M.BICOLOR_RED,
          stroke_width_mm: 4,
          shadow_color: M.BICOLOR_BLACK,
          shadow_offset_x_mm: 0,
          shadow_offset_y_mm: 0,
          shadow_blur_mm: 0,
          shadow_opacity: 1,
        },
      });
      expect(strokeRes.ok).toBe(true);
      if (!strokeRes.ok) return;
      strokeStore.getState().setObjectsAutoFit([strokeRes.value.id], true);
      const strokeDoc = strokeStore.getState().document;
      const strokeObj = resolveEffectiveDocumentLayout(strokeDoc).effectiveDocument
        .objects[0] as M.UnifiedTextObject;

      expect(strokeObj.font_size_mm).toBeLessThan(plainObj.font_size_mm - 2);
      const bounds = computeTextOccupiedBoundsMm(strokeObj, strokeDoc.canvas.dpi, colorMode);
      expect(bounds.top).toBeGreaterThanOrEqual(1 - 0.05);
      expect(bounds.bottom).toBeLessThanOrEqual(17 + 0.05);

      const ev = evaluateDocumentBoundsIssues(strokeDoc);
      expect(ev.paperOverflowIds.size).toBe(0);
      expect(ev.marginOverflowIds.size).toBe(0);
    }
  });

  it("shifts auto-fit upward for asymmetric 4mm downward shadow + blur and flags manual overflow", () => {
    const store = createUnifiedEditorStore(makeDoc("full_color"));
    const res = store.getState().createAndAddObject("text", {
      content: "HH",
      font_size_mm: 10,
      x_mm: 10,
      y_mm: 2,
      color_deco: {
        style: "shadow",
        stroke_color: "#000000",
        stroke_width_mm: 0,
        shadow_color: "#000000",
        shadow_offset_x_mm: 0,
        shadow_offset_y_mm: 4,
        shadow_blur_mm: 1,
        shadow_opacity: 0.9,
      },
    });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    store.getState().setObjectsAutoFit([res.value.id], true);
    const doc = store.getState().document;
    const obj = resolveEffectiveDocumentLayout(doc).effectiveDocument
      .objects[0] as M.UnifiedTextObject;
    // Asymmetric downward shadow pushes text box center above canvas midpoint (9mm)
    expect(obj.y_mm + obj.height_mm / 2).toBeLessThan(8.5);
    const ev = evaluateDocumentBoundsIssues(doc);
    expect(ev.paperOverflowIds.size).toBe(0);
    expect(ev.marginOverflowIds.size).toBe(0);

    // Turning off auto-fit and placing the box near bottom so shadow spills outside triggers overflow
    store.getState().setObjectsAutoFit([res.value.id], false);
    store.getState().updateObject(res.value.id, { y_mm: 18 - 1 - obj.height_mm });
    const manualEv = evaluateDocumentBoundsIssues(store.getState().document);
    expect(manualEv.paperOverflowIds.size + manualEv.marginOverflowIds.size).toBeGreaterThan(0);
  });

  it("accounts for monochrome outline, surround, and shadow effects in auto-fit and bounds", () => {
    for (const patch of [
      { mono_effect: "outline" as const, outline_width_mm: 2 },
      { mono_effect: "surround" as const, outline_width_mm: 1.5 },
      { mono_effect: "shadow" as const, mono_shadow_x_mm: 0, mono_shadow_y_mm: 3 },
    ]) {
      const store = createUnifiedEditorStore(makeDoc("monochrome"));
      const created = store.getState().createAndAddObject("text", {
        content: "HH",
        font_size_mm: 10,
        x_mm: 10,
        y_mm: 2,
        ...patch,
      });
      expect(created.ok).toBe(true);
      if (!created.ok) return;
      store.getState().setObjectsAutoFit([created.value.id], true);
      const doc = store.getState().document;
      const obj = resolveEffectiveDocumentLayout(doc).effectiveDocument
        .objects[0] as M.UnifiedTextObject;
      const occ = computeTextOccupiedBoundsMm(obj, doc.canvas.dpi, "monochrome");
      expect(occ.top).toBeGreaterThanOrEqual(1 - 0.05);
      expect(occ.bottom).toBeLessThanOrEqual(17 + 0.05);
      const ev = evaluateDocumentBoundsIssues(doc);
      expect(ev.paperOverflowIds.size).toBe(0);
      expect(ev.marginOverflowIds.size).toBe(0);
    }
  });

  it("rotates monochrome shadow in local space while keeping full_color Canvas2D shadow in world space", () => {
    const baseMono = makeDoc("monochrome");
    const monoStore = createUnifiedEditorStore(baseMono);
    const monoRes = monoStore.getState().createAndAddObject("text", {
      content: "HH",
      font_size_mm: 5,
      x_mm: 20,
      y_mm: 5,
      rotation_deg: 90,
      mono_effect: "shadow",
      mono_shadow_x_mm: 0,
      mono_shadow_y_mm: 4,
    });
    expect(monoRes.ok).toBe(true);
    if (!monoRes.ok) return;
    const monoObj = monoStore.getState().document.objects[0] as M.UnifiedTextObject;
    const monoPlain = computeTextOccupiedBoundsMm(
      { ...monoObj, mono_effect: "none" },
      300,
      "monochrome",
    );
    const monoShad = computeTextOccupiedBoundsMm(monoObj, 300, "monochrome");
    // +90deg rotation maps local +Y shadow to world -X (leftward expansion)
    expect(monoShad.left).toBeLessThan(monoPlain.left - 1);

    const colorStore = createUnifiedEditorStore(makeDoc("full_color"));
    const colorRes = colorStore.getState().createAndAddObject("text", {
      content: "HH",
      font_size_mm: 5,
      x_mm: 20,
      y_mm: 5,
      rotation_deg: 90,
      color_deco: {
        style: "shadow",
        stroke_color: "#000000",
        stroke_width_mm: 0,
        shadow_color: "#000000",
        shadow_offset_x_mm: 0,
        shadow_offset_y_mm: 4,
        shadow_blur_mm: 0,
        shadow_opacity: 1,
      },
    });
    expect(colorRes.ok).toBe(true);
    if (!colorRes.ok) return;
    const colorObj = colorStore.getState().document.objects[0] as M.UnifiedTextObject;
    const colorPlain = computeTextOccupiedBoundsMm(
      { ...colorObj, color_deco: { ...colorObj.color_deco, style: "none" } },
      300,
      "full_color",
    );
    const colorShad = computeTextOccupiedBoundsMm(colorObj, 300, "full_color");
    // Canvas2D shadowOffsetY stays +Y (downward) regardless of 90deg object rotation
    expect(colorShad.bottom).toBeGreaterThan(colorPlain.bottom + 1);
  });

  it("does not expand clipped fixed-frame text boxes and respects color-mode capabilities", () => {
    const store = createUnifiedEditorStore(makeDoc("full_color"));
    const created = store.getState().createAndAddObject("text", {
      content: "HH",
      font_size_mm: 6,
      x_mm: 10,
      y_mm: 4,
      width_mm: 20,
      height_mm: 8,
      text_box_mode: "clip",
      fix_frame_size: true,
      color_deco: {
        style: "shadow_outline",
        stroke_color: "#000000",
        stroke_width_mm: 4,
        shadow_color: "#000000",
        shadow_offset_x_mm: 4,
        shadow_offset_y_mm: 4,
        shadow_blur_mm: 1,
        shadow_opacity: 1,
      },
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const clipped = store.getState().document.objects[0] as M.UnifiedTextObject;
    expect(hasExpandingTextEffects(clipped, "full_color")).toBe(false);
    const occ = computeTextOccupiedBoundsMm(clipped, 300, "full_color");
    expect(occ).toEqual({ left: 10, top: 4, right: 30, bottom: 12 });

    // Bicolor ignores shadow_opacity / shadow style, while keeping outline
    const expandable = { ...clipped, text_box_mode: "free_size" as const, fix_frame_size: false };
    const shadowOnly = {
      ...expandable,
      color_deco: { ...expandable.color_deco, style: "shadow" as const },
    };
    expect(hasExpandingTextEffects(shadowOnly, "bicolor_black_red")).toBe(false);
    expect(hasExpandingTextEffects(shadowOnly, "monochrome")).toBe(false);
    expect(hasExpandingTextEffects(shadowOnly, "full_color")).toBe(true);

    // Explicit auto-fit layout respects colorMode option
    const fittedBi = computeAutoFitTextLayout(shadowOnly, makeDoc("bicolor_black_red").canvas, {
      colorMode: "bicolor_black_red",
    });
    const fittedFull = computeAutoFitTextLayout(shadowOnly, makeDoc("full_color").canvas, {
      colorMode: "full_color",
    });
    expect(fittedBi && fittedFull).toBeTruthy();
    if (fittedBi && fittedFull) {
      expect(fittedFull.font_size_mm).toBeLessThan(fittedBi.font_size_mm);
    }
  });
});
