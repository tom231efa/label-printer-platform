// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  type UnifiedEditorStoreApi,
} from "../../../store/index.ts";
import { MOCK_BARCODE_CATALOG } from "./extended-test-fixtures.ts";
import { type ExtendedInspectorEnv, UnifiedExtendedInspector } from "./index.ts";

afterEach(() => {
  cleanup();
});

function createStoreWithMode(colorMode: UnifiedColorMode): UnifiedEditorStoreApi {
  const doc = createDefaultUnifiedDocument();
  doc.color_mode = colorMode;
  doc.canvas.width_mm = 80;
  doc.canvas.height_mm = 40;
  doc.canvas.dpi = 300;
  return createUnifiedEditorStore(doc);
}

function assertOnlyToggleSwitches(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);
  const switches = container.querySelectorAll('button[role="switch"]');
  for (const btn of switches) {
    const row = btn.parentElement;
    expect(row).toBeTruthy();
    const children = Array.from(row?.children ?? []);
    expect(children.indexOf(btn)).toBeGreaterThan(0);
  }
}

const SAMPLE_SYMBOL = {
  id: "arrow-right",
  name: "右箭头",
  category: "arrows" as const,
  categoryName: "箭头",
  zh: ["右箭头"],
  en: ["arrow"],
  d: "M4 12h16M14 6l6 6-6 6",
  layers: [],
};

const SAMPLE_ENV: ExtendedInspectorEnv = {
  barcodeTypes: MOCK_BARCODE_CATALOG,
  unit: "mm",
  symbolLibrary: {
    categories: [{ id: "arrows", name: "箭头", symbols: [SAMPLE_SYMBOL] }],
    byId: new Map([[SAMPLE_SYMBOL.id, SAMPLE_SYMBOL]]),
    all: [SAMPLE_SYMBOL],
  },
  dataContext: {
    fields: ["sku", "lot"],
    row: { sku: "SKU-100", lot: "L9" },
  },
};

