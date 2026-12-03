// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import {
  buildInitialDraftSettings,
  coordinateDraftSettings,
  serializeSettingsForBackend,
  validateDraftSettings,
} from "./unified-print-settings.ts";
import {
  CAPS_EPSON,
  CAPS_PT,
  makeDoc,
  PRINTER_EPSON,
  PRINTER_PT,
  TINY_PNG_BASE64,
} from "./unified-print-test-fixtures.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
} from "./unified-print-types.ts";
import { VendorOptionsPanel } from "./VendorOptionsPanel.tsx";

afterEach(cleanup);

const CAPS_EPSON_PRECUT: UnifiedPrintCapabilities = {
  ...CAPS_EPSON,
  default_settings: {
    ...CAPS_EPSON.default_settings,
    pre_print_cut: true,
  },
  fields: {
    ...CAPS_EPSON.fields,
    pre_print_cut: {
      supported: true,
      default: true,
      head_to_cutter_mm: 5.0,
      head_to_cutter_dots: 60,
    },
  },
};

const CAPS_EPSON_DIE_CUT: UnifiedPrintCapabilities = {
  ...CAPS_EPSON,
  fields: {
    ...CAPS_EPSON.fields,
    pre_print_cut: {
      supported: false,
      reason: "当前定长/模切耗材不支持打印前裁切",
    },
  },
};

