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

import { useState } from "react";
import type { UnifiedDocument } from "../../model/index.ts";
import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import {
  buildMatchDesignPayload,
  DEFAULT_UNIFIED_DRAFT_SETTINGS,
} from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_PT,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  PRINTER_VC500W,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintHostServices } from "./unified-print-types.ts";

afterEach(cleanup);

function setupExportMock() {
  mockExportUnifiedPages.mockResolvedValue({
    colorMode: "monochrome",
    jobNow: new Date(),
    pages: [
      {
        pngBase64: TINY_PNG_BASE64,
        widthPx: 300,
        heightPx: 120,
        widthMm: 85,
        heightMm: 50,
        finalLengthMm: 85,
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
}

function makeHost(
  capsMap: Record<string, UnifiedPrintCapabilities>,
  overrides?: Partial<UnifiedPrintHostServices>,
): UnifiedPrintHostServices {
  return {
    getPrintCapabilities: vi.fn(async (id: string) => capsMap[id] ?? CAPS_PT),
    previewPrint: vi.fn(async (input) => {
      const fp = "a".repeat(64);
      const caps = capsMap[input.printer_id] ?? CAPS_PT;
      return {
        source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
        output_order: [0],
        cut_after: [true],
        half_cut_after: [false],
        half_cut_requested: false,
        profile: caps.modes[0],
        priority: input.priority ?? 50,
        warnings: [],
        effective_settings: input.settings ?? { mode: "standard", cut_mode: "each_label" },
        media_signature: "sig-1",
        target_fingerprint: fp,
        dispatch_mode: "fixed",
        auto_distribute: false,
        scheduling: {
          reason: "单机打印",
          strategy: "model_and_media",
          selected_printer_id: input.printer_id,
          targets: [],
          candidates: [
            {
              printer_id: input.printer_id,
              name: input.printer_id,
              eligible: true,
              reasons: [],
              queue_pages: 0,
            },
          ],
        },
        variants: [],
      } as never;
    }),
    submitNativeJob: vi.fn(async () => ({ job: { id: "job-1" }, created: true }) as never),
    matchDesign: vi.fn(
      async () =>
        ({
          selected_printer_id: PRINTER_VC500W.id,
          candidates: [{ printer_id: PRINTER_VC500W.id, name: PRINTER_VC500W.name }],
        }) as never,
    ),
    onToast: vi.fn(),
    ...overrides,
  };
}

function DualConflictHarness({ host }: { readonly host: UnifiedPrintHostServices }) {
  const [doc, setDoc] = useState<UnifiedDocument>(() =>
    makeDoc("full_color", { width_mm: 85, height_mm: 50, dpi: 313 }),
  );
  const [printerId, setPrinterId] = useState<string | null>(PRINTER_PT.id);
  return (
    <UnifiedPrintDialog
      open
      document={doc}
      printers={[PRINTER_PT, PRINTER_VC500W]}
      selectedPrinterId={printerId}
      onSelectPrinter={setPrinterId}
      host={host}
      onRequestColorDowngrade={(target, opts) => {
        setDoc((prev) => ({ ...prev, color_mode: target.maxMode }));
        opts?.onCommitTarget?.();
        return { status: "pending_downgrade" };
      }}
      onClose={vi.fn()}
    />
  );
}

function MatchDeviceSyncHarness({ host }: { readonly host: UnifiedPrintHostServices }) {
  const [printerId, setPrinterId] = useState<string | null>(PRINTER_EPSON.id);
  return (
    <UnifiedPrintDialog
      open
      document={makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 360 })}
      printers={[PRINTER_EPSON, PRINTER_PT]}
      selectedPrinterId={printerId}
      onSelectPrinter={setPrinterId}
      initialSettings={{ expected_media_type: null }}
      host={host}
      onClose={vi.fn()}
    />
  );
}

describe("Dual conflict handling and match-device sync (UF-21)", () => {
  it("shows dual-conflict guidance + match button and does not auto-submit on color + width mismatch", async () => {
    setupExportMock();
    const host = makeHost({
      [PRINTER_PT.id]: CAPS_PT,
      [PRINTER_VC500W.id]: CAPS_VC500W,
    });

    render(<DualConflictHarness host={host} />);

    await waitFor(() =>
      expect(screen.getByTestId("color-downgrade-banner").textContent).toContain(
        "色彩与带宽均不符",
      ),
    );
    expect(screen.getByTestId("preview-downgrade-hint").textContent).toContain("色彩与带宽均不符");
    expect(screen.getByTestId("preview-match-device-btn")).toBeTruthy();
    expect(screen.getByTestId("uprint-submit-btn").textContent).toContain("仅降级色彩");

    // Clicking "仅降级色彩" downgrades color so user can inspect preview, but MUST NOT auto-submit
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    expect(host.submitNativeJob).not.toHaveBeenCalled();
  });

  it("names the switched printer in match-device toast and syncs supply dropdown to loaded media", async () => {
    setupExportMock();
    const onToast = vi.fn();
    const host = makeHost(
      {
        [PRINTER_EPSON.id]: CAPS_EPSON,
        [PRINTER_PT.id]: CAPS_PT,
      },
      {
        onToast,
        matchDesign: vi.fn(
          async () =>
            ({
              selected_printer_id: PRINTER_PT.id,
              candidates: [{ printer_id: PRINTER_PT.id, name: PRINTER_PT.name }],
            }) as never,
        ),
      },
    );

    render(<MatchDeviceSyncHarness host={host} />);
    await waitFor(() => expect(screen.getByTestId("match-device-btn")).toBeTruthy());

    fireEvent.click(screen.getByTestId("match-device-btn"));

    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        `已切至 ${PRINTER_PT.name}`,
        expect.objectContaining({ kind: "ok", source: `match-device:${PRINTER_PT.id}` }),
      ),
    );
    await waitFor(() => {
      const supplySelect = document.getElementById("uprint-supply-select") as HTMLSelectElement;
      expect(supplySelect).toBeTruthy();
      // CAPS_PT has loaded_media.media_type = 1 (覆膜带)
      expect(supplySelect.value).toBe("1");
    });
  });

  it("switches to backend-selected VC-500W and does not override backend null match locally", async () => {
    setupExportMock();
    const onToast = vi.fn();
    const hostMatched = makeHost(
      {
        [PRINTER_PT.id]: CAPS_PT,
        [PRINTER_VC500W.id]: CAPS_VC500W,
      },
      {
        onToast,
        matchDesign: vi.fn(
          async () =>
            ({
              selected_printer_id: PRINTER_VC500W.id,
              candidates: [{ printer_id: PRINTER_VC500W.id, name: PRINTER_VC500W.name }],
            }) as never,
        ),
      },
    );

    const { unmount } = render(<DualConflictHarness host={hostMatched} />);

    await waitFor(() => expect(screen.getByTestId("preview-match-device-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("preview-match-device-btn"));

    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        `已切至 ${PRINTER_VC500W.name}`,
        expect.objectContaining({ kind: "ok", source: `match-device:${PRINTER_VC500W.id}` }),
      ),
    );
    await waitFor(() =>
      expect(
        screen.getByTestId("uprint-device-select").getAttribute("data-selected-printer-id"),
      ).toBe(PRINTER_VC500W.id),
    );
    unmount();

    const onToastNone = vi.fn();
    const hostNone = makeHost(
      {
        [PRINTER_PT.id]: CAPS_PT,
        [PRINTER_VC500W.id]: CAPS_VC500W,
      },
      {
        onToast: onToastNone,
        matchDesign: vi.fn(async () => ({ selected_printer_id: null, candidates: [] }) as never),
      },
    );
    render(<DualConflictHarness host={hostNone} />);
    await waitFor(() => expect(screen.getByTestId("preview-match-device-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("preview-match-device-btn"));
    await waitFor(() =>
      expect(onToastNone).toHaveBeenCalledWith(
        "未找到适配设备",
        expect.objectContaining({ kind: "info", source: `match-device:${PRINTER_PT.id}` }),
      ),
    );
    expect(
      screen.getByTestId("uprint-device-select").getAttribute("data-selected-printer-id"),
    ).toBe(PRINTER_PT.id);
  });

  it("omits mismatched printer loaded tape width and vivid mode from buildMatchDesignPayload", () => {
    const doc = makeDoc("full_color", { width_mm: 85, height_mm: 50, dpi: 313 });
    const payload = buildMatchDesignPayload(doc, CAPS_PT, {
      ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
      mode: "vivid",
    });
    expect(payload.tape_width_mm).toBeNull();
    expect(payload.mode).toBeNull();
    expect(payload.length_mm).toBe(85);
    expect(payload.height_mm).toBe(50);
  });

  it("includes document label_shape & media_shape when present and omits both when absent (C-4)", () => {
    const shapedDoc = makeDoc("monochrome", {
      width_mm: 52.32,
      height_mm: 52.32,
      dpi: 300,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    const shapedPayload = buildMatchDesignPayload(shapedDoc, CAPS_EPSON, {
      ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
      mode: "fast",
    });
    expect(shapedPayload.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
    expect(shapedPayload.media_shape).toBe("round");
    expect(shapedPayload.color_mode).toBe("monochrome");
    expect(shapedPayload.family).toBeUndefined();
    expect(shapedPayload.mode).toBeNull();
    expect(shapedPayload.require_rfid).toBe(false);

    const plainDoc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const plainPayload = buildMatchDesignPayload(plainDoc, CAPS_PT, DEFAULT_UNIFIED_DRAFT_SETTINGS);
    expect("label_shape" in plainPayload).toBe(false);
    expect("media_shape" in plainPayload).toBe(false);
    expect(plainPayload.color_mode).toBe("monochrome");
    expect(plainPayload.family).toBe("ordinary");
    expect(plainPayload.require_rfid).toBe(false);
  });

  it("propagates all three document color modes and RFID requirements in buildMatchDesignPayload (C-4)", () => {
    const monoPayload = buildMatchDesignPayload(
      makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 }),
      CAPS_PT,
      DEFAULT_UNIFIED_DRAFT_SETTINGS,
    );
    expect(monoPayload.color_mode).toBe("monochrome");
    expect(monoPayload.family).toBe("ordinary");

    const bicolorPayload = buildMatchDesignPayload(
      makeDoc("bicolor_black_red", { width_mm: 80, height_mm: 62, dpi: 300 }),
      CAPS_PT,
      DEFAULT_UNIFIED_DRAFT_SETTINGS,
    );
    expect(bicolorPayload.color_mode).toBe("bicolor_black_red");
    expect(bicolorPayload.family).toBe("ordinary");

    const fullColorPayload = buildMatchDesignPayload(
      makeDoc("full_color", { width_mm: 85, height_mm: 50, dpi: 313 }),
      CAPS_EPSON,
      { ...DEFAULT_UNIFIED_DRAFT_SETTINGS, mode: "fast", expected_media_type: 146 },
    );
    expect(fullColorPayload.color_mode).toBe("full_color");
    expect(fullColorPayload.family).toBeUndefined();
    expect(fullColorPayload.mode).toBeNull();

    const rfidDoc = makeDoc("monochrome", {
      width_mm: 100,
      height_mm: 50,
      dpi: 300,
      label_shape: {
        kind: "rectangular",
        keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 15 } }],
      },
    });
    const rfidPayload = buildMatchDesignPayload(rfidDoc, CAPS_PT, DEFAULT_UNIFIED_DRAFT_SETTINGS);
    expect(rfidPayload.require_rfid).toBe(true);
    expect(rfidPayload.label_shape?.kind).toBe("rectangular");
    expect(rfidPayload.media_shape).toBe("rectangular");
    expect(rfidPayload.family).toBeUndefined();

    // M1: manual media selection drives match-design family instead of currently loaded printer's draft
    const manualRibbonDoc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 12,
      dpi: 300,
      media_selection: {
        mode: "manual",
        adapter: "epson_labelworks",
        label: "12 mm 缎带",
        kind: "ribbon",
        width_mm: 12,
        length_mm: null,
        media_type: 146,
        custom: false,
      },
    });
    const ribbonPayload = buildMatchDesignPayload(manualRibbonDoc, CAPS_PT, {
      ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
      expected_media_type: 1,
    });
    expect(ribbonPayload.family).toBe("ribbon");
    expect(ribbonPayload.tape_width_mm).toBeNull();
  });

  it("sends round label_shape on match-device click and does not fall back to a backend-rejected continuous printer (C-4)", async () => {
    setupExportMock();
    const onToast = vi.fn();
    const matchDesign = vi.fn(
      async () =>
        ({
          selected_printer_id: null,
          candidates: [
            {
              printer_id: PRINTER_PT.id,
              name: PRINTER_PT.name,
              eligible: false,
              reasons: ["装载耗材外形不符"],
            },
          ],
        }) as never,
    );
    const host = makeHost({ [PRINTER_PT.id]: CAPS_PT }, { onToast, matchDesign });
    const roundDoc = makeDoc("monochrome", {
      width_mm: 24,
      height_mm: 24,
      dpi: 300,
      label_shape: { kind: "round" },
    });
    const onSelectPrinter = vi.fn();

    render(
      <UnifiedPrintDialog
        open
        document={roundDoc}
        title="圆形分类标"
        printers={[PRINTER_PT]}
        selectedPrinterId={PRINTER_PT.id}
        onSelectPrinter={onSelectPrinter}
        host={host}
        onClose={vi.fn()}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("match-device-btn")).toBeTruthy());
    fireEvent.click(screen.getByTestId("match-device-btn"));

    await waitFor(() => expect(matchDesign).toHaveBeenCalledTimes(1));
    expect(matchDesign).toHaveBeenCalledWith(
      expect.objectContaining({
        label_shape: { kind: "round" },
        media_shape: "round",
        color_mode: "monochrome",
      }),
    );
    await waitFor(() =>
      expect(onToast).toHaveBeenCalledWith(
        "未找到适配设备",
        expect.objectContaining({ kind: "info", source: `match-device:${PRINTER_PT.id}` }),
      ),
    );
    expect(onSelectPrinter).not.toHaveBeenCalled();
  });
});
