/**
 * Pixel-level ink counting (mono 1-bit / bicolor black+red / full-color white-composited RGB)
 * and true-shape geometric clipping evaluation against `CompiledFinalOutputMask`.
 *
 * Used exclusively by `final-output-page-judgment.ts` and `unified-mono-prep.ts` so every
 * surface shares one single source of truth.
 */
import {
  type BicolorImageMode,
  type CanvasPointMm,
  classifyTwoColorPixel,
  isEffectivelyVisible,
  resolvePageFrameBoxMm,
  separateBicolorImage,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedObject,
} from "../../model/index.ts";
import { editorShapes } from "../../shared-mono/index.ts";
import { resolveSizingTextContent, type TextSizeMeasureOptions } from "../../store/index.ts";
import { resolveObjectTrueShapeTarget } from "../../store/unified-shape-hit-test.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import { createOffscreenCanvas } from "../image-processing.ts";
import { isCutLinePrintable } from "./cut-line-render.ts";
import type { CompiledFinalOutputMask } from "./final-output-mask.ts";

export type OutputObjectClipStatus = "visible" | "partially_clipped" | "fully_clipped";
export type OutputClipReason =
  | "paper"
  | "outline"
  | "center_hole"
  | "laminate_zone"
  | "keepout"
  | "tile";

export interface FinalOutputObjectClipping {
  readonly objectId: string;
  readonly status: OutputObjectClipStatus;
  readonly reason: OutputClipReason | null;
}

export interface FinalOutputPageInkStats {
  readonly totalPrintablePixels: number;
  readonly inkPixels: number;
  readonly blackDots: number;
  readonly redDots: number;
  readonly unmaskedInkPixels: number;
  readonly usedPixelRaster: boolean;
}

let cachedNativeCanvas2D: boolean | null = null;

/**
 * Detects whether the current runtime has a real rasterizing Canvas2D implementation
 * (browsers / Chromium) as opposed to happy-dom or spied/mocked stub contexts.
 */
export function hasNativeCanvas2DRasterizer(canvas?: HTMLCanvasElement | null): boolean {
  if (typeof document === "undefined" || typeof HTMLCanvasElement === "undefined") {
    return false;
  }
  const protoGetContext = HTMLCanvasElement.prototype.getContext;
  if (
    typeof protoGetContext !== "function" ||
    (canvas && Object.hasOwn(canvas, "getContext")) ||
    !Function.prototype.toString.call(protoGetContext).includes("[native code]")
  ) {
    return false;
  }
  if (cachedNativeCanvas2D !== null) return cachedNativeCanvas2D;
  try {
    const probe = document.createElement("canvas");
    probe.width = 1;
    probe.height = 1;
    const ctx = probe.getContext("2d", { willReadFrequently: true });
    if (!ctx || typeof ctx.fillRect !== "function" || typeof ctx.getImageData !== "function") {
      cachedNativeCanvas2D = false;
      return false;
    }
    ctx.fillStyle = "#000000";
    ctx.fillRect(0, 0, 1, 1);
    const data = ctx.getImageData(0, 0, 1, 1).data;
    cachedNativeCanvas2D =
      data.length >= 4 && data[0] === 0 && data[1] === 0 && data[2] === 0 && data[3] === 255;
  } catch {
    cachedNativeCanvas2D = false;
  }
  return cachedNativeCanvas2D;
}

function isPureWhiteOrTransparent(color: string | null | undefined): boolean {
  if (!color) return true;
  const norm = color.trim().toUpperCase();
  return (
    norm === "#FFF" ||
    norm === "#FFFFFF" ||
    norm === "#FFFFFFFF" ||
    norm === "WHITE" ||
    norm === "TRANSPARENT" ||
    norm === "NONE"
  );
}

function parseHexColorRgb(color: string | null | undefined): [number, number, number] | null {
  if (!color) return null;
  const trimmed = color.trim();
  const short = /^#([0-9a-fA-F]{3})$/.exec(trimmed);
  if (short) {
    const h = short[1]!;
    return [
      Number.parseInt(h[0]! + h[0]!, 16),
      Number.parseInt(h[1]! + h[1]!, 16),
      Number.parseInt(h[2]! + h[2]!, 16),
    ];
  }
  const full = /^#([0-9a-fA-F]{6})(?:[0-9a-fA-F]{2})?$/.exec(trimmed);
  if (full) {
    const h = full[1]!;
    return [
      Number.parseInt(h.slice(0, 2), 16),
      Number.parseInt(h.slice(2, 4), 16),
      Number.parseInt(h.slice(4, 6), 16),
    ];
  }
  return null;
}

