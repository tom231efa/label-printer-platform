// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedPageInspector } from "./UnifiedPageInspector.tsx";

afterEach(() => {
  cleanup();
});

describe("F6-2 continuous tape cut lines in UnifiedPageInspector", () => {
  it("shows continuous cut-line controls on monochrome continuous tape, generates regular cuts and custom cuts, and supports undo", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 80,
        heightMm: 24,
        marginPreset: "none",
      }),
    );

    render(<UnifiedPageInspector store={store} />);
    const section = screen.getByTestId("unified-page-cut-lines");
    fireEvent.click(section.querySelector("button[aria-expanded]") as HTMLElement);

    // 7-shape full-color buttons are NOT shown in monochrome mode
    expect(screen.queryByTestId("unified-page-cutline-add-star")).toBeNull();
    // Continuous regular cuts & custom position controls ARE shown
    expect(screen.getByTestId("unified-page-cutline-regular-interval")).not.toBeNull();
    expect(screen.getByTestId("unified-page-cutline-custom-pos")).not.toBeNull();

    // Apply default 25.4 mm regular interval on 80 mm tape -> 3 vertical lines at 25.4, 50.8, 76.2 mm
    fireEvent.click(screen.getByTestId("unified-page-cutline-regular-apply"));
    const regularLines = store.getState().document.canvas.cut_lines ?? [];
    expect(regularLines).toHaveLength(3);
    expect(regularLines.map((c) => c.x_mm)).toEqual([25.4, 50.8, 76.2]);
    expect(
      regularLines.every((c) => c.shape === "line" && c.width_mm === 0 && c.height_mm === 24),
    ).toBe(true);

    // Undo clears the regular-cut batch in one step
    expect(store.getState().undo().ok).toBe(true);
    expect(store.getState().document.canvas.cut_lines ?? []).toHaveLength(0);

    // Add a custom cut line at 40 mm
    const posInput = screen.getByTestId("unified-page-cutline-custom-pos") as HTMLInputElement;
    fireEvent.change(posInput, { target: { value: "40" } });
    fireEvent.blur(posInput);
    fireEvent.click(screen.getByTestId("unified-page-cutline-custom-add"));

    const customLines = store.getState().document.canvas.cut_lines ?? [];
    expect(customLines).toHaveLength(1);
    expect(customLines[0]?.x_mm).toBe(40);
    expect(store.getState().selectedCutLineId).toBe(customLines[0]?.id);
  });

  it("hides continuous cut lines on die-cut and pre-cut flag media, and shows horizontal lines on upright continuous roll", () => {
    const onError = vi.fn();
    const dieCutStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 90, heightMm: 29 }),
    );
    const dieCutProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 306,
      min_length_dots: 991,
      max_length_dots: 991,
      tape_width_mm: 29,
      label_length_mm: 90,
      media_shape: "rectangular",
    };
    const qlCaps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [dieCutProfile],
      fields: {},
    };
    const dieRender = render(
      <UnifiedPageInspector
        store={dieCutStore}
        deviceContext={{
          deviceName: "QL-820NWB",
          adapter: "brother_ql",
          capabilities: qlCaps as never,
          profile: dieCutProfile as never,
        }}
        onError={onError}
      />,
    );
    expect(screen.queryByTestId("unified-page-cut-lines")).toBeNull();
    dieRender.unmount();

    // Pre-cut flag label (FLe) hides continuous cut lines
    const flagStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 45, heightMm: 21 }),
    );
    const flagProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 256,
      min_length_dots: 500,
      max_length_dots: 500,
      tape_width_mm: 21,
      label_length_mm: 45,
      media_shape: "flag",
      label_shape: { kind: "flag" },
    };
    const ptCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [flagProfile],
      fields: {},
    };
    const flagRender = render(
      <UnifiedPageInspector
        store={flagStore}
        deviceContext={{
          deviceName: "PT-P950NW",
          adapter: "brother_raster",
          capabilities: ptCaps as never,
          profile: flagProfile as never,
        }}
      />,
    );
    expect(screen.queryByTestId("unified-page-cut-lines")).toBeNull();
    flagRender.unmount();

    // Upright TD/RJ continuous roll shows continuous cut lines along Y (horizontal lines)
    const tdStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 50, heightMm: 100 }),
    );
    const tdContinuousProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 590,
      min_length_dots: 118,
      max_length_dots: 11811,
      tape_width_mm: 50,
      upright_bitmap: true,
      media_shape: "continuous",
    };
    const tdCaps = {
      adapter: "brother_tdrj",
      model: "TD-4550DNWB",
      native: true,
      modes: [tdContinuousProfile],
      fields: {},
    };
    render(
      <UnifiedPageInspector
        store={tdStore}
        deviceContext={{
          deviceName: "TD-4550DNWB",
          adapter: "brother_tdrj",
          capabilities: tdCaps as never,
          profile: tdContinuousProfile as never,
        }}
      />,
    );
    const section = screen.getByTestId("unified-page-cut-lines");
    fireEvent.click(section.querySelector("button[aria-expanded]") as HTMLElement);
    fireEvent.click(screen.getByTestId("unified-page-cutline-regular-apply"));

    const tdLines = tdStore.getState().document.canvas.cut_lines ?? [];
    expect(tdLines).toHaveLength(3);
    expect(tdLines.map((c) => c.y_mm)).toEqual([25.4, 50.8, 76.2]);
    expect(tdLines.every((c) => c.x_mm === 0 && c.width_mm === 50 && c.height_mm === 0)).toBe(true);
  });
});
