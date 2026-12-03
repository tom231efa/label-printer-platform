import type { ReactNode } from "react";
import {
  computeSymbolBoxFit,
  getUnifiedSticker,
  resolveUnifiedSymbolGraphic,
  type SymbolLibraryLike,
} from "../../assets/unified-catalog.ts";
import {
  getModeCapabilities,
  isSquareTwoDimensionalSymbology,
  isTwoDimensionalSymbology,
  MONO_BLACK,
  type SequenceSpec,
  type UnifiedBarcodeObject,
  type UnifiedColorMode,
  type UnifiedFrameObject,
  type UnifiedImageObject,
  type UnifiedObject,
  type UnifiedStickerObject,
  type UnifiedSymbolObject,
} from "../../model/index.ts";
import {
  buildObjectFrameThumbPaths,
  buildThumbBoxTransform,
  buildTrimShapeSvgPath,
  fmtSvg,
  resolveThumbColor,
  resolveThumbOpacity,
  resolveThumbStickerPalette,
} from "./TemplateThumbGeometry.ts";
import { renderLineThumb, renderShapeThumb } from "./TemplateThumbShapes.tsx";
import { renderTextOrDateTimeThumb } from "./TemplateThumbText.tsx";

export interface ThumbObjectRenderContext {
  readonly colorMode: UnifiedColorMode;
  readonly symbolLibrary: SymbolLibraryLike | null;
  readonly symbolLoading: boolean;
  readonly sequence: SequenceSpec | null | undefined;
  readonly now: Date;
  readonly uidPrefix: string;
}

const ONED_BAR_PATTERN = [1.4, 0.8, 2.2, 0.7, 1.1, 1.8, 0.7, 1.2, 2.0, 0.8, 1.5, 0.9, 1.3] as const;

function renderPlaceholderBox(
  kind: "symbol" | "frame" | "sticker" | "image",
  obj: UnifiedObject,
  transform: string | undefined,
  opacity: number,
  extra?: { readonly symbolStatus?: "loading" | "missing" },
): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const sw = Math.max(0.2, Math.min(w, h) * 0.04);
  if (kind === "image") {
    const pad = Math.min(w, h) * 0.16;
    const iw = Math.max(0.4, w - pad * 2);
    const ih = Math.max(0.4, h - pad * 2);
    return (
      <g
        key={obj.id}
        data-thumb-placeholder="image"
        data-object-id={obj.id}
        transform={transform}
        opacity={opacity}
      >
        <rect
          x={x}
          y={y}
          width={w}
          height={h}
          rx={0.4}
          fill="#EEF2F6"
          stroke="#C2CBD6"
          strokeWidth={sw}
        />
        <circle
          cx={x + pad + iw * 0.28}
          cy={y + pad + ih * 0.28}
          r={Math.min(iw, ih) * 0.13}
          fill="#B5C2D1"
        />
        <path
          d={`M${fmtSvg(x + pad)} ${fmtSvg(y + h - pad)}L${fmtSvg(x + pad + iw * 0.35)} ${fmtSvg(y + pad + ih * 0.48)}L${fmtSvg(x + pad + iw * 0.62)} ${fmtSvg(y + pad + ih * 0.72)}L${fmtSvg(x + pad + iw * 0.78)} ${fmtSvg(y + pad + ih * 0.56)}L${fmtSvg(x + w - pad)} ${fmtSvg(y + h - pad)}Z`}
          fill="#C5D0DC"
        />
      </g>
    );
  }
  return (
    <rect
      key={obj.id}
      data-thumb-placeholder={kind}
      data-object-id={obj.id}
      data-thumb-symbol-status={extra?.symbolStatus}
      x={x}
      y={y}
      width={w}
      height={h}
      rx={0.5}
      fill="#F4F6F9"
      stroke="#9AA5B4"
      strokeWidth={sw}
      strokeDasharray={`${fmtSvg(sw * 2.4)} ${fmtSvg(sw * 1.6)}`}
      transform={transform}
      opacity={opacity}
    />
  );
}

