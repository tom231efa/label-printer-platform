import type Konva from "konva";
import {
  type BleedEdgesMm,
  isEffectivelyVisible,
  type UnifiedBarcodeSizeMode,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTextBoxMode,
  type UnifiedTextDragBoxSpec,
} from "../../model/index.ts";
import { type CanvasAssetRegistry, drawVectorPaths } from "../asset-registry.ts";
import { DEFAULT_SCREEN_PX_PER_MM, mmToStagePx } from "../coordinates.ts";
import type { DecodedImageEntry } from "../image-cache.ts";
import { createOffscreenCanvas, renderProcessedImageCanvas } from "../image-processing.ts";
import { pointInUnifiedObject } from "../inline-text/inline-text-logic.ts";
import { isObjectInEditingScope } from "./group-editing.ts";

export const UNIFIED_MIN_ZOOM = 0.1;
export const UNIFIED_MAX_ZOOM = 8;

export interface UnifiedViewport {
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
}

export interface UnifiedObjectTransformPatch {
  readonly x_mm?: number;
  readonly y_mm?: number;
  readonly width_mm?: number;
  readonly height_mm?: number;
  readonly rotation_deg?: number;
  readonly flip_x?: boolean;
  readonly flip_y?: boolean;
  readonly size_mode?: UnifiedBarcodeSizeMode;
  readonly scale?: number;
  readonly bar_height?: number;
  readonly narrow_bar_mm?: number;
  readonly bar_height_mm?: number;
  readonly text_box_mode?: UnifiedTextBoxMode;
  readonly fix_frame_size?: boolean;
  readonly wrap_text?: boolean;
  readonly auto_fit?: boolean;
  readonly drag_box?: UnifiedTextDragBoxSpec | null;
}

export interface UnifiedObjectBatchUpdate {
  readonly id: string;
  readonly patch: UnifiedObjectTransformPatch;
}

export interface UnifiedCanvasObjectRenderProps {
  readonly object: UnifiedObject;
  readonly document: UnifiedDocument;
  readonly pxPerMm: number;
  readonly interactive: boolean;
  readonly selected: boolean;
  readonly inEditingScope: boolean;
  readonly effectivelyLocked: boolean;
  readonly onSelect: (id: string, additive: boolean) => void;
  readonly onDragStart: (id: string, node: Konva.Node) => void;
  readonly onDragMove: (id: string, node: Konva.Node) => void;
  readonly onDragEnd: (id: string, node: Konva.Node) => void;
  readonly onDoubleClick: (id: string) => void;
  readonly registerNodeRef: (id: string, node: Konva.Group | null) => void;
}

/** Computes effective bleed edges for a unified v3 document (non-zero only in full_color mode). */
export function getUnifiedEffectiveBleedMm(doc: UnifiedDocument): BleedEdgesMm {
  if (doc.color_mode !== "full_color") {
    return { top: 0, right: 0, bottom: 0, left: 0 };
  }
  const bleed = Math.max(0, Number(doc.canvas.bleed_mm) || 0);
  if (bleed <= 0) {
    return { top: 0, right: 0, bottom: 0, left: 0 };
  }
  return doc.canvas.orientation === "landscape"
    ? { top: bleed, right: 0, bottom: bleed, left: 0 }
    : { top: 0, right: bleed, bottom: 0, left: bleed };
}

/** Computes zoom and pan that centers the unified document inside the stage container. */
export function computeUnifiedFitViewport(params: {
  readonly doc: UnifiedDocument;
  readonly containerWidth: number;
  readonly containerHeight: number;
  readonly pxPerMm?: number;
  readonly paddingPx?: number;
  readonly rulerThicknessPx?: number;
}): UnifiedViewport {
  const pxPerMm = params.pxPerMm ?? DEFAULT_SCREEN_PX_PER_MM;
  const paddingPx = params.paddingPx ?? 32;
  const ruler = params.rulerThicknessPx ?? 0;

  const bleed = getUnifiedEffectiveBleedMm(params.doc);
  const totalWidthPx = (params.doc.canvas.width_mm + bleed.left + bleed.right) * pxPerMm;
  const totalHeightPx = (params.doc.canvas.height_mm + bleed.top + bleed.bottom) * pxPerMm;

  const availW = Math.max(1, params.containerWidth - ruler - paddingPx * 2);
  const availH = Math.max(1, params.containerHeight - ruler - paddingPx * 2);
  const rawZoom = Math.min(availW / Math.max(1, totalWidthPx), availH / Math.max(1, totalHeightPx));
  const zoom = Math.min(UNIFIED_MAX_ZOOM, Math.max(UNIFIED_MIN_ZOOM, rawZoom));

  const labelW = params.doc.canvas.width_mm * pxPerMm * zoom;
  const labelH = params.doc.canvas.height_mm * pxPerMm * zoom;
  const panX = ruler + (params.containerWidth - ruler - labelW) / 2;
  const panY = ruler + (params.containerHeight - ruler - labelH) / 2;
  return { zoom, panX, panY };
}

