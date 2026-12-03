// @vitest-environment happy-dom
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import {
  createDefaultMonoImageSettings,
  createDefaultUnifiedDocument,
  type MonoImageSettings,
  type UnifiedDocument,
  type UnifiedImageObject,
  type UnifiedShapeObject,
} from "../../model/index.ts";
import { prepareUnifiedMonoPages } from "../export/unified-mono-pipeline.ts";
import { ImageCache } from "../image-cache.ts";
import { renderUnifiedMonoDocument } from "./mono-document-renderer.ts";
import { drawUnifiedImageOnContext } from "./mono-draw-media.ts";
import {
  applyMonochromeSettingsToRgba,
  convertRgbaToMonochromeGray,
  isNeutralMonoImageSettings,
  normalizeMonoImageSettingsForConvert,
  serializeMonoImageSettingsKey,
  shouldUseInlineOriginalForMonoImage,
} from "./mono-image-convert.ts";

interface PixelSurface {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

const surfaces = new WeakMap<HTMLCanvasElement, PixelSurface>();
const originalGetContext = HTMLCanvasElement.prototype.getContext;
const originalToDataURL = HTMLCanvasElement.prototype.toDataURL;

function ensureSurface(canvas: HTMLCanvasElement): PixelSurface {
  const w = Math.max(1, Math.round(canvas.width || 1));
  const h = Math.max(1, Math.round(canvas.height || 1));
  const hit = surfaces.get(canvas);
  if (hit && hit.width === w && hit.height === h) return hit;
  const fresh: PixelSurface = { width: w, height: h, data: new Uint8ClampedArray(w * h * 4) };
  surfaces.set(canvas, fresh);
  return fresh;
}

function parseColor(style: string): [number, number, number, number] {
  const s = style.trim().toLowerCase();
  if (s === "#fff" || s === "#ffffff") return [255, 255, 255, 255];
  if (s === "#000" || s === "#000000") return [0, 0, 0, 255];
  if (/^#[0-9a-f]{6}$/.test(s)) {
    return [
      Number.parseInt(s.slice(1, 3), 16),
      Number.parseInt(s.slice(3, 5), 16),
      Number.parseInt(s.slice(5, 7), 16),
      255,
    ];
  }
  return [0, 0, 0, 255];
}

function createPixelContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  let fillStyle = "#000000";
  let strokeStyle = "#000000";
  let tx = 0;
  let ty = 0;
  let sx = 1;
  let sy = 1;
  let pathRect: { x: number; y: number; w: number; h: number } | null = null;
  const stack: Array<{ tx: number; ty: number; sx: number; sy: number }> = [];

  const paintBox = (x: number, y: number, w: number, h: number, color: string) => {
    const surf = ensureSurface(canvas);
    const [r, g, b, a] = parseColor(color);
    const gx0 = Math.round(tx + x * sx);
    const gy0 = Math.round(ty + y * sy);
    const gx1 = Math.round(tx + (x + w) * sx);
    const gy1 = Math.round(ty + (y + h) * sy);
    const x0 = Math.max(0, Math.min(gx0, gx1));
    const y0 = Math.max(0, Math.min(gy0, gy1));
    const x1 = Math.min(surf.width, Math.max(gx0, gx1));
    const y1 = Math.min(surf.height, Math.max(gy0, gy1));
    for (let py = y0; py < y1; py += 1) {
      for (let px = x0; px < x1; px += 1) {
        const off = (py * surf.width + px) * 4;
        surf.data[off] = r;
        surf.data[off + 1] = g;
        surf.data[off + 2] = b;
        surf.data[off + 3] = a;
      }
    }
  };

