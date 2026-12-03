import { type PointerEvent as ReactPointerEvent, useCallback, useEffect, useRef } from "react";
import { t } from "../../i18n/index.ts";
import type { GuideLineSpec } from "../../model/index.ts";
import { hitRulerGuide, resolveGuideDrop } from "../../shared-mono/editor-canvas-guides.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import {
  clientPointToDocMm,
  computeUnifiedRulerTicks,
  docMmToStageScreenPx,
  formatRulerCoord,
  stageScreenPxToDocMm,
  UNIFIED_RULER_THICKNESS_PX,
} from "./ruler-geometry.ts";
import styles from "./UnifiedRulers.module.css";

export interface GuideDragPreview {
  readonly id: string | null;
  readonly axis: "x" | "y";
  readonly pos_mm: number;
  readonly inside: boolean;
}

export interface UnifiedRulersProps {
  readonly width: number;
  readonly height: number;
  readonly canvasWidthMm: number;
  readonly canvasHeightMm: number;
  readonly zoom: number;
  readonly panX: number;
  readonly panY: number;
  readonly pxPerMm: number;
  readonly unit?: LengthUnit;
  readonly mirrorOutput?: boolean;
  readonly guides: readonly GuideLineSpec[];
  readonly guidesVisible?: boolean;
  readonly guidesLocked?: boolean;
  readonly previewGuide: GuideDragPreview | null;
  readonly cursorDocPoint?: { readonly x: number; readonly y: number } | null;
  readonly onToggleUnit?: () => void;
  readonly onGuidePreviewChange?: (preview: GuideDragPreview | null) => void;
  readonly onCommitGuides?: (guides: readonly GuideLineSpec[]) => void;
  readonly onLockedGuideAttempt?: () => void;
  readonly onGuideError?: (message: string) => void;
}

interface ActiveRulerDrag {
  readonly id: string | null;
  readonly axis: "x" | "y";
  readonly pointerId: number;
  readonly target: HTMLCanvasElement;
}

const GUIDE_HIT_SCREEN_PX = 7;

