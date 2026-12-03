/**
 * Single source of truth for export dialog size & pixel summary (Should-fix #5).
 *
 * Mirrors the exact final output geometry produced by `exportUnifiedPng` / `prepareUnifiedMonoPages`
 * / `renderResolvedUnifiedColorPage` across `useDeviceResolution` ON/OFF, `length_mode` auto/fixed,
 * `selectedOnly` ON/OFF, landscape/portrait, and all three color modes.
 */
import type { UnifiedDocument } from "../../model/index.ts";
import {
  designMatch,
  editorPage,
  type PrintCapabilities,
  type PrintModeProfile,
} from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  getAllBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
} from "../../store/index.ts";
import { projectUnifiedDocumentToMono } from "../mono-bridge/index.ts";
import type { UnifiedExportServices, UnifiedPageDataContext } from "./types.ts";
import {
  buildSelectedObjectsUnifiedDocument,
  buildSingleRecordPrintPlan,
  computeUnifiedExportGeometry,
} from "./unified-geometry.ts";
import { prepareUnifiedMonoDocumentForNative } from "./unified-mono-prep.ts";
import {
  adaptBarcodeMetricsForTargetDpi,
  resolveUnifiedExportTargetContext,
} from "./unified-record-layout.ts";

export interface UnifiedExportPreviewSummaryInput {
  readonly doc: UnifiedDocument;
  readonly selectedOnly: boolean;
  readonly selectedIds: readonly string[];
  readonly useDeviceResolution: boolean;
  readonly includeBleed: boolean;
  readonly deviceProfile?: PrintModeProfile | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly settingsMarginMm?: number | null;
  readonly dataContext?: UnifiedPageDataContext;
  readonly services?: UnifiedExportServices;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly rasterizeMonochrome?: boolean;
  readonly enforceNativePadding?: boolean;
}

