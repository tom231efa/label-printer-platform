// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedTextObject,
} from "../model/index.ts";
import { registerLocalFontFamilies } from "../shared-mono/editor-fonts.ts";
import { resolveEffectiveDocumentLayout } from "./unified-effective-layout.ts";
import { createUnifiedEditorStore, selectUnifiedIsDirty } from "./unified-store.ts";

/**
 * Installs a deterministic mock Canvas2D text measurement context so font-dependent width
 * changes (font family, bold, font size, late font load) can be asserted deterministically
 * under Vitest without real OS font variance.
 */
function installMockMeasureCanvas(widthMultiplierByFamily: Record<string, number> = {}) {
  const originalCreateElement = document.createElement.bind(document);
  const familyScale = (fontStr: string): number => {
    const boldBoost = /\b700\b/.test(fontStr) ? 1.15 : 1;
    for (const [fam, mult] of Object.entries(widthMultiplierByFamily)) {
      if (fontStr.toLowerCase().includes(fam.toLowerCase())) {
        return mult * boldBoost;
      }
    }
    if (fontStr.toLowerCase().includes("monospace")) return 0.72 * boldBoost;
    return 0.6 * boldBoost;
  };
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };

  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    if (tagName.toLowerCase() === "canvas") {
      let currentFont = "400 16px sans-serif";
      const fakeCtx = {
        get font() {
          return currentFont;
        },
        set font(v: string) {
          currentFont = v;
        },
        textBaseline: "alphabetic",
        measureText(str: string) {
          const px = parseFontPx(currentFont);
          const mult = familyScale(currentFont);
          let width = 0;
          for (const ch of [...str]) {
            width += /[\u2e80-\uffff]/.test(ch) ? px * (mult / 0.6) : px * mult;
          }
          return {
            width,
            actualBoundingBoxAscent: /[\u2e80-\uffff]/.test(str) ? px * 0.86 : px * 0.73,
            actualBoundingBoxDescent: /[\u2e80-\uffff]/.test(str)
              ? px * 0.09
              : /[gpqy]/.test(str)
                ? px * 0.21
                : 0,
            fontBoundingBoxAscent: px * 0.93,
            fontBoundingBoxDescent: px * 0.24,
          };
        },
      };
      return {
        width: 0,
        height: 0,
        getContext: () => fakeCtx,
      } as unknown as HTMLCanvasElement;
    }
    return originalCreateElement(tagName);
  }) as typeof document.createElement);

  return () => spy.mockRestore();
}

function getTextObj(
  store: ReturnType<typeof createUnifiedEditorStore>,
  id: string,
): UnifiedTextObject {
  const obj = store.getState().document.objects.find((o) => o.id === id);
  if (obj?.type !== "text") {
    throw new Error(`Expected text object ${id}`);
  }
  return obj;
}

