import { describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../model/index.ts";
import {
  EPSON_CAPS_24,
  EPSON_PROFILE_24,
  FULL_CATALOG,
} from "./unified-media-boundary-fixtures.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
} from "./unified-media-catalog.ts";
import { recenterDocumentCrossAxisInDraft } from "./unified-media-recenter.ts";
import { computeObjectOccupiedBoundsMm } from "./unified-object-bounds.ts";
import { createUnifiedEditorStore } from "./unified-store.ts";
import * as autoFitModule from "./unified-text-autofit.ts";
import { evaluateDocumentBoundsIssues } from "./unified-text-bounds.ts";

function makeTapeStore(
  colorMode: UnifiedColorMode,
  orientation: "landscape" | "portrait" = "landscape",
) {
  const isPortrait = orientation === "portrait";
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: isPortrait ? 20.32 : 60,
    heightMm: isPortrait ? 60 : 20.32,
    dpi: 360,
    orientation,
  });
  doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
  doc.canvas.margin_uniform = true;
  doc.canvas.margin_preset = "small";
  const store = createUnifiedEditorStore(doc);
  if (colorMode === "monochrome") {
    store.getState().setEditingMediaContext({
      capabilities: EPSON_CAPS_24,
      profile: EPSON_PROFILE_24,
    });
  }
  return store;
}

function switchTapeTo12mm(
  store: ReturnType<typeof createUnifiedEditorStore>,
  colorMode: UnifiedColorMode,
) {
  const curDoc = store.getState().document;
  if (colorMode === "monochrome") {
    const cat = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: curDoc,
    });
    const opt = cat.options.find((o) => o.kind === "tape" && o.widthMm === 12);
    if (!opt) throw new Error("expected Epson 12mm");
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
  const portrait = curDoc.canvas.orientation === "portrait";
  return store
    .getState()
    .applyDevicePaperSync(portrait ? { width_mm: 10.16 } : { height_mm: 10.16 }, {
      recenterCrossAxis: true,
    });
}