export interface UnifiedExportPreviewSummary {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

/**
 * Computes the exact output pixel dimensions and physical mm dimensions that `exportUnifiedPng`
 * will write to the downloaded PNG file for the given options.
 */
export function computeUnifiedExportPreviewSummary(
  input: UnifiedExportPreviewSummaryInput,
): UnifiedExportPreviewSummary {
  const {
    doc,
    selectedOnly,
    selectedIds,
    useDeviceResolution,
    includeBleed,
    deviceProfile = null,
    capabilities = null,
    settingsMarginMm = null,
    dataContext,
    services,
    barcodeMetricsById = getAllBarcodeBitmapMetrics(),
  } = input;

  const targetCtx = resolveUnifiedExportTargetContext(doc, {
    useDeviceResolution,
    selectedOnly,
    baseTarget: {
      profile: deviceProfile,
      capabilities,
      settingsMarginMm,
      includeBleed,
    },
  });
  const renderCtx = targetCtx.renderCtx;
  const effectiveBarcodeMetrics = adaptBarcodeMetricsForTargetDpi(
    doc,
    barcodeMetricsById,
    targetCtx.targetHeadDpi,
    targetCtx.targetFeedDpi,
  );
  const { dataContext: singleCtx } = buildSingleRecordPrintPlan(doc, dataContext);

  if (selectedOnly) {
    const preLayout = resolveEffectiveDocumentLayout(doc, {
      capabilities: targetCtx.wholePageRenderCtx.capabilities,
      profile: targetCtx.wholePageRenderCtx.profile,
      settingsMarginMm: targetCtx.wholePageRenderCtx.settingsMarginMm,
      ...singleCtx,
      barcodeMetricsById: effectiveBarcodeMetrics,
      layoutDpi: doc.canvas.dpi,
    });
    const croppedDoc = buildSelectedObjectsUnifiedDocument(doc, selectedIds, {
      resolvedLayout: preLayout,
      dataContext: singleCtx,
      capabilities: targetCtx.wholePageRenderCtx.capabilities,
      profile: targetCtx.wholePageRenderCtx.profile,
      settingsMarginMm: targetCtx.wholePageRenderCtx.settingsMarginMm,
      barcodeMetricsById: effectiveBarcodeMetrics,
    });
    const geom = computeUnifiedExportGeometry(croppedDoc, {
      ...targetCtx.effectiveTarget,
      includeBleed: false,
      exactCanvasBounds: true,
    });
    return {
      widthPx: geom.exportWidthPx,
      heightPx: geom.exportHeightPx,
      widthMm: geom.canvasWidthMm,
      heightMm: geom.canvasHeightMm,
    };
  }

  if (doc.color_mode === "monochrome") {
    const profile = renderCtx.profile;
    const caps = renderCtx.capabilities;
    const marginMm = renderCtx.settingsMarginMm;
    const baseMonoDoc = projectUnifiedDocumentToMono(doc);
    const spec = editorPage.splitMargins(baseMonoDoc, caps, profile, {
      settingsMarginMm: marginMm,
    }).spec;
    const automatic = doc.canvas.length_mode === "auto" && !spec.fixedLength && !spec.upright;
    const layout = resolveEffectiveDocumentLayout(doc, {
      capabilities: caps,
      profile,
      settingsMarginMm: marginMm,
      allowAutoLength: automatic,
      forceAutoLength: automatic,
      minLengthMm: spec.minFinalMm,
      maxLengthMm: spec.maxFinalMm,
      ...singleCtx,
      barcodeMetricsById: effectiveBarcodeMetrics,
      layoutDpi: doc.canvas.dpi,
    });
    const explicitMargins = editorPage.hasExplicitMargins(baseMonoDoc);
    const jobDeviceMarginDots =
      profile && explicitMargins && spec.hasDeviceMargin
        ? editorPage.splitMargins(
            projectUnifiedDocumentToMono(layout.effectiveDocument),
            caps,
            profile,
          ).deviceMarginDots
        : null;
    const preparedOut = prepareUnifiedMonoDocumentForNative(
      layout.effectiveDocument,
      caps,
      profile,
      {
        tiling: false,
        deviceMarginDotsOverride: jobDeviceMarginDots,
        settingsMarginMm: marginMm,
      },
    );
    const renderDoc = preparedOut.doc;
    const geom = computeUnifiedExportGeometry(renderDoc, {
      profile,
      capabilities: caps,
      settingsMarginMm: marginMm,
      feed_dpi: renderCtx.resolutionOverride?.feed_dpi,
      head_dpi: renderCtx.resolutionOverride?.head_dpi,
      dots_per_mm: renderCtx.resolutionOverride?.dots_per_mm,
    });
    const hasMonoService = Boolean(services?.convertMonochromeImage || services?.api);
    const shouldRasterize =
      input.rasterizeMonochrome !== undefined ? input.rasterizeMonochrome : hasMonoService;
    const enforcePadding = input.enforceNativePadding !== false;
    let pieceGeom = { width: geom.exportWidthPx, height: geom.exportHeightPx };
    if (profile) {
      try {
        pieceGeom = designMatch.nativePieceGeometry(
          { width: geom.exportWidthPx, height: geom.exportHeightPx },
          profile,
        );
      } catch {
        // Canvas exceeds currently selected device limits: preserve computed geometry rather than
        // hiding the summary chip (export itself will report the exact bounds message).
      }
    }
    const widthPx =
      shouldRasterize && profile && enforcePadding ? pieceGeom.width : geom.exportWidthPx;
    const heightPx =
      shouldRasterize && profile && enforcePadding ? pieceGeom.height : geom.exportHeightPx;
    const heightMm = profile
      ? (pieceGeom.height / profile.head_dpi) * 25.4
      : renderDoc.canvas.height_mm;
    return {
      widthPx,
      heightPx,
      widthMm: renderDoc.canvas.width_mm,
      heightMm,
    };
  }

  const layout = resolveEffectiveDocumentLayout(doc, {
    capabilities: renderCtx.capabilities,
    profile: renderCtx.profile,
    settingsMarginMm: renderCtx.settingsMarginMm,
    allowAutoLength: doc.canvas.length_mode === "auto",
    ...singleCtx,
    barcodeMetricsById: effectiveBarcodeMetrics,
    layoutDpi: doc.canvas.dpi,
  });
  const geom = computeUnifiedExportGeometry(layout.effectiveDocument, {
    profile: renderCtx.profile,
    capabilities: renderCtx.capabilities,
    settingsMarginMm: renderCtx.settingsMarginMm,
    feed_dpi: renderCtx.resolutionOverride?.feed_dpi,
    head_dpi: renderCtx.resolutionOverride?.head_dpi,
    dots_per_mm: renderCtx.resolutionOverride?.dots_per_mm,
    includeBleed,
    exactCanvasBounds: false,
  });
  return {
    widthPx: geom.exportWidthPx,
    heightPx: geom.exportHeightPx,
    widthMm: geom.canvasWidthMm + geom.bleedMm.left + geom.bleedMm.right,
    heightMm: geom.canvasHeightMm + geom.bleedMm.top + geom.bleedMm.bottom,
  };
}
