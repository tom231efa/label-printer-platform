import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  doesBoxCrossSegmentMm,
  doesBoxIntersectCircleMm,
  doesBoxIntersectRectMm,
  getRotatedObjectCornersMm,
  isLabelShapeKind,
  isPointInsideResolvedOutline,
  LABEL_SHAPE_KINDS,
  type LabelShape,
  labelShapesEqual,
  mapCanvasPointToShape,
  mapShapePointToCanvas,
  mapShapeRectToCanvas,
  parseLabelShape,
  resolveEffectiveKeepoutEnforcement,
  resolveEffectiveLabelShape,
  resolveLabelShapeCanvasGeometry,
  resolveProfileLabelShape,
  sampleRotatedEllipsePerimeterMm,
  validateLabelShape,
  validateUnifiedDocument,
} from "./index.ts";

/** Hand-written contract samples covering all 15 `LabelShapeKind` values. */
const ALL_15_LABEL_SHAPE_SAMPLES: readonly {
  readonly name: string;
  readonly shape: LabelShape;
  readonly widthMm: number;
  readonly heightMm: number;
}[] = [
  {
    name: "continuous_with_manual_cut_lines",
    widthMm: 70,
    heightMm: 25,
    shape: {
      kind: "continuous",
      manual_cut_lines: {
        supported: true,
        shapes: ["rectangle", "rounded_rectangle", "circle", "triangle", "hexagon", "star", "line"],
        min_edge_inset_mm: 1.0,
      },
    },
  },
  {
    name: "rectangular_with_rfid",
    widthMm: 80,
    heightMm: 50,
    shape: {
      kind: "rectangular",
      keepout_zones: [
        {
          kind: "rfid_inlay",
          enforcement: "warn",
          rect: { feed_start_mm: 10, feed_end_mm: 40, cross_start_mm: 15, cross_end_mm: 35 },
        },
      ],
    },
  },
  {
    name: "rounded_rectangle_multi_column",
    widthMm: 38.1,
    heightMm: 55,
    shape: {
      kind: "rounded_rectangle",
      corner_radius_mm: 2.0,
      multi_column: { columns: 2, cross_gap_mm: 3.0 },
    },
  },
  {
    name: "round_cd_with_center_hole",
    widthMm: 52.32,
    heightMm: 52.32,
    shape: {
      kind: "round",
      center_hole: { diameter_mm: 22.0 },
    },
  },
  {
    name: "oval",
    widthMm: 38.1,
    heightMm: 25.4,
    shape: { kind: "oval" },
  },
  {
    name: "wristband",
    widthMm: 138.01,
    heightMm: 21.42,
    shape: {
      kind: "wristband",
      corner_radius_mm: 2.0,
      tails: { leading_mm: 80.01, trailing_mm: 35.98 },
      keepout_zones: [
        {
          kind: "clasp",
          rect: { feed_start_mm: 0, feed_end_mm: 12 },
        },
      ],
    },
  },
  {
    name: "price_tag",
    widthMm: 20.15,
    heightMm: 53.93,
    shape: {
      kind: "price_tag",
      folds: [
        {
          position_axis: "feed",
          position_ratio: 0.5,
          style: "fold",
          invert_back_panel: true,
        },
      ],
    },
  },
  {
    name: "glasses",
    widthMm: 15.16,
    heightMm: 32.0,
    shape: {
      kind: "glasses",
      folds: [{ position_axis: "feed", position_ratio: 0.5, invert_back_panel: true }],
      keepout_zones: [
        {
          kind: "cutout",
          enforcement: "mask",
          rect: { feed_start_mm: 5.0, feed_end_mm: 10.0, cross_end_mm: 9.0 },
        },
        {
          kind: "cutout",
          enforcement: "mask",
          rect: { feed_start_mm: 5.0, feed_end_mm: 10.0, cross_start_mm: 23.0 },
        },
      ],
    },
  },
  {
    name: "self_expiring",
    widthMm: 65.11,
    heightMm: 44.03,
    shape: {
      kind: "self_expiring",
      keepout_zones: [
        {
          kind: "expiring_overlay",
          enforcement: "warn",
          rect: { feed_end_mm: 15.0 },
        },
      ],
    },
  },
  {
    name: "flag",
    widthMm: 35.0,
    heightMm: 17.92,
    shape: {
      kind: "flag",
      tails: { trailing_mm: 40.0, trailing_width_mm: 7.0 },
      folds: [
        {
          position_axis: "cross",
          position_ratio: 0.5,
          style: "fold",
          invert_back_panel: true,
        },
      ],
    },
  },
  {
    name: "folder",
    widthMm: 60.0,
    heightMm: 18.0,
    shape: {
      kind: "folder",
      folds: [
        {
          position_axis: "cross",
          position_ratio: 0.5,
          style: "fold",
          invert_back_panel: true,
        },
      ],
      tab: { edge: "cross_start", depth_mm: 6.0, span_mm: 30.0, corner_radius_mm: 1.5 },
    },
  },
  {
    name: "tube",
    widthMm: 50.0,
    heightMm: 11.7,
    shape: { kind: "tube" },
  },
  {
    name: "self_laminating",
    widthMm: 60.0,
    heightMm: 24.0,
    shape: {
      kind: "self_laminating",
      laminate_zone: { region: { cross_start_mm: 10.0 } },
    },
  },
  {
    name: "hang_tag",
    widthMm: 90.0,
    heightMm: 40.0,
    shape: {
      kind: "hang_tag",
      folds: [{ position_axis: "feed", position_mm: 50.0, style: "perforation" }],
      keepout_zones: [
        {
          kind: "cutout",
          enforcement: "mask",
          circle: { feed_mm: 8.0, diameter_mm: 5.0 },
        },
        {
          kind: "sensor_mark",
          rect: {
            feed_start_mm: 84.0,
            feed_end_mm: 89.0,
            cross_start_mm: 15.0,
            cross_end_mm: 25.0,
          },
        },
      ],
    },
  },
  {
    name: "notched",
    widthMm: 50.0,
    heightMm: 25.0,
    shape: {
      kind: "notched",
      center_hole: { diameter_mm: 6.0, feed_offset_mm: -4.0, cross_offset_mm: 0.0 },
      keepout_zones: [
        {
          kind: "cutout",
          rect: { feed_start_mm: 22.0, feed_end_mm: 28.0, cross_end_mm: 4.0 },
        },
      ],
    },
  },
];

