import { describe, expect, it } from "vitest";
import {
  createDefaultDocument,
  createDefaultImageObject,
  createDefaultLineObject,
  createDefaultShapeObject,
  createDefaultStickerObject,
  createDefaultTextObject,
  MAX_OBJECT_COUNT,
  MAX_TEXT_CONTENT_LENGTH,
} from "./schema.ts";
import { assertValidDocument, validateDocument } from "./validation.ts";

function codesOf(doc: unknown): string[] {
  return validateDocument(doc).issues.map((issue) => issue.code);
}

describe("document validation", () => {
  it("rejects non-objects, unsupported schema versions, and invalid color modes", () => {
    expect(codesOf(null)).toEqual(["DOC_NOT_OBJECT"]);
    expect(codesOf([])).toEqual(["DOC_NOT_OBJECT"]);

    const v1 = { ...createDefaultDocument(), schema_version: 1 };
    expect(codesOf(v1)).toContain("SCHEMA_VERSION_UNSUPPORTED");

    const v3 = { ...createDefaultDocument(), schema_version: 3 };
    expect(codesOf(v3)).toContain("SCHEMA_VERSION_UNSUPPORTED");

    const badMode = { ...createDefaultDocument(), color_mode: "cmyk" };
    expect(codesOf(badMode)).toContain("COLOR_MODE_INVALID");
  });

  it("rejects out-of-range canvas widths, lengths, and margins for VC-500W and QL-8xx", () => {
    // Unsupported VC-500W width (e.g., 36 mm or 62 mm)
    const badWidth = createDefaultDocument({ colorMode: "full_color", widthMm: 36 });
    expect(codesOf(badWidth)).toContain("CANVAS_WIDTH_UNSUPPORTED");

    // Below per-roll minimum length (50 mm roll requires >= 50 mm; 25 mm requires >= 25.4 mm)
    const tooShort50 = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 50,
      lengthMm: 49.9,
    });
    expect(codesOf(tooShort50)).toContain("CANVAS_LENGTH_OUT_OF_RANGE");

    const tooShort25 = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 25,
      lengthMm: 25.3,
    });
    expect(codesOf(tooShort25)).toContain("CANVAS_LENGTH_OUT_OF_RANGE");

    // Above 431.8 mm (17.0 in)
    const tooLong = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 50,
      lengthMm: 432.0,
    });
    expect(codesOf(tooLong)).toContain("CANVAS_LENGTH_OUT_OF_RANGE");

    // QL-8xx bicolor must be 62 mm and 12.7..1000.0 mm
    const qlBadWidth = createDefaultDocument({ colorMode: "bicolor_black_red", widthMm: 50 });
    expect(codesOf(qlBadWidth)).toContain("CANVAS_WIDTH_UNSUPPORTED");

    const qlTooShort = createDefaultDocument({ colorMode: "bicolor_black_red", lengthMm: 12.6 });
    expect(codesOf(qlTooShort)).toContain("CANVAS_LENGTH_OUT_OF_RANGE");

    const qlTooLong = createDefaultDocument({ colorMode: "bicolor_black_red", lengthMm: 1000.1 });
    expect(codesOf(qlTooLong)).toContain("CANVAS_LENGTH_OUT_OF_RANGE");

    // Margin exceeding display height (50 mm horizontal canvas with 25 + 25 mm vertical margins)
    const badMargin = createDefaultDocument({ colorMode: "full_color", widthMm: 50, lengthMm: 85 });
    badMargin.canvas.margin_mm = { top: 25, bottom: 25, left: 2, right: 2 };
    expect(codesOf(badMargin)).toContain("CANVAS_MARGIN_EXCEEDS_SIZE");
  });

  it("enforces MAX_OBJECT_COUNT (200) and unique object IDs", () => {
    const docAtLimit = createDefaultDocument();
    for (let i = 0; i < MAX_OBJECT_COUNT; i++) {
      docAtLimit.objects.push(createDefaultTextObject(`obj_${String(i)}`));
    }
    expect(validateDocument(docAtLimit).valid).toBe(true);

    docAtLimit.objects.push(createDefaultTextObject("obj_overflow"));
    expect(codesOf(docAtLimit)).toContain("OBJECTS_COUNT_EXCEEDED");

    const dupDoc = createDefaultDocument();
    dupDoc.objects.push(
      createDefaultTextObject("dup_id"),
      createDefaultShapeObject("dup_id", "circle"),
    );
    expect(codesOf(dupDoc)).toContain("OBJECT_ID_DUPLICATE");
  });

  it("rejects unknown object types and reserved Phase-2 cutline type", () => {
    const unknownDoc = createDefaultDocument();
    unknownDoc.objects.push({
      ...createDefaultShapeObject("o1"),
      type: "barcode",
    } as unknown as (typeof unknownDoc.objects)[number]);
    expect(codesOf(unknownDoc)).toContain("OBJECT_TYPE_UNKNOWN");

    const cutlineDoc = createDefaultDocument();
    cutlineDoc.objects.push({
      ...createDefaultShapeObject("o2"),
      type: "cutline",
    } as unknown as (typeof cutlineDoc.objects)[number]);
    expect(codesOf(cutlineDoc)).toContain("OBJECT_TYPE_UNSUPPORTED");
  });

  it("rejects malformed colors and non-palette colors in bicolor_black_red mode", () => {
    // Malformed color in full_color mode
    const badFull = createDefaultDocument({ colorMode: "full_color" });
    badFull.background = { kind: "color", color: "#GGGGGG" };
    expect(codesOf(badFull)).toContain("COLOR_INVALID");

    // Bicolor background color outside palette
    const biBg = createDefaultDocument({ colorMode: "bicolor_black_red" });
    biBg.background = { kind: "color", color: "#2980B9" };
    expect(codesOf(biBg)).toContain("COLOR_NOT_IN_BICOLOR_PALETTE");

    // Bicolor pattern background color outside palette
    const biPattern = createDefaultDocument({ colorMode: "bicolor_black_red" });
    biPattern.background = {
      kind: "pattern",
      pattern_id: "stripe-01",
      primary_color: "#FFFFFF",
      secondary_color: "#FF0000", // not standard #D62828
      scale: 1,
      rotation_deg: 0,
    };
    expect(codesOf(biPattern)).toContain("COLOR_NOT_IN_BICOLOR_PALETTE");

    // Bicolor frame color outside palette
    const biFrame = createDefaultDocument({ colorMode: "bicolor_black_red" });
    biFrame.frame = {
      frame_id: "frame-01",
      primary_color: "#000000",
      secondary_color: "#27AE60",
      inset_mm: 1,
      stroke_scale: 1,
    };
    expect(codesOf(biFrame)).toContain("COLOR_NOT_IN_BICOLOR_PALETTE");

    // Bicolor text fill, enabled outline/shadow, shape fill/stroke, line stroke, sticker palette
    const biObjects = createDefaultDocument({ colorMode: "bicolor_black_red" });
    biObjects.objects.push(
      createDefaultTextObject("t1", {
        fill: { kind: "solid", color: "#123456" },
        deco: {
          style: "shadow_outline",
          stroke_color: "#00FF00",
          stroke_width_mm: 0.3,
          shadow_color: "rgba(0,0,0,0.35)",
          shadow_blur_mm: 0.5,
          shadow_offset_x_mm: 0.2,
          shadow_offset_y_mm: 0.2,
        },
      }),
      createDefaultShapeObject("s1", "rectangle", {
        fill: { kind: "solid", color: "#F1C40F" },
        stroke_color: "#8E44AD",
        stroke_width_mm: 0.5,
      }),
      createDefaultLineObject("l1", { stroke_color: "#16A085" }),
      createDefaultStickerObject("k1", "stk-warn", {
        palette_overrides: { primary: "#E67E22" },
      }),
    );

    const res = validateDocument(biObjects);
    expect(res.valid).toBe(false);
    const paletteIssuePaths = res.issues
      .filter((issue) => issue.code === "COLOR_NOT_IN_BICOLOR_PALETTE")
      .map((issue) => issue.path);
    expect(paletteIssuePaths).toEqual(
      expect.arrayContaining([
        "objects[0].fill.color",
        "objects[0].deco.stroke_color",
        "objects[0].deco.shadow_color",
        "objects[1].fill.color",
        "objects[1].stroke_color",
        "objects[2].stroke_color",
        "objects[3].palette_overrides.primary",
      ]),
    );
  });

  it("rejects inline data URLs in asset_id, invalid crop rects, long text, and excess sticker slots", () => {
    const doc = createDefaultDocument();
    doc.objects.push(
      createDefaultImageObject("img_bad", "data:image/png;base64,AAAA", 100, 100, {
        crop_rect: { x: 0.8, y: 0, w: 0.5, h: 1 },
      }),
      createDefaultTextObject("txt_long", { content: "a".repeat(MAX_TEXT_CONTENT_LENGTH + 1) }),
      createDefaultStickerObject("stk_slots", "stk-01", {
        palette_overrides: {
          s1: "#000000",
          s2: "#000000",
          s3: "#000000",
          s4: "#000000",
          s5: "#000000",
          s6: "#000000",
          s7: "#000000",
          s8: "#000000",
          s9: "#000000",
        },
      }),
    );

    const codes = codesOf(doc);
    expect(codes).toContain("IMAGE_ASSET_ID_INVALID");
    expect(codes).toContain("IMAGE_CROP_RECT_INVALID");
    expect(codes).toContain("TEXT_CONTENT_TOO_LONG");
    expect(codes).toContain("STICKER_PALETTE_EXCEEDED");
  });

  it("enforces device-specific print_prefs bounds and cut mode restrictions", () => {
    const fullDoc = createDefaultDocument({ colorMode: "full_color" });
    fullDoc.print_prefs = {
      mode: "vivid",
      brightness: 4,
      color_balance: [-4, 0, 2],
      cut_mode: "none", // disallowed on VC-500W
    };
    expect(codesOf(fullDoc)).toEqual(
      expect.arrayContaining([
        "PRINT_BRIGHTNESS_OUT_OF_RANGE",
        "PRINT_COLOR_BALANCE_INVALID",
        "PRINT_CUT_MODE_INVALID",
      ]),
    );

    const bicolorDoc = createDefaultDocument({ colorMode: "bicolor_black_red" });
    bicolorDoc.print_prefs.cut_mode = "half"; // QL-8xx hardware has no half-cut
    expect(codesOf(bicolorDoc)).toContain("PRINT_CUT_MODE_INVALID");

    bicolorDoc.print_prefs.cut_mode = "none";
    expect(() => assertValidDocument(bicolorDoc)).not.toThrow();
  });
});
