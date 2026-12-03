// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mockExportUnifiedPages = vi.fn();

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: (...args: unknown[]) => mockExportUnifiedPages(...args),
  };
});

import type { UnifiedNativePrintJobRequest } from "../../host/unified-host-types.ts";
import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import {
  CAPS_PT,
  makeDoc,
  PRINTER_PT,
  SAMPLE_RECOVERY_OPTIONS,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintHostServices } from "./unified-print-types.ts";

const PLAN_FP_1 = "1".repeat(64);
const PLAN_FP_2 = "2".repeat(64);
const TARGET_FP = "a".repeat(64);

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("UnifiedPrintDialog plan_fingerprint & plan_changed auto re-preview", () => {
  it("attaches plan_fingerprint, stays open on 409 plan_changed, clears pending, auto re-previews, and submits new fingerprint", async () => {
    mockExportUnifiedPages.mockResolvedValue({
      colorMode: "monochrome",
      jobNow: new Date(),
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 300,
          heightPx: 120,
          widthMm: 60,
          heightMm: 24,
          finalLengthMm: 60,
          deviceMarginMm: 2,
          hasDeviceMargin: true,
          tileNumber: 1,
          totalTiles: 1,
          displayRowIndex: 0,
          sourceIndex: 0,
          copyNumber: 1,
          totalRecordCopies: 1,
          blackRatio: 0.2,
        },
      ],
      warnings: [],
      deviceMarginDots: 14,
      deviceMarginMm: 2,
      plan: {
        usesCopiesColumn: false,
        copiesColumn: "",
        uniformCopies: 1,
        recordCount: 1,
        uniqueEntries: [],
        sourceSlots: [],
        totalSourcePages: 1,
        totalOutputPages: 1,
        serialStepsConsumed: 0,
        resetAfterPrint: false,
        resetPerRecord: false,
      },
      nextSequence: null,
    });

    let previewCalls = 0;
    const previewPrint = vi.fn(async (input) => {
      previewCalls += 1;
      const planFp = previewCalls === 1 ? PLAN_FP_1 : PLAN_FP_2;
      return {
        source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
        output_order: [0],
        cut_after: [true],
        half_cut_after: [false],
        half_cut_requested: false,
        profile: CAPS_PT.modes[0],
        priority: input.priority ?? 50,
        warnings: [],
        effective_settings: input.settings ?? { mode: "standard", cut_mode: "each_label" },
        media_signature: "sig-pt-24-white",
        target_fingerprint: TARGET_FP,
        plan_fingerprint: planFp,
        dispatch_mode: "fixed",
        auto_distribute: false,
        scheduling: {
          reason: "单机打印",
          strategy: "model_and_media",
          selected_printer_id: PRINTER_PT.id,
          targets: [],
          candidates: [
            {
              printer_id: PRINTER_PT.id,
              name: PRINTER_PT.name,
              eligible: true,
              reasons: [],
              queue_pages: 0,
            },
          ],
        },
      } as never;
    });

    let submitCalls = 0;
    const submitNativeJob = vi.fn(async (_req: UnifiedNativePrintJobRequest) => {
      submitCalls += 1;
      if (submitCalls === 1) {
        const err = new Error("设备状态已变，请重新确认") as Error & {
          category?: string;
          http?: number;
        };
        err.category = "plan_changed";
        err.http = 409;
        throw err;
      }
      return {
        job: {
          id: "job-2",
          printer_id: PRINTER_PT.id,
          name: "测试标签",
          document_format: "application/vnd.label-printer.native",
          copies: 1,
          status: "queued",
          created_at: 1,
          updated_at: 1,
          payload_sha256: "0".repeat(64),
          payload_bytes: 16,
        },
        created: true,
      };
    });

    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(async () => CAPS_PT),
      previewPrint,
      submitNativeJob,
      getJobRecoveryOptions: vi.fn(async () => SAMPLE_RECOVERY_OPTIONS),
      recoverJob: vi.fn(async () => ({ created: true })),
      resolveJob: vi.fn(async () => ({ id: "job-rec-1", status: "completed" })),
      syncPrinters: vi.fn(async () => {}),
      onToast: vi.fn(),
    };

    const onClose = vi.fn();
    const onSubmitted = vi.fn();

    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        title="测试标签"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onSubmitted={onSubmitted}
        onClose={onClose}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    expect(previewPrint).toHaveBeenCalledTimes(1);

    // First confirmation hits 409 plan_changed
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(submitNativeJob).toHaveBeenCalledTimes(1));
    expect(submitNativeJob.mock.calls[0]?.[0]?.plan_fingerprint).toBe(PLAN_FP_1);

    // Dialog stays open, shows explicit state-change prompt, does NOT enter pending-retry state,
    // and automatically re-previews to fetch PLAN_FP_2.
    expect(onClose).not.toHaveBeenCalled();
    expect(onSubmitted).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.getByText(/设备状态已变，请重新确认/)).toBeTruthy());
    expect(screen.queryByTestId("uprint-pending-banner")).toBeNull();
    await waitFor(() => expect(previewPrint).toHaveBeenCalledTimes(2));

    // Wait for the refreshed preview to finish loading before re-confirming
    await waitFor(() => {
      const btn = screen.getByTestId("uprint-submit-btn") as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
    });

    // Second confirmation submits PLAN_FP_2 and closes cleanly
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(submitNativeJob).toHaveBeenCalledTimes(2));
    expect(submitNativeJob.mock.calls[1]?.[0]?.plan_fingerprint).toBe(PLAN_FP_2);
    expect(onSubmitted).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
