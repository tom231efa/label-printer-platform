/**
 * Single source of truth for final output page judgment (R3C Principle 1, Blocker 1 & Should-Fix 9).
 *
 * Shared by print preview, single-page export, PNG download, batch export, and print submission.
 * Judges the actual emitted page(s) after per-record layout resolution, device/consumable masking
 * & cropping, selected tile slicing, and 1-bit / bicolor / full-color color separation.
 */
import { t } from "../../i18n/index.ts";
import type {
  BicolorImageMode,
  CanvasRectMm,
  LabelShape,
  UnifiedDocument,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import type { EffectiveDocumentLayoutResult, TextSizeMeasureOptions } from "../../store/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import {
  countCanvasInkPixels,
  countRgbaInkPixels,
  decodePngBase64ToCanvas,
  evaluateObjectsAgainstMask,
  type FinalOutputObjectClipping,
  type FinalOutputPageInkStats,
  hasNativeCanvas2DRasterizer,
  type OutputClipReason,
  type OutputObjectClipStatus,
  objectProducesVisualInk,
} from "./final-output-ink.ts";
import { compileFinalOutputMask } from "./final-output-mask.ts";

export {
  countCanvasInkPixels,
  countRgbaInkPixels,
  evaluateObjectsAgainstMask,
  type FinalOutputObjectClipping,
  type FinalOutputPageInkStats,
  hasNativeCanvas2DRasterizer,
  type OutputClipReason,
  type OutputObjectClipStatus,
  objectProducesVisualInk,
};

export interface FinalOutputPageVerdict {
  readonly pageIndex: number;
  readonly displayRowNumber: number | null;
  readonly tileNumber: number;
  readonly totalTiles: number;
  readonly hasInk: boolean;
  readonly failureReason: "empty" | "clipped" | "tile_blank" | null;
  readonly errorMessage: string | null;
  readonly ink: FinalOutputPageInkStats;
  readonly fullyClippedObjectIds: readonly string[];
  readonly partiallyClippedObjectIds: readonly string[];
  readonly objectClipping: readonly FinalOutputObjectClipping[];
}

export interface FinalOutputJudgmentResult {
  readonly canSubmit: boolean;
  readonly blockingReason: "empty" | "clipped" | "tile_blank" | null;
  readonly blockingMessage: string | null;
  readonly pages: readonly FinalOutputPageVerdict[];
  readonly fullyClippedObjectIds: readonly string[];
  readonly partiallyClippedObjectIds: readonly string[];
  readonly warnings: readonly string[];
}

export interface FinalOutputPageInput {
  readonly doc: UnifiedDocument;
  readonly layout?: EffectiveDocumentLayoutResult | null;
  readonly canvas: HTMLCanvasElement;
  readonly finalPngBase64?: string | null;
  readonly reportedBlackRatio?: number | null;
  readonly wireWidthPx?: number;
  readonly wireHeightPx?: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly offsetXpx?: number;
  readonly offsetYpx?: number;
  readonly printableWidthPx?: number;
  readonly printableHeightPx?: number;
  readonly feedDpi?: number | null;
  readonly headDpi?: number | null;
  readonly profile?: PrintModeProfile | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly mirrorOutput?: boolean;
  readonly bicolorMode?: BicolorImageMode;
  readonly monoThreshold?: number;
  readonly displayRowNumber?: number | null;
  readonly tileNumber?: number;
  readonly totalTiles?: number;
  readonly tileRectMm?: CanvasRectMm | null;
  readonly fullPageWidthMm?: number;
  readonly fullPageHeightMm?: number;
  readonly physicalInsetMm?: {
    readonly top: number;
    readonly right: number;
    readonly bottom: number;
    readonly left: number;
  } | null;
  readonly dataContext?: TextSizeMeasureOptions;
  readonly assets?: CanvasAssetRegistry | null;
  readonly existingWarnings?: readonly string[];
}