function colorHasInkInMode(
  color: string | null | undefined,
  colorMode: UnifiedColorMode,
  bicolorMode: BicolorImageMode = "threshold",
): boolean {
  if (isPureWhiteOrTransparent(color)) return false;
  if (colorMode === "bicolor_black_red" && bicolorMode === "threshold") {
    const rgb = parseHexColorRgb(color);
    if (rgb) {
      const cls = classifyTwoColorPixel(rgb[0], rgb[1], rgb[2], 255);
      return cls.black || cls.red;
    }
  }
  return true;
}

/**
 * Counts actual ink pixels in an RGBA buffer according to `colorMode` and printable `mask`:
 * - `full_color`: white-composited `rW < 255 || gW < 255 || bW < 255` (`#FEFEFE` IS valid ink).
 * - `bicolor_black_red`: separated `black + red` dots matching Rust `separate_bicolor_rgba`.
 * - `monochrome`: luminance `< monoThreshold` (default `128`; exact on 1-bit PNGs).
 */
export function countRgbaInkPixels(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  colorMode: UnifiedColorMode,
  options: {
    readonly mask?: CompiledFinalOutputMask | null;
    readonly bicolorMode?: BicolorImageMode;
    readonly monoThreshold?: number;
  } = {},
): FinalOutputPageInkStats {
  const mask = options.mask ?? null;
  const totalPixels = width * height;
  if (totalPixels <= 0 || rgba.length < totalPixels * 4) {
    return {
      totalPrintablePixels: 0,
      inkPixels: 0,
      blackDots: 0,
      redDots: 0,
      unmaskedInkPixels: 0,
      usedPixelRaster: true,
    };
  }

  let totalPrintablePixels = 0;
  let inkPixels = 0;
  let blackDots = 0;
  let redDots = 0;
  let unmaskedInkPixels = 0;

  if (colorMode === "bicolor_black_red") {
    const mode = options.bicolorMode ?? "threshold";
    if (mode === "dither") {
      const sep = separateBicolorImage(rgba, width, height, "dither");
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          const idx = y * width + x;
          const allowed = !mask || mask.allowsPixel(x, y);
          if (allowed) totalPrintablePixels++;
          const isBlack = sep.blackPlane[idx] === 1;
          const isRed = sep.redPlane[idx] === 1;
          if (isBlack || isRed) {
            unmaskedInkPixels++;
            if (allowed) {
              if (isBlack) blackDots++;
              else redDots++;
              inkPixels++;
            }
          }
        }
      }
    } else {
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < width; x++) {
          const base = (y * width + x) * 4;
          const allowed = !mask || mask.allowsPixel(x, y);
          if (allowed) totalPrintablePixels++;
          const cls = classifyTwoColorPixel(
            rgba[base] ?? 255,
            rgba[base + 1] ?? 255,
            rgba[base + 2] ?? 255,
            rgba[base + 3] ?? 255,
          );
          if (cls.black || cls.red) {
            unmaskedInkPixels++;
            if (allowed) {
              if (cls.black) blackDots++;
              else redDots++;
              inkPixels++;
            }
          }
        }
      }
    }
    return {
      totalPrintablePixels,
      inkPixels,
      blackDots,
      redDots,
      unmaskedInkPixels,
      usedPixelRaster: true,
    };
  }

  if (colorMode === "monochrome") {
    const threshold = options.monoThreshold ?? 128;
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const base = (y * width + x) * 4;
        const allowed = !mask || mask.allowsPixel(x, y);
        if (allowed) totalPrintablePixels++;
        const a = rgba[base + 3] ?? 255;
        if (a === 0) continue;
        const r = rgba[base] ?? 255;
        const g = rgba[base + 1] ?? 255;
        const b = rgba[base + 2] ?? 255;
        const rW = a === 255 ? r : (r * a + 255 * (255 - a) + 127) >> 8;
        const gW = a === 255 ? g : (g * a + 255 * (255 - a) + 127) >> 8;
        const bW = a === 255 ? b : (b * a + 255 * (255 - a) + 127) >> 8;
        if (0.299 * rW + 0.587 * gW + 0.114 * bW < threshold) {
          unmaskedInkPixels++;
          if (allowed) {
            blackDots++;
            inkPixels++;
          }
        }
      }
    }
    return {
      totalPrintablePixels,
      inkPixels,
      blackDots,
      redDots: 0,
      unmaskedInkPixels,
      usedPixelRaster: true,
    };
  }

  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const base = (y * width + x) * 4;
      const allowed = !mask || mask.allowsPixel(x, y);
      if (allowed) totalPrintablePixels++;
      const a = rgba[base + 3] ?? 255;
      if (a === 0) continue;
      const r = rgba[base] ?? 255;
      const g = rgba[base + 1] ?? 255;
      const b = rgba[base + 2] ?? 255;
      const rW = a === 255 ? r : Math.round((r * a + 255 * (255 - a)) / 255);
      const gW = a === 255 ? g : Math.round((g * a + 255 * (255 - a)) / 255);
      const bW = a === 255 ? b : Math.round((b * a + 255 * (255 - a)) / 255);
      if (rW < 255 || gW < 255 || bW < 255) {
        unmaskedInkPixels++;
        if (allowed) inkPixels++;
      }
    }
  }
  return {
    totalPrintablePixels,
    inkPixels,
    blackDots: 0,
    redDots: 0,
    unmaskedInkPixels,
    usedPixelRaster: true,
  };
}

