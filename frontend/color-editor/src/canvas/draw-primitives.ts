import {
  type BleedEdgesMm,
  type ColorDocument,
  type ColorMode,
  type FrameSpec,
  getCanvasDisplaySizeMm,
  type LabelShape,
  type LineObject,
  type PageFrameMarginsMm,
  resolvePageFrameBoxMm,
  type ShapeKind,
  type ShapeObject,
  type StickerObject,
  type UnifiedOrientation,
} from "../model/index.ts";
import {
  type CanvasAssetRegistry,
  drawVectorPaths,
  resolveStickerPalette,
} from "./asset-registry.ts";
import { mmToStagePx } from "./coordinates.ts";
import type { DecodedImageEntry } from "./image-cache.ts";
import { createOffscreenCanvas, renderProcessedImageCanvas } from "./image-processing.ts";
import { getStarPolygonPoints } from "./trim-paths.ts";

export { buildCssFont, drawTextOnContext } from "./draw-text.ts";

export function traceShapePath(
  ctx: CanvasRenderingContext2D,
  kind: ShapeKind,
  widthPx: number,
  heightPx: number,
  cornerRadiusPx: number,
): void {
  const w = Math.max(0, widthPx);
  const h = Math.max(0, heightPx);
  ctx.beginPath();

  switch (kind) {
    case "rectangle":
      ctx.rect(0, 0, w, h);
      return;
    case "rounded_rectangle": {
      const r = Math.min(Math.max(0, cornerRadiusPx), w / 2, h / 2);
      ctx.moveTo(r, 0);
      ctx.lineTo(w - r, 0);
      ctx.quadraticCurveTo(w, 0, w, r);
      ctx.lineTo(w, h - r);
      ctx.quadraticCurveTo(w, h, w - r, h);
      ctx.lineTo(r, h);
      ctx.quadraticCurveTo(0, h, 0, h - r);
      ctx.lineTo(0, r);
      ctx.quadraticCurveTo(0, 0, r, 0);
      ctx.closePath();
      return;
    }
    case "circle":
      ctx.ellipse(w / 2, h / 2, w / 2, h / 2, 0, 0, Math.PI * 2);
      ctx.closePath();
      return;
    case "triangle":
      ctx.moveTo(w / 2, 0);
      ctx.lineTo(w, h);
      ctx.lineTo(0, h);
      ctx.closePath();
      return;
    case "hexagon": {
      const cx = w / 2;
      const cy = h / 2;
      const rx = w / 2;
      const ry = h / 2;
      for (let i = 0; i < 6; i++) {
        const a = -Math.PI / 2 + (i * Math.PI) / 3;
        const px = cx + Math.cos(a) * rx;
        const py = cy + Math.sin(a) * ry;
        if (i === 0) ctx.moveTo(px, py);
        else ctx.lineTo(px, py);
      }
      ctx.closePath();
      return;
    }
    case "star": {
      const pts = getStarPolygonPoints(w, h, 5, 0.44);
      const first = pts[0];
      if (!first) return;
      ctx.moveTo(first.x, first.y);
      for (let i = 1; i < pts.length; i++) {
        const pt = pts[i];
        if (pt) ctx.lineTo(pt.x, pt.y);
      }
      ctx.closePath();
      return;
    }
  }
}

export function drawShapeOnContext(
  ctx: CanvasRenderingContext2D,
  obj: ShapeObject,
  pxPerMm: number,
): void {
  const w = mmToStagePx(obj.width_mm, pxPerMm);
  const h = mmToStagePx(obj.height_mm, pxPerMm);
  const r = mmToStagePx(obj.corner_radius_mm, pxPerMm);
  const strokeW = mmToStagePx(obj.stroke_width_mm, pxPerMm);

  ctx.save();
  traceShapePath(ctx, obj.shape_kind, w, h, r);
  if (obj.fill.kind === "solid") {
    ctx.fillStyle = obj.fill.color;
    ctx.fill();
  }
  if (strokeW > 0) {
    ctx.strokeStyle = obj.stroke_color;
    ctx.lineWidth = strokeW;
    ctx.lineJoin = "round";
    if (obj.dash.length > 0) {
      ctx.setLineDash(obj.dash.map((seg) => mmToStagePx(seg, pxPerMm)));
    }
    ctx.stroke();
  }
  ctx.restore();
}