function formatJudgmentError(
  reason: "empty" | "clipped" | "tile_blank",
  tileNumber: number,
  displayRowNumber: number | null,
): string {
  const base =
    reason === "tile_blank"
      ? t("uPrint.err.tileBlank", { tile: String(tileNumber) })
      : reason === "clipped"
        ? t("uPrint.err.contentClippedBlank")
        : t("uPrint.err.emptyLabel");
  return typeof displayRowNumber === "number" && displayRowNumber > 0
    ? `第 ${String(displayRowNumber)} 行：${base}`
    : base;
}

/**
 * Evaluates a single final emitted page after masking, slicing, and color separation.
 */
export async function judgeFinalOutputPage(
  input: FinalOutputPageInput,
  pageIndex = 0,
): Promise<FinalOutputPageVerdict> {
  const tileNumber = input.tileNumber ?? 1;
  const totalTiles = input.totalTiles ?? 1;
  const displayRowNumber = input.displayRowNumber ?? null;
  const wireW = Math.max(1, Math.round(input.wireWidthPx ?? input.canvas.width));
  const wireH = Math.max(1, Math.round(input.wireHeightPx ?? input.canvas.height));

  const mask = compileFinalOutputMask({
    wireWidthPx: wireW,
    wireHeightPx: wireH,
    widthMm: input.widthMm,
    heightMm: input.heightMm,
    orientation: input.doc.canvas.orientation,
    uprightBitmap: input.uprightBitmap,
    mirrorOutput: input.mirrorOutput,
    feedDpi: input.feedDpi ?? input.profile?.feed_dpi ?? null,
    headDpi: input.headDpi ?? input.profile?.head_dpi ?? null,
    offsetXpx: input.offsetXpx,
    offsetYpx: input.offsetYpx,
    printableWidthPx: input.printableWidthPx,
    printableHeightPx: input.printableHeightPx,
    labelShape: input.labelShape,
    documentShape: input.doc.canvas.label_shape,
    profile: input.profile,
    capabilities: input.capabilities,
    tileRectMm: input.tileRectMm,
    fullPageWidthMm: input.fullPageWidthMm,
    fullPageHeightMm: input.fullPageHeightMm,
    physicalInsetMm: input.physicalInsetMm,
  });

  const geoEval = evaluateObjectsAgainstMask(
    input.doc,
    mask,
    input.dataContext,
    input.bicolorMode ?? "threshold",
    input.assets ?? null,
  );

  let ink: FinalOutputPageInkStats | null = null;
  const nativeCanvas = hasNativeCanvas2DRasterizer(input.canvas);

  if (nativeCanvas) {
    if (input.doc.color_mode === "monochrome" && input.finalPngBase64) {
      const decoded = await decodePngBase64ToCanvas(input.finalPngBase64, wireW, wireH);
      if (decoded) {
        ink = countCanvasInkPixels(decoded, "monochrome", {
          mask,
          monoThreshold: 128,
        });
      }
    }
    if (!ink) {
      ink = countCanvasInkPixels(input.canvas, input.doc.color_mode, {
        mask,
        bicolorMode: input.bicolorMode ?? "threshold",
        monoThreshold: input.monoThreshold ?? 128,
      });
    }
    if (
      ink &&
      input.doc.color_mode === "monochrome" &&
      typeof input.reportedBlackRatio === "number" &&
      input.reportedBlackRatio <= 0
    ) {
      ink = { ...ink, inkPixels: 0, blackDots: 0, unmaskedInkPixels: 0 };
    }
  } else {
    const monoReportedBlank =
      input.doc.color_mode === "monochrome" &&
      typeof input.reportedBlackRatio === "number" &&
      input.reportedBlackRatio <= 0;
    const hasGeoInk = !monoReportedBlank && geoEval.anyGeometricInkInside;
    ink = {
      totalPrintablePixels: wireW * wireH,
      inkPixels: hasGeoInk ? 1 : 0,
      blackDots: hasGeoInk && input.doc.color_mode !== "full_color" ? 1 : 0,
      redDots: 0,
      unmaskedInkPixels:
        !monoReportedBlank && (geoEval.anyGeometricInkInside || geoEval.anyGeometricInkOutside)
          ? 1
          : 0,
      usedPixelRaster: false,
    };
  }

  const finalInk: FinalOutputPageInkStats = ink ?? {
    totalPrintablePixels: wireW * wireH,
    inkPixels: 0,
    blackDots: 0,
    redDots: 0,
    unmaskedInkPixels: 0,
    usedPixelRaster: false,
  };

  const hasInk = finalInk.inkPixels > 0;
  let failureReason: "empty" | "clipped" | "tile_blank" | null = null;
  let errorMessage: string | null = null;

  if (!hasInk) {
    const hasOverflowWarning = (input.existingWarnings ?? []).some(
      (w) =>
        w.includes("超出") ||
        w.includes("禁打") ||
        w.includes("覆膜") ||
        w.includes("中心孔") ||
        w.includes("列间隙"),
    );
    if (totalTiles > 1) {
      failureReason = "tile_blank";
    } else if (
      finalInk.unmaskedInkPixels > 0 ||
      geoEval.anyGeometricInkOutside ||
      hasOverflowWarning
    ) {
      failureReason = "clipped";
    } else {
      failureReason = "empty";
    }
    errorMessage = formatJudgmentError(failureReason, tileNumber, displayRowNumber);
  }

  return {
    pageIndex,
    displayRowNumber,
    tileNumber,
    totalTiles,
    hasInk,
    failureReason,
    errorMessage,
    ink: finalInk,
    fullyClippedObjectIds: geoEval.clipping
      .filter((c) => c.status === "fully_clipped")
      .map((c) => c.objectId),
    partiallyClippedObjectIds: geoEval.clipping
      .filter((c) => c.status === "partially_clipped")
      .map((c) => c.objectId),
    objectClipping: geoEval.clipping,
  };
}

