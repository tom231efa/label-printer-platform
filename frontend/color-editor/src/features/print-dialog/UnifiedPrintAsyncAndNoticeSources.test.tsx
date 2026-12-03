// @vitest-environment happy-dom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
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
import { useUnifiedPrintDialogController } from "./unified-print-dialog-hooks.ts";
import {
  CAPS_EPSON,
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintHostServices } from "./unified-print-types.ts";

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

describe("R3c: UnifiedPrintDialog unmount/switch async invalidation & toast source forwarding", () => {
  it("invalidates in-flight auto-config match when dialog unmounts and reopens (no late apply, toast, or undo)", async () => {
    const doc = makeDoc("monochrome");
    const pending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> = [];
    const onToast = vi.fn();
    const onSettingsChange = vi.fn();
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT },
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

    const makeElement = () => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="卸载失活"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onSettingsChange={onSettingsChange}
        onClose={vi.fn()}
      />
    );

    const first = render(makeElement());
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() => expect(pending).toHaveLength(1));

    onSettingsChange.mockClear();
    onToast.mockClear();
    first.unmount();

    render(makeElement());
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());
    onSettingsChange.mockClear();

    pending[0]?.resolve({
      apply_allowed: true,
      proposed_settings: { mode: "high_resolution", expected_media_type: null, margin_mm: 9 },
      changes: [{ field: "margin_mm", from: 2, to: 9, reason: "迟到匹配" }],
      warnings: [],
    });
    await new Promise((r) => setTimeout(r, 25));

    expect(onToast).not.toHaveBeenCalled();
    expect(onSettingsChange).not.toHaveBeenCalled();
    expect(screen.queryByTestId("auto-config-undo-btn")).toBeNull();
    expect(screen.queryByTestId("unified-print-action-error")).toBeNull();
  });

  it("discards late matchDevice, syncPrinters, capabilities, and roll-kind responses after unmount or printer switch", async () => {
    const doc = makeDoc("monochrome");
    const matchDevicePending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> =
      [];
    const syncSignals: Array<AbortSignal | undefined> = [];
    const syncPending: Array<{ resolve: () => void; reject: (e: Error) => void }> = [];
    const capsPendingByPrinter: Record<
      string,
      Array<{ resolve: (v: UnifiedPrintCapabilities) => void; reject: (e: Error) => void }>
    > = { [PRINTER_PT.id]: [], [PRINTER_EPSON.id]: [] };

    const onSelectPrinter = vi.fn();
    const onToast = vi.fn();
    const onSettingsChange = vi.fn();

    let deferCaps = false;
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT, [PRINTER_EPSON.id]: CAPS_EPSON },
      {
        onToast,
        getPrintCapabilities: vi.fn((id: string) => {
          if (!deferCaps) {
            return Promise.resolve(id === PRINTER_PT.id ? CAPS_PT : CAPS_EPSON);
          }
          return new Promise<UnifiedPrintCapabilities>((resolve, reject) => {
            capsPendingByPrinter[id]?.push({ resolve, reject });
          });
        }),
        matchDesign: vi.fn(
          () =>
            new Promise((resolve, reject) => {
              matchDevicePending.push({ resolve, reject });
            }) as never,
        ),
        syncPrinters: vi.fn(
          (_id, options?: { readonly silent?: boolean; readonly signal?: AbortSignal }) => {
            if (options?.silent) return Promise.resolve();
            syncSignals.push(options?.signal);
            return new Promise<void>((resolve, reject) => {
              syncPending.push({ resolve, reject });
            });
          },
        ),
      },
    );

    const renderWith = (printerId: string) => (
      <UnifiedPrintDialog
        open
        document={doc}
        title="切机与卸载异步失活"
        printers={[PRINTER_PT, PRINTER_EPSON]}
        selectedPrinterId={printerId}
        onSelectPrinter={onSelectPrinter}
        host={host}
        onSettingsChange={onSettingsChange}
        onClose={vi.fn()}
      />
    );

    const view = render(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    fireEvent.click(screen.getByTestId("match-device-btn"));
    await waitFor(() => expect(matchDevicePending).toHaveLength(1));

    const capsCallsBeforeSwitch = (host.getPrintCapabilities as ReturnType<typeof vi.fn>).mock.calls
      .length;
    view.rerender(renderWith(PRINTER_EPSON.id));
    await waitFor(() => expect(screen.getByTestId("vendor-options-epson_labelworks")).toBeTruthy());

    const capsCallsAfterSwitch = (host.getPrintCapabilities as ReturnType<typeof vi.fn>).mock.calls
      .length;
    expect(capsCallsAfterSwitch).toBeGreaterThan(capsCallsBeforeSwitch);
    matchDevicePending[0]?.resolve({ selected_printer_id: PRINTER_PT.id, candidates: [] });
    await new Promise((r) => setTimeout(r, 25));

    expect(onSelectPrinter).not.toHaveBeenCalled();
    expect(onToast).not.toHaveBeenCalled();
    expect(screen.queryByTestId("unified-print-action-error")).toBeNull();
    expect((host.getPrintCapabilities as ReturnType<typeof vi.fn>).mock.calls.length).toBe(
      capsCallsAfterSwitch,
    );

    fireEvent.click(screen.getByTestId("match-device-btn"));
    await waitFor(() => expect(matchDevicePending).toHaveLength(2));
    view.unmount();

    matchDevicePending[1]?.resolve({ selected_printer_id: PRINTER_PT.id, candidates: [] });
    await new Promise((r) => setTimeout(r, 25));
    expect(onSelectPrinter).not.toHaveBeenCalled();
    expect(onToast).not.toHaveBeenCalled();

    const hookView = renderHook(
      ({ selectedId }: { selectedId: string }) =>
        useUnifiedPrintDialogController({
          open: true,
          document: doc,
          printers: [PRINTER_PT, PRINTER_EPSON],
          selectedPrinterId: selectedId,
          onSelectPrinter,
          host,
          onClose: vi.fn(),
        }),
      { initialProps: { selectedId: PRINTER_PT.id } },
    );
    await waitFor(() => expect(hookView.result.current.capabilities).toBeTruthy());
    let syncPromise: Promise<void> | undefined;
    act(() => {
      syncPromise = hookView.result.current.handleSync();
    });
    await waitFor(() => expect(syncPending).toHaveLength(1));
    expect(syncSignals[0]?.aborted).toBe(false);

    hookView.rerender({ selectedId: PRINTER_EPSON.id });
    await waitFor(() =>
      expect(hookView.result.current.capabilities?.adapter).toBe("epson_labelworks"),
    );
    expect(syncSignals[0]?.aborted).toBe(true);
    syncPending[0]?.reject(new Error("旧设备同步失败"));
    await syncPromise;
    await new Promise((r) => setTimeout(r, 20));
    expect(hookView.result.current.actionError).toBeNull();

    let syncPromise2: Promise<void> | undefined;
    act(() => {
      syncPromise2 = hookView.result.current.handleSync();
    });
    await waitFor(() => expect(syncPending).toHaveLength(2));
    expect(syncSignals[1]?.aborted).toBe(false);
    hookView.unmount();
    expect(syncSignals[1]?.aborted).toBe(true);
    syncPending[1]?.resolve();
    await syncPromise2;

    deferCaps = true;
    const view2 = render(renderWith(PRINTER_PT.id));
    await waitFor(() => expect(capsPendingByPrinter[PRINTER_PT.id]).toHaveLength(1));
    view2.rerender(renderWith(PRINTER_EPSON.id));
    await waitFor(() => expect(capsPendingByPrinter[PRINTER_EPSON.id]).toHaveLength(1));

    capsPendingByPrinter[PRINTER_EPSON.id]?.[0]?.resolve(CAPS_EPSON);
    await waitFor(() => expect(screen.getByTestId("vendor-options-epson_labelworks")).toBeTruthy());
    onSettingsChange.mockClear();

    capsPendingByPrinter[PRINTER_PT.id]?.[0]?.reject(new Error("旧设备能力失败"));
    await new Promise((r) => setTimeout(r, 25));
    expect(screen.queryByTestId("vendor-options-error")).toBeNull();
    expect(onSettingsChange).not.toHaveBeenCalled();
    view2.unmount();

    deferCaps = false;
    const rollPending: Array<{ resolve: (v: unknown) => void; reject: (e: Error) => void }> = [];
    const rollHost = makeHost(
      { [PRINTER_PT.id]: CAPS_PT, [PRINTER_EPSON.id]: CAPS_EPSON },
      {
        setPrinterRollMediaKind: vi.fn(
          () =>
            new Promise((resolve, reject) => {
              rollPending.push({ resolve, reject });
            }) as never,
        ),
      },
    );
    const rollHook = renderHook(
      ({ selectedId }: { selectedId: string }) =>
        useUnifiedPrintDialogController({
          open: true,
          document: doc,
          printers: [PRINTER_PT, PRINTER_EPSON],
          selectedPrinterId: selectedId,
          onSelectPrinter: vi.fn(),
          host: rollHost,
          onClose: vi.fn(),
        }),
      { initialProps: { selectedId: PRINTER_PT.id } },
    );
    await waitFor(() => expect(rollHook.result.current.capabilities).toBeTruthy());
    let rollPromise: Promise<void> | undefined;
    act(() => {
      rollPromise = rollHook.result.current.handleConfirmRollKind("dk_2251_bicolor");
    });
    await waitFor(() => expect(rollPending).toHaveLength(1));
    rollHook.rerender({ selectedId: PRINTER_EPSON.id });
    await waitFor(() =>
      expect(rollHook.result.current.capabilities?.adapter).toBe("epson_labelworks"),
    );
    rollPending[0]?.reject(new Error("旧设备卷材设置失败"));
    await rollPromise;
    await new Promise((r) => setTimeout(r, 20));
    expect(rollHook.result.current.actionError).toBeNull();
    rollHook.unmount();
  });

  it("forwards operation + object source keys on print dialog match, match-device, submit, and export toasts", async () => {
    const doc = makeDoc("monochrome");
    const onToast = vi.fn();
    const host = makeHost(
      { [PRINTER_PT.id]: CAPS_PT },
      {
        onToast,
        matchDesign: vi.fn(async () => ({
          selected_printer_id: PRINTER_PT.id,
          candidates: [{ printer_id: PRINTER_PT.id, name: PRINTER_PT.name }],
        })),
      },
    );

    render(
      <UnifiedPrintDialog
        open
        document={doc}
        title="来源键转发"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={vi.fn()}
        host={host}
        onClose={vi.fn()}
      />,
    );
    await waitFor(() => expect(screen.getByTestId("vendor-options-brother_raster")).toBeTruthy());

    fireEvent.click(screen.getByTestId("auto-config-trigger-btn"));
    fireEvent.click(screen.getByText("按耗材匹配"));
    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        "已应用配置",
        expect.objectContaining({ kind: "ok", source: `match:${PRINTER_PT.id}` }),
      ),
    );

    onToast.mockClear();
    fireEvent.click(screen.getByTestId("match-device-btn"));
    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        `已切至 ${PRINTER_PT.name}`,
        expect.objectContaining({ kind: "ok", source: `match-device:${PRINTER_PT.id}` }),
      ),
    );

    onToast.mockClear();
    fireEvent.click(screen.getByTestId("uprint-export-png"));
    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        "文件已导出",
        expect.objectContaining({ kind: "ok", source: "print-export:png" }),
      ),
    );

    onToast.mockClear();
    await waitFor(() =>
      expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(false),
    );
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        "已加入打印队列",
        expect.objectContaining({ kind: "ok", source: `print-submit:${PRINTER_PT.id}` }),
      ),
    );
  });
});
