import { memo, useId, useMemo } from "react";
import {
  buildColorTemplateV3,
  documentHasSymbols,
  getUnifiedFrame,
  getUnifiedPattern,
  isMonoFrameId,
  resolveUnifiedFrameDefaults,
  type SymbolLibraryLike,
  type UnifiedSymbolLoader,
  type UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import {
  isEffectivelyVisible,
  type LabelShapeProfileLike,
  MONO_BLACK,
  MONO_WHITE,
  resolveEffectiveLabelShape,
  resolvePageFrameBoxMm,
  type UnifiedDocument,
} from "../../model/index.ts";
import type {
  MonoBarcodeSpec,
  PrintCapabilities,
  PrintModeProfile,
} from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  resolveEffectiveDocumentLayout,
} from "../../store/unified-effective-layout.ts";
import { fmtSvg, resolveThumbColor } from "./TemplateThumbGeometry.ts";
import { renderObjectThumb } from "./TemplateThumbObjects.tsx";
import { renderMonoOutline } from "./TemplateThumbOutline.tsx";
import { buildThumbTablePlan, renderThumbTableGrid } from "./TemplateThumbTable.tsx";
import {
  type ThumbBarcodeMetricsLoader,
  useThumbBarcodeMetrics,
} from "./useThumbBarcodeMetrics.ts";
import { useThumbSymbolLibrary } from "./useThumbSymbolLibrary.ts";

const COLOR_DOC_CACHE = new Map<string, UnifiedDocument | null>();

function getCachedColorTemplateDoc(id: string): UnifiedDocument | null {
  if (COLOR_DOC_CACHE.has(id)) return COLOR_DOC_CACHE.get(id) ?? null;
  const doc = buildColorTemplateV3(id);
  COLOR_DOC_CACHE.set(id, doc);
  return doc;
}

export interface DocumentThumbSvgProps {
  readonly document: UnifiedDocument;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly barcodeLoader?: ThumbBarcodeMetricsLoader | null;
  readonly barcodeTypes?: readonly MonoBarcodeSpec[];
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLoading?: boolean;
  readonly now?: Date;
  readonly className?: string;
}

