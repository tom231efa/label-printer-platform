import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import {
  editorMargins,
  editorPage,
  type PrintCapabilities,
  type PrintModeProfile,
} from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildUnifiedMediaCatalog,
  computeMarginPresetPatch,
  computePhysicalMarginLimitsAndSummary,
  createUnifiedEditorStore,
  projectUnifiedCanvasToMonoDoc,
  restoreZeroCrossMarginsOnWidthChange,
} from "../store/index.ts";
import {
  EPSON_CAPS_24,
  EPSON_PROFILE_24,
  FULL_CATALOG,
} from "../store/unified-media-boundary-fixtures.ts";

const PT_PROFILE_24: PrintModeProfile = {
  id: "pt_24",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 256,
  min_length_dots: 327,
  max_length_dots: 14173,
  margin_dots: 14,
  min_margin_dots: 14,
  max_margin_dots: 425,
  tape_width_mm: 24,
  media_shape: "continuous",
  upright_bitmap: false,
};

const PT_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  model: "PT-P950NW",
  modes: [PT_PROFILE_24],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: 0.99,
      max: 30,
      continuous_min: 0.99,
      continuous_max: 30,
    },
  },
};

const QL_PROFILE_29: PrintModeProfile = {
  id: "ql_29",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 306,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 35,
  tape_width_mm: 29,
  media_shape: "continuous",
  upright_bitmap: false,
};

const QL_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  model: "QL-820NWB",
  modes: [QL_PROFILE_29],
  fields: { margin_mm: { supported: false, fixed: 2.96 } },
};

const QL_PROFILE_62: PrintModeProfile = {
  id: "ql_62",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 35,
  tape_width_mm: 62,
  media_shape: "continuous",
  upright_bitmap: false,
};

