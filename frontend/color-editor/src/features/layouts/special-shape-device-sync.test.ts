import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  doesBoxCrossSegmentMm,
  doesBoxIntersectCircleMm,
  doesBoxIntersectRectMm,
  getRotatedObjectCornersMm,
  isPointInsideResolvedOutline,
  type LabelShape,
  resolveLabelShapeCanvasGeometry,
  sampleRotatedEllipsePerimeterMm,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import { computeUnifiedDevicePaperSync } from "../../store/index.ts";
import { BUILTIN_LAYOUT_STYLES } from "./layout-catalog.ts";
import { generateUnifiedLayoutDocument } from "./layout-engine.ts";

function styleById(id: string) {
  const found = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
  if (!found) throw new Error(`missing style ${id}`);
  return found;
}

function makeBaseDoc(): UnifiedDocument {
  // Deliberately different dimensions & DPI (60x24 @ 360 dpi) to prove wizard adopts device profile.
  return createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 60,
    heightMm: 24,
    dpi: 360,
  });
}

function makeDeviceContext(params: {
  readonly adapter: string;
  readonly model: string;
  readonly profile: PrintModeProfile;
  readonly loadedMedia: Record<string, unknown>;
  readonly fields?: Record<string, unknown>;
}): {
  readonly capabilities: PrintCapabilities;
  readonly profile: PrintModeProfile;
  readonly marginContext: MarginContextLike;
} {
  const capabilities = {
    adapter: params.adapter,
    model: params.model,
    native: true,
    loaded_media: params.loadedMedia,
    fields: params.fields ?? {
      margin_mm: {
        supported: params.adapter !== "epson_labelworks",
        adjustable: params.profile.min_margin_dots !== params.profile.max_margin_dots,
      },
    },
    default_settings: {},
  } as unknown as PrintCapabilities;
  const labelShape =
    (params.profile as unknown as { label_shape?: LabelShape }).label_shape ?? null;
  const marginContext = {
    adapter: params.adapter,
    capabilities,
    profile: params.profile,
    loadedMedia: params.loadedMedia,
    deviceLabelShape: labelShape,
  } as unknown as MarginContextLike;
  return { capabilities, profile: params.profile, marginContext };
}

function assertContentClearOfShape(doc: UnifiedDocument): void {
  const shape = doc.canvas.label_shape;
  expect(shape).toBeDefined();
  if (!shape) return;
  const geom = resolveLabelShapeCanvasGeometry(shape, {
    widthMm: doc.canvas.width_mm,
    heightMm: doc.canvas.height_mm,
    orientation: doc.canvas.orientation,
  });
  for (const obj of doc.objects) {
    const isHollowEllipse =
      obj.type === "shape" &&
      obj.shape_kind === "ellipse" &&
      (obj.fill_pattern === "none" ||
        obj.fill_color === "none" ||
        obj.fill_color === "transparent");
    const box = {
      x_mm: obj.x_mm,
      y_mm: obj.y_mm,
      width_mm: obj.width_mm,
      height_mm: obj.height_mm,
      rotation_deg: obj.rotation_deg,
    };
    if (
      geom.outline.kind !== "rect" &&
      !(geom.outline.kind === "rounded_rect" && !geom.outline.explicitCornerRadius)
    ) {
      const pts =
        obj.type === "shape" && obj.shape_kind === "ellipse"
          ? sampleRotatedEllipsePerimeterMm(box, 24)
          : getRotatedObjectCornersMm(box);
      const insideOutline = pts.every((pt) => isPointInsideResolvedOutline(pt, geom.outline, 0.01));
      expect(
        insideOutline,
        `${doc.canvas.type_id} obj ${obj.name} (${obj.type}) overflows shape outline`,
      ).toBe(true);
    }
    if (isHollowEllipse) continue;
    if (geom.centerHole) {
      expect(
        doesBoxIntersectCircleMm(box, geom.centerHole, 0.02),
        `${doc.canvas.type_id} obj ${obj.name} intersects centerHole`,
      ).toBe(false);
    }
    for (const kz of geom.keepoutZones) {
      if (kz.geometry.kind === "rect") {
        expect(
          doesBoxIntersectRectMm(box, kz.geometry, 0.02),
          `${doc.canvas.type_id} obj ${obj.name} intersects keepout ${kz.kind}`,
        ).toBe(false);
      } else {
        expect(
          doesBoxIntersectCircleMm(box, kz.geometry, 0.02),
          `${doc.canvas.type_id} obj ${obj.name} intersects circle keepout ${kz.kind}`,
        ).toBe(false);
      }
    }
    for (const fold of geom.folds) {
      expect(
        doesBoxCrossSegmentMm(box, fold, 0.05),
        `${doc.canvas.type_id} obj ${obj.name} crosses fold`,
      ).toBe(false);
    }
    if (geom.laminateZone && !geom.laminateZone.outsidePrintable) {
      expect(
        doesBoxIntersectRectMm(box, geom.laminateZone.rect, 0.02),
        `${doc.canvas.type_id} obj ${obj.name} enters laminate zone`,
      ).toBe(false);
    }
  }
}

