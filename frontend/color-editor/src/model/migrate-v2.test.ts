import { describe, expect, it } from "vitest";
import { BICOLOR_BLACK, BICOLOR_RED } from "./color-ops.ts";
import { ptToMm } from "./geometry.ts";
import { isV2Document, migrateV2ToV3, unifiedLineToEndpoints } from "./migrate-v2.ts";
import {
  type ColorDocument,
  createDefaultCropRect,
  createDefaultDocument,
  createDefaultImageFilter,
  type ImageObject,
  type LineObject,
  type ShapeObject,
  type StickerObject,
  type TextObject,
} from "./schema.ts";
import { validateUnifiedDocument } from "./unified-validate.ts";

describe("migrate-v2", () => {
  it("detects v2 documents and rejects v1/v3 payloads", () => {
    const v2 = createDefaultDocument({ colorMode: "full_color" });
    expect(isV2Document(v2)).toBe(true);
    expect(isV2Document({ schema_version: 3, objects: [] })).toBe(false);
    expect(isV2Document({ canvas: {}, objects: [] })).toBe(false);
  });

  it("migrates full_color horizontal doc with all 5 v2 object types, background, frame, stickers, and filters losslessly", () => {
    const v2: ColorDocument = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 50,
      lengthMm: 85,
      orientation: "horizontal",
    });
    v2.background = {
      kind: "image",
      asset_id: "bg-watercolor",
      fit: "cover",
      crop_rect: { x: 0.05, y: 0.05, w: 0.9, h: 0.9 },
      filter: { preset: "vivid", brightness: 10, contrast: 5, saturation: 12 },
      opacity: 0.9,
    };
    v2.frame = {
      frame_id: "frame-scallop",
      primary_color: "#2255AA",
      secondary_color: "#FFAA00",
      inset_mm: 2,
      stroke_scale: 1.2,
    };
    v2.print_prefs = {
      mode: "vivid",
      cut_mode: "half",
      brightness: 1,
      color_balance: [1, 0, -1],
    };

    const textObj: TextObject = {
      id: "v2-txt",
      type: "text",
      name: "标题",
      x_mm: 6,
      y_mm: 5,
      width_mm: 40,
      height_mm: 12,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 0.95,
      visible: true,
      locked: false,
      content: "彩色标签",
      font_family: "Noto Sans SC",
      font_size_pt: 18,
      bold: true,
      italic: false,
      underline: true,
      align: "center",
      vertical: false,
      line_height: 1.35,
      letter_spacing: 2,
      fill: { kind: "solid", color: "#1A3399" },
      deco: {
        style: "shadow_outline",
        stroke_color: "#FFFFFF",
        stroke_width_mm: 0.5,
        shadow_color: "rgba(16, 32, 64, 0.4)",
        shadow_blur_mm: 1.2,
        shadow_offset_x_mm: 0.6,
        shadow_offset_y_mm: 0.8,
      },
    };
    const imgObj: ImageObject = {
      id: "v2-img",
      type: "image",
      name: "插图",
      x_mm: 50,
      y_mm: 6,
      width_mm: 20,
      height_mm: 20,
      rotation_deg: 15,
      flip_x: true,
      flip_y: false,
      opacity: 0.9,
      visible: true,
      locked: false,
      asset_id: "asset-photo-1",
      natural_width: 800,
      natural_height: 600,
      crop_rect: { x: 0.1, y: 0.2, w: 0.7, h: 0.6 },
      trim_shape: "heart",
      filter: { preset: "warm_red", brightness: 8, contrast: 4, saturation: 15 },
      bicolor_mode: "threshold",
    };
    const shapes: ShapeObject[] = (
      ["rectangle", "rounded_rectangle", "circle", "triangle", "hexagon", "star"] as const
    ).map((shapeKind, idx) => ({
      id: `v2-sh-${shapeKind}`,
      type: "shape",
      name: shapeKind,
      x_mm: 4 + idx * 12,
      y_mm: 28,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: shapeKind,
      fill: { kind: "solid", color: "#22AA66" },
      stroke_color: "#113355",
      stroke_width_mm: 0.4,
      corner_radius_mm: 2,
      dash: [],
    }));
    const diagLine: LineObject = {
      id: "v2-line-diag",
      type: "line",
      name: "斜线",
      x_mm: 10,
      y_mm: 40,
      width_mm: 20,
      height_mm: 8,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      x1_mm: 10,
      y1_mm: 42,
      x2_mm: 34,
      y2_mm: 48,
      stroke_color: "#CC3300",
      stroke_width_mm: 0.6,
      dash: [2, 1],
      start_cap: "none",
      end_cap: "none",
    };
    const stickerObj: StickerObject = {
      id: "v2-stk",
      type: "sticker",
      name: "贴纸",
      x_mm: 60,
      y_mm: 30,
      width_mm: 14,
      height_mm: 14,
      rotation_deg: -10,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: "flower-01",
      palette_overrides: { primary: "#FF4488", secondary: "#FFE066" },
    };

    v2.objects = [textObj, imgObj, ...shapes, diagLine, stickerObj];

    const v3 = migrateV2ToV3(v2);
    const res = validateUnifiedDocument(v3);
    expect(res.issues).toEqual([]);
    expect(res.valid).toBe(true);

    // Horizontal: width_mm = length_mm (85), height_mm = width_mm (50)
    expect(v3.canvas.width_mm).toBe(85);
    expect(v3.canvas.height_mm).toBe(50);
    expect(v3.canvas.orientation).toBe("landscape");
    expect(v3.canvas.dpi).toBe(v2.canvas.reference_dpi);
    expect(v3.page_frame).toEqual(v2.frame);
    expect(v3.print_prefs).toEqual(v2.print_prefs);

    // Text font_size_pt and letter_spacing (pt) losslessly converted to mm, rgba shadow split
    const t3 = v3.objects.find((o) => o.id === "v2-txt");
    expect(t3?.type).toBe("text");
    if (t3?.type === "text") {
      expect(t3.font_size_mm).toBeCloseTo(ptToMm(18), 9);
      expect(t3.letter_spacing_mm).toBeCloseTo(ptToMm(2), 9);
      expect(t3.color).toBe("#1A3399");
      expect(t3.color_deco.shadow_color).toBe("#102040");
      expect(t3.color_deco.shadow_opacity).toBeCloseTo(0.4, 6);
      expect(t3.color_deco.stroke_width_mm).toBe(0.5);
    }

    // Image fit ("stretch"), crop/trim/filter/bicolor_mode preserved
    const i3 = v3.objects.find((o) => o.id === "v2-img");
    expect(i3?.type === "image" && i3.fit).toBe("stretch");
    expect(i3?.type === "image" && i3.trim_shape).toBe("heart");
    expect(i3?.type === "image" && i3.filter.preset).toBe("warm_red");
    expect(i3?.type === "image" && i3.crop_rect).toEqual(imgObj.crop_rect);

    // All 6 v2 shape presets mapped faithfully
    const byId = new Map(v3.objects.map((o) => [o.id, o]));
    const rectSh = byId.get("v2-sh-rectangle");
    expect(rectSh?.type === "shape" && rectSh.shape_kind === "rect" && rectSh.radius_mm === 0).toBe(
      true,
    );
    const rrSh = byId.get("v2-sh-rounded_rectangle");
    expect(rrSh?.type === "shape" && rrSh.shape_kind === "rect" && rrSh.radius_mm === 2).toBe(true);
    const circSh = byId.get("v2-sh-circle");
    expect(circSh?.type === "shape" && circSh.shape_kind === "ellipse").toBe(true);
    const triSh = byId.get("v2-sh-triangle");
    expect(
      triSh?.type === "shape" && triSh.shape_kind === "polygon" && triSh.sides === 3 && !triSh.star,
    ).toBe(true);
    const hexSh = byId.get("v2-sh-hexagon");
    expect(
      hexSh?.type === "shape" && hexSh.shape_kind === "polygon" && hexSh.sides === 6 && !hexSh.star,
    ).toBe(true);
    const starSh = byId.get("v2-sh-star");
    expect(
      starSh?.type === "shape" &&
        starSh.shape_kind === "polygon" &&
        starSh.sides === 5 &&
        starSh.star &&
        starSh.star_ratio === 44 &&
        starSh.legacy_star_stroke === true,
    ).toBe(true);
    expect(triSh?.type === "shape" && triSh.legacy_star_stroke).toBeUndefined();

    // Diagonal line endpoints round-trip losslessly
    const l3 = byId.get("v2-line-diag");
    expect(l3?.type).toBe("line");
    if (l3?.type === "line") {
      expect(l3.end_cap).toBe("none");
      const ep = unifiedLineToEndpoints(l3);
      expect(ep.x1_mm).toBeCloseTo(diagLine.x1_mm, 9);
      expect(ep.y1_mm).toBeCloseTo(diagLine.y1_mm, 9);
      expect(ep.x2_mm).toBeCloseTo(diagLine.x2_mm, 9);
      expect(ep.y2_mm).toBeCloseTo(diagLine.y2_mm, 9);
    }

    // Sticker preserved
    const s3 = byId.get("v2-stk");
    expect(s3?.type === "sticker" && s3.sticker_id).toBe("flower-01");
    expect(s3?.type === "sticker" && s3.palette_overrides).toEqual(stickerObj.palette_overrides);
  });

  it("maps vertical orientation dimensions and round-trips rotated/flipped lines in bicolor_black_red", () => {
    const v2 = createDefaultDocument({
      colorMode: "bicolor_black_red",
      widthMm: 62,
      lengthMm: 100,
      orientation: "vertical",
    });
    v2.background = {
      kind: "pattern",
      pattern_id: "dots-classic",
      primary_color: BICOLOR_RED,
      secondary_color: "#FFFFFF",
      scale: 1,
      rotation_deg: 0,
    };

    const lines: LineObject[] = [
      {
        id: "ln-horiz",
        type: "line",
        name: "横线",
        x_mm: 5,
        y_mm: 10,
        width_mm: 30,
        height_mm: 1,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        x1_mm: 5,
        y1_mm: 10,
        x2_mm: 35,
        y2_mm: 10,
        stroke_color: BICOLOR_BLACK,
        stroke_width_mm: 0.4,
        dash: [],
        start_cap: "none",
        end_cap: "none",
      },
      {
        id: "ln-vert",
        type: "line",
        name: "竖线",
        x_mm: 20,
        y_mm: 20,
        width_mm: 1,
        height_mm: 40,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        x1_mm: 20,
        y1_mm: 20,
        x2_mm: 20,
        y2_mm: 60,
        stroke_color: BICOLOR_RED,
        stroke_width_mm: 0.5,
        dash: [1, 1],
        start_cap: "none",
        end_cap: "none",
      },
      {
        id: "ln-rot-flip",
        type: "line",
        name: "旋转翻转线",
        x_mm: 10,
        y_mm: 30,
        width_mm: 20,
        height_mm: 10,
        rotation_deg: 30,
        flip_x: true,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        x1_mm: 10,
        y1_mm: 30,
        x2_mm: 30,
        y2_mm: 40,
        stroke_color: BICOLOR_BLACK,
        stroke_width_mm: 0.4,
        dash: [],
        start_cap: "none",
        end_cap: "none",
      },
    ];
    v2.objects = lines;

    const v3 = migrateV2ToV3(v2);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    expect(v3.color_mode).toBe("bicolor_black_red");
    expect(v3.canvas.width_mm).toBe(62);
    expect(v3.canvas.height_mm).toBe(100);
    expect(v3.canvas.orientation).toBe("portrait");

    const h3 = v3.objects.find((o) => o.id === "ln-horiz");
    const v3Line = v3.objects.find((o) => o.id === "ln-vert");
    const rf3 = v3.objects.find((o) => o.id === "ln-rot-flip");
    expect(h3?.type === "line" && unifiedLineToEndpoints(h3)).toMatchObject({
      x1_mm: expect.closeTo(5, 9),
      y1_mm: expect.closeTo(10, 9),
      x2_mm: expect.closeTo(35, 9),
      y2_mm: expect.closeTo(10, 9),
    });
    expect(v3Line?.type === "line" && unifiedLineToEndpoints(v3Line)).toMatchObject({
      x1_mm: expect.closeTo(20, 9),
      y1_mm: expect.closeTo(20, 9),
      x2_mm: expect.closeTo(20, 9),
      y2_mm: expect.closeTo(60, 9),
    });

    const rad = (30 * Math.PI) / 180;
    const dx = 10 * Math.cos(rad) - -5 * Math.sin(rad);
    const dy = 10 * Math.sin(rad) + -5 * Math.cos(rad);
    if (rf3?.type === "line") {
      const ep = unifiedLineToEndpoints(rf3);
      expect(ep.x1_mm).toBeCloseTo(20 + dx, 9);
      expect(ep.y1_mm).toBeCloseTo(35 + dy, 9);
      expect(ep.x2_mm).toBeCloseTo(20 - dx, 9);
      expect(ep.y2_mm).toBeCloseTo(35 - dy, 9);
    }
  });

  it("handles zero-length degenerate lines and bicolor images cleanly", () => {
    const v2 = createDefaultDocument({ colorMode: "bicolor_black_red" });
    v2.objects = [
      {
        id: "ln-zero",
        type: "line",
        name: "点线",
        x_mm: 10,
        y_mm: 10,
        width_mm: 1,
        height_mm: 1,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        x1_mm: 12,
        y1_mm: 15,
        x2_mm: 12,
        y2_mm: 15,
        stroke_color: BICOLOR_BLACK,
        stroke_width_mm: 0.3,
        dash: [],
        start_cap: "none",
        end_cap: "none",
      },
      {
        id: "img-bi",
        type: "image",
        name: "双色图",
        x_mm: 20,
        y_mm: 10,
        width_mm: 15,
        height_mm: 15,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        asset_id: "bi-img-1",
        natural_width: 120,
        natural_height: 120,
        crop_rect: createDefaultCropRect(),
        trim_shape: "rectangle",
        filter: createDefaultImageFilter(),
        bicolor_mode: "dither",
      },
    ];
    const v3 = migrateV2ToV3(v2);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    const lnZero = v3.objects.find((o) => o.id === "ln-zero");
    expect(lnZero?.type === "line" && lnZero.width_mm).toBeCloseTo(1e-6, 9);
    const imgBi = v3.objects.find((o) => o.id === "img-bi");
    expect(imgBi?.type === "image" && imgBi.fit).toBe("stretch");
  });

  it("preserves exact short line length (< 0.5mm) without clamping", () => {
    const v2 = createDefaultDocument({ colorMode: "full_color" });
    const baseLine: LineObject = {
      id: "ln-short",
      type: "line",
      name: "短线",
      x_mm: 10,
      y_mm: 10,
      width_mm: 0.2,
      height_mm: 0,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      x1_mm: 10,
      y1_mm: 10,
      x2_mm: 10.2,
      y2_mm: 10,
      stroke_color: "#224466",
      stroke_width_mm: 0.4,
      dash: [],
      start_cap: "none",
      end_cap: "none",
    };
    v2.objects = [baseLine];
    const v3 = migrateV2ToV3(v2);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    const line = v3.objects[0];
    expect(line?.type).toBe("line");
    if (line?.type === "line") {
      expect(line.width_mm).toBeCloseTo(0.2, 9);
      const ep = unifiedLineToEndpoints(line);
      expect(ep.x1_mm).toBeCloseTo(10, 9);
      expect(ep.x2_mm).toBeCloseTo(10.2, 9);
    }
  });

  it("composites translucent solid and pattern backgrounds onto white in full_color", () => {
    const solidDoc = createDefaultDocument({ colorMode: "full_color" });
    solidDoc.background = { kind: "color", color: "rgba(255, 0, 0, 0.5)" };
    const solidV3 = migrateV2ToV3(solidDoc);
    expect(validateUnifiedDocument(solidV3).issues).toEqual([]);
    expect(solidV3.background).toEqual({ kind: "color", color: "#FF7F7F" });

    const patDoc = createDefaultDocument({ colorMode: "full_color" });
    patDoc.background = {
      kind: "pattern",
      pattern_id: "pattern-dots",
      primary_color: "rgba(0, 0, 255, 0.5)",
      secondary_color: "rgba(255, 0, 0, 0.5)",
      scale: 1,
      rotation_deg: 0,
    };
    const patV3 = migrateV2ToV3(patDoc);
    expect(validateUnifiedDocument(patV3).issues).toEqual([]);
    expect(patV3.background).toEqual({
      kind: "pattern",
      pattern_id: "pattern-dots",
      primary_color: "#7F3FBF",
      secondary_color: "#FF7F7F",
      scale: 1,
      rotation_deg: 0,
    });
  });

  it("folds translucent RGBA colors into opacity or suppresses alpha=0 paint for full_color objects", () => {
    const v2 = createDefaultDocument({ colorMode: "full_color" });
    const base = {
      x_mm: 5,
      y_mm: 5,
      width_mm: 10,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
    };
    const baseTextDeco = {
      style: "none" as const,
      stroke_color: "#FFFFFF",
      stroke_width_mm: 0,
      shadow_color: "rgba(0, 0, 0, 0.35)",
      shadow_blur_mm: 0,
      shadow_offset_x_mm: 0,
      shadow_offset_y_mm: 0,
    };
    v2.objects = [
      {
        ...base,
        id: "ln-alpha",
        type: "line",
        name: "半透明线",
        width_mm: 15,
        height_mm: 0,
        opacity: 0.7,
        x1_mm: 5,
        y1_mm: 5,
        x2_mm: 20,
        y2_mm: 5,
        stroke_color: "rgba(255, 0, 0, 0.5)",
        stroke_width_mm: 0.6,
        dash: [],
        start_cap: "none",
        end_cap: "none",
      },
      {
        ...base,
        id: "sh-fill-alpha",
        type: "shape",
        name: "半透明填充",
        opacity: 0.8,
        shape_kind: "rectangle",
        fill: { kind: "solid", color: "#2980B980" },
        stroke_color: "#000000",
        stroke_width_mm: 0,
        corner_radius_mm: 0,
        dash: [],
      },
      {
        ...base,
        id: "sh-zero-fill-zero-stroke",
        type: "shape",
        name: "全透明图形",
        shape_kind: "circle",
        fill: { kind: "solid", color: "rgba(255, 0, 0, 0)" },
        stroke_color: "rgba(0, 0, 255, 0)",
        stroke_width_mm: 0.8,
        corner_radius_mm: 0,
        dash: [],
      },
      {
        ...base,
        id: "sh-equal-alpha",
        type: "shape",
        name: "等透明图形",
        shape_kind: "rectangle",
        fill: { kind: "solid", color: "#FF000080" },
        stroke_color: "#0000FF80",
        stroke_width_mm: 0.6,
        corner_radius_mm: 0,
        dash: [],
      },
      {
        ...base,
        id: "txt-alpha",
        type: "text",
        name: "半透明字",
        opacity: 0.9,
        content: "ALPHA",
        font_family: "sans-serif",
        font_size_pt: 12,
        bold: false,
        italic: false,
        underline: true,
        align: "left",
        vertical: false,
        line_height: 1.2,
        letter_spacing: 0,
        fill: { kind: "solid", color: "rgba(30, 80, 160, 0.5)" },
        deco: {
          ...baseTextDeco,
          style: "outline",
          stroke_color: "rgba(255, 255, 255, 0)",
          stroke_width_mm: 0.5,
        },
      },
      {
        ...base,
        id: "txt-shadow-keeps-opacity",
        type: "text",
        name: "带阴影半透明字",
        opacity: 0.9,
        content: "SHD",
        font_family: "sans-serif",
        font_size_pt: 12,
        bold: false,
        italic: false,
        underline: false,
        align: "left",
        vertical: false,
        line_height: 1.2,
        letter_spacing: 0,
        fill: { kind: "solid", color: "rgba(30, 80, 160, 0.5)" },
        deco: {
          ...baseTextDeco,
          style: "shadow",
          shadow_color: "rgba(0, 0, 0, 0.5)",
          shadow_blur_mm: 0.5,
          shadow_offset_x_mm: 0.4,
          shadow_offset_y_mm: 0.4,
        },
      },
    ];
    const v3 = migrateV2ToV3(v2);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    const byId = new Map(v3.objects.map((o) => [o.id, o]));

    const ln = byId.get("ln-alpha");
    expect(ln?.type === "line" && ln.stroke_color).toBe("#FF0000");
    expect(ln?.opacity).toBeCloseTo(0.7 * (128 / 255), 9);

    const shFill = byId.get("sh-fill-alpha");
    expect(shFill?.type === "shape" && shFill.fill_color).toBe("#2980B9");
    expect(shFill?.opacity).toBeCloseTo(0.8 * (128 / 255), 9);

    const shZero = byId.get("sh-zero-fill-zero-stroke");
    expect(shZero?.type).toBe("shape");
    if (shZero?.type === "shape") {
      expect(shZero.fill_pattern).toBe("none");
      expect(shZero.fill_color).toBe("none");
      expect(shZero.stroke_color).toBe("none");
      expect(shZero.stroke_width_mm).toBe(0);
    }

    expect(byId.get("sh-equal-alpha")?.opacity).toBeCloseTo(128 / 255, 9);

    const txt = byId.get("txt-alpha");
    expect(txt?.type).toBe("text");
    if (txt?.type === "text") {
      expect(txt.color_deco.style).toBe("none");
      expect(txt.color_deco.stroke_width_mm).toBe(0);
      expect(txt.opacity).toBeCloseTo(0.9 * (128 / 255), 9);
    }
    expect(byId.get("txt-shadow-keeps-opacity")?.opacity).toBe(0.9);
  });

  it("hides bicolor_black_red objects whose v2 opacity is 0 instead of making them opaque", () => {
    const v2 = createDefaultDocument({ colorMode: "bicolor_black_red" });
    const zeroBase = {
      x_mm: 5,
      y_mm: 5,
      width_mm: 12,
      height_mm: 10,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 0,
      visible: true,
      locked: false,
    };
    v2.objects = [
      {
        ...zeroBase,
        id: "bi-txt-0",
        type: "text",
        name: "隐藏文字",
        content: "HIDDEN",
        font_family: "sans-serif",
        font_size_pt: 12,
        bold: false,
        italic: false,
        underline: false,
        align: "left",
        vertical: false,
        line_height: 1.2,
        letter_spacing: 0,
        fill: { kind: "solid", color: BICOLOR_BLACK },
        deco: {
          style: "none",
          stroke_color: "#FFFFFF",
          stroke_width_mm: 0,
          shadow_color: BICOLOR_BLACK,
          shadow_blur_mm: 0,
          shadow_offset_x_mm: 0,
          shadow_offset_y_mm: 0,
        },
      },
      {
        ...zeroBase,
        id: "bi-img-0",
        type: "image",
        name: "隐藏图",
        asset_id: "bi-img-hidden",
        natural_width: 32,
        natural_height: 24,
        crop_rect: createDefaultCropRect(),
        trim_shape: "rectangle",
        filter: createDefaultImageFilter(),
        bicolor_mode: "threshold",
      },
      {
        ...zeroBase,
        id: "bi-sh-0",
        type: "shape",
        name: "隐藏图形",
        shape_kind: "star",
        fill: { kind: "solid", color: BICOLOR_RED },
        stroke_color: BICOLOR_BLACK,
        stroke_width_mm: 0.4,
        corner_radius_mm: 0,
        dash: [],
      },
      {
        ...zeroBase,
        id: "bi-ln-0",
        type: "line",
        name: "隐藏线",
        x1_mm: 5,
        y1_mm: 20,
        x2_mm: 20,
        y2_mm: 20,
        stroke_color: BICOLOR_BLACK,
        stroke_width_mm: 0.5,
        dash: [],
        start_cap: "none",
        end_cap: "none",
      },
      {
        ...zeroBase,
        id: "bi-stk-0",
        type: "sticker",
        name: "隐藏贴纸",
        sticker_id: "office-warning",
        palette_overrides: { body: "#FFFFFF", mark: BICOLOR_BLACK, outline: BICOLOR_RED },
      },
    ];
    const v3 = migrateV2ToV3(v2);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    for (const obj of v3.objects) {
      expect(obj.opacity).toBe(1);
      expect(obj.visible).toBe(false);
    }
  });
});
