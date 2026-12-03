// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: vi.fn(async () => ({
      colorMode: "monochrome" as const,
      jobNow: new Date(),
      pages: [
        {
          pngBase64: "iVBORw0KGgo=",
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
    })),
    exportUnifiedPage: vi.fn(async () => ({
      pngBase64: "iVBORw0KGgo=",
      widthPx: 300,
      heightPx: 120,
      widthMm: 60,
      heightMm: 24,
    })),
    exportUnifiedPng: vi.fn(async () => ({ warnings: [] })),
    exportUnifiedPdf: vi.fn(async () => ({ warnings: [] })),
    exportUnifiedJson: vi.fn(),
  };
});

import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import {
  CAPS_EPSON,
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
} from "./unified-print-types.ts";

function makePreviewResponse() {
  return {
    source_pages: [{ png_base64: "iVBORw0KGgo=", width: 300, height: 120 }],
    output_order: [0],
    cut_after: [true],
    half_cut_after: [false],
    half_cut_requested: false,
    profile: CAPS_PT.modes[0],
    priority: 50,
    warnings: [],
    effective_settings: { mode: "standard", cut_mode: "each_label" },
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
  } as never;
}

function makeHost(
  capsById: Record<string, UnifiedPrintCapabilities>,
  overrides: Partial<UnifiedPrintHostServices> = {},
): UnifiedPrintHostServices {
  return {
    getPrintCapabilities: vi.fn(async (id: string) => {
      const caps = capsById[id];
      if (!caps) throw new Error(`missing caps for ${id}`);
      return caps;
    }),
    previewPrint: vi.fn(async () => makePreviewResponse()),
    submitNativeJob: vi.fn(async () => ({ id: "job-1", status: "queued", created: true }) as never),
    submitBatchJobs: vi.fn(async () => ({ jobs: [], created: true }) as never),
    proposePrintConfiguration: vi.fn(async () => ({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 3 },
      changes: [{ field: "mode", from: "standard", to: "high_resolution", reason: "匹配" }],
      warnings: [],
    })),
    syncPrinters: vi.fn(async () => {}),
    onToast: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("Row 4: UnifiedPrintDialog auto-config undo scoping & invalidation", () => {
  it("restores both supply and settings on undo, and invalidates undo when switching printers or editing manually", async () => {
    const doc = makeDoc("monochrome");
    const lastSettings: UnifiedPrintDraftSettings[] = [];
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT, [PRINTER_EPSON.id]: CAPS_EPSON },
      {
        proposePrintConfiguration: vi.fn(async () => ({
          apply_allowed: true,
          proposed_settings: {
            mode: "high_resolution",
            expected_media_type: null,
            margin_mm: 5,
          },
          changes: [
            { field: "mode", from: "standard", to: "high_resolution", reason: "匹配" },
            { field: "expected_media_type", from: 1, to: null, reason: "匹配耗材" },
          ],
          warnings: [],
        })),
      },
    );

    const renderWith = (printerId: string) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="撤销测试"
        printers={[PRINTER_PT, PRINTER_EPSON]}
        selectedPrinterId={printerId}
        onSelectPrinter={vi.fn()}
        host={host}
        onSettingsChange={(s) => lastSettings.push(s)}
        onClose={vi.fn()}
      />
    );

    const { rerender } = render(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    // 1. Hand-pick supply (expected_media_type = 1) and change margin to 2 mm on Brother PT
    fireEvent.change(screen.getByLabelText("耗材"), { target: { value: "1" } });
    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    const marginInput = screen.getByLabelText("设备边距 (mm)") as HTMLInputElement;
    fireEvent.change(marginInput, { target: { value: "2" } });

    // 2. Click auto-config ("按耗材匹配") -> supply resets to auto, mode -> high_resolution, undo visible
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy());
    expect((screen.getByLabelText("耗材") as HTMLSelectElement).value).toBe("");
    expect(marginInput.value).toBe("5");

    // 3. Click undo -> restores BOTH supply ("1") and margin ("2"), undo button hides
    fireEvent.click(screen.getByTestId("auto-config-undo-btn"));
    expect((screen.getByLabelText("耗材") as HTMLSelectElement).value).toBe("1");
    expect(marginInput.value).toBe("2");
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();

    // 4. Match again on Brother PT, then switch to Epson -> undo button MUST hide and NOT write PT snapshot to Epson
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy());

    rerender(renderWith(PRINTER_EPSON.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-epson_labelworks")).toBeTruthy());
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
    expect(lastSettings.at(-1)?.margin_mm).toBeNull();

    // 5. Switch back to Brother PT, match, then manually edit supply or setting -> undo button hides
    rerender(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy());

    // Manual supply change invalidates undo
    fireEvent.change(screen.getByLabelText("耗材"), { target: { value: "1" } });
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();

    // Match again, then manual setting edit invalidates undo
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("vendor-mode-standard"));
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
  });

  it("Blocker 6: discards late match response after manual edit during flight (2mm -> match -> 7mm -> stays 7mm)", async () => {
    const doc = makeDoc("monochrome");
    const resolvers: Array<(v: unknown) => void> = [];
    const onToast = vi.fn();
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT },
      {
        onToast,
        proposePrintConfiguration: vi.fn(
          () =>
            new Promise((resolve) => {
              resolvers.push(resolve);
            }) as never,
        ),
      },
    );

    render(
      <UnifiedPrintDialog
        open
        document={doc}
        title="迟到匹配"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    // Set margin_mm = 2 mm
    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    const marginInput = screen.getByLabelText("设备边距 (mm)") as HTMLInputElement;
    fireEvent.change(marginInput, { target: { value: "2" } });
    expect(marginInput.value).toBe("2");

    // Trigger auto-configure while response is pending
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(resolvers).toHaveLength(1));

    // Edit margin to 7 mm while match is still in flight
    fireEvent.change(marginInput, { target: { value: "7" } });
    expect(marginInput.value).toBe("7");

    // Late response arrives proposing 5 mm -> MUST be discarded completely
    resolvers[0]?.({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 5 },
      changes: [{ field: "margin_mm", from: 2, to: 5, reason: "匹配" }],
      warnings: [],
    });
    await new Promise((r) => setTimeout(r, 20));

    expect(marginInput.value).toBe("7");
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
    expect(onToast).not.toHaveBeenCalled();

    // Also discard late match response when user manually changes supply while waiting
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(resolvers).toHaveLength(2));
    const supplySelect = screen.getByLabelText("耗材") as HTMLSelectElement;
    fireEvent.change(supplySelect, { target: { value: "1" } });
    expect(supplySelect.value).toBe("1");

    resolvers[1]?.({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 3 },
      changes: [{ field: "expected_media_type", from: 1, to: null, reason: "匹配" }],
      warnings: [],
    });
    await new Promise((r) => setTimeout(r, 20));
    expect(supplySelect.value).toBe("1");
    expect(marginInput.value).toBe("7");
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
    expect(onToast).not.toHaveBeenCalled();
  });

  it("Blocker 6: keeps previous undo snapshot after a second no-op match, and discards stale match on printer switch / concurrent match / error", async () => {
    const doc = makeDoc("monochrome");
    const pending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> = [];
    const onToast = vi.fn();
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT, [PRINTER_EPSON.id]: CAPS_EPSON },
      {
        onToast,
        proposePrintConfiguration: vi.fn(
          () =>
            new Promise((resolve, reject) => {
              pending.push({ resolve, reject });
            }) as never,
        ),
      },
    );

    const renderWith = (printerId: string) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="连续匹配与切机"
        printers={[PRINTER_PT, PRINTER_EPSON]}
        selectedPrinterId={printerId}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />
    );

    const { rerender } = render(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    const marginInput = screen.getByLabelText("设备边距 (mm)") as HTMLInputElement;
    fireEvent.change(marginInput, { target: { value: "2" } });

    // 1. First match changes margin 2 -> 5
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(1));
    pending[0]?.resolve({
      apply_allowed: true,
      proposed_settings: { mode: "standard", expected_media_type: null, margin_mm: 5 },
      changes: [{ field: "margin_mm", from: 2, to: 5, reason: "匹配" }],
      warnings: [],
    });
    await waitFor(() => expect(marginInput.value).toBe("5"));
    expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy();

    // 2. Second match returns identical settings (no-op) -> MUST keep first undo snapshot
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(2));
    pending[1]?.resolve({
      apply_allowed: true,
      proposed_settings: { mode: "standard", expected_media_type: null, margin_mm: 5 },
      changes: [],
      warnings: [],
    });
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy();

    // Undo restores 2 mm from first match
    fireEvent.click(screen.getByTestId("auto-config-undo-btn"));
    expect(marginInput.value).toBe("2");
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();

    // 3. Switch printer while match is in flight (PT -> Epson -> PT) -> late PT response discarded
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(3));
    rerender(renderWith(PRINTER_EPSON.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-epson_labelworks")).toBeTruthy());
    rerender(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());
    onToast.mockClear();
    pending[2]?.resolve({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 9 },
      changes: [{ field: "margin_mm", from: 2, to: 9, reason: "迟到" }],
      warnings: [],
    });
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
    expect(onToast).not.toHaveBeenCalled();

    // 4. Concurrent match: request A started, then request B started; B resolves first, A resolves late -> A ignored
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(4));
    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(5));
    pending[4]?.resolve({
      apply_allowed: true,
      proposed_settings: { mode: "standard", expected_media_type: null, margin_mm: 4 },
      changes: [{ field: "margin_mm", from: null, to: 4, reason: "最新" }],
      warnings: [],
    });
    await waitFor(() => expect(screen.getByTestId("auto-config-undo-btn")).toBeTruthy());
    pending[3]?.reject(new Error("迟到报错"));
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByTestId("unified-print-action-error")).toBeNull();
    expect((screen.getByLabelText("设备边距 (mm)") as HTMLInputElement).value).toBe("4");
  });

  it("Row 7: preserves backend error category, http status, and occurredAt in print dialog NoticeBanners", async () => {
    const doc = makeDoc("monochrome");
    const makeTaggedError = (
      message: string,
      meta: { category?: string; http?: number; occurredAt?: number },
    ) => {
      const err = new Error(message) as Error & {
        category?: string;
        http?: number;
        occurredAt?: number;
      };
      err.category = meta.category;
      err.http = meta.http;
      err.occurredAt = meta.occurredAt;
      return err;
    };

    const capsErr = makeTaggedError("能力获取异常", {
      category: "session_expired",
      http: 401,
      occurredAt: 1730000100,
    });
    const previewErr = makeTaggedError("服务端预览异常", {
      category: "data_or_file_invalid",
      http: 400,
      occurredAt: 1730000200,
    });
    const submitErr = makeTaggedError("请求失败", {
      category: "not_logged_in",
      http: 401,
      occurredAt: 1730000300,
    });

    let previewFails = true;
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT },
      {
        getPrintCapabilities: vi.fn().mockRejectedValueOnce(capsErr).mockResolvedValue(CAPS_PT),
        // The dialog re-requests the preview whenever its inputs settle, so "fail once" would let a
        // background refresh clear the banner mid-assertion. Fail until the test flips the switch.
        previewPrint: vi.fn().mockImplementation(async () => {
          if (previewFails) throw previewErr;
          return makePreviewResponse();
        }),
        submitNativeJob: vi.fn().mockRejectedValue(submitErr),
      },
    );

    render(
      <UnifiedPrintDialog
        open
        document={doc}
        title="测试"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    // 1. Capabilities error preserves explicit category ("session_expired") & occurredAt
    const capsCard = await screen.findByTestId("vendor-options-error");
    const capsToggle = capsCard.querySelector("button[aria-expanded]") as HTMLButtonElement | null;
    expect(capsToggle).toBeTruthy();
    fireEvent.click(capsToggle as HTMLButtonElement);
    const capsDetail = capsCard.querySelector("[data-testid='notice-detail']");
    expect(capsDetail?.textContent).toContain("登录状态已失效");
    expect(capsDetail?.textContent).toContain("时间：2024-");

    // 2. Retry capabilities succeeds -> preview fails with explicit category ("data_or_file_invalid") & occurredAt
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    const previewBanner = await screen.findByTestId("preview-error");
    const previewToggle = screen.getByTestId("preview-error-toggle");
    fireEvent.click(previewToggle);
    const previewDetail = screen.getByTestId("preview-error-detail");
    expect(previewBanner.textContent).toContain("服务端预览异常");
    expect(previewDetail.textContent).toContain("不符合格式规则");
    expect(previewDetail.textContent).toContain("时间：2024-");

    // 3. Retry preview succeeds -> submit fails with explicit category ("not_logged_in") & occurredAt
    previewFails = false;
    fireEvent.click(screen.getByTestId("uprint-refresh-preview"));
    await waitFor(() =>
      expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    const actionBanner = await screen.findByTestId("unified-print-action-error");
    const actionToggle = screen.getByTestId("unified-print-action-error-toggle");
    fireEvent.click(actionToggle);
    const actionDetail = screen.getByTestId("unified-print-action-error-detail");
    expect(actionBanner.textContent).toContain("请求失败");
    expect(actionDetail.textContent).toContain("尚未登录");
    expect(actionDetail.textContent).toContain("时间：2024-");
  });
});
