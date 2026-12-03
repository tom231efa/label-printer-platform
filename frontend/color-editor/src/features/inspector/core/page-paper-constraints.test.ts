import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../../shared-mono/index.ts";
import { computePagePaperConstraints } from "../index.ts";

describe("computePagePaperConstraints (single source for Page inspector & Page ribbon)", () => {
  const monoLandscape = createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 52.32,
    heightMm: 52.32,
    dpi: 300,
  });
  const monoPortrait = createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 24,
    heightMm: 60,
    dpi: 360,
    orientation: "portrait",
  });

  it("handles offline / non-native documents across landscape, portrait, and auto-length modes", () => {
    expect(
      computePagePaperConstraints({ doc: monoLandscape, capabilities: null, profile: null }),
    ).toMatchObject({
      monoNativeActive: false,
      fixedCross: false,
      fixedLength: false,
      widthMinMm: 1,
      widthMaxMm: 1000,
      heightMinMm: 1,
      heightMaxMm: 1000,
      widthDisabled: false,
      heightDisabled: false,
      orientationDisabled: false,
      autoLengthDisabled: false,
    });

    const autoLandscape = {
      ...monoLandscape,
      canvas: { ...monoLandscape.canvas, length_mode: "auto" as const },
    };
    expect(
      computePagePaperConstraints({ doc: autoLandscape, capabilities: null, profile: null }),
    ).toMatchObject({
      widthDisabled: true,
      heightDisabled: false,
      autoLengthDisabled: false,
    });

    const autoPortrait = {
      ...monoPortrait,
      canvas: { ...monoPortrait.canvas, length_mode: "auto" as const },
    };
    expect(
      computePagePaperConstraints({ doc: autoPortrait, capabilities: null, profile: null }),
    ).toMatchObject({
      widthDisabled: false,
      heightDisabled: true,
      autoLengthDisabled: false,
    });
  });

  it("locks both axes and disables auto-length for fixed die-cut supplies (Brother QL 58dia)", () => {
    const qlDieCutProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 618,
      min_length_dots: 618,
      max_length_dots: 618,
      fixed_length: true,
      tape_width_mm: 58,
    } as unknown as PrintModeProfile;
    const qlCaps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [qlDieCutProfile],
    } as unknown as PrintCapabilities;

    expect(
      computePagePaperConstraints({
        doc: monoLandscape,
        capabilities: qlCaps,
        profile: qlDieCutProfile,
      }),
    ).toMatchObject({
      monoNativeActive: true,
      fixedCross: true,
      fixedLength: true,
      widthDisabled: true,
      heightDisabled: true,
      orientationDisabled: false,
      autoLengthDisabled: true,
    });

    expect(
      computePagePaperConstraints({
        doc: monoPortrait,
        capabilities: qlCaps,
        profile: qlDieCutProfile,
        unit: "mm",
      }),
    ).toMatchObject({
      fixedCross: true,
      fixedLength: true,
      widthDisabled: true,
      heightDisabled: true,
      autoLengthDisabled: true,
    });
  });

  it("locks cross axis only for continuous tapes and swaps axes cleanly in portrait", () => {
    const ptContProfile = {
      id: "standard",
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 256,
      min_length_dots: 64,
      max_length_dots: 14000,
      tape_width_mm: 24,
    } as unknown as PrintModeProfile;
    const ptCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [ptContProfile],
    } as unknown as PrintCapabilities;

    const land = computePagePaperConstraints({
      doc: monoLandscape,
      capabilities: ptCaps,
      profile: ptContProfile,
    });
    expect(land).toMatchObject({
      fixedCross: true,
      fixedLength: false,
      widthDisabled: false,
      heightDisabled: true,
      orientationDisabled: false,
      autoLengthDisabled: false,
    });
    expect(land.widthMinMm).toBeGreaterThan(1);
    expect(land.heightMinMm).toBe(1);

    const port = computePagePaperConstraints({
      doc: monoPortrait,
      capabilities: ptCaps,
      profile: ptContProfile,
    });
    expect(port).toMatchObject({
      fixedCross: true,
      fixedLength: false,
      widthDisabled: true,
      heightDisabled: false,
    });
    expect(port.widthMinMm).toBe(1);
    expect(port.heightMinMm).toBeGreaterThan(1);
  });

  it("keeps both axes editable for custom-size TD/RJ and applies size_bounds on upright FBPL", () => {
    const tdrjCustomProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 600,
      min_length_dots: 120,
      max_length_dots: 12000,
      custom_size: true,
    } as unknown as PrintModeProfile;
    const tdrjCaps = {
      adapter: "brother_tdrj",
      model: "TD-4550DNWB",
      native: true,
      modes: [tdrjCustomProfile],
    } as unknown as PrintCapabilities;
    expect(
      computePagePaperConstraints({
        doc: monoLandscape,
        capabilities: tdrjCaps,
        profile: tdrjCustomProfile,
      }),
    ).toMatchObject({
      fixedCross: false,
      fixedLength: false,
      widthDisabled: false,
      heightDisabled: false,
    });

    const fbplProfile = {
      id: "standard",
      head_dpi: 203,
      feed_dpi: 203,
      printable_height_points: 800,
      upright_bitmap: true,
      label_width_mm: 60,
      label_length_mm: 40,
    } as unknown as PrintModeProfile;
    const fbplCapsDefault = {
      adapter: "brother_fbpl",
      model: "TD-4420TN",
      native: true,
      modes: [fbplProfile],
    } as unknown as PrintCapabilities;
    expect(
      computePagePaperConstraints({
        doc: monoLandscape,
        capabilities: fbplCapsDefault,
        profile: fbplProfile,
      }),
    ).toMatchObject({
      uprightBitmap: true,
      fixedCross: false,
      fixedLength: true,
      widthMinMm: 15,
      widthMaxMm: 108,
      heightMinMm: 10,
      heightMaxMm: 2000,
      widthDisabled: false,
      heightDisabled: false,
      orientationDisabled: true,
      autoLengthDisabled: true,
    });

    const fbplCapsBounded = {
      ...fbplCapsDefault,
      size_bounds: { min_width_mm: 20, max_width_mm: 104, min_length_mm: 12, max_length_mm: 1500 },
    } as unknown as PrintCapabilities;
    expect(
      computePagePaperConstraints({
        doc: monoLandscape,
        capabilities: fbplCapsBounded,
        profile: fbplProfile,
      }),
    ).toMatchObject({
      widthMinMm: 20,
      widthMaxMm: 104,
      heightMinMm: 12,
      heightMaxMm: 1500,
    });
  });

  it("handles bicolor and full-color documents against continuous and die-cut native profiles", () => {
    const bicolorDoc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 100,
      heightMm: 62,
      dpi: 300,
    });
    const qlContProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 696,
      min_length_dots: 150,
      max_length_dots: 11811,
      tape_width_mm: 62,
    } as unknown as PrintModeProfile;
    const qlCaps = {
      adapter: "brother_ql",
      model: "QL-820NWB",
      native: true,
      modes: [qlContProfile],
    } as unknown as PrintCapabilities;

    expect(
      computePagePaperConstraints({
        doc: bicolorDoc,
        capabilities: qlCaps,
        profile: qlContProfile,
      }),
    ).toMatchObject({
      monoNativeActive: false,
      fixedCross: true,
      fixedLength: false,
      widthDisabled: false,
      heightDisabled: true,
      autoLengthDisabled: false,
    });

    const fullColorDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
      dpi: 320,
    });
    const vcProfile = {
      id: "vivid",
      head_dpi: 313,
      feed_dpi: 313,
      printable_height_points: 616,
      min_length_dots: 313,
      max_length_dots: 5400,
      tape_width_mm: 50,
    } as unknown as PrintModeProfile;
    const vcCaps = {
      adapter: "brother_vc500w",
      model: "VC-500W",
      native: true,
      modes: [vcProfile],
    } as unknown as PrintCapabilities;

    expect(
      computePagePaperConstraints({
        doc: fullColorDoc,
        capabilities: vcCaps,
        profile: vcProfile,
      }),
    ).toMatchObject({
      monoNativeActive: false,
      fixedCross: true,
      fixedLength: false,
      widthDisabled: false,
      heightDisabled: true,
      orientationDisabled: false,
      autoLengthDisabled: false,
    });
  });

  it("M2: allows 1 mm default and 0 mm cross floor without double-deducting cross_min_margin_mm", () => {
    const freshDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 300,
    });
    expect(freshDoc.canvas.margins_mm).toEqual({ top: 1, right: 1, bottom: 1, left: 1 });
    expect(freshDoc.canvas.margin_preset).toBe("small");

    const epsonProfile = {
      id: "fast",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 240,
      min_length_dots: 1,
      max_length_dots: 11811,
      total_max_length_dots: 11811,
      margin_dots: 0,
      min_margin_dots: 0,
      max_margin_dots: 0,
      actual_margin_mm: 0,
      tape_width_mm: 24,
      cross_min_margin_mm: 1.84,
    } as unknown as PrintModeProfile;
    const epsonCaps = {
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      native: true,
      modes: [epsonProfile],
      fields: {
        margin_mm: {
          supported: false,
          adjustable: false,
          min: 0,
          max: 0,
          cross_min_mm: 1.84,
        },
      },
    } as unknown as PrintCapabilities;

    const epsonConstraints = computePagePaperConstraints({
      doc: freshDoc,
      capabilities: epsonCaps,
      profile: epsonProfile,
    });
    expect(epsonConstraints.marginLimits?.horizontal.minInput).toBe(0);
    expect(epsonConstraints.marginLimits?.vertical.minInput).toBe(0);
    expect(epsonConstraints.marginLimits?.locked.minInput).toBe(0);
  });
});
