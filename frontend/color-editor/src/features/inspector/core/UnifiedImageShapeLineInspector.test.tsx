// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  createDefaultUnifiedDocument,
  MONO_BLACK,
  MONO_WHITE,
  type UnifiedImageObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedImageInspector, UnifiedLineInspector, UnifiedShapeInspector } from "./index.ts";

afterEach(() => {
  cleanup();
});

function assertSwitchCompliance(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);
  for (const sw of container.querySelectorAll('button[role="switch"]')) {
    const label = sw.closest("label");
    const span = label?.querySelector("span");
    expect(span).toBeTruthy();
    if (span) {
      expect(span.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
  }
}

describe("UnifiedImageInspector", () => {
  it("switches processing sections strictly across monochrome, bicolor, and full_color", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const res = store.getState().createAndAddObject("image", {
      asset_id: "img-1",
      natural_width: 400,
      natural_height: 200,
    });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getImg = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedImageObject;
    const onOpenCropModal = vi.fn();

    // Monochrome: mono override shown; bicolor & color filters & opacity hidden
    const { container, rerender } = render(
      <UnifiedImageInspector
        store={store}
        object={getImg()}
        colorMode="monochrome"
        onOpenCropModal={onOpenCropModal}
      />,
    );
    expect(screen.getByTestId("unified-image-mono-sec")).toBeTruthy();
    expect(screen.queryByTestId("unified-image-bicolor-sec")).toBeNull();
    expect(screen.queryByTestId("unified-image-filter-sec")).toBeNull();
    expect(screen.queryByTestId("unified-opacity")).toBeNull();

    // Crop callback, transparent bg toggle, trim shape, per-image mono override
    fireEvent.click(screen.getByTestId("unified-image-crop-btn"));
    expect(onOpenCropModal).toHaveBeenCalledWith(id);

    fireEvent.click(screen.getByTestId("unified-image-transparent-bg"));
    expect(getImg().transparent_bg).toBe(true);

    fireEvent.click(screen.getByTestId("unified-image-trim-heart"));
    expect(getImg().trim_shape).toBe("heart");

    fireEvent.click(screen.getByTestId("unified-image-mono-override"));
    expect(getImg().image_settings).not.toBeNull();
    assertSwitchCompliance(container);

    // Bicolor: threshold/dither shown; mono & color filters & opacity hidden
    store.getState().requestColorModeChange("bicolor_black_red");
    rerender(
      <UnifiedImageInspector store={store} object={getImg()} colorMode="bicolor_black_red" />,
    );
    expect(screen.getByTestId("unified-image-bicolor-sec")).toBeTruthy();
    expect(screen.queryByTestId("unified-image-mono-sec")).toBeNull();
    expect(screen.queryByTestId("unified-image-filter-sec")).toBeNull();
    expect(screen.queryByTestId("unified-opacity")).toBeNull();
    fireEvent.click(screen.getByTestId("unified-image-bicolor-threshold"));
    expect(getImg().bicolor_mode).toBe("threshold");

    // Full color: 6 filter presets + brightness/contrast/saturation + opacity shown
    store.getState().requestColorModeChange("full_color");
    rerender(<UnifiedImageInspector store={store} object={getImg()} colorMode="full_color" />);
    expect(screen.getByTestId("unified-image-filter-sec")).toBeTruthy();
    expect(screen.getByTestId("unified-image-saturation")).toBeTruthy();
    expect(screen.getByTestId("unified-opacity")).toBeTruthy();
    expect(screen.queryByTestId("unified-image-bicolor-sec")).toBeNull();
    expect(screen.queryByTestId("unified-image-mono-sec")).toBeNull();
    fireEvent.click(screen.getByTestId("unified-image-filter-vivid"));
    expect(getImg().filter.preset).toBe("vivid");

    // Quick fit helpers & fit mode switching
    fireEvent.click(screen.getByTestId("unified-image-fit-cover"));
    expect(getImg().fit).toBe("cover");
    fireEvent.click(screen.getByTestId("unified-image-fit-safe"));
    expect(getImg().width_mm).toBeGreaterThan(0);
    fireEvent.click(screen.getByTestId("unified-image-fit-canvas"));
    expect(getImg().width_mm).toBeGreaterThan(0);
  });
});

