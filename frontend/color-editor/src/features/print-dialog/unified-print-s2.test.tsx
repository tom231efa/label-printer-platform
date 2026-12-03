// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UnifiedBrotherQlTdrjFields } from "./UnifiedBrotherQlTdrjFields.tsx";
import { UnifiedPrintPreviewPane } from "./UnifiedPrintPreviewPane.tsx";
import { evaluateTilingSupport } from "./unified-mono-adapters.ts";
import {
  buildInitialDraftSettings,
  serializeSettingsForBackend,
} from "./unified-print-settings.ts";
import {
  CAPS_PT,
  CAPS_QL2_NOCUT,
  CAPS_TDRJ,
  makeDoc,
  PRINTER_PT,
  PRINTER_QL2_NOCUT,
  PRINTER_TDRJ,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPreparedPreview, UnifiedPrintCapabilities } from "./unified-print-types.ts";

afterEach(cleanup);

function makeTdrjRawBlockBase64(options: {
  readonly sensorModeByte: 0 | 1 | 2;
  readonly widthMm?: number;
  readonly lengthMm?: number;
  readonly printablePins?: number;
  readonly printableLengthDots?: number;
  readonly labelPitchDots?: number;
  readonly withCommandPrefix?: boolean;
}): string {
  const block = new Uint8Array(127);
  block[0] = 0x3f;
  block[2] = options.widthMm ?? 51;
  const len = options.lengthMm ?? 0;
  block[3] = len & 0xff;
  block[4] = (len >> 8) & 0xff;
  const pins = options.printablePins ?? 560;
  block[8] = pins & 0xff;
  block[9] = (pins >> 8) & 0xff;
  const printLen = options.printableLengthDots ?? 0;
  block[10] = printLen & 0xff;
  block[11] = (printLen >> 8) & 0xff;
  const pitch = options.labelPitchDots ?? 0;
  block[111] = pitch & 0xff;
  block[112] = (pitch >> 8) & 0xff;
  block[121] = options.sensorModeByte;

  let bytes = block;
  if (options.withCommandPrefix) {
    bytes = new Uint8Array(132);
    bytes.set([0x1b, 0x69, 0x55, 0x77, 0x01], 0);
    bytes.set(block, 5);
  }
  let bin = "";
  for (const b of bytes) bin += String.fromCharCode(b);
  return btoa(bin);
}