function renderSymbolThumb(obj: UnifiedSymbolObject, ctx: ThumbObjectRenderContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const graphic = resolveUnifiedSymbolGraphic(obj, ctx.colorMode, ctx.symbolLibrary);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);

  if (!graphic) {
    return renderPlaceholderBox(
      "symbol",
      obj,
      transform,
      resolveThumbOpacity(obj.opacity, ctx.colorMode),
      { symbolStatus: ctx.symbolLoading ? "loading" : "missing" },
    );
  }

  const fit = computeSymbolBoxFit(w, h);
  const masks: ReactNode[] = [];
  const layerNodes = graphic.paintLayers.map((layer, idx) => {
    const paths = layer.inkPaths.map((d, pIdx) => (
      <path key={`p-${String(idx)}-${String(pIdx)}`} d={d} />
    ));
    if (layer.cutPaths.length === 0) {
      return (
        <g key={`l-${String(idx)}`} fill={graphic.color}>
          {paths}
        </g>
      );
    }
    const maskId = `${ctx.uidPrefix}-sm-${obj.id}-${String(idx)}`;
    masks.push(
      <mask
        key={maskId}
        id={maskId}
        maskUnits="userSpaceOnUse"
        x={0}
        y={0}
        width={graphic.grid}
        height={graphic.grid}
      >
        <rect x={0} y={0} width={graphic.grid} height={graphic.grid} fill="#FFFFFF" />
        {layer.cutPaths.map((d, cIdx) => (
          <path key={`c-${String(cIdx)}`} d={d} fill="#000000" />
        ))}
      </mask>,
    );
    return (
      <g key={`l-${String(idx)}`} fill={graphic.color} mask={`url(#${maskId})`}>
        {paths}
      </g>
    );
  });

  return (
    <g
      key={obj.id}
      data-thumb-obj="symbol"
      data-object-id={obj.id}
      data-thumb-symbol-status="ready"
      transform={transform}
      opacity={graphic.opacity}
    >
      {masks.length > 0 && <defs>{masks}</defs>}
      <g
        transform={`translate(${fmtSvg(x + fit.offsetX)} ${fmtSvg(y + fit.offsetY)}) scale(${fmtSvg(fit.scale)})`}
      >
        {layerNodes}
      </g>
    </g>
  );
}

function renderFrameThumb(obj: UnifiedFrameObject, ctx: ThumbObjectRenderContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const built = buildObjectFrameThumbPaths(obj, w, h);
  if (!built) {
    return renderPlaceholderBox("frame", obj, transform, opacity);
  }
  const color =
    ctx.colorMode === "monochrome"
      ? MONO_BLACK
      : resolveThumbColor(obj.color, ctx.colorMode, { allowWhite: true });

  return (
    <g
      key={obj.id}
      data-thumb-obj="frame"
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
    >
      <g
        transform={`translate(${fmtSvg(x)} ${fmtSvg(y)}) scale(${fmtSvg(built.invScale)})`}
        fill={color}
      >
        {built.paths.map((d, idx) => (
          <path key={`fp-${String(idx)}`} d={d} />
        ))}
      </g>
    </g>
  );
}

function renderStickerThumb(obj: UnifiedStickerObject, ctx: ThumbObjectRenderContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const def = getUnifiedSticker(obj.sticker_id);
  if (!def || def.box.width <= 0 || def.box.height <= 0) {
    return renderPlaceholderBox("sticker", obj, transform, opacity);
  }

  const palette = resolveThumbStickerPalette(def, ctx.colorMode, obj.palette_overrides);
  const sx = w / def.box.width;
  const sy = h / def.box.height;

  return (
    <g
      key={obj.id}
      data-thumb-obj="sticker"
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
    >
      <g transform={`translate(${fmtSvg(x)} ${fmtSvg(y)}) scale(${fmtSvg(sx)} ${fmtSvg(sy)})`}>
        {def.paths.map((p, idx) => (
          <path
            key={`${obj.id}-p-${String(idx)}`}
            d={p.d}
            fill={
              p.fill
                ? "color" in p.fill
                  ? p.fill.color
                  : (palette[p.fill.slot] ?? MONO_BLACK)
                : "none"
            }
            fillRule={p.fillRule}
            stroke={
              p.stroke
                ? "color" in p.stroke
                  ? p.stroke.color
                  : (palette[p.stroke.slot] ?? MONO_BLACK)
                : "none"
            }
            strokeWidth={p.stroke ? (p.strokeWidth ?? 1) : undefined}
            strokeLinecap="butt"
            strokeLinejoin="miter"
            opacity={p.opacity}
          />
        ))}
      </g>
    </g>
  );
}

