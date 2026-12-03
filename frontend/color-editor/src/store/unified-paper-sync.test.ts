import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { areAllMarginsEqual } from "../shared-mono/editor-margins.ts";
import {
  applyDevicePaper,
  defaultMarginsForDevice,
  MM_PER_INCH,
} from "../shared-mono/editor-page.ts";
import type { MonoDocument, PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  computeUnifiedDevicePaperSync,
  projectUnifiedCanvasToMonoDoc,
} from "./unified-paper-sync.ts";

function makeProfile(overrides: Partial<PrintModeProfile>): PrintModeProfile {
  return {
    id: "standard",
    label: "标准",
    feed_dpi: 360,
    head_dpi: 360,
    printable_height_points: 256,
    min_length_dots: 57,
    max_length_dots: 14173,
    total_max_length_dots: 14173,
    margin_dots: 14,
    actual_margin_mm: 0.988,
    tape_width_mm: 24,
    cross_min_margin_mm: 0.71,
    ...overrides,
  };
}

function makeCaps(
  adapter: string,
  profile: PrintModeProfile,
  extra: Partial<PrintCapabilities> = {},
): PrintCapabilities {
  return {
    adapter,
    model: extra.model ?? "TestModel",
    native: true,
    modes: [profile],
    fields: extra.fields ?? {},
    default_settings: extra.default_settings ?? {
      mode: (profile.id ?? "standard") as NonNullable<
        PrintCapabilities["default_settings"]
      >["mode"],
    },
    loaded_media: extra.loaded_media ?? { width_mm: profile.tape_width_mm ?? 24 },
    ...extra,
  };
}

// --- Real-hardware & full 8-family capability fixtures ---

// 1. Real hardware case A: Epson LW-Z5000, 24 mm normal tape
const EPSON_24_PROFILE = makeProfile({
  adapter: "epson_labelworks",
  model: "LW-Z5000",
  id: "fast",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 240,
  min_length_dots: 1,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 24,
  cross_min_margin_mm: 0,
});
const EPSON_24_CAPS = makeCaps("epson_labelworks", EPSON_24_PROFILE, {
  model: "LW-Z5000",
  default_settings: { mode: "fast", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false, min: 0, max: 0 } },
});

// 1b. Epson LW-Z5000 narrow 6 mm tape
const EPSON_6_PROFILE = makeProfile({
  adapter: "epson_labelworks",
  model: "LW-Z5000",
  id: "fast",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 48,
  min_length_dots: 1,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 6,
  cross_min_margin_mm: 0,
});
const EPSON_6_CAPS = makeCaps("epson_labelworks", EPSON_6_PROFILE, {
  model: "LW-Z5000",
  default_settings: { mode: "fast", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false, min: 0, max: 0 } },
});

// 2. Real hardware case B: Brother PT-P950NW, 12 mm laminated tape
const PT_12_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 150,
  min_length_dots: 57,
  max_length_dots: 14173,
  total_max_length_dots: 14173,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 12,
  cross_min_margin_mm: 0.71,
});
const PT_12_CAPS = makeCaps("brother_raster", PT_12_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 } },
});

// 2b. Brother PT-P950NW narrow 3.5 mm tape (cannot unify margins)
const PT_3_5_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 32,
  min_length_dots: 57,
  max_length_dots: 14173,
  total_max_length_dots: 14173,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 3.5,
  cross_min_margin_mm: 0.62,
});
const PT_3_5_CAPS = makeCaps("brother_raster", PT_3_5_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 } },
});

// 2c. Brother PT-P950NW 36 mm wide tape
const PT_36_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 454,
  min_length_dots: 57,
  max_length_dots: 14173,
  total_max_length_dots: 14173,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 36,
  cross_min_margin_mm: 1.98,
});
const PT_36_CAPS = makeCaps("brother_raster", PT_36_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127, step: 0.5 } },
});

