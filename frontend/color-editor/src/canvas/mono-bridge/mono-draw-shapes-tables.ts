import {
  MONO_BLACK,
  type UnifiedColorMode,
  type UnifiedLineObject,
  type UnifiedObject,
  type UnifiedShapeObject,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  editorShapes,
  editorTableGrid,
  type MonoObject,
  type TableGridPixelGeometry,
  type TableGroupBounds,
} from "../../shared-mono/index.ts";
import {
  projectUnifiedLineToMono,
  projectUnifiedObjectToMono,
  projectUnifiedShapeToMono,
  projectUnifiedTableGroupsToMono,
  resolveColorForRender,
  resolveEffectiveShapeStyle,
  resolveTableRegionColor,
} from "./mono-projection.ts";

function traceCustomShapePath(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedShapeObject,
  w: number,
  h: number,
  inset: number,
  scale: number,
): void {
  ctx.beginPath();
  if (obj.shape_kind === "rect") {
    const rx = Math.max(0, Math.min(obj.radius_mm * scale, Math.max(0.1, w - inset * 2) / 2));
    const rawRy = obj.radius_y_mm !== undefined ? obj.radius_y_mm * scale : obj.radius_mm * scale;
    const ry = Math.max(0, Math.min(rawRy, Math.max(0.1, h - inset * 2) / 2));
    const rw = Math.max(0.1, w - inset * 2);
    const rh = Math.max(0.1, h - inset * 2);
    if (rx <= 0 && ry <= 0) {
      ctx.rect(inset, inset, rw, rh);
    } else if (Math.abs(rx - ry) < 1e-4 && typeof ctx.roundRect === "function") {
      ctx.roundRect(inset, inset, rw, rh, rx);
    } else {
      ctx.moveTo(inset + rx, inset);
      ctx.lineTo(inset + rw - rx, inset);
      ctx.ellipse(inset + rw - rx, inset + ry, rx, ry, 0, -Math.PI / 2, 0);
      ctx.lineTo(inset + rw, inset + rh - ry);
      ctx.ellipse(inset + rw - rx, inset + rh - ry, rx, ry, 0, 0, Math.PI / 2);
      ctx.lineTo(inset + rx, inset + rh);
      ctx.ellipse(inset + rx, inset + rh - ry, rx, ry, 0, Math.PI / 2, Math.PI);
      ctx.lineTo(inset, inset + ry);
      ctx.ellipse(inset + rx, inset + ry, rx, ry, 0, Math.PI, Math.PI * 1.5);
      ctx.closePath();
    }
    return;
  }
  if (obj.shape_kind === "ellipse") {
    ctx.ellipse(
      w / 2,
      h / 2,
      Math.max(0.1, (w - inset * 2) / 2),
      Math.max(0.1, (h - inset * 2) / 2),
      0,
      0,
      Math.PI * 2,
    );
    return;
  }
  if (obj.shape_kind === "polygon") {
    const verts = editorShapes.polygonVertices(
      w / 2,
      h / 2,
      Math.max(0.1, (w - inset * 2) / 2),
      Math.max(0.1, (h - inset * 2) / 2),
      obj.sides,
      obj.star,
      obj.star_ratio,
    );
    verts.forEach((v, i) => {
      if (i === 0) ctx.moveTo(v.x, v.y);
      else ctx.lineTo(v.x, v.y);
    });
    ctx.closePath();
    return;
  }
  const g = editorShapes.arcGeometry(w, h, inset, obj.arc_kind, obj.start_angle, obj.end_angle);
  if (g.kind === "pie") ctx.moveTo(g.cx, g.cy);
  ctx.ellipse(g.cx, g.cy, g.rx, g.ry, 0, g.startRad, g.endRad, false);
  if (g.closed) ctx.closePath();
}

