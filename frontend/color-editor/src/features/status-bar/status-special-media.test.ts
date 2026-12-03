import { describe, expect, it } from "vitest";
import { collectExportBoundsWarnings } from "../../canvas/export/unified-bounds-warnings.ts";
import {
  createDefaultUnifiedDocument,
  type LabelShape,
  type UnifiedColorMode,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  createUnifiedObject,
  resolveEffectiveAutoFitTextObject,
  resolveUnifiedSafeAreaBoxMm,
} from "../../store/index.ts";
import { aggregateStatusIssues, collectDocumentIssues } from "./status-issues.ts";

const EPSON_Z5000_24_SELF_LAM_SHAPE: LabelShape = {
  kind: "self_laminating",
  laminate_zone: {
    region: { cross_start_mm: 5.1 },
    outside_printable: false,
  },
};

const EPSON_Z5000_24_SELF_LAM_PROFILE: PrintModeProfile = {
  id: "fast",
  label: "高速",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 240,
  min_length_dots: 1,
  max_length_dots: 11811,
  margin_dots: 0,
  min_margin_dots: 0,
  max_margin_dots: 0,
  tape_width_mm: 24,
  cross_min_margin_mm: 1.84,
  media_shape: "self_laminating",
  label_shape: EPSON_Z5000_24_SELF_LAM_SHAPE,
};

const EPSON_Z5000_CAPS: PrintCapabilities = {
  adapter: "epson_labelworks",
  model: "LW-Z5000",
  native: true,
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0, cross_min_mm: 1.84 },
  },
};

