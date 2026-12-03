// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  type UnifiedPrintCapabilities,
  UnifiedPrintDialog,
  type UnifiedPrintHostServices,
  type UnifiedPrintPrinter,
} from "../features/print-dialog/index.ts";
import { aggregateStatusIssues, IssueDrawer } from "../features/status-bar/index.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import { createUnifiedHostEventBus } from "../host/unified-host-event-bus.ts";
import type { PrinterSummary, UnifiedEditorHostBridge } from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import {
  createPaperLengthTracker,
  createUnifiedEditorStore,
  createUnifiedObject,
} from "../store/index.ts";
import { buildDeviceStatusIssues } from "./unified-device-context.ts";
import { createUnifiedHostDeviceService } from "./unified-host-printers.ts";

function makeStubPngBase64(width: number, height: number): string {
  const bytes = new Uint8Array(24);
  bytes.set([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82], 0);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, Math.max(1, Math.round(width)), false);
  view.setUint32(20, Math.max(1, Math.round(height)), false);
  return Buffer.from(bytes).toString("base64");
}

function readStubPngDimensions(base64: string): { width: number; height: number } {
  const buf = Buffer.from(base64, "base64");
  const view = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
  return { width: view.getUint32(16, false), height: view.getUint32(20, false) };
}

function installCanvasStub() {
  const noop = () => {};
  const ctx = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    beginPath: noop,
    closePath: noop,
    rect: noop,
    clip: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    ellipse: noop,
    arc: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    fillText: noop,
    strokeText: noop,
    drawImage: noop,
    setLineDash: noop,
    setTransform: noop,
    getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
    measureText: (text: string) => ({ width: Math.max(4, text.length * 6) }),
    getImageData: (_x: number, _y: number, w: number, h: number) => {
      const data = new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255);
      data[0] = 0;
      data[1] = 0;
      data[2] = 0;
      return { width: w, height: h, data };
    },
    putImageData: noop,
    createPattern: () => ({}),
    imageSmoothingEnabled: true,
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineJoin: "miter",
    lineCap: "butt",
    miterLimit: 10,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctx as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(function (
    this: HTMLCanvasElement,
  ) {
    return `data:image/png;base64,${makeStubPngBase64(this.width, this.height)}`;
  });
}

const EPSON_12_PROFILE = {
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 144,
  min_length_dots: 60,
  max_length_dots: 14000,
  margin_dots: 14,
  min_margin_dots: 14,
  max_margin_dots: 1800,
  tape_width_mm: 12,
};

function makeEpsonPrinter(registeredMm: number): UnifiedPrintPrinter {
  return {
    id: "epson-z5000",
    name: "Epson LW-Z5000",
    adapter: "epson_labelworks",
    model: "LW-Z5000",
    media_width_mm: registeredMm,
    tape_width_mm: registeredMm,
    enabled: true,
    status: "ready",
  };
}

function makeEpsonCaps(registeredMm: number): UnifiedPrintCapabilities {
  const mismatch = registeredMm !== 12;
  return {
    native: true,
    adapter: "epson_labelworks",
    model: "LW-Z5000",
    default_settings: { mode: "standard", cut_mode: "each_label" },
    modes: [EPSON_12_PROFILE],
    loaded_media: { width_mm: 12, media_name: "12 mm 覆膜带" },
    fields: {
      mode: { supported: true, values: ["standard"] },
      margin_mm: { supported: true, adjustable: true, min: 1, max: 100 },
      cut_mode: { supported: true, values: ["each_label", "end_only", "none"] },
    },
    warnings: mismatch ? ["装载与登记带宽不符"] : [],
  };
}

