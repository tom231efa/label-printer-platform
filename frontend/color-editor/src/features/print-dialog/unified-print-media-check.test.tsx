// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnifiedDocument } from "../../model/index.ts";

const mockExportUnifiedPages = vi.fn();

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: (...args: unknown[]) => mockExportUnifiedPages(...args),
  };
});

import { UnifiedPrintDialog } from "./UnifiedPrintDialog.tsx";
import { evaluatePrintMediaMismatch } from "./unified-print-media-check.ts";
import { DEFAULT_UNIFIED_DRAFT_SETTINGS } from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_PT,
  CAPS_QL_BICOLOR,
  CAPS_TDRJ,
  CAPS_VC500W,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_IPP,
  PRINTER_PT,
  PRINTER_PT_PEER,
  PRINTER_QL_BICOLOR,
  PRINTER_TDRJ,
  PRINTER_VC500W,
  SAMPLE_RECOVERY_OPTIONS,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPoolState,
  UnifiedPrintCapabilities,
  UnifiedPrintHostServices,
  UnifiedPrintPrinter,
  UnifiedTilingState,
} from "./unified-print-types.ts";

const EMPTY_POOL: UnifiedPoolState = {
  strategy: "model_and_media",
  candidateIds: [],
  priority: 50,
  split: false,
};

const TILING_OFF: UnifiedTilingState = {
  enabled: false,
  width_mm: 60,
  height_mm: 24,
  overlap_mm: 0,
  selected_tiles: null,
};

const TILING_ON: UnifiedTilingState = {
  enabled: true,
  width_mm: 60,
  height_mm: 22.5,
  overlap_mm: 0,
  selected_tiles: null,
};

