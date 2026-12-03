import { describe, expect, it } from "vitest";
import { computeUnifiedExportGeometry } from "../canvas/export/unified-geometry.ts";
import { computePagePaperConstraints } from "../features/inspector/index.ts";
import { aggregateStatusIssues } from "../features/status-bar/index.ts";
import {
  createDefaultUnifiedDocument,
  resolvePageFrameBoxMm,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedOrientation,
} from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
  computeUnifiedDevicePaperSync,
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveDocumentLayout,
  resolveUnifiedPhysicalPrintableAreaMm,
  resolveUnifiedSafeAreaBoxMm,
} from "../store/index.ts";
import { FULL_CATALOG } from "../store/unified-media-boundary-fixtures.ts";
import { fitObjectToPrintAreaInStore } from "./unified-canvas-geometry-actions.ts";

const QL820_62_PROFILE: PrintModeProfile = {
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
  cross_min_margin_mm: (18 * 25.4) / 300,
  media_code: "62",
  media_shape: "continuous",
};

const QL820_62_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  model: "QL-820NWB",
  modes: [QL820_62_PROFILE],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: (35 * 25.4) / 300,
      max: 127,
      continuous_min: (35 * 25.4) / 300,
      continuous_max: 127,
      cross_min_mm: (18 * 25.4) / 300,
    },
  },
};

const QL2_62_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 697,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 1500,
  tape_width_mm: 62,
  cross_min_margin_mm: (19 * 25.4) / 300,
  media_code: "62",
  media_shape: "continuous",
};

const QL2_62_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql2",
  model: "QL-2150NWB",
  modes: [QL2_62_PROFILE],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: (35 * 25.4) / 300,
      max: 127,
      continuous_min: (35 * 25.4) / 300,
      continuous_max: 127,
      cross_min_mm: (19 * 25.4) / 300,
    },
  },
};

const PT_24_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 320,
  min_length_dots: 56,
  max_length_dots: 14173,
  margin_dots: 14,
  min_margin_dots: 14,
  max_margin_dots: 1800,
  tape_width_mm: 24,
  cross_min_margin_mm: 0.71,
  media_shape: "continuous",
};

const PT_24_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_raster",
  model: "PT-P950NW",
  modes: [PT_24_PROFILE],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: (14 * 25.4) / 360,
      max: 127,
      continuous_min: (14 * 25.4) / 360,
      continuous_max: 127,
      cross_min_mm: 0.71,
    },
  },
};

const TDRJ_102_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 1164,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 1500,
  tape_width_mm: 102,
  cross_min_margin_mm: (102 - (1164 * 25.4) / 300) / 2,
  media_code: "102",
  media_shape: "continuous",
};

const TDRJ_102_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_tdrj",
  model: "TD-4550DNWB",
  modes: [TDRJ_102_PROFILE],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: (35 * 25.4) / 300,
      max: 127,
      continuous_min: (35 * 25.4) / 300,
      continuous_max: 127,
    },
  },
};

const FBPL_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 720,
  min_length_dots: 120,
  max_length_dots: 24000,
  margin_dots: 0,
  min_margin_dots: 0,
  max_margin_dots: 0,
  upright_bitmap: true,
  dots_per_mm: 12,
  label_width_mm: 60,
  label_length_mm: 40,
  media_shape: "rectangular",
};

const FBPL_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_fbpl",
  model: "TJ-4420TN",
  modes: [FBPL_PROFILE],
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0, cross_min_mm: 0 },
  },
};

const VC_50_PROFILE: PrintModeProfile = {
  id: "vivid",
  head_dpi: 313,
  feed_dpi: 313,
  printable_height_points: 616,
  min_length_dots: 313,
  max_length_dots: 5400,
  margin_dots: 0,
  min_margin_dots: 0,
  max_margin_dots: 0,
  tape_width_mm: 50,
  cross_min_margin_mm: 0,
  media_shape: "continuous",
};

const VC_50_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_vc500w",
  model: "VC-500W",
  modes: [VC_50_PROFILE],
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0, cross_min_mm: 0 },
  },
};

