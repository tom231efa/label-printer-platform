import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedMonoTextEffect,
  type UnifiedTextObject,
} from "../../model/index.ts";
import {
  editorPage,
  type PrintCapabilities,
  type PrintModeProfile,
} from "../../shared-mono/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import { drawUnifiedTextOnContext } from "../mono-bridge/mono-draw-text.ts";
import { prepareUnifiedMonoDocumentForNative } from "./unified-mono-prep.ts";

const ALL_NINE_MONO_EFFECTS: readonly UnifiedMonoTextEffect[] = [
  "none",
  "shadow",
  "shadow_light",
  "outline",
  "surround",
  "horizontal_stripe",
  "frame",
  "frame_highlight",
  "faded",
];

const ROTATIONS = [0, 90, 180, 270] as const;

const EPSON_24_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  fields: {
    margin_mm: { supported: false, adjustable: false, min: 0, max: 0 },
  },
};

const EPSON_24_PROFILE: PrintModeProfile = {
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 240,
  min_length_dots: 1,
  max_length_dots: 11811,
  margin_dots: 0,
  min_margin_dots: 0,
  max_margin_dots: 0,
  tape_width_mm: 24,
};

interface Matrix2D {
  a: number;
  b: number;
  c: number;
  d: number;
  e: number;
  f: number;
}

const ID: Matrix2D = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };

function mul(m1: Matrix2D, m2: Matrix2D): Matrix2D {
  return {
    a: m1.a * m2.a + m1.c * m2.b,
    b: m1.b * m2.a + m1.d * m2.b,
    c: m1.a * m2.c + m1.c * m2.d,
    d: m1.b * m2.c + m1.d * m2.d,
    e: m1.a * m2.e + m1.c * m2.f + m1.e,
    f: m1.b * m2.e + m1.d * m2.f + m1.f,
  };
}

function apply(m: Matrix2D, x: number, y: number): [number, number] {
  return [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f];
}

interface RecordedDrawOp {
  readonly op: "fillText" | "strokeText" | "fillRect" | "strokeRect";
  readonly xMm: number;
  readonly yMm: number;
  readonly text?: string;
}

/**
 * Renders `obj` onto a recording Canvas2D mock with the exact object-center transform used by
 * Konva stage / mono-document-renderer / native export, returning world-space draw coordinates (mm).
 */
function recordObjectWorldOpsMm(obj: UnifiedTextObject, dpi: number): RecordedDrawOp[] {
  const scale = dpi / 25.4;
  const stack: Matrix2D[] = [];
  let cur: Matrix2D = ID;
  const ops: RecordedDrawOp[] = [];

  const ctx = {
    canvas: { width: 1000, height: 1000 },
    save() {
      stack.push({ ...cur });
    },
    restore() {
      cur = stack.pop() ?? ID;
    },
    translate(tx: number, ty: number) {
      cur = mul(cur, { a: 1, b: 0, c: 0, d: 1, e: tx, f: ty });
    },
    scale(sx: number, sy: number) {
      cur = mul(cur, { a: sx, b: 0, c: 0, d: sy, e: 0, f: 0 });
    },
    rotate(rad: number) {
      const c = Math.cos(rad);
      const s = Math.sin(rad);
      cur = mul(cur, { a: c, b: s, c: -s, d: c, e: 0, f: 0 });
    },
    measureText(text: string) {
      return { width: text.length * 14, actualBoundingBoxAscent: 12, actualBoundingBoxDescent: 3 };
    },
    fillText(text: string, x: number, y: number) {
      const [px, py] = apply(cur, x, y);
      ops.push({ op: "fillText", xMm: px / scale, yMm: py / scale, text });
    },
    strokeText(text: string, x: number, y: number) {
      const [px, py] = apply(cur, x, y);
      ops.push({ op: "strokeText", xMm: px / scale, yMm: py / scale, text });
    },
    fillRect(x: number, y: number, w: number, h: number) {
      const [px, py] = apply(cur, x + w / 2, y + h / 2);
      ops.push({ op: "fillRect", xMm: px / scale, yMm: py / scale });
    },
    strokeRect(x: number, y: number, w: number, h: number) {
      const [px, py] = apply(cur, x + w / 2, y + h / 2);
      ops.push({ op: "strokeRect", xMm: px / scale, yMm: py / scale });
    },
    beginPath() {},
    moveTo() {},
    lineTo() {},
    stroke() {},
    fillStyle: "#000000",
    strokeStyle: "#000000",
    lineWidth: 1,
    lineJoin: "round",
    font: "20px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
  } as unknown as CanvasRenderingContext2D;

  const cx = (obj.x_mm + obj.width_mm / 2) * scale;
  const cy = (obj.y_mm + obj.height_mm / 2) * scale;
  const wPx = obj.width_mm * scale;
  const hPx = obj.height_mm * scale;

  ctx.save();
  ctx.translate(cx, cy);
  if (obj.rotation_deg) ctx.rotate((obj.rotation_deg * Math.PI) / 180);
  ctx.translate(-wPx / 2, -hPx / 2);
  drawUnifiedTextOnContext(ctx, obj, "monochrome", wPx, hPx, scale);
  ctx.restore();

  return ops;
}

