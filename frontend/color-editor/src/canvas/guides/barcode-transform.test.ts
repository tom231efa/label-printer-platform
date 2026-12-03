import { afterEach, describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
} from "../../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedObject,
  registerBarcodeBitmapMetrics,
} from "../../store/index.ts";
import {
  applyBarcodeBoundBoxFunc,
  buildBarcodeTransformUpdate,
  computeBarcodeBoundBoxLimitsPx,
} from "./barcode-transform-helpers.ts";

function makeDoc(widthMm = 60, heightMm = 24, dpi = 360): UnifiedDocument {
  const doc = createDefaultUnifiedDocument();
  doc.canvas.width_mm = widthMm;
  doc.canvas.height_mm = heightMm;
  doc.canvas.dpi = dpi;
  doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  return doc;
}

function makeQr(
  doc: UnifiedDocument,
  overrides?: Partial<UnifiedBarcodeObject>,
): UnifiedBarcodeObject {
  const bc = createUnifiedObject("barcode", doc, {
    id: "bc-qr",
    symbology: "QR_CODE",
    content: "HELLO-QR",
    size_mode: "px",
    scale: 3,
    bar_height: 60,
    include_text: false,
    x_mm: 5,
    y_mm: 5,
    // 29 modules * 3 dots = 87 px @ 360 dpi = 6.139 mm
    width_mm: 6.139,
    height_mm: 6.139,
    rotation_deg: 0,
    ...overrides,
  });
  registerBarcodeBitmapMetrics(bc.id, {
    widthPx: 87,
    heightPx: 87,
    effectiveScale: 3,
    effectiveHeightPx: 87,
    headDpi: doc.canvas.dpi,
    feedDpi: doc.canvas.dpi,
  });
  return bc;
}