describe("UnifiedBarcodeInspector", () => {
  it("renders dynamic catalog options across symbologies, size_mode, partial sequence, and ToggleSwitch", async () => {
    const store = createStoreWithMode("full_color");
    const bc = createUnifiedObject("barcode", store.getState().document, {
      id: "bc_1",
      symbology: "CODE_128",
      content: "SN-0042-A",
      scale: 2,
      bar_height: 40,
      include_text: true,
    });
    store.getState().addObject(bc);
    store.getState().selectObject("bc_1");

    const onOpenBarcodeSequence = vi.fn();
    const { container } = render(
      <UnifiedExtendedInspector
        store={store}
        {...SAMPLE_ENV}
        onOpenBarcodeSequence={onOpenBarcodeSequence}
      />,
    );

    expect(await screen.findByTestId("inspector-extended-barcode")).toBeTruthy();
    assertOnlyToggleSwitches(container);

    // 1D include_text uses ToggleSwitch (role=switch)
    const includeSwitch = screen.getByTestId("ext-barcode-include-text");
    expect(includeSwitch.getAttribute("role")).toBe("switch");
    expect(includeSwitch.getAttribute("aria-checked")).toBe("true");
    fireEvent.click(includeSwitch);
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).include_text).toBe(false);

    // Switch to CODE_39 -> check_digit (ToggleSwitch) & wide_ratio (select) appear
    const symSelect = screen.getByTestId("ext-barcode-symbology") as HTMLSelectElement;
    fireEvent.change(symSelect, { target: { value: "CODE_39" } });
    const checkDigit = screen.getByTestId("ext-barcode-opt-check_digit");
    expect(checkDigit.getAttribute("role")).toBe("switch");
    fireEvent.click(checkDigit);
    const wideRatio = screen.getByTestId("ext-barcode-opt-wide_ratio") as HTMLSelectElement;
    fireEvent.change(wideRatio, { target: { value: "2.5" } });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      check_digit: true,
      wide_ratio: 2.5,
    });
    // Numeric 2 displays "2.0" choice cleanly
    fireEvent.change(wideRatio, { target: { value: "2.0" } });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options.wide_ratio).toBe(
      2,
    );
    expect(wideRatio.value).toBe("2.0");

    // Switch to CODABAR -> nw7_start_code / nw7_stop_code
    fireEvent.change(symSelect, { target: { value: "CODABAR" } });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-nw7_start_code"), {
      target: { value: "A" },
    });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-nw7_stop_code"), {
      target: { value: "B" },
    });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      nw7_start_code: "A",
      nw7_stop_code: "B",
    });

    // Switch to GS1_DATABAR_EXPANDED_STACKED -> prepend_ai01 & stacked_segments
    fireEvent.change(symSelect, { target: { value: "GS1_DATABAR_EXPANDED_STACKED" } });
    fireEvent.click(screen.getByTestId("ext-barcode-opt-prepend_ai01"));
    fireEvent.change(screen.getByTestId("ext-barcode-opt-stacked_segments"), {
      target: { value: "6" },
    });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      prepend_ai01: true,
      stacked_segments: 6,
    });

    // Switch to QR_CODE -> 2D hides include_text, shows qr_ec_level, qr_version, charset
    fireEvent.change(symSelect, { target: { value: "QR_CODE" } });
    expect(screen.queryByTestId("ext-barcode-include-text")).toBeNull();
    fireEvent.change(screen.getByTestId("ext-barcode-opt-qr_ec_level"), {
      target: { value: "H" },
    });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-charset"), {
      target: { value: "GBK" },
    });
    const qrVer = screen.getByTestId("ext-barcode-opt-qr_version");
    fireEvent.change(qrVer, { target: { value: "5" } });
    fireEvent.blur(qrVer);
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      qr_ec_level: "H",
      charset: "GBK",
      qr_version: 5,
    });

    // Switch to RMQR_CODE -> rmqr_size
    fireEvent.change(symSelect, { target: { value: "RMQR_CODE" } });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-rmqr_size"), {
      target: { value: "R11x27" },
    });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options.rmqr_size).toBe(
      "R11x27",
    );

    // Switch to DATA_MATRIX -> dm_shape
    fireEvent.change(symSelect, { target: { value: "DATA_MATRIX" } });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-dm_shape"), {
      target: { value: "rectangle" },
    });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options.dm_shape).toBe(
      "rectangle",
    );

    // Switch to PDF_417 -> pdf417_ec_level, pdf417_compact
    fireEvent.change(symSelect, { target: { value: "PDF_417" } });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-pdf417_ec_level"), {
      target: { value: "5" },
    });
    fireEvent.click(screen.getByTestId("ext-barcode-opt-pdf417_compact"));
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      pdf417_ec_level: 5,
      pdf417_compact: true,
    });

    // Switch to MAXICODE -> visible_when toggles carrier fields
    fireEvent.change(symSelect, { target: { value: "MAXICODE" } });
    expect(screen.queryByTestId("ext-barcode-opt-maxicode_postal")).toBeNull();
    fireEvent.change(screen.getByTestId("ext-barcode-opt-maxicode_mode"), {
      target: { value: "2" },
    });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-maxicode_postal"), {
      target: { value: "99999" },
    });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-maxicode_country"), {
      target: { value: "840" },
    });
    fireEvent.change(screen.getByTestId("ext-barcode-opt-maxicode_service"), {
      target: { value: "001" },
    });
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).options).toMatchObject({
      maxicode_mode: 2,
      maxicode_postal: "99999",
      maxicode_country: "840",
      maxicode_service: "001",
    });

    // Size mode px <-> mm and on-demand metrics popover (V-18: no inline dpi jargon)
    fireEvent.click(screen.getByTestId("ext-barcode-size-mode-mm"));
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).size_mode).toBe("mm");
    expect(screen.queryByTestId("ext-barcode-metrics")).toBeNull();
    fireEvent.click(screen.getByTestId("ext-barcode-metrics-info"));
    const metricsContent = screen.getByTestId("ext-barcode-metrics").textContent ?? "";
    expect(metricsContent).toContain("mm");
    expect(metricsContent.toLowerCase()).not.toContain("dpi");

    // Partial sequence entry: without selection opens host callback; with digit selection applies sequence
    fireEvent.click(screen.getByTestId("ext-barcode-partial-seq-btn"));
    expect(onOpenBarcodeSequence).toHaveBeenCalledWith("bc_1", undefined);

    const textarea = screen.getByTestId("ext-barcode-content") as HTMLTextAreaElement;
    textarea.setSelectionRange(3, 7);
    fireEvent.select(textarea);
    fireEvent.click(screen.getByTestId("ext-barcode-partial-seq-btn"));
    const updatedBc = store.getState().document.objects[0] as UnifiedBarcodeObject;
    expect(updatedBc.partial_sequence).toMatchObject({
      enabled: true,
      start: 3,
      length: 4,
    });
    expect(store.getState().document.sequence.enabled).toBe(true);
    expect(screen.getByTestId("ext-barcode-partial-seq-active")).toBeTruthy();

    // Clear partial sequence
    fireEvent.click(screen.getByTestId("ext-barcode-partial-seq-clear"));
    expect((store.getState().document.objects[0] as UnifiedBarcodeObject).partial_sequence).toBe(
      null,
    );

    // Add linked caption creates a text object with matching link_id
    fireEvent.click(screen.getByTestId("ext-barcode-add-caption"));
    expect(store.getState().document.objects.length).toBe(2);
    const bcAfter = store.getState().document.objects[0] as UnifiedBarcodeObject;
    const captionAfter = store.getState().document.objects[1] as UnifiedTextObject;
    expect(bcAfter.link_id).toBeTruthy();
    expect(captionAfter.link_id).toBe(bcAfter.link_id);

    // Flip buttons hidden for barcode; low contrast warning triggers for light ink
    expect(screen.queryByTestId("ext-flip-x")).toBeNull();
    expect(screen.queryByTestId("ext-flip-y")).toBeNull();
    act(() => {
      store.getState().updateObject("bc_1", { color: "#FFEE55" });
    });
    expect(screen.getByTestId("ext-barcode-low-contrast")).toBeTruthy();
    assertOnlyToggleSwitches(container);
  });

  it("hides barcode color picker and opacity in monochrome and bicolor modes", async () => {
    for (const mode of ["monochrome", "bicolor_black_red"] as const) {
      const store = createStoreWithMode(mode);
      const bc = createUnifiedObject("barcode", store.getState().document, { id: "bc_m" });
      store.getState().addObject(bc);
      store.getState().selectObject("bc_m");
      render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);
      expect(await screen.findByTestId("inspector-extended-barcode")).toBeTruthy();
      expect(screen.queryByTestId("ext-barcode-color")).toBeNull();
      expect(screen.queryByTestId("ext-opacity")).toBeNull();
      cleanup();
    }
  });
});