describe("R3b Blocker 4: tape-switch recentering with exact occupied bounds, visible-member group rules, and single-pass auto-fit", () => {
  it("keeps a 45°-rotated 8 mm circle alongside another shape strictly inside Epson 24->12 mm safe area across all 3 modes and both orientations with 1-step undo/redo", () => {
    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      for (const orientation of ["landscape", "portrait"] as const) {
        const store = makeTapeStore(colorMode, orientation);
        const portrait = orientation === "portrait";
        const circleRes = store.getState().createAndAddObject("shape", {
          shape_kind: "ellipse",
          x_mm: portrait ? 2 : 6,
          y_mm: portrait ? 6 : 2,
          width_mm: 8,
          height_mm: 8,
          rotation_deg: 45,
        });
        const peerRes = store.getState().createAndAddObject("shape", {
          shape_kind: "rect",
          x_mm: portrait ? 15 : 24,
          y_mm: portrait ? 24 : 15,
          width_mm: 3,
          height_mm: 3,
        });
        if (!circleRes.ok || !peerRes.ok) throw new Error("failed to create shapes");

        const beforeJson = JSON.stringify(store.getState().document);
        const beforePast = store.getState().past.length;

        const switched = switchTapeTo12mm(store, colorMode);
        expect(switched.ok, `${colorMode}/${orientation}`).toBe(true);
        expect(store.getState().past.length).toBe(beforePast + 1);

        const d12 = store.getState().document;
        const circle12 = d12.objects.find((o) => o.id === circleRes.value.id);
        const peer12 = d12.objects.find((o) => o.id === peerRes.value.id);
        if (!circle12 || !peer12) throw new Error("missing objects after switch");

        const circleBounds = computeObjectOccupiedBoundsMm(circle12);
        const peerBounds = computeObjectOccupiedBoundsMm(peer12);
        if (portrait) {
          expect(circleBounds.left, `${colorMode}/portrait circle left`).toBeGreaterThanOrEqual(
            1 - 0.05,
          );
          expect(circleBounds.right, `${colorMode}/portrait circle right`).toBeLessThanOrEqual(
            9.16 + 0.05,
          );
          expect(peerBounds.left).toBeGreaterThanOrEqual(1 - 0.05);
          expect(peerBounds.right).toBeLessThanOrEqual(9.16 + 0.05);
        } else {
          expect(circleBounds.top, `${colorMode}/landscape circle top`).toBeGreaterThanOrEqual(
            1 - 0.05,
          );
          expect(circleBounds.bottom, `${colorMode}/landscape circle bottom`).toBeLessThanOrEqual(
            9.16 + 0.05,
          );
          expect(peerBounds.top).toBeGreaterThanOrEqual(1 - 0.05);
          expect(peerBounds.bottom).toBeLessThanOrEqual(9.16 + 0.05);
        }

        const eval12 = evaluateDocumentBoundsIssues(d12);
        expect(eval12.paperOverflowIds.size, `${colorMode}/${orientation} paper`).toBe(0);
        expect(eval12.marginOverflowIds.size, `${colorMode}/${orientation} margin`).toBe(0);

        const afterJson = JSON.stringify(d12);
        expect(store.getState().undo().ok).toBe(true);
        expect(JSON.stringify(store.getState().document)).toBe(beforeJson);
        expect(store.getState().redo().ok).toBe(true);
        expect(JSON.stringify(store.getState().document)).toBe(afterJson);
      }
    }
  });

  it("judges a group strictly by visible members and shifts the entire group (including hidden member) cleanly inside safe area", () => {
    const store = makeTapeStore("monochrome", "landscape");
    // Visible 3mm shape near top + hidden member far at bottom (total raw span 17mm > 8.16mm safe span)
    const visRes = store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 8,
      y_mm: 2,
      width_mm: 4,
      height_mm: 3,
      visible: true,
    });
    const hidRes = store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 8,
      y_mm: 16,
      width_mm: 4,
      height_mm: 3,
      visible: false,
    });
    // Another visible shape far down so shared centering alone would push the visible member negative
    const botRes = store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 24,
      y_mm: 15,
      width_mm: 4,
      height_mm: 3,
      visible: true,
    });
    if (!visRes.ok || !hidRes.ok || !botRes.ok) throw new Error("failed to create group fixtures");
    store.getState().createGroup([visRes.value.id, hidRes.value.id]);

    const beforeDoc = store.getState().document;
    const beforeVisY = beforeDoc.objects.find((o) => o.id === visRes.value.id)?.y_mm ?? 0;
    const beforeHidY = beforeDoc.objects.find((o) => o.id === hidRes.value.id)?.y_mm ?? 0;
    const beforeGap = beforeHidY - beforeVisY;

    switchTapeTo12mm(store, "monochrome");
    const d12 = store.getState().document;
    const vis12 = d12.objects.find((o) => o.id === visRes.value.id);
    const hid12 = d12.objects.find((o) => o.id === hidRes.value.id);
    const bot12 = d12.objects.find((o) => o.id === botRes.value.id);
    if (!vis12 || !hid12 || !bot12) throw new Error("missing members");

    // Visible group member MUST stay inside [1..9.16] (was pushed to -3.42..-0.42 before fix)
    expect(vis12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(vis12.y_mm + vis12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
    expect(bot12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(bot12.y_mm + bot12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
    // Same shift was applied to the entire group so hidden member keeps exact relative offset
    expect(hid12.y_mm - vis12.y_mm).toBeCloseTo(beforeGap, 2);
    expect(evaluateDocumentBoundsIssues(d12).paperOverflowIds.size).toBe(0);
    expect(evaluateDocumentBoundsIssues(d12).marginOverflowIds.size).toBe(0);

    // 1-step Undo / Redo
    expect(store.getState().undo().ok).toBe(true);
    expect(
      store.getState().document.objects.find((o) => o.id === visRes.value.id)?.y_mm,
    ).toBeCloseTo(beforeVisY, 3);
    expect(
      store.getState().document.objects.find((o) => o.id === hidRes.value.id)?.y_mm,
    ).toBeCloseTo(beforeHidY, 3);
    expect(store.getState().redo().ok).toBe(true);
    expect(
      store.getState().document.objects.find((o) => o.id === visRes.value.id)?.y_mm,
    ).toBeCloseTo(vis12.y_mm, 3);
  });

  it("documents & enforces standalone locked and hidden object rules during tape switch", () => {
    const store = makeTapeStore("monochrome", "landscape");
    // Standalone locked object participates in recentering & clamping (tape switch is a media change)
    const lockedRes = store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 4,
      y_mm: 15,
      width_mm: 4,
      height_mm: 3,
      locked: true,
    });
    // Standalone hidden object does NOT bias visible objects' centering, yet clamps back inside
    // safe area when it fits so unhiding later stays printable
    const hiddenRes = store.getState().createAndAddObject("shape", {
      shape_kind: "rect",
      x_mm: 18,
      y_mm: 1,
      width_mm: 4,
      height_mm: 3,
      visible: false,
    });
    if (!lockedRes.ok || !hiddenRes.ok) throw new Error("failed to create locked/hidden");

    switchTapeTo12mm(store, "monochrome");
    const d12 = store.getState().document;
    const locked12 = d12.objects.find((o) => o.id === lockedRes.value.id);
    const hidden12 = d12.objects.find((o) => o.id === hiddenRes.value.id);
    if (!locked12 || !hidden12) throw new Error("missing locked/hidden");

    // Locked visible object is centered cleanly in [1..9.16] (center 5.08 -> y = 3.58)
    // Unaffected by the hidden object at y=1!
    expect(locked12.y_mm).toBeCloseTo(5.08 - 1.5, 2);
    // Standalone fitting hidden object is clamped inside [1..9.16] so unhiding won't overflow
    expect(hidden12.y_mm).toBeGreaterThanOrEqual(1 - 0.05);
    expect(hidden12.y_mm + hidden12.height_mm).toBeLessThanOrEqual(9.16 + 0.05);
    expect(evaluateDocumentBoundsIssues(d12).paperOverflowIds.size).toBe(0);
    expect(evaluateDocumentBoundsIssues(d12).marginOverflowIds.size).toBe(0);
  });

  it("Cleanup: solves each active auto-fit text object at most ONCE per tape switch", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 10.16,
      dpi: 360,
      orientation: "landscape",
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const store = createUnifiedEditorStore(doc);
    const t1 = store.getState().createAndAddObject("text", {
      content: "VERY LONG X-FILLING AUTO-FIT LABEL TEXT 12345",
      x_mm: 4,
      y_mm: 2,
      font_size_mm: 4,
    });
    const t2 = store.getState().createAndAddObject("text", {
      content: "HI",
      x_mm: 20,
      y_mm: 14,
      font_size_mm: 4,
    });
    const peer = store.getState().createAndAddObject("shape", {
      x_mm: 45,
      y_mm: 16,
      width_mm: 4,
      height_mm: 3,
    });
    if (!t1.ok || !t2.ok || !peer.ok) throw new Error("failed to create objects");
    store.getState().setObjectsAutoFit([t1.value.id, t2.value.id], true);

    const draft = structuredClone(store.getState().document);
    const solveSpy = vi.spyOn(autoFitModule, "computeAutoFitTextLayout");
    try {
      recenterDocumentCrossAxisInDraft(draft, 20.32, "landscape");
      // Exactly 1 solve per auto-fit text object (2 objects -> 2 calls, zero redundant re-solves)
      expect(solveSpy).toHaveBeenCalledTimes(2);
    } finally {
      solveSpy.mockRestore();
    }
  });
});
