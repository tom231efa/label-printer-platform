import { describe, expect, it, vi } from "vitest";
import { createUnifiedSnippetStore } from "../assets/unified-catalog.ts";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import {
  applyAutoLengthToStore,
  commitInlineTextToStore,
  executeCanvasContextAction,
  fitObjectToPrintAreaInStore,
  getRotatedObjectBoundsMm,
  syncCanvasSelectionToStore,
} from "./unified-canvas-actions.ts";

function makeContinuousCaps(): {
  capabilities: PrinterPrintCapabilities;
  profile: PrintModeProfile;
} {
  const profile: PrintModeProfile = {
    adapter: "brother_raster",
    model: "PT-P950NW",
    id: "standard",
    label: "标准",
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 256,
    min_length_dots: 284, // ~20 mm
    max_length_dots: 14173, // ~1000 mm
    total_max_length_dots: 14173,
    margin_dots: 14, // ~1 mm
    actual_margin_mm: 1,
    tape_width_mm: 24,
    cross_min_margin_mm: 0,
  };
  const capabilities = {
    adapter: "brother_raster",
    model: "PT-P950NW",
    native: true,
    modes: [profile],
    fields: { margin_mm: { supported: true, min: 1, max: 35 } },
  } as unknown as PrinterPrintCapabilities;
  return { capabilities, profile };
}

function makeFixedDieCutCaps(): {
  capabilities: PrinterPrintCapabilities;
  profile: PrintModeProfile;
} {
  const profile: PrintModeProfile = {
    adapter: "brother_ql",
    model: "QL-820NWB",
    id: "standard",
    label: "标准",
    feed_dpi: 300,
    head_dpi: 300,
    printable_height_points: 696,
    min_length_dots: 342,
    max_length_dots: 342,
    total_max_length_dots: 342,
    margin_dots: 0,
    actual_margin_mm: 0,
    tape_width_mm: 62,
    cross_min_margin_mm: 0,
    media_shape: "die_cut",
    label_length_mm: 29,
  };
  const capabilities = {
    adapter: "brother_ql",
    model: "QL-820NWB",
    native: true,
    modes: [profile],
    fields: {},
  } as unknown as PrinterPrintCapabilities;
  return { capabilities, profile };
}