describe("UnifiedSymbolInspector", () => {
  it("shows symbol preview, replace trigger, and enforces color-mode gating", async () => {
    const onOpenSymbolPicker = vi.fn();

    // Monochrome: color picker and opacity hidden
    const monoStore = createStoreWithMode("monochrome");
    const monoSym = createUnifiedObject("symbol", monoStore.getState().document, {
      id: "sym_1",
      symbol_id: "arrow-right",
    });
    monoStore.getState().addObject(monoSym);
    monoStore.getState().selectObject("sym_1");
    const { container } = render(
      <UnifiedExtendedInspector
        store={monoStore}
        {...SAMPLE_ENV}
        onOpenSymbolPicker={onOpenSymbolPicker}
      />,
    );
    expect((await screen.findByTestId("ext-symbol-name")).textContent).toBe("右箭头");
    expect(screen.queryByTestId("ext-symbol-color")).toBeNull();
    expect(screen.queryByTestId("ext-opacity")).toBeNull();
    fireEvent.click(screen.getByTestId("ext-symbol-replace"));
    expect(onOpenSymbolPicker).toHaveBeenCalledWith("sym_1");
    assertOnlyToggleSwitches(container);
    cleanup();

    // Bicolor: 3 swatches (black, red, white), opacity hidden
    const biStore = createStoreWithMode("bicolor_black_red");
    const biSym = createUnifiedObject("symbol", biStore.getState().document, {
      id: "sym_2",
      symbol_id: "arrow-right",
    });
    biStore.getState().addObject(biSym);
    biStore.getState().selectObject("sym_2");
    render(<UnifiedExtendedInspector store={biStore} {...SAMPLE_ENV} />);
    const biPicker = await screen.findByTestId("ext-symbol-color");
    expect(biPicker.querySelectorAll("button").length).toBe(3);
    const biRed = biPicker.querySelector('button[data-swatch="#D62828"]');
    expect(biRed).toBeTruthy();
    if (biRed) fireEvent.click(biRed);
    expect((biStore.getState().document.objects[0] as UnifiedSymbolObject).color).toBe("#D62828");
    expect(screen.queryByTestId("ext-opacity")).toBeNull();
    cleanup();

    // Full color: full picker and opacity shown
    const fullStore = createStoreWithMode("full_color");
    const fullSym = createUnifiedObject("symbol", fullStore.getState().document, {
      id: "sym_3",
      symbol_id: "arrow-right",
    });
    fullStore.getState().addObject(fullSym);
    fullStore.getState().selectObject("sym_3");
    render(<UnifiedExtendedInspector store={fullStore} {...SAMPLE_ENV} />);
    expect(await screen.findByTestId("ext-symbol-color")).toBeTruthy();
    expect(screen.getByTestId("ext-opacity")).toBeTruthy();
  });
});

