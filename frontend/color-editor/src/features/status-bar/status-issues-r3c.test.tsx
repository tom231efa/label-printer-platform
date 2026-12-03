// @vitest-environment happy-dom
import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, type LabelShape } from "../../model/index.ts";
import {
  clearBarcodeBitmapMetrics,
  createUnifiedEditorStore,
  getAllBarcodeBitmapMetrics,
  registerBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
} from "../../store/index.ts";
import { aggregateStatusIssues, collectDocumentIssues } from "./status-issues.ts";
import { UnifiedStatusBar } from "./UnifiedStatusBar.tsx";

const SELF_LAMINATING_SHAPE: LabelShape = {
  kind: "self_laminating",
  laminate_zone: { region: { cross_start_mm: 8.4 } },
};

afterEach(() => {
  clearBarcodeBitmapMetrics();
});

describe("R3c Should-Fix #4: status bar consumes resolved effective layout for dynamic barcode issues", () => {
  it("Should-Fix #4: status bar consumes resolved effective layout and surfaces dynamic barcode overflow & laminate-zone issues", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 30,
      heightMm: 24,
      dpi: 300,
      orientation: "landscape",
      marginPreset: "none",
      bleedMm: 0,
    });
    doc.canvas.length_mode = "auto";
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    doc.canvas.label_shape = SELF_LAMINATING_SHAPE;

    // 6mm design box rotated 90 deg so when dynamic bitmap expands to 374x38 dots @ 300 dpi
    // (31.666 x 3.217 mm), its vertical span crosses BOTH paper bounds AND the y>8.4mm laminate zone!
    const store = createUnifiedEditorStore(doc);
    store.getState().createAndAddObject("barcode", {
      id: "bc_dyn_laminate",
      symbology: "CODE_128",
      content: "{{code}}",
      size_mode: "px",
      scale: 2,
      bar_height: 30,
      include_text: false,
      x_mm: 4,
      y_mm: 2.8,
      width_mm: 6,
      height_mm: 3.2,
      rotation_deg: 90,
    });

    // Register runtime bitmap metrics: 374 x 38 dots @ 300 dpi (31.666 x 3.217 mm)
    registerBarcodeBitmapMetrics("bc_dyn_laminate", {
      widthPx: 374,
      heightPx: 38,
      effectiveScale: 2,
      effectiveHeightPx: 30,
      headDpi: 300,
      feedDpi: 300,
    });

    const dataContext = { row: { code: "LONG-DYNAMIC-CODE-128-PAYLOAD" }, index: 0 };
    const resolvedLayout = resolveEffectiveDocumentLayout(store.getState().document, {
      row: dataContext.row,
      index: 0,
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: 300,
    });

    // 1. Direct collectDocumentIssues & aggregateStatusIssues with resolvedLayout
    const issues = collectDocumentIssues(store.getState().document, {
      labelShape: SELF_LAMINATING_SHAPE,
      dataContext,
      resolvedLayout,
    });
    const codes = new Set(issues.map((item) => item.code));
    expect(codes.has("paper_overflow")).toBe(true);
    expect(codes.has("laminate_zone_overflow")).toBe(true);

    const summary = aggregateStatusIssues({
      document: store.getState().document,
      labelShape: SELF_LAMINATING_SHAPE,
      dataContext,
      resolvedLayout,
    });
    expect(summary.count).toBeGreaterThanOrEqual(2);

    // 2. Live UnifiedStatusBar reacts to barcodeMetricsRegistry updates automatically
    clearBarcodeBitmapMetrics();
    render(
      <UnifiedStatusBar
        store={store}
        labelShape={SELF_LAMINATING_SHAPE}
        dataContext={dataContext}
      />,
    );
    // Before runtime metrics arrive, stored 6mm rotated box sits inside y=0.6..6.6mm (white zone) -> 0 issues
    expect(screen.queryByTestId("status-bar-issues-trigger")).toBeNull();

    // Once runtime metrics register, UnifiedStatusBar immediately surfaces BOTH overflow & laminate warnings!
    act(() => {
      registerBarcodeBitmapMetrics("bc_dyn_laminate", {
        widthPx: 374,
        heightPx: 38,
        effectiveScale: 2,
        effectiveHeightPx: 30,
        headDpi: 300,
        feedDpi: 300,
      });
    });
    const trigger = screen.getByTestId("status-bar-issues-trigger");
    expect(trigger).toBeTruthy();
    expect(Number(trigger.textContent?.match(/\d+/)?.[0] ?? "0")).toBeGreaterThanOrEqual(2);
  });
});