function drawCustomEndpointCap(
  ctx: CanvasRenderingContext2D,
  cap: ReturnType<typeof editorShapes.endpointGeometry>,
  color: string,
  strokePx: number,
): void {
  if (!cap || cap.kind === "none") return;
  ctx.save();
  ctx.setLineDash?.([]);
  ctx.fillStyle = color;
  ctx.strokeStyle = color;
  ctx.lineWidth = Math.max(1, strokePx);
  ctx.beginPath();
  if (
    cap.kind === "circle" &&
    cap.cx !== undefined &&
    cap.cy !== undefined &&
    cap.r !== undefined
  ) {
    ctx.arc(cap.cx, cap.cy, cap.r, 0, Math.PI * 2);
    ctx.fill();
  } else if (cap.kind === "arrow_open" && cap.points && cap.points.length >= 3) {
    const [p0, p1, p2] = cap.points;
    if (p0 && p1 && p2) {
      ctx.moveTo(p1.x, p1.y);
      ctx.lineTo(p0.x, p0.y);
      ctx.lineTo(p2.x, p2.y);
      ctx.stroke();
    }
  } else if (cap.points) {
    cap.points.forEach((p, i) => {
      if (i === 0) ctx.moveTo(p.x, p.y);
      else ctx.lineTo(p.x, p.y);
    });
    ctx.closePath();
    ctx.fill();
  }
  ctx.restore();
}

export interface UnifiedShapeLineDrawOptions {
  /**
   * Set true when the caller (e.g. `renderUnifiedMonoDocument`) already applied the monochrome
   * `(0, 0, width, height)` box clip, avoiding a second anti-aliased clip pass on fractional edges.
   */
  readonly alreadyClipped?: boolean;
}

/**
 * Draws a `shape` or `line` object onto `ctx`.
 * Delegates directly to `editorShapes.drawShape` for all standard monochrome/v1 shapes & lines;
 * supports stroke-less shapes and custom v2 dash arrays cleanly without losing monochrome parity.
 */
