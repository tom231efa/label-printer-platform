import { useEffect, useMemo, useState } from "react";
import {
  composeShapePrintPreviewCanvas,
  decodePngBase64ToImage,
  hasRenderableLabelShape,
  type ShapePrintPreviewOptions,
} from "../../canvas/export/index.ts";
import type { UnifiedPrintSettingsPayload } from "../../host/unified-host-types.ts";
import {
  type LabelShapeProfileLike,
  resolveEffectiveLabelShape,
  resolveProfileLabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import type {
  UnifiedPreparedPreview,
  UnifiedPreviewPageView,
  UnifiedPrintDraftSettings,
} from "./unified-print-types.ts";

export interface UseShapePrintPreviewParams {
  readonly doc: UnifiedDocument;
  readonly preview: UnifiedPreparedPreview | null;
  readonly currentPage: UnifiedPreviewPageView | null;
  readonly activeProfile: PrintModeProfile | null;
  readonly activeEffectiveSettings: UnifiedPrintSettingsPayload | null;
  readonly settings: UnifiedPrintDraftSettings;
  readonly tilingEnabled: boolean;
  readonly isMono: boolean;
  readonly compareOpen: boolean;
  readonly monoComparePair: {
    readonly originalPngBase64: string;
    readonly monoPngBase64: string;
  } | null;
}

export interface ShapePrintPreviewState {
  readonly effectiveShape: ReturnType<typeof resolveEffectiveLabelShape>["shape"];
  readonly shouldApplyShapePreview: boolean;
  readonly activeShapedUrl: string | null;
  readonly activeShapedCompare: {
    readonly key: string;
    readonly originalUrl: string;
    readonly monoUrl: string;
  } | null;
}

export function useShapePrintPreview({
  doc,
  preview,
  currentPage,
  activeProfile,
  activeEffectiveSettings,
  settings,
  tilingEnabled,
  isMono,
  compareOpen,
  monoComparePair,
}: UseShapePrintPreviewParams): ShapePrintPreviewState {
  const [shapedPreview, setShapedPreview] = useState<{
    readonly key: string;
    readonly url: string;
  } | null>(null);
  const [shapedCompare, setShapedCompare] = useState<{
    readonly key: string;
    readonly originalUrl: string;
    readonly monoUrl: string;
  } | null>(null);

  const effectiveShape = useMemo(() => {
    const adapter =
      typeof activeProfile?.adapter === "string"
        ? activeProfile.adapter
        : (preview?.adapter ?? null);
    const profileShape = resolveProfileLabelShape(
      activeProfile as unknown as LabelShapeProfileLike | null,
      adapter,
    );
    if (profileShape) return profileShape;
    if (
      preview?.kind === "native" &&
      activeProfile &&
      (adapter === "epson_labelworks" || adapter === "brother_raster")
    ) {
      return { kind: "continuous" as const };
    }
    return resolveEffectiveLabelShape({
      profile: activeProfile as unknown as LabelShapeProfileLike | null,
      documentShape: doc.canvas.label_shape,
    }).shape;
  }, [activeProfile, preview?.kind, preview?.adapter, doc.canvas.label_shape]);
  const cutLines = doc.canvas.cut_lines ?? [];
  const shouldApplyShapePreview = Boolean(
    !tilingEnabled && (hasRenderableLabelShape(effectiveShape) || cutLines.length > 0),
  );

  const shapePreviewOptions = useMemo<ShapePrintPreviewOptions | null>(() => {
    if (!shouldApplyShapePreview || !currentPage) return null;
    const isNative = preview?.kind === "native";
    const uprightBitmap = Boolean(isNative && activeProfile?.upright_bitmap);
    const rotatedBicolor = Boolean(isNative && preview?.rotatePreviewForPortrait);
    const rotatedMono = Boolean(
      isNative && isMono && !uprightBitmap && doc.canvas.orientation === "portrait",
    );
    const fallbackW = rotatedMono ? doc.canvas.height_mm : doc.canvas.width_mm;
    const fallbackH = rotatedMono ? doc.canvas.width_mm : doc.canvas.height_mm;
    const rawW = Number.isFinite(currentPage.widthMm)
      ? (currentPage.widthMm as number)
      : activeProfile && currentPage.widthPx > 0
        ? (currentPage.widthPx * 25.4) / activeProfile.feed_dpi
        : fallbackW;
    const rawH = Number.isFinite(currentPage.heightMm)
      ? (currentPage.heightMm as number)
      : activeProfile && currentPage.heightPx > 0
        ? (currentPage.heightPx * 25.4) / activeProfile.head_dpi
        : fallbackH;
    const widthMm = rotatedBicolor ? rawH : rawW;
    const heightMm = rotatedBicolor ? rawW : rawH;
    const orientation =
      rotatedBicolor || rotatedMono ? ("landscape" as const) : doc.canvas.orientation;
    const rotationDeg = rotatedBicolor ? 180 : 0;
    const backendMirrorExplicit = activeEffectiveSettings?.mirror;
    const effectiveMirror =
      typeof backendMirrorExplicit === "boolean"
        ? backendMirrorExplicit ||
          (activeProfile?.adapter === "brother_vc500w" && Boolean(doc.mirror_output))
        : isNative && activeProfile?.adapter !== "brother_vc500w"
          ? Boolean(settings.mirror || doc.mirror_output)
          : Boolean(doc.mirror_output);
    const mirrorOutput = rotatedMono || rotatedBicolor ? false : effectiveMirror;
    return {
      shape: effectiveShape,
      widthMm,
      heightMm,
      orientation,
      uprightBitmap,
      rotationDeg,
      mirrorOutput,
      cutLines,
      isMono,
    };
  }, [
    shouldApplyShapePreview,
    currentPage,
    preview?.kind,
    preview?.rotatePreviewForPortrait,
    activeProfile,
    activeEffectiveSettings?.mirror,
    settings.mirror,
    isMono,
    doc.canvas.width_mm,
    doc.canvas.height_mm,
    doc.canvas.orientation,
    doc.mirror_output,
    effectiveShape,
    cutLines,
  ]);

  const shapePreviewKey = useMemo(() => {
    if (!shapePreviewOptions || !currentPage?.pngBase64) return null;
    return `${currentPage.sourceIndex}:${currentPage.widthPx}x${currentPage.heightPx}:${currentPage.pngBase64.length}:${currentPage.pngBase64.slice(-24)}:${JSON.stringify(shapePreviewOptions)}`;
  }, [shapePreviewOptions, currentPage]);

  useEffect(() => {
    if (!shapePreviewKey || !shapePreviewOptions || !currentPage?.pngBase64) return;
    let cancelled = false;
    decodePngBase64ToImage(currentPage.pngBase64)
      .then((img) => {
        if (cancelled) return;
        const canvas = composeShapePrintPreviewCanvas(img, shapePreviewOptions);
        const url = canvas.toDataURL("image/png");
        if (!cancelled && url) {
          setShapedPreview({ key: shapePreviewKey, url });
        }
      })
      .catch(() => {
        // Keep raw preview image when Canvas2D decoding is unavailable (e.g. non-browser unit tests)
      });
    return () => {
      cancelled = true;
    };
  }, [shapePreviewKey, shapePreviewOptions, currentPage?.pngBase64]);

  const compareShapeKey = useMemo(() => {
    if (!compareOpen || !monoComparePair || !shapePreviewOptions) return null;
    return `${monoComparePair.originalPngBase64.length}:${monoComparePair.monoPngBase64.length}:${JSON.stringify(shapePreviewOptions)}`;
  }, [compareOpen, monoComparePair, shapePreviewOptions]);

  useEffect(() => {
    if (!compareShapeKey || !monoComparePair || !shapePreviewOptions) return;
    let cancelled = false;
    Promise.all([
      decodePngBase64ToImage(monoComparePair.originalPngBase64),
      decodePngBase64ToImage(monoComparePair.monoPngBase64),
    ])
      .then(([origImg, monoImg]) => {
        if (cancelled) return;
        const originalUrl = composeShapePrintPreviewCanvas(origImg, {
          ...shapePreviewOptions,
          isMono: false,
        }).toDataURL("image/png");
        const monoUrl = composeShapePrintPreviewCanvas(monoImg, {
          ...shapePreviewOptions,
          isMono: true,
        }).toDataURL("image/png");
        if (!cancelled && originalUrl && monoUrl) {
          setShapedCompare({ key: compareShapeKey, originalUrl, monoUrl });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [compareShapeKey, monoComparePair, shapePreviewOptions]);

  const activeShapedUrl =
    shapePreviewKey && shapedPreview?.key === shapePreviewKey ? shapedPreview.url : null;
  const activeShapedCompare =
    compareShapeKey && shapedCompare?.key === compareShapeKey ? shapedCompare : null;

  return {
    effectiveShape,
    shouldApplyShapePreview,
    activeShapedUrl,
    activeShapedCompare,
  };
}