const EPSON_24_PROFILE: PrintModeProfile = {
  id: "fast",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 288,
  min_length_dots: 14,
  max_length_dots: 14173,
  margin_dots: 0,
  min_margin_dots: 0,
  max_margin_dots: 0,
  tape_width_mm: 24,
  cross_min_margin_mm: 1.84,
  media_shape: "continuous",
};

const EPSON_24_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  model: "LW-Z5000",
  modes: [EPSON_24_PROFILE],
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0, cross_min_mm: 1.84 },
  },
};

function makeQlBicolorDoc(orientation: UnifiedOrientation = "landscape"): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({
    colorMode: "bicolor_black_red",
    widthMm: orientation === "portrait" ? 62 : 100,
    heightMm: orientation === "portrait" ? 100 : 62,
    dpi: 300,
    orientation,
  });
  doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
  doc.canvas.margin_uniform = true;
  doc.canvas.margin_preset = "small";
  return doc;
}

describe("Blocker 1: unified physical printable area across families, orientations, and color modes", () => {
  it("QL-820NWB 62 mm bicolor: enforces 696-pin physical cross inset (1.536 mm) for guide, overflow check, inspector limits, page frame, align, auto-fit, and export", () => {
    const doc = makeQlBicolorDoc("landscape");
    // Exact review repro: 8 x 0.35 mm black rect at y = 1.04 mm (inside old 1 mm margin, clipped by 696 pins)
    doc.objects.push(
      createUnifiedObject("shape", doc, {
        id: "rect-clipped",
        name: "Edge Rect",
        x_mm: 10,
        y_mm: 1.04,
        width_mm: 8,
        height_mm: 0.35,
        shape_kind: "rect",
        fill_color: "#000000",
        stroke_width_mm: 0,
      }),
    );

    const safe = resolveUnifiedSafeAreaBoxMm(doc, QL820_62_CAPS, QL820_62_PROFILE);
    const expectedInset = (62 - (696 * 25.4) / 300) / 2; // 1.536 mm
    expect(safe.guide.top).toBeCloseTo(expectedInset, 3);
    expect(safe.guide.bottom).toBeCloseTo(expectedInset, 3);
    expect(safe.guide.left).toBeCloseTo(1, 3);
    expect(safe.guide.right).toBeCloseTo(1, 3);
    expect(safe.y_mm).toBeCloseTo(expectedInset, 3);
    expect(safe.height_mm).toBeCloseTo((696 * 25.4) / 300, 3);

    // Status issues MUST truthfully flag margin overflow on old document WITHOUT mutating object position
    const summary = aggregateStatusIssues({
      document: doc,
      capabilities: QL820_62_CAPS,
      profile: QL820_62_PROFILE,
    });
    expect(
      summary.items.some(
        (i) => i.code === "margin_overflow" && i.targetObjectId === "rect-clipped",
      ),
    ).toBe(true);
    expect(doc.objects[0]?.y_mm).toBe(1.04);

    // Export geometry maps y = safe.y_mm to pixel 0.0 (zero clipped dots inside dashed guide)
    const geom = computeUnifiedExportGeometry(doc, { profile: QL820_62_PROFILE });
    expect(geom.exportHeightPx).toBe(696);
    expect(geom.offsetYpx + safe.y_mm * geom.pxPerMm).toBeCloseTo(0, 3);
    expect(geom.offsetYpx + (safe.y_mm + safe.height_mm) * geom.pxPerMm).toBeCloseTo(696, 3);

    // Page frame box derived from safe.guide maps strictly inside [0, 696]
    const frameBox = resolvePageFrameBoxMm({
      widthMm: doc.canvas.width_mm,
      heightMm: doc.canvas.height_mm,
      marginsMm: safe.guide,
      insetMm: 0,
    });
    expect(frameBox?.yMm).toBeCloseTo(expectedInset, 3);
    expect(geom.offsetYpx + (frameBox?.yMm ?? 0) * geom.pxPerMm).toBeCloseTo(0, 3);

    // Page inspector constraints MUST expose 1.54 mm vertical minInput and actual margin readout
    const constraints = computePagePaperConstraints({
      doc,
      capabilities: QL820_62_CAPS,
      profile: QL820_62_PROFILE,
      unit: "mm",
    });
    expect(constraints.marginLimits).not.toBeNull();
    expect(constraints.marginLimits?.vertical.minInput).toBeCloseTo(1.54, 2);
    expect(constraints.marginLimits?.horizontal.minInput).toBe(0);
    expect(constraints.marginLimits?.locked.minInput).toBeCloseTo(1.54, 2);
    expect(constraints.actualMarginSummary).toContain("1.54");

    // Store alignObjects, auto_fit, and fitObjectToPrintAreaInStore all respect 1.536 mm safe area
    const store = createUnifiedEditorStore(doc);
    store.getState().setEditingMediaContext({
      capabilities: QL820_62_CAPS,
      profile: QL820_62_PROFILE,
    });
    expect(store.getState().alignObjects(["rect-clipped"], "top", "safe_area").ok).toBe(true);
    expect(store.getState().document.objects[0]?.y_mm).toBeCloseTo(expectedInset, 3);

    expect(
      fitObjectToPrintAreaInStore(store, "rect-clipped", {
        capabilities: QL820_62_CAPS as never,
        profile: QL820_62_PROFILE,
      }).ok,
    ).toBe(true);
    expect(store.getState().document.objects[0]?.y_mm).toBeCloseTo(1.54, 2);

    const addedText = store.getState().createAndAddObject("text", {
      content: "HH",
      font_size_mm: 10,
      auto_fit: true,
    });
    expect(addedText.ok).toBe(true);
    if (addedText.ok) {
      const effText = resolveEffectiveDocumentLayout(store.getState().document, {
        capabilities: QL820_62_CAPS,
        profile: QL820_62_PROFILE,
      }).objectsById.get(addedText.value.id)?.effectiveObject;
      expect(effText).toBeDefined();
      if (effText) {
        expect(effText.y_mm).toBeGreaterThanOrEqual(expectedInset - 0.05);
        expect(effText.y_mm + effText.height_mm).toBeLessThanOrEqual(62 - expectedInset + 0.05);
      }
    }
  });

  it("QL-820NWB 62 mm bicolor portrait: enforces 696-pin physical cross inset on left/right axes", () => {
    const doc = makeQlBicolorDoc("portrait");
    const safe = resolveUnifiedSafeAreaBoxMm(doc, QL820_62_CAPS, QL820_62_PROFILE);
    const expectedInset = (62 - (696 * 25.4) / 300) / 2;
    expect(safe.guide.left).toBeCloseTo(expectedInset, 3);
    expect(safe.guide.right).toBeCloseTo(expectedInset, 3);
    expect(safe.guide.top).toBeCloseTo(1, 3);
    expect(safe.guide.bottom).toBeCloseTo(1, 3);

    const constraints = computePagePaperConstraints({
      doc,
      capabilities: QL820_62_CAPS,
      profile: QL820_62_PROFILE,
    });
    expect(constraints.marginLimits?.horizontal.minInput).toBeCloseTo(1.54, 2);
    expect(constraints.marginLimits?.vertical.minInput).toBe(0);
  });

  it("QL2 720-pin 62 mm bicolor: uses 697-pin printable cross (1.4937 mm / minInput 1.50 mm) in both safe area and export", () => {
    const doc = makeQlBicolorDoc("landscape");
    const safe = resolveUnifiedSafeAreaBoxMm(doc, QL2_62_CAPS, QL2_62_PROFILE);
    const expectedInset = (62 - (697 * 25.4) / 300) / 2; // 1.493667 mm
    expect(safe.guide.top).toBeCloseTo(expectedInset, 3);
    expect(safe.guide.bottom).toBeCloseTo(expectedInset, 3);

    const geom = computeUnifiedExportGeometry(doc, { profile: QL2_62_PROFILE });
    expect(geom.exportHeightPx).toBe(697);
    expect(geom.offsetYpx + safe.y_mm * geom.pxPerMm).toBeCloseTo(0, 3);

    const constraints = computePagePaperConstraints({
      doc,
      capabilities: QL2_62_CAPS,
      profile: QL2_62_PROFILE,
    });
    expect(constraints.marginLimits?.vertical.minInput).toBeCloseTo(1.5, 2);
  });

  it("pristine QL 62 mm bicolor sync initializes cross margins to >= physical floor (1.54 mm / 1.50 mm)", () => {
    const blank = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    const qlRes = computeUnifiedDevicePaperSync({
      doc: blank,
      syncMode: "bicolor_black_red",
      capabilities: QL820_62_CAPS,
      profile: QL820_62_PROFILE,
      mediaWidthMm: 62,
      pristine: true,
    });
    expect(qlRes?.patch.margins_mm?.top).toBeCloseTo(1.54, 2);
    expect(qlRes?.patch.margins_mm?.bottom).toBeCloseTo(1.54, 2);
    expect(qlRes?.patch.margins_mm?.left).toBeCloseTo(1, 2);
    expect(qlRes?.patch.margins_mm?.right).toBeCloseTo(1, 2);

    const ql2Res = computeUnifiedDevicePaperSync({
      doc: blank,
      syncMode: "bicolor_black_red",
      capabilities: QL2_62_CAPS,
      profile: QL2_62_PROFILE,
      mediaWidthMm: 62,
      pristine: true,
    });
    expect(ql2Res?.patch.margins_mm?.top).toBeCloseTo(1.5, 2);
    expect(ql2Res?.patch.margins_mm?.bottom).toBeCloseTo(1.5, 2);
  });

  it("unbound 62 mm bicolor also applies 696-pin physical cross inset", () => {
    const doc = makeQlBicolorDoc("landscape");
    const safe = resolveUnifiedSafeAreaBoxMm(doc, null, null);
    expect(safe.guide.top).toBeCloseTo((62 - (696 * 25.4) / 300) / 2, 3);
    expect(safe.guide.bottom).toBeCloseTo((62 - (696 * 25.4) / 300) / 2, 3);
  });

  it("manually selected QL 62 mm bicolor option from supply catalog computes the same 696-pin printable boundary", () => {
    const doc = makeQlBicolorDoc("landscape");
    const catalog = buildUnifiedMediaCatalog({
      printer: { id: "ql1", adapter: "brother_ql", model: "QL-820NWB", media_width_mm: 29 },
      capabilities: QL820_62_CAPS,
      media: { width_mm: 29, media_type: 10 },
      supplyCatalog: FULL_CATALOG,
      colorMode: "bicolor_black_red",
      loadedProfile: null,
      doc,
    });
    const opt62 = catalog.options.find((o) => o.mediaCode === "62");
    expect(opt62).toBeDefined();
    if (!opt62) return;
    const built = buildProfileForMediaOption({
      option: opt62,
      capabilities: QL820_62_CAPS,
      baseProfile: null,
      doc,
    });
    const safe = resolveUnifiedSafeAreaBoxMm(doc, built.capabilities, built.profile);
    expect(safe.guide.top).toBeCloseTo((62 - (696 * 25.4) / 300) / 2, 3);
    expect(safe.guide.bottom).toBeCloseTo((62 - (696 * 25.4) / 300) / 2, 3);
  });

  it("all 7 printer families x 3 color modes x landscape/portrait produce exact physical printable boundaries without silent clipping", () => {
    const families: Array<{
      readonly name: string;
      readonly caps: PrintCapabilities;
      readonly profile: PrintModeProfile;
      readonly modes: readonly UnifiedColorMode[];
      readonly expectedFeedInset: (mode: UnifiedColorMode) => number;
      readonly expectedCrossInset: (mode: UnifiedColorMode) => number;
    }> = [
      {
        name: "Brother PT",
        caps: PT_24_CAPS,
        profile: PT_24_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: (m) => (m === "full_color" ? 0 : (14 * 25.4) / 360),
        expectedCrossInset: () => 0,
      },
      {
        name: "Brother QL",
        caps: QL820_62_CAPS,
        profile: QL820_62_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: (m) => (m === "monochrome" ? (35 * 25.4) / 300 : 0),
        expectedCrossInset: (m) => (m === "bicolor_black_red" ? (62 - (696 * 25.4) / 300) / 2 : 0),
      },
      {
        name: "Brother QL2",
        caps: QL2_62_CAPS,
        profile: QL2_62_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: (m) => (m === "monochrome" ? (35 * 25.4) / 300 : 0),
        expectedCrossInset: (m) => (m === "bicolor_black_red" ? (62 - (697 * 25.4) / 300) / 2 : 0),
      },
      {
        name: "Brother TD/RJ",
        caps: TDRJ_102_CAPS,
        profile: TDRJ_102_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: (m) => (m === "full_color" ? 0 : (35 * 25.4) / 300),
        expectedCrossInset: () => 0,
      },
      {
        name: "Brother FBPL",
        caps: FBPL_CAPS,
        profile: FBPL_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: () => 0,
        expectedCrossInset: () => 0,
      },
      {
        name: "Brother VC-500W",
        caps: VC_50_CAPS,
        profile: VC_50_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: () => 0,
        expectedCrossInset: () => 0,
      },
      {
        name: "Epson LabelWorks",
        caps: EPSON_24_CAPS,
        profile: EPSON_24_PROFILE,
        modes: ["monochrome", "bicolor_black_red", "full_color"],
        expectedFeedInset: () => 0,
        expectedCrossInset: () => 0,
      },
    ];

    for (const fam of families) {
      const orientations: readonly UnifiedOrientation[] = fam.profile.upright_bitmap
        ? ["landscape"]
        : ["landscape", "portrait"];
      for (const mode of fam.modes) {
        for (const orientation of orientations) {
          const isQlBicolor =
            mode === "bicolor_black_red" &&
            (fam.caps.adapter === "brother_ql" || fam.caps.adapter === "brother_ql2");
          const crossMm = isQlBicolor
            ? 62
            : fam.caps.adapter === "brother_vc500w"
              ? 50
              : fam.profile.upright_bitmap
                ? 40
                : (fam.profile.printable_height_points * 25.4) / fam.profile.head_dpi;
          const feedMm = fam.profile.upright_bitmap ? 60 : 80;
          const doc = createDefaultUnifiedDocument({
            colorMode: mode,
            widthMm: orientation === "portrait" ? crossMm : feedMm,
            heightMm: orientation === "portrait" ? feedMm : crossMm,
            dpi: fam.profile.head_dpi,
            orientation,
          });
          doc.canvas.margins_mm = { top: 0.5, right: 0.5, bottom: 0.5, left: 0.5 };

          const phys = resolveUnifiedPhysicalPrintableAreaMm(doc, fam.caps, fam.profile);
          const expFeed = fam.expectedFeedInset(mode);
          const expCross = fam.expectedCrossInset(mode);
          const ctx = `${fam.name}/${mode}/${orientation}`;

          if (orientation === "portrait") {
            expect(phys.physicalInsetMm.top, ctx).toBeCloseTo(expFeed, 3);
            expect(phys.physicalInsetMm.bottom, ctx).toBeCloseTo(expFeed, 3);
            expect(phys.physicalInsetMm.left, ctx).toBeCloseTo(expCross, 3);
            expect(phys.physicalInsetMm.right, ctx).toBeCloseTo(expCross, 3);
          } else {
            expect(phys.physicalInsetMm.left, ctx).toBeCloseTo(expFeed, 3);
            expect(phys.physicalInsetMm.right, ctx).toBeCloseTo(expFeed, 3);
            expect(phys.physicalInsetMm.top, ctx).toBeCloseTo(expCross, 3);
            expect(phys.physicalInsetMm.bottom, ctx).toBeCloseTo(expCross, 3);
          }

          const safe = resolveUnifiedSafeAreaBoxMm(doc, fam.caps, fam.profile);
          expect(safe.guide.top, ctx).toBeCloseTo(Math.max(phys.physicalInsetMm.top, 0.5), 3);
          expect(safe.guide.bottom, ctx).toBeCloseTo(Math.max(phys.physicalInsetMm.bottom, 0.5), 3);
          expect(safe.guide.left, ctx).toBeCloseTo(Math.max(phys.physicalInsetMm.left, 0.5), 3);
          expect(safe.guide.right, ctx).toBeCloseTo(Math.max(phys.physicalInsetMm.right, 0.5), 3);
        }
      }
    }
  });
});