export function drawUnifiedShapeOrLineOnContext(
  ctx: CanvasRenderingContext2D,
  obj: UnifiedShapeObject | UnifiedLineObject,
  colorMode: UnifiedColorMode,
  width: number,
  height: number,
  scale: number,
  options: UnifiedShapeLineDrawOptions = {},
): void {
  const clipToBox =
    !options.alreadyClipped && typeof ctx.rect === "function" && typeof ctx.clip === "function";

  if (obj.type === "line") {
    const monoLine = projectUnifiedLineToMono(obj, colorMode);
    ctx.save();
    try {
      if (clipToBox) {
        ctx.beginPath();
        ctx.rect(0, 0, width, height);
        ctx.clip();
      }
      if (obj.dash.length === 0) {
        editorShapes.drawShape(ctx, monoLine, width, height, scale);
        return;
      }
      const stroke = Math.max(0.1, obj.stroke_width_mm * scale || 1);
      const strokeColor = String(monoLine.stroke || MONO_BLACK);
      const capLenPx = Math.max(stroke * 2, obj.cap_length_mm * scale);
      const startCap = editorShapes.endpointGeometry(
        obj.start_cap,
        0,
        height / 2,
        -1,
        0,
        obj.cap_angle,
        capLenPx,
      );
      const endCap = editorShapes.endpointGeometry(
        obj.end_cap,
        width,
        height / 2,
        1,
        0,
        obj.cap_angle,
        capLenPx,
      );
      const x1 = Math.min(width / 2, Math.max(stroke / 2, startCap.trimPx));
      const x2 = Math.max(width / 2, Math.min(width - stroke / 2, width - endCap.trimPx));
      ctx.save();
      ctx.strokeStyle = strokeColor;
      ctx.lineWidth = stroke;
      ctx.setLineDash?.(obj.dash.map((seg) => seg * scale));
      ctx.beginPath();
      ctx.moveTo(x1, height / 2);
      ctx.lineTo(x2, height / 2);
      ctx.stroke();
      ctx.restore();
      drawCustomEndpointCap(ctx, startCap, strokeColor, stroke);
      drawCustomEndpointCap(ctx, endCap, strokeColor, stroke);
    } finally {
      ctx.restore();
    }
    return;
  }

  const style = resolveEffectiveShapeStyle(obj, colorMode);
  const useLegacyStarStroke =
    obj.shape_kind === "polygon" && obj.star && Boolean(obj.legacy_star_stroke);

  if (useLegacyStarStroke) {
    const stroke = style.hasStroke ? obj.stroke_width_mm * scale : 0;
    ctx.save();
    traceCustomShapePath(ctx, obj, width, height, 0, scale);
    if (style.fillPattern === "solid" && style.fillColor !== "none") {
      ctx.fillStyle = style.fillColor;
      ctx.fill();
    } else if (style.fillPattern !== "none" && style.fillPattern !== "solid") {
      const spacingPx = Math.max(4, Number(obj.pattern_spacing_mm ?? 1.2) * scale);
      const pattern = editorShapes.makeCanvasFillPattern(
        ctx,
        style.fillPattern,
        style.patternColor,
        style.patternBg,
        spacingPx,
      );
      if (pattern) {
        ctx.fillStyle = pattern as CanvasPattern;
        ctx.fill();
      }
    }

    if (stroke > 0) {
      ctx.strokeStyle = style.strokeColor;
      ctx.lineWidth = stroke;
      ctx.lineJoin = "round";
      if (obj.dash.length > 0) {
        ctx.setLineDash?.(obj.dash.map((seg) => seg * scale));
      } else if (obj.line_style !== "solid") {
        const dashSpec = editorShapes.lineDashSegments(obj.line_style, stroke);
        if (dashSpec.segments.length > 0) {
          ctx.setLineDash?.(dashSpec.segments);
        }
      }
      ctx.stroke();
    }
    ctx.restore();
    return;
  }

  const monoShape = projectUnifiedShapeToMono(obj, colorMode);

  if (style.hasStroke && obj.dash.length === 0) {
    if (clipToBox) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, width, height);
      ctx.clip();
      try {
        editorShapes.drawShape(ctx, monoShape, width, height, scale);
      } finally {
        ctx.restore();
      }
      return;
    }
    editorShapes.drawShape(ctx, monoShape, width, height, scale);
    return;
  }

  const stroke = style.hasStroke ? Math.max(0.1, obj.stroke_width_mm * scale || 1) : 0;
  const inset = stroke / 2;
  ctx.save();
  if (clipToBox) {
    ctx.beginPath();
    ctx.rect(0, 0, width, height);
    ctx.clip();
  }
  traceCustomShapePath(ctx, obj, width, height, inset, scale);
  if (style.fillPattern === "solid" && style.fillColor !== "none") {
    ctx.fillStyle = style.fillColor;
    ctx.fill();
  } else if (style.fillPattern !== "none" && style.fillPattern !== "solid") {
    const spacingPx = Math.max(4, Number(obj.pattern_spacing_mm ?? 1.2) * scale);
    const pattern = editorShapes.makeCanvasFillPattern(
      ctx,
      style.fillPattern,
      style.patternColor,
      style.patternBg,
      spacingPx,
    );
    if (pattern) {
      ctx.fillStyle = pattern as CanvasPattern;
      ctx.fill();
    }
  }

  if (style.hasStroke) {
    ctx.strokeStyle = style.strokeColor;
    ctx.lineWidth = stroke;
    ctx.setLineDash?.(obj.dash.map((seg) => seg * scale));
    traceCustomShapePath(ctx, obj, width, height, inset, scale);
    ctx.stroke();
  }
  ctx.restore();
}

/**
 * Computes pixel-aligned table grid geometry using `shared-mono`'s `tableGridPixelGeometry`.
 */