describe("monochrome vertical label text effects orientation parity", () => {
  it("Epson 24mm portrait H with 4mm downward shadow keeps local offset so native bitmap matches -90° rotated portrait canvas", () => {
    const portraitW = 20.32;
    const portraitH = 60;
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: portraitW,
      heightMm: portraitH,
      dpi: 300,
      orientation: "portrait",
      marginPreset: "none",
    });
    const text = createUnifiedObject("text", doc, {
      content: "H",
      font_size_mm: 5,
      x_mm: 6,
      y_mm: 15,
      width_mm: 8,
      height_mm: 6,
      rotation_deg: 0,
      text_box_mode: "free_size",
      mono_effect: "shadow",
      mono_shadow: true,
      mono_shadow_x_mm: 0,
      mono_shadow_y_mm: 4,
    });
    doc.objects.push(text);

    const prepared = prepareUnifiedMonoDocumentForNative(doc, EPSON_24_CAPS, EPSON_24_PROFILE);
    expect(prepared.rotated).toBe(true);
    const nativeObj = prepared.doc.objects[0] as UnifiedTextObject;
    expect(nativeObj.rotation_deg).toBe(-90);
    // Local offsets MUST stay unchanged because object rotation_deg already rotated -90°
    expect(nativeObj.mono_shadow_x_mm).toBeCloseTo(0, 6);
    expect(nativeObj.mono_shadow_y_mm).toBeCloseTo(4, 6);

    const portraitOps = recordObjectWorldOpsMm(text, 300);
    const nativeOps = recordObjectWorldOpsMm(nativeObj, 300);
    expect(nativeOps.length).toBe(portraitOps.length);

    // Every recorded draw point on portrait rotated -90° CCW: (x, y) -> (y, portraitW - x)
    for (let i = 0; i < portraitOps.length; i++) {
      const p = portraitOps[i];
      const n = nativeOps[i];
      expect(p).toBeDefined();
      expect(n).toBeDefined();
      if (!p || !n) continue;
      expect(n.op).toBe(p.op);
      expect(n.xMm).toBeCloseTo(p.yMm, 4);
      expect(n.yMm).toBeCloseTo(portraitW - p.xMm, 4);
    }

    // Specifically verify shadow glyph shifted +4 mm along native feed axis (+x), NOT -4 mm in y
    const fillOps = nativeOps.filter((o) => o.op === "fillText");
    expect(fillOps.length).toBe(2);
    const [shadowOp, fgOp] = fillOps;
    expect(shadowOp).toBeDefined();
    expect(fgOp).toBeDefined();
    if (shadowOp && fgOp) {
      expect(shadowOp.xMm - fgOp.xMm).toBeCloseTo(4, 4);
      expect(shadowOp.yMm - fgOp.yMm).toBeCloseTo(0, 4);
    }
  });

  it("all 9 monochrome text effects match between canvas and native output across both orientations and 0/90/180/270°", () => {
    for (const orientation of ["landscape", "portrait"] as const) {
      const wMm = orientation === "landscape" ? 60 : 20.32;
      const hMm = orientation === "landscape" ? 20.32 : 60;
      for (const rotDeg of ROTATIONS) {
        for (const effect of ALL_NINE_MONO_EFFECTS) {
          const doc = createDefaultUnifiedDocument({
            colorMode: "monochrome",
            widthMm: wMm,
            heightMm: hMm,
            dpi: 300,
            orientation,
            marginPreset: "none",
          });
          const text = createUnifiedObject("text", doc, {
            content: "H",
            font_size_mm: 4,
            x_mm: 5,
            y_mm: 6,
            width_mm: 8,
            height_mm: 6,
            rotation_deg: rotDeg,
            text_box_mode: "free_size",
            mono_effect: effect,
            mono_shadow: effect === "shadow" || effect === "shadow_light" || effect === "outline",
            mono_shadow_x_mm: 1.5,
            mono_shadow_y_mm: 3.5,
          });
          doc.objects.push(text);

          const prepared = prepareUnifiedMonoDocumentForNative(
            doc,
            EPSON_24_CAPS,
            EPSON_24_PROFILE,
          );
          const nativeObj = prepared.doc.objects[0] as UnifiedTextObject;
          const canvasOps = recordObjectWorldOpsMm(text, 300);
          const nativeOps = recordObjectWorldOpsMm(nativeObj, 300);
          expect(nativeOps.length, `${orientation} ${rotDeg}° ${effect}`).toBe(canvasOps.length);

          for (let i = 0; i < canvasOps.length; i++) {
            const c = canvasOps[i];
            const n = nativeOps[i];
            expect(c).toBeDefined();
            expect(n).toBeDefined();
            if (!c || !n) continue;
            expect(n.op).toBe(c.op);
            if (prepared.rotated) {
              expect(n.xMm, `${orientation} ${rotDeg}° ${effect} #${i} x`).toBeCloseTo(c.yMm, 4);
              expect(n.yMm, `${orientation} ${rotDeg}° ${effect} #${i} y`).toBeCloseTo(
                wMm - c.xMm,
                4,
              );
            } else {
              expect(n.xMm, `${orientation} ${rotDeg}° ${effect} #${i} x`).toBeCloseTo(c.xMm, 4);
              expect(n.yMm, `${orientation} ${rotDeg}° ${effect} #${i} y`).toBeCloseTo(c.yMm, 4);
            }
          }
        }
      }
    }
  });

  it("shared-mono editorPage.prepareOutputDocument also preserves local shadow offsets on portrait rotation", () => {
    const monoDoc = {
      schema_version: 1,
      width_mm: 20.32,
      height_mm: 60,
      dpi: 300,
      orientation: "portrait" as const,
      length_mode: "fixed" as const,
      margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
      objects: [
        {
          id: "t1",
          type: "text",
          x_mm: 6,
          y_mm: 15,
          width_mm: 8,
          height_mm: 6,
          rotation: 0,
          text_effect: "shadow",
          shadow: true,
          shadow_x_mm: 0.5,
          shadow_y_mm: 4.0,
        },
      ],
      guide_regions: [],
    };
    const res = editorPage.prepareOutputDocument(monoDoc as never, EPSON_24_CAPS, EPSON_24_PROFILE);
    expect(res.rotated).toBe(true);
    const outObj = res.doc.objects[0] as {
      rotation: number;
      shadow_x_mm: number;
      shadow_y_mm: number;
    };
    expect(outObj.rotation).toBe(-90);
    expect(outObj.shadow_x_mm).toBeCloseTo(0.5, 6);
    expect(outObj.shadow_y_mm).toBeCloseTo(4.0, 6);
  });
});
