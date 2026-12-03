// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  createDefaultUnifiedDocument,
  MONO_BLACK,
  MONO_WHITE,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import {
  CoreInspectorPanel,
  getCoreLineEndpoints,
  linePatchFromEndpoints,
  mmToPt,
  ptToMm,
  UnifiedColorPicker,
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

function assertAllSwitchesLeftLabelRightTrack(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);
  const switches = container.querySelectorAll('button[role="switch"]');
  for (const sw of switches) {
    const label = sw.closest("label");
    expect(label, "switch must sit inside its label row").toBeTruthy();
    const labelText = label?.querySelector("span");
    expect(labelText, "switch row must contain left label span").toBeTruthy();
    if (labelText) {
      const relation = labelText.compareDocumentPosition(sw);
      expect(relation & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
  }
}

describe("Core inspector shared controls and router", () => {
  it("restricts UnifiedColorPicker swatches strictly by colorMode", () => {
    const onChange = vi.fn();

    const { rerender } = render(
      <UnifiedColorPicker
        label="Color"
        value={MONO_BLACK}
        colorMode="monochrome"
        allowNone
        testId="picker"
        onChange={onChange}
      />,
    );
    const monoButtons = screen.getByTestId("picker").querySelectorAll("button[data-swatch]");
    expect([...monoButtons].map((b) => b.getAttribute("data-swatch"))).toEqual([
      "none",
      MONO_BLACK,
      MONO_WHITE,
    ]);
    fireEvent.click(monoButtons[2] as HTMLElement);
    expect(onChange).toHaveBeenCalledWith(MONO_WHITE);

    rerender(
      <UnifiedColorPicker
        label="Color"
        value={BICOLOR_BLACK}
        colorMode="bicolor_black_red"
        allowTransparent
        testId="picker"
        onChange={onChange}
      />,
    );
    const biButtons = screen.getByTestId("picker").querySelectorAll("button[data-swatch]");
    expect([...biButtons].map((b) => b.getAttribute("data-swatch"))).toEqual([
      "transparent",
      BICOLOR_BLACK,
      BICOLOR_RED,
      BICOLOR_WHITE,
    ]);
    fireEvent.click(biButtons[2] as HTMLElement);
    expect(onChange).toHaveBeenCalledWith(BICOLOR_RED);

    rerender(
      <UnifiedColorPicker
        label="Color"
        value="#2B7A78"
        colorMode="full_color"
        allowNone
        testId="picker"
        onChange={onChange}
      />,
    );
    expect(screen.getByTestId("picker-swatch")).toBeTruthy();
    const noneBtn = screen.getByTestId("picker").querySelector('button[data-swatch="none"]');
    expect(noneBtn).toBeTruthy();
    fireEvent.click(noneBtn as HTMLElement);
    expect(onChange).toHaveBeenCalledWith("none");
  });

  it("routes CoreInspectorPanel using selectUnifiedInspectorTarget across all core targets", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const txt = store.getState().createAndAddObject("text", { content: "A" });
    const dt = store.getState().createAndAddObject("datetime");
    const img = store.getState().createAndAddObject("image", {
      asset_id: "asset-1",
      natural_width: 200,
      natural_height: 100,
    });
    const shp = store.getState().createAndAddObject("shape");
    const ln = store.getState().createAndAddObject("line");
    const bc = store.getState().createAndAddObject("barcode");
    expect(txt.ok && dt.ok && img.ok && shp.ok && ln.ok && bc.ok).toBe(true);
    if (!txt.ok || !dt.ok || !img.ok || !shp.ok || !ln.ok || !bc.ok) return;

    store.getState().clearSelection();
    render(
      <CoreInspectorPanel
        store={store}
        renderExtended={(target) => <div data-testid={`ext-${target}`} />}
      />,
    );

    expect(screen.getByTestId("unified-inspector-page")).toBeTruthy();

    act(() => store.getState().selectObject(txt.value.id));
    expect(screen.getByTestId("unified-inspector-text")).toBeTruthy();

    act(() => store.getState().selectObject(dt.value.id));
    expect(screen.getByTestId("unified-inspector-datetime")).toBeTruthy();

    act(() => store.getState().selectObject(img.value.id));
    expect(screen.getByTestId("unified-inspector-image")).toBeTruthy();

    act(() => store.getState().selectObject(shp.value.id));
    expect(screen.getByTestId("unified-inspector-shape")).toBeTruthy();

    act(() => store.getState().selectObject(ln.value.id));
    expect(screen.getByTestId("unified-inspector-line")).toBeTruthy();

    act(() => store.getState().selectObject(bc.value.id));
    expect(screen.getByTestId("ext-barcode")).toBeTruthy();
  });

  it("hides opacity in monochrome/bicolor, shows it in full_color, and handles locks/meta", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "Lock test" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const id = created.value.id;

    const getObj = () => {
      const found = store.getState().document.objects.find((o) => o.id === id);
      if (!found) throw new Error("missing test object");
      return found;
    };

    const { container, rerender } = render(
      <>
        <UnifiedLockedBanner store={store} object={getObj()} />
        <UnifiedCommonTransformSection store={store} object={getObj()} colorMode="monochrome" />
      </>,
    );
    expect(screen.queryByTestId("unified-opacity")).toBeNull();
    assertAllSwitchesLeftLabelRightTrack(container);

    // Lock object -> banner appears with unlock button
    act(() => {
      store.getState().setObjectsLocked([id], true);
    });
    rerender(
      <>
        <UnifiedLockedBanner store={store} object={getObj()} />
        <UnifiedCommonTransformSection store={store} object={getObj()} colorMode="monochrome" />
      </>,
    );
    expect(screen.getByTestId("unified-inspector-locked-bar")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-inspector-unlock"));
    expect(getObj().locked).toBe(false);

    // Upgrade to full_color -> opacity slider appears and updates object
    act(() => {
      store.getState().requestColorModeChange("full_color");
    });
    rerender(
      <UnifiedCommonTransformSection store={store} object={getObj()} colorMode="full_color" />,
    );
    const opacitySlider = screen.getByTestId("unified-opacity") as HTMLInputElement;
    fireEvent.pointerDown(opacitySlider);
    fireEvent.change(opacitySlider, { target: { value: "60" } });
    fireEvent.pointerUp(opacitySlider);
    expect(getObj().opacity).toBeCloseTo(0.6, 2);

    // Rotate & flip
    fireEvent.click(screen.getByTestId("unified-rotate-right"));
    expect(getObj().rotation_deg).toBe(90);
    fireEvent.click(screen.getByTestId("unified-flip-x"));
    expect(getObj().flip_x).toBe(true);

    // Group lock shows group-locked notice without individual unlock button
    const created2 = store.getState().createAndAddObject("text", { content: "Sibling" });
    expect(created2.ok).toBe(true);
    if (!created2.ok) return;
    const grp = store.getState().createGroup([id, created2.value.id]);
    expect(grp.ok).toBe(true);
    if (!grp.ok) return;
    act(() => {
      store.getState().setGroupLocked(grp.value.id, true);
    });
    rerender(<UnifiedLockedBanner store={store} object={getObj()} />);
    expect(screen.getByTestId("unified-inspector-locked-bar")).toBeTruthy();
    expect(screen.queryByTestId("unified-inspector-unlock")).toBeNull();
  });

  it("round-trips pt/mm conversions and line endpoint geometry accurately", () => {
    expect(ptToMm(mmToPt(4))).toBeCloseTo(4, 5);
    expect(mmToPt(25.4)).toBeCloseTo(72, 5);

    const patch = linePatchFromEndpoints(
      { x1_mm: 5, y1_mm: 10, x2_mm: 25, y2_mm: 10 },
      { stroke_width_mm: 0.5, height_mm: 2 },
    );
    expect(patch.width_mm).toBeCloseTo(20, 2);
    expect(patch.rotation_deg).toBeCloseTo(0, 2);
    const back = getCoreLineEndpoints(patch);
    expect(back.x1_mm).toBeCloseTo(5, 2);
    expect(back.y1_mm).toBeCloseTo(10, 2);
    expect(back.x2_mm).toBeCloseTo(25, 2);
    expect(back.y2_mm).toBeCloseTo(10, 2);
  });
});