describe("Should-fix: preserve user '无边距' and custom zero-cross margin intent across media switches", () => {
  it("PT-P950NW 24 mm -> click '无边距' -> 36 mm -> back to 24 mm keeps top/bottom=0, left/right=0.99, preset='none'", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18.06,
      dpi: 360,
    });
    const store = createUnifiedEditorStore(base);
    store.getState().setEditingMediaContext({ capabilities: PT_CAPS, profile: PT_PROFILE_24 });
    store.getState().createAndAddObject("shape", { x_mm: 4, y_mm: 4, width_mm: 10, height_mm: 4 });

    const doc24 = store.getState().document;
    const limits24 = editorMargins.marginAxisLimits(
      projectUnifiedCanvasToMonoDoc(doc24, { includeExplicitMargins: true }),
      PT_CAPS,
      PT_PROFILE_24,
    );
    const nonePatch = computeMarginPresetPatch({
      canvas: doc24.canvas,
      preset: "none",
      limits: limits24,
    });
    expect(nonePatch.margin_preset).toBe("none");
    expect(nonePatch.margins_mm).toEqual({ top: 0, bottom: 0, left: 0.99, right: 0.99 });

    expect(store.getState().updateCanvas(nonePatch).ok).toBe(true);
    expect(store.getState().document.canvas.margin_preset).toBe("none");

    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS,
      media: { width_mm: 24, media_type: 1 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc: store.getState().document,
    });
    const opt36 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 36);
    const opt24 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 24);
    if (!opt36 || !opt24) throw new Error("missing PT options");

    const patch36 = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt36,
      capabilities: PT_CAPS,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(store.getState().applyDevicePaperSync(patch36, { recenterCrossAxis: true }).ok).toBe(
      true,
    );
    const doc36 = store.getState().document;
    expect(doc36.canvas.margin_preset).toBe("none");
    expect(doc36.canvas.margins_mm).toEqual({ top: 0, bottom: 0, left: 0.99, right: 0.99 });

    const patchBack24 = buildCanvasPatchForMediaOption({
      doc: doc36,
      option: opt24,
      capabilities: PT_CAPS,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(store.getState().applyDevicePaperSync(patchBack24, { recenterCrossAxis: true }).ok).toBe(
      true,
    );
    const back24 = store.getState().document;
    expect(back24.canvas.margin_preset).toBe("none");
    expect(back24.canvas.margins_mm).toEqual({ top: 0, bottom: 0, left: 0.99, right: 0.99 });
  });

  it("also preserves '无边距' on a blank canvas when switching PT 24 mm -> 36 mm", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18.06,
      dpi: 360,
    });
    const store = createUnifiedEditorStore(base);
    const limits24 = editorMargins.marginAxisLimits(
      projectUnifiedCanvasToMonoDoc(store.getState().document, { includeExplicitMargins: true }),
      PT_CAPS,
      PT_PROFILE_24,
    );
    expect(
      store.getState().updateCanvas(
        computeMarginPresetPatch({
          canvas: store.getState().document.canvas,
          preset: "none",
          limits: limits24,
        }),
      ).ok,
    ).toBe(true);

    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS,
      media: { width_mm: 24, media_type: 1 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc: store.getState().document,
    });
    const opt36 = catalog.options.find((o) => o.kind === "tape" && o.widthMm === 36);
    if (!opt36) throw new Error("missing PT 36 mm");

    const patch36 = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt36,
      capabilities: PT_CAPS,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(patch36.margin_preset).toBe("none");
    expect(patch36.margins_mm).toEqual({ top: 0, bottom: 0, left: 0.99, right: 0.99 });
  });

  it("adapts '无边距' hardware floor across PT -> Epson -> QL 29 mm -> QL 62 mm bicolor", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18.06,
      dpi: 360,
    });
    base.canvas.margin_preset = "none";
    base.canvas.margin_uniform = false;
    base.canvas.margins_mm = { top: 0, bottom: 0, left: 0.99, right: 0.99 };

    // 1. PT 24 mm -> Epson 24 mm (same width, hardware floor drops to 0 on all 4 sides)
    const epsonPatch = restoreZeroCrossMarginsOnWidthChange({
      doc: base,
      patch: { height_mm: 18.06 },
      capabilities: EPSON_CAPS_24,
      profile: EPSON_PROFILE_24,
    });
    expect(epsonPatch.margin_preset).toBe("none");
    expect(epsonPatch.margins_mm).toEqual({ top: 0, bottom: 0, left: 0, right: 0 });
    expect(epsonPatch.margin_uniform).toBe(true);

    // 2. Epson -> QL 29 mm continuous (fixed 35-dot feed margin -> 2.97 mm)
    const epsonDoc = structuredClone(base);
    epsonDoc.canvas.margins_mm = { top: 0, bottom: 0, left: 0, right: 0 };
    epsonDoc.canvas.margin_preset = "none";
    const ql29Patch = restoreZeroCrossMarginsOnWidthChange({
      doc: epsonDoc,
      patch: { height_mm: 25.91 },
      capabilities: QL_CAPS,
      profile: QL_PROFILE_29,
    });
    expect(ql29Patch.margin_preset).toBe("none");
    expect(ql29Patch.margins_mm).toEqual({ top: 0, bottom: 0, left: 2.97, right: 2.97 });

    // 3. QL 62 mm bicolor click '无边距' keeps cross floor 1.54 mm & feed 0 mm with preset 'none'
    const biDoc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 60,
      heightMm: 62,
      dpi: 300,
    });
    const biLimits = computePhysicalMarginLimitsAndSummary({
      doc: biDoc,
      capabilities: QL_CAPS,
      profile: QL_PROFILE_62,
    }).marginLimits;
    const biNonePatch = computeMarginPresetPatch({
      canvas: biDoc.canvas,
      preset: "none",
      limits: biLimits,
    });
    expect(biNonePatch.margin_preset).toBe("none");
    expect(biNonePatch.margins_mm).toEqual({ top: 1.54, bottom: 1.54, left: 0, right: 0 });
  });

  it("preserves manually typed top=0, bottom=0 (with non-zero feed) both in-session and after save/reload", () => {
    const base = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18.06,
      dpi: 360,
    });
    const store = createUnifiedEditorStore(base);
    store.getState().createAndAddObject("shape", { x_mm: 4, y_mm: 4, width_mm: 10, height_mm: 4 });
    expect(
      store.getState().updateCanvas({
        margins_mm: { top: 0, bottom: 0, left: 2, right: 2 },
        margin_preset: "custom",
      }).ok,
    ).toBe(true);

    const cat = buildUnifiedMediaCatalog({
      printer: { id: "pt1", adapter: "brother_raster", model: "PT-P950NW", media_width_mm: 24 },
      capabilities: PT_CAPS,
      media: { width_mm: 24, media_type: 1 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: PT_PROFILE_24,
      doc: store.getState().document,
    });
    const opt36 = cat.options.find((o) => o.kind === "tape" && o.widthMm === 36);
    if (!opt36) throw new Error("missing 36 mm");

    const patch36 = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt36,
      capabilities: PT_CAPS,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(patch36.margins_mm?.top ?? store.getState().document.canvas.margins_mm.top).toBe(0);
    expect(patch36.margins_mm?.bottom ?? store.getState().document.canvas.margins_mm.bottom).toBe(
      0,
    );

    // Save & reload as a regular user document -> still preserves manual zero cross margin!
    const savedJson = JSON.stringify(store.getState().document);
    expect(store.getState().loadDocument(savedJson).ok).toBe(true);
    expect(store.getState().isUntouchedBuiltinTemplateMargins()).toBe(false);
    const patchAfterReload = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt36,
      capabilities: PT_CAPS,
      loadedProfile: PT_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(
      patchAfterReload.margins_mm?.top ?? store.getState().document.canvas.margins_mm.top,
    ).toBe(0);
    expect(
      patchAfterReload.margins_mm?.bottom ?? store.getState().document.canvas.margins_mm.bottom,
    ).toBe(0);
  });

  it("untouched built-in zero-cross tape template restores default cross margin on width switch, unless user edited margins", () => {
    const tpl = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44,
      heightMm: 10.16,
      dpi: 360,
    });
    tpl.canvas.margins_mm = { top: 0, bottom: 0, left: 2, right: 2 };
    tpl.canvas.margin_uniform = false;
    tpl.canvas.margin_preset = "custom";

    const store = createUnifiedEditorStore();
    expect(store.getState().loadDocument(tpl, { fromBuiltinTemplate: true }).ok).toBe(true);
    store.getState().createAndAddObject("shape", { x_mm: 4, y_mm: 2, width_mm: 10, height_mm: 4 });
    expect(store.getState().isUntouchedBuiltinTemplateMargins()).toBe(true);

    const cat = buildUnifiedMediaCatalog({
      printer: { id: "ep1", adapter: "epson_labelworks", model: "LW-Z5000", media_width_mm: 24 },
      capabilities: EPSON_CAPS_24,
      media: { width_mm: 24, media_type: 0 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "monochrome",
      loadedProfile: EPSON_PROFILE_24,
      doc: store.getState().document,
    });
    const opt24 = cat.options.find((o) => o.kind === "tape" && o.widthMm === 24);
    if (!opt24) throw new Error("missing Epson 24");

    const patchUntouched = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt24,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(patchUntouched.margins_mm?.top).toBeCloseTo(1, 2);
    expect(patchUntouched.margins_mm?.bottom).toBeCloseTo(1, 2);

    // Reload built-in template, then user edits margins -> now switching width keeps user margins!
    expect(store.getState().loadDocument(tpl, { fromBuiltinTemplate: true }).ok).toBe(true);
    store.getState().createAndAddObject("shape", { x_mm: 4, y_mm: 2, width_mm: 10, height_mm: 4 });
    expect(
      store.getState().updateCanvas({ margins_mm: { top: 0, bottom: 0, left: 3, right: 3 } }).ok,
    ).toBe(true);
    expect(store.getState().isUntouchedBuiltinTemplateMargins()).toBe(false);

    const patchEdited = buildCanvasPatchForMediaOption({
      doc: store.getState().document,
      option: opt24,
      capabilities: EPSON_CAPS_24,
      loadedProfile: EPSON_PROFILE_24,
      colorMode: "monochrome",
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    expect(patchEdited.margins_mm?.top ?? store.getState().document.canvas.margins_mm.top).toBe(0);
    expect(
      patchEdited.margins_mm?.bottom ?? store.getState().document.canvas.margins_mm.bottom,
    ).toBe(0);
    expect(editorPage.deviceMarginSpec(EPSON_CAPS_24, EPSON_PROFILE_24).hasDeviceMargin).toBe(
      false,
    );
  });
});
