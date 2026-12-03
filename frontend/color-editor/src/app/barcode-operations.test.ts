import { afterEach, describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedBarcodeObject } from "../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedEditorStore,
  registerBarcodeBitmapMetrics,
} from "../store/index.ts";
import {
  fitObjectToPrintAreaInStore,
  resetSelectionAspectRatio,
} from "./unified-canvas-geometry-actions.ts";

function createTestStore(widthMm = 60, heightMm = 24, dpi = 360) {
  const doc = createDefaultUnifiedDocument();
  doc.canvas.width_mm = widthMm;
  doc.canvas.height_mm = heightMm;
  doc.canvas.dpi = dpi;
  doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
  const store = createUnifiedEditorStore();
  store.getState().loadDocument(doc);
  return store;
}

function addQrWithMetrics(store: ReturnType<typeof createTestStore>) {
  const res = store.getState().createAndAddObject("barcode", {
    id: "qr1",
    symbology: "QR_CODE",
    content: "HELLO-QR",
    size_mode: "px",
    scale: 3,
    bar_height: 60,
    include_text: false,
    x_mm: 5,
    y_mm: 5,
    width_mm: 6.139,
    height_mm: 6.139,
  });
  expect(res.ok).toBe(true);
  if (!res.ok) throw new Error("failed to add qr1");
  registerBarcodeBitmapMetrics("qr1", {
    widthPx: 87,
    heightPx: 87,
    effectiveScale: 3,
    effectiveHeightPx: 87,
    headDpi: store.getState().document.canvas.dpi,
    feedDpi: store.getState().document.canvas.dpi,
  });
  return res.value as UnifiedBarcodeObject;
}

function addCode128WithMetrics(store: ReturnType<typeof createTestStore>) {
  const res = store.getState().createAndAddObject("barcode", {
    id: "c128",
    symbology: "CODE_128",
    content: "12345678",
    size_mode: "px",
    scale: 2,
    bar_height: 80,
    include_text: true,
    x_mm: 4,
    y_mm: 4,
    width_mm: 14.253,
    height_mm: 6.915,
  });
  expect(res.ok).toBe(true);
  if (!res.ok) throw new Error("failed to add c128");
  registerBarcodeBitmapMetrics("c128", {
    widthPx: 202,
    heightPx: 98,
    effectiveScale: 2,
    effectiveHeightPx: 80,
    headDpi: store.getState().document.canvas.dpi,
    feedDpi: store.getState().document.canvas.dpi,
  });
  return res.value as UnifiedBarcodeObject;
}

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("barcode geometry & store operations (Q2)", () => {
  it("fits a 2D QR code to print area proportionally in integer dots instead of stretching", () => {
    const store = createTestStore(60, 24, 360);
    addQrWithMetrics(store);

    const res = fitObjectToPrintAreaInStore(store, "qr1");
    expect(res.ok).toBe(true);
    const updated = store
      .getState()
      .document.objects.find((o) => o.id === "qr1") as UnifiedBarcodeObject;
    expect(updated.width_mm).toBe(updated.height_mm);
    expect(updated.width_mm).toBeLessThanOrEqual(20);
    expect(updated.width_mm).toBeGreaterThan(16);
    expect(updated.x_mm + updated.width_mm / 2).toBeCloseTo(30, 2);
    expect(updated.y_mm + updated.height_mm / 2).toBeCloseTo(12, 2);
    expect(updated.size_mode).toBe("mm");
  });

  it("resets aspect ratio for all 2D symbologies (including MICRO_QR_CODE) and registered metrics", () => {
    const store = createTestStore(60, 24, 360);
    store.getState().createAndAddObject("barcode", {
      id: "mqr",
      symbology: "MICRO_QR_CODE",
      content: "1234",
      size_mode: "px",
      scale: 3,
      x_mm: 5,
      y_mm: 5,
      width_mm: 18,
      height_mm: 8,
    });
    const res = resetSelectionAspectRatio(store, ["mqr"]);
    expect(res.ok).toBe(true);
    if (res.ok) expect(res.value).toBe(true);
    const updated = store
      .getState()
      .document.objects.find((o) => o.id === "mqr") as UnifiedBarcodeObject;
    expect(updated.width_mm).toBeCloseTo(updated.height_mm, 2);
  });

  it("equalizes barcode size via integer dots, snaps rotateObjects to 90 deg, and aligns rotated barcodes", () => {
    const store = createTestStore(80, 30, 360);
    store.getState().createAndAddObject("shape", {
      id: "ref",
      x_mm: 2,
      y_mm: 2,
      width_mm: 10.5,
      height_mm: 10.5,
    });
    addQrWithMetrics(store);

    const eqRes = store.getState().equalizeObjectSizes(["ref", "qr1"], "width");
    expect(eqRes.ok).toBe(true);
    const qr = store
      .getState()
      .document.objects.find((o) => o.id === "qr1") as UnifiedBarcodeObject;
    expect(qr.scale).toBe(5);
    expect(qr.width_mm).toBe(qr.height_mm);

    store.getState().rotateObjects(["qr1"], 20);
    const qrRot0 = store
      .getState()
      .document.objects.find((o) => o.id === "qr1") as UnifiedBarcodeObject;
    expect(qrRot0.rotation_deg).toBe(0);
    store.getState().rotateObjects(["qr1"], 90);
    const qrRot90 = store
      .getState()
      .document.objects.find((o) => o.id === "qr1") as UnifiedBarcodeObject;
    expect(qrRot90.rotation_deg).toBe(90);

    const c128 = addCode128WithMetrics(store);
    store.getState().updateObject(c128.id, { x_mm: 20, y_mm: 8, rotation_deg: 90 });
    store.getState().alignObjects([c128.id], "left", "safe_area");
    const aligned = store
      .getState()
      .document.objects.find((o) => o.id === c128.id) as UnifiedBarcodeObject;
    const visualLeft = aligned.x_mm + aligned.width_mm / 2 - aligned.height_mm / 2;
    expect(visualLeft).toBeCloseTo(2, 2);
  });
});
