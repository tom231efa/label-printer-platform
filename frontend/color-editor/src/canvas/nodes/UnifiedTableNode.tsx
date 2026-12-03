import type Konva from "konva";
import { useCallback, useMemo } from "react";
import { Group, Shape } from "react-konva";
import type {
  UnifiedColorMode,
  UnifiedGroupNode,
  UnifiedObject,
  UnifiedTableCellRef,
  UnifiedTableGroup,
} from "../../model/index.ts";
import type { TableGridPixelGeometry } from "../../shared-mono/index.ts";
import {
  computeUnifiedTableGrid,
  drawUnifiedTableGridOnContext,
  isUnifiedAdditivePointerEvent,
  resolveUnifiedNodeState,
  type UnifiedObjectCallbacks,
} from "../mono-bridge/index.ts";
import { safeCanvasSceneDraw } from "./node-render-fallback.ts";

export interface UnifiedTableNodeProps extends UnifiedObjectCallbacks {
  readonly tableGroup: UnifiedTableGroup;
  readonly objects: readonly UnifiedObject[];
  readonly tableGroups?: readonly UnifiedTableGroup[];
  readonly groups?: readonly UnifiedGroupNode[];
  readonly colorMode: UnifiedColorMode;
  readonly pxPerMm: number;
  readonly dpi?: number;
  readonly feedDpi?: number;
  readonly headDpi?: number;
  readonly interactive: boolean;
  readonly leaderObjectId?: string;
  readonly precomputedGrid?: TableGridPixelGeometry | null;
}

export function UnifiedTableNode({
  tableGroup,
  objects,
  tableGroups,
  groups,
  colorMode,
  pxPerMm,
  dpi,
  feedDpi,
  headDpi,
  interactive,
  leaderObjectId,
  precomputedGrid,
  onSelect,
  onCellSelect,
  onDragStart,
  onDragMove,
  onDragEnd,
  registerNodeRef,
}: UnifiedTableNodeProps) {
  const { grid, targetId, locked } = useMemo(() => {
    const hiddenIds = new Set<string>();
    let firstVisibleId: string | null = null;
    let anyLocked = false;

    for (const obj of objects) {
      if (obj.type !== "shape" || obj.shape_kind !== "rect" || obj.table_group !== tableGroup.id) {
        continue;
      }
      const state = resolveUnifiedNodeState(obj, groups);
      if (!state.visible) {
        hiddenIds.add(obj.id);
      } else {
        if (!firstVisibleId) firstVisibleId = obj.id;
        if (state.locked) anyLocked = true;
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
    const allTables = tableGroups && tableGroups.length > 0 ? tableGroups : [tableGroup];
    let computedGrid: TableGridPixelGeometry | null = null;
    if (precomputedGrid !== undefined) {
      computedGrid = precomputedGrid;
    } else {
      try {
        computedGrid = computeUnifiedTableGrid(objects, allTables, tableGroup.id, colorMode, {
          feedDpi: gridFeedDpi,
          headDpi: gridHeadDpi,
          hiddenIds,
        });
      } catch {
        computedGrid = null;
      }
    }

    return {
      grid: computedGrid,
      targetId: leaderObjectId ?? firstVisibleId ?? tableGroup.id,
      locked: anyLocked,
    };
  }, [
    objects,
    tableGroups,
    tableGroup,
    groups,
    colorMode,
    pxPerMm,
    dpi,
    feedDpi,
    headDpi,
    leaderObjectId,
    precomputedGrid,
  ]);

  const gridToStageX = grid && grid.feedDpi > 0 ? pxPerMm / (grid.feedDpi / 25.4) : 1;
  const gridToStageY = grid && grid.headDpi > 0 ? pxPerMm / (grid.headDpi / 25.4) : 1;
  const originX = grid ? grid.outerRect.left * gridToStageX : 0;
  const originY = grid ? grid.outerRect.top * gridToStageY : 0;
  const widthPx = grid
    ? Math.max(1, (grid.outerRect.right - grid.outerRect.left) * gridToStageX)
    : 0;
  const heightPx = grid
    ? Math.max(1, (grid.outerRect.bottom - grid.outerRect.top) * gridToStageY)
    : 0;
  const canDrag = interactive && !locked;

  const refCallback = useCallback(
    (node: Konva.Group | null) => {
      registerNodeRef(targetId, node);
    },
    [targetId, registerNodeRef],
  );

  const sceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      if (!grid) return;
      const ctx = konvaCtx._context;
      safeCanvasSceneDraw(ctx, widthPx, heightPx, () => {
        ctx.scale(gridToStageX, gridToStageY);
        ctx.translate(-grid.outerRect.left, -grid.outerRect.top);
        drawUnifiedTableGridOnContext(ctx, grid, tableGroup, colorMode);
      });
    },
    [grid, widthPx, heightPx, gridToStageX, gridToStageY, tableGroup, colorMode],
  );

  const hitFunc = useCallback(
    (konvaCtx: Konva.Context, shape: Konva.Shape) => {
      konvaCtx.beginPath();
      konvaCtx.rect(0, 0, Math.max(6, widthPx), Math.max(6, heightPx));
      konvaCtx.closePath();
      konvaCtx.fillStrokeShape(shape);
    },
    [widthPx, heightPx],
  );

  const handlePointerSelect = useCallback(
    (evt: Konva.KonvaEventObject<MouseEvent | TouchEvent>, additive: boolean) => {
      if (!interactive || !grid) return;
      evt.cancelBubble = true;
      const groupNode = evt.currentTarget;
      const localPos =
        typeof groupNode?.getRelativePointerPosition === "function"
          ? groupNode.getRelativePointerPosition()
          : null;

      let matchedObjectId = targetId;
      let matchedCell: UnifiedTableCellRef | null = null;
      if (localPos) {
        const gx = grid.outerRect.left + localPos.x / (gridToStageX || 1);
        const gy = grid.outerRect.top + localPos.y / (gridToStageY || 1);
        for (const cell of grid.cells) {
          if (
            gx >= cell.left.start &&
            gx <= cell.right.end &&
            gy >= cell.top.start &&
            gy <= cell.bottom.end
          ) {
            matchedObjectId = cell.object.id || targetId;
            matchedCell = { row: cell.r0, col: cell.c0 };
            break;
          }
        }
      }

      if (matchedCell) {
        onCellSelect?.(tableGroup.id, matchedCell, additive);
      }
      onSelect(matchedObjectId, additive);
    },
    [
      interactive,
      grid,
      targetId,
      gridToStageX,
      gridToStageY,
      tableGroup.id,
      onCellSelect,
      onSelect,
    ],
  );

  if (!grid) return null;

  return (
    <Group
      ref={refCallback}
      id={targetId}
      name={`node-unified-table-${tableGroup.id}`}
      x={originX}
      y={originY}
      width={widthPx}
      height={heightPx}
      draggable={canDrag}
      listening={interactive}
      onMouseDown={(e) => handlePointerSelect(e, isUnifiedAdditivePointerEvent(e))}
      onTap={(e) => handlePointerSelect(e, false)}
      onDragStart={(e) => {
        if (!canDrag) return;
        onDragStart(targetId, e.target);
      }}
      onDragMove={(e) => {
        if (!canDrag) return;
        onDragMove(targetId, e.target);
      }}
      onDragEnd={(e) => {
        if (!canDrag) return;
        onDragEnd(targetId, e.target);
      }}
    >
      <Shape width={widthPx} height={heightPx} sceneFunc={sceneFunc} hitFunc={hitFunc} />
    </Group>
  );
}
