import {
  type LabelShape,
  type LabelShapeProfileLike,
  resolveEffectiveLabelShape,
  type UnifiedColorMode,
  type UnifiedDocument,
  validateUnifiedDocument,
} from "../../model/index.ts";
import { rotatePngBlob90Ccw as rotatePngBlob90CcwBase } from "./bitmap-transforms.ts";
import {
  applyLabelShapeToExportCanvas,
  applyLabelShapeToPngBase64Canvas,
  hasRenderableLabelShape,
  resolveExportShapeFlags,
} from "./label-shape-export.ts";
import type {
  UnifiedBatchExportResult,
  UnifiedBatchPlanInput,
  UnifiedExportPdfRequest,
  UnifiedExportServices,
  UnifiedExportShapeMode,
  UnifiedExportTargetSpec,
  UnifiedJsonExportResult,
  UnifiedPageDataContext,
  UnifiedPageExportResult,
  UnifiedPdfColorMode,
  UnifiedPdfExportResult,
  UnifiedPdfOrientation,
  UnifiedPngExportResult,
} from "./types.ts";
import { collectExportBoundsWarnings } from "./unified-bounds-warnings.ts";
import {
  prepareUnifiedColorPages,
  renderResolvedUnifiedColorPage,
  renderUnifiedColorPage,
} from "./unified-color-pipeline.ts";
import {
  buildSelectedObjectsUnifiedDocument,
  buildSingleRecordPrintPlan,
  resolveUnifiedExportRenderContext,
} from "./unified-geometry.ts";
import { prepareUnifiedMonoPages, renderUnifiedMonoPage } from "./unified-mono-pipeline.ts";
import {
  evaluatePrintableContentInPhysicalArea,
  formatBlankOrClippedError,
  isRenderedCanvasAllBlank,
} from "./unified-mono-prep.ts";
import {
  type PreparedRecordBarcode,
  resolveExportRecordLayout,
  resolveUnifiedExportTargetContext,
} from "./unified-record-layout.ts";

const MAX_PDF_PAGES = 100;

export function sanitizeExportFilename(title: string | undefined, ext: string): string {
  const cleaned = (title ?? "")
    .trim()
    .replace(/[\\/:*?"<>|]+/g, "_")
    .replace(/\s+/g, " ")
    .slice(0, 80);
  const base = cleaned.length > 0 ? cleaned : "label";
  const normalizedExt = ext.startsWith(".") ? ext : `.${ext}`;
  return base.toLowerCase().endsWith(normalizedExt.toLowerCase())
    ? base
    : `${base}${normalizedExt}`;
}

export function base64ToBlob(base64: string, mimeType: string): Blob {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mimeType });
}

export async function blobToBase64(blob: Blob): Promise<string> {
  const buffer = await blob.arrayBuffer();
  const bytes = new Uint8Array(buffer);
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

export function canvasToPngBlob(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise<Blob>((resolve, reject) => {
    if (typeof canvas.toBlob === "function") {
      canvas.toBlob((result) => {
        if (result) resolve(result);
        else reject(new Error("CANVAS_TO_BLOB_FAILED"));
      }, "image/png");
      return;
    }
    try {
      const b64 = canvas.toDataURL("image/png").split(",")[1];
      if (!b64) {
        reject(new Error("CANVAS_TO_BLOB_FAILED"));
        return;
      }
      resolve(base64ToBlob(b64, "image/png"));
    } catch {
      reject(new Error("CANVAS_TO_BLOB_UNSUPPORTED"));
    }
  });
}

/**
 * Rotates a PNG `Blob` 90° clockwise (used when sending portrait color labels to print engines).
 */
export async function rotatePngBlob90Cw(blob: Blob): Promise<Blob> {
  const url = URL.createObjectURL(blob);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error("PNG_ROTATE_LOAD_FAILED"));
      el.src = url;
    });
    const canvas = document.createElement("canvas");
    canvas.width = img.naturalHeight || img.height;
    canvas.height = img.naturalWidth || img.width;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
    ctx.translate(canvas.width, 0);
    ctx.rotate(Math.PI / 2);
    ctx.drawImage(img, 0, 0);
    return await canvasToPngBlob(canvas);
  } finally {
    URL.revokeObjectURL(url);
  }
}

