// @vitest-environment happy-dom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { UnifiedPrintCapabilities } from "../features/print-dialog/index.ts";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import { resolveUnifiedCanvasShape } from "./unified-label-shape.ts";
import { printCapabilitiesMarker, useUnifiedPrintState } from "./use-unified-print-state.ts";

afterEach(cleanup);

function caps(mediaType: number | null): UnifiedPrintCapabilities {
  return {
    adapter: "epson_labelworks",
    model: "LW-Z5000",
    loaded_media: mediaType === null ? null : { media_type: mediaType },
  } as unknown as UnifiedPrintCapabilities;
}

describe("printCapabilitiesMarker", () => {
  it("changes when media of the same width changes kind", () => {
    expect(printCapabilitiesMarker(caps(100), 50)).not.toBe(printCapabilitiesMarker(caps(0), 50));
    expect(printCapabilitiesMarker(caps(100), 50)).toBe(printCapabilitiesMarker(caps(100), 50));
  });

  it("changes with the loaded width and is stable without capabilities", () => {
    expect(printCapabilitiesMarker(caps(100), 50)).not.toBe(printCapabilitiesMarker(caps(100), 36));
    expect(printCapabilitiesMarker(caps(null), null)).toBe(
      printCapabilitiesMarker(caps(null), undefined),
    );
    expect(printCapabilitiesMarker(null, 50)).toBe("no-caps");
  });
});

