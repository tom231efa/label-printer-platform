import { describe, expect, it } from "vitest";
import {
  computeOnedVerticalPaddingPx,
  doesBarcodeExceedCanvas,
  dotsToExactBarcodeMm,
  estimateInitialBarcodeSetup,
  isTwoDimensionalSymbology,
  normalizeBarcodeRotation90,
  pxToExactBarcodeBoxMm,
  resolveMinBarHeightDots,
  resolveMinReadableModuleDots,
  resolveModuleDotStep,
} from "./barcode-geometry.ts";
import {
  computeBarcodeTightBoxPatch,
  solveBarcodeFitToBox,
  solveBarcodeResize,
} from "./barcode-resize.ts";
import { normalizeBarcodeObjectsInDocument } from "./migrate-barcode-boxes.ts";
import { createDefaultUnifiedDocument, type UnifiedBarcodeObject } from "./unified-schema.ts";

function makeBarcode(overrides: Partial<UnifiedBarcodeObject> = {}): UnifiedBarcodeObject {
  return {
    id: "bc_1",
    type: "barcode",
    name: "条码",
    parent_id: null,
    x_mm: 5,
    y_mm: 3,
    width_mm: 16,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "12345678",
    symbology: "QR_CODE",
    size_mode: "px",
    scale: 3,
    bar_height: 60,
    include_text: false,
    color: "#000000",
    options: {},
    partial_sequence: null,
    ...overrides,
  };
}

