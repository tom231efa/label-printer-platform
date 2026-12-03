import { t } from "../../i18n/index.ts";
import {
  type BleedEdgesMm,
  isEffectivelyVisible,
  type LabelShapeProfileLike,
  QL_BICOLOR_MAX_LENGTH_MM,
  QL_BICOLOR_MIN_LENGTH_MM,
  resolveEffectiveLabelShape,
  transformDocumentForOutputSpace,
  type UnifiedDocument,
  type UnifiedTableGroup,
  VC500W_MAX_LENGTH_MM,
  validateUnifiedDocument,
} from "../../model/index.ts";
import {
  editorCanvas,
  editorLayouts,
  editorPage,
  editorSymbols,
  type SymbolLibrary,
} from "../../shared-mono/index.ts";
import { applyCanvasFontLocale } from "../../store/canvas-locale.ts";
import { resolveUnifiedSafeAreaBoxMm } from "../../store/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { mmToStagePx } from "../coordinates.ts";
import { type DecodedImageEntry, type DecodedImageSource, ImageCache } from "../image-cache.ts";
import { applyBicolorSimulationToCanvas, createOffscreenCanvas } from "../image-processing.ts";
import {
  computeUnifiedTableGrid,
  drawUnifiedPageFrameOnContext,
  drawUnifiedTableGridOnContext,
  projectUnifiedDocumentToMono,
} from "../mono-bridge/index.ts";
import { drawCutLines } from "./cut-line-render.ts";
import { type FinalOutputPageInput, judgeFinalOutputPages } from "./final-output-page-judgment.ts";
import type {
  UnifiedBatchExportResult,
  UnifiedBatchPlanInput,
  UnifiedExportServices,
  UnifiedExportTargetSpec,
  UnifiedPageDataContext,
  UnifiedPageExportResult,
  UnifiedPreparedPage,
} from "./types.ts";
import { collectExportBoundsWarnings } from "./unified-bounds-warnings.ts";
import { drawColorObjectLocal, drawUnifiedColorBackground } from "./unified-color-objects.ts";
import {
  computeNextSequenceAfterPrint,
  computeUnifiedExportGeometry,
  extractUnifiedAssetReferences,
  filterSelectedTilePieces,
  resolveUnifiedPrintPlan,
} from "./unified-geometry.ts";
import { hasVisiblePrintableContent } from "./unified-mono-prep.ts";
import { type PreparedRecordBarcode, resolveExportRecordLayout } from "./unified-record-layout.ts";

const MAX_COLOR_PAGES = 100;

type RenderedColorPiece = Omit<
  UnifiedPreparedPage,
  "displayRowIndex" | "sourceIndex" | "copyNumber" | "totalRecordCopies"
>;

function readSourceDimensions(source: DecodedImageSource): { width: number; height: number } {
  if ("naturalWidth" in source) {
    return {
      width: source.naturalWidth || source.width || 1,
      height: source.naturalHeight || source.height || 1,
    };
  }
  return { width: source.width || 1, height: source.height || 1 };
}

async function resolveUnifiedImages(
  doc: UnifiedDocument,
  services: UnifiedExportServices,
  signal?: AbortSignal,
): Promise<{
  readonly assetsById: Map<string, DecodedImageEntry>;
  readonly inlineBySource: Map<string, DecodedImageEntry>;
}> {
  const assetsById = new Map<string, DecodedImageEntry>();
  const inlineBySource = new Map<string, DecodedImageEntry>();

  const assetRefs = extractUnifiedAssetReferences(doc);
  if (assetRefs.length > 0) {
    const cache = services.imageCache ?? new ImageCache();
    await Promise.all(
      assetRefs.map(async (assetId) => {
        const cached = cache.get(assetId);
        if (cached) {
          assetsById.set(assetId, cached);
          return;
        }
        if (!services.imageLoader) return;
        try {
          const entry = await cache.load(assetId, services.imageLoader, signal);
          assetsById.set(assetId, entry);
        } catch {
          // Missing asset leaves placeholder blank rather than aborting export
        }
      }),
    );
  }

  const inlineSources = new Set<string>();
  for (const obj of doc.objects) {
    if (obj.type === "image" && !obj.asset_id && obj.inline_source) {
      inlineSources.add(obj.inline_source);
    }
  }
  if (inlineSources.size > 0) {
    const decodeInline = services.inlineImageLoader ?? editorCanvas.loadImage;
    await Promise.all(
      [...inlineSources].map(async (src) => {
        try {
          const decoded = await decodeInline(src);
          const dims = readSourceDimensions(decoded);
          inlineBySource.set(src, {
            assetId: src,
            source: decoded,
            width: dims.width,
            height: dims.height,
            estimatedBytes: dims.width * dims.height * 4,
          });
        } catch {
          // Missing inline source leaves placeholder blank
        }
      }),
    );
  }

  return { assetsById, inlineBySource };
}