export function countCanvasInkPixels(
  canvas: HTMLCanvasElement,
  colorMode: UnifiedColorMode,
  options: {
    readonly mask?: CompiledFinalOutputMask | null;
    readonly bicolorMode?: BicolorImageMode;
    readonly monoThreshold?: number;
  } = {},
): FinalOutputPageInkStats | null {
  if (!hasNativeCanvas2DRasterizer(canvas)) return null;
  const w = canvas.width;
  const h = canvas.height;
  if (w <= 0 || h <= 0) {
    return {
      totalPrintablePixels: 0,
      inkPixels: 0,
      blackDots: 0,
      redDots: 0,
      unmaskedInkPixels: 0,
      usedPixelRaster: true,
    };
  }
  try {
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    if (!ctx || typeof ctx.getImageData !== "function") return null;
    const data = ctx.getImageData(0, 0, w, h).data;
    return countRgbaInkPixels(data, w, h, colorMode, options);
  } catch {
    return null;
  }
}

export async function decodePngBase64ToCanvas(
  pngBase64: string,
  expectedWidth: number,
  expectedHeight: number,
): Promise<HTMLCanvasElement | null> {
  if (!pngBase64 || typeof Image === "undefined") return null;
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error("PNG_DECODE_FAILED"));
      el.src = `data:image/png;base64,${pngBase64}`;
    });
    const w = img.naturalWidth || img.width || expectedWidth;
    const h = img.naturalHeight || img.height || expectedHeight;
    if (w <= 0 || h <= 0) return null;
    const canvas = createOffscreenCanvas(w, h);
    const ctx = canvas?.getContext("2d", { willReadFrequently: true });
    if (!canvas || !ctx) return null;
    ctx.fillStyle = "#FFFFFF";
    ctx.fillRect(0, 0, w, h);
    ctx.drawImage(img, 0, 0);
    return canvas;
  } catch {
    return null;
  }
}

function isPointInPolygonLocal(
  px: number,
  py: number,
  verts: ReadonlyArray<{ readonly x: number; readonly y: number }>,
): boolean {
  let inside = false;
  for (let i = 0, j = verts.length - 1; i < verts.length; j = i++) {
    const xi = verts[i]!.x;
    const yi = verts[i]!.y;
    const xj = verts[j]!.x;
    const yj = verts[j]!.y;
    if (yi > py !== yj > py && px < ((xj - xi) * (py - yi)) / (yj - yi) + xi) {
      inside = !inside;
    }
  }
  return inside;
}

