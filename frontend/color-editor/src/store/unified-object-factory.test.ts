import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedDocument } from "../model/index.ts";
import { editorBarcode } from "../shared-mono/index.ts";
import { createUnifiedObject } from "./unified-object-factory.ts";

/**
 * Computes the exact PNG dimensions produced by `src/barcodes.rs` (`generate_detailed`)
 * for the default content `"12345678"` in `CODE_128` and `QR_CODE`.
 */
function backendBarcodePngDims(
  symbology: "CODE_128" | "QR_CODE",
  scale: number,
  barHeight: number,
  includeText: boolean,
): { width: number; height: number } {
  if (symbology === "QR_CODE") {
    // Version 1 (21) + ISO standard 4X quiet zone on each side (8) = 29 modules.
    const side = 29 * scale;
    return { width: side, height: side };
  }
  // Code 128C "12345678": 79 bar modules + symmetric 10X quiet zones (20) = 99 modules.
  const width = 99 * scale;
  const quietY = Math.max(2, Math.min(6, scale * 2));
  let height = barHeight + quietY * 2;
  if (includeText) {
    const fontScale = Math.min(scale, 3);
    height = barHeight + quietY + quietY + 7 * fontScale + quietY;
  }
  return { width, height };
}

function makeDoc(widthMm: number, heightMm: number, dpi: number): UnifiedDocument {
  const base = createDefaultUnifiedDocument({ colorMode: "monochrome" });
  return {
    ...base,
    canvas: {
      ...base.canvas,
      width_mm: widthMm,
      height_mm: heightMm,
      dpi,
      margins_mm: { top: 1, right: 1, bottom: 1, left: 1 },
    },
  };
}

describe("createUnifiedObject barcode/QR default sizing (V-03)", () => {
  it("sizes default CODE_128 so multiplier >= 1 across tape heights 6–62 mm and 180–600 DPI", () => {
    const cases: ReadonlyArray<readonly [number, number, number]> = [
      [50, 6, 180],
      [50, 6, 300],
      [50, 6, 360],
      [50, 9, 180],
      [50, 9, 203],
      [50, 9, 300],
      [50, 9, 360],
      [50, 12, 180],
      [50, 12, 203],
      [50, 12, 300],
      [50, 12, 360],
      [60, 18, 360],
      [60, 24, 360],
      [60, 36, 360],
      [80, 50, 320],
      [90, 62, 300],
      [90, 62, 600],
    ];

    for (const [wMm, hMm, dpi] of cases) {
      const doc = makeDoc(wMm, hMm, dpi);
      const obj = createUnifiedObject("barcode", doc);
      const dims = backendBarcodePngDims("CODE_128", obj.scale, obj.bar_height, obj.include_text);
      const boxW = (obj.width_mm * dpi) / 25.4;
      const boxH = (obj.height_mm * dpi) / 25.4;
      const mult = editorBarcode.barcodeRenderMultiplier(boxW, boxH, dims.width, dims.height, {
        sizeMode: obj.size_mode,
        effectiveScale: obj.scale,
        feedDpi: dpi,
        headDpi: dpi,
        rotation: obj.rotation_deg,
      });
      expect(
        mult,
        `CODE_128 failed on ${wMm}x${hMm}mm @ ${dpi}dpi (box=${boxW.toFixed(1)}x${boxH.toFixed(1)}, png=${dims.width}x${dims.height}, scale=${obj.scale}, barH=${obj.bar_height}, hri=${obj.include_text})`,
      ).toBe(1);
      expect(
        Math.abs(boxW - dims.width),
        `CODE_128 width mismatch on ${wMm}x${hMm}@${dpi}`,
      ).toBeLessThanOrEqual(1);
      expect(
        Math.abs(boxH - dims.height),
        `CODE_128 height mismatch on ${wMm}x${hMm}@${dpi}`,
      ).toBeLessThanOrEqual(1);
      expect(obj.x_mm).toBeGreaterThanOrEqual(0.99);
      expect(obj.y_mm).toBeGreaterThanOrEqual(0.99);
      expect(obj.x_mm + obj.width_mm).toBeLessThanOrEqual(wMm - 0.99);
      expect(obj.y_mm + obj.height_mm).toBeLessThanOrEqual(hMm - 0.99);
    }
  });

  it("sizes default QR_CODE so multiplier >= 1 across feasible tape heights and DPIs", () => {
    const cases: ReadonlyArray<readonly [number, number, number]> = [
      [50, 6, 300],
      [50, 6, 360],
      [50, 9, 180],
      [50, 9, 203],
      [50, 9, 300],
      [50, 9, 360],
      [50, 12, 180],
      [50, 12, 203],
      [50, 12, 300],
      [50, 12, 360],
      [60, 18, 360],
      [60, 24, 360],
      [80, 50, 320],
      [90, 62, 300],
      [90, 62, 600],
    ];

    for (const [wMm, hMm, dpi] of cases) {
      const doc = makeDoc(wMm, hMm, dpi);
      const obj = createUnifiedObject("barcode", doc, { symbology: "QR_CODE" });
      const dims = backendBarcodePngDims("QR_CODE", obj.scale, obj.bar_height, obj.include_text);
      const boxW = (obj.width_mm * dpi) / 25.4;
      const boxH = (obj.height_mm * dpi) / 25.4;
      const mult = editorBarcode.barcodeRenderMultiplier(boxW, boxH, dims.width, dims.height, {
        sizeMode: obj.size_mode,
        effectiveScale: obj.scale,
        feedDpi: dpi,
        headDpi: dpi,
        rotation: obj.rotation_deg,
      });
      expect(
        mult,
        `QR_CODE failed on ${wMm}x${hMm}mm @ ${dpi}dpi (box=${boxW.toFixed(1)}x${boxH.toFixed(1)}, png=${dims.width}x${dims.height}, scale=${obj.scale})`,
      ).toBe(1);
      expect(
        Math.abs(boxW - dims.width),
        `QR width mismatch on ${wMm}x${hMm}@${dpi}`,
      ).toBeLessThanOrEqual(1);
      expect(
        Math.abs(boxH - dims.height),
        `QR height mismatch on ${wMm}x${hMm}@${dpi}`,
      ).toBeLessThanOrEqual(1);
      expect(obj.x_mm).toBeGreaterThanOrEqual(0.99);
      expect(obj.y_mm).toBeGreaterThanOrEqual(0.99);
      expect(obj.x_mm + obj.width_mm).toBeLessThanOrEqual(wMm - 0.99);
      expect(obj.y_mm + obj.height_mm).toBeLessThanOrEqual(hMm - 0.99);
    }
  });
});