/**
 * Renders an already-resolved per-record `bicolor_black_red` or `full_color` effective document
 * onto an offscreen canvas at exact target print pixel dimensions.
 * Shared by single-page, PNG, and batch export so every entry uses the exact same layout.
 */
export async function renderResolvedUnifiedColorPage(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
  dataContext: UnifiedPageDataContext = {},
  services: UnifiedExportServices = {},
  preloadedBarcodes?: ReadonlyMap<string, PreparedRecordBarcode> | null,
  skipFinalJudgment = false,
): Promise<UnifiedPageExportResult> {
  if (doc.color_mode === "monochrome") {
    throw new Error("COLOR_PIPELINE_RECEIVED_MONOCHROME");
  }
  const colorMode = doc.color_mode;
  const geometry = computeUnifiedExportGeometry(doc, targetSpec);
  const safeArea = resolveUnifiedSafeAreaBoxMm(doc, targetSpec.capabilities, targetSpec.profile, {
    printablePins: targetSpec.printablePins,
    settingsMarginMm: targetSpec.settingsMarginMm,
  });
  const simulateBicolor =
    targetSpec.simulateBicolor !== undefined
      ? targetSpec.simulateBicolor
      : colorMode === "bicolor_black_red";

  const canvas = createOffscreenCanvas(geometry.exportWidthPx, geometry.exportHeightPx);
  if (!canvas) {
    throw new Error("CANVAS_UNAVAILABLE");
  }
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) {
    throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  }
  applyCanvasFontLocale(canvas, ctx);

  const [{ assetsById, inlineBySource }, symbolLib] = await Promise.all([
    resolveUnifiedImages(doc, services, targetSpec.signal),
    (async (): Promise<SymbolLibrary | null> => {
      const hasSymbol = doc.objects.some(
        (obj) => obj.type === "symbol" && isEffectivelyVisible(doc, obj),
      );
      if (!hasSymbol) return null;
      if (services.symbolLibrary) return services.symbolLibrary;
      const loader = services.loadSymbolLibrary ?? (() => editorSymbols.loadSymbolLibrary());
      return loader().catch(() => null);
    })(),
  ]);

  const assets = services.assets ?? EMPTY_ASSET_REGISTRY;
  const pxPerMm = geometry.pxPerMm;
  const row = dataContext.row ?? {};
  const sequence = dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence;
  const index = dataContext.index ?? 0;
  const now = dataContext.now ?? new Date();
  const warnings: string[] = [];

  ctx.save();
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.translate(geometry.offsetXpx, geometry.offsetYpx);

  const padLeftMm = Math.max(
    geometry.bleedMm.left,
    geometry.offsetXpx > 0 ? geometry.offsetXpx / pxPerMm + 0.5 : 0,
  );
  const padTopMm = Math.max(
    geometry.bleedMm.top,
    geometry.offsetYpx > 0 ? geometry.offsetYpx / pxPerMm + 0.5 : 0,
  );
  const rightGapPx =
    canvas.width - (geometry.offsetXpx + mmToStagePx(geometry.canvasWidthMm, pxPerMm));
  const bottomGapPx =
    canvas.height - (geometry.offsetYpx + mmToStagePx(geometry.canvasHeightMm, pxPerMm));
  const coverBleed: BleedEdgesMm = {
    top: padTopMm,
    right: Math.max(geometry.bleedMm.right, rightGapPx > 0 ? rightGapPx / pxPerMm + 0.5 : 0),
    bottom: Math.max(geometry.bleedMm.bottom, bottomGapPx > 0 ? bottomGapPx / pxPerMm + 0.5 : 0),
    left: padLeftMm,
  };

  const bgImageEntry =
    doc.background.kind === "image" ? assetsById.get(doc.background.asset_id) : undefined;
  drawUnifiedColorBackground(ctx, doc, coverBleed, pxPerMm, assets, bgImageEntry, {
    applyBicolorToImages: simulateBicolor && targetSpec.bicolorMode === undefined,
  });

  if (doc.page_frame) {
    const resolvedLabelShape =
      targetSpec.labelShape !== undefined
        ? targetSpec.labelShape
        : resolveEffectiveLabelShape({
            profile: (targetSpec.profile ?? null) as unknown as LabelShapeProfileLike | null,
            adapter: targetSpec.capabilities?.adapter,
            documentShape: doc.canvas.label_shape,
          }).shape;
    drawUnifiedPageFrameOnContext(
      ctx,
      doc.page_frame,
      colorMode,
      geometry.canvasWidthMm,
      geometry.canvasHeightMm,
      pxPerMm,
      assets,
      {
        marginsMm: safeArea.guide,
        labelShape: resolvedLabelShape,
        orientation: doc.canvas.orientation,
        uprightBitmap: Boolean(targetSpec.profile?.upright_bitmap),
      },
    );
  }

  const hiddenIds = new Set(
    doc.objects.filter((obj) => !isEffectivelyVisible(doc, obj)).map((obj) => obj.id),
  );
  const tableGroupById = new Map<string, UnifiedTableGroup>(doc.table_groups.map((t) => [t.id, t]));
  const drawnTables = new Set<string>();

  for (const obj of doc.objects) {
    if (!isEffectivelyVisible(doc, obj)) continue;
    const effectiveOpacity = colorMode === "bicolor_black_red" ? 1 : obj.opacity;
    if (effectiveOpacity <= 0) continue;

    if (obj.type === "shape" && obj.shape_kind === "rect" && obj.table_group) {
      if (!drawnTables.has(obj.table_group)) {
        drawnTables.add(obj.table_group);
        const grid = computeUnifiedTableGrid(
          doc.objects,
          doc.table_groups,
          obj.table_group,
          colorMode,
          { feedDpi: geometry.baseDpi, headDpi: geometry.baseDpi, hiddenIds },
        );
        if (grid) {
          ctx.save();
          ctx.globalAlpha = effectiveOpacity;
          drawUnifiedTableGridOnContext(ctx, grid, tableGroupById.get(obj.table_group), colorMode);
          ctx.restore();
        }
      }
      continue;
    }

    const renderObj = obj;
    const wPx = mmToStagePx(renderObj.width_mm, pxPerMm);
    const hPx = mmToStagePx(renderObj.height_mm, pxPerMm);
    const centerX = mmToStagePx(renderObj.x_mm, pxPerMm) + wPx / 2;
    const centerY = mmToStagePx(renderObj.y_mm, pxPerMm) + hPx / 2;

    ctx.save();
    ctx.globalAlpha = effectiveOpacity;
    ctx.translate(centerX, centerY);
    if (renderObj.rotation_deg !== 0) {
      ctx.rotate((renderObj.rotation_deg * Math.PI) / 180);
    }
    ctx.scale(renderObj.flip_x ? -1 : 1, renderObj.flip_y ? -1 : 1);
    ctx.translate(-wPx / 2, -hPx / 2);

    await drawColorObjectLocal(ctx, renderObj, {
      colorMode,
      pxPerMm,
      baseDpi: geometry.baseDpi,
      layoutDpi: doc.canvas.dpi,
      canvasSpec: doc.canvas,
      wPx,
      hPx,
      assets,
      assetsById,
      inlineBySource,
      symbolLib,
      simulateBicolor,
      explicitBicolorMode: targetSpec.bicolorMode,
      row,
      sequence,
      index,
      now,
      draft: Boolean(targetSpec.draft),
      services,
      warnings,
      preloadedBarcodes,
    });

    ctx.restore();
  }

  const cutLines = doc.canvas.cut_lines;
  if (cutLines && cutLines.length > 0) {
    drawCutLines(ctx, cutLines, {
      canvasWidthMm: geometry.canvasWidthMm,
      mirrorOutput: false,
      pxPerMm,
      forOutput: true,
      printableOnly: true,
    });
  }

  ctx.restore();

  const mirrorOutput =
    targetSpec.mirrorOutput !== undefined ? targetSpec.mirrorOutput : doc.mirror_output;
  if (mirrorOutput) {
    const buffer = createOffscreenCanvas(canvas.width, canvas.height);
    if (buffer) {
      buffer.getContext("2d")?.drawImage(canvas, 0, 0);
      ctx.save();
      ctx.translate(canvas.width, 0);
      ctx.scale(-1, 1);
      ctx.drawImage(buffer, 0, 0);
      ctx.restore();
    }
  }

  if (simulateBicolor) {
    applyBicolorSimulationToCanvas(canvas, targetSpec.bicolorMode ?? "threshold");
  }

  if (!skipFinalJudgment && !targetSpec.draft) {
    const judgmentSafeArea =
      targetSpec.boundsProfile || targetSpec.boundsCapabilities
        ? resolveUnifiedSafeAreaBoxMm(
            doc,
            targetSpec.boundsCapabilities ?? targetSpec.capabilities,
            targetSpec.boundsProfile ?? targetSpec.profile,
            {
              printablePins: targetSpec.printablePins,
              settingsMarginMm: targetSpec.boundsSettingsMarginMm ?? targetSpec.settingsMarginMm,
            },
          )
        : safeArea;
    const judgment = await judgeFinalOutputPages([
      buildColorPageJudgmentInput({
        doc,
        canvas,
        geometry,
        targetSpec,
        mirrorOutput,
        physicalInsetMm: judgmentSafeArea.physical.physicalInsetMm,
        dataContext: { row, sequence, index, now },
        assets: services.assets ?? null,
        existingWarnings: warnings,
      }),
    ]);
    if (!judgment.canSubmit) {
      throw new Error(judgment.blockingMessage ?? t("uPrint.err.emptyLabel"));
    }
    warnings.push(...judgment.warnings);
  }

  const encodePng = targetSpec.encodePng !== false;
  const pngBase64 = encodePng ? (canvas.toDataURL("image/png").split(",")[1] ?? null) : null;

  return {
    canvas,
    pngBase64,
    monochromePngBase64: null,
    widthPx: geometry.exportWidthPx,
    heightPx: geometry.exportHeightPx,
    widthMm: geometry.canvasWidthMm + geometry.bleedMm.left + geometry.bleedMm.right,
    heightMm: geometry.canvasHeightMm + geometry.bleedMm.top + geometry.bleedMm.bottom,
    colorMode,
    geometry,
    warnings: [...new Set(warnings)],
    monochrome: null,
  };
}