function renderImageThumb(obj: UnifiedImageObject, ctx: ThumbObjectRenderContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, obj.flip_x, obj.flip_y);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const inlineSource = obj.inline_source || obj.inline_original || null;

  if (!inlineSource) {
    return renderPlaceholderBox("image", obj, transform, opacity);
  }

  const preserveAspectRatio =
    obj.fit === "cover" ? "xMidYMid slice" : obj.fit === "stretch" ? "none" : "xMidYMid meet";
  const crop = obj.crop_rect;
  const hasCrop = crop.x > 0.001 || crop.y > 0.001 || crop.w < 0.999 || crop.h < 0.999;
  const needsClip = obj.trim_shape !== "rectangle" || hasCrop || obj.fit === "cover";
  const clipId = needsClip ? `${ctx.uidPrefix}-iclip-${obj.id}` : undefined;
  const safeCropW = Math.max(0.01, crop.w);
  const safeCropH = Math.max(0.01, crop.h);
  const imgX = hasCrop ? x - (crop.x / safeCropW) * w : x;
  const imgY = hasCrop ? y - (crop.y / safeCropH) * h : y;
  const imgW = hasCrop ? w / safeCropW : w;
  const imgH = hasCrop ? h / safeCropH : h;

  return (
    <g
      key={obj.id}
      data-thumb-obj="image"
      data-object-id={obj.id}
      transform={transform}
      opacity={opacity}
      clipPath={clipId ? `url(#${clipId})` : undefined}
    >
      {clipId && (
        <defs>
          <clipPath id={clipId}>
            <path d={buildTrimShapeSvgPath(obj.trim_shape, x, y, w, h)} />
          </clipPath>
        </defs>
      )}
      <image
        href={inlineSource}
        x={imgX}
        y={imgY}
        width={imgW}
        height={imgH}
        preserveAspectRatio={preserveAspectRatio}
      />
    </g>
  );
}

