import type { PaintRef, VectorPath } from "../assets/types.ts";

export interface VectorPreviewProps {
  readonly viewBoxWidth: number;
  readonly viewBoxHeight: number;
  readonly paths: readonly VectorPath[];
  readonly palette: Readonly<Record<string, string>>;
  readonly className?: string;
  readonly width?: number | string;
  readonly height?: number | string;
}

function resolvePaint(
  paint: PaintRef | null,
  palette: Readonly<Record<string, string>>,
): string | undefined {
  if (paint === null) return "none";
  if ("color" in paint) return paint.color;
  return palette[paint.slot] ?? "#000000";
}

/**
 * Pure stateless SVG thumbnail renderer for vector assets (stickers, pattern tiles, frames).
 * Uses butt caps and miter joins to match the asset contract in src/assets/types.ts.
 */
export function VectorPreview({
  viewBoxWidth,
  viewBoxHeight,
  paths,
  palette,
  className,
  width,
  height,
}: VectorPreviewProps) {
  return (
    <svg
      className={className}
      width={width}
      height={height}
      viewBox={`0 0 ${String(viewBoxWidth)} ${String(viewBoxHeight)}`}
      aria-hidden="true"
      focusable="false"
    >
      {paths.map((item, idx) => (
        <path
          key={`${String(idx)}-${item.d.slice(0, 16)}`}
          d={item.d}
          fill={resolvePaint(item.fill, palette)}
          fillRule={item.fillRule}
          stroke={resolvePaint(item.stroke, palette)}
          strokeWidth={item.stroke !== null ? (item.strokeWidth ?? 1) : undefined}
          strokeLinecap="butt"
          strokeLinejoin="miter"
          opacity={item.opacity}
        />
      ))}
    </svg>
  );
}