export function drawLineOnContext(
  ctx: CanvasRenderingContext2D,
  obj: LineObject,
  pxPerMm: number,
): void {
  const x1 = mmToStagePx(obj.x1_mm - obj.x_mm, pxPerMm);
  const y1 = mmToStagePx(obj.y1_mm - obj.y_mm, pxPerMm);
  const x2 = mmToStagePx(obj.x2_mm - obj.x_mm, pxPerMm);
  const y2 = mmToStagePx(obj.y2_mm - obj.y_mm, pxPerMm);

  ctx.save();
  ctx.beginPath();
  ctx.moveTo(x1, y1);
  ctx.lineTo(x2, y2);
  ctx.strokeStyle = obj.stroke_color;
  ctx.lineWidth = Math.max(0.5, mmToStagePx(obj.stroke_width_mm, pxPerMm));
  ctx.lineCap = "butt";
  if (obj.dash.length > 0) {
    ctx.setLineDash(obj.dash.map((seg) => mmToStagePx(seg, pxPerMm)));
  }
  ctx.stroke();
  ctx.restore();
}

export function drawStickerOnContext(
  ctx: CanvasRenderingContext2D,
  obj: StickerObject,
  colorMode: ColorMode,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
): void {
  const w = mmToStagePx(obj.width_mm, pxPerMm);
  const h = mmToStagePx(obj.height_mm, pxPerMm);
  const def = assets.getSticker(obj.sticker_id);

  ctx.save();
  if (!def || def.box.width <= 0 || def.box.height <= 0) {
    ctx.strokeStyle = "#999999";
    ctx.lineWidth = 1;
    ctx.setLineDash([4, 3]);
    ctx.strokeRect(0.5, 0.5, Math.max(1, w - 1), Math.max(1, h - 1));
    ctx.restore();
    return;
  }

  const sx = w / def.box.width;
  const sy = h / def.box.height;
  const palette = resolveStickerPalette(def, colorMode, obj.palette_overrides);
  ctx.scale(sx, sy);
  drawVectorPaths(ctx, def.paths, palette);
  ctx.restore();
}

export interface DrawFrameOptions {
  readonly marginsMm?: PageFrameMarginsMm | null;
  readonly labelShape?: LabelShape | null;
  readonly orientation?: UnifiedOrientation;
  readonly uprightBitmap?: boolean;
  readonly rotationDeg?: number;
}

export function drawFrameOnContext(
  ctx: CanvasRenderingContext2D,
  frame: FrameSpec,
  canvasWidthMm: number,
  canvasHeightMm: number,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  options?: DrawFrameOptions,
): void {
  const def = assets.getFrame(frame.frame_id);
  if (!def) return;
  const box = resolvePageFrameBoxMm({
    widthMm: canvasWidthMm,
    heightMm: canvasHeightMm,
    marginsMm: options?.marginsMm,
    labelShape: options?.labelShape,
    orientation: options?.orientation,
    uprightBitmap: options?.uprightBitmap,
    insetMm: frame.inset_mm,
    frameId: frame.frame_id,
  });
  if (!box) return;

  const rotDeg =
    typeof options?.rotationDeg === "number" && Number.isFinite(options.rotationDeg)
      ? options.rotationDeg
      : 0;
  const normRot = ((rotDeg % 360) + 360) % 360;
  const swapAxes = Math.abs(normRot - 90) < 1e-6 || Math.abs(normRot - 270) < 1e-6;
  const renderWidthMm = swapAxes ? box.heightMm : box.widthMm;
  const renderHeightMm = swapAxes ? box.widthMm : box.heightMm;

  const paths = def.render({
    widthMm: renderWidthMm,
    heightMm: renderHeightMm,
    strokeScale: frame.stroke_scale,
    contour: box.contour,
  });

  ctx.save();
  if (Math.abs(normRot) > 1e-6) {
    ctx.translate(
      mmToStagePx(box.xMm + box.widthMm / 2, pxPerMm),
      mmToStagePx(box.yMm + box.heightMm / 2, pxPerMm),
    );
    ctx.rotate((rotDeg * Math.PI) / 180);
    ctx.translate(
      -mmToStagePx(renderWidthMm / 2, pxPerMm),
      -mmToStagePx(renderHeightMm / 2, pxPerMm),
    );
  } else {
    ctx.translate(mmToStagePx(box.xMm, pxPerMm), mmToStagePx(box.yMm, pxPerMm));
  }
  ctx.scale(pxPerMm, pxPerMm);
  drawVectorPaths(ctx, paths, {
    primary: frame.primary_color,
    secondary: frame.secondary_color,
  });
  ctx.restore();
}