describe("C1: auto-sized text box synchronization across all editing paths", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("grows and shrinks free_size text box when content lengthens, shortens, or becomes multiline across all 3 color modes", () => {
    const restore = installMockMeasureCanvas();
    try {
      for (const colorMode of [
        "monochrome",
        "bicolor_black_red",
        "full_color",
      ] as UnifiedColorMode[]) {
        const store = createUnifiedEditorStore(
          createDefaultUnifiedDocument({ colorMode, widthMm: 60, heightMm: 20.32, dpi: 360 }),
        );
        const created = store.getState().createAndAddObject("text", { content: "Hi" });
        expect(created.ok).toBe(true);
        const id = created.ok ? created.value.id : "";
        const initialW = getTextObj(store, id).width_mm;
        const initialH = getTextObj(store, id).height_mm;

        // Lengthen text -> box width must expand to match "Hello World!!!"
        store.getState().updateObject(id, { content: "Hello World!!!" });
        const afterLong = getTextObj(store, id);
        expect(afterLong.width_mm, `${colorMode}: width must grow for longer text`).toBeGreaterThan(
          initialW + 15,
        );

        // Add newline -> box height must grow for 2 lines
        store.getState().updateObject(id, { content: "Hello World!!!\nSecond Line" });
        const afterTwoLines = getTextObj(store, id);
        expect(
          afterTwoLines.height_mm,
          `${colorMode}: height must grow for 2 lines`,
        ).toBeGreaterThan(initialH * 1.6);

        // Shorten back -> box width & height must shrink back
        store.getState().updateObject(id, { content: "Hi" });
        const afterShort = getTextObj(store, id);
        expect(afterShort.width_mm, `${colorMode}: width must shrink back`).toBeLessThan(
          afterLong.width_mm - 15,
        );
        expect(afterShort.height_mm, `${colorMode}: height must shrink back`).toBeLessThan(
          afterTwoLines.height_mm - 2,
        );
      }
    } finally {
      restore();
    }
  });

  it("syncs text box size after content update and restores exact sizes on undo/redo", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 20.32,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", { content: "AB" });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const wBefore = getTextObj(store, id).width_mm;

      store.getState().updateObject(id, { content: "Hello World!!! Extended" });
      const wAfter = getTextObj(store, id).width_mm;
      expect(wAfter).toBeGreaterThan(wBefore + 30);

      // Single undo restores both content and original compact width
      expect(store.getState().undo().ok).toBe(true);
      expect(getTextObj(store, id).content).toBe("AB");
      expect(getTextObj(store, id).width_mm).toBeCloseTo(wBefore, 2);

      // Single redo restores both extended content and synced wider box
      expect(store.getState().redo().ok).toBe(true);
      expect(getTextObj(store, id).content).toBe("Hello World!!! Extended");
      expect(getTextObj(store, id).width_mm).toBeCloseTo(wAfter, 2);
    } finally {
      restore();
    }
  });

  it("syncs text box size when changing font size, font family, letter spacing, bold, and text box mode", () => {
    const restore = installMockMeasureCanvas({ "wide-test-font": 1.1 });
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 80,
          heightMm: 30,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "Hello World",
        font_size_mm: 4,
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const base = getTextObj(store, id);

      // Font size 4 -> 8 mm doubles width & height
      store.getState().updateObject(id, { font_size_mm: 8 });
      const bigger = getTextObj(store, id);
      expect(bigger.width_mm).toBeGreaterThan(base.width_mm * 1.8);
      expect(bigger.height_mm).toBeGreaterThan(base.height_mm * 1.5);

      // Bold widens box
      store.getState().updateObject(id, { bold: true });
      const bolded = getTextObj(store, id);
      expect(bolded.width_mm).toBeGreaterThan(bigger.width_mm + 2);

      // Font family change to wider font widens box
      store.getState().updateObject(id, { font_family: "wide-test-font" });
      const widerFont = getTextObj(store, id);
      expect(widerFont.width_mm).toBeGreaterThan(bolded.width_mm + 10);

      // Letter spacing 0 -> 1.5 mm widens box by ~10 * 1.5 = 15 mm
      store.getState().updateObject(id, { letter_spacing_mm: 1.5 });
      const spaced = getTextObj(store, id);
      expect(spaced.width_mm).toBeGreaterThan(widerFont.width_mm + 12);

      // Switching to fixed_frame keeps box fixed when content lengthens
      store.getState().updateObject(id, {
        text_box_mode: "fixed_frame",
        fix_frame_size: true,
        wrap_text: false,
        width_mm: 30,
        height_mm: 10,
      });
      store.getState().updateObject(id, { content: "Very Long Fixed Frame Content 1234567890" });
      const fixed = getTextObj(store, id);
      expect(fixed.width_mm).toBe(30);
      expect(fixed.height_mm).toBe(10);

      // Switching to long_text keeps width fixed and expands height for wrapped lines
      store.getState().updateObject(id, {
        text_box_mode: "long_text",
        fix_frame_size: false,
        wrap_text: true,
        font_size_mm: 4,
        font_family: "sans-serif",
        bold: false,
        letter_spacing_mm: 0,
        width_mm: 16,
        height_mm: 5,
      });
      store
        .getState()
        .updateObject(id, { content: "这是一段会自动换行并且撑高长文本框的测试内容" });
      const longText = getTextObj(store, id);
      expect(longText.width_mm).toBe(16);
      expect(longText.height_mm).toBeGreaterThan(10);
    } finally {
      restore();
    }
  });

  it("syncs text box inside a group when content is edited", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 20.32,
          dpi: 360,
        }),
      );
      const t1 = store.getState().createAndAddObject("text", { content: "A" });
      const s1 = store
        .getState()
        .createAndAddObject("shape", { x_mm: 40, y_mm: 2, width_mm: 8, height_mm: 8 });
      expect(t1.ok && s1.ok).toBe(true);
      const textId = t1.ok ? t1.value.id : "";
      const shapeId = s1.ok ? s1.value.id : "";

      const grp = store.getState().createGroup([textId, shapeId]);
      expect(grp.ok).toBe(true);
      const beforeW = getTextObj(store, textId).width_mm;

      store.getState().updateObject(textId, { content: "Grouped Hello World!!!" });
      expect(getTextObj(store, textId).width_mm).toBeGreaterThan(beforeW + 30);
    } finally {
      restore();
    }
  });

  it("keeps loaded free_size text boxes untouched on draft reopen and resolves effective width via layout without dirtying", () => {
    const restore = installMockMeasureCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 20.32,
        dpi: 360,
      });
      const store = createUnifiedEditorStore(doc);
      const created = store.getState().createAndAddObject("text", { content: "Hello World!!!" });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const correctW = getTextObj(store, id).width_mm;

      // Simulate loading a saved draft that has an outdated narrow width_mm (e.g. 12 mm for "Hello World!!!")
      const staleDraft = structuredClone(store.getState().document);
      const staleText = staleDraft.objects.find((o) => o.id === id);
      expect(staleText).toBeDefined();
      if (staleText) staleText.width_mm = 12;

      const freshStore = createUnifiedEditorStore();
      const loaded = freshStore.getState().loadDocument(staleDraft);
      expect(loaded.ok).toBe(true);
      // Principle 1: loadDocument never rewrites persisted object dimensions
      expect(getTextObj(freshStore, id).width_mm).toBe(12);
      expect(selectUnifiedIsDirty(freshStore.getState())).toBe(false);
      // Principle 2: effective layout computes the exact real width for display and export
      const eff = resolveEffectiveDocumentLayout(freshStore.getState().document).objectsById.get(
        id,
      )?.effectiveObject;
      expect(eff?.width_mm).toBeCloseTo(correctW, 1);
    } finally {
      restore();
    }
  });

  it("preserves center/right horizontal anchor and middle/bottom vertical anchor while auto-resizing", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 20.32,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "Hi",
        align: "center",
        valign: "middle",
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const before = getTextObj(store, id);
      const cxBefore = before.x_mm + before.width_mm / 2;
      const cyBefore = before.y_mm + before.height_mm / 2;

      store.getState().updateObject(id, { content: "Hello World!!!" });
      const after = getTextObj(store, id);
      expect(after.width_mm).toBeGreaterThan(before.width_mm + 15);
      expect(after.x_mm + after.width_mm / 2).toBeCloseTo(cxBefore, 2);
      expect(after.y_mm + after.height_mm / 2).toBeCloseTo(cyBefore, 2);
    } finally {
      restore();
    }
  });

  it("re-measures auto-sized text boxes after a font finishes loading without dirtying pristine state or polluting undo", () => {
    const familyWidths: Record<string, number> = { "late-display-font": 0.5 };
    const restore = installMockMeasureCanvas(familyWidths);
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 80,
          heightMm: 24,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "Hello World!!!",
        font_family: "late-display-font",
        font_size_mm: 5,
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      store.getState().markSaved();
      store.getState().clearHistory();
      const widthBeforeFontLoad = getTextObj(store, id).width_mm;
      const docJsonBefore = JSON.stringify(store.getState().document);

      // Simulate web/custom font finish loading with wider real glyph metrics
      familyWidths["late-display-font"] = 1.05;
      registerLocalFontFamilies(["late-display-font"]);

      // Principle 1: font loading must NOT mutate persisted document, dirty state, or history
      expect(JSON.stringify(store.getState().document)).toBe(docJsonBefore);
      expect(selectUnifiedIsDirty(store.getState())).toBe(false);
      expect(store.getState().past).toHaveLength(0);

      // Effective layout expands cleanly for the wider loaded font
      const effAfter = resolveEffectiveDocumentLayout(store.getState().document).objectsById.get(
        id,
      )?.effectiveObject;
      expect(effAfter?.width_mm).toBeGreaterThan(widthBeforeFontLoad * 1.6);
    } finally {
      restore();
    }
  });

  it("syncs linked text boxes when the peer content changes and supports drag_box.variable_length", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 80,
          heightMm: 24,
          dpi: 360,
        }),
      );
      const a = store.getState().createAndAddObject("text", { content: "A" });
      const b = store.getState().createAndAddObject("text", { content: "B", x_mm: 20 });
      expect(a.ok && b.ok).toBe(true);
      const idA = a.ok ? a.value.id : "";
      const idB = b.ok ? b.value.id : "";
      const bWidthBefore = getTextObj(store, idB).width_mm;

      expect(store.getState().linkObjects([idA, idB]).ok).toBe(true);
      store.getState().updateObject(idA, { content: "Linked Long Label Value" });
      expect(getTextObj(store, idB).content).toBe("Linked Long Label Value");
      expect(getTextObj(store, idB).width_mm).toBeGreaterThan(bWidthBefore + 30);

      // drag_box.variable_length grows width up to max_text_width_mm and keeps height fixed
      const c = store.getState().createAndAddObject("text", {
        content: "Hi",
        text_box_mode: "fixed_frame",
        fix_frame_size: false,
        height_mm: 8,
        drag_box: { variable_length: true, max_text_width_mm: 36 },
      });
      expect(c.ok).toBe(true);
      const idC = c.ok ? c.value.id : "";
      const cShortW = getTextObj(store, idC).width_mm;
      store.getState().updateObject(idC, { content: "Medium Text" });
      const cMedW = getTextObj(store, idC).width_mm;
      expect(cMedW).toBeGreaterThan(cShortW + 10);
      expect(cMedW).toBeLessThanOrEqual(36.1);
      expect(getTextObj(store, idC).height_mm).toBe(8);
    } finally {
      restore();
    }
  });

  it("shrinks long_text height when content shortens and reflows height when width changes", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 40,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "这是一段会自动换行并且撑高长文本框的测试内容",
        text_box_mode: "long_text",
        wrap_text: true,
        fix_frame_size: false,
        width_mm: 16,
        font_size_mm: 4,
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const tallH = getTextObj(store, id).height_mm;
      expect(tallH).toBeGreaterThan(14);

      // Shortening text shrinks height back
      store.getState().updateObject(id, { content: "短文本" });
      const shortH = getTextObj(store, id).height_mm;
      expect(shortH).toBeLessThan(tallH - 8);
      expect(getTextObj(store, id).width_mm).toBe(16);

      // Narrowing width on multi-word long_text expands height
      store
        .getState()
        .updateObject(id, { content: "这是一段会自动换行并且撑高长文本框的测试内容" });
      const hAt16 = getTextObj(store, id).height_mm;
      store.getState().updateObject(id, { width_mm: 8 });
      const hAt8 = getTextObj(store, id).height_mm;
      expect(getTextObj(store, id).width_mm).toBe(8);
      expect(hAt8).toBeGreaterThan(hAt16 + 8);
    } finally {
      restore();
    }
  });

  it("preserves rotated visual anchor on 90-degree auto-sized text box", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 60,
          dpi: 360,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "Hi",
        x_mm: 20,
        y_mm: 20,
        align: "left",
        valign: "top",
        rotation_deg: 90,
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const before = getTextObj(store, id);
      // Local top-left (-w/2, -h/2) rotated by +90 deg maps to (+h/2, -w/2) from center
      const anchorXBefore = before.x_mm + before.width_mm / 2 + before.height_mm / 2;
      const anchorYBefore = before.y_mm + before.height_mm / 2 - before.width_mm / 2;

      store.getState().updateObject(id, { content: "Rotated Long Text" });
      const after = getTextObj(store, id);
      const anchorXAfter = after.x_mm + after.width_mm / 2 + after.height_mm / 2;
      const anchorYAfter = after.y_mm + after.height_mm / 2 - after.width_mm / 2;
      expect(after.width_mm).toBeGreaterThan(before.width_mm + 20);
      expect(anchorXAfter).toBeCloseTo(anchorXBefore, 2);
      expect(anchorYAfter).toBeCloseTo(anchorYBefore, 2);
    } finally {
      restore();
    }
  });

  it("expands free_size height when underline or double_underline is toggled and ignores single-line line_height", () => {
    const restore = installMockMeasureCanvas();
    try {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: 60,
          heightMm: 20.32,
          dpi: 300,
        }),
      );
      const created = store.getState().createAndAddObject("text", {
        content: "HELLO",
        font_size_mm: 4,
        text_box_mode: "free_size",
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const plainH = getTextObj(store, id).height_mm;

      store.getState().updateObject(id, { line_height: 1.8 });
      expect(getTextObj(store, id).height_mm).toBeCloseTo(plainH, 2);

      store.getState().updateObject(id, { underline: true });
      const underlineH = getTextObj(store, id).height_mm;
      expect(underlineH).toBeGreaterThan(plainH);

      store.getState().updateObject(id, { underline: false, double_underline: true });
      const dblUnderlineH = getTextObj(store, id).height_mm;
      expect(dblUnderlineH).toBeGreaterThan(underlineH);
    } finally {
      restore();
    }
  });
});
