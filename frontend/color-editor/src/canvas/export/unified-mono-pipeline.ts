import { t } from "../../i18n/index.ts";
import {
  type LabelShapeProfileLike,
  type MonoImageSettings,
  resolveEffectiveLabelShape,
  transformDocumentForOutputSpace,
  type UnifiedDocument,
} from "../../model/index.ts";
import {
  designMatch,
  editorLayouts,
  editorModel,
  editorPage,
  type MonoSequence,
} from "../../shared-mono/index.ts";
import { resolveUnifiedSafeAreaBoxMm } from "../../store/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import {
  compositeLayeredMonochromeCanvas,
  hasVisibleImageWithMonoSettings,
  isNeutralMonoImageSettings,
  NEUTRAL_MONO_IMAGE_SETTINGS,
  type PerImageMonoLayers,
  projectUnifiedDocumentToMono,
  renderUnifiedMonoDocument,
} from "../mono-bridge/index.ts";
import {
  flipCanvasVerticalInPlace,
  flipMaskVertical,
  rotateCanvas180InPlace,
  rotateMask180,
} from "./bitmap-transforms.ts";
import { drawCutLines, isCutLinePrintable } from "./cut-line-render.ts";
import { type FinalOutputPageInput, judgeFinalOutputPages } from "./final-output-page-judgment.ts";
import type {
  UnifiedBatchExportResult,
  UnifiedBatchPlanInput,
  UnifiedExportServices,
  UnifiedExportTargetSpec,
  UnifiedMonochromeImageResult,
  UnifiedPageDataContext,
  UnifiedPageExportResult,
  UnifiedPreparedPage,
} from "./types.ts";
import { collectExportBoundsWarnings } from "./unified-bounds-warnings.ts";
import {
  computeNextSequenceAfterPrint,
  computeUnifiedExportGeometry,
  filterSelectedTilePieces,
  resolveUnifiedPrintPlan,
} from "./unified-geometry.ts";
import {
  buildAssetImageLoader,
  buildMonoApiAdapter,
  convertPngToMonochrome,
  hasVisiblePrintableContent,
  normalizeMonoOutputSettings,
  prepareUnifiedMonoDocumentForNative,
  sliceTileCanvas,
} from "./unified-mono-prep.ts";
import { type PreparedRecordBarcode, resolveExportRecordLayout } from "./unified-record-layout.ts";

export {
  autoLengthUnifiedDocument,
  convertPngToMonochrome,
  hasVisiblePrintableContent,
  normalizeMonoOutputSettings,
  type PreparedUnifiedMonoNativeDoc,
  type PrintableContentCheckOptions,
  prepareUnifiedMonoDocumentForNative,
} from "./unified-mono-prep.ts";

const MAX_MONO_SOURCE_PAGES = 100;

