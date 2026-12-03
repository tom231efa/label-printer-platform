// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { createPageFrameSpec } from "../assets/unified-frames.ts";
import { collectExportBoundsWarnings } from "../canvas/export/unified-bounds-warnings.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import {
  createDefaultUnifiedDocument,
  isPointInsideResolvedOutline,
  type LabelShape,
  MIN_PAGE_FRAME_SPAN_MM,
  resolveLabelShapeCanvasGeometry,
  resolvePageFrameBoxMm,
} from "../model/index.ts";
import { createUnifiedObject } from "../store/index.ts";

function sampleContourPerimeter(box: {
  xMm: number;
  yMm: number;
  widthMm: number;
  heightMm: number;
}): Array<{ xMm: number; yMm: number }> {
  const cx = box.xMm + box.widthMm / 2;
  const cy = box.yMm + box.heightMm / 2;
  const rx = box.widthMm / 2;
  const ry = box.heightMm / 2;
  const pts: Array<{ xMm: number; yMm: number }> = [];
  for (let i = 0; i < 360; i++) {
    const a = (i / 360) * Math.PI * 2;
    pts.push({ xMm: cx + rx * Math.cos(a), yMm: cy + ry * Math.sin(a) });
  }
  return pts;
}

describe("R3C Should-Fix 8: asymmetric-margin contour page frames stay inside outline or return null + warn", () => {
  it("QL 24 mm round with left margin 9 mm + inset 1 mm computes a feasible round contour strictly inside outline & printable area", () => {
    const spanMm = (236 * 25.4) / 300; // ~19.9813 mm (QL 24dia printable span)
    const roundShape: LabelShape = { kind: "round" };
    const margins = { top: 0, right: 0, bottom: 0, left: 9 };
    const box = resolvePageFrameBoxMm({
      widthMm: spanMm,
      heightMm: spanMm,
      marginsMm: margins,
      labelShape: roundShape,
      orientation: "landscape",
      insetMm: 1,
      frameId: "dotted",
    });

    expect(box).not.toBeNull();
    expect(box!.contour).toBe("round");
    expect(box!.widthMm).toBeGreaterThanOrEqual(MIN_PAGE_FRAME_SPAN_MM);
    expect(box!.heightMm).toBeGreaterThanOrEqual(MIN_PAGE_FRAME_SPAN_MM);
    // Must stay inside remaining inset printable rect [10, spanMm - 1] x [1, spanMm - 1]
    expect(box!.xMm).toBeGreaterThanOrEqual(10 - 1e-4);
    expect(box!.xMm + box!.widthMm).toBeLessThanOrEqual(spanMm - 1 + 1e-4);
    expect(box!.yMm).toBeGreaterThanOrEqual(1 - 1e-4);
    expect(box!.yMm + box!.heightMm).toBeLessThanOrEqual(spanMm - 1 + 1e-4);

    // Every single perimeter point must lie strictly inside the 24 mm round outline
    const geom = resolveLabelShapeCanvasGeometry(roundShape, {
      widthMm: spanMm,
      heightMm: spanMm,
      orientation: "landscape",
    });
    const pts = sampleContourPerimeter(box!);
    for (const pt of pts) {
      expect(isPointInsideResolvedOutline(pt, geom.outline, 1e-4)).toBe(true);
    }

    // Status bar & export should NOT report page_frame_outline_overflow
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: spanMm,
      heightMm: spanMm,
      dpi: 300,
    });
    doc.canvas.margins_mm = margins;
    doc.canvas.label_shape = roundShape;
    doc.page_frame = createPageFrameSpec("dotted", "monochrome", { insetMm: 1, strokeScale: 1 });
    const issues = collectDocumentIssues(doc, { labelShape: roundShape });
    expect(issues.some((i) => i.code === "page_frame_outline_overflow")).toBe(false);
    expect(issues.some((i) => i.code === "page_frame_no_feasible_contour")).toBe(false);
  });

  it("38.1 x 25.4 mm oval with top margin 12 mm + inset 1 mm computes a feasible oval contour strictly inside outline & printable area", () => {
    const ovalShape: LabelShape = { kind: "oval" };
    const margins = { top: 12, right: 0, bottom: 0, left: 0 };
    const box = resolvePageFrameBoxMm({
      widthMm: 38.1,
      heightMm: 25.4,
      marginsMm: margins,
      labelShape: ovalShape,
      orientation: "landscape",
      insetMm: 1,
      frameId: "dotted",
    });

    expect(box).not.toBeNull();
    expect(box!.contour).toBe("oval");
    expect(box!.widthMm).toBeGreaterThanOrEqual(MIN_PAGE_FRAME_SPAN_MM);
    expect(box!.heightMm).toBeGreaterThanOrEqual(MIN_PAGE_FRAME_SPAN_MM);
    // Must stay inside remaining inset printable rect [1, 37.1] x [13, 24.4]
    expect(box!.xMm).toBeGreaterThanOrEqual(1 - 1e-4);
    expect(box!.xMm + box!.widthMm).toBeLessThanOrEqual(37.1 + 1e-4);
    expect(box!.yMm).toBeGreaterThanOrEqual(13 - 1e-4);
    expect(box!.yMm + box!.heightMm).toBeLessThanOrEqual(24.4 + 1e-4);

    const geom = resolveLabelShapeCanvasGeometry(ovalShape, {
      widthMm: 38.1,
      heightMm: 25.4,
      orientation: "landscape",
    });
    for (const pt of sampleContourPerimeter(box!)) {
      expect(isPointInsideResolvedOutline(pt, geom.outline, 1e-4)).toBe(true);
    }

    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 38.1,
      heightMm: 25.4,
      dpi: 300,
    });
    doc.canvas.margins_mm = margins;
    doc.canvas.label_shape = ovalShape;
    doc.page_frame = createPageFrameSpec("dotted", "monochrome", { insetMm: 1, strokeScale: 1 });
    const issues = collectDocumentIssues(doc, { labelShape: ovalShape });
    expect(issues.some((i) => i.code === "page_frame_outline_overflow")).toBe(false);
    expect(issues.some((i) => i.code === "page_frame_no_feasible_contour")).toBe(false);
  });

  it("returns null and emits warning when asymmetric margins leave no feasible contour inside round/oval outline", () => {
    const spanMm = (236 * 25.4) / 300;
    const roundShape: LabelShape = { kind: "round" };
    // Corner box [17.5, 19.98] x [17.5, 19.98] lies completely outside circle radius ~9.99 around (9.99, 9.99)
    const cornerMargins = { top: 17.5, right: 0, bottom: 0, left: 17.5 };
    expect(
      resolvePageFrameBoxMm({
        widthMm: spanMm,
        heightMm: spanMm,
        marginsMm: cornerMargins,
        labelShape: roundShape,
        orientation: "landscape",
        insetMm: 0,
        frameId: "dotted",
      }),
    ).toBeNull();

    // Narrow strip leaving < MIN_PAGE_FRAME_SPAN_MM feasible diameter
    const thinMargins = { top: 0, right: 0, bottom: 0, left: spanMm - 0.8 };
    expect(
      resolvePageFrameBoxMm({
        widthMm: spanMm,
        heightMm: spanMm,
        marginsMm: thinMargins,
        labelShape: roundShape,
        orientation: "landscape",
        insetMm: 0,
        frameId: "dotted",
      }),
    ).toBeNull();

    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: spanMm,
      heightMm: spanMm,
      dpi: 300,
    });
    doc.canvas.margins_mm = cornerMargins;
    doc.canvas.label_shape = roundShape;
    doc.page_frame = createPageFrameSpec("dotted", "monochrome", { insetMm: 0, strokeScale: 1 });

    const issues = collectDocumentIssues(doc, { labelShape: roundShape });
    expect(issues.some((i) => i.code === "page_frame_no_feasible_contour")).toBe(true);
    const warnings = collectExportBoundsWarnings(doc, { labelShape: roundShape });
    expect(warnings.some((w) => w.includes("边框"))).toBe(true);
  });
});

