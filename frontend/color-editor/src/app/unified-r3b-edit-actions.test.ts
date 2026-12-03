// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import { EMPTY_ASSET_REGISTRY } from "../canvas/asset-registry.ts";
import { buildSelectedObjectsUnifiedDocument, exportUnifiedPng } from "../canvas/export/index.ts";
import { buildTextTransformUpdate } from "../canvas/guides/text-transform-helpers.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedTextObject,
} from "../model/index.ts";
import { createUnifiedEditorStore, resolveEffectiveDocumentLayout } from "../store/index.ts";
import { alignToAreaOrTape } from "./unified-canvas-geometry-actions.ts";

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
        fillStyle: "#000000",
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
        save: () => {},
        restore: () => {},
        translate: () => {},
        rotate: () => {},
        scale: () => {},
        setTransform: () => {},
        beginPath: () => {},
        closePath: () => {},
        moveTo: () => {},
        lineTo: () => {},
        quadraticCurveTo: () => {},
        arc: () => {},
        ellipse: () => {},
        rect: () => {},
        roundRect: () => {},
        clip: () => {},
        fill: () => {},
        stroke: () => {},
        fillRect: () => {},
        strokeRect: () => {},
        clearRect: () => {},
        setLineDash: () => {},
        fillText: () => {},
        strokeText: () => {},
        drawImage: () => {},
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
        value: () =>
          `data:image/png;base64,${Buffer.from(`stub:${canvas.width}x${canvas.height}`).toString("base64")}`,
      });
      Object.defineProperty(canvas, "toBlob", {
        configurable: true,
        value: (cb: (b: Blob | null) => void) => {
          cb(new Blob([`stub:${canvas.width}x${canvas.height}`], { type: "image/png" }));
        },
      });
    }
    return el;
  }) as typeof document.createElement);
  return () => spy.mockRestore();
}

