// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import {
  autoLengthUnifiedDocument,
  exportUnifiedPage,
  exportUnifiedPages,
} from "../canvas/export/index.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedColorMode,
  type UnifiedDocument,
} from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";

const EPSON_24_PROFILE: PrintModeProfile = {
  id: "epson_24",
  label: "24mm 连续带",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 256,
  tape_width_mm: 24,
  min_length_dots: 142,
  max_length_dots: 14173,
  media_shape: "continuous",
  upright_bitmap: false,
};

const EPSON_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  default_mode_id: "epson_24",
  modes: [EPSON_24_PROFILE],
  fields: { margin_mm: { supported: false } },
};

const PT_24_PROFILE: PrintModeProfile = {
  id: "pt_24",
  label: "24mm 连续带",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 256,
  tape_width_mm: 24,
  min_length_dots: 327,
  max_length_dots: 14173,
  min_margin_dots: 14,
  max_margin_dots: 425,
  margin_dots: 14,
  media_shape: "continuous",
  upright_bitmap: false,
};

const PT_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  default_mode_id: "pt_24",
  modes: [PT_24_PROFILE],
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 30 } },
};

const QL_62_BICOLOR_PROFILE: PrintModeProfile = {
  id: "ql_62",
  label: "62mm 黑红连续卷",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  tape_width_mm: 62,
  min_length_dots: 150,
  max_length_dots: 11811,
  min_margin_dots: 35,
  max_margin_dots: 35,
  margin_dots: 35,
  media_shape: "continuous",
  upright_bitmap: false,
};

const QL_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  default_mode_id: "ql_62",
  modes: [QL_62_BICOLOR_PROFILE],
  fields: { margin_mm: { supported: false, fixed: 2.96 } },
};

function installStub2DCanvas() {
  const origGetContext = HTMLCanvasElement.prototype.getContext;
  const origToDataURL = HTMLCanvasElement.prototype.toDataURL;
  HTMLCanvasElement.prototype.getContext = function getContext(
    this: HTMLCanvasElement,
    type: string,
  ) {
    if (type !== "2d") return null;
    const ctx = {
      canvas: this,
      fillStyle: "#ffffff",
      strokeStyle: "#000000",
      lineWidth: 1,
      globalAlpha: 1,
      imageSmoothingEnabled: true,
      font: "12px sans-serif",
      textBaseline: "top",
      textAlign: "left",
      save() {},
      restore() {},
      scale() {},
      translate() {},
      rotate() {},
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      rect() {},
      arc() {},
      clip() {},
      fill() {},
      stroke() {},
      fillRect() {},
      strokeRect() {},
      clearRect() {},
      drawImage() {},
      fillText() {},
      strokeText() {},
      setLineDash() {},
      measureText: (txt: string) => ({ width: txt.length * 8 }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(w * h * 4),
      }),
      putImageData() {},
    };
    return ctx as unknown as CanvasRenderingContext2D;
  } as typeof HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.toDataURL = function toDataURL() {
    const w = this.width || 1;
    const h = this.height || 1;
    const header = Buffer.alloc(24);
    header.writeUInt32BE(w, 16);
    header.writeUInt32BE(h, 20);
    return `data:image/png;base64,${header.toString("base64")}`;
  };
  return () => {
    HTMLCanvasElement.prototype.getContext = origGetContext;
    HTMLCanvasElement.prototype.toDataURL = origToDataURL;
  };
}

function makeMockMonoService() {
  return {
    convertMonochromeImage: async (pngBase64: string) => {
      const buf = Buffer.from(pngBase64, "base64");
      const width = buf.length >= 24 ? buf.readUInt32BE(16) : 1;
      const height = buf.length >= 24 ? buf.readUInt32BE(20) : 1;
      return {
        png_base64: pngBase64,
        width,
        height,
        black_ratio: 0.1,
        warnings: [],
      };
    },
  };
}