/**
 * Single source of truth judging a batch of one or more final emitted pages (including multi-tile
 * slices and multi-row records).
 */
export async function judgeFinalOutputPages(
  pages: readonly FinalOutputPageInput[],
): Promise<FinalOutputJudgmentResult> {
  if (pages.length === 0) {
    return {
      canSubmit: false,
      blockingReason: "empty",
      blockingMessage: t("uPrint.err.emptyLabel"),
      pages: [],
      fullyClippedObjectIds: [],
      partiallyClippedObjectIds: [],
      warnings: [],
    };
  }

  const verdicts: FinalOutputPageVerdict[] = [];
  for (let i = 0; i < pages.length; i++) {
    verdicts.push(await judgeFinalOutputPage(pages[i]!, i));
  }

  const firstFailure = verdicts.find((v) => !v.hasInk) ?? null;

  const objStatuses = new Map<string, Set<OutputObjectClipStatus>>();
  for (const v of verdicts) {
    for (const oc of v.objectClipping) {
      let set = objStatuses.get(oc.objectId);
      if (!set) {
        set = new Set();
        objStatuses.set(oc.objectId, set);
      }
      set.add(oc.status);
    }
  }

  const fullyClippedObjectIds: string[] = [];
  const partiallyClippedObjectIds: string[] = [];
  for (const [id, set] of objStatuses.entries()) {
    if (set.size === 1 && set.has("fully_clipped")) {
      fullyClippedObjectIds.push(id);
    } else if (set.has("partially_clipped") || (set.has("fully_clipped") && set.has("visible"))) {
      partiallyClippedObjectIds.push(id);
    }
  }

  const warnings: string[] = [];
  if (!firstFailure && fullyClippedObjectIds.length > 0) {
    warnings.push(t("issues.doc.objectFullyClipped"));
  }

  return {
    canSubmit: firstFailure === null,
    blockingReason: firstFailure?.failureReason ?? null,
    blockingMessage: firstFailure?.errorMessage ?? null,
    pages: verdicts,
    fullyClippedObjectIds,
    partiallyClippedObjectIds,
    warnings,
  };
}
