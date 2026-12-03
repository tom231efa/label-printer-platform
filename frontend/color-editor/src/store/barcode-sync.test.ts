import { afterEach, describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  pxToExactBarcodeBoxMm,
  type UnifiedBarcodeObject,
} from "../model/index.ts";
import { editorBarcode } from "../shared-mono/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedEditorStore,
  getAllBarcodeBitmapMetrics,
  registerBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  selectUnifiedCanUndo,
  selectUnifiedIsDirty,
  serializeUnifiedDocument,
} from "./index.ts";

function makeBlocker8Code128Doc() {
  const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24, dpi: 360 });
  const bc: UnifiedBarcodeObject = {
    id: "bc_code128_blocker8",
    type: "barcode",
    name: "条码",
    parent_id: null,
    x_mm: 5,
    y_mm: 5,
    width_mm: 30,
    height_mm: 10,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "12345678",
    symbology: "CODE_128",
    size_mode: "px",
    scale: 1,
    bar_height: 30,
    include_text: false,
    color: "#000000",
    options: {},
    partial_sequence: null,
  };
  doc.objects.push(bc);
  return doc;
}

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("R3c Blocker 8: opening valid v3 barcode documents never mutates design parameters", () => {
  it("exports field-for-field identical JSON across PT, Epson, QL, and VC device resolutions", () => {
    const original = makeBlocker8Code128Doc();
    const originalJson = serializeUnifiedDocument(original);

    const deviceContexts = [
      { name: "PT", headDpi: 360, feedDpi: 360 },
      { name: "Epson", headDpi: 180, feedDpi: 180 },
      { name: "QL", headDpi: 300, feedDpi: 300 },
      { name: "VC", headDpi: 313, feedDpi: 313 },
    ] as const;

    const exportedJsons: string[] = [];

    for (const dev of deviceContexts) {
      clearBarcodeBitmapMetrics();
      const store = createUnifiedEditorStore();
      const res = store.getState().loadDocument(originalJson);
      expect(res.ok, dev.name).toBe(true);
      expect(selectUnifiedIsDirty(store.getState()), dev.name).toBe(false);
      expect(selectUnifiedCanUndo(store.getState()), dev.name).toBe(false);
      expect(store.getState().past.length, dev.name).toBe(0);

      // Register device-resolution runtime bitmap metrics (1x scale=1 CODE_128: 99x34 px)
      registerBarcodeBitmapMetrics("bc_code128_blocker8", {
        widthPx: 99,
        heightPx: 34,
        effectiveScale: 1,
        effectiveHeightPx: 30,
        headDpi: dev.headDpi,
        feedDpi: dev.feedDpi,
      });

      // Resolve runtime effective layout at this device resolution
      const layout = resolveEffectiveDocumentLayout(store.getState().document, {
        barcodeMetricsById: getAllBarcodeBitmapMetrics(),
        layoutDpi: store.getState().document.canvas.dpi,
      });
      const eff = layout.objectsById.get("bc_code128_blocker8")
        ?.effectiveObject as UnifiedBarcodeObject;
      expect(eff, dev.name).toBeDefined();

      // Legacy oversized px box still renders crisply via integer multiplier without modifying design
      const place = editorBarcode.barcodeRenderPlacement(
        {
          id: eff.id,
          type: "barcode",
          x_mm: eff.x_mm,
          y_mm: eff.y_mm,
          width_mm: eff.width_mm,
          height_mm: eff.height_mm,
          rotation: eff.rotation_deg,
        },
        99,
        34,
        {
          sizeMode: eff.size_mode,
          effectiveScale: 1,
          headDpi: dev.headDpi,
          feedDpi: dev.feedDpi,
        },
      );
      expect(place.multiplier, dev.name).toBeGreaterThanOrEqual(1);

      // Exported JSON and stored barcode parameters must remain untouched and identical across all devices
      const stored = store.getState().document.objects[0] as UnifiedBarcodeObject;
      expect(stored.scale, dev.name).toBe(1);
      expect(stored.bar_height, dev.name).toBe(30);
      expect(stored.width_mm, dev.name).toBe(30);
      expect(stored.height_mm, dev.name).toBe(10);
      expect(selectUnifiedIsDirty(store.getState()), dev.name).toBe(false);
      expect(selectUnifiedCanUndo(store.getState()), dev.name).toBe(false);

      const exported = serializeUnifiedDocument(store.getState().document);
      expect(exported, dev.name).toBe(originalJson);
      exportedJsons.push(exported);
    }

    expect(new Set(exportedJsons).size).toBe(1);
  });

  it("keeps runtime bitmap expansion in resolveEffectiveDocumentLayout without polluting doc or history", () => {
    const doc = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 22.58, dpi: 360 });
    const store = createUnifiedEditorStore(doc);
    const created = store
      .getState()
      .createAndAddObject("barcode", { symbology: "QR_CODE", content: "12345678" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const initialW = created.value.width_mm;

    // User edits content to a longer string -> 1 undo step, design box stays at user's stored box
    store.getState().updateObject(id, { content: "https://example.invalid/long-payload-2026" });
    expect(store.getState().past.length).toBe(2);

    // Runtime bitmap is larger than stored design box -> resolved only in effective layout
    const sidePx = 37 * created.value.scale;
    const expectedEffMm = pxToExactBarcodeBoxMm(sidePx, 360);
    registerBarcodeBitmapMetrics(id, {
      widthPx: sidePx,
      heightPx: sidePx,
      effectiveScale: created.value.scale,
      effectiveHeightPx: sidePx,
      headDpi: 360,
      feedDpi: 360,
    });

    const layout = resolveEffectiveDocumentLayout(store.getState().document, {
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
    });
    const eff = layout.objectsById.get(id)?.effectiveObject as UnifiedBarcodeObject;
    expect(eff.width_mm).toBeCloseTo(expectedEffMm, 3);
    expect(eff.height_mm).toBeCloseTo(expectedEffMm, 3);
    // Stored design box was not mutated by bitmap metrics registration
    const storedAfter = store.getState().document.objects[0] as UnifiedBarcodeObject;
    expect(storedAfter.width_mm).toBeCloseTo(initialW, 3);
    expect(store.getState().past.length).toBe(2);

    // One undo reverts content cleanly
    store.getState().undo();
    const afterUndo = store.getState().document.objects[0] as UnifiedBarcodeObject;
    expect(afterUndo.content).toBe("12345678");
    expect(afterUndo.width_mm).toBeCloseTo(initialW, 3);
  });
});