function buildAutoLengthDoc(
  colorMode: UnifiedColorMode,
  orientation: "landscape" | "portrait",
): { doc: UnifiedDocument; shapeId: string } {
  const base = createDefaultUnifiedDocument({
    colorMode,
    widthMm: colorMode === "bicolor_black_red" ? 60 : 50,
    heightMm: colorMode === "bicolor_black_red" ? 62 : 18.06,
    dpi: colorMode === "bicolor_black_red" ? 300 : 360,
  });
  base.canvas.orientation = orientation;
  if (orientation === "portrait") {
    const prevW = base.canvas.width_mm;
    base.canvas.width_mm = base.canvas.height_mm;
    base.canvas.height_mm = prevW;
  }
  base.canvas.margins_mm =
    colorMode === "bicolor_black_red"
      ? orientation === "portrait"
        ? { top: 2, right: 1.54, bottom: 2, left: 1.54 }
        : { top: 1.54, right: 2, bottom: 1.54, left: 2 }
      : orientation === "portrait"
        ? { top: 2, right: 1, bottom: 2, left: 1 }
        : { top: 1, right: 2, bottom: 1, left: 2 };
  base.canvas.length_mode = "auto";

  const store = createUnifiedEditorStore(base);
  if (colorMode === "monochrome") {
    store
      .getState()
      .setEditingMediaContext({ capabilities: EPSON_CAPS, profile: EPSON_24_PROFILE });
  } else if (colorMode === "bicolor_black_red") {
    store
      .getState()
      .setEditingMediaContext({ capabilities: QL_CAPS, profile: QL_62_BICOLOR_PROFILE });
  }
  const added = store.getState().createAndAddObject("shape", {
    x_mm: orientation === "portrait" ? 4 : 33.045,
    y_mm: orientation === "portrait" ? 33.045 : 4,
    width_mm: orientation === "portrait" ? 6 : 28.5,
    height_mm: orientation === "portrait" ? 28.5 : 6,
    fill_color: "#000000",
    stroke_color: "#000000",
  });
  if (!added.ok) throw new Error("failed to add shape");
  return { doc: store.getState().document, shapeId: added.value.id };
}

