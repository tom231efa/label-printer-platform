import { describe, expect, it } from "vitest";
import {
  type ColorDocument,
  getCanvasDisplaySizeMm,
  isAllowedBicolorColor,
  VC500W_ROLL_WIDTHS_MM,
  validateDocument,
} from "../../model/index.ts";
import { getFrame, getPattern, getSticker, resolveStickerPalette, TEMPLATES } from "../catalog.ts";

function counter(prefix = "obj"): () => string {
  let n = 0;
  return () => `${prefix}_${String(++n).padStart(2, "0")}`;
}

/** Every colour the document will actually print, including sticker defaults. */
function printedColors(doc: ColorDocument): string[] {
  const colors: string[] = [];
  const bg = doc.background;
  if (bg.kind === "color") colors.push(bg.color);
  if (bg.kind === "pattern") colors.push(bg.primary_color, bg.secondary_color);
  if (doc.frame) colors.push(doc.frame.primary_color, doc.frame.secondary_color);
  for (const o of doc.objects) {
    switch (o.type) {
      case "text":
        colors.push(o.fill.color, o.deco.stroke_color, o.deco.shadow_color);
        break;
      case "shape":
        if (o.fill.kind === "solid") colors.push(o.fill.color);
        colors.push(o.stroke_color);
        break;
      case "line":
        colors.push(o.stroke_color);
        break;
      case "sticker": {
        const def = getSticker(o.sticker_id);
        if (def) {
          colors.push(
            ...Object.values(resolveStickerPalette(def, doc.color_mode, o.palette_overrides)),
          );
        }
        break;
      }
      case "image":
        break;
    }
  }
  return colors;
}

describe("templates", () => {
  it("has eight full-colour and four black/red templates with unique ids", () => {
    expect(TEMPLATES).toHaveLength(12);
    expect(new Set(TEMPLATES.map((t) => t.id)).size).toBe(12);
    expect(TEMPLATES.filter((t) => t.colorMode === "full_color")).toHaveLength(8);
    const bicolor = TEMPLATES.filter((t) => t.colorMode === "bicolor_black_red");
    expect(bicolor).toHaveLength(4);
    for (const t of bicolor) expect(t.rollWidthMm).toBe(62);
    const fullWidths = new Set(
      TEMPLATES.filter((t) => t.colorMode === "full_color").map((t) => t.rollWidthMm),
    );
    expect([...fullWidths].sort((a, b) => a - b)).toEqual([...VC500W_ROLL_WIDTHS_MM]);
  });

  describe.each(TEMPLATES.map((t) => [t.id, t] as const))("%s", (_id, t) => {
    it("builds a document that passes model validation", () => {
      const doc = t.build(counter());
      const result = validateDocument(doc);
      expect(result.issues).toEqual([]);
      expect(result.valid).toBe(true);
      expect(doc.color_mode).toBe(t.colorMode);
      expect(doc.canvas.width_mm).toBe(t.rollWidthMm);
      expect(t.labelKey).toBe(`assets.template.${t.id}`);
    });

    it("uses the caller's id factory and returns a fresh document each time", () => {
      const a = t.build(counter("a"));
      const b = t.build(counter("b"));
      expect(a.objects.length).toBeGreaterThan(0);
      for (const o of a.objects) expect(o.id.startsWith("a_")).toBe(true);
      const first = a.objects[0];
      if (first) first.x_mm += 5;
      expect(b.objects[0]?.x_mm).not.toBe(first?.x_mm);
      expect(a.canvas).not.toBe(b.canvas);
    });

    it("references only existing stickers, patterns and frames", () => {
      const doc = t.build(counter());
      if (doc.background.kind === "pattern") {
        expect(getPattern(doc.background.pattern_id)).toBeDefined();
      }
      if (doc.frame) expect(getFrame(doc.frame.frame_id)).toBeDefined();
      for (const o of doc.objects) {
        if (o.type === "sticker") expect(getSticker(o.sticker_id), o.sticker_id).toBeDefined();
      }
    });

    it("keeps every object on the label", () => {
      const doc = t.build(counter());
      const size = getCanvasDisplaySizeMm(doc.canvas);
      for (const o of doc.objects) {
        expect(o.x_mm).toBeGreaterThanOrEqual(0);
        expect(o.y_mm).toBeGreaterThanOrEqual(0);
        expect(o.x_mm + o.width_mm).toBeLessThanOrEqual(size.widthMm + 1e-9);
        expect(o.y_mm + o.height_mm).toBeLessThanOrEqual(size.heightMm + 1e-9);
      }
    });

    it("prints only black, red and white in black/red mode", () => {
      if (t.colorMode !== "bicolor_black_red") return;
      const doc = t.build(counter());
      for (const color of printedColors(doc)) {
        expect(isAllowedBicolorColor(color), color).toBe(true);
      }
    });
  });
});
