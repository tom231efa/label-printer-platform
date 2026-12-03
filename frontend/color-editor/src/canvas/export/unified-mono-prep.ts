import { t } from "../../i18n/index.ts";
import {
  createDefaultMonoImageSettings,
  isEffectivelyVisible,
  type LabelShape,
  type LabelShapeProfileLike,
  type MonoImageSettings,
  resolveEffectiveLabelShape,
  resolvePageFrameBoxMm,
  type SequenceSpec,
  type UnifiedDocument,
} from "../../model/index.ts";
import {
  editorPage,
  type MarginSplit,
  type PrintCapabilities,
  type PrintModeProfile,
} from "../../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  type EffectiveDocumentLayoutResult,
  resolveEffectiveDocumentLayout,
  resolveUnifiedSafeAreaBoxMm,
  type TextSizeMeasureOptions,
} from "../../store/index.ts";
import { type CanvasAssetRegistry, EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { type DecodedImageSource, ImageCache } from "../image-cache.ts";
import { type MonoBridgeApiFn, projectUnifiedDocumentToMono } from "../mono-bridge/index.ts";
import { isCutLinePrintable } from "./cut-line-render.ts";
import { compileFinalOutputMask } from "./final-output-mask.ts";
import { countCanvasInkPixels, evaluateObjectsAgainstMask } from "./final-output-page-judgment.ts";
import type { UnifiedExportServices, UnifiedMonochromeImageResult } from "./types.ts";

export function buildMonoApiAdapter(services: UnifiedExportServices): MonoBridgeApiFn | undefined {
  if (services.api) return services.api;
  if (!services.generateBarcode && !services.convertMonochromeImage) return undefined;
  return async (url: string, method?: string, body?: unknown): Promise<Record<string, unknown>> => {
    if (url === "/api/barcodes" && services.generateBarcode) {
      return services.generateBarcode((body ?? {}) as Record<string, unknown>);
    }
    if (url === "/api/images/monochrome" && services.convertMonochromeImage) {
      const payload = (body ?? {}) as {
        payload_base64?: string;
        settings?: Partial<MonoImageSettings>;
      };
      const res = await services.convertMonochromeImage(
        payload.payload_base64 ?? "",
        payload.settings,
      );
      return res as unknown as Record<string, unknown>;
    }
    throw new Error(`MONO_API_UNSUPPORTED:${method ?? "GET"}:${url}`);
  };
}

export function buildAssetImageLoader(
  services: UnifiedExportServices,
): ((assetId: string) => Promise<DecodedImageSource>) | undefined {
  if (!services.imageCache && !services.imageLoader) return undefined;
  const cache = services.imageCache ?? new ImageCache();
  return async (assetId: string): Promise<DecodedImageSource> => {
    const cached = cache.get(assetId);
    if (cached) return cached.source;
    if (services.imageLoader) {
      const entry = await cache.load(assetId, services.imageLoader);
      return entry.source;
    }
    throw new Error(`ASSET_LOADER_UNAVAILABLE:${assetId}`);
  };
}

/**
 * Merges document `image_settings` with defaults and clears `target_width`/`target_height`
 * so `/api/images/monochrome` preserves exact rendered canvas pixel dimensions.
 */
export function normalizeMonoOutputSettings(
  settings: Partial<MonoImageSettings> | null | undefined,
): MonoImageSettings {
  const merged: MonoImageSettings = {
    ...createDefaultMonoImageSettings(),
    ...(settings ?? {}),
    target_width: null,
    target_height: null,
  };
  const ranges: ReadonlyArray<[keyof MonoImageSettings, number, number]> = [
    ["threshold", 0, 255],
    ["brightness", -1, 1],
    ["contrast", 0.1, 3],
    ["gamma", 0.2, 4],
    ["sharpen", 0, 2],
    ["adaptive_window", 3, 101],
    ["adaptive_k", 0, 1],
  ];
  for (const [key, min, max] of ranges) {
    const val = Number(merged[key]);
    if (!Number.isFinite(val) || val < min || val > max) {
      throw new Error(`MONO_SETTINGS_OUT_OF_RANGE:${String(key)}`);
    }
  }
  const threshold = Number(merged.threshold ?? 128);
  if (!Number.isInteger(threshold)) {
    throw new Error("MONO_SETTINGS_INVALID_THRESHOLD");
  }
  const adaptiveWindow = Number(merged.adaptive_window ?? 25);
  if (!Number.isInteger(adaptiveWindow) || adaptiveWindow % 2 === 0) {
    throw new Error("MONO_SETTINGS_INVALID_ADAPTIVE_WINDOW");
  }
  return merged;
}

/**
 * Converts an RGBA PNG base64 string to 1-bit monochrome PNG via injected host service
 * (`POST /api/images/monochrome`).
 */
export async function convertPngToMonochrome(
  pngBase64: string,
  settings: Partial<MonoImageSettings>,
  services: UnifiedExportServices,
): Promise<UnifiedMonochromeImageResult> {
  if (services.convertMonochromeImage) {
    return services.convertMonochromeImage(pngBase64, settings);
  }
  if (services.api) {
    const raw = await services.api("/api/images/monochrome", "POST", {
      payload_base64: pngBase64,
      settings,
    });
    return {
      png_base64: String(raw.png_base64 ?? ""),
      width: Number(raw.width ?? 0),
      height: Number(raw.height ?? 0),
      threshold_used: typeof raw.threshold_used === "number" ? raw.threshold_used : undefined,
      black_ratio: Number(raw.black_ratio ?? 0),
      elapsed_ms: typeof raw.elapsed_ms === "number" ? raw.elapsed_ms : undefined,
      warnings: Array.isArray(raw.warnings) ? (raw.warnings as string[]) : [],
    };
  }
  throw new Error("MONO_CONVERT_SERVICE_REQUIRED");
}

export interface PrintableContentCheckOptions {
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly settingsMarginMm?: number | null;
  readonly printablePins?: number;
  readonly labelShape?: LabelShape | null;
  readonly assets?: CanvasAssetRegistry | null;
}

function isPureWhiteOrTransparentColor(color: string | null | undefined): boolean {
  if (!color) return true;
  const norm = color.trim().toUpperCase();
  return (
    norm === "#FFF" ||
    norm === "#FFFFFF" ||
    norm === "#FFFFFFFF" ||
    norm === "WHITE" ||
    norm === "TRANSPARENT" ||
    norm === "NONE"
  );
}

/**
 * Single source of truth for deciding whether a unified document has any visible printable
 * content across monochrome, bicolor_black_red, and full_color modes:
 * - any effectively visible object;
 * - any printable cut line;
 * - a visible `page_frame` whose resolved frame box is non-empty;
 * - a non-white background (color, pattern, or opaque image) in color/bicolor modes.
 */
export function hasVisiblePrintableContent(
  doc: UnifiedDocument,
  options: PrintableContentCheckOptions = {},
): boolean {
  if (doc.objects.some((o) => isEffectivelyVisible(doc, o))) {
    return true;
  }
  if ((doc.canvas.cut_lines ?? []).some(isCutLinePrintable)) {
    return true;
  }

  const assets = options.assets && options.assets !== EMPTY_ASSET_REGISTRY ? options.assets : null;

  if (doc.page_frame && doc.page_frame.frame_id.trim().length > 0) {
    const frameKnown = !assets || assets.getFrame(doc.page_frame.frame_id) !== undefined;
    const frameHasInk =
      doc.color_mode === "monochrome" ||
      !isPureWhiteOrTransparentColor(doc.page_frame.primary_color) ||
      !isPureWhiteOrTransparentColor(doc.page_frame.secondary_color);
    if (frameKnown && frameHasInk) {
      const safeArea = resolveUnifiedSafeAreaBoxMm(doc, options.capabilities, options.profile, {
        settingsMarginMm: options.settingsMarginMm ?? null,
        printablePins: options.printablePins,
      });
      const resolvedLabelShape =
        options.labelShape !== undefined
          ? options.labelShape
          : resolveEffectiveLabelShape({
              profile: (options.profile ?? null) as unknown as LabelShapeProfileLike | null,
              adapter: options.capabilities?.adapter,
              documentShape: doc.canvas.label_shape,
            }).shape;
      const box = resolvePageFrameBoxMm({
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        marginsMm: safeArea.guide,
        labelShape: resolvedLabelShape,
        orientation: doc.canvas.orientation,
        uprightBitmap: Boolean(options.profile?.upright_bitmap),
        insetMm: doc.page_frame.inset_mm,
      });
      if (box) return true;
    }
  }

  if (doc.color_mode !== "monochrome") {
    const bg = doc.background;
    if (bg.kind === "color" && !isPureWhiteOrTransparentColor(bg.color)) {
      return true;
    }
    if (bg.kind === "pattern" && bg.pattern_id.trim().length > 0) {
      if (!assets || assets.getPattern(bg.pattern_id) !== undefined) {
        return true;
      }
    }
    if (bg.kind === "image" && bg.asset_id.trim().length > 0 && bg.opacity > 0) {
      return true;
    }
  }

  return false;
}

export type PrintableContentFailureReason = "empty" | "clipped";

export type PrintableContentEvaluation =
  | { readonly ok: true }
  | { readonly ok: false; readonly reason: PrintableContentFailureReason };

/** Formats a concise user-facing error for empty or fully clipped blank output. */
export function formatBlankOrClippedError(
  reason: PrintableContentFailureReason,
  displayRowNumber?: number | null,
): string {
  const msg =
    reason === "clipped" ? t("uPrint.err.contentClippedBlank") : t("uPrint.err.emptyLabel");
  return typeof displayRowNumber === "number" && displayRowNumber > 0
    ? `第 ${String(displayRowNumber)} 行：${msg}`
    : msg;
}

/**
 * Verifies that a resolved record layout actually puts visible ink inside the physical printable
 * area (including special-shape outlines, center holes, laminate strips, and mask keepout zones)
 * using the shared `compileFinalOutputMask` + `evaluateObjectsAgainstMask` source of truth.
 */
export function evaluatePrintableContentInPhysicalArea(
  _doc: UnifiedDocument,
  layout: EffectiveDocumentLayoutResult,
  options: PrintableContentCheckOptions & { readonly dataContext?: TextSizeMeasureOptions } = {},
): PrintableContentEvaluation {
  const effDoc = layout.effectiveDocument;
  const effCanvas = effDoc.canvas;
  const assets = options.assets && options.assets !== EMPTY_ASSET_REGISTRY ? options.assets : null;
  const dpi = Math.max(72, effCanvas.dpi || 300);

  const mask = compileFinalOutputMask({
    wireWidthPx: Math.max(1, Math.round((effCanvas.width_mm * dpi) / 25.4)),
    wireHeightPx: Math.max(1, Math.round((effCanvas.height_mm * dpi) / 25.4)),
    widthMm: effCanvas.width_mm,
    heightMm: effCanvas.height_mm,
    orientation: effCanvas.orientation,
    uprightBitmap: Boolean(options.profile?.upright_bitmap),
    labelShape: options.labelShape,
    documentShape: effCanvas.label_shape,
    profile: options.profile,
    capabilities: options.capabilities,
    physicalInsetMm: layout.safeArea.physical.physicalInsetMm,
  });

  const evalRes = evaluateObjectsAgainstMask(
    effDoc,
    mask,
    options.dataContext,
    "threshold",
    assets,
  );
  if (evalRes.anyGeometricInkInside) {
    return { ok: true };
  }
  if (!evalRes.anyVisibleObject || !evalRes.anyVisualInk) {
    return { ok: false, reason: "empty" };
  }
  return { ok: false, reason: "clipped" };
}

/**
 * Pixel-level blank check delegating to `countCanvasInkPixels`:
 * - Uses actual white-composited RGB (`rW < 255 || gW < 255 || bW < 255`), so valid light
 *   full-color pixels such as `#FEFEFE` are NOT treated as blank.
 * - Returns `false` under non-rasterizing stub runtimes (happy-dom) so geometric mask checks
 *   remain authoritative in unit tests.
 */
export function isRenderedCanvasAllBlank(canvas: HTMLCanvasElement): boolean {
  const stats = countCanvasInkPixels(canvas, "full_color");
  if (!stats) return false;
  return stats.inkPixels <= 0;
}

/**
 * Auto-calculates feed-axis length for a v3 document across monochrome, bicolor, and full_color
 * via the single source of truth `resolveEffectiveDocumentLayout`.
 *
 * Never mutates the input document and never applies batch-only recovery shifts: canvas,
 * single-page export, and batch export share the exact same per-record positions and length.
 */
export function autoLengthUnifiedDocument(
  doc: UnifiedDocument,
  options: {
    readonly row?: Record<string, string>;
    readonly sequence?: SequenceSpec | null;
    readonly index?: number;
    readonly now?: Date;
    readonly fitText?: boolean;
    readonly capabilities?: PrintCapabilities | null;
    readonly profile?: PrintModeProfile | null;
    readonly settingsMarginMm?: number | null;
    readonly printablePins?: number;
    readonly labelShape?: LabelShape | null;
    readonly assets?: CanvasAssetRegistry | null;
    readonly minLengthMm?: number;
    readonly maxLengthMm?: number;
    readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  } = {},
): UnifiedDocument {
  const visible = doc.objects.filter((o) => isEffectivelyVisible(doc, o));
  const hasPrintable =
    visible.length > 0 ||
    hasVisiblePrintableContent(doc, {
      capabilities: options.capabilities,
      profile: options.profile,
      settingsMarginMm: options.settingsMarginMm,
      printablePins: options.printablePins,
      labelShape: options.labelShape,
      assets: options.assets,
    });
  if (!hasPrintable) {
    throw new Error(t("uPrint.err.emptyLabel"));
  }

  const resolved = resolveEffectiveDocumentLayout(doc, {
    capabilities: options.capabilities ?? null,
    profile: options.profile ?? null,
    settingsMarginMm: options.settingsMarginMm ?? null,
    printablePins: options.printablePins,
    minLengthMm: options.minLengthMm,
    maxLengthMm: options.maxLengthMm,
    row: options.row,
    sequence: options.sequence !== undefined ? options.sequence : doc.sequence,
    index: options.index,
    now: options.now,
    barcodeMetricsById: options.barcodeMetricsById,
    allowAutoLength: true,
    forceAutoLength: true,
    layoutDpi: doc.canvas.dpi,
    skipAutoFit: options.fitText === false,
  });

  if (resolved.autoLength?.outOfUpperBound) {
    throw new Error(
      `长度超出 ${Number(resolved.autoLength.minLengthMm.toFixed(2))}–${Number(resolved.autoLength.maxLengthMm.toFixed(2))} mm`,
    );
  }

  return structuredClone(resolved.effectiveDocument);
}

export interface PreparedUnifiedMonoNativeDoc {
  readonly doc: UnifiedDocument;
  readonly split: MarginSplit;
  readonly rotated: boolean;
  readonly finalLengthMm: number;
  readonly imageLengthMm: number;
}

/**
 * Prepares a v3 monochrome document for native printer output:
 * 1. Rotates portrait documents -90° CCW on non-upright native devices (matching `web/editor-page.js`);
 * 2. Strips device-supplied feed margins from both ends when explicit margins apply and not tiling.
 */
export function prepareUnifiedMonoDocumentForNative(
  doc: UnifiedDocument,
  capabilities: PrintCapabilities | null = null,
  profile: PrintModeProfile | null = null,
  options: {
    readonly tiling?: boolean;
    readonly deviceMarginDotsOverride?: number | null;
    readonly settingsMarginMm?: number | null;
  } = {},
): PreparedUnifiedMonoNativeDoc {
  const monoDoc = projectUnifiedDocumentToMono(doc);
  const split = editorPage.splitMargins(monoDoc, capabilities, profile, {
    deviceMarginDotsOverride: options.deviceMarginDotsOverride ?? null,
    settingsMarginMm: options.settingsMarginMm ?? null,
  });
  const out = structuredClone(doc);
  const rotated =
    split.spec.native && !profile?.upright_bitmap && out.canvas.orientation === "portrait";

  if (rotated) {
    const oldW = out.canvas.width_mm;
    const oldH = out.canvas.height_mm;
    const prevMargins = out.canvas.margins_mm;
    out.canvas.width_mm = oldH;
    out.canvas.height_mm = oldW;
    out.canvas.orientation = "landscape";
    out.canvas.margins_mm = {
      top: prevMargins.right,
      right: prevMargins.bottom,
      bottom: prevMargins.left,
      left: prevMargins.top,
    };
    for (const obj of out.objects) {
      const cx = obj.x_mm + obj.width_mm / 2;
      const cy = obj.y_mm + obj.height_mm / 2;
      const ncx = cy;
      const ncy = oldW - cx;
      obj.x_mm = ncx - obj.width_mm / 2;
      obj.y_mm = ncy - obj.height_mm / 2;
      if ((obj.type === "text" || obj.type === "datetime") && obj.auto_fit_anchor) {
        const ax = obj.auto_fit_anchor.x_mm;
        const ay = obj.auto_fit_anchor.y_mm;
        obj.auto_fit_anchor = { x_mm: ay, y_mm: oldW - ax };
      }
      obj.rotation_deg = (Number(obj.rotation_deg) || 0) - 90;
    }
    for (const region of out.guide_regions) {
      const rx = region.x_mm;
      const ry = region.y_mm;
      const rw = region.width_mm;
      const rh = region.height_mm;
      region.x_mm = ry;
      region.y_mm = oldW - rx - rw;
      region.width_mm = rh;
      region.height_mm = rw;
    }
    if (out.canvas.cut_lines) {
      for (const cut of out.canvas.cut_lines) {
        const cx = cut.x_mm + cut.width_mm / 2;
        const cy = cut.y_mm + cut.height_mm / 2;
        const ncx = cy;
        const ncy = oldW - cx;
        const rot = Number(cut.rotation_deg) || 0;
        if (Math.abs(rot) < 1e-6) {
          const nextW = cut.height_mm;
          const nextH = cut.width_mm;
          cut.width_mm = nextW;
          cut.height_mm = nextH;
          cut.x_mm = Number((ncx - nextW / 2).toFixed(4));
          cut.y_mm = Number((ncy - nextH / 2).toFixed(4));
        } else {
          cut.x_mm = Number((ncx - cut.width_mm / 2).toFixed(4));
          cut.y_mm = Number((ncy - cut.height_mm / 2).toFixed(4));
          cut.rotation_deg = rot - 90;
        }
      }
    }
  }

  const isTiling = Boolean(options.tiling);
  if (split.spec.native && !isTiling && split.croppedFeedMm > 0) {
    const remaining = out.canvas.width_mm - 2 * split.croppedFeedMm;
    if (remaining < 0.1) {
      throw new Error("MONO_LENGTH_INSUFFICIENT_FOR_MARGINS");
    }
    out.canvas.width_mm = remaining;
    out.canvas.margins_mm = {
      ...out.canvas.margins_mm,
      left: Math.max(0, Number((out.canvas.margins_mm.left - split.croppedFeedMm).toFixed(4))),
      right: Math.max(0, Number((out.canvas.margins_mm.right - split.croppedFeedMm).toFixed(4))),
    };
    for (const obj of out.objects) {
      obj.x_mm -= split.croppedFeedMm;
      if ((obj.type === "text" || obj.type === "datetime") && obj.auto_fit_anchor) {
        obj.auto_fit_anchor.x_mm -= split.croppedFeedMm;
      }
    }
    for (const table of out.table_groups) {
      table.x_mm -= split.croppedFeedMm;
    }
    for (const region of out.guide_regions) {
      region.x_mm -= split.croppedFeedMm;
    }
    if (out.canvas.cut_lines) {
      for (const cut of out.canvas.cut_lines) {
        cut.x_mm -= split.croppedFeedMm;
      }
    }
  }

  return {
    doc: out,
    split,
    rotated,
    finalLengthMm:
      isTiling && split.spec.native
        ? split.imageLengthMm + 2 * split.deviceMarginMm
        : split.finalLengthMm,
    imageLengthMm: isTiling ? out.canvas.width_mm : split.imageLengthMm,
  };
}

export function sliceTileCanvas(
  source: HTMLCanvasElement,
  piece: { x: number; y: number; width: number; height: number },
): HTMLCanvasElement {
  const tileCanvas = document.createElement("canvas");
  tileCanvas.width = piece.width;
  tileCanvas.height = piece.height;
  const ctx = tileCanvas.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("CANVAS_2D_CONTEXT_UNAVAILABLE");
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, tileCanvas.width, tileCanvas.height);
  ctx.imageSmoothingEnabled = false;
  const copyW = Math.min(piece.width, source.width - piece.x);
  const copyH = Math.min(piece.height, source.height - piece.y);
  if (copyW > 0 && copyH > 0) {
    ctx.drawImage(source, piece.x, piece.y, copyW, copyH, 0, 0, copyW, copyH);
  }
  return tileCanvas;
}

export function sliceTileCanvasToBase64(
  source: HTMLCanvasElement,
  piece: { x: number; y: number; width: number; height: number },
): string {
  return sliceTileCanvas(source, piece).toDataURL("image/png").split(",")[1] ?? "";
}
