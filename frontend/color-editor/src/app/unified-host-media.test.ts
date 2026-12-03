import { describe, expect, it } from "vitest";
import { BUILTIN_LAYOUT_STYLES, styleMediaCompatibility } from "../features/layouts/index.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import { buildLayoutMediaContext, buildMarginContext } from "./unified-host-media.ts";

function findStyle(id: string) {
  const style = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!style) throw new Error(`missing style ${id}`);
  return style;
}

function makePrinter(overrides: Partial<PrinterSummary>): PrinterSummary {
  return {
    id: "p-ss",
    name: "Specialty Printer",
    adapter: "brother_ql2",
    enabled: true,
    status: "ready",
    ...overrides,
  };
}

function makeCaps(
  adapter: string,
  model: string,
  loadedMedia?: Record<string, unknown>,
  modes: Record<string, unknown>[] = [],
): PrinterPrintCapabilities {
  return {
    adapter,
    model,
    native: true,
    default_settings: {},
    modes,
    fields: {},
    ...(loadedMedia ? { loaded_media: loadedMedia } : {}),
  } as unknown as PrinterPrintCapabilities;
}

describe("buildLayoutMediaContext fine-grained specialty forwarding (SS-F5)", () => {
  it("preserves QL 58dia as cd_dvd with center hole and 24dia as die_cut_round", () => {
    const ql = makePrinter({ adapter: "brother_ql", model: "QL-820NWB" });
    const cdCaps = makeCaps(
      "brother_ql",
      "QL-820NWB",
      {
        kind: "die_cut",
        shape: "round",
        matched_code: "58dia",
        width_mm: 58.3,
        length_mm: 58.3,
        media_type: 0x0b,
        appearance: { kind: "die_cut_round", media_code: "58dia", width_mm: 58.3, length_mm: 58.3 },
      },
      [
        {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 618,
          min_length_dots: 618,
          max_length_dots: 618,
          media_code: "58dia",
          media_shape: "round",
          center_hole_no_print_mm: 22,
          label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        },
      ],
    );
    const cdCtx = buildLayoutMediaContext(ql, cdCaps, null);
    expect(cdCtx?.mediaKind).toBe("cd_dvd");
    expect(cdCtx?.mediaShape).toBe("round");
    expect(cdCtx?.centerHoleNoPrintMm).toBe(22);
    expect(cdCtx?.mediaCode).toBe("58dia");
    expect(styleMediaCompatibility(findStyle("cd_dvd_label"), cdCtx).compatible).toBe(true);
    expect(styleMediaCompatibility(findStyle("wristband"), cdCtx).compatible).toBe(false);

    const r24Caps = makeCaps(
      "brother_ql",
      "QL-820NWB",
      {
        kind: "die_cut",
        shape: "round",
        matched_code: "24dia",
        width_mm: 24,
        length_mm: 24,
        media_type: 0x0b,
        appearance: { kind: "die_cut_round", media_code: "24dia", width_mm: 24, length_mm: 24 },
      },
      [
        {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 236,
          min_length_dots: 236,
          max_length_dots: 236,
          media_code: "24dia",
          media_shape: "round",
          label_shape: { kind: "round" },
        },
      ],
    );
    const r24Ctx = buildLayoutMediaContext(ql, r24Caps, null);
    expect(r24Ctx?.mediaKind).toBe("die_cut_round");
    expect(r24Ctx?.mediaCode).toBe("24dia");
    expect(styleMediaCompatibility(findStyle("round_label"), r24Ctx).compatible).toBe(true);
    expect(styleMediaCompatibility(findStyle("cd_dvd_label"), r24Ctx).compatible).toBe(false);
  });

  it("preserves all QL2 specialty media kinds (wristband, price_tag, glasses, self_expiring)", () => {
    const ql2 = makePrinter({ adapter: "brother_ql2", model: "QL-2150NWB" });
    const cases = [
      {
        code: "25x254wristband",
        shape: "wristband",
        kind: "wristband",
        styleId: "wristband",
        w: 25.4,
        l: 254,
      },
      {
        code: "57x26pricetag",
        shape: "price_tag",
        kind: "price_tag",
        styleId: "price_tag",
        w: 57,
        l: 26,
      },
      {
        code: "30x18glasses",
        shape: "glasses",
        kind: "glasses",
        styleId: "glasses_tag",
        w: 30,
        l: 18,
      },
      {
        code: "47x71selfexpiring",
        shape: "self_expiring",
        kind: "self_expiring",
        styleId: "self_expiring",
        w: 47,
        l: 71,
      },
    ] as const;

    for (const c of cases) {
      // Test both with full appearance.kind and with coarse kind="die_cut" + shape only
      const mediaWithAppearance = {
        source: "brother_ql2_status",
        recognized: true,
        kind: "die_cut",
        shape: c.shape,
        matched_code: c.code,
        media_type: 0x4b,
        width_mm: c.w,
        length_mm: c.l,
        appearance: { kind: c.kind, media_code: c.code, width_mm: c.w, length_mm: c.l },
      } as unknown as PrinterMediaResponse;
      const ctx1 = buildLayoutMediaContext(
        ql2,
        makeCaps("brother_ql2", "QL-2150NWB"),
        mediaWithAppearance,
      );
      expect(ctx1?.mediaKind, `${c.code} appearance`).toBe(c.kind);
      expect(ctx1?.mediaShape, `${c.code} shape`).toBe(c.shape);
      expect(styleMediaCompatibility(findStyle(c.styleId), ctx1).compatible, c.styleId).toBe(true);

      const mediaShapeOnly = {
        source: "brother_ql2_status",
        recognized: true,
        kind: "die_cut",
        shape: c.shape,
        matched_code: c.code,
        media_type: 0x4b,
        width_mm: c.w,
        length_mm: c.l,
      } as unknown as PrinterMediaResponse;
      const ctx2 = buildLayoutMediaContext(
        ql2,
        makeCaps("brother_ql2", "QL-2150NWB"),
        mediaShapeOnly,
      );
      expect(ctx2?.mediaKind, `${c.code} shape-only`).toBe(c.kind);
      expect(
        styleMediaCompatibility(findStyle(c.styleId), ctx2).compatible,
        `${c.styleId} shape-only`,
      ).toBe(true);
    }
  });

  it("preserves Epson TR=17 folder, TR=97 die_cut_oval, and Brother 0x12 PVC tube", () => {
    const epsonZ5 = makePrinter({ adapter: "epson_labelworks", model: "LW-Z5000" });
    const folderMedia = {
      source: "epson_labelworks_status",
      recognized: true,
      media_type: 17,
      media_name: "索引标签带",
      width_mm: 24,
      appearance: { kind: "folder", width_mm: 24 },
    } as unknown as PrinterMediaResponse;
    const folderCtx = buildLayoutMediaContext(
      epsonZ5,
      makeCaps("epson_labelworks", "LW-Z5000"),
      folderMedia,
    );
    expect(folderCtx?.mediaKind).toBe("folder");
    expect(styleMediaCompatibility(findStyle("folder_index"), folderCtx).compatible).toBe(true);

    // Even when backend appearance.kind is coarse "tape", TR=17 still resolves to "folder".
    const folderCodeOnly = buildLayoutMediaContext(
      epsonZ5,
      makeCaps("epson_labelworks", "LW-Z5000"),
      {
        ...folderMedia,
        appearance: { kind: "tape", width_mm: 24 },
      } as unknown as PrinterMediaResponse,
    );
    expect(folderCodeOnly?.mediaKind).toBe("folder");

    // Epson LW-Z900 TR=97 oval: backend supplies table uses kind="die_cut" on TR=97, code must preserve "die_cut_oval".
    const epsonZ900 = makePrinter({ adapter: "epson_labelworks", model: "LW-Z900" });
    const ovalCtx = buildLayoutMediaContext(
      epsonZ900,
      makeCaps("epson_labelworks", "LW-Z900", undefined, [
        {
          id: "standard",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: 354,
          min_length_dots: 538,
          max_length_dots: 538,
          media_shape: "oval",
          label_shape: { kind: "oval" },
        },
      ]),
      {
        source: "epson_labelworks_status",
        recognized: true,
        media_type: 97,
        media_name: "椭圆模切标签",
        width_mm: 36,
        appearance: { kind: "die_cut", width_mm: 36 },
      } as unknown as PrinterMediaResponse,
    );
    expect(ovalCtx?.mediaKind).toBe("die_cut_oval");
    expect(ovalCtx?.mediaShape).toBe("oval");
    expect(styleMediaCompatibility(findStyle("oval_label"), ovalCtx).compatible).toBe(true);

    // Brother PT 0x12 PVC tube
    const pt = makePrinter({ adapter: "brother_raster", model: "PT-E850TKW" });
    const pvcCtx = buildLayoutMediaContext(pt, makeCaps("brother_raster", "PT-E850TKW"), {
      source: "brother_status",
      recognized: true,
      media_type: 0x12,
      media_name: "PVC 套管",
      width_mm: 6,
    } as unknown as PrinterMediaResponse);
    expect(pvcCtx?.mediaKind).toBe("tube");
    expect(styleMediaCompatibility(findStyle("pvc_tube"), pvcCtx).compatible).toBe(true);
  });

  it("attaches resolved deviceLabelShape via unified-label-shape on buildMarginContext", () => {
    const ql2 = makePrinter({ adapter: "brother_ql2", model: "QL-2150NWB" });
    const caps = makeCaps(
      "brother_ql2",
      "QL-2150NWB",
      {
        kind: "die_cut",
        shape: "wristband",
        matched_code: "25x254wristband",
        width_mm: 25.4,
        length_mm: 254,
      },
      [
        {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 253,
          min_length_dots: 1630,
          max_length_dots: 1630,
          media_code: "25x254wristband",
          media_shape: "wristband",
          label_shape: { kind: "wristband", tails: { leading_mm: 80.01, trailing_mm: 35.98 } },
        },
      ],
    );
    const marginCtx = buildMarginContext(ql2, caps, null) as Record<string, unknown> | null;
    expect(marginCtx?.deviceLabelShape).toEqual({
      kind: "wristband",
      tails: { leading_mm: 80.01, trailing_mm: 35.98 },
    });
  });

  it("delegates Epson TR=151 shape refinement and QL 0x0c die-cut to shared media-kind classifier", () => {
    const epson = makePrinter({ adapter: "epson_labelworks", model: "LW-Z5000" });
    const epsonCaps = makeCaps("epson_labelworks", "LW-Z5000");

    expect(
      buildLayoutMediaContext(epson, epsonCaps, {
        source: "epson_labelworks_status",
        recognized: true,
        media_type: 151,
        shape: "self_laminating",
        width_mm: 24,
      } as unknown as PrinterMediaResponse)?.mediaKind,
    ).toBe("self_laminating");
    expect(
      buildLayoutMediaContext(epson, epsonCaps, {
        source: "epson_labelworks_status",
        recognized: true,
        media_type: 151,
        shape: "tube",
        width_mm: 12,
      } as unknown as PrinterMediaResponse)?.mediaKind,
    ).toBe("tube");
    expect(
      buildLayoutMediaContext(epson, epsonCaps, {
        source: "epson_labelworks_status",
        recognized: true,
        media_type: 151,
        width_mm: 24,
      } as unknown as PrinterMediaResponse)?.mediaKind,
    ).toBe("die_cut");

    const ql = makePrinter({ adapter: "brother_ql", model: "QL-820NWB" });
    expect(
      buildLayoutMediaContext(ql, makeCaps("brother_ql", "QL-820NWB"), {
        source: "brother_ql_status",
        recognized: true,
        media_type: 0x0c,
        width_mm: 29,
        length_mm: 90,
      } as unknown as PrinterMediaResponse)?.mediaKind,
    ).toBe("die_cut");
  });
});
