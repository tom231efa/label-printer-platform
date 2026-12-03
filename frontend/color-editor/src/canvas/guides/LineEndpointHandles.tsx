import type Konva from "konva";
import { useState } from "react";
import { Circle, Group, Line } from "react-konva";
import type { UnifiedLineObject } from "../../model/index.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import {
  constrainEndpointAngle,
  getLineWorldEndpoints,
  type LineBoxPatch,
  lineBoxFromWorldEndpoints,
  type PointMm,
} from "./line-endpoints.ts";
import {
  computeUnifiedPointSnap,
  type UnifiedSnapContext,
  type UnifiedSnapGuide,
} from "./unified-snapping.ts";

export interface LineEndpointHandlesProps {
  readonly line: UnifiedLineObject;
  readonly canvasWidthMm?: number;
  readonly mirrorOutput?: boolean;
  readonly pxPerMm: number;
  readonly zoom: number;
  readonly snapEnabled: boolean;
  readonly snapContext: UnifiedSnapContext;
  readonly accentColor?: string;
  readonly onDragStart?: () => void;
  readonly onSnapGuidesChange?: (
    guides: readonly UnifiedSnapGuide[],
    guideIds: readonly string[],
  ) => void;
  readonly onCommit: (lineId: string, patch: LineBoxPatch) => void;
}

export function LineEndpointHandles({
  line,
  canvasWidthMm,
  mirrorOutput = false,
  pxPerMm,
  zoom,
  snapEnabled,
  snapContext,
  accentColor = "#0F6CBD",
  onDragStart,
  onSnapGuidesChange,
  onCommit,
}: LineEndpointHandlesProps) {
  const baseEndpoints = getLineWorldEndpoints(line);
  const [liveDraft, setLiveDraft] = useState<{ start: PointMm; end: PointMm } | null>(null);

  const flipXCoord = (xMm: number): number =>
    mirrorOutput && canvasWidthMm !== undefined ? canvasWidthMm - xMm : xMm;

  const activeStart = liveDraft?.start ?? baseEndpoints.start;
  const activeEnd = liveDraft?.end ?? baseEndpoints.end;
  const invZoom = 1 / Math.max(0.1, zoom);
  const handleRadiusPx = 5.5 * invZoom;

  const resolveDraggedPoint = (
    which: "start" | "end",
    node: Konva.Node,
    evt: MouseEvent | TouchEvent,
  ): { start: PointMm; end: PointMm } => {
    const rawPoint: PointMm = {
      x_mm: flipXCoord(stagePxToMm(node.x(), pxPerMm)),
      y_mm: stagePxToMm(node.y(), pxPerMm),
    };
    const anchor = which === "start" ? baseEndpoints.end : baseEndpoints.start;
    const shiftHeld = "shiftKey" in evt && Boolean(evt.shiftKey);
    const altHeld = "altKey" in evt && Boolean(evt.altKey);

    let nextPoint = shiftHeld ? constrainEndpointAngle(anchor, rawPoint, 15) : rawPoint;

    if (snapEnabled && !altHeld) {
      const snapped = computeUnifiedPointSnap(
        { xMm: nextPoint.x_mm, yMm: nextPoint.y_mm },
        snapContext,
      );
      nextPoint = { x_mm: snapped.xMm, y_mm: snapped.yMm };
      onSnapGuidesChange?.(snapped.guides, snapped.snappedGuideIds);
    } else {
      onSnapGuidesChange?.([], []);
    }

    node.x(mmToStagePx(flipXCoord(nextPoint.x_mm), pxPerMm));
    node.y(mmToStagePx(nextPoint.y_mm, pxPerMm));

    return which === "start"
      ? { start: nextPoint, end: baseEndpoints.end }
      : { start: baseEndpoints.start, end: nextPoint };
  };

  const handleEndpointStart = (which: "start" | "end") => {
    setLiveDraft({ start: baseEndpoints.start, end: baseEndpoints.end });
    onDragStart?.();
    void which;
  };

  const handleEndpointMove = (
    which: "start" | "end",
    e: Konva.KonvaEventObject<DragEvent | MouseEvent | TouchEvent>,
  ) => {
    const next = resolveDraggedPoint(which, e.target, e.evt as MouseEvent | TouchEvent);
    setLiveDraft(next);
  };

  const handleEndpointEnd = (
    which: "start" | "end",
    e: Konva.KonvaEventObject<DragEvent | MouseEvent | TouchEvent>,
  ) => {
    const finalPts = resolveDraggedPoint(which, e.target, e.evt as MouseEvent | TouchEvent);
    setLiveDraft(null);
    onSnapGuidesChange?.([], []);
    const patch = lineBoxFromWorldEndpoints(finalPts.start, finalPts.end, line);
    onCommit(line.id, patch);
  };

  const x1 = mmToStagePx(flipXCoord(activeStart.x_mm), pxPerMm);
  const y1 = mmToStagePx(activeStart.y_mm, pxPerMm);
  const x2 = mmToStagePx(flipXCoord(activeEnd.x_mm), pxPerMm);
  const y2 = mmToStagePx(activeEnd.y_mm, pxPerMm);

  return (
    <Group name="line-endpoint-handles">
      <Line
        points={[x1, y1, x2, y2]}
        stroke={accentColor}
        strokeWidth={1.25 * invZoom}
        dash={[4 * invZoom, 3 * invZoom]}
        listening={false}
      />
      <Circle
        name="line-handle-start"
        x={x1}
        y={y1}
        radius={handleRadiusPx}
        fill="#FFFFFF"
        stroke={accentColor}
        strokeWidth={1.8 * invZoom}
        hitStrokeWidth={12 * invZoom}
        draggable
        onMouseDown={(e) => {
          e.cancelBubble = true;
        }}
        onDragStart={(e) => {
          e.cancelBubble = true;
          handleEndpointStart("start");
        }}
        onDragMove={(e) => {
          e.cancelBubble = true;
          handleEndpointMove("start", e);
        }}
        onDragEnd={(e) => {
          e.cancelBubble = true;
          handleEndpointEnd("start", e);
        }}
      />
      <Circle
        name="line-handle-end"
        x={x2}
        y={y2}
        radius={handleRadiusPx}
        fill="#FFFFFF"
        stroke={accentColor}
        strokeWidth={1.8 * invZoom}
        hitStrokeWidth={12 * invZoom}
        draggable
        onMouseDown={(e) => {
          e.cancelBubble = true;
        }}
        onDragStart={(e) => {
          e.cancelBubble = true;
          handleEndpointStart("end");
        }}
        onDragMove={(e) => {
          e.cancelBubble = true;
          handleEndpointMove("end", e);
        }}
        onDragEnd={(e) => {
          e.cancelBubble = true;
          handleEndpointEnd("end", e);
        }}
      />
    </Group>
  );
}
