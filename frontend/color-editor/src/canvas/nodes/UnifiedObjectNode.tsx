import { type ComponentType, useEffect, useState } from "react";
import { Group, Text as KonvaText, Rect } from "react-konva";
import { t } from "../../i18n/index.ts";
import type { UnifiedObject, UnifiedTableGroup } from "../../model/index.ts";
import {
  computeUnifiedNodeBoxTransform,
  computeUnifiedTableGrid,
  resolveUnifiedNodeState,
  type UnifiedBaseNodeProps,
  type UnifiedRenderServices,
  type UnifiedTableRenderContext,
} from "../mono-bridge/index.ts";
import type { CanvasNodeRenderIssueHandler } from "./node-render-fallback.ts";
import type { UnifiedBarcodeNodeProps } from "./UnifiedBarcodeNode.tsx";
import { type InlineImageDecoder, UnifiedImageNode } from "./UnifiedImageNode.tsx";
import { UnifiedShapeLineNode } from "./UnifiedShapeLineNode.tsx";
import { UnifiedStickerNode } from "./UnifiedStickerNode.tsx";
import { UnifiedSymbolFrameNode } from "./UnifiedSymbolFrameNode.tsx";
import { UnifiedTableNode } from "./UnifiedTableNode.tsx";
import { UnifiedTextNode } from "./UnifiedTextNode.tsx";

let cachedBarcodeNode: ComponentType<UnifiedBarcodeNodeProps> | null = null;

function LazyUnifiedBarcodeNode(props: UnifiedBarcodeNodeProps) {
  const [loaded, setLoaded] = useState<ComponentType<UnifiedBarcodeNodeProps> | null>(
    () => cachedBarcodeNode,
  );
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (cachedBarcodeNode) {
      setLoaded(() => cachedBarcodeNode);
      setFailed(false);
      return;
    }
    if (failed) return;
    let cancelled = false;
    import("./UnifiedBarcodeNode.tsx")
      .then((mod) => {
        if (cancelled) return;
        cachedBarcodeNode = mod.UnifiedBarcodeNode;
        setLoaded(() => mod.UnifiedBarcodeNode);
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
    };
  }, [failed]);

  const Resolved = loaded ?? cachedBarcodeNode;
  if (Resolved) {
    return <Resolved {...props} />;
  }

  const box = computeUnifiedNodeBoxTransform(props.object, props.pxPerMm);
  const label = failed
    ? `${t("uPolish.lazy.loadFailed")} · ${t("uPolish.lazy.retry")}`
    : t("uPolish.lazy.loading");
  return (
    <Group
      name={failed ? "unified-barcode-lazy-error" : "unified-barcode-lazy-loading"}
      x={box.centerX}
      y={box.centerY}
      width={box.widthPx}
      height={box.heightPx}
      offsetX={box.offsetX}
      offsetY={box.offsetY}
      rotation={props.object.rotation_deg}
      listening={failed}
      onClick={failed ? () => setFailed(false) : undefined}
    >
      <Rect
        width={box.widthPx}
        height={box.heightPx}
        fill={failed ? "#fff4f4" : "#f7f7f7"}
        stroke={failed ? "#c42b1c" : "#b3b3b3"}
        strokeWidth={1}
        dash={[4, 3]}
      />
      <KonvaText
        width={box.widthPx}
        height={box.heightPx}
        text={label}
        fontSize={Math.max(10, Math.min(12, box.heightPx * 0.35))}
        fill={failed ? "#c42b1c" : "#616161"}
        align="center"
        verticalAlign="middle"
        padding={2}
      />
    </Group>
  );
}

export interface UnifiedObjectNodeProps
  extends UnifiedBaseNodeProps<UnifiedObject>,
    UnifiedRenderServices,
    UnifiedTableRenderContext {
  readonly effectiveObject?: UnifiedObject;
  readonly barcodeExceedsCanvas?: boolean;
  readonly inlineDecoder?: InlineImageDecoder;
  readonly onRenderIssue?: CanvasNodeRenderIssueHandler;
}

function synthesizeTableGroup(
  tableId: string,
  objects: readonly UnifiedObject[],
): UnifiedTableGroup {
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  let strokeWidth = 0.25;
  let lineStyle: UnifiedTableGroup["line_style"] = "solid";
  let lineColor: string | undefined;

  for (const obj of objects) {
    if (obj.type !== "shape" || obj.shape_kind !== "rect" || obj.table_group !== tableId) {
      continue;
    }
    minX = Math.min(minX, obj.x_mm);
    minY = Math.min(minY, obj.y_mm);
    maxX = Math.max(maxX, obj.x_mm + obj.width_mm);
    maxY = Math.max(maxY, obj.y_mm + obj.height_mm);
    strokeWidth = obj.stroke_width_mm;
    lineStyle = obj.line_style;
    lineColor = obj.stroke_color;
  }

  return {
    id: tableId,
    rows: 1,
    columns: 1,
    x_mm: Number.isFinite(minX) ? minX : 0,
    y_mm: Number.isFinite(minY) ? minY : 0,
    width_mm: Number.isFinite(minX) && Number.isFinite(maxX) ? Math.max(1, maxX - minX) : 1,
    height_mm: Number.isFinite(minY) && Number.isFinite(maxY) ? Math.max(1, maxY - minY) : 1,
    font_size_mm: 3.5,
    line_width_mm: strokeWidth,
    line_style: lineStyle,
    ...(lineColor ? { line_color: lineColor } : {}),
    padding_mm: 1,
    cells: [],
  };
}