describe("unified-canvas-actions (P-08, P-09, P-18)", () => {
  it("P-08: aligns along Y feed axis in portrait mode and accounts for rotation", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 24,
        heightMm: 60,
        orientation: "portrait",
        marginPreset: "small",
      }),
    );
    const added = store
      .getState()
      .createAndAddObject(
        "text",
        { x_mm: 8, y_mm: 20, width_mm: 10, height_mm: 6, rotation_deg: 0 },
        { select: true },
      );
    expect(added.ok).toBe(true);
    const id = added.ok ? added.value.id : "";

    const snippetStore = createUnifiedSnippetStore();
    const deps = {
      store,
      snippetStore,
      onFitCanvas: vi.fn(),
      onEditTable: vi.fn(),
      onNotify: vi.fn(),
      onError: vi.fn(),
    };

    executeCanvasContextAction({ actionId: "align-tape-start", pointMm: null }, deps);
    let obj = store.getState().document.objects.find((o) => o.id === id);
    expect(obj?.x_mm).toBeCloseTo(8, 3);
    expect(obj?.y_mm).toBeCloseTo(1, 3);

    executeCanvasContextAction({ actionId: "align-tape-end", pointMm: null }, deps);
    obj = store.getState().document.objects.find((o) => o.id === id);
    expect(obj?.x_mm).toBeCloseTo(8, 3);
    expect(obj?.y_mm).toBeCloseTo(53, 3);

    // Rotate 90 deg: height along Y becomes 10 mm instead of 6 mm
    store.getState().updateObject(id, { x_mm: 8, y_mm: 20, rotation_deg: 90 });
    executeCanvasContextAction({ actionId: "align-tape-start", pointMm: null }, deps);
    obj = store.getState().document.objects.find((o) => o.id === id);
    expect(obj).toBeDefined();
    if (obj) {
      expect(getRotatedObjectBoundsMm(obj).top).toBeCloseTo(1, 2);
      expect(obj.x_mm).toBeCloseTo(8, 3);
    }
  });

  it("P-09: fits portrait & rotated bounds, shifts objects in one undo step, and blocks physical fixed-length media", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 24,
        heightMm: 80,
        orientation: "portrait",
        marginPreset: "small",
      }),
    );
    const added = store
      .getState()
      .createAndAddObject(
        "shape",
        { x_mm: 6, y_mm: 25, width_mm: 12, height_mm: 6, rotation_deg: 90 },
        { select: true },
      );
    expect(added.ok).toBe(true);
    const id = added.ok ? added.value.id : "";

    const { capabilities, profile } = makeContinuousCaps();
    const res = applyAutoLengthToStore(store, { capabilities, profile });
    expect(res.ok).toBe(true);

    // Rotated 12x6 at 90 deg spans 12 mm along Y + 2 mm top + 2 mm bottom = 16 mm,
    // clamped up by device minFinalMm (~22 mm with hardware margin).
    const fittedDoc = store.getState().document;
    expect(fittedDoc.canvas.width_mm).toBe(24);
    expect(fittedDoc.canvas.height_mm).toBeGreaterThanOrEqual(20);
    expect(fittedDoc.canvas.height_mm).toBeLessThan(80);
    const shifted = fittedDoc.objects.find((o) => o.id === id);
    expect(shifted).toBeDefined();
    if (shifted) expect(getRotatedObjectBoundsMm(shifted).top).toBeCloseTo(1, 2);

    // Single undo restores original canvas height and object y_mm
    store.getState().undo();
    expect(store.getState().document.canvas.height_mm).toBe(80);
    expect(store.getState().document.objects.find((o) => o.id === id)?.y_mm).toBe(25);

    // Physical die-cut fixed-length media is rejected
    const dieCut = makeFixedDieCutCaps();
    const blocked = applyAutoLengthToStore(store, dieCut);
    expect(blocked.ok).toBe(false);
  });

  it("handles no-device auto-length for empty docs, locked objects, guide_regions, and >1000 mm overflow", () => {
    const emptyStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    expect(applyAutoLengthToStore(emptyStore)).toEqual({
      ok: false,
      errorMessage: "请先添加可见对象",
    });

    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 80,
        heightMm: 24,
        marginPreset: "small",
      }),
    );
    const added = store
      .getState()
      .createAndAddObject("text", { x_mm: 20, y_mm: 4, width_mm: 30, height_mm: 10, locked: true });
    expect(added.ok).toBe(true);
    const objId = added.ok ? added.value.id : "";
    store.getState().setGuideRegions([
      {
        x_mm: 20,
        y_mm: 2,
        width_mm: 30,
        height_mm: 20,
        name: "A",
      },
    ]);

    const res = applyAutoLengthToStore(store);
    // 30 mm span + 1 mm left + 1 mm right = 32 mm, shifted by (1 - 20) = -19 mm
    expect(res).toEqual({ ok: true, lengthMm: 32 });
    expect(store.getState().document.canvas.width_mm).toBe(32);
    expect(store.getState().document.objects.find((o) => o.id === objId)?.x_mm).toBe(1);
    expect(store.getState().document.guide_regions[0]?.x_mm).toBe(1);

    store.getState().undo();
    expect(store.getState().document.canvas.width_mm).toBe(80);
    expect(store.getState().document.objects.find((o) => o.id === objId)?.x_mm).toBe(20);
    expect(store.getState().document.guide_regions[0]?.x_mm).toBe(20);

    // Span exceeding 1000 mm returns out-of-range error
    const bigStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 100, heightMm: 24 }),
    );
    bigStore
      .getState()
      .createAndAddObject("shape", { x_mm: 0, y_mm: 2, width_mm: 10, height_mm: 6 });
    bigStore
      .getState()
      .createAndAddObject("shape", { x_mm: 1005, y_mm: 2, width_mm: 10, height_mm: 6 });
    expect(applyAutoLengthToStore(bigStore)).toEqual({
      ok: false,
      errorMessage: "内容长度超出设备范围",
    });
  });

  it("P-18: resets aspect ratio for cropped image, text scale, sticker, and symbol with fixed center", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 80, heightMm: 50 }),
    );
    const imgRes = store.getState().createAndAddObject("image", {
      asset_id: "0123456789abcdef0123456789abcdef",
      natural_width: 200,
      natural_height: 100,
      crop_rect: { x: 0.25, y: 0, w: 0.5, h: 1 }, // cropped ratio = 1:1
      x_mm: 10,
      y_mm: 10,
      width_mm: 20,
      height_mm: 10,
      fit: "stretch",
    });
    const txtRes = store.getState().createAndAddObject("text", {
      content: "Hello",
      x_mm: 10,
      y_mm: 25,
      width_mm: 24,
      height_mm: 8,
      text_scale_x: 1.8,
      text_scale_y: 0.7,
    });
    const symRes = store.getState().createAndAddObject("symbol", {
      x_mm: 40,
      y_mm: 10,
      width_mm: 20,
      height_mm: 10,
    });
    const stkRes = store.getState().createAndAddObject("sticker", {
      x_mm: 40,
      y_mm: 25,
      width_mm: 24,
      height_mm: 10,
    });
    const dtRes = store.getState().createAndAddObject("datetime", {
      x_mm: 10,
      y_mm: 38,
      width_mm: 24,
      height_mm: 8,
      text_scale_x: 1.5,
      text_scale_y: 0.8,
    });
    expect(imgRes.ok && txtRes.ok && symRes.ok && stkRes.ok && dtRes.ok).toBe(true);
    if (!imgRes.ok || !txtRes.ok || !symRes.ok || !stkRes.ok || !dtRes.ok) return;

    store
      .getState()
      .setSelectedIds([
        imgRes.value.id,
        txtRes.value.id,
        symRes.value.id,
        stkRes.value.id,
        dtRes.value.id,
      ]);

    const onNotify = vi.fn();
    const onError = vi.fn();
    executeCanvasContextAction(
      { actionId: "reset-aspect", pointMm: null },
      {
        store,
        snippetStore: createUnifiedSnippetStore(),
        onFitCanvas: vi.fn(),
        onEditTable: vi.fn(),
        onNotify,
        onError,
      },
    );

    expect(onError).not.toHaveBeenCalled();
    expect(onNotify).toHaveBeenCalledWith("已恢复原始比例");

    const objs = store.getState().document.objects;
    const img = objs.find((o) => o.id === imgRes.value.id);
    expect(img).toBeDefined();
    if (img) {
      expect(img.type === "image" && img.fit).toBe("contain");
      expect(img.width_mm).toBeCloseTo(10, 2);
      expect(img.height_mm).toBeCloseTo(10, 2);
      expect(img.x_mm + img.width_mm / 2).toBeCloseTo(20, 2);
      expect(img.y_mm + img.height_mm / 2).toBeCloseTo(15, 2);
    }

    const txt = objs.find((o) => o.id === txtRes.value.id);
    expect(txt?.type === "text" && txt.text_scale_x).toBe(1);
    expect(txt?.type === "text" && txt.text_scale_y).toBe(1);

    const dt = objs.find((o) => o.id === dtRes.value.id);
    expect(dt?.type === "datetime" && dt.text_scale_x).toBe(1);
    expect(dt?.type === "datetime" && dt.text_scale_y).toBe(1);

    const sym = objs.find((o) => o.id === symRes.value.id);
    expect(sym).toBeDefined();
    if (sym) {
      expect(sym.width_mm).toBeCloseTo(10, 2);
      expect(sym.height_mm).toBeCloseTo(10, 2);
      expect(sym.x_mm + sym.width_mm / 2).toBeCloseTo(50, 2);
    }

    const stk = objs.find((o) => o.id === stkRes.value.id);
    expect(stk).toBeDefined();
    if (stk) {
      expect(stk.width_mm).toBeLessThan(24);
      expect(stk.x_mm + stk.width_mm / 2).toBeCloseTo(52, 2);
    }

    // Repeating reports already-original
    onNotify.mockClear();
    store.getState().setSelectedIds([imgRes.value.id]);
    executeCanvasContextAction(
      { actionId: "reset-aspect", pointMm: null },
      {
        store,
        snippetStore: createUnifiedSnippetStore(),
        onFitCanvas: vi.fn(),
        onEditTable: vi.fn(),
        onNotify,
        onError,
      },
    );
    expect(onNotify).toHaveBeenCalledWith("当前已是原始比例");
  });

  it("fits an object to the device-margin-aware printable content box and adjusts text size", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        marginPreset: "none",
      }),
    );
    const added = store
      .getState()
      .createAndAddObject("text", { content: "A", x_mm: 5, y_mm: 5, width_mm: 10, height_mm: 5 });
    expect(added.ok).toBe(true);
    if (!added.ok) return;

    const { capabilities, profile } = makeContinuousCaps();
    const res = fitObjectToPrintAreaInStore(store, added.value.id, { capabilities, profile });
    expect(res.ok).toBe(true);

    const obj = store.getState().document.objects.find((o) => o.id === added.value.id);
    expect(obj).toBeDefined();
    if (obj) {
      // Hardware min feed margin on PT-P950NW is ~1 mm even when canvas margin_preset is "none"
      expect(obj.x_mm).toBeGreaterThanOrEqual(0.95);
      expect(obj.width_mm).toBeLessThanOrEqual(58.2);
      expect(obj.height_mm).toBeCloseTo(24, 1);
    }
  });

  it("commits inline text on a position-locked object and still respects the content lock", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const moveLocked = store.getState().createAndAddObject("text", {
      content: "A",
      x_mm: 5,
      y_mm: 5,
      width_mm: 10,
      height_mm: 5,
      locked: true,
    });
    const contentLocked = store.getState().createAndAddObject("text", {
      content: "B",
      x_mm: 20,
      y_mm: 5,
      width_mm: 10,
      height_mm: 5,
      edit_locked: true,
    });
    expect(moveLocked.ok && contentLocked.ok).toBe(true);
    if (!moveLocked.ok || !contentLocked.ok) return;
    const onError = vi.fn();
    const contentOf = (id: string) => {
      const obj = store.getState().document.objects.find((o) => o.id === id);
      return obj?.type === "text" ? obj.content : null;
    };

    commitInlineTextToStore(
      store,
      { kind: "text", objectId: moveLocked.value.id, tableGroupId: null, tableCell: null },
      "A2",
      onError,
    );
    expect(onError).not.toHaveBeenCalled();
    expect(contentOf(moveLocked.value.id)).toBe("A2");

    commitInlineTextToStore(
      store,
      { kind: "text", objectId: contentLocked.value.id, tableGroupId: null, tableCell: null },
      "B2",
      onError,
    );
    expect(onError).toHaveBeenCalledTimes(1);
    expect(contentOf(contentLocked.value.id)).toBe("B");
  });

  it("syncs canvas group clicks into selectedGroupIds and preserves individual member selection inside group edit", () => {
    const store = createUnifiedEditorStore();
    store.getState().createAndAddObject("text", { id: "t1", content: "A" });
    store.getState().createAndAddObject("text", { id: "t2", content: "B" });
    store.getState().createAndAddObject("text", { id: "t3", content: "C" });
    store.getState().createGroup(["t1", "t2"], { id: "g1", name: "组" });
    store.getState().clearSelection();

    // Selecting all members of g1 at root scope lifts g1 into selectedGroupIds
    syncCanvasSelectionToStore(store, ["t1", "t2"]);
    expect(store.getState().selectedGroupIds).toEqual(["g1"]);
    expect(store.getState().selectedIds).toEqual(["t1", "t2"]);

    // Mixed selection of whole group g1 + standalone t3 preserves both
    syncCanvasSelectionToStore(store, ["t1", "t2", "t3"]);
    expect(store.getState().selectedGroupIds).toEqual(["g1"]);
    expect(store.getState().selectedIds).toEqual(["t1", "t2", "t3"]);

    // Inside editing group g1, selecting t1 selects only t1 without g1
    store.getState().enterGroupEdit("g1");
    syncCanvasSelectionToStore(store, ["t1"]);
    expect(store.getState().selectedGroupIds).toEqual([]);
    expect(store.getState().selectedIds).toEqual(["t1"]);
  });

  it("toggles auto-fit on eligible selected text/datetime objects from canvas context menu", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 80,
        heightMm: 24,
        marginPreset: "small",
      }),
    );
    const t1 = store.getState().createAndAddObject("text", { content: "A", font_size_mm: 4 });
    const dt1 = store.getState().createAndAddObject("datetime", {
      dt_format: "YYYY-MM-DD",
      dt_update_mode: "manual",
      dt_fixed_value: "2026-06-15 00:00:00",
      font_size_mm: 3.5,
    });
    const bc = store.getState().createAndAddObject("barcode", { content: "123456" });
    expect(t1.ok && dt1.ok && bc.ok).toBe(true);
    if (!t1.ok || !dt1.ok || !bc.ok) return;

    const deps = {
      store,
      snippetStore: createUnifiedSnippetStore(),
      onFitCanvas: vi.fn(),
      onEditTable: vi.fn(),
      onNotify: vi.fn(),
      onError: vi.fn(),
    };
    const isAutoFit = (id: string) => {
      const obj = store.getState().document.objects.find((o) => o.id === id);
      return (obj?.type === "text" || obj?.type === "datetime") && obj.auto_fit === true;
    };

    // Mixed selection (text + datetime + barcode): first click turns all eligible ON
    store.getState().setSelectedIds([t1.value.id, dt1.value.id, bc.value.id]);
    executeCanvasContextAction({ actionId: "auto-fit", pointMm: null }, deps);
    expect(deps.onError).not.toHaveBeenCalled();
    expect(isAutoFit(t1.value.id)).toBe(true);
    expect(isAutoFit(dt1.value.id)).toBe(true);

    // Second click when all eligible are ON turns them OFF
    executeCanvasContextAction({ actionId: "auto-fit", pointMm: null }, deps);
    expect(isAutoFit(t1.value.id)).toBe(false);
    expect(isAutoFit(dt1.value.id)).toBe(false);

    // Mixed ON + OFF -> turns all eligible ON
    store.getState().setObjectsAutoFit([t1.value.id], true);
    store.getState().setSelectedIds([t1.value.id, dt1.value.id]);
    executeCanvasContextAction({ actionId: "auto-fit", pointMm: null }, deps);
    expect(isAutoFit(t1.value.id)).toBe(true);
    expect(isAutoFit(dt1.value.id)).toBe(true);
  });
});