describe("R3b Blocker 6: copy/paste, snippet insert, align, distribute, rotate, and selection export follow Principle 3 across all 3 color modes", () => {
  it("Example 1: copying a grouped auto-fit text + shape and pasting with dx=8mm shifts both in lockstep (and snippet insert dx=10mm shifts auto-fit anchor too)", () => {
    const restore = installDeterministicCanvas();
    try {
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 20,
          dpi: 300,
          marginPreset: "small",
          bleedMm: 0,
        });
        const store = createUnifiedEditorStore(doc);
        const textRes = store.getState().createAndAddObject("text", {
          content: "A",
          font_size_mm: 4,
          x_mm: 24,
          y_mm: 6,
        });
        const shapeRes = store.getState().createAndAddObject("shape", {
          x_mm: 29,
          y_mm: 6,
          width_mm: 4,
          height_mm: 6,
        });
        if (!textRes.ok || !shapeRes.ok) throw new Error("failed to add group items");
        store.getState().setObjectsAutoFit([textRes.value.id], true);
        const groupRes = store.getState().createGroup([textRes.value.id, shapeRes.value.id]);
        if (!groupRes.ok) throw new Error("failed to create group");

        const origLayout = resolveEffectiveDocumentLayout(store.getState().document);
        const origTextEff = origLayout.objectsById.get(textRes.value.id)?.effectiveObject;
        if (!origTextEff) throw new Error("missing orig text effective layout");

        expect(store.getState().copyObjects([textRes.value.id, shapeRes.value.id]).ok).toBe(true);
        const pasted = store.getState().pasteObjects({ dx: 8, dy: 0 });
        expect(pasted.ok, `${colorMode} paste`).toBe(true);
        if (!pasted.ok) continue;

        const pastedText = pasted.value.find((o) => o.type === "text");
        const pastedShape = pasted.value.find((o) => o.type === "shape");
        if (!pastedText || !pastedShape) throw new Error("missing pasted items");

        const afterLayout = resolveEffectiveDocumentLayout(store.getState().document);
        const pastedTextEff = afterLayout.objectsById.get(pastedText.id)?.effectiveObject;
        if (!pastedTextEff) throw new Error("missing pasted text effective layout");

        expect(pastedShape.x_mm, `${colorMode} shape shifted +8`).toBeCloseTo(37, 2);
        expect(
          pastedTextEff.x_mm - origTextEff.x_mm,
          `${colorMode} auto-fit text shifted +8`,
        ).toBeCloseTo(8, 2);

        // Undo + Redo preserves shifted copy without snapping back onto original
        expect(store.getState().undo().ok).toBe(true);
        expect(store.getState().document.objects.length).toBe(2);
        expect(store.getState().redo().ok).toBe(true);
        const redoneLayout = resolveEffectiveDocumentLayout(store.getState().document);
        const redoneTextEff = redoneLayout.objectsById.get(pastedText.id)?.effectiveObject;
        expect(
          (redoneTextEff?.x_mm ?? 0) - origTextEff.x_mm,
          `${colorMode} redone text shifted +8`,
        ).toBeCloseTo(8, 2);

        // Snippet insert with dx=10mm shifts auto-fit anchor cleanly
        const origTextDesign = store
          .getState()
          .document.objects.find((o) => o.id === textRes.value.id);
        if (!origTextDesign) throw new Error("missing orig text design");
        const snipRes = store.getState().insertSnippet(
          {
            objects: [{ ...origTextDesign, parent_id: null }],
            groups: [],
            tableGroups: [],
          },
          { offsetMm: { dx: 10, dy: 0 } },
        );
        expect(snipRes.ok, `${colorMode} snippet`).toBe(true);
        if (!snipRes.ok) continue;
        const insertedId = snipRes.value.objects[0]?.id;
        if (!insertedId) throw new Error("missing snippet object id");
        const snipLayout = resolveEffectiveDocumentLayout(store.getState().document);
        const snipTextEff = snipLayout.objectsById.get(insertedId)?.effectiveObject;
        expect(
          (snipTextEff?.x_mm ?? 0) - origTextEff.x_mm,
          `${colorMode} snippet auto-fit shifted +10`,
        ).toBeCloseTo(10, 2);
      }
    } finally {
      restore();
    }
  });

  it("Example 2: enabling auto-fit on 16 Ws, switching to X, right-aligning reaches safe right 89mm, and rotating never writes per-record font/box to doc or history", () => {
    const restore = installDeterministicCanvas();
    try {
      const rows = [{ col: "W".repeat(16) }, { col: "X" }];
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 20,
          dpi: 300,
          marginPreset: "small", // safe X: [1..89]
          bleedMm: 0,
        });
        const store = createUnifiedEditorStore(doc);
        store.getState().setTextMeasureContext({ row: rows[0], index: 0 });
        const created = store.getState().createAndAddObject("text", {
          content: "{{col}}",
          font_size_mm: 4,
          x_mm: 20,
          y_mm: 6,
        });
        if (!created.ok) throw new Error("failed to create text");
        const id = created.value.id;
        store.getState().setObjectsAutoFit([id], true);

        const designBeforeRecordSwitch = structuredClone(
          store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject,
        );

        // Switch active record to short 'X' (never mutates doc)
        store.getState().setTextMeasureContext({ row: rows[1], index: 1 });

        // Right-align against printable safe area [1..89]
        const alignRes = store.getState().alignObjects([id], "right", "safe_area");
        expect(alignRes.ok, `${colorMode} align right`).toBe(true);

        const afterAlignDoc = store.getState().document;
        const alignedDesign = afterAlignDoc.objects.find((o) => o.id === id) as UnifiedTextObject;
        // Design font size and box dimensions remain untouched design values!
        expect(alignedDesign.font_size_mm).toBe(designBeforeRecordSwitch.font_size_mm);
        expect(alignedDesign.width_mm).toBe(designBeforeRecordSwitch.width_mm);
        expect(alignedDesign.height_mm).toBe(designBeforeRecordSwitch.height_mm);

        // Effective bounds for current record 'X' sit flush against right safe edge 89 mm!
        const effAfterAlign = resolveEffectiveDocumentLayout(afterAlignDoc, {
          row: rows[1],
          index: 1,
        }).objectsById.get(id);
        expect(effAfterAlign?.occupiedBounds.right, `${colorMode} aligned right edge`).toBeCloseTo(
          89,
          1,
        );

        // Also verify alignToAreaOrTape ("align-tape-start") lands flush on left safe edge 1 mm
        expect(alignToAreaOrTape(store, "align-tape-start", [id]).ok).toBe(true);
        const effAfterTapeStart = resolveEffectiveDocumentLayout(store.getState().document, {
          row: rows[1],
          index: 1,
        }).objectsById.get(id);
        expect(effAfterTapeStart?.occupiedBounds.left, `${colorMode} align-tape-start`).toBeCloseTo(
          1,
          1,
        );

        // Rotate the same object by 45° -> MUST NOT write current record's font/size/pos into doc or history!
        const beforeRotate = structuredClone(
          store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject,
        );
        expect(store.getState().rotateObjects([id], 45).ok).toBe(true);
        const afterRotate = store
          .getState()
          .document.objects.find((o) => o.id === id) as UnifiedTextObject;
        expect(afterRotate.rotation_deg).toBe(45);
        expect(afterRotate.font_size_mm).toBe(beforeRotate.font_size_mm);
        expect(afterRotate.width_mm).toBe(beforeRotate.width_mm);
        expect(afterRotate.height_mm).toBe(beforeRotate.height_mm);
        expect(afterRotate.x_mm).toBe(beforeRotate.x_mm);
        expect(afterRotate.y_mm).toBe(beforeRotate.y_mm);
        expect(afterRotate.auto_fit_anchor).toEqual(beforeRotate.auto_fit_anchor);

        // Multi-select pure rotation via canvas transformer applies center delta only, never bakes effective width
        const multiPatch = buildTextTransformUpdate({
          obj: beforeRotate,
          baseWidthMm: 88,
          baseHeightMm: 6,
          scaleX: 1,
          scaleY: 1,
          centerXMm: 50,
          centerYMm: 12,
          startCenterXMm: 45,
          startCenterYMm: 10,
          rotationDeg: 30,
          isSingleSelection: false,
          activeAnchor: "rotater",
        });
        expect(multiPatch.patch.x_mm).toBeCloseTo(beforeRotate.x_mm + 5, 3);
        expect(multiPatch.patch.y_mm).toBeCloseTo(beforeRotate.y_mm + 2, 3);
        expect(multiPatch.patch.width_mm).toBeUndefined();
        expect(multiPatch.patch.height_mm).toBeUndefined();

        // Undo rotation restores exact pre-rotation state
        expect(store.getState().undo().ok).toBe(true);
        expect(store.getState().document.objects.find((o) => o.id === id)).toEqual(beforeRotate);
      }
    } finally {
      restore();
    }
  });

  it("Example 3: enabling auto-fit on X, switching to 16 Ws, and exporting selected-only PNG yields the 16-W effective frame across all 3 color modes without mutating doc", async () => {
    const restore = installDeterministicCanvas();
    try {
      const rows = [{ col: "X" }, { col: "W".repeat(16) }];
      for (const colorMode of ALL_MODES) {
        const doc = createDefaultUnifiedDocument({
          colorMode,
          widthMm: 90,
          heightMm: 20,
          dpi: 300,
          marginPreset: "small", // safe X: [1..89] -> 88mm wide
          bleedMm: 0,
        });
        const store = createUnifiedEditorStore(doc);
        store.getState().setTextMeasureContext({ row: rows[0], index: 0 });
        const created = store.getState().createAndAddObject("text", {
          content: "{{col}}",
          font_size_mm: 4,
          x_mm: 20,
          y_mm: 6,
        });
        if (!created.ok) throw new Error("failed to create text");
        const id = created.value.id;
        store.getState().setObjectsAutoFit([id], true);

        const docBeforeExport = JSON.stringify(store.getState().document);

        // Switch to 16 Ws record and compute expected effective bounds
        const effW16 = resolveEffectiveDocumentLayout(store.getState().document, {
          row: rows[1],
          index: 1,
        }).objectsById.get(id);
        if (!effW16) throw new Error("missing effective 16-W layout");
        const expectedW = effW16.occupiedBounds.right - effW16.occupiedBounds.left;
        const expectedH = effW16.occupiedBounds.bottom - effW16.occupiedBounds.top;
        expect(expectedW, `${colorMode} expected wide 16-W width`).toBeGreaterThan(80);
        expect(expectedH, `${colorMode} expected compact 16-W height`).toBeLessThan(12);

        const cropped = buildSelectedObjectsUnifiedDocument(store.getState().document, [id], {
          dataContext: { row: rows[1], index: 1 },
        });
        expect(cropped.canvas.width_mm, `${colorMode} cropped width`).toBeCloseTo(expectedW, 2);
        expect(cropped.canvas.height_mm, `${colorMode} cropped height`).toBeCloseTo(expectedH, 2);
        expect((cropped.objects[0] as UnifiedTextObject).content).toBe("W".repeat(16));
        expect((cropped.objects[0] as UnifiedTextObject).auto_fit).toBe(false);

        const png = await exportUnifiedPng(store.getState().document, {
          selectedOnly: true,
          selectedIds: [id],
          dataContext: { row: rows[1], index: 1 },
          targetSpec: { rasterizeMonochrome: false, includeBleed: false },
          services: { assets: EMPTY_ASSET_REGISTRY },
        });
        expect(png.widthMm, `${colorMode} PNG selectedOnly width`).toBeCloseTo(expectedW, 2);
        expect(png.heightMm, `${colorMode} PNG selectedOnly height`).toBeCloseTo(expectedH, 2);

        // Source document untouched!
        expect(JSON.stringify(store.getState().document)).toBe(docBeforeExport);
      }
    } finally {
      restore();
    }
  });

  it("distributes objects including dynamic free_size text using current-record effective bounds without writing effective box back to design", () => {
    const restore = installDeterministicCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 100,
        heightMm: 20,
        dpi: 300,
        marginPreset: "small",
        bleedMm: 0,
      });
      const store = createUnifiedEditorStore(doc);
      const longRow = { tag: "WWWWWWWW" };
      store.getState().setTextMeasureContext({ row: longRow, index: 0 });
      const leftBox = store.getState().createAndAddObject("shape", {
        x_mm: 5,
        y_mm: 5,
        width_mm: 6,
        height_mm: 8,
      });
      const midText = store.getState().createAndAddObject("text", {
        content: "{{tag}}",
        text_box_mode: "free_size",
        fix_frame_size: false,
        align: "center",
        font_size_mm: 4,
        x_mm: 20,
        y_mm: 6,
      });
      const rightBox = store.getState().createAndAddObject("shape", {
        x_mm: 85,
        y_mm: 5,
        width_mm: 6,
        height_mm: 8,
      });
      if (!leftBox.ok || !midText.ok || !rightBox.ok) throw new Error("failed to create items");

      const midBeforeWidth = store
        .getState()
        .document.objects.find((o) => o.id === midText.value.id)?.width_mm;

      expect(
        store
          .getState()
          .distributeObjects([leftBox.value.id, midText.value.id, rightBox.value.id], "horizontal")
          .ok,
      ).toBe(true);

      const afterDoc = store.getState().document;
      const midAfterDesign = afterDoc.objects.find((o) => o.id === midText.value.id);
      expect(midAfterDesign?.width_mm).toBe(midBeforeWidth);

      const effLayout = resolveEffectiveDocumentLayout(afterDoc, { row: longRow, index: 0 });
      const bLeft = effLayout.objectsById.get(leftBox.value.id)?.occupiedBounds;
      const bMid = effLayout.objectsById.get(midText.value.id)?.occupiedBounds;
      const bRight = effLayout.objectsById.get(rightBox.value.id)?.occupiedBounds;
      if (!bLeft || !bMid || !bRight) throw new Error("missing effective bounds");

      // Gaps on both sides of the dynamically expanded free_size text must be equal!
      const gap1 = bMid.left - bLeft.right;
      const gap2 = bRight.left - bMid.right;
      expect(gap1).toBeCloseTo(gap2, 1);
    } finally {
      restore();
    }
  });
});