  return {
    canvas,
    get fillStyle() {
      return fillStyle;
    },
    set fillStyle(v: string) {
      fillStyle = String(v);
    },
    get strokeStyle() {
      return strokeStyle;
    },
    set strokeStyle(v: string) {
      strokeStyle = String(v);
    },
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    miterLimit: 10,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    globalAlpha: 1,
    globalCompositeOperation: "source-over",
    imageSmoothingEnabled: true,
    save: () => stack.push({ tx, ty, sx, sy }),
    restore: () => {
      const prev = stack.pop();
      if (prev) {
        tx = prev.tx;
        ty = prev.ty;
        sx = prev.sx;
        sy = prev.sy;
      }
    },
    scale: (x: number, y: number) => {
      sx *= x;
      sy *= y;
    },
    translate: (x: number, y: number) => {
      tx += x * sx;
      ty += y * sy;
    },
    rotate: noop,
    transform: noop,
    setTransform: () => {
      tx = 0;
      ty = 0;
      sx = 1;
      sy = 1;
    },
    getTransform: () => ({ a: sx, b: 0, c: 0, d: sy, e: tx, f: ty }),
    beginPath: () => {
      pathRect = null;
    },
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    arc: noop,
    arcTo: noop,
    ellipse: noop,
    rect: (x: number, y: number, w: number, h: number) => {
      pathRect = { x, y, w, h };
    },
    fill: () => {
      if (pathRect) paintBox(pathRect.x, pathRect.y, pathRect.w, pathRect.h, fillStyle);
    },
    stroke: noop,
    clip: noop,
    setLineDash: noop,
    getLineDash: () => [],
    fillText: noop,
    strokeText: noop,
    measureText: (text: string) => ({ width: text.length * 6 }),
    createPattern: () => ({}),
    clearRect: (x: number, y: number, w: number, h: number) => {
      const surf = ensureSurface(canvas);
      const x0 = Math.max(0, Math.floor(x));
      const y0 = Math.max(0, Math.floor(y));
      const x1 = Math.min(surf.width, Math.ceil(x + w));
      const y1 = Math.min(surf.height, Math.ceil(y + h));
      for (let py = y0; py < y1; py += 1) {
        for (let px = x0; px < x1; px += 1) {
          const off = (py * surf.width + px) * 4;
          surf.data[off] = 0;
          surf.data[off + 1] = 0;
          surf.data[off + 2] = 0;
          surf.data[off + 3] = 0;
        }
      }
    },
    fillRect: (x: number, y: number, w: number, h: number) => paintBox(x, y, w, h, fillStyle),
    strokeRect: noop,
    createImageData: (w: number, h: number) => ({
      width: Math.max(1, Math.round(w)),
      height: Math.max(1, Math.round(h)),
      data: new Uint8ClampedArray(Math.max(1, Math.round(w)) * Math.max(1, Math.round(h)) * 4),
    }),
    getImageData: (x: number, y: number, w: number, h: number) => {
      const surf = ensureSurface(canvas);
      const rw = Math.max(1, Math.round(w));
      const rh = Math.max(1, Math.round(h));
      const out = new Uint8ClampedArray(rw * rh * 4);
      const ix = Math.round(x);
      const iy = Math.round(y);
      for (let py = 0; py < rh; py += 1) {
        const syPos = iy + py;
        if (syPos < 0 || syPos >= surf.height) continue;
        for (let px = 0; px < rw; px += 1) {
          const sxPos = ix + px;
          if (sxPos < 0 || sxPos >= surf.width) continue;
          const sOff = (syPos * surf.width + sxPos) * 4;
          const dOff = (py * rw + px) * 4;
          out[dOff] = surf.data[sOff] ?? 0;
          out[dOff + 1] = surf.data[sOff + 1] ?? 0;
          out[dOff + 2] = surf.data[sOff + 2] ?? 0;
          out[dOff + 3] = surf.data[sOff + 3] ?? 0;
        }
      }
      return { width: rw, height: rh, data: out };
    },
    putImageData: (imgData: ImageData, dx: number, dy: number) => {
      const surf = ensureSurface(canvas);
      const ox = Math.round(dx);
      const oy = Math.round(dy);
      for (let py = 0; py < imgData.height; py += 1) {
        const tyPos = oy + py;
        if (tyPos < 0 || tyPos >= surf.height) continue;
        for (let px = 0; px < imgData.width; px += 1) {
          const txPos = ox + px;
          if (txPos < 0 || txPos >= surf.width) continue;
          const sOff = (py * imgData.width + px) * 4;
          const dOff = (tyPos * surf.width + txPos) * 4;
          surf.data[dOff] = imgData.data[sOff] ?? 0;
          surf.data[dOff + 1] = imgData.data[sOff + 1] ?? 0;
          surf.data[dOff + 2] = imgData.data[sOff + 2] ?? 0;
          surf.data[dOff + 3] = imgData.data[sOff + 3] ?? 0;
        }
      }
    },
    drawImage: (
      img: HTMLCanvasElement,
      a1: number,
      a2: number,
      a3?: number,
      a4?: number,
      a5?: number,
      a6?: number,
      a7?: number,
      a8?: number,
    ) => {
      const srcSurf = ensureSurface(img);
      const dstSurf = ensureSurface(canvas);
      let srcX = 0;
      let srcY = 0;
      let srcW = srcSurf.width;
      let srcH = srcSurf.height;
      let dstX = a1;
      let dstY = a2;
      let dstW = a3 ?? srcSurf.width;
      let dstH = a4 ?? srcSurf.height;
      if (a8 !== undefined && a7 !== undefined && a6 !== undefined && a5 !== undefined) {
        srcX = a1;
        srcY = a2;
        srcW = a3 ?? srcSurf.width;
        srcH = a4 ?? srcSurf.height;
        dstX = a5;
        dstY = a6;
        dstW = a7;
        dstH = a8;
      }
      const xStart = tx + dstX * sx;
      const yStart = ty + dstY * sy;
      const xEnd = tx + (dstX + dstW) * sx;
      const yEnd = ty + (dstY + dstH) * sy;
      const minX = Math.max(0, Math.floor(Math.min(xStart, xEnd)));
      const maxX = Math.min(dstSurf.width, Math.ceil(Math.max(xStart, xEnd)));
      const minY = Math.max(0, Math.floor(Math.min(yStart, yEnd)));
      const maxY = Math.min(dstSurf.height, Math.ceil(Math.max(yStart, yEnd)));
      const spanX = Math.max(1e-6, Math.abs(xEnd - xStart));
      const spanY = Math.max(1e-6, Math.abs(yEnd - yStart));
      const flipX = xEnd < xStart;
      const flipY = yEnd < yStart;
      for (let py = minY; py < maxY; py += 1) {
        const vRaw = (py + 0.5 - Math.min(yStart, yEnd)) / spanY;
        const v = flipY ? 1 - vRaw : vRaw;
        const syIdx = Math.min(srcSurf.height - 1, Math.max(0, Math.floor(srcY + v * srcH)));
        for (let px = minX; px < maxX; px += 1) {
          const uRaw = (px + 0.5 - Math.min(xStart, xEnd)) / spanX;
          const u = flipX ? 1 - uRaw : uRaw;
          const sxIdx = Math.min(srcSurf.width - 1, Math.max(0, Math.floor(srcX + u * srcW)));
          const sOff = (syIdx * srcSurf.width + sxIdx) * 4;
          if ((srcSurf.data[sOff + 3] ?? 0) === 0) continue;
          const dOff = (py * dstSurf.width + px) * 4;
          dstSurf.data[dOff] = srcSurf.data[sOff] ?? 0;
          dstSurf.data[dOff + 1] = srcSurf.data[sOff + 1] ?? 0;
          dstSurf.data[dOff + 2] = srcSurf.data[sOff + 2] ?? 0;
          dstSurf.data[dOff + 3] = 255;
        }
      }
    },
  } as unknown as CanvasRenderingContext2D;
}

