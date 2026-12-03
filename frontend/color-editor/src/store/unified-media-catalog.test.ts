import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildUnifiedMediaCatalog,
  CUSTOM_MEDIA_OPTION_ID,
  isCustomMediaSelection,
  isFollowingLoadedMedia,
  resolveEditingMedia,
} from "./unified-media-catalog.ts";

const MOCK_SUPPLY_CATALOG = {
  manufacturers: [
    {
      manufacturer: "Brother",
      adapter: "brother_raster",
      kinds: [
        { code: 1, kind: "tape", name: "覆膜标签带" },
        { code: 17, kind: "tube", name: "热缩管" },
        { code: 19, kind: "flag", name: "旗帜标签" },
      ],
      media: [
        {
          id: 1,
          name: "12 mm 标签带",
          kind: "tape",
          width_mm: 12,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 12,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 150,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 2,
          name: "24 mm 标签带",
          kind: "tape",
          width_mm: 24,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 24,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 320,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 3,
          name: "36 mm 标签带",
          kind: "tape",
          width_mm: 36,
          length_mm: null,
          media_type: null,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              width_code: 36,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 454,
              min_length_dots: 60,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 4,
          name: "21 × 45 mm 模切旗帜标签",
          kind: "flag",
          width_mm: 21,
          length_mm: 45,
          media_type: 19,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              media_type: 19,
              width_code: 21,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 256,
              min_length_dots: 498,
              max_length_dots: 498,
              margin_dots: 70,
            },
          },
        },
        {
          id: 5,
          name: "5.8 mm 热缩管",
          kind: "tube",
          width_mm: 5.8,
          length_mm: null,
          media_type: 17,
          models: ["PT-P950NW"],
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              media_type: 17,
              width_code: 6,
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 56,
              min_length_dots: 227,
              max_length_dots: 14173,
              margin_dots: 14,
            },
          },
        },
        {
          id: 99,
          name: "仅其他型号支持的 50 mm",
          kind: "tape",
          width_mm: 50,
          length_mm: null,
          media_type: null,
          models: ["OTHER-MODEL"],
          native_models: ["OTHER-MODEL"],
          native_specs: {},
        },
      ],
    },
    {
      manufacturer: "Epson",
      adapter: "epson_labelworks",
      kinds: [{ code: 0, kind: "tape", name: "标准标签带" }],
      media: [
        {
          id: 10,
          name: "12 mm 标签带",
          kind: "tape",
          width_mm: 12,
          length_mm: null,
          media_type: 0,
          models: ["LW-Z5000"],
          native_models: ["LW-Z5000"],
          native_specs: {
            "LW-Z5000": {
              width_code: 12,
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 112,
              min_length_dots: 1,
              max_length_dots: 12000,
              margin_dots: 0,
            },
          },
        },
        {
          id: 11,
          name: "24 mm 标签带",
          kind: "tape",
          width_mm: 24,
          length_mm: null,
          media_type: 0,
          models: ["LW-Z5000"],
          native_models: ["LW-Z5000"],
          native_specs: {
            "LW-Z5000": {
              width_code: 24,
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 240,
              min_length_dots: 1,
              max_length_dots: 12000,
              margin_dots: 0,
            },
          },
        },
      ],
    },
    {
      manufacturer: "Brother QL",
      adapter: "brother_ql",
      kinds: [
        { code: 0x0a, kind: "tape", name: "连续卷" },
        { code: 0x0b, kind: "die_cut", name: "模切标签" },
      ],
      media: [
        {
          id: 20,
          code: "62",
          name: "62 mm 连续卷",
          kind: "tape",
          shape: "continuous",
          width_mm: 62,
          length_mm: null,
          media_type: 0x0a,
          models: ["QL-820NWB"],
          native_models: ["QL-820NWB"],
          native_specs: {
            "QL-820NWB": {
              media_code: "62",
              media_type: 0x0a,
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 696,
              min_length_dots: 150,
              max_length_dots: 11811,
              margin_dots: 35,
            },
          },
        },
        {
          id: 21,
          code: "29x90",
          name: "29 × 90 mm 地址标签",
          kind: "die_cut",
          shape: "rectangular",
          width_mm: 29,
          length_mm: 90,
          media_type: 0x0b,
          models: ["QL-820NWB"],
          native_models: ["QL-820NWB"],
          native_specs: {
            "QL-820NWB": {
              media_code: "29x90",
              media_type: 0x0b,
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 306,
              min_length_dots: 991,
              max_length_dots: 991,
              margin_dots: 0,
            },
          },
        },
        {
          id: 22,
          code: "58dia",
          name: "Ø 58 mm 光盘标签",
          kind: "die_cut_round",
          shape: "round",
          width_mm: 58,
          length_mm: 58,
          center_hole_no_print_mm: 22,
          media_type: 0x0b,
          models: ["QL-820NWB"],
          native_models: ["QL-820NWB"],
          native_specs: {
            "QL-820NWB": {
              media_code: "58dia",
              media_type: 0x0b,
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 618,
              min_length_dots: 618,
              max_length_dots: 618,
              margin_dots: 0,
            },
          },
        },
      ],
    },
    {
      manufacturer: "Brother FBPL",
      adapter: "brother_fbpl",
      kinds: [],
      media: [
        {
          id: null,
          name: "连续纸（自由设定宽 × 长）",
          kind: "tape",
          shape: "continuous",
          width_mm: null,
          length_mm: null,
          media_type: 1,
          models: ["TD-4420TN"],
          native_models: ["TD-4420TN"],
          native_specs: {},
        },
        {
          id: null,
          name: "间隙标签纸（自由设定宽 × 长）",
          kind: "die_cut",
          shape: "rectangular",
          width_mm: null,
          length_mm: null,
          media_type: 2,
          models: ["TD-4420TN"],
          native_models: ["TD-4420TN"],
          native_specs: {},
        },
        {
          id: null,
          name: "热转印碳带（配合热转印机型）",
          kind: "ribbon",
          width_mm: null,
          length_mm: null,
          media_type: null,
          models: ["TD-4420TN"],
          native_models: ["TD-4420TN"],
          native_specs: {},
        },
      ],
    },
    {
      manufacturer: "Brother VC-500W",
      adapter: "brother_vc500w",
      kinds: [{ code: 1, kind: "tape", name: "彩色连续卷" }],
      media: [
        {
          id: 1,
          code: "CZ-1002",
          name: "12 mm 全彩连续卷 (CZ-1002)",
          kind: "tape",
          width_mm: 12.7,
          length_mm: null,
          media_type: null,
          models: ["VC-500W"],
          native_models: ["VC-500W"],
          native_specs: {
            "VC-500W": {
              part_number: "CZ-1002",
              nominal_width_mm: 12,
              physical_width_mm: 12.7,
              min_length_mm: 25.4,
              max_length_mm: 431.8,
              editor_313dpi_width_px: 150,
            },
          },
        },
        {
          id: 5,
          code: "CZ-1005",
          name: "50 mm 全彩连续卷 (CZ-1005)",
          kind: "tape",
          width_mm: 50,
          length_mm: null,
          media_type: null,
          models: ["VC-500W"],
          native_models: ["VC-500W"],
          native_specs: {
            "VC-500W": {
              part_number: "CZ-1005",
              nominal_width_mm: 50,
              physical_width_mm: 50,
              min_length_mm: 25.4,
              max_length_mm: 431.8,
              editor_313dpi_width_px: 616,
            },
          },
        },
      ],
    },
  ],
};