/** Hit-tests top-most visible object at document coordinates `(x, y)` in mm. */
export function hitTestUnifiedObject(
  doc: UnifiedDocument,
  pointMm: { readonly x: number; readonly y: number },
  editingGroupId: string | null,
): UnifiedObject | null {
  if (!Number.isFinite(pointMm.x) || !Number.isFinite(pointMm.y)) return null;
  const reversed = [...doc.objects].reverse();
  const inScopeHit = reversed.find(
    (obj) =>
      isEffectivelyVisible(doc, obj) &&
      isObjectInEditingScope(doc, obj, editingGroupId) &&
      pointInUnifiedObject(pointMm, obj),
  );
  if (inScopeHit) return inScopeHit;
  return (
    reversed.find((obj) => isEffectivelyVisible(doc, obj) && pointInUnifiedObject(pointMm, obj)) ??
    null
  );
}

/** Checks whether a document point (mm) lies inside `[0..width_mm] x [0..height_mm]`. */
export function isPointInsideUnifiedPaper(
  pointMm: { readonly x: number; readonly y: number },
  doc: UnifiedDocument,
): boolean {
  return (
    Number.isFinite(pointMm.x) &&
    Number.isFinite(pointMm.y) &&
    pointMm.x >= 0 &&
    pointMm.y >= 0 &&
    pointMm.x <= doc.canvas.width_mm &&
    pointMm.y <= doc.canvas.height_mm
  );
}

/**
 * Single source of truth for the Konva horizontal mirror group transform shared by the
 * visible document background layer and the content layer (`page_frame` + objects).
 */
export function resolveUnifiedMirrorGroupTransform(
  mirrorOutput: boolean,
  canvasWpx: number,
): { readonly x: number; readonly scaleX: number } {
  return mirrorOutput ? { x: canvasWpx, scaleX: -1 } : { x: 0, scaleX: 1 };
}

/** Draws a v3 document's paper background (solid, pattern, or photo) onto a 2D context. */
export function drawUnifiedBackgroundOnContext(
  ctx: CanvasRenderingContext2D,
  doc: UnifiedDocument,
  bleedMm: BleedEdgesMm,
  pxPerMm: number,
  assets: CanvasAssetRegistry,
  bgImageEntry?: DecodedImageEntry,
): void {
  const bx = -mmToStagePx(bleedMm.left, pxPerMm);
  const by = -mmToStagePx(bleedMm.top, pxPerMm);
  const bw = mmToStagePx(doc.canvas.width_mm + bleedMm.left + bleedMm.right, pxPerMm);
  const bh = mmToStagePx(doc.canvas.height_mm + bleedMm.top + bleedMm.bottom, pxPerMm);

  ctx.save();
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(bx, by, bw, bh);

  if (doc.color_mode === "monochrome") {
    ctx.restore();
    return;
  }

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
          ctx.translate(bx + bw / 2, by + bh / 2);
          if (bg.rotation_deg !== 0) {
            ctx.rotate((bg.rotation_deg * Math.PI) / 180);
          }
          const diag = Math.hypot(bw, bh);
          ctx.fillStyle = pattern;
          ctx.fillRect(-diag, -diag, diag * 2, diag * 2);
        }
      }
    }
  } else if (bg.kind === "image" && bgImageEntry && doc.color_mode === "full_color") {
    const processed = renderProcessedImageCanvas({
      source: bgImageEntry.source,
      naturalWidth: bgImageEntry.width,
      naturalHeight: bgImageEntry.height,
      cropRect: bg.crop_rect,
      filter: bg.filter,
      targetWidthPx: Math.max(1, Math.round(bw)),
      targetHeightPx: Math.max(1, Math.round(bh)),
      fit: bg.fit,
      bicolorMode: "dither",
    });
    if (processed) {
      ctx.globalAlpha = bg.opacity;
      ctx.drawImage(processed, bx, by, bw, bh);
    }
  }

  ctx.restore();
}
