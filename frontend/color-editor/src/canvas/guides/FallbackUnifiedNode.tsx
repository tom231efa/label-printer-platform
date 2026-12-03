import type Konva from "konva";
import { useCallback } from "react";
import { Ellipse, Group, Line, Rect, Text } from "react-konva";
import { mmToStagePx } from "../coordinates.ts";
import type { UnifiedCanvasObjectRenderProps } from "./unified-stage-helpers.ts";

function isAdditiveEvent(evt: Konva.KonvaEventObject<MouseEvent | TouchEvent>): boolean {
  const native = evt.evt;
  return "shiftKey" in native && Boolean(native.shiftKey || native.metaKey || native.ctrlKey);
}

/**
 * Lightweight default Konva node renderer used when a caller does not inject P2-2's
 * full `UnifiedObjectNode`. Preserves exact box-center transforms, flip, opacity,
 * drag, double-click, and group-scope dimming so `UnifiedStageCanvas` works standalone.
 */
export function FallbackUnifiedNode({
  object,
  document: doc,
  pxPerMm,
  interactive,
  inEditingScope,
  effectivelyLocked,
  onSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  onDoubleClick,
  registerNodeRef,
}: UnifiedCanvasObjectRenderProps) {
  const widthPx = mmToStagePx(object.width_mm, pxPerMm);
  const heightPx = mmToStagePx(object.height_mm, pxPerMm);
  const offsetX = widthPx / 2;
  const offsetY = heightPx / 2;
  const centerX = mmToStagePx(object.x_mm, pxPerMm) + offsetX;
  const centerY = mmToStagePx(object.y_mm, pxPerMm) + offsetY;
  const canDrag = interactive && !effectivelyLocked;
  const baseOpacity = doc.color_mode === "full_color" ? object.opacity : 1;
  const effectiveOpacity = inEditingScope ? baseOpacity : baseOpacity * 0.4;

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(object.id, node);
    },
    [object.id, registerNodeRef],
  );

  const renderInner = () => {
    if (object.type === "text" || object.type === "datetime") {
      const content =
        object.type === "text" ? object.content : object.dt_fixed_value || object.dt_format;
      const fontSize = Math.max(8, mmToStagePx(object.font_size_mm, pxPerMm));
      const bgFill = object.invert_text
        ? object.color || "#000000"
        : object.background_fill === "solid"
          ? object.background_color
          : undefined;
      const textFill = object.invert_text ? "#FFFFFF" : object.color || "#000000";
      return (
        <>
          {bgFill && <Rect width={widthPx} height={heightPx} fill={bgFill} />}
          <Text
            width={widthPx}
            height={heightPx}
            text={content}
            fontSize={fontSize}
            fontFamily={object.font_family || "sans-serif"}
            fontStyle={`${object.italic ? "italic " : ""}${object.bold ? "bold" : "normal"}`.trim()}
            align={object.align === "justify" ? "left" : object.align}
            verticalAlign={object.valign}
            fill={textFill}
            wrap={object.wrap_text ? "word" : "none"}
          />
        </>
      );
    }

    if (object.type === "line") {
      const strokePx = Math.max(1, mmToStagePx(object.stroke_width_mm, pxPerMm));
      const dashPx = object.dash.map((seg) => mmToStagePx(seg, pxPerMm));
      return (
        <Line
          points={[0, heightPx / 2, widthPx, heightPx / 2]}
          stroke={object.stroke_color || "#000000"}
          strokeWidth={strokePx}
          dash={dashPx.length > 0 ? dashPx : undefined}
          hitStrokeWidth={Math.max(12, strokePx + 8)}
        />
      );
    }

    if (object.type === "shape") {
      const strokePx =
        object.stroke_color !== "none" ? mmToStagePx(object.stroke_width_mm, pxPerMm) : 0;
      const fill = object.fill_color !== "none" ? object.fill_color : undefined;
      if (object.shape_kind === "ellipse") {
        return (
          <Ellipse
            x={widthPx / 2}
            y={heightPx / 2}
            radiusX={Math.max(0.5, widthPx / 2)}
            radiusY={Math.max(0.5, heightPx / 2)}
            fill={fill}
            stroke={strokePx > 0 ? object.stroke_color : undefined}
            strokeWidth={strokePx}
          />
        );
      }
      return (
        <Rect
          width={widthPx}
          height={heightPx}
          cornerRadius={mmToStagePx(object.radius_mm, pxPerMm)}
          fill={fill}
          stroke={strokePx > 0 ? object.stroke_color : undefined}
          strokeWidth={strokePx}
        />
      );
    }

    const accent =
      object.type === "symbol" || object.type === "frame" || object.type === "barcode"
        ? object.color || "#000000"
        : "#000000";
    return (
      <Rect
        width={widthPx}
        height={heightPx}
        stroke={accent}
        strokeWidth={1}
        dash={object.type === "image" || object.type === "sticker" ? [4, 3] : undefined}
      />
    );
  };

  return (
    <Group
      ref={refCallback}
      id={object.id}
      name={`unified-node-${object.type}-${object.id}`}
      x={centerX}
      y={centerY}
      width={widthPx}
      height={heightPx}
      offsetX={offsetX}
      offsetY={offsetY}
      rotation={object.rotation_deg}
      opacity={effectiveOpacity}
      draggable={canDrag}
      listening={interactive}
      onMouseDown={(e) => {
        if (!interactive || e.evt.button !== 0) return;
        e.cancelBubble = true;
        onSelect(object.id, isAdditiveEvent(e));
      }}
      onTap={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onSelect(object.id, false);
      }}
      onDblClick={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onDoubleClick(object.id);
      }}
      onDblTap={(e) => {
        if (!interactive) return;
        e.cancelBubble = true;
        onDoubleClick(object.id);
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
        x={object.flip_x ? widthPx : 0}
        y={object.flip_y ? heightPx : 0}
        scaleX={object.flip_x ? -1 : 1}
        scaleY={object.flip_y ? -1 : 1}
      >
        {renderInner()}
      </Group>
    </Group>
  );
}
