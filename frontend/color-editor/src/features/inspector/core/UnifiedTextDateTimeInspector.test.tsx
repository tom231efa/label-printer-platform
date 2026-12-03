// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  createDefaultUnifiedDocument,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { createUnifiedEditorStore, getUnifiedBuiltinFontOptions } from "../../../store/index.ts";
import { UnifiedDateTimeInspector, UnifiedTextInspector } from "./index.ts";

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

describe("UnifiedTextInspector", () => {
  it("supports monochrome 9 effects, invert, mm/pt toggle, field insertion, and hides color_deco/opacity", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const res = store.getState().createAndAddObject("text", { content: "Port ", font_size_mm: 4 });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { container, rerender } = render(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        dataFields={["编号", "区域"]}
      />,
    );

    // Monochrome restrictions
    expect(screen.queryByTestId("unified-text-color")).toBeNull();
    expect(screen.queryByTestId("unified-text-color-deco")).toBeNull();
    expect(screen.queryByTestId("unified-opacity")).toBeNull();
    expect(screen.getByTestId("unified-text-mono-effect")).toBeTruthy();

    // Insert {{编号}} placeholder
    fireEvent.change(screen.getByTestId("unified-text-field-select"), {
      target: { value: "编号" },
    });
    fireEvent.click(screen.getByTestId("unified-text-field-insert-btn"));
    expect(getText().content).toContain("{{编号}}");

    // Toggle mm -> pt and update font size in pt
    fireEvent.click(screen.getByTestId("unified-text-size-unit"));
    const sizeInput = screen.getByTestId("unified-text-font-size") as HTMLInputElement;
    expect(Number(sizeInput.value)).toBeCloseTo((4 * 72) / 25.4, 0);
    fireEvent.focus(sizeInput);
    fireEvent.change(sizeInput, { target: { value: "18" } });
    fireEvent.blur(sizeInput);
    expect(getText().font_size_mm).toBeCloseTo((18 * 25.4) / 72, 2);

    // Select monochrome outline effect -> outline width input appears
    fireEvent.change(screen.getByTestId("unified-text-mono-effect"), {
      target: { value: "outline" },
    });
    expect(getText().mono_effect).toBe("outline");
    rerender(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        dataFields={["编号", "区域"]}
      />,
    );
    expect(screen.getByTestId("unified-text-outline-width")).toBeTruthy();

    // Double underline disables single underline
    fireEvent.click(screen.getByTestId("unified-text-underline"));
    expect(getText().underline).toBe(true);
    rerender(
      <UnifiedTextInspector
        store={store}
        object={getText()}
        colorMode="monochrome"
        dataFields={["编号", "区域"]}
      />,
    );
    fireEvent.click(screen.getByTestId("unified-text-double-underline"));
    expect(getText().double_underline).toBe(true);
    expect(getText().underline).toBe(false);

    // Invert text switches to white text on black solid bg
    fireEvent.click(screen.getByTestId("unified-text-invert"));
    expect(getText().invert_text).toBe(true);
    expect(getText().color).toBe("#FFFFFF");
    expect(getText().background_fill).toBe("solid");
    expect(getText().background_color).toBe("#000000");

    // Expand arc section and enable arc text
    const arcToggle = screen.getByTestId("unified-text-arc").querySelector("button[aria-expanded]");
    fireEvent.click(arcToggle as HTMLElement);
    fireEvent.click(screen.getByTestId("unified-text-arc-toggle"));
    expect(getText().text_path).toBe("arc");

    assertSwitchCompliance(container);
  });

  it("restricts bicolor text to B/R/W and outline-only deco, and unlocks shadow+opacity in full_color", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const res = store.getState().createAndAddObject("text", { content: "Alert" });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector store={store} object={getText()} colorMode="bicolor_black_red" />,
    );

    expect(screen.queryByTestId("unified-text-mono-effect")).toBeNull();
    expect(screen.queryByTestId("unified-opacity")).toBeNull();
    expect(screen.getByTestId("unified-text-deco-none")).toBeTruthy();
    expect(screen.getByTestId("unified-text-deco-outline")).toBeTruthy();
    expect(screen.queryByTestId("unified-text-deco-shadow")).toBeNull();
    expect(screen.queryByTestId("unified-text-deco-shadow_outline")).toBeNull();

    const swatches = [
      ...screen.getByTestId("unified-text-color").querySelectorAll("button[data-swatch]"),
    ].map((el) => el.getAttribute("data-swatch"));
    expect(swatches).toEqual([BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE]);
    fireEvent.click(
      screen
        .getByTestId("unified-text-color")
        .querySelector(`button[data-swatch="${BICOLOR_RED}"]`) as HTMLElement,
    );
    expect(getText().color).toBe(BICOLOR_RED);

    // Full color mode unlocks shadow & opacity
    store.getState().requestColorModeChange("full_color");
    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="full_color" />);
    expect(screen.getByTestId("unified-text-deco-shadow")).toBeTruthy();
    expect(screen.getByTestId("unified-text-deco-shadow_outline")).toBeTruthy();
    expect(screen.getByTestId("unified-opacity")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-text-deco-shadow_outline"));
    expect(getText().color_deco.style).toBe("shadow_outline");
  });

  it("uses the shared unified font list and supports custom font family input (P-12)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const res = store.getState().createAndAddObject("text", { content: "字体测试" });
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const getText = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;

    const { rerender } = render(
      <UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />,
    );

    const fontSelect = screen.getByTestId("unified-text-font") as HTMLSelectElement;
    const optionValues = Array.from(fontSelect.options).map((o) => o.value);
    const sharedFamilies = getUnifiedBuiltinFontOptions().map((o) => o.family);
    for (const family of sharedFamilies) {
      expect(optionValues).toContain(family);
    }
    expect(fontSelect.value).toBe("system-ui");

    // Pick custom font sentinel -> inline custom font input appears and applies sanitized name
    fireEvent.change(fontSelect, { target: { value: "__custom_font__" } });
    const customInput = screen.getByTestId("unified-text-font-custom") as HTMLInputElement;
    fireEvent.change(customInput, { target: { value: '  "Custom Label Sans"  ' } });
    fireEvent.click(screen.getByTestId("unified-text-font-custom-apply"));
    expect(getText().font_family).toBe("Custom Label Sans");

    rerender(<UnifiedTextInspector store={store} object={getText()} colorMode="monochrome" />);
    expect((screen.getByTestId("unified-text-font") as HTMLSelectElement).value).toBe(
      "Custom Label Sans",
    );
  });
});