/** Lightweight vector thumbnail for any v3 `UnifiedDocument` (templates, snippets, imports). */
export const DocumentThumbSvg = memo(function DocumentThumbSvg({
  document: doc,
  capabilities = null,
  profile = null,
  barcodeMetricsById = null,
  barcodeLoader = null,
  barcodeTypes,
  symbolLibrary = null,
  symbolLoader = null,
  symbolLoading: externalSymbolLoading = false,
  now,
  className,
}: DocumentThumbSvgProps) {
  const uid = useId().replace(/:/g, "");
  const clipId = `ulib-thumb-clip-${uid}`;
  const needsSymbols = useMemo(() => documentHasSymbols(doc), [doc]);
  const symbolState = useThumbSymbolLibrary({
    symbolLibrary,
    symbolLoader,
    needed: needsSymbols,
  });
  const thumbBarcodes = useThumbBarcodeMetrics({
    document: doc,
    profile,
    barcodeMetricsById,
    barcodeLoader,
    barcodeTypes,
  });
  const effectiveSymbolLibrary = symbolState.symbolLibrary;
  const effectiveSymbolLoading =
    !effectiveSymbolLibrary && (externalSymbolLoading || symbolState.loading);
  const effectiveNow = useMemo(() => now ?? new Date(), [now]);
  const effectiveLayout = useMemo(
    () =>
      resolveEffectiveDocumentLayout(doc, {
        capabilities,
        profile,
        row: {},
        sequence: doc.sequence,
        index: 0,
        now: effectiveNow,
        barcodeMetricsById: thumbBarcodes.barcodeMetricsById,
        allowAutoLength: !thumbBarcodes.hasPendingAutoLengthBarcode,
        layoutDpi: doc.canvas.dpi,
      }),
    [
      capabilities,
      doc,
      effectiveNow,
      profile,
      thumbBarcodes.barcodeMetricsById,
      thumbBarcodes.hasPendingAutoLengthBarcode,
    ],
  );
  const resolvedDoc = effectiveLayout.effectiveDocument;
  const w = Math.max(4, resolvedDoc.canvas.width_mm);
  const h = Math.max(4, resolvedDoc.canvas.height_mm);

  const backgroundSpec = useMemo(() => {
    if (doc.color_mode === "monochrome") {
      return { baseFill: MONO_WHITE, pattern: null as null };
    }
    if (doc.background.kind === "color") {
      return {
        baseFill: resolveThumbColor(doc.background.color, doc.color_mode, {
          allowWhite: true,
          fallback: MONO_WHITE,
        }),
        pattern: null,
      };
    }
    if (doc.background.kind === "pattern") {
      const def = getUnifiedPattern(doc.background.pattern_id);
      const secondary = resolveThumbColor(
        doc.background.secondary_color || def?.defaults.secondary || MONO_WHITE,
        doc.color_mode,
        { allowWhite: true, fallback: MONO_WHITE },
      );
      const primary = resolveThumbColor(
        doc.background.primary_color || def?.defaults.primary || MONO_BLACK,
        doc.color_mode,
        { allowWhite: true, fallback: MONO_BLACK },
      );
      if (!def || def.tile.width <= 0 || def.tile.height <= 0) {
        return { baseFill: secondary, pattern: null };
      }
      const scale =
        Number.isFinite(doc.background.scale) && doc.background.scale > 0
          ? doc.background.scale
          : 1;
      const tileW = Math.max(1, def.tileWidthMm * scale);
      const tileH = Math.max(1, tileW * (def.tile.height / def.tile.width));
      return {
        baseFill: secondary,
        pattern: {
          id: `ulib-bgpat-${uid}`,
          def,
          tileW,
          tileH,
          rotationDeg: Number.isFinite(doc.background.rotation_deg)
            ? doc.background.rotation_deg
            : 0,
          palette: { primary, secondary } as Readonly<Record<string, string>>,
        },
      };
    }
    return { baseFill: "#F3F6FA", pattern: null };
  }, [doc.background, doc.color_mode, uid]);

  const framePaths = useMemo(() => {
    if (!doc.page_frame) return null;
    const entry = getUnifiedFrame(doc.page_frame.frame_id);
    if (!entry) return null;
    if (doc.color_mode === "monochrome" && !isMonoFrameId(doc.page_frame.frame_id)) return null;
    const safeArea = effectiveLayout.safeArea;
    const effectiveLabelShape =
      capabilities || profile
        ? resolveEffectiveLabelShape({
            profile: (profile ?? null) as unknown as LabelShapeProfileLike | null,
            adapter: capabilities?.adapter,
            documentShape: doc.canvas.label_shape,
          }).shape
        : (doc.canvas.label_shape ?? null);
    const box = resolvePageFrameBoxMm({
      widthMm: w,
      heightMm: h,
      marginsMm: safeArea.guide,
      labelShape: effectiveLabelShape,
      orientation: doc.canvas.orientation,
      uprightBitmap: Boolean(profile?.upright_bitmap),
      insetMm: doc.page_frame.inset_mm,
    });
    if (!box) return null;
    const defaults = resolveUnifiedFrameDefaults(entry, doc.color_mode);
    const palette: Readonly<Record<string, string>> = {
      primary: resolveThumbColor(doc.page_frame.primary_color || defaults.primary, doc.color_mode, {
        allowWhite: doc.color_mode !== "monochrome",
      }),
      secondary: resolveThumbColor(
        doc.page_frame.secondary_color || defaults.secondary,
        doc.color_mode,
        { allowWhite: true },
      ),
    };
    return {
      xMm: box.xMm,
      yMm: box.yMm,
      palette,
      paths: entry.render({
        widthMm: box.widthMm,
        heightMm: box.heightMm,
        strokeScale: doc.page_frame.stroke_scale,
        ...(box.contour ? { contour: box.contour } : {}),
      }),
    };
  }, [capabilities, doc, effectiveLayout.safeArea, h, profile, w]);

  const tablePlan = useMemo(() => buildThumbTablePlan(resolvedDoc), [resolvedDoc]);
  const mirrorTransform = doc.mirror_output ? `translate(${fmtSvg(w)} 0) scale(-1 1)` : undefined;

  return (
    <svg
      width="100%"
      height="100%"
      viewBox={`0 0 ${String(w)} ${String(h)}`}
      preserveAspectRatio="xMidYMid meet"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <defs>
        <clipPath id={clipId}>
          <rect x={0} y={0} width={w} height={h} />
        </clipPath>
        {backgroundSpec.pattern && (
          <pattern
            id={backgroundSpec.pattern.id}
            patternUnits="userSpaceOnUse"
            width={backgroundSpec.pattern.tileW}
            height={backgroundSpec.pattern.tileH}
            patternTransform={
              backgroundSpec.pattern.rotationDeg
                ? `rotate(${fmtSvg(backgroundSpec.pattern.rotationDeg)})`
                : undefined
            }
          >
            <g
              transform={`scale(${fmtSvg(backgroundSpec.pattern.tileW / backgroundSpec.pattern.def.tile.width)} ${fmtSvg(backgroundSpec.pattern.tileH / backgroundSpec.pattern.def.tile.height)})`}
            >
              {backgroundSpec.pattern.def.paths.map((p, idx) => (
                <path
                  key={`bg-${String(idx)}`}
                  d={p.d}
                  fill={
                    p.fill
                      ? "color" in p.fill
                        ? p.fill.color
                        : (backgroundSpec.pattern?.palette[p.fill.slot] ?? MONO_BLACK)
                      : "none"
                  }
                  fillRule={p.fillRule}
                  stroke={
                    p.stroke
                      ? "color" in p.stroke
                        ? p.stroke.color
                        : (backgroundSpec.pattern?.palette[p.stroke.slot] ?? MONO_BLACK)
                      : "none"
                  }
                  strokeWidth={p.stroke ? (p.strokeWidth ?? 1) : undefined}
                  opacity={p.opacity}
                />
              ))}
            </g>
          </pattern>
        )}
      </defs>
      <rect
        x={0}
        y={0}
        width={w}
        height={h}
        fill={backgroundSpec.baseFill}
        stroke="#D1D1D1"
        strokeWidth={Math.max(0.25, Math.min(w, h) * 0.015)}
      />
      <g clipPath={`url(#${clipId})`}>
        {backgroundSpec.pattern && (
          <rect x={0} y={0} width={w} height={h} fill={`url(#${backgroundSpec.pattern.id})`} />
        )}
        <g transform={mirrorTransform}>
          {framePaths && (
            <g
              transform={`translate(${fmtSvg(framePaths.xMm)} ${fmtSvg(framePaths.yMm)})`}
              data-thumb-page-frame={doc.page_frame?.frame_id}
            >
              {framePaths.paths.map((p, idx) => (
                <path
                  key={`pf-${String(idx)}`}
                  d={p.d}
                  fill={
                    p.fill
                      ? "color" in p.fill
                        ? p.fill.color
                        : (framePaths.palette[p.fill.slot] ?? MONO_BLACK)
                      : "none"
                  }
                  fillRule={p.fillRule}
                  stroke={
                    p.stroke
                      ? "color" in p.stroke
                        ? p.stroke.color
                        : (framePaths.palette[p.stroke.slot] ?? MONO_BLACK)
                      : "none"
                  }
                  strokeWidth={p.stroke ? (p.strokeWidth ?? 0.5) : undefined}
                  strokeLinecap="butt"
                  strokeLinejoin="miter"
                  opacity={p.opacity}
                />
              ))}
            </g>
          )}
          {doc.table_groups
            .filter((tbl) => !tablePlan.handledTableIds.has(tbl.id))
            .map((tbl) => (
              <rect
                key={`tbl-fb-${tbl.id}`}
                x={tbl.x_mm}
                y={tbl.y_mm}
                width={tbl.width_mm}
                height={tbl.height_mm}
                fill="none"
                stroke={resolveThumbColor(tbl.line_color, doc.color_mode)}
                strokeWidth={Math.max(0.3, tbl.line_width_mm)}
              />
            ))}
          {resolvedDoc.objects.map((obj) => {
            if (!isEffectivelyVisible(resolvedDoc, obj)) return null;
            if (
              obj.type === "shape" &&
              obj.shape_kind === "rect" &&
              obj.table_group &&
              tablePlan.handledTableIds.has(obj.table_group)
            ) {
              const leaderTableId = tablePlan.leaderObjectToTableId.get(obj.id);
              if (!leaderTableId) return null;
              const grid = tablePlan.grids.get(leaderTableId);
              if (!grid) return null;
              return renderThumbTableGrid(
                leaderTableId,
                grid,
                tablePlan.tableSpecById.get(leaderTableId),
                doc.color_mode,
              );
            }
            return renderObjectThumb(obj, {
              colorMode: doc.color_mode,
              symbolLibrary: effectiveSymbolLibrary,
              symbolLoading: effectiveSymbolLoading,
              sequence: doc.sequence,
              now: effectiveNow,
              uidPrefix: uid,
            });
          })}
        </g>
      </g>
    </svg>
  );
});

