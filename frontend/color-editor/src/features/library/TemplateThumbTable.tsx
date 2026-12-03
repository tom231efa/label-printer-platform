import type { ReactNode } from "react";
import {
  isEffectivelyVisible,
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedShapeObject,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  editorShapes,
  editorTableGrid,
  type MonoObject,
  type MonoTableGroup,
  type TableGridPixelGeometry,
} from "../../shared-mono/index.ts";
import { resolveThumbColor } from "./TemplateThumbGeometry.ts";

/** 254 DPI gives exactly 10 px per mm so grid coordinates divide cleanly back to mm. */
const THUMB_TABLE_DPI = 254;
const PX_PER_MM = 10;

export interface ThumbTablePlan {
  readonly grids: ReadonlyMap<string, TableGridPixelGeometry>;
  readonly leaderObjectToTableId: ReadonlyMap<string, string>;
  readonly tableSpecById: ReadonlyMap<string, UnifiedTableGroup>;
  readonly handledTableIds: ReadonlySet<string>;
}

function projectTableGroupToMono(t: UnifiedTableGroup): MonoTableGroup {
  const fallbackStyle = (t.line_style === "double" ? "solid" : t.line_style) as NonNullable<
    MonoTableGroup["line_style"]
  >;
  const fallbackSpec = { style: fallbackStyle, width_mm: t.line_width_mm };
  return {
    id: t.id,
    rows: t.rows,
    columns: t.columns,
    x_mm: t.x_mm,
    y_mm: t.y_mm,
    width_mm: t.width_mm,
    height_mm: t.height_mm,
    font_size_mm: t.font_size_mm,
    line_width_mm: t.line_width_mm,
    line_style: fallbackStyle,
    padding_mm: t.padding_mm,
    ...(t.borders
      ? {
          borders: {
            outer: t.borders.outer
              ? { style: t.borders.outer.style, width_mm: t.borders.outer.width_mm }
              : fallbackSpec,
            inner_h: t.borders.inner_h
              ? { style: t.borders.inner_h.style, width_mm: t.borders.inner_h.width_mm }
              : fallbackSpec,
            inner_v: t.borders.inner_v
              ? { style: t.borders.inner_v.style, width_mm: t.borders.inner_v.width_mm }
              : fallbackSpec,
          },
        }
      : {}),
    cells: t.cells.map((c) => ({
      row: c.row,
      col: c.col,
      rowspan: c.rowspan,
      colspan: c.colspan,
      text: c.text,
      kind: c.kind,
    })),
  };
}

function projectCellRectToMono(
  obj: UnifiedShapeObject,
  colorMode: UnifiedColorMode,
  lineOverride: string | null,
): MonoObject {
  const fill = resolveThumbColor(obj.fill_color, colorMode, { allowNone: true });
  const stroke =
    lineOverride ?? resolveThumbColor(obj.stroke_color, colorMode, { allowNone: true });
  return {
    id: obj.id,
    name: obj.name,
    type: "rect",
    x_mm: obj.x_mm,
    y_mm: obj.y_mm,
    width_mm: obj.width_mm,
    height_mm: obj.height_mm,
    rotation: obj.rotation_deg,
    mirror_x: obj.flip_x,
    mirror_y: obj.flip_y,
    hidden: false,
    locked: obj.locked,
    table_group: obj.table_group ?? undefined,
    radius_mm: obj.radius_mm,
    ...(obj.radius_y_mm !== undefined ? { radius_y_mm: obj.radius_y_mm } : {}),
    fill,
    fill_pattern: obj.fill_pattern,
    pattern_color: resolveThumbColor(obj.pattern_color, colorMode),
    pattern_bg: obj.pattern_bg ?? "#FFFFFF",
    stroke: stroke === "none" ? MONO_BLACK : stroke,
    stroke_mm: obj.stroke_width_mm,
    line_style: obj.line_style,
  };
}

function resolveRegionColor(
  spec: UnifiedTableGroup | undefined,
  region: "outer" | "inner_h" | "inner_v",
  fallbackColor: string,
  colorMode: UnifiedColorMode,
): string {
  const raw = spec?.borders?.[region]?.color ?? spec?.line_color ?? fallbackColor;
  return resolveThumbColor(raw, colorMode, { allowWhite: colorMode !== "monochrome" });
}

/**
 * Computes unified whole-table grid geometry for every eligible `table_group` in `doc`
 * using the same `editorTableGrid.tableGridPixelGeometry` engine used by `UnifiedTableNode`.
 */
