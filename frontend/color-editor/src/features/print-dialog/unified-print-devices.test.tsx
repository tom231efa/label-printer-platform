// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n/index.ts";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { UnifiedPrintRangeSection } from "./UnifiedPrintRangeSection.tsx";
import {
  formatPrintDisplayLength,
  formatPrintUnitizedMmText,
  normalizePreviewErrorMessage,
} from "./unified-print-devices.ts";
import { useUnifiedPrintDialogController } from "./unified-print-dialog-hooks.ts";
import { buildInitialDraftSettings, evaluateDeviceDiagnostics } from "./unified-print-settings.ts";
import {
  CAPS_PT,
  CAPS_QL2_NOCUT,
  CAPS_VC500W,
  makeDoc,
  PRINTER_IPP,
  PRINTER_PT,
  PRINTER_QL2_NOCUT,
  PRINTER_VC500W,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

afterEach(cleanup);

const PRINTER_COVER_OPEN: UnifiedPrintPrinter = {
  ...PRINTER_PT,
  id: "pt-cover-open",
  name: "PT-P950NW 开盖",
  status: "stopped",
  capabilities: {
    device_state: {
      category: "stopped",
      label: "舱盖未关",
      severity: "error",
      blocking: true,
      recoverable_busy: false,
      issues: [{ code: "cover_open", label: "舱盖未关", severity: "error", action: "请关好舱盖" }],
    },
  },
};

const PRINTER_NO_MEDIA: UnifiedPrintPrinter = {
  ...PRINTER_PT,
  id: "pt-no-media",
  name: "PT-P950NW 缺纸",
  status: "stopped",
  capabilities: {
    loaded_media: { kind: "no_media", width_mm: 0, media_type: 0 },
    device_state: {
      category: "stopped",
      label: "未装标签带",
      severity: "error",
      blocking: true,
      recoverable_busy: false,
      issues: [
        { code: "no_media", label: "未装标签带", severity: "error", action: "请装入标签带" },
      ],
    },
  },
};

const CAPS_NO_MEDIA: UnifiedPrintCapabilities = {
  ...CAPS_PT,
  loaded_media: { kind: "no_media", width_mm: 0, media_type: 0, name: "无耗材" },
  default_settings: { ...CAPS_PT.default_settings, expected_media_type: 0 },
};

describe("Print dialog stopped/error status consistency (UF-02)", () => {
  it("never labels stopped devices as 已停用 or offline, and surfaces the true blocking reason", () => {
    expect(t("uPrint.status.stopped")).toBe("停机");

    const doc = makeDoc("monochrome");
    const draft = buildInitialDraftSettings(PRINTER_COVER_OPEN, CAPS_PT, doc);

    const coverDiags = evaluateDeviceDiagnostics({
      printer: PRINTER_COVER_OPEN,
      capabilities: CAPS_PT,
      doc,
      draft,
    });
    expect(coverDiags.some((d) => d.key === "uPrint.warn.offline")).toBe(false);
    expect(coverDiags.some((d) => d.severity === "error" && d.text === "舱盖未关")).toBe(true);

    const noMediaDraft = buildInitialDraftSettings(PRINTER_NO_MEDIA, CAPS_NO_MEDIA, doc);
    expect(noMediaDraft.expected_media_type).toBeNull();
    const noMediaDiags = evaluateDeviceDiagnostics({
      printer: PRINTER_NO_MEDIA,
      capabilities: CAPS_NO_MEDIA,
      doc,
      draft: noMediaDraft,
    });
    expect(noMediaDiags.some((d) => d.key === "uPrint.warn.offline")).toBe(false);
    expect(noMediaDiags.some((d) => d.severity === "error" && d.text === "未装标签带")).toBe(true);
    expect(normalizePreviewErrorMessage("不支持该耗材类型", PRINTER_NO_MEDIA, CAPS_NO_MEDIA)).toBe(
      "未装标签带",
    );
  });

  it("renders real stopped status in device dropdown and avoids duplicating preview error in diagnostics", () => {
    const doc = makeDoc("monochrome");
    const draft = buildInitialDraftSettings(PRINTER_COVER_OPEN, CAPS_PT, doc);
    const diags = evaluateDeviceDiagnostics({
      printer: PRINTER_COVER_OPEN,
      capabilities: CAPS_PT,
      doc,
      draft,
    });

    render(
      <>
        <UnifiedPrintRangeSection
          doc={doc}
          printers={[PRINTER_COVER_OPEN, PRINTER_NO_MEDIA]}
          selectedPrinterId={PRINTER_COVER_OPEN.id}
          syncing={false}
          busy={false}
          maxCopies={100}
          downgradeTargetMode={null}
          hasPendingSubmission={false}
          range={{
            copies: 1,
            range_mode: "all",
            row_start: 1,
            row_end: null,
            range_every: 1,
            include_hidden: false,
            copies_column: "",
            serial_count: 1,
            reset_after_print: true,
            reset_per_record: false,
            auto_row_length: false,
            job_title: "t",
          }}
          activeResume={null}
          onSelectPrinter={vi.fn()}
          onRangeChange={vi.fn()}
          onClearResume={vi.fn()}
        />
        <UnifiedPrintPreviewPane
          doc={doc}
          preview={null}
          loading={false}
          error="舱盖未关"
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
          diagnostics={diags}
          monoComparePair={null}
          onRetryPreview={vi.fn()}
          onOpenTiling={vi.fn()}
          onOpenResume={vi.fn()}
          onMatchDevice={vi.fn()}
          onToggleMonoCompare={vi.fn()}
        />
      </>,
    );

    const select = screen.getByTestId("uprint-device-select");
    fireEvent.click(select);
    const optionTexts = screen.getAllByRole("option").map((o) => o.textContent ?? "");
    expect(optionTexts.join(" | ")).not.toContain("已停用");
    expect(optionTexts[0]).toContain("舱盖未关");
    expect(optionTexts[1]).toContain("未装标签带");

    expect(screen.getByTestId("preview-error").textContent).toContain("舱盖未关");
    // Must not duplicate the identical "舱盖未关" alert or show "设备离线" below preview stage
    const diagHost = screen.queryByTestId("preview-diagnostics");
    expect(diagHost?.textContent ?? "").not.toContain("设备离线");
    expect(diagHost?.textContent ?? "").not.toContain("舱盖未关");
  });
});

describe("Print dialog device sorting and filtering (UF-09)", () => {
  it("excludes disabled and raw_tcp devices and sorts ready native printers before busy, stopped, and offline", () => {
    const doc = makeDoc("monochrome");
    const offlinePrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-offline",
      name: "离线机",
      status: "offline",
    };
    const busyPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-busy",
      name: "忙碌机",
      status: "busy",
    };
    const agentBusyPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-agent-busy",
      name: "代理繁忙机",
      status: "agent_busy",
    };
    const readyWarnPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-ready-warn",
      name: "低余量就绪机",
      status: "ready",
      capabilities: { warnings: ["耗材余量偏低"] },
    };
    const readyCleanPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-ready-clean",
      name: "正常就绪机",
      status: "ready",
    };
    const rawTcpPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-raw",
      name: "原始端口机",
      adapter: "raw_tcp",
      status: "ready",
    };
    const disabledPrinter: UnifiedPrintPrinter = {
      ...PRINTER_PT,
      id: "p-disabled",
      name: "停用机",
      enabled: false,
      status: "ready",
    };
    const ippReady: UnifiedPrintPrinter = {
      ...PRINTER_IPP,
      id: "p-ipp",
      name: "通用 IPP",
      status: "ready",
    };

    render(
      <UnifiedPrintRangeSection
        doc={doc}
        printers={[
          offlinePrinter,
          PRINTER_COVER_OPEN,
          rawTcpPrinter,
          disabledPrinter,
          busyPrinter,
          ippReady,
          agentBusyPrinter,
          readyWarnPrinter,
          readyCleanPrinter,
        ]}
        selectedPrinterId={readyCleanPrinter.id}
        syncing={false}
        busy={false}
        maxCopies={100}
        downgradeTargetMode={null}
        hasPendingSubmission={false}
        range={{
          copies: 1,
          range_mode: "all",
          row_start: 1,
          row_end: null,
          range_every: 1,
          include_hidden: false,
          copies_column: "",
          serial_count: 1,
          reset_after_print: true,
          reset_per_record: false,
          auto_row_length: false,
          job_title: "t",
        }}
        activeResume={null}
        onSelectPrinter={vi.fn()}
        onRangeChange={vi.fn()}
        onClearResume={vi.fn()}
      />,
    );

    const select = screen.getByTestId("uprint-device-select");
    fireEvent.click(select);
    const ids = screen.getAllByRole("option").map((o) => o.getAttribute("data-printer-id"));
    expect(ids).toEqual([
      "p-ready-clean",
      "p-ready-warn",
      "p-agent-busy",
      "p-ipp",
      "p-busy",
      "pt-cover-open",
      "p-offline",
    ]);
    expect(ids).not.toContain("p-raw");
    expect(ids).not.toContain("p-disabled");
  });
});