describe("UnifiedShapeInspector", () => {
  it("handles geometry kinds and mode-aware fill patterns/palettes across all 3 color modes", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const res = store.getState().createAndAddObject("shape");
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getShape = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedShapeObject;

    const { container, rerender } = render(
      <UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />,
    );

    // Monochrome: fill_pattern dropdown shown, stroke palette has none/black/white only
    expect(screen.getByTestId("unified-shape-fill-pattern")).toBeTruthy();
    expect(screen.queryByTestId("unified-opacity")).toBeNull();
    const monoStrokeSwatches = [
      ...screen.getByTestId("unified-shape-stroke-color").querySelectorAll("button[data-swatch]"),
    ].map((el) => el.getAttribute("data-swatch"));
    expect(monoStrokeSwatches).toEqual(["none", MONO_BLACK, MONO_WHITE]);

    // Select 1-bit cross pattern -> pattern color/bg/spacing appear
    fireEvent.change(screen.getByTestId("unified-shape-fill-pattern"), {
      target: { value: "cross" },
    });
    expect(getShape().fill_pattern).toBe("cross");
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-shape-pattern-color")).toBeTruthy();
    expect(screen.getByTestId("unified-shape-pattern-bg")).toBeTruthy();
    expect(screen.getByTestId("unified-shape-pattern-spacing")).toBeTruthy();

    // Switch to polygon -> sides + star toggle + star ratio
    fireEvent.click(screen.getByTestId("unified-shape-kind-polygon"));
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-shape-sides")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-shape-star"));
    expect(getShape().star).toBe(true);
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-shape-star-ratio")).toBeTruthy();

    // Switch to open arc -> fill section hides
    fireEvent.click(screen.getByTestId("unified-shape-kind-arc"));
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    fireEvent.click(screen.getByTestId("unified-shape-arc-open"));
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="monochrome" />);
    expect(screen.queryByTestId("unified-shape-fill-sec")).toBeNull();
    fireEvent.click(screen.getByTestId("unified-shape-kind-rect"));
    assertSwitchCompliance(container);

    // Bicolor: pattern still shown, stroke palette has none/black/red/white
    store.getState().requestColorModeChange("bicolor_black_red");
    rerender(
      <UnifiedShapeInspector store={store} object={getShape()} colorMode="bicolor_black_red" />,
    );
    expect(screen.getByTestId("unified-shape-fill-pattern")).toBeTruthy();
    const biSwatches = [
      ...screen.getByTestId("unified-shape-stroke-color").querySelectorAll("button[data-swatch]"),
    ].map((el) => el.getAttribute("data-swatch"));
    expect(biSwatches).toEqual(["none", BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE]);

    // Full color: fill_pattern dropdown hidden, no-fill switch + opacity shown
    store.getState().requestColorModeChange("full_color");
    rerender(<UnifiedShapeInspector store={store} object={getShape()} colorMode="full_color" />);
    expect(screen.queryByTestId("unified-shape-fill-pattern")).toBeNull();
    expect(screen.getByTestId("unified-shape-no-fill")).toBeTruthy();
    expect(screen.getByTestId("unified-opacity")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-shape-no-fill"));
    expect(getShape().fill_pattern).toBe("solid");
    expect(getShape().fill_color).not.toBe("none");
  });
});

describe("UnifiedLineInspector", () => {
  it("edits line length/angle, endpoints, styles, arrow caps, and mode-aware colors", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const res = store.getState().createAndAddObject("line", {
      x_mm: 10,
      y_mm: 10,
      width_mm: 20,
      height_mm: 2,
      rotation_deg: 0,
    });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getLine = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedLineObject;

    const { rerender } = render(
      <UnifiedLineInspector store={store} object={getLine()} colorMode="monochrome" />,
    );

    // Monochrome: color palette only black & white, opacity hidden
    const monoSwatches = [
      ...screen.getByTestId("unified-line-color").querySelectorAll("button[data-swatch]"),
    ].map((el) => el.getAttribute("data-swatch"));
    expect(monoSwatches).toEqual([MONO_BLACK, MONO_WHITE]);
    expect(screen.queryByTestId("unified-opacity")).toBeNull();

    // Change length & line style
    const lenInput = screen.getByTestId("unified-line-length") as HTMLInputElement;
    fireEvent.focus(lenInput);
    fireEvent.change(lenInput, { target: { value: "30" } });
    fireEvent.blur(lenInput);
    expect(getLine().width_mm).toBeCloseTo(30, 1);

    fireEvent.change(screen.getByTestId("unified-line-style"), { target: { value: "dash_dot" } });
    expect(getLine().line_style).toBe("dash_dot");
    expect(getLine().dash).toEqual([]);

    // Expand caps section, add arrow_filled -> angle & length inputs appear
    const capsToggle = screen
      .getByTestId("unified-line-caps-sec")
      .querySelector("button[aria-expanded]");
    fireEvent.click(capsToggle as HTMLElement);
    fireEvent.change(screen.getByTestId("unified-line-end-cap"), {
      target: { value: "arrow_filled" },
    });
    expect(getLine().end_cap).toBe("arrow_filled");
    rerender(<UnifiedLineInspector store={store} object={getLine()} colorMode="monochrome" />);
    expect(screen.getByTestId("unified-line-cap-angle")).toBeTruthy();
    expect(screen.getByTestId("unified-line-cap-length")).toBeTruthy();

    // Bicolor: red swatch available, opacity still hidden
    store.getState().requestColorModeChange("bicolor_black_red");
    rerender(
      <UnifiedLineInspector store={store} object={getLine()} colorMode="bicolor_black_red" />,
    );
    fireEvent.click(
      screen
        .getByTestId("unified-line-color")
        .querySelector(`button[data-swatch="${BICOLOR_RED}"]`) as HTMLElement,
    );
    expect(getLine().stroke_color).toBe(BICOLOR_RED);
    expect(screen.queryByTestId("unified-opacity")).toBeNull();

    // Full color: opacity slider appears & endpoint editing updates line box
    store.getState().requestColorModeChange("full_color");
    rerender(<UnifiedLineInspector store={store} object={getLine()} colorMode="full_color" />);
    expect(screen.getByTestId("unified-opacity")).toBeTruthy();

    const x2Input = screen.getByTestId("unified-line-x2") as HTMLInputElement;
    fireEvent.focus(x2Input);
    fireEvent.change(x2Input, { target: { value: "50" } });
    fireEvent.blur(x2Input);
    expect(getLine().width_mm).toBeGreaterThan(35);
  });
});