describe("R3C Should-Fix 8: CD/DVD 22 mm center-hole intersection uses real object shapes", () => {
  const cdShape: LabelShape = {
    kind: "round",
    center_hole: { diameter_mm: 22 },
  };

  function makeCdDoc() {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      dpi: 300,
    });
    doc.canvas.label_shape = cdShape;
    doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    return doc;
  }

  it("solid circle 0.556 mm clear of 22 mm center hole (square bbox corner inside hole) does NOT warn; overlapping circle warns", () => {
    const doc = makeCdDoc();
    // CD center (29, 29), hole R = 11 mm. Solid circle r = 7 mm at 45 deg diagonal:
    // center distance = 11 + 7 + 0.556 = 18.556 mm -> dx = dy = 13.1211 mm
    // Square bbox corner is at distance hypot(6.121, 6.121) = 8.656 mm < 11 mm!
    const r = 7;
    const distClear = 11 + r + 0.556;
    const offsetClear = distClear / Math.SQRT2;
    const clearCircle = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      x_mm: 29 - offsetClear - r,
      y_mm: 29 - offsetClear - r,
      width_mm: r * 2,
      height_mm: r * 2,
      fill_pattern: "solid",
      fill_color: "#000000",
      stroke_width_mm: 0,
    });
    doc.objects.push(clearCircle);

    const clearIssues = collectDocumentIssues(doc, { labelShape: cdShape });
    expect(
      clearIssues.some(
        (i) => i.code === "center_hole_overflow" && i.targetObjectId === clearCircle.id,
      ),
    ).toBe(false);

    // Move inward so circle penetrates 22 mm center hole by 0.15 mm
    const distHit = 11 + r - 0.15;
    const offsetHit = distHit / Math.SQRT2;
    clearCircle.x_mm = 29 - offsetHit - r;
    clearCircle.y_mm = 29 - offsetHit - r;
    const hitIssues = collectDocumentIssues(doc, { labelShape: cdShape });
    expect(
      hitIssues.some(
        (i) => i.code === "center_hole_overflow" && i.targetObjectId === clearCircle.id,
      ),
    ).toBe(true);
  });

  it("rotated solid ellipse, hollow ring around hole, rounded rect, and polygon all use true shape vs 22 mm center hole", () => {
    const doc = makeCdDoc();

    // 1. Hollow ring completely surrounding the 22 mm hole (outer R=20, stroke=1.5 -> inner R=18.5 > 11)
    const outerRing = createUnifiedObject("shape", doc, {
      id: "cd-outer-ring",
      shape_kind: "ellipse",
      x_mm: 9,
      y_mm: 9,
      width_mm: 40,
      height_mm: 40,
      fill_pattern: "none",
      stroke_color: "#000000",
      stroke_width_mm: 1.5,
    });

    // 2. Rotated solid ellipse (14x6 mm rotated 45 deg): semi-axes 7 and 3.
    // Along minor axis toward CD center (45 deg), distance from center is 3 mm, so placing center
    // at distance 11 + 3 + 0.5 = 14.5 mm along (+1, +1)/sqrt(2) leaves 0.5 mm clearance (while bbox hits hole!).
    const ellDist = 11 + 3 + 0.5;
    const ellOff = ellDist / Math.SQRT2;
    const clearEllipse = createUnifiedObject("shape", doc, {
      id: "cd-clear-ellipse",
      shape_kind: "ellipse",
      x_mm: 29 + ellOff - 7,
      y_mm: 29 + ellOff - 3,
      width_mm: 14,
      height_mm: 6,
      rotation_deg: -45,
      fill_pattern: "solid",
      fill_color: "#000000",
      stroke_width_mm: 0,
    });

    // 3. Rounded rectangle (14x14 mm, radius 6 mm) at 45 deg diagonal:
    // Corner arc center is (hx-r, hy-r) = (1, 1) from rect center, radius 6 mm.
    // Effective diagonal reach = sqrt(2) + 6 = 7.414 mm (vs square corner 7*sqrt(2) = 9.899 mm).
    // At center dist 11 + 7.414 + 0.4 = 18.814 mm -> rounded rect clears hole while square bbox hits!
    const rrDist = 11 + Math.SQRT2 + 6 + 0.4;
    const rrOff = rrDist / Math.SQRT2;
    const clearRoundedRect = createUnifiedObject("shape", doc, {
      id: "cd-clear-rrect",
      shape_kind: "rect",
      x_mm: 29 - rrOff - 7,
      y_mm: 29 + rrOff - 7,
      width_mm: 14,
      height_mm: 14,
      radius_mm: 6,
      fill_pattern: "solid",
      fill_color: "#000000",
      stroke_width_mm: 0,
    });

    // 4. Diamond (4-sided polygon) at 45 deg diagonal: edges cut across corners cleanly
    // Diamond vertices at (±7, 0), (0, ±7) -> diagonal distance from center to edge = 7/sqrt(2) = 4.95 mm
    // Place center at distance 11 + 4.95 + 0.5 = 16.45 mm -> diamond clears hole while bbox hits!
    const diaDist = 11 + 7 / Math.SQRT2 + 0.5;
    const diaOff = diaDist / Math.SQRT2;
    const clearDiamond = createUnifiedObject("shape", doc, {
      id: "cd-clear-diamond",
      shape_kind: "polygon",
      sides: 4,
      star: false,
      x_mm: 29 + diaOff - 7,
      y_mm: 29 - diaOff - 7,
      width_mm: 14,
      height_mm: 14,
      fill_pattern: "solid",
      fill_color: "#000000",
      stroke_width_mm: 0,
    });

    // 5. Hollow ring whose stroke band DOES intersect the 22 mm hole (outer R=12, stroke=2 -> inner R=10 < 11)
    const hittingRing = createUnifiedObject("shape", doc, {
      id: "cd-hitting-ring",
      shape_kind: "ellipse",
      x_mm: 17,
      y_mm: 17,
      width_mm: 24,
      height_mm: 24,
      fill_pattern: "none",
      stroke_color: "#000000",
      stroke_width_mm: 2,
    });

    doc.objects.push(outerRing, clearEllipse, clearRoundedRect, clearDiamond, hittingRing);
    const issues = collectDocumentIssues(doc, { labelShape: cdShape });
    const holeIds = new Set(
      issues.filter((i) => i.code === "center_hole_overflow").map((i) => i.targetObjectId),
    );

    expect(holeIds.has(outerRing.id)).toBe(false);
    expect(holeIds.has(clearEllipse.id)).toBe(false);
    expect(holeIds.has(clearRoundedRect.id)).toBe(false);
    expect(holeIds.has(clearDiamond.id)).toBe(false);
    expect(holeIds.has(hittingRing.id)).toBe(true);
  });
});
