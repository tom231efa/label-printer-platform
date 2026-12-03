// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { exportUnifiedPages } from "../canvas/export/index.ts";
import { collectExportBoundsWarnings } from "../canvas/export/unified-bounds-warnings.ts";
import {
  buildPhysicalSizeInfo,
  computeUnifiedEstimatedUsage,
} from "../features/print-dialog/index.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  computeAutoFitTextLayout,
  createUnifiedObject,
  evaluateDocumentBoundsIssues,
  resolveEffectiveDocumentLayout,
} from "../store/index.ts";
import { filterRegularMarginOverflowIds } from "../store/unified-shape-issues.ts";

function installStub2DCanvas(): () => void {
  const orig = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(
    this: HTMLCanvasElement,
    type: string,
  ) {
    if (type !== "2d") return null;
    const w = Math.max(1, this.width || 1);
    const h = Math.max(1, this.height || 1);
    let fillStyle = "#000000";
    let font = "12px sans-serif";
    let drawnNonWhite = false;
    return {
      canvas: this,
      get fillStyle() {
        return fillStyle;
      },
      set fillStyle(v: string) {
        fillStyle = String(v);
      },
      strokeStyle: "#000000",
      lineWidth: 1,
      lineCap: "butt",
      lineJoin: "miter",
      globalAlpha: 1,
      imageSmoothingEnabled: false,
      get font() {
        return font;
      },
      set font(v: string) {
        font = String(v);
      },
      textAlign: "left",
      textBaseline: "alphabetic",
      save() {},
      restore() {},
      scale() {},
      translate() {},
      rotate() {},
      transform() {},
      setTransform() {},
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      rect() {},
      roundRect() {},
      ellipse() {},
      arc() {},
      clip() {},
      setLineDash() {},
      fillRect(_x: number, _y: number, rw: number, rh: number) {
        const isWhite =
          fillStyle === "#fff" ||
          fillStyle === "#ffffff" ||
          fillStyle === "white" ||
          fillStyle === "rgb(255, 255, 255)";
        if (!isWhite && rw > 0 && rh > 0) drawnNonWhite = true;
      },
      strokeRect() {
        drawnNonWhite = true;
      },
      fill() {
        const isWhite = fillStyle === "#fff" || fillStyle === "#ffffff" || fillStyle === "white";
        if (!isWhite) drawnNonWhite = true;
      },
      stroke() {
        drawnNonWhite = true;
      },
      clearRect() {},
      drawImage() {
        drawnNonWhite = true;
      },
      fillText() {
        drawnNonWhite = true;
      },
      measureText(text: string) {
        const match = /(\d+(?:\.\d+)?)px/.exec(font);
        const fontPx = match ? Number(match[1]) : 12;
        return {
          width: Math.max(1, text.length * fontPx * 0.6),
          actualBoundingBoxAscent: fontPx * 0.8,
          actualBoundingBoxDescent: fontPx * 0.2,
          fontBoundingBoxAscent: fontPx * 0.9,
          fontBoundingBoxDescent: fontPx * 0.25,
        };
      },
      getImageData() {
        const out = new Uint8ClampedArray(w * h * 4);
        out.fill(255);
        if (drawnNonWhite) {
          out[0] = 0;
          out[1] = 0;
          out[2] = 0;
          out[3] = 255;
        }
        return { data: out, width: w, height: h };
      },
      putImageData() {},
    } as unknown as CanvasRenderingContext2D;
  } as typeof HTMLCanvasElement.prototype.getContext;
  return () => {
    HTMLCanvasElement.prototype.getContext = orig;
  };
}

const QL_29X90_FIXED_DIE_CUT: PrintModeProfile = {
  id: "dk_1201_29x90",
  label: "DK-1201 29×90 mm",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 306, // ~25.91 mm
  tape_width_mm: 29,
  min_length_dots: 991,
  max_length_dots: 991, // min === max => fixedLength = true (~83.9 mm image + 3mm margin each side => 90mm final)
  min_margin_dots: 36, // ~3.05 mm
  max_margin_dots: 36,
  margin_dots: 36,
  media_shape: "die_cut",
  upright_bitmap: false,
};

const QL_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  default_mode_id: "dk_1201_29x90",
  modes: [QL_29X90_FIXED_DIE_CUT],
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
  },
};

const EPSON_24_CONTINUOUS: PrintModeProfile = {
  id: "epson_24_cont",
  label: "Epson 24mm",
  feed_dpi: 180,
  head_dpi: 180,
  printable_height_points: 128,
  tape_width_mm: 24,
  min_length_dots: 71,
  max_length_dots: 709, // ~100 mm max length cap
  min_margin_dots: 0,
  max_margin_dots: 0,
  media_shape: "continuous",
  upright_bitmap: false,
};