describe("F2 print-dialog fixes (S-06, S-11, S-23)", () => {
  it("S-06: hides editable margin and omits margin_mm on TD/RJ die-cut & black-mark (media_shape=rectangular)", () => {
    const doc = makeDoc("monochrome");
    const firstMode = CAPS_TDRJ.modes[0];
    if (!firstMode) throw new Error("Missing CAPS_TDRJ mode");
    const tdrjCaps: UnifiedPrintCapabilities = {
      ...CAPS_TDRJ,
      modes: [
        {
          ...firstMode,
          media_shape: "rectangular",
          label_length_mm: 152,
          min_length_dots: 1700,
          max_length_dots: 1700,
        },
      ],
      default_settings: {
        ...CAPS_TDRJ.default_settings,
        media_code: "102x152",
        margin_mm: 3,
      },
      fields: {
        ...CAPS_TDRJ.fields,
        margin_mm: {
          supported: true,
          adjustable: true,
          min: 3,
          max: 127,
          continuous_min: 3,
          continuous_max: 127,
        },
        media_code: {
          supported: true,
          synthesis_supported: true,
          allow_raw: true,
          values: [
            {
              code: "rd_58",
              name: "58mm",
              sensor_mode: "continuous",
              width_mm: 58,
              printable_pins: 672,
            },
            {
              code: "102x152",
              name: "102x152mm",
              sensor_mode: "die_cut",
              width_mm: 102,
              length_mm: 152,
              printable_pins: 1157,
              printable_length_dots: 1700,
            },
            {
              code: "50x30mark",
              name: "50x30mm",
              sensor_mode: "black_mark",
              width_mm: 50,
              length_mm: 30,
              printable_pins: 560,
              printable_length_dots: 300,
            },
          ],
        },
      },
    };

    // 1. Die-cut preset: margin input hidden and margin_mm omitted even when draft retains 3 mm
    const dieCutDraft = buildInitialDraftSettings(PRINTER_TDRJ, tdrjCaps, doc, {
      media_code: "102x152",
      margin_mm: 3,
    });
    const dieCutPayload = serializeSettingsForBackend(dieCutDraft, PRINTER_TDRJ, tdrjCaps, doc);
    expect(dieCutPayload.margin_mm).toBeUndefined();

    const { container, rerender } = render(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={tdrjCaps}
        settings={dieCutDraft}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );
    expect(container.querySelector("#uprint-tdrj-margin")).toBeNull();

    // 2. Black-mark preset: margin input hidden and margin_mm omitted
    const markDraft = { ...dieCutDraft, media_code: "50x30mark", margin_mm: 4 };
    expect(
      serializeSettingsForBackend(markDraft, PRINTER_TDRJ, tdrjCaps, doc).margin_mm,
    ).toBeUndefined();
    rerender(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={tdrjCaps}
        settings={markDraft}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );
    expect(container.querySelector("#uprint-tdrj-margin")).toBeNull();

    // 3. Continuous preset (even when default fields.margin_mm.supported is false with continuous_max): shown and sent
    const dieCutDefaultCaps: UnifiedPrintCapabilities = {
      ...tdrjCaps,
      fields: {
        ...tdrjCaps.fields,
        margin_mm: {
          supported: false,
          adjustable: false,
          min: 0,
          max: 0,
          continuous_min: 3,
          continuous_max: 127,
        },
      },
    };
    const contDraft = { ...dieCutDraft, media_code: "rd_58", margin_mm: 3.5 };
    expect(
      serializeSettingsForBackend(contDraft, PRINTER_TDRJ, dieCutDefaultCaps, doc).margin_mm,
    ).toBe(3.5);
    rerender(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_TDRJ}
        capabilities={dieCutDefaultCaps}
        settings={contDraft}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );
    expect(container.querySelector("#uprint-tdrj-margin")).not.toBeNull();

    // 4. Raw die-cut vs raw continuous paper block
    const rawDieCut = makeTdrjRawBlockBase64({
      sensorModeByte: 1,
      lengthMm: 26,
      printableLengthDots: 272,
    });
    const rawCont = makeTdrjRawBlockBase64({ sensorModeByte: 0 });
    expect(
      serializeSettingsForBackend(
        { ...dieCutDraft, media_code: "raw", media_block_base64: rawDieCut, margin_mm: 5 },
        PRINTER_TDRJ,
        tdrjCaps,
        doc,
      ).margin_mm,
    ).toBeUndefined();
    expect(
      serializeSettingsForBackend(
        { ...dieCutDraft, media_code: "raw", media_block_base64: rawCont, margin_mm: 5 },
        PRINTER_TDRJ,
        tdrjCaps,
        doc,
      ).margin_mm,
    ).toBe(5);
  });

  it("S-23: groups QL2 specialty shapes into dedicated optgroup without appending '模切' suffix", () => {
    const doc = makeDoc("monochrome");
    const ql2Caps: UnifiedPrintCapabilities = {
      ...CAPS_QL2_NOCUT,
      fields: {
        ...CAPS_QL2_NOCUT.fields,
        media_code: {
          supported: true,
          values: [
            { code: "62", name: "62 mm", kind: "continuous", shape: "continuous", width_mm: 62 },
            {
              code: "29x90",
              name: "29×90 mm",
              kind: "die_cut",
              shape: "rectangular",
              width_mm: 29,
              length_mm: 90,
            },
            {
              code: "24dia",
              name: "24 mm 圆形",
              kind: "die_cut",
              shape: "round",
              width_mm: 24,
              length_mm: 24,
            },
            {
              code: "25x254wristband",
              name: "25.4×254 mm 腕带",
              kind: "die_cut",
              shape: "wristband",
              width_mm: 25.4,
              length_mm: 254,
            },
            {
              code: "57x26pricetag",
              name: "57×13 mm 价签",
              kind: "die_cut",
              shape: "price_tag",
              width_mm: 57,
              length_mm: 26,
            },
            {
              code: "30x18glasses",
              name: "30×18 mm 眼镜标签",
              kind: "die_cut",
              shape: "glasses",
              width_mm: 30,
              length_mm: 18,
            },
            {
              code: "47x71selfexpiring",
              name: "47×71 mm 自失效标签",
              kind: "die_cut",
              shape: "self_expiring",
              width_mm: 47,
              length_mm: 71,
            },
          ],
        },
      },
    };
    const draft = buildInitialDraftSettings(PRINTER_QL2_NOCUT, ql2Caps, doc);
    render(
      <UnifiedBrotherQlTdrjFields
        doc={doc}
        printer={PRINTER_QL2_NOCUT}
        capabilities={ql2Caps}
        settings={draft}
        busy={false}
        savingRollKind={false}
        onChange={vi.fn()}
      />,
    );

    const select = screen.getByTestId("ql-media-code-select");
    const groups = Array.from(select.querySelectorAll("optgroup"));
    expect(groups.map((g) => g.label)).toEqual(["连续卷", "模切标签", "专用异形标签"]);

    const dieCutOptions = Array.from(groups[1]?.querySelectorAll("option") ?? []).map((o) => ({
      value: o.value,
      text: o.textContent,
    }));
    expect(dieCutOptions).toEqual([
      { value: "29x90", text: "29 × 90 mm 模切" },
      { value: "24dia", text: "24 mm 圆形" },
    ]);

    const specialOptions = Array.from(groups[2]?.querySelectorAll("option") ?? []).map((o) => ({
      value: o.value,
      text: o.textContent,
    }));
    expect(specialOptions).toEqual([
      { value: "25x254wristband", text: "25.4 × 254 mm 腕带" },
      { value: "57x26pricetag", text: "57 × 13 mm 价签" },
      { value: "30x18glasses", text: "30 × 18 mm 眼镜标签" },
      { value: "47x71selfexpiring", text: "47 × 71 mm 自失效标签" },
    ]);
    for (const opt of specialOptions) {
      expect(opt.text).not.toContain("模切");
    }
  });

  it("S-11: rejects tiling for TD/RJ raw die-cut/black-mark blocks and forwards backend fields.tiling.reason", () => {
    const rawDieCut127 = makeTdrjRawBlockBase64({
      sensorModeByte: 1,
      lengthMm: 26,
      printableLengthDots: 272,
    });
    const rawBlackMark127 = makeTdrjRawBlockBase64({
      sensorModeByte: 2,
      lengthMm: 40,
      printableLengthDots: 420,
    });
    const rawWireZeroDieCut = makeTdrjRawBlockBase64({
      sensorModeByte: 0,
      lengthMm: 30,
      printableLengthDots: 310,
      labelPitchDots: 360,
    });
    const rawDieCut132 = makeTdrjRawBlockBase64({
      sensorModeByte: 1,
      lengthMm: 50,
      printableLengthDots: 540,
      withCommandPrefix: true,
    });
    const rawContinuous127 = makeTdrjRawBlockBase64({ sensorModeByte: 0 });

    for (const b64 of [rawDieCut127, rawBlackMark127, rawWireZeroDieCut, rawDieCut132]) {
      const verdict = evaluateTilingSupport({
        printer: PRINTER_TDRJ,
        capabilities: CAPS_TDRJ,
        profile: CAPS_TDRJ.modes[0] ?? null,
        settings: { media_code: "raw", media_block_base64: b64 },
      });
      expect(verdict.supported).toBe(false);
    }

    expect(
      evaluateTilingSupport({
        printer: PRINTER_TDRJ,
        capabilities: CAPS_TDRJ,
        profile: CAPS_TDRJ.modes[0] ?? null,
        settings: { media_code: "raw", media_block_base64: rawContinuous127 },
      }).supported,
    ).toBe(true);

    // Backend fields.tiling.supported === false preserves exact backend reason
    const fleCaps: UnifiedPrintCapabilities = {
      ...CAPS_PT,
      fields: {
        ...CAPS_PT.fields,
        tiling: { supported: false, reason: "模切标签不支持分片" },
      },
    };
    const fleVerdict = evaluateTilingSupport({
      printer: PRINTER_PT,
      capabilities: fleCaps,
      profile: fleCaps.modes[0] ?? null,
      settings: null,
    });
    expect(fleVerdict).toEqual({
      supported: false,
      reasonKey: null,
      rawReason: "模切标签不支持分片",
    });
  });

  it("S-08: enables shape preview for round/CD-DVD/document shapes and disables for plain continuous or tiling", () => {
    const rawDoc = makeDoc("monochrome");
    const baseDoc = {
      ...rawDoc,
      canvas: { ...rawDoc.canvas, width_mm: 52.32, height_mm: 52.32 },
    };
    const settings = buildInitialDraftSettings(PRINTER_PT, CAPS_PT, baseDoc);
    const basePreview: UnifiedPreparedPreview = {
      kind: "native",
      printerId: "ql-1",
      adapter: "brother_ql",
      totalSourcePages: 1,
      totalOutputPages: 1,
      pages: [
        {
          pngBase64: "iVBORw0KGgo=",
          widthPx: 618,
          heightPx: 618,
          widthMm: 52.32,
          heightMm: 52.32,
          sourceIndex: 0,
          cutAfter: true,
          halfCutAfter: null,
        },
      ],
      outputOrder: [0],
      cutAfter: [true],
      halfCutAfter: [null],
      warnings: [],
      profile: {
        id: "normal",
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 618,
        min_length_dots: 618,
        max_length_dots: 618,
        media_shape: "round",
        center_hole_no_print_mm: 22,
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      } as UnifiedPreparedPreview["profile"],
      effectiveSettings: null,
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

    const commonProps = {
      loading: false,
      error: null,
      settings,
      tilingSupported: false,
      activeResume: null,
      canOpenResume: false,
      canMatchDevice: false,
      matchingDevice: false,
      diagnostics: [],
      monoComparePair: null,
      onRetryPreview: vi.fn(),
      onOpenTiling: vi.fn(),
      onOpenResume: vi.fn(),
      onMatchDevice: vi.fn(),
      onToggleMonoCompare: vi.fn(),
    };

    const { rerender } = render(
      <UnifiedPrintPreviewPane
        {...commonProps}
        doc={baseDoc}
        preview={basePreview}
        tiling={{
          enabled: false,
          width_mm: 52.32,
          height_mm: 52.32,
          overlap_mm: 0,
          selected_tiles: null,
        }}
      />,
    );
    const img = screen.getByTestId("unified-preview-image");
    expect(img.getAttribute("data-shape-kind")).toBe("round");

    // Disabled when tiling is active
    rerender(
      <UnifiedPrintPreviewPane
        {...commonProps}
        doc={baseDoc}
        preview={basePreview}
        tiling={{
          enabled: true,
          width_mm: 52.32,
          height_mm: 52.32,
          overlap_mm: 0,
          selected_tiles: null,
        }}
      />,
    );
    expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-kind")).toBeNull();

    // Device continuous profile overrides stale round document shape
    const staleRoundDoc = {
      ...baseDoc,
      canvas: { ...baseDoc.canvas, label_shape: { kind: "round" as const } },
    };
    const contPreview: UnifiedPreparedPreview = {
      ...basePreview,
      profile: {
        id: "normal",
        feed_dpi: 300,
        head_dpi: 300,
        printable_height_points: 696,
        min_length_dots: 150,
        max_length_dots: 11811,
        media_shape: "continuous",
      } as UnifiedPreparedPreview["profile"],
    };
    rerender(
      <UnifiedPrintPreviewPane
        {...commonProps}
        doc={staleRoundDoc}
        preview={contPreview}
        tiling={{
          enabled: false,
          width_mm: 62,
          height_mm: 62,
          overlap_mm: 0,
          selected_tiles: null,
        }}
      />,
    );
    expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-kind")).toBeNull();

    // Offline / IPP preview falls back to document label_shape
    const wbDoc = {
      ...baseDoc,
      canvas: {
        ...baseDoc.canvas,
        label_shape: {
          kind: "wristband" as const,
          tails: { leading_mm: 80, trailing_mm: 36 },
        },
      },
    };
    rerender(
      <UnifiedPrintPreviewPane
        {...commonProps}
        doc={wbDoc}
        preview={{ ...basePreview, kind: "ipp", profile: null }}
        tiling={{
          enabled: false,
          width_mm: 138,
          height_mm: 21,
          overlap_mm: 0,
          selected_tiles: null,
        }}
      />,
    );
    expect(screen.getByTestId("unified-preview-image").getAttribute("data-shape-kind")).toBe(
      "wristband",
    );
  });
});