function sampleObjectInkPointsMm(
  obj: UnifiedObject,
  doc: UnifiedDocument,
  dataContext?: TextSizeMeasureOptions,
): readonly CanvasPointMm[] {
  const target = resolveObjectTrueShapeTarget(obj, doc, dataContext);
  const box = target.box;
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const hw = Math.max(0.02, box.width_mm / 2);
  const hh = Math.max(0.02, box.height_mm / 2);
  const rad = ((Number(box.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  const toWorld = (lx: number, ly: number): CanvasPointMm => ({
    xMm: cx + lx * cos - ly * sin,
    yMm: cy + lx * sin + ly * cos,
  });

  const pts: CanvasPointMm[] = [];
  if (target.kind === "line") {
    for (let i = 0; i <= 16; i++) {
      pts.push(toWorld(-hw + (2 * hw * i) / 16, 0));
    }
    return pts;
  }
  if (target.kind === "ellipse") {
    for (let i = 0; i < 32; i++) {
      const a = (i / 32) * Math.PI * 2;
      pts.push(toWorld(hw * Math.cos(a), hh * Math.sin(a)));
    }
    if (!target.hollow) {
      for (let gy = 0; gy < 7; gy++) {
        const ny = -0.9 + (1.8 * gy) / 6;
        for (let gx = 0; gx < 7; gx++) {
          const nx = -0.9 + (1.8 * gx) / 6;
          if (nx * nx + ny * ny <= 1) pts.push(toWorld(nx * hw, ny * hh));
        }
      }
    }
    return pts;
  }
  if (target.kind === "polygon") {
    const sx = target.flipX ? -1 : 1;
    const sy = target.flipY ? -1 : 1;
    const verts = editorShapes
      .polygonVertices(0, 0, hw, hh, target.sides, target.star, target.starRatio)
      .map((v) => ({ x: v.x * sx, y: v.y * sy }));
    for (let i = 0; i < verts.length; i++) {
      const a = verts[i]!;
      const b = verts[(i + 1) % verts.length]!;
      pts.push(toWorld(a.x, a.y), toWorld((a.x + b.x) * 0.5, (a.y + b.y) * 0.5));
    }
    if (!target.hollow) {
      for (let gy = 0; gy < 7; gy++) {
        const ly = -hh + (2 * hh * (gy + 0.5)) / 7;
        for (let gx = 0; gx < 7; gx++) {
          const lx = -hw + (2 * hw * (gx + 0.5)) / 7;
          if (isPointInPolygonLocal(lx, ly, verts)) pts.push(toWorld(lx, ly));
        }
      }
    }
    return pts;
  }

  const cr =
    target.kind === "rect" ? Math.max(0, Math.min(target.radiusMm, target.radiusYMm, hw, hh)) : 0;
  for (let gy = 0; gy <= 8; gy++) {
    const ly = -hh + (2 * hh * gy) / 8;
    for (let gx = 0; gx <= 8; gx++) {
      const lx = -hw + (2 * hw * gx) / 8;
      if (target.hollow && gx > 0 && gx < 8 && gy > 0 && gy < 8) continue;
      if (cr > 0) {
        const qx = Math.abs(lx) - (hw - cr);
        const qy = Math.abs(ly) - (hh - cr);
        if (
          Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) >
          cr + 1e-4
        ) {
          continue;
        }
      }
      pts.push(toWorld(lx, ly));
    }
  }
  return pts;
}

export function objectProducesVisualInk(
  obj: UnifiedObject,
  doc: UnifiedDocument,
  dataContext?: TextSizeMeasureOptions,
  bicolorMode: BicolorImageMode = "threshold",
): boolean {
  if (typeof obj.opacity === "number" && obj.opacity <= 0) return false;
  const isMono = doc.color_mode === "monochrome";

  if (obj.type === "text" || obj.type === "datetime") {
    const hasBgFill =
      obj.background_fill === "solid" &&
      (isMono || colorHasInkInMode(obj.background_color, doc.color_mode, bicolorMode));
    if (hasBgFill || (isMono && obj.invert_text)) return true;
    const text = resolveSizingTextContent(obj, dataContext);
    if (text.trim().length === 0) return false;
    if (!isMono && !colorHasInkInMode(obj.color, doc.color_mode, bicolorMode)) {
      const deco = obj.color_deco;
      const hasDecoInk =
        deco.style !== "none" &&
        ((deco.stroke_width_mm > 0 &&
          colorHasInkInMode(deco.stroke_color, doc.color_mode, bicolorMode)) ||
          deco.shadow_blur_mm > 0 ||
          Math.abs(deco.shadow_offset_x_mm) > 0 ||
          Math.abs(deco.shadow_offset_y_mm) > 0);
      if (!hasDecoInk) return false;
    }
    return true;
  }

  if (obj.type === "shape") {
    const hasFill =
      obj.fill_pattern !== "none" &&
      (obj.fill_pattern === "solid"
        ? colorHasInkInMode(obj.fill_color, doc.color_mode, bicolorMode)
        : colorHasInkInMode(obj.pattern_color ?? obj.fill_color, doc.color_mode, bicolorMode) ||
          colorHasInkInMode(obj.pattern_bg, doc.color_mode, bicolorMode));
    const hasStroke =
      obj.stroke_width_mm > 0 && colorHasInkInMode(obj.stroke_color, doc.color_mode, bicolorMode);
    return hasFill || hasStroke;
  }

  if (obj.type === "line") {
    return (
      obj.stroke_width_mm > 0 && colorHasInkInMode(obj.stroke_color, doc.color_mode, bicolorMode)
    );
  }

  return true;
}

export function evaluateObjectsAgainstMask(
  doc: UnifiedDocument,
  mask: CompiledFinalOutputMask,
  dataContext?: TextSizeMeasureOptions,
  bicolorMode: BicolorImageMode = "threshold",
  assets?: CanvasAssetRegistry | null,
): {
  readonly clipping: readonly FinalOutputObjectClipping[];
  readonly anyVisibleObject: boolean;
  readonly anyVisualInk: boolean;
  readonly anyGeometricInkInside: boolean;
  readonly anyGeometricInkOutside: boolean;
} {
  const clipping: FinalOutputObjectClipping[] = [];
  let anyVisibleObject = false;
  let anyVisualInk = false;
  let anyGeometricInkInside = false;
  let anyGeometricInkOutside = false;

  for (const obj of doc.objects) {
    if (!isEffectivelyVisible(doc, obj)) continue;
    anyVisibleObject = true;
    if (!objectProducesVisualInk(obj, doc, dataContext, bicolorMode)) continue;
    anyVisualInk = true;
    const pts = sampleObjectInkPointsMm(obj, doc, dataContext);
    let inside = 0;
    let outside = 0;
    let firstReason: OutputClipReason | null = null;
    for (const pt of pts) {
      const reason = mask.exclusionReasonMm(pt.xMm, pt.yMm);
      if (reason === null) inside++;
      else {
        outside++;
        if (firstReason === null) firstReason = reason;
      }
    }
    if (inside > 0) anyGeometricInkInside = true;
    if (outside > 0) anyGeometricInkOutside = true;
    const status: OutputObjectClipStatus =
      inside === 0 ? "fully_clipped" : outside > 0 ? "partially_clipped" : "visible";
    clipping.push({ objectId: obj.id, status, reason: outside > 0 ? firstReason : null });
  }

  if (!anyGeometricInkInside && doc.color_mode !== "monochrome") {
    const bg = doc.background;
    if (
      (bg.kind === "color" && colorHasInkInMode(bg.color, doc.color_mode, bicolorMode)) ||
      (bg.kind === "pattern" &&
        bg.pattern_id.trim().length > 0 &&
        (!assets || assets.getPattern(bg.pattern_id) !== undefined)) ||
      (bg.kind === "image" && bg.asset_id.trim().length > 0 && bg.opacity > 0)
    ) {
      anyGeometricInkInside = true;
    }
  }
  if (!anyGeometricInkInside && doc.page_frame && doc.page_frame.frame_id.trim().length > 0) {
    const frameKnown = !assets || assets.getFrame(doc.page_frame.frame_id) !== undefined;
    const frameHasInk =
      doc.color_mode === "monochrome" ||
      colorHasInkInMode(doc.page_frame.primary_color, doc.color_mode, bicolorMode) ||
      colorHasInkInMode(doc.page_frame.secondary_color, doc.color_mode, bicolorMode);
    if (frameKnown && frameHasInk) {
      const box = resolvePageFrameBoxMm({
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        marginsMm: doc.canvas.margins_mm,
        labelShape: mask.shape,
        orientation: doc.canvas.orientation,
        insetMm: doc.page_frame.inset_mm,
        frameId: doc.page_frame.frame_id,
      });
      if (box) {
        const cx = box.xMm + box.widthMm / 2;
        const cy = box.yMm + box.heightMm / 2;
        const rx = box.widthMm / 2;
        const ry = box.heightMm / 2;
        for (let i = 0; i < 36; i++) {
          const a = (i / 36) * Math.PI * 2;
          const xMm = box.contour ? cx + rx * Math.cos(a) : box.xMm + (box.widthMm * (i % 9)) / 8;
          const yMm = box.contour
            ? cy + ry * Math.sin(a)
            : box.yMm + (box.heightMm * Math.floor(i / 9)) / 3;
          if (mask.allowsPointMm(xMm, yMm)) {
            anyGeometricInkInside = true;
            break;
          }
        }
      }
    }
  }
  if (!anyGeometricInkInside) {
    for (const cut of doc.canvas.cut_lines ?? []) {
      if (!isCutLinePrintable(cut)) continue;
      if (
        mask.allowsPointMm(cut.x_mm + cut.width_mm / 2, cut.y_mm + cut.height_mm / 2) ||
        mask.allowsPointMm(cut.x_mm, cut.y_mm) ||
        mask.allowsPointMm(cut.x_mm + cut.width_mm, cut.y_mm + cut.height_mm)
      ) {
        anyGeometricInkInside = true;
        break;
      }
    }
  }

  return {
    clipping,
    anyVisibleObject,
    anyVisualInk,
    anyGeometricInkInside,
    anyGeometricInkOutside,
  };
}