describe("Print dialog remaining supply and multi-page estimated consumption (P-10)", () => {
  it("displays remaining roll length for VC-500W and remaining percent for QL2", () => {
    const doc = makeDoc("full_color", { width_mm: 85, height_mm: 50, dpi: 313 });
    const vcCaps: UnifiedPrintCapabilities = {
      ...CAPS_VC500W,
      loaded_roll: {
        nominal_width_mm: 50,
        remain_inches: 11.811,
        low_media_warning: true,
      },
      low_media_warning: true,
    };

    const { rerender } = render(
      <UnifiedPrintRangeSection
        doc={doc}
        printers={[PRINTER_VC500W, PRINTER_QL2_NOCUT]}
        selectedPrinterId={PRINTER_VC500W.id}
        capabilities={vcCaps}
        unit="mm"
        syncing={false}
        busy={false}
        maxCopies={99}
        downgradeTargetMode={null}
        hasPendingSubmission={false}
        range={{
          copies: 1,
          range_mode: "all",
          row_start: 1,
          row_end: null,
          range_every: 1,
          include_hidden: false,
          copies_column: "",
          serial_count: 1,
          reset_after_print: true,
          reset_per_record: false,
          auto_row_length: false,
          job_title: "vc",
        }}
        activeResume={null}
        onSelectPrinter={vi.fn()}
        onRangeChange={vi.fn()}
        onClearResume={vi.fn()}
      />,
    );

    const vcRemain = screen.getByTestId("uprint-supply-remain");
    expect(vcRemain.textContent).toContain("50 mm");
    expect(vcRemain.textContent).toContain("余 30 cm");

    // Switch to QL2 reporting remaining_percent
    const ql2Caps = {
      ...CAPS_QL2_NOCUT,
      remaining_percent: 62.5,
    } as unknown as UnifiedPrintCapabilities;
    rerender(
      <UnifiedPrintRangeSection
        doc={makeDoc("monochrome")}
        printers={[PRINTER_VC500W, PRINTER_QL2_NOCUT]}
        selectedPrinterId={PRINTER_QL2_NOCUT.id}
        capabilities={ql2Caps}
        unit="mm"
        syncing={false}
        busy={false}
        maxCopies={99}
        downgradeTargetMode={null}
        hasPendingSubmission={false}
        range={{
          copies: 1,
          range_mode: "all",
          row_start: 1,
          row_end: null,
          range_every: 1,
          include_hidden: false,
          copies_column: "",
          serial_count: 1,
          reset_after_print: true,
          reset_per_record: false,
          auto_row_length: false,
          job_title: "ql2",
        }}
        activeResume={null}
        onSelectPrinter={vi.fn()}
        onRangeChange={vi.fn()}
        onClearResume={vi.fn()}
      />,
    );

    const ql2Remain = screen.getByTestId("uprint-supply-remain");
    expect(ql2Remain.textContent).toContain("余 62.5%");
  });

  it("shows total estimated consumption chip in preview footer for multi-page jobs", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 360 });
    const draft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_PT.id,
      adapter: "brother_raster",
      totalSourcePages: 1,
      totalOutputPages: 20,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 300,
          heightPx: 120,
          widthMm: 60,
          heightMm: 22.58,
          finalLengthMm: 64,
          deviceMarginMm: 2,
          hasDeviceMargin: true,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: Array.from({ length: 20 }, () => 0),
      cutAfter: Array.from({ length: 20 }, () => true),
      halfCutAfter: Array.from({ length: 20 }, () => false),
      warnings: [],
      profile: null,
      effectiveSettings: { mode: "standard", cut_mode: "each_label" },
      schedulingSummary: null,
      dispatchMode: "fixed",
      autoDistribute: false,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
      plan: {
        usesCopiesColumn: false,
        copiesColumn: "",
        uniformCopies: 20,
        recordCount: 1,
        uniqueEntries: [],
        sourceSlots: [],
        totalSourcePages: 1,
        totalOutputPages: 20,
        serialStepsConsumed: 0,
        resetAfterPrint: false,
        resetPerRecord: false,
      },
      nextSequence: null,
    };

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
        unit="mm"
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

    // 20 pages * 64 mm = 1280 mm = 1.28 m
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材 1.28 m");
  });
});

