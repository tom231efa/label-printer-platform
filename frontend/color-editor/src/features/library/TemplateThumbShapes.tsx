import type { ReactNode } from "react";
import {
  getModeCapabilities,
  type UnifiedColorMode,
  type UnifiedLineObject,
  type UnifiedShapeObject,
} from "../../model/index.ts";
import { editorShapes } from "../../shared-mono/index.ts";
import {
  buildArcSvgPath,
  buildRoundedRectSvgPath,
  buildThumbBoxTransform,
  fmtSvg,
  resolveSvgDashStyle,
  resolveThumbColor,
  resolveThumbOpacity,
} from "./TemplateThumbGeometry.ts";

export interface ThumbShapeLineContext {
  readonly colorMode: UnifiedColorMode;
  readonly uidPrefix: string;
}

function renderLineCap(
  cap: ReturnType<typeof editorShapes.endpointGeometry>,
  offsetX: number,
  offsetY: number,
  color: string,
  strokeMm: number,
  key: string,
): ReactNode {
  if (!cap || cap.kind === "none") return null;
  if (
    cap.kind === "circle" &&
    cap.cx !== undefined &&
    cap.cy !== undefined &&
    cap.r !== undefined
  ) {
    return <circle key={key} cx={offsetX + cap.cx} cy={offsetY + cap.cy} r={cap.r} fill={color} />;
  }
  if (cap.kind === "arrow_open" && cap.points && cap.points.length >= 3) {
    const [p0, p1, p2] = cap.points;
    if (!p0 || !p1 || !p2) return null;
    return (
      <path
        key={key}
        d={`M${fmtSvg(offsetX + p1.x)} ${fmtSvg(offsetY + p1.y)}L${fmtSvg(offsetX + p0.x)} ${fmtSvg(offsetY + p0.y)}L${fmtSvg(offsetX + p2.x)} ${fmtSvg(offsetY + p2.y)}`}
        fill="none"
        stroke={color}
        strokeWidth={strokeMm}
      />
    );
  }
  if (cap.points && cap.points.length >= 3) {
    const pts = cap.points
      .map((p) => `${fmtSvg(offsetX + p.x)},${fmtSvg(offsetY + p.y)}`)
      .join(" ");
    return <polygon key={key} points={pts} fill={color} />;
  }
  return null;
}

/** Renders a `line` object with dash styles, double lines, and endpoint markers. */
export function renderLineThumb(obj: UnifiedLineObject, ctx: ThumbShapeLineContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.2, obj.height_mm);
  const cy = y + h / 2;
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const stroke = resolveThumbColor(obj.stroke_color, ctx.colorMode);
  const strokeW = Math.max(0.25, obj.stroke_width_mm);
  const dash = resolveSvgDashStyle(obj.line_style, obj.dash, strokeW);

  const capLen = Math.max(strokeW * 2, obj.cap_length_mm || 2);
  const startCap = editorShapes.endpointGeometry(
    obj.start_cap,
    0,
    h / 2,
    -1,
    0,
    obj.cap_angle,
    capLen,
  );
  const endCap = editorShapes.endpointGeometry(obj.end_cap, w, h / 2, 1, 0, obj.cap_angle, capLen);
  const x1 = x + Math.min(w / 2, startCap.trimPx);
  const x2 = x + Math.max(w / 2, w - endCap.trimPx);

  return (
    <g
      key={obj.id}
      data-thumb-obj="line"
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
    >
      {dash.isDouble ? (
        <>
          <line
            x1={x1}
            y1={cy - Math.max(0.2, strokeW * 0.65)}
            x2={x2}
            y2={cy - Math.max(0.2, strokeW * 0.65)}
            stroke={stroke}
            strokeWidth={Math.max(0.18, strokeW * 0.42)}
          />
          <line
            x1={x1}
            y1={cy + Math.max(0.2, strokeW * 0.65)}
            x2={x2}
            y2={cy + Math.max(0.2, strokeW * 0.65)}
            stroke={stroke}
            strokeWidth={Math.max(0.18, strokeW * 0.42)}
          />
        </>
      ) : (
        <line
          x1={x1}
          y1={cy}
          x2={x2}
          y2={cy}
          stroke={stroke}
          strokeWidth={strokeW}
          strokeDasharray={dash.dashArray}
        />
      )}
      {renderLineCap(startCap, x, y, stroke, strokeW, "cap-s")}
      {renderLineCap(endCap, x, y, stroke, strokeW, "cap-e")}
    </g>
  );
}