describe("barcode-geometry pure math", () => {
  it("classifies all 27 catalog symbologies accurately between 2D and 1D/DataBar", () => {
    const all2d = [
      "QR_CODE",
      "MICRO_QR_CODE",
      "RMQR_CODE",
      "QR_CODE_MODEL_1",
      "DATA_MATRIX",
      "PDF_417",
      "MICRO_PDF_417",
      "MAXICODE",
      "AZTEC",
    ];
    const all1d = [
      "CODE_128",
      "GS1_128",
      "CODE_39",
      "CODE_93",
      "EAN_13",
      "EAN_8",
      "UPC_A",
      "UPC_E",
      "ITF",
      "CODABAR",
      "TELEPEN",
      "GS1_DATABAR_OMNIDIRECTIONAL",
      "GS1_DATABAR_TRUNCATED",
      "GS1_DATABAR_STACKED",
      "GS1_DATABAR_STACKED_OMNIDIRECTIONAL",
      "GS1_DATABAR_LIMITED",
      "GS1_DATABAR_EXPANDED",
      "GS1_DATABAR_EXPANDED_STACKED",
    ];
    for (const id of all2d) expect(isTwoDimensionalSymbology(id), id).toBe(true);
    for (const id of all1d) expect(isTwoDimensionalSymbology(id), id).toBe(false);
  });

  it("computes exact ceiling box mm so round-trip to dots never drops below bitmap pixels", () => {
    for (const dpi of [180, 203, 300, 313, 320, 360, 600]) {
      for (const px of [29, 58, 87, 116, 198, 282, 352]) {
        const mm = pxToExactBarcodeBoxMm(px, dpi);
        const backPx = (mm * dpi) / 25.4;
        expect(backPx).toBeGreaterThanOrEqual(px);
        expect(backPx).toBeLessThan(px + 0.06);
      }
      for (let dots = 1; dots <= 24; dots++) {
        const narrowMm = dotsToExactBarcodeMm(dots, dpi);
        expect(Math.round((narrowMm * dpi) / 25.4)).toBe(dots);
      }
    }
  });

  it("computes harmonic dot step for non-square feed/head DPI and wide_ratio=2.5", () => {
    expect(resolveModuleDotStep({ headDpi: 360, feedDpi: 360 })).toBe(1);
    expect(resolveModuleDotStep({ headDpi: 360, feedDpi: 180 })).toBe(2);
    expect(resolveModuleDotStep({ headDpi: 360, feedDpi: 720 })).toBe(1);
    expect(resolveModuleDotStep({ headDpi: 360, feedDpi: 360, wideRatio: 2.5 })).toBe(2);
    expect(
      resolveModuleDotStep({
        headDpi: 360,
        feedDpi: 360,
        symbology: "MAXICODE",
        sizeMode: "mm",
      }),
    ).toBe(2);
  });

  it("snaps arbitrary rotation angles strictly to 90-degree steps", () => {
    expect(normalizeBarcodeRotation90(0)).toBe(0);
    expect(normalizeBarcodeRotation90(15)).toBe(0);
    expect(normalizeBarcodeRotation90(46)).toBe(90);
    expect(normalizeBarcodeRotation90(-46)).toBe(-90);
    expect(normalizeBarcodeRotation90(170)).toBe(180);
    expect(normalizeBarcodeRotation90(-180)).toBe(180);
    expect(normalizeBarcodeRotation90(270)).toBe(-90);
  });

  it("tightens legacy oversized px box by folding multiplier > 1 without changing visual size or center", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 22.58, dpi: 360 });
    // Legacy QR scale=2 inside 16x16mm box -> visually rendered with multiplier=3 (174x174 px = 12.277mm)
    const obj = makeBarcode({ x_mm: 4, y_mm: 3, width_mm: 16, height_mm: 16, scale: 2 });
    const oldCx = obj.x_mm + obj.width_mm / 2;
    const oldCy = obj.y_mm + obj.height_mm / 2;
    const patch = computeBarcodeTightBoxPatch(
      obj,
      {
        widthPx: 58,
        heightPx: 58,
        effectiveScale: 2,
        effectiveHeightPx: 42,
        headDpi: 360,
        feedDpi: 360,
      },
      doc.canvas,
      { foldLegacyMultiplier: true },
    );
    expect(patch).not.toBeNull();
    expect(patch?.scale).toBe(6);
    expect(patch?.size_mode).toBe("px");
    const expectedSideMm = pxToExactBarcodeBoxMm(174, 360);
    expect(patch?.width_mm).toBeCloseTo(expectedSideMm, 3);
    expect(patch?.height_mm).toBeCloseTo(expectedSideMm, 3);
    expect((patch?.x_mm ?? 0) + (patch?.width_mm ?? 0) / 2).toBeCloseTo(oldCx, 3);
    expect((patch?.y_mm ?? 0) + (patch?.height_mm ?? 0) / 2).toBeCloseTo(oldCy, 3);
  });

  it("tightens without folding multiplier on live user scale reduction", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 22.58, dpi: 360 });
    const obj = makeBarcode({ x_mm: 4, y_mm: 3, width_mm: 12.277, height_mm: 12.277, scale: 3 });
    const patch = computeBarcodeTightBoxPatch(
      obj,
      {
        widthPx: 87,
        heightPx: 87,
        effectiveScale: 3,
        effectiveHeightPx: 63,
        headDpi: 360,
        feedDpi: 360,
      },
      doc.canvas,
      { foldLegacyMultiplier: false },
    );
    expect(patch).not.toBeNull();
    expect(patch?.scale).toBeUndefined();
    const expectedSideMm = pxToExactBarcodeBoxMm(87, 360);
    expect(patch?.width_mm).toBeCloseTo(expectedSideMm, 3);
    expect(patch?.height_mm).toBeCloseTo(expectedSideMm, 3);
  });

  it("solves 2D proportional resize quantized to integer device dots and promotes >8 dots to mm mode", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 36, dpi: 360 });
    const qr = makeBarcode({
      x_mm: 5,
      y_mm: 5,
      width_mm: pxToExactBarcodeBoxMm(87, 360),
      height_mm: pxToExactBarcodeBoxMm(87, 360),
      scale: 3,
    });
    const metrics = {
      widthPx: 87,
      heightPx: 87,
      effectiveScale: 3,
      effectiveHeightPx: 63,
      headDpi: 360,
      feedDpi: 360,
    };

    // Drag up to ~20.5 mm (29 modules * 10 dots = 290 dots = 20.461 mm) -> smoothly promotes to mm mode!
    const large = solveBarcodeResize(
      qr,
      metrics,
      { widthMm: 20.5, heightMm: 20.5, changeWidth: true, changeHeight: true, anchor: "top-left" },
      { canvas: doc.canvas, headDpi: 360, feedDpi: 360 },
    );
    expect(large.size_mode).toBe("mm");
    expect(Math.round(((large.narrow_bar_mm ?? 0) * 360) / 25.4)).toBe(10);
    expect(large.width_mm).toBeCloseTo(pxToExactBarcodeBoxMm(290, 360), 3);
    expect(large.height_mm).toBe(large.width_mm);
    expect(large.x_mm).toBeCloseTo(5, 3);
    expect(large.y_mm).toBeCloseTo(5, 3);

    // Drag beyond label height (36mm) -> clamped so it never exceeds canvas!
    const clamped = solveBarcodeResize(
      qr,
      metrics,
      { widthMm: 80, heightMm: 80, changeWidth: true, changeHeight: true, anchor: "center" },
      { canvas: doc.canvas, headDpi: 360, feedDpi: 360 },
    );
    expect(clamped.height_mm).toBeLessThanOrEqual(doc.canvas.height_mm + 0.02);
    expect(clamped.width_mm).toBe(clamped.height_mm);
  });

  it("solves 1D resize with integer narrow-bar dots on width and free integer bar height on height", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 80, heightMm: 24, dpi: 360 });
    const c128 = makeBarcode({
      symbology: "CODE_128",
      x_mm: 5,
      y_mm: 3,
      width_mm: pxToExactBarcodeBoxMm(198, 360),
      height_mm: pxToExactBarcodeBoxMm(68, 360),
      scale: 2,
      bar_height: 60,
      include_text: false,
    });
    const metrics = {
      widthPx: 198,
      heightPx: 68,
      effectiveScale: 2,
      effectiveHeightPx: 60,
      headDpi: 360,
      feedDpi: 360,
    };

    // Vertical edge drag changes bar height freely without changing narrow bar scale
    const taller = solveBarcodeResize(
      c128,
      metrics,
      { widthMm: c128.width_mm, heightMm: 12, changeWidth: false, changeHeight: true },
      { canvas: doc.canvas, headDpi: 360, feedDpi: 360 },
    );
    expect(taller.scale).toBe(2);
    expect(taller.bar_height).toBeGreaterThan(140);
    expect(taller.width_mm).toBeCloseTo(c128.width_mm, 3);
    expect(taller.height_mm).toBeCloseTo(12, 0.2);

    // Horizontal edge drag changes narrow bar scale to integer dots without changing bar height
    const wider = solveBarcodeResize(
      c128,
      metrics,
      { widthMm: 21, heightMm: c128.height_mm, changeWidth: true, changeHeight: false },
      { canvas: doc.canvas, headDpi: 360, feedDpi: 360 },
    );
    expect(wider.scale).toBe(3);
    expect(wider.bar_height).toBe(60);
    expect(wider.width_mm).toBeCloseTo(pxToExactBarcodeBoxMm(297, 360), 3);
  });

  it("solves Fit-to-Print-Area tightly inside safe margins without stretching QR box into rectangle", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 22.58, dpi: 360 });
    const qr = makeBarcode({
      x_mm: 2,
      y_mm: 2,
      width_mm: pxToExactBarcodeBoxMm(87, 360),
      height_mm: pxToExactBarcodeBoxMm(87, 360),
      scale: 3,
    });
    const fitted = solveBarcodeFitToBox(
      qr,
      {
        widthPx: 87,
        heightPx: 87,
        effectiveScale: 3,
        effectiveHeightPx: 63,
        headDpi: 360,
        feedDpi: 360,
      },
      { x_mm: 1, y_mm: 1, width_mm: 58, height_mm: 20.58 },
      { canvas: doc.canvas, headDpi: 360, feedDpi: 360 },
    );
    expect(fitted.width_mm).toBe(fitted.height_mm);
    expect(fitted.height_mm).toBeLessThanOrEqual(20.58 + 0.02);
    expect(fitted.height_mm).toBeGreaterThan(18);
    expect(fitted.x_mm).toBeGreaterThanOrEqual(0.99);
    expect(fitted.y_mm).toBeGreaterThanOrEqual(0.99);
    expect(fitted.x_mm + fitted.width_mm).toBeLessThanOrEqual(59.01);
    expect(fitted.y_mm + fitted.height_mm).toBeLessThanOrEqual(21.59);
  });

  it("detects when a barcode exceeds label bounds accounting for 90-degree rotation", () => {
    const canvas = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 12, dpi: 360 }).canvas;
    // 300x80 px at 360 dpi = 21.17 x 5.64 mm: fits at 0 deg, exceeds 12mm height at 90 deg
    expect(doesBarcodeExceedCanvas(300, 80, 0, 360, canvas)).toBe(false);
    expect(doesBarcodeExceedCanvas(300, 80, 90, 360, canvas)).toBe(true);
  });

  it("respects DataBar minimum bar heights and readable minimum module widths", () => {
    expect(
      resolveMinReadableModuleDots({ symbology: "QR_CODE", headDpi: 360, step: 1, sizeMode: "px" }),
    ).toBe(2);
    expect(
      resolveMinReadableModuleDots({
        symbology: "MAXICODE",
        headDpi: 360,
        step: 2,
        sizeMode: "mm",
      }),
    ).toBeGreaterThanOrEqual(8);
    expect(resolveMinBarHeightDots("GS1_DATABAR_OMNIDIRECTIONAL", 2, 360)).toBe(66);
    expect(resolveMinBarHeightDots("GS1_DATABAR_TRUNCATED", 2, 360)).toBe(26);
    expect(computeOnedVerticalPaddingPx(2, false)).toBe(8);
    expect(computeOnedVerticalPaddingPx(2, true, 8, 198)).toBe(4 + 4 + 14 + 4);
  });

  it("normalizes legacy barcode documents via independent migration step without rewriting valid v3 parameters", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, dpi: 360 });
    doc.objects.push(makeBarcode({ id: "bc_standalone", flip_x: true }));
    doc.objects.push(
      makeBarcode({ id: "bc_cell", table_group: "tbl_1", table_cell: { row: 0, col: 0 } }),
    );
    const { document: normalized, changed } = normalizeBarcodeObjectsInDocument(doc);
    expect(changed).toBe(true);
    const standalone = normalized.objects.find((o) => o.id === "bc_standalone");
    expect(standalone?.flip_x).toBe(false);
    // Valid v3 document is untouched on second pass.
    const secondPass = normalizeBarcodeObjectsInDocument(normalized);
    expect(secondPass.changed).toBe(false);
    expect(secondPass.document).toBe(normalized);
  });

  it("estimates tight initial barcode setup inside printable area across narrow and wide tapes", () => {
    const qr12 = estimateInitialBarcodeSetup("QR_CODE", "12345678", 360, {
      width_mm: 58,
      height_mm: 10.58,
    });
    expect(qr12.width_mm).toBe(qr12.height_mm);
    expect(qr12.height_mm).toBeLessThanOrEqual(10.58);
    expect(qr12.scale).toBe(4);
    expect(qr12.width_mm).toBeCloseTo(pxToExactBarcodeBoxMm(29 * 4, 360), 3);

    const c128_24 = estimateInitialBarcodeSetup("CODE_128", "12345678", 360, {
      width_mm: 58,
      height_mm: 22.02,
    });
    expect(c128_24.width_mm).toBeLessThanOrEqual(58);
    expect(c128_24.height_mm).toBeLessThanOrEqual(22.02);
    expect(c128_24.width_mm).toBeCloseTo(pxToExactBarcodeBoxMm(99 * c128_24.scale, 360), 3);
  });
});
