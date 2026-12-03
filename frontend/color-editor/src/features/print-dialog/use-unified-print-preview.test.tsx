// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnifiedExportServices } from "../../canvas/export/index.ts";

const mockExportUnifiedPages = vi.fn();

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: (...args: unknown[]) => mockExportUnifiedPages(...args),
  };
});

import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import {
  CAPS_EPSON,
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintHostServices } from "./unified-print-types.ts";

describe("useUnifiedPrintPreview request deduplication (B-5)", () => {
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it("deduplicates both convertMonochromeImage and failed previewPrint when printer status updates on open, and allows manual Retry", async () => {
    const convertMonochromeImage = vi.fn(async () => ({
      png_base64: TINY_PNG_BASE64,
      width: 300,
      height: 120,
      black_ratio: 0.2,
      threshold_used: 128,
      elapsed_ms: 4,
      warnings: [],
    }));

    mockExportUnifiedPages.mockImplementation(
      async (
        _doc: unknown,
        _planInput: unknown,
        _targetSpec: unknown,
        services: UnifiedExportServices,
      ) => {
        await services.convertMonochromeImage?.(TINY_PNG_BASE64, { threshold: 128 });
        return {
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
            hasDataRows: false,
            totalRows: 1,
            selectedRows: 1,
            totalRecordCopies: 1,
            entries: [
              {
                sourceIndex: 0,
                displayRowIndex: 0,
                rowData: {},
                copyNumber: 1,
                totalRecordCopies: 1,
                sequenceOverrides: null,
              },
            ],
          },
          nextSequence: null,
        };
      },
    );

    let previewCalls = 0;
    const mode = CAPS_PT.modes[0];
    if (!mode) throw new Error("missing PT mode fixture");
    const previewPrint = vi.fn<UnifiedPrintHostServices["previewPrint"]>(async (input) => {
      previewCalls += 1;
      if (previewCalls === 1) {
        throw new Error("切刀故障");
      }
      return {
        source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
        output_order: [0],
        cut_after: [true],
        half_cut_after: [false],
        half_cut_requested: false,
        encoded_bytes: 512,
        scheduling_strategy: "model_and_media",
        profile: {
          ...mode,
          id: mode.id ?? "standard",
          adapter: "brother_raster",
          model: "PT-P950NW",
          label: "24mm 标准",
        },
        priority: 50,
        warnings: [],
        effective_settings: input.settings ?? { mode: "standard", cut_mode: "each_label" },
        media_signature: "sig-pt-24-white",
        target_fingerprint: "a".repeat(64),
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
        variants: [],
      } as never;
    });

    const faultedPrinter = {
      ...PRINTER_PT,
      last_error: "切刀故障",
      capabilities: {
        device_state: {
          category: "stopped",
          label: "切刀故障",
          severity: "error",
          blocking: true,
        },
      },
    };

    let currentPrinters = [PRINTER_PT];
    let triggerRerender: (() => void) | null = null;
    const syncPrinters = vi.fn(async () => {
      await new Promise((resolve) => setTimeout(resolve, 90));
      currentPrinters = [faultedPrinter];
      triggerRerender?.();
    });

    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(async () => CAPS_PT),
      previewPrint,
      submitNativeJob: vi.fn(),
      submitBatchJobs: vi.fn(),
      syncPrinters,
      convertMonochromeImage,
    };

    const doc = makeDoc("monochrome");
    const renderDialog = () => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="故障重试标签"
        printers={[...currentPrinters]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />
    );

    const { rerender } = render(renderDialog());
    triggerRerender = () => rerender(renderDialog());

    await waitFor(() => expect(screen.getByTestId("preview-error")).toBeTruthy());
    await new Promise((resolve) => setTimeout(resolve, 220));

    expect(syncPrinters).toHaveBeenCalledTimes(1);
    expect(convertMonochromeImage).toHaveBeenCalledTimes(1);
    expect(previewPrint).toHaveBeenCalledTimes(1);

    // Clicking Retry bumps previewNonce, clearing cache and issuing a fresh preview request
    fireEvent.click(screen.getByTestId("uprint-refresh-preview"));
    await waitFor(() => expect(previewPrint).toHaveBeenCalledTimes(2));
    await waitFor(() => {
      const errEl = screen.queryByTestId("preview-error");
      if (errEl) throw new Error(`Unexpected preview-error: ${errEl.textContent}`);
      expect(screen.getByTestId("unified-preview-image")).toBeTruthy();
    });
  });

  it("R3c: clears stale preview when switching printers while next capabilities load or fail, and ignores late preview responses", async () => {
    mockExportUnifiedPages.mockImplementation(async () => ({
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
        hasDataRows: false,
        totalRows: 1,
        selectedRows: 1,
        totalRecordCopies: 1,
        entries: [
          {
            sourceIndex: 0,
            displayRowIndex: 0,
            rowData: {},
            copyNumber: 1,
            totalRecordCopies: 1,
            sequenceOverrides: null,
          },
        ],
      },
      nextSequence: null,
    }));

    const mode = CAPS_PT.modes[0];
    if (!mode) throw new Error("missing PT mode fixture");
    const makePreviewRes = (printerId: string) =>
      ({
        source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
        output_order: [0],
        cut_after: [true],
        half_cut_after: [false],
        half_cut_requested: false,
        encoded_bytes: 512,
        scheduling_strategy: "model_and_media",
        profile: { ...mode, id: mode.id ?? "standard", label: printerId },
        priority: 50,
        warnings: [],
        effective_settings: { mode: "standard", cut_mode: "each_label" },
        media_signature: `sig-${printerId}`,
        target_fingerprint: "a".repeat(64),
        dispatch_mode: "fixed",
        auto_distribute: false,
        scheduling: {
          reason: "单机打印",
          strategy: "model_and_media",
          selected_printer_id: printerId,
          targets: [],
          candidates: [
            { printer_id: printerId, name: printerId, eligible: true, reasons: [], queue_pages: 0 },
          ],
        },
        variants: [],
      }) as never;

    const epsonCapsPending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> =
      [];
    const previewPending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> = [];
    let holdPreview = false;

    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn((id: string) => {
        if (id === PRINTER_PT.id) return Promise.resolve(CAPS_PT);
        return new Promise((resolve, reject) => {
          epsonCapsPending.push({ resolve, reject });
        }) as never;
      }),
      previewPrint: vi.fn((input) => {
        if (!holdPreview) {
          return Promise.resolve(makePreviewRes(input.printer_id ?? PRINTER_PT.id));
        }
        return new Promise((resolve, reject) => {
          previewPending.push({ resolve, reject });
        }) as never;
      }),
      submitNativeJob: vi.fn(),
      submitBatchJobs: vi.fn(),
    };

    const doc = makeDoc("monochrome");
    const renderWith = (printerId: string) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="切机预览清理"
        printers={[PRINTER_PT, PRINTER_EPSON]}
        selectedPrinterId={printerId}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />
    );

    // 1. PT preview loads and displays
    const { rerender, unmount } = render(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());

    // 2. Switch to Epson whose capabilities fail -> PT's stale preview image MUST clear!
    rerender(renderWith(PRINTER_EPSON.id));
    await waitFor(() => expect(epsonCapsPending).toHaveLength(1));
    expect(screen.queryByTestId("unified-preview-image")).toBeNull();

    epsonCapsPending[0]?.reject(new Error("设备离线"));
    await waitFor(() => expect(screen.getByTestId("vendor-options-error")).toBeTruthy());
    expect(screen.queryByTestId("unified-preview-image")).toBeNull();

    // 3. Retry Epson caps succeeds while preview is held -> switch back to PT -> late Epson preview error must NOT overwrite PT preview
    holdPreview = true;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(epsonCapsPending).toHaveLength(2));
    epsonCapsPending[1]?.resolve(CAPS_EPSON);
    await waitFor(() => expect(previewPending).toHaveLength(1));

    // Switch back to PT while Epson preview is in flight -> PT preview succeeds, then late Epson preview rejects -> PT image stays intact
    holdPreview = false;
    rerender(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    previewPending[0]?.reject(new Error("迟到的旧设备预览失败"));
    await new Promise((r) => setTimeout(r, 25));
    expect(screen.getByTestId("unified-preview-image")).toBeTruthy();
    expect(screen.queryByTestId("preview-error")).toBeNull();

    // 4. Refresh PT preview (held), then unmount -> late preview response/rejection is ignored
    holdPreview = true;
    fireEvent.click(screen.getByTestId("uprint-refresh-preview"));
    await waitFor(() => expect(previewPending).toHaveLength(2));
    unmount();
    previewPending[1]?.reject(new Error("卸载后的迟到预览失败"));
    await new Promise((r) => setTimeout(r, 25));
  });

  it("does not reload preview or disable Submit when background autosave assigns draftId (G12)", async () => {
    mockExportUnifiedPages.mockImplementation(async () => ({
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
        hasDataRows: false,
        totalRows: 1,
        selectedRows: 1,
        totalRecordCopies: 1,
        entries: [
          {
            sourceIndex: 0,
            displayRowIndex: 0,
            rowData: {},
            copyNumber: 1,
            totalRecordCopies: 1,
            sequenceOverrides: null,
          },
        ],
      },
      nextSequence: null,
    }));

    const mode = CAPS_PT.modes[0];
    if (!mode) throw new Error("missing PT mode fixture");
    const submitNativeJob = vi.fn<UnifiedPrintHostServices["submitNativeJob"]>(
      async () => ({ job: { id: "job-g12" }, created: true }) as never,
    );
    const previewPrint = vi.fn<UnifiedPrintHostServices["previewPrint"]>(
      async (input) =>
        ({
          source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
          output_order: [0],
          cut_after: [true],
          half_cut_after: [false],
          half_cut_requested: false,
          encoded_bytes: 512,
          scheduling_strategy: "model_and_media",
          profile: {
            ...mode,
            id: mode.id ?? "standard",
            adapter: "brother_raster",
            model: "PT-P950NW",
            label: "24mm 标准",
          },
          priority: 50,
          warnings: [],
          effective_settings: input.settings ?? { mode: "standard", cut_mode: "each_label" },
          media_signature: "sig-pt-24-white",
          target_fingerprint: "a".repeat(64),
          plan_fingerprint: "f".repeat(64),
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
          variants: [],
        }) as never,
    );
    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(async () => CAPS_PT),
      previewPrint,
      submitNativeJob,
      submitBatchJobs: vi.fn(),
    };
    const printers = [PRINTER_PT];
    const onSelectPrinter = vi.fn();
    const onClose = vi.fn();
    const doc = makeDoc("monochrome");
    const renderWithDraft = (draftId: string | null) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="G12 竞态"
        printers={printers}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={onSelectPrinter}
        host={host}
        draftId={draftId}
        onClose={onClose}
      />
    );

    const { rerender } = render(renderWithDraft(null));
    await waitFor(() => {
      const errEl = screen.queryByTestId("preview-error");
      if (errEl) throw new Error(`preview-error: ${errEl.textContent}`);
      expect(screen.getByTestId("unified-preview-image")).toBeTruthy();
    });
    const submitBtn = screen.getByTestId("uprint-submit-btn") as HTMLButtonElement;
    await waitFor(() => expect(submitBtn.disabled).toBe(false));
    expect(mockExportUnifiedPages).toHaveBeenCalledTimes(1);
    expect(previewPrint).toHaveBeenCalledTimes(1);

    // Background 1500ms autosave completes and updates draftId while dialog is open.
    rerender(renderWithDraft("draft-autosaved-g12"));

    // Submit button must remain synchronously enabled without triggering previewLoading=true.
    expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(false);
    await new Promise((r) => setTimeout(r, 120));
    expect(mockExportUnifiedPages).toHaveBeenCalledTimes(1);
    expect(previewPrint).toHaveBeenCalledTimes(1);

    // Submitting immediately carries the updated draft_id in source_ref.
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(submitNativeJob).toHaveBeenCalledTimes(1));
    expect(submitNativeJob.mock.calls[0]?.[0]?.source_ref).toEqual(
      expect.objectContaining({
        draft_id: "draft-autosaved-g12",
        editor_kind: "unified",
      }),
    );
  });
});