function renderBarcodeThumb(obj: UnifiedBarcodeObject, ctx: ThumbObjectRenderContext): ReactNode {
  const x = obj.x_mm;
  const y = obj.y_mm;
  const w = Math.max(0.5, obj.width_mm);
  const h = Math.max(0.5, obj.height_mm);
  const transform = buildThumbBoxTransform(x, y, w, h, obj.rotation_deg, false, false);
  const opacity = resolveThumbOpacity(obj.opacity, ctx.colorMode);
  const color = getModeCapabilities(ctx.colorMode).barcodeColorLocked
    ? MONO_BLACK
    : resolveThumbColor(obj.color, ctx.colorMode);

  const is2d = isTwoDimensionalSymbology(obj.symbology);
  const isSquare2d = is2d && isSquareTwoDimensionalSymbology(obj.symbology, obj.options?.dm_shape);

  if (isSquare2d) {
    const s = Math.min(w, h);
    const ox = x + (w - s) / 2;
    const oy = y + (h - s) / 2;
    const f = s * 0.3;
    const inner = f * 0.36;
    const ring = f * 0.16;
    const finder = (fx: number, fy: number, key: string) => (
      <g key={key}>
        <rect x={fx} y={fy} width={f} height={f} fill="none" stroke={color} strokeWidth={ring} />
        <rect x={fx + (f - inner) / 2} y={fy + (f - inner) / 2} width={inner} height={inner} />
      </g>
    );
    return (
      <g
        key={obj.id}
        data-thumb-obj="barcode"
        data-object-id={obj.id}
        data-thumb-barcode-dim="2d"
        transform={transform}
        opacity={opacity}
        fill={color}
      >
        {finder(ox + ring / 2, oy + ring / 2, "tl")}
        {finder(ox + s - f - ring / 2, oy + ring / 2, "tr")}
        {finder(ox + ring / 2, oy + s - f - ring / 2, "bl")}
        <rect x={ox + s * 0.42} y={oy + s * 0.42} width={s * 0.14} height={s * 0.14} />
        <rect x={ox + s * 0.62} y={oy + s * 0.42} width={s * 0.14} height={s * 0.14} />
        <rect x={ox + s * 0.42} y={oy + s * 0.62} width={s * 0.14} height={s * 0.14} />
        <rect x={ox + s * 0.72} y={oy + s * 0.68} width={s * 0.22} height={s * 0.22} />
      </g>
    );
  }

  if (is2d) {
    const rows = 4;
    const cols = 10;
    const rowH = h / rows;
    const colW = w / cols;
    const cells: ReactNode[] = [];
    for (let r = 0; r < rows; r += 1) {
      for (let c = 0; c < cols; c += 1) {
        if (c === 0 || c === cols - 1 || (r + c * 3) % 2 === 0) {
          cells.push(
            <rect
              key={`r${String(r)}c${String(c)}`}
              x={x + c * colW}
              y={y + r * rowH + rowH * 0.12}
              width={colW * 0.78}
              height={rowH * 0.76}
            />,
          );
        }
      }
    }
    return (
      <g
        key={obj.id}
        data-thumb-obj="barcode"
        data-object-id={obj.id}
        data-thumb-barcode-dim="2d"
        transform={transform}
        opacity={opacity}
        fill={color}
      >
        {cells}
      </g>
    );
  }

  const barH = obj.include_text ? h * 0.78 : h;
  const totalWeight = ONED_BAR_PATTERN.reduce((acc, v) => acc + v, 0);
  const gapWeight = (ONED_BAR_PATTERN.length - 1) * 0.9;
  const unit = w / (totalWeight + gapWeight);
  let cursor = x;
  const bars = ONED_BAR_PATTERN.map((weight, idx) => {
    const bw = weight * unit;
    const bx = cursor;
    cursor += bw + 0.9 * unit;
    return <rect key={`b-${String(idx)}`} x={bx} y={y} width={bw} height={barH} />;
  });

  return (
    <g
      key={obj.id}
      data-thumb-obj="barcode"
      data-object-id={obj.id}
      data-thumb-barcode-dim="1d"
      transform={transform}
      opacity={opacity}
      fill={color}
    >
      {bars}
      {obj.include_text && (
        <rect
          x={x + w * 0.16}
          y={y + barH + h * 0.08}
          width={w * 0.68}
          height={Math.max(0.3, h * 0.12)}
          rx={0.2}
          fillOpacity={0.65}
        />
      )}
    </g>
  );
}

/** Dispatches a single visible `UnifiedObject` to its dedicated SVG thumbnail renderer. */
export function renderObjectThumb(obj: UnifiedObject, ctx: ThumbObjectRenderContext): ReactNode {
  switch (obj.type) {
    case "text":
    case "datetime":
      return renderTextOrDateTimeThumb(obj, {
        colorMode: ctx.colorMode,
        sequence: ctx.sequence,
        now: ctx.now,
        uidPrefix: ctx.uidPrefix,
      });
    case "shape":
      return renderShapeThumb(obj, { colorMode: ctx.colorMode, uidPrefix: ctx.uidPrefix });
    case "line":
      return renderLineThumb(obj, { colorMode: ctx.colorMode, uidPrefix: ctx.uidPrefix });
    case "barcode":
      return renderBarcodeThumb(obj, ctx);
    case "sticker":
      return renderStickerThumb(obj, ctx);
    case "frame":
      return renderFrameThumb(obj, ctx);
    case "image":
      return renderImageThumb(obj, ctx);
    case "symbol":
      return renderSymbolThumb(obj, ctx);
  }
}
