import type Konva from "konva";
import { useCallback, useLayoutEffect, useMemo, useRef, useSyncExternalStore } from "react";
import { Group, Shape } from "react-konva";
import {
  isAutoFitActive,
  type UnifiedCanvasSpec,
  type UnifiedDateTimeObject,
  type UnifiedTextObject,
} from "../../model/index.ts";
import { resolveEffectiveObjectLayout } from "../../store/unified-effective-layout.ts";
import { getFontLoadRevision, subscribeFontLoadRevision } from "../../store/unified-text-sizing.ts";
import { resolveLivePreviewTextObject } from "../guides/text-transform-helpers.ts";
import {
  computeUnifiedNodeBoxTransform,
  drawUnifiedTextAtLayoutDpiOnContext,
  isUnifiedAdditivePointerEvent,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
  type UnifiedDataRenderContext,
  type UnifiedTextDrawOptions,
} from "../mono-bridge/index.ts";
import { safeCanvasSceneDraw } from "./node-render-fallback.ts";

/**
 * Computes backing-pixel-per-mm scales for Canvas2D `shadowOffsetX`/`shadowOffsetY`/`shadowBlur`
 * on a Konva stage node, accounting for current viewport zoom, layer DPR, and canvas-level mirror.
 */
export function resolveKonvaTextShadowOptions(
  node: Konva.Node | null,
  pxPerMm: number,
): UnifiedTextDrawOptions {
  const stage = node?.getStage();
  const layer = node?.getLayer();
  const rawStageSx = stage && typeof stage.scaleX === "function" ? stage.scaleX() : 1;
  const rawStageSy = stage && typeof stage.scaleY === "function" ? stage.scaleY() : 1;
  const stageScaleX =
    Number.isFinite(rawStageSx) && Math.abs(rawStageSx) > 1e-4 ? Math.abs(rawStageSx) : 1;
  const stageScaleY =
    Number.isFinite(rawStageSy) && Math.abs(rawStageSy) > 1e-4 ? Math.abs(rawStageSy) : 1;
  const rawDpr =
    layer && typeof layer.getCanvas === "function" ? layer.getCanvas().getPixelRatio() : 1;
  const pixelRatio = Number.isFinite(rawDpr) && rawDpr > 0 ? rawDpr : 1;

  let mirrorSignX = 1;
  let ancestor = node?.getParent() ?? null;
  while (ancestor && ancestor !== layer && ancestor !== stage) {
    const sx = typeof ancestor.scaleX === "function" ? ancestor.scaleX() : 1;
    if (Number.isFinite(sx) && sx < 0) mirrorSignX *= -1;
    ancestor = ancestor.getParent();
  }

  return {
    shadowScaleX: pxPerMm * stageScaleX * pixelRatio * mirrorSignX,
    shadowScaleY: pxPerMm * stageScaleY * pixelRatio,
    shadowBlurScale: pxPerMm * ((stageScaleX + stageScaleY) / 2) * pixelRatio,
  };
}

export interface UnifiedTextNodeProps
  extends UnifiedBaseNodeProps<UnifiedTextObject | UnifiedDateTimeObject> {
  readonly effectiveObjectOverride?: UnifiedTextObject | UnifiedDateTimeObject;
  readonly dpi?: number;
  readonly canvasSpec?: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm"> &
    Partial<Pick<UnifiedCanvasSpec, "margins_mm" | "length_mode" | "orientation" | "dpi">>;
  readonly dataContext?: UnifiedDataRenderContext;
}

