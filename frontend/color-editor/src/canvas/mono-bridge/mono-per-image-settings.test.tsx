// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import type Konva from "konva";
import { Layer, Stage } from "react-konva";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import {
  createDefaultMonoImageSettings,
  createDefaultUnifiedDocument,
  type MonoImageSettings,
  type UnifiedDocument,
  type UnifiedImageObject,
} from "../../model/index.ts";
import { prepareUnifiedMonoPages, renderUnifiedMonoPage } from "../export/unified-mono-pipeline.ts";
import { ImageCache } from "../image-cache.ts";
import { UnifiedImageNode } from "../nodes/UnifiedImageNode.tsx";
import { renderUnifiedMonoDocument } from "./mono-document-renderer.ts";
import { drawUnifiedImageOnContext } from "./mono-draw-media.ts";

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
  const existing = surfaces.get(canvas);
  if (existing && existing.width === w && existing.height === h) {
    return existing;
  }
  const fresh: PixelSurface = {
    width: w,
    height: h,
    data: new Uint8ClampedArray(w * h * 4),
  };
  surfaces.set(canvas, fresh);
  return fresh;
}

function parseSimpleFillColor(style: string): [number, number, number, number] {
  const s = style.trim().toLowerCase();
  if (s === "#fff" || s === "#ffffff" || s === "white") return [255, 255, 255, 255];
  if (s === "#000" || s === "#000000" || s === "black") return [0, 0, 0, 255];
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

function createPixelBacked2dContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const noop = () => {};
  let fillStyle = "#000000";
  let strokeStyle = "#000000";
  let tx = 0;
  let ty = 0;
  let sx = 1;
  let sy = 1;
  const stack: Array<{ tx: number; ty: number; sx: number; sy: number }> = [];

  const ctx = {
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
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save: () => {
      stack.push({ tx, ty, sx, sy });
    },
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
    resetTransform: () => {
      tx = 0;
      ty = 0;
      sx = 1;
      sy = 1;
    },
    getTransform: () => ({ a: sx, b: 0, c: 0, d: sy, e: tx, f: ty }),
    beginPath: noop,
    closePath: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    arc: noop,
    arcTo: noop,
    ellipse: noop,
    rect: noop,
    fill: noop,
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
    fillRect: (x: number, y: number, w: number, h: number) => {
      const surf = ensureSurface(canvas);
      const [r, g, b, a] = parseSimpleFillColor(fillStyle);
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
    },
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
          const srcOff = (syPos * surf.width + sxPos) * 4;
          const dstOff = (py * rw + px) * 4;
          out[dstOff] = surf.data[srcOff] ?? 0;
          out[dstOff + 1] = surf.data[srcOff + 1] ?? 0;
          out[dstOff + 2] = surf.data[srcOff + 2] ?? 0;
          out[dstOff + 3] = surf.data[srcOff + 3] ?? 0;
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
          const srcOff = (py * imgData.width + px) * 4;
          const dstOff = (tyPos * surf.width + txPos) * 4;
          surf.data[dstOff] = imgData.data[srcOff] ?? 0;
          surf.data[dstOff + 1] = imgData.data[srcOff + 1] ?? 0;
          surf.data[dstOff + 2] = imgData.data[srcOff + 2] ?? 0;
          surf.data[dstOff + 3] = imgData.data[srcOff + 3] ?? 0;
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
          const sa = srcSurf.data[sOff + 3] ?? 0;
          if (sa === 0) continue;
          const dOff = (py * dstSurf.width + px) * 4;
          if (sa === 255) {
            dstSurf.data[dOff] = srcSurf.data[sOff] ?? 0;
            dstSurf.data[dOff + 1] = srcSurf.data[sOff + 1] ?? 0;
            dstSurf.data[dOff + 2] = srcSurf.data[sOff + 2] ?? 0;
            dstSurf.data[dOff + 3] = 255;
          } else {
            const alpha = sa / 255;
            dstSurf.data[dOff] = Math.round(
              (srcSurf.data[sOff] ?? 0) * alpha + (dstSurf.data[dOff] ?? 255) * (1 - alpha),
            );
            dstSurf.data[dOff + 1] = Math.round(
              (srcSurf.data[sOff + 1] ?? 0) * alpha + (dstSurf.data[dOff + 1] ?? 255) * (1 - alpha),
            );
            dstSurf.data[dOff + 2] = Math.round(
              (srcSurf.data[sOff + 2] ?? 0) * alpha + (dstSurf.data[dOff + 2] ?? 255) * (1 - alpha),
            );
            dstSurf.data[dOff + 3] = 255;
          }
        }
      }
    },
  };
  return ctx as unknown as CanvasRenderingContext2D;
}

