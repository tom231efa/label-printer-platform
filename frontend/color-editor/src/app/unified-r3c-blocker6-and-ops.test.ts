// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import {
  expandMarqueeSelectionInScope,
  getGroupBoundingBoxMm,
} from "../canvas/guides/group-editing.ts";
import { buildTextTransformUpdate } from "../canvas/guides/text-transform-helpers.ts";
import {
  buildRotateAroundBoundsUpdates,
  computeObjectsBounds,
} from "../features/inspector/index.ts";
import { computeStepScaleUpdates } from "../features/ribbon/index.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedObject,
  type UnifiedTextObject,
} from "../model/index.ts";
import {
  createUnifiedEditorStore,
  evaluateDocumentBoundsIssues,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";

const ALL_MODES: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

function installDeterministicCanvas() {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      let currentFont = "400 16px sans-serif";
      const fakeCtx = {
        get font() {
          return currentFont;
        },
        set font(v: string) {
          currentFont = v;
        },
        textAlign: "left",
        textBaseline: "alphabetic",
        measureText: (text: string) => {
          const px = parseFontPx(currentFont);
          let width = 0;
          for (const ch of text) {
            if (ch === "W" || ch === "M") width += px * 0.95;
            else if (ch === "I" || ch === "l" || ch === "i") width += px * 0.27;
            else width += ch.charCodeAt(0) > 255 ? px : px * 0.6;
          }
          return {
            width,
            actualBoundingBoxAscent: px * 0.8,
            actualBoundingBoxDescent: px * 0.2,
            actualBoundingBoxLeft: 0,
            actualBoundingBoxRight: width,
          } as TextMetrics;
        },
      };
      Object.defineProperty(canvas, "getContext", {
        configurable: true,
        value: () => fakeCtx,
      });
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

describe("R3c Blocker 6, Should-Fix #3, and audited edit-op effective-layout inputs", () => {
  it("Blocker 6 (Example 1): portrait Epson 24->12mm tape narrowing keeps free-size 'I' (16mm design box) fully inside paper across all 3 modes", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 20.32, // Portrait 24mm Epson printable cross width
          heightMm: 50,
          dpi: 360,
          orientation: "portrait",
          marginPreset: "small",
          bleedMm: 0,
        });
        doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const store = createUnifiedEditorStore(doc);
        store.getState().setTextMeasureContext({ row: { v: "I" }, index: 0 });

        const added = store.getState().createAndAddObject("text", {
          id: "txt_i",
          content: "{{v}}",
          text_box_mode: "free_size",
          fix_frame_size: false,
          wrap_text: false,
          align: "left",
          valign: "top",
          font_size_mm: 4,
          x_mm: 2,
          y_mm: 4,
          width_mm: 16,
          height_mm: 5,
        });
        expect(added.ok, colorMode).toBe(true);
        // Ensure stored design box stays 16mm wide (free_size dynamic text)
        store.getState().updateObject("txt_i", {
          x_mm: 2,
          y_mm: 4,
          width_mm: 16,
          height_mm: 5,
          text_box_mode: "free_size",
          fix_frame_size: false,
        });

        const beforeLayout = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: "I" },
          index: 0,
        });
        const beforeBounds = beforeLayout.objectsById.get("txt_i")?.occupiedBounds;
        expect(beforeBounds, colorMode).toBeDefined();
        expect(beforeBounds!.left, colorMode).toBeGreaterThanOrEqual(1);
        expect(beforeBounds!.right - beforeBounds!.left, colorMode).toBeLessThan(3);

        // Narrow tape from 24mm (20.32mm cross) to 12mm (10.16mm cross)
        const synced = store
          .getState()
          .applyDevicePaperSync(
            { width_mm: 10.16, margins_mm: { top: 1, right: 1, bottom: 1, left: 1 } },
            { recenterCrossAxis: true },
          );
        expect(synced.ok, colorMode).toBe(true);

        const afterDoc = store.getState().document;
        const afterDesign = afterDoc.objects.find((o) => o.id === "txt_i") as UnifiedTextObject;
        // Design width & font size preserved; only cross-axis anchor shifted
        expect(afterDesign.width_mm, colorMode).toBe(16);
        expect(afterDesign.font_size_mm, colorMode).toBe(4);

        // Current record 'I' must remain completely inside the 10.16mm paper & [1..9.16] safe area
        const afterLayout = resolveEffectiveDocumentLayout(afterDoc, {
          row: { v: "I" },
          index: 0,
        });
        const afterBounds = afterLayout.objectsById.get("txt_i")?.occupiedBounds;
        expect(afterBounds, colorMode).toBeDefined();
        expect(afterBounds!.left, `${colorMode} left inside safe area`).toBeGreaterThanOrEqual(
          1 - 0.05,
        );
        expect(afterBounds!.right, `${colorMode} right inside safe area`).toBeLessThanOrEqual(
          9.16 + 0.05,
        );

        const issues = evaluateDocumentBoundsIssues(afterDoc, { row: { v: "I" }, index: 0 });
        expect(issues.paperOverflowIds.size, `${colorMode} no paper overflow`).toBe(0);
        expect(issues.marginOverflowIds.size, `${colorMode} no margin overflow`).toBe(0);
      }
    } finally {
      restore();
    }
  });

  it("Blocker 6 (Example 2): rotating 40mm-design-box free-size 'I' by 90 deg keeps visible center invariant across all 3 modes", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 60,
          heightMm: 24,
          dpi: 360,
          marginPreset: "small",
          bleedMm: 0,
        });
        const store = createUnifiedEditorStore(doc);
        store.getState().setTextMeasureContext({ row: { v: "I" }, index: 0 });

        const added = store.getState().createAndAddObject("text", {
          id: "txt_rot",
          content: "{{v}}",
          text_box_mode: "free_size",
          fix_frame_size: false,
          wrap_text: false,
          align: "left",
          valign: "top",
          font_size_mm: 4,
          x_mm: 3.15,
          y_mm: 3.54,
          width_mm: 40,
          height_mm: 5,
        });
        expect(added.ok, colorMode).toBe(true);
        store.getState().updateObject("txt_rot", {
          x_mm: 3.15,
          y_mm: 3.54,
          width_mm: 40,
          height_mm: 5,
          text_box_mode: "free_size",
          fix_frame_size: false,
        });

        const beforeLayout = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: "I" },
          index: 0,
        });
        const beforeEff = beforeLayout.objectsById.get("txt_rot")?.effectiveObject;
        expect(beforeEff, colorMode).toBeDefined();
        const beforeCx = beforeEff!.x_mm + beforeEff!.width_mm / 2;
        const beforeCy = beforeEff!.y_mm + beforeEff!.height_mm / 2;

        // 1. Store rotateObjects(+90)
        expect(store.getState().rotateObjects(["txt_rot"], 90).ok, colorMode).toBe(true);

        const afterDoc = store.getState().document;
        const afterDesign = afterDoc.objects.find((o) => o.id === "txt_rot") as UnifiedTextObject;
        expect(afterDesign.rotation_deg, colorMode).toBe(90);
        expect(afterDesign.width_mm, colorMode).toBe(40);
        expect(afterDesign.height_mm, colorMode).toBe(5);
        expect(afterDesign.font_size_mm, colorMode).toBe(4);

        const afterLayout = resolveEffectiveDocumentLayout(afterDoc, {
          row: { v: "I" },
          index: 0,
        });
        const afterEff = afterLayout.objectsById.get("txt_rot")?.effectiveObject;
        expect(afterEff, colorMode).toBeDefined();
        const afterCx = afterEff!.x_mm + afterEff!.width_mm / 2;
        const afterCy = afterEff!.y_mm + afterEff!.height_mm / 2;
        expect(afterCx, `${colorMode} visible center X invariant`).toBeCloseTo(beforeCx, 2);
        expect(afterCy, `${colorMode} visible center Y invariant`).toBeCloseTo(beforeCy, 2);

        const afterBounds = afterLayout.objectsById.get("txt_rot")?.occupiedBounds;
        expect(afterBounds!.left, colorMode).toBeGreaterThanOrEqual(0);
        expect(afterBounds!.top, colorMode).toBeGreaterThanOrEqual(0);
        expect(afterBounds!.right, colorMode).toBeLessThanOrEqual(60);
        expect(afterBounds!.bottom, colorMode).toBeLessThanOrEqual(24);

        // 2. Canvas Transformer single-select rotater also preserves visible center
        expect(store.getState().undo().ok, colorMode).toBe(true);
        const origDesign = store
          .getState()
          .document.objects.find((o) => o.id === "txt_rot") as UnifiedTextObject;
        const trUpdate = buildTextTransformUpdate({
          obj: origDesign,
          baseWidthMm: beforeEff!.width_mm,
          baseHeightMm: beforeEff!.height_mm,
          scaleX: 1,
          scaleY: 1,
          centerXMm: beforeCx,
          centerYMm: beforeCy,
          startCenterXMm: beforeCx,
          startCenterYMm: beforeCy,
          rotationDeg: 90,
          isSingleSelection: true,
          activeAnchor: "rotater",
        });
        expect(
          store.getState().updateObjects([{ id: trUpdate.id, patch: { ...trUpdate.patch } }]).ok,
          colorMode,
        ).toBe(true);
        const trEff = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: "I" },
          index: 0,
        }).objectsById.get("txt_rot")?.effectiveObject;
        expect(trEff!.x_mm + trEff!.width_mm / 2, `${colorMode} transformer cx`).toBeCloseTo(
          beforeCx,
          2,
        );
        expect(trEff!.y_mm + trEff!.height_mm / 2, `${colorMode} transformer cy`).toBeCloseTo(
          beforeCy,
          2,
        );

        // 3. Group inspector buildRotateAroundBoundsUpdates also preserves visible center
        expect(store.getState().undo().ok, colorMode).toBe(true);
        const effMap = new Map<string, UnifiedObject>([["txt_rot", beforeEff!]]);
        const grpBounds = computeObjectsBounds([origDesign], effMap)!;
        const grpUpdates = buildRotateAroundBoundsUpdates([origDesign], grpBounds, 90, effMap);
        expect(store.getState().updateObjects(grpUpdates).ok, colorMode).toBe(true);
        const grpEff = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: "I" },
          index: 0,
        }).objectsById.get("txt_rot")?.effectiveObject;
        expect(grpEff!.x_mm + grpEff!.width_mm / 2, `${colorMode} group rotate cx`).toBeCloseTo(
          beforeCx,
          2,
        );
        expect(grpEff!.y_mm + grpEff!.height_mm / 2, `${colorMode} group rotate cy`).toBeCloseTo(
          beforeCy,
          2,
        );
      }
    } finally {
      restore();
    }
  });

  it("Should-Fix #3: equalizeObjectSizes reads current record effective width/height instead of stale design box", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 24,
          dpi: 300,
          marginPreset: "small",
          bleedMm: 0,
        });
        const store = createUnifiedEditorStore(doc);
        store.getState().createAndAddObject("text", {
          id: "ref_txt",
          content: "{{v}}",
          text_box_mode: "free_size",
          fix_frame_size: false,
          wrap_text: false,
          font_size_mm: 4,
          x_mm: 4,
          y_mm: 4,
          width_mm: 7,
          height_mm: 5,
        });
        store.getState().updateObject("ref_txt", {
          width_mm: 7,
          height_mm: 5,
          text_box_mode: "free_size",
          fix_frame_size: false,
        });
        store.getState().createAndAddObject("shape", {
          id: "target_rect",
          x_mm: 4,
          y_mm: 12,
          width_mm: 10,
          height_mm: 4,
        });

        // Short record "I"
        store.getState().setTextMeasureContext({ row: { v: "I" }, index: 0 });
        const shortEffW = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: "I" },
          index: 0,
        }).objectsById.get("ref_txt")!.effectiveObject.width_mm;
        expect(shortEffW, colorMode).toBeLessThan(3);

        expect(store.getState().equalizeObjectSizes(["ref_txt", "target_rect"], "width").ok).toBe(
          true,
        );
        const rectShort = store.getState().document.objects.find((o) => o.id === "target_rect")!;
        expect(rectShort.width_mm, `${colorMode} short equalize`).toBeCloseTo(shortEffW, 2);

        // Undo & switch to long record "WWWWWWWWWWWW"
        expect(store.getState().undo().ok).toBe(true);
        const longText = "W".repeat(12);
        store.getState().setTextMeasureContext({ row: { v: longText }, index: 1 });
        const longEffW = resolveEffectiveDocumentLayout(store.getState().document, {
          row: { v: longText },
          index: 1,
        }).objectsById.get("ref_txt")!.effectiveObject.width_mm;
        expect(longEffW, colorMode).toBeGreaterThan(30);

        expect(store.getState().equalizeObjectSizes(["ref_txt", "target_rect"], "width").ok).toBe(
          true,
        );
        const rectLong = store.getState().document.objects.find((o) => o.id === "target_rect")!;
        expect(rectLong.width_mm, `${colorMode} long equalize`).toBeCloseTo(longEffW, 2);
      }
    } finally {
      restore();
    }
  });

  it("Audited edit ops (marquee hit-test, group bounds, step-scale) use effective layout instead of stored boxes", () => {
    const restore = installDeterministicCanvas();
    try {
      const doc = createDefaultUnifiedDocument({ widthMm: 80, heightMm: 24, dpi: 300 });
      const store = createUnifiedEditorStore(doc);
      store.getState().setTextMeasureContext({ row: { v: "I" }, index: 0 });
      store.getState().createAndAddObject("text", {
        id: "t_small_eff",
        content: "{{v}}",
        text_box_mode: "free_size",
        fix_frame_size: false,
        wrap_text: false,
        align: "left",
        font_size_mm: 4,
        x_mm: 5,
        y_mm: 5,
        width_mm: 40,
        height_mm: 5,
      });
      store.getState().updateObject("t_small_eff", {
        x_mm: 5,
        y_mm: 5,
        width_mm: 40,
        height_mm: 5,
        text_box_mode: "free_size",
        fix_frame_size: false,
      });
      const grp = store.getState().createGroup(["t_small_eff"]);
      expect(grp.ok).toBe(true);
      if (!grp.ok) return;

      const layout = resolveEffectiveDocumentLayout(store.getState().document, {
        row: { v: "I" },
        index: 0,
      });
      const effMap = new Map<string, UnifiedObject>();
      for (const [id, e] of layout.objectsById) effMap.set(id, e.effectiveObject);
      const eff = effMap.get("t_small_eff")!;
      expect(eff.width_mm).toBeLessThan(3);

      // Marquee covering [4..10] encloses effective 'I' (5..6.1mm), even though stored width is 40mm!
      const hitIds = expandMarqueeSelectionInScope(
        store.getState().document,
        { xMm: 4, yMm: 4, widthMm: 6, heightMm: 7 },
        null,
        effMap,
      );
      expect(hitIds).toEqual(["t_small_eff"]);

      // Editing-group bounding box uses effective bounds (~1.1mm wide, not 40mm)
      const groupBox = getGroupBoundingBoxMm(store.getState().document, grp.value.id, effMap);
      expect(groupBox).not.toBeNull();
      expect(groupBox!.widthMm).toBeCloseTo(eff.width_mm, 2);

      // Step-scale reads effective box instead of stale 40mm stored width
      const updates = computeStepScaleUpdates(
        store.getState(),
        store.getState().document.objects,
        1.1,
      );
      expect(updates).toHaveLength(1);
      expect(updates[0]?.patch.width_mm).toBeCloseTo(eff.width_mm * 1.1, 2);
    } finally {
      restore();
    }
  });
});
