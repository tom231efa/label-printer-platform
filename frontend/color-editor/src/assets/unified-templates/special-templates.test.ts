import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  doesBoxCrossSegmentMm,
  doesBoxIntersectCircleMm,
  doesBoxIntersectRectMm,
  getRotatedObjectCornersMm,
  isPointInsideResolvedOutline,
  type LabelShape,
  parseLabelShape,
  resolveLabelShapeCanvasGeometry,
  sampleRotatedEllipsePerimeterMm,
  validateLabelShape,
  validateUnifiedDocument,
} from "../../model/index.ts";
import {
  createUnifiedTemplateLoader,
  listUnifiedTemplates,
  UNIFIED_BUILTIN_TEMPLATES,
} from "./index.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "../../../../..");
const WEB_DIR = path.join(REPO_ROOT, "web");

function createDiskLoader() {
  return createUnifiedTemplateLoader({
    fetchText: async (assetPath) => {
      const fileName = assetPath.split("/").pop() ?? "";
      return fs.readFileSync(path.join(WEB_DIR, fileName), "utf8");
    },
  });
}

describe("special-media built-in templates: label_shape, no_print, and geometry (F8-2 / R-09 / R-02)", () => {
  const specialMetas = UNIFIED_BUILTIN_TEMPLATES.filter(
    (entry) => Array.isArray(entry.mediaKinds) && entry.mediaKinds.length > 0,
  );

  it("attaches valid canonical label_shape to every special-media template and keeps all content inside outline and clear of keepout/no_print/folds", async () => {
    expect(specialMetas).toHaveLength(17);
    const loader = createDiskLoader();

    const expectedKinds: Readonly<Record<string, LabelShape["kind"]>> = {
      "asset-rfid-100x50": "rectangular",
      "cable-fle-flag-21x45": "flag",
      "cable-hse-tube-12": "tube",
      "cable-pvc-tube-12": "tube",
      "cable-selflam-24": "self_laminating",
      "storage-round-24": "round",
      "storage-pricetag-57x26": "price_tag",
      "storage-glasses-35x21": "glasses",
      "storage-shipping-102x51": "rectangular",
      "archive-cd-58dia": "round",
      "archive-folder-18": "folder",
      "office-wristband-25x254": "wristband",
      "office-visitor-47x71": "self_expiring",
      "expiry-round-25": "round",
      "home-oval-38x25": "oval",
      "home-fabric-name-12": "continuous",
      "home-ribbon-gift-12": "continuous",
    };

    for (const meta of specialMetas) {
      const doc = await loader.loadDocument(meta.id);
      const validation = validateUnifiedDocument(doc);
      expect(validation.valid, `${meta.id} valid: ${JSON.stringify(validation.issues)}`).toBe(true);

      const rawShape = doc.canvas.label_shape;
      expect(rawShape, `${meta.id} missing canvas.label_shape`).toBeDefined();
      const parsedShape = parseLabelShape(rawShape);
      expect(parsedShape, `${meta.id} parseLabelShape failed`).not.toBeNull();
      expect(validateLabelShape(rawShape).valid, `${meta.id} validateLabelShape`).toBe(true);
      expect(parsedShape?.kind, `${meta.id} label_shape.kind`).toBe(expectedKinds[meta.id]);
      if (!parsedShape) continue;

      const geom = resolveLabelShapeCanvasGeometry(parsedShape, {
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        orientation: doc.canvas.orientation,
      });

      for (const obj of doc.objects) {
        if (!obj.visible) continue;
        const box = {
          x_mm: obj.x_mm,
          y_mm: obj.y_mm,
          width_mm: obj.width_mm,
          height_mm: obj.height_mm,
          rotation_deg: obj.rotation_deg,
        };
        const isHollowEllipse =
          obj.type === "shape" &&
          obj.shape_kind === "ellipse" &&
          (obj.fill_pattern === "none" ||
            obj.fill_color === "none" ||
            obj.fill_color === "transparent");

        // 1. Outline containment
        const pts =
          obj.type === "shape" && obj.shape_kind === "ellipse"
            ? sampleRotatedEllipsePerimeterMm(box, 24)
            : getRotatedObjectCornersMm(box);
        const insideOutline = pts.every((pt) =>
          isPointInsideResolvedOutline(pt, geom.outline, 0.02),
        );
        expect(
          insideOutline,
          `${meta.id} obj ${obj.id} (${obj.name}/${obj.type}) overflows ${parsedShape.kind} outline`,
        ).toBe(true);

        if (isHollowEllipse) continue;

        // 2. Center hole keepout
        if (geom.centerHole) {
          expect(
            doesBoxIntersectCircleMm(box, geom.centerHole, 0.02),
            `${meta.id} obj ${obj.id} (${obj.name}) overlaps centerHole`,
          ).toBe(false);
        }

        // 3. Shape keepout zones (RFID inlay, price-tag cutouts, etc.)
        for (const kz of geom.keepoutZones) {
          if (kz.geometry.kind === "rect") {
            expect(
              doesBoxIntersectRectMm(box, kz.geometry, 0.02),
              `${meta.id} obj ${obj.id} (${obj.name}) overlaps keepout ${kz.kind}`,
            ).toBe(false);
          } else {
            expect(
              doesBoxIntersectCircleMm(box, kz.geometry, 0.02),
              `${meta.id} obj ${obj.id} (${obj.name}) overlaps circle keepout ${kz.kind}`,
            ).toBe(false);
          }
        }

        // 4. Internal transparent laminate zone
        if (geom.laminateZone && !geom.laminateZone.outsidePrintable) {
          expect(
            doesBoxIntersectRectMm(box, geom.laminateZone.rect, 0.02),
            `${meta.id} obj ${obj.id} (${obj.name}) enters laminate_zone`,
          ).toBe(false);
        }

        // 5. Fold lines
        for (const fold of geom.folds) {
          expect(
            doesBoxCrossSegmentMm(box, fold, 0.05),
            `${meta.id} obj ${obj.id} (${obj.name}) crosses fold line`,
          ).toBe(false);
        }

        // 6. All no_print guide_regions
        for (const region of doc.guide_regions) {
          if (region.no_print !== true) continue;
          expect(
            doesBoxIntersectRectMm(
              box,
              {
                xMm: region.x_mm,
                yMm: region.y_mm,
                widthMm: region.width_mm,
                heightMm: region.height_mm,
              },
              0.02,
            ),
            `${meta.id} obj ${obj.id} (${obj.name}) overlaps no_print region "${region.name ?? ""}"`,
          ).toBe(false);
        }
      }
    }
  });

  it("places FLe flag non-print wrap tail on the feed trailing edge matching backend tails (R-09)", async () => {
    const loader = createDiskLoader();
    const doc = await loader.loadDocument("cable-fle-flag-21x45");
    expect(doc.canvas.width_mm).toBeCloseTo(44.87, 2);
    expect(doc.canvas.height_mm).toBeCloseTo(17.92, 2);
    expect(doc.canvas.label_shape).toEqual({
      kind: "flag",
      tails: { trailing_mm: 40, trailing_width_mm: 7 },
      folds: [
        { position_axis: "cross", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
    });
    const tail = doc.guide_regions.find((r) => r.name === "非打印绕线尾");
    expect(tail).toBeDefined();
    expect(tail?.no_print).toBe(true);
    expect(tail?.x_mm).toBeCloseTo(44.87, 2);
    expect(tail?.y_mm).toBeCloseTo((17.92 - 7) / 2, 2);
    expect(tail?.width_mm).toBe(40);
    expect(tail?.height_mm).toBe(7);

    const foldGuide = doc.guide_regions.find((r) => r.name === "水平折痕");
    expect(foldGuide?.no_print).toBeUndefined();
  });

  it("re-lays out glasses tag template with feed-axis horizontal fold and 180-deg inverted back panel (R-02)", async () => {
    const loader = createDiskLoader();
    const doc = await loader.loadDocument("storage-glasses-35x21");
    expect(doc.canvas.orientation).toBe("portrait");
    expect(doc.canvas.width_mm).toBeCloseTo(32, 2);
    expect(doc.canvas.height_mm).toBeCloseTo(15.16, 2);
    expect(doc.canvas.label_shape).toEqual({
      kind: "glasses",
      corner_radius_mm: 1.2,
      folds: [
        { position_axis: "feed", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
    });
    expect(doc.guide_regions.some((r) => r.name === "中桥折叠区")).toBe(false);
    expect(doc.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);

    const foldY = doc.canvas.height_mm / 2;
    const frontTexts = doc.objects.filter(
      (o) => o.type === "text" && o.y_mm + o.height_mm <= foldY,
    );
    const backTexts = doc.objects.filter((o) => o.type === "text" && o.y_mm >= foldY);
    expect(frontTexts.length).toBeGreaterThanOrEqual(1);
    expect(backTexts.length).toBeGreaterThanOrEqual(1);
    expect(frontTexts.every((o) => o.rotation_deg === 0)).toBe(true);
    expect(backTexts.every((o) => o.rotation_deg === 180)).toBe(true);
  });

  it("marks non-print guide_regions with no_print: true and reconciles wizard fallback geometry across special templates", async () => {
    const loader = createDiskLoader();

    // CD/DVD 58dia: circular center_hole handles masking; no duplicate square guide_region
    const cd = await loader.loadDocument("archive-cd-58dia");
    expect(cd.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
    expect(cd.guide_regions).toEqual([]);

    // Wristband: tails live in label_shape.tails; in-canvas edge markers are display-only
    const wb = await loader.loadDocument("office-wristband-25x254");
    expect(wb.canvas.label_shape).toEqual({
      kind: "wristband",
      tails: { leading_mm: 80.01, trailing_mm: 35.98 },
    });
    expect(wb.guide_regions).toHaveLength(2);
    expect(wb.guide_regions.every((r) => r.no_print !== true)).toBe(true);

    // Self-laminating: laminate_zone drives masking; guide_region is display-only
    const sl = await loader.loadDocument("cable-selflam-24");
    expect(sl.canvas.label_shape?.kind).toBe("self_laminating");
    expect(sl.canvas.label_shape?.laminate_zone).toBeDefined();
    expect(sl.guide_regions.find((r) => r.name === "透明覆膜区")?.no_print).toBeUndefined();

    // RFID: keepout_zones[0] carries enforcement: "warn"; guide_region is display-only
    const rfid = await loader.loadDocument("asset-rfid-100x50");
    expect(rfid.canvas.label_shape?.kind).toBe("rectangular");
    expect(rfid.canvas.label_shape?.keepout_zones?.[0]?.kind).toBe("rfid_inlay");
    expect(rfid.guide_regions.find((r) => r.name === "RFID 芯片禁压区")?.no_print).toBeUndefined();

    // Price tag
    const pt = await loader.loadDocument("storage-pricetag-57x26");
    expect(pt.canvas.label_shape).toEqual({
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

    // Self-expiring: no fabricated keepout_zones or color-change guide region
    const se = await loader.loadDocument("office-visitor-47x71");
    expect(se.canvas.label_shape).toEqual({ kind: "self_expiring" });
    expect(se.guide_regions).toEqual([]);

    // Reconciled Epson Z900 die-cut fallback dimensions (354x354 and 538x354 @ 360 dpi)
    const epsonRound = await loader.loadDocument("expiry-round-25");
    expect(epsonRound.canvas.width_mm).toBeCloseTo(24.98, 2);
    expect(epsonRound.canvas.height_mm).toBeCloseTo(24.98, 2);
    expect(epsonRound.canvas.dpi).toBe(360);
    expect(Math.round((epsonRound.canvas.width_mm * 360) / 25.4)).toBe(354);
    expect(Math.round((epsonRound.canvas.height_mm * 360) / 25.4)).toBe(354);

    const epsonOval = await loader.loadDocument("home-oval-38x25");
    expect(epsonOval.canvas.width_mm).toBeCloseTo(37.96, 2);
    expect(epsonOval.canvas.height_mm).toBeCloseTo(24.98, 2);
    expect(epsonOval.canvas.dpi).toBe(360);
    expect(Math.round((epsonOval.canvas.width_mm * 360) / 25.4)).toBe(538);
    expect(Math.round((epsonOval.canvas.height_mm * 360) / 25.4)).toBe(354);

    const folder = await loader.loadDocument("archive-folder-18");
    expect(folder.canvas.width_mm).toBeCloseTo(60, 2);
    expect(folder.canvas.height_mm).toBeCloseTo(15.24, 2);
    expect(folder.canvas.dpi).toBe(300);
    expect(folder.canvas.label_shape).toEqual({
      kind: "folder",
      folds: [
        { position_axis: "cross", position_ratio: 0.5, style: "fold", invert_back_panel: true },
      ],
    });
  });

  it("R3-9: finds renamed templates by both their previous full names and current names", () => {
    const cases: ReadonlyArray<readonly [string, string]> = [
      ["热缩套管标", "cable-hse-tube-12"],
      ["热缩套管", "cable-hse-tube-12"],
      ["热缩管标", "cable-hse-tube-12"],
      ["预切旗帜标", "cable-fle-flag-21x45"],
      ["预切旗帜", "cable-fle-flag-21x45"],
      ["模切旗帜标", "cable-fle-flag-21x45"],
      ["周转箱连号", "storage-crate-24"],
      ["周转箱流水号", "storage-crate-24"],
      ["眼镜吊牌标", "storage-glasses-35x21"],
      ["眼镜吊牌", "storage-glasses-35x21"],
      ["眼镜标签", "storage-glasses-35x21"],
    ];
    for (const [query, expectedId] of cases) {
      const hits = listUnifiedTemplates({ includeSpecialMedia: true, query }).map((m) => m.id);
      expect(hits, `unified search for "${query}" should match ${expectedId}`).toContain(
        expectedId,
      );
    }
  });
});
