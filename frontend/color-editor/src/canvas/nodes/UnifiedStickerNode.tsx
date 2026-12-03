import type Konva from "konva";
import { useCallback } from "react";
import { Group, Shape } from "react-konva";
import type { UnifiedStickerObject } from "../../model/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import {
  computeUnifiedNodeBoxTransform,
  drawUnifiedStickerOnContext,
  isUnifiedAdditivePointerEvent,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
} from "../mono-bridge/index.ts";
import { safeCanvasSceneDraw } from "./node-render-fallback.ts";

export interface UnifiedStickerNodeProps extends UnifiedBaseNodeProps<UnifiedStickerObject> {
  readonly assets: CanvasAssetRegistry;
}

export function UnifiedStickerNode({
  object,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  assets,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedStickerNodeProps) {
  const state = resolveUnifiedNodeState(object, groups);
  const box = computeUnifiedNodeBoxTransform(object, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      const ctx = konvaCtx._context;
      safeCanvasSceneDraw(ctx, box.widthPx, box.heightPx, () => {
        const drawn = drawUnifiedStickerOnContext(
          ctx,
          object,
          colorMode,
          box.widthPx,
          box.heightPx,
          assets,
        );
        if (!drawn) {
          ctx.strokeStyle = "#999999";
          ctx.lineWidth = 1;
          ctx.setLineDash?.([4, 3]);
          ctx.strokeRect(0.5, 0.5, Math.max(1, box.widthPx - 1), Math.max(1, box.heightPx - 1));
        }
      });
    },
    [assets, object, colorMode, box.widthPx, box.heightPx],
  );

  const hitFunc = useCallback(
    (konvaCtx: Konva.Context, shape: Konva.Shape) => {
      konvaCtx.beginPath();
      konvaCtx.rect(0, 0, Math.max(6, box.widthPx), Math.max(6, box.heightPx));
      konvaCtx.closePath();
      konvaCtx.fillStrokeShape(shape);
    },
    [box.widthPx, box.heightPx],
  );

  if (!state.visible) return null;

  return (
    <Group
      ref={refCallback}
      id={object.id}
      name={`node-unified-sticker-${object.id}`}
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
