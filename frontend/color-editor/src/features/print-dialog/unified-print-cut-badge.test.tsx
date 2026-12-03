// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

const mockExportUnifiedPages = vi.fn();

vi.mock("../../canvas/export/index.ts", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../canvas/export/index.ts")>();
  return {
    ...actual,
    exportUnifiedPages: (...args: unknown[]) => mockExportUnifiedPages(...args),
  };
});

import type { UnifiedPrintPreviewResponse } from "../../host/unified-host-types.ts";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { pageCutStatusSafe, resolveEffectiveHalfCut } from "./unified-mono-adapters.ts";
import { prepareUnifiedPreview } from "./unified-print-engine.ts";
import { buildInitialDraftSettings, resolveActiveProfile } from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_FBPL,
  CAPS_QL_BICOLOR,
  CAPS_TDRJ,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_FBPL,
  PRINTER_QL_BICOLOR,
  PRINTER_TDRJ,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPrintDraftSettings,
  UnifiedPrintHostServices,
} from "./unified-print-types.ts";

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
        widthMm: 100,
        heightMm: 50,
        finalLengthMm: 100,
        deviceMarginMm: 0,
        hasDeviceMargin: false,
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
    deviceMarginDots: 0,
    deviceMarginMm: 0,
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

describe("Cut status badge normalization (P-04)", () => {
  it("never shows half-cut when half_cut_after is null on QL, TD/RJ, or FBPL tear-off", () => {
    expect(
      pageCutStatusSafe(true, null, { cut_mode: "each_label" }, true, "brother_ql").label,
    ).toBe("全切");
    expect(
      pageCutStatusSafe(true, null, { cut_mode: "each_label" }, true, "brother_tdrj").label,
    ).toBe("全切");
    expect(
      pageCutStatusSafe(false, null, { post_print: "tear_on" }, true, "brother_fbpl").label,
    ).toBe("不切割");
    expect(
      pageCutStatusSafe(false, true, { post_print: "partial_cutter" }, true, "brother_fbpl").label,
    ).toBe("半切");
    expect(
      pageCutStatusSafe(true, null, { cut_mode: "each_label", half_cut: true }, true, "brother_ql")
        .label,
    ).toBe("全切");
    expect(
      pageCutStatusSafe(
        true,
        null,
        { cut_mode: "each_label", half_cut: true },
        true,
        "epson_labelworks",
      ).label,
    ).toBe("全切 · 半切");
    expect(
      pageCutStatusSafe(
        false,
        null,
        { cut_mode: "none", half_cut: true },
        false,
        "epson_labelworks",
      ).label,
    ).toBe("半切");
    expect(
      pageCutStatusSafe(
        true,
        false,
        { cut_mode: "each_label", half_cut: false },
        true,
        "epson_labelworks",
      ).label,
    ).toBe("全切");
  });

  it("normalizes null half_cut_after from QL, TD/RJ, FBPL, and Epson preview responses end-to-end", async () => {
    setupExportMock();
    const cases = [
      {
        name: "QL-820NWB bicolor",
        doc: makeDoc("bicolor_black_red", { width_mm: 100, height_mm: 62, dpi: 300 }),
        printer: PRINTER_QL_BICOLOR,
        caps: CAPS_QL_BICOLOR,
        cutAfter: [true],
        halfCutAfter: [null] as readonly (boolean | null)[],
        effectiveSettings: { mode: "standard", cut_mode: "each_label", two_color: true },
        expectedHalfCut: [false] as readonly (boolean | null)[],
        expectedLabel: "全切",
      },
      {
        name: "TD-4550DNWB",
        doc: makeDoc("monochrome", { width_mm: 100, height_mm: 50, dpi: 300 }),
        printer: PRINTER_TDRJ,
        caps: CAPS_TDRJ,
        cutAfter: [true],
        halfCutAfter: [null] as readonly (boolean | null)[],
        effectiveSettings: { mode: "standard", cut_mode: "each_label" },
        expectedHalfCut: [false] as readonly (boolean | null)[],
        expectedLabel: "全切",
      },
      {
        name: "TD-4420TN FBPL tear_on",
        doc: makeDoc("monochrome", { width_mm: 100, height_mm: 50, dpi: 203 }),
        printer: PRINTER_FBPL,
        caps: CAPS_FBPL,
        cutAfter: [false],
        halfCutAfter: [null] as readonly (boolean | null)[],
        effectiveSettings: { mode: "standard", post_print: "tear_on" },
        expectedHalfCut: [false] as readonly (boolean | null)[],
        expectedLabel: "不切割",
      },
      {
        name: "Epson LW-Z5000 with half_cut enabled",
        doc: makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 360 }),
        printer: PRINTER_EPSON,
        caps: CAPS_EPSON,
        cutAfter: [true],
        halfCutAfter: [null] as readonly (boolean | null)[],
        effectiveSettings: { mode: "standard", cut_mode: "each_label", half_cut: true },
        expectedHalfCut: [null] as readonly (boolean | null)[],
        expectedLabel: "全切 · 半切",
      },
    ];

    for (const tc of cases) {
      const settings: UnifiedPrintDraftSettings = buildInitialDraftSettings(
        tc.printer,
        tc.caps,
        tc.doc,
      );
      const previewResponse = {
        source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
        output_order: [0],
        cut_after: [...tc.cutAfter],
        half_cut_after: [...tc.halfCutAfter],
        half_cut_requested: Boolean(tc.effectiveSettings.half_cut),
        effective_settings: tc.effectiveSettings,
        profile: resolveActiveProfile(tc.caps, settings),
        priority: 50,
        media_signature: "sig-1",
        target_fingerprint: "a".repeat(64),
        warnings: [],
        dispatch_mode: "fixed" as const,
        auto_distribute: false,
        scheduling: {
          reason: "单机打印",
          strategy: "model_and_media",
          selected_printer_id: tc.printer.id,
          targets: [],
          candidates: [
            {
              printer_id: tc.printer.id,
              name: tc.printer.name,
              eligible: true,
              reasons: [],
              queue_pages: 0,
            },
          ],
        },
        variants: [],
      } as unknown as UnifiedPrintPreviewResponse;
      const host: UnifiedPrintHostServices = {
        getPrintCapabilities: vi.fn(async () => tc.caps),
        previewPrint: vi.fn(async () => previewResponse),
        submitNativeJob: vi.fn(),
      };

      const preview: UnifiedPreparedPreview = await prepareUnifiedPreview({
        doc: tc.doc,
        printer: tc.printer,
        capabilities: tc.caps,
        printers: [tc.printer],
        capabilitiesById: new Map([[tc.printer.id, tc.caps]]),
        settings,
        range: {
          range_mode: "all",
          row_start: 1,
          row_end: null,
          range_every: 1,
          include_hidden: false,
          copies: 1,
          copies_column: "",
          serial_count: 1,
          auto_row_length: false,
          reset_after_print: true,
          reset_per_record: false,
          job_title: tc.name,
        },
        tiling: {
          enabled: false,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: null,
        },
        pool: {
          strategy: "model_and_media",
          candidateIds: [],
          priority: 50,
          split: false,
        },
        dataInput: null,
        sequenceInput: null,
        templateId: null,
        draftId: null,
        host,
      });

      expect(preview.halfCutAfter, tc.name).toEqual(tc.expectedHalfCut);

      render(
        <UnifiedPrintPreviewPane
          doc={tc.doc}
          preview={preview}
          loading={false}
          error={null}
          settings={settings}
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

      expect(screen.getByTestId("preview-cut-badge").textContent, tc.name).toBe(tc.expectedLabel);
      cleanup();
    }
  });

  it("suppresses null half-cut when capabilities declare half_cut unsupported (F9-2)", () => {
    const epsonNoHalfCaps = {
      ...CAPS_EPSON,
      fields: {
        ...CAPS_EPSON.fields,
        half_cut: { supported: false, reason: "该机型不支持半切" },
      },
    };
    expect(
      resolveEffectiveHalfCut(null, { half_cut: true }, "epson_labelworks", epsonNoHalfCaps),
    ).toBe(false);
    expect(
      pageCutStatusSafe(
        true,
        null,
        { cut_mode: "each_label", half_cut: true },
        true,
        "epson_labelworks",
        epsonNoHalfCaps,
      ).label,
    ).toBe("全切");
  });

  it("does not clamp die-cut margin up to continuous min when QL switches to die-cut (F9-1)", async () => {
    setupExportMock();
    const doc = makeDoc("monochrome", { width_mm: 90, height_mm: 29, dpi: 300 });
    const qlContCaps = {
      ...CAPS_QL_BICOLOR,
      color_capability: "monochrome_1bit",
      roll_media_kind: "dk_2205_mono",
      fields: {
        ...CAPS_QL_BICOLOR.fields,
        margin_mm: { supported: true, adjustable: true, min: 2.9633, max: 127, step: 0.5 },
      },
    };
    const settings = {
      ...buildInitialDraftSettings(PRINTER_QL_BICOLOR, qlContCaps, doc),
      media_code: "29x90",
      margin_mm: null,
    };
    const previewPayloads: Record<string, unknown>[] = [];
    const host: UnifiedPrintHostServices = {
      getPrintCapabilities: vi.fn(),
      previewPrint: vi.fn(async (body) => {
        previewPayloads.push(body as Record<string, unknown>);
        return {
          source_pages: [{ png_base64: TINY_PNG_BASE64, width: 300, height: 120 }],
          output_order: [0],
          cut_after: [true],
          half_cut_after: [null],
          half_cut_requested: false,
          effective_settings: { mode: "standard", cut_mode: "each_label", media_code: "29x90" },
          profile: resolveActiveProfile(qlContCaps, settings) ?? qlContCaps.modes[0],
          media_signature: "sig-ql-dc",
          target_fingerprint: "a".repeat(64),
          dispatch_mode: "fixed",
          priority: 50,
          scheduling: {
            reason: "单机打印",
            strategy: "model_and_media",
            selected_printer_id: PRINTER_QL_BICOLOR.id,
            targets: [],
            candidates: [
              { printer_id: PRINTER_QL_BICOLOR.id, name: "QL", eligible: true, reasons: [] },
            ],
          },
          warnings: [],
        } as unknown as UnifiedPrintPreviewResponse;
      }),
      submitNativeJob: vi.fn(),
    };

    await prepareUnifiedPreview({
      doc,
      printer: PRINTER_QL_BICOLOR,
      printers: [PRINTER_QL_BICOLOR],
      capabilities: qlContCaps,
      capabilitiesById: new Map([[PRINTER_QL_BICOLOR.id, qlContCaps]]),
      settings,
      range: {
        range_mode: "all",
        row_start: 1,
        row_end: null,
        range_every: 1,
        include_hidden: false,
        copies: 1,
        copies_column: "",
        serial_count: 1,
        auto_row_length: false,
        reset_after_print: true,
        reset_per_record: false,
        job_title: "QL DieCut",
      },
      tiling: { enabled: false, width_mm: 90, height_mm: 29, overlap_mm: 0, selected_tiles: null },
      pool: { strategy: "model_and_media", candidateIds: [], priority: 50, split: false },
      dataInput: null,
      sequenceInput: null,
      templateId: null,
      draftId: null,
      host,
    });

    expect(previewPayloads).toHaveLength(1);
    const sentSettings = previewPayloads[0]?.settings as Record<string, unknown> | undefined;
    expect(sentSettings?.margin_mm).toBeUndefined();
  });
});
