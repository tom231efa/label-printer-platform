// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedTextObject,
} from "../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveDocumentLayout,
  serializeUnifiedDocument,
} from "./index.ts";

const ALL_MODES: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];

function installCanvasMetricsMode(charWidthFactor: number | null) {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      if (charWidthFactor === null) {
        Object.defineProperty(canvas, "getContext", {
          configurable: true,
          value: () => null,
        });
      } else {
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
            const width = text.length * px * charWidthFactor;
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
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

describe("R3c Should-Fix #1 & #2: record-independent field creation & font-load-independent edit history", () => {
  it("Should-Fix #1: creating a data-bound text field on short vs 32-W record produces identical font size, box, anchor, and ABCD effective layout across all 3 modes", () => {
    const restore = installCanvasMetricsMode(0.95);
    try {
      for (const colorMode of ALL_MODES) {
        const makeStoreForRecord = (row: Record<string, string>) => {
          const doc = createDefaultUnifiedDocument({
            colorMode,
            widthMm: 60,
            heightMm: 24,
            dpi: 360,
            marginPreset: "small",
            bleedMm: 0,
          });
          const store = createUnifiedEditorStore(doc);
          store.getState().setTextMeasureContext({ row, index: 0 });
          const created = store.getState().createAndAddObject("text", {
            id: "field_1",
            content: "{{col}}",
          });
          expect(created.ok, colorMode).toBe(true);
          return store;
        };

        const storeShort = makeStoreForRecord({ col: "I" });
        const storeLong = makeStoreForRecord({ col: "W".repeat(32) });

        const objShort = storeShort.getState().document.objects[0] as UnifiedTextObject;
        const objLong = storeLong.getState().document.objects[0] as UnifiedTextObject;

        // Stored design must be field-for-field identical regardless of active record
        expect(objLong, colorMode).toEqual(objShort);
        expect(objShort.font_size_mm, colorMode).toBe(4);
        expect(objLong.font_size_mm, colorMode).toBe(4);
        expect(serializeUnifiedDocument(storeLong.getState().document), colorMode).toBe(
          serializeUnifiedDocument(storeShort.getState().document),
        );

        // When both inspect record "ABCD", effective layout is identical
        const effShort = resolveEffectiveDocumentLayout(storeShort.getState().document, {
          row: { col: "ABCD" },
          index: 2,
        });
        const effLong = resolveEffectiveDocumentLayout(storeLong.getState().document, {
          row: { col: "ABCD" },
          index: 2,
        });
        expect(effLong.effectiveDocument, colorMode).toEqual(effShort.effectiveDocument);
      }
    } finally {
      restore();
    }
  });

  it("Should-Fix #1 (datetime): creating a datetime object is independent of active record and clock", () => {
    const restore = installCanvasMetricsMode(0.6);
    try {
      const s1 = createUnifiedEditorStore(
        createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, dpi: 360 }),
      );
      s1.getState().setTextMeasureContext({
        row: { days: "1" },
        now: new Date("2026-01-01T00:00:00Z"),
        index: 0,
      });
      const r1 = s1.getState().createAndAddObject("datetime", {
        id: "dt_1",
        dt_format: "YYYY-MM-DD",
      });

      const s2 = createUnifiedEditorStore(
        createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, dpi: 360 }),
      );
      s2.getState().setTextMeasureContext({
        row: { days: "9999" },
        now: new Date("2026-12-31T23:59:59Z"),
        index: 50,
      });
      const r2 = s2.getState().createAndAddObject("datetime", {
        id: "dt_1",
        dt_format: "YYYY-MM-DD",
      });

      expect(r1.ok).toBe(true);
      expect(r2.ok).toBe(true);
      expect(serializeUnifiedDocument(s2.getState().document)).toBe(
        serializeUnifiedDocument(s1.getState().document),
      );
    } finally {
      restore();
    }
  });

  it("Should-Fix #2: moving a rectangle on a static auto-length doc before vs after font load persists identical document and history", () => {
    const buildBaseDoc = () => {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 360,
        marginPreset: "small",
        bleedMm: 0,
      });
      doc.canvas.length_mode = "auto";
      doc.objects.push(
        createUnifiedObject(
          "text",
          doc,
          {
            id: "txt_static",
            x_mm: 2,
            y_mm: 2,
            width_mm: 24,
            height_mm: 6,
            content: "STATIC FONT LOAD TEST TEXT",
            font_family: "CustomFont",
            font_size_mm: 4,
            text_box_mode: "free_size",
            fix_frame_size: false,
            wrap_text: false,
          },
          { stagger: false },
        ),
        createUnifiedObject(
          "shape",
          doc,
          {
            id: "rect_move",
            shape_kind: "rect",
            x_mm: 4,
            y_mm: 10,
            width_mm: 8,
            height_mm: 5,
          },
          { stagger: false },
        ),
      );
      return doc;
    };

    // Edit 1: BEFORE font metrics ready (Canvas2D unavailable -> fallback width)
    const restoreBefore = installCanvasMetricsMode(null);
    let docBeforeJson: string;
    let pastBeforeJson: string;
    try {
      const storeBefore = createUnifiedEditorStore();
      const loadBefore = storeBefore.getState().loadDocument(buildBaseDoc());
      expect(loadBefore.ok).toBe(true);
      expect(storeBefore.getState().updateObject("rect_move", { y_mm: 11 }).ok).toBe(true);
      docBeforeJson = serializeUnifiedDocument(storeBefore.getState().document);
      pastBeforeJson = JSON.stringify(storeBefore.getState().past);
      // Stored canvas width was NOT mutated by auto-length
      expect(storeBefore.getState().document.canvas.width_mm).toBe(60);
    } finally {
      restoreBefore();
    }

    // Edit 2: AFTER wide custom font loads (Canvas2D measures much wider glyphs)
    const restoreAfter = installCanvasMetricsMode(1.1);
    let docAfterJson: string;
    let pastAfterJson: string;
    let effLenAfter: number;
    try {
      const storeAfter = createUnifiedEditorStore();
      const loadAfter = storeAfter.getState().loadDocument(buildBaseDoc());
      expect(loadAfter.ok).toBe(true);
      expect(storeAfter.getState().updateObject("rect_move", { y_mm: 11 }).ok).toBe(true);
      docAfterJson = serializeUnifiedDocument(storeAfter.getState().document);
      pastAfterJson = JSON.stringify(storeAfter.getState().past);
      expect(storeAfter.getState().document.canvas.width_mm).toBe(60);
      effLenAfter = resolveEffectiveDocumentLayout(storeAfter.getState().document).effectiveDocument
        .canvas.width_mm;
    } finally {
      restoreAfter();
    }

    // Persisted document & history must be field-for-field identical regardless of font load timing
    expect(docAfterJson).toBe(docBeforeJson);
    expect(pastAfterJson).toBe(pastBeforeJson);
    // While runtime effective layout reflects the loaded font's actual auto-length
    expect(effLenAfter).toBeGreaterThan(60);
  });
});
