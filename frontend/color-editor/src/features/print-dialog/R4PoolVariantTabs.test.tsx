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

function renderPane(doc: ReturnType<typeof makeDoc>, preview: UnifiedPreparedPreview) {
  const draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON, doc);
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

describe("R4 Blocker 4b model tab parity in UnifiedPrintPreviewPane", () => {
  const epsonProfile = {
    ...(CAPS_EPSON.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
    id: "fast",
    model: "LW-Z5000",
    label: "快速",
    adapter: "epson_labelworks",
    feed_dpi: 300,
    head_dpi: 300,
    printable_height_points: 240,
    actual_margin_mm: 0,
  };
  const brotherProfile = {
    ...(CAPS_PT.modes[0] as NonNullable<UnifiedPreparedPreview["profile"]>),
    id: "standard",
    model: "PT-P950NW",
    label: "标准",
    adapter: "brother_raster",
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 271,
    actual_margin_mm: 2.0,
  };

  it("dynamic Brother tab with half_cut + after_job shows 待定 on page 5 (never false 半切) and 全切 · 半切 on page 8", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 8,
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
      outputOrder: [0, 0, 0, 0, 0, 0, 0, 0],
      cutAfter: [false, false, false, false, false, false, false, true],
      cutAfterUncertain: [true, true, true, true, true, true, true, false],
      halfCutAfter: [false, false, false, false, false, false, false, false],
      halfCutAfterUncertain: [true, true, true, true, true, true, true, true],
      leadingPadDots: Array(8).fill(0),
      leadingPadMm: Array(8).fill(0),
      prePrintCutBefore: Array(8).fill(false),
      prePrintCutUncertain: Array(8).fill(true),
      prePrintCutEstimated: true,
      pageLengthsMm: Array(8).fill(64.0),
      totalLengthMm: 512.0,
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
          variantId: "v_bro",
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
              cutAfter: false,
              halfCutAfter: true,
            },
          ],
          outputOrder: [0, 0, 0, 0, 0, 0, 0, 0],
          cutAfter: [false, false, false, false, false, false, false, true],
          cutAfterUncertain: [true, true, true, true, true, true, true, false],
          halfCutAfter: [true, true, true, true, true, true, true, true],
          halfCutAfterUncertain: [false, false, false, false, false, false, false, false],
          prePrintCutBefore: Array(8).fill(false),
          prePrintCutUncertain: Array(8).fill(false),
          prePrintCutEstimated: false,
          pageLengthsMm: Array(8).fill(64.0),
          totalLengthMm: 512.0,
          lengthEstimated: false,
          profile: brotherProfile,
          effectiveSettings: { mode: "standard", cut_mode: "after_job", half_cut: true },
        },
      ],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: emptyPlan(8, 8),
      nextSequence: null,
    };

    renderPane(doc, preview);
    fireEvent.click(screen.getByTestId("preview-variant-v_bro"));

    // Navigate from page 1 to page 5 (4 clicks on next button).
    const nextBtn = screen.getByLabelText("下一张");
    for (let i = 0; i < 4; i += 1) {
      fireEvent.click(nextBtn);
    }
    const badge5 = screen.getByTestId("preview-cut-badge");
    expect(badge5.textContent).toBe("待定");

    // Navigate from page 5 to page 8 (3 more clicks).
    for (let i = 0; i < 3; i += 1) {
      fireEvent.click(nextBtn);
    }
    const badge8 = screen.getByTestId("preview-cut-badge");
    expect(badge8.textContent).toBe("全切 · 半切");

    // Backend per-variant total length (512.0 mm = 51.2 cm) is displayed without false 最多.
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材 51.2 cm");
  });

  it("static split Brother tab reads Brother segment 1..=5 cuts (page 4 半切, page 5 全切 · 半切)", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 8,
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
      outputOrder: [0, 0, 0, 0, 0, 0, 0, 0],
      cutAfter: Array(8).fill(true),
      halfCutAfter: Array(8).fill(false),
      warnings: [],
      profile: epsonProfile,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
      schedulingSummary: "按 2 台设备拆分",
      dispatchMode: "pool",
      autoDistribute: false,
      splitPlan: {
        total_pages: 8,
        split_active: true,
        segments: [
          {
            segment_index: 0,
            printer_id: PRINTER_PT.id,
            name: PRINTER_PT.name,
            variant_id: "v_bro",
            page_start: 1,
            page_end: 5,
            page_count: 5,
            queue_pages_before: 0,
            queue_pages_after: 5,
            cut_after: [false, false, false, false, true],
            half_cut_after: [true, true, true, true, true],
            page_lengths_mm: [64, 64, 64, 64, 64],
            effective_settings: { mode: "standard", cut_mode: "after_job", half_cut: true },
          },
          {
            segment_index: 1,
            printer_id: PRINTER_EPSON.id,
            name: PRINTER_EPSON.name,
            variant_id: "primary",
            page_start: 6,
            page_end: 8,
            page_count: 3,
            queue_pages_before: 1,
            queue_pages_after: 4,
            cut_after: [true, true, true],
            half_cut_after: [false, false, false],
            page_lengths_mm: [60, 60, 60],
            effective_settings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
          },
        ],
      },
      variants: [
        {
          variantId: "v_bro",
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
              cutAfter: false,
              halfCutAfter: true,
            },
          ],
          outputOrder: [0, 0, 0, 0, 0, 0, 0, 0],
          cutAfter: [false, false, false, false, true, false, false, true],
          halfCutAfter: Array(8).fill(true),
          pageLengthsMm: Array(8).fill(64.0),
          profile: brotherProfile,
          effectiveSettings: { mode: "standard", cut_mode: "after_job", half_cut: true },
        },
      ],
      groupRejections: {},
      nativeRequest: {
        printer_id: PRINTER_EPSON.id,
        name: "Static Split Test",
        pages_base64: [TINY_PNG_BASE64],
        copies: 8,
        settings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
        media_signature: "epson:24:0",
        target_fingerprint: "a".repeat(64),
        dispatch_mode: "pool",
        candidate_targets: [],
        priority: 50,
        split: true,
        idempotency_key: "r4-split-ui-1",
      },
      batchRequest: null,
      plan: emptyPlan(8, 8),
      nextSequence: null,
    };

    renderPane(doc, preview);
    fireEvent.click(screen.getByTestId("preview-variant-v_bro"));

    const nextBtn = screen.getByLabelText("下一张");
    // Page 4 (3 clicks): interior of Brother's segment -> 半切.
    for (let i = 0; i < 3; i += 1) {
      fireEvent.click(nextBtn);
    }
    expect(screen.getByTestId("preview-cut-badge").textContent).toBe("半切");

    // Page 5 (1 more click): end of Brother's segment 1..=5 -> 全切 · 半切.
    fireEvent.click(nextBtn);
    expect(screen.getByTestId("preview-cut-badge").textContent).toBe("全切 · 半切");
  });
});
