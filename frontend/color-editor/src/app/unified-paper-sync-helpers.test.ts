import { describe, expect, it } from "vitest";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import {
  profilesDifferInPaperGeometry,
  resolveEffectivePrintProfile,
} from "./unified-paper-sync-helpers.ts";

function makeProfile(overrides: Partial<PrintModeProfile> = {}): PrintModeProfile {
  return {
    id: "standard",
    feed_dpi: 300,
    head_dpi: 300,
    printable_height_points: 618,
    min_length_dots: 618,
    max_length_dots: 618,
    margin_dots: 0,
    upright_bitmap: false,
    label_width_mm: 58,
    label_length_mm: 58,
    media_shape: "round",
    cross_min_margin_mm: 2.88,
    ...overrides,
  };
}

describe("F9-1 profilesDifferInPaperGeometry & effective profile shape refresh", () => {
  it("detects shape differences for identical dimensions (solid round vs CD hole, rect vs fold / RFID)", () => {
    const solidRound = makeProfile({
      media_shape: "round",
      label_shape: { kind: "round" },
      center_hole_no_print_mm: null,
    });
    const cdRound = makeProfile({
      media_shape: "round",
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      center_hole_no_print_mm: 22,
    });
    expect(profilesDifferInPaperGeometry(solidRound, cdRound)).toBe(true);
    expect(profilesDifferInPaperGeometry(cdRound, { ...cdRound })).toBe(false);

    const plainRect = makeProfile({
      media_shape: "rectangular",
      label_shape: null,
      center_hole_no_print_mm: null,
    });
    const foldedRect = makeProfile({
      media_shape: "rectangular",
      label_shape: {
        kind: "rectangular",
        folds: [{ position_axis: "feed", position_ratio: 0.5 }],
      },
      center_hole_no_print_mm: null,
    });
    const rfidRect = makeProfile({
      media_shape: "rectangular",
      label_shape: {
        kind: "rectangular",
        keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 12.7 } }],
      },
      center_hole_no_print_mm: null,
    });
    expect(profilesDifferInPaperGeometry(plainRect, foldedRect)).toBe(true);
    expect(profilesDifferInPaperGeometry(plainRect, rfidRect)).toBe(true);
    expect(
      profilesDifferInPaperGeometry(plainRect, {
        ...plainRect,
        label_shape: { kind: "rectangular" },
      }),
    ).toBe(false);
  });

  it("refreshes QL label_shape & canonical media_shape when switching between 58dia, 62, and 29x90", () => {
    const caps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      default_settings: { mode: "standard", media_code: "58dia", cut_mode: "each_label" },
      modes: [
        makeProfile({
          media_code: "58dia",
          media_shape: "round",
          center_hole_no_print_mm: 22,
          label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        }),
      ],
      fields: {
        media_code: {
          supported: true,
          locked: false,
          values: [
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
              center_hole_no_print_mm: 22,
            },
            {
              code: "62",
              name: "62 mm",
              kind: "continuous",
              shape: "continuous",
              label_shape: null,
              width_mm: 62,
              length_mm: null,
              printable_pins: 696,
              printable_length_dots_300: null,
              width_offset_dots: 12,
              length_offset_dots: 0,
              center_hole_no_print_mm: null,
            },
            {
              code: "29x90",
              name: "29×90 mm",
              kind: "die_cut",
              shape: "rectangular",
              label_shape: null,
              width_mm: 29,
              length_mm: 90,
              printable_pins: 306,
              printable_length_dots_300: 991,
              width_offset_dots: 18,
              length_offset_dots: 36,
              center_hole_no_print_mm: null,
            },
          ],
        },
      },
    } as unknown as PrinterPrintCapabilities;

    const pCont = resolveEffectivePrintProfile(caps, { media_code: "62" });
    expect(pCont?.media_shape).toBe("continuous");
    expect(pCont?.label_shape).toBeNull();
    expect(pCont?.center_hole_no_print_mm).toBeNull();

    const pRect = resolveEffectivePrintProfile(caps, { media_code: "29x90" });
    expect(pRect?.media_shape).toBe("rectangular");
    expect(pRect?.label_shape).toBeNull();
  });
});