/**
 * Rotates a PNG `Blob` 90° counter-clockwise (used for portrait bicolor pages when the backend
 * applies horizontal mirroring so `FlipX(R_-90) == R_+90(FlipX)`).
 */
export function rotatePngBlob90Ccw(blob: Blob): Promise<Blob> {
  return rotatePngBlob90CcwBase(blob, canvasToPngBlob);
}

export function triggerFileDownload(blob: Blob, filename: string): void {
  if (typeof document === "undefined" || typeof URL.createObjectURL !== "function") return;
  const url = URL.createObjectURL(blob);
  try {
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = filename;
    anchor.rel = "noopener";
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
  } finally {
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
}

/**
 * Maps a unified document `color_mode` to the backend `POST /api/export/pdf` `color_mode` field.
 */
export function pdfColorModeForDocument(colorMode: UnifiedColorMode): UnifiedPdfColorMode {
  if (colorMode === "monochrome") return "monochrome";
  if (colorMode === "bicolor_black_red") return "bicolor_black_red";
  return "full_color";
}

/**
 * Unified single-page offline export entrypoint dispatching by `doc.color_mode`:
 * - `"monochrome"`: Canvas2D monochrome bridge (`renderUnifiedMonoDocument`) + optional `/api/images/monochrome`;
 * - `"bicolor_black_red"`: 300 DPI bicolor separation pipeline;
 * - `"full_color"`: dynamic VC-500W DPI + overprint bleed pipeline.
 */
export function exportUnifiedPage(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
  dataContext: UnifiedPageDataContext = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedPageExportResult> {
  if (doc.color_mode === "monochrome") {
    return renderUnifiedMonoPage(doc, targetSpec, dataContext, services);
  }
  return renderUnifiedColorPage(doc, targetSpec, dataContext, services);
}

/**
 * Unified multi-page batch export entrypoint supporting data merge, sequences, frozen `jobNow`,
 * copies / `copies_column`, auto-length, margins/portrait rotation, and tiling across all modes.
 */
export function exportUnifiedPages(
  doc: UnifiedDocument,
  planInput: UnifiedBatchPlanInput = {},
  targetSpec: UnifiedExportTargetSpec = {},
  services: UnifiedExportServices = {},
): Promise<UnifiedBatchExportResult> {
  if (doc.color_mode === "monochrome") {
    return prepareUnifiedMonoPages(doc, planInput, targetSpec, services);
  }
  return prepareUnifiedColorPages(doc, planInput, targetSpec, services);
}

export interface UnifiedPngExportOptions {
  readonly title?: string;
  readonly selectedOnly?: boolean;
  readonly selectedIds?: readonly string[] | ReadonlySet<string>;
  readonly useDeviceResolution?: boolean;
  readonly shapeMode?: UnifiedExportShapeMode;
  readonly clipToShape?: boolean;
  readonly drawOutline?: boolean;
  readonly labelShape?: LabelShape | null;
  readonly targetSpec?: UnifiedExportTargetSpec;
  readonly dataContext?: UnifiedPageDataContext;
  readonly services?: UnifiedExportServices;
  readonly download?: boolean;
}

/**
 * Exports a single unified label (or only selected objects) as a PNG `Blob`.
 * Monochrome exports route through `/api/images/monochrome` when a host service is provided
 * so the downloaded PNG matches 1-bit print dithering.
 */
export async function exportUnifiedPng(
  doc: UnifiedDocument,
  options: UnifiedPngExportOptions = {},
): Promise<UnifiedPngExportResult> {
  const selectedOnly = Boolean(options.selectedOnly);
  const services = options.services ?? {};
  const baseTarget = options.targetSpec ?? {};

  const targetCtx = resolveUnifiedExportTargetContext(doc, {
    useDeviceResolution: options.useDeviceResolution,
    selectedOnly,
    baseTarget,
  });
  const renderCtx = targetCtx.renderCtx;

  const singleRecord = buildSingleRecordPrintPlan(doc, options.dataContext);
  const singleDataCtx = singleRecord.dataContext;

  let workingDoc = doc;
  let selectionPreloadedBarcodes: ReadonlyMap<string, PreparedRecordBarcode> | null = null;
  if (selectedOnly) {
    // Resolve the current record ONCE at the export target resolution (including dynamic barcodes,
    // auto-fit, and auto-length), then crop & freeze selected objects and reuse the exact same
    // preloaded target-DPI barcodes during rendering without mutating `doc`.
    const preResolved = await resolveExportRecordLayout(
      doc,
      targetCtx.wholePageTarget,
      singleDataCtx,
      services,
      { allowAutoLength: baseTarget.allowAutoLength !== false },
    );
    workingDoc = buildSelectedObjectsUnifiedDocument(doc, options.selectedIds ?? [], {
      resolvedLayout: preResolved.layout,
      dataContext: singleDataCtx,
      capabilities: targetCtx.wholePageTarget.capabilities ?? null,
      profile: targetCtx.wholePageTarget.profile ?? null,
      settingsMarginMm: targetCtx.wholePageTarget.settingsMarginMm ?? null,
      printablePins: targetCtx.wholePageTarget.printablePins,
      strict: !baseTarget.draft,
    });
    if (preResolved.preloadedBarcodes.size > 0) {
      const reused = new Map<string, PreparedRecordBarcode>();
      for (const [id, entry] of preResolved.preloadedBarcodes) {
        reused.set(id, { ...entry, exceedsCanvas: undefined });
      }
      selectionPreloadedBarcodes = reused;
    }
  }

  const effectiveTarget: UnifiedExportTargetSpec = {
    ...targetCtx.effectiveTarget,
    ...(selectionPreloadedBarcodes ? { preloadedBarcodes: selectionPreloadedBarcodes } : {}),
  };

  const pngShapeFlags = resolveExportShapeFlags({
    shapeMode: options.shapeMode ?? baseTarget.shapeMode,
    clipToShape: options.clipToShape ?? baseTarget.clipToShape,
    drawOutline: options.drawOutline ?? baseTarget.drawOutline,
  });
  const wantsPngShape = pngShapeFlags.clipToShape || pngShapeFlags.drawOutline;
  const resolvedShape =
    !selectedOnly && wantsPngShape
      ? (options.labelShape ??
        baseTarget.labelShape ??
        resolveEffectiveLabelShape({
          profile: (baseTarget.profile ?? null) as unknown as LabelShapeProfileLike | null,
          adapter: baseTarget.capabilities?.adapter,
          documentShape: workingDoc.canvas.label_shape,
        }).shape)
      : null;
  const applyShape = wantsPngShape && hasRenderableLabelShape(resolvedShape) ? resolvedShape : null;

  if (workingDoc.color_mode === "monochrome") {
    const monoMirror =
      effectiveTarget.mirrorOutput !== undefined
        ? effectiveTarget.mirrorOutput
        : workingDoc.mirror_output;
    const monoPlan = selectedOnly
      ? buildSingleRecordPrintPlan(workingDoc, {
          row: singleDataCtx.row,
          index: singleDataCtx.index,
          sequence: workingDoc.sequence,
          now: singleDataCtx.now,
        })
      : singleRecord;
    const batch = await prepareUnifiedMonoPages(
      workingDoc,
      {
        plan: monoPlan.plan,
        currentRow: monoPlan.dataContext.row,
        currentIndex: monoPlan.dataContext.index,
        sequence: monoPlan.dataContext.sequence,
        now: monoPlan.dataContext.now,
      },
      { ...effectiveTarget, mirrorOutput: monoMirror, tiling: null },
      services,
    );
    const page = batch.pages[0];
    if (!page) {
      throw new Error("EXPORT_EMPTY_RESULT");
    }
    let blob: Blob;
    if (applyShape) {
      const monoRotated = Boolean(
        renderCtx.capabilities?.native &&
          renderCtx.profile &&
          !renderCtx.profile.upright_bitmap &&
          workingDoc.canvas.orientation === "portrait",
      );
      const shapedCanvas = await applyLabelShapeToPngBase64Canvas(page.pngBase64, {
        shape: applyShape,
        clipToShape: pngShapeFlags.clipToShape,
        drawOutline: pngShapeFlags.drawOutline,
        widthMm: page.widthMm,
        heightMm: page.heightMm,
        orientation: monoRotated ? "landscape" : workingDoc.canvas.orientation,
        uprightBitmap: Boolean(baseTarget.profile?.upright_bitmap),
        mirrorOutput: monoMirror,
      });
      blob = await canvasToPngBlob(shapedCanvas);
    } else {
      blob = base64ToBlob(page.pngBase64, "image/png");
    }
    const filename = sanitizeExportFilename(options.title, ".png");
    if (options.download) triggerFileDownload(blob, filename);
    return {
      blob,
      filename,
      widthPx: page.widthPx,
      heightPx: page.heightPx,
      widthMm: page.widthMm,
      heightMm: page.heightMm,
      colorMode: "monochrome",
      warnings: batch.warnings,
    };
  }

  const colorValidation = validateUnifiedDocument(workingDoc);
  if (!colorValidation.valid) {
    const first = colorValidation.issues[0]?.code ?? "VALIDATION_FAILED";
    throw new Error(`EXPORT_DOCUMENT_INVALID:${first}`);
  }
  const colorDataCtx = selectedOnly
    ? { ...singleDataCtx, sequence: workingDoc.sequence }
    : singleDataCtx;
  const resolvedColor = await resolveExportRecordLayout(
    workingDoc,
    effectiveTarget,
    colorDataCtx,
    services,
    {
      allowAutoLength:
        !selectedOnly &&
        !effectiveTarget.exactCanvasBounds &&
        effectiveTarget.allowAutoLength !== false,
      skipAutoFit: selectedOnly || effectiveTarget.skipAutoFit,
    },
  );
  if (!selectedOnly && !effectiveTarget.draft) {
    const contentEval = evaluatePrintableContentInPhysicalArea(workingDoc, resolvedColor.layout, {
      capabilities: effectiveTarget.capabilities ?? null,
      profile: effectiveTarget.profile ?? null,
      settingsMarginMm: effectiveTarget.settingsMarginMm ?? null,
      printablePins: effectiveTarget.printablePins,
      labelShape: applyShape ?? effectiveTarget.labelShape,
      assets: services.assets ?? null,
      dataContext: colorDataCtx,
    });
    if (!contentEval.ok) {
      throw new Error(formatBlankOrClippedError(contentEval.reason));
    }
  }
  const boundsWarnings = collectExportBoundsWarnings(
    workingDoc,
    effectiveTarget,
    colorDataCtx,
    resolvedColor.layout,
  );
  const page = await renderResolvedUnifiedColorPage(
    resolvedColor.layout.effectiveDocument,
    { ...effectiveTarget, encodePng: false, skipAutoFit: true },
    colorDataCtx,
    services,
    resolvedColor.preloadedBarcodes,
  );
  let outputCanvas = page.canvas;
  if (applyShape) {
    const mirrorOutput =
      effectiveTarget.mirrorOutput !== undefined
        ? effectiveTarget.mirrorOutput
        : workingDoc.mirror_output;
    const printableW = page.geometry.canvasWidthMm * page.geometry.pxPerMm;
    const printableH = page.geometry.canvasHeightMm * page.geometry.pxPerMm;
    const offsetXpx = mirrorOutput
      ? page.canvas.width - page.geometry.offsetXpx - printableW
      : page.geometry.offsetXpx;
    outputCanvas = applyLabelShapeToExportCanvas(page.canvas, {
      shape: applyShape,
      clipToShape: pngShapeFlags.clipToShape,
      drawOutline: pngShapeFlags.drawOutline,
      widthMm: page.geometry.canvasWidthMm,
      heightMm: page.geometry.canvasHeightMm,
      orientation: workingDoc.canvas.orientation,
      uprightBitmap: Boolean(baseTarget.profile?.upright_bitmap),
      mirrorOutput,
      offsetXpx,
      offsetYpx: page.geometry.offsetYpx,
      printableWidthPx: printableW,
      printableHeightPx: printableH,
    });
  }
  if (!selectedOnly && !effectiveTarget.draft && isRenderedCanvasAllBlank(outputCanvas)) {
    const hasOverflow = boundsWarnings.some(
      (w) => w.includes("超出标签") || w.includes("超出可打印"),
    );
    throw new Error(formatBlankOrClippedError(hasOverflow ? "clipped" : "empty"));
  }
  const blob = await canvasToPngBlob(outputCanvas);
  const filename = sanitizeExportFilename(options.title, ".png");
  if (options.download) triggerFileDownload(blob, filename);
  return {
    blob,
    filename,
    widthPx: page.widthPx,
    heightPx: page.heightPx,
    widthMm: page.widthMm,
    heightMm: page.heightMm,
    colorMode: page.colorMode,
    warnings: [...new Set([...boundsWarnings, ...page.warnings])],
  };
}

export interface UnifiedPdfExportOptions {
  readonly title?: string;
  readonly useDeviceResolution?: boolean;
  readonly shapeMode?: UnifiedExportShapeMode;
  readonly clipToShape?: boolean;
  readonly drawOutline?: boolean;
  readonly labelShape?: LabelShape | null;
  readonly planInput?: UnifiedBatchPlanInput;
  readonly targetSpec?: UnifiedExportTargetSpec;
  readonly services: UnifiedExportServices;
  readonly download?: boolean;
}

/**
 * Exports one or more unified pages via `POST /api/export/pdf`, automatically selecting
 * 1-bit `DeviceGray` (`color_mode: "monochrome"`) or 8-bit `DeviceRGB` (`bicolor_black_red` / `full_color`),
 * and forwarding effective label shape, orientation, upright bitmap flag, and clip/outline toggles.
 */
export async function exportUnifiedPdf(
  doc: UnifiedDocument,
  options: UnifiedPdfExportOptions,
): Promise<UnifiedPdfExportResult> {
  const { services } = options;
  if (!services.exportPdf && !services.api) {
    throw new Error("PDF_EXPORT_SERVICE_REQUIRED");
  }
  const baseTarget = options.targetSpec ?? {};
  const renderCtx = resolveUnifiedExportRenderContext({
    useDeviceResolution: options.useDeviceResolution,
    selectedOnly: false,
    profile: baseTarget.profile ?? null,
    capabilities: baseTarget.capabilities ?? null,
    settingsMarginMm: baseTarget.settingsMarginMm ?? null,
  });

  const batch = await exportUnifiedPages(
    doc,
    {
      ...options.planInput,
      limits: {
        max_source_pages: MAX_PDF_PAGES,
        max_copies: MAX_PDF_PAGES,
        max_output_pages: MAX_PDF_PAGES,
        ...(options.planInput?.limits ?? {}),
      },
    },
    {
      ...baseTarget,
      profile: renderCtx.profile,
      capabilities: renderCtx.capabilities,
      settingsMarginMm: renderCtx.settingsMarginMm,
      boundsProfile: renderCtx.boundsContext.profile,
      boundsCapabilities: renderCtx.boundsContext.capabilities,
      boundsSettingsMarginMm: renderCtx.boundsContext.settingsMarginMm,
      mirrorOutput:
        baseTarget.mirrorOutput !== undefined ? baseTarget.mirrorOutput : doc.mirror_output,
      rasterizeMonochrome: doc.color_mode === "monochrome",
    },
    services,
  );

  if (batch.pages.length === 0) {
    throw new Error("EXPORT_EMPTY_RESULT");
  }
  if (batch.pages.length > MAX_PDF_PAGES) {
    throw new Error(`EXPORT_PAGE_LIMIT_EXCEEDED:${String(MAX_PDF_PAGES)}`);
  }

  const resolvedShape = baseTarget.tiling?.enabled
    ? null
    : options.labelShape !== undefined
      ? options.labelShape
      : baseTarget.labelShape !== undefined
        ? baseTarget.labelShape
        : resolveEffectiveLabelShape({
            profile: (baseTarget.profile ?? null) as unknown as LabelShapeProfileLike | null,
            adapter: baseTarget.capabilities?.adapter,
            documentShape: doc.canvas.label_shape,
          }).shape;

  const pdfColorMode = pdfColorModeForDocument(doc.color_mode);
  const title = (options.title ?? "").trim() || "label";
  let shapePayload: Partial<UnifiedExportPdfRequest> = {};
  if (resolvedShape) {
    const monoRotated = Boolean(
      doc.color_mode === "monochrome" &&
        renderCtx.capabilities?.native &&
        renderCtx.profile &&
        !renderCtx.profile.upright_bitmap &&
        doc.canvas.orientation === "portrait",
    );
    const pdfOrientation: UnifiedPdfOrientation = monoRotated
      ? "landscape"
      : doc.canvas.orientation === "portrait"
        ? "portrait"
        : "landscape";
    const explicitMode = options.shapeMode ?? baseTarget.shapeMode;
    const clipToShape =
      options.clipToShape ??
      baseTarget.clipToShape ??
      (explicitMode !== undefined ? explicitMode === "clip" : true);
    const drawOutline =
      options.drawOutline ??
      baseTarget.drawOutline ??
      (explicitMode !== undefined ? explicitMode === "outline" : false);
    shapePayload = {
      label_shape: resolvedShape,
      orientation: pdfOrientation,
      upright_bitmap: Boolean(baseTarget.profile?.upright_bitmap),
      clip_to_shape: clipToShape,
      draw_outline: drawOutline,
    };
  }
  const payload: UnifiedExportPdfRequest = {
    pages: batch.pages.map((page) => ({
      png_base64: page.pngBase64,
      width_mm: page.widthMm,
      height_mm: page.heightMm,
    })),
    title,
    color_mode: pdfColorMode,
    ...shapePayload,
  };

  let response: { pdf_base64: string; pages: number };
  if (services.exportPdf) {
    response = await services.exportPdf(payload);
  } else if (services.api) {
    const raw = await services.api(
      "/api/export/pdf",
      "POST",
      payload as unknown as Record<string, unknown>,
    );
    response = {
      pdf_base64: String(raw.pdf_base64 ?? ""),
      pages: Number(raw.pages ?? batch.pages.length),
    };
  } else {
    throw new Error("PDF_EXPORT_SERVICE_REQUIRED");
  }

  const blob = base64ToBlob(response.pdf_base64, "application/pdf");
  const filename = sanitizeExportFilename(options.title, ".pdf");
  if (options.download) triggerFileDownload(blob, filename);

  return {
    blob,
    filename,
    pageCount: response.pages,
    colorMode: doc.color_mode,
    pdfColorMode,
    warnings: batch.warnings,
  };
}

export interface UnifiedJsonExportOptions {
  readonly title?: string;
  readonly pretty?: boolean;
  readonly download?: boolean;
}

/**
 * Validates and exports a v3 `UnifiedDocument` as a UTF-8 JSON file (`schema_version: 3`).
 */
export function exportUnifiedJson(
  doc: UnifiedDocument,
  options: UnifiedJsonExportOptions = {},
): UnifiedJsonExportResult {
  const validation = validateUnifiedDocument(doc);
  if (!validation.valid) {
    const first = validation.issues[0]?.code ?? "VALIDATION_FAILED";
    throw new Error(`EXPORT_DOCUMENT_INVALID:${first}`);
  }
  const pretty = options.pretty !== false;
  const json = pretty ? `${JSON.stringify(doc, null, 2)}\n` : JSON.stringify(doc);
  const blob = new Blob([json], { type: "application/json;charset=utf-8" });
  const filename = sanitizeExportFilename(options.title, ".json");
  if (options.download) triggerFileDownload(blob, filename);
  return { blob, json, filename };
}
