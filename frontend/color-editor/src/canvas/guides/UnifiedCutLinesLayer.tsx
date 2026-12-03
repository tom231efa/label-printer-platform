import type Konva from "konva";
import { useEffect, useRef, useState } from "react";
import { Circle, Group, Layer, Line, Shape, Transformer } from "react-konva";
import type { ManualCutLineItem, UnifiedDocument } from "../../model/index.ts";
import type { OverlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import {
  drawCutLineItem,
  isValidCutLineGeometry,
  traceCutLineShapePath,
} from "../export/cut-line-render.ts";
import { snapRotationDeg } from "../snapping.ts";
import { constrainEndpointAngle, type PointMm } from "./line-endpoints.ts";
import {
  computeUnifiedBoxSnap,
  computeUnifiedPointSnap,
  type UnifiedSnapContext,
  type UnifiedSnapGuide,
} from "./unified-snapping.ts";

const MIN_CUT_LINE_SIZE_MM = 1;
const ROTATION_SNAPS = [
  0, 15, 30, 45, 60, 75, 90, 105, 120, 135, 150, 165, 180, -15, -30, -45, -60, -75, -90, -105, -120,
  -135, -150, -165,
];

function normalizeRotationDeg(deg: number): number {
  if (!Number.isFinite(deg)) return 0;
  let angle = ((((deg + 180) % 360) + 360) % 360) - 180;
  if (angle <= -180) angle += 360;
  return Number(angle.toFixed(4));
}

export function getCutLineWorldEndpoints(item: ManualCutLineItem): {
  readonly start: PointMm;
  readonly end: PointMm;
} {
  const cx = item.x_mm + item.width_mm / 2;
  const cy = item.y_mm + item.height_mm / 2;
  const horizontal = item.width_mm >= item.height_mm;
  const ux1 = horizontal ? -item.width_mm / 2 : 0;
  const uy1 = horizontal ? 0 : -item.height_mm / 2;
  const ux2 = -ux1;
  const uy2 = -uy1;
  const rad = ((Number(item.rotation_deg) || 0) * Math.PI) / 180;
  const cos = Math.cos(rad);
  const sin = Math.sin(rad);
  return {
    start: { x_mm: cx + ux1 * cos - uy1 * sin, y_mm: cy + ux1 * sin + uy1 * cos },
    end: { x_mm: cx + ux2 * cos - uy2 * sin, y_mm: cy + ux2 * sin + uy2 * cos },
  };
}

export function cutLinePatchFromEndpoints(
  start: PointMm,
  end: PointMm,
): Partial<Omit<ManualCutLineItem, "id">> {
  const dx = end.x_mm - start.x_mm;
  const dy = end.y_mm - start.y_mm;
  const len = Math.max(0.5, Math.hypot(dx, dy));
  const cx = (start.x_mm + end.x_mm) / 2;
  const cy = (start.y_mm + end.y_mm) / 2;
  if (Math.abs(dx) < 1e-4) {
    return {
      x_mm: Number(cx.toFixed(3)),
      y_mm: Number((cy - len / 2).toFixed(3)),
      width_mm: 0,
      height_mm: Number(len.toFixed(3)),
      rotation_deg: 0,
    };
  }
  const angle = normalizeRotationDeg((Math.atan2(dy, dx) * 180) / Math.PI);
  return {
    x_mm: Number((cx - len / 2).toFixed(3)),
    y_mm: Number(cy.toFixed(3)),
    width_mm: Number(len.toFixed(3)),
    height_mm: 0,
    rotation_deg: angle,
  };
}

export interface UnifiedCutLinesLayerProps {
  readonly document: UnifiedDocument;
  readonly selectedCutLineId: string | null;
  readonly pxPerMm: number;
  readonly zoom: number;
  readonly snapEnabled: boolean;
  readonly snapContext: UnifiedSnapContext;
  readonly palette: OverlayPalette;
  readonly darkSurface?: boolean;
  readonly onSelectCutLine: (id: string | null) => void;
  readonly onBeginTransaction?: (label: string) => void;
  readonly onCommitTransaction?: () => void;
  readonly onUpdateCutLine: (id: string, patch: Partial<Omit<ManualCutLineItem, "id">>) => void;
  readonly onSnapGuidesChange?: (
    guides: readonly UnifiedSnapGuide[],
    guideIds: readonly string[],
  ) => void;
}

export function UnifiedCutLinesLayer({
  document: doc,
  selectedCutLineId,
  pxPerMm,
  zoom,
  snapEnabled,
  snapContext,
  palette,
  darkSurface = false,
  onSelectCutLine,
  onBeginTransaction,
  onCommitTransaction,
  onUpdateCutLine,
  onSnapGuidesChange,
}: UnifiedCutLinesLayerProps) {
  const trRef = useRef<Konva.Transformer | null>(null);
  const groupRefs = useRef<Map<string, Konva.Group>>(new Map());
  const [lineDraft, setLineDraft] = useState<{
    readonly id: string;
    readonly start: PointMm;
    readonly end: PointMm;
  } | null>(null);

  const cutLines = doc.canvas.cut_lines ?? [];
  const invZoom = 1 / Math.max(0.1, zoom);
  const selectedItem =
    selectedCutLineId !== null ? (cutLines.find((c) => c.id === selectedCutLineId) ?? null) : null;
  const selectedLine = selectedItem?.shape === "line" ? selectedItem : null;
  const selectedBox = selectedItem && selectedItem.shape !== "line" ? selectedItem : null;

  useEffect(() => {
    const tr = trRef.current;
    if (!tr) return;
    if (!selectedBox) {
      tr.nodes([]);
      tr.getLayer()?.batchDraw();
      return;
    }
    const node = groupRefs.current.get(selectedBox.id);
    tr.nodes(node ? [node] : []);
    tr.getLayer()?.batchDraw();
  }, [selectedBox]);

  if (cutLines.length === 0) return null;

  const flipXCoord = (xMm: number): number => (doc.mirror_output ? doc.canvas.width_mm - xMm : xMm);
  const minBoxPx = Math.max(4, MIN_CUT_LINE_SIZE_MM * pxPerMm * Math.max(0.1, zoom));

  const handleDragStart = (item: ManualCutLineItem, e: Konva.KonvaEventObject<DragEvent>) => {
    e.cancelBubble = true;
    if (selectedCutLineId !== item.id) {
      onSelectCutLine(item.id);
    }
    onBeginTransaction?.("cutline-drag");
  };

  const handleDragMove = (item: ManualCutLineItem, e: Konva.KonvaEventObject<DragEvent>) => {
    e.cancelBubble = true;
    const node = e.target;
    const visCenterXMm = stagePxToMm(node.x(), pxPerMm);
    const docCenterXMm = flipXCoord(visCenterXMm);
    const docCenterYMm = stagePxToMm(node.y(), pxPerMm);
    const rawXMm = docCenterXMm - item.width_mm / 2;
    const rawYMm = docCenterYMm - item.height_mm / 2;
    const altHeld = Boolean((e.evt as MouseEvent | undefined)?.altKey);

    if (snapEnabled && !altHeld) {
      const snap = computeUnifiedBoxSnap(
        { xMm: rawXMm, yMm: rawYMm, widthMm: item.width_mm, heightMm: item.height_mm },
        snapContext,
      );
      node.x(mmToStagePx(flipXCoord(snap.snappedXMm + item.width_mm / 2), pxPerMm));
      node.y(mmToStagePx(snap.snappedYMm + item.height_mm / 2, pxPerMm));
      onSnapGuidesChange?.(snap.guides, snap.snappedGuideIds);
    } else {
      onSnapGuidesChange?.([], []);
    }
  };

  const handleDragEnd = (item: ManualCutLineItem, e: Konva.KonvaEventObject<DragEvent>) => {
    e.cancelBubble = true;
    onSnapGuidesChange?.([], []);
    const node = e.target;
    const docCenterXMm = flipXCoord(stagePxToMm(node.x(), pxPerMm));
    const docCenterYMm = stagePxToMm(node.y(), pxPerMm);
    onUpdateCutLine(item.id, {
      x_mm: Number((docCenterXMm - item.width_mm / 2).toFixed(3)),
      y_mm: Number((docCenterYMm - item.height_mm / 2).toFixed(3)),
    });
    onCommitTransaction?.();
  };

  const handleTransformEnd = () => {
    const tr = trRef.current;
    if (!tr || !selectedBox) return;
    const node = groupRefs.current.get(selectedBox.id);
    if (!node) return;

    const scaleX = Math.abs(node.scaleX());
    const scaleY = Math.abs(node.scaleY());
    const nextW = Math.max(MIN_CUT_LINE_SIZE_MM, selectedBox.width_mm * scaleX);
    const nextH = Math.max(MIN_CUT_LINE_SIZE_MM, selectedBox.height_mm * scaleY);
    const docCenterXMm = flipXCoord(stagePxToMm(node.x(), pxPerMm));
    const docCenterYMm = stagePxToMm(node.y(), pxPerMm);
    const rawVisRot = snapEnabled ? snapRotationDeg(node.rotation()) : node.rotation();
    const docRot = normalizeRotationDeg(doc.mirror_output ? -rawVisRot : rawVisRot);

    node.scaleX(1);
    node.scaleY(1);

    const patch: Partial<Omit<ManualCutLineItem, "id">> = {
      x_mm: Number((docCenterXMm - nextW / 2).toFixed(3)),
      y_mm: Number((docCenterYMm - nextH / 2).toFixed(3)),
      width_mm: Number(nextW.toFixed(3)),
      height_mm: Number(nextH.toFixed(3)),
      rotation_deg: docRot,
    };
    if (selectedBox.shape === "rounded_rectangle" && selectedBox.corner_radius_mm !== undefined) {
      patch.corner_radius_mm = Number(
        Math.min(selectedBox.corner_radius_mm, Math.min(nextW, nextH) / 2).toFixed(3),
      );
    }
    onUpdateCutLine(selectedBox.id, patch);
    onCommitTransaction?.();
  };

  const renderLineHandles = (lineItem: ManualCutLineItem) => {
    const base = getCutLineWorldEndpoints(lineItem);
    const active = lineDraft?.id === lineItem.id ? lineDraft : { id: lineItem.id, ...base };
    const radiusPx = 5.5 * invZoom;

    const resolveEnd = (
      which: "start" | "end",
      node: Konva.Node,
      evt: MouseEvent | TouchEvent,
    ): { start: PointMm; end: PointMm } => {
      const rawPt: PointMm = {
        x_mm: flipXCoord(stagePxToMm(node.x(), pxPerMm)),
        y_mm: stagePxToMm(node.y(), pxPerMm),
      };
      const anchor = which === "start" ? base.end : base.start;
      const shiftHeld = "shiftKey" in evt && Boolean(evt.shiftKey);
      const altHeld = "altKey" in evt && Boolean(evt.altKey);
      let nextPt = shiftHeld ? constrainEndpointAngle(anchor, rawPt, 15) : rawPt;
      if (snapEnabled && !altHeld) {
        const snapped = computeUnifiedPointSnap(
          { xMm: nextPt.x_mm, yMm: nextPt.y_mm },
          snapContext,
        );
        nextPt = { x_mm: snapped.xMm, y_mm: snapped.yMm };
        onSnapGuidesChange?.(snapped.guides, snapped.snappedGuideIds);
      } else {
        onSnapGuidesChange?.([], []);
      }
      node.x(mmToStagePx(flipXCoord(nextPt.x_mm), pxPerMm));
      node.y(mmToStagePx(nextPt.y_mm, pxPerMm));
      return which === "start"
        ? { start: nextPt, end: base.end }
        : { start: base.start, end: nextPt };
    };

    const x1 = mmToStagePx(flipXCoord(active.start.x_mm), pxPerMm);
    const y1 = mmToStagePx(active.start.y_mm, pxPerMm);
    const x2 = mmToStagePx(flipXCoord(active.end.x_mm), pxPerMm);
    const y2 = mmToStagePx(active.end.y_mm, pxPerMm);

    return (
      <Group name={`cut-line-handles-${lineItem.id}`}>
        <Line
          points={[x1, y1, x2, y2]}
          stroke={palette.selection}
          strokeWidth={1.2 * invZoom}
          dash={[3 * invZoom, 3 * invZoom]}
          listening={false}
        />
        {(["start", "end"] as const).map((which) => {
          const hx = which === "start" ? x1 : x2;
          const hy = which === "start" ? y1 : y2;
          return (
            <Circle
              key={which}
              name={`cut-line-handle-${which}`}
              x={hx}
              y={hy}
              radius={radiusPx}
              fill="#FFFFFF"
              stroke={palette.selection}
              strokeWidth={1.6 * invZoom}
              draggable
              onMouseDown={(e) => {
                e.cancelBubble = true;
              }}
              onDragStart={(e) => {
                e.cancelBubble = true;
                setLineDraft({ id: lineItem.id, start: base.start, end: base.end });
                onBeginTransaction?.("cutline-endpoint");
              }}
              onDragMove={(e) => {
                e.cancelBubble = true;
                const next = resolveEnd(which, e.target, e.evt as MouseEvent | TouchEvent);
                setLineDraft({ id: lineItem.id, ...next });
              }}
              onDragEnd={(e) => {
                e.cancelBubble = true;
                const finalPts = resolveEnd(which, e.target, e.evt as MouseEvent | TouchEvent);
                setLineDraft(null);
                onSnapGuidesChange?.([], []);
                onUpdateCutLine(
                  lineItem.id,
                  cutLinePatchFromEndpoints(finalPts.start, finalPts.end),
                );
                onCommitTransaction?.();
              }}
            />
          );
        })}
      </Group>
    );
  };

  return (
    <Layer name="unified-cut-lines-layer">
      {cutLines.map((item) => {
        if (!isValidCutLineGeometry(item)) return null;
        const w = mmToStagePx(item.width_mm, pxPerMm);
        const h = mmToStagePx(item.height_mm, pxPerMm);
        const cx = mmToStagePx(flipXCoord(item.x_mm + item.width_mm / 2), pxPerMm);
        const cy = mmToStagePx(item.y_mm + item.height_mm / 2, pxPerMm);
        const rot = Number.isFinite(item.rotation_deg) ? Number(item.rotation_deg) : 0;
        const effRot = doc.mirror_output ? -rot : rot;
        const isSelected = selectedCutLineId === item.id;

        return (
          <Group
            key={item.id}
            id={item.id}
            name={`cut-line-node-${item.id}`}
            ref={(node) => {
              if (node) groupRefs.current.set(item.id, node);
              else groupRefs.current.delete(item.id);
            }}
            x={cx}
            y={cy}
            width={Math.max(1, w)}
            height={Math.max(1, h)}
            offsetX={w / 2}
            offsetY={h / 2}
            rotation={effRot}
            draggable
            onMouseDown={(e) => {
              if (e.evt.button !== 0) return;
              e.cancelBubble = true;
              onSelectCutLine(item.id);
            }}
            onTap={(e) => {
              e.cancelBubble = true;
              onSelectCutLine(item.id);
            }}
            onMouseEnter={(e) => {
              const container = e.target.getStage()?.container();
              if (container) container.style.cursor = "move";
            }}
            onMouseLeave={(e) => {
              const container = e.target.getStage()?.container();
              if (container) container.style.cursor = "";
            }}
            onDragStart={(e) => handleDragStart(item, e)}
            onDragMove={(e) => handleDragMove(item, e)}
            onDragEnd={(e) => handleDragEnd(item, e)}
          >
            <Shape
              name={`cut-line-shape-${item.id}`}
              width={Math.max(1, w)}
              height={Math.max(1, h)}
              strokeWidth={Math.max(12 * invZoom, 8)}
              sceneFunc={(konvaCtx) => {
                drawCutLineItem(konvaCtx._context, item, {
                  canvasWidthMm: doc.canvas.width_mm,
                  mirrorOutput: false,
                  pxPerMm,
                  invZoom,
                  darkSurface,
                  localOrigin: true,
                });
              }}
              hitFunc={(konvaCtx, shape) => {
                const raw = konvaCtx._context;
                raw.beginPath();
                traceCutLineShapePath(raw, item, 0, 0, w, h, pxPerMm);
                if (isSelected && item.shape !== "line") {
                  konvaCtx.fillStrokeShape(shape);
                } else {
                  konvaCtx.strokeShape(shape);
                }
              }}
            />
          </Group>
        );
      })}

      {selectedLine && renderLineHandles(selectedLine)}

      <Transformer
        ref={trRef}
        name="unified-cut-line-transformer"
        rotateEnabled
        keepRatio={false}
        anchorSize={8}
        anchorCornerRadius={2}
        borderStroke={palette.selection}
        anchorStroke={palette.selection}
        anchorFill="#FFFFFF"
        rotationSnaps={snapEnabled ? ROTATION_SNAPS : []}
        rotationSnapTolerance={5}
        boundBoxFunc={(oldBox, newBox) => {
          if (Math.abs(newBox.width) < minBoxPx || Math.abs(newBox.height) < minBoxPx) {
            return oldBox;
          }
          return newBox;
        }}
        onTransformStart={() => onBeginTransaction?.("cutline-transform")}
        onTransformEnd={handleTransformEnd}
      />
    </Layer>
  );
}
