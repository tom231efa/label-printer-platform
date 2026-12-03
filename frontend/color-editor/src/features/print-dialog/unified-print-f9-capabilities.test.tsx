// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UnifiedBrotherFbplVcFields } from "./UnifiedBrotherFbplVcFields.tsx";
import { UnifiedBrotherQlTdrjFields } from "./UnifiedBrotherQlTdrjFields.tsx";
import { buildInitialDraftSettings } from "./unified-print-settings.ts";
import {
  CAPS_FBPL,
  CAPS_QL_BICOLOR,
  CAPS_QL2_NOCUT,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_QL_BICOLOR,
  PRINTER_QL2_NOCUT,
  PRINTER_TDRJ,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintCapabilities } from "./unified-print-types.ts";
import { VendorOptionsPanel } from "./VendorOptionsPanel.tsx";

afterEach(cleanup);

function optionValues(select: HTMLSelectElement | null): string[] {
  if (!select) return [];
  return Array.from(select.querySelectorAll("option")).map((opt) => opt.value);
}

describe("F9-3 capability-driven Brother TD/RJ, FBPL, and VC-500W controls", () => {
  it("filters TD/RJ media_sense from capabilities, hides single-option selects, and reads numeric bounds", () => {
    const doc = makeDoc("monochrome");

    // 1) All 3 senses + realistic 3000 mm custom length limit from backend capabilities.
    const fullCaps: UnifiedPrintCapabilities = {
      ...CAPS_TDRJ,
      fields: {
        ...CAPS_TDRJ.fields,
        media_sense: { supported: true, values: ["continuous", "gap", "black_mark"] },
        label_width_mm: { supported: true, min: 12, max: 108, step: 0.1 },
        label_length_mm: { supported: true, min: 18.2, max: 3000, step: 0.1 },
        gap_mm: { supported: true, min: 0.5, max: 20, step: 0.2 },
        gap_offset_mm: { supported: true, min: 0, max: 3000, step: 0.5 },
        wait_sec: { supported: true, min: 0, max: 12.5, step: 0.5 },
        cut_every_n: { supported: true, min: 2, max: 255, step: 1 },
      },
    };
    const baseSettings = {
      ...buildInitialDraftSettings(PRINTER_TDRJ, fullCaps, doc),
      media_code: "custom",
      media_sense: "black_mark",
      label_width_mm: 58,
      label_length_mm: 60,
      gap_mm: 3,
      gap_offset_mm: 1,
      cut_mode: "every_n",
      cut_every_n: 3,
    };

    const { container } = render(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={fullCaps}
        settings={baseSettings}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );

    const senseSel = container.querySelector<HTMLSelectElement>("#uprint-tdrj-sense");
    expect(optionValues(senseSel)).toEqual(["continuous", "gap", "black_mark"]);

    const widthInput = container.querySelector<HTMLInputElement>("#uprint-tdrj-w");
    expect(widthInput?.min).toBe("12");
    expect(widthInput?.max).toBe("108");
    expect(widthInput?.step).toBe("0.1");

    const lenInput = container.querySelector<HTMLInputElement>("#uprint-tdrj-l");
    expect(lenInput?.min).toBe("18.2");
    expect(lenInput?.max).toBe("3000");
    expect(lenInput?.step).toBe("0.1");

    const gapInput = container.querySelector<HTMLInputElement>("#uprint-tdrj-gap");
    expect(gapInput?.min).toBe("0.5");
    expect(gapInput?.max).toBe("20");
    expect(gapInput?.step).toBe("0.2");

    const offsetInput = container.querySelector<HTMLInputElement>("#uprint-tdrj-offset");
    expect(offsetInput?.min).toBe("0");
    expect(offsetInput?.max).toBe("3000");
    expect(offsetInput?.step).toBe("0.5");

    const waitInput = container.querySelector<HTMLInputElement>("#uprint-tdrj-wait");
    expect(waitInput?.max).toBe("12.5");
    expect(waitInput?.step).toBe("0.5");

    cleanup();

    // 2) No gap sensor -> only continuous + black_mark rendered.
    const noGapCaps: UnifiedPrintCapabilities = {
      ...fullCaps,
      fields: {
        ...fullCaps.fields,
        media_sense: { supported: true, values: ["continuous", "black_mark"] },
      },
    };
    const r2 = render(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={noGapCaps}
        settings={{ ...baseSettings, media_sense: "continuous" }}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );
    expect(
      optionValues(r2.container.querySelector<HTMLSelectElement>("#uprint-tdrj-sense")),
    ).toEqual(["continuous", "black_mark"]);
    cleanup();

    // 3) Single media_sense (linerless / continuous-only) and single cut_mode -> both hidden.
    const singleCaps: UnifiedPrintCapabilities = {
      ...fullCaps,
      fields: {
        ...fullCaps.fields,
        media_sense: { supported: true, values: ["continuous"] },
        cut_mode: { supported: true, values: ["none"] },
      },
    };
    const r3 = render(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={singleCaps}
        settings={{ ...baseSettings, media_sense: "continuous", cut_mode: "none" }}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );
    expect(r3.container.querySelector("#uprint-tdrj-sense")).toBeNull();
    expect(r3.container.querySelector('[data-testid="tdrj-cut-controls"]')).toBeNull();
  });

  it("hides RFID-disallowed FBPL post_print and media_sense options and falls back to backend defaults", () => {
    const doc = makeDoc("monochrome");
    const rfidCaps: UnifiedPrintCapabilities = {
      ...CAPS_FBPL,
      size_bounds: { min_width_mm: 15, max_width_mm: 108, min_length_mm: 10, max_length_mm: 2000 },
      default_settings: {
        ...CAPS_FBPL.default_settings,
        media_sense: "gap",
        post_print: "tear_off",
        gap_mm: 2.5,
        gap_offset_mm: 0,
      },
      fields: {
        ...CAPS_FBPL.fields,
        label_width_mm: { supported: true, min: 19, max: 112, step: 0.2 },
        label_length_mm: { supported: true, min: 12, max: 2286, step: 0.2 },
        gap_mm: { supported: true, min: 0.1, max: 25.4, step: 0.1 },
        gap_offset_mm: { supported: true, min: 0, max: 2286, step: 0.1 },
        thermal_mode: { supported: true, values: ["direct_thermal"] },
        fbpl_quality: { supported: true, values: ["standard", "optimum"] },
        speed_ips: { supported: true, values: ["4"] },
        post_print: {
          supported: true,
          values: ["tear_on", "tear_off", "peel", "full_cutter", "partial_cutter"],
        },
        rfid_media: {
          supported: true,
          disallowed_media_sense: ["continuous"],
          disallowed_post_print: ["peel", "full_cutter", "partial_cutter"],
        },
      },
    };
    const settingsOff = {
      ...buildInitialDraftSettings(null, rfidCaps, doc),
      media_sense: "continuous",
      post_print: "full_cutter",
      cut_mode: "each_label",
      backfeed_after_cut: true,
      rfid_media: false,
    };

    const onChange = vi.fn();
    const { container, rerender } = render(
      <UnifiedBrotherFbplVcFields
        capabilities={rfidCaps}
        settings={settingsOff}
        busy={false}
        onChange={onChange}
      />,
    );

    // Numeric bounds prefer fields.label_*_mm over size_bounds.
    expect(container.querySelector<HTMLInputElement>("#uprint-fbpl-w")?.min).toBe("19");
    expect(container.querySelector<HTMLInputElement>("#uprint-fbpl-w")?.max).toBe("112");
    expect(container.querySelector<HTMLInputElement>("#uprint-fbpl-l")?.max).toBe("2286");
    // Single-option thermal_mode and speed_ips are hidden; multi-option fbpl_quality shows exact values.
    expect(container.querySelector("#uprint-fbpl-thermal")).toBeNull();
    expect(container.querySelector("#uprint-fbpl-speed")).toBeNull();
    expect(
      optionValues(container.querySelector<HTMLSelectElement>("#uprint-fbpl-quality")),
    ).toEqual(["standard", "optimum"]);

    // With RFID off, all post_print & media_sense options are visible.
    expect(optionValues(container.querySelector<HTMLSelectElement>("#uprint-fbpl-post"))).toEqual([
      "tear_on",
      "tear_off",
      "peel",
      "full_cutter",
      "partial_cutter",
    ]);
    expect(optionValues(container.querySelector<HTMLSelectElement>("#uprint-fbpl-sense"))).toEqual([
      "continuous",
      "gap",
      "black_mark",
    ]);

    // Toggling RFID ON resets disallowed post_print & media_sense to backend default_settings.
    fireEvent.click(screen.getByTestId("fbpl-rfid-toggle"));
    expect(onChange).toHaveBeenCalledWith(
      expect.objectContaining({
        rfid_media: true,
        post_print: "tear_off",
        media_sense: "gap",
        cut_mode: "none",
        cut_every_n: null,
        backfeed_after_cut: false,
      }),
      "rfid_media",
    );

    // With RFID ON, disallowed post_print & media_sense options are HIDDEN (not disabled).
    rerender(
      <UnifiedBrotherFbplVcFields
        capabilities={rfidCaps}
        settings={{
          ...settingsOff,
          rfid_media: true,
          post_print: "tear_off",
          media_sense: "gap",
          cut_mode: "none",
          backfeed_after_cut: false,
        }}
        busy={false}
        onChange={onChange}
      />,
    );
    const postAfter = container.querySelector<HTMLSelectElement>("#uprint-fbpl-post");
    expect(optionValues(postAfter)).toEqual(["tear_on", "tear_off"]);
    expect(postAfter?.querySelector("option[disabled]")).toBeNull();
    expect(optionValues(container.querySelector<HTMLSelectElement>("#uprint-fbpl-sense"))).toEqual([
      "gap",
      "black_mark",
    ]);

    // When RFID filtering leaves only 1 post_print and 1 media_sense, both selects are hidden.
    const narrowRfidCaps: UnifiedPrintCapabilities = {
      ...rfidCaps,
      fields: {
        ...rfidCaps.fields,
        media_sense: { supported: true, values: ["continuous", "gap"] },
        post_print: { supported: true, values: ["tear_on", "peel", "full_cutter"] },
      },
    };
    rerender(
      <UnifiedBrotherFbplVcFields
        capabilities={narrowRfidCaps}
        settings={{
          ...settingsOff,
          rfid_media: true,
          post_print: "tear_on",
          media_sense: "gap",
          cut_mode: "none",
        }}
        busy={false}
        onChange={onChange}
      />,
    );
    expect(container.querySelector("#uprint-fbpl-post")).toBeNull();
    expect(container.querySelector("#uprint-fbpl-sense")).toBeNull();
  });

  it("reads VC-500W brightness and color_balance ranges from capabilities", () => {
    const doc = makeDoc("full_color");
    const customVcCaps: UnifiedPrintCapabilities = {
      ...CAPS_VC500W,
      fields: {
        ...CAPS_VC500W.fields,
        brightness: { supported: true, min: -5, max: 5, step: 1 },
        color_balance: { supported: true, min: -4, max: 4, step: 1 },
      },
    };
    const settings = buildInitialDraftSettings(null, customVcCaps, doc);
    render(
      <UnifiedBrotherFbplVcFields
        capabilities={customVcCaps}
        settings={settings}
        busy={false}
        onChange={vi.fn()}
      />,
    );
    const bright = screen.getByTestId<HTMLInputElement>("vc500w-brightness-slider");
    expect(bright.min).toBe("-5");
    expect(bright.max).toBe("5");
    const balR = screen.getByTestId<HTMLInputElement>("vc500w-balance-r");
    expect(balR.min).toBe("-4");
    expect(balR.max).toBe("4");
  });

  it("shows adjustable margin_mm with continuous_min/max when QL/QL2 switches from die-cut to continuous (F11)", () => {
    const fixed35Mm = (35 * 25.4) / 300;
    const doc = makeDoc("monochrome", { width_mm: 62, height_mm: 62, dpi: 300 });
    const baseMode = CAPS_QL_BICOLOR.modes[0];
    if (!baseMode) throw new Error("missing base mode");
    const qlDieCaps: UnifiedPrintCapabilities = {
      ...CAPS_QL_BICOLOR,
      color_capability: "monochrome_1bit",
      roll_media_kind: "dk_2205_mono",
      default_settings: {
        ...CAPS_QL_BICOLOR.default_settings,
        media_code: "29x90",
        margin_mm: 0,
      },
      modes: [
        {
          ...baseMode,
          media_code: "29x90",
          media_shape: "rectangular",
          label_width_mm: 29,
          label_length_mm: 90,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
        },
      ],
      fields: {
        ...CAPS_QL_BICOLOR.fields,
        margin_mm: {
          supported: false,
          adjustable: false,
          fixed: 0,
          min: 0,
          max: 0,
          continuous_min: fixed35Mm,
          continuous_max: 127,
        },
      },
    };
    const dieDraft = buildInitialDraftSettings(PRINTER_QL_BICOLOR, qlDieCaps, doc);
    const panelProps = {
      loadingCapabilities: false,
      capabilitiesError: null,
      supplyCatalog: null,
      canUndoConfig: false,
      busy: false,
      savingRollKind: false,
      onRetryCapabilities: vi.fn(),
      onChange: vi.fn(),
    };
    const { rerender } = render(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_QL_BICOLOR}
        capabilities={qlDieCaps}
        settings={dieDraft}
        {...panelProps}
      />,
    );
    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    expect(document.querySelector("#uprint-margin-mm")).toBeNull();

    // Switch media_code to continuous "62": #uprint-margin-mm appears with continuous_min / continuous_max.
    rerender(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_QL_BICOLOR}
        capabilities={qlDieCaps}
        settings={{ ...dieDraft, media_code: "62", margin_mm: null }}
        {...panelProps}
      />,
    );
    const marginInput = document.querySelector<HTMLInputElement>("#uprint-margin-mm");
    expect(marginInput).not.toBeNull();
    expect(Number(marginInput?.min)).toBeCloseTo(fixed35Mm, 5);
    expect(Number(marginInput?.max)).toBe(127);

    // Same parity for QL2 starting on die-cut and switching to continuous.
    cleanup();
    const ql2DieCaps: UnifiedPrintCapabilities = {
      ...CAPS_QL2_NOCUT,
      default_settings: { ...CAPS_QL2_NOCUT.default_settings, media_code: "29x90", margin_mm: 0 },
      fields: {
        ...CAPS_QL2_NOCUT.fields,
        margin_mm: {
          supported: false,
          adjustable: false,
          fixed: 0,
          min: 0,
          max: 0,
          continuous_min: fixed35Mm,
          continuous_max: 127,
        },
      },
    };
    const ql2Draft = {
      ...buildInitialDraftSettings(PRINTER_QL2_NOCUT, ql2DieCaps, doc),
      media_code: "62",
      margin_mm: null,
    };
    render(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_QL2_NOCUT}
        capabilities={ql2DieCaps}
        settings={ql2Draft}
        {...panelProps}
      />,
    );
    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    const ql2MarginInput = document.querySelector<HTMLInputElement>("#uprint-margin-mm");
    expect(ql2MarginInput).not.toBeNull();
    expect(Number(ql2MarginInput?.min)).toBeCloseTo(fixed35Mm, 5);
    expect(Number(ql2MarginInput?.max)).toBe(127);
  });
});