export interface BuiltinTemplateThumbProps {
  readonly meta: UnifiedTemplateMeta;
  readonly documentOverride?: UnifiedDocument | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly barcodeLoader?: ThumbBarcodeMetricsLoader | null;
  readonly barcodeTypes?: readonly MonoBarcodeSpec[];
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLoading?: boolean;
  readonly now?: Date;
  readonly className?: string;
}

/**
 * Thumbnail preview for a built-in template metadata entry.
 * Renders real vector layout for in-code color/bicolor templates and loaded monochrome
 * templates, with a shape- and layout-aware schematic preview while mono packs load.
 */
export const BuiltinTemplateThumb = memo(function BuiltinTemplateThumb({
  meta,
  documentOverride = null,
  barcodeMetricsById = null,
  barcodeLoader = null,
  barcodeTypes,
  symbolLibrary = null,
  symbolLoader = null,
  symbolLoading = false,
  now,
  className,
}: BuiltinTemplateThumbProps) {
  const colorDoc = useMemo(
    () => (meta.source === "color" ? getCachedColorTemplateDoc(meta.id) : null),
    [meta.id, meta.source],
  );
  const resolvedDoc = documentOverride ?? colorDoc;
  const docNeedsSymbols = useMemo(
    () => (resolvedDoc ? documentHasSymbols(resolvedDoc) : false),
    [resolvedDoc],
  );
  if (resolvedDoc) {
    return (
      <DocumentThumbSvg
        document={resolvedDoc}
        barcodeMetricsById={barcodeMetricsById}
        barcodeLoader={barcodeLoader}
        barcodeTypes={barcodeTypes}
        symbolLibrary={docNeedsSymbols ? symbolLibrary : null}
        symbolLoader={docNeedsSymbols ? symbolLoader : null}
        symbolLoading={docNeedsSymbols ? symbolLoading : false}
        now={now}
        className={className}
      />
    );
  }

  const w = Math.max(12, meta.widthMm);
  const h = Math.max(6, meta.heightMm);
  const pad = Math.min(w, h) * 0.12;
  const innerW = Math.max(4, w - pad * 2);
  const innerH = Math.max(3, h - pad * 2);
  const strokeW = Math.max(0.35, Math.min(w, h) * 0.025);
  const kwText = `${meta.id} ${meta.keywords.join(" ")}`.toLowerCase();
  const hasQr = kwText.includes("qr") || meta.id.includes("rfid");
  const hasBarcode =
    !hasQr &&
    (kwText.includes("barcode") ||
      meta.id.includes("bin") ||
      meta.id.includes("shelf") ||
      meta.id.includes("shipping") ||
      meta.id.includes("code") ||
      meta.id.includes("tag"));
  const isSafety = meta.category === "safety";
  const isCable = meta.category === "cable";
  const isExpiry = meta.category === "expiry";
  const isAsset = meta.category === "asset";
  const outline = renderMonoOutline(w, h, strokeW, meta);
  const svgProps = {
    width: "100%",
    height: "100%",
    viewBox: `${String(outline.viewX)} 0 ${String(outline.viewW)} ${String(h)}`,
    preserveAspectRatio: "xMidYMid meet",
    focusable: false,
    className,
  } as const;
  if (outline.ownsContent)
    return (
      <svg aria-hidden="true" {...svgProps}>
        {outline.body}
      </svg>
    );

  return (
    <svg aria-hidden="true" {...svgProps}>
      {outline.body}
      {isSafety && (
        <polygon
          points={`${String(pad + innerH * 0.36)},${String(pad + innerH * 0.14)} ${String(pad + innerH * 0.7)},${String(pad + innerH * 0.84)} ${String(pad + innerH * 0.02)},${String(pad + innerH * 0.84)}`}
          fill="none"
          stroke="#242424"
          strokeWidth={strokeW * 1.1}
        />
      )}
      {isAsset && (
        <rect
          x={pad}
          y={pad}
          width={innerW}
          height={Math.max(1.8, innerH * 0.3)}
          rx={0.4}
          fill="#242424"
        />
      )}
      {isCable && !meta.mediaShape && (
        <line
          x1={w * 0.5}
          y1={pad}
          x2={w * 0.5}
          y2={h - pad}
          stroke="#767676"
          strokeWidth={strokeW * 0.8}
          strokeDasharray={`${String(strokeW * 2)} ${String(strokeW * 1.4)}`}
        />
      )}
      <rect
        x={isSafety ? pad + innerH * 0.85 : pad}
        y={isAsset ? pad + innerH * 0.44 : pad + innerH * 0.14}
        width={
          (isSafety ? Math.max(3, innerW - innerH * 0.85) : innerW) *
          (hasQr || hasBarcode ? 0.56 : 0.72)
        }
        height={Math.max(1.2, innerH * 0.22)}
        rx={0.4}
        fill={isAsset ? "#424242" : "#242424"}
      />
      <rect
        x={isSafety ? pad + innerH * 0.85 : pad}
        y={isAsset ? pad + innerH * 0.74 : pad + innerH * 0.56}
        width={
          (isSafety ? Math.max(3, innerW - innerH * 0.85) : innerW) *
          (isExpiry ? 0.82 : hasQr || hasBarcode ? 0.48 : 0.62)
        }
        height={Math.max(1, innerH * 0.16)}
        rx={0.4}
        fill="#767676"
      />
      {hasQr && (
        <g fill="#242424">
          <rect
            x={pad + innerW - innerH * 0.72}
            y={pad + innerH * 0.14}
            width={innerH * 0.28}
            height={innerH * 0.28}
          />
          <rect
            x={pad + innerW - innerH * 0.34}
            y={pad + innerH * 0.14}
            width={innerH * 0.28}
            height={innerH * 0.28}
          />
          <rect
            x={pad + innerW - innerH * 0.72}
            y={pad + innerH * 0.52}
            width={innerH * 0.28}
            height={innerH * 0.28}
          />
          <rect
            x={pad + innerW - innerH * 0.34}
            y={pad + innerH * 0.52}
            width={innerH * 0.22}
            height={innerH * 0.22}
          />
        </g>
      )}
      {hasBarcode && (
        <g fill="#242424">
          {[0, 1, 2, 3, 4, 5].map((i) => (
            <rect
              key={`bc-${String(i)}`}
              x={pad + innerW * 0.62 + i * (innerW * 0.06)}
              y={pad + innerH * 0.18}
              width={i % 2 === 0 ? innerW * 0.036 : innerW * 0.02}
              height={innerH * 0.64}
            />
          ))}
        </g>
      )}
    </svg>
  );
});
