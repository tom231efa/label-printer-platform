// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedBarcodeObject } from "../../../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedEditorStore,
  registerBarcodeBitmapMetrics,
} from "../../../store/index.ts";
import { UnifiedCommonTransformSection } from "../core/UnifiedCommonTransformSection.tsx";
import { barcodeObjectToFieldValues, computeSymbologySwitchValues } from "./barcode-helpers.ts";
import { MOCK_BARCODE_CATALOG } from "./extended-test-fixtures.ts";
import {
  buildFitToPrintAreaUpdates,
  buildRotateAroundBoundsUpdates,
  buildScaleBoundsUpdates,
  computeObjectsBounds,
} from "./group-transform-helpers.ts";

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
  cleanup();
  clearBarcodeBitmapMetrics();
});

describe("barcode inspector & group operations (Q2)", () => {
  it("routes Inspector W/H edits on barcodes through integer-dot solver and snaps non-90 rotation with notice", () => {
    const store = createTestStore(80, 30, 360);
    const c128 = addCode128WithMetrics(store);
    const onNotice = vi.fn();

    render(
      <UnifiedCommonTransformSection
        store={store}
        object={c128}
        colorMode="monochrome"
        allowFlip={false}
        rotationStep={90}
        testIdPrefix="ext"
        barcodeTypes={MOCK_BARCODE_CATALOG}
        headDpi={360}
        feedDpi={360}
        onNotice={onNotice}
      />,
    );

    const wInput = screen.getByTestId("ext-size-w") as HTMLInputElement;
    fireEvent.change(wInput, { target: { value: "21.4" } });
    fireEvent.blur(wInput);

    let updated = store
      .getState()
      .document.objects.find((o) => o.id === "c128") as UnifiedBarcodeObject;
    expect(updated.scale).toBe(3);
    expect(updated.bar_height).toBe(80);
    expect(updated.x_mm).toBeCloseTo(4, 2);

    const rotInput = screen.getByTestId("ext-rotation") as HTMLInputElement;
    fireEvent.change(rotInput, { target: { value: "15" } });
    fireEvent.blur(rotInput);

    updated = store
      .getState()
      .document.objects.find((o) => o.id === "c128") as UnifiedBarcodeObject;
    expect(updated.rotation_deg).toBe(0);
    expect(onNotice).toHaveBeenCalledWith("条码仅支持 90° 旋转");
  });

  it("scales and rotates groups containing a barcode cleanly in integer dots and 90-degree steps", () => {
    const store = createTestStore(80, 40, 360);
    const qr = addQrWithMetrics(store);
    const txtRes = store.getState().createAndAddObject("text", {
      id: "t1",
      content: "TAG",
      x_mm: 15,
      y_mm: 5,
      width_mm: 10,
      height_mm: 6.139,
    });
    expect(txtRes.ok).toBe(true);
    if (!txtRes.ok) return;
    const members = [qr, txtRes.value];
    const bounds = computeObjectsBounds(members);
    expect(bounds).not.toBeNull();
    if (!bounds) return;

    const scaled = buildScaleBoundsUpdates(
      members,
      bounds,
      bounds.width_mm * 1.65,
      bounds.height_mm * 1.65,
      { canvas: store.getState().document.canvas, headDpi: 360, feedDpi: 360 },
    );
    const qrPatch = scaled.find((u) => u.id === "qr1")?.patch;
    expect(qrPatch?.scale).toBe(5);
    expect(qrPatch?.width_mm).toBe(qrPatch?.height_mm);

    const rotated = buildRotateAroundBoundsUpdates(members, bounds, 25);
    expect(rotated.find((u) => u.id === "qr1")?.patch.rotation_deg).toBe(0);
    expect(rotated.find((u) => u.id === "t1")?.patch.rotation_deg).toBe(0);

    const fitted = buildFitToPrintAreaUpdates(members, store.getState().document.canvas, {
      headDpi: 360,
      feedDpi: 360,
    });
    const fitQrPatch = fitted.find((u) => u.id === "qr1")?.patch;
    expect(fitQrPatch?.width_mm).toBe(fitQrPatch?.height_mm);
  });

  it("clamps oversized scale when switching from 2D to 1D or into MAXICODE in px mode", () => {
    const store = createTestStore(60, 24, 360);
    const qr = addQrWithMetrics(store);
    const largeQrVals = { ...barcodeObjectToFieldValues(qr), scale: 6 };

    const to1d = computeSymbologySwitchValues(largeQrVals, "CODE_128", MOCK_BARCODE_CATALOG);
    expect(to1d.scale).toBeLessThanOrEqual(3);

    const toMaxi = computeSymbologySwitchValues(largeQrVals, "MAXICODE", MOCK_BARCODE_CATALOG);
    expect(toMaxi.scale).toBeLessThanOrEqual(2);

    const fromMaxiToAztec = computeSymbologySwitchValues(toMaxi, "AZTEC", MOCK_BARCODE_CATALOG);
    expect(fromMaxiToAztec.scale).toBeGreaterThanOrEqual(3);
  });
});
