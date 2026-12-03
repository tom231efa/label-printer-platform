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
import type { UnifiedPreparedPreview, UnifiedPrintCapabilities } from "./unified-print-types.ts";

afterEach(cleanup);

const EPSON_ALT_PNG = `${TINY_PNG_BASE64.slice(0, -4)}AAAA`;

const CAPS_EPSON_PRECUT: UnifiedPrintCapabilities = {
  ...CAPS_EPSON,
  default_settings: { ...CAPS_EPSON.default_settings, pre_print_cut: true },
  fields: {
    ...CAPS_EPSON.fields,
    pre_print_cut: {
      supported: true,
      default: true,
      head_to_cutter_mm: 5.0,
      head_to_cutter_dots: 60,
    },
  },
};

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

describe("Blocker 3 preview parity in UnifiedPrintPreviewPane", () => {
  it("uses actual segment bitmap, cut status (full cut on non-final Brother segment), pad strip, and usage in 'All' view during cross-brand static split", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 360 });
    const draft = {
      ...buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc),
      chain_print: true,
    };
    const epsonProfile = {
      ...(CAPS_EPSON_PRECUT.modes[0] ?? {
        id: "fast",
        label: "高速",
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 240,
        min_length_dots: 1,
        max_length_dots: 11811,
        limitations: [],
      }),
      adapter: "epson_labelworks",
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 240,
    };
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_PT.id,
      adapter: "brother_raster",
      totalSourcePages: 1,
      totalOutputPages: 4,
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
      // Whole-job primary plan has chain_print=true -> last page is false; segment 0 overrides page 2 to true!
      cutAfter: [true, false, true, false],
      halfCutAfter: [false, false, false, false],
      leadingPadDots: [0, 0, 0, 0],
      leadingPadMm: [0, 0, 0, 0],
      prePrintCutBefore: [false, false, false, false],
      warnings: [],
      profile: CAPS_PT.modes[0] ?? null,
      effectiveSettings: { mode: "standard", cut_mode: "each_label", chain_print: true },
      schedulingSummary: "拆分为 2 台设备",
      dispatchMode: "pool",
      autoDistribute: false,
      splitPlan: {
        total_pages: 4,
        split_active: true,
        segments: [
          {
            segment_index: 0,
            printer_id: PRINTER_PT.id,
            name: PRINTER_PT.name,
            variant_id: "primary",
            page_start: 1,
            page_end: 2,
            page_count: 2,
            queue_pages_before: 0,
            queue_pages_after: 2,
            cut_after: [true, true],
            half_cut_after: [false, false],
            leading_pad_dots: [0, 0],
            leading_pad_mm: [0, 0],
            pre_print_cut_before: [false, false],
            effective_settings: { mode: "standard", cut_mode: "each_label", chain_print: false },
          },
          {
            segment_index: 1,
            printer_id: PRINTER_EPSON.id,
            name: PRINTER_EPSON.name,
            variant_id: "v1",
            page_start: 3,
            page_end: 4,
            page_count: 2,
            queue_pages_before: 0,
            queue_pages_after: 2,
            cut_after: [true, true],
            half_cut_after: [false, false],
            leading_pad_dots: [60, 0],
            leading_pad_mm: [5.08, 0],
            pre_print_cut_before: [false, false],
            effective_settings: { mode: "fast", cut_mode: "each_label", pre_print_cut: false },
          },
        ],
      },
      variants: [
        {
          variantId: "v1",
          label: "LW-Z5000 (300 dpi)",
          printerIds: [PRINTER_EPSON.id],
          eligible: true,
          pages: [
            {
              pngBase64: EPSON_ALT_PNG,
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
          halfCutAfter: [false, false, false, false],
          leadingPadDots: [60, 0, 0, 0],
          leadingPadMm: [5.08, 0, 0, 0],
          prePrintCutBefore: [false, false, false, false],
          profile: epsonProfile as unknown as UnifiedPreparedPreview["profile"],
          effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: false },
        },
      ],
      groupRejections: {},
      nativeRequest: {
        printer_id: PRINTER_PT.id,
        name: "Cross Split",
        pages_base64: [TINY_PNG_BASE64],
        copies: 1,
        settings: { mode: "standard", cut_mode: "each_label", chain_print: true },
        media_signature: "sig",
        target_fingerprint: "a".repeat(64),
        idempotency_key: "cross-split-1",
        dispatch_mode: "pool",
        candidate_targets: [],
        priority: 50,
        split: true,
      },
      batchRequest: null,
      plan: emptyPlan(4, 1),
      nextSequence: null,
    };

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={preview}
        loading={false}
        error={null}
        settings={draft}
        tiling={{
          enabled: false,
          width_mm: 60,
          height_mm: 24,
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

    // Page 2 (Brother segment end, non-final): must show "全切" from segment 0, NOT "不切割"
    fireEvent.click(screen.getByLabelText("下一张"));
    expect(screen.getByTestId("preview-cut-badge").textContent).toBe("全切");
    expect(screen.getByTestId("unified-preview-image").getAttribute("src")).toBe(
      `data:image/png;base64,${TINY_PNG_BASE64}`,
    );

    // Page 3 (Epson segment start): must use Epson v1 bitmap, Epson size + 5.08 mm pad, and Epson pre-cut badge
    fireEvent.click(screen.getByLabelText("下一张"));
    expect(screen.getByTestId("unified-preview-image").getAttribute("src")).toBe(
      `data:image/png;base64,${EPSON_ALT_PNG}`,
    );
    expect(screen.getByTestId("preview-leading-pad").getAttribute("data-pad-mm")).toBe("5.08");
    expect(screen.getByTestId("preview-physical-size").textContent).toBe("65.08 × 20.32 mm");
    expect(screen.getByTestId("preview-precut-badge").textContent).toBe("打印前不裁切");
    expect(screen.getByTestId("preview-cut-badge").textContent).toBe("全切");

    // Estimated total usage uses actual segment lengths: 2 * 64 (Brother) + 2 * 60 (Epson) + 5.08 (pad) = 253.08 mm -> 25.3 cm
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材 25.3 cm");
  });

  it("marks dynamic pool length, total usage, and cut badges with '最多' / neutral state when pre_print_cut_estimated is true", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const draft = {
      ...buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc),
      pre_print_cut: false,
    };
    const makeDynPreview = (preCutOn: boolean): UnifiedPreparedPreview => ({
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
      halfCutAfter: [false, false, false, false],
      leadingPadDots: preCutOn ? [0, 0, 0, 0] : [60, 60, 60, 60],
      leadingPadMm: preCutOn ? [0, 0, 0, 0] : [5.08, 5.08, 5.08, 5.08],
      prePrintCutBefore: [false, false, false, false],
      prePrintCutEstimated: true,
      warnings: [],
      profile: CAPS_EPSON_PRECUT.modes[0] ?? null,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: preCutOn },
      schedulingSummary: "自动分配给 2 台设备",
      dispatchMode: "pool",
      autoDistribute: true,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: emptyPlan(4, 4),
      nextSequence: null,
    });

    const { rerender } = render(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={makeDynPreview(false)}
        loading={false}
        error={null}
        settings={draft}
        tiling={{
          enabled: false,
          width_mm: 60,
          height_mm: 24,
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

    // OFF dynamic pool: length & total usage clearly show "最多" upper bound rounded UP at display precision
    const sizeChip = screen.getByTestId("preview-physical-size");
    expect(sizeChip.textContent).toBe("最多 65.08 × 20.32 mm");
    expect(sizeChip.getAttribute("title")).toContain("前端最多补空白 5.08 mm");
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材最多 26.1 cm");
    const preCutOff = screen.getByTestId("preview-precut-badge");
    expect(preCutOff.textContent).toBe("打印前不裁切");
    expect(preCutOff.getAttribute("title")).toContain("前端最多补空白");

    // ON dynamic pool: shows neutral "已开打印前裁切" rather than asserting a definite cut
    rerender(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={makeDynPreview(true)}
        loading={false}
        error={null}
        settings={{ ...draft, pre_print_cut: true }}
        tiling={{
          enabled: false,
          width_mm: 60,
          height_mm: 24,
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
    expect(screen.getByTestId("preview-precut-badge").textContent).toBe("已开打印前裁切");
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材 24 cm");
  });

  it("renders 待定 when dynamic half_cut_after_uncertain is true, definite pre-print cut when certain, and rounds 最多 UP", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc);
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
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0, 0, 0, 0],
      cutAfter: [true, true, true, true],
      cutAfterUncertain: [false, false, false, false],
      halfCutAfter: [false, false, false, false],
      halfCutAfterUncertain: [true, true, true, true],
      leadingPadDots: [0, 0, 0, 0],
      leadingPadMm: [0, 0, 0, 0],
      prePrintCutBefore: [true, false, true, false],
      prePrintCutUncertain: [false, false, false, false],
      prePrintCutEstimated: false,
      pageLengthsMm: [62.512225, 62.512225, 62.512225, 62.512225],
      totalLengthMm: 250.0489,
      lengthEstimated: true,
      warnings: [],
      profile: CAPS_EPSON_PRECUT.modes[0] ?? null,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
      schedulingSummary: "自动分配",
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

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={preview}
        loading={false}
        error={null}
        settings={{ ...draft, pre_print_cut: true }}
        tiling={{
          enabled: false,
          width_mm: 60,
          height_mm: 24,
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

    // Blocker 6: half_cut_after_uncertain renders "待定", never definite "全切"
    expect(screen.getByTestId("preview-cut-badge").textContent).toBe("待定");
    // Row 3b: definite pre_print_cut_before with pre_print_cut_uncertain=false shows "打印前裁切"
    expect(screen.getByTestId("preview-precut-badge").textContent).toBe("打印前裁切");
    // Row 3c: 250.0489 mm ceiling-rounds UP to 25.1 cm (never 25 cm)
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材最多 25.1 cm");
  });
});