const EPSON_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  default_mode_id: "epson_24_cont",
  modes: [EPSON_24_CONTINUOUS],
  fields: {
    margin_mm: { supported: false },
  },
};

const QL_62_BICOLOR_CONTINUOUS: PrintModeProfile = {
  id: "dk_2251_bicolor",
  label: "DK-2251 62mm",
  feed_dpi: 300,
  head_dpi: 300,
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

describe("R3C Item 7: portrait color/mono finalLengthMm uses actual feed axis (height_mm)", () => {
  it("VC-500W 50x87 mm portrait auto-length reports finalLengthMm=87 and never says 画布 50 × 50 mm", async () => {
    const restore = installStub2DCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 50,
        heightMm: 50,
        dpi: 300,
      });
      doc.canvas.orientation = "portrait";
      doc.canvas.length_mode = "auto";
      doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
      const box = createUnifiedObject("shape", doc, {
        shape_kind: "rect",
        x_mm: 5,
        y_mm: 5,
        width_mm: 40,
        height_mm: 80, // ends at y=85 + 2mm bottom margin => 87 mm feed length
        fill_pattern: "solid",
        fill_color: "#2255aa",
        stroke_color: "transparent",
        stroke_width_mm: 0,
      });
      doc.objects.push(box);

      const batch = await exportUnifiedPages(doc, {}, { dpiOverride: 320 });
      expect(batch.pages).toHaveLength(1);
      const page = batch.pages[0]!;
      expect(page.widthMm).toBeCloseTo(50, 1);
      expect(page.heightMm).toBeCloseTo(87, 1);
      expect(page.finalLengthMm).toBeCloseTo(87, 1);

      const sizeInfo = buildPhysicalSizeInfo({
        currentPage: {
          sourceIndex: 0,
          pngBase64: page.pngBase64,
          widthPx: page.widthPx,
          heightPx: page.heightPx,
          widthMm: page.widthMm,
          heightMm: page.heightMm,
          finalLengthMm: page.finalLengthMm,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          cutAfter: true,
          halfCutAfter: false,
        },
        leadingPadMm: 0,
        canvas: doc.canvas,
        tilingEnabled: false,
        unit: "mm",
      });
      expect(sizeInfo.label).toBe("50 × 87 mm");
      expect(sizeInfo.title).toBeUndefined();

      // Even if printed cross-width differs slightly from canvas, tooltip must cite 50 × 87 mm, not 50 × 50 mm
      const clippedInfo = buildPhysicalSizeInfo({
        currentPage: {
          sourceIndex: 0,
          pngBase64: page.pngBase64,
          widthPx: page.widthPx,
          heightPx: page.heightPx,
          widthMm: 48,
          heightMm: page.heightMm,
          finalLengthMm: page.finalLengthMm,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          cutAfter: true,
          halfCutAfter: false,
        },
        leadingPadMm: 0,
        canvas: doc.canvas,
        tilingEnabled: false,
        unit: "mm",
      });
      expect(clippedInfo.title).toContain("87");
      expect(clippedInfo.title).not.toContain("50 × 50");

      const totalLen = computeUnifiedEstimatedUsage(
        {
          kind: "native",
          printerId: "vc500w",
          adapter: "brother_vc500w",
          totalSourcePages: 1,
          totalOutputPages: 2,
          pages: [
            {
              sourceIndex: 0,
              pngBase64: page.pngBase64,
              widthPx: page.widthPx,
              heightPx: page.heightPx,
              widthMm: page.widthMm,
              heightMm: page.heightMm,
              finalLengthMm: page.finalLengthMm,
              deviceMarginMm: 0,
              hasDeviceMargin: false,
              cutAfter: true,
              halfCutAfter: false,
            },
          ],
          outputOrder: [0, 0],
          cutAfter: [true, true],
          halfCutAfter: [false, false],
          warnings: [],
          profile: null,
          effectiveSettings: null,
          schedulingSummary: null,
          dispatchMode: "fixed",
          autoDistribute: false,
          splitPlan: null,
          variants: [],
          groupRejections: {},
          nativeRequest: null,
          batchRequest: null,
          plan: batch.plan,
          nextSequence: batch.nextSequence,
          ippFormat: undefined,
        },
        null,
        2,
      );
      expect(totalLen?.totalMm).toBeCloseTo(174, 1);
    } finally {
      restore();
    }
  });

  it("bicolor portrait and generic portrait mono also report finalLengthMm along height_mm", async () => {
    const restore = installStub2DCanvas();
    try {
      const biDoc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 62,
        heightMm: 87,
        dpi: 300,
      });
      biDoc.canvas.orientation = "portrait";
      biDoc.canvas.length_mode = "fixed";
      biDoc.objects.push(
        createUnifiedObject("shape", biDoc, {
          shape_kind: "rect",
          x_mm: 10,
          y_mm: 10,
          width_mm: 20,
          height_mm: 30,
          fill_color: "#000000",
        }),
      );
      const biBatch = await exportUnifiedPages(
        biDoc,
        {},
        { capabilities: QL_CAPS, profile: QL_62_BICOLOR_CONTINUOUS },
      );
      expect(biBatch.pages[0]?.finalLengthMm).toBeCloseTo(87, 1);

      const monoDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 40,
        heightMm: 75,
        dpi: 300,
      });
      monoDoc.canvas.orientation = "portrait";
      monoDoc.canvas.length_mode = "fixed";
      monoDoc.objects.push(
        createUnifiedObject("shape", monoDoc, {
          shape_kind: "rect",
          x_mm: 5,
          y_mm: 5,
          width_mm: 20,
          height_mm: 20,
          fill_color: "#000000",
        }),
      );
      const monoBatch = await exportUnifiedPages(monoDoc, {}, { rasterizeMonochrome: false });
      expect(monoBatch.pages[0]?.finalLengthMm).toBeCloseTo(75, 1);
    } finally {
      restore();
    }
  });
});