export function UnifiedObjectNode({
  object,
  effectiveObject,
  barcodeExceedsCanvas,
  colorMode,
  pxPerMm,
  interactive,
  groups,
  assets,
  imageCache,
  imageLoader,
  inlineDecoder,
  barcodeLoader,
  barcodeTypes,
  symbolLibrary,
  dpi,
  feedDpi,
  headDpi,
  canvasSpec,
  bicolorSimulation = false,
  dataContext,
  onImageLoaded,
  onRenderIssue,
  documentObjects,
  tableGroups,
  handledTableIds,
  onSelect,
  onCellSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  onDoubleClick,
  registerNodeRef,
}: UnifiedObjectNodeProps) {
  const state = resolveUnifiedNodeState(object, groups);
  if (!state.visible) return null;

  const common = {
    colorMode,
    pxPerMm,
    interactive,
    groups,
    onSelect,
    onCellSelect,
    onDragStart,
    onDragMove,
    onDragEnd,
    registerNodeRef,
  };

  if (object.type === "shape" && object.shape_kind === "rect" && object.table_group) {
    const tableId = object.table_group;
    if (handledTableIds?.has(tableId)) {
      return null;
    }
    if (documentObjects && documentObjects.length > 0) {
      const hiddenIds = new Set<string>();
      let leaderId: string | null = null;
      for (const candidate of documentObjects) {
        if (
          candidate.type !== "shape" ||
          candidate.shape_kind !== "rect" ||
          candidate.table_group !== tableId
        ) {
          continue;
        }
        const candidateState = resolveUnifiedNodeState(candidate, groups);
        if (!candidateState.visible) {
          hiddenIds.add(candidate.id);
        } else if (!leaderId) {
          leaderId = candidate.id;
        }
      }

      const stageDpi = pxPerMm * 25.4;
      const gridFeedDpi =
        typeof feedDpi === "number" && Number.isFinite(feedDpi) && feedDpi > 0
          ? feedDpi
          : typeof dpi === "number" && Number.isFinite(dpi) && dpi > 0
            ? dpi
            : stageDpi;
      const gridHeadDpi =
        typeof headDpi === "number" && Number.isFinite(headDpi) && headDpi > 0
          ? headDpi
          : typeof dpi === "number" && Number.isFinite(dpi) && dpi > 0
            ? dpi
            : stageDpi;
      const spec =
        tableGroups?.find((item) => item.id === tableId) ??
        synthesizeTableGroup(tableId, documentObjects);
      let grid: ReturnType<typeof computeUnifiedTableGrid> = null;
      try {
        grid = computeUnifiedTableGrid(
          documentObjects,
          tableGroups && tableGroups.length > 0 ? tableGroups : [spec],
          tableId,
          colorMode,
          { feedDpi: gridFeedDpi, headDpi: gridHeadDpi, hiddenIds },
        );
      } catch {
        grid = null;
      }
      if (grid) {
        if (object.id !== leaderId) return null;
        return (
          <UnifiedTableNode
            tableGroup={spec}
            objects={documentObjects}
            tableGroups={tableGroups}
            leaderObjectId={leaderId}
            precomputedGrid={grid}
            dpi={dpi}
            feedDpi={gridFeedDpi}
            headDpi={gridHeadDpi}
            {...common}
          />
        );
      }
    }
  }

  switch (object.type) {
    case "text":
    case "datetime":
      return (
        <UnifiedTextNode
          object={object}
          effectiveObjectOverride={
            effectiveObject &&
            (effectiveObject.type === "text" || effectiveObject.type === "datetime")
              ? effectiveObject
              : undefined
          }
          dpi={dpi}
          canvasSpec={canvasSpec}
          dataContext={dataContext}
          onDoubleClick={onDoubleClick}
          {...common}
        />
      );
    case "barcode":
      return (
        <LazyUnifiedBarcodeNode
          object={object}
          effectiveObjectOverride={
            effectiveObject && effectiveObject.type === "barcode" ? effectiveObject : undefined
          }
          barcodeExceedsCanvasOverride={barcodeExceedsCanvas}
          barcodeLoader={barcodeLoader}
          barcodeTypes={barcodeTypes}
          dataContext={dataContext}
          dpi={dpi}
          feedDpi={feedDpi}
          headDpi={headDpi}
          canvasSpec={canvasSpec}
          onImageLoaded={onImageLoaded}
          onRenderIssue={onRenderIssue}
          {...common}
        />
      );
    case "shape":
    case "line":
      return <UnifiedShapeLineNode object={object} {...common} />;
    case "symbol":
    case "frame":
      return (
        <UnifiedSymbolFrameNode
          object={object}
          symbolLibrary={symbolLibrary}
          onRenderIssue={onRenderIssue}
          {...common}
        />
      );
    case "image":
      return (
        <UnifiedImageNode
          object={object}
          imageCache={imageCache}
          imageLoader={imageLoader}
          inlineDecoder={inlineDecoder}
          bicolorSimulation={bicolorSimulation}
          onImageLoaded={onImageLoaded}
          onRenderIssue={onRenderIssue}
          {...common}
        />
      );
    case "sticker":
      return <UnifiedStickerNode object={object} assets={assets} {...common} />;
    default: {
      const _exhaustive: never = object;
      return _exhaustive;
    }
  }
}