function setupExportMock() {
  mockExportUnifiedPages.mockResolvedValue({
    colorMode: "monochrome",
    jobNow: new Date(),
    pages: [
      {
        pngBase64: TINY_PNG_BASE64,
        widthPx: 300,
        heightPx: 120,
        widthMm: 60,
        heightMm: 10.58,
        finalLengthMm: 60,
        deviceMarginMm: 1,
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
    deviceMarginMm: 1,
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
        media_signature: "sig-pt-24-white",
        target_fingerprint: "a".repeat(64),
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
    submitBatchJobs: vi.fn(async () => ({ jobs: [{ id: "batch-1" }], created: true }) as never),
    onToast: vi.fn(),
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("evaluatePrintMediaMismatch", () => {
  it("blocks manual width mismatch and generates concise <=20-char prompt without forbidden terms", () => {
    const doc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 10.58,
      media_selection: {
        mode: "manual",
        adapter: "brother_raster",
        label: "12 mm 标签带",
        kind: "tape",
        width_mm: 12,
        length_mm: null,
        media_type: 1,
        custom: false,
      },
    });
    const res = evaluatePrintMediaMismatch({
      doc,
      printer: PRINTER_PT,
      capabilities: CAPS_PT,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_PT],
      capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
    });
    expect(res.mismatch).toBe(true);
    expect(res.reason).toBe("width");
    expect(res.prompt).toBe("请换装 12 mm 标签带");
    expect(res.prompt.length).toBeLessThanOrEqual(20);
    expect(res.prompt).not.toContain("色带");
    expect(res.selectedLabel).toBe("12 mm 标签带");
    expect(res.loadedLabel).toContain("24");
  });

  it("blocks same-width special media kind mismatch (tube vs laminated tape) and die-cut vs continuous", () => {
    const tubeDoc = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 20,
      media_selection: {
        mode: "manual",
        adapter: "brother_raster",
        label: "24 mm 热缩管",
        kind: "tube",
        width_mm: 24,
        length_mm: null,
        media_type: 0x11,
        custom: false,
      },
    });
    const tubeRes = evaluatePrintMediaMismatch({
      doc: tubeDoc,
      printer: PRINTER_PT,
      capabilities: CAPS_PT,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_PT],
      capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
    });
    expect(tubeRes.mismatch).toBe(true);
    expect(tubeRes.reason).toBe("kind");
    expect(tubeRes.prompt).toBe("请换装 24 mm 热缩管");
    expect(tubeRes.prompt.length).toBeLessThanOrEqual(20);

    const dieCutDoc = makeDoc("monochrome", {
      width_mm: 90,
      height_mm: 29,
      media_selection: {
        mode: "manual",
        adapter: "brother_ql",
        label: "29 × 90 mm 模切",
        kind: "die_cut",
        width_mm: 29,
        length_mm: 90,
        media_code: "29x90",
        custom: false,
      },
    });
    const dieCutRes = evaluatePrintMediaMismatch({
      doc: dieCutDoc,
      printer: PRINTER_QL_BICOLOR,
      capabilities: CAPS_QL_BICOLOR,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_QL_BICOLOR],
      capabilitiesById: new Map([[PRINTER_QL_BICOLOR.id, CAPS_QL_BICOLOR]]),
    });
    expect(dieCutRes.mismatch).toBe(true);
    expect(dieCutRes.prompt).toBe("请换装 29×90 模切");
    expect(dieCutRes.prompt.length).toBeLessThanOrEqual(20);
  });

  it("blocks VC-500W width mismatch and no-media printers, while allowing Epson media_type=0 standard tape", () => {
    const vc25Doc = makeDoc("full_color", {
      width_mm: 85,
      height_mm: 25,
      media_selection: {
        mode: "manual",
        adapter: "brother_vc500w",
        label: "25 mm 彩色卷",
        kind: "full_color",
        width_mm: 25,
        length_mm: null,
        custom: false,
      },
    });
    const vcRes = evaluatePrintMediaMismatch({
      doc: vc25Doc,
      printer: PRINTER_VC500W,
      capabilities: CAPS_VC500W,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_VC500W],
      capabilitiesById: new Map([[PRINTER_VC500W.id, CAPS_VC500W]]),
    });
    expect(vcRes.mismatch).toBe(true);
    expect(vcRes.prompt).toBe("请换装 25 mm 彩色卷");

    const noMediaCaps: UnifiedPrintCapabilities = {
      ...CAPS_PT,
      loaded_media: { kind: "no_media", width_mm: 0, media_type: 0 },
    };
    const noMediaRes = evaluatePrintMediaMismatch({
      doc: makeDoc("monochrome"),
      printer: { ...PRINTER_PT, media_width_mm: 0, supply: null },
      capabilities: noMediaCaps,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_PT],
      capabilitiesById: new Map([[PRINTER_PT.id, noMediaCaps]]),
    });
    expect(noMediaRes.mismatch).toBe(true);
    expect(noMediaRes.reason).toBe("no_media");
    expect(noMediaRes.loadedLabel).toBe("未装耗材");

    // Epson standard tape uses media_type = 0 with width_mm = 24 -> MUST match!
    const epsonMatch = evaluatePrintMediaMismatch({
      doc: makeDoc("monochrome", {
        width_mm: 60,
        height_mm: 24,
        media_selection: {
          mode: "manual",
          adapter: "epson_labelworks",
          label: "24 mm 标签带",
          kind: "tape",
          width_mm: 24,
          length_mm: null,
          media_type: 0,
          custom: false,
        },
      }),
      printer: PRINTER_EPSON,
      capabilities: CAPS_EPSON,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [PRINTER_EPSON],
      capabilitiesById: new Map([[PRINTER_EPSON.id, CAPS_EPSON]]),
    });
    expect(epsonMatch.mismatch).toBe(false);
  });

  it("preserves non-reporting devices (FBPL, TD/RJ, IPP) and unconfirmed QL 62 mm rolls", () => {
    const manual12 = makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 12,
      media_selection: {
        mode: "manual",
        adapter: "brother_raster",
        label: "12 mm 标签带",
        kind: "tape",
        width_mm: 12,
        length_mm: null,
        custom: false,
      },
    });
    for (const [printer, caps] of [
      [PRINTER_FBPL, CAPS_FBPL],
      [PRINTER_TDRJ, CAPS_TDRJ],
      [PRINTER_IPP, null],
    ] as const) {
      const res = evaluatePrintMediaMismatch({
        doc: manual12,
        printer,
        capabilities: caps,
        settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
        tiling: TILING_OFF,
        pool: EMPTY_POOL,
        printers: [printer],
        capabilitiesById: caps ? new Map([[printer.id, caps]]) : new Map(),
      });
      expect(res.mismatch).toBe(false);
    }

    // Unconfirmed QL 62 mm roll lets existing roll confirmation handle 62 mm continuous docs
    const unconfirmedQlPrinter: UnifiedPrintPrinter = {
      ...PRINTER_QL_BICOLOR,
      roll_media_kind: "unknown",
      roll_media_confirmable: true,
    };
    const unconfirmedQlCaps: UnifiedPrintCapabilities = {
      ...CAPS_QL_BICOLOR,
      roll_media_kind: "unknown",
      roll_media_confirmable: true,
    };
    const ql62Doc = makeDoc("bicolor_black_red", {
      width_mm: 100,
      height_mm: 62,
      media_selection: {
        mode: "manual",
        adapter: "brother_ql",
        label: "62 mm 连续卷",
        kind: "tape",
        width_mm: 62,
        length_mm: null,
        custom: false,
      },
    });
    const qlRes = evaluatePrintMediaMismatch({
      doc: ql62Doc,
      printer: unconfirmedQlPrinter,
      capabilities: unconfirmedQlCaps,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: EMPTY_POOL,
      printers: [unconfirmedQlPrinter],
      capabilitiesById: new Map([[unconfirmedQlPrinter.id, unconfirmedQlCaps]]),
    });
    expect(qlRes.mismatch).toBe(false);
  });

  it("blocks print-pool submission when a candidate printer has mismatched media, and allows when all match", () => {
    const peer12: UnifiedPrintPrinter = {
      ...PRINTER_PT_PEER,
      id: "pt-12",
      name: "PT-P950NW-12mm",
      media_width_mm: 12,
      supply: { width_mm: 12 },
    };
    const doc24 = makeDoc("monochrome", { width_mm: 60, height_mm: 24 });

    const mismatchPool = evaluatePrintMediaMismatch({
      doc: doc24,
      printer: PRINTER_PT,
      capabilities: CAPS_PT,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: { ...EMPTY_POOL, candidateIds: ["pt-12"], split: true },
      printers: [PRINTER_PT, peer12],
      capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
    });
    expect(mismatchPool.mismatch).toBe(true);
    expect(mismatchPool.reason).toBe("pool");
    expect(mismatchPool.prompt).toBe("候选设备耗材不符");
    expect(mismatchPool.incompatiblePoolIds).toEqual(["pt-12"]);

    const okPool = evaluatePrintMediaMismatch({
      doc: doc24,
      printer: PRINTER_PT,
      capabilities: CAPS_PT,
      settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
      tiling: TILING_OFF,
      pool: { ...EMPTY_POOL, candidateIds: [PRINTER_PT_PEER.id], split: true },
      printers: [PRINTER_PT, PRINTER_PT_PEER],
      capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
    });
    expect(okPool.mismatch).toBe(false);
  });

  it("allows tiling for oversized custom/follow_loaded docs, but still blocks manual catalog mismatches", () => {
    const oversizedCustom = makeDoc("monochrome", {
      width_mm: 120,
      height_mm: 48,
      media_selection: { mode: "manual", label: "自定义尺寸", custom: true },
    });
    expect(
      evaluatePrintMediaMismatch({
        doc: oversizedCustom,
        printer: PRINTER_PT,
        capabilities: CAPS_PT,
        settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
        tiling: TILING_OFF,
        pool: EMPTY_POOL,
        printers: [PRINTER_PT],
        capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
      }).mismatch,
    ).toBe(true);
    expect(
      evaluatePrintMediaMismatch({
        doc: oversizedCustom,
        printer: PRINTER_PT,
        capabilities: CAPS_PT,
        settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
        tiling: TILING_ON,
        pool: EMPTY_POOL,
        printers: [PRINTER_PT],
        capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
      }).mismatch,
    ).toBe(false);

    const manual12 = makeDoc("monochrome", {
      width_mm: 120,
      height_mm: 10.58,
      media_selection: {
        mode: "manual",
        adapter: "brother_raster",
        label: "12 mm 标签带",
        kind: "tape",
        width_mm: 12,
        length_mm: null,
        custom: false,
      },
    });
    expect(
      evaluatePrintMediaMismatch({
        doc: manual12,
        printer: PRINTER_PT,
        capabilities: CAPS_PT,
        settings: DEFAULT_UNIFIED_DRAFT_SETTINGS,
        tiling: TILING_ON,
        pool: EMPTY_POOL,
        printers: [PRINTER_PT],
        capabilitiesById: new Map([[PRINTER_PT.id, CAPS_PT]]),
      }).mismatch,
    ).toBe(true);
  });
});

