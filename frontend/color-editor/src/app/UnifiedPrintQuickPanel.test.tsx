// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { buildInitialDraftSettings } from "../features/print-dialog/index.ts";
import {
  CAPS_PT,
  CAPS_VC500W,
  makeDoc,
  PRINTER_PT,
  PRINTER_VC500W,
} from "../features/print-dialog/unified-print-test-fixtures.ts";
import { UnifiedPrintQuickPanel } from "./UnifiedPrintQuickPanel.tsx";

afterEach(cleanup);

describe("UnifiedPrintQuickPanel (V-09 / V-17)", () => {
  it("hides VC-500W color tuning on monochrome PT printer even for full-color doc, rounds canvas size without dpi, uses 张 unit, and unifies cut labels", () => {
    const doc = makeDoc("full_color", {
      width_mm: 60,
      height_mm: 22.57777777777778,
      dpi: 360,
    });
    const draft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);

    render(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={PRINTER_PT}
        capabilities={CAPS_PT}
        deviceName={PRINTER_PT.name}
        pageCount={3}
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );

    // 1. Monochrome PT must NEVER render VC-500W color tuning controls
    expect(screen.queryByTestId("unified-print-color-tune")).toBeNull();

    // 2. Dimensions rounded cleanly (mm <= 2 decimals, no 17-digit float, no dpi technical jargon)
    const panelText = screen.getByTestId("inspector-unified-print").textContent ?? "";
    expect(panelText).toContain("60 × 22.58 mm");
    expect(panelText).not.toContain("22.5777777");
    expect(panelText).not.toMatch(/dpi/i);

    // 3. Page count uses 张, never 页
    expect(panelText).toContain("预计 3 张");
    expect(panelText).not.toContain("预计 3 页");

    // 4. Cut buttons match UnifiedPrintDialog wording (全切 / 半切 / 不切割)
    expect(screen.getByTestId("unified-print-cut-full").textContent).toBe("全切");
    expect(screen.getByTestId("unified-print-cut-half").textContent).toBe("半切");
    expect(screen.getByTestId("unified-print-cut-none").textContent).toBe("不切割");
  });

  it("shows VC-500W color tuning with 红/绿/蓝 channel labels and follows inch unit", () => {
    const doc = makeDoc("full_color", { width_mm: 50.8, height_mm: 25.4, dpi: 313 });
    const draft = buildInitialDraftSettings(PRINTER_VC500W, CAPS_VC500W, doc);

    render(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={PRINTER_VC500W}
        capabilities={CAPS_VC500W}
        deviceName={PRINTER_VC500W.name}
        unit="in"
        pageCount={1}
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );

    const colorSection = screen.getByTestId("unified-print-color-tune");
    expect(colorSection).toBeTruthy();
    const text = colorSection.textContent ?? "";
    expect(text).not.toContain("红色");
    expect(text).not.toContain("绿色");
    expect(text).not.toContain("蓝色");
    expect(text).toContain("红");
    expect(text).toContain("绿");
    expect(text).toContain("蓝");

    expect(screen.getByTestId("unified-print-cut-full").textContent).toBe("全切");
    expect(screen.getByTestId("unified-print-cut-half").textContent).toBe("半切");

    const panelText = screen.getByTestId("inspector-unified-print").textContent ?? "";
    expect(panelText).toContain("2 × 1 in");
  });

  it("converts supplySummary mm tokens and formats inch dimensions with up to 3 decimals (V-06 / UF-30)", () => {
    const doc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 22.57777777777778,
      dpi: 360,
    });
    const draft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);

    render(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={PRINTER_PT}
        capabilities={CAPS_PT}
        deviceName={PRINTER_PT.name}
        supplySummary="24 mm · 覆膜带"
        unit="in"
        pageCount={1}
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );

    expect(screen.getByTestId("unified-print-supply-summary").textContent).toBe(
      "0.945 in · 覆膜带",
    );
    expect(screen.getByTestId("unified-print-canvas-meta").textContent).toBe("2.362 × 0.889 in");
  });

  it("B-5: shares VendorOptionsPanel visibility rules for non-native, TD/RJ, and unsupported mirror/half-cut fields", () => {
    const doc = makeDoc("monochrome");
    const draft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);

    // 1. Non-native / unbound: hides native output controls (cut, mirror, reverse, collate, density)
    const { rerender } = render(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={{ id: "ipp-1", name: "Office IPP", adapter: "ipp" }}
        capabilities={null}
        deviceName="Office IPP"
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("unified-print-cut-mode")).toBeNull();
    expect(screen.queryByTestId("unified-print-mirror")).toBeNull();
    expect(screen.queryByTestId("unified-print-reverse")).toBeNull();
    expect(screen.queryByTestId("unified-print-collate")).toBeNull();

    // 2. Brother TD/RJ hides cut-mode buttons just like VendorOptionsPanel
    rerender(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={{ id: "td-1", name: "TD-4550DNWB", adapter: "brother_tdrj" }}
        capabilities={{
          adapter: "brother_tdrj",
          native: true,
          modes: [],
          default_settings: {},
          fields: {
            cut_mode: { supported: true },
            mirror: { supported: true },
            reverse_order: { supported: true },
            collate: { supported: true },
          },
        }}
        deviceName="TD-4550DNWB"
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("unified-print-cut-mode")).toBeNull();
    expect(screen.getByTestId("unified-print-mirror")).toBeTruthy();

    // 3. Brother PT with mirror unsupported (e.g. FLe flag) hides mirror & half-cut
    rerender(
      <UnifiedPrintQuickPanel
        doc={doc}
        printer={PRINTER_PT}
        capabilities={{
          ...CAPS_PT,
          fields: {
            ...CAPS_PT.fields,
            mirror: { supported: false },
            half_cut: { supported: false },
          },
        }}
        deviceName={PRINTER_PT.name}
        draft={draft}
        onPatchDraft={vi.fn()}
        onExitPrintMode={vi.fn()}
        onOpenPrintDialog={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("unified-print-mirror")).toBeNull();
    expect(screen.queryByTestId("unified-print-cut-half")).toBeNull();
  });
});
