// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import {
  compileFinalOutputMask,
  countRgbaInkPixels,
  exportUnifiedPage,
  exportUnifiedPages,
  exportUnifiedPng,
  judgeFinalOutputPages,
} from "../canvas/export/index.ts";
import { createDefaultUnifiedDocument, type LabelShape } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { createUnifiedObject } from "../store/index.ts";

function installStub2DCanvas(): () => void {
  const orig = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(
    this: HTMLCanvasElement,
    type: string,
  ) {
    if (type !== "2d") return null;
    const w = Math.max(1, this.width || 1);
    const h = Math.max(1, this.height || 1);
    return {
      canvas: this,
      fillStyle: "#000000",
      strokeStyle: "#000000",
      lineWidth: 1,
      lineCap: "butt",
      lineJoin: "miter",
      globalAlpha: 1,
      imageSmoothingEnabled: false,
      font: "12px sans-serif",
      textAlign: "left",
      textBaseline: "alphabetic",
      save() {},
      restore() {},
      scale() {},
      translate() {},
      rotate() {},
      transform() {},
      setTransform() {},
      beginPath() {},
      closePath() {},
      moveTo() {},
      lineTo() {},
      rect() {},
      roundRect() {},
      ellipse() {},
      arc() {},
      clip() {},
      setLineDash() {},
      fillRect() {},
      strokeRect() {},
      fill() {},
      stroke() {},
      clearRect() {},
      drawImage() {},
      fillText() {},
      measureText(text: string) {
        return {
          width: Math.max(1, text.length * 8),
          actualBoundingBoxAscent: 10,
          actualBoundingBoxDescent: 2,
          fontBoundingBoxAscent: 11,
          fontBoundingBoxDescent: 3,
        };
      },
      getImageData() {
        const out = new Uint8ClampedArray(w * h * 4);
        out.fill(255);
        return { data: out, width: w, height: h };
      },
      putImageData() {},
    } as unknown as CanvasRenderingContext2D;
  } as typeof HTMLCanvasElement.prototype.getContext;
  return () => {
    HTMLCanvasElement.prototype.getContext = orig;
  };
}

const QL_24DIA_SHAPE: LabelShape = { kind: "round" };
const QL_24DIA_PROFILE: PrintModeProfile = {
  id: "dk_1219_24dia",
  label: "DK-1219 24mm 圆形",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 236,
  tape_width_mm: 24,
  min_length_dots: 236,
  max_length_dots: 236,
  min_margin_dots: 0,
  max_margin_dots: 0,
  margin_dots: 0,
  media_shape: "die_cut",
  upright_bitmap: false,
  label_shape: QL_24DIA_SHAPE,
};
const QL_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  default_mode_id: "dk_1219_24dia",
  modes: [QL_24DIA_PROFILE],
  fields: { margin_mm: { supported: false } },
};

const EPSON_24_SELFLAM_SHAPE: LabelShape = {
  kind: "self_laminating",
  laminate_zone: {
    region: { cross_start_mm: 8.4 },
    outside_printable: false,
  },
};
const EPSON_24_SELFLAM_PROFILE: PrintModeProfile = {
  id: "epson_24_sl",
  label: "24mm 自覆膜带",
  feed_dpi: 180,
  head_dpi: 180,
  printable_height_points: 128, // ~18.06 mm
  tape_width_mm: 24,
  min_length_dots: 71,
  max_length_dots: 7087,
  min_margin_dots: 0,
  max_margin_dots: 0,
  media_shape: "continuous",
  upright_bitmap: false,
  label_shape: EPSON_24_SELFLAM_SHAPE,
};
const EPSON_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  default_mode_id: "epson_24_sl",
  modes: [EPSON_24_SELFLAM_PROFILE],
  fields: { margin_mm: { supported: false } },
};

const QL_62_BICOLOR_PROFILE: PrintModeProfile = {
  id: "dk_2251_bicolor",
  label: "62mm 黑红连续卷",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 696,
  tape_width_mm: 62,
  min_length_dots: 150,
  max_length_dots: 11811,
  min_margin_dots: 35,
  max_margin_dots: 35,
  margin_dots: 35,
  media_shape: "continuous",
  upright_bitmap: false,
};