describe("Epson 打印前裁切 (Unified Print Dialog)", () => {
  it("shows toggle only on supported Epson continuous cut modes with exact label, tooltip, and default ON", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc);
    expect(draft.pre_print_cut).toBe(true);

    const onChange = vi.fn();
    const { rerender } = render(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_EPSON}
        capabilities={CAPS_EPSON_PRECUT}
        loadingCapabilities={false}
        capabilitiesError={null}
        supplyCatalog={null}
        settings={draft}
        busy={false}
        savingRollKind={false}
        canUndoConfig={false}
        onChange={onChange}
        onRetryCapabilities={vi.fn()}
      />,
    );

    const toggle = screen.getByTestId("epson-pre-print-cut-toggle");
    expect(toggle.getAttribute("role")).toBe("switch");
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    const labelEl = toggle.closest("label");
    expect(labelEl?.textContent).toContain("打印前裁切");
    expect(labelEl?.getAttribute("title")).toBe("裁掉带头空白");

    // Toggling off emits { pre_print_cut: false }
    fireEvent.click(toggle);
    expect(onChange).toHaveBeenCalledWith({ pre_print_cut: false }, "pre_print_cut");

    // Hidden when Epson cut_mode === "none"
    rerender(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_EPSON}
        capabilities={CAPS_EPSON_PRECUT}
        loadingCapabilities={false}
        capabilitiesError={null}
        supplyCatalog={null}
        settings={{ ...draft, cut_mode: "none" }}
        busy={false}
        savingRollKind={false}
        canUndoConfig={false}
        onChange={onChange}
        onRetryCapabilities={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("epson-pre-print-cut-toggle")).toBeNull();

    // Hidden on Epson die-cut (pre_print_cut.supported === false)
    rerender(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_EPSON}
        capabilities={CAPS_EPSON_DIE_CUT}
        loadingCapabilities={false}
        capabilitiesError={null}
        supplyCatalog={null}
        settings={draft}
        busy={false}
        savingRollKind={false}
        canUndoConfig={false}
        onChange={onChange}
        onRetryCapabilities={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("epson-pre-print-cut-toggle")).toBeNull();

    // Hidden on Brother PT
    const ptDraft = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc);
    rerender(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_PT}
        capabilities={CAPS_PT}
        loadingCapabilities={false}
        capabilitiesError={null}
        supplyCatalog={null}
        settings={ptDraft}
        busy={false}
        savingRollKind={false}
        canUndoConfig={false}
        onChange={onChange}
        onRetryCapabilities={vi.fn()}
      />,
    );
    expect(screen.queryByTestId("epson-pre-print-cut-toggle")).toBeNull();
  });

  it("serializes, coordinates, validates, and defaults legacy drafts cleanly", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });

    // Legacy draft without pre_print_cut defaults to true
    const legacyDraft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc, {
      mode: "fast",
      cut_mode: "each_label",
    });
    expect(legacyDraft.pre_print_cut).toBe(true);
    expect(
      serializeSettingsForBackend(legacyDraft, PRINTER_EPSON, CAPS_EPSON_PRECUT, doc).pre_print_cut,
    ).toBe(true);

    // Turning off serializes pre_print_cut: false and passes validation
    const offDraft: UnifiedPrintDraftSettings = { ...legacyDraft, pre_print_cut: false };
    expect(
      serializeSettingsForBackend(offDraft, PRINTER_EPSON, CAPS_EPSON_PRECUT, doc).pre_print_cut,
    ).toBe(false);
    expect(validateDraftSettings(offDraft, PRINTER_EPSON, CAPS_EPSON_PRECUT, doc)).toEqual([]);

    // Switching cut_mode to "none" resets pre_print_cut back to true and omits it from backend payload
    const noneDraft = coordinateDraftSettings(
      { ...offDraft, cut_mode: "none" },
      PRINTER_EPSON,
      CAPS_EPSON_PRECUT,
      doc,
      "cut_mode",
    );
    expect(noneDraft.pre_print_cut).toBe(true);
    expect(
      serializeSettingsForBackend(noneDraft, PRINTER_EPSON, CAPS_EPSON_PRECUT, doc).pre_print_cut,
    ).toBeUndefined();

    // Switching to Brother PT or Epson die-cut resets pre_print_cut and omits it
    const toBrother = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, doc, {
      pre_print_cut: false,
    });
    expect(toBrother.pre_print_cut).toBe(true);
    expect(
      serializeSettingsForBackend(toBrother, PRINTER_PT, CAPS_PT, doc).pre_print_cut,
    ).toBeUndefined();

    // Direct validation rejects pre_print_cut: false on unsupported die-cut or cut_mode=none
    expect(validateDraftSettings(offDraft, PRINTER_EPSON, CAPS_EPSON_DIE_CUT, doc)[0]).toContain(
      "不支持打印前裁切",
    );
    expect(
      validateDraftSettings(
        { ...offDraft, cut_mode: "none" },
        PRINTER_EPSON,
        CAPS_EPSON_PRECUT,
        doc,
      )[0],
    ).toContain("打印前裁切");
  });

  it("renders leading pad strip, updated page length, estimated total usage, and pre-cut badges per output page", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const draft = {
      ...buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc),
      pre_print_cut: false,
    };
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 2,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0, 0],
      cutAfter: [true, true],
      halfCutAfter: [false, false],
      leadingPadDots: [60, 0],
      leadingPadMm: [5.08, 0],
      prePrintCutBefore: [false, false],
      warnings: [],
      profile: CAPS_EPSON_PRECUT.modes[0] ?? null,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: false },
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
        uniformCopies: 2,
        recordCount: 1,
        uniqueEntries: [],
        sourceSlots: [],
        totalSourcePages: 1,
        totalOutputPages: 2,
        serialStepsConsumed: 0,
        resetAfterPrint: false,
        resetPerRecord: false,
      },
      nextSequence: null,
    };

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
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

    // Page 1: padded length 65.08 x 20.32 mm, leading pad strip visible, badge "打印前不裁切", estimated usage includes +5.08 mm
    const sizeChip = screen.getByTestId("preview-physical-size");
    expect(sizeChip.textContent).toBe("65.08 × 20.32 mm");
    expect(sizeChip.getAttribute("title")).toContain("前端补空白 5.08 mm");
    const padStrip = screen.getByTestId("preview-leading-pad");
    expect(padStrip.getAttribute("data-pad-mm")).toBe("5.08");
    expect(screen.getByTestId("preview-precut-badge").textContent).toBe("打印前不裁切");
    expect(screen.getByTestId("preview-estimated-usage").textContent).toBe("预计耗材 12.5 cm");

    // Advance to Page 2: normal 60 x 20.32 mm, no pad strip, no pre-cut badge
    fireEvent.click(screen.getByLabelText("下一张"));
    expect(screen.getByTestId("preview-physical-size").textContent).toContain("60 × 20.32 mm");
    expect(screen.queryByTestId("preview-leading-pad")).toBeNull();
    expect(screen.queryByTestId("preview-precut-badge")).toBeNull();
  });

  it("shows pre-cut positive badge on Epson group-first page when pre_print_cut is ON", () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const draft = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc);
    const preview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 2,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0, 0],
      cutAfter: [true, true],
      halfCutAfter: [false, false],
      leadingPadDots: [0, 0],
      leadingPadMm: [0, 0],
      prePrintCutBefore: [true, false],
      warnings: [],
      profile: CAPS_EPSON_PRECUT.modes[0] ?? null,
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: true },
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
        uniformCopies: 2,
        recordCount: 1,
        uniqueEntries: [],
        sourceSlots: [],
        totalSourcePages: 1,
        totalOutputPages: 2,
        serialStepsConsumed: 0,
        resetAfterPrint: false,
        resetPerRecord: false,
      },
      nextSequence: null,
    };

    render(
      <UnifiedPrintPreviewPane
        doc={doc}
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

    expect(screen.getByTestId("preview-precut-badge").textContent).toBe("打印前裁切");
    expect(screen.queryByTestId("preview-leading-pad")).toBeNull();
    fireEvent.click(screen.getByLabelText("下一张"));
    expect(screen.queryByTestId("preview-precut-badge")).toBeNull();
  });

  it("hides toggle and omits pre_print_cut when manually selecting forbidden or die-cut media, while allowing custom length continuous tape", () => {
    const doc = makeDoc("monochrome", { width_mm: 40, height_mm: 24, dpi: 300 });
    const capsWithMedia: UnifiedPrintCapabilities = {
      ...CAPS_EPSON_PRECUT,
      fields: {
        ...CAPS_EPSON_PRECUT.fields,
        expected_media_type: {
          supported: true,
          values: [
            { value: 0, label: "常规标签带", pre_print_cut_supported: true },
            { value: 16, label: "自覆膜标签带", pre_print_cut_supported: true },
            { value: 146, label: "缎带", pre_print_cut_supported: false },
            { value: 151, label: "50 mm 大卷模切", pre_print_cut_supported: false },
          ],
        },
      },
    };
    const draft = {
      ...buildInitialDraftSettings(PRINTER_EPSON, capsWithMedia, doc),
      pre_print_cut: false,
    };

    const { rerender } = render(
      <VendorOptionsPanel
        doc={doc}
        printer={PRINTER_EPSON}
        capabilities={capsWithMedia}
        loadingCapabilities={false}
        capabilitiesError={null}
        supplyCatalog={null}
        settings={draft}
        busy={false}
        savingRollKind={false}
        canUndoConfig={false}
        onChange={vi.fn()}
        onRetryCapabilities={vi.fn()}
      />,
    );

    // Custom length (40 mm) on continuous tape keeps toggle visible and serializes false
    expect(screen.getByTestId("epson-pre-print-cut-toggle")).toBeTruthy();
    expect(
      serializeSettingsForBackend(draft, PRINTER_EPSON, capsWithMedia, doc).pre_print_cut,
    ).toBe(false);

    // Manually selecting ribbon (146) or big-roll die-cut (151) hides toggle & omits pre_print_cut
    for (const manualCode of [146, 151]) {
      const manualSettings = { ...draft, expected_media_type: manualCode };
      rerender(
        <VendorOptionsPanel
          doc={doc}
          printer={PRINTER_EPSON}
          capabilities={capsWithMedia}
          loadingCapabilities={false}
          capabilitiesError={null}
          supplyCatalog={null}
          settings={manualSettings}
          busy={false}
          savingRollKind={false}
          canUndoConfig={false}
          onChange={vi.fn()}
          onRetryCapabilities={vi.fn()}
        />,
      );
      expect(screen.queryByTestId("epson-pre-print-cut-toggle")).toBeNull();
      expect(
        serializeSettingsForBackend(manualSettings, PRINTER_EPSON, capsWithMedia, doc)
          .pre_print_cut,
      ).toBeUndefined();
    }
  });

  it("shows identical non-cut badge for ON and OFF when leading blank is sufficient, and keeps leading pad strip rendered with shaped preview", async () => {
    const doc = makeDoc("monochrome", { width_mm: 60, height_mm: 24, dpi: 300 });
    const shapeProfile = {
      ...(CAPS_EPSON_PRECUT.modes[0] ?? {
        id: "fast",
        label: "高速",
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 240,
        min_length_dots: 1,
        max_length_dots: 11811,
        limitations: [],
      }),
      label_shape: {
        kind: "self_laminating",
        laminate_zone: { region: { cross_start_mm: 5.1 }, outside_printable: false },
      },
    };
    const makePreview = (preCutOn: boolean, padDots: number): UnifiedPreparedPreview => ({
      kind: "native",
      printerId: PRINTER_EPSON.id,
      adapter: "epson_labelworks",
      totalSourcePages: 1,
      totalOutputPages: 1,
      pages: [
        {
          pngBase64: TINY_PNG_BASE64,
          widthPx: 709,
          heightPx: 240,
          widthMm: 60,
          heightMm: 20.32,
          finalLengthMm: 60,
          deviceMarginMm: 0,
          hasDeviceMargin: false,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: false,
        },
      ],
      outputOrder: [0],
      cutAfter: [true],
      halfCutAfter: [false],
      leadingPadDots: [padDots],
      leadingPadMm: [padDots > 0 ? (padDots * 25.4) / 300 : 0],
      prePrintCutBefore: [false],
      warnings: [],
      profile: shapeProfile as unknown as UnifiedPreparedPreview["profile"],
      effectiveSettings: { mode: "fast", cut_mode: "each_label", pre_print_cut: preCutOn },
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
    });

    // 1. Sufficient leading blank: ON and OFF produce the exact same badge text & title
    const draftOn = buildInitialDraftSettings(PRINTER_EPSON, CAPS_EPSON_PRECUT, doc);
    const { rerender } = render(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={makePreview(true, 0)}
        loading={false}
        error={null}
        settings={draftOn}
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
    const onBadge = screen.getByTestId("preview-precut-badge");
    const onText = onBadge.textContent;
    const onTip = onBadge.getAttribute("title");

    rerender(
      <UnifiedPrintPreviewPane
        doc={doc}
        preview={makePreview(false, 0)}
        loading={false}
        error={null}
        settings={{ ...draftOn, pre_print_cut: false }}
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
    const offBadge = screen.getByTestId("preview-precut-badge");
    expect(onText).toBe("打印前不裁切");
    expect(offBadge.textContent).toBe(onText);
    expect(offBadge.getAttribute("title")).toBe(onTip);

    // 2. Shaped preview generated asynchronously must keep leading pad strip rendered alongside shaped image
    const exportMod = await import("../../canvas/export/index.ts");
    const decodeSpy = vi
      .spyOn(exportMod, "decodePngBase64ToImage")
      .mockResolvedValue({ width: 709, height: 240 } as unknown as HTMLImageElement);
    const composeSpy = vi.spyOn(exportMod, "composeShapePrintPreviewCanvas").mockReturnValue({
      toDataURL: () => "data:image/png;base64,SHAPED_MOCK",
    } as unknown as HTMLCanvasElement);
    try {
      rerender(
        <UnifiedPrintPreviewPane
          doc={doc}
          preview={makePreview(false, 60)}
          loading={false}
          error={null}
          settings={{ ...draftOn, pre_print_cut: false }}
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
      await vi.waitFor(() => {
        expect(screen.getByTestId("unified-preview-image").getAttribute("src")).toBe(
          "data:image/png;base64,SHAPED_MOCK",
        );
      });
      expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-rendered")).toBe(
        "true",
      );
      expect(screen.getByTestId("preview-leading-pad").getAttribute("data-pad-mm")).toBe("5.08");
      expect(screen.getByTestId("preview-physical-size").textContent).toBe("65.08 × 20.32 mm");
    } finally {
      decodeSpy.mockRestore();
      composeSpy.mockRestore();
    }
  });
});