function rectsOverlap(
  a: { x_mm: number; y_mm: number; width_mm: number; height_mm: number },
  b: { x_mm: number; y_mm: number; width_mm: number; height_mm: number },
): boolean {
  return (
    a.x_mm < b.x_mm + b.width_mm - 0.1 &&
    a.x_mm + a.width_mm > b.x_mm + 0.1 &&
    a.y_mm < b.y_mm + b.height_mm - 0.1 &&
    a.y_mm + a.height_mm > b.y_mm + 0.1
  );
}

describe("createUnifiedObject default text sizing and non-overlapping placement (UF-07)", () => {
  it("creates compact free_size default text boxes so text + barcode do not overlap on 60x22.6 mm", () => {
    const doc = makeDoc(60, 22.6, 360);
    const txt = createUnifiedObject("text", doc);
    expect(txt.text_box_mode).toBe("free_size");
    expect(txt.fix_frame_size).toBe(false);
    expect(txt.font_size_mm).toBe(4);
    expect(txt.width_mm).toBeLessThan(22);
    expect(txt.width_mm).toBeGreaterThanOrEqual(14);
    expect(txt.height_mm).toBeLessThan(7);
    expect(txt.height_mm).toBeGreaterThanOrEqual(4.5);

    const dt = createUnifiedObject("datetime", doc);
    expect(dt.text_box_mode).toBe("free_size");
    expect(dt.font_size_mm).toBe(3.5);
    expect(dt.width_mm).toBeLessThan(25);

    doc.objects.push(txt);
    const barcode = createUnifiedObject("barcode", doc);
    expect(rectsOverlap(txt, barcode)).toBe(false);
    expect(barcode.x_mm + barcode.width_mm).toBeLessThanOrEqual(59.01);
    expect(barcode.y_mm + barcode.height_mm).toBeLessThanOrEqual(21.61);

    // Explicit size overrides are still honored.
    const explicit = createUnifiedObject("text", doc, { width_mm: 28, height_mm: 9 });
    expect(explicit.width_mm).toBe(28);
    expect(explicit.height_mm).toBe(9);
  });

  it("places 6 consecutive default texts across rows and columns on 60x22.6 mm with zero pairwise overlap", () => {
    const doc = makeDoc(60, 22.6, 360);
    for (let i = 0; i < 6; i++) {
      const next = createUnifiedObject("text", doc);
      expect(next.x_mm).toBeGreaterThanOrEqual(0.99);
      expect(next.y_mm).toBeGreaterThanOrEqual(0.99);
      expect(next.x_mm + next.width_mm).toBeLessThanOrEqual(59.01);
      expect(next.y_mm + next.height_mm).toBeLessThanOrEqual(21.61);
      for (const prev of doc.objects) {
        expect(
          rectsOverlap(prev, next),
          `item #${String(i + 1)} at (${next.x_mm},${next.y_mm}) overlapped ${prev.id} at (${prev.x_mm},${prev.y_mm})`,
        ).toBe(false);
      }
      doc.objects.push(next);
    }

    // Stacked column placements keep a clean 1.5 mm vertical gap instead of touching at 0.03 mm.
    const tallDoc = makeDoc(60, 40, 360);
    const first = createUnifiedObject("text", tallDoc);
    tallDoc.objects.push(first);
    tallDoc.objects.push(createUnifiedObject("barcode", tallDoc));
    const second = createUnifiedObject("text", tallDoc);
    tallDoc.objects.push(second);
    const third = createUnifiedObject("text", tallDoc);
    expect(third.y_mm - (second.y_mm + second.height_mm)).toBeGreaterThanOrEqual(1.4);
  });

  it("minimizes overlap when a canvas is genuinely too small to fit two large barcodes cleanly", () => {
    const doc = makeDoc(60, 22.6, 360);
    const b1 = createUnifiedObject("barcode", doc);
    doc.objects.push(b1);
    const b2 = createUnifiedObject("barcode", doc);
    expect(b2.x_mm).toBeGreaterThan(b1.x_mm + 10);
    expect(b2.x_mm + b2.width_mm).toBeLessThanOrEqual(59.01);
    expect(b2.y_mm + b2.height_mm).toBeLessThanOrEqual(21.61);
  });
});
