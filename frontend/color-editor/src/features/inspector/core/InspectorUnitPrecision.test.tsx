// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedBarcodeInspector } from "../extended/UnifiedBarcodeInspector.tsx";
import { UnifiedInspector } from "../UnifiedInspector.tsx";
import {
  formatDisplayLength,
  formatUnitizedMmText,
  UnifiedLineInspector,
  UnifiedPageInspector,
  UnifiedShapeInspector,
  UnifiedTextInspector,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

describe("P-14 / UF-22 / UF-30 / V-23: unit consistency and decimal precision", () => {
  it("removes duplicate font-size unit label (UF-30) and switches font size with global in unit (UF-22)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", {
      content: "UnitTest",
      font_size_mm: 12.7,
      drag_box: { max_font_size_mm: 17.999999999999996 },
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" unit="mm" />,
    );

    // UF-30: font-size NumberField must NOT render an extra unit span inside its input wrapper
    const fontInput = screen.getByTestId("unified-text-font-size") as HTMLInputElement;
    const unitSpansInsideWrap = fontInput.parentElement?.querySelectorAll("span") ?? [];
    expect(unitSpansInsideWrap.length).toBe(0);
    expect(screen.getByTestId("unified-text-size-unit").textContent).toBe("mm");

    // V-23: optional drag_box field strips float noise (17.999999999999996 -> "18")
    expect((screen.getByTestId("unified-text-drag-max-font") as HTMLInputElement).value).toBe("18");

    // UF-22: switching global unit to "in" switches font-size display & toggle button to "in"
    rerender(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" unit="in" />,
    );
    expect(screen.getByTestId("unified-text-size-unit").textContent).toBe("in");
    expect((screen.getByTestId("unified-text-font-size") as HTMLInputElement).value).toBe("0.5");

    // Commit "1" in inches -> 25.4 mm
    fireEvent.focus(fontInput);
    fireEvent.change(fontInput, { target: { value: "1" } });
    fireEvent.blur(fontInput);
    expect(getText().font_size_mm).toBeCloseTo(25.4, 2);

    // Toggle to pt -> 72 pt, toggle back -> in
    rerender(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" unit="in" />,
    );
    fireEvent.click(screen.getByTestId("unified-text-size-unit"));
    expect(screen.getByTestId("unified-text-size-unit").textContent).toBe("pt");
    expect(Number((screen.getByTestId("unified-text-font-size") as HTMLInputElement).value)).toBe(
      72,
    );
    fireEvent.click(screen.getByTestId("unified-text-size-unit"));
    expect(screen.getByTestId("unified-text-size-unit").textContent).toBe("in");
  });

  it("formats shape stroke, line stroke, and full-color text deco controls in inches when unit='in'", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const shapeRes = store.getState().createAndAddObject("shape", { stroke_width_mm: 2.54 });
    const lineRes = store.getState().createAndAddObject("line", { stroke_width_mm: 2.54 });
    const textRes = store.getState().createAndAddObject("text", {
      content: "Deco",
      color_deco: {
        style: "shadow_outline",
        stroke_color: "#000000",
        stroke_width_mm: 1.27,
        shadow_color: "#333333",
        shadow_opacity: 0.4,
        shadow_blur_mm: 2.54,
        shadow_offset_x_mm: 2.54,
        shadow_offset_y_mm: 1.27,
      },
    });
    expect(shapeRes.ok && lineRes.ok && textRes.ok).toBe(true);
    if (!shapeRes.ok || !lineRes.ok || !textRes.ok) return;

    const { rerender } = render(
      <UnifiedShapeInspector
        store={store}
        object={shapeRes.value as UnifiedShapeObject}
        colorMode="full_color"
        unit="in"
      />,
    );
    const shapeStrokeField = screen.getByTestId("unified-shape-stroke-width").closest("div");
    expect(shapeStrokeField?.parentElement?.textContent).toContain("0.1 in");
    expect(shapeStrokeField?.parentElement?.textContent).not.toContain("mm");

    rerender(
      <UnifiedLineInspector
        store={store}
        object={lineRes.value as UnifiedLineObject}
        colorMode="full_color"
        unit="in"
      />,
    );
    const lineStrokeField = screen.getByTestId("unified-line-width").closest("div");
    expect(lineStrokeField?.parentElement?.textContent).toContain("0.1 in");
    expect(lineStrokeField?.parentElement?.textContent).not.toContain("mm");

    const textId = textRes.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === textId) as UnifiedTextObject;
    rerender(
      <UnifiedTextInspector store={store} object={getText()} colorMode="full_color" unit="in" />,
    );
    const decoStrokeWrap = screen.getByTestId("unified-text-deco-stroke-width").closest("div");
    expect(decoStrokeWrap?.parentElement?.textContent).toContain("0.05 in");
    const decoBlurWrap = screen.getByTestId("unified-text-deco-shadow-blur").closest("div");
    expect(decoBlurWrap?.parentElement?.textContent).toContain("0.1 in");

    const offsetX = screen.getByTestId("unified-text-deco-shadow-x") as HTMLInputElement;
    expect(offsetX.value).toBe("0.1");
    expect(offsetX.parentElement?.textContent).toContain("in");
    fireEvent.focus(offsetX);
    fireEvent.change(offsetX, { target: { value: "0.2" } });
    fireEvent.blur(offsetX);
    expect(getText().color_deco.shadow_offset_x_mm).toBeCloseTo(5.08, 2);
  });

  it("converts page presets, supply summary, printable meta, and print quick canvas meta to unit with bounded precision", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 17.999999999999996,
      heightMm: 24,
    });
    const store = createUnifiedEditorStore(doc);

    const { rerender } = render(
      <UnifiedPageInspector
        store={store}
        unit="mm"
        deviceContext={{
          deviceName: "LW-Z5000",
          supplySummary: "24 mm 常规标签",
          printableMeta: "标称 24 mm · 可打印 20.32 mm · 300 DPI",
          mediaCatalog: {
            bound: true,
            adapter: "epson_labelworks",
            model: "LW-Z5000",
            loadedOptionId: "epson_labelworks:tape:24",
            loadedLabel: "24 mm 标签带",
            selectedOptionId: "epson_labelworks:tape:24",
            isManual: false,
            isCustom: false,
            options: [
              {
                id: "epson_labelworks:tape:24",
                label: "24 mm 标签带",
                group: "标准标签带",
                adapter: "epson_labelworks",
                kind: "tape",
                widthMm: 24,
                lengthMm: null,
                mediaType: 0,
                mediaCode: null,
                shape: null,
                centerHoleNoPrintMm: null,
                isLoaded: true,
                isCustom: false,
                spec: null,
              },
              {
                id: "epson_labelworks:tape:12",
                label: "12 mm 标签带",
                group: "标准标签带",
                adapter: "epson_labelworks",
                kind: "tape",
                widthMm: 12,
                lengthMm: null,
                mediaType: 0,
                mediaCode: null,
                shape: null,
                centerHoleNoPrintMm: null,
                isLoaded: false,
                isCustom: false,
                spec: null,
              },
            ],
            groups: [
              {
                key: "loaded",
                label: "当前装载",
                options: [
                  {
                    id: "epson_labelworks:tape:24",
                    label: "24 mm 标签带",
                    group: "标准标签带",
                    adapter: "epson_labelworks",
                    kind: "tape",
                    widthMm: 24,
                    lengthMm: null,
                    mediaType: 0,
                    mediaCode: null,
                    shape: null,
                    centerHoleNoPrintMm: null,
                    isLoaded: true,
                    isCustom: false,
                    spec: null,
                  },
                ],
              },
              {
                key: "标准标签带",
                label: "标准标签带",
                options: [
                  {
                    id: "epson_labelworks:tape:12",
                    label: "12 mm 标签带",
                    group: "标准标签带",
                    adapter: "epson_labelworks",
                    kind: "tape",
                    widthMm: 12,
                    lengthMm: null,
                    mediaType: 0,
                    mediaCode: null,
                    shape: null,
                    centerHoleNoPrintMm: null,
                    isLoaded: false,
                    isCustom: false,
                    spec: null,
                  },
                ],
              },
            ],
          },
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).value).toBe("18");
    const mediaSelectMm = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
    expect(mediaSelectMm.textContent).toContain("24 mm 标签带 · 已装载");
    expect(mediaSelectMm.textContent).toContain("12 mm 标签带");
    expect(screen.getByTestId("unified-page-printable-meta").textContent).toContain("20.32 mm");

    rerender(
      <UnifiedPageInspector
        store={store}
        unit="in"
        deviceContext={{
          deviceName: "LW-Z5000",
          supplySummary: "24 mm 常规标签",
          printableMeta: "标称 24 mm · 可打印 20.32 mm · 300 DPI",
          mediaCatalog: {
            bound: true,
            adapter: "epson_labelworks",
            model: "LW-Z5000",
            loadedOptionId: "epson_labelworks:tape:24",
            loadedLabel: "24 mm 标签带",
            selectedOptionId: "epson_labelworks:tape:24",
            isManual: false,
            isCustom: false,
            options: [
              {
                id: "epson_labelworks:tape:24",
                label: "24 mm 标签带",
                group: "标准标签带",
                adapter: "epson_labelworks",
                kind: "tape",
                widthMm: 24,
                lengthMm: null,
                mediaType: 0,
                mediaCode: null,
                shape: null,
                centerHoleNoPrintMm: null,
                isLoaded: true,
                isCustom: false,
                spec: null,
              },
              {
                id: "epson_labelworks:tape:12",
                label: "12 mm 标签带",
                group: "标准标签带",
                adapter: "epson_labelworks",
                kind: "tape",
                widthMm: 12,
                lengthMm: null,
                mediaType: 0,
                mediaCode: null,
                shape: null,
                centerHoleNoPrintMm: null,
                isLoaded: false,
                isCustom: false,
                spec: null,
              },
            ],
            groups: [
              {
                key: "loaded",
                label: "当前装载",
                options: [
                  {
                    id: "epson_labelworks:tape:24",
                    label: "24 mm 标签带",
                    group: "标准标签带",
                    adapter: "epson_labelworks",
                    kind: "tape",
                    widthMm: 24,
                    lengthMm: null,
                    mediaType: 0,
                    mediaCode: null,
                    shape: null,
                    centerHoleNoPrintMm: null,
                    isLoaded: true,
                    isCustom: false,
                    spec: null,
                  },
                ],
              },
              {
                key: "标准标签带",
                label: "标准标签带",
                options: [
                  {
                    id: "epson_labelworks:tape:12",
                    label: "12 mm 标签带",
                    group: "标准标签带",
                    adapter: "epson_labelworks",
                    kind: "tape",
                    widthMm: 12,
                    lengthMm: null,
                    mediaType: 0,
                    mediaCode: null,
                    shape: null,
                    centerHoleNoPrintMm: null,
                    isLoaded: false,
                    isCustom: false,
                    spec: null,
                  },
                ],
              },
            ],
          },
        }}
      />,
    );
    const mediaSelectIn = screen.getByTestId("unified-page-media-select") as HTMLSelectElement;
    expect(mediaSelectIn.textContent).toContain("0.945 in 标签带 · 已装载");
    expect(mediaSelectIn.textContent).toContain("0.472 in 标签带");
    expect(screen.getByTestId("unified-page-printable-meta").textContent).toContain("0.945 in");
    expect(screen.getByTestId("unified-page-printable-meta").textContent).toContain("0.8 in");
    expect(screen.getByTestId("unified-page-printable-meta").textContent).not.toContain("mm");

    rerender(<UnifiedInspector store={store} unit="mm" overrideMode="print" />);
    expect(screen.getByTestId("inspector-unified-print").textContent).toContain("18 × 24 mm");
    expect(screen.getByTestId("inspector-unified-print").textContent).not.toContain("17.9999");

    rerender(<UnifiedInspector store={store} unit="in" overrideMode="print" />);
    expect(screen.getByTestId("inspector-unified-print").textContent).toContain("0.709 × 0.945 in");
  });

  it("converts barcode physical-size inputs (narrow_bar_mm & bar_height_mm) when unit='in'", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("barcode", {
      symbology: "CODE_128",
      size_mode: "mm",
      narrow_bar_mm: 0.254,
      bar_height_mm: 12.7,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;
    const getBc = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedBarcodeObject;

    render(
      <UnifiedBarcodeInspector store={store} object={getBc()} colorMode="monochrome" unit="in" />,
    );

    expect(screen.getByTestId("ext-barcode-size-mode-mm").textContent).toBe("按英寸");
    const narrowInput = screen.getByTestId("ext-barcode-narrow-mm") as HTMLInputElement;
    const heightInput = screen.getByTestId("ext-barcode-height-mm") as HTMLInputElement;
    expect(narrowInput.value).toBe("0.01");
    expect(narrowInput.parentElement?.textContent).toContain("in");
    expect(heightInput.value).toBe("0.5");

    fireEvent.focus(narrowInput);
    fireEvent.change(narrowInput, { target: { value: "0.02" } });
    fireEvent.blur(narrowInput);
    expect(getBc().narrow_bar_mm).toBeCloseTo(0.508, 3);

    fireEvent.focus(heightInput);
    fireEvent.change(heightInput, { target: { value: "1" } });
    fireEvent.blur(heightInput);
    expect(getBc().bar_height_mm).toBeCloseTo(25.4, 2);
  });

  it("pins inspector formatDisplayLength and formatUnitizedMmText outputs across mm and in", () => {
    for (const [mm, expectedMm, expectedIn] of [
      [0, "0", "0"],
      [-0.001, "0", "0"],
      [Number.NaN, "0", "0"],
      [17.999999999999996, "18", "0.709"],
      [25.4, "25.4", "1"],
      [22.58, "22.58", "0.889"],
    ] as const) {
      expect(formatDisplayLength(mm, "mm")).toBe(expectedMm);
      expect(formatDisplayLength(mm, "in")).toBe(expectedIn);
    }
    expect(formatUnitizedMmText("12 × 60 mm", "in")).toBe("0.472 × 2.362 in");
    expect(formatUnitizedMmText("标称 24 mm · 可打印 20.32 mm · 300 DPI", "in")).toBe(
      "标称 0.945 in · 可打印 0.8 in · 300 DPI",
    );
  });
});