describe("special-media unprintable zones: effect-aware checks, auto-fit white zone, and per-object reporting", () => {
  it("Epson LW-Z5000 24mm self-laminating: H at y=1.4mm with 8mm downward mono shadow triggers laminate_zone_overflow without duplicate margin_overflow", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 300,
      marginPreset: "none",
    });
    doc.canvas.label_shape = EPSON_Z5000_24_SELF_LAM_SHAPE;

    const text = createUnifiedObject("text", doc, {
      content: "H",
      font_size_mm: 2,
      x_mm: 10,
      y_mm: 1.4,
      width_mm: 3,
      height_mm: 2.2,
      text_box_mode: "free_size",
      mono_effect: "none",
      mono_shadow: false,
    });
    doc.objects.push(text);

    // Without shadow: strictly inside white zone [0..5.1 mm] -> 0 warnings
    expect(
      collectDocumentIssues(doc, {
        capabilities: EPSON_Z5000_CAPS,
        profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
        labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
      }),
    ).toHaveLength(0);
    expect(
      collectExportBoundsWarnings(doc, {
        capabilities: EPSON_Z5000_CAPS,
        profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
        labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
      }),
    ).toEqual([]);

    // With 8 mm downward monochrome shadow -> shadow falls into laminate zone (y > 5.1 mm)
    text.mono_effect = "shadow";
    text.mono_shadow = true;
    text.mono_shadow_x_mm = 0;
    text.mono_shadow_y_mm = 8;

    const issues = collectDocumentIssues(doc, {
      capabilities: EPSON_Z5000_CAPS,
      profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
      labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
    });
    expect(issues.map((i) => i.code)).toEqual(["laminate_zone_overflow"]);
    expect(issues[0]?.targetObjectId).toBe(text.id);

    const exportWarnings = collectExportBoundsWarnings(doc, {
      capabilities: EPSON_Z5000_CAPS,
      profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
      labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
    });
    expect(exportWarnings).toContain("对象落入透明覆膜区");
    expect(exportWarnings).not.toContain("对象超出边距");
  });

  it("auto-fit uses true printable white zone on self-laminating media (landscape and portrait)", () => {
    for (const orientation of ["landscape", "portrait"] as const) {
      const widthMm = orientation === "landscape" ? 60 : 20.32;
      const heightMm = orientation === "landscape" ? 20.32 : 60;
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm,
        heightMm,
        dpi: 300,
        orientation,
        marginPreset: "none",
      });
      doc.canvas.label_shape = EPSON_Z5000_24_SELF_LAM_SHAPE;

      const safe = resolveUnifiedSafeAreaBoxMm(
        doc,
        EPSON_Z5000_CAPS,
        EPSON_Z5000_24_SELF_LAM_PROFILE,
      );
      if (orientation === "landscape") {
        expect(safe.y_mm).toBeCloseTo(0, 3);
        expect(safe.height_mm).toBeCloseTo(5.1, 3);
      } else {
        // Portrait rotates tape 90° CW: laminate strip (cross 5.1..20.32) maps to x=0..15.22,
        // leaving the white printable strip at x=15.22..20.32 (width 5.1 mm).
        expect(safe.x_mm).toBeCloseTo(20.32 - 5.1, 3);
        expect(safe.width_mm).toBeCloseTo(5.1, 3);
      }

      const autoText = createUnifiedObject("text", doc, {
        content: "CABLE-01",
        text_box_mode: "free_size",
        auto_fit: true,
        x_mm: safe.x_mm,
        y_mm: safe.y_mm,
        width_mm: safe.width_mm,
        height_mm: safe.height_mm,
      });
      doc.objects.push(autoText);

      const solved = resolveEffectiveAutoFitTextObject(
        autoText,
        { ...doc.canvas, margins_mm: safe.guide },
        {
          colorMode: "monochrome",
          safeAreaMarginsMm: safe.guide,
          capabilities: EPSON_Z5000_CAPS,
          profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
        },
      );
      if (orientation === "landscape") {
        expect(solved.y_mm).toBeGreaterThanOrEqual(-0.05);
        expect(solved.y_mm + solved.height_mm).toBeLessThanOrEqual(5.1 + 0.05);
      } else {
        expect(solved.x_mm).toBeGreaterThanOrEqual(20.32 - 5.1 - 0.05);
        expect(solved.x_mm + solved.width_mm).toBeLessThanOrEqual(20.32 + 0.05);
      }

      const issues = collectDocumentIssues(doc, {
        capabilities: EPSON_Z5000_CAPS,
        profile: EPSON_Z5000_24_SELF_LAM_PROFILE,
        labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
      });
      expect(issues.filter((i) => i.code === "laminate_zone_overflow")).toHaveLength(0);
    }
  });

  it("reports every object in special-media unprintable zones individually and deduplicates by (code, targetObjectId)", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20.32,
      dpi: 300,
      marginPreset: "none",
    });
    doc.canvas.label_shape = EPSON_Z5000_24_SELF_LAM_SHAPE;

    const r1 = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 5,
      y_mm: 8,
      width_mm: 6,
      height_mm: 4,
    });
    doc.objects.push(r1);
    const r2 = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 20,
      y_mm: 9,
      width_mm: 6,
      height_mm: 4,
    });
    doc.objects.push(r2);
    const r3 = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      x_mm: 35,
      y_mm: 10,
      width_mm: 6,
      height_mm: 4,
    });
    doc.objects.push(r3);

    const issues = collectDocumentIssues(doc, { labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE });
    const lamIssues = issues.filter((i) => i.code === "laminate_zone_overflow");
    expect(lamIssues.map((i) => i.targetObjectId)).toEqual([r1.id, r2.id, r3.id]);

    const summary = aggregateStatusIssues({
      document: doc,
      labelShape: EPSON_Z5000_24_SELF_LAM_SHAPE,
    });
    const summaryLam = summary.items.filter((i) => i.code === "laminate_zone_overflow");
    expect(summaryLam.map((i) => i.targetObjectId)).toEqual([r1.id, r2.id, r3.id]);
  });

  it("detects text effects hitting round/oval outline, CD center hole, keepout zones, folds, multi-column gaps, and guide_regions for every object", () => {
    // 1. Color shadow/outline hitting keepout mask + duplicate keepout zone deduped per object
    for (const colorMode of [
      "full_color",
      "bicolor_black_red",
    ] as const satisfies readonly UnifiedColorMode[]) {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 60,
        heightMm: 30,
        dpi: 300,
        marginPreset: "none",
      });
      const shape: LabelShape = {
        kind: "hang_tag",
        keepout_zones: [
          { kind: "no_print", enforcement: "mask", rect: { feed_start_mm: 0, feed_end_mm: 10 } },
          { kind: "cutout", enforcement: "mask", rect: { feed_start_mm: 8, feed_end_mm: 12 } },
        ],
      };
      const t1 = createUnifiedObject("text", doc, {
        content: "A",
        font_size_mm: 4,
        x_mm: colorMode === "full_color" ? 13 : 12.2,
        y_mm: 10,
        width_mm: 5,
        height_mm: 5,
        text_box_mode: "free_size",
        color_deco:
          colorMode === "full_color"
            ? {
                style: "shadow",
                stroke_color: "#000000",
                stroke_width_mm: 0,
                shadow_color: "#000000",
                shadow_opacity: 0.8,
                shadow_blur_mm: 1,
                shadow_offset_x_mm: -4,
                shadow_offset_y_mm: 0,
              }
            : {
                style: "outline",
                stroke_color: "#D62828",
                stroke_width_mm: 1.2,
                shadow_color: "#000000",
                shadow_opacity: 0,
                shadow_blur_mm: 0,
                shadow_offset_x_mm: 0,
                shadow_offset_y_mm: 0,
              },
      });
      doc.objects.push(t1);
      const t2 = createUnifiedObject("shape", doc, {
        shape_kind: "rect",
        x_mm: 2,
        y_mm: 12,
        width_mm: 4,
        height_mm: 4,
      });
      doc.objects.push(t2);
      const issues = collectDocumentIssues(doc, { labelShape: shape }).filter(
        (i) => i.code === "keepout_mask_overflow",
      );
      expect(
        issues.map((i) => i.targetObjectId),
        `${colorMode} keepout mask`,
      ).toEqual([t1.id, t2.id]);
    }

    // 2. Two objects hitting CD center hole (one via shadow)
    const cdDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      dpi: 300,
      marginPreset: "none",
    });
    const cdShape: LabelShape = { kind: "round", center_hole: { diameter_mm: 22 } };
    const holeShadow = createUnifiedObject("text", cdDoc, {
      content: "H",
      font_size_mm: 3,
      x_mm: 27,
      y_mm: 13,
      width_mm: 4,
      height_mm: 3.5,
      text_box_mode: "free_size",
      mono_effect: "shadow",
      mono_shadow: true,
      mono_shadow_x_mm: 0,
      mono_shadow_y_mm: 5,
    });
    const holeRect = createUnifiedObject("shape", cdDoc, {
      shape_kind: "rect",
      x_mm: 26,
      y_mm: 26,
      width_mm: 6,
      height_mm: 6,
    });
    cdDoc.objects.push(holeShadow, holeRect);
    const holeIssues = collectDocumentIssues(cdDoc, { labelShape: cdShape }).filter(
      (i) => i.code === "center_hole_overflow",
    );
    expect(holeIssues.map((i) => i.targetObjectId)).toEqual([holeShadow.id, holeRect.id]);

    // 3. Two objects hitting multi-column gap (one via shadow)
    const mcDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 30,
      dpi: 300,
      orientation: "portrait",
      marginPreset: "none",
    });
    const mcShape: LabelShape = {
      kind: "rectangular",
      multi_column: { columns: 2, cross_gap_mm: 4 },
    };
    const gapShadow = createUnifiedObject("text", mcDoc, {
      content: "X",
      font_size_mm: 3,
      x_mm: 18,
      y_mm: 5,
      width_mm: 3.5,
      height_mm: 4,
      text_box_mode: "free_size",
      mono_effect: "shadow",
      mono_shadow: true,
      mono_shadow_x_mm: 5,
      mono_shadow_y_mm: 0,
    });
    const gapRect = createUnifiedObject("shape", mcDoc, {
      shape_kind: "rect",
      x_mm: 23,
      y_mm: 18,
      width_mm: 4,
      height_mm: 4,
    });
    mcDoc.objects.push(gapShadow, gapRect);
    const mcIssues = collectDocumentIssues(mcDoc, {
      labelShape: mcShape,
      uprightBitmap: true,
    }).filter((i) => i.code === "multi_column_gap_overflow");
    expect(mcIssues.map((i) => i.targetObjectId)).toEqual([gapShadow.id, gapRect.id]);
  });
});