describe("Blocker 4: unified auto-length parity between canvas, single-page, and print/batch export", () => {
  it("Epson 24 mm landscape auto-length preserves object position and produces identical length on canvas and print export", async () => {
    const restore = installStub2DCanvas();
    try {
      const { doc, shapeId } = buildAutoLengthDoc("monochrome", "landscape");
      // Stored design width stays untouched (50 mm); effective layout computes 63.6 mm.
      expect(doc.canvas.width_mm).toBe(50);
      const effCanvas = resolveEffectiveDocumentLayout(doc, {
        capabilities: EPSON_CAPS,
        profile: EPSON_24_PROFILE,
      }).effectiveDocument.canvas;
      // Object at x=33.045, w=28.5 -> right edge 61.545 + trail 2 = 63.545 -> ceil(0.1 mm) = 63.6 mm
      expect(effCanvas.width_mm).toBeCloseTo(63.6, 2);

      const autoDoc = autoLengthUnifiedDocument(doc, {
        fitText: true,
        capabilities: EPSON_CAPS,
        profile: EPSON_24_PROFILE,
      });
      expect(autoDoc.canvas.width_mm).toBeCloseTo(effCanvas.width_mm, 3);
      const autoShape = autoDoc.objects.find((o) => o.id === shapeId);
      expect(autoShape?.x_mm).toBeCloseTo(33.045, 3);

      const single = await exportUnifiedPage(
        doc,
        { capabilities: EPSON_CAPS, profile: EPSON_24_PROFILE, rasterizeMonochrome: false },
        {},
        makeMockMonoService(),
      );
      const batch = await exportUnifiedPages(
        doc,
        {},
        { capabilities: EPSON_CAPS, profile: EPSON_24_PROFILE, rasterizeMonochrome: true },
        makeMockMonoService(),
      );
      expect(batch.pages).toHaveLength(1);
      expect(single.widthMm).toBeCloseTo(effCanvas.width_mm, 3);
      expect(batch.pages[0]?.finalLengthMm).toBeCloseTo(effCanvas.width_mm, 2);
      expect(batch.pages[0]?.widthPx).toBe(single.widthPx);
    } finally {
      restore();
    }
  });

  it("matches canvas length and object placement across all 3 color modes and both orientations", async () => {
    const restore = installStub2DCanvas();
    try {
      const cases: Array<{ mode: UnifiedColorMode; orient: "landscape" | "portrait" }> = [
        { mode: "monochrome", orient: "landscape" },
        { mode: "monochrome", orient: "portrait" },
        { mode: "bicolor_black_red", orient: "landscape" },
        { mode: "bicolor_black_red", orient: "portrait" },
        { mode: "full_color", orient: "landscape" },
        { mode: "full_color", orient: "portrait" },
      ];

      for (const { mode, orient } of cases) {
        const { doc, shapeId } = buildAutoLengthDoc(mode, orient);
        const caps =
          mode === "monochrome" ? EPSON_CAPS : mode === "bicolor_black_red" ? QL_CAPS : null;
        const prof =
          mode === "monochrome"
            ? EPSON_24_PROFILE
            : mode === "bicolor_black_red"
              ? QL_62_BICOLOR_PROFILE
              : null;
        const effCanvas = resolveEffectiveDocumentLayout(doc, {
          capabilities: caps,
          profile: prof,
        }).effectiveDocument.canvas;
        const canvasLen = orient === "portrait" ? effCanvas.height_mm : effCanvas.width_mm;
        expect(canvasLen).toBeCloseTo(63.6, 2);

        const autoDoc = autoLengthUnifiedDocument(doc, {
          fitText: true,
          capabilities: caps,
          profile: prof,
        });
        const autoLen = orient === "portrait" ? autoDoc.canvas.height_mm : autoDoc.canvas.width_mm;
        expect(autoLen).toBeCloseTo(canvasLen, 3);

        const autoShape = autoDoc.objects.find((o) => o.id === shapeId);
        const origShape = doc.objects.find((o) => o.id === shapeId);
        expect(autoShape?.x_mm).toBeCloseTo(origShape?.x_mm ?? -1, 3);
        expect(autoShape?.y_mm).toBeCloseTo(origShape?.y_mm ?? -1, 3);

        const batch = await exportUnifiedPages(
          doc,
          {},
          {
            capabilities: caps,
            profile: prof,
            rasterizeMonochrome: mode === "monochrome",
          },
          makeMockMonoService(),
        );
        expect(batch.pages).toHaveLength(1);
        expect(batch.pages[0]?.finalLengthMm).toBeCloseTo(canvasLen, 2);
      }
    } finally {
      restore();
    }
  });

  it("enforces the same device minimum length (e.g. PT 25.1 mm) on canvas and print export", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 18.06,
      dpi: 360,
    });
    base.canvas.margins_mm = { top: 1, right: 2, bottom: 1, left: 2 };
    const store = createUnifiedEditorStore(base);
    store.getState().setEditingMediaContext({ capabilities: PT_CAPS, profile: PT_24_PROFILE });
    store.getState().createAndAddObject("shape", {
      x_mm: 2,
      y_mm: 4,
      width_mm: 8,
      height_mm: 4,
    });
    expect(store.getState().updateCanvas({ length_mode: "auto" }).ok).toBe(true);

    const doc = store.getState().document;
    // Stored design width is untouched; effective layout computes exact PT-24 min length (25.1 mm)
    expect(doc.canvas.width_mm).toBe(50);
    const effDoc = resolveEffectiveDocumentLayout(doc, {
      capabilities: PT_CAPS,
      profile: PT_24_PROFILE,
    }).effectiveDocument;
    // PT-24 minFinalDots = 327 + 2*14 = 355 dots @ 360 dpi = 25.047 mm -> ceil(0.1 mm) = 25.1 mm
    expect(effDoc.canvas.width_mm).toBeCloseTo(25.1, 2);
    const autoDoc = autoLengthUnifiedDocument(doc, {
      fitText: true,
      capabilities: PT_CAPS,
      profile: PT_24_PROFILE,
    });
    expect(autoDoc.canvas.width_mm).toBeCloseTo(effDoc.canvas.width_mm, 3);
  });

  it("ignores objects inside hidden groups on both canvas and print export", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 18.06,
      dpi: 360,
    });
    base.canvas.margins_mm = { top: 1, right: 2, bottom: 1, left: 2 };
    const visibleShape = createUnifiedObject(
      "shape",
      base,
      { id: "s_vis", x_mm: 2, y_mm: 4, width_mm: 18, height_mm: 4 },
      { stagger: false },
    );
    const hiddenGroupShape = createUnifiedObject(
      "shape",
      base,
      { id: "s_hid", x_mm: 70, y_mm: 4, width_mm: 10, height_mm: 4, parent_id: "grp_hid" },
      { stagger: false },
    );
    base.groups.push({
      id: "grp_hid",
      name: "Hidden",
      parent_id: null,
      locked: false,
      visible: false,
      collapsed: false,
    });
    base.objects.push(visibleShape, hiddenGroupShape);

    const store = createUnifiedEditorStore(base);
    store
      .getState()
      .setEditingMediaContext({ capabilities: EPSON_CAPS, profile: EPSON_24_PROFILE });
    expect(store.getState().updateCanvas({ length_mode: "auto" }).ok).toBe(true);

    const doc = store.getState().document;
    // Stored design width stays untouched; effective layout ignores hidden group (20 + 2 = 22 mm)
    expect(doc.canvas.width_mm).toBe(50);
    const effCanvas = resolveEffectiveDocumentLayout(doc, {
      capabilities: EPSON_CAPS,
      profile: EPSON_24_PROFILE,
    }).effectiveDocument.canvas;
    // Only s_vis (ends at 20 mm) counts -> 20 + 2 = 22 mm, NOT 82 mm!
    expect(effCanvas.width_mm).toBeCloseTo(22, 2);
    const autoDoc = autoLengthUnifiedDocument(doc, {
      fitText: true,
      capabilities: EPSON_CAPS,
      profile: EPSON_24_PROFILE,
    });
    expect(autoDoc.canvas.width_mm).toBeCloseTo(22, 2);
  });
});