describe("UnifiedDateTimeInspector", () => {
  it("renders live preview, presets, update modes, calendar & field offsets, and mode-aware styling", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }),
    );
    const res = store.getState().createAndAddObject("datetime");
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    const id = res.value.id;
    const refNow = new Date(2026, 11, 1, 9, 30, 0); // 2026-12-01 09:30:00
    const getDt = () =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedDateTimeObject;

    const { container, rerender } = render(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="bicolor_black_red"
        dataFields={["保质期"]}
        previewRow={{ 保质期: "10" }}
        referenceNow={refNow}
      />,
    );

    expect(screen.getByTestId("unified-dt-preview").textContent).toContain("2026-12-01");
    expect(screen.queryByTestId("unified-text-arc")).toBeNull();
    expect(screen.queryByTestId("unified-text-mono-effect")).toBeNull();

    // Switch update mode to manual -> fixed datetime input appears
    fireEvent.change(screen.getByTestId("unified-dt-update-mode"), {
      target: { value: "manual" },
    });
    expect(getDt().dt_update_mode).toBe("manual");
    rerender(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="bicolor_black_red"
        dataFields={["保质期"]}
        previewRow={{ 保质期: "10" }}
        referenceNow={refNow}
      />,
    );
    expect(screen.getByTestId("unified-dt-fixed-value")).toBeTruthy();

    // Expand offsets, add +5 days, bind data field (+10 days -> +15 days -> 2026-12-16)
    const offsetToggle = screen
      .getByTestId("unified-dt-offset-sec")
      .querySelector("button[aria-expanded]");
    fireEvent.click(offsetToggle as HTMLElement);
    const daysInput = screen.getByTestId("unified-dt-offset-days") as HTMLInputElement;
    fireEvent.focus(daysInput);
    fireEvent.change(daysInput, { target: { value: "5" } });
    fireEvent.blur(daysInput);
    fireEvent.change(screen.getByTestId("unified-dt-offset-field"), {
      target: { value: "保质期" },
    });
    rerender(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="bicolor_black_red"
        dataFields={["保质期"]}
        previewRow={{ 保质期: "10" }}
        referenceNow={refNow}
      />,
    );
    expect(screen.getByTestId("unified-dt-preview").textContent).toContain("2026-12-16");

    // Toggle half-width digits off -> full-width digits in preview
    fireEvent.click(screen.getByTestId("unified-dt-half-width"));
    rerender(
      <UnifiedDateTimeInspector
        store={store}
        object={getDt()}
        colorMode="bicolor_black_red"
        dataFields={["保质期"]}
        previewRow={{ 保质期: "10" }}
        referenceNow={refNow}
      />,
    );
    expect(screen.getByTestId("unified-dt-preview").textContent).toContain("２０２６");

    assertSwitchCompliance(container);
  });
});