function makeGradientCanvas(width = 16, height = 16): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const surf = ensureSurface(canvas);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const v = Math.round((x / Math.max(1, width - 1)) * 255);
      const off = (y * width + x) * 4;
      surf.data[off] = v;
      surf.data[off + 1] = v;
      surf.data[off + 2] = v;
      surf.data[off + 3] = 255;
    }
  }
  return canvas;
}

function makeImageObject(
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
    asset_id: "grad-asset",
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

function countBlackPixels(canvas: HTMLCanvasElement): number {
  const surf = ensureSurface(canvas);
  let black = 0;
  for (let i = 0; i < surf.data.length; i += 4) {
    if ((surf.data[i] ?? 255) < 128) black += 1;
  }
  return black;
}

function isStrictlyBinary(canvas: HTMLCanvasElement): boolean {
  const surf = ensureSurface(canvas);
  for (let i = 0; i < surf.data.length; i += 4) {
    const r = surf.data[i] ?? 0;
    const g = surf.data[i + 1] ?? 0;
    const b = surf.data[i + 2] ?? 0;
    if (!((r === 0 && g === 0 && b === 0) || (r === 255 && g === 255 && b === 255))) {
      return false;
    }
  }
  return true;
}

beforeAll(() => {
  HTMLCanvasElement.prototype.getContext = function patchedGetContext(
    this: HTMLCanvasElement,
    contextId: string,
  ) {
    return contextId === "2d" ? createPixelBacked2dContext(this) : null;
  } as typeof HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.toDataURL = function patchedToDataURL(this: HTMLCanvasElement) {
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

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("P-02 per-image monochrome image_settings stage and export parity", () => {
  it("applies per-image invert and threshold on both UnifiedImageNode stage and mono export with identical pixels", async () => {
    const src = makeGradientCanvas(16, 16);
    const cache = new ImageCache();
    cache.put("grad-asset", src);

    const normalSettings: MonoImageSettings = {
      ...createDefaultMonoImageSettings(),
      algorithm: "threshold",
      threshold: 128,
      invert: false,
    };
    const invertedSettings: MonoImageSettings = {
      ...normalSettings,
      threshold: 200,
      invert: true,
    };

    const renderStageObject = (obj: UnifiedImageObject): HTMLCanvasElement => {
      const refs = new Map<string, Konva.Group>();
      render(
        <Stage width={64} height={64}>
          <Layer>
            <UnifiedImageNode
              object={obj}
              colorMode="monochrome"
              pxPerMm={1}
              interactive={false}
              imageCache={cache}
              onSelect={() => {}}
              onDragStart={() => {}}
              onDragMove={() => {}}
              onDragEnd={() => {}}
              registerNodeRef={(id, node) => {
                if (node) refs.set(id, node);
                else refs.delete(id);
              }}
            />
          </Layer>
        </Stage>,
      );
      const out = document.createElement("canvas");
      out.width = 16;
      out.height = 16;
      const ctx = out.getContext("2d");
      expect(ctx).not.toBeNull();
      const group = refs.get(obj.id);
      expect(group).toBeDefined();
      if (ctx && group) {
        ctx.fillStyle = "#FFFFFF";
        ctx.fillRect(0, 0, 16, 16);
        const konvaCtx = { _context: ctx } as unknown as Konva.Context;
        for (const shape of group.find("Shape") as Konva.Shape[]) {
          const fn = shape.sceneFunc();
          if (typeof fn === "function") fn(konvaCtx, shape);
        }
      }
      cleanup();
      return out;
    };

    const objNormal = makeImageObject("img-normal", normalSettings);
    const objInverted = makeImageObject("img-inverted", invertedSettings);

    const stageNormal = renderStageObject(objNormal);
    const stageInverted = renderStageObject(objInverted);

    // Stage must render strictly 1-bit pixels when per-image settings are enabled
    expect(isStrictlyBinary(stageNormal)).toBe(true);
    expect(isStrictlyBinary(stageInverted)).toBe(true);
    // Changing threshold + invert must noticeably change the rendered stage pixels
    expect(ensureSurface(stageNormal).data).not.toEqual(ensureSurface(stageInverted).data);
    // Leftmost pixel (gray=0) is black in normal and white in inverted
    expect(ensureSurface(stageNormal).data[0]).toBe(0);
    expect(ensureSurface(stageInverted).data[0]).toBe(255);
    // Rightmost pixel (gray=255) is white in normal and black in inverted
    const rightOff = 15 * 4;
    expect(ensureSurface(stageNormal).data[rightOff]).toBe(255);
    expect(ensureSurface(stageInverted).data[rightOff]).toBe(0);

    // Export at 1 px/mm (dots_per_mm = 1) must match stage pixel-for-pixel
    const makeDoc = (obj: UnifiedImageObject): UnifiedDocument => ({
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 16,
        heightMm: 16,
        dpi: 254,
      }),
      objects: [obj],
    });
    const exportNormal = await renderUnifiedMonoDocument(makeDoc(objNormal), {
      dots_per_mm: 1,
      encodePng: false,
      loadAssetImage: async () => src,
    });
    const exportInverted = await renderUnifiedMonoDocument(makeDoc(objInverted), {
      dots_per_mm: 1,
      encodePng: false,
      loadAssetImage: async () => src,
    });

    expect(ensureSurface(exportNormal.canvas).data).toEqual(ensureSurface(stageNormal).data);
    expect(ensureSurface(exportInverted.canvas).data).toEqual(ensureSurface(stageInverted).data);
    expect(countBlackPixels(exportNormal.canvas)).not.toBe(countBlackPixels(exportInverted.canvas));
  });

  it("preserves per-image settings during export/print rasterization even when document image_settings is inverted", async () => {
    const src = makeGradientCanvas(16, 16);
    const doc: UnifiedDocument = {
      ...createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 32,
        heightMm: 16,
        dpi: 254,
      }),
      // Document-level setting inverts everything by default
      image_settings: {
        ...createDefaultMonoImageSettings(),
        algorithm: "threshold",
        threshold: 128,
        invert: true,
      },
      objects: [
        // Left half: follows document image_settings (null -> gets inverted)
        makeImageObject("img-follow", null, { x_mm: 0, y_mm: 0, width_mm: 16, height_mm: 16 }),
        // Right half: independent setting with invert: false (must NOT be inverted by doc.image_settings)
        makeImageObject(
          "img-override",
          {
            ...createDefaultMonoImageSettings(),
            algorithm: "threshold",
            threshold: 128,
            invert: false,
          },
          { x_mm: 16, y_mm: 0, width_mm: 16, height_mm: 16 },
        ),
      ],
    };

    const cache = new ImageCache();
    cache.put("grad-asset", src);

    const capturedPayloads: Array<{
      rgba: Uint8ClampedArray;
      settings: Partial<MonoImageSettings> | undefined;
    }> = [];
    const convertStub = vi.fn(
      async (payloadBase64: string, settings?: Partial<MonoImageSettings>) => {
        const bin = atob(payloadBase64);
        const rgba = new Uint8ClampedArray(bin.length);
        for (let i = 0; i < bin.length; i += 1) rgba[i] = bin.charCodeAt(i);
        capturedPayloads.push({ rgba, settings });
        return {
          png_base64: payloadBase64,
          width: 32,
          height: 16,
          black_ratio: 0.5,
          warnings: [],
        };
      },
    );

    const pageRes = await renderUnifiedMonoPage(
      doc,
      { dots_per_mm: 1, rasterizeMonochrome: true, encodePng: true },
      {},
      { imageCache: cache, convertMonochromeImage: convertStub },
    );
    expect(pageRes.monochrome).not.toBeNull();
    expect(capturedPayloads).toHaveLength(1);
    const sent = capturedPayloads[0];
    expect(sent).toBeDefined();
    // Left half x=0 (original dark gray=0) followed doc invert=true -> white (255)
    expect(sent?.rgba[0]).toBe(255);
    // Right half x=16 (original dark gray=0) used per-image invert=false -> black (0)
    expect(sent?.rgba[16 * 4]).toBe(0);
    // Right half x=31 (original bright gray=255) used per-image invert=false -> white (255)
    expect(sent?.rgba[31 * 4]).toBe(255);
    // Backend settings passed for final encoding must NOT invert the pre-composited result
    expect(sent?.settings?.invert).toBe(false);

    // Same guarantee through batch export / print pipeline (`prepareUnifiedMonoPages`)
    capturedPayloads.length = 0;
    await prepareUnifiedMonoPages(
      doc,
      {},
      { dots_per_mm: 1, rasterizeMonochrome: true },
      { imageCache: cache, convertMonochromeImage: convertStub },
    );
    expect(capturedPayloads).toHaveLength(1);
    expect(capturedPayloads[0]?.rgba[0]).toBe(255);
    expect(capturedPayloads[0]?.rgba[16 * 4]).toBe(0);
    expect(capturedPayloads[0]?.rgba[31 * 4]).toBe(255);
    expect(capturedPayloads[0]?.settings?.invert).toBe(false);
  });

  it("ignores per-image image_settings when colorMode is full_color or when image_settings is null", () => {
    const src = makeGradientCanvas(16, 16);
    const out = document.createElement("canvas");
    out.width = 16;
    out.height = 16;
    const ctx = out.getContext("2d");
    expect(ctx).not.toBeNull();
    if (!ctx) return;

    const obj = makeImageObject("img-color", {
      ...createDefaultMonoImageSettings(),
      algorithm: "threshold",
      threshold: 128,
      invert: true,
    });
    drawUnifiedImageOnContext(ctx, obj, "full_color", src, "grad-asset", 16, 16);
    // Mid-gray pixels remain non-binary in full_color
    expect(isStrictlyBinary(out)).toBe(false);
    expect(ensureSurface(out).data[0]).toBe(0);
  });
});
