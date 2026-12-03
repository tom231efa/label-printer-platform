import { describe, expect, it } from "vitest";
import {
  doesBoxCrossSegmentMm,
  doesBoxIntersectCircleMm,
  doesBoxIntersectRectMm,
  type LabelShape,
  resolveLabelShapeCanvasGeometry,
  validateLabelShape,
} from "../../model/index.ts";
import type { MonoDocument } from "../../shared-mono/editor-model.ts";
import {
  buildSpecialShapeLayout,
  resolveSpecialShapeLabelShape,
  SPECIAL_SHAPE_LAYOUT_STYLES,
} from "./special-shape-layouts.ts";

function makeSeedDoc(): MonoDocument {
  return {
    schema_version: 1,
    width_mm: 50,
    height_mm: 24,
    dpi: 300,
    orientation: "landscape",
    length_mode: "fixed",
    margins_mm: { top: 1, right: 1, bottom: 1, left: 1 },
    margin_uniform: true,
    objects: [],
  };
}

function styleById(id: string) {
  const found = SPECIAL_SHAPE_LAYOUT_STYLES.find((s) => s.id === id);
  if (!found) throw new Error(`Missing style ${id}`);
  return found;
}

describe("special-shape-layouts label_shape and no_print guide_regions", () => {
  it("attaches a valid canonical label_shape to every special-shape layout", () => {
    const expectedKinds: Record<string, LabelShape["kind"]> = {
      round_label: "round",
      cd_dvd_label: "round",
      oval_label: "oval",
      wristband: "wristband",
      price_tag: "price_tag",
      glasses_tag: "glasses",
      self_expiring: "self_expiring",
      folder_index: "folder",
    };

    for (const style of SPECIAL_SHAPE_LAYOUT_STYLES) {
      const doc = buildSpecialShapeLayout(makeSeedDoc(), style, {}, "测试标签");
      expect(doc).not.toBeNull();
      const shape = doc?.label_shape as LabelShape | undefined;
      expect(shape).toBeDefined();
      expect(validateLabelShape(shape).valid).toBe(true);
      expect(shape?.kind).toBe(expectedKinds[style.id]);
    }
  });

  it("relies on canonical label_shape for center hole & tails without duplicate no_print guide_regions", () => {
    const cdDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("cd_dvd_label"), {}, "光盘");
    expect(cdDoc?.guide_regions ?? []).toEqual([]);
    expect((cdDoc?.label_shape as LabelShape | undefined)?.center_hole?.diameter_mm).toBe(22);

    const wbDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("wristband"), {}, "腕带");
    expect(wbDoc?.guide_regions).toHaveLength(2);
    expect(wbDoc?.guide_regions?.every((r) => r.no_print !== true)).toBe(true);
    expect((wbDoc?.label_shape as LabelShape | undefined)?.tails).toEqual({
      leading_mm: 80.01,
      trailing_mm: 35.98,
    });

    const glDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("glasses_tag"), {}, "眼镜");
    expect(glDoc?.guide_regions?.find((r) => r.name === "水平折痕")?.no_print).toBeUndefined();
    expect(glDoc?.guide_regions?.some((r) => r.name === "中桥折叠区")).toBe(false);

    const seDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("self_expiring"), {}, "访客");
    expect(seDoc?.guide_regions?.some((r) => r.name === "自过期变色区")).toBe(false);

    const rdDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("round_label"), {}, "圆标");
    expect(rdDoc?.guide_regions?.find((r) => r.name === "圆形安全区")?.no_print).toBeUndefined();

    const ovDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("oval_label"), {}, "椭圆");
    expect(ovDoc?.guide_regions?.find((r) => r.name === "椭圆安全区")?.no_print).toBeUndefined();

    const ptDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("price_tag"), {}, "价签");
    expect(ptDoc?.guide_regions?.find((r) => r.name === "水平折痕")?.no_print).toBeUndefined();

    const fiDoc = buildSpecialShapeLayout(makeSeedDoc(), styleById("folder_index"), {}, "索引");
    expect(fiDoc?.guide_regions?.find((r) => r.name === "中折线")?.no_print).toBeUndefined();
  });

  it("aligns offline fallback geometry and label_shape with backend PrintProfile contracts (SS-F5)", () => {
    // 1. Epson 1" round (epson_25): LW-Z900 TR=96 printable 354x354 @ 360 dpi -> 24.98 x 24.98 mm
    const epsonRound = buildSpecialShapeLayout(
      makeSeedDoc(),
      styleById("round_label"),
      { roundPreset: "epson_25" },
      "圆标",
    );
    expect(epsonRound?.width_mm).toBeCloseTo(24.98, 2);
    expect(epsonRound?.height_mm).toBeCloseTo(24.98, 2);
    expect(epsonRound?.dpi).toBe(360);
    expect(Math.round(((epsonRound?.width_mm ?? 0) * 360) / 25.4)).toBe(354);
    expect(Math.round(((epsonRound?.height_mm ?? 0) * 360) / 25.4)).toBe(354);

    // 2. Epson oval: LW-Z900 TR=97 printable 538x354 @ 360 dpi -> 37.96 x 24.98 mm
    const oval = buildSpecialShapeLayout(makeSeedDoc(), styleById("oval_label"), {}, "椭圆");
    expect(oval?.width_mm).toBeCloseTo(37.96, 2);
    expect(oval?.height_mm).toBeCloseTo(24.98, 2);
    expect(oval?.dpi).toBe(360);
    expect(Math.round(((oval?.width_mm ?? 0) * 360) / 25.4)).toBe(538);
    expect(Math.round(((oval?.height_mm ?? 0) * 360) / 25.4)).toBe(354);
    expect(oval?.label_shape).toEqual({ kind: "oval" });

    // 3. Price tag: QL2 57x26pricetag corner_radius=2.2, feed fold, and 2 cutout/warn bridge notches
    const pt = buildSpecialShapeLayout(makeSeedDoc(), styleById("price_tag"), {}, "价签");
    expect(pt?.width_mm).toBeCloseTo(53.93, 2);
    expect(pt?.height_mm).toBeCloseTo(20.15, 2);
    expect(pt?.label_shape).toEqual({
      kind: "price_tag",
      corner_radius_mm: 2.2,
      folds: [
        { position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
      keepout_zones: [
        {
          kind: "cutout",
          enforcement: "warn",
          rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_end_mm: 18.98 },
        },
        {
          kind: "cutout",
          enforcement: "warn",
          rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_start_mm: 34.98 },
        },
      ],
    });

    // 4. Glasses tag: QL2 corner_radius=1.2, feed fold (horizontal in portrait), no fabricated keepouts
    const gl = buildSpecialShapeLayout(
      makeSeedDoc(),
      styleById("glasses_tag"),
      { glassesPreset: "35x21glasses" },
      "正面",
    );
    expect(gl?.width_mm).toBeCloseTo(32.0, 2);
    expect(gl?.height_mm).toBeCloseTo(15.16, 2);
    expect(gl?.label_shape).toEqual({
      kind: "glasses",
      corner_radius_mm: 1.2,
      folds: [
        { position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
    });

    // 5. Self-expiring: QL2 47x71selfexpiring has NO fabricated keepout_zones
    const se = buildSpecialShapeLayout(makeSeedDoc(), styleById("self_expiring"), {}, "访客");
    expect(se?.width_mm).toBeCloseTo(65.11, 2);
    expect(se?.height_mm).toBeCloseTo(44.03, 2);
    expect(se?.label_shape).toEqual({ kind: "self_expiring" });

    // 6. Folder index: Epson TR=17 supports 18 / 24 / 36 mm (15.24 / 20.32 / 30.56 mm @ 300 dpi)
    for (const [tapeW, expectedH] of [
      [18, 15.24],
      [24, 20.32],
      [36, 30.56],
    ] as const) {
      const fi = buildSpecialShapeLayout(
        makeSeedDoc(),
        styleById("folder_index"),
        { folderWidthMm: tapeW, folderLengthMm: 60 },
        "索引",
      );
      expect(fi?.width_mm).toBeCloseTo(60, 2);
      expect(fi?.height_mm).toBeCloseTo(expectedH, 2);
      expect(fi?.label_shape).toEqual({
        kind: "folder",
        folds: [
          { position_axis: "cross", position_ratio: 0.5, style: "fold", invert_back_panel: true },
        ],
      });
    }
  });

  it("keeps generated content clear of no_print regions, center holes, keepouts, and folds", () => {
    for (const style of SPECIAL_SHAPE_LAYOUT_STYLES) {
      const doc = buildSpecialShapeLayout(
        makeSeedDoc(),
        style,
        { specialSubtitle: "副标题", specialIncludeQr: true, specialShowBorder: true },
        "主标题",
      );
      expect(doc).not.toBeNull();
      if (!doc) continue;
      const shape = doc.label_shape as LabelShape;
      const geom = resolveLabelShapeCanvasGeometry(shape, {
        widthMm: doc.width_mm,
        heightMm: doc.height_mm,
        orientation: doc.orientation === "portrait" ? "portrait" : "landscape",
      });

      for (const obj of doc.objects) {
        if (obj.type === "ellipse" && obj.fill === "none") continue;
        const box = {
          x_mm: obj.x_mm,
          y_mm: obj.y_mm,
          width_mm: obj.width_mm,
          height_mm: obj.height_mm,
          rotation_deg: obj.rotation ?? 0,
        };
        if (geom.centerHole) {
          expect(doesBoxIntersectCircleMm(box, geom.centerHole, 0.02)).toBe(false);
        }
        for (const kz of geom.keepoutZones) {
          if (kz.geometry.kind === "rect") {
            expect(doesBoxIntersectRectMm(box, kz.geometry, 0.02)).toBe(false);
          } else {
            expect(doesBoxIntersectCircleMm(box, kz.geometry, 0.02)).toBe(false);
          }
        }
        for (const fold of geom.folds) {
          expect(doesBoxCrossSegmentMm(box, fold, 0.05)).toBe(false);
        }
        for (const reg of doc.guide_regions ?? []) {
          if (reg.no_print !== true) continue;
          expect(
            doesBoxIntersectRectMm(
              box,
              { xMm: reg.x_mm, yMm: reg.y_mm, widthMm: reg.width_mm, heightMm: reg.height_mm },
              0.02,
            ),
          ).toBe(false);
        }
      }
    }
  });

  it("prefers a matching device profile label_shape and ignores mismatched shapes", () => {
    const baseProfile = {
      feed_dpi: 300,
      head_dpi: 300,
      printable_height_points: 253,
      min_length_dots: 1630,
      max_length_dots: 1630,
    };
    const customWristband: LabelShape = {
      kind: "wristband",
      tails: { leading_mm: 75, trailing_mm: 30 },
    };
    const matched = resolveSpecialShapeLabelShape(
      { kind: "wristband", tails: { leading_mm: 80.01, trailing_mm: 35.98 } },
      { profile: { ...baseProfile, label_shape: customWristband } },
    );
    expect(matched).toEqual(customWristband);

    const mismatched = resolveSpecialShapeLabelShape(
      { kind: "oval" },
      { profile: { ...baseProfile, label_shape: { kind: "rectangular" } } },
    );
    expect(mismatched).toEqual({ kind: "oval" });

    const cdPreservedHole = resolveSpecialShapeLabelShape(
      { kind: "round", center_hole: { diameter_mm: 22 } },
      { profile: { ...baseProfile, label_shape: { kind: "round" } } },
    );
    expect(cdPreservedHole).toEqual({ kind: "round", center_hole: { diameter_mm: 22 } });
  });
});