describe("SS-F5 device-first geometry and paper-sync parity", () => {
  it("matches computeUnifiedDevicePaperSync exactly for every matched specialty backend profile", () => {
    const cases: readonly {
      readonly name: string;
      readonly styleId: string;
      readonly adapter: string;
      readonly model: string;
      readonly loadedMedia: Record<string, unknown>;
      readonly profile: PrintModeProfile;
    }[] = [
      {
        name: "QL-820NWB 58dia CD/DVD",
        styleId: "cd_dvd_label",
        adapter: "brother_ql",
        model: "QL-820NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "round",
          matched_code: "58dia",
          width_mm: 58.3,
          length_mm: 58.3,
          media_type: 0x0b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 618,
          min_length_dots: 618,
          max_length_dots: 618,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 58.3,
          cross_min_margin_mm: 2.9633333333333334,
          label_width_mm: 58.3,
          label_length_mm: 58.3,
          media_code: "58dia",
          media_shape: "round",
          center_hole_no_print_mm: 22,
          label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        } as unknown as PrintModeProfile,
      },
      {
        name: "QL-2150NWB 12dia round",
        styleId: "round_label",
        adapter: "brother_ql2",
        model: "QL-2150NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "round",
          matched_code: "12dia",
          width_mm: 12,
          length_mm: 12,
          media_type: 0x4b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 95,
          min_length_dots: 95,
          max_length_dots: 95,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 12,
          cross_min_margin_mm: 1.9473333333333331,
          label_width_mm: 12,
          label_length_mm: 12,
          media_code: "12dia",
          media_shape: "round",
          label_shape: { kind: "round" },
        } as unknown as PrintModeProfile,
      },
      {
        name: "QL-4150NWB 1280-pin 25x254wristband",
        styleId: "wristband",
        adapter: "brother_ql2",
        model: "QL-4150NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "wristband",
          matched_code: "25x254wristband",
          width_mm: 25.4,
          length_mm: 254,
          media_type: 0x4b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 265,
          min_length_dots: 1630,
          max_length_dots: 1630,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 25.4,
          cross_min_margin_mm: 1.524,
          label_width_mm: 25.4,
          label_length_mm: 254,
          media_code: "25x254wristband",
          media_shape: "wristband",
          label_shape: { kind: "wristband", tails: { leading_mm: 80.01, trailing_mm: 35.98 } },
        } as unknown as PrintModeProfile,
      },
      {
        name: "QL-4150NWB 1280-pin 57x26pricetag",
        styleId: "price_tag",
        adapter: "brother_ql2",
        model: "QL-4150NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "price_tag",
          matched_code: "57x26pricetag",
          width_mm: 57,
          length_mm: 26,
          media_type: 0x4b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 638,
          min_length_dots: 238,
          max_length_dots: 238,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 57,
          cross_min_margin_mm: 1.4393333333333331,
          label_width_mm: 57,
          label_length_mm: 26,
          media_code: "57x26pricetag",
          media_shape: "price_tag",
          label_shape: {
            kind: "price_tag",
            corner_radius_mm: 2.2,
            folds: [
              {
                position_axis: "feed",
                position_ratio: 0.5,
                style: "fold",
                invert_back_panel: true,
              },
            ],
            keepout_zones: [
              {
                kind: "cutout",
                enforcement: "warn",
                rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_end_mm: 19.06 },
              },
              {
                kind: "cutout",
                enforcement: "warn",
                rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_start_mm: 35.06 },
              },
            ],
          },
        } as unknown as PrintModeProfile,
      },
      {
        name: "QL-2150NWB 30x18glasses",
        styleId: "glasses_tag",
        adapter: "brother_ql2",
        model: "QL-2150NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "glasses",
          matched_code: "30x18glasses",
          width_mm: 30,
          length_mm: 18,
          media_type: 0x4b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 319,
          min_length_dots: 143,
          max_length_dots: 143,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 30,
          cross_min_margin_mm: 1.524,
          label_width_mm: 30,
          label_length_mm: 18,
          media_code: "30x18glasses",
          media_shape: "glasses",
          label_shape: {
            kind: "glasses",
            corner_radius_mm: 1.2,
            folds: [
              {
                position_axis: "feed",
                position_ratio: 0.5,
                style: "fold",
                invert_back_panel: true,
              },
            ],
          },
        } as unknown as PrintModeProfile,
      },
      {
        name: "QL-4150NWB 1280-pin 47x71selfexpiring",
        styleId: "self_expiring",
        adapter: "brother_ql2",
        model: "QL-4150NWB",
        loadedMedia: {
          kind: "die_cut",
          shape: "self_expiring",
          matched_code: "47x71selfexpiring",
          width_mm: 47,
          length_mm: 71,
          media_type: 0x4b,
        },
        profile: {
          id: "standard",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 519,
          min_length_dots: 769,
          max_length_dots: 769,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 47,
          cross_min_margin_mm: 1.524,
          label_width_mm: 47,
          label_length_mm: 71,
          media_code: "47x71selfexpiring",
          media_shape: "self_expiring",
          label_shape: { kind: "self_expiring" },
        } as unknown as PrintModeProfile,
      },
      {
        name: "LW-Z900 TR=96 round",
        styleId: "round_label",
        adapter: "epson_labelworks",
        model: "LW-Z900",
        loadedMedia: { kind: "die_cut_round", shape: "round", width_mm: 36, media_type: 96 },
        profile: {
          id: "standard",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: 354,
          min_length_dots: 354,
          max_length_dots: 354,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 36,
          cross_min_margin_mm: (25.4 - (354 * 25.4) / 360) / 2,
          length_offset_mm: (25.4 - (354 * 25.4) / 360) / 2,
          label_width_mm: 25.4,
          label_length_mm: 25.4,
          media_shape: "round",
          label_shape: { kind: "round" },
        } as unknown as PrintModeProfile,
      },
      {
        name: "LW-Z900 TR=97 oval",
        styleId: "oval_label",
        adapter: "epson_labelworks",
        model: "LW-Z900",
        loadedMedia: { kind: "die_cut_oval", shape: "oval", width_mm: 36, media_type: 97 },
        profile: {
          id: "standard",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: 354,
          min_length_dots: 538,
          max_length_dots: 538,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 36,
          cross_min_margin_mm: (25.4 - (354 * 25.4) / 360) / 2,
          length_offset_mm: (38.1 - (538 * 25.4) / 360) / 2,
          label_width_mm: 25.4,
          label_length_mm: 38.1,
          media_shape: "oval",
          label_shape: { kind: "oval" },
        } as unknown as PrintModeProfile,
      },
      {
        name: "LW-Z5000 TR=17 36mm folder",
        styleId: "folder_index",
        adapter: "epson_labelworks",
        model: "LW-Z5000",
        loadedMedia: { kind: "folder", shape: "folder", width_mm: 36, media_type: 17 },
        profile: {
          id: "fast",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 361,
          min_length_dots: 1,
          max_length_dots: 11811,
          total_max_length_dots: 11811,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          actual_margin_mm: 0,
          tape_width_mm: 36,
          cross_min_margin_mm: 2.717666666666668,
          media_shape: "folder",
          label_shape: {
            kind: "folder",
            folds: [
              {
                position_axis: "cross",
                position_ratio: 0.5,
                style: "fold",
                invert_back_panel: true,
              },
            ],
          },
        } as unknown as PrintModeProfile,
      },
    ];

    for (const c of cases) {
      const { capabilities, profile, marginContext } = makeDeviceContext({
        adapter: c.adapter,
        model: c.model,
        profile: c.profile,
        loadedMedia: c.loadedMedia,
      });
      const res = generateUnifiedLayoutDocument(makeBaseDoc(), styleById(c.styleId), {
        text: "测试主标题",
        specialSubtitle: "副标题",
        specialShowBorder: true,
        specialIncludeQr: true,
        specialInvertBack: true,
        context: marginContext,
      });
      const doc = res.document;

      // Sync a pristine seed with the same orientation to obtain the authoritative paper-sync canvas.
      const seed = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        orientation: doc.canvas.orientation,
      });
      const pristineSync = computeUnifiedDevicePaperSync({
        doc: seed,
        syncMode: "monochrome_native",
        capabilities,
        profile,
        pristine: true,
      });
      expect(pristineSync, c.name).not.toBeNull();
      expect(doc.canvas.dpi, `${c.name} dpi`).toBe(pristineSync?.patch.dpi);
      expect(doc.canvas.width_mm, `${c.name} width_mm`).toBeCloseTo(
        pristineSync?.patch.width_mm ?? 0,
        3,
      );
      expect(doc.canvas.height_mm, `${c.name} height_mm`).toBeCloseTo(
        pristineSync?.patch.height_mm ?? 0,
        3,
      );
      expect(doc.canvas.margins_mm.top, `${c.name} margins.top`).toBeCloseTo(
        pristineSync?.patch.margins_mm?.top ?? 0,
        4,
      );
      expect(doc.canvas.margins_mm.right, `${c.name} margins.right`).toBeCloseTo(
        pristineSync?.patch.margins_mm?.right ?? 0,
        4,
      );
      expect(doc.canvas.margins_mm.bottom, `${c.name} margins.bottom`).toBeCloseTo(
        pristineSync?.patch.margins_mm?.bottom ?? 0,
        4,
      );
      expect(doc.canvas.margins_mm.left, `${c.name} margins.left`).toBeCloseTo(
        pristineSync?.patch.margins_mm?.left ?? 0,
        4,
      );
      expect(doc.canvas.label_shape, `${c.name} label_shape`).toEqual(
        pristineSync?.patch.label_shape,
      );

      // Subsequent active paper sync must report zero diff (identical to sync-first workflow).
      const activeSync = computeUnifiedDevicePaperSync({
        doc,
        syncMode: "monochrome_native",
        capabilities,
        profile,
        pristine: false,
      });
      expect(activeSync?.changed, `${c.name} active paper sync should have no diff`).toBe(false);

      // Every generated content object must stay clear of device holes, keepouts, and folds.
      assertContentClearOfShape(doc);
    }
  });

  it("ignores mismatched device profiles and falls back to frontend constants", () => {
    // Connected PT-P950NW loaded with 12 mm continuous tape (printable 10.58 mm @ 360 dpi, no special shape)
    const { marginContext } = makeDeviceContext({
      adapter: "brother_raster",
      model: "PT-P950NW",
      loadedMedia: { kind: "tape", width_mm: 12, media_type: 1 },
      profile: {
        id: "standard",
        head_dpi: 360,
        feed_dpi: 360,
        printable_height_points: 150,
        min_length_dots: 57,
        max_length_dots: 14145,
        margin_dots: 14,
        min_margin_dots: 14,
        max_margin_dots: 1800,
        actual_margin_mm: 0.9878,
        tape_width_mm: 12,
        cross_min_margin_mm: 0.7083,
      } as unknown as PrintModeProfile,
    });

    const roundRes = generateUnifiedLayoutDocument(makeBaseDoc(), styleById("round_label"), {
      roundPreset: "24dia",
      context: marginContext,
    });
    expect(roundRes.document.canvas.width_mm).toBeCloseTo(19.98, 2);
    expect(roundRes.document.canvas.height_mm).toBeCloseTo(19.98, 2);
    expect(roundRes.document.canvas.label_shape).toEqual({ kind: "round" });

    const wbRes = generateUnifiedLayoutDocument(makeBaseDoc(), styleById("wristband"), {
      context: marginContext,
    });
    expect(wbRes.document.canvas.width_mm).toBeCloseTo(138.01, 2);
    expect(wbRes.document.canvas.height_mm).toBeCloseTo(21.42, 2);

    // Connected QL loaded with 12dia small round label must NOT shrink cd_dvd_label to 7.96 mm.
    const { marginContext: smallRoundCtx } = makeDeviceContext({
      adapter: "brother_ql",
      model: "QL-820NWB",
      loadedMedia: {
        kind: "die_cut",
        shape: "round",
        matched_code: "12dia",
        width_mm: 12,
        length_mm: 12,
        media_type: 0x0b,
      },
      profile: {
        id: "standard",
        head_dpi: 300,
        feed_dpi: 300,
        printable_height_points: 94,
        min_length_dots: 94,
        max_length_dots: 94,
        margin_dots: 0,
        min_margin_dots: 0,
        max_margin_dots: 0,
        tape_width_mm: 12,
        media_code: "12dia",
        media_shape: "round",
        label_shape: { kind: "round" },
      } as unknown as PrintModeProfile,
    });
    const cdRes = generateUnifiedLayoutDocument(makeBaseDoc(), styleById("cd_dvd_label"), {
      context: smallRoundCtx,
    });
    expect(cdRes.document.canvas.width_mm).toBeCloseTo(52.32, 2);
    expect(cdRes.document.canvas.height_mm).toBeCloseTo(52.32, 2);
    expect(cdRes.document.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
  });

  it("syncs device label_shape, DPI, and laminate zone for matched diecut_flag and self_laminating", () => {
    const fleCtx = makeDeviceContext({
      adapter: "brother_raster",
      model: "PT-E920BT",
      loadedMedia: { kind: "flag", width_mm: 21, length_mm: 45, media_type: 0x13 },
      profile: {
        id: "standard",
        head_dpi: 360,
        feed_dpi: 360,
        printable_height_points: 254,
        min_length_dots: 496,
        max_length_dots: 496,
        margin_dots: 70,
        min_margin_dots: 70,
        max_margin_dots: 70,
        actual_margin_mm: (70 * 25.4) / 360,
        tape_width_mm: 21,
        cross_min_margin_mm: (21 - (254 * 25.4) / 360) / 2,
        label_width_mm: 21,
        label_length_mm: 45,
        media_shape: "flag",
        label_shape: {
          kind: "flag",
          tails: { trailing_mm: 40, trailing_width_mm: 7 },
          folds: [
            { position_axis: "cross", position_ratio: 0.5, style: "fold", invert_back_panel: true },
          ],
        },
      } as unknown as PrintModeProfile,
    });
    const fleRes = generateUnifiedLayoutDocument(makeBaseDoc(), styleById("diecut_flag"), {
      text: "SW1-P01",
      context: fleCtx.marginContext,
    });
    expect(fleRes.document.canvas.dpi).toBe(360);
    expect(fleRes.document.canvas.label_shape).toEqual(
      (fleCtx.profile as unknown as { label_shape: LabelShape }).label_shape,
    );
    const fleActive = computeUnifiedDevicePaperSync({
      doc: fleRes.document,
      syncMode: "monochrome_native",
      capabilities: fleCtx.capabilities,
      profile: fleCtx.profile,
      pristine: false,
    });
    expect(fleActive?.changed).toBe(false);

    const slCtx = makeDeviceContext({
      adapter: "brother_raster",
      model: "PT-P950NW",
      loadedMedia: { kind: "self_laminating", width_mm: 24, media_type: 0x16 },
      profile: {
        id: "standard",
        head_dpi: 360,
        feed_dpi: 360,
        printable_height_points: 320,
        min_length_dots: 57,
        max_length_dots: 14145,
        total_max_length_dots: 14173,
        margin_dots: 14,
        min_margin_dots: 14,
        max_margin_dots: 1800,
        actual_margin_mm: (14 * 25.4) / 360,
        tape_width_mm: 24,
        cross_min_margin_mm: 0.7111,
        media_shape: "self_laminating",
        label_shape: {
          kind: "self_laminating",
          laminate_zone: { region: { cross_start_mm: 9.29 } },
        },
      } as unknown as PrintModeProfile,
    });
    const slRes = generateUnifiedLayoutDocument(makeBaseDoc(), styleById("self_laminating"), {
      text: "CABLE-01",
      context: slCtx.marginContext,
    });
    expect(slRes.document.canvas.dpi).toBe(360);
    expect(slRes.document.canvas.height_mm).toBeCloseTo((320 * 25.4) / 360, 3);
    expect(slRes.document.canvas.label_shape).toEqual({
      kind: "self_laminating",
      laminate_zone: { region: { cross_start_mm: 9.29 } },
    });
    assertContentClearOfShape(slRes.document);
  });
});
