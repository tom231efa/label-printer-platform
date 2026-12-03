// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { buildInitialDraftSettings } from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_QL2_NOCUT,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_PT,
  PRINTER_QL_BICOLOR,
  PRINTER_QL2_NOCUT,
  PRINTER_TDRJ,
  PRINTER_VC500W,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintPrinter } from "./unified-print-types.ts";
import { VendorOptionsPanel } from "./VendorOptionsPanel.tsx";

afterEach(cleanup);

function renderVendorPanel(
  printer: UnifiedPrintPrinter,
  capabilities: UnifiedPrintCapabilities,
  onAutoConfigure = vi.fn(),
) {
  const doc = makeDoc(
    capabilities.color_capability === "full_color_rgb24"
      ? "full_color"
      : capabilities.color_capability === "bicolor_black_red"
        ? "bicolor_black_red"
        : "monochrome",
  );
  const settings = buildInitialDraftSettings(printer, capabilities, doc);
  render(
    <VendorOptionsPanel
      doc={doc}
      printer={printer}
      capabilities={capabilities}
      loadingCapabilities={false}
      capabilitiesError={null}
      supplyCatalog={null}
      settings={settings}
      busy={false}
      savingRollKind={false}
      canUndoConfig={false}
      onChange={vi.fn()}
      onAutoConfigure={onAutoConfigure}
      onRetryCapabilities={vi.fn()}
    />,
  );
  return { onAutoConfigure };
}

