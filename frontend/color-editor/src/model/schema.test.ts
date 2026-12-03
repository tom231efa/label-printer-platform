import { describe, expect, it } from "vitest";
import { VC500W_ROLL_WIDTHS_MM } from "./geometry.ts";
import {
  COLOR_DOCUMENT_SCHEMA_VERSION,
  createDefaultDocument,
  createDefaultImageObject,
  createDefaultLineObject,
  createDefaultShapeObject,
  createDefaultStickerObject,
  createDefaultTextObject,
  SHAPE_KINDS,
} from "./schema.ts";
import { validateDocument } from "./validation.ts";

describe("schema defaults", () => {
  it("creates a valid default full-color 50mm horizontal document", () => {
    const doc = createDefaultDocument();
    expect(doc.schema_version).toBe(COLOR_DOCUMENT_SCHEMA_VERSION);
    expect(doc.color_mode).toBe("full_color");
    expect(doc.canvas.width_mm).toBe(50);
    expect(doc.canvas.length_mm).toBe(85);
    expect(doc.canvas.orientation).toBe("horizontal");
    expect(doc.canvas.bleed_mm).toBe(0);
    expect(doc.print_prefs).toEqual({
      mode: "vivid",
      brightness: 0,
      color_balance: [0, 0, 0],
      cut_mode: "full",
    });

    const result = validateDocument(doc);
    expect(result.valid).toBe(true);
    expect(result.issues).toEqual([]);
  });

  it("creates valid default documents for every VC-500W roll width and both orientations", () => {
    for (const widthMm of VC500W_ROLL_WIDTHS_MM) {
      for (const orientation of ["horizontal", "vertical"] as const) {
        const doc = createDefaultDocument({ colorMode: "full_color", widthMm, orientation });
        const result = validateDocument(doc);
        expect(result, `width=${String(widthMm)}, orientation=${orientation}`).toEqual({
          valid: true,
          issues: [],
        });
        expect(doc.canvas.bleed_mm).toBe(widthMm === 50 ? 0 : 0.508);
      }
    }
  });

  it("clamps oversized margin presets safely on narrow 9mm rolls", () => {
    const doc = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 9,
      marginPreset: "large",
    });
    expect(doc.canvas.margin_preset).toBe("custom");
    expect(doc.canvas.margin_mm.top).toBeLessThan(4.5);
    expect(validateDocument(doc).valid).toBe(true);
  });

  it("creates valid default QL-8xx bicolor documents in both orientations", () => {
    for (const orientation of ["horizontal", "vertical"] as const) {
      const doc = createDefaultDocument({ colorMode: "bicolor_black_red", orientation });
      expect(doc.canvas.width_mm).toBe(62);
      expect(doc.canvas.reference_dpi).toBe(300);
      expect(doc.canvas.bleed_mm).toBe(0);
      expect(validateDocument(doc)).toEqual({ valid: true, issues: [] });
    }
  });

  it("creates valid default objects for every active type in both full-color and bicolor modes", () => {
    for (const colorMode of ["full_color", "bicolor_black_red"] as const) {
      const doc = createDefaultDocument({ colorMode });
      doc.objects.push(
        createDefaultTextObject("txt_1", { content: "Sample" }),
        createDefaultImageObject("img_1", "sha256_0123456789abcdef", 800, 600),
        createDefaultLineObject("line_1"),
        createDefaultStickerObject("stk_1", "sticker-office-star", {
          palette_overrides: { primary: "#000000", accent: "#D62828" },
        }),
      );
      for (const shapeKind of SHAPE_KINDS) {
        doc.objects.push(createDefaultShapeObject(`shp_${shapeKind}`, shapeKind));
      }

      const result = validateDocument(doc);
      expect(result, `colorMode=${colorMode}`).toEqual({ valid: true, issues: [] });
    }
  });
});
