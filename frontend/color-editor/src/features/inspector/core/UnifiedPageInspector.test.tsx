// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  createDefaultCropRect,
  createDefaultImageFilter,
  createDefaultUnifiedDocument,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedPageInspector } from "./index.ts";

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

describe("UnifiedPageInspector", () => {
  it("renders monochrome-only controls (mono 1-bit settings, no background, no bleed)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const { container } = render(
      <UnifiedPageInspector
        store={store}
        deviceContext={{
          deviceName: "PT-P950NW",
          supplySummary: "24 mm",
          onOpenSupplyPicker: vi.fn(),
        }}
      />,
    );

    expect(screen.getByTestId("unified-inspector-page")).toBeTruthy();
    expect(screen.queryByTestId("unified-page-background")).toBeNull();
    expect(screen.queryByTestId("unified-page-bleed")).toBeNull();
    expect(screen.getByTestId("unified-page-mono-settings")).toBeTruthy();

    // Expand mono settings and modify algorithm & invert switch
    const monoToggle = screen
      .getByTestId("unified-page-mono-settings")
      .querySelector("button[aria-expanded]");
    fireEvent.click(monoToggle as HTMLElement);
    fireEvent.change(screen.getByTestId("unified-page-mono-algorithm"), {
      target: { value: "sauvola" },
    });
    expect(store.getState().document.image_settings.algorithm).toBe("sauvola");
    expect(screen.getByTestId("unified-page-mono-window")).toBeTruthy();
    expect(screen.queryByTestId("unified-page-mono-threshold")).toBeNull();

    fireEvent.click(screen.getByTestId("unified-page-mono-invert"));
    expect(store.getState().document.image_settings.invert).toBe(true);

    // Toggle mirror output and auto length
    fireEvent.click(screen.getByTestId("unified-page-mirror"));
    expect(store.getState().document.mirror_output).toBe(true);

    fireEvent.click(screen.getByTestId("unified-page-auto-length"));
    expect(store.getState().document.canvas.length_mode).toBe("auto");
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);

    assertSwitchCompliance(container);
  });

  it("renders bicolor background restricted to black/red/white without bleed or mono settings", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const { container } = render(<UnifiedPageInspector store={store} />);

    expect(screen.getByTestId("unified-page-background")).toBeTruthy();
    expect(screen.queryByTestId("unified-page-bleed")).toBeNull();
    expect(screen.queryByTestId("unified-page-mono-settings")).toBeNull();

    const bgSwatches = [
      ...screen.getByTestId("unified-page-bg-color").querySelectorAll("button[data-swatch]"),
    ].map((el) => el.getAttribute("data-swatch"));
    expect(bgSwatches).toEqual([BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE]);

    fireEvent.click(
      screen
        .getByTestId("unified-page-bg-color")
        .querySelector(`button[data-swatch="${BICOLOR_RED}"]`) as HTMLElement,
    );
    expect(store.getState().document.background).toEqual({ kind: "color", color: BICOLOR_RED });

    assertSwitchCompliance(container);
  });

  it("renders full_color bleed, background, page frame, unit switching, and margin controls", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
    });
    doc.page_frame = {
      frame_id: "frame-double",
      primary_color: "#2B7A78",
      secondary_color: "#8DB8E2",
      inset_mm: 1.5,
      stroke_scale: 1,
    };
    const store = createUnifiedEditorStore(doc);
    const { container } = render(<UnifiedPageInspector store={store} />);

    expect(screen.getByTestId("unified-page-bleed")).toBeTruthy();
    expect(screen.getByTestId("unified-page-background")).toBeTruthy();
    expect(screen.getByTestId("unified-page-frame")).toBeTruthy();
    expect(screen.queryByTestId("unified-page-mono-settings")).toBeNull();

    // Update bleed
    const bleedInput = screen.getByTestId("unified-page-bleed") as HTMLInputElement;
    fireEvent.focus(bleedInput);
    fireEvent.change(bleedInput, { target: { value: "1.5" } });
    fireEvent.blur(bleedInput);
    expect(store.getState().document.canvas.bleed_mm).toBeCloseTo(1.5, 2);

    // Switch to portrait
    fireEvent.click(screen.getByTestId("unified-page-orient-portrait"));
    expect(store.getState().document.canvas.orientation).toBe("portrait");
    expect(store.getState().document.canvas.width_mm).toBe(50);
    expect(store.getState().document.canvas.height_mm).toBe(85);

    // Unlink uniform margins -> 4 independent side inputs appear
    fireEvent.click(screen.getByTestId("unified-page-margin-uniform"));
    expect(store.getState().document.canvas.margin_uniform).toBe(false);
    expect(screen.getByTestId("unified-page-margin-top")).toBeTruthy();
    expect(screen.getByTestId("unified-page-margin-left")).toBeTruthy();

    // Switch unit to inches and back
    fireEvent.click(screen.getByTestId("unified-page-unit-in"));
    const wIn = Number((screen.getByTestId("unified-page-width") as HTMLInputElement).value);
    expect(wIn).toBeCloseTo(50 / 25.4, 2);

    // Downgrade from full_color to monochrome triggers confirmation transaction (does not silently overwrite)
    fireEvent.click(screen.getByTestId("unified-page-mode-monochrome"));
    expect(store.getState().document.color_mode).toBe("full_color");
    expect(store.getState().pendingColorDowngrade?.targetMode).toBe("monochrome");

    // Remove page frame
    act(() => store.getState().cancelColorModeDowngrade());
    fireEvent.click(screen.getByTestId("unified-page-frame-remove"));
    expect(store.getState().document.page_frame).toBeNull();

    assertSwitchCompliance(container);
  });

  it("applies mono native constraints: Epson printable meta, QL die-cut fixed length, FBPL upright, and narrow PT margin lock", () => {
    // 1. Epson LW-Z5000 24 mm (printable 20.32 mm @ 300 dpi): adapter orientation labels, match button & printableMeta
    const epsonDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: (240 * 25.4) / 300,
      dpi: 300,
    });
    const epsonStore = createUnifiedEditorStore(epsonDoc);
    const onSyncPaper = vi.fn();
    const epsonCaps = {
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      native: true,
      modes: [
        {
          id: "standard",
          label: "标准",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 240,
          min_length_dots: 64,
          max_length_dots: 12000,
          tape_width_mm: 24,
        },
      ],
      loaded_media: { width_mm: 24, media_type: 0 },
      fields: { margin_mm: { supported: false } },
    };
    const { rerender, container } = render(
      <UnifiedPageInspector
        store={epsonStore}
        deviceContext={{
          deviceName: "LW-Z5000",
          adapter: "epson_labelworks",
          supplySummary: "24 mm 常规标签带",
          printableMeta: "标称 24 mm · 可打印 20.32 mm · 300 DPI",
          capabilities: epsonCaps as never,
          profile: epsonCaps.modes[0] as never,
          onSyncPaperFromDevice: onSyncPaper,
        }}
      />,
    );
    expect(screen.getByTestId("unified-page-printable-meta").textContent).toContain("20.32 mm");
    expect(screen.getByTestId("unified-page-orient-landscape").textContent).toContain("横写");
    expect(screen.getByTestId("unified-page-orient-portrait").textContent).toContain("竖写");
    expect(screen.getByTestId("unified-page-actual-margin").textContent).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-page-sync-paper"));
    expect(onSyncPaper).toHaveBeenCalledTimes(1);
    assertSwitchCompliance(container);

    // 2. Brother QL die-cut fixed length (29x90): width & auto-length disabled, fixedLengthHint shown
    const qlDieCutProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 306,
      min_length_dots: 991,
      max_length_dots: 991,
      fixed_length: true,
      tape_width_mm: 29,
      media_kind: "die_cut",
    };
    const qlCaps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [qlDieCutProfile],
      loaded_media: { width_mm: 29, length_mm: 90, kind: "die_cut", matched_code: "29x90" },
      fields: {},
    };
    const qlStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: (991 * 25.4) / 300,
        heightMm: (306 * 25.4) / 300,
        dpi: 300,
      }),
    );
    rerender(
      <UnifiedPageInspector
        store={qlStore}
        deviceContext={{
          deviceName: "QL-820NWB",
          adapter: "brother_ql",
          capabilities: qlCaps as never,
          profile: qlDieCutProfile as never,
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-auto-length") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(screen.getByTestId("unified-page-fixed-length-hint")).toBeTruthy();

    // 3. Brother FBPL upright bitmap: orientation & auto-length disabled, uprightHint shown
    const fbplProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 203,
      feed_dpi: 203,
      printable_height_points: 864,
      min_length_dots: 80,
      max_length_dots: 16000,
      upright_bitmap: true,
      label_width_mm: 60,
      label_length_mm: 40,
      dots_per_mm: 8,
    };
    const fbplCaps = {
      adapter: "brother_fbpl",
      model: "TD-4420TN",
      native: true,
      size_bounds: { min_width_mm: 15, max_width_mm: 108, min_length_mm: 10, max_length_mm: 2000 },
      modes: [fbplProfile],
      fields: {},
    };
    const fbplStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 40,
        dpi: 203,
      }),
    );
    rerender(
      <UnifiedPageInspector
        store={fbplStore}
        deviceContext={{
          deviceName: "TD-4420TN",
          adapter: "brother_fbpl",
          capabilities: fbplCaps as never,
          profile: fbplProfile as never,
        }}
      />,
    );
    expect(
      (screen.getByTestId("unified-page-orient-landscape") as HTMLButtonElement).disabled,
    ).toBe(true);
    expect((screen.getByTestId("unified-page-orient-portrait") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect((screen.getByTestId("unified-page-auto-length") as HTMLButtonElement).disabled).toBe(
      true,
    );
    expect(screen.getByTestId("unified-page-upright-hint")).toBeTruthy();

    // 4. Narrow Brother PT 3.5 mm tape: hardware feed margin floor (2 mm) exceeds cross axis max -> uniform lock disabled
    const ptNarrowProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 40,
      min_length_dots: 64,
      max_length_dots: 14000,
      margin_dots: 28,
      min_margin_dots: 28,
      max_margin_dots: 1800,
      tape_width_mm: 3.5,
      cross_min_margin_mm: 0,
    };
    const ptNarrowCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [ptNarrowProfile],
      loaded_media: { width_mm: 3.5, media_type: 1 },
      fields: { margin_mm: { supported: true, min: 2, max: 127 } },
    };
    const ptNarrowDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: (40 * 25.4) / 360,
      dpi: 360,
    });
    ptNarrowDoc.canvas.margin_uniform = false;
    ptNarrowDoc.canvas.margins_mm = { top: 0, bottom: 0, left: 2, right: 2 };
    const ptNarrowStore = createUnifiedEditorStore(ptNarrowDoc);
    rerender(
      <UnifiedPageInspector
        store={ptNarrowStore}
        deviceContext={{
          deviceName: "PT-P950NW",
          adapter: "brother_raster",
          capabilities: ptNarrowCaps as never,
          profile: ptNarrowProfile as never,
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-margin-uniform") as HTMLButtonElement).disabled).toBe(
      true,
    );
  });

  it("locks fixed cross-axis and both axes on die-cut supplies while keeping custom_size and FBPL unlocked (S-14)", () => {
    // 1. QL-820NWB 58dia die-cut: BOTH width and height locked in landscape and portrait
    const ql58Profile = {
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 618,
      min_length_dots: 618,
      max_length_dots: 618,
      fixed_length: true,
      tape_width_mm: 58,
      media_kind: "die_cut",
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    };
    const ql58Caps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [ql58Profile],
      loaded_media: { width_mm: 58, length_mm: 58, kind: "die_cut", matched_code: "58dia" },
      fields: {},
    };
    const ql58Store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 52.3,
        heightMm: 52.3,
        dpi: 300,
      }),
    );
    const { rerender } = render(
      <UnifiedPageInspector
        store={ql58Store}
        deviceContext={{
          deviceName: "QL-820NWB",
          adapter: "brother_ql",
          capabilities: ql58Caps as never,
          profile: ql58Profile as never,
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(true);
    expect(screen.getByTestId("unified-page-fixed-length-hint")).toBeTruthy();

    // Switch to portrait -> still both locked
    fireEvent.click(screen.getByTestId("unified-page-orient-portrait"));
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(true);

    // 2. Continuous PT tape: cross axis locked (height in landscape, width in portrait), feed editable
    const ptContProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 256,
      min_length_dots: 64,
      max_length_dots: 14000,
      tape_width_mm: 24,
    };
    const ptContCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [ptContProfile],
      loaded_media: { width_mm: 24, media_type: 1 },
      fields: {},
    };
    const ptContStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 18.06,
        dpi: 360,
      }),
    );
    rerender(
      <UnifiedPageInspector
        store={ptContStore}
        deviceContext={{
          deviceName: "PT-P950NW",
          adapter: "brother_raster",
          capabilities: ptContCaps as never,
          profile: ptContProfile as never,
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(true);
    expect(screen.getByTestId("unified-page-fixed-cross-hint")).toBeTruthy();

    fireEvent.click(screen.getByTestId("unified-page-orient-portrait"));
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(false);

    // 3. TD/RJ custom_size: both width and height remain unlocked
    const tdrjProfile = {
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 600,
      min_length_dots: 120,
      max_length_dots: 12000,
      custom_size: true,
    };
    const tdrjCaps = {
      adapter: "brother_tdrj",
      model: "TD-4550DNWB",
      native: true,
      modes: [tdrjProfile],
      fields: {},
    };
    const tdrjStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 80,
        heightMm: 50,
        dpi: 300,
      }),
    );
    rerender(
      <UnifiedPageInspector
        store={tdrjStore}
        deviceContext={{
          deviceName: "TD-4550DNWB",
          adapter: "brother_tdrj",
          capabilities: tdrjCaps as never,
          profile: tdrjProfile as never,
        }}
      />,
    );
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(false);
  });

  it("exposes VC-500W manual cut-line creation and clear actions with safe edge inset (S-15)", () => {
    const vcProfile = {
      id: "vivid",
      label: "鲜艳",
      head_dpi: 313,
      feed_dpi: 313,
      printable_height_points: 616,
      min_length_dots: 300,
      max_length_dots: 5000,
      tape_width_mm: 50,
      label_shape: {
        kind: "continuous",
        manual_cut_lines: {
          supported: true,
          shapes: ["rectangle", "circle", "star"],
          min_edge_inset_mm: 2,
        },
      },
    };
    const vcCaps = {
      adapter: "brother_vc500w",
      model: "VC-500W",
      native: true,
      modes: [vcProfile],
      loaded_media: { width_mm: 50 },
      fields: {},
    };
    const vcStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 85,
        heightMm: 50,
        dpi: 320,
      }),
    );
    render(
      <UnifiedPageInspector
        store={vcStore}
        deviceContext={{
          deviceName: "VC-500W",
          adapter: "brother_vc500w",
          capabilities: vcCaps as never,
          profile: vcProfile as never,
        }}
      />,
    );

    // Cross axis locked to 50mm roll, length editable
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(false);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(true);

    // Open cut-lines section and add a circle + star cut line
    const cutSection = screen.getByTestId("unified-page-cut-lines");
    fireEvent.click(cutSection.querySelector("button[aria-expanded]") as HTMLElement);
    fireEvent.click(screen.getByTestId("unified-page-cutline-add-circle"));
    fireEvent.click(screen.getByTestId("unified-page-cutline-add-star"));

    const cutLines = vcStore.getState().document.canvas.cut_lines ?? [];
    expect(cutLines).toHaveLength(2);
    expect(cutLines[0]?.shape).toBe("circle");
    expect(cutLines[0]?.x_mm).toBeGreaterThanOrEqual(2);
    expect(cutLines[0]?.y_mm).toBeGreaterThanOrEqual(2);
    expect(cutLines[1]?.shape).toBe("star");

    // Clear all cut lines
    fireEvent.click(screen.getByTestId("unified-page-cut-lines-clear"));
    expect(vcStore.getState().document.canvas.cut_lines ?? []).toHaveLength(0);
  });

  it("hides 7-shape manual cut lines in monochrome/bicolor modes and supports select/edit/single-delete in full-color (F6-1)", () => {
    const monoStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", widthMm: 60, heightMm: 24 }),
    );
    const { unmount } = render(<UnifiedPageInspector store={monoStore} />);
    expect(screen.queryByTestId("unified-page-cutline-add-star")).toBeNull();
    unmount();

    const bicolorStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red", widthMm: 80, heightMm: 62 }),
    );
    const bi = render(<UnifiedPageInspector store={bicolorStore} />);
    expect(screen.queryByTestId("unified-page-cutline-add-star")).toBeNull();
    bi.unmount();

    const fcStore = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color", widthMm: 85, heightMm: 50 }),
    );
    render(<UnifiedPageInspector store={fcStore} />);
    const cutSection = screen.getByTestId("unified-page-cut-lines");
    fireEvent.click(cutSection.querySelector("button[aria-expanded]") as HTMLElement);
    fireEvent.click(screen.getByTestId("unified-page-cutline-add-rounded_rectangle"));
    fireEvent.click(screen.getByTestId("unified-page-cutline-add-line"));

    const added = fcStore.getState().document.canvas.cut_lines ?? [];
    expect(added).toHaveLength(2);
    const firstId = added[0]?.id ?? "";
    const secondId = added[1]?.id ?? "";
    expect(firstId).not.toBe("");
    expect(secondId).not.toBe("");
    expect(fcStore.getState().selectedCutLineId).toBe(secondId);

    // Select first (rounded_rectangle) and inspect corner radius control
    fireEvent.click(screen.getByTestId(`unified-page-cutline-item-${firstId}`));
    expect(fcStore.getState().selectedCutLineId).toBe(firstId);
    expect(screen.getByTestId("unified-page-cutline-corner")).not.toBeNull();

    // Edit X coordinate through inspector
    const xInput = screen.getByTestId("unified-page-cutline-x") as HTMLInputElement;
    fireEvent.change(xInput, { target: { value: "12" } });
    fireEvent.blur(xInput);
    expect(fcStore.getState().document.canvas.cut_lines?.[0]?.x_mm).toBe(12);

    // Single-item delete removes only the targeted cut line
    fireEvent.click(screen.getByTestId(`unified-page-cutline-delete-${firstId}`));
    expect(fcStore.getState().document.canvas.cut_lines?.map((c) => c.id)).toEqual([secondId]);
  });

  it("exposes crop and filter controls for full-color photo background in PageBackgroundFrameSection (P-19)", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    doc.background = {
      kind: "image",
      asset_id: "c".repeat(64),
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: createDefaultImageFilter(),
      opacity: 1,
    };
    const store = createUnifiedEditorStore(doc);
    render(<UnifiedPageInspector store={store} />);

    // Filter presets & sliders
    fireEvent.click(screen.getByTestId("unified-page-bg-filter-warm_red"));
    let bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter.preset : null).toBe("warm_red");

    fireEvent.change(screen.getByTestId("unified-page-bg-brightness"), { target: { value: "20" } });
    fireEvent.change(screen.getByTestId("unified-page-bg-contrast"), { target: { value: "10" } });
    fireEvent.change(screen.getByTestId("unified-page-bg-saturation"), {
      target: { value: "-30" },
    });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter : null).toEqual({
      preset: "warm_red",
      brightness: 20,
      contrast: 10,
      saturation: -30,
    });

    fireEvent.click(screen.getByTestId("unified-page-bg-reset-filter"));
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.filter : null).toEqual(createDefaultImageFilter());

    // Crop controls
    fireEvent.change(screen.getByTestId("unified-page-bg-crop-zoom"), { target: { value: "200" } });
    fireEvent.change(screen.getByTestId("unified-page-bg-crop-x"), { target: { value: "-100" } });
    fireEvent.change(screen.getByTestId("unified-page-bg-crop-y"), { target: { value: "100" } });
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.crop_rect : null).toEqual({ x: 0, y: 0.5, w: 0.5, h: 0.5 });

    fireEvent.click(screen.getByTestId("unified-page-bg-reset-crop"));
    bg = store.getState().document.background;
    expect(bg.kind === "image" ? bg.crop_rect : null).toEqual(createDefaultCropRect());
  });

  it("B-3: hides DPI selector when bound to a device and keeps it editable when unbound", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome", dpi: 300 }),
    );
    const { rerender } = render(
      <UnifiedPageInspector store={store} deviceContext={{ onOpenSupplyPicker: vi.fn() }} />,
    );

    // Unbound (only picker callback, no device bound): DPI selector is shown and editable
    const dpiSelect = screen.getByTestId("unified-page-dpi") as HTMLSelectElement;
    expect(dpiSelect.value).toBe("300");
    fireEvent.change(dpiSelect, { target: { value: "360" } });
    expect(store.getState().document.canvas.dpi).toBe(360);

    // Bound to a device: DPI selector is hidden (follows device)
    rerender(
      <UnifiedPageInspector
        store={store}
        deviceContext={{
          deviceName: "Brother PT-P950NW",
          adapter: "brother_raster",
          onOpenSupplyPicker: vi.fn(),
        }}
      />,
    );
    expect(screen.queryByTestId("unified-page-dpi")).toBeNull();
  });

  it("B-4: labels device picker button '切换设备' and matches locked cross-axis hint to orientation", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 22.58,
        dpi: 360,
        orientation: "landscape",
      }),
    );
    const caps = {
      adapter: "brother_raster",
      native: true,
      loaded_media: { kind: "tape", width_mm: 24 },
      fields: { margin_mm: { supported: true, min: 1, max: 30 } },
    };
    const profile = {
      id: "standard",
      feed_dpi: 360,
      head_dpi: 360,
      printable_height_points: 320,
      min_length_dots: 64,
      max_length_dots: 14000,
      tape_width_mm: 24,
      media_shape: "continuous",
    };

    render(
      <UnifiedPageInspector
        store={store}
        deviceContext={{
          deviceName: "Brother PT-P950NW",
          adapter: "brother_raster",
          capabilities: caps as never,
          profile: profile as never,
          loadedWidthMm: 24,
          onOpenSupplyPicker: vi.fn(),
        }}
      />,
    );

    expect(screen.getByTestId("unified-page-choose-supply").textContent).toBe("切换设备");
    // Landscape locks height -> hint says "高度随耗材固定"
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(false);
    expect(screen.getByTestId("unified-page-fixed-cross-hint").textContent).toBe("高度随耗材固定");

    // Portrait locks width -> hint says "宽度随耗材固定"
    fireEvent.click(screen.getByTestId("unified-page-orient-portrait"));
    expect((screen.getByTestId("unified-page-width") as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByTestId("unified-page-height") as HTMLInputElement).disabled).toBe(false);
    expect(screen.getByTestId("unified-page-fixed-cross-hint").textContent).toBe("宽度随耗材固定");

    // M1: "常用尺寸" is completely gone, replaced by unified "耗材" selector
    expect(screen.getByTestId("unified-inspector-page").textContent).not.toContain("常用尺寸");
    expect(screen.getByTestId("unified-page-media-select")).toBeTruthy();
  });
});
