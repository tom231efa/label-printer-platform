import type Konva from "konva";
import { useCallback, useEffect, useRef } from "react";
import { Group, Text as KonvaText, Rect, Shape } from "react-konva";
import { hasSymbolInLibrary } from "../../assets/symbol-vector.ts";
import { t } from "../../i18n/zh-CN.ts";
import type { UnifiedFrameObject, UnifiedSymbolObject } from "../../model/index.ts";
import { editorFrames, type SymbolLibrary } from "../../shared-mono/index.ts";
import {
  computeUnifiedNodeBoxTransform,
  drawUnifiedFrameOnContext,
  drawUnifiedSymbolOnContext,
  isUnifiedAdditivePointerEvent,
  resolveOpacityForRender,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
} from "../mono-bridge/index.ts";
import {
  type CanvasNodeRenderIssueHandler,
  type CanvasRenderIssue,
  safeCanvasSceneDraw,
} from "./node-render-fallback.ts";

export interface UnifiedSymbolFrameNodeProps
  extends UnifiedBaseNodeProps<UnifiedSymbolObject | UnifiedFrameObject> {
  readonly symbolLibrary?: SymbolLibrary | null;
  readonly onRenderIssue?: CanvasNodeRenderIssueHandler;
}

export function UnifiedSymbolFrameNode({
  object,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  symbolLibrary = null,
  onRenderIssue,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedSymbolFrameNodeProps) {
  const state = resolveUnifiedNodeState(object, groups);
  const box = computeUnifiedNodeBoxTransform(object, pxPerMm);
  const canDrag = interactive && !state.locked;
  const opacity = resolveOpacityForRender(object.opacity, colorMode);

  const isMissingSymbol =
    object.type === "symbol" && !hasSymbolInLibrary(object.symbol_id, symbolLibrary);
  const isMissingFrame = object.type === "frame" && !editorFrames.frameStyle(object.frame_id);
  const missingLabel = t("unified.canvas.symbolMissing");
  const invalidFrameLabel = t("unified.canvas.frameInvalid");

  const onRenderIssueRef = useRef(onRenderIssue);
  onRenderIssueRef.current = onRenderIssue;

  const issueCode = !state.visible
    ? null
    : isMissingFrame
      ? "frame_invalid"
      : isMissingSymbol && symbolLibrary !== null
        ? "symbol_missing"
        : null;
  const issueMessage =
    issueCode === "frame_invalid"
      ? invalidFrameLabel
      : issueCode === "symbol_missing"
        ? missingLabel
        : null;

  useEffect(() => {
    const issue: CanvasRenderIssue | null =
      issueCode && issueMessage
        ? {
            code: issueCode,
            severity: "warning",
            message: issueMessage,
            targetObjectId: object.id,
          }
        : null;
    onRenderIssueRef.current?.(object.id, issue);
  }, [object.id, issueCode, issueMessage]);

  useEffect(() => {
    return () => {
      onRenderIssueRef.current?.(object.id, null);
    };
  }, [object.id]);

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      safeCanvasSceneDraw(
        konvaCtx._context,
        box.widthPx,
        box.heightPx,
        () => {
          if (object.type === "frame") {
            drawUnifiedFrameOnContext(
              konvaCtx._context,
              object,
              colorMode,
              box.widthPx,
              box.heightPx,
              pxPerMm,
            );
            return;
          }
          drawUnifiedSymbolOnContext(
            konvaCtx._context,
            object,
            colorMode,
            symbolLibrary,
            box.widthPx,
            box.heightPx,
          );
        },
        { fallbackLabel: object.type === "frame" ? invalidFrameLabel : missingLabel },
      );
    },
    [
      object,
      colorMode,
      symbolLibrary,
      box.widthPx,
      box.heightPx,
      pxPerMm,
      invalidFrameLabel,
      missingLabel,
    ],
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

  const fallbackLabel = isMissingFrame ? invalidFrameLabel : missingLabel;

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
        {isMissingSymbol || isMissingFrame ? (
          <>
            <Rect
              width={Math.max(6, box.widthPx)}
              height={Math.max(6, box.heightPx)}
              fill="#F8F9FA"
              stroke="#868E96"
              strokeWidth={1}
              dash={[4, 3]}
            />
            <KonvaText
              width={Math.max(6, box.widthPx)}
              height={Math.max(6, box.heightPx)}
              text={fallbackLabel}
              fontSize={Math.max(9, Math.min(12, Math.floor(box.heightPx * 0.3)))}
              fill="#495057"
              align="center"
              verticalAlign="middle"
              listening={false}
            />
          </>
        ) : (
          <Shape
            width={box.widthPx}
            height={box.heightPx}
            sceneFunc={sceneFunc}
            hitFunc={hitFunc}
          />
        )}
      </Group>
    </Group>
  );
}
