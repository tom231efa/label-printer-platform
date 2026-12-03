// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { LayoutWizardDialog } from "./LayoutWizardDialog.tsx";

afterEach(cleanup);

function assertOnlyToggleSwitches(container: HTMLElement): void {
  expect(container.querySelectorAll('input[type="checkbox"]')).toHaveLength(0);
  const switches = container.querySelectorAll<HTMLButtonElement>('button[role="switch"]');
  for (const sw of switches) {
    const labelEl = sw.closest("label");
    expect(labelEl).not.toBeNull();
    const labelText = labelEl?.querySelector("span");
    expect(labelText).not.toBeNull();
    // Label text appears before the switch track in DOM order (name left, switch right).
    if (labelText) {
      expect(labelText.compareDocumentPosition(sw) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    }
  }
}

describe("LayoutWizardDialog", () => {
  it("renders all 30 styles with SVG artwork and switches categories", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const { container } = render(<LayoutWizardDialog open store={store} onClose={vi.fn()} />);

    const cards = container.querySelectorAll("[data-style-id]");
    expect(cards).toHaveLength(30);
    expect(container.querySelectorAll("[data-style-id] svg").length).toBeGreaterThanOrEqual(30);

    fireEvent.click(screen.getByTestId("layout-tab-cable"));
    expect(container.querySelectorAll("[data-style-id]")).toHaveLength(6);

    fireEvent.click(screen.getByTestId("layout-tab-electrical"));
    expect(container.querySelectorAll("[data-style-id]")).toHaveLength(6);

    fireEvent.click(screen.getByTestId("layout-tab-special"));
    expect(container.querySelectorAll("[data-style-id]")).toHaveLength(8);
  });

  it("opens directly to the requested ribbon category and selects the matching style", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    render(
      <LayoutWizardDialog open store={store} initialCategory="cable_wrap" onClose={vi.fn()} />,
    );

    expect(screen.getByTestId("layout-tab-cable").getAttribute("aria-selected")).toBe("true");
    expect(screen.getByTestId("layout-card-cable_wrap").getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByTestId("layout-param-wrap-preset")).toBeTruthy();
  });

  it("uses ToggleSwitch for vendor filter and all layout parameter toggles", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const { container, rerender } = render(
      <LayoutWizardDialog open store={store} adapter="brother_raster" onClose={vi.fn()} />,
    );

    const vendorToggle = screen.getByTestId("layout-show-all-vendors");
    expect(vendorToggle.getAttribute("role")).toBe("switch");
    const brotherOnlyCount = container.querySelectorAll("[data-style-id]").length;
    expect(brotherOnlyCount).toBeLessThan(22);
    assertOnlyToggleSwitches(container);

    // Toggling other-vendor styles still hides styles impossible on brother_raster (die-cut / QL / Epson shapes)
    fireEvent.click(vendorToggle);
    expect(container.querySelectorAll("[data-style-id]").length).toBeGreaterThan(brotherOnlyCount);
    expect(container.querySelectorAll("[data-style-id]").length).toBeLessThan(30);
    expect(screen.queryByTestId("layout-card-round_label")).toBeNull();
    expect(screen.queryByTestId("layout-card-wristband")).toBeNull();

    // Without a bound device, all 30 styles are available and every parameter toggle uses ToggleSwitch
    rerender(<LayoutWizardDialog open store={store} onClose={vi.fn()} />);
    expect(container.querySelectorAll("[data-style-id]")).toHaveLength(30);

    for (const styleId of [
      "asset",
      "patch_panel",
      "cable_wrap",
      "self_laminating",
      "heat_shrink",
      "round_label",
      "wristband",
      "price_tag",
      "self_expiring",
      "folder_index",
    ]) {
      fireEvent.click(screen.getByTestId(`layout-card-${styleId}`));
      assertOnlyToggleSwitches(container);
    }
  });

  it("dims incompatible styles when loaded media does not match and applies a configured layout", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const onClose = vi.fn();
    const onApplied = vi.fn();

    render(
      <LayoutWizardDialog
        open
        store={store}
        mediaContext={{
          adapter: "brother_raster",
          widthMm: 18,
          lengthMm: null,
          mediaKind: "tape",
          mediaType: 0x01,
        }}
        onClose={onClose}
        onApplied={onApplied}
      />,
    );

    const flagCard = screen.getByTestId("layout-card-diecut_flag");
    expect(flagCard.getAttribute("aria-disabled")).toBe("true");

    fireEvent.click(screen.getByTestId("layout-card-cable_flag"));
    fireEvent.change(screen.getByTestId("layout-param-text"), { target: { value: "ETH-01" } });
    fireEvent.change(screen.getByTestId("layout-param-flag-layout"), { target: { value: "ab" } });
    fireEvent.change(screen.getByTestId("layout-param-flag-text-b"), {
      target: { value: "ETH-02" },
    });

    fireEvent.click(screen.getByTestId("layout-wizard-apply"));

    expect(onApplied).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(store.getState().document.canvas.type_id).toBe("cable_flag");
    expect(store.getState().document.color_mode).toBe("bicolor_black_red");
    expect(store.getState().document.guide_regions.some((r) => r.name === "中间绕线区")).toBe(true);
  });

  it("renders FLe pre-cut flag parameters without wire length inputs and generates exact 44.87x17.92 horizontal-fold document", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onClose = vi.fn();
    const onApplied = vi.fn();

    render(
      <LayoutWizardDialog
        open
        store={store}
        mediaContext={{
          adapter: "brother_raster",
          widthMm: 21,
          lengthMm: 45,
          mediaKind: "flag",
          mediaType: 0x13,
        }}
        marginContext={{
          profile: {
            id: "standard",
            feed_dpi: 360,
            head_dpi: 360,
            printable_height_points: 254,
            min_length_dots: 496,
            max_length_dots: 496,
            margin_dots: 70,
            min_margin_dots: 70,
            max_margin_dots: 70,
            actual_margin_mm: 4.94,
            tape_width_mm: 21,
            label_length_mm: 45,
          },
          capabilities: {
            adapter: "brother_raster",
            loaded_media: {
              width_mm: 21,
              length_mm: 45,
              media_type: 0x13,
              media_kind: "flag",
            },
          },
        }}
        onClose={onClose}
        onApplied={onApplied}
      />,
    );

    const diecutCard = screen.getByTestId("layout-card-diecut_flag");
    expect(diecutCard.getAttribute("aria-disabled")).toBeNull();
    expect(screen.getByTestId("layout-card-cable_flag").getAttribute("aria-disabled")).toBe("true");

    fireEvent.click(diecutCard);
    expect(screen.getByTestId("layout-params-diecut-flag")).toBeTruthy();
    expect(screen.queryByTestId("layout-param-flag-preset")).toBeNull();
    expect(screen.queryByTestId("layout-param-flag-length")).toBeNull();
    expect(screen.queryByTestId("layout-param-flag-wrap")).toBeNull();

    fireEvent.change(screen.getByTestId("layout-param-text"), { target: { value: "SW1-P01" } });
    fireEvent.change(screen.getByTestId("layout-param-flag-layout"), {
      target: { value: "ab_invert" },
    });
    fireEvent.change(screen.getByTestId("layout-param-flag-text-b"), {
      target: { value: "SW2-P08" },
    });
    fireEvent.click(screen.getByTestId("layout-wizard-apply"));

    expect(onApplied).toHaveBeenCalledTimes(1);
    const doc = store.getState().document;
    expect(doc.canvas.type_id).toBe("diecut_flag");
    expect(doc.canvas.width_mm).toBeCloseTo(44.87, 1);
    expect(doc.canvas.height_mm).toBeCloseTo(17.92, 1);
    expect(doc.canvas.margins_mm.left).toBeCloseTo(4.94, 1);
    expect(doc.canvas.margins_mm.right).toBeCloseTo(4.94, 1);
    expect(doc.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);
    expect(doc.guide_regions.some((r) => r.name === "非打印绕线尾")).toBe(true);
    const texts = doc.objects.filter((o) => o.type === "text");
    expect(texts).toHaveLength(2);
    expect(texts[0]?.type === "text" && texts[0].content).toBe("SW1-P01");
    expect(texts[1]?.type === "text" && texts[1].content).toBe("SW2-P08");
    expect(texts[1]?.rotation_deg).toBe(180);
  });

  it("refines QL2 special shapes from marginContext and applies wristband and folded price_tag layouts (S-17)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onClose = vi.fn();
    const onApplied = vi.fn();

    render(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_ql2"
        mediaContext={{
          adapter: "brother_ql2",
          widthMm: 57,
          lengthMm: 26,
          mediaKind: "die_cut",
          mediaType: 0x0b,
        }}
        marginContext={{
          profile: {
            id: "standard",
            feed_dpi: 300,
            head_dpi: 300,
            printable_height_points: 637,
            min_length_dots: 238,
            max_length_dots: 238,
            media_shape: "price_tag",
            tape_width_mm: 57,
            label_length_mm: 26,
          },
          capabilities: {
            adapter: "brother_ql2",
            native: true,
            loaded_media: {
              kind: "die_cut",
              shape: "price_tag",
              width_mm: 57,
              length_mm: 26,
              media_type: 0x0b,
            },
          },
        }}
        onClose={onClose}
        onApplied={onApplied}
      />,
    );

    fireEvent.click(screen.getByTestId("layout-tab-special"));
    expect(screen.getByTestId("layout-card-price_tag").getAttribute("aria-disabled")).toBeNull();
    expect(screen.getByTestId("layout-card-wristband").getAttribute("aria-disabled")).toBe("true");

    fireEvent.click(screen.getByTestId("layout-card-price_tag"));
    fireEvent.change(screen.getByTestId("layout-param-text"), { target: { value: "精品茶具" } });
    fireEvent.change(screen.getByTestId("layout-param-special-subtitle"), {
      target: { value: "¥168.00" },
    });
    fireEvent.click(screen.getByTestId("layout-wizard-apply"));

    expect(onApplied).toHaveBeenCalledTimes(1);
    const doc = store.getState().document;
    expect(doc.canvas.type_id).toBe("price_tag");
    expect(doc.canvas.orientation).toBe("portrait");
    expect(doc.canvas.width_mm).toBeCloseTo(53.93, 1);
    expect(doc.canvas.height_mm).toBeCloseTo(20.15, 1);
    expect(doc.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);
  });

  it("V-11: moves focus into LayoutWizardDialog on open, traps Tab, and returns focus to trigger on Esc", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const trigger = document.createElement("button");
    trigger.textContent = "open-layout";
    document.body.appendChild(trigger);
    trigger.focus();

    const onClose = vi.fn();
    const { rerender } = render(
      <LayoutWizardDialog open store={store} returnFocusTo={trigger} onClose={onClose} />,
    );
    const dialog = screen.getByTestId("layout-wizard-dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    const applyBtn = screen.getByTestId("layout-wizard-apply");
    applyBtn.focus();
    fireEvent.keyDown(window, { key: "Tab" });
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(
      <LayoutWizardDialog open={false} store={store} returnFocusTo={trigger} onClose={onClose} />,
    );
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });

  it("P-14: displays size preview and layout length parameters in active unit (in)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<LayoutWizardDialog open store={store} unit="in" onClose={vi.fn()} />);

    const sizeTag = screen.getByTestId("layout-style-size");
    expect(sizeTag.textContent).toContain("in");
    expect(sizeTag.textContent).not.toContain("mm");

    // Select patch panel layout and verify pitch input shows "in" and commits mm accurately
    fireEvent.click(screen.getByTestId("layout-tab-electrical"));
    fireEvent.click(screen.getByTestId("layout-card-patch_panel"));
    const pitchInput = screen.getByTestId("layout-param-panel-pitch") as HTMLInputElement;
    expect(pitchInput.parentElement?.textContent).toContain("in");
    expect(pitchInput.parentElement?.textContent).not.toContain("mm");
    expect(Number(pitchInput.value)).toBeCloseTo(12 / 25.4, 2);
    expect((pitchInput.value.split(".")[1] ?? "").length).toBeLessThanOrEqual(3);

    // Check cable wrap diameter shows "in" too
    fireEvent.click(screen.getByTestId("layout-tab-cable"));
    fireEvent.click(screen.getByTestId("layout-card-cable_wrap"));
    const diameterInput = screen.getByTestId("layout-param-wrap-diameter") as HTMLInputElement;
    expect(diameterInput.parentElement?.textContent).toContain("in");
    expect(diameterInput.parentElement?.textContent).not.toContain("mm");
  });

  it("SS-F5: prioritizes matching specialty layouts first in the gallery and default selection", () => {
    const cases = [
      {
        name: "cd_dvd 58dia",
        adapter: "brother_ql",
        mediaContext: {
          adapter: "brother_ql",
          widthMm: 58.3,
          lengthMm: 58.3,
          mediaKind: "cd_dvd",
          mediaType: 0x0b,
          mediaShape: "round",
          centerHoleNoPrintMm: 22,
          mediaCode: "58dia",
        },
        expectedFirstId: "cd_dvd_label",
      },
      {
        name: "wristband",
        adapter: "brother_ql2",
        mediaContext: {
          adapter: "brother_ql2",
          widthMm: 25.4,
          lengthMm: 254,
          mediaKind: "wristband",
          mediaType: 0x4b,
          mediaShape: "wristband",
          mediaCode: "25x254wristband",
        },
        expectedFirstId: "wristband",
      },
      {
        name: "price_tag",
        adapter: "brother_ql2",
        mediaContext: {
          adapter: "brother_ql2",
          widthMm: 57,
          lengthMm: 26,
          mediaKind: "price_tag",
          mediaType: 0x4b,
          mediaShape: "price_tag",
          mediaCode: "57x26pricetag",
        },
        expectedFirstId: "price_tag",
      },
      {
        name: "folder",
        adapter: "epson_labelworks",
        mediaContext: {
          adapter: "epson_labelworks",
          widthMm: 24,
          lengthMm: null,
          mediaKind: "folder",
          mediaType: 17,
          mediaShape: "folder",
        },
        expectedFirstId: "folder_index",
      },
    ] as const;

    for (const c of cases) {
      cleanup();
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({ colorMode: "monochrome" }),
      );
      const { container } = render(
        <LayoutWizardDialog
          open
          store={store}
          adapter={c.adapter}
          mediaContext={c.mediaContext}
          onClose={vi.fn()}
        />,
      );
      const cards = Array.from(container.querySelectorAll<HTMLButtonElement>("[data-style-id]"));
      expect(cards[0]?.dataset.styleId, `${c.name} first card`).toBe(c.expectedFirstId);
      expect(cards[0]?.getAttribute("aria-disabled"), `${c.name} enabled`).toBeNull();
      expect(cards[0]?.getAttribute("aria-pressed"), `${c.name} default selected`).toBe("true");
    }

    // Ordinary continuous tape keeps the original order ("general" remains first).
    cleanup();
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const { container } = render(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_raster"
        mediaContext={{
          adapter: "brother_raster",
          widthMm: 24,
          lengthMm: null,
          mediaKind: "tape",
          mediaType: 0x01,
        }}
        onClose={vi.fn()}
      />,
    );
    const tapeCards = Array.from(container.querySelectorAll<HTMLButtonElement>("[data-style-id]"));
    expect(tapeCards[0]?.dataset.styleId).toBe("general");
  });

  it("SS-F5: aligns round, folder, and glasses preset dropdowns with backend supply catalog", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<LayoutWizardDialog open store={store} onClose={vi.fn()} />);

    fireEvent.click(screen.getByTestId("layout-tab-special"));

    // Round presets: only 12dia, 24dia, epson_25 (no holeless 58dia)
    fireEvent.click(screen.getByTestId("layout-card-round_label"));
    const roundSelect = screen.getByTestId("layout-param-round-preset") as HTMLSelectElement;
    expect(Array.from(roundSelect.options).map((o) => o.value)).toEqual([
      "12dia",
      "24dia",
      "epson_25",
    ]);

    // Folder widths: only 18, 24, 36 mm (no nonexistent 12 mm)
    fireEvent.click(screen.getByTestId("layout-card-folder_index"));
    const folderSelect = screen.getByTestId("layout-param-folder-width") as HTMLSelectElement;
    expect(Array.from(folderSelect.options).map((o) => Number(o.value))).toEqual([18, 24, 36]);

    // Glasses presets: 30x18glasses, 35x21glasses, with back-panel invert switch
    fireEvent.click(screen.getByTestId("layout-card-glasses_tag"));
    const glassesSelect = screen.getByTestId("layout-param-glasses-preset") as HTMLSelectElement;
    expect(Array.from(glassesSelect.options).map((o) => o.value)).toEqual([
      "30x18glasses",
      "35x21glasses",
    ]);
    expect(screen.getByTestId("layout-param-special-invert")).toBeTruthy();

    // Dynamic preview size updates when switching presets offline
    expect(screen.getByTestId("layout-style-size").textContent).toBe("32 × 15.2 mm");
    fireEvent.change(glassesSelect, { target: { value: "30x18glasses" } });
    expect(screen.getByTestId("layout-style-size").textContent).toBe("27 × 12.1 mm");
  });

  it("SS-F5: shows live device geometry in size preview and locks preset selector when matched device is loaded", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_ql2"
        mediaContext={{
          adapter: "brother_ql2",
          widthMm: 30,
          lengthMm: 18,
          mediaKind: "glasses",
          mediaType: 0x4b,
          mediaShape: "glasses",
          mediaCode: "30x18glasses",
        }}
        marginContext={{
          profile: {
            id: "standard",
            feed_dpi: 300,
            head_dpi: 300,
            printable_height_points: 319,
            min_length_dots: 143,
            max_length_dots: 143,
            margin_dots: 0,
            min_margin_dots: 0,
            max_margin_dots: 0,
            tape_width_mm: 30,
            label_length_mm: 18,
            media_code: "30x18glasses",
            media_shape: "glasses",
          },
          deviceLabelShape: {
            kind: "glasses",
            corner_radius_mm: 1.2,
            folds: [
              {
                position_axis: "feed",
                position_ratio: 0.5,
                style: "fold",
                invert_back_panel: true,
              },
            ],
          },
          capabilities: {
            adapter: "brother_ql2",
            native: true,
            loaded_media: {
              kind: "glasses",
              shape: "glasses",
              width_mm: 30,
              length_mm: 18,
              media_type: 0x4b,
            },
          },
        }}
        onClose={vi.fn()}
      />,
    );

    const glassesSelect = screen.getByTestId("layout-param-glasses-preset") as HTMLSelectElement;
    expect(glassesSelect.value).toBe("30x18glasses");
    expect(glassesSelect.disabled).toBe(true);
    expect(screen.getByTestId("layout-special-device-locked")).toBeTruthy();
    expect(screen.getByTestId("layout-style-size").textContent).toBe("27 × 12.1 mm");
  });

  it("B-2: hides impossible styles for QL/VC-500W/FBPL and keeps swap-media reason only for device-supported styles", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );

    // 1. Brother QL-820NWB loaded with 62 mm continuous DK roll
    const { rerender } = render(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_ql"
        mediaContext={{
          adapter: "brother_ql",
          widthMm: 62,
          lengthMm: null,
          mediaKind: "tape",
          mediaType: 0x0a,
        }}
        marginContext={{
          capabilities: {
            adapter: "brother_ql",
            native: true,
            loaded_media: { kind: "continuous", width_mm: 62, media_type: 0x0a },
            fields: {
              media_code: {
                supported: true,
                values: [
                  { code: "62", kind: "continuous", shape: "continuous", width_mm: 62 },
                  { code: "29x90", kind: "die_cut", shape: "rectangular", width_mm: 29 },
                  { code: "24dia", kind: "die_cut", shape: "round", width_mm: 24 },
                  {
                    code: "58dia",
                    kind: "die_cut",
                    shape: "round",
                    width_mm: 58.3,
                    center_hole_no_print_mm: 22,
                  },
                ],
              },
            },
          },
        }}
        onClose={vi.fn()}
      />,
    );

    // Impossible styles for QL must be hidden, NOT dimmed as incompatible
    expect(screen.queryByTestId("layout-card-heat_shrink")).toBeNull();
    expect(screen.queryByTestId("layout-card-pvc_tube")).toBeNull();
    expect(screen.queryByTestId("layout-card-diecut_flag")).toBeNull();
    expect(screen.queryByTestId("layout-card-oval_label")).toBeNull();
    expect(screen.queryByTestId("layout-card-wristband")).toBeNull();
    expect(screen.queryByTestId("layout-card-price_tag")).toBeNull();
    expect(screen.queryByTestId("layout-card-glasses_tag")).toBeNull();
    expect(screen.queryByTestId("layout-card-self_expiring")).toBeNull();

    // QL-supported styles that need a different loaded supply stay visible with short reason
    const roundCard = screen.getByTestId("layout-card-round_label");
    expect(roundCard.getAttribute("aria-disabled")).toBe("true");
    expect(screen.getByTestId("layout-card-reason-round_label").textContent).toContain("圆形");
    expect(screen.getByTestId("layout-card-cd_dvd_label").getAttribute("aria-disabled")).toBe(
      "true",
    );

    // 2. VC-500W hides all die-cut / tube / special-shape styles and the empty special tab
    rerender(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_vc500w"
        mediaContext={{
          adapter: "brother_vc500w",
          widthMm: 50,
          lengthMm: null,
          mediaKind: "tape",
          mediaType: null,
        }}
        onClose={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("layout-card-heat_shrink")).toBeNull();
    expect(screen.queryByTestId("layout-card-die_cut")).toBeNull();
    expect(screen.queryByTestId("layout-card-round_label")).toBeNull();
    expect(screen.queryByTestId("layout-tab-special")).toBeNull();

    // 3. PT-P950NW with 24 mm tape opened via initialCategory="heat_shrink" keeps heat_shrink selected instead of hijacking to cable_wrap
    rerender(
      <LayoutWizardDialog
        open
        store={store}
        initialCategory="heat_shrink"
        adapter="brother_raster"
        mediaContext={{
          adapter: "brother_raster",
          widthMm: 24,
          lengthMm: null,
          mediaKind: "tape",
          mediaType: 1,
        }}
        marginContext={{
          capabilities: {
            adapter: "brother_raster",
            native: true,
            loaded_media: { kind: "tape", width_mm: 24, media_type: 1 },
            fields: {
              expected_media_type: {
                supported: true,
                values: [
                  { value: 1, label: "覆膜带" },
                  { value: 0x11, label: "热缩管 2:1" },
                ],
              },
            },
          },
        }}
        onClose={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("layout-card-pvc_tube")).toBeNull();
    expect(screen.getByTestId("layout-card-heat_shrink")).toBeTruthy();
    expect(screen.getByTestId("layout-card-cable_wrap").getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByTestId("layout-card-reason-heat_shrink").textContent).toBe("仅适用热缩管");

    // 4. FBPL loaded with gap die-cut hides impossible styles and marks continuous cable_wrap with concise swap reason
    rerender(
      <LayoutWizardDialog
        open
        store={store}
        adapter="brother_fbpl"
        mediaContext={{
          adapter: "brother_fbpl",
          widthMm: 100,
          lengthMm: 60,
          mediaKind: "die_cut",
          mediaShape: "rectangular",
          mediaType: null,
        }}
        marginContext={{
          capabilities: {
            adapter: "brother_fbpl",
            native: true,
            fields: {
              media_sense: { supported: true, values: ["continuous", "gap", "black_mark"] },
              label_width_mm: { supported: true, min: 15, max: 104 },
            },
          },
        }}
        onClose={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("layout-card-heat_shrink")).toBeNull();
    expect(screen.queryByTestId("layout-card-round_label")).toBeNull();
    expect(screen.getByTestId("layout-card-die_cut").getAttribute("aria-disabled")).not.toBe(
      "true",
    );
    expect(screen.getByTestId("layout-card-cable_wrap").getAttribute("aria-disabled")).toBe("true");
    expect(screen.getByTestId("layout-card-reason-cable_wrap").textContent).toBe("需换连续耗材");
  });
});