function makePatternRgba(width: number, height: number): Uint8ClampedArray {
  const rgba = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const off = (y * width + x) * 4;
      const r = Math.round((x / Math.max(1, width - 1)) * 255);
      const g = Math.round((y / Math.max(1, height - 1)) * 255);
      const b = ((x * 17 + y * 31) % 256) & 255;
      rgba[off] = r;
      rgba[off + 1] = g;
      rgba[off + 2] = b;
      rgba[off + 3] = 255;
    }
  }
  return rgba;
}

function makeSolidCanvas(w: number, h: number, gray: number): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const s = ensureSurface(c);
  for (let i = 0; i < s.data.length; i += 4) {
    s.data[i] = gray;
    s.data[i + 1] = gray;
    s.data[i + 2] = gray;
    s.data[i + 3] = 255;
  }
  return c;
}

function makeImageObj(
  id: string,
  imageSettings: MonoImageSettings | null,
  overrides: Partial<UnifiedImageObject> = {},
): UnifiedImageObject {
  return {
    id,
    type: "image",
    name: id,
    parent_id: null,
    x_mm: 0,
    y_mm: 0,
    width_mm: 16,
    height_mm: 16,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    asset_id: "img-a",
    natural_width: 16,
    natural_height: 16,
    fit: "stretch",
    crop_rect: { x: 0, y: 0, w: 1, h: 1 },
    trim_shape: "rectangle",
    transparent_bg: false,
    filter: { preset: "none", brightness: 0, contrast: 0, saturation: 0 },
    bicolor_mode: "dither",
    image_settings: imageSettings,
    ...overrides,
  };
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function patched(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    return contextId === "2d" ? createPixelContext(this) : null;
  } as typeof HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.toDataURL = function patchedUrl(this: HTMLCanvasElement) {
    const surf = ensureSurface(this);
    let binary = "";
    for (let i = 0; i < surf.data.length; i += 1) {
      binary += String.fromCharCode(surf.data[i] ?? 0);
    }
    return `data:image/png;base64,${btoa(binary)}`;
  };
});

