import { describe, expect, it } from "vitest";
import { classifyMediaKind } from "../../assets/unified-templates/index.ts";
import { LABEL_SHAPE_KINDS, type LabelShapeKind } from "../../model/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import { BUILTIN_LAYOUT_STYLES, resolveAvailableLayoutCategories } from "./layout-catalog.ts";
import {
  extractMediaContext,
  isStyleSupportedByDevice,
  preferredSpecialtyStyleIds,
  prioritizeStylesForLoadedMedia,
  refineLayoutMediaContext,
  resolveLayoutDeviceMedia,
  styleMediaCompatibility,
} from "./layout-media-compat.ts";

function styleById(id: string) {
  const found = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!found) throw new Error(`missing style ${id}`);
  return found;
}

describe("layout-media-compat: unified backend supply classification (F8-1 / R-09)", () => {
  it("enables self_laminating and cable_wrap for Epson big-roll TR=151 self-laminating", () => {
    const ctx = extractMediaContext({
      printer: { adapter: "epson_labelworks" },
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: {
          media_type: 151,
          width_mm: 50,
          is_big_roll: true,
          appearance: { kind: "die_cut", width_mm: 50 },
        },
      },
      profile: {
        media_shape: "self_laminating",
        label_shape: {
          kind: "self_laminating",
          laminate_zone: {
            region: { cross_start_mm: 10.7, cross_end_mm: 38.1 },
            outside_printable: true,
          },
        },
      },
    } as unknown as MarginContextLike);

    expect(ctx?.mediaKind).toBe("self_laminating");
    expect(styleMediaCompatibility(styleById("self_laminating"), ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("cable_wrap"), ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("general"), ctx).compatible).toBe(true);
    expect(preferredSpecialtyStyleIds(ctx)).toEqual(["self_laminating"]);
    const sorted = prioritizeStylesForLoadedMedia(BUILTIN_LAYOUT_STYLES, ctx);
    expect(sorted[0]?.id).toBe("self_laminating");
  });

  it("enables heat_shrink and pvc_tube for Epson big-roll TR=151 tube", () => {
    const ctx = extractMediaContext({
      printer: { adapter: "epson_labelworks" },
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: {
          media_type: 151,
          width_mm: 50,
          is_big_roll: true,
          appearance: { kind: "die_cut", width_mm: 50 },
        },
      },
      profile: {
        media_shape: "tube",
        label_shape: { kind: "tube" },
      },
    } as unknown as MarginContextLike);

    expect(ctx?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(styleById("heat_shrink"), ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("pvc_tube"), ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("general"), ctx).compatible).toBe(true);
    expect(preferredSpecialtyStyleIds(ctx)).toEqual(["heat_shrink", "pvc_tube"]);
  });

  it("normalizes Brother pvc_tube kind to tube in both extractMediaContext and refineLayoutMediaContext", () => {
    // 1. Extracted directly from backend appearance.kind="pvc_tube" (even without shape/code)
    const fromAppearance = extractMediaContext({
      printer: { adapter: "brother_raster" },
      capabilities: {
        adapter: "brother_raster",
        loaded_media: {
          width_mm: 3.5,
          appearance: { kind: "pvc_tube", width_mm: 3.5 },
        },
      },
    } as unknown as MarginContextLike);
    expect(fromAppearance?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(styleById("pvc_tube"), fromAppearance).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("heat_shrink"), fromAppearance).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("general"), fromAppearance).compatible).toBe(true);

    // 2. Refined when caller passes raw mediaKind="pvc_tube" without marginContext
    const refined = refineLayoutMediaContext(
      {
        adapter: "brother_raster",
        widthMm: 3.5,
        lengthMm: null,
        mediaKind: "pvc_tube",
        mediaType: 0x12,
      },
      null,
    );
    expect(refined?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(styleById("pvc_tube"), refined).compatible).toBe(true);
    expect(styleMediaCompatibility(styleById("general"), refined).compatible).toBe(true);
    expect(preferredSpecialtyStyleIds(refined)).toEqual(["pvc_tube", "heat_shrink"]);
  });

  it("prefers device profile shape/kind over status code fallback for every backend combination", () => {
    // Device profile says tube even if status code is Epson 151 (big roll)
    const refinedBigRoll = refineLayoutMediaContext(
      {
        adapter: "epson_labelworks",
        widthMm: 50,
        lengthMm: 25.4,
        mediaKind: "die_cut",
        mediaType: 151,
      },
      {
        profile: {
          label_shape: { kind: "self_laminating" },
          media_shape: "self_laminating",
        },
      } as unknown as MarginContextLike,
    );
    expect(refinedBigRoll?.mediaKind).toBe("self_laminating");
    expect(refinedBigRoll?.mediaShape).toBe("self_laminating");

    // Device profile says fabric on continuous tape (not overwritten by media_shape="continuous")
    const fabric = extractMediaContext({
      capabilities: {
        adapter: "brother_raster",
        loaded_media: { width_mm: 18, media_type: 0x04, appearance: { kind: "fabric" } },
      },
      profile: { media_shape: "continuous" },
    } as unknown as MarginContextLike);
    expect(fabric?.mediaKind).toBe("fabric");

    // Explicit no_media / unspecified / unknown without width returns null
    const noMedia = extractMediaContext({
      capabilities: {
        adapter: "brother_vc500w",
        loaded_media: { kind: "no_media" },
      },
    } as unknown as MarginContextLike);
    expect(noMedia).toBeNull();
  });

  it("matches classifyMediaKind across every backend supply kind and every LabelShapeKind", () => {
    const supplyKinds = [
      "tape",
      "continuous",
      "fabric",
      "flexible",
      "ribbon",
      "self_laminating",
      "tube",
      "pvc_tube",
      "flag",
      "folder",
      "die_cut",
      "die_cut_round",
      "die_cut_oval",
      "cd_dvd",
      "wristband",
      "price_tag",
      "glasses",
      "self_expiring",
    ] as const;

    for (const rawKind of supplyKinds) {
      const expected = classifyMediaKind({ rawKind });
      const extracted = extractMediaContext({
        capabilities: { loaded_media: { appearance: { kind: rawKind }, width_mm: 24 } },
      } as unknown as MarginContextLike);
      expect(extracted?.mediaKind, `rawKind=${rawKind}`).toBe(expected);
      expect(
        styleMediaCompatibility(styleById("general"), extracted).compatible,
        `general compat for ${rawKind}`,
      ).toBe(true);
    }

    for (const shape of [...LABEL_SHAPE_KINDS, "rectangle"] as readonly (
      | LabelShapeKind
      | "rectangle"
    )[]) {
      const expected = classifyMediaKind({ shape, rawKind: "die_cut" });
      const extracted = extractMediaContext({
        capabilities: { loaded_media: { kind: "die_cut", width_mm: 36 } },
        profile: {
          media_shape: shape,
          ...(shape !== "rectangle" ? { label_shape: { kind: shape } } : {}),
        },
      } as unknown as MarginContextLike);
      expect(extracted?.mediaKind, `shape=${shape}`).toBe(expected);
    }
  });
});