function renderShapePatternDef(
  patternId: string,
  fillPattern: UnifiedShapeObject["fill_pattern"],
  fg: string,
  bg: string,
  spacingMm: number,
): ReactNode {
  const s = Math.max(0.6, Math.min(8, spacingMm));
  const sw = Math.max(0.15, s / 6);
  const hasBg = bg !== "none" && bg !== "transparent";
  return (
    <pattern id={patternId} patternUnits="userSpaceOnUse" width={s} height={s}>
      {hasBg && <rect x={0} y={0} width={s} height={s} fill={bg} />}
      {(fillPattern === "horizontal" || fillPattern === "cross") && (
        <line x1={0} y1={sw / 2} x2={s} y2={sw / 2} stroke={fg} strokeWidth={sw} />
      )}
      {(fillPattern === "vertical" || fillPattern === "cross") && (
        <line x1={sw / 2} y1={0} x2={sw / 2} y2={s} stroke={fg} strokeWidth={sw} />
      )}
      {(fillPattern === "diag_right" || fillPattern === "diag_cross") && (
        <line x1={0} y1={s} x2={s} y2={0} stroke={fg} strokeWidth={sw} />
      )}
      {(fillPattern === "diag_left" || fillPattern === "diag_cross") && (
        <line x1={0} y1={0} x2={s} y2={s} stroke={fg} strokeWidth={sw} />
      )}
      {fillPattern === "dots_light" && (
        <>
          <circle cx={s * 0.25} cy={s * 0.25} r={Math.max(0.15, s * 0.14)} fill={fg} />
          <circle cx={s * 0.75} cy={s * 0.75} r={Math.max(0.15, s * 0.14)} fill={fg} />
        </>
      )}
      {fillPattern === "dots_dense" && (
        <>
          <rect x={0} y={0} width={s / 2} height={s / 2} fill={fg} />
          <rect x={s / 2} y={s / 2} width={s / 2} height={s / 2} fill={fg} />
        </>
      )}
    </pattern>
  );
}