describe("useUnifiedPrintState F11 live capability consumption", () => {
  it("immediately adds, updates, and clears FBPL RFID keepout zone on canvas when toggling rfid_media", () => {
    const store = createUnifiedEditorStore();
    store
      .getState()
      .applyDevicePaperSync(
        { width_mm: 50, height_mm: 40, dpi: 203, length_mode: "fixed" },
        { silentPristine: true },
      );
    const printer = {
      id: "fbpl-rfid-1",
      name: "TD-4650TNWBR",
      adapter: "brother_fbpl",
      model: "TD-4650TNWBR",
      status: "online",
      enabled: true,
    } as unknown as PrinterSummary;
    const fbplCaps = {
      native: true,
      adapter: "brother_fbpl",
      model: "TD-4650TNWBR",
      size_bounds: { min_width_mm: 15, max_width_mm: 108, min_length_mm: 10, max_length_mm: 2000 },
      default_settings: {
        mode: "standard",
        density: 8,
        cut_mode: "none",
        cut_every_n: null,
        half_cut: false,
        half_cut_continuous: false,
        half_cut_error_detection: false,
        drop_stop: false,
        chain_print: false,
        special_tape_no_cut: false,
        margin_mm: null,
        mirror: false,
        reverse_order: false,
        collate: true,
        acknowledge_media_recommendations: false,
        expected_media_type: null,
        label_width_mm: 50,
        label_length_mm: 40,
        media_sense: "gap",
        gap_mm: 2,
        gap_offset_mm: 0,
        speed_ips: "4",
        rotate_180: false,
        thermal_mode: "direct_thermal",
        post_print: "tear_on",
        rfid_media: false,
      },
      modes: [
        {
          id: "standard",
          label: "标准",
          feed_dpi: 203,
          head_dpi: 203,
          upright_bitmap: true,
          dots_per_mm: 8,
          printable_height_points: 400,
          min_length_dots: 320,
          max_length_dots: 320,
          total_max_length_dots: 320,
          label_width_mm: 50,
          label_length_mm: 40,
          max_bitmap_width_dots: 400,
          max_bitmap_height_dots: 320,
          media_shape: "rectangular",
          label_shape: null,
        },
      ],
      fields: {
        mode: { supported: false, values: ["standard"] },
        density: { supported: true, min: 0, max: 15, step: 1 },
        cut_mode: { supported: true, values: ["each_label", "after_job", "every_n"] },
        margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
        label_width_mm: { supported: true, min: 15, max: 108 },
        label_length_mm: { supported: true, min: 10, max: 2000 },
        media_sense: { supported: true, values: ["continuous", "gap", "black_mark"] },
        gap_mm: { supported: true, min: 0.1, max: 25.4, step: 0.1 },
        gap_offset_mm: { supported: true, min: 0, max: 2000, step: 0.1 },
        speed_ips: { supported: true, values: ["4"] },
        post_print: { supported: true, values: ["tear_on", "tear_off", "peel", "full_cutter"] },
        rfid_media: {
          supported: true,
          min_pitch_mm: 15.875,
          disallowed_media_sense: ["continuous"],
          disallowed_post_print: ["peel", "full_cutter", "partial_cutter"],
          label_shapes: [
            {
              min_label_length_mm_exclusive: 25.4,
              label_shape: {
                kind: "rectangular",
                keepout_zones: [
                  { kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 12.7 } },
                ],
              },
            },
            {
              min_label_length_mm_exclusive: null,
              label_shape: {
                kind: "rectangular",
                keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: {} }],
              },
            },
          ],
        },
      },
    } as unknown as PrinterPrintCapabilities;

    const { result, rerender } = renderHook(
      ({ doc }) =>
        useUnifiedPrintState({
          store,
          doc,
          selectedPrinter: printer,
          capabilities: fbplCaps,
        }),
      { initialProps: { doc: store.getState().document } },
    );

    expect(result.current.activeProfile?.label_shape).toBeNull();
    expect(store.getState().document.canvas.label_shape).toBeUndefined();

    // Toggle RFID ON -> immediately populates keepout zone on both activeProfile and doc.canvas.
    act(() => {
      result.current.patchPrintDraft({ rfid_media: true }, "rfid_media");
    });
    rerender({ doc: store.getState().document });
    expect(result.current.activeProfile?.label_shape).toEqual({
      kind: "rectangular",
      keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 12.7 } }],
    });
    expect(store.getState().document.canvas.label_shape?.keepout_zones?.[0]?.kind).toBe(
      "rfid_inlay",
    );
    expect(
      resolveUnifiedCanvasShape({
        profile: result.current.activeProfile,
        adapter: "brother_fbpl",
        document: store.getState().document,
      }).labelShape?.keepout_zones?.[0]?.rect?.feed_start_mm,
    ).toBe(12.7);

    // Shrink label length to 20 mm (<= 25.4) -> keepout drops feed_start_mm immediately.
    act(() => {
      result.current.patchPrintDraft({ label_length_mm: 20 }, "label_length_mm");
    });
    rerender({ doc: store.getState().document });
    expect(
      resolveUnifiedCanvasShape({
        profile: result.current.activeProfile,
        adapter: "brother_fbpl",
        document: store.getState().document,
      }).labelShape?.keepout_zones?.[0]?.rect,
    ).toEqual({});

    // Toggle RFID OFF -> immediately removes keepout from both activeProfile AND doc.canvas!
    act(() => {
      result.current.patchPrintDraft({ rfid_media: false }, "rfid_media");
    });
    rerender({ doc: store.getState().document });
    expect(result.current.activeProfile?.label_shape).toBeNull();
    expect(store.getState().document.canvas.label_shape).toBeUndefined();
    expect(
      resolveUnifiedCanvasShape({
        profile: result.current.activeProfile,
        adapter: "brother_fbpl",
        document: store.getState().document,
      }).labelShape,
    ).toBeNull();
  });

  it("syncs QL-580N 12dia fixed 35-dot margin immediately and unlocks continuous margin when switching from die-cut", () => {
    const fixed35Mm = (35 * 25.4) / 300;
    const store = createUnifiedEditorStore();
    const printer = {
      id: "ql-580n-1",
      name: "QL-580N",
      adapter: "brother_ql",
      model: "QL-580N",
      status: "online",
      enabled: true,
    } as unknown as PrinterSummary;
    const qlCaps = {
      native: true,
      adapter: "brother_ql",
      model: "QL-580N",
      default_settings: {
        mode: "standard",
        density: null,
        cut_mode: "each_label",
        cut_every_n: null,
        cut_at_end: true,
        half_cut: false,
        half_cut_continuous: false,
        half_cut_error_detection: false,
        drop_stop: false,
        chain_print: false,
        special_tape_no_cut: false,
        margin_mm: 0,
        mirror: false,
        reverse_order: false,
        collate: true,
        acknowledge_media_recommendations: false,
        expected_media_type: null,
        media_code: "58dia",
      },
      modes: [
        {
          id: "standard",
          label: "标准",
          feed_dpi: 300,
          head_dpi: 300,
          printable_height_points: 618,
          min_length_dots: 618,
          max_length_dots: 618,
          total_max_length_dots: 618,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 58,
          label_width_mm: 58,
          label_length_mm: 58,
          cross_min_margin_mm: 2.878,
          media_code: "58dia",
          media_shape: "round",
          label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        },
      ],
      fields: {
        mode: { supported: true, values: ["standard"] },
        cut_mode: { supported: true, values: ["each_label", "after_job", "every_n", "none"] },
        cut_at_end: { supported: true },
        margin_mm: {
          supported: false,
          adjustable: false,
          fixed: 0,
          min: 0,
          max: 0,
          continuous_min: fixed35Mm,
          continuous_max: 127,
        },
        media_code: {
          supported: true,
          locked: false,
          values: [
            {
              code: "62",
              name: "62 mm",
              kind: "continuous",
              shape: "continuous",
              width_mm: 62,
              length_mm: null,
              printable_pins: 696,
              printable_length_dots_300: null,
              width_offset_dots: 12,
              length_offset_dots: 0,
              fixed_margin_dots_300: null,
              fixed_margin_mm: null,
            },
            {
              code: "12dia",
              name: "Ø12 mm",
              kind: "die_cut",
              shape: "round",
              label_shape: { kind: "round" },
              width_mm: 12,
              length_mm: 12,
              printable_pins: 94,
              printable_length_dots_300: 94,
              width_offset_dots: 24,
              length_offset_dots: 24,
              fixed_margin_dots_300: 35,
              fixed_margin_mm: fixed35Mm,
            },
            {
              code: "58dia",
              name: "Ø58 mm",
              kind: "die_cut",
              shape: "round",
              label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
              width_mm: 58,
              length_mm: 58,
              printable_pins: 618,
              printable_length_dots_300: 618,
              width_offset_dots: 34,
              length_offset_dots: 34,
              fixed_margin_dots_300: 0,
              fixed_margin_mm: 0,
            },
          ],
        },
      },
    } as unknown as PrinterPrintCapabilities;

    const { result, rerender } = renderHook(
      ({ doc }) =>
        useUnifiedPrintState({
          store,
          doc,
          selectedPrinter: printer,
          capabilities: qlCaps,
        }),
      { initialProps: { doc: store.getState().document } },
    );

    // Switch to 12dia -> immediately gets 35-dot fixed margin on activeProfile.
    act(() => {
      result.current.patchPrintDraft({ media_code: "12dia" }, "media_code");
    });
    rerender({ doc: store.getState().document });
    expect(result.current.activeProfile?.margin_dots).toBe(35);
    expect(result.current.activeProfile?.min_margin_dots).toBe(35);
    expect(result.current.activeProfile?.max_margin_dots).toBe(35);
    expect(result.current.activeProfile?.actual_margin_mm).toBeCloseTo(fixed35Mm, 5);

    // Switch to 62 continuous -> unlocks adjustable margin, and setting margin_mm=5 updates canvas feed margins.
    act(() => {
      result.current.patchPrintDraft({ media_code: "62" }, "media_code");
    });
    rerender({ doc: store.getState().document });
    expect(result.current.activeProfile?.media_shape).toBe("continuous");
    expect(result.current.activeProfile?.min_margin_dots).toBe(35);
    expect(result.current.activeProfile?.max_margin_dots).toBe(1500);

    act(() => {
      result.current.patchPrintDraft({ margin_mm: 5 }, "margin_mm");
    });
    rerender({ doc: store.getState().document });
    const canvas = store.getState().document.canvas;
    const feedMargin =
      canvas.orientation === "portrait" ? canvas.margins_mm.top : canvas.margins_mm.left;
    expect(feedMargin).toBeCloseTo(5, 2);
  });
});
