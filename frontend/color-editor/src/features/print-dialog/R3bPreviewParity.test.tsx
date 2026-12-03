// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { buildInitialDraftSettings } from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPreparedPreview } from "./unified-print-types.ts";

afterEach(cleanup);

function emptyPlan(totalOutputPages: number, uniformCopies: number) {
  return {
    usesCopiesColumn: false,
    copiesColumn: "",
    uniformCopies,
    recordCount: 1,
    uniqueEntries: [],
    sourceSlots: [],
    totalSourcePages: 1,
    totalOutputPages,
    serialStepsConsumed: 0,
    resetAfterPrint: false,
    resetPerRecord: false,
  };
}

function renderPane(
  doc: ReturnType<typeof makeDoc>,
  preview: UnifiedPreparedPreview,
  draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, doc),
) {
  return render(
    <UnifiedPrintPreviewPane
      doc={doc}
      unit="mm"
      preview={preview}
      loading={false}
      error={null}
      settings={draft}
      tiling={{
        enabled: false,
        width_mm: doc.canvas.width_mm,
        height_mm: doc.canvas.height_mm,
        overlap_mm: 0,
        selected_tiles: null,
      }}
      tilingSupported={false}
      activeResume={null}
      canOpenResume={false}
      canMatchDevice={false}
      matchingDevice={false}
      diagnostics={[]}
      monoComparePair={null}
      onRetryPreview={vi.fn()}
      onOpenTiling={vi.fn()}
      onOpenResume={vi.fn()}
      onMatchDevice={vi.fn()}
      onToggleMonoCompare={vi.fn()}
    />,
  );
}

