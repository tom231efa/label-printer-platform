import { describe, expect, it } from "vitest";
import { createDefaultDocument } from "../model/index.ts";
import {
  computeDocumentExportGeometry,
  computeFitViewport,
  computeRulerTicks,
  getEffectiveBleedMm,
  mmToStagePx,
  ptToStagePx,
  stagePxToMm,
} from "./coordinates.ts";
import { computeCroppedSourceRect, computeImageFitDrawMapping } from "./image-processing.ts";

describe("canvas coordinates and export geometry", () => {
  it("converts mm, pt, and stage px accurately", () => {
    expect(mmToStagePx(10, 4)).toBe(40);
    expect(stagePxToMm(40, 4)).toBe(10);
    expect(ptToStagePx(72, 4)).toBeCloseTo(25.4 * 4, 5);
  });

  it("computes overprint bleed edges per roll width and orientation", () => {
    const roll50 = createDefaultDocument({ widthMm: 50, lengthMm: 85, orientation: "horizontal" });
    expect(getEffectiveBleedMm(roll50)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });

    const roll19H = createDefaultDocument({ widthMm: 19, lengthMm: 60, orientation: "horizontal" });
    const bleed19H = getEffectiveBleedMm(roll19H);
    expect(bleed19H.top).toBeCloseTo(0.508, 4);
    expect(bleed19H.bottom).toBeCloseTo(0.508, 4);
    expect(bleed19H.left).toBe(0);
    expect(bleed19H.right).toBe(0);

    const roll19V = createDefaultDocument({ widthMm: 19, lengthMm: 60, orientation: "vertical" });
    const bleed19V = getEffectiveBleedMm(roll19V);
    expect(bleed19V.left).toBeCloseTo(0.508, 4);
    expect(bleed19V.right).toBeCloseTo(0.508, 4);
    expect(bleed19V.top).toBe(0);

    const ql = createDefaultDocument({ colorMode: "bicolor_black_red", lengthMm: 100 });
    expect(getEffectiveBleedMm(ql)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
  });

  it("matches model-layer target export pixel sizes for VC-500W and QL bicolor", () => {
    const vc50 = createDefaultDocument({ widthMm: 50, lengthMm: 85, orientation: "horizontal" });
    const g50 = computeDocumentExportGeometry(vc50);
    expect(g50.exportWidthPx).toBe(1071);
    expect(g50.exportHeightPx).toBe(640);
    expect(g50.baseDpi).toBe(320);
    expect(g50.offsetXpx).toBe(0);
    expect(g50.offsetYpx).toBeGreaterThan(0);

    const vc9 = createDefaultDocument({ widthMm: 9, lengthMm: 50, orientation: "vertical" });
    const g9 = computeDocumentExportGeometry(vc9);
    expect(g9.exportWidthPx).toBe(132);
    expect(g9.exportHeightPx).toBe(630);

    // Custom dynamic resolution from printer config
    const gCustom = computeDocumentExportGeometry(vc50, {
      resolution: { crosswebDpi: 313, lpi: 310 },
    });
    expect(gCustom.exportHeightPx).toBe(Math.floor(313 * 2));
    expect(gCustom.baseDpi).toBe(313);

    const qlH = createDefaultDocument({
      colorMode: "bicolor_black_red",
      lengthMm: 100,
      orientation: "horizontal",
    });
    const gqlH = computeDocumentExportGeometry(qlH);
    expect(gqlH.exportWidthPx).toBe(1181);
    expect(gqlH.exportHeightPx).toBe(696);

    const qlV = createDefaultDocument({
      colorMode: "bicolor_black_red",
      lengthMm: 100,
      orientation: "vertical",
    });
    const gqlV = computeDocumentExportGeometry(qlV);
    expect(gqlV.exportWidthPx).toBe(696);
    expect(gqlV.exportHeightPx).toBe(1181);

    const gql2H = computeDocumentExportGeometry(qlH, { printablePins: 697 });
    expect(gql2H.exportWidthPx).toBe(1181);
    expect(gql2H.exportHeightPx).toBe(697);

    const gql2V = computeDocumentExportGeometry(qlV, { printablePins: 697 });
    expect(gql2V.exportWidthPx).toBe(697);
    expect(gql2V.exportHeightPx).toBe(1181);
  });

  it("computes fit viewport and non-colliding ruler ticks across zoom levels", () => {
    const doc = createDefaultDocument({ widthMm: 50, lengthMm: 85 });
    const fit = computeFitViewport({
      doc,
      containerWidth: 800,
      containerHeight: 500,
      pxPerMm: 4,
      rulerThicknessPx: 24,
    });
    expect(fit.zoom).toBeGreaterThan(1);
    expect(fit.zoom).toBeLessThanOrEqual(8);
    expect(fit.panX).toBeGreaterThan(24);
    expect(fit.panY).toBeGreaterThan(24);

    const zoomedOut = computeRulerTicks(0, 100, 4, 0.25);
    const zoomedIn = computeRulerTicks(0, 20, 4, 4);
    expect(zoomedOut.majorStepMm).toBeGreaterThan(zoomedIn.majorStepMm);
    expect(zoomedIn.ticks.some((t) => t.major && t.mm === 0)).toBe(true);
  });

  it("computes image crop and cover/contain/stretch mappings accurately", () => {
    const crop = computeCroppedSourceRect(1000, 500, { x: 0.1, y: 0.2, w: 0.5, h: 0.5 });
    expect(crop).toEqual({ sx: 100, sy: 100, sw: 500, sh: 250 });

    const stretch = computeImageFitDrawMapping(
      1000,
      500,
      { x: 0, y: 0, w: 1, h: 1 },
      200,
      200,
      "stretch",
    );
    expect(stretch).toEqual({ sx: 0, sy: 0, sw: 1000, sh: 500, dx: 0, dy: 0, dw: 200, dh: 200 });

    const cover = computeImageFitDrawMapping(
      1000,
      500,
      { x: 0, y: 0, w: 1, h: 1 },
      200,
      200,
      "cover",
    );
    expect(cover.sx).toBeCloseTo(250, 5);
    expect(cover.sw).toBeCloseTo(500, 5);
    expect(cover.dw).toBe(200);
    expect(cover.dh).toBe(200);

    const contain = computeImageFitDrawMapping(
      1000,
      500,
      { x: 0, y: 0, w: 1, h: 1 },
      200,
      200,
      "contain",
    );
    expect(contain.dw).toBe(200);
    expect(contain.dh).toBe(100);
    expect(contain.dy).toBe(50);
  });
});