function buildColorPageJudgmentInput(params: {
  readonly doc: UnifiedDocument;
  readonly canvas: HTMLCanvasElement;
  readonly geometry: UnifiedPageExportResult["geometry"];
  readonly targetSpec: UnifiedExportTargetSpec;
  readonly mirrorOutput: boolean;
  readonly physicalInsetMm: { top: number; right: number; bottom: number; left: number };
  readonly dataContext: {
    readonly row?: Record<string, string>;
    readonly sequence?: UnifiedDocument["sequence"] | null;
    readonly index?: number;
    readonly now?: Date;
  };
  readonly assets: UnifiedExportServices["assets"] | null;
  readonly existingWarnings: readonly string[];
  readonly piece?: {
    x: number;
    y: number;
    width: number;
    height: number;
    width_mm: number;
    height_mm: number;
  } | null;
  readonly fullRenderedPx?: { width: number; height: number } | null;
  readonly displayRowNumber?: number | null;
  readonly tileNumber?: number;
  readonly totalTiles?: number;
}): FinalOutputPageInput {
  const { doc, canvas, geometry, targetSpec, piece } = params;
  const isExactBounds = Boolean(targetSpec.exactCanvasBounds);
  const boundsProfile = isExactBounds
    ? null
    : (targetSpec.boundsProfile ?? targetSpec.profile ?? null);
  const boundsCapabilities = isExactBounds
    ? null
    : (targetSpec.boundsCapabilities ?? targetSpec.capabilities ?? null);
  const isTiled = Boolean(piece && params.fullRenderedPx);
  const judgmentDoc = params.mirrorOutput ? transformDocumentForOutputSpace(doc, "flip_x") : doc;
  return {
    doc: judgmentDoc,
    canvas,
    wireWidthPx: piece ? piece.width : geometry.exportWidthPx,
    wireHeightPx: piece ? piece.height : geometry.exportHeightPx,
    widthMm: piece ? piece.width_mm : geometry.canvasWidthMm,
    heightMm: piece ? piece.height_mm : geometry.canvasHeightMm,
    offsetXpx: isTiled ? 0 : geometry.offsetXpx,
    offsetYpx: isTiled ? 0 : geometry.offsetYpx,
    printableWidthPx: piece ? piece.width : Math.round(geometry.canvasWidthMm * geometry.pxPerMm),
    printableHeightPx: piece
      ? piece.height
      : Math.round(geometry.canvasHeightMm * geometry.pxPerMm),
    feedDpi: geometry.feedDpi,
    headDpi: geometry.headDpi,
    profile: boundsProfile,
    capabilities: boundsCapabilities,
    labelShape: isExactBounds ? null : targetSpec.labelShape,
    uprightBitmap: Boolean(boundsProfile?.upright_bitmap),
    mirrorOutput: false,
    bicolorMode: targetSpec.bicolorMode ?? "threshold",
    displayRowNumber: params.displayRowNumber ?? null,
    tileNumber: params.tileNumber ?? 1,
    totalTiles: params.totalTiles ?? 1,
    tileRectMm:
      piece && params.fullRenderedPx
        ? {
            xMm: (piece.x / Math.max(1, params.fullRenderedPx.width)) * doc.canvas.width_mm,
            yMm: (piece.y / Math.max(1, params.fullRenderedPx.height)) * doc.canvas.height_mm,
            widthMm: piece.width_mm,
            heightMm: piece.height_mm,
          }
        : null,
    fullPageWidthMm: doc.canvas.width_mm,
    fullPageHeightMm: doc.canvas.height_mm,
    physicalInsetMm: isExactBounds ? null : params.physicalInsetMm,
    dataContext: params.dataContext,
    assets: params.assets,
    existingWarnings: params.existingWarnings,
  };
}