export function buildThumbTablePlan(doc: UnifiedDocument): ThumbTablePlan {
  const tableSpecById = new Map<string, UnifiedTableGroup>(doc.table_groups.map((t) => [t.id, t]));
  const cellsByTable = new Map<string, UnifiedShapeObject[]>();
  for (const obj of doc.objects) {
    if (
      obj.type !== "shape" ||
      obj.shape_kind !== "rect" ||
      !obj.table_group ||
      !isEffectivelyVisible(doc, obj)
    ) {
      continue;
    }
    const list = cellsByTable.get(obj.table_group);
    if (list) list.push(obj);
    else cellsByTable.set(obj.table_group, [obj]);
  }

  const grids = new Map<string, TableGridPixelGeometry>();
  const leaderObjectToTableId = new Map<string, string>();
  const handledTableIds = new Set<string>();
  const monoTables = doc.table_groups.map(projectTableGroupToMono);

  for (const [tableId, cellRects] of cellsByTable) {
    const leader = cellRects[0];
    if (!leader) continue;
    const spec = tableSpecById.get(tableId);
    const lineOverride = spec?.line_color
      ? resolveThumbColor(spec.line_color, doc.color_mode, {
          allowWhite: doc.color_mode !== "monochrome",
        })
      : null;
    const monoCells = cellRects.map((rect) =>
      projectCellRectToMono(rect, doc.color_mode, lineOverride),
    );
    try {
      const grid = editorTableGrid.tableGridPixelGeometry(monoCells, tableId, {
        feedDpi: THUMB_TABLE_DPI,
        headDpi: THUMB_TABLE_DPI,
        tableGroups: monoTables,
      });
      if (grid) {
        grids.set(tableId, grid);
        leaderObjectToTableId.set(leader.id, tableId);
        handledTableIds.add(tableId);
      }
    } catch {
      // Fall back to per-cell rect rendering when geometry cannot be unified.
    }
  }

  return { grids, leaderObjectToTableId, tableSpecById, handledTableIds };
}

/** Renders a unified table grid (cell fills + regional outer/inner_h/inner_v bars) in mm SVG coordinates. */
export function renderThumbTableGrid(
  tableId: string,
  grid: TableGridPixelGeometry,
  spec: UnifiedTableGroup | undefined,
  colorMode: UnifiedColorMode,
): ReactNode {
  const outerColor = resolveRegionColor(spec, "outer", grid.strokeColor, colorMode);
  const innerHColor = resolveRegionColor(spec, "inner_h", grid.strokeColor, colorMode);
  const innerVColor = resolveRegionColor(spec, "inner_v", grid.strokeColor, colorMode);
  const colorFor = (region: "outer" | "inner_h" | "inner_v"): string =>
    region === "outer" ? outerColor : region === "inner_h" ? innerHColor : innerVColor;

  return (
    <g key={`tbl-grid-${tableId}`} data-thumb-obj="table" data-table-id={tableId}>
      {grid.cells.map((cell, idx) => {
        const fillMode = editorShapes.effectiveFillPattern(cell.object);
        if (fillMode === "none") return null;
        const fillColor =
          fillMode === "solid"
            ? cell.object.fill && cell.object.fill !== "none"
              ? String(cell.object.fill)
              : MONO_BLACK
            : String(cell.object.pattern_color || MONO_BLACK);
        return (
          <rect
            key={`tc-${String(idx)}`}
            x={cell.fillRect.x / PX_PER_MM}
            y={cell.fillRect.y / PX_PER_MM}
            width={cell.fillRect.w / PX_PER_MM}
            height={cell.fillRect.h / PX_PER_MM}
            fill={fillColor}
            fillOpacity={fillMode === "solid" ? 1 : 0.25}
          />
        );
      })}
      {grid.horizontalLines.map((line, lIdx) => {
        const color = colorFor(line.region);
        return line.bars.map((bar, bIdx) => (
          <rect
            key={`th-${String(lIdx)}-${String(bIdx)}`}
            x={bar.x / PX_PER_MM}
            y={bar.y / PX_PER_MM}
            width={bar.w / PX_PER_MM}
            height={bar.h / PX_PER_MM}
            fill={color}
          />
        ));
      })}
      {grid.verticalLines.map((line, lIdx) => {
        const color = colorFor(line.region);
        return line.bars.map((bar, bIdx) => (
          <rect
            key={`tv-${String(lIdx)}-${String(bIdx)}`}
            x={bar.x / PX_PER_MM}
            y={bar.y / PX_PER_MM}
            width={bar.w / PX_PER_MM}
            height={bar.h / PX_PER_MM}
            fill={color}
          />
        ));
      })}
    </g>
  );
}