function makeEpson12Doc() {
  const doc = createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 40,
    heightMm: 10.16,
    dpi: 360,
    marginPreset: "small",
  });
  doc.objects.push(
    createUnifiedObject("shape", doc, {
      id: "blk-1",
      x_mm: 5,
      y_mm: 2,
      width_mm: 8,
      height_mm: 6,
      fill_pattern: "solid",
      fill_color: "#000000",
    }),
  );
  return doc;
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Should-fix #10: registered width conflict offers platform sync-device recovery", () => {
  it("recovers print dialog preview and enables Print button immediately after clicking 同步设备", async () => {
    installCanvasStub();
    let registeredMm = 24;
    const doc = makeEpson12Doc();

    const syncPrinters = vi.fn(async (printerId?: string | null, opts?: { silent?: boolean }) => {
      if (!opts?.silent && printerId === "epson-z5000") {
        registeredMm = 12;
      }
    });

    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(async () => makeEpsonCaps(registeredMm)),
      getSupplyCatalog: vi.fn(async () => ({})),
      previewPrint: vi.fn(async (input) => {
        if (registeredMm !== 12) {
          throw new Error("装载带宽与任务不符（登记 24 mm，当前装载 12 mm）");
        }
        const pages =
          input.pages_base64.length > 0 ? input.pages_base64 : [makeStubPngBase64(567, 144)];
        return {
          source_pages: pages.map((png: string) => ({ png_base64: png, width: 567, height: 144 })),
          output_order: [0],
          cut_after: [true],
          half_cut_after: [false],
          half_cut_requested: false,
          profile: EPSON_12_PROFILE,
          priority: 50,
          warnings: [],
          effective_settings: input.settings ?? { mode: "standard", cut_mode: "each_label" },
          media_signature: "sig-epson-12",
          target_fingerprint: "a".repeat(64),
          dispatch_mode: "fixed",
          auto_distribute: false,
          scheduling: {
            reason: "单机打印",
            strategy: "model_and_media",
            selected_printer_id: "epson-z5000",
            targets: [],
            candidates: [
              {
                printer_id: "epson-z5000",
                name: "Epson LW-Z5000",
                eligible: true,
                reasons: [],
                queue_pages: 0,
              },
            ],
          },
        } as never;
      }),
      submitNativeJob: vi.fn(async () => ({
        created: true,
        job: {
          id: "job-1",
          printer_id: "epson-z5000",
          name: "Epson 12mm",
          document_format: "application/vnd.label-printer.native",
          copies: 1,
          status: "queued",
          created_at: 1,
        },
      })),
      syncPrinters,
      convertMonochromeImage: vi.fn(async (req) => {
        const dims = readStubPngDimensions(req.payload_base64);
        return {
          png_base64: req.payload_base64,
          width: dims.width,
          height: dims.height,
          threshold_used: 128,
          black_ratio: 0.2,
          elapsed_ms: 1,
          warnings: [],
        };
      }),
    };

    const { rerender } = render(
      <UnifiedPrintDialog
        open
        document={doc}
        title="Epson 12mm"
        printers={[makeEpsonPrinter(registeredMm)]}
        selectedPrinterId="epson-z5000"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    // 1. Initial state: preview blocked by registered width mismatch, Print disabled,
    //    and "同步设备" action appears beside BOTH the diagnostic warning and preview error.
    await waitFor(() => {
      expect(screen.getByTestId("preview-error").textContent).toContain("装载带宽与任务不符");
    });
    expect(screen.getByTestId("preview-diagnostics").textContent).toContain("装载与登记带宽不符");
    const diagSyncBtn = screen.getByTestId("uprint-sync-registered-width-btn");
    const errSyncBtn = screen.getByTestId("preview-error-sync-device-btn");
    expect(diagSyncBtn.textContent).toContain("同步设备");
    expect(errSyncBtn.textContent).toContain("同步设备");
    expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(true);

    // 2. Click "同步设备" beside the diagnostic warning -> updates registered width -> re-render with updated printer
    fireEvent.click(diagSyncBtn);
    await waitFor(() => {
      expect(registeredMm).toBe(12);
    });
    rerender(
      <UnifiedPrintDialog
        open
        document={doc}
        title="Epson 12mm"
        printers={[makeEpsonPrinter(12)]}
        selectedPrinterId="epson-z5000"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    // 3. Preview recovers, conflict warning & error vanish, Print button immediately becomes enabled!
    await waitFor(() => {
      expect(screen.queryByTestId("preview-error")).toBeNull();
      expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(false);
    });
    expect(screen.queryByTestId("uprint-sync-registered-width-btn")).toBeNull();
    expect(screen.getByTestId("preview-page-counter").textContent).toContain("1 / 1");
  });

  it("delegates explicit single-printer sync to bridge.syncPrinter while keeping silent refresh probe-only", async () => {
    let registeredMm = 24;
    const probeSpy = vi.fn(async () => ({
      ...makeEpsonPrinter(registeredMm),
      capabilities: { media_width_mm: 12 },
    }));
    let serviceRef: ReturnType<typeof createUnifiedHostDeviceService> | null = null;
    const syncPrinterSpy = vi.fn(async (printerId: string) => {
      expect(printerId).toBe("epson-z5000");
      registeredMm = 12;
      // Simulate real web/app.js firing `unifiedEditor.printersSynced()` without awaiting it
      void serviceRef?.printersSynced();
    });

    const bridge: UnifiedEditorHostBridge = {
      api: vi.fn(async (path: string) => {
        if (path.endsWith("/probe")) return probeSpy();
        return {};
      }) as UnifiedEditorHostBridge["api"],
      apiBinary: vi.fn(async () => new Blob()),
      getPrinters: () => [makeEpsonPrinter(registeredMm) as PrinterSummary],
      getDefaultStrategy: () => "first_available",
      toast: vi.fn(),
      onSubmitted: vi.fn(),
      syncPrinters: vi.fn(async () => {}),
      syncPrinter: syncPrinterSpy,
      navigateTo: vi.fn(),
    };

    const apiClient = {
      listPrinters: vi.fn(async () => [makeEpsonPrinter(registeredMm) as PrinterSummary]),
      getPrintCapabilities: vi.fn(async () => makeEpsonCaps(registeredMm)),
      getPrinterMedia: vi.fn(async () => ({ source: "probe", recognized: true, width_mm: 12 })),
      getBarcodeCatalog: vi.fn(async () => ({ items: [] })),
      getLabelTypeCatalog: vi.fn(async () => ({ items: [] })),
      getSupplyCatalog: vi.fn(async () => ({})),
    } as unknown as UnifiedHostApiClient;

    const service = createUnifiedHostDeviceService({
      bridge,
      store: createUnifiedEditorStore(),
      apiClient,
      eventBus: createUnifiedHostEventBus(),
      symbolLoader: { loadAll: vi.fn(async () => ({ byId: new Map(), groups: [] })) } as never,
      paperLengthTracker: createPaperLengthTracker(),
      hasActiveTemplate: () => false,
      emit: vi.fn(),
    });
    serviceRef = service;
    await service.selectPrinter("epson-z5000");

    // Silent background refresh (e.g. Print Dialog open) must stay probe-only and NOT call bridge.syncPrinter
    await service.syncPrinters("epson-z5000", { silent: true });
    expect(syncPrinterSpy).not.toHaveBeenCalled();
    expect(probeSpy).toHaveBeenCalledTimes(1);
    expect(service.getSelectedContext().printer?.media_width_mm).toBe(24);

    // Explicit user-clicked "同步设备" delegates to platform bridge.syncPrinter and awaits printersSynced
    await service.syncPrinters("epson-z5000");
    expect(syncPrinterSpy).toHaveBeenCalledTimes(1);
    expect(syncPrinterSpy).toHaveBeenCalledWith("epson-z5000", { silent: false });
    expect(service.getSelectedContext().printer?.media_width_mm).toBe(12);
    expect(service.getSelectedContext().capabilities?.warnings).toEqual([]);
  });

  it("attaches 同步设备 action with icon beside 装载与登记带宽不符 in the status bar issue drawer", () => {
    const doc = makeEpson12Doc();
    const onSyncDevice = vi.fn();
    const deviceIssues = buildDeviceStatusIssues(
      makeEpsonPrinter(24) as PrinterSummary,
      makeEpsonCaps(24) as never,
      { source: "probe", recognized: true, width_mm: 12 },
      doc,
      { onSyncDevice },
    );
    const summary = aggregateStatusIssues({ document: doc, deviceIssues });
    render(<IssueDrawer summary={summary} />);

    fireEvent.click(screen.getByTestId("status-bar-issues-trigger"));
    expect(screen.getByText("装载与登记带宽不符")).toBeTruthy();
    const btn = screen.getByTestId("status-bar-issue-action-sync-device");
    expect(btn.textContent).toBe("同步设备");
    expect(btn.querySelector("svg")).not.toBeNull();

    fireEvent.click(btn);
    expect(onSyncDevice).toHaveBeenCalledTimes(1);
  });

  it("shows 同步设备 in preview-error banner when a registered-width diagnostic coexists with a generic not-ready preview error", async () => {
    installCanvasStub();
    const doc = makeEpson12Doc();
    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(async () => makeEpsonCaps(24)),
      getSupplyCatalog: vi.fn(async () => ({})),
      convertMonochromeImage: vi.fn(async (req) => {
        const dims = readStubPngDimensions(req.payload_base64);
        return {
          png_base64: req.payload_base64,
          width: dims.width,
          height: dims.height,
          black_ratio: 0.1,
          threshold_used: 140,
          elapsed_ms: 1,
          warnings: [],
        };
      }),
      previewPrint: vi.fn(async () => {
        throw new Error("目标设备未就绪，请先同步");
      }),
      submitNativeJob: vi.fn(),
      syncPrinters: vi.fn(async () => {}),
    };

    render(
      <UnifiedPrintDialog
        open
        document={doc}
        printers={[makeEpsonPrinter(24)]}
        selectedPrinterId="epson-z5000"
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("preview-error").textContent).toContain("目标设备未就绪，请先同步");
    });
    const errSyncBtn = screen.getByTestId("preview-error-sync-device-btn");
    expect(errSyncBtn.textContent).toContain("同步设备");
  });
});
