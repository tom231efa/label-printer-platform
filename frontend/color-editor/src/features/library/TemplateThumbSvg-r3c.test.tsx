// @vitest-environment happy-dom
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
} from "../../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedObject,
  registerBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
} from "../../store/index.ts";
import { DocumentThumbSvg } from "./TemplateThumbSvg.tsx";

afterEach(() => {
  cleanup();
  clearBarcodeBitmapMetrics();
  vi.restoreAllMocks();
});

function makeLot2300AutoLengthDoc(colorMode: UnifiedColorMode) {
  const doc = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 40,
    heightMm: 20,
    dpi: 300,
    marginPreset: "none",
    bleedMm: 0,
  });
  doc.canvas.length_mode = "auto";
  doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  // Small stored design box (4x4 mm) that would falsely shrink auto-length to 8 mm (mono/color)
  // or 12.7 mm (bicolor) without runtime barcode metrics.
  const bc = createUnifiedObject("barcode", doc, {
    id: `bc-lot-2300-${colorMode}`,
    x_mm: 2,
    y_mm: 2,
    width_mm: 4,
    height_mm: 4,
    symbology: "CODE_128",
    content: "LOT-2300",
    size_mode: "px",
    scale: 2,
    bar_height: 48,
  }) as UnifiedBarcodeObject;
  doc.objects.push(bc);
  return { doc, bc };
}

describe("R3c Should-Fix #7: auto-length thumbnail uses resolved effective layout", () => {
  it("uses resolveEffectiveDocumentLayout for both viewBox and objects on landscape and portrait auto-length docs", () => {
    // Exact review repro: stored width 85mm, height 25mm, content ends at 10mm, trail margin 1mm -> viewBox 0 0 11 25
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 85,
      heightMm: 25,
      dpi: 300,
      marginPreset: "none",
      bleedMm: 0,
    });
    doc.canvas.length_mode = "auto";
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.objects.push({
      id: "rect_10",
      type: "shape",
      name: "矩形",
      parent_id: null,
      x_mm: 4,
      y_mm: 4,
      width_mm: 6,
      height_mm: 6,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: "rect",
      radius_mm: 0,
      sides: 5,
      star: false,
      star_ratio: 50,
      arc_kind: "pie",
      start_angle: 0,
      end_angle: 270,
      fill_color: "#000000",
      fill_pattern: "solid",
      stroke_color: "#000000",
      stroke_width_mm: 0.25,
      line_style: "solid",
      dash: [],
    });

    const { container } = render(<DocumentThumbSvg document={doc} />);
    const svg = container.querySelector("svg");
    expect(svg).not.toBeNull();
    expect(svg?.getAttribute("viewBox")).toBe("0 0 11 25");

    // Portrait auto-length document also shrinks height in viewBox
    const portraitDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 25,
      heightMm: 85,
      dpi: 300,
      orientation: "portrait",
      marginPreset: "none",
      bleedMm: 0,
    });
    portraitDoc.canvas.length_mode = "auto";
    portraitDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    portraitDoc.objects.push({
      ...doc.objects[0]!,
      id: "rect_portrait_10",
      x_mm: 4,
      y_mm: 4,
      width_mm: 6,
      height_mm: 6,
    });
    const { container: portraitContainer } = render(<DocumentThumbSvg document={portraitDoc} />);
    expect(portraitContainer.querySelector("svg")?.getAttribute("viewBox")).toBe("0 0 25 11");
  });

  it("R4 Should-Fix #1: auto-length LOT-2300 barcode thumb holds design frame until metrics arrive, then matches exact 25.4 mm across all 3 color modes", async () => {
    const colorModes: readonly UnifiedColorMode[] = [
      "monochrome",
      "bicolor_black_red",
      "full_color",
    ];
    // At 300 dpi: 252 px -> pxToExactBarcodeBoxMm(252, 300) = 21.336 mm; 2 + 21.336 + 2 = 25.336 -> 25.4 mm
    const realMetrics = {
      widthPx: 252,
      heightPx: 48,
      effectiveScale: 2,
      effectiveHeightPx: 48,
      headDpi: 300,
      feedDpi: 300,
    };

    for (const colorMode of colorModes) {
      clearBarcodeBitmapMetrics();
      const { doc, bc } = makeLot2300AutoLengthDoc(colorMode);
      const expectedLayout = resolveEffectiveDocumentLayout(doc, {
        barcodeMetricsById: new Map([[bc.id, realMetrics]]),
        layoutDpi: doc.canvas.dpi,
      });
      const expectedWidthMm = expectedLayout.effectiveDocument.canvas.width_mm;
      expect(expectedWidthMm, `${colorMode} expected ~25.4 mm`).toBeCloseTo(25.4, 1);

      // 1. Before metrics arrive: must NOT collapse to 8 mm (mono/color) or 12.7 mm (bicolor);
      //    uses stored design frame (40 mm) as placeholder.
      const { container, unmount } = render(<DocumentThumbSvg document={doc} />);
      const beforeViewBox = container.querySelector("svg")?.getAttribute("viewBox") ?? "";
      const beforeW = Number(beforeViewBox.split(" ")[2]);
      expect(beforeW, `${colorMode} placeholder width`).toBe(40);

      // 2. When runtime metrics arrive in the shared registry, thumbnail updates to exact 25.4 mm.
      act(() => {
        registerBarcodeBitmapMetrics(bc.id, realMetrics);
      });
      await waitFor(() => {
        const afterViewBox = container.querySelector("svg")?.getAttribute("viewBox") ?? "";
        const afterW = Number(afterViewBox.split(" ")[2]);
        expect(afterW, `${colorMode} measured width`).toBeCloseTo(expectedWidthMm, 2);
      });
      unmount();
    }
  });

  it("R4 Should-Fix #1: async barcodeLoader populates LOT-2300 metrics and shares them across monochrome, bicolor, and full_color thumbnails", async () => {
    clearBarcodeBitmapMetrics();
    const loader = vi.fn(async () => ({
      width: 252,
      height: 48,
      effective_scale: 2,
      effective_height: 48,
    }));

    const colorModes: readonly UnifiedColorMode[] = [
      "monochrome",
      "bicolor_black_red",
      "full_color",
    ];
    for (const colorMode of colorModes) {
      const { doc } = makeLot2300AutoLengthDoc(colorMode);
      const { container, unmount } = render(
        <DocumentThumbSvg document={doc} barcodeLoader={loader} />,
      );
      await waitFor(() => {
        const vb = container.querySelector("svg")?.getAttribute("viewBox") ?? "";
        const widthMm = Number(vb.split(" ")[2]);
        expect(widthMm, `${colorMode} loaded width`).toBeCloseTo(25.4, 1);
      });
      unmount();
    }
    // Same LOT-2300 payload across all 3 color modes only hits the backend once (payload cache)
    expect(loader).toHaveBeenCalledTimes(1);
  });
});