/**
 * Renders a single `bicolor_black_red` or `full_color` unified v3 document onto an offscreen
 * canvas at exact target print pixel dimensions, resolving per-record layout once through
 * `resolveExportRecordLayout` so single-page and batch outputs are pixel-identical.
 */
export async function renderUnifiedColorPage(
  inputDoc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
  dataContext: UnifiedPageDataContext = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedPageExportResult> {
  if (inputDoc.color_mode === "monochrome") {
    throw new Error("COLOR_PIPELINE_RECEIVED_MONOCHROME");
  }
  const validation = validateUnifiedDocument(inputDoc);
  if (!validation.valid) {
    const first = validation.issues[0]?.code ?? "VALIDATION_FAILED";
    throw new Error(`EXPORT_DOCUMENT_INVALID:${first}`);
  }
  const allowAutoLength =
    !targetSpec.skipAutoFit &&
    !targetSpec.exactCanvasBounds &&
    targetSpec.allowAutoLength !== false;
  const resolved = await resolveExportRecordLayout(inputDoc, targetSpec, dataContext, services, {
    allowAutoLength,
    skipAutoFit: targetSpec.skipAutoFit,
  });
  const page = await renderResolvedUnifiedColorPage(
    resolved.layout.effectiveDocument,
    targetSpec,
    dataContext,
    services,
    resolved.preloadedBarcodes,
    true,
  );
  if (!targetSpec.draft) {
    const boundsWarnings = collectExportBoundsWarnings(
      inputDoc,
      targetSpec,
      dataContext,
      resolved.layout,
    );
    const effDoc = resolved.layout.effectiveDocument;
    const mirrorOutput =
      targetSpec.mirrorOutput !== undefined ? targetSpec.mirrorOutput : effDoc.mirror_output;
    const judgment = await judgeFinalOutputPages([
      buildColorPageJudgmentInput({
        doc: effDoc,
        canvas: page.canvas,
        geometry: page.geometry,
        targetSpec,
        mirrorOutput,
        physicalInsetMm: resolved.layout.safeArea.physical.physicalInsetMm,
        dataContext: {
          row: dataContext.row ?? {},
          sequence: dataContext.sequence !== undefined ? dataContext.sequence : inputDoc.sequence,
          index: dataContext.index ?? 0,
          ...(dataContext.now ? { now: dataContext.now } : {}),
        },
        assets: services.assets ?? null,
        existingWarnings: [...boundsWarnings, ...page.warnings],
      }),
    ]);
    if (!judgment.canSubmit) {
      throw new Error(judgment.blockingMessage ?? t("uPrint.err.emptyLabel"));
    }
    if (judgment.warnings.length > 0) {
      return { ...page, warnings: [...new Set([...page.warnings, ...judgment.warnings])] };
    }
  }
  return page;
}

function sliceColorTileToCanvas(
  source: HTMLCanvasElement,
  piece: { x: number; y: number; width: number; height: number },
): HTMLCanvasElement {
  const tileCanvas = createOffscreenCanvas(piece.width, piece.height);
  const ctx = tileCanvas?.getContext("2d", { willReadFrequently: true });
  if (!tileCanvas || !ctx) throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  ctx.fillStyle = "#FFFFFF";
  ctx.fillRect(0, 0, tileCanvas.width, tileCanvas.height);
  ctx.imageSmoothingEnabled = false;
  const copyW = Math.min(piece.width, source.width - piece.x);
  const copyH = Math.min(piece.height, source.height - piece.y);
  if (copyW > 0 && copyH > 0) {
    ctx.drawImage(source, piece.x, piece.y, copyW, copyH, 0, 0, copyW, copyH);
  }
  return tileCanvas;
}

/**
 * Multi-page batch export pipeline for `bicolor_black_red` and `full_color` unified documents
 * supporting data merge rows, sequences, frozen `jobNow`, `copies_column`, and optional tiling.
 */
export async function prepareUnifiedColorPages(
  doc: UnifiedDocument,
  planInput: UnifiedBatchPlanInput = {},
  targetSpec: UnifiedExportTargetSpec = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedBatchExportResult> {
  if (doc.color_mode === "monochrome") {
    throw new Error("COLOR_PIPELINE_RECEIVED_MONOCHROME");
  }
  const jobNow = planInput.now ?? new Date();
  const plan = resolveUnifiedPrintPlan(doc, planInput);
  const sequenceConfig = planInput.sequence !== undefined ? planInput.sequence : doc.sequence;
  const tiling = targetSpec.tiling?.enabled ? targetSpec.tiling : null;
  const allowAutoLength = targetSpec.allowAutoLength !== false;
  const autoRowLength = Boolean(targetSpec.autoRowLength);
  const spec = editorPage.splitMargins(
    projectUnifiedDocumentToMono(doc),
    targetSpec.capabilities ?? null,
    targetSpec.profile ?? null,
    { settingsMarginMm: targetSpec.settingsMarginMm ?? null },
  ).spec;
  const automatic =
    allowAutoLength && (autoRowLength || doc.canvas.length_mode === "auto") && !spec.fixedLength;
  const minLengthMm =
    doc.color_mode === "bicolor_black_red"
      ? Math.max(QL_BICOLOR_MIN_LENGTH_MM, spec.minFinalMm ?? 1)
      : Math.max(1, spec.minFinalMm ?? 1);
  const maxLengthMm =
    doc.color_mode === "bicolor_black_red"
      ? Math.min(QL_BICOLOR_MAX_LENGTH_MM, spec.maxFinalMm ?? QL_BICOLOR_MAX_LENGTH_MM)
      : Math.min(VC500W_MAX_LENGTH_MM, spec.maxFinalMm ?? VC500W_MAX_LENGTH_MM);

  const contentCheckOpts = {
    capabilities: targetSpec.capabilities ?? null,
    profile: targetSpec.profile ?? null,
    settingsMarginMm: targetSpec.settingsMarginMm ?? null,
    printablePins: targetSpec.printablePins,
    labelShape: targetSpec.labelShape,
    assets: services.assets ?? null,
  };
  if (
    !targetSpec.draft &&
    !hasVisiblePrintableContent(doc, contentCheckOpts) &&
    plan.uniqueEntries.length > 0
  ) {
    const first = plan.uniqueEntries[0];
    const hasDatasetRow =
      (first?.sourceIndex ?? -1) >= 0 ||
      Boolean(planInput.dataView && planInput.dataView.allRows.length > 0);
    const msg = t("uPrint.err.emptyLabel");
    throw new Error(
      hasDatasetRow && first ? `第 ${String(first.displayRowNumber)} 行：${msg}` : msg,
    );
  }

  const uniqueRendered: RenderedColorPiece[][] = [];
  const allWarnings: string[] = [];

  for (const [position, entry] of plan.uniqueEntries.entries()) {
    planInput.onProgress?.(position + 1, plan.uniqueEntries.length);
    const recordDataCtx: UnifiedPageDataContext = {
      row: entry.row,
      sequence: sequenceConfig,
      index: entry.serialIndex,
      now: jobNow,
    };
    const resolved = await resolveExportRecordLayout(doc, targetSpec, recordDataCtx, services, {
      allowAutoLength: automatic,
      forceAutoLength: automatic,
      minLengthMm,
      maxLengthMm,
    });
    if (automatic && resolved.layout.autoLength?.outOfUpperBound) {
      throw new Error(
        `长度超出 ${Number(resolved.layout.autoLength.minLengthMm.toFixed(2))}–${Number(resolved.layout.autoLength.maxLengthMm.toFixed(2))} mm`,
      );
    }
    const hasDatasetRow =
      entry.sourceIndex >= 0 ||
      Boolean(planInput.dataView && planInput.dataView.allRows.length > 0);
    const displayRowNumber = hasDatasetRow ? entry.displayRowNumber : null;
    const recordBoundsWarnings = collectExportBoundsWarnings(
      doc,
      targetSpec,
      recordDataCtx,
      resolved.layout,
    );
    allWarnings.push(...recordBoundsWarnings);
    const effDoc = resolved.layout.effectiveDocument;
    const rendered = await renderResolvedUnifiedColorPage(
      effDoc,
      { ...targetSpec, encodePng: !tiling, skipAutoFit: true },
      recordDataCtx,
      services,
      resolved.preloadedBarcodes,
      true,
    );
    allWarnings.push(...rendered.warnings);

    const rawPieces = tiling
      ? editorLayouts.tileGeometry(
          rendered.widthPx,
          rendered.heightPx,
          rendered.geometry.baseDpi,
          {
            width_mm: tiling.width_mm,
            height_mm: tiling.height_mm,
            overlap_mm: tiling.overlap_mm ?? 0,
          },
          rendered.geometry.baseDpi,
        )
      : [
          {
            x: 0,
            y: 0,
            width: rendered.widthPx,
            height: rendered.heightPx,
            width_mm: rendered.widthMm,
            height_mm: rendered.heightMm,
          },
        ];

    const chosenPieces = tiling
      ? filterSelectedTilePieces(rawPieces, tiling.selected_tiles)
      : rawPieces.map((piece, idx) => ({
          piece,
          tileNumber: idx + 1,
          totalTiles: rawPieces.length,
        }));

    const mirrorOutput =
      targetSpec.mirrorOutput !== undefined ? targetSpec.mirrorOutput : effDoc.mirror_output;

    const slicedTiles = chosenPieces.map(({ piece, tileNumber, totalTiles }) => {
      const tileCanvas = tiling ? sliceColorTileToCanvas(rendered.canvas, piece) : rendered.canvas;
      const pngBase64 = tiling
        ? (tileCanvas.toDataURL("image/png").split(",")[1] ?? "")
        : (rendered.pngBase64 ?? rendered.canvas.toDataURL("image/png").split(",")[1] ?? "");
      return { piece, tileNumber, totalTiles, tileCanvas, pngBase64 };
    });

    if (!targetSpec.draft && slicedTiles.length > 0) {
      const tileJudgmentInputs = slicedTiles.map(({ piece, tileNumber, totalTiles, tileCanvas }) =>
        buildColorPageJudgmentInput({
          doc: effDoc,
          canvas: tileCanvas,
          geometry: rendered.geometry,
          targetSpec,
          mirrorOutput,
          physicalInsetMm: resolved.layout.safeArea.physical.physicalInsetMm,
          dataContext: {
            row: entry.row,
            sequence: sequenceConfig,
            index: entry.serialIndex,
            now: jobNow,
          },
          assets: services.assets ?? null,
          existingWarnings: [...recordBoundsWarnings, ...rendered.warnings],
          piece: tiling ? piece : null,
          fullRenderedPx: tiling ? { width: rendered.widthPx, height: rendered.heightPx } : null,
          displayRowNumber,
          tileNumber,
          totalTiles,
        }),
      );
      const judgment = await judgeFinalOutputPages(tileJudgmentInputs);
      if (!judgment.canSubmit) {
        throw new Error(judgment.blockingMessage ?? t("uPrint.err.emptyLabel"));
      }
      allWarnings.push(...judgment.warnings);
    }

    uniqueRendered.push(
      slicedTiles.map(({ piece, tileNumber, totalTiles, pngBase64 }) => ({
        pngBase64,
        widthPx: piece.width,
        heightPx: piece.height,
        widthMm: piece.width_mm,
        heightMm: piece.height_mm,
        finalLengthMm: doc.canvas.orientation === "portrait" ? piece.height_mm : piece.width_mm,
        deviceMarginMm: 0,
        hasDeviceMargin: false,
        tileNumber,
        totalTiles,
        blackRatio: null,
      })),
    );
  }

  const maxPages = planInput.limits?.max_source_pages ?? MAX_COLOR_PAGES;
  const pages: UnifiedPreparedPage[] = [];
  for (const slot of plan.sourceSlots) {
    const pieces = uniqueRendered[slot.uniqueIndex] ?? [];
    if (pages.length + pieces.length > maxPages) {
      throw new Error(`EXPORT_PAGE_LIMIT_EXCEEDED:${String(maxPages)}`);
    }
    for (const piece of pieces) {
      pages.push({
        ...piece,
        displayRowIndex: slot.displayRowNumber - 1,
        sourceIndex: slot.sourceIndex,
        copyNumber: slot.copyNumber,
        totalRecordCopies: slot.totalRecordCopies,
      });
    }
  }

  return {
    colorMode: doc.color_mode,
    jobNow,
    pages,
    warnings: [...new Set(allWarnings)],
    deviceMarginDots: null,
    deviceMarginMm: null,
    plan,
    nextSequence: computeNextSequenceAfterPrint(sequenceConfig, plan),
  };
}
