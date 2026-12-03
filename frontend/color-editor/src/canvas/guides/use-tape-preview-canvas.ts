import type Konva from "konva";
import { type RefObject, useEffect, useState } from "react";
import type { UnifiedDocument } from "../../model/index.ts";
import type { TapePreviewState } from "../../shared-mono/editor-tape-preview.ts";
import { createOffscreenCanvas } from "../image-processing.ts";
import { renderTapePreviewCanvas } from "./tape-preview.ts";
import type { UnifiedViewport } from "./unified-stage-helpers.ts";

/**
 * Composites the monochrome content layer onto a white paper buffer and tints it with
 * `renderTapePreviewCanvas` (shared-mono's `tintMonochromeBuffer`) for screen preview.
 */
export function useTapePreviewCanvas(params: {
  readonly document: UnifiedDocument;
  readonly tapePreview: TapePreviewState;
  readonly contentLayerRef: RefObject<Konva.Layer | null>;
  readonly canvasWpx: number;
  readonly canvasHpx: number;
  readonly viewport: UnifiedViewport;
  readonly tick: number;
}): HTMLCanvasElement | null {
  const {
    document: doc,
    tapePreview,
    contentLayerRef,
    canvasWpx,
    canvasHpx,
    viewport,
    tick,
  } = params;
  const [tintedCanvas, setTintedCanvas] = useState<HTMLCanvasElement | null>(null);

  useEffect(() => {
    if (!tapePreview.active || doc.color_mode !== "monochrome") {
      setTintedCanvas(null);
      return;
    }
    void tick;
    const rafId = requestAnimationFrame(() => {
      const layer = contentLayerRef.current;
      const layerCanvas = layer?.getCanvas()._canvas;
      if (!layerCanvas || canvasWpx < 1 || canvasHpx < 1) return;

      const pixelRatio = layer.getCanvas().getPixelRatio() || 1;
      const sx = viewport.panX * pixelRatio;
      const sy = viewport.panY * pixelRatio;
      const sw = canvasWpx * viewport.zoom * pixelRatio;
      const sh = canvasHpx * viewport.zoom * pixelRatio;
      if (sw <= 0 || sh <= 0) return;

      const maxSide = 2048;
      const clampRatio = Math.min(1, maxSide / Math.max(sw, sh));
      const outW = Math.max(1, Math.round(sw * clampRatio));
      const outH = Math.max(1, Math.round(sh * clampRatio));
      const composite = createOffscreenCanvas(outW, outH);
      const ctx = composite?.getContext("2d", { willReadFrequently: true });
      if (!composite || !ctx) return;

      ctx.fillStyle = "#FFFFFF";
      ctx.fillRect(0, 0, outW, outH);
      try {
        ctx.drawImage(layerCanvas, sx, sy, sw, sh, 0, 0, outW, outH);
      } catch {
        // Ignore tainted or not-yet-ready canvas frames.
      }

      const tinted = renderTapePreviewCanvas(composite, tapePreview, canvasWpx * viewport.zoom);
      setTintedCanvas(tinted);
    });
    return () => cancelAnimationFrame(rafId);
  }, [
    canvasHpx,
    canvasWpx,
    contentLayerRef,
    doc,
    tapePreview,
    tick,
    viewport.panX,
    viewport.panY,
    viewport.zoom,
  ]);

  return tintedCanvas;
}