export function drawBackgroundOnContext(
  ctx: CanvasRenderingContext2D,
  doc: ColorDocument,
  bleedMm: BleedEdgesMm,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  bgImageEntry?: DecodedImageEntry,
  options?: { applyBicolorToImages?: boolean },
): void {
  const display = getCanvasDisplaySizeMm(doc.canvas);
  const bx = -mmToStagePx(bleedMm.left, pxPerMm);
  const by = -mmToStagePx(bleedMm.top, pxPerMm);
  const bw = mmToStagePx(display.widthMm + bleedMm.left + bleedMm.right, pxPerMm);
  const bh = mmToStagePx(display.heightMm + bleedMm.top + bleedMm.bottom, pxPerMm);

  ctx.save();
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(bx, by, bw, bh);

  const bg = doc.background;
  if (bg.kind === "color") {
    ctx.fillStyle = bg.color;
    ctx.fillRect(bx, by, bw, bh);
  } else if (bg.kind === "pattern") {
    const def = assets.getPattern(bg.pattern_id);
    if (def && def.tile.width > 0 && def.tile.height > 0) {
      const tileWpx = Math.max(4, Math.round(mmToStagePx(def.tileWidthMm * bg.scale, pxPerMm)));
      const tileHpx = Math.max(4, Math.round(tileWpx * (def.tile.height / def.tile.width)));
      const tileCanvas = createOffscreenCanvas(tileWpx, tileHpx);
      const tileCtx = tileCanvas?.getContext("2d");
      if (tileCanvas && tileCtx) {
        tileCtx.scale(tileWpx / def.tile.width, tileHpx / def.tile.height);
        drawVectorPaths(tileCtx, def.paths, {
          primary: bg.primary_color,
          secondary: bg.secondary_color,
        });
        const pattern = ctx.createPattern(tileCanvas, "repeat");
        if (pattern) {
          ctx.beginPath();
          ctx.rect(bx, by, bw, bh);
          ctx.clip();
          const cx = bx + bw / 2;
          const cy = by + bh / 2;
          ctx.translate(cx, cy);
          if (bg.rotation_deg !== 0) {
            ctx.rotate((bg.rotation_deg * Math.PI) / 180);
          }
          const diag = Math.hypot(bw, bh);
          ctx.fillStyle = pattern;
          ctx.fillRect(-diag, -diag, diag * 2, diag * 2);
        }
      }
    }
  } else if (bg.kind === "image" && bgImageEntry) {
    const processed = renderProcessedImageCanvas({
      source: bgImageEntry.source,
      naturalWidth: bgImageEntry.width,
      naturalHeight: bgImageEntry.height,
      cropRect: bg.crop_rect,
      filter: bg.filter,
      targetWidthPx: Math.max(1, Math.round(bw)),
      targetHeightPx: Math.max(1, Math.round(bh)),
      fit: bg.fit,
      applyBicolor: options?.applyBicolorToImages,
      bicolorMode: "dither",
    });
    if (processed) {
      ctx.globalAlpha = bg.opacity;
      ctx.drawImage(processed, bx, by, bw, bh);
    }
  }

  ctx.restore();
}
