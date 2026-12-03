import type Konva from "konva";
import { useCallback } from "react";
import { Group, Shape } from "react-konva";
import type { UnifiedLineObject, UnifiedShapeObject } from "../../model/index.ts";
import { mmToStagePx } from "../coordinates.ts";
import {
  computeUnifiedNodeBoxTransform,
  drawUnifiedShapeOrLineOnContext,
  isUnifiedAdditivePointerEvent,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
} from "../mono-bridge/index.ts";
import { safeCanvasSceneDraw } from "./node-render-fallback.ts";

export type UnifiedShapeLineNodeProps = UnifiedBaseNodeProps<
  UnifiedShapeObject | UnifiedLineObject
>;

export function UnifiedShapeLineNode({
  object,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedShapeLineNodeProps) {
  const state = resolveUnifiedNodeState(object, groups);
  const box = computeUnifiedNodeBoxTransform(object, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);
  const strokePx = Math.max(1, mmToStagePx(object.stroke_width_mm, pxPerMm));

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      safeCanvasSceneDraw(konvaCtx._context, box.widthPx, box.heightPx, () => {
        drawUnifiedShapeOrLineOnContext(
          konvaCtx._context,
          object,
          colorMode,
          box.widthPx,
          box.heightPx,
          pxPerMm,
        );
      });
    },
    [object, colorMode, box.widthPx, box.heightPx, pxPerMm],
  );

  const hitFunc = useCallback(
    (konvaCtx: Konva.Context, shape: Konva.Shape) => {
      konvaCtx.beginPath();
      if (object.type === "line") {
        const hitHeight = Math.max(12, strokePx + 8, box.heightPx);
        const top = (box.heightPx - hitHeight) / 2;
        konvaCtx.rect(0, top, Math.max(8, box.widthPx), hitHeight);
      } else {
        konvaCtx.rect(0, 0, Math.max(6, box.widthPx), Math.max(6, box.heightPx));
      }
      konvaCtx.closePath();
      konvaCtx.fillStrokeShape(shape);
    },
    [object.type, strokePx, box.widthPx, box.heightPx],
  );

  if (!state.visible) return null;

  return (
    <Group
      ref={refCallback}
      id={object.id}
      name={`node-unified-${object.type}-${object.id}`}
      x={box.centerX}
      y={box.centerY}
      width={box.widthPx}
      height={box.heightPx}
      offsetX={box.offsetX}
      offsetY={box.offsetY}
      rotation={object.rotation_deg}
      opacity={opacity}
      draggable={canDrag}
      listening={interactive}
      onMouseDown={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onSelect(object.id, isUnifiedAdditivePointerEvent(e));
      }}
      onTap={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onSelect(object.id, false);
      }}
      onDragStart={(e) => {
        if (!canDrag) return;
        onDragStart(object.id, e.target);
      }}
      onDragMove={(e) => {
        if (!canDrag) return;
        onDragMove(object.id, e.target);
      }}
      onDragEnd={(e) => {
        if (!canDrag) return;
        onDragEnd(object.id, e.target);
      }}
    >
      <Group
        x={box.flipOffsetX}
        y={box.flipOffsetY}
        scaleX={box.flipScaleX}
        scaleY={box.flipScaleY}
      >
        <Shape width={box.widthPx} height={box.heightPx} sceneFunc={sceneFunc} hitFunc={hitFunc} />
      </Group>
    </Group>
  );
}