function MismatchDialogHarness({ host }: { readonly host: UnifiedPrintHostServices }) {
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
  const [doc, setDoc] = useState<UnifiedDocument>(() =>
    makeDoc("monochrome", {
      width_mm: 60,
      height_mm: 10.58,
      media_selection: {
        mode: "manual",
        adapter: "brother_raster",
        label: "12 mm 标签带",
        kind: "tape",
        width_mm: 12,
        length_mm: null,
        media_type: 1,
        custom: false,
      },
    }),
  );
  return (
    <UnifiedPrintDialog
      open
      document={doc}
      printers={[PRINTER_PT]}
      selectedPrinterId={PRINTER_PT.id}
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
      onSyncPaperFromDevice={() =>
        setDoc((prev) => ({
          ...prev,
          canvas: {
            ...prev.canvas,
            height_mm: 24,
            media_selection: { mode: "follow_loaded" },
          },
        }))
      }
      onClose={vi.fn()}
    />
  );
}

describe("UnifiedPrintDialog pre-submit media mismatch UI & local preview", () => {
  it("renders local preview, shows both selected & loaded media, blocks submit (including resume), and unblocks after matching loaded", async () => {
    setupExportMock();
    const host = makeHost({ [PRINTER_PT.id]: CAPS_PT });
    render(<MismatchDialogHarness host={host} />);

    // 1. Mismatch banner displays prompt, doc media, loaded media, and match action
    await waitFor(() => expect(screen.getByTestId("uprint-media-mismatch-banner")).toBeTruthy());
    expect(screen.getByTestId("uprint-media-mismatch-prompt").textContent).toBe(
      "请换装 12 mm 标签带",
    );
    expect(screen.getByTestId("uprint-media-doc-chip").textContent).toBe("文档：12 mm 标签带");
    expect(screen.getByTestId("uprint-media-loaded-chip").textContent).toContain("装载：");
    expect(screen.getByTestId("uprint-media-loaded-chip").textContent).toContain("24");

    // 2. Preview renders cleanly for selected consumable without hitting backend /api/print/preview
    await waitFor(() => expect(screen.getByTestId("unified-preview-image")).toBeTruthy());
    expect(host.previewPrint).not.toHaveBeenCalled();

    // 3. Submit button is disabled; even after applying resume override it stays blocked
    expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByTestId("open-resume-modal-btn"));
    fireEvent.click(screen.getByTestId("resume-apply-editor-btn"));
    await waitFor(() => expect(screen.getByTestId("active-resume-banner")).toBeTruthy());
    expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(true);
    expect(host.submitNativeJob).not.toHaveBeenCalled();

    // 4. Click one-click "匹配当前装载" -> mismatch clears, backend preview runs, submit succeeds
    fireEvent.click(screen.getByTestId("uprint-match-loaded-media"));
    await waitFor(() => expect(screen.queryByTestId("uprint-media-mismatch-banner")).toBeNull());
    await waitFor(() => expect(host.previewPrint).toHaveBeenCalledTimes(1));
    await waitFor(() => {
      expect((screen.getByTestId("uprint-submit-btn") as HTMLButtonElement).disabled).toBe(false);
    });
    fireEvent.click(screen.getByTestId("uprint-submit-btn"));
    await waitFor(() => expect(host.submitNativeJob).toHaveBeenCalledTimes(1));
  });
});