describe("UnifiedStickerInspector", () => {
  it("gates replace button and palette swatches by color mode and supports palette reset", async () => {
    const onOpenStickerPicker = vi.fn();

    // Monochrome: replace button hidden, each color slot shows only 2 swatches (black/white)
    const monoStore = createStoreWithMode("monochrome");
    const monoSticker = createUnifiedObject("sticker", monoStore.getState().document, {
      id: "stk_m",
      sticker_id: "nature-leaf",
      palette_overrides: { body: "#000000" },
    });
    monoStore.getState().addObject(monoSticker);
    monoStore.getState().selectObject("stk_m");
    const { container } = render(
      <UnifiedExtendedInspector
        store={monoStore}
        {...SAMPLE_ENV}
        onOpenStickerPicker={onOpenStickerPicker}
      />,
    );
    const monoSlot = await screen.findByTestId("ext-sticker-slot-body");
    expect(screen.queryByTestId("ext-sticker-replace")).toBeNull();
    expect(monoSlot.querySelectorAll("button").length).toBe(2);
    expect(screen.queryByTestId("ext-opacity")).toBeNull();
    assertOnlyToggleSwitches(container);
    cleanup();

    // Bicolor: replace visible, 3 swatches per slot, override & reset work
    const biStore = createStoreWithMode("bicolor_black_red");
    const biSticker = createUnifiedObject("sticker", biStore.getState().document, {
      id: "stk_b",
      sticker_id: "nature-leaf",
      palette_overrides: {},
    });
    biStore.getState().addObject(biSticker);
    biStore.getState().selectObject("stk_b");
    render(
      <UnifiedExtendedInspector
        store={biStore}
        {...SAMPLE_ENV}
        onOpenStickerPicker={onOpenStickerPicker}
      />,
    );
    fireEvent.click(await screen.findByTestId("ext-sticker-replace"));
    expect(onOpenStickerPicker).toHaveBeenCalledWith("stk_b");
    const biSlot = screen.getByTestId("ext-sticker-slot-body");
    expect(biSlot.querySelectorAll("button").length).toBe(3);
    const biSlotRed = biSlot.querySelector('button[data-swatch="#D62828"]');
    expect(biSlotRed).toBeTruthy();
    if (biSlotRed) fireEvent.click(biSlotRed);
    expect(
      (biStore.getState().document.objects[0] as UnifiedStickerObject).palette_overrides.body,
    ).toBe("#D62828");
    fireEvent.click(screen.getByTestId("ext-sticker-reset"));
    expect(
      (biStore.getState().document.objects[0] as UnifiedStickerObject).palette_overrides,
    ).toEqual({});
  });
});

describe("UnifiedFrameInspector", () => {
  it("supports all 20 frame styles, conditional corner_mm, stroke_mm, and color-mode gating", async () => {
    const store = createStoreWithMode("bicolor_black_red");
    const frame = createUnifiedObject("frame", store.getState().document, {
      id: "frm_1",
      frame_id: "rounded",
      stroke_mm: 0.6,
      corner_mm: 3,
    });
    store.getState().addObject(frame);
    store.getState().selectObject("frm_1");
    const { container } = render(<UnifiedExtendedInspector store={store} {...SAMPLE_ENV} />);

    const styleSelect = (await screen.findByTestId("ext-frame-style")) as HTMLSelectElement;
    expect(styleSelect.options.length).toBe(20);
    expect(screen.getByTestId("ext-frame-corner")).toBeTruthy();

    // Switching to capsule (fixedCorner: false) hides corner_mm
    fireEvent.change(styleSelect, { target: { value: "capsule" } });
    expect((store.getState().document.objects[0] as UnifiedFrameObject).frame_id).toBe("capsule");
    expect(screen.queryByTestId("ext-frame-corner")).toBeNull();

    // Bicolor frame color picker has 3 swatches
    const colorPicker = screen.getByTestId("ext-frame-color");
    expect(colorPicker.querySelectorAll("button").length).toBe(3);
    const frameRed = colorPicker.querySelector('button[data-swatch="#D62828"]');
    expect(frameRed).toBeTruthy();
    if (frameRed) fireEvent.click(frameRed);
    expect((store.getState().document.objects[0] as UnifiedFrameObject).color).toBe("#D62828");
    assertOnlyToggleSwitches(container);
    cleanup();

    // Monochrome hides frame color picker
    const monoStore = createStoreWithMode("monochrome");
    const monoFrame = createUnifiedObject("frame", monoStore.getState().document, { id: "frm_m" });
    monoStore.getState().addObject(monoFrame);
    monoStore.getState().selectObject("frm_m");
    render(<UnifiedExtendedInspector store={monoStore} {...SAMPLE_ENV} />);
    expect(await screen.findByTestId("inspector-extended-frame")).toBeTruthy();
    expect(screen.queryByTestId("ext-frame-color")).toBeNull();
  });
});