async function renderUnifiedMonoPageInternal(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec,
  dataContext: UnifiedPageDataContext,
  services: UnifiedExportServices,
  trackPerImageMonoLayers: boolean,
  skipAutoFit = false,
  pageFrameRotationDeg = 0,
  layoutResolved = false,
  preloadedBarcodes?: ReadonlyMap<string, PreparedRecordBarcode> | null,
): Promise<{
  readonly page: UnifiedPageExportResult;
  readonly perImageMonoLayers: PerImageMonoLayers | null;
}> {
  const geometry = computeUnifiedExportGeometry(doc, targetSpec);
  const resolvedLabelShape =
    targetSpec.labelShape !== undefined
      ? targetSpec.labelShape
      : resolveEffectiveLabelShape({
          profile: (targetSpec.profile ?? null) as unknown as LabelShapeProfileLike | null,
          adapter: targetSpec.capabilities?.adapter,
          documentShape: doc.canvas.label_shape,
        }).shape;
  const mirrorOutput =
    targetSpec.mirrorOutput !== undefined
      ? targetSpec.mirrorOutput
      : targetSpec.profile
        ? false
        : doc.mirror_output;
  const encodePng = targetSpec.encodePng !== false;

  const docSettings =
    targetSpec.rasterizeMonochrome === true
      ? normalizeMonoOutputSettings(doc.image_settings)
      : null;
  const shouldTrackLayers =
    trackPerImageMonoLayers ||
    (docSettings !== null &&
      hasVisibleImageWithMonoSettings(doc) &&
      !isNeutralMonoImageSettings(docSettings));

  const safeAreaMarginsMm = skipAutoFit
    ? doc.canvas.margins_mm
    : resolveUnifiedSafeAreaBoxMm(doc, targetSpec.capabilities, targetSpec.profile, {
        settingsMarginMm: targetSpec.settingsMarginMm,
      }).guide;

  const baseResult = await renderUnifiedMonoDocument(doc, {
    api: buildMonoApiAdapter(services),
    row: dataContext.row ?? {},
    sequence: dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence,
    index: dataContext.index ?? 0,
    now: dataContext.now ?? new Date(),
    draft: targetSpec.draft ?? false,
    feed_dpi: geometry.feedDpi,
    head_dpi: geometry.headDpi,
    dots_per_mm: geometry.dotsPerMm,
    mirror_output: mirrorOutput,
    barcodeTypes: services.barcodeTypes ?? [],
    viewScale: targetSpec.viewScale,
    encodePng,
    symbolLibrary: services.symbolLibrary ?? null,
    loadSymbolLibrary: services.loadSymbolLibrary,
    loadAssetImage: buildAssetImageLoader(services),
    loadInlineImage: services.inlineImageLoader,
    assets: services.assets ?? EMPTY_ASSET_REGISTRY,
    labelShape: resolvedLabelShape,
    uprightBitmap: Boolean(targetSpec.profile?.upright_bitmap),
    pageFrameRotationDeg,
    safeAreaMarginsMm,
    trackPerImageMonoLayers: shouldTrackLayers,
    skipAutoFit,
    layoutResolved,
    preloadedBarcodes,
  });

  const canvas = baseResult.canvas;
  let pngBase64 = baseResult.png_base64;
  const perImageMonoLayers = baseResult.perImageMonoLayers ?? null;

  const printableCutLines = (doc.canvas.cut_lines ?? []).filter(isCutLinePrintable);
  if (printableCutLines.length > 0 && baseResult.width > 0 && baseResult.height > 0) {
    const scaleX = baseResult.width / Math.max(0.1, doc.canvas.width_mm);
    const scaleY = baseResult.height / Math.max(0.1, doc.canvas.height_mm);
    const basePxPerMm = Math.min(scaleX, scaleY);
    const drawOnTarget = (target: HTMLCanvasElement) => {
      const ctx = target.getContext("2d");
      if (!ctx) return;
      ctx.save();
      ctx.scale(scaleX / basePxPerMm, scaleY / basePxPerMm);
      drawCutLines(ctx, printableCutLines, {
        canvasWidthMm: doc.canvas.width_mm,
        mirrorOutput,
        pxPerMm: basePxPerMm,
        forOutput: true,
        printableOnly: true,
      });
      ctx.restore();
    };
    drawOnTarget(canvas);
    if (perImageMonoLayers?.baseCanvas) {
      drawOnTarget(perImageMonoLayers.baseCanvas);
    }
    if (encodePng) {
      pngBase64 = canvas.toDataURL("image/png").split(",")[1] ?? pngBase64;
    }
  }

  const warnings = [...baseResult.warnings];
  let monochrome: UnifiedMonochromeImageResult | null = null;
  if (targetSpec.rasterizeMonochrome === true && docSettings !== null) {
    let payloadBase64 = pngBase64 ?? canvas.toDataURL("image/png").split(",")[1] ?? "";
    let convertSettings: MonoImageSettings = docSettings;
    if (perImageMonoLayers && !isNeutralMonoImageSettings(docSettings)) {
      const composited = compositeLayeredMonochromeCanvas(
        perImageMonoLayers.baseCanvas,
        canvas,
        perImageMonoLayers.overrideMask,
        docSettings,
      );
      payloadBase64 = composited.toDataURL("image/png").split(",")[1] ?? "";
      convertSettings = { ...NEUTRAL_MONO_IMAGE_SETTINGS };
    }
    monochrome = await convertPngToMonochrome(payloadBase64, convertSettings, services);
    if (monochrome.width !== baseResult.width || monochrome.height !== baseResult.height) {
      throw new Error("MONO_RASTER_DIMENSION_MISMATCH");
    }
    if (monochrome.warnings?.length) {
      warnings.push(...monochrome.warnings);
    }
  }

  return {
    page: {
      canvas,
      pngBase64,
      monochromePngBase64: monochrome?.png_base64 ?? null,
      widthPx: baseResult.width,
      heightPx: baseResult.height,
      widthMm: doc.canvas.width_mm,
      heightMm: doc.canvas.height_mm,
      colorMode: "monochrome",
      geometry,
      warnings: [...new Set(warnings)],
      monochrome,
    },
    perImageMonoLayers,
  };
}