// 2d. Brother PT FLe die-cut label (fixed length)
const PT_FLE_PROFILE = makeProfile({
  adapter: "brother_raster",
  model: "PT-P950NW",
  id: "standard",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 236,
  min_length_dots: 638,
  max_length_dots: 638,
  total_max_length_dots: 638,
  margin_dots: 14,
  actual_margin_mm: 0.988,
  tape_width_mm: 21,
  cross_min_margin_mm: 2.18,
  media_shape: "die_cut",
  fixed_length_dots: 638,
  fixed_length_mm: 45,
});
const PT_FLE_CAPS = makeCaps("brother_raster", PT_FLE_PROFILE, {
  model: "PT-P950NW",
  default_settings: { mode: "standard", margin_mm: 0.988 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

// 3a. Brother QL 62 mm continuous mono
const QL_CONT_62_PROFILE = makeProfile({
  adapter: "brother_ql",
  model: "QL-820NWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 35,
  actual_margin_mm: 2.963,
  tape_width_mm: 62,
  cross_min_margin_mm: 1.54,
});
const QL_CONT_62_CAPS = makeCaps("brother_ql", QL_CONT_62_PROFILE, {
  model: "QL-820NWB",
  default_settings: { mode: "standard", margin_mm: 3 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 3, max: 127, step: 0.5 } },
});

// 3b. Brother QL die-cut 29×90 mm (fixed length)
const QL_DIE_29X90_PROFILE = makeProfile({
  adapter: "brother_ql",
  model: "QL-820NWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 306,
  min_length_dots: 991,
  max_length_dots: 991,
  total_max_length_dots: 991,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 29,
  cross_min_margin_mm: 1.54,
  media_shape: "die_cut",
  fixed_length_dots: 991,
  fixed_length_mm: 83.9,
});
const QL_DIE_29X90_CAPS = makeCaps("brother_ql", QL_DIE_29X90_PROFILE, {
  model: "QL-820NWB",
  default_settings: { mode: "standard", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

// 4. Brother QL2 continuous & die-cut mono
const QL2_CONT_38_PROFILE = makeProfile({
  adapter: "brother_ql2",
  model: "QL-600",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 413,
  min_length_dots: 150,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 35,
  actual_margin_mm: 2.963,
  tape_width_mm: 38,
  cross_min_margin_mm: 1.52,
});
const QL2_CONT_38_CAPS = makeCaps("brother_ql2", QL2_CONT_38_PROFILE, {
  model: "QL-600",
  default_settings: { mode: "standard", margin_mm: 3 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 3, max: 127, step: 0.5 } },
});

// 5a. Brother TD/RJ continuous 102 mm
const TDRJ_CONT_102_PROFILE = makeProfile({
  adapter: "brother_tdrj",
  model: "TD-4550DNWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 1157,
  min_length_dots: 142,
  max_length_dots: 35433,
  total_max_length_dots: 35433,
  margin_dots: 35,
  actual_margin_mm: 2.963,
  tape_width_mm: 102,
  cross_min_margin_mm: 2.0,
});
const TDRJ_CONT_102_CAPS = makeCaps("brother_tdrj", TDRJ_CONT_102_PROFILE, {
  model: "TD-4550DNWB",
  default_settings: { mode: "standard", margin_mm: 3 },
  fields: { margin_mm: { supported: true, adjustable: true, min: 3, max: 127, step: 0.5 } },
});

// 5b. Brother TD/RJ die-cut 51×26 mm
const TDRJ_DIE_51X26_PROFILE = makeProfile({
  adapter: "brother_tdrj",
  model: "TD-4550DNWB",
  id: "standard",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 560,
  min_length_dots: 272,
  max_length_dots: 272,
  total_max_length_dots: 272,
  margin_dots: 0,
  actual_margin_mm: 0,
  tape_width_mm: 51,
  cross_min_margin_mm: 1.8,
  media_shape: "die_cut",
  fixed_length_dots: 272,
  fixed_length_mm: 23.03,
});
const TDRJ_DIE_51X26_CAPS = makeCaps("brother_tdrj", TDRJ_DIE_51X26_PROFILE, {
  model: "TD-4550DNWB",
  default_settings: { mode: "standard", margin_mm: 0 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

// 6. Brother FBPL upright bitmap 100×60 mm
const FBPL_100X60_PROFILE = makeProfile({
  adapter: "brother_fbpl",
  model: "TD-4420TN",
  id: "standard",
  feed_dpi: 203,
  head_dpi: 203,
  printable_height_points: 800,
  min_length_dots: 80,
  max_length_dots: 16000,
  total_max_length_dots: 16000,
  margin_dots: 0,
  actual_margin_mm: 0,
  upright_bitmap: true,
  label_width_mm: 100,
  label_length_mm: 60,
  tape_width_mm: 100,
  cross_min_margin_mm: 0,
});
const FBPL_100X60_CAPS = makeCaps("brother_fbpl", FBPL_100X60_PROFILE, {
  model: "TD-4420TN",
  default_settings: { mode: "standard", label_width_mm: 100, label_length_mm: 60 },
  fields: { margin_mm: { supported: false, adjustable: false } },
});

describe("unified-paper-sync parity with shared-mono/editor-page", () => {
  it("matches real-hardware Epson LW 24mm (20.32 mm) and Brother PT 12mm (10.583 mm) exactly", () => {
    const blank = createDefaultUnifiedDocument({ colorMode: "monochrome" });

    // Epson LW 24mm: 240 dots @ 300 dpi = 20.32 mm (NOT 24 mm!)
    const epsonRes = computeUnifiedDevicePaperSync({
      doc: blank,
      syncMode: "monochrome_native",
      capabilities: EPSON_24_CAPS,
      profile: EPSON_24_PROFILE,
      mediaWidthMm: 24,
      pristine: true,
    });
    expect(epsonRes).not.toBeNull();
    expect(epsonRes?.patch.dpi).toBe(300);
    expect(epsonRes?.patch.height_mm).toBeCloseTo(20.32, 6);
    expect(Math.round(((epsonRes?.patch.height_mm ?? 0) * 300) / MM_PER_INCH)).toBe(240);
    expect(epsonRes?.patch.width_mm).toBe(60);
    expect(epsonRes?.patch.margins_mm).toEqual({ top: 1, right: 1, bottom: 1, left: 1 });
    expect(epsonRes?.patch.margin_uniform).toBe(true);
    expect(epsonRes?.mediaWidthMm).toBe(24);

    // Brother PT 12mm: 150 dots @ 360 dpi = 10.583333... mm (NOT 12 mm!), default margin = 1 mm
    const ptRes = computeUnifiedDevicePaperSync({
      doc: blank,
      syncMode: "monochrome_native",
      capabilities: PT_12_CAPS,
      profile: PT_12_PROFILE,
      mediaWidthMm: 12,
      pristine: true,
    });
    expect(ptRes).not.toBeNull();
    expect(ptRes?.patch.dpi).toBe(360);
    expect(ptRes?.patch.height_mm).toBeCloseTo((150 * 25.4) / 360, 10);
    expect(Math.round(((ptRes?.patch.height_mm ?? 0) * 360) / MM_PER_INCH)).toBe(150);
    expect(ptRes?.patch.width_mm).toBe(60);
    expect(ptRes?.patch.margins_mm).toEqual(
      defaultMarginsForDevice(PT_12_CAPS, PT_12_PROFILE, "landscape"),
    );
    expect(ptRes?.patch.margins_mm).toEqual({ top: 1, right: 1, bottom: 1, left: 1 });
    expect(ptRes?.patch.margin_uniform).toBe(true);
    expect(ptRes?.mediaWidthMm).toBe(12);
  });

  const MONO_CASES: readonly {
    readonly name: string;
    readonly caps: PrintCapabilities;
    readonly profile: PrintModeProfile;
    readonly mediaWidthMm: number | null;
  }[] = [
    { name: "Epson LW 24mm", caps: EPSON_24_CAPS, profile: EPSON_24_PROFILE, mediaWidthMm: 24 },
    { name: "Epson LW 6mm", caps: EPSON_6_CAPS, profile: EPSON_6_PROFILE, mediaWidthMm: 6 },
    { name: "Brother PT 12mm", caps: PT_12_CAPS, profile: PT_12_PROFILE, mediaWidthMm: 12 },
    { name: "Brother PT 3.5mm", caps: PT_3_5_CAPS, profile: PT_3_5_PROFILE, mediaWidthMm: 3.5 },
    { name: "Brother PT 36mm", caps: PT_36_CAPS, profile: PT_36_PROFILE, mediaWidthMm: 36 },
    {
      name: "Brother PT FLe die-cut",
      caps: PT_FLE_CAPS,
      profile: PT_FLE_PROFILE,
      mediaWidthMm: 21,
    },
    {
      name: "Brother QL 62mm mono",
      caps: QL_CONT_62_CAPS,
      profile: QL_CONT_62_PROFILE,
      mediaWidthMm: 62,
    },
    {
      name: "Brother QL 29x90 die-cut",
      caps: QL_DIE_29X90_CAPS,
      profile: QL_DIE_29X90_PROFILE,
      mediaWidthMm: 29,
    },
    {
      name: "Brother QL2 38mm mono",
      caps: QL2_CONT_38_CAPS,
      profile: QL2_CONT_38_PROFILE,
      mediaWidthMm: 38,
    },
    {
      name: "Brother TD/RJ 102mm cont",
      caps: TDRJ_CONT_102_CAPS,
      profile: TDRJ_CONT_102_PROFILE,
      mediaWidthMm: 102,
    },
    {
      name: "Brother TD/RJ 51x26 die-cut",
      caps: TDRJ_DIE_51X26_CAPS,
      profile: TDRJ_DIE_51X26_PROFILE,
      mediaWidthMm: 51,
    },
    {
      name: "Brother FBPL 100x60 upright",
      caps: FBPL_100X60_CAPS,
      profile: FBPL_100X60_PROFILE,
      mediaWidthMm: null,
    },
  ];

  for (const orientation of ["landscape", "portrait"] as const) {
    for (const tc of MONO_CASES) {
      it(`matches applyDevicePaper field-by-field on active ${orientation} doc: ${tc.name}`, () => {
        const doc = createDefaultUnifiedDocument({
          colorMode: "monochrome",
          widthMm: orientation === "landscape" ? 72 : 24,
          heightMm: orientation === "landscape" ? 24 : 72,
          dpi: 360,
          orientation,
        });
        doc.canvas.margins_mm = { top: 1.2, right: 2.5, bottom: 1.2, left: 2.5 };
        doc.canvas.margin_uniform = false;

        // Reference: legacy applyDevicePaper directly on equivalent MonoDocument
        const refMono: MonoDocument = projectUnifiedCanvasToMonoDoc(doc, {
          includeExplicitMargins: true,
          mediaWidthMm: tc.mediaWidthMm,
        });
        applyDevicePaper(refMono, tc.caps, tc.profile, tc.mediaWidthMm);

        const unified = computeUnifiedDevicePaperSync({
          doc,
          syncMode: "monochrome_native",
          capabilities: tc.caps,
          profile: tc.profile,
          mediaWidthMm: tc.mediaWidthMm,
          pristine: false,
        });

        expect(unified).not.toBeNull();
        expect(unified?.patch.width_mm).toBeCloseTo(refMono.width_mm, 8);
        expect(unified?.patch.height_mm).toBeCloseTo(refMono.height_mm, 8);
        expect(unified?.patch.dpi).toBe(refMono.dpi);
        expect(unified?.patch.orientation).toBe(refMono.orientation);
        expect(unified?.patch.length_mode).toBe(refMono.length_mode);
        expect(unified?.patch.bleed_mm).toBe(0);
        expect(unified?.patch.margins_mm).toEqual(refMono.margins_mm);
        expect(unified?.patch.margin_uniform).toBe(
          Boolean(refMono.margin_uniform) && areAllMarginsEqual(refMono.margins_mm),
        );
        if (!tc.profile.upright_bitmap) {
          const crossMm =
            unified?.patch.orientation === "portrait"
              ? (unified?.patch.width_mm ?? 0)
              : (unified?.patch.height_mm ?? 0);
          expect(Math.round((crossMm * tc.profile.head_dpi) / MM_PER_INCH)).toBe(
            tc.profile.printable_height_points,
          );
        }
      });
    }
  }
});
