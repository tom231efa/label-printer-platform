import { describe, expect, it } from "vitest";
import { computePagePaperConstraints } from "../features/inspector/index.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { deviceMarginSpec } from "../shared-mono/editor-page.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildUnifiedMediaCatalog,
  CUSTOM_MEDIA_OPTION_ID,
  createPaperLengthTracker,
  createUnifiedObject,
  resolveEditingMedia,
  resolveUnifiedSafeAreaBoxMm,
} from "../store/index.ts";
import {
  EPSON_CAPS_24,
  EPSON_PROFILE_24,
  FULL_CATALOG,
} from "../store/unified-media-boundary-fixtures.ts";
import { computeMonoMarginSplit, formatTargetMediaMeta } from "./unified-paper-sync-helpers.ts";

describe("unified media boundary & printable area consistency across all families", () => {
  it("Epson LabelWorks: switching to wider/narrower/4mm keeps non-device margins adjustable and never turns into fixed 0 mm", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 300,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc,
    });

    for (const [widthMm, expectedH, expectedCrossMargin] of [
      [36, 30.48, 1],
      [12, 10.16, 1],
      [4, (34 * 25.4) / 300, 0.93],
    ] as const) {
      const opt = catalog.options.find((o) => o.kind === "tape" && o.widthMm === widthMm);
      if (!opt) throw new Error(`missing Epson ${widthMm} mm`);
      const patch = buildCanvasPatchForMediaOption({
        doc,
        option: opt,
        capabilities: EPSON_CAPS_24,
        loadedProfile: EPSON_PROFILE_24,
        colorMode: "monochrome",
      });
      expect(patch.height_mm).toBeCloseTo(expectedH, 2);
      expect(patch.margins_mm?.left).toBeCloseTo(1, 2);
      expect(patch.margins_mm?.right).toBeCloseTo(1, 2);
      expect(patch.margins_mm?.top).toBeCloseTo(expectedCrossMargin, 2);
      expect(patch.margins_mm?.bottom).toBeCloseTo(expectedCrossMargin, 2);

      const nextDoc = {
        ...doc,
        canvas: {
          ...doc.canvas,
          ...patch,
          margins_mm: { ...doc.canvas.margins_mm, ...patch.margins_mm },
        },
      };
      const nextCat = buildUnifiedMediaCatalog({
        printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
        capabilities: EPSON_CAPS_24,
        media: { width_mm: 24, media_type: 0 },
        supplyCatalog: FULL_CATALOG,
        colorMode: "monochrome",
        loadedProfile: EPSON_PROFILE_24,
        doc: nextDoc,
      });
      const resolved = resolveEditingMedia({
        doc: nextDoc,
        catalog: nextCat,
        capabilities: EPSON_CAPS_24,
        loadedProfile: EPSON_PROFILE_24,
      });
      const spec = deviceMarginSpec(resolved.editingCapabilities, resolved.editingProfile);
      expect(spec.hasDeviceMargin).toBe(false);
      expect(spec.crossMinMm).toBeGreaterThan(0.4);
      const constraints = computePagePaperConstraints({
        doc: nextDoc,
        capabilities: resolved.editingCapabilities,
        profile: resolved.editingProfile,
      });
      expect(constraints.feedMarginFixed).toBe(false);
      expect(constraints.uniformToggleDisabled).toBe(false);
      expect(constraints.actualMarginSummary).not.toContain("固定");
    }
  });

  it("built-in tape template (0 cross, 2 mm feed) restores cross boundary when switched to a wider tape", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44,
      heightMm: 7,
      dpi: 360,
    });
    doc.canvas.margins_mm = { top: 0, right: 2, bottom: 0, left: 2 };
    doc.canvas.margin_uniform = false;
    doc.canvas.margin_preset = "custom";
    doc.objects = [
      {
        id: "t1",
        type: "text",
        name: "灭火器",
        parent_id: null,
        x_mm: 9.2,
        y_mm: 0.3,
        width_mm: 17,
        height_mm: 6.4,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        content: "灭火器",
        font_family: "sans-serif",
        font_size_mm: 3.6,
        bold: true,
        italic: false,
        underline: false,
        double_underline: false,
        strike: false,
        double_strike: false,
        align: "center",
        valign: "middle",
        baseline: "standard",
        vertical: false,
        line_height: 1.15,
        letter_spacing_mm: 0,
        text_scale_x: 1,
        text_scale_y: 1,
        text_path: "straight",
        arc_degrees: 120,
        arc_radius_mm: 20,
        text_box_mode: "fixed_frame",
        wrap_text: true,
        fix_frame_size: false,
        keep_aspect: false,
        thousand_sep: false,
        color: "#000000",
        invert_text: true,
        background_fill: "transparent",
        background_color: "#FFFFFF",
        mono_effect: "none",
        outline_width_mm: 0.3,
        color_deco: {
          style: "none",
          stroke_color: "#000000",
          stroke_width_mm: 0.3,
          shadow_color: "#000000",
          shadow_opacity: 0.35,
          shadow_blur_mm: 0.5,
          shadow_offset_x_mm: 0.5,
          shadow_offset_y_mm: 0.5,
        },
      },
    ];

    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc,
    });
    const opt12 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 12);
    if (!opt12) throw new Error("expected Epson 12 mm");
    const patch = buildCanvasPatchForMediaOption({
      doc,
      option: opt12,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: true,
    });
    expect(patch.height_mm).toBeCloseTo(10.16, 2);
    expect(patch.margins_mm?.top).toBeCloseTo(1, 2);
    expect(patch.margins_mm?.bottom).toBeCloseTo(1, 2);
    expect(patch.margins_mm?.left).toBeCloseTo(2, 2);
    expect(patch.margins_mm?.right).toBeCloseTo(2, 2);
  });

  it("Brother PT loaded with FLe flag retains full 127 mm continuous margin ceiling when manually selecting 24 mm tape", () => {
    const fleProfile: PrintModeProfile = {
      id: "standard",
      head_dpi: 360,
      feed_dpi: 360,
      printable_height_points: 256,
      min_length_dots: 496,
      max_length_dots: 496,
      margin_dots: 70,
      min_margin_dots: 70,
      max_margin_dots: 70,
      tape_width_mm: 21,
      cross_min_margin_mm: 1.47,
      media_shape: "flag",
    };
    const fleCaps: PrintCapabilities = {
      native: true,
      adapter: "brother_raster",
      model: "PT-P950NW",
      loaded_media: { width_mm: 21, length_mm: 45, media_type: 19 },
      fields: {
        margin_mm: {
          supported: false,
          adjustable: false,
          fixed: 4.94,
          min: 4.94,
          max: 4.94,
          continuous_min: 0.99,
          continuous_max: 127,
          cross_min_mm: 1.47,
        },
      },
      modes: [fleProfile],
    };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44.87,
      heightMm: 18.06,
      dpi: 360,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 21 },
      capabilities: fleCaps,
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: fleProfile,
      doc,
    });
    const opt24 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 24);
    if (!opt24) throw new Error("expected 24 mm");
    const patch24 = buildCanvasPatchForMediaOption({
      doc,
      option: opt24,
      capabilities: fleCaps,
      loadedProfile: fleProfile,
      colorMode: "monochrome",
    });
    const doc24 = {
      ...doc,
      canvas: {
        ...doc.canvas,
        ...patch24,
        margins_mm: { ...doc.canvas.margins_mm, ...patch24.margins_mm },
      },
    };
    const cat24 = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 21 },
      capabilities: fleCaps,
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: fleProfile,
      doc: doc24,
    });
    const resolved = resolveEditingMedia({
      doc: doc24,
      catalog: cat24,
      capabilities: fleCaps,
      loadedProfile: fleProfile,
    });
    const spec = deviceMarginSpec(resolved.editingCapabilities, resolved.editingProfile);
    expect(spec.adjustable).toBe(true);
    expect(spec.minDeviceMm).toBeCloseTo(0.99, 2);
    expect(spec.maxDeviceMm).toBeGreaterThan(120);
  });

  it("Brother QL bicolor mode selecting a non-62 mm mono roll exposes full printable meta, limits, and actual margin", () => {
    const qlProfile62: PrintModeProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 696,
      min_length_dots: 150,
      max_length_dots: 11811,
      margin_dots: 35,
      min_margin_dots: 35,
      max_margin_dots: 1500,
      tape_width_mm: 62,
      cross_min_margin_mm: 1.524,
      media_shape: "continuous",
    };
    const qlCaps62: PrintCapabilities = {
      native: true,
      adapter: "brother_ql",
      model: "QL-820NWB",
      loaded_media: { width_mm: 62, media_type: 0x0a, matched_code: "62" },
      fields: {
        margin_mm: {
          supported: true,
          adjustable: true,
          min: 2.963,
          max: 127,
          continuous_min: 2.963,
          continuous_max: 127,
          cross_min_mm: 1.524,
        },
      },
      modes: [qlProfile62],
    };
    const doc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 100,
      heightMm: 62,
      dpi: 300,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 62 },
      capabilities: qlCaps62,
      supplyCatalog: FULL_CATALOG,
      colorMode: "bicolor_black_red",
      loadedProfile: qlProfile62,
      doc,
    });
    const opt29 = catalog.options.find((o) => o.mediaCode === "29");
    if (!opt29) throw new Error("expected QL 29 mm");
    const patch29 = buildCanvasPatchForMediaOption({
      doc,
      option: opt29,
      capabilities: qlCaps62,
      loadedProfile: qlProfile62,
      colorMode: "bicolor_black_red",
    });
    const doc29 = {
      ...doc,
      canvas: {
        ...doc.canvas,
        ...patch29,
        margins_mm: { ...doc.canvas.margins_mm, ...patch29.margins_mm },
      },
    };
    const cat29 = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 62 },
      capabilities: qlCaps62,
      supplyCatalog: FULL_CATALOG,
      colorMode: "bicolor_black_red",
      loadedProfile: qlProfile62,
      doc: doc29,
    });
    const resolved = resolveEditingMedia({
      doc: doc29,
      catalog: cat29,
      capabilities: qlCaps62,
      loadedProfile: qlProfile62,
    });
    const constraints = computePagePaperConstraints({
      doc: doc29,
      capabilities: resolved.editingCapabilities,
      profile: resolved.editingProfile,
    });
    expect(constraints.monoNativeActive).toBe(true);
    expect(constraints.marginLimits?.horizontal.minInput).toBeCloseTo(2.97, 2);
    expect(constraints.actualMarginSummary).toContain("2.96");
    expect(
      formatTargetMediaMeta({
        printer: null,
        capabilities: resolved.editingCapabilities as never,
        media: null,
        profile: resolved.editingProfile,
        colorMode: "bicolor_black_red",
        loadedWidthMm: 29,
      }),
    ).toContain("25.91");
    expect(
      computeMonoMarginSplit(doc29, resolved.editingCapabilities as never, resolved.editingProfile),
    ).not.toBeNull();
  });

  it("blank doc switching die-cut -> continuous with tracker restores continuous feed length (60 mm)", () => {
    const tracker = createPaperLengthTracker();
    const qlProfile62: PrintModeProfile = {
      id: "standard",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 696,
      min_length_dots: 150,
      max_length_dots: 11811,
      margin_dots: 35,
      min_margin_dots: 35,
      max_margin_dots: 1500,
      tape_width_mm: 62,
      cross_min_margin_mm: 1.524,
      media_shape: "continuous",
    };
    const qlCaps62: PrintCapabilities = {
      native: true,
      adapter: "brother_ql",
      model: "QL-820NWB",
      loaded_media: { width_mm: 62, media_type: 0x0a, matched_code: "62" },
      fields: {
        margin_mm: { supported: true, adjustable: true, min: 2.963, max: 127 },
      },
      modes: [qlProfile62],
    };
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 58.93,
      dpi: 300,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 62 },
      capabilities: qlCaps62,
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: qlProfile62,
      doc,
    });
    const dieCut = catalog.options.find((o) => o.mediaCode === "17x54");
    const loaded62 = catalog.options.find((o) => o.isLoaded);
    if (!dieCut || !loaded62) throw new Error("expected QL options");

    const patchDc = buildCanvasPatchForMediaOption({
      doc,
      option: dieCut,
      capabilities: qlCaps62,
      loadedProfile: qlProfile62,
      colorMode: "monochrome",
      tracker,
    });
    expect(patchDc.width_mm).toBeCloseTo(47.92, 1);

    const docDc = {
      ...doc,
      canvas: {
        ...doc.canvas,
        ...patchDc,
        margins_mm: { ...doc.canvas.margins_mm, ...patchDc.margins_mm },
      },
    };
    const patchBack = buildCanvasPatchForMediaOption({
      doc: docDc,
      option: loaded62,
      capabilities: qlCaps62,
      loadedProfile: qlProfile62,
      colorMode: "monochrome",
      tracker,
    });
    expect(patchBack.width_mm).toBeCloseTo(60, 1);
  });

  it("unbound mode defaults blank doc to custom, exposes both Brother & Epson 300dpi tapes, and never locks VC-500W to fixed 0 mm", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
      dpi: 360,
    });
    const cat = buildUnifiedMediaCatalog({
      printer: null,
      capabilities: null,
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc,
    });
    expect(cat.selectedOptionId).toBe(CUSTOM_MEDIA_OPTION_ID);

    // Epson 12 mm and 24 mm must both exist in unbound mode and use canonical LW-Z5000 (300 dpi), NOT 2020LSTB (180 dpi).
    const epson24 = cat.options.find(
      (o) => o.adapter === "epson_labelworks" && o.kind === "tape" && o.widthMm === 24,
    );
    expect(epson24).toBeDefined();
    expect(epson24?.spec?.head_dpi).toBe(300);
    expect(epson24?.spec?.printable_height_points).toBe(240);

    if (epson24) {
      const patchEp = buildCanvasPatchForMediaOption({
        doc,
        option: epson24,
        capabilities: null,
        loadedProfile: null,
        colorMode: "monochrome",
      });
      const epDoc = {
        ...doc,
        canvas: {
          ...doc.canvas,
          ...patchEp,
          margins_mm: { ...doc.canvas.margins_mm, ...patchEp.margins_mm },
        },
      };
      const epCat = buildUnifiedMediaCatalog({
        printer: null,
        capabilities: null,
        supplyCatalog: FULL_CATALOG,
        colorMode: "monochrome",
        doc: epDoc,
      });
      const resolved = resolveEditingMedia({
        doc: epDoc,
        catalog: epCat,
        capabilities: null,
        loadedProfile: null,
      });
      const spec = deviceMarginSpec(resolved.editingCapabilities, resolved.editingProfile);
      expect(spec.hasDeviceMargin).toBe(false);
      expect(spec.printableHeightMm).toBeCloseTo(20.32, 2);
      expect(spec.crossMinMm).toBeCloseTo(1.84, 2);
    }

    // VC-500W in monochrome unbound must NOT lock margins to fixed 0 mm.
    const vc12 = cat.options.find((o) => o.adapter === "brother_vc500w" && o.widthMm === 12);
    expect(vc12).toBeDefined();
    if (vc12) {
      const patchVc = buildCanvasPatchForMediaOption({
        doc,
        option: vc12,
        capabilities: null,
        loadedProfile: null,
        colorMode: "monochrome",
      });
      const vcDoc = {
        ...doc,
        canvas: {
          ...doc.canvas,
          ...patchVc,
          margins_mm: { ...doc.canvas.margins_mm, ...patchVc.margins_mm },
        },
      };
      const vcCat = buildUnifiedMediaCatalog({
        printer: null,
        capabilities: null,
        supplyCatalog: FULL_CATALOG,
        colorMode: "monochrome",
        doc: vcDoc,
      });
      const resolved = resolveEditingMedia({
        doc: vcDoc,
        catalog: vcCat,
        capabilities: null,
        loadedProfile: null,
      });
      const constraints = computePagePaperConstraints({
        doc: vcDoc,
        capabilities: resolved.editingCapabilities,
        profile: resolved.editingProfile,
      });
      expect(constraints.feedMarginFixed).toBe(false);
      expect(constraints.actualMarginSummary).not.toContain("固定");
    }
  });

  it("reopening a saved manual Epson 12 mm document on a Brother PT printer or unbound still resolves its real Epson spec", () => {
    const savedDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 10.16,
      dpi: 300,
    });
    savedDoc.canvas.media_selection = {
      mode: "manual",
      adapter: "epson_labelworks",
      media_id: "epson_labelworks:tape:tape:12:0",
      label: '12mm(1/2")',
      kind: "tape",
      width_mm: 12,
      length_mm: null,
      media_type: 0,
      media_code: null,
      custom: false,
    };

    const ptProfile24: PrintModeProfile = {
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
    const ptCaps24: PrintCapabilities = {
      native: true,
      adapter: "brother_raster",
      model: "PT-P950NW",
      loaded_media: { width_mm: 24, media_type: 1 },
      fields: { margin_mm: { supported: true, adjustable: true, min: 0.99, max: 127 } },
      modes: [ptProfile24],
    };

    for (const ctx of [
      {
        name: "cross-vendor Brother PT",
        printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
        capabilities: ptCaps24,
        loadedProfile: ptProfile24,
      },
      {
        name: "unbound",
        printer: null,
        capabilities: null,
        loadedProfile: null,
      },
    ]) {
      const cat = buildUnifiedMediaCatalog({
        printer: ctx.printer,
        capabilities: ctx.capabilities,
        supplyCatalog: FULL_CATALOG,
        colorMode: "monochrome",
        loadedProfile: ctx.loadedProfile,
        doc: savedDoc,
      });
      const resolved = resolveEditingMedia({
        doc: savedDoc,
        catalog: cat,
        capabilities: ctx.capabilities,
        loadedProfile: ctx.loadedProfile,
      });
      expect(resolved.selectedOption?.adapter, ctx.name).toBe("epson_labelworks");
      expect(resolved.editingProfile?.printable_height_points, ctx.name).toBe(120);
      expect(resolved.editingProfile?.head_dpi, ctx.name).toBe(300);
      expect(resolved.editingProfile?.cross_min_margin_mm, ctx.name).toBeCloseTo(0.92, 2);
      const spec = deviceMarginSpec(resolved.editingCapabilities, resolved.editingProfile);
      expect(spec.hasDeviceMargin, ctx.name).toBe(false);
    }
  });

  it("preserves explicit all-zero ('无边距') documents when switching tape width", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    doc.canvas.margin_uniform = true;
    doc.canvas.margin_preset = "none";
    doc.objects = [
      createUnifiedObject("shape", doc, { x_mm: 5, y_mm: 2, width_mm: 20, height_mm: 6 }),
    ];
    const cat = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc,
    });
    const opt12 = cat.options.find((o) => o.kind === "tape" && o.widthMm === 12);
    if (!opt12) throw new Error("expected Epson 12 mm");
    const patch = buildCanvasPatchForMediaOption({
      doc,
      option: opt12,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
    });
    expect(patch.height_mm).toBeCloseTo(10.16, 2);
    expect(patch.margins_mm?.top ?? doc.canvas.margins_mm.top).toBe(0);
    expect(patch.margins_mm?.bottom ?? doc.canvas.margins_mm.bottom).toBe(0);
  });

  it("handles QL-580N 12dia fixed margin, QL2/TD-RJ continuous & die-cut, and resolveUnifiedSafeAreaBoxMm hardware floor", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 25.91,
      dpi: 300,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };

    // Legacy QL-580N 12dia has 35-dot fixed feed margin (2.96 mm)
    const ql580Cat = buildUnifiedMediaCatalog({
      printer: { id: "ql580", adapter: "brother_ql", model: "QL-580N", media_width_mm: 29 },
      capabilities: { native: true, adapter: "brother_ql", model: "QL-580N" },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc,
    });
    const dia580 = ql580Cat.options.find((o) => o.mediaCode === "12dia");
    if (!dia580) throw new Error("expected QL-580N 12dia");
    const patch580 = buildCanvasPatchForMediaOption({
      doc,
      option: dia580,
      capabilities: { native: true, adapter: "brother_ql", model: "QL-580N" },
      loadedProfile: null,
      colorMode: "monochrome",
    });
    expect(patch580.margins_mm?.left).toBeCloseTo(2.97, 2);
    expect(patch580.margins_mm?.top).toBeCloseTo(1, 2);

    // QL2 29mm continuous enforces 2.96 mm feed floor in resolveUnifiedSafeAreaBoxMm even when raw doc margins are 1 mm
    const ql2Cat = buildUnifiedMediaCatalog({
      printer: { id: "ql2", adapter: "brother_ql2", model: "QL-2150NWB", media_width_mm: 62 },
      capabilities: { native: true, adapter: "brother_ql2", model: "QL-2150NWB" },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc,
    });
    const ql2_29 = ql2Cat.options.find((o) => o.mediaCode === "29");
    if (!ql2_29) throw new Error("expected QL2 29 mm");
    const docQl2 = {
      ...doc,
      canvas: {
        ...doc.canvas,
        media_selection: { mode: "manual" as const, adapter: "brother_ql2", media_id: ql2_29.id },
      },
    };
    const ql2CatAfter = buildUnifiedMediaCatalog({
      printer: { id: "ql2", adapter: "brother_ql2", model: "QL-2150NWB", media_width_mm: 62 },
      capabilities: { native: true, adapter: "brother_ql2", model: "QL-2150NWB" },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc: docQl2,
    });
    const resolvedQl2 = resolveEditingMedia({
      doc: docQl2,
      catalog: ql2CatAfter,
      capabilities: { native: true, adapter: "brother_ql2", model: "QL-2150NWB" },
      loadedProfile: null,
    });
    const safeBox = resolveUnifiedSafeAreaBoxMm(
      docQl2,
      resolvedQl2.editingCapabilities,
      resolvedQl2.editingProfile,
    );
    expect(safeBox.guide.left).toBeCloseTo((35 * 25.4) / 300, 2);
    expect(safeBox.guide.right).toBeCloseTo((35 * 25.4) / 300, 2);
    expect(safeBox.guide.top).toBeCloseTo(1, 2);
    expect(safeBox.guide.bottom).toBeCloseTo(1, 2);
    expect(safeBox.hasVisibleMargins).toBe(true);

    // TD-RJ TD-4550DNWB 58mm continuous + 51x26 die-cut keep real printable heights & cross bounds
    const tdrjCat = buildUnifiedMediaCatalog({
      printer: { id: "td1", adapter: "brother_tdrj", model: "TD-4550DNWB", media_width_mm: 58 },
      capabilities: { native: true, adapter: "brother_tdrj", model: "TD-4550DNWB" },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      doc,
    });
    const tdDieCut = tdrjCat.options.find((o) => o.mediaCode === "202");
    if (!tdDieCut) throw new Error("expected TD-RJ 202 die-cut");
    const patchTd = buildCanvasPatchForMediaOption({
      doc,
      option: tdDieCut,
      capabilities: { native: true, adapter: "brother_tdrj", model: "TD-4550DNWB" },
      loadedProfile: null,
      colorMode: "monochrome",
    });
    expect(patchTd.height_mm).toBeCloseTo((564 * 25.4) / 300, 2);
    expect(patchTd.width_mm).toBeCloseTo((232 * 25.4) / 300, 2);
    expect(patchTd.margins_mm?.top).toBeCloseTo(1, 2);
  });
});