describe("P1: VendorOptionsPanel auto-config popover across all printer families", () => {
  it("renders visible Chinese items for Epson LW when backend sends string configuration_sources", () => {
    const epsonCaps: UnifiedPrintCapabilities = {
      ...CAPS_EPSON,
      configuration_sources: ["device", "last_used", "current"],
      last_used_settings: null,
    };
    const { onAutoConfigure } = renderVendorPanel(PRINTER_EPSON, epsonCaps);

    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    const menu = screen.getByTestId("auto-config-menu");
    const buttons = Array.from(menu.querySelectorAll("button"));
    expect(buttons.map((b) => b.textContent?.trim())).toEqual([
      "按耗材匹配",
      "上次设置",
      "修正当前设置",
    ]);
    expect(buttons[0]?.disabled).toBe(false);
    expect(buttons[1]?.disabled).toBe(true);
    expect(buttons[1]?.title).toBe("无成功打印记录");
    expect(buttons[2]?.disabled).toBe(false);

    fireEvent.click(buttons[0] as HTMLButtonElement);
    expect(onAutoConfigure).toHaveBeenCalledTimes(1);
    expect(onAutoConfigure).toHaveBeenCalledWith("device");
    expect(screen.queryByTestId("auto-config-menu")).toBeNull();
  });

  it("renders all sources for Brother PT / QL / QL2 / TD-RJ / FBPL / VC with string configuration_sources", () => {
    const familyCases: readonly [
      string,
      UnifiedPrintPrinter,
      UnifiedPrintCapabilities,
      readonly string[],
      readonly string[],
    ][] = [
      [
        "Brother PT P900",
        PRINTER_PT,
        {
          ...CAPS_PT,
          configuration_sources: ["device", "driver_default", "last_used", "current"],
          last_used_settings: { mode: "standard" },
        },
        ["按耗材匹配", "默认设置", "上次设置", "修正当前设置"],
        ["device", "driver_default", "last_used", "current"],
      ],
      [
        "Brother QL",
        PRINTER_QL_BICOLOR,
        {
          ...CAPS_QL_BICOLOR,
          configuration_sources: ["device", "last_used", "current"],
          last_used_settings: { mode: "standard" },
        },
        ["按耗材匹配", "上次设置", "修正当前设置"],
        ["device", "last_used", "current"],
      ],
      [
        "Brother QL2",
        PRINTER_QL2_NOCUT,
        {
          ...CAPS_QL2_NOCUT,
          configuration_sources: ["device", "last_used", "current"],
          last_used_settings: { mode: "standard" },
        },
        ["按耗材匹配", "上次设置", "修正当前设置"],
        ["device", "last_used", "current"],
      ],
      [
        "Brother TD-RJ",
        PRINTER_TDRJ,
        {
          ...CAPS_TDRJ,
          configuration_sources: ["device", "last_used", "current"],
          last_used_settings: { mode: "standard" },
        },
        ["按耗材匹配", "上次设置", "修正当前设置"],
        ["device", "last_used", "current"],
      ],
      [
        "Brother FBPL",
        PRINTER_FBPL,
        {
          ...CAPS_FBPL,
          configuration_sources: ["device", "last_used", "current"],
          last_used_settings: { mode: "standard" },
        },
        ["按耗材匹配", "上次设置", "修正当前设置"],
        ["device", "last_used", "current"],
      ],
      [
        "Brother VC-500W",
        PRINTER_VC500W,
        {
          ...CAPS_VC500W,
          configuration_sources: ["device", "last_used", "current"],
          last_used_settings: { mode: "vivid" },
        },
        ["按耗材匹配", "上次设置", "修正当前设置"],
        ["device", "last_used", "current"],
      ],
    ];

    for (const [familyName, printer, caps, expectedLabels, expectedIds] of familyCases) {
      cleanup();
      const { onAutoConfigure } = renderVendorPanel(printer, caps);
      fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
      const menu = screen.getByTestId("auto-config-menu");
      const buttons = Array.from(menu.querySelectorAll("button"));
      expect(
        buttons.map((b) => b.textContent?.trim()),
        `${familyName} menu labels`,
      ).toEqual(expectedLabels);
      expect(
        buttons.every((b) => !b.disabled),
        `${familyName} all enabled when last_used_settings present`,
      ).toBe(true);
      fireEvent.click(buttons[buttons.length - 1] as HTMLButtonElement);
      expect(onAutoConfigure).toHaveBeenCalledWith(expectedIds[expectedIds.length - 1]);
    }
  });

  it("keeps compatibility with structured object configuration_sources entries", () => {
    const { onAutoConfigure } = renderVendorPanel(PRINTER_PT, CAPS_PT);
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    const menu = screen.getByTestId("auto-config-menu");
    const buttons = Array.from(menu.querySelectorAll("button"));
    expect(buttons.map((b) => b.textContent?.trim())).toEqual([
      "按耗材匹配",
      "默认设置",
      "上次设置",
    ]);
    fireEvent.click(buttons[1] as HTMLButtonElement);
    expect(onAutoConfigure).toHaveBeenCalledWith("driver_default");
  });

  it("hides the auto-config trigger when configuration_sources is empty, missing, or has zero usable entries", () => {
    const emptyCases: readonly UnifiedPrintCapabilities[] = [
      { ...CAPS_EPSON, configuration_sources: undefined },
      { ...CAPS_EPSON, configuration_sources: [] },
      {
        ...CAPS_EPSON,
        configuration_sources: ["last_used"],
        last_used_settings: null,
      },
      {
        ...CAPS_EPSON,
        configuration_sources: [{ id: "last_used", available: false }],
      },
    ];

    for (const caps of emptyCases) {
      cleanup();
      renderVendorPanel(PRINTER_EPSON, caps);
      expect(screen.queryByTestId("auto-config-trigger-btn")).toBeNull();
      expect(screen.queryByTestId("auto-config-menu")).toBeNull();
    }
  });

  it("applies directly without popping a menu when only a single source is usable", () => {
    const singleCaps: UnifiedPrintCapabilities = {
      ...CAPS_EPSON,
      configuration_sources: ["device", "last_used"],
      last_used_settings: null,
    };
    const { onAutoConfigure } = renderVendorPanel(PRINTER_EPSON, singleCaps);

    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    expect(screen.queryByTestId("auto-config-menu")).toBeNull();
    expect(onAutoConfigure).toHaveBeenCalledTimes(1);
    expect(onAutoConfigure).toHaveBeenCalledWith("device");
  });

  it("closes the menu on Escape key and outside pointerdown", () => {
    const epsonCaps: UnifiedPrintCapabilities = {
      ...CAPS_EPSON,
      configuration_sources: ["device", "current"],
    };
    renderVendorPanel(PRINTER_EPSON, epsonCaps);

    const trigger = screen.getByTestId("auto-config-trigger-btn");
    fireEvent.click(trigger);
    expect(screen.getByTestId("auto-config-menu")).toBeTruthy();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("auto-config-menu")).toBeNull();

    fireEvent.click(trigger);
    expect(screen.getByTestId("auto-config-menu")).toBeTruthy();

    fireEvent.pointerDown(document.body);
    expect(screen.queryByTestId("auto-config-menu")).toBeNull();
  });
});