describe("model/label-shape contract parsing, fallback, and coordinate mapping", () => {
  it("covers and validates all 15 canonical LabelShapeKind samples cleanly", () => {
    expect(LABEL_SHAPE_KINDS).toHaveLength(15);
    expect(new Set(ALL_15_LABEL_SHAPE_SAMPLES.map((s) => s.shape.kind))).toEqual(
      new Set(LABEL_SHAPE_KINDS),
    );
    for (const sample of ALL_15_LABEL_SHAPE_SAMPLES) {
      expect(isLabelShapeKind(sample.shape.kind)).toBe(true);
      expect(validateLabelShape(sample.shape)).toEqual({ valid: true, errors: [] });
      expect(parseLabelShape(sample.shape)).toEqual(sample.shape);
    }
  });

  it("rejects malformed label_shape payloads", () => {
    expect(validateLabelShape(null).valid).toBe(false);
    expect(validateLabelShape({ kind: "unknown_shape" }).valid).toBe(false);
    expect(validateLabelShape({ kind: "round", center_hole: { diameter_mm: 0 } }).valid).toBe(
      false,
    );
    expect(
      validateLabelShape({
        kind: "flag",
        folds: [{ position_axis: "cross" }],
      }).valid,
    ).toBe(false);
    expect(
      validateLabelShape({
        kind: "glasses",
        keepout_zones: [{ kind: "cutout" }],
      }).valid,
    ).toBe(false);
    expect(
      validateLabelShape({
        kind: "glasses",
        keepout_zones: [
          {
            kind: "cutout",
            rect: { feed_end_mm: 5 },
            circle: { diameter_mm: 3 },
          },
        ],
      }).valid,
    ).toBe(false);
    expect(
      validateLabelShape({
        kind: "rectangular",
        multi_column: { columns: 1, cross_gap_mm: 2 },
      }).valid,
    ).toBe(false);
    expect(
      validateLabelShape({
        kind: "self_laminating",
        laminate_zone: { region: { feed_start_mm: -2, feed_end_mm: 5 }, outside_printable: false },
      }).valid,
    ).toBe(false);
    // Negative coords ARE allowed when outside_printable is true.
    expect(
      validateLabelShape({
        kind: "self_laminating",
        laminate_zone: { region: { feed_start_mm: -10, feed_end_mm: 0 }, outside_printable: true },
      }).valid,
    ).toBe(true);
  });

  it("resolves profile shape preferring label_shape and falling back to media_shape / center_hole_no_print_mm", () => {
    // 1. Formal label_shape takes precedence over legacy fields.
    const formal = resolveProfileLabelShape({
      media_shape: "rectangular",
      center_hole_no_print_mm: 10,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    expect(formal).toEqual({ kind: "round", center_hole: { diameter_mm: 22 } });

    // 2. Fallback to media_shape="round" + center_hole_no_print_mm=22 when label_shape absent.
    const cdFallback = resolveProfileLabelShape({
      media_shape: "round",
      center_hole_no_print_mm: 22,
    });
    expect(cdFallback).toEqual({ kind: "round", center_hole: { diameter_mm: 22 } });

    // 3. Fallback to legacy "rectangle" alias.
    expect(resolveProfileLabelShape({ media_shape: "rectangle" })).toEqual({ kind: "rectangular" });

    // 4. Bare center_hole_no_print_mm synthesizes round + center_hole.
    expect(resolveProfileLabelShape({ center_hole_no_print_mm: 22 })).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });

    // 5. Empty profile yields null.
    expect(resolveProfileLabelShape({})).toBeNull();
    expect(resolveProfileLabelShape(null)).toBeNull();
  });

  it("enforces device-first precedence with saved document fallback when offline", () => {
    const savedRound: LabelShape = { kind: "round", center_hole: { diameter_mm: 22 } };
    const liveRect = { media_shape: "rectangular" };

    expect(resolveEffectiveLabelShape({ profile: liveRect, documentShape: savedRound })).toEqual({
      shape: { kind: "rectangular" },
      source: "device",
    });
    expect(resolveEffectiveLabelShape({ profile: null, documentShape: savedRound })).toEqual({
      shape: savedRound,
      source: "document",
    });
    expect(resolveEffectiveLabelShape({ profile: {}, documentShape: savedRound })).toEqual({
      shape: savedRound,
      source: "document",
    });
    expect(resolveEffectiveLabelShape({ profile: null, documentShape: undefined })).toEqual({
      shape: null,
      source: "none",
    });

    // TD/RJ & FBPL die-cut profiles without explicit label_shape defer to user documentShape (F6-3)
    expect(
      resolveEffectiveLabelShape({
        profile: { adapter: "brother_tdrj", media_shape: "rectangular" },
        documentShape: { kind: "round" },
      }),
    ).toEqual({
      shape: { kind: "round" },
      source: "document",
    });
    expect(
      resolveEffectiveLabelShape({
        profile: { adapter: "brother_fbpl", media_shape: "rectangular" },
        documentShape: { kind: "rounded_rectangle", corner_radius_mm: 3 },
      }),
    ).toEqual({
      shape: { kind: "rounded_rectangle", corner_radius_mm: 3 },
      source: "document",
    });
    // FBPL RFID explicit label_shape and TD/RJ continuous sensor mode still win as device shapes
    expect(
      resolveEffectiveLabelShape({
        profile: {
          adapter: "brother_fbpl",
          media_shape: "rectangular",
          label_shape: {
            kind: "rectangular",
            keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: {} }],
          },
        },
        documentShape: { kind: "round" },
      }).source,
    ).toBe("device");
    expect(
      resolveEffectiveLabelShape({
        profile: { adapter: "brother_tdrj", media_shape: "continuous" },
        documentShape: { kind: "round" },
      }),
    ).toEqual({
      shape: { kind: "continuous" },
      source: "device",
    });
  });

  it("maps (feed, cross) accurately across landscape, portrait, upright, rotation, and mirror", () => {
    // Landscape: width=60 (feed), height=24 (cross)
    const landscape = { widthMm: 60, heightMm: 24, orientation: "landscape" as const };
    expect(mapShapePointToCanvas(10, 4, landscape)).toEqual({ xMm: 10, yMm: 4 });
    expect(
      mapShapeRectToCanvas(
        { feed_start_mm: 10, feed_end_mm: 25, cross_start_mm: 4, cross_end_mm: 14 },
        landscape,
      ),
    ).toEqual({
      xMm: 10,
      yMm: 4,
      widthMm: 15,
      heightMm: 10,
    });

    // Portrait (-90 deg CCW when printing): width=24 (cross), height=60 (feed)
    const portrait = { widthMm: 24, heightMm: 60, orientation: "portrait" as const };
    expect(mapShapePointToCanvas(10, 4, portrait)).toEqual({ xMm: 20, yMm: 10 });
    expect(
      mapShapeRectToCanvas(
        { feed_start_mm: 10, feed_end_mm: 25, cross_start_mm: 4, cross_end_mm: 14 },
        portrait,
      ),
    ).toEqual({
      xMm: 10, // W_print(24) - c1(14)
      yMm: 10, // f0
      widthMm: 10, // c1 - c0
      heightMm: 15, // f1 - f0
    });

    // Upright bitmap (FBPL): width=50 (cross), height=80 (feed)
    const upright = {
      widthMm: 50,
      heightMm: 80,
      orientation: "landscape" as const,
      uprightBitmap: true,
    };
    expect(mapShapePointToCanvas(12, 8, upright)).toEqual({ xMm: 8, yMm: 12 });
    expect(
      mapShapeRectToCanvas(
        { feed_start_mm: 10, feed_end_mm: 30, cross_start_mm: 5, cross_end_mm: 20 },
        upright,
      ),
    ).toEqual({ xMm: 5, yMm: 10, widthMm: 15, heightMm: 20 });

    // Rotation + inverse roundtrip
    for (const ctx of [
      { ...landscape, rotationDeg: 90 },
      { ...landscape, rotationDeg: 180 },
      { ...portrait, rotationDeg: 270 },
      { ...landscape, mirrorOutput: true },
      { ...portrait, mirrorOutput: true, rotationDeg: 180 },
    ]) {
      const mapped = mapShapePointToCanvas(15, 7, ctx);
      const back = mapCanvasPointToShape(mapped.xMm, mapped.yMm, ctx);
      expect(back.feedMm).toBeCloseTo(15, 6);
      expect(back.crossMm).toBeCloseTo(7, 6);
    }
  });

  it("resolves folds, tails, keepout default enforcement, tab edges, multi-column, and cut-line inset", () => {
    expect(resolveEffectiveKeepoutEnforcement({ kind: "no_print", rect: {} })).toBe("mask");
    expect(resolveEffectiveKeepoutEnforcement({ kind: "cutout", rect: {} })).toBe("mask");
    expect(resolveEffectiveKeepoutEnforcement({ kind: "rfid_inlay", rect: {} })).toBe("warn");
    expect(
      resolveEffectiveKeepoutEnforcement({ kind: "rfid_inlay", enforcement: "mask", rect: {} }),
    ).toBe("mask");

    // Price tag in portrait: position_axis="feed", position_ratio=0.5 -> horizontal midline y = height/2
    const priceGeom = resolveLabelShapeCanvasGeometry(
      {
        kind: "price_tag",
        folds: [{ position_axis: "feed", position_ratio: 0.5, invert_back_panel: true }],
      },
      { widthMm: 53.93, heightMm: 20.15, orientation: "portrait" },
    );
    expect(priceGeom.folds).toHaveLength(1);
    expect(priceGeom.folds[0]?.y1Mm).toBeCloseTo(10.075, 3);
    expect(priceGeom.folds[0]?.y2Mm).toBeCloseTo(10.075, 3);
    expect(priceGeom.folds[0]?.x1Mm).toBeCloseTo(53.93, 3);
    expect(priceGeom.folds[0]?.x2Mm).toBeCloseTo(0, 3);

    // Flag in landscape: trailing narrow wrap tail & horizontal cross-center fold
    const flagGeom = resolveLabelShapeCanvasGeometry(
      {
        kind: "flag",
        tails: { trailing_mm: 40, trailing_width_mm: 7 },
        folds: [{ position_axis: "cross", position_ratio: 0.5, position_mm: 8.5 }],
      },
      { widthMm: 35, heightMm: 17.92, orientation: "landscape" },
    );
    // position_mm overrides position_ratio per contract §4.5
    expect(flagGeom.folds[0]?.y1Mm).toBeCloseTo(8.5, 4);
    expect(flagGeom.tails).toHaveLength(1);
    expect(flagGeom.tails[0]).toMatchObject({
      side: "trailing",
      xMm: 35,
      widthMm: 40,
      heightMm: 7,
    });
    expect(flagGeom.tails[0]?.yMm).toBeCloseTo((17.92 - 7) / 2, 4);

    // Folder tab on cross_start protrudes above in landscape, right in portrait, left in upright
    const folderShape: LabelShape = {
      kind: "folder",
      tab: { edge: "cross_start", span_mm: 20, depth_mm: 6, corner_radius_mm: 1.5 },
    };
    const tabLandscape = resolveLabelShapeCanvasGeometry(folderShape, {
      widthMm: 60,
      heightMm: 18,
      orientation: "landscape",
    }).tab;
    expect(tabLandscape?.canvasSide).toBe("top");
    expect(tabLandscape?.rect).toEqual({ xMm: 20, yMm: -6, widthMm: 20, heightMm: 6 });

    const tabPortrait = resolveLabelShapeCanvasGeometry(folderShape, {
      widthMm: 18,
      heightMm: 60,
      orientation: "portrait",
    }).tab;
    expect(tabPortrait?.canvasSide).toBe("right");
    expect(tabPortrait?.rect).toEqual({ xMm: 18, yMm: 20, widthMm: 6, heightMm: 20 });

    const tabUpright = resolveLabelShapeCanvasGeometry(folderShape, {
      widthMm: 18,
      heightMm: 60,
      orientation: "landscape",
      uprightBitmap: true,
    }).tab;
    expect(tabUpright?.canvasSide).toBe("left");
    expect(tabUpright?.rect).toEqual({ xMm: -6, yMm: 20, widthMm: 6, heightMm: 20 });

    // Multi-column splits cross axis into 2 columns + 1 gap
    const mcGeom = resolveLabelShapeCanvasGeometry(
      {
        kind: "rounded_rectangle",
        corner_radius_mm: 2,
        multi_column: { columns: 2, cross_gap_mm: 3 },
      },
      { widthMm: 40, heightMm: 43, orientation: "landscape" },
    );
    expect(mcGeom.multiColumn?.columnCrossWidthMm).toBeCloseTo(20, 4);
    expect(mcGeom.multiColumn?.columnRectsMm).toHaveLength(2);
    expect(mcGeom.multiColumn?.gapRectsMm).toEqual([{ xMm: 0, yMm: 20, widthMm: 40, heightMm: 3 }]);
  });

  it("checks rotated box containment, circle intersection, rect SAT, and fold crossing accurately", () => {
    const roundOutline = resolveLabelShapeCanvasGeometry(
      { kind: "round" },
      { widthMm: 50, heightMm: 50, orientation: "landscape" },
    ).outline;
    expect(isPointInsideResolvedOutline({ xMm: 25, yMm: 25 }, roundOutline)).toBe(true);
    expect(isPointInsideResolvedOutline({ xMm: 1, yMm: 1 }, roundOutline)).toBe(false);

    // 45-deg rotated square centered in 50mm circle with side 30mm has corner radius 15*sqrt(2)=21.21 < 25 -> inside!
    const rotatedInside = { x_mm: 10, y_mm: 10, width_mm: 30, height_mm: 30, rotation_deg: 45 };
    expect(
      getRotatedObjectCornersMm(rotatedInside).every((pt) =>
        isPointInsideResolvedOutline(pt, roundOutline),
      ),
    ).toBe(true);

    // Ellipse inscribed in 50mm circle has all perimeter samples inside!
    expect(
      sampleRotatedEllipsePerimeterMm({ x_mm: 0, y_mm: 0, width_mm: 50, height_mm: 50 }).every(
        (pt) => isPointInsideResolvedOutline(pt, roundOutline),
      ),
    ).toBe(true);

    // Center hole intersection
    const hole = { cxMm: 25, cyMm: 25, radiusMm: 11 };
    expect(doesBoxIntersectCircleMm({ x_mm: 18, y_mm: 4, width_mm: 14, height_mm: 6 }, hole)).toBe(
      false,
    );
    expect(
      doesBoxIntersectCircleMm({ x_mm: 20, y_mm: 20, width_mm: 10, height_mm: 10 }, hole),
    ).toBe(true);

    // Rect overlap (SAT)
    const keepout = { xMm: 0, yMm: 10, widthMm: 60, heightMm: 14 };
    expect(doesBoxIntersectRectMm({ x_mm: 5, y_mm: 2, width_mm: 20, height_mm: 6 }, keepout)).toBe(
      false,
    );
    expect(doesBoxIntersectRectMm({ x_mm: 5, y_mm: 8, width_mm: 20, height_mm: 6 }, keepout)).toBe(
      true,
    );

    // Fold crossing
    const fold = { x1Mm: 0, y1Mm: 10, x2Mm: 40, y2Mm: 10 };
    expect(doesBoxCrossSegmentMm({ x_mm: 5, y_mm: 2, width_mm: 10, height_mm: 6 }, fold)).toBe(
      false,
    );
    expect(doesBoxCrossSegmentMm({ x_mm: 5, y_mm: 6, width_mm: 10, height_mm: 8 }, fold)).toBe(
      true,
    );
  });

  it("persists optional canvas.label_shape and canvas.cut_lines cleanly while preserving backward compatibility", () => {
    const plain = createDefaultUnifiedDocument({ widthMm: 60, heightMm: 24 });
    expect("label_shape" in plain.canvas).toBe(false);
    expect("cut_lines" in plain.canvas).toBe(false);
    expect(validateUnifiedDocument(plain).valid).toBe(true);

    const shaped = createDefaultUnifiedDocument({
      widthMm: 52.32,
      heightMm: 52.32,
      dpi: 300,
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    shaped.canvas.cut_lines = [
      {
        id: "cut_1",
        shape: "circle",
        x_mm: 5,
        y_mm: 5,
        width_mm: 40,
        height_mm: 40,
        printable: true,
      },
    ];
    expect(validateUnifiedDocument(shaped).valid).toBe(true);
    const roundtripped = JSON.parse(JSON.stringify(shaped));
    expect(roundtripped.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
    expect(roundtripped.canvas.cut_lines).toHaveLength(1);
  });

  it("compares LabelShape instances structurally including center holes, folds, tails, and keepout zones (F9-1)", () => {
    expect(labelShapesEqual(null, null)).toBe(true);
    expect(labelShapesEqual(undefined, null)).toBe(true);
    expect(labelShapesEqual({ kind: "round" }, null)).toBe(false);
    expect(labelShapesEqual({ kind: "round" }, { kind: "round" })).toBe(true);
    expect(
      labelShapesEqual({ kind: "round" }, { kind: "round", center_hole: { diameter_mm: 22 } }),
    ).toBe(false);
    expect(
      labelShapesEqual(
        { kind: "round", center_hole: { diameter_mm: 22 } },
        { kind: "round", center_hole: { diameter_mm: 22 } },
      ),
    ).toBe(true);
    expect(
      labelShapesEqual(
        { kind: "round", center_hole: { diameter_mm: 22 } },
        { kind: "round", center_hole: { diameter_mm: 18.97 } },
      ),
    ).toBe(false);
    expect(
      labelShapesEqual(
        { kind: "rectangular" },
        {
          kind: "rectangular",
          folds: [{ position_axis: "feed", position_ratio: 0.5 }],
        },
      ),
    ).toBe(false);
    expect(
      labelShapesEqual(
        { kind: "rectangular" },
        {
          kind: "rectangular",
          keepout_zones: [
            { kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 12.7 } },
          ],
        },
      ),
    ).toBe(false);
    expect(
      labelShapesEqual(
        { kind: "rectangular", folds: [], keepout_zones: [] },
        { kind: "rectangular" },
      ),
    ).toBe(true);
    expect(
      labelShapesEqual(
        {
          kind: "self_laminating",
          laminate_zone: { region: { cross_start_mm: 12 }, outside_printable: false },
        },
        {
          kind: "self_laminating",
          laminate_zone: { region: { cross_start_mm: 12 } },
        },
      ),
    ).toBe(true);
  });
});