/** Renders `rect`, `ellipse`, `polygon` (regular & star), and `arc` shapes with fill patterns and stroke styles. */
export function renderShapeThumb(obj: UnifiedShapeObject, ctx: ThumbShapeLineContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.2, obj.width_mm);
  const h = Math.max(0.2, obj.height_mm);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const caps = getModeCapabilities(ctx.colorMode);

  const rawFill = resolveThumbColor(obj.fill_color, ctx.colorMode, {
    allowNone: true,
    allowWhite: true,
  });
  const rawStroke = resolveThumbColor(obj.stroke_color, ctx.colorMode, {
    allowNone: true,
    allowWhite: true,
  });
  const hasStroke = obj.stroke_width_mm > 0 && rawStroke !== "none";
  const stroke = hasStroke ? rawStroke : "none";
  const strokeW = hasStroke ? obj.stroke_width_mm : 0;
  const dash = resolveSvgDashStyle(obj.line_style, obj.dash, strokeW || 0.3);

  let effectiveFillPattern = obj.fill_pattern;
  if (obj.shape_kind === "arc" && obj.arc_kind === "open") {
    effectiveFillPattern = "none";
  } else if (!caps.supportsFillPattern) {
    effectiveFillPattern = rawFill !== "none" ? "solid" : "none";
  } else if (effectiveFillPattern === "solid" && rawFill === "none") {
    effectiveFillPattern = "none";
  }

  const usePattern = effectiveFillPattern !== "none" && effectiveFillPattern !== "solid";
  const patternId = usePattern ? `${ctx.uidPrefix}-spat-${obj.id}` : undefined;
  const fillAttr =
    effectiveFillPattern === "none" ? "none" : patternId ? `url(#${patternId})` : rawFill;

  const patternFg = resolveThumbColor(obj.pattern_color, ctx.colorMode);
  const rawPatBg = obj.pattern_bg ?? "#FFFFFF";
  const patternBg =
    rawPatBg === "none" || rawPatBg === "transparent"
      ? rawPatBg
      : resolveThumbColor(rawPatBg, ctx.colorMode, { allowWhite: true });

  const renderShapeGeometry = (
    inset: number,
    fillVal: string,
    strokeVal: string,
    sw: number,
    key: string,
  ) => {
    const safeInset = Math.min(inset, Math.min(w, h) / 2 - 0.05);
    const iw = Math.max(0.1, w - safeInset * 2);
    const ih = Math.max(0.1, h - safeInset * 2);
    if (obj.shape_kind === "ellipse") {
      return (
        <ellipse
          key={key}
          cx={x + w / 2}
          cy={y + h / 2}
          rx={iw / 2}
          ry={ih / 2}
          fill={fillVal}
          stroke={strokeVal}
          strokeWidth={sw}
          strokeDasharray={dash.dashArray}
        />
      );
    }
    if (obj.shape_kind === "polygon") {
      const verts = editorShapes.polygonVertices(
        x + w / 2,
        y + h / 2,
        iw / 2,
        ih / 2,
        obj.sides,
        obj.star,
        obj.star_ratio,
      );
      const pts = verts.map((v) => `${fmtSvg(v.x)},${fmtSvg(v.y)}`).join(" ");
      return (
        <polygon
          key={key}
          points={pts}
          fill={fillVal}
          stroke={strokeVal}
          strokeWidth={sw}
          strokeLinejoin="round"
          strokeDasharray={dash.dashArray}
        />
      );
    }
    if (obj.shape_kind === "arc") {
      const d = buildArcSvgPath(
        x,
        y,
        w,
        h,
        safeInset,
        obj.arc_kind,
        obj.start_angle,
        obj.end_angle,
      );
      return (
        <path
          key={key}
          d={d}
          fill={fillVal}
          stroke={strokeVal}
          strokeWidth={sw}
          strokeDasharray={dash.dashArray}
        />
      );
    }
    const rx = obj.radius_mm || 0;
    const ry = obj.radius_y_mm !== undefined ? obj.radius_y_mm : rx;
    if (Math.abs(rx - ry) > 1e-4) {
      return (
        <path
          key={key}
          d={buildRoundedRectSvgPath(x + safeInset, y + safeInset, iw, ih, rx, ry)}
          fill={fillVal}
          stroke={strokeVal}
          strokeWidth={sw}
          strokeDasharray={dash.dashArray}
        />
      );
    }
    return (
      <rect
        key={key}
        x={x + safeInset}
        y={y + safeInset}
        width={iw}
        height={ih}
        rx={rx}
        fill={fillVal}
        stroke={strokeVal}
        strokeWidth={sw}
        strokeDasharray={dash.dashArray}
      />
    );
  };

  const baseInset = hasStroke ? (dash.isDouble ? strokeW * 1.15 : strokeW / 2) : 0;
  const subStroke = Math.max(0.15, strokeW * 0.42);

  return (
    <g
      key={obj.id}
      data-thumb-obj="shape"
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
    >
      {patternId && (
        <defs>
          {renderShapePatternDef(
            patternId,
            effectiveFillPattern,
            patternFg,
            patternBg,
            obj.pattern_spacing_mm ?? 1.2,
          )}
        </defs>
      )}
      {hasStroke && dash.isDouble ? (
        <>
          {fillAttr !== "none" && renderShapeGeometry(baseInset, fillAttr, "none", 0, "fill")}
          {renderShapeGeometry(subStroke / 2, "none", stroke, subStroke, "outer")}
          {renderShapeGeometry(
            Math.min(Math.min(w, h) / 2 - 0.1, subStroke * 2.5),
            "none",
            stroke,
            subStroke,
            "inner",
          )}
        </>
      ) : (
        renderShapeGeometry(baseInset, fillAttr, stroke, strokeW, "main")
      )}
    </g>
  );
}
