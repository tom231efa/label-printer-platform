// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../canvas/export/index.ts")>();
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

import {
  CAPS_PT,
  makeDoc,
  PRINTER_PT,
} from "../features/print-dialog/unified-print-test-fixtures.ts";
import { createUnifiedHostEventBus } from "../host/unified-host-types.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { DefaultUnifiedPrintDialog } from "./unified-print-wiring.tsx";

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

describe("DefaultUnifiedPrintDialog host notice source forwarding", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("forwards kind and operation+object source to host ctx.onNotify", async () => {
    const doc = makeDoc("monochrome");
    const store = createUnifiedEditorStore(doc);
    const onNotify = vi.fn();
    const onError = vi.fn();

    const ctx = {
      open: true,
      onClose: vi.fn(),
      store,
      document: doc,
      documentName: "转发测试",
      unit: "mm" as const,
      apiClient: {
        getPrintCapabilities: vi.fn(async () => CAPS_PT),
        previewPrint: vi.fn(async () => makePreviewResponse()),
        submitNativeJob: vi.fn(async () => ({ id: "job-9", status: "queued", created: true })),
        submitBatchJobs: vi.fn(async () => ({ jobs: [], created: true })),
        getSupplyCatalog: vi.fn(async () => ({ items: [] })),
        proposePrintConfiguration: vi.fn(async () => ({
          apply_allowed: true,
          proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 4 },
          changes: [{ field: "margin_mm", from: null, to: 4, reason: "匹配" }],
          warnings: [],
        })),
        matchDesign: vi.fn(async () => ({
          selected_printer_id: PRINTER_PT.id,
          candidates: [{ printer_id: PRINTER_PT.id, name: PRINTER_PT.name }],
        })),
        getJobRecoveryOptions: vi.fn(),
        recoverJob: vi.fn(),
        resolveJob: vi.fn(),
        convertMonochromeImage: vi.fn(),
        exportPdf: vi.fn(),
        listPrinters: vi.fn(async () => [PRINTER_PT]),
      },
      eventBus: createUnifiedHostEventBus(),
      printers: [PRINTER_PT],
      selectedPrinter: PRINTER_PT,
      selectedPrinterId: PRINTER_PT.id,
      capabilities: CAPS_PT,
      printerMedia: null,
      activeDeviceTarget: null,
      onSelectPrinter: vi.fn(async () => {}),
      onSyncPrinters: vi.fn(async () => {}),
      onConfirmRollMediaKind: vi.fn(async () => PRINTER_PT),
      dataMerge: {
        dataset: null,
        dataView: null,
        allFields: [],
        previewRow: 0,
        canvasDataContext: { row: {} },
        openDataPage: vi.fn(),
      },
      sequence: doc.sequence,
      autoRowLength: false,
      printDraft: { mode: "standard", cut_mode: "each_label" },
      onPrintDraftChange: vi.fn(),
      tiling: { enabled: false, width_mm: 60, height_mm: 24, overlap_mm: 0, selected_tiles: null },
      onTilingChange: vi.fn(),
      pendingRecovery: null,
      onClearRecovery: vi.fn(),
      onRecoveryDone: vi.fn(),
      onPendingPrintChange: vi.fn(),
      exportServices: {},
      colorModeController: {
        requestDeviceOrSupplyChange: vi.fn(() => ({ status: "compatible" })),
      },
      activeTemplate: null,
      draftId: null,
      defaultStrategy: "model_and_media",
      onSubmitted: vi.fn(),
      onNotify,
      onError,
    } as never;

    render(<DefaultUnifiedPrintDialog ctx={ctx} />);
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() =>
      expect(onNotify).toHaveBeenCalledWith(
        "已应用配置",
        "ok",
        expect.objectContaining({ source: `match:${PRINTER_PT.id}` }),
      ),
    );
  });
});