describe("R3C Blocker 2: trailing-end overflow checks use autoLengthApplied, never raw length_mode", () => {
  it("fixed die-cut with length_mode='auto' warns on trailing paper & margin overflow across bounds, status bar, and export", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 90,
      heightMm: 25.91,
      dpi: 300,
    });
    doc.canvas.length_mode = "auto";
    doc.canvas.margins_mm = { top: 1, right: 3.1, bottom: 1, left: 3.1 };
    const paperOverflowObj = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 85,
      y_mm: 5,
      width_mm: 10, // right = 95 > 90 mm
      height_mm: 10,
      fill_color: "#000000",
    });
    const marginOverflowObj = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 80,
      y_mm: 5,
      width_mm: 8, // right = 88 > 90 - 3.1 = 86.9 mm, inside 90 mm paper
      height_mm: 10,
      fill_color: "#000000",
    });
    doc.objects.push(paperOverflowObj, marginOverflowObj);

    const layout = resolveEffectiveDocumentLayout(doc, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
    });
    expect(layout.autoLengthApplied).toBe(false);

    const bounds = evaluateDocumentBoundsIssues(doc, undefined, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
      resolvedLayout: layout,
    });
    expect(bounds.paperOverflowIds.has(paperOverflowObj.id)).toBe(true);
    expect(bounds.marginOverflowIds.has(marginOverflowObj.id)).toBe(true);

    const statusIssues = collectDocumentIssues(doc, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
    });
    expect(
      statusIssues.some(
        (i) => i.code === "paper_overflow" && i.targetObjectId === paperOverflowObj.id,
      ),
    ).toBe(true);
    expect(
      statusIssues.some(
        (i) => i.code === "margin_overflow" && i.targetObjectId === marginOverflowObj.id,
      ),
    ).toBe(true);

    const exportWarnings = collectExportBoundsWarnings(
      doc,
      { capabilities: QL_CAPS, profile: QL_29X90_FIXED_DIE_CUT },
      {},
      layout,
    );
    expect(exportWarnings.some((w) => w.includes("超出标签"))).toBe(true);
    expect(exportWarnings.some((w) => w.includes("超出可打印"))).toBe(true);
  });

  it("filterRegularMarginOverflowIds preserves trailing margin overflow on fixed die-cut even when guide is trimmed by a no_print strip", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 90,
      heightMm: 25.91,
      dpi: 300,
    });
    doc.canvas.length_mode = "auto";
    doc.canvas.margins_mm = { top: 1, right: 3.1, bottom: 1, left: 3.1 };
    doc.guide_regions.push({
      no_print: true,
      x_mm: 0,
      y_mm: 0,
      width_mm: 90,
      height_mm: 4,
      name: "禁印区",
    });
    const trailingObj = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 80,
      y_mm: 8,
      width_mm: 8, // right = 88 > 86.9 mm
      height_mm: 8,
      fill_color: "#000000",
    });
    doc.objects.push(trailingObj);

    const bounds = evaluateDocumentBoundsIssues(doc, undefined, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
    });
    expect(bounds.marginOverflowIds.has(trailingObj.id)).toBe(true);

    const statusIssues = collectDocumentIssues(doc, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
    });
    expect(
      statusIssues.some((i) => i.code === "margin_overflow" && i.targetObjectId === trailingObj.id),
    ).toBe(true);

    const exportWarnings = collectExportBoundsWarnings(doc, {
      capabilities: QL_CAPS,
      profile: QL_29X90_FIXED_DIE_CUT,
    });
    expect(exportWarnings.some((w) => w.includes("超出可打印"))).toBe(true);
  });

  it("auto-fit text stays constrained along feed axis on fixed die-cut even if length_mode='auto'", () => {
    const restore = installStub2DCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 90,
        heightMm: 25.91,
        dpi: 300,
      });
      doc.canvas.length_mode = "auto";
      doc.canvas.margins_mm = { top: 1, right: 3.1, bottom: 1, left: 3.1 };
      const textObj = createUnifiedObject("text", doc, {
        content: "VERY LONG TEXT THAT MUST SHRINK TO FIT FIXED 90MM DIE CUT LABEL",
        x_mm: 5,
        y_mm: 4,
        width_mm: 80,
        height_mm: 18,
        font_size_mm: 10,
        auto_fit: true,
        text_box_mode: "free_size",
        wrap_text: false,
      });
      doc.objects.push(textObj);

      const layout = resolveEffectiveDocumentLayout(doc, {
        capabilities: QL_CAPS,
        profile: QL_29X90_FIXED_DIE_CUT,
      });
      const entry = layout.objectsById.get(textObj.id)!;
      // Printable width is 90 - 6.2 = 83.8 mm; effective text box MUST NOT overflow 90 mm
      expect(entry.occupiedBounds.right).toBeLessThanOrEqual(90 - 3.1 + 0.25);

      const direct = computeAutoFitTextLayout(textObj, doc.canvas, {
        capabilities: QL_CAPS,
        profile: QL_29X90_FIXED_DIE_CUT,
      });
      expect(direct).not.toBeNull();
      expect((direct?.x_mm ?? 0) + (direct?.width_mm ?? 0)).toBeLessThanOrEqual(90 - 3.1 + 0.25);
    } finally {
      restore();
    }
  });

  it("continuous roll with length_mode='auto' warns when exceeding device max length cap, while relaxing within cap", () => {
    const docOver = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18.06,
      dpi: 180,
    });
    docOver.canvas.length_mode = "auto";
    docOver.canvas.margins_mm = { top: 1, right: 2, bottom: 1, left: 2 };
    docOver.guide_regions.push({
      no_print: true,
      x_mm: 0,
      y_mm: 0,
      width_mm: 100,
      height_mm: 3,
      name: "禁印区",
    });
    const overPaper = createUnifiedObject("shape", docOver, {
      shape_kind: "rect",
      x_mm: 95,
      y_mm: 5,
      width_mm: 12, // right = 107 > ~100 mm max cap
      height_mm: 8,
      fill_color: "#000000",
    });
    const overMargin = createUnifiedObject("shape", docOver, {
      shape_kind: "rect",
      x_mm: 91,
      y_mm: 5,
      width_mm: 8, // right = 99 > 100 - 2 = 98 mm
      height_mm: 8,
      fill_color: "#000000",
    });
    docOver.objects.push(overPaper, overMargin);

    const layoutOver = resolveEffectiveDocumentLayout(docOver, {
      capabilities: EPSON_CAPS,
      profile: EPSON_24_CONTINUOUS,
    });
    expect(layoutOver.autoLengthApplied).toBe(true);
    expect(layoutOver.autoLength?.outOfUpperBound).toBe(true);

    const boundsOver = evaluateDocumentBoundsIssues(docOver, undefined, {
      capabilities: EPSON_CAPS,
      profile: EPSON_24_CONTINUOUS,
      resolvedLayout: layoutOver,
    });
    expect(boundsOver.paperOverflowIds.has(overPaper.id)).toBe(true);
    expect(boundsOver.marginOverflowIds.has(overMargin.id)).toBe(true);

    expect(layoutOver.safeArea.guide.top).toBeGreaterThan(layoutOver.safeArea.marginGuide.top);
    const filteredOver = filterRegularMarginOverflowIds(
      boundsOver.effectiveDocument,
      boundsOver.marginOverflowIds,
      boundsOver.effectiveVisibleObjects,
      layoutOver.safeArea,
      boundsOver.toleranceMm,
      undefined,
      boundsOver.trailingFeedRelaxed,
    );
    expect(filteredOver.has(overMargin.id)).toBe(true);

    // Within max length cap: trailing end expands smoothly without false overflow warnings
    const docOk = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 18.06,
      dpi: 180,
    });
    docOk.canvas.length_mode = "auto";
    docOk.canvas.margins_mm = { top: 1, right: 2, bottom: 1, left: 2 };
    docOk.objects.push(
      createUnifiedObject("shape", docOk, {
        shape_kind: "rect",
        x_mm: 45,
        y_mm: 5,
        width_mm: 20, // extends past initial 40mm to 67mm, well under 100mm max cap
        height_mm: 8,
        fill_color: "#000000",
      }),
    );
    const boundsOk = evaluateDocumentBoundsIssues(docOk, undefined, {
      capabilities: EPSON_CAPS,
      profile: EPSON_24_CONTINUOUS,
    });
    expect(boundsOk.paperOverflowIds.size).toBe(0);
    expect(boundsOk.marginOverflowIds.size).toBe(0);
  });
});