describe("R3b Blocker 5 confirmation preview parity in UnifiedPrintPreviewPane", () => {
  it("5A: dynamic Epson+Brother pool shows upper-bound total physical length with 最多 even when pre_print_cut is ON (pad=0)", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const epsonProfile = {
      ...(CAPS_EPSON.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
      adapter: "epson_labelworks",
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 240,
      actual_margin_mm: 0,
    };
    const brotherProfile = {
      ...(CAPS_PT.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
      adapter: "brother_raster",
      feed_dpi: 360,
      head_dpi: 360,
      printable_height_points: 271,
      actual_margin_mm: 2.0,
    };
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 4,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0, 0, 0, 0],
      cutAfter: [true, true, true, true],
      cutAfterUncertain: [false, false, false, false],
      halfCutAfter: [false, false, false, false],
      leadingPadDots: [0, 0, 0, 0],
      leadingPadMm: [0, 0, 0, 0],
      prePrintCutBefore: [true, true, true, true],
      prePrintCutEstimated: false,
      pageLengthsMm: [64.0, 64.0, 64.0, 64.0],
      totalLengthMm: 256.0,
      lengthEstimated: true,
      warnings: [],
      profile: epsonProfile,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
      schedulingSummary: "自动分配到 2 台设备",
      dispatchMode: "pool",
      autoDistribute: true,
      splitPlan: null,
      variants: [
        {
          variantId: "v1",
          label: "Brother PT-P950NW",
          printerIds: [PRINTER_PT.id],
          eligible: true,
          pages: [
            {
              pngBase64: TINY_PNG_BASE64,
              widthPx: 850,
              heightPx: 271,
              widthMm: 60,
              heightMm: 19.1,
              finalLengthMm: 64,
              deviceMarginMm: 2,
              hasDeviceMargin: true,
              sourceIndex: 0,
              cutAfter: true,
              halfCutAfter: false,
            },
          ],
          outputOrder: [0, 0, 0, 0],
          cutAfter: [true, true, true, true],
          halfCutAfter: [false, false, false, false],
          profile: brotherProfile,
          effectiveSettings: { mode: "standard", cut_mode: "each_label" },
        },
      ],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: emptyPlan(4, 4),
      nextSequence: null,
    };

    renderPane(doc, preview);
    const usage = screen.getByTestId("preview-estimated-usage");
    expect(usage.textContent).toBe("预计耗材最多 25.6 cm");

    // Switching to the explicit Brother variant tab shows exact non-estimated usage.
    fireEvent.click(screen.getByTestId("preview-variant-v1"));
    const variantUsage = screen.getByTestId("preview-estimated-usage");
    expect(variantUsage.textContent).toBe("预计耗材 25.6 cm");
  });

  it("5B: dynamic AfterJob marks pages 1-3 as 待定 (tooltip 按分配定 <= 4 chars) and final page 4 as 全切", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 4,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: false,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0, 0, 0, 0],
      cutAfter: [false, false, false, true],
      cutAfterUncertain: [true, true, true, false],
      halfCutAfter: [false, false, false, false],
      leadingPadDots: [0, 0, 0, 0],
      leadingPadMm: [0, 0, 0, 0],
      prePrintCutBefore: [true, false, false, false],
      pageLengthsMm: [60.03, 60.03, 60.03, 60.03],
      totalLengthMm: 240.12,
      lengthEstimated: false,
      warnings: [],
      profile: CAPS_EPSON.modes[0] ?? null,
      effectiveSettings: { mode: "fast", cut_mode: "after_job", pre_print_cut: true },
      schedulingSummary: "自动分配到 2 台设备",
      dispatchMode: "pool",
      autoDistribute: true,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: emptyPlan(4, 4),
      nextSequence: null,
    };

    renderPane(doc, preview);
    const nextBtn = screen.getByLabelText("下一张");
    for (let i = 0; i < 3; i += 1) {
      const badge = screen.getByTestId("preview-cut-badge");
      expect(badge.textContent).toBe("待定");
      expect(badge.getAttribute("data-cut-tone")).toBe("pending");
      const title = badge.getAttribute("title") ?? "";
      expect(title).toBe("按分配定");
      expect([...title].length).toBeLessThanOrEqual(4);
      fireEvent.click(nextBtn);
    }

    const finalBadge = screen.getByTestId("preview-cut-badge");
    expect(finalBadge.textContent).toBe("全切");
    expect(finalBadge.getAttribute("data-cut-tone")).toBe("good");
  });

  it("5C: non-split selected standard-tape peer overrides stale reference self_laminating shape", () => {
    const baseDoc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const docWithStaleSelfLam = {
      ...baseDoc,
      canvas: {
        ...baseDoc.canvas,
        label_shape: {
          kind: "self_laminating" as const,
          laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false },
        },
      },
    };
    const selfLamProfile = {
      ...(CAPS_EPSON.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
      adapter: "epson_labelworks",
      media_shape: "self_laminating",
      label_shape: {
        kind: "self_laminating",
        laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false },
      },
    };
    const standardProfile = {
      ...(CAPS_EPSON.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
      adapter: "epson_labelworks",
    };

    const previewSelectedStandard: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 1,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0],
      cutAfter: [true],
      cutAfterUncertain: [false],
      halfCutAfter: [false],
      warnings: [],
      profile: selfLamProfile,
      selectedProfile: standardProfile,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", expected_media_type: 16 },
      selectedSettings: { mode: "fast", cut_mode: "each_label", expected_media_type: 0 },
      schedulingSummary: "预计由标准带打印（排队 0 张）",
      dispatchMode: "pool",
      autoDistribute: false,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: emptyPlan(1, 1),
      nextSequence: null,
    };

    const { unmount } = renderPane(docWithStaleSelfLam, previewSelectedStandard);
    expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-kind")).toBeNull();
    unmount();

    // Control check: when selected device IS self-laminating, shape preview stays active.
    renderPane(docWithStaleSelfLam, {
      ...previewSelectedStandard,
      selectedProfile: selfLamProfile,
      selectedSettings: { mode: "fast", cut_mode: "each_label", expected_media_type: 16 },
    });
    expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-kind")).toBe(
      "self_laminating",
    );
  });
});
