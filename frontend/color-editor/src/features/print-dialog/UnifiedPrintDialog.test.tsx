// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnifiedDocument } from "../../model/index.ts";

const mockExportUnifiedPages = vi.fn();
const mockExportUnifiedPage = vi.fn();
const mockExportUnifiedPng = vi.fn();
const mockExportUnifiedPdf = vi.fn();
const mockExportUnifiedJson = vi.fn();

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: (...args: unknown[]) => mockExportUnifiedPages(...args),
    exportUnifiedPage: (...args: unknown[]) => mockExportUnifiedPage(...args),
    exportUnifiedPng: (...args: unknown[]) => mockExportUnifiedPng(...args),
    exportUnifiedPdf: (...args: unknown[]) => mockExportUnifiedPdf(...args),
    exportUnifiedJson: (...args: unknown[]) => mockExportUnifiedJson(...args),
  };
});

import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_QL2_NOCUT,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_IPP,
  PRINTER_PT,
  PRINTER_PT_PEER,
  PRINTER_QL_BICOLOR,
  PRINTER_QL2_NOCUT,
  PRINTER_TDRJ,
  PRINTER_VC500W,
  SAMPLE_RECOVERY_OPTIONS,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintHostServices,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

function setupDefaultExportMocks() {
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
  mockExportUnifiedPng.mockResolvedValue({
    blob: new Blob(["png"]),
    filename: "label.png",
    widthPx: 300,
    heightPx: 120,
    widthMm: 60,
    heightMm: 24,
    colorMode: "monochrome",
    warnings: [],
  });
  mockExportUnifiedPdf.mockResolvedValue({
    blob: new Blob(["pdf"]),
    filename: "label.pdf",
    pageCount: 1,
    colorMode: "monochrome",
    pdfColorMode: "monochrome",
    warnings: [],
  });
  mockExportUnifiedJson.mockReturnValue({
    blob: new Blob(["{}"]),
    json: "{}",
    filename: "label.json",
  });
}

