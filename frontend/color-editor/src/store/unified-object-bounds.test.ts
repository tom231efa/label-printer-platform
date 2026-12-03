import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { createUnifiedObject } from "./unified-document-slice.ts";
import {
  computeObjectOccupiedBoundsMm,
  computeRotatedBoxBoundsMm,
  getObjectOccupiedExtentOnAxisMm,
  resolveObjectOccupiedGeometryForShapeChecks,
} from "./unified-object-bounds.ts";
import { computeAutoFitTextLayout } from "./unified-text-autofit.ts";

describe("unified-object-bounds (Principle 4 single source of truth)", () => {
  it("uses exact analytical extents for rotated circles and ellipses rather than corner boxes", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 24,
      dpi: 300,
    });
    const circle = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 5,
      y_mm: 7,
      width_mm: 8,
      height_mm: 8,
      rotation_deg: 45,
    });
    const bounds = computeObjectOccupiedBoundsMm(circle);
    expect(bounds.left).toBeCloseTo(5, 4);
    expect(bounds.right).toBeCloseTo(13, 4);
    expect(bounds.top).toBeCloseTo(7, 4);
    expect(bounds.bottom).toBeCloseTo(15, 4);
    expect(bounds.widthMm).toBeCloseTo(8, 4);
    expect(bounds.heightMm).toBeCloseTo(8, 4);

    const ellipse = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 10,
      y_mm: 6,
      width_mm: 14,
      height_mm: 6,
      rotation_deg: 45,
    });
    const eb = computeObjectOccupiedBoundsMm(ellipse);
    const expectedR = Math.hypot(7 * Math.SQRT1_2, 3 * Math.SQRT1_2);
    expect(eb.widthMm).toBeCloseTo(expectedR * 2, 4);
    expect(eb.heightMm).toBeCloseTo(expectedR * 2, 4);

    const xExt = getObjectOccupiedExtentOnAxisMm(eb, "x");
    const yExt = getObjectOccupiedExtentOnAxisMm(eb, "y");
    expect(xExt).toEqual({ min: eb.left, max: eb.right, span: eb.widthMm });
    expect(yExt).toEqual({ min: eb.top, max: eb.bottom, span: eb.heightMm });
  });

  it("uses rotated corner bounds for rectangles and non-ellipse objects", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 30,
      dpi: 300,
    });
    const rect = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 10,
      y_mm: 5,
      width_mm: 8,
      height_mm: 8,
      rotation_deg: 45,
    });
    const b = computeObjectOccupiedBoundsMm(rect);
    expect(b.widthMm).toBeCloseTo(8 * Math.SQRT2, 4);
    expect(b.heightMm).toBeCloseTo(8 * Math.SQRT2, 4);
  });

  it("includes text stroke, shadow, blur, and monochrome effects and reuses precomputedTextExtents", () => {
    for (const colorMode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 60,
        heightMm: 24,
        dpi: 300,
      });
      const text = createUnifiedObject("text", doc, {
        content: "HELLO",
        x_mm: 10,
        y_mm: 6,
        width_mm: 14,
        height_mm: 6,
        font_size_mm: 6,
        text_box_mode: "free_size",
        fix_frame_size: false,
        ...(colorMode === "monochrome"
          ? {
              mono_effect: "shadow",
              mono_shadow: true,
              mono_shadow_x_mm: 1.5,
              mono_shadow_y_mm: 1.2,
            }
          : {
              color_deco: {
                style: "shadow_outline",
                stroke_color: "#000000",
                stroke_width_mm: 0.8,
                shadow_color: "#000000",
                shadow_offset_x_mm: 1.4,
                shadow_offset_y_mm: 1.1,
                shadow_blur_mm: 0.6,
                shadow_opacity: 0.8,
              },
            }),
      });

      const base = computeRotatedBoxBoundsMm(text);
      const occ = computeObjectOccupiedBoundsMm(text, { dpi: 300, colorMode });
      expect(occ.right).toBeGreaterThan(base.right);
      expect(occ.bottom).toBeGreaterThan(base.bottom);

      const regionGeom = resolveObjectOccupiedGeometryForShapeChecks(text, { dpi: 300, colorMode });
      expect(regionGeom.hasExpandedEffects).toBe(true);
      expect(regionGeom.boxForRegionCheck.rotation_deg).toBe(0);
      expect(regionGeom.boxForRegionCheck.x_mm).toBeCloseTo(occ.left, 4);
      expect(regionGeom.boxForRegionCheck.width_mm).toBeCloseTo(occ.widthMm, 4);
    }

    // Verify computeAutoFitTextLayout returns occupiedExtents matching computeObjectOccupiedBoundsMm
    const autoDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 24,
      dpi: 300,
    });
    const autoText = createUnifiedObject("text", autoDoc, {
      content: "AUTO",
      x_mm: 10,
      y_mm: 6,
      width_mm: 20,
      height_mm: 8,
      auto_fit: true,
      color_deco: {
        style: "outline",
        stroke_color: "#000000",
        stroke_width_mm: 0.6,
        shadow_color: "#000000",
        shadow_offset_x_mm: 0,
        shadow_offset_y_mm: 0,
        shadow_blur_mm: 0,
        shadow_opacity: 0,
      },
    });
    const fitted = computeAutoFitTextLayout(autoText, autoDoc.canvas, { colorMode: "full_color" });
    expect(fitted).not.toBeNull();
    if (!fitted) throw new Error("expected auto-fit layout");
    const resolvedObj = { ...autoText, ...fitted };
    const fromPre = computeObjectOccupiedBoundsMm(resolvedObj, {
      precomputedTextExtents: fitted.occupiedExtents,
    });
    const fromDirect = computeObjectOccupiedBoundsMm(resolvedObj, {
      dpi: autoDoc.canvas.dpi,
      colorMode: "full_color",
    });
    expect(fromPre.left).toBeCloseTo(fromDirect.left, 2);
    expect(fromPre.right).toBeCloseTo(fromDirect.right, 2);
    expect(fromPre.top).toBeCloseTo(fromDirect.top, 2);
    expect(fromPre.bottom).toBeCloseTo(fromDirect.bottom, 2);
  });

  it("preserves exact rotated circle/ellipse proxy in resolveObjectOccupiedGeometryForShapeChecks", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 24,
      dpi: 300,
    });
    const circle = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 10,
      y_mm: 6,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 45,
    });
    const geom = resolveObjectOccupiedGeometryForShapeChecks(circle);
    expect(geom.hasExpandedEffects).toBe(false);
    expect(geom.boxForRegionCheck).toBe(circle);
  });
});
