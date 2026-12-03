import { describe, expect, it } from "vitest";
import { listUnifiedTemplates } from "../../assets/unified-catalog.ts";
import { extractTemplateMediaContext } from "./library-media.ts";

describe("library-media: backend supply kinds & shapes consistency (F8-1 / R-09)", () => {
  it("classifies Epson big-roll TR=151 self-laminating and tube from profile label_shape and reveals matching templates", () => {
    // Epson LW-Z5000 TR=151 BTK=102: appearance.kind="die_cut", profile.label_shape.kind="self_laminating"
    const bigRollSelfLam = extractTemplateMediaContext({
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: {
          media_type: 151,
          width_mm: 50,
          is_big_roll: true,
          appearance: { kind: "die_cut", width_mm: 50 },
        },
      },
      activeProfile: {
        media_shape: "self_laminating",
        label_shape: {
          kind: "self_laminating",
          laminate_zone: {
            region: { cross_start_mm: 10.7, cross_end_mm: 38.1 },
            outside_printable: true,
          },
        },
      },
    });
    expect(bigRollSelfLam).toEqual({
      loadedMediaKind: "self_laminating",
      loadedMediaShape: "self_laminating",
      hasCenterHole: false,
    });
    const selfLamTemplates = listUnifiedTemplates({
      loadedMediaKind: bigRollSelfLam.loadedMediaKind,
      loadedMediaShape: bigRollSelfLam.loadedMediaShape,
      hasCenterHole: bigRollSelfLam.hasCenterHole,
    });
    expect(selfLamTemplates[0]?.id).toBe("cable-selflam-24");

    // Even when only profile.label_shape is populated (without media_shape), device shape wins over TR=151
    const bigRollTube = extractTemplateMediaContext({
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: {
          media_type: 151,
          width_mm: 50,
          is_big_roll: true,
          appearance: { kind: "die_cut", width_mm: 50 },
        },
      },
      activeProfile: {
        label_shape: { kind: "tube" },
      },
    });
    expect(bigRollTube).toEqual({
      loadedMediaKind: "tube",
      loadedMediaShape: "tube",
      hasCenterHole: false,
    });
    const tubeTemplates = listUnifiedTemplates({
      loadedMediaKind: bigRollTube.loadedMediaKind,
      loadedMediaShape: bigRollTube.loadedMediaShape,
      hasCenterHole: bigRollTube.hasCenterHole,
    });
    expect(tubeTemplates.some((tpl) => tpl.id === "cable-hse-tube-12")).toBe(true);
    expect(tubeTemplates.some((tpl) => tpl.id === "cable-pvc-tube-12")).toBe(true);
  });

  it("normalizes Brother pvc_tube kind to tube and reveals tube templates", () => {
    // Only appearance.kind = "pvc_tube" (without shape or media_type)
    const pvcOnlyKind = extractTemplateMediaContext({
      capabilities: {
        adapter: "brother_raster",
        loaded_media: {
          width_mm: 3.5,
          appearance: { kind: "pvc_tube", width_mm: 3.5 },
        },
      },
    });
    expect(pvcOnlyKind).toEqual({
      loadedMediaKind: "tube",
      loadedMediaShape: null,
      hasCenterHole: false,
    });
    const templates = listUnifiedTemplates({
      loadedMediaKind: pvcOnlyKind.loadedMediaKind,
      loadedMediaShape: pvcOnlyKind.loadedMediaShape,
      hasCenterHole: pvcOnlyKind.hasCenterHole,
    });
    expect(templates.some((tpl) => tpl.id === "cable-pvc-tube-12")).toBe(true);
    expect(templates.some((tpl) => tpl.id === "cable-hse-tube-12")).toBe(true);

    // Direct loader filter with raw backend kind/shape
    expect(
      listUnifiedTemplates({ loadedMediaKind: "pvc_tube" }).some(
        (tpl) => tpl.id === "cable-pvc-tube-12",
      ),
    ).toBe(true);
    expect(
      listUnifiedTemplates({
        loadedMediaKind: "die_cut",
        loadedMediaShape: "self_laminating",
      }).some((tpl) => tpl.id === "cable-selflam-24"),
    ).toBe(true);
    expect(
      listUnifiedTemplates({
        loadedMediaKind: "die_cut",
        loadedMediaShape: "tube",
      }).some((tpl) => tpl.id === "cable-hse-tube-12"),
    ).toBe(true);
  });

  it("extracts center hole from profile.label_shape.center_hole and 58dia media_code", () => {
    const byShapeHole = extractTemplateMediaContext({
      capabilities: {
        adapter: "brother_ql",
        loaded_media: { kind: "die_cut", shape: "round", media_type: 0x0b },
      },
      activeProfile: {
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      },
    });
    expect(byShapeHole).toEqual({
      loadedMediaKind: "cd_dvd",
      loadedMediaShape: "round",
      hasCenterHole: true,
    });

    const byCode = extractTemplateMediaContext({
      capabilities: {
        adapter: "brother_ql",
        loaded_media: { kind: "die_cut", shape: "round", matched_code: "58dia" },
      },
    });
    expect(byCode).toEqual({
      loadedMediaKind: "cd_dvd",
      loadedMediaShape: "round",
      hasCenterHole: true,
    });
  });

  it("covers every backend supply kind and LabelShapeKind consistently", () => {
    const cases: readonly {
      readonly label: string;
      readonly source: Parameters<typeof extractTemplateMediaContext>[0];
      readonly expectedKind: string | null;
      readonly expectedHasHole?: boolean;
    }[] = [
      {
        label: "kind=tape",
        source: { capabilities: { adapter: "brother_raster", loaded_media: { kind: "tape" } } },
        expectedKind: "tape",
      },
      {
        label: "kind=continuous",
        source: {
          capabilities: { adapter: "brother_vc500w", loaded_media: { kind: "continuous" } },
        },
        expectedKind: "tape",
      },
      {
        label: "kind=fabric with continuous shape",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x04, appearance: { kind: "fabric" } },
          },
          activeProfile: { media_shape: "continuous" },
        },
        expectedKind: "fabric",
      },
      {
        label: "kind=flexible with continuous shape",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x14, appearance: { kind: "flexible" } },
          },
          activeProfile: { media_shape: "continuous" },
        },
        expectedKind: "flexible",
      },
      {
        label: "kind=ribbon with continuous shape",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x15, appearance: { kind: "ribbon" } },
          },
          activeProfile: { media_shape: "continuous" },
        },
        expectedKind: "ribbon",
      },
      {
        label: "kind=pvc_tube",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x12, appearance: { kind: "pvc_tube" } },
          },
          activeProfile: { media_shape: "tube", label_shape: { kind: "tube" } },
        },
        expectedKind: "tube",
      },
      {
        label: "kind=tube",
        source: {
          capabilities: {
            adapter: "epson_labelworks",
            loaded_media: { media_type: 116, appearance: { kind: "tube" } },
          },
          activeProfile: { media_shape: "tube", label_shape: { kind: "tube" } },
        },
        expectedKind: "tube",
      },
      {
        label: "kind=self_laminating",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x16, appearance: { kind: "self_laminating" } },
          },
          activeProfile: {
            media_shape: "self_laminating",
            label_shape: { kind: "self_laminating" },
          },
        },
        expectedKind: "self_laminating",
      },
      {
        label: "kind=flag",
        source: {
          capabilities: {
            adapter: "brother_raster",
            loaded_media: { media_type: 0x13, appearance: { kind: "flag" } },
          },
          activeProfile: { media_shape: "flag", label_shape: { kind: "flag" } },
        },
        expectedKind: "flag",
      },
      {
        label: "kind=folder",
        source: {
          capabilities: {
            adapter: "epson_labelworks",
            loaded_media: { media_type: 17, appearance: { kind: "folder" } },
          },
          activeProfile: { media_shape: "folder", label_shape: { kind: "folder" } },
        },
        expectedKind: "folder",
      },
      {
        label: "shape=rectangular",
        source: {
          capabilities: { adapter: "brother_ql", loaded_media: { kind: "die_cut" } },
          activeProfile: { media_shape: "rectangular" },
        },
        expectedKind: "die_cut",
      },
      {
        label: "shape=rectangle legacy alias",
        source: { activeProfile: { media_shape: "rectangle" } },
        expectedKind: "die_cut",
      },
      {
        label: "shape=rounded_rectangle",
        source: { activeProfile: { label_shape: { kind: "rounded_rectangle" } } },
        expectedKind: "die_cut",
      },
      {
        label: "shape=round without hole",
        source: {
          capabilities: {
            adapter: "brother_ql",
            loaded_media: { kind: "die_cut", shape: "round" },
          },
          activeProfile: { label_shape: { kind: "round" } },
        },
        expectedKind: "die_cut_round",
      },
      {
        label: "shape=round with center_hole",
        source: {
          capabilities: {
            adapter: "brother_ql",
            loaded_media: { kind: "die_cut", shape: "round" },
          },
          activeProfile: { label_shape: { kind: "round", center_hole: { diameter_mm: 22 } } },
        },
        expectedKind: "cd_dvd",
        expectedHasHole: true,
      },
      {
        label: "shape=oval (Epson TR=97 appearance die_cut)",
        source: {
          capabilities: {
            adapter: "epson_labelworks",
            loaded_media: { media_type: 97, appearance: { kind: "die_cut" } },
          },
          activeProfile: { media_shape: "oval", label_shape: { kind: "oval" } },
        },
        expectedKind: "die_cut_oval",
      },
      {
        label: "shape=wristband",
        source: {
          capabilities: {
            adapter: "brother_ql2",
            loaded_media: { kind: "die_cut", shape: "wristband" },
          },
          activeProfile: { label_shape: { kind: "wristband" } },
        },
        expectedKind: "wristband",
      },
      {
        label: "shape=price_tag",
        source: {
          capabilities: {
            adapter: "brother_ql2",
            loaded_media: { kind: "die_cut", shape: "price_tag" },
          },
          activeProfile: { label_shape: { kind: "price_tag" } },
        },
        expectedKind: "price_tag",
      },
      {
        label: "shape=glasses",
        source: {
          capabilities: {
            adapter: "brother_ql2",
            loaded_media: { kind: "die_cut", shape: "glasses" },
          },
          activeProfile: { label_shape: { kind: "glasses" } },
        },
        expectedKind: "glasses",
      },
      {
        label: "shape=self_expiring",
        source: {
          capabilities: {
            adapter: "brother_ql2",
            loaded_media: { kind: "die_cut", shape: "self_expiring" },
          },
          activeProfile: { label_shape: { kind: "self_expiring" } },
        },
        expectedKind: "self_expiring",
      },
      {
        label: "shape=hang_tag",
        source: { activeProfile: { label_shape: { kind: "hang_tag" } } },
        expectedKind: "die_cut",
      },
      {
        label: "shape=notched",
        source: { activeProfile: { label_shape: { kind: "notched" } } },
        expectedKind: "die_cut",
      },
      {
        label: "kind=no_media",
        source: { capabilities: { adapter: "brother_vc500w", loaded_media: { kind: "no_media" } } },
        expectedKind: null,
      },
      {
        label: "kind=unspecified",
        source: {
          capabilities: { adapter: "brother_tdrj", loaded_media: { kind: "unspecified" } },
        },
        expectedKind: null,
      },
      {
        label: "kind=unknown",
        source: { capabilities: { adapter: "brother_tdrj", loaded_media: { kind: "unknown" } } },
        expectedKind: null,
      },
    ];

    for (const c of cases) {
      const actual = extractTemplateMediaContext(c.source);
      expect(actual.loadedMediaKind, c.label).toBe(c.expectedKind);
      if (c.expectedHasHole !== undefined) {
        expect(actual.hasCenterHole, `${c.label} hasCenterHole`).toBe(c.expectedHasHole);
      }
    }
  });
});