function paintGuideMarker(
  ctx: CanvasRenderingContext2D,
  posPx: number,
  vertical: boolean,
  color: string,
): void {
  ctx.save();
  ctx.fillStyle = color;
  ctx.beginPath();
  if (vertical) {
    ctx.moveTo(UNIFIED_RULER_THICKNESS_PX - 1, posPx);
    ctx.lineTo(UNIFIED_RULER_THICKNESS_PX - 8, posPx - 4);
    ctx.lineTo(UNIFIED_RULER_THICKNESS_PX - 8, posPx + 4);
  } else {
    ctx.moveTo(posPx, UNIFIED_RULER_THICKNESS_PX - 1);
    ctx.lineTo(posPx - 4, UNIFIED_RULER_THICKNESS_PX - 8);
    ctx.lineTo(posPx + 4, UNIFIED_RULER_THICKNESS_PX - 8);
  }
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export function UnifiedRulers({
  width,
  height,
  canvasWidthMm,
  canvasHeightMm,
  zoom,
  panX,
  panY,
  pxPerMm,
  unit = "mm",
  mirrorOutput = false,
  guides,
  guidesVisible = true,
  guidesLocked = false,
  previewGuide,
  cursorDocPoint = null,
  onToggleUnit,
  onGuidePreviewChange,
  onCommitGuides,
  onLockedGuideAttempt,
  onGuideError,
}: UnifiedRulersProps) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const topCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const leftCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const dragRef = useRef<ActiveRulerDrag | null>(null);

  // Paint top and left ruler canvases whenever viewport, paper size, unit, or guides change.
  useEffect(() => {
    const screenPxPerMm = pxPerMm * zoom;
    if (screenPxPerMm <= 0) return;
    const dpr =
      typeof window !== "undefined" && Number.isFinite(window.devicePixelRatio)
        ? Math.max(1, window.devicePixelRatio)
        : 1;

    const topCanvas = topCanvasRef.current;
    if (topCanvas && width > UNIFIED_RULER_THICKNESS_PX) {
      const topW = Math.max(1, Math.floor(width - UNIFIED_RULER_THICKNESS_PX));
      topCanvas.width = Math.round(topW * dpr);
      topCanvas.height = Math.round(UNIFIED_RULER_THICKNESS_PX * dpr);
      const ctx = topCanvas.getContext("2d");
      if (ctx) {
        ctx.save();
        ctx.scale(dpr, dpr);
        ctx.fillStyle = "#F1F5F9";
        ctx.fillRect(0, 0, topW, UNIFIED_RULER_THICKNESS_PX);

        const paperLeft =
          docMmToStageScreenPx({
            posMm: mirrorOutput ? canvasWidthMm : 0,
            axis: "x",
            pan: panX,
            zoom,
            pxPerMm,
            canvasWidthMm,
            mirrorOutput,
          }) - UNIFIED_RULER_THICKNESS_PX;
        const paperRight =
          docMmToStageScreenPx({
            posMm: mirrorOutput ? 0 : canvasWidthMm,
            axis: "x",
            pan: panX,
            zoom,
            pxPerMm,
            canvasWidthMm,
            mirrorOutput,
          }) - UNIFIED_RULER_THICKNESS_PX;
        ctx.fillStyle = "#FFFFFF";
        ctx.fillRect(
          Math.min(paperLeft, paperRight),
          0,
          Math.abs(paperRight - paperLeft),
          UNIFIED_RULER_THICKNESS_PX,
        );

        const mmAtLeft = stageScreenPxToDocMm({
          screenPx: UNIFIED_RULER_THICKNESS_PX,
          axis: "x",
          pan: panX,
          zoom,
          pxPerMm,
          canvasWidthMm,
          mirrorOutput,
        });
        const mmAtRight = stageScreenPxToDocMm({
          screenPx: width,
          axis: "x",
          pan: panX,
          zoom,
          pxPerMm,
          canvasWidthMm,
          mirrorOutput,
        });
        const { ticks } = computeUnifiedRulerTicks({
          startMm: mmAtLeft,
          endMm: mmAtRight,
          pxPerMm,
          zoom,
          unit,
        });

        ctx.strokeStyle = "#94A3B8";
        ctx.fillStyle = "#475569";
        ctx.font = "10px sans-serif";
        ctx.textBaseline = "top";
        ctx.lineWidth = 1;

        for (const tick of ticks) {
          const sx =
            docMmToStageScreenPx({
              posMm: tick.mm,
              axis: "x",
              pan: panX,
              zoom,
              pxPerMm,
              canvasWidthMm,
              mirrorOutput,
            }) - UNIFIED_RULER_THICKNESS_PX;
          const x = Math.round(sx) + 0.5;
          const len = tick.major ? 10 : 5;
          ctx.beginPath();
          ctx.moveTo(x, UNIFIED_RULER_THICKNESS_PX - len);
          ctx.lineTo(x, UNIFIED_RULER_THICKNESS_PX);
          ctx.stroke();
          if (tick.major && tick.label) {
            ctx.fillText(tick.label, x + 2, 2);
          }
        }

        if (cursorDocPoint && Number.isFinite(cursorDocPoint.x)) {
          const cx =
            docMmToStageScreenPx({
              posMm: cursorDocPoint.x,
              axis: "x",
              pan: panX,
              zoom,
              pxPerMm,
              canvasWidthMm,
              mirrorOutput,
            }) - UNIFIED_RULER_THICKNESS_PX;
          ctx.strokeStyle = "#0F6CBD";
          ctx.beginPath();
          ctx.moveTo(Math.round(cx) + 0.5, 0);
          ctx.lineTo(Math.round(cx) + 0.5, UNIFIED_RULER_THICKNESS_PX);
          ctx.stroke();
        }

        if (guidesVisible) {
          const markerColor = guidesLocked ? "#8A8886" : "#0EA5E9";
          for (const g of guides) {
            if (g.axis !== "x") continue;
            if (previewGuide?.id && previewGuide.id === g.id) continue;
            const gx =
              docMmToStageScreenPx({
                posMm: g.pos_mm,
                axis: "x",
                pan: panX,
                zoom,
                pxPerMm,
                canvasWidthMm,
                mirrorOutput,
              }) - UNIFIED_RULER_THICKNESS_PX;
            paintGuideMarker(ctx, gx, false, markerColor);
          }
        }
        if (previewGuide && previewGuide.axis === "x" && previewGuide.inside) {
          const px =
            docMmToStageScreenPx({
              posMm: previewGuide.pos_mm,
              axis: "x",
              pan: panX,
              zoom,
              pxPerMm,
              canvasWidthMm,
              mirrorOutput,
            }) - UNIFIED_RULER_THICKNESS_PX;
          paintGuideMarker(ctx, px, false, "#0F6CBD");
        }

        ctx.strokeStyle = "#CBD5E1";
        ctx.beginPath();
        ctx.moveTo(0, UNIFIED_RULER_THICKNESS_PX - 0.5);
        ctx.lineTo(topW, UNIFIED_RULER_THICKNESS_PX - 0.5);
        ctx.stroke();
        ctx.restore();
      }
    }

    const leftCanvas = leftCanvasRef.current;
    if (leftCanvas && height > UNIFIED_RULER_THICKNESS_PX) {
      const leftH = Math.max(1, Math.floor(height - UNIFIED_RULER_THICKNESS_PX));
      leftCanvas.width = Math.round(UNIFIED_RULER_THICKNESS_PX * dpr);
      leftCanvas.height = Math.round(leftH * dpr);
      const ctx = leftCanvas.getContext("2d");
      if (ctx) {
        ctx.save();
        ctx.scale(dpr, dpr);
        ctx.fillStyle = "#F1F5F9";
        ctx.fillRect(0, 0, UNIFIED_RULER_THICKNESS_PX, leftH);

        const paperTop =
          docMmToStageScreenPx({ posMm: 0, axis: "y", pan: panY, zoom, pxPerMm }) -
          UNIFIED_RULER_THICKNESS_PX;
        const paperBottom =
          docMmToStageScreenPx({ posMm: canvasHeightMm, axis: "y", pan: panY, zoom, pxPerMm }) -
          UNIFIED_RULER_THICKNESS_PX;
        ctx.fillStyle = "#FFFFFF";
        ctx.fillRect(
          0,
          Math.min(paperTop, paperBottom),
          UNIFIED_RULER_THICKNESS_PX,
          Math.abs(paperBottom - paperTop),
        );

        const mmAtTop = stageScreenPxToDocMm({
          screenPx: UNIFIED_RULER_THICKNESS_PX,
          axis: "y",
          pan: panY,
          zoom,
          pxPerMm,
        });
        const mmAtBottom = stageScreenPxToDocMm({
          screenPx: height,
          axis: "y",
          pan: panY,
          zoom,
          pxPerMm,
        });
        const { ticks } = computeUnifiedRulerTicks({
          startMm: mmAtTop,
          endMm: mmAtBottom,
          pxPerMm,
          zoom,
          unit,
        });

        ctx.strokeStyle = "#94A3B8";
        ctx.fillStyle = "#475569";
        ctx.font = "10px sans-serif";
        ctx.textBaseline = "top";
        ctx.lineWidth = 1;

        for (const tick of ticks) {
          const sy =
            docMmToStageScreenPx({ posMm: tick.mm, axis: "y", pan: panY, zoom, pxPerMm }) -
            UNIFIED_RULER_THICKNESS_PX;
          const y = Math.round(sy) + 0.5;
          const len = tick.major ? 10 : 5;
          ctx.beginPath();
          ctx.moveTo(UNIFIED_RULER_THICKNESS_PX - len, y);
          ctx.lineTo(UNIFIED_RULER_THICKNESS_PX, y);
          ctx.stroke();
          if (tick.major && tick.label) {
            ctx.save();
            ctx.translate(2, y + 2);
            ctx.rotate(Math.PI / 2);
            ctx.fillText(tick.label, 0, -10);
            ctx.restore();
          }
        }

        if (cursorDocPoint && Number.isFinite(cursorDocPoint.y)) {
          const cy =
            docMmToStageScreenPx({
              posMm: cursorDocPoint.y,
              axis: "y",
              pan: panY,
              zoom,
              pxPerMm,
            }) - UNIFIED_RULER_THICKNESS_PX;
          ctx.strokeStyle = "#0F6CBD";
          ctx.beginPath();
          ctx.moveTo(0, Math.round(cy) + 0.5);
          ctx.lineTo(UNIFIED_RULER_THICKNESS_PX, Math.round(cy) + 0.5);
          ctx.stroke();
        }

        if (guidesVisible) {
          const markerColor = guidesLocked ? "#8A8886" : "#0EA5E9";
          for (const g of guides) {
            if (g.axis !== "y") continue;
            if (previewGuide?.id && previewGuide.id === g.id) continue;
            const gy =
              docMmToStageScreenPx({ posMm: g.pos_mm, axis: "y", pan: panY, zoom, pxPerMm }) -
              UNIFIED_RULER_THICKNESS_PX;
            paintGuideMarker(ctx, gy, true, markerColor);
          }
        }
        if (previewGuide && previewGuide.axis === "y" && previewGuide.inside) {
          const py =
            docMmToStageScreenPx({
              posMm: previewGuide.pos_mm,
              axis: "y",
              pan: panY,
              zoom,
              pxPerMm,
            }) - UNIFIED_RULER_THICKNESS_PX;
          paintGuideMarker(ctx, py, true, "#0F6CBD");
        }

        ctx.strokeStyle = "#CBD5E1";
        ctx.beginPath();
        ctx.moveTo(UNIFIED_RULER_THICKNESS_PX - 0.5, 0);
        ctx.lineTo(UNIFIED_RULER_THICKNESS_PX - 0.5, leftH);
        ctx.stroke();
        ctx.restore();
      }
    }
  }, [
    width,
    height,
    canvasWidthMm,
    canvasHeightMm,
    zoom,
    panX,
    panY,
    pxPerMm,
    unit,
    mirrorOutput,
    guides,
    guidesVisible,
    guidesLocked,
    previewGuide,
    cursorDocPoint,
  ]);

  const computeAxisPosMm = useCallback(
    (clientX: number, clientY: number, axis: "x" | "y"): number => {
      const rect = rootRef.current?.getBoundingClientRect();
      if (!rect) return Number.NaN;
      const pt = clientPointToDocMm({
        clientX,
        clientY,
        stageRect: rect,
        panX,
        panY,
        zoom,
        pxPerMm,
        canvasWidthMm,
        mirrorOutput,
      });
      return axis === "x" ? pt.x : pt.y;
    },
    [panX, panY, zoom, pxPerMm, canvasWidthMm, mirrorOutput],
  );

  const finishDrag = useCallback(
    (clientX: number, clientY: number, cancel: boolean) => {
      const active = dragRef.current;
      if (!active) return;
      dragRef.current = null;
      if (active.target.hasPointerCapture?.(active.pointerId)) {
        try {
          active.target.releasePointerCapture(active.pointerId);
        } catch {
          // Ignore synthetic events in tests.
        }
      }
      onGuidePreviewChange?.(null);
      if (cancel) return;

      const posMm = computeAxisPosMm(clientX, clientY, active.axis);
      const maxMm = active.axis === "x" ? canvasWidthMm : canvasHeightMm;
      try {
        const result = resolveGuideDrop([...guides], {
          id: active.id,
          axis: active.axis,
          posMm,
          maxMm,
        });
        if (result.action !== "noop") {
          onCommitGuides?.(result.guides);
        }
      } catch {
        onGuideError?.(t("canvas.guide.limitReached"));
      }
    },
    [
      canvasWidthMm,
      canvasHeightMm,
      computeAxisPosMm,
      guides,
      onCommitGuides,
      onGuideError,
      onGuidePreviewChange,
    ],
  );

  useEffect(() => {
    const handleMove = (event: PointerEvent) => {
      const active = dragRef.current;
      if (!active) return;
      const posMm = computeAxisPosMm(event.clientX, event.clientY, active.axis);
      const maxMm = active.axis === "x" ? canvasWidthMm : canvasHeightMm;
      onGuidePreviewChange?.({
        id: active.id,
        axis: active.axis,
        pos_mm: posMm,
        inside: Number.isFinite(posMm) && posMm >= 0 && posMm <= maxMm,
      });
    };
    const handleUp = (event: PointerEvent) => {
      finishDrag(event.clientX, event.clientY, false);
    };
    const handleCancel = (event: PointerEvent) => {
      finishDrag(event.clientX, event.clientY, true);
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (event.key === "Escape" && dragRef.current) {
        event.preventDefault();
        finishDrag(0, 0, true);
      }
    };
    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
    window.addEventListener("pointercancel", handleCancel);
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
      window.removeEventListener("pointercancel", handleCancel);
      window.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [canvasHeightMm, canvasWidthMm, computeAxisPosMm, finishDrag, onGuidePreviewChange]);

  const startRulerDrag = useCallback(
    (event: ReactPointerEvent<HTMLCanvasElement>, defaultAxis: "x" | "y") => {
      if (event.button !== 0) return;
      event.preventDefault();
      event.stopPropagation();

      if (guidesLocked) {
        onLockedGuideAttempt?.();
        return;
      }

      const existingAxis: "x" | "y" = defaultAxis === "y" ? "x" : "y";
      const hitCoordMm = computeAxisPosMm(event.clientX, event.clientY, existingAxis);
      const thresholdMm = GUIDE_HIT_SCREEN_PX / Math.max(0.1, pxPerMm * zoom);
      const hitExisting = guidesVisible
        ? hitRulerGuide([...guides], existingAxis, hitCoordMm, thresholdMm)
        : null;

      const axis: "x" | "y" = hitExisting ? existingAxis : defaultAxis;
      const id = hitExisting ? hitExisting.id : null;
      const posMm = computeAxisPosMm(event.clientX, event.clientY, axis);
      const maxMm = axis === "x" ? canvasWidthMm : canvasHeightMm;

      dragRef.current = {
        id,
        axis,
        pointerId: event.pointerId,
        target: event.currentTarget,
      };
      try {
        event.currentTarget.setPointerCapture(event.pointerId);
      } catch {
        // Ignore synthetic events in tests.
      }
      onGuidePreviewChange?.({
        id,
        axis,
        pos_mm: posMm,
        inside: Number.isFinite(posMm) && posMm >= 0 && posMm <= maxMm,
      });
    },
    [
      canvasHeightMm,
      canvasWidthMm,
      computeAxisPosMm,
      guides,
      guidesLocked,
      guidesVisible,
      onGuidePreviewChange,
      onLockedGuideAttempt,
      pxPerMm,
      zoom,
    ],
  );

  if (width <= UNIFIED_RULER_THICKNESS_PX || height <= UNIFIED_RULER_THICKNESS_PX) {
    return null;
  }

  const badgePos = previewGuide?.inside
    ? previewGuide.axis === "x"
      ? {
          left: Math.max(
            UNIFIED_RULER_THICKNESS_PX + 4,
            Math.min(
              width - 72,
              docMmToStageScreenPx({
                posMm: previewGuide.pos_mm,
                axis: "x",
                pan: panX,
                zoom,
                pxPerMm,
                canvasWidthMm,
                mirrorOutput,
              }) + 6,
            ),
          ),
          top: UNIFIED_RULER_THICKNESS_PX + 6,
        }
      : {
          left: UNIFIED_RULER_THICKNESS_PX + 6,
          top: Math.max(
            UNIFIED_RULER_THICKNESS_PX + 4,
            Math.min(
              height - 26,
              docMmToStageScreenPx({
                posMm: previewGuide.pos_mm,
                axis: "y",
                pan: panY,
                zoom,
                pxPerMm,
              }) + 6,
            ),
          ),
        }
    : null;

  return (
    <div ref={rootRef} className={styles.overlay} data-testid="unified-canvas-rulers">
      <button
        type="button"
        className={styles.corner}
        data-testid="ruler-unit-toggle"
        style={{ width: UNIFIED_RULER_THICKNESS_PX, height: UNIFIED_RULER_THICKNESS_PX }}
        title={t("canvas.ruler.toggleUnit")}
        aria-label={t("canvas.ruler.toggleUnit")}
        onClick={onToggleUnit}
      >
        {unit}
      </button>
      <canvas
        ref={topCanvasRef}
        className={`${styles.topRuler} ${guidesLocked ? styles.locked : ""}`}
        data-testid="unified-ruler-horizontal"
        aria-label={t("canvas.ruler.topAria")}
        style={{
          left: UNIFIED_RULER_THICKNESS_PX,
          width: width - UNIFIED_RULER_THICKNESS_PX,
          height: UNIFIED_RULER_THICKNESS_PX,
        }}
        onPointerDown={(e) => startRulerDrag(e, "y")}
      />
      <canvas
        ref={leftCanvasRef}
        className={`${styles.leftRuler} ${guidesLocked ? styles.locked : ""}`}
        data-testid="unified-ruler-vertical"
        aria-label={t("canvas.ruler.leftAria")}
        style={{
          top: UNIFIED_RULER_THICKNESS_PX,
          width: UNIFIED_RULER_THICKNESS_PX,
          height: height - UNIFIED_RULER_THICKNESS_PX,
        }}
        onPointerDown={(e) => startRulerDrag(e, "x")}
      />
      {previewGuide?.inside && badgePos && (
        <div
          className={styles.coordBadge}
          data-testid="ruler-guide-coord-badge"
          style={{ left: badgePos.left, top: badgePos.top }}
        >
          {formatRulerCoord(previewGuide.pos_mm, unit)}
        </div>
      )}
    </div>
  );
}