describe("layout-media-compat: device capability filtering & quick menu categories (B-2)", () => {
  it("returns null device info and undefined categories when unbound or generic IPP", () => {
    expect(resolveLayoutDeviceMedia({})).toBeNull();
    expect(resolveLayoutDeviceMedia({ adapter: "ipp" })).toBeNull();
    expect(resolveAvailableLayoutCategories({})).toBeUndefined();
    expect(resolveAvailableLayoutCategories({ adapter: "ipp" })).toBeUndefined();
  });

  it("excludes impossible styles per device model across QL, VC-500W, FBPL, PT, and Epson", () => {
    const qlInfo = resolveLayoutDeviceMedia({
      adapter: "brother_ql",
      capabilities: {
        adapter: "brother_ql",
        fields: {
          media_code: {
            values: [
              { code: "62", kind: "continuous", shape: "continuous", width_mm: 62 },
              { code: "24dia", kind: "die_cut", shape: "round", width_mm: 24 },
              {
                code: "58dia",
                kind: "die_cut",
                shape: "round",
                width_mm: 58.3,
                center_hole_no_print_mm: 22,
              },
            ],
          },
        },
      },
    });
    expect(isStyleSupportedByDevice(styleById("heat_shrink"), qlInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("pvc_tube"), qlInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("diecut_flag"), qlInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("wristband"), qlInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("round_label"), qlInfo)).toBe(true);
    expect(isStyleSupportedByDevice(styleById("cd_dvd_label"), qlInfo)).toBe(true);

    const vcInfo = resolveLayoutDeviceMedia({ adapter: "brother_vc500w" });
    expect(isStyleSupportedByDevice(styleById("heat_shrink"), vcInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("die_cut"), vcInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("round_label"), vcInfo)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("cable_wrap"), vcInfo)).toBe(true);

    const ptNoPvc = resolveLayoutDeviceMedia({
      adapter: "brother_raster",
      capabilities: {
        adapter: "brother_raster",
        fields: {
          expected_media_type: {
            values: [
              { value: 1, label: "覆膜带" },
              { value: 0x11, label: "热缩管 2:1" },
            ],
          },
        },
      },
    });
    expect(isStyleSupportedByDevice(styleById("heat_shrink"), ptNoPvc)).toBe(true);
    expect(isStyleSupportedByDevice(styleById("pvc_tube"), ptNoPvc)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("diecut_flag"), ptNoPvc)).toBe(false);
    expect(isStyleSupportedByDevice(styleById("round_label"), ptNoPvc)).toBe(false);

    // FBPL gap vs continuous quick menu categories
    const fbplCaps = {
      adapter: "brother_fbpl",
      fields: {
        media_sense: { values: ["continuous", "gap", "black_mark"] },
        label_width_mm: { max: 104 },
      },
    };
    const fbplGapCats = resolveAvailableLayoutCategories({
      adapter: "brother_fbpl",
      marginContext: { capabilities: fbplCaps } as unknown as MarginContextLike,
      mediaContext: {
        adapter: "brother_fbpl",
        widthMm: 100,
        lengthMm: 60,
        mediaKind: "die_cut",
        mediaShape: "rectangular",
        mediaType: null,
      },
    });
    expect(fbplGapCats).toEqual(["all"]);

    const fbplContCats = resolveAvailableLayoutCategories({
      adapter: "brother_fbpl",
      marginContext: { capabilities: fbplCaps } as unknown as MarginContextLike,
      mediaContext: {
        adapter: "brother_fbpl",
        widthMm: 100,
        lengthMm: null,
        mediaKind: "tape",
        mediaShape: "continuous",
        mediaType: null,
      },
    });
    expect(fbplContCats).toContain("cable_wrap");
    expect(fbplContCats).not.toContain("heat_shrink");
  });
});