export function computeUnifiedTableGrid(
  objects: readonly UnifiedObject[],
  tableGroups: readonly UnifiedTableGroup[],
  tableId: string,
  colorMode: UnifiedColorMode,
  options: { feedDpi: number; headDpi: number; hiddenIds?: ReadonlySet<string> },
): TableGridPixelGeometry | null {
  const tableSpec = tableGroups.find((t) => t.id === tableId) ?? null;
  const lineOverride = tableSpec?.line_color
    ? resolveColorForRender(tableSpec.line_color, colorMode, {
        allowWhite: colorMode !== "monochrome",
      })
    : null;
  const monoObjects: MonoObject[] = [];
  for (const obj of objects) {
    if (obj.type !== "shape" || obj.shape_kind !== "rect" || obj.table_group !== tableId) continue;
    const hidden = options.hiddenIds ? options.hiddenIds.has(obj.id) : !obj.visible;
    const projected = projectUnifiedObjectToMono(obj, colorMode, { hidden });
    if (!projected) continue;
    if (lineOverride) projected.stroke = lineOverride;
    monoObjects.push(projected);
  }
  if (monoObjects.length === 0) return null;
  const monoTables = projectUnifiedTableGroupsToMono(tableGroups);
  return editorTableGrid.tableGridPixelGeometry(monoObjects, tableId, {
    feedDpi: options.feedDpi,
    headDpi: options.headDpi,
    tableGroups: monoTables,
  });
}

/**
 * Draws a unified table grid onto `ctx`, delegating directly to `editorTableGrid.drawTableGrid`
 * whenever monochrome or uniform border colors apply, and honoring regional border colors in color/bicolor modes.
 */
export function drawUnifiedTableGridOnContext(
  ctx: CanvasRenderingContext2D,
  grid: TableGridPixelGeometry,
  tableGroup: UnifiedTableGroup | null | undefined,
  colorMode: UnifiedColorMode,
): boolean {
  const outerColor = resolveTableRegionColor(tableGroup, "outer", grid.strokeColor, colorMode);
  const innerHColor = resolveTableRegionColor(tableGroup, "inner_h", grid.strokeColor, colorMode);
  const innerVColor = resolveTableRegionColor(tableGroup, "inner_v", grid.strokeColor, colorMode);

  if (
    colorMode === "monochrome" ||
    (outerColor === grid.strokeColor &&
      innerHColor === grid.strokeColor &&
      innerVColor === grid.strokeColor)
  ) {
    return editorTableGrid.drawTableGrid(ctx, grid, {
      effectiveFill: editorShapes.effectiveFillPattern,
      makeFillPattern: editorShapes.makeCanvasFillPattern,
    });
  }

  for (const cell of grid.cells) {
    const o = cell.object;
    const fillMode = editorShapes.effectiveFillPattern(o);
    if (fillMode === "solid") {
      ctx.fillStyle = o.fill && o.fill !== "none" ? o.fill : MONO_BLACK;
      ctx.fillRect(cell.fillRect.x, cell.fillRect.y, cell.fillRect.w, cell.fillRect.h);
    } else if (fillMode !== "none") {
      const fg = o.pattern_color || MONO_BLACK;
      const bg = o.pattern_bg ?? "#ffffff";
      const spacingPx = Math.max(4, Number(o.pattern_spacing_mm ?? 1.2) * (grid.headDpi / 25.4));
      const pattern = editorShapes.makeCanvasFillPattern(ctx, fillMode, fg, bg, spacingPx);
      if (pattern) {
        ctx.fillStyle = pattern as CanvasPattern;
        ctx.fillRect(cell.fillRect.x, cell.fillRect.y, cell.fillRect.w, cell.fillRect.h);
      }
    }
  }

  const colorForRegion = (region: "outer" | "inner_h" | "inner_v"): string =>
    region === "outer" ? outerColor : region === "inner_h" ? innerHColor : innerVColor;

  for (const line of grid.horizontalLines) {
    ctx.fillStyle = colorForRegion(line.region);
    for (const bar of line.bars) ctx.fillRect(bar.x, bar.y, bar.w, bar.h);
  }
  for (const line of grid.verticalLines) {
    ctx.fillStyle = colorForRegion(line.region);
    for (const bar of line.bars) ctx.fillRect(bar.x, bar.y, bar.w, bar.h);
  }
  return true;
}

/** Fallback single table cell rect drawing via `editorShapes.drawTableCellRect`. */
export function drawUnifiedTableCellFallbackOnContext(
  ctx: CanvasRenderingContext2D,
  monoObj: MonoObject,
  bounds: TableGroupBounds,
  options: { feedDpi: number; headDpi: number },
): boolean {
  return editorShapes.drawTableCellRect(ctx, monoObj, bounds, options);
}