function makeCode128(
  doc: UnifiedDocument,
  overrides?: Partial<UnifiedBarcodeObject>,
): UnifiedBarcodeObject {
  const bc = createUnifiedObject("barcode", doc, {
    id: "bc-128",
    symbology: "CODE_128",
    content: "12345678",
    size_mode: "px",
    scale: 2,
    bar_height: 80,
    include_text: true,
    x_mm: 4,
    y_mm: 4,
    // 101 modules * 2 = 202 px (14.253 mm); height = 80 + 4 + 2 + 12 = 98 px (6.915 mm)
    width_mm: 14.253,
    height_mm: 6.915,
    rotation_deg: 0,
    ...overrides,
  });
  registerBarcodeBitmapMetrics(bc.id, {
    widthPx: 202,
    heightPx: 98,
    effectiveScale: 2,
    effectiveHeightPx: 80,
    headDpi: doc.canvas.dpi,
    feedDpi: doc.canvas.dpi,
  });
  return bc;
}

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("barcode-transform-helpers", () => {
  it("scales 2D QR proportionally to integer device dots on corner drag and pins opposite corner", () => {
    const doc = makeDoc(60, 24, 360);
    const qr = makeQr(doc);
    // Drag bottom-right corner so raw width/height grows from 6.139 mm to 10.5 mm (top-left stays at 5, 5)
    const rawW = 10.5;
    const rawH = 10.5;
    const update = buildBarcodeTransformUpdate({
      obj: qr,
      scaleX: rawW / qr.width_mm,
      scaleY: rawH / qr.height_mm,
      centerXMm: qr.x_mm + rawW / 2,
      centerYMm: qr.y_mm + rawH / 2,
      rawRotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "bottom-right",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });

    // 10.5 mm * 360 / 25.4 / 29 = 5.13 -> 5 dots -> 145 px -> 10.231 mm
    expect(update.patch.size_mode).toBe("px");
    expect(update.patch.scale).toBe(5);
    expect(update.patch.width_mm).toBe(update.patch.height_mm);
    expect(update.patch.width_mm).toBeCloseTo(10.231, 2);
    // Top-left corner stayed pinned at (5, 5)
    expect(update.patch.x_mm).toBeCloseTo(5, 2);
    expect(update.patch.y_mm).toBeCloseTo(5, 2);
  });

  it("promotes 2D QR from px to mm when dragged above 8 dots per module", () => {
    const doc = makeDoc(80, 40, 360);
    const qr = makeQr(doc);
    // 29 modules * 10 dots = 290 px = 20.461 mm
    const rawW = 20.5;
    const update = buildBarcodeTransformUpdate({
      obj: qr,
      scaleX: rawW / qr.width_mm,
      scaleY: rawW / qr.height_mm,
      centerXMm: qr.x_mm + rawW / 2,
      centerYMm: qr.y_mm + rawW / 2,
      rawRotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "bottom-right",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });

    expect(update.patch.size_mode).toBe("mm");
    expect(update.patch.narrow_bar_mm).toBeCloseTo((10 * 25.4) / 360, 3);
    expect(update.patch.width_mm).toBe(update.patch.height_mm);
  });

  it("scales 2D QR proportionally during edge drag in boundBoxFunc and on commit", () => {
    const doc = makeDoc(60, 24, 360);
    const qr = makeQr(doc);
    const limits = computeBarcodeBoundBoxLimitsPx(qr, null, {
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
      pxPerMm: 10,
      zoom: 1,
    });
    const oldBox = { x: 50, y: 50, width: 61.39, height: 61.39, rotation: 0 };
    const draggedEdgeBox = { x: 50, y: 50, width: 102, height: 61.39, rotation: 0 };
    const bounded = applyBarcodeBoundBoxFunc(oldBox, draggedEdgeBox, {
      singleBarcode: qr,
      is2d: true,
      activeAnchor: "middle-right",
      limits,
      hasBarcode: true,
      fallbackMinBoxPx: 10,
    });
    expect(bounded.width).toBeCloseTo(bounded.height, 2);
    expect(bounded.x).toBeCloseTo(50, 2);
    expect(bounded.y + bounded.height / 2).toBeCloseTo(oldBox.y + oldBox.height / 2, 2);

    const update = buildBarcodeTransformUpdate({
      obj: qr,
      scaleX: 10.2 / qr.width_mm,
      scaleY: 1,
      centerXMm: qr.x_mm + 10.2 / 2,
      centerYMm: qr.y_mm + qr.height_mm / 2,
      rawRotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "middle-right",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });
    expect(update.patch.scale).toBe(5);
    expect(update.patch.width_mm).toBe(update.patch.height_mm);
    expect(update.patch.x_mm).toBeCloseTo(qr.x_mm, 2);
  });

  it("changes only narrow-bar dots on 1D horizontal edge drag and only bar height on vertical edge drag", () => {
    const doc = makeDoc(80, 30, 360);
    const bc = makeCode128(doc);

    // Drag middle-right edge from 14.253 mm -> 21.4 mm (scale 2 -> 3), bar_height stays 80
    const horiz = buildBarcodeTransformUpdate({
      obj: bc,
      scaleX: 21.4 / bc.width_mm,
      scaleY: 1,
      centerXMm: bc.x_mm + 21.4 / 2,
      centerYMm: bc.y_mm + bc.height_mm / 2,
      rawRotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "middle-right",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });
    expect(horiz.patch.scale).toBe(3);
    expect(horiz.patch.bar_height).toBe(80);
    expect(horiz.patch.x_mm).toBeCloseTo(bc.x_mm, 2);

    // Drag bottom-center edge from 6.915 mm -> 12.0 mm, scale stays 2, bar_height grows freely
    const vert = buildBarcodeTransformUpdate({
      obj: bc,
      scaleX: 1,
      scaleY: 12.0 / bc.height_mm,
      centerXMm: bc.x_mm + bc.width_mm / 2,
      centerYMm: bc.y_mm + 12.0 / 2,
      rawRotationDeg: 0,
      isSingleSelection: true,
      activeAnchor: "bottom-center",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });
    expect(vert.patch.scale).toBe(2);
    expect(vert.patch.bar_height).toBeGreaterThan(140);
    expect(vert.patch.y_mm).toBeCloseTo(bc.y_mm, 2);
  });

  it("rejects flipping/inversion in boundBoxFunc when selection includes a barcode, and allows rotation", () => {
    const doc = makeDoc(60, 24, 360);
    const qr = makeQr(doc);
    const limits = computeBarcodeBoundBoxLimitsPx(qr, null, {
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
      pxPerMm: 10,
      zoom: 1,
    });
    const oldBox = { x: 50, y: 50, width: 61.39, height: 61.39, rotation: 0 };
    const flipped = applyBarcodeBoundBoxFunc(
      oldBox,
      { x: 50, y: 50, width: -40, height: 61.39, rotation: 0 },
      {
        singleBarcode: qr,
        is2d: true,
        activeAnchor: "middle-right",
        limits,
        hasBarcode: true,
        fallbackMinBoxPx: 10,
      },
    );
    expect(flipped).toEqual(oldBox);

    // Rotater handle is never blocked even if box exceeds canvas
    const rotBox = { x: 10, y: 10, width: 500, height: 60, rotation: Math.PI / 2 };
    const rotated = applyBarcodeBoundBoxFunc(oldBox, rotBox, {
      singleBarcode: qr,
      is2d: true,
      activeAnchor: "rotater",
      limits,
      hasBarcode: true,
      fallbackMinBoxPx: 10,
    });
    expect(rotated).toEqual(rotBox);
  });

  it("snaps barcode rotation to 90-degree multiples without changing box dimensions on rotater drag", () => {
    const doc = makeDoc(60, 24, 360);
    const bc = makeCode128(doc);
    const update = buildBarcodeTransformUpdate({
      obj: bc,
      scaleX: 1,
      scaleY: 1,
      centerXMm: bc.x_mm + bc.width_mm / 2,
      centerYMm: bc.y_mm + bc.height_mm / 2,
      rawRotationDeg: 78,
      isSingleSelection: true,
      activeAnchor: "rotater",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });
    expect(update.patch.rotation_deg).toBe(90);
    expect(update.patch.width_mm).toBe(bc.width_mm);
    expect(update.patch.height_mm).toBe(bc.height_mm);
  });

  it("scales barcode via integer device dots centered at group target during multi-select scaling", () => {
    const doc = makeDoc(80, 40, 360);
    const qr = makeQr(doc);
    const update = buildBarcodeTransformUpdate({
      obj: qr,
      scaleX: 1.65,
      scaleY: 1.65,
      centerXMm: 22,
      centerYMm: 15,
      rawRotationDeg: 14,
      isSingleSelection: false,
      activeAnchor: "bottom-right",
      canvas: doc.canvas,
      headDpi: 360,
      feedDpi: 360,
    });
    expect(update.patch.scale).toBe(5);
    expect(update.patch.rotation_deg).toBe(0);
    expect((update.patch.x_mm ?? 0) + (update.patch.width_mm ?? 0) / 2).toBeCloseTo(22, 2);
    expect((update.patch.y_mm ?? 0) + (update.patch.height_mm ?? 0) / 2).toBeCloseTo(15, 2);
  });
});