const PT_PROFILE_24: PrintModeProfile = {
  id: "standard",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 320,
  min_length_dots: 60,
  max_length_dots: 14173,
  margin_dots: 14,
  min_margin_dots: 14,
  max_margin_dots: 1800,
  tape_width_mm: 24,
  cross_min_margin_mm: 0.71,
  media_shape: "continuous",
};

const PT_CAPS_24: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  model: "PT-P950NW",
  loaded_media: { width_mm: 24, media_type: 1 },
  fields: {
    expected_media_type: {
      values: [{ value: 1 }, { value: 17 }, { value: 19 }, { value: 21 }],
    },
    margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127 },
  },
  modes: [PT_PROFILE_24],
};

describe("unified-media-catalog", () => {
  it("lists model-supported consumables with loaded media pinned first and hides unsupported models", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS_24,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc,
    });

    expect(catalog.bound).toBe(true);
    expect(catalog.options[0]?.isLoaded).toBe(true);
    expect(catalog.options[0]?.widthMm).toBe(24);
    expect(catalog.selectedOptionId).toBe(catalog.options[0]?.id);
    expect(catalog.options.some((o) => o.widthMm === 50)).toBe(false);
    expect(catalog.options.some((o) => o.kind === "ribbon" && o.widthMm === 12)).toBe(true);
    expect(catalog.groups[0]?.key).toBe("loaded");
    expect(isFollowingLoadedMedia(doc)).toBe(true);
  });

  it("decouples editing profile, printable height, margin limits, and label shape when picking another consumable", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 22.58,
      dpi: 360,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS_24,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc,
    });

    const opt12 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 12);
    if (!opt12) throw new Error("expected 12 mm tape");
    const patch12 = buildCanvasPatchForMediaOption({
      doc,
      option: opt12,
      capabilities: PT_CAPS_24,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
    });

    expect(patch12.height_mm).toBeCloseTo((150 * 25.4) / 360, 2);
    expect(patch12.media_selection?.mode).toBe("manual");
    expect(patch12.media_selection?.width_mm).toBe(12);
    expect(patch12.media_selection?.custom).toBe(false);

    const docAfter12 = {
      ...doc,
      canvas: { ...doc.canvas, ...patch12, margins_mm: doc.canvas.margins_mm },
    };
    expect(isFollowingLoadedMedia(docAfter12)).toBe(false);

    const catalogAfter12 = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS_24,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc: docAfter12,
    });
    expect(catalogAfter12.selectedOptionId).toBe(opt12.id);

    const resolved = resolveEditingMedia({
      doc: docAfter12,
      catalog: catalogAfter12,
      capabilities: PT_CAPS_24,
      loadedProfile: PT_PROFILE_24,
    });
    expect(resolved.isManual).toBe(true);
    expect(resolved.editingProfile?.printable_height_points).toBe(150);
    expect(resolved.editingProfile?.tape_width_mm).toBe(12);

    // Selecting FLe flag switches fixed length, fixed margin, and flag label_shape.
    const optFlag = catalog.options.find((o) => o.kind === "flag");
    if (!optFlag) throw new Error("expected flag option");
    const patchFlag = buildCanvasPatchForMediaOption({
      doc,
      option: optFlag,
      capabilities: PT_CAPS_24,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
    });
    expect(patchFlag.label_shape?.kind).toBe("flag");
    expect(patchFlag.height_mm).toBeCloseTo((256 * 25.4) / 360, 2);
    expect(patchFlag.margins_mm?.left).toBeCloseTo((70 * 25.4) / 360, 2);
  });

  it("resets back to follow_loaded when re-selecting the loaded consumable", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    doc.canvas.media_selection = {
      mode: "manual",
      width_mm: 12,
      kind: "tape",
      label: "12 mm 标签带",
    };
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS_24,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc,
    });
    const loadedOpt = catalog.options.find((o) => o.isLoaded);
    if (!loadedOpt) throw new Error("expected loaded option");
    const patch = buildCanvasPatchForMediaOption({
      doc,
      option: loadedOpt,
      capabilities: PT_CAPS_24,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
    });
    expect(patch.media_selection).toEqual({ mode: "follow_loaded" });
    expect(patch.height_mm).toBeCloseTo((320 * 25.4) / 360, 2);
  });

  it("excludes non-printable FBPL carbon ribbon and handles QL round center hole + VC-500W rolls", () => {
    const fbplCatalog = buildUnifiedMediaCatalog({
      printer: { id: "fb1", adapter: "brother_fbpl", model: "TD-4420TN" },
      capabilities: { native: true, adapter: "brother_fbpl", model: "TD-4420TN" },
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
    });
    expect(fbplCatalog.options.some((o) => o.kind === "ribbon")).toBe(false);
    expect(fbplCatalog.loadedOptionId).toBeNull();

    const qlDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const qlCatalog = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 62 },
      capabilities: {
        native: true,
        adapter: "brother_ql",
        model: "QL-820NWB",
        loaded_media: { width_mm: 62, media_type: 0x0a, matched_code: "62" },
      },
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      doc: qlDoc,
    });
    const cdOpt = qlCatalog.options.find((o) => o.mediaCode === "58dia");
    if (!cdOpt) throw new Error("expected 58dia option");
    const cdPatch = buildCanvasPatchForMediaOption({
      doc: qlDoc,
      option: cdOpt,
      capabilities: null,
      loadedProfile: null,
      colorMode: "monochrome",
    });
    expect(cdPatch.label_shape?.kind).toBe("round");
    expect(cdPatch.label_shape?.center_hole?.diameter_mm).toBe(22);

    const vcDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const vcCatalog = buildUnifiedMediaCatalog({
      printer: { id: "vc1", adapter: "brother_vc500w", model: "VC-500W", media_width_mm: 50 },
      capabilities: {
        native: true,
        adapter: "brother_vc500w",
        model: "VC-500W",
        loaded_roll: { part_number: "CZ-1005", nominal_width_mm: 50, present: true },
      } as unknown as PrintCapabilities,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "full_color",
      doc: vcDoc,
    });
    expect(vcCatalog.options[0]?.isLoaded).toBe(true);
    expect(vcCatalog.options[0]?.widthMm).toBe(50);
    expect(vcCatalog.options[0]?.label).not.toContain("CZ-");
    const cz12 = vcCatalog.options.find((o) => o.widthMm === 12);
    if (!cz12) throw new Error("expected 12 mm VC-500W option");
    const patchCz12 = buildCanvasPatchForMediaOption({
      doc: vcDoc,
      option: cz12,
      capabilities: null,
      loadedProfile: null,
      colorMode: "full_color",
    });
    expect(patchCz12.height_mm).toBe(12);
    expect(patchCz12.bleed_mm).toBeCloseTo(0.508, 3);
  });

  it("provides generic catalog plus custom size option when unbound and unlocks free dimensions in custom mode", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const catalog = buildUnifiedMediaCatalog({
      printer: null,
      capabilities: null,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      doc,
    });

    expect(catalog.bound).toBe(false);
    expect(catalog.options.some((o) => o.id === CUSTOM_MEDIA_OPTION_ID && o.isCustom)).toBe(true);
    expect(catalog.options.some((o) => o.widthMm === 24)).toBe(true);
    expect(catalog.options.some((o) => o.widthMm === 62)).toBe(true);

    const customOpt = catalog.options.find((o) => o.isCustom);
    if (!customOpt) throw new Error("expected custom option");
    const customPatch = buildCanvasPatchForMediaOption({
      doc,
      option: customOpt,
      capabilities: null,
      loadedProfile: null,
      colorMode: "monochrome",
    });
    const customDoc = {
      ...doc,
      canvas: { ...doc.canvas, media_selection: customPatch.media_selection },
    };
    expect(isCustomMediaSelection(customDoc)).toBe(true);
    const customCatalog = buildUnifiedMediaCatalog({
      printer: null,
      capabilities: null,
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      doc: customDoc,
    });
    const resolved = resolveEditingMedia({
      doc: customDoc,
      catalog: customCatalog,
      capabilities: null,
      loadedProfile: null,
    });
    expect(resolved.isCustom).toBe(true);
    expect(resolved.editingProfile).toBeNull();
    expect(resolved.editingCapabilities).toBeNull();
  });

  it("recognizes Epson standard tape with media_type=0 and positive width_mm as loaded (not empty)", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const epsonCaps: PrintCapabilities = {
      native: true,
      adapter: "epson_labelworks",
      model: "LW-Z5000",
      loaded_media: { width_mm: 24, media_type: 0 },
    };
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: epsonCaps,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: MOCK_SUPPLY_CATALOG,
      colorMode: "monochrome",
      doc,
    });
    expect(catalog.loadedOptionId).not.toBeNull();
    expect(catalog.options[0]?.isLoaded).toBe(true);
    expect(catalog.options[0]?.widthMm).toBe(24);
  });
});