afterAll(() => {
  HTMLCanvasElement.prototype.getContext = originalGetContext;
  HTMLCanvasElement.prototype.toDataURL = originalToDataURL;
});

describe("mono-image-convert algorithms and edge cases", () => {
  it("normalizes settings, detects neutrality, and produces distinct outputs for all 5 algorithms", () => {
    expect(isNeutralMonoImageSettings(createDefaultMonoImageSettings())).toBe(true);
    expect(isNeutralMonoImageSettings({ invert: true })).toBe(false);
    expect(isNeutralMonoImageSettings({ threshold: 180 })).toBe(false);
    expect(isNeutralMonoImageSettings({ algorithm: "bayer" })).toBe(false);

    const normalized = normalizeMonoImageSettingsForConvert({
      adaptive_window: 10, // even -> promoted to odd 11
      brightness: 99, // clamped to 1
      contrast: 0, // clamped to 0.1
    });
    expect(normalized.adaptive_window).toBe(11);
    expect(normalized.brightness).toBe(1);
    expect(normalized.contrast).toBe(0.1);
    expect(serializeMonoImageSettingsKey({ invert: false })).not.toBe(
      serializeMonoImageSettingsKey({ invert: true }),
    );

    const rgba = makePatternRgba(24, 24);
    const results = new Map<string, Uint8Array>();
    for (const alg of ["threshold", "otsu", "sauvola", "floyd_steinberg", "bayer"] as const) {
      const out = convertRgbaToMonochromeGray(rgba, 24, 24, {
        algorithm: alg,
        threshold: 128,
        adaptive_window: 9,
        adaptive_k: 0.2,
      });
      // Every pixel must be strictly 0 or 255
      for (const px of out) {
        expect(px === 0 || px === 255).toBe(true);
      }
      results.set(alg, out);
    }

    // Dithering algorithms and adaptive Sauvola produce distinct patterns from fixed threshold
    expect(results.get("floyd_steinberg")).not.toEqual(results.get("threshold"));
    expect(results.get("bayer")).not.toEqual(results.get("threshold"));
    expect(results.get("sauvola")).not.toEqual(results.get("threshold"));
    expect(results.get("floyd_steinberg")).not.toEqual(results.get("bayer"));

    // Tone adjustments (brightness, contrast, gamma, sharpen, auto_contrast, invert) each take effect
    const base = convertRgbaToMonochromeGray(rgba, 24, 24, {
      algorithm: "threshold",
      threshold: 128,
    });
    const bright = convertRgbaToMonochromeGray(rgba, 24, 24, {
      algorithm: "threshold",
      threshold: 128,
      brightness: 0.4,
    });
    const inverted = convertRgbaToMonochromeGray(rgba, 24, 24, {
      algorithm: "threshold",
      threshold: 128,
      invert: true,
    });
    const sharpened = applyMonochromeSettingsToRgba(rgba, 24, 24, {
      algorithm: "threshold",
      threshold: 128,
      sharpen: 1.5,
      auto_contrast: true,
      gamma: 1.6,
      contrast: 1.4,
    });
    expect(bright).not.toEqual(base);
    expect(inverted.every((v, idx) => v === 255 - (base[idx] ?? 0))).toBe(true);
    expect(sharpened.length).toBe(24 * 24 * 4);
  });

  it("composites semi-transparent RGBA over white before binarization matching backend imaging::convert", () => {
    // 2x1: black pixel with alpha=0 (fully transparent -> white 255), black pixel with alpha=255 (-> black 0)
    const rgba = new Uint8ClampedArray([0, 0, 0, 0, 0, 0, 0, 255]);
    const gray = convertRgbaToMonochromeGray(rgba, 2, 1, {
      algorithm: "threshold",
      threshold: 128,
    });
    expect(Array.from(gray)).toEqual([255, 0]);
  });

  it("isolates transparent_bg keying cache when per-image image_settings changes", () => {
    // White border surrounding a dark gray center (80)
    const src = makeSolidCanvas(12, 12, 255);
    const surf = ensureSurface(src);
    for (let y = 3; y < 9; y += 1) {
      for (let x = 3; x < 9; x += 1) {
        const off = (y * 12 + x) * 4;
        surf.data[off] = 80;
        surf.data[off + 1] = 80;
        surf.data[off + 2] = 80;
        surf.data[off + 3] = 255;
      }
    }

    const renderWithSettings = (invert: boolean): Uint8ClampedArray => {
      const target = document.createElement("canvas");
      target.width = 12;
      target.height = 12;
      const ctx = target.getContext("2d");
      expect(ctx).not.toBeNull();
      if (ctx) {
        ctx.fillStyle = "#FFFFFF";
        ctx.fillRect(0, 0, 12, 12);
        const obj = makeImageObj(
          "keyed",
          { ...createDefaultMonoImageSettings(), threshold: 128, invert },
          {
            transparent_bg: true,
            natural_width: 12,
            natural_height: 12,
            width_mm: 12,
            height_mm: 12,
          },
        );
        drawUnifiedImageOnContext(ctx, obj, "monochrome", src, "shared-key-id", 12, 12);
      }
      return ensureSurface(target).data;
    };

    const normal = renderWithSettings(false);
    const inverted = renderWithSettings(true);
    // Center pixel (6,6): dark gray 80 -> black (0) normally; when inverted -> white (255)
    const centerOff = (6 * 12 + 6) * 4;
    expect(normal[centerOff]).toBe(0);
    expect(inverted[centerOff]).toBe(255);
  });

  it("prefers inline_original for migrated legacy v1 images that already carry baked inline_source + image_settings", async () => {
    const origCanvas = makeSolidCanvas(8, 8, 40); // dark -> black normally, white when inverted
    const bakedCanvas = makeSolidCanvas(8, 8, 255); // already inverted white

    const legacyObj = makeImageObj(
      "legacy-baked",
      { ...createDefaultMonoImageSettings(), threshold: 128, invert: true },
      {
        asset_id: null,
        inline_source: "data:image/png;base64,BAKED",
        inline_original: "data:image/png;base64,ORIG",
        width_mm: 8,
        height_mm: 8,
        natural_width: 8,
        natural_height: 8,
      },
    );
    expect(shouldUseInlineOriginalForMonoImage(legacyObj, "monochrome")).toBe(true);
    expect(shouldUseInlineOriginalForMonoImage(legacyObj, "full_color")).toBe(false);

    const doc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 8,
        heightMm: 8,
        dpi: 254,
      }),
      objects: [legacyObj],
    };
    const res = await renderUnifiedMonoDocument(doc, {
      dots_per_mm: 1,
      encodePng: false,
      loadInlineImage: async (src) => (src.includes("ORIG") ? origCanvas : bakedCanvas),
    });
    // Dark original (40) inverted ONCE -> white (255), NOT double-inverted back to black (0)
    expect(ensureSurface(res.canvas).data[0]).toBe(255);
  });

  it("respects z-order of objects stacked above per-image overrides and mirrors/tiles mask accurately", async () => {
    const darkImg = makeSolidCanvas(16, 16, 40); // dark -> black when invert=false
    const cache = new ImageCache();
    cache.put("img-a", darkImg);

    // Top-right 8x16 solid black rect placed ABOVE the per-image override;
    // under doc invert=true, this top rect must become white (255), while uncovered image pixels stay black (0).
    const topBlackRect: UnifiedShapeObject = {
      id: "top-rect",
      type: "shape",
      name: "Top Rect",
      parent_id: null,
      x_mm: 8,
      y_mm: 0,
      width_mm: 8,
      height_mm: 16,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      shape_kind: "rect",
      radius_mm: 0,
      sides: 4,
      star: false,
      star_ratio: 50,
      arc_kind: "pie",
      start_angle: 0,
      end_angle: 270,
      fill_color: "#000000",
      fill_pattern: "solid",
      stroke_color: "none",
      stroke_width_mm: 0,
      line_style: "solid",
      dash: [],
    };

    const doc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 16,
        heightMm: 16,
        dpi: 254,
      }),
      mirror_output: true,
      image_settings: { ...createDefaultMonoImageSettings(), threshold: 128, invert: true },
      objects: [
        makeImageObj(
          "bg-img",
          { ...createDefaultMonoImageSettings(), threshold: 128, invert: false },
          { x_mm: 0, y_mm: 0, width_mm: 16, height_mm: 16 },
        ),
        topBlackRect,
      ],
    };

    let sentRgba = new Uint8ClampedArray(0);
    const convertStub = vi.fn(async (payloadBase64: string) => {
      const bin = atob(payloadBase64);
      sentRgba = new Uint8ClampedArray(bin.length);
      for (let i = 0; i < bin.length; i += 1) sentRgba[i] = bin.charCodeAt(i);
      return { png_base64: payloadBase64, width: 16, height: 16, black_ratio: 0.5, warnings: [] };
    });

    await prepareUnifiedMonoPages(
      doc,
      {},
      { dots_per_mm: 1, rasterizeMonochrome: true },
      { imageCache: cache, convertMonochromeImage: convertStub },
    );

    // Before mirror: x in [0..7] is uncovered dark image (override invert=false -> black 0),
    // x in [8..15] is top black rect (follows doc invert=true -> white 255).
    // After mirror_output=true: x=2 is now the mirrored top rect (white 255), x=13 is mirrored image (black 0)!
    expect(sentRgba[(8 * 16 + 2) * 4]).toBe(255);
    expect(sentRgba[(8 * 16 + 13) * 4]).toBe(0);
  });
});