describe("Print dialog single-device sync forwarding (UF-10)", () => {
  it("passes selectedPrinterId to host.syncPrinters and falls back to undefined when none selected", async () => {
    const syncPrinters = vi.fn(async () => {});
    const host = {
      getPrintCapabilities: vi.fn(async () => CAPS_PT),
      previewPrint: vi.fn(async () => {
        throw new Error("skip");
      }),
      submitNativeJob: vi.fn(),
      syncPrinters,
    };
    const doc = makeDoc("monochrome");

    const { result, rerender } = renderHook(
      ({ selectedId }: { selectedId: string | null }) =>
        useUnifiedPrintDialogController({
          open: false,
          document: doc,
          printers: [PRINTER_PT],
          selectedPrinterId: selectedId,
          onSelectPrinter: vi.fn(),
          host,
          onClose: vi.fn(),
        }),
      { initialProps: { selectedId: PRINTER_PT.id as string | null } },
    );

    await act(async () => {
      await result.current.handleSync();
    });
    expect(syncPrinters).toHaveBeenCalledWith(
      PRINTER_PT.id,
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );

    rerender({ selectedId: null });
    await act(async () => {
      await result.current.handleSync();
    });
    expect(syncPrinters).toHaveBeenLastCalledWith(
      undefined,
      expect.objectContaining({ signal: expect.any(AbortSignal) }),
    );
  });
});