function makeMockHost(
  capsMap: Record<string, UnifiedPrintCapabilities>,
  overrides?: Partial<UnifiedPrintHostServices>,
): UnifiedPrintHostServices {
  return {
    getPrintCapabilities: vi.fn(async (id: string) => {
      const found = capsMap[id];
      if (!found) throw new Error("NO_CAPS");
      return found;
    }),
    previewPrint: vi.fn(async (input) => {
      const printerId = input.printer_id;
      const pages = input.pages_base64.length > 0 ? [...input.pages_base64] : [TINY_PNG_BASE64];
      const copies = input.copies ?? 1;
      const candidates = input.candidate_printer_ids ? [...input.candidate_printer_ids] : [];
      const isPool = candidates.length > 0;
      const total = pages.length * copies;
      const order = Array.from({ length: total }, (_, idx) => idx % pages.length);
      const fp = "a".repeat(64);
      const profile = capsMap[printerId]?.modes[0] ?? CAPS_PT.modes[0];
      return {
        source_pages: pages.map((png) => ({ png_base64: png, width: 300, height: 120 })),
        output_order: order,
        cut_after: order.map(() => true),
        half_cut_after: order.map(() => false),
        half_cut_requested: false,
        profile,
        priority: input.priority ?? 50,
        warnings: [],
        effective_settings: input.settings ?? {
          mode: "standard",
          cut_mode: "each_label",
        },
        media_signature: "sig-pt-24-white",
        target_fingerprint: fp,
        dispatch_mode: isPool ? "pool" : "fixed",
        auto_distribute: false,
        scheduling: {
          reason: isPool ? "打印池已就绪" : "单机打印",
          strategy: input.scheduling_strategy ?? "model_and_media",
          selected_printer_id: printerId,
          targets: isPool
            ? [printerId, ...candidates].map((pid) => ({
                printer_id: pid,
                target_fingerprint: fp,
                media_signature: "sig-pt-24-white",
              }))
            : [],
          candidates: [printerId, ...candidates].map((pid) => ({
            printer_id: pid,
            name: pid,
            eligible: true,
            reasons: [],
            queue_pages: 0,
          })),
        },
        ...(input.split
          ? {
              split_plan: {
                total_pages: total,
                split_active: true,
                segments: [
                  {
                    segment_index: 0,
                    printer_id: printerId,
                    name: "PT-P950NW-1",
                    variant_id: "primary",
                    page_start: 1,
                    page_end: 1,
                    page_count: 1,
                    queue_pages_before: 0,
                    queue_pages_after: 1,
                    cut_after: [true],
                    half_cut_after: [false],
                  },
                  {
                    segment_index: 1,
                    printer_id: candidates[0] ?? "pt-2",
                    name: "PT-P950NW-2",
                    variant_id: "primary",
                    page_start: 2,
                    page_end: 2,
                    page_count: 1,
                    queue_pages_before: 1,
                    queue_pages_after: 2,
                    cut_after: [true],
                    half_cut_after: [false],
                  },
                ],
              },
            }
          : {}),
      } as never;
    }),
    submitNativeJob: vi.fn(async () => ({
      job: {
        id: "job-1",
        printer_id: "pt-1",
        name: "Test",
        document_format: "application/vnd.label-printer.native",
        copies: 1,
        status: "queued",
        created_at: 1,
        updated_at: 1,
        payload_sha256: "0".repeat(64),
        payload_bytes: 16,
      },
      created: true,
    })),
    submitBatchJobs: vi.fn(async () => ({
      jobs: [
        {
          id: "batch-j1",
          printer_id: "ipp-1",
          name: "Test",
          document_format: "application/pdf",
          copies: 1,
          status: "queued",
          created_at: 1,
          updated_at: 1,
          payload_sha256: "0".repeat(64),
          payload_bytes: 16,
        },
      ],
      created: true,
    })),
    setPrinterRollMediaKind: vi.fn(async () => PRINTER_QL_BICOLOR as never),
    proposePrintConfiguration: vi.fn(async () => ({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution" },
      changes: [],
      warnings: [],
    })),
    matchDesign: vi.fn(async () => ({ selected_printer_id: "pt-2", candidates: [] })),
    getJobRecoveryOptions: vi.fn(async () => SAMPLE_RECOVERY_OPTIONS),
    recoverJob: vi.fn(async () => ({ created: true })),
    resolveJob: vi.fn(async () => ({ id: "job-rec-1", status: "completed" })),
    exportPdf: vi.fn(async () => ({ pdf_base64: TINY_PNG_BASE64, pages: 1 })),
    syncPrinters: vi.fn(async () => {}),
    onToast: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("UnifiedPrintDialog", () => {
  it("renders empty printer list with only Sync action button and zero empty-state copy", () => {
    setupDefaultExportMocks();
    const host = makeMockHost({});
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[]}
        selectedPrinterId={null}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    expect(screen.getByTestId("empty-printers-actions")).toBeTruthy();
    expect(screen.queryByText(/暂无/)).toBeNull();
  });

  it("renders Brother PT with pool/split panel, submits source_ref with editor_kind=unified, and exports via P5-1", async () => {
    setupDefaultExportMocks();
    const host = makeMockHost({ "pt-1": CAPS_PT, "pt-2": CAPS_PT });
    const onSubmitted = vi.fn();
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        title="机柜标签"
        printers={[PRINTER_PT, PRINTER_PT_PEER]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        templateId="tpl-1"
        draftId="draft-1"
        onSubmitted={onSubmitted}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy();
    expect(screen.getByTestId("pool-split-panel")).toBeTruthy();

    // Toggle peer candidate via ToggleSwitch and wait for pool preview refresh to settle
    const peerToggle = screen.getByTestId("pool-candidate-pt-2");
    expect(peerToggle.getAttribute("role")).toBe("switch");
    fireEvent.click(peerToggle);
    await waitFor(() => expect(screen.getByTestId("pool-split-toggle")).toBeTruthy());
    await waitFor(() => {
      const btn = screen.getByTestId("uprint-submit-btn") as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
    });

    // Submit native print job
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(host.submitNativeJob).toHaveBeenCalledTimes(1));
    const submittedPayload = vi.mocked(host.submitNativeJob).mock.calls[0]?.[0];
    expect(submittedPayload?.dispatch_mode).toBe("pool");
    expect(submittedPayload?.source_ref).toEqual({
      source_kind: "editor",
      editor_kind: "unified",
      template_id: "tpl-1",
      draft_id: "draft-1",
    });
    expect(onSubmitted).toHaveBeenCalledTimes(1);

    // Export PNG/PDF/JSON via P5-1
    fireEvent.click(screen.getByTestId("uprint-export-png"));
    await waitFor(() => expect(mockExportUnifiedPng).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByTestId("uprint-export-pdf"));
    await waitFor(() => expect(mockExportUnifiedPdf).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByTestId("uprint-export-json"));
    await waitFor(() => expect(mockExportUnifiedJson).toHaveBeenCalledTimes(1));
  });

  it("renders vendor-specific panels and hides unsupported options across QL, QL2, TD/RJ, FBPL, VC-500W, Epson, IPP", async () => {
    setupDefaultExportMocks();
    const cases: Array<{
      readonly printer: UnifiedPrintPrinter;
      readonly caps?: UnifiedPrintCapabilities;
      readonly doc: UnifiedDocument;
      readonly expectTestId: string;
      readonly absentTestId?: string;
    }> = [
      {
        printer: PRINTER_QL_BICOLOR,
        caps: CAPS_QL_BICOLOR,
        doc: makeDoc("bicolor_black_red"),
        expectTestId: "ql-roll-confirm",
        absentTestId: "pool-split-panel",
      },
      {
        printer: PRINTER_QL2_NOCUT,
        caps: CAPS_QL2_NOCUT,
        doc: makeDoc("monochrome"),
        expectTestId: "ql2-custom-record-input",
        absentTestId: "vendor-cut-controls",
      },
      {
        printer: PRINTER_TDRJ,
        caps: CAPS_TDRJ,
        doc: makeDoc("monochrome"),
        expectTestId: "vendor-tdrj-fields",
        absentTestId: "pool-split-panel",
      },
      {
        printer: PRINTER_FBPL,
        caps: CAPS_FBPL,
        doc: makeDoc("monochrome"),
        expectTestId: "vendor-fbpl-fields",
        absentTestId: "vendor-mode-field",
      },
      {
        printer: PRINTER_VC500W,
        caps: CAPS_VC500W,
        doc: makeDoc("full_color"),
        expectTestId: "vendor-vc500w-fields",
        absentTestId: "open-tiling-modal-btn",
      },
      {
        printer: PRINTER_EPSON,
        caps: CAPS_EPSON,
        doc: makeDoc("monochrome"),
        expectTestId: "epson-drop-stop-toggle",
      },
      {
        printer: PRINTER_IPP,
        doc: makeDoc("monochrome"),
        expectTestId: "vendor-ipp-panel",
        absentTestId: "pool-split-panel",
      },
    ];

    for (const c of cases) {
      const host = makeMockHost(c.caps ? { [c.printer.id]: c.caps } : {});
      const { unmount } = render(
        <UnifiedPrintDialog
          open
          document={c.doc}
          printers={[c.printer]}
          selectedPrinterId={c.printer.id}
          onSelectPrinter={vi.fn()}
          host={host}
          onClose={vi.fn()}
        />,
      );
      await waitFor(() => expect(screen.getByTestId(c.expectTestId)).toBeTruthy());
      if (c.absentTestId) {
        expect(screen.queryByTestId(c.absentTestId)).toBeNull();
      }
      unmount();
    }
  });

  it("delegates pre-print color downgrade to outer callback and resumes submit after outer confirms", async () => {
    setupDefaultExportMocks();
    const host = makeMockHost({ "pt-1": CAPS_PT });
    let pendingCommit: (() => void) | undefined;
    const onRequestColorDowngrade = vi.fn((_target, options) => {
      pendingCommit = options?.onCommitTarget;
      return { status: "pending_downgrade" as const };
    });

    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("full_color")}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onRequestColorDowngrade={onRequestColorDowngrade}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("color-downgrade-banner")).toBeTruthy());
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    expect(onRequestColorDowngrade).toHaveBeenCalledWith(
      { maxMode: "monochrome", label: "PT-P950NW-1" },
      expect.objectContaining({ trigger: "print" }),
    );
    expect(host.submitNativeJob).not.toHaveBeenCalled();

    // Simulate outer color-mode controller confirming downgrade and updating doc.color_mode
    pendingCommit?.();
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onRequestColorDowngrade={onRequestColorDowngrade}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(host.submitNativeJob).toHaveBeenCalledTimes(1));
  });

  it("supports TileSelectModal 2D tile selection and ResumeCutModal cut-phase continuation", async () => {
    setupDefaultExportMocks();
    const host = makeMockHost({ "pt-1": CAPS_PT });
    const rows = Array.from({ length: 10 }, (_, idx) => ({
      sourceIndex: idx,
      row: { Name: `Item-${idx + 1}` },
      values: [`Item-${idx + 1}`],
      marked: idx < 3,
      visible: true,
      hidden: false,
      viewIndex: idx,
      displayRowNumber: idx + 1,
    }));
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome", { width_mm: 120, height_mm: 48 })}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={host}
        dataInput={{
          dataView: {
            allRows: rows,
            visibleRows: rows,
            hiddenCount: 0,
            markedCount: 3,
            markedVisibleCount: 3,
            activeFilters: [],
            activeSorts: [],
          },
          columns: ["Name"],
          previewRow: 0,
          currentRow: rows[0]?.row,
        }}
        initialRecoveryOptions={SAMPLE_RECOVERY_OPTIONS}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("open-tiling-modal-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("open-tiling-modal-btn"));
    expect(screen.getByTestId("tile-select-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("tile-enable-toggle"));
    fireEvent.change(screen.getByTestId("tile-width-input"), { target: { value: "60" } });
    fireEvent.change(screen.getByTestId("tile-height-input"), { target: { value: "18" } });
    await waitFor(() => expect(screen.getByTestId("tile-grid")).toBeTruthy());
    fireEvent.click(screen.getByTestId("tile-apply-btn"));

    // Open ResumeCutModal and apply remaining range + cut_first_group_n to editor dialog
    fireEvent.click(screen.getByTestId("open-resume-modal-btn"));
    expect(screen.getByTestId("resume-cut-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("resume-apply-editor-btn"));
    await waitFor(() => expect(screen.getByTestId("active-resume-banner")).toBeTruthy());
  });

  it("submits IPP batch job via POST /api/jobs/batch and surfaces pending retry/discard on failure", async () => {
    setupDefaultExportMocks();
    const host = makeMockHost({});
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_IPP]}
        selectedPrinterId="ipp-1"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(host.submitBatchJobs).toHaveBeenCalledTimes(1));
    cleanup();

    // Verify pending retry & discard banner on native submission failure
    const failingHost = makeMockHost(
      { "pt-1": CAPS_PT },
      {
        submitNativeJob: vi
          .fn()
          .mockRejectedValueOnce(new Error("TEMP_NET_ERR"))
          .mockResolvedValueOnce({ job: { id: "job-retry-1" }, created: true } as never),
      },
    );
    render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_PT]}
        selectedPrinterId="pt-1"
        onSelectPrinter={vi.fn()}
        host={failingHost}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(screen.getByTestId("pending-submission-banner")).toBeTruthy());
    fireEvent.click(screen.getByTestId("pending-retry-btn"));
    await waitFor(() => expect(failingHost.submitNativeJob).toHaveBeenCalledTimes(2));
  });

  it("renders Epson die-cut alignment sliders when supported, submits edited offsets, and hides/resets when unsupported (F4-2)", async () => {
    setupDefaultExportMocks();
    const dieCutCaps: UnifiedPrintCapabilities = {
      ...CAPS_EPSON,
      fields: {
        ...CAPS_EPSON.fields,
        die_cut_width_offset: {
          supported: true,
          group: "模切标签对齐",
          label: "标签带宽度方向",
          min: -4,
          max: 4,
          step: 2,
          default: 0,
        },
        die_cut_length_offset: {
          supported: true,
          group: "模切标签对齐",
          label: "标签带长度方向",
          min: -5,
          max: 5,
          step: 1,
          default: 0,
        },
      },
    };
    const epsonContPrinter: UnifiedPrintPrinter = {
      ...PRINTER_EPSON,
      id: "epson-cont",
      name: "LW-Z5000 连续",
    };

    const host = makeMockHost({
      [PRINTER_EPSON.id]: dieCutCaps,
      [epsonContPrinter.id]: CAPS_EPSON,
    });

    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_EPSON, epsonContPrinter]}
        selectedPrinterId={PRINTER_EPSON.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    // 1. With capability: group and both sliders appear with backend min/max/step and default 0
    await waitFor(() => expect(screen.getByTestId("epson-die-cut-alignment-group")).toBeTruthy());
    expect(screen.getByTestId("epson-die-cut-alignment-group").textContent).toContain(
      "模切标签对齐",
    );
    const widthSlider = screen.getByTestId("epson-die-cut-width-slider") as HTMLInputElement;
    const lengthSlider = screen.getByTestId("epson-die-cut-length-slider") as HTMLInputElement;
    expect(widthSlider.min).toBe("-4");
    expect(widthSlider.max).toBe("4");
    expect(widthSlider.step).toBe("2");
    expect(widthSlider.value).toBe("0");
    expect(screen.getByTestId("epson-die-cut-width-value").textContent).toBe("0");
    expect(lengthSlider.min).toBe("-5");
    expect(lengthSlider.max).toBe("5");
    expect(lengthSlider.step).toBe("1");
    expect(lengthSlider.value).toBe("0");
    expect(screen.getByTestId("epson-die-cut-length-value").textContent).toBe("0");

    // 2. Adjust both sliders -> displayed values update and enter submitted native job settings
    fireEvent.change(widthSlider, { target: { value: "2" } });
    fireEvent.change(lengthSlider, { target: { value: "-3" } });
    expect(screen.getByTestId("epson-die-cut-width-value").textContent).toBe("+2");
    expect(screen.getByTestId("epson-die-cut-length-value").textContent).toBe("-3");

    await waitFor(() => {
      const calls = vi.mocked(host.previewPrint).mock.calls;
      const last = calls[calls.length - 1]?.[0]?.settings as Record<string, unknown> | undefined;
      expect(last?.die_cut_width_offset).toBe(2);
      expect(last?.die_cut_length_offset).toBe(-3);
    });

    await waitFor(() => {
      const btn = screen.getByTestId("uprint-submit-btn") as HTMLButtonElement;
      expect(btn.disabled).toBe(false);
    });
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(host.submitNativeJob).toHaveBeenCalledTimes(1));
    const submitted = vi.mocked(host.submitNativeJob).mock.calls[0]?.[0]?.settings as Record<
      string,
      unknown
    >;
    expect(submitted.die_cut_width_offset).toBe(2);
    expect(submitted.die_cut_length_offset).toBe(-3);

    // 2b. Reset button restores both offsets back to backend defaults (0)
    fireEvent.click(screen.getByTestId("epson-die-cut-reset-btn"));
    expect(screen.getByTestId("epson-die-cut-width-value").textContent).toBe("0");
    expect(screen.getByTestId("epson-die-cut-length-value").textContent).toBe("0");
    expect(screen.queryByTestId("epson-die-cut-reset-btn")).toBeNull();

    // Re-adjust to non-zero before switching printer to verify switch cleans up
    fireEvent.change(widthSlider, { target: { value: "2" } });
    expect(screen.getByTestId("epson-die-cut-width-value").textContent).toBe("+2");

    // 3. Switch to Epson without die-cut alignment capability -> hides group and omits offsets
    rerender(
      <UnifiedPrintDialog
        open
        document={makeDoc("monochrome")}
        printers={[PRINTER_EPSON, epsonContPrinter]}
        selectedPrinterId={epsonContPrinter.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.queryByTestId("epson-die-cut-alignment-group")).toBeNull());
    await waitFor(() => {
      const calls = vi.mocked(host.previewPrint).mock.calls;
      const last = calls[calls.length - 1]?.[0];
      expect(last?.printer_id).toBe(epsonContPrinter.id);
      const settings = last?.settings as Record<string, unknown> | undefined;
      expect(settings?.die_cut_width_offset).toBeUndefined();
      expect(settings?.die_cut_length_offset).toBeUndefined();
    });
  });

  it("B-5: refreshes selected device status once on open and sends only one preview request despite parent re-renders", async () => {
    setupDefaultExportMocks();
    const doc = makeDoc("monochrome");
    const stalePrinter = {
      ...PRINTER_PT,
      status: "online",
      online: true,
      last_error: null as string | null,
    };
    const faultedPrinter = {
      ...PRINTER_PT,
      status: "online",
      online: true,
      last_error: "舱盖未关",
      capabilities: {
        device_state: {
          category: "stopped",
          label: "舱盖未关",
          severity: "error",
          blocking: true,
        },
      },
    };

    let currentPrinters = [stalePrinter];
    let triggerRerender: (() => void) | null = null;
    const syncPrinters = vi.fn(async () => {
      await new Promise((resolve) => setTimeout(resolve, 15));
      currentPrinters = [faultedPrinter];
      triggerRerender?.();
    });
    const host = makeMockHost({ [PRINTER_PT.id]: CAPS_PT }, { syncPrinters });

    const renderDialog = (extra?: { draftId?: string | null }) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="测试标签"
        printers={[...currentPrinters]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        draftId={extra?.draftId ?? null}
        dataInput={{ dataView: null, columns: [], previewRow: 0, currentRow: {} }}
        onSettingsChange={() => {
          triggerRerender?.();
        }}
        onClose={vi.fn()}
      />
    );

    const { rerender } = render(renderDialog());
    triggerRerender = () => {
      rerender(renderDialog({ draftId: "draft-autosaved" }));
    };

    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    // Wait well past the 60ms preview debounce to catch any delayed duplicate requests
    await new Promise((resolve) => setTimeout(resolve, 180));

    // 1. Selected device status was refreshed once silently on dialog open
    expect(syncPrinters).toHaveBeenCalledTimes(1);
    expect(syncPrinters).toHaveBeenCalledWith(
      PRINTER_PT.id,
      expect.objectContaining({ silent: true, signal: expect.any(AbortSignal) }),
    );

    // 2. Dropdown reflects the refreshed faulted status instead of stale "就绪"
    const deviceSelect = screen.getByTestId("uprint-device-select");
    expect(deviceSelect.textContent).not.toContain("就绪");
    expect(deviceSelect.textContent).toContain("舱盖未关");
    expect(screen.getByTestId("uprint-device-select-status").textContent).toBe("舱盖未关");

    // 3. Opening once sends strictly ONE previewPrint request despite status refresh + re-renders
    expect(host.previewPrint).toHaveBeenCalledTimes(1);

    // 4. Changing an actual setting (mirror) sends a fresh 2nd previewPrint request
    fireEvent.click(screen.getByTestId("vendor-more-toggle"));
    fireEvent.click(screen.getByTestId("vendor-mirror-toggle"));
    await waitFor(() => expect(host.previewPrint).toHaveBeenCalledTimes(2));
  });
});