export function UnifiedTextNode({
  object,
  effectiveObjectOverride,
  colorMode,
  pxPerMm,
  dpi,
  canvasSpec,
  interactive,
  groups,
  dataContext,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  onDoubleClick,
  registerNodeRef,
}: UnifiedTextNodeProps) {
  const groupRef = useRef<Konva.Group | null>(null);
  const fontRevision = useSyncExternalStore(
    subscribeFontLoadRevision,
    getFontLoadRevision,
    getFontLoadRevision,
  );
  const state = resolveUnifiedNodeState(object, groups);
  const effectiveDpi = Number.isFinite(dpi) && dpi && dpi > 0 ? dpi : Math.max(72, pxPerMm * 25.4);
  const renderDpi =
    typeof canvasSpec?.dpi === "number" && Number.isFinite(canvasSpec.dpi) && canvasSpec.dpi > 0
      ? canvasSpec.dpi
      : effectiveDpi;
  const effectiveObject = useMemo(() => {
    if (effectiveObjectOverride) return effectiveObjectOverride;
    void fontRevision;
    const layoutCanvas = {
      width_mm: canvasSpec?.width_mm ?? Math.max(1, object.x_mm + object.width_mm),
      height_mm: canvasSpec?.height_mm ?? Math.max(1, object.y_mm + object.height_mm),
      margins_mm: canvasSpec?.margins_mm ?? { top: 0, right: 0, bottom: 0, left: 0 },
      length_mode: canvasSpec?.length_mode ?? "fixed",
      orientation: canvasSpec?.orientation ?? "landscape",
      dpi: renderDpi,
    };
    const resolved = resolveEffectiveObjectLayout(object, layoutCanvas, colorMode, {
      dataContext,
      autoFitOptions: canvasSpec?.margins_mm ? { ...dataContext, colorMode } : undefined,
      skipAutoFit: !canvasSpec?.margins_mm,
      layoutDpi: renderDpi,
    });
    return resolved.effectiveObject as UnifiedTextObject | UnifiedDateTimeObject;
  }, [
    canvasSpec,
    colorMode,
    dataContext,
    effectiveObjectOverride,
    fontRevision,
    object,
    renderDpi,
  ]);
  const box = computeUnifiedNodeBoxTransform(effectiveObject, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      groupRef.current = node;
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  useLayoutEffect(() => {
    const node = groupRef.current;
    if (
      !node ||
      box.widthPx <= 0 ||
      box.heightPx <= 0 ||
      !Number.isFinite(box.centerX) ||
      !Number.isFinite(box.centerY)
    ) {
      return;
    }
    const dragging = typeof node.isDragging === "function" && node.isDragging();
    if (
      !dragging &&
      (Math.abs(node.x() - box.centerX) > 1e-3 || Math.abs(node.y() - box.centerY) > 1e-3)
    ) {
      node.position({ x: box.centerX, y: box.centerY });
    }
    node.getLayer()?.batchDraw();
    const stage = node.getStage();
    const tr = stage?.findOne<Konva.Transformer>(".unified-selection-transformer");
    if (tr && typeof tr.nodes === "function" && tr.nodes().includes(node)) {
      tr.forceUpdate();
      tr.getLayer()?.batchDraw();
    }
  });

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      const node = groupRef.current;
      const rawSx = node ? node.scaleX() : 1;
      const rawSy = node ? node.scaleY() : 1;
      const absSx = Number.isFinite(rawSx) && Math.abs(rawSx) > 1e-3 ? Math.abs(rawSx) : 1;
      const absSy = Number.isFinite(rawSy) && Math.abs(rawSy) > 1e-3 ? Math.abs(rawSy) : 1;
      const liveW = box.widthPx * absSx;
      const liveH = box.heightPx * absSy;
      const liveObject = resolveLivePreviewTextObject(effectiveObject, {
        absScaleX: absSx,
        absScaleY: absSy,
      });

      safeCanvasSceneDraw(konvaCtx._context, liveW, liveH, () => {
        const rawCtx = konvaCtx._context;
        if (rawSx < 0) {
          rawCtx.translate(box.widthPx, 0);
          rawCtx.scale(-1 / absSx, 1);
        } else if (Math.abs(absSx - 1) > 1e-4) {
          rawCtx.scale(1 / absSx, 1);
        }
        if (rawSy < 0) {
          rawCtx.translate(0, box.heightPx);
          rawCtx.scale(1, -1 / absSy);
        } else if (Math.abs(absSy - 1) > 1e-4) {
          rawCtx.scale(1, 1 / absSy);
        }
        drawUnifiedTextAtLayoutDpiOnContext(
          rawCtx,
          liveObject,
          colorMode,
          liveW,
          liveH,
          pxPerMm,
          renderDpi,
          dataContext,
          {
            ...resolveKonvaTextShadowOptions(node, pxPerMm),
            applyClip: true,
          },
        );
      });
    },
    [effectiveObject, colorMode, box.widthPx, box.heightPx, pxPerMm, renderDpi, dataContext],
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
      onDblClick={(e) => {
        if (!interactive || object.edit_locked) return;
        e.cancelBubble = true;
        onDoubleClick?.(object.id);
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
        const targetNode = e.target;
        onDragEnd(object.id, targetNode);
        if (isAutoFitActive(object)) {
          targetNode.position({ x: box.centerX, y: box.centerY });
          targetNode.getLayer()?.batchDraw();
        }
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