describe("Preview physical print-area annotation (UF-25)", () => {
  it("annotates physical size with 打印区 prefix and margin tooltip when trimmed by device margins", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 22.58, dpi: 360 });
    const draft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_PT.id,
      adapter: "brother_raster",
      totalSourcePages: 1,
      totalOutputPages: 1,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 822,
          heightPx: 320,
          widthMm: 56,
          heightMm: 22.58,
          finalLengthMm: 60,
          deviceMarginMm: 2,
          hasDeviceMargin: true,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0],
      cutAfter: [true],
      halfCutAfter: [false],
      warnings: [],
      profile: null,
      effectiveSettings: { mode: "standard", cut_mode: "each_label" },
      schedulingSummary: null,
      dispatchMode: "fixed",
      autoDistribute: false,
      splitPlan: null,
      variants: [],
      groupRejections: {},
      nativeRequest: null,
      batchRequest: null,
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
    };

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
        unit="mm"
        preview={preview}
        loading={false}
        error={null}
        settings={draft}
        tiling={{
          enabled: false,
          width_mm: 60,
          height_mm: 22.5,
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

    const sizeBadge = screen.getByTestId("preview-physical-size");
    expect(sizeBadge.textContent).toBe("打印区 56 × 22.58 mm");
    expect(sizeBadge.getAttribute("title")).toContain("60 mm");
    expect(sizeBadge.getAttribute("title")).toContain("2 mm");
  });
});

describe("Print dialog color wording unification (UF-28)", () => {
  it("uses 黑白 / 黑红 / 彩色 consistently across print dialog labels and warnings", () => {
    expect(t("uPrint.colorMode.monochrome")).toBe("黑白");
    expect(t("uPrint.colorMode.bicolor_black_red")).toBe("黑红");
    expect(t("uPrint.colorMode.full_color")).toBe("彩色");
    expect(t("uPrint.warn.bicolorNeed62")).toBe("黑红需 62 mm 卷");
  });

  it("pins print-dialog formatPrintDisplayLength and formatPrintUnitizedMmText outputs", () => {
    for (const [mm, expectedMm, expectedIn] of [
      [0, "0", "0"],
      [-0.001, "0", "0"],
      [Number.NaN, "0", "0"],
      [17.999999999999996, "18", "0.709"],
      [25.4, "25.4", "1"],
      [22.58, "22.58", "0.889"],
    ] as const) {
      expect(formatPrintDisplayLength(mm, "mm")).toBe(expectedMm);
      expect(formatPrintDisplayLength(mm, "in")).toBe(expectedIn);
    }
    expect(formatPrintUnitizedMmText("12 × 60 mm", "in")).toBe("0.472 × 2.362 in");
    expect(formatPrintUnitizedMmText("标称 24 mm · 可打印 20.32 mm · 300 DPI", "in")).toBe(
      "标称 0.945 in · 可打印 0.8 in · 300 DPI",
    );
  });
});
