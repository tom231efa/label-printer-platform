// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { autoLengthUnifiedDocument } from "../canvas/export/unified-mono-prep.ts";
import { createDefaultUnifiedDocument, type UnifiedTextObject } from "../model/index.ts";
import {
  computeEffectiveTextDisplayBoxMm,
  createUnifiedEditorStore,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";
import { commitInlineTextToStore } from "./unified-canvas-actions.ts";
import {
  fitObjectToPrintAreaInStore,
  resetSelectionAspectRatio,
} from "./unified-canvas-geometry-actions.ts";

function installMockMeasureCanvas(seenFonts: string[] = []) {
  const originalCreateElement = document.createElement.bind(document);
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
          seenFonts.push(v);
        },
        measureText(str: string) {
          const px = parseFontPx(currentFont);
          const boldBoost = /\b700\b/.test(currentFont) ? 1.15 : 1;
          let width = 0;
          for (const ch of [...str]) {
            width += (/[\u2e80-\uffff]/.test(ch) ? 1 : 0.6) * px * boldBoost;
          }
          return { width };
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

function getText(
  store: ReturnType<typeof createUnifiedEditorStore>,
  id: string,
): UnifiedTextObject {
  const found = store.getState().document.objects.find((o) => o.id === id);
  if (found?.type !== "text") throw new Error(`Missing text ${id}`);
  return found;
}

describe("C1: canvas actions, inline edit, data-merge expansion, and geometry actions", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("commitInlineTextToStore syncs auto-sized text box and undo/redo restores exact width", () => {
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
      const created = store.getState().createAndAddObject("text", { content: "Hi" });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const wBefore = getText(store, id).width_mm;

      commitInlineTextToStore(
        store,
        { kind: "text", objectId: id, tableGroupId: null, tableCell: null },
        "Hello World!!! Inline Edit",
        vi.fn(),
      );
      const wAfter = getText(store, id).width_mm;
      expect(wAfter).toBeGreaterThan(wBefore + 40);

      expect(store.getState().undo().ok).toBe(true);
      expect(getText(store, id).content).toBe("Hi");
      expect(getText(store, id).width_mm).toBeCloseTo(wBefore, 2);

      expect(store.getState().redo().ok).toBe(true);
      expect(getText(store, id).content).toBe("Hello World!!! Inline Edit");
      expect(getText(store, id).width_mm).toBeCloseTo(wAfter, 2);
    } finally {
      restore();
    }
  });

  it("fitObjectToPrintAreaInStore and resetSelectionAspectRatio measure with full fallback font stacks", () => {
    const seenFonts: string[] = [];
    const restore = installMockMeasureCanvas(seenFonts);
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
        content: "Sample Text",
        font_family: "Noto Sans CJK SC",
        text_scale_x: 1.5,
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";

      seenFonts.length = 0;
      const resetRes = resetSelectionAspectRatio(store, [id]);
      expect(resetRes.ok).toBe(true);
      expect(getText(store, id).text_scale_x).toBe(1);
      expect(
        seenFonts.some((f) => f.includes("Noto Sans CJK SC") && f.includes("sans-serif")),
      ).toBe(true);

      seenFonts.length = 0;
      const fitRes = fitObjectToPrintAreaInStore(store, id);
      expect(fitRes.ok).toBe(true);
      expect(
        seenFonts.some((f) => f.includes("Noto Sans CJK SC") && f.includes("sans-serif")),
      ).toBe(true);
    } finally {
      restore();
    }
  });

  it("autoLengthUnifiedDocument and computeEffectiveTextDisplayBoxMm expand boxes for multiline data merge", () => {
    const restore = installMockMeasureCanvas();
    try {
      const initialDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 40,
        heightMm: 24,
        dpi: 360,
      });
      initialDoc.canvas.length_mode = "auto";
      const store = createUnifiedEditorStore(initialDoc);
      const created = store.getState().createAndAddObject("text", {
        content: "{{item}}",
        font_size_mm: 4,
        align: "center",
        valign: "middle",
      });
      expect(created.ok).toBe(true);
      const id = created.ok ? created.value.id : "";
      const obj = getText(store, id);

      const mergedValue = "First Merged Line Long\nSecond Merged Line";
      const effBox = computeEffectiveTextDisplayBoxMm(obj, mergedValue, 360);
      expect(effBox).not.toBeNull();
      if (!effBox) return;
      expect(effBox.width_mm).toBeGreaterThan(obj.width_mm + 20);
      expect(effBox.height_mm).toBeGreaterThan(obj.height_mm * 1.6);
      // Preserves center/middle anchor
      expect(effBox.x_mm + effBox.width_mm / 2).toBeCloseTo(obj.x_mm + obj.width_mm / 2, 2);
      expect(effBox.y_mm + effBox.height_mm / 2).toBeCloseTo(obj.y_mm + obj.height_mm / 2, 2);

      // Auto-length export preserves alignment anchor (no batch-only recovery shift) and matches unified layout
      const autoDoc = autoLengthUnifiedDocument(store.getState().document, {
        row: { item: mergedValue },
        fitText: true,
      });
      const autoText = autoDoc.objects.find((o) => o.id === id);
      expect(autoText).toBeDefined();
      if (!autoText) return;
      expect(autoText.width_mm).toBeGreaterThan(obj.width_mm + 20);
      expect(autoText.height_mm).toBeGreaterThan(obj.height_mm * 1.6);
      expect(autoText.x_mm + autoText.width_mm / 2).toBeCloseTo(obj.x_mm + obj.width_mm / 2, 2);
      const layoutForRow = resolveEffectiveDocumentLayout(store.getState().document, {
        row: { item: mergedValue },
      });
      expect(autoDoc.canvas.width_mm).toBeCloseTo(
        layoutForRow.effectiveDocument.canvas.width_mm,
        3,
      );
    } finally {
      restore();
    }
  });

  it("T3: measures auto-sized text/datetime against merged active record, sequence changes, and never expands fixed clip boxes", () => {
    const restore = installMockMeasureCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 12,
        dpi: 360,
      });
      const store = createUnifiedEditorStore(doc);
      store.getState().setTextMeasureContext({
        row: { 列1: "1", 偏移: "0" },
        sequence: store.getState().document.sequence,
        index: 0,
      });

      const tAuto = store.getState().createAndAddObject("text", {
        x_mm: 2,
        y_mm: 2,
        font_size_mm: 5,
        content: "标签文字",
      });
      expect(tAuto.ok).toBe(true);
      const autoId = tAuto.ok ? tAuto.value.id : "";
      const baseWidth = getText(store, autoId).width_mm;

      // Inserting {{列1}} keeps persisted design anchor unchanged; effective layout measures "标签文字1"
      store.getState().updateObject(autoId, { content: "标签文字{{列1}}" });
      const shortRowCtx = {
        row: { 列1: "1", 偏移: "0" },
        sequence: store.getState().document.sequence,
        index: 0,
      };
      const mergedShortWidth =
        resolveEffectiveDocumentLayout(store.getState().document, shortRowCtx).objectsById.get(
          autoId,
        )?.effectiveObject.width_mm ?? 0;
      expect(mergedShortWidth).toBeGreaterThan(baseWidth + 1);
      expect(mergedShortWidth).toBeLessThan(baseWidth + 8);

      // Fixed clip box must NEVER resize when record changes or during autoLengthUnifiedDocument
      const tFixed = store.getState().createAndAddObject("text", {
        x_mm: 2,
        y_mm: 2,
        width_mm: 10,
        height_mm: 5,
        font_size_mm: 5,
        text_box_mode: "clip",
        fix_frame_size: true,
        content: "{{列1}}",
      });
      const fixedId = tFixed.ok ? tFixed.value.id : "";

      // Switching to a much longer record never mutates persisted document; effective box expands while fixed box stays locked
      const docBeforeBrowse = JSON.stringify(store.getState().document);
      const longRowCtx = {
        row: { 列1: "超长规格型号测试123456", 偏移: "30" },
        sequence: store.getState().document.sequence,
        index: 1,
      };
      store.getState().setTextMeasureContext(longRowCtx);
      expect(JSON.stringify(store.getState().document)).toBe(docBeforeBrowse);
      const longLayout = resolveEffectiveDocumentLayout(store.getState().document, longRowCtx);
      const mergedLongWidth = longLayout.objectsById.get(autoId)?.effectiveObject.width_mm ?? 0;
      expect(mergedLongWidth).toBeGreaterThan(mergedShortWidth + 30);
      expect(longLayout.objectsById.get(fixedId)?.effectiveObject.width_mm).toBe(10);

      // Switching back yields exact original short effective width without touching document
      store.getState().setTextMeasureContext(shortRowCtx);
      expect(JSON.stringify(store.getState().document)).toBe(docBeforeBrowse);
      const backShortWidth =
        resolveEffectiveDocumentLayout(store.getState().document, shortRowCtx).objectsById.get(
          autoId,
        )?.effectiveObject.width_mm ?? 0;
      expect(backShortWidth).toBeCloseTo(mergedShortWidth, 2);

      // Sequence change updates effective width of {{序号}} without mutating persisted text box
      const tSeq = store.getState().createAndAddObject("text", {
        x_mm: 2,
        y_mm: 2,
        font_size_mm: 4,
        content: "{{序号}}",
      });
      const seqId = tSeq.ok ? tSeq.value.id : "";
      const seqDesignWidthBefore = getText(store, seqId).width_mm;
      store.getState().updateSequence({
        enabled: true,
        field: "序号",
        prefix: "ASSET-2026-",
        start: 1,
        digits: 6,
        zero_fill: true,
      });
      expect(getText(store, seqId).width_mm).toBe(seqDesignWidthBefore);
      const seqEffWidth =
        resolveEffectiveDocumentLayout(store.getState().document).objectsById.get(seqId)
          ?.effectiveObject.width_mm ?? 0;
      expect(seqEffWidth).toBeGreaterThan(30);

      // autoLengthUnifiedDocument must expand auto box for long record and NOT expand fixed clip box
      const autoDoc = autoLengthUnifiedDocument(store.getState().document, {
        row: { 列1: "超长规格型号测试123456" },
        sequence: store.getState().document.sequence,
        index: 1,
        fitText: true,
      });
      const outAuto = autoDoc.objects.find((o) => o.id === autoId);
      const outFixed = autoDoc.objects.find((o) => o.id === fixedId);
      expect(outAuto?.width_mm).toBeGreaterThan(mergedShortWidth + 30);
      expect(outFixed?.width_mm).toBe(10);
    } finally {
      restore();
    }
  });
});