/**
 * Renders a single v3 monochrome page through `src/canvas/mono-bridge/::renderUnifiedMonoDocument`.
 * For standard monochrome documents (`page_frame === null` and no downgraded stickers), delegates
 * directly with zero transformation so v1 golden fixtures achieve 0-pixel RGBA parity.
 */
export async function renderUnifiedMonoPage(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
  dataContext: UnifiedPageDataContext = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedPageExportResult> {
  const allowAutoLength = !targetSpec.exactCanvasBounds && targetSpec.allowAutoLength !== false;
  const resolved = await resolveExportRecordLayout(doc, targetSpec, dataContext, services, {
    allowAutoLength,
  });
  const { page } = await renderUnifiedMonoPageInternal(
    resolved.layout.effectiveDocument,
    targetSpec,
    dataContext,
    services,
    false,
    true,
    0,
    true,
    resolved.preloadedBarcodes,
  );
  if (!targetSpec.draft) {
    const settings = normalizeMonoOutputSettings(doc.image_settings);
    const effDoc = resolved.layout.effectiveDocument;
    const isExactBounds = Boolean(targetSpec.exactCanvasBounds);
    const mirrorOutput =
      targetSpec.mirrorOutput !== undefined ? targetSpec.mirrorOutput : effDoc.mirror_output;
    const judgmentDoc = mirrorOutput ? transformDocumentForOutputSpace(effDoc, "flip_x") : effDoc;
    const judgmentProfile = isExactBounds
      ? null
      : (targetSpec.boundsProfile ?? targetSpec.profile ?? null);
    const judgmentCaps = isExactBounds
      ? null
      : (targetSpec.boundsCapabilities ?? targetSpec.capabilities ?? null);
    const judgment = await judgeFinalOutputPages([
      {
        doc: judgmentDoc,
        layout: resolved.layout,
        canvas: page.canvas,
        finalPngBase64: page.monochromePngBase64,
        reportedBlackRatio: page.monochrome?.black_ratio ?? null,
        wireWidthPx: page.widthPx,
        wireHeightPx: page.heightPx,
        widthMm: page.widthMm,
        heightMm: page.heightMm,
        feedDpi: page.geometry.feedDpi,
        headDpi: page.geometry.headDpi,
        profile: judgmentProfile,
        capabilities: judgmentCaps,
        labelShape: isExactBounds ? null : targetSpec.labelShape,
        uprightBitmap: Boolean(judgmentProfile?.upright_bitmap),
        mirrorOutput: false,
        monoThreshold: settings.threshold ?? 128,
        physicalInsetMm: isExactBounds ? null : resolved.layout.safeArea.physical.physicalInsetMm,
        dataContext: {
          row: dataContext.row ?? {},
          sequence: dataContext.sequence !== undefined ? dataContext.sequence : doc.sequence,
          index: dataContext.index ?? 0,
          ...(dataContext.now ? { now: dataContext.now } : {}),
        },
        assets: services.assets ?? null,
        existingWarnings: page.warnings,
      },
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

/**
 * Full batch preparation pipeline for monochrome documents:
 * - Single frozen `jobNow` timestamp across all pages;
 * - Data merge row-by-row, sequence indexing, `copies_column`, and uniform copies;
 * - Auto-length per unique entry;
 * - Shared `jobDeviceMarginDots` across multi-page native jobs;
 * - Portrait -90° rotation & feed-margin cropping;
 * - Mirror rule (`false` when native `profile` handles mirror; `doc.mirror_output` otherwise);
 * - Tiling + selected tile filtering + crisp slicing;
 * - `POST /api/images/monochrome` 1-bit rasterization + `padMonochromePage` native padding;
 * - 100-source-page limit enforcement + `nextSequenceAfterPrint`.
 */
export async function prepareUnifiedMonoPages(
  doc: UnifiedDocument,
  planInput: UnifiedBatchPlanInput = {},
  targetSpec: UnifiedExportTargetSpec = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedBatchExportResult> {
  const settings = normalizeMonoOutputSettings(doc.image_settings);
  const jobNow = planInput.now ?? new Date();
  const plan = resolveUnifiedPrintPlan(doc, planInput);
  const sequenceConfig = planInput.sequence !== undefined ? planInput.sequence : doc.sequence;
  const profile = targetSpec.profile ?? null;
  const capabilities = targetSpec.capabilities ?? null;
  const settingsMarginMm = targetSpec.settingsMarginMm ?? null;
  const tiling = targetSpec.tiling?.enabled ? targetSpec.tiling : null;
  const allowAutoLength = targetSpec.allowAutoLength !== false;
  const autoRowLength = Boolean(targetSpec.autoRowLength);
  const hasMonoService = Boolean(services.convertMonochromeImage || services.api);
  const shouldRasterize =
    targetSpec.rasterizeMonochrome !== undefined ? targetSpec.rasterizeMonochrome : hasMonoService;
  const enforcePadding = targetSpec.enforceNativePadding !== false;

  const baseMonoDoc = projectUnifiedDocumentToMono(doc);
  const spec = editorPage.splitMargins(baseMonoDoc, capabilities, profile, {
    settingsMarginMm,
  }).spec;
  const automatic =
    allowAutoLength &&
    (autoRowLength || doc.canvas.length_mode === "auto") &&
    !spec.fixedLength &&
    !spec.upright;

  const contentCheckOpts = {
    capabilities,
    profile,
    settingsMarginMm,
    labelShape: targetSpec.labelShape,
    assets: services.assets ?? null,
  };
  const docHasPrintableContent = hasVisiblePrintableContent(doc, contentCheckOpts);
  if (!targetSpec.draft && !docHasPrintableContent && plan.uniqueEntries.length > 0) {
    const first = plan.uniqueEntries[0];
    const hasDatasetRow =
      (first?.sourceIndex ?? -1) >= 0 ||
      Boolean(planInput.dataView && planInput.dataView.allRows.length > 0);
    const msg = t("uPrint.err.emptyLabel");
    throw new Error(
      hasDatasetRow && first ? `第 ${String(first.displayRowNumber)} 行：${msg}` : msg,
    );
  }

  const resolvedRecords = await Promise.all(
    plan.uniqueEntries.map(async (entry) => {
      const resolved = await resolveExportRecordLayout(
        doc,
        targetSpec,
        {
          row: entry.row,
          sequence: sequenceConfig,
          index: entry.serialIndex,
          now: jobNow,
        },
        services,
        {
          allowAutoLength: automatic,
          forceAutoLength: automatic,
          minLengthMm: spec.minFinalMm,
          maxLengthMm: spec.maxFinalMm,
        },
      );
      if (automatic && resolved.layout.autoLength?.outOfUpperBound) {
        throw new Error(
          `长度超出 ${Number(resolved.layout.autoLength.minLengthMm.toFixed(2))}–${Number(resolved.layout.autoLength.maxLengthMm.toFixed(2))} mm`,
        );
      }
      return resolved;
    }),
  );
  const pageDocs = resolvedRecords.map((r) => r.layout.effectiveDocument);

  let jobDeviceMarginDots: number | null = null;
  const explicitMargins = editorPage.hasExplicitMargins(baseMonoDoc);
  if (profile && explicitMargins && !tiling && spec.hasDeviceMargin && pageDocs.length > 0) {
    jobDeviceMarginDots = Math.min(
      ...pageDocs.map(
        (pageDoc) =>
          editorPage.splitMargins(projectUnifiedDocumentToMono(pageDoc), capabilities, profile)
            .deviceMarginDots,
      ),
    );
  }

  const uniqueRendered: Array<
    Array<
      Omit<
        UnifiedPreparedPage,
        "displayRowIndex" | "sourceIndex" | "copyNumber" | "totalRecordCopies"
      >
    >
  > = [];
  const allWarnings: string[] = [];

  for (const [position, entry] of plan.uniqueEntries.entries()) {
    planInput.onProgress?.(position + 1, plan.uniqueEntries.length);
    const record = resolvedRecords[position];
    const pageDoc = record?.layout.effectiveDocument ?? doc;
    const pageMono = projectUnifiedDocumentToMono(pageDoc);
    const rawMonoWarnings = editorModel.documentWarnings(
      pageMono,
      entry.row,
      sequenceConfig as MonoSequence | null,
      entry.serialIndex,
      { capabilities, profile, now: jobNow },
    );
    const pageHasPrintableContent = hasVisiblePrintableContent(pageDoc, contentCheckOpts);
    const nonBoundsWarnings = rawMonoWarnings.filter(
      (w) =>
        !w.includes("超出纸面") &&
        !w.includes("超出边距") &&
        !(pageHasPrintableContent && w === "标签没有可见对象"),
    );
    const warnings = [
      ...nonBoundsWarnings,
      ...collectExportBoundsWarnings(
        doc,
        targetSpec,
        {
          row: entry.row,
          sequence: sequenceConfig,
          index: entry.serialIndex,
          now: jobNow,
        },
        record?.layout ?? null,
      ),
    ];
    const hasDatasetRow =
      entry.sourceIndex >= 0 ||
      Boolean(planInput.dataView && planInput.dataView.allRows.length > 0);
    const displayRowNumber = hasDatasetRow ? entry.displayRowNumber : null;
    if (
      !targetSpec.draft &&
      nonBoundsWarnings.some(
        (w) =>
          w.includes("未绑定") ||
          w.includes("没有可见") ||
          w.includes("冲突") ||
          w.includes("偏移字段"),
      )
    ) {
      const normalized = nonBoundsWarnings.map((w) =>
        w === "标签没有可见对象" ? t("uPrint.err.emptyLabel") : w,
      );
      const message = normalized.join("；");
      throw new Error(
        displayRowNumber !== null ? `第 ${String(displayRowNumber)} 行：${message}` : message,
      );
    }

    const preparedOut = prepareUnifiedMonoDocumentForNative(pageDoc, capabilities, profile, {
      tiling: Boolean(tiling),
      deviceMarginDotsOverride: jobDeviceMarginDots,
      settingsMarginMm,
    });
    const renderDoc = preparedOut.doc;

    const requestedMirror =
      targetSpec.mirrorOutput !== undefined
        ? targetSpec.mirrorOutput
        : profile
          ? false
          : renderDoc.mirror_output;
    const applyRotatedVerticalMirror = Boolean(requestedMirror && preparedOut.rotated);
    const applyRotatedBackendMirrorComp = Boolean(
      !requestedMirror &&
        targetSpec.compensatePortraitRotationForBackendMirror &&
        preparedOut.rotated,
    );
    const renderMirror =
      applyRotatedVerticalMirror || applyRotatedBackendMirrorComp ? false : requestedMirror;

    const needsLayeredMono =
      shouldRasterize &&
      hasVisibleImageWithMonoSettings(renderDoc) &&
      !isNeutralMonoImageSettings(settings);
    const { page: renderedPage, perImageMonoLayers: rawPerImageLayers } =
      await renderUnifiedMonoPageInternal(
        renderDoc,
        {
          ...targetSpec,
          profile,
          capabilities,
          mirrorOutput: renderMirror,
          rasterizeMonochrome: false,
          encodePng: !applyRotatedVerticalMirror && !applyRotatedBackendMirrorComp,
        },
        {
          row: entry.row,
          sequence: sequenceConfig,
          index: entry.serialIndex,
          now: jobNow,
        },
        services,
        needsLayeredMono,
        true,
        preparedOut.rotated ? -90 : 0,
        true,
        record?.preloadedBarcodes ?? null,
      );

    let rendered = renderedPage;
    let perImageMonoLayers = rawPerImageLayers;
    if (applyRotatedVerticalMirror || applyRotatedBackendMirrorComp) {
      if (applyRotatedVerticalMirror) {
        flipCanvasVerticalInPlace(rendered.canvas);
        if (perImageMonoLayers) {
          flipCanvasVerticalInPlace(perImageMonoLayers.baseCanvas);
          perImageMonoLayers = {
            baseCanvas: perImageMonoLayers.baseCanvas,
            overrideMask: flipMaskVertical(
              perImageMonoLayers.overrideMask,
              rendered.widthPx,
              rendered.heightPx,
            ),
          };
        }
      } else {
        rotateCanvas180InPlace(rendered.canvas);
        if (perImageMonoLayers) {
          rotateCanvas180InPlace(perImageMonoLayers.baseCanvas);
          perImageMonoLayers = {
            baseCanvas: perImageMonoLayers.baseCanvas,
            overrideMask: rotateMask180(
              perImageMonoLayers.overrideMask,
              rendered.widthPx,
              rendered.heightPx,
            ),
          };
        }
      }
      rendered = {
        ...rendered,
        pngBase64: rendered.canvas.toDataURL("image/png").split(",")[1] ?? rendered.pngBase64,
      };
    }

    const rawPieces = tiling
      ? editorLayouts.tileGeometry(
          rendered.widthPx,
          rendered.heightPx,
          rendered.geometry.feedDpi,
          {
            width_mm: tiling.width_mm,
            height_mm: tiling.height_mm,
            overlap_mm: tiling.overlap_mm ?? 0,
          },
          rendered.geometry.headDpi,
        )
      : [
          {
            x: 0,
            y: 0,
            width: rendered.widthPx,
            height: rendered.heightPx,
            width_mm: renderDoc.canvas.width_mm,
            height_mm: renderDoc.canvas.height_mm,
          },
        ];

    const chosenPieces = tiling
      ? filterSelectedTilePieces(rawPieces, tiling.selected_tiles)
      : rawPieces.map((piece, idx) => ({
          piece,
          tileNumber: idx + 1,
          totalTiles: rawPieces.length,
        }));

    const renderedPieces: Array<
      Omit<
        UnifiedPreparedPage,
        "displayRowIndex" | "sourceIndex" | "copyNumber" | "totalRecordCopies"
      >
    > = [];
    const pieceJudgmentInputs: FinalOutputPageInput[] = [];
    const isExactBounds = Boolean(targetSpec.exactCanvasBounds);
    const boundsProfile = isExactBounds ? null : (targetSpec.boundsProfile ?? profile);
    const boundsCapabilities = isExactBounds
      ? null
      : (targetSpec.boundsCapabilities ?? capabilities);
    const judgmentDoc = transformDocumentForOutputSpace(
      renderDoc,
      applyRotatedVerticalMirror
        ? "flip_y"
        : applyRotatedBackendMirrorComp
          ? "rotate_180"
          : renderMirror
            ? "flip_x"
            : "none",
    );

    for (const { piece, tileNumber, totalTiles } of chosenPieces) {
      const pieceGeom = designMatch.nativePieceGeometry(piece, profile);
      const sliceCanvas = tiling ? sliceTileCanvas(rendered.canvas, piece) : rendered.canvas;
      const rawPayload = tiling
        ? (sliceCanvas.toDataURL("image/png").split(",")[1] ?? "")
        : (rendered.pngBase64 ?? rendered.canvas.toDataURL("image/png").split(",")[1] ?? "");

      let finalPng = rawPayload;
      let blackRatio: number | null = null;
      const pieceWarnings: string[] = [...warnings, ...rendered.warnings];

      if (shouldRasterize) {
        let rasterPayload = rawPayload;
        let rasterSettings = settings;
        if (needsLayeredMono && perImageMonoLayers) {
          const composited = compositeLayeredMonochromeCanvas(
            perImageMonoLayers.baseCanvas,
            rendered.canvas,
            perImageMonoLayers.overrideMask,
            settings,
            tiling ? piece : undefined,
          );
          rasterPayload = composited.toDataURL("image/png").split(",")[1] ?? "";
          rasterSettings = { ...NEUTRAL_MONO_IMAGE_SETTINGS };
        }
        const monoResult = await convertPngToMonochrome(rasterPayload, rasterSettings, services);
        if (monoResult.width !== piece.width || monoResult.height !== piece.height) {
          throw new Error("MONO_RASTER_DIMENSION_MISMATCH");
        }
        blackRatio = monoResult.black_ratio;
        if (monoResult.warnings?.length) {
          pieceWarnings.push(...monoResult.warnings);
        }
        finalPng =
          profile && enforcePadding
            ? await designMatch.padMonochromePage(monoResult, pieceGeom)
            : monoResult.png_base64;
      }

      const outWidthPx =
        shouldRasterize && profile && enforcePadding ? pieceGeom.width : piece.width;
      const outHeightPx =
        shouldRasterize && profile && enforcePadding ? pieceGeom.height : piece.height;
      const outputHeightMm = profile
        ? (pieceGeom.height / profile.head_dpi) * 25.4
        : piece.height_mm;
      const finalLengthMm = profile
        ? tiling
          ? (doc.canvas.orientation === "portrait" && !preparedOut.rotated
              ? piece.height_mm
              : piece.width_mm) +
            2 * preparedOut.split.deviceMarginMm
          : editorPage.displayLabelLengthMm(pageMono, preparedOut.split)
        : doc.canvas.orientation === "portrait"
          ? piece.height_mm
          : piece.width_mm;

      renderedPieces.push({
        pngBase64: finalPng,
        widthPx: outWidthPx,
        heightPx: outHeightPx,
        widthMm: piece.width_mm,
        heightMm: outputHeightMm,
        finalLengthMm,
        deviceMarginMm: preparedOut.split.deviceMarginMm,
        hasDeviceMargin: Boolean(profile && preparedOut.split.spec.hasDeviceMargin),
        tileNumber,
        totalTiles,
        blackRatio,
      });
      pieceJudgmentInputs.push({
        doc: judgmentDoc,
        canvas: sliceCanvas,
        finalPngBase64: shouldRasterize ? finalPng : null,
        reportedBlackRatio: blackRatio,
        wireWidthPx: outWidthPx,
        wireHeightPx: outHeightPx,
        widthMm: piece.width_mm,
        heightMm: shouldRasterize && profile && enforcePadding ? outputHeightMm : piece.height_mm,
        feedDpi: rendered.geometry.feedDpi,
        headDpi: rendered.geometry.headDpi,
        profile: boundsProfile,
        capabilities: boundsCapabilities,
        labelShape: isExactBounds ? null : targetSpec.labelShape,
        uprightBitmap: Boolean(boundsProfile?.upright_bitmap),
        mirrorOutput: false,
        monoThreshold: settings.threshold ?? 128,
        physicalInsetMm:
          !isExactBounds && !profile && record
            ? record.layout.safeArea.physical.physicalInsetMm
            : null,
        displayRowNumber,
        tileNumber,
        totalTiles,
        tileRectMm: tiling
          ? {
              xMm: (piece.x / Math.max(1, rendered.widthPx)) * renderDoc.canvas.width_mm,
              yMm: (piece.y / Math.max(1, rendered.heightPx)) * renderDoc.canvas.height_mm,
              widthMm: piece.width_mm,
              heightMm: piece.height_mm,
            }
          : null,
        fullPageWidthMm: renderDoc.canvas.width_mm,
        fullPageHeightMm: renderDoc.canvas.height_mm,
        dataContext: {
          row: entry.row,
          sequence: sequenceConfig,
          index: entry.serialIndex,
          now: jobNow,
        },
        assets: services.assets ?? null,
        existingWarnings: pieceWarnings,
      });
      allWarnings.push(...pieceWarnings);
    }

    if (!targetSpec.draft && pieceJudgmentInputs.length > 0) {
      const judgment = await judgeFinalOutputPages(pieceJudgmentInputs);
      if (!judgment.canSubmit) {
        throw new Error(judgment.blockingMessage ?? t("uPrint.err.emptyLabel"));
      }
      allWarnings.push(...judgment.warnings);
    }

    uniqueRendered.push(renderedPieces);
  }

  const maxPages = planInput.limits?.max_source_pages ?? MAX_MONO_SOURCE_PAGES;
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

  const deviceMarginMm =
    jobDeviceMarginDots !== null && profile
      ? (jobDeviceMarginDots * 25.4) / profile.feed_dpi
      : null;

  return {
    colorMode: "monochrome",
    jobNow,
    pages,
    warnings: [...new Set(allWarnings)],
    deviceMarginDots: jobDeviceMarginDots,
    deviceMarginMm,
    plan,
    nextSequence: computeNextSequenceAfterPrint(sequenceConfig, plan),
  };
}
