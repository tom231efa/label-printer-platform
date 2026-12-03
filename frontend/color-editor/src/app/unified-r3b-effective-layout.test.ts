// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import { EMPTY_ASSET_REGISTRY } from "../canvas/asset-registry.ts";
import { exportUnifiedPage, exportUnifiedPages, exportUnifiedPng } from "../canvas/export/index.ts";
import { createDefaultUnifiedDocument, type UnifiedDocument } from "../model/index.ts";
import {
  computeUnifiedDocumentFingerprint,
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";
import { makeDataView } from "./unified-geometry-autofit-test-helpers.ts";

/**
 * Deterministic Canvas2D stub recording drawn text/rect operations into the emitted PNG data URL
 * so pixel/render equality assertions detect any difference in coordinates, dimensions, font size,
 * or page length across browse orders, single-page export, and batch export.
 */
function installDeterministicRecordingCanvas2D() {
  const originalCreateElement = document.createElement.bind(document);
  const parseFontPx = (fontStr: string): number => {
    const m = fontStr.match(/(\d+(?:\.\d+)?)px/);
    return m ? Number(m[1]) : 16;
  };
  const spy = vi.spyOn(document, "createElement").mockImplementation(((tagName: string) => {
    const el = originalCreateElement(tagName);
    if (tagName.toLowerCase() === "canvas") {
      const canvas = el as HTMLCanvasElement;
      const ops: string[] = [];
      let currentFont = "400 16px sans-serif";
      let currentFill = "#000000";
      const fakeCtx = {
        get font() {
          return currentFont;
        },
        set font(v: string) {
          currentFont = v;
        },
        get fillStyle() {
          return currentFill;
        },
        set fillStyle(v: string) {
          currentFill = v;
        },
        strokeStyle: "#000000",
        lineWidth: 1,
        lineCap: "butt",
        lineJoin: "miter",
        globalAlpha: 1,
        textAlign: "left",
        textBaseline: "alphabetic",
        imageSmoothingEnabled: true,
        shadowColor: "rgba(0,0,0,0)",
        shadowBlur: 0,
        shadowOffsetX: 0,
        shadowOffsetY: 0,
        save: () => ops.push("save"),
        restore: () => ops.push("restore"),
        translate: (x: number, y: number) => ops.push(`tr:${x.toFixed(2)},${y.toFixed(2)}`),
        rotate: (a: number) => ops.push(`rot:${a.toFixed(4)}`),
        scale: (x: number, y: number) => ops.push(`sc:${x.toFixed(3)},${y.toFixed(3)}`),
        setTransform: () => {},
        beginPath: () => {},
        closePath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        quadraticCurveTo: () => {},
        arc: () => {},
        ellipse: () => {},
        rect: (x: number, y: number, w: number, h: number) =>
          ops.push(`rect:${x.toFixed(2)},${y.toFixed(2)},${w.toFixed(2)},${h.toFixed(2)}`),
        roundRect: () => {},
        clip: () => {},
        fill: () => ops.push(`fill:${currentFill}`),
        stroke: () => ops.push("stroke"),
        fillRect: (x: number, y: number, w: number, h: number) =>
          ops.push(
            `fr:${x.toFixed(2)},${y.toFixed(2)},${w.toFixed(2)},${h.toFixed(2)}:${currentFill}`,
          ),
        strokeRect: () => {},
        clearRect: () => {},
        setLineDash: () => {},
        fillText: (text: string, x: number, y: number) =>
          ops.push(`ft:${currentFont}:${text}@${x.toFixed(2)},${y.toFixed(2)}`),
        strokeText: (text: string, x: number, y: number) =>
          ops.push(`st:${currentFont}:${text}@${x.toFixed(2)},${y.toFixed(2)}`),
        drawImage: (_img: unknown, ...args: number[]) =>
          ops.push(`di:${args.map((n) => Number(n).toFixed(2)).join(",")}`),
        measureText: (text: string) => {
          const px = parseFontPx(currentFont);
          let width = 0;
          for (const ch of text) {
            if (ch === "W" || ch === "M") width += px * 0.95;
            else if (ch === "I" || ch === "l" || ch === "i") width += px * 0.3;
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
        getImageData: (_x: number, _y: number, w: number, h: number) => ({
          width: w,
          height: h,
          data: new Uint8ClampedArray(Math.max(1, w * h * 4)).fill(255),
        }),
        putImageData: () => {},
        createPattern: () => null,
      };
      Object.defineProperty(canvas, "getContext", {
        configurable: true,
        value: () => fakeCtx,
      });
      Object.defineProperty(canvas, "toDataURL", {
        configurable: true,
        value: () => {
          const payload = `${String(canvas.width)}x${String(canvas.height)}|${ops.join(";")}`;
          return `data:image/png;base64,${btoa(unescape(encodeURIComponent(payload)))}`;
        },
      });
      Object.defineProperty(canvas, "toBlob", {
        configurable: true,
        value: (cb: (blob: Blob | null) => void) => {
          const payload = `${String(canvas.width)}x${String(canvas.height)}|${ops.join(";")}`;
          cb(new Blob([payload], { type: "image/png" }));
        },
      });
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

describe("R3b Blocker 2 & Should-Fix 4: single per-record effective layout across all entries", () => {
  it("Blocker 2 (review repro): right-aligned {{v}} + rect at x=21mm is browse-order-independent across all 3 color modes and both orientations", async () => {
    const restore = installDeterministicRecordingCanvas2D();
    try {
      const rows = [{ v: "I" }, { v: "W".repeat(12) }];
      const dataView = makeDataView(rows);
      const now = new Date("2026-06-15T12:00:00Z");

      for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
        for (const orientation of ["landscape", "portrait"] as const) {
          const base = createDefaultUnifiedDocument({
            colorMode,
            widthMm: orientation === "landscape" ? 40 : 24,
            heightMm: orientation === "landscape" ? 24 : 40,
            dpi: 300,
            marginPreset: "small",
            bleedMm: 0,
          });
          base.canvas.orientation = orientation;
          base.canvas.length_mode = "auto";

          const store = createUnifiedEditorStore(base);
          const textRes = store.getState().createAndAddObject("text", {
            content: "{{v}}",
            font_size_mm: 5,
            align: "right",
            valign: "top",
            x_mm: orientation === "landscape" ? 10 : 4,
            y_mm: orientation === "landscape" ? 6 : 10,
            width_mm: 10,
            height_mm: 6,
            text_box_mode: "free_size",
            fix_frame_size: false,
          });
          const rectRes = store.getState().createAndAddObject("shape", {
            shape_kind: "rect",
            x_mm: orientation === "landscape" ? 21 : 4,
            y_mm: orientation === "landscape" ? 6 : 21,
            width_mm: 2,
            height_mm: 2,
            fill_pattern: "solid",
            fill_color: "#000000",
          });
          expect(textRes.ok && rectRes.ok).toBe(true);
          if (!textRes.ok || !rectRes.ok) return;
          const textId = textRes.value.id;
          const rectId = rectRes.value.id;

          store.getState().markSaved();
          store.getState().clearHistory();
          const baselineDocJson = JSON.stringify(store.getState().document);
          const baselineFp = computeUnifiedDocumentFingerprint(store.getState().document);

          const targetSpec = {
            includeBleed: false,
            rasterizeMonochrome: false,
            draft: false,
          };

          // Browse to row 0 ("I"), then batch export
          store.getState().setTextMeasureContext({ row: rows[0], index: 0, now });
          expect(JSON.stringify(store.getState().document)).toBe(baselineDocJson);
          expect(computeUnifiedDocumentFingerprint(store.getState().document)).toBe(baselineFp);
          expect(store.getState().past).toHaveLength(0);

          const batchAfterRow0 = await exportUnifiedPages(
            store.getState().document,
            { dataView, now },
            targetSpec,
            { assets: EMPTY_ASSET_REGISTRY },
          );

          // Browse to row 1 ("WWWWWWWWWWWW"), then batch export
          store.getState().setTextMeasureContext({ row: rows[1], index: 1, now });
          expect(JSON.stringify(store.getState().document)).toBe(baselineDocJson);
          expect(computeUnifiedDocumentFingerprint(store.getState().document)).toBe(baselineFp);
          expect(store.getState().past).toHaveLength(0);

          const batchAfterRow1 = await exportUnifiedPages(
            store.getState().document,
            { dataView, now },
            targetSpec,
            { assets: EMPTY_ASSET_REGISTRY },
          );

          expect(batchAfterRow0.pages).toHaveLength(2);
          expect(batchAfterRow1.pages).toHaveLength(2);

          for (let idx = 0; idx < rows.length; idx += 1) {
            const p0 = batchAfterRow0.pages[idx];
            const p1 = batchAfterRow1.pages[idx];
            expect(p0?.pngBase64, `${colorMode}/${orientation} row ${String(idx)}`).toBe(
              p1?.pngBase64,
            );
            expect(p0?.widthMm).toBe(p1?.widthMm);
            expect(p0?.heightMm).toBe(p1?.heightMm);

            // Canvas layout, single page, single PNG, and batch all agree identically
            const layout = resolveEffectiveDocumentLayout(store.getState().document, {
              row: rows[idx],
              index: idx,
              now,
            });
            const effRect = layout.objectsById.get(rectId)?.effectiveObject;
            expect(effRect?.x_mm).toBe(orientation === "landscape" ? 21 : 4);
            expect(effRect?.y_mm).toBe(orientation === "landscape" ? 6 : 21);

            const effText = layout.objectsById.get(textId)?.effectiveObject;
            // Right edge stays anchored at x=20 (landscape) or x=14 (portrait)
            expect((effText?.x_mm ?? 0) + (effText?.width_mm ?? 0)).toBeCloseTo(
              orientation === "landscape" ? 20 : 14,
              2,
            );

            const single = await exportUnifiedPage(
              store.getState().document,
              targetSpec,
              { row: rows[idx], index: idx, now },
              { assets: EMPTY_ASSET_REGISTRY },
            );
            const png = await exportUnifiedPng(store.getState().document, {
              targetSpec,
              dataContext: { row: rows[idx], index: idx, now },
              services: { assets: EMPTY_ASSET_REGISTRY },
            });
            expect(single.widthMm).toBeCloseTo(layout.effectiveDocument.canvas.width_mm, 2);
            expect(single.heightMm).toBeCloseTo(layout.effectiveDocument.canvas.height_mm, 2);
            expect(png.widthMm).toBeCloseTo(layout.effectiveDocument.canvas.width_mm, 2);
            expect(png.heightMm).toBeCloseTo(layout.effectiveDocument.canvas.height_mm, 2);
            expect(p0?.widthMm).toBeCloseTo(layout.effectiveDocument.canvas.width_mm, 2);
            expect(p0?.heightMm).toBeCloseTo(layout.effectiveDocument.canvas.height_mm, 2);
            expect(single.pngBase64).toBe(p0?.pngBase64);
          }
        }
      }
    } finally {
      restore();
    }
  });

  it("Blocker 2 (static auto-length without onlyWhenDynamic): stored 85mm doc with 4..10mm shape resolves to 11mm in canvas, single-page, PNG, and batch across all 3 modes", async () => {
    const restore = installDeterministicRecordingCanvas2D();
    try {
      for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
        const doc: UnifiedDocument = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 85,
          heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
          dpi: 300,
          marginPreset: "none",
          bleedMm: 0,
        });
        doc.canvas.length_mode = "auto";
        doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const rect = createUnifiedObject("shape", doc, {
          shape_kind: "rect",
          x_mm: 4,
          y_mm: 4,
          width_mm: 6,
          height_mm: 6,
          fill_pattern: "solid",
          fill_color: "#000000",
        });
        doc.objects.push(rect);

        // Expected length: 10 + 1 = 11 mm (or QL bicolor min length 12.7 mm)
        const expectedWidthMm = colorMode === "bicolor_black_red" ? 12.7 : 11;
        const targetSpec = {
          includeBleed: false,
          rasterizeMonochrome: false,
          draft: false,
        };

        const layout = resolveEffectiveDocumentLayout(doc);
        expect(layout.effectiveDocument.canvas.width_mm, colorMode).toBeCloseTo(expectedWidthMm, 2);

        const single = await exportUnifiedPage(
          doc,
          targetSpec,
          {},
          { assets: EMPTY_ASSET_REGISTRY },
        );
        const png = await exportUnifiedPng(doc, {
          targetSpec,
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        const batch = await exportUnifiedPages(doc, {}, targetSpec, {
          assets: EMPTY_ASSET_REGISTRY,
        });

        expect(single.widthMm, `${colorMode} single`).toBeCloseTo(expectedWidthMm, 2);
        expect(png.widthMm, `${colorMode} png`).toBeCloseTo(expectedWidthMm, 2);
        expect(batch.pages[0]?.widthMm, `${colorMode} batch`).toBeCloseTo(expectedWidthMm, 2);
        expect(single.pngBase64, `${colorMode} single vs batch`).toBe(batch.pages[0]?.pngBase64);
      }
    } finally {
      restore();
    }
  });

  it("Blocker 2 (dynamic CODE_128 auto-length): 352x36px barcode on 18mm auto-length label expands page length instead of throwing barcode-exceeds-label across all 3 modes", async () => {
    const restore = installDeterministicRecordingCanvas2D();
    try {
      const rows = [{ code: "A1" }, { code: "LONG-CODE-128-PAYLOAD-0001" }];
      const dataView = makeDataView(rows);

      for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
        const dpi = colorMode === "monochrome" ? 360 : 300;
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 22,
          heightMm: colorMode === "bicolor_black_red" ? 62 : 18,
          dpi,
          marginPreset: "none",
          bleedMm: 0,
        });
        doc.canvas.length_mode = "auto";
        doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
        const barcode = createUnifiedObject("barcode", doc, {
          symbology: "CODE_128",
          content: "{{code}}",
          x_mm: 2,
          y_mm: 4,
          width_mm: 12,
          height_mm: 6,
          size_mode: "px",
          scale: 2,
          bar_height: 36,
        });
        doc.objects.push(barcode);

        const services = {
          assets: EMPTY_ASSET_REGISTRY,
          generateBarcode: async (body: Record<string, unknown>) => {
            const content = String(body.text ?? "");
            const w = content.length > 6 ? 352 : 96;
            const h = 36;
            return {
              png_base64: btoa(`${String(w)}x${String(h)}`),
              effective_scale: 2,
              width: w,
              height: h,
            };
          },
          inlineImageLoader: async (src: string) => {
            const b64 = src.split(",")[1] ?? "";
            const [wStr, hStr] = atob(b64).split("x");
            const width = Number(wStr) || 96;
            const height = Number(hStr) || 36;
            return {
              width,
              height,
              naturalWidth: width,
              naturalHeight: height,
            } as HTMLImageElement;
          },
        };

        const targetSpec = {
          includeBleed: false,
          rasterizeMonochrome: false,
          draft: false,
        };

        const batch = await exportUnifiedPages(doc, { dataView }, targetSpec, services);
        expect(batch.pages).toHaveLength(2);

        const singleLong = await exportUnifiedPage(
          doc,
          targetSpec,
          { row: rows[1], index: 1 },
          services,
        );
        const pngLong = await exportUnifiedPng(doc, {
          targetSpec,
          dataContext: { row: rows[1], index: 1 },
          services,
        });

        // 352 dots at 360 dpi = 24.836mm (at 300 dpi = 29.803mm); placed at x=2 + trail=1 -> >27mm / >32mm
        const expectedMinLen = (352 * 25.4) / dpi + 2 + 1 - 0.1;
        expect(batch.pages[1]?.widthMm, `${colorMode} batch long barcode`).toBeGreaterThanOrEqual(
          expectedMinLen,
        );
        expect(batch.pages[1]?.widthMm).toBeGreaterThan(batch.pages[0]?.widthMm ?? 0);
        expect(singleLong.widthMm, `${colorMode} single long barcode`).toBeCloseTo(
          batch.pages[1]?.widthMm ?? 0,
          2,
        );
        expect(pngLong.widthMm, `${colorMode} png long barcode`).toBeCloseTo(
          batch.pages[1]?.widthMm ?? 0,
          2,
        );
        expect(singleLong.pngBase64).toBe(batch.pages[1]?.pngBase64);
      }
    } finally {
      restore();
    }
  });

  it("Should-Fix 4 (color single-page vs batch pixel parity): 300 dpi document exported to 320 dpi VC-500W output produces bit-identical single-page and batch pages", async () => {
    const restore = installDeterministicRecordingCanvas2D();
    try {
      const rows = [{ v: "W".repeat(16) }];
      const dataView = makeDataView(rows);
      const now = new Date("2026-06-15T12:00:00Z");

      const doc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 85,
        heightMm: 25,
        dpi: 300,
        marginPreset: "small",
        bleedMm: 0,
      });
      const afText = createUnifiedObject("text", doc, {
        id: "t_af",
        content: "{{v}}",
        font_size_mm: 5,
        x_mm: 10,
        y_mm: 4,
        auto_fit: true,
      });
      const freeText = createUnifiedObject("text", doc, {
        id: "t_free",
        content: "{{v}}",
        font_size_mm: 3,
        x_mm: 5,
        y_mm: 16,
        text_box_mode: "free_size",
        fix_frame_size: false,
      });
      doc.objects.push(afText, freeText);

      const vcTargetSpec = {
        vc500wRollWidthMm: 25 as const,
        vc500wResolution: "vivid" as const, // 320 dpi vs doc 300 dpi
        includeBleed: false,
        draft: false,
      };

      const single = await exportUnifiedPage(
        doc,
        vcTargetSpec,
        { row: rows[0], index: 0, now },
        { assets: EMPTY_ASSET_REGISTRY },
      );
      const batch = await exportUnifiedPages(doc, { dataView, now }, vcTargetSpec, {
        assets: EMPTY_ASSET_REGISTRY,
      });

      expect(single.geometry.baseDpi).toBe(320);
      expect(batch.pages).toHaveLength(1);
      expect(single.widthPx).toBe(batch.pages[0]?.widthPx);
      expect(single.heightPx).toBe(batch.pages[0]?.heightPx);
      expect(single.pngBase64).toBe(batch.pages[0]?.pngBase64);
    } finally {
      restore();
    }
  });

  it("Principle 1 (loadDocument record & metric independence): loading the same document under record 1 vs record N yields field-for-field identical documents and identical effective layouts for every record", () => {
    const restore = installDeterministicRecordingCanvas2D();
    try {
      const rows = [
        { v: "A" },
        { v: "MEDIUM-ITEM-2026" },
        { v: "EXTRA-LONG-PRODUCT-CODE-9876543210-END" },
      ];
      const now = new Date("2026-06-15T12:00:00Z");

      for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
        const dpi =
          colorMode === "monochrome" ? 360 : colorMode === "bicolor_black_red" ? 300 : 320;
        const seedDoc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 50,
          heightMm: colorMode === "bicolor_black_red" ? 62 : 24,
          dpi,
          marginPreset: "small",
          bleedMm: 0,
        });
        seedDoc.canvas.length_mode = "auto";
        seedDoc.objects.push(
          createUnifiedObject("text", seedDoc, {
            id: "free_dyn",
            content: "{{v}}",
            font_size_mm: 4.5,
            x_mm: 8,
            y_mm: 4,
            width_mm: 14,
            height_mm: 6,
            align: "right",
            text_box_mode: "free_size",
            fix_frame_size: false,
          }),
          createUnifiedObject("text", seedDoc, {
            id: "free_static_stale",
            content: "Static Header With Outdated Box",
            font_size_mm: 4,
            x_mm: 4,
            y_mm: 12,
            width_mm: 10, // intentionally stale narrow width to prove loadDocument does not rewrite it
            height_mm: 5,
            text_box_mode: "free_size",
            fix_frame_size: false,
          }),
        );
        const serialized = JSON.stringify(seedDoc);

        // Load while viewing record 1 (index 0)
        const storeAtFirst = createUnifiedEditorStore();
        storeAtFirst.getState().setTextMeasureContext({ row: rows[0], index: 0, now });
        const resFirst = storeAtFirst.getState().loadDocument(serialized);
        expect(resFirst.ok, `${colorMode} load at record 1`).toBe(true);

        // Load while viewing record N (last index)
        const storeAtLast = createUnifiedEditorStore();
        storeAtLast.getState().setTextMeasureContext({
          row: rows[rows.length - 1],
          index: rows.length - 1,
          now,
        });
        const resLast = storeAtLast.getState().loadDocument(serialized);
        expect(resLast.ok, `${colorMode} load at record N`).toBe(true);

        const docFirst = storeAtFirst.getState().document;
        const docLast = storeAtLast.getState().document;

        // Loaded documents must be field-for-field identical and unchanged from serialized input
        expect(docFirst, `${colorMode} loaded doc equality`).toEqual(docLast);
        expect(JSON.stringify(docFirst), `${colorMode} matches input`).toBe(serialized);
        expect(docFirst.objects.find((o) => o.id === "free_static_stale")?.width_mm).toBe(10);
        expect(docFirst.canvas.width_mm).toBe(50);

        // Subsequent effective layouts for EVERY record must match identically across both stores
        const widthsByRecord: number[] = [];
        for (let idx = 0; idx < rows.length; idx += 1) {
          const layoutFirst = resolveEffectiveDocumentLayout(docFirst, {
            row: rows[idx],
            index: idx,
            now,
          });
          const layoutLast = resolveEffectiveDocumentLayout(docLast, {
            row: rows[idx],
            index: idx,
            now,
          });
          expect(
            layoutFirst.effectiveDocument,
            `${colorMode} record ${String(idx)} effectiveDocument`,
          ).toEqual(layoutLast.effectiveDocument);
          expect(
            layoutFirst.entries.map((e) => e.occupiedBounds),
            `${colorMode} record ${String(idx)} occupiedBounds`,
          ).toEqual(layoutLast.entries.map((e) => e.occupiedBounds));
          widthsByRecord.push(
            layoutFirst.objectsById.get("free_dyn")?.effectiveObject.width_mm ?? 0,
          );
        }
        expect(widthsByRecord[2] ?? 0).toBeGreaterThan(widthsByRecord[1] ?? 0);
        expect(widthsByRecord[1] ?? 0).toBeGreaterThan(widthsByRecord[0] ?? 0);

        // Explicit user edit of static text tightens design box independently of active record context
        const editResFirst = storeAtFirst
          .getState()
          .updateObject("free_static_stale", { font_size_mm: 5 });
        const editResLast = storeAtLast
          .getState()
          .updateObject("free_static_stale", { font_size_mm: 5 });
        expect(editResFirst.ok && editResLast.ok).toBe(true);
        expect(storeAtFirst.getState().document).toEqual(storeAtLast.getState().document);
      }
    } finally {
      restore();
    }
  });
});