function makeSolidRgba(
  w: number,
  h: number,
  bg: [number, number, number, number],
  paint?: (x: number, y: number) => [number, number, number, number] | null,
): Uint8ClampedArray {
  const buf = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const c = paint?.(x, y) ?? bg;
      const i = (y * w + x) * 4;
      buf[i] = c[0];
      buf[i + 1] = c[1];
      buf[i + 2] = c[2];
      buf[i + 3] = c[3];
    }
  }
  return buf;
}

describe("R3C Blocker 1 & Should-Fix 9: single-source final output page judgment", () => {
  it("pixel-level ink counting matches Rust wire masks & color separation across mono, bicolor, and full_color (#FEFEFE allowed)", () => {
    // 1. Full-color #FEFEFE (254,254,254) MUST NOT be blank; #FFFFFF and transparent ARE blank
    const fefefe = makeSolidRgba(10, 10, [255, 255, 255, 255], (x, y) =>
      x >= 2 && x < 5 && y >= 2 && y < 5 ? [254, 254, 254, 255] : null,
    );
    const feStats = countRgbaInkPixels(fefefe, 10, 10, "full_color");
    expect(feStats.inkPixels).toBe(9);

    const pureWhite = makeSolidRgba(10, 10, [255, 255, 255, 255]);
    expect(countRgbaInkPixels(pureWhite, 10, 10, "full_color").inkPixels).toBe(0);

    const transparentOverWhite = makeSolidRgba(10, 10, [0, 0, 0, 0]);
    expect(countRgbaInkPixels(transparentOverWhite, 10, 10, "full_color").inkPixels).toBe(0);

    // 2. Bicolor counts black + red combined; light gray #F0F0F0 thresholded to white has 0 dots
    const redOnly = makeSolidRgba(10, 10, [255, 255, 255, 255], (x, y) =>
      x === 5 && y === 5 ? [214, 40, 40, 255] : null,
    );
    const redStats = countRgbaInkPixels(redOnly, 10, 10, "bicolor_black_red");
    expect(redStats.blackDots).toBe(0);
    expect(redStats.redDots).toBe(1);
    expect(redStats.inkPixels).toBe(1);

    const lightGray = makeSolidRgba(10, 10, [240, 240, 240, 255]);
    expect(countRgbaInkPixels(lightGray, 10, 10, "bicolor_black_red").inkPixels).toBe(0);

    // 3. QL 24dia RoundMask: corner pixel (12, 12) is outside circle of 236x236; center (118, 118) is inside
    const spanMm = (236 * 25.4) / 300;
    const roundMask = compileFinalOutputMask({
      wireWidthPx: 236,
      wireHeightPx: 236,
      widthMm: spanMm,
      heightMm: spanMm,
      orientation: "landscape",
      feedDpi: 300,
      headDpi: 300,
      profile: QL_24DIA_PROFILE,
      capabilities: QL_CAPS,
    });
    const cornerOnly = makeSolidRgba(236, 236, [255, 255, 255, 255], (x, y) =>
      x >= 10 && x < 25 && y >= 10 && y < 25 ? [0, 0, 0, 255] : null,
    );
    const cornerStats = countRgbaInkPixels(cornerOnly, 236, 236, "monochrome", { mask: roundMask });
    expect(cornerStats.unmaskedInkPixels).toBe(225);
    expect(cornerStats.inkPixels).toBe(0);

    // 4. Epson 24 mm self-laminating mask: y < round(8.4 * 180 / 25.4) = 60 printable, y >= 60 masked
    const slMask = compileFinalOutputMask({
      wireWidthPx: 200,
      wireHeightPx: 128,
      widthMm: (200 * 25.4) / 180,
      heightMm: (128 * 25.4) / 180,
      orientation: "landscape",
      feedDpi: 180,
      headDpi: 180,
      profile: EPSON_24_SELFLAM_PROFILE,
      capabilities: EPSON_CAPS,
    });
    expect(slMask.allowsPixel(50, 59)).toBe(true);
    expect(slMask.allowsPixel(50, 60)).toBe(false);
    const inLamOnly = makeSolidRgba(200, 128, [255, 255, 255, 255], (x, y) =>
      x >= 10 && x < 40 && y >= 70 && y < 100 ? [0, 0, 0, 255] : null,
    );
    const lamStats = countRgbaInkPixels(inLamOnly, 200, 128, "monochrome", { mask: slMask });
    expect(lamStats.unmaskedInkPixels).toBe(900);
    expect(lamStats.inkPixels).toBe(0);

    // 5. CD/DVD 58 mm center hole (22 mm diameter): dots strictly inside center hole are masked to 0
    const cdMask = compileFinalOutputMask({
      wireWidthPx: 685,
      wireHeightPx: 685,
      widthMm: 58,
      heightMm: 58,
      orientation: "landscape",
      feedDpi: 300,
      headDpi: 300,
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    expect(cdMask.allowsPixel(342, 342)).toBe(false); // center inside 22 mm hole
    expect(cdMask.allowsPixel(120, 342)).toBe(true); // printable annulus
  });

  it("Audit case 1: QL 24 mm round corner black block (1,1) is blocked across single/PNG/batch; moving to (9,9) succeeds", async () => {
    const restore = installStub2DCanvas();
    try {
      const spanMm = (236 * 25.4) / 300;
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: spanMm,
        heightMm: spanMm,
        dpi: 300,
      });
      doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      doc.canvas.label_shape = QL_24DIA_SHAPE;
      const block = createUnifiedObject("shape", doc, {
        id: "corner-blk",
        shape_kind: "rect",
        x_mm: 1,
        y_mm: 1,
        width_mm: 1.5,
        height_mm: 1.5,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      doc.objects.push(block);

      const target = {
        capabilities: QL_CAPS,
        profile: QL_24DIA_PROFILE,
        rasterizeMonochrome: false,
      };
      await expect(exportUnifiedPage(doc, target)).rejects.toThrow("内容全部超出可打印区");
      await expect(exportUnifiedPages(doc, {}, target)).rejects.toThrow("内容全部超出可打印区");
      await expect(exportUnifiedPng(doc, { targetSpec: target })).rejects.toThrow(
        "内容全部超出可打印区",
      );

      // Move inside printable circle (9, 9) -> succeeds
      block.x_mm = 9;
      block.y_mm = 9;
      const batch = await exportUnifiedPages(doc, {}, target);
      expect(batch.pages).toHaveLength(1);
    } finally {
      restore();
    }
  });

  it("Audit case 2: Epson 24 mm self-laminating block in laminate zone (y=10 mm) is blocked; moving to white zone (y=2 mm) succeeds", async () => {
    const restore = installStub2DCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: (128 * 25.4) / 180, // ~18.06 mm
        dpi: 180,
      });
      doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      doc.canvas.label_shape = EPSON_24_SELFLAM_SHAPE;
      const block = createUnifiedObject("shape", doc, {
        id: "lam-blk",
        shape_kind: "rect",
        x_mm: 10,
        y_mm: 10, // strictly inside transparent laminate zone (>= 8.4 mm)
        width_mm: 10,
        height_mm: 4,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      doc.objects.push(block);

      const target = {
        capabilities: EPSON_CAPS,
        profile: EPSON_24_SELFLAM_PROFILE,
        rasterizeMonochrome: false,
      };
      await expect(exportUnifiedPage(doc, target)).rejects.toThrow("内容全部超出可打印区");
      await expect(exportUnifiedPages(doc, {}, target)).rejects.toThrow("内容全部超出可打印区");
      await expect(exportUnifiedPng(doc, { targetSpec: target })).rejects.toThrow(
        "内容全部超出可打印区",
      );

      // Move to printable white zone y = 2 mm -> succeeds
      block.y_mm = 2;
      const batch = await exportUnifiedPages(doc, {}, target);
      expect(batch.pages).toHaveLength(1);
    } finally {
      restore();
    }
  });

  it("Audit case 3: QL 62 mm bicolor multi-tile blocks blank tile 2 (both [2] and [1,2]) naming tile 2; selecting content tile [1] succeeds", async () => {
    const restore = installStub2DCanvas();
    try {
      const doc = createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 120,
        heightMm: 62,
        dpi: 300,
      });
      doc.canvas.margins_mm = { top: 2, right: 2, bottom: 2, left: 2 };
      const block = createUnifiedObject("shape", doc, {
        id: "tile1-blk",
        shape_kind: "rect",
        x_mm: 10,
        y_mm: 15,
        width_mm: 20,
        height_mm: 20,
        fill_pattern: "solid",
        fill_color: "#D62828",
      });
      doc.objects.push(block);

      const baseTarget = { capabilities: QL_CAPS, profile: QL_62_BICOLOR_PROFILE };
      // Only blank tile 2 selected -> blocked and explicitly names tile 2
      await expect(
        exportUnifiedPages(
          doc,
          {},
          {
            ...baseTarget,
            tiling: {
              enabled: true,
              width_mm: 60,
              height_mm: 62,
              overlap_mm: 0,
              selected_tiles: [2],
            },
          },
        ),
      ).rejects.toThrow("第 2 块分片");

      // Both tiles [1, 2] selected while tile 2 is blank -> still blocked naming tile 2
      await expect(
        exportUnifiedPages(
          doc,
          {},
          {
            ...baseTarget,
            tiling: {
              enabled: true,
              width_mm: 60,
              height_mm: 62,
              overlap_mm: 0,
              selected_tiles: [1, 2],
            },
          },
        ),
      ).rejects.toThrow("第 2 块分片");

      // Selecting only tile 1 (which contains the red block) -> succeeds
      const ok1 = await exportUnifiedPages(
        doc,
        {},
        {
          ...baseTarget,
          tiling: {
            enabled: true,
            width_mm: 60,
            height_mm: 62,
            overlap_mm: 0,
            selected_tiles: [1],
          },
        },
      );
      expect(ok1.pages).toHaveLength(1);
      expect(ok1.pages[0]?.tileNumber).toBe(1);

      // Moving block into tile 2 and selecting [2] -> succeeds
      block.x_mm = 70;
      const ok2 = await exportUnifiedPages(
        doc,
        {},
        {
          ...baseTarget,
          tiling: {
            enabled: true,
            width_mm: 60,
            height_mm: 62,
            overlap_mm: 0,
            selected_tiles: [2],
          },
        },
      );
      expect(ok2.pages).toHaveLength(1);
      expect(ok2.pages[0]?.tileNumber).toBe(2);
    } finally {
      restore();
    }
  });

  it("reports fullyClippedObjectIds, partiallyClippedObjectIds, and emits warning when another object survives", async () => {
    const restore = installStub2DCanvas();
    try {
      const spanMm = (236 * 25.4) / 300;
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: spanMm,
        heightMm: spanMm,
        dpi: 300,
      });
      doc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      doc.canvas.label_shape = QL_24DIA_SHAPE;
      const visibleObj = createUnifiedObject("shape", doc, {
        id: "ok-center",
        shape_kind: "rect",
        x_mm: 8,
        y_mm: 8,
        width_mm: 4,
        height_mm: 4,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      const fullyClippedObj = createUnifiedObject("shape", doc, {
        id: "corner-lost",
        shape_kind: "rect",
        x_mm: 0.5,
        y_mm: 0.5,
        width_mm: 2,
        height_mm: 2,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      const partialObj = createUnifiedObject("shape", doc, {
        id: "edge-partial",
        shape_kind: "rect",
        x_mm: 2,
        y_mm: 2,
        width_mm: 6,
        height_mm: 6,
        fill_pattern: "solid",
        fill_color: "#000000",
      });
      doc.objects.push(visibleObj, fullyClippedObj, partialObj);

      const stubCanvas = document.createElement("canvas");
      stubCanvas.width = 236;
      stubCanvas.height = 236;
      const judgment = await judgeFinalOutputPages([
        {
          doc,
          canvas: stubCanvas,
          wireWidthPx: 236,
          wireHeightPx: 236,
          widthMm: spanMm,
          heightMm: spanMm,
          profile: QL_24DIA_PROFILE,
          capabilities: QL_CAPS,
        },
      ]);
      expect(judgment.canSubmit).toBe(true);
      expect(judgment.fullyClippedObjectIds).toEqual(["corner-lost"]);
      expect(judgment.partiallyClippedObjectIds).toEqual(["edge-partial"]);
      expect(judgment.warnings).toContain("部分对象已完全超出可打印区");

      // Batch export also surfaces that warning
      const batch = await exportUnifiedPages(
        doc,
        {},
        { capabilities: QL_CAPS, profile: QL_24DIA_PROFILE, rasterizeMonochrome: false },
      );
      expect(batch.warnings).toContain("部分对象已完全超出可打印区");
    } finally {
      restore();
    }
  });
});
