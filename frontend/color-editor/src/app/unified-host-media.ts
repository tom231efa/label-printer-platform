import type { UnifiedSymbolLibrary } from "../assets/unified-catalog.ts";
import { classifyMediaKind, pickPreferredRawKind } from "../assets/unified-templates/media-kind.ts";
import type { UnifiedExportServices } from "../canvas/export/index.ts";
import type { TapePreviewInput } from "../canvas/guides/tape-preview.ts";
import type {
  AssetImageLoader,
  CanvasAssetRegistry,
  DecodedImageSource,
  ImageCache,
} from "../canvas/index.ts";
import type { BarcodeImageLoader, BarcodeImageResult } from "../canvas/mono-bridge/index.ts";
import type { BarcodeCatalogItem } from "../features/inspector/index.ts";
import type { LayoutMediaContext } from "../features/layouts/index.ts";
import type { UnifiedPrintDraftSettings } from "../features/print-dialog/index.ts";
import { formatSupplyRemain } from "../host/printer-status.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  BarcodeGenerateRequest,
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  StorageLike,
  UnifiedEditorHostBridge,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import { createDefaultUnifiedDocument, type MonoImageSettings } from "../model/index.ts";
import type { MarginContextLike } from "../shared-mono/editor-model.ts";
import type { MonoBarcodeSpec, SymbolLibrary } from "../shared-mono/index.ts";
import type { AsyncGuard } from "../shared-mono/print-configuration.ts";
import type { ResolvedEditingMedia } from "../store/index.ts";
import { resolveUnifiedCanvasShape } from "./unified-label-shape.ts";
import {
  extractLoadedLengthMm,
  extractLoadedNominalWidthMm,
  resolveEffectivePrintProfile,
} from "./unified-paper-sync-helpers.ts";

const MAX_BARCODE_CACHE_ENTRIES = 120;
const EMPTY_SHAPE_PROBE_DOC = createDefaultUnifiedDocument({ colorMode: "monochrome" });

export function getDefaultHostStorage(): StorageLike | null {
  try {
    if (typeof window !== "undefined" && window.localStorage) {
      return window.localStorage;
    }
  } catch {
    // Ignore storage unavailability in sandboxed environments.
  }
  return null;
}

export async function fetchCachedPrinterDetails(params: {
  readonly printerId: string;
  readonly printers: readonly PrinterSummary[];
  readonly capsCache: Map<string, PrinterPrintCapabilities>;
  readonly mediaCache: Map<string, PrinterMediaResponse>;
  readonly apiClient: UnifiedHostApiClient;
  readonly force?: boolean;
  readonly asyncGuard?: AsyncGuard;
}): Promise<{
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly capabilitiesError?: unknown;
  readonly mediaError?: unknown;
  readonly stale?: boolean;
}> {
  const {
    printerId,
    printers,
    capsCache,
    mediaCache,
    apiClient,
    force = false,
    asyncGuard,
  } = params;
  const printer = printers.find((p) => p.id === printerId) ?? null;
  if (printer && (printer.adapter === "ipp" || printer.adapter === "raw_tcp")) {
    return { capabilities: null, media: null, stale: false };
  }
  let caps = force ? null : (capsCache.get(printerId) ?? null);
  let media = force ? null : (mediaCache.get(printerId) ?? null);
  let capabilitiesError: unknown;
  let mediaError: unknown;
  let stale = false;
  const tasks: Promise<void>[] = [];
  if (!caps) {
    const isCurrentCaps = asyncGuard?.begin(`caps:${printerId}`);
    tasks.push(
      apiClient
        .getPrintCapabilities(printerId)
        .then((res) => {
          if (isCurrentCaps && !isCurrentCaps()) {
            stale = true;
            return;
          }
          capsCache.set(printerId, res);
          caps = res;
        })
        .catch((err) => {
          if (isCurrentCaps && !isCurrentCaps()) {
            stale = true;
            return;
          }
          capabilitiesError = err;
        }),
    );
  }
  if (!media) {
    const isCurrentMedia = asyncGuard?.begin(`media:${printerId}`);
    tasks.push(
      apiClient
        .getPrinterMedia(printerId)
        .then((res) => {
          if (isCurrentMedia && !isCurrentMedia()) {
            stale = true;
            return;
          }
          mediaCache.set(printerId, res);
          media = res;
        })
        .catch((err) => {
          if (isCurrentMedia && !isCurrentMedia()) {
            stale = true;
            return;
          }
          mediaError = err;
        }),
    );
  }
  if (tasks.length > 0) await Promise.all(tasks);
  return { capabilities: caps, media, capabilitiesError, mediaError, stale };
}

export function decodeDataUrlImage(
  source: string,
  signal?: AbortSignal,
): Promise<DecodedImageSource> {
  if (signal?.aborted) {
    return Promise.reject(new DOMException("Aborted", "AbortError"));
  }
  if (typeof Image === "undefined") {
    return Promise.reject(new Error("IMAGE_DECODE_UNSUPPORTED"));
  }
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.decoding = "async";
    const onAbort = () => {
      img.onload = null;
      img.onerror = null;
      reject(new DOMException("Aborted", "AbortError"));
    };
    signal?.addEventListener("abort", onAbort, { once: true });
    img.onload = () => {
      signal?.removeEventListener("abort", onAbort);
      resolve(img);
    };
    img.onerror = () => {
      signal?.removeEventListener("abort", onAbort);
      reject(new Error("IMAGE_DECODE_FAILED"));
    };
    img.src = source;
  });
}

export function triggerBlobDownload(blob: Blob, filename: string): void {
  if (typeof document === "undefined" || typeof URL === "undefined") return;
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.rel = "noopener";
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function downloadBase64Payload(base64: string, mimeType: string, filename: string): void {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  triggerBlobDownload(new Blob([bytes], { type: mimeType }), filename);
}

export function createUnifiedBarcodeLoader(
  apiClient: UnifiedHostApiClient,
  cache: Map<string, BarcodeImageResult>,
): BarcodeImageLoader {
  return async (payload, signal) => {
    const key = JSON.stringify(payload);
    const cached = cache.get(key);
    if (cached) return cached;
    const response = await apiClient.generateBarcode(
      payload as unknown as BarcodeGenerateRequest,
      signal ? { signal } : undefined,
    );
    const dataUrl = `data:image/png;base64,${response.png_base64}`;
    const image = await decodeDataUrlImage(dataUrl, signal);
    const entry: BarcodeImageResult = {
      image,
      width: response.width,
      height: response.height,
      effectiveScale: response.effective_scale,
      effectiveHeight: response.effective_height,
    };
    if (cache.size >= MAX_BARCODE_CACHE_ENTRIES) {
      const oldestKey = cache.keys().next().value;
      if (oldestKey !== undefined) cache.delete(oldestKey);
    }
    cache.set(key, entry);
    return entry;
  };
}

export function createUnifiedImageLoader(params: {
  readonly apiClient: UnifiedHostApiClient;
  readonly isSessionExpired: () => boolean;
  readonly activeControllers: Set<AbortController>;
}): AssetImageLoader {
  return async (assetId, externalSignal) => {
    if (params.isSessionExpired()) {
      throw new Error(t("host.error.sessionExpired"));
    }
    const controller = new AbortController();
    params.activeControllers.add(controller);
    const onExternalAbort = () => controller.abort();
    if (externalSignal) {
      if (externalSignal.aborted) controller.abort();
      else externalSignal.addEventListener("abort", onExternalAbort, { once: true });
    }
    try {
      return await params.apiClient.fetchAssetBlob(assetId, controller.signal);
    } finally {
      params.activeControllers.delete(controller);
      externalSignal?.removeEventListener("abort", onExternalAbort);
    }
  };
}

export function buildUnifiedExportServices(params: {
  readonly bridge: UnifiedEditorHostBridge;
  readonly apiClient: UnifiedHostApiClient;
  readonly imageCache: ImageCache;
  readonly imageLoader: AssetImageLoader;
  readonly assets: CanvasAssetRegistry;
  readonly symbolLibrary: UnifiedSymbolLibrary | null;
  readonly ensureSymbolLibraryLoaded: () => Promise<UnifiedSymbolLibrary | null>;
  readonly barcodeTypes: readonly BarcodeCatalogItem[];
}): UnifiedExportServices {
  return {
    api: (path, method = "GET", body) =>
      params.bridge.api(path, {
        method,
        ...(body !== undefined ? { body: body as unknown as BodyInit } : {}),
      }),
    convertMonochromeImage: (payloadBase64, settings) =>
      params.apiClient.convertMonochromeImage({
        payload_base64: payloadBase64,
        ...(settings ? { settings: settings as MonoImageSettings } : {}),
      }),
    exportPdf: (input) => params.apiClient.exportPdf(input),
    generateBarcode: async (body) => {
      const res = await params.apiClient.generateBarcode(body as unknown as BarcodeGenerateRequest);
      return res as unknown as Record<string, unknown>;
    },
    imageCache: params.imageCache,
    imageLoader: params.imageLoader,
    inlineImageLoader: decodeDataUrlImage,
    assets: params.assets,
    symbolLibrary: params.symbolLibrary as unknown as SymbolLibrary | null,
    loadSymbolLibrary: async () => {
      const loaded = await params.ensureSymbolLibraryLoaded();
      if (!loaded) throw new Error(t("host.error.requestFailed"));
      return loaded as unknown as SymbolLibrary;
    },
    barcodeTypes: params.barcodeTypes as unknown as MonoBarcodeSpec[],
  };
}

function asMediaRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asMediaString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

function asPositiveNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

/** Builds `LayoutMediaContext` for layout-wizard compatibility dimming and specialty prioritization. */
export function buildLayoutMediaContext(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  draft?: Partial<UnifiedPrintDraftSettings> | null,
  editingMedia?: ResolvedEditingMedia | null,
): LayoutMediaContext | null {
  if (editingMedia?.isManual) {
    if (editingMedia.isCustom || !editingMedia.selectedOption) return null;
    const opt = editingMedia.selectedOption;
    const profile = editingMedia.editingProfile;
    const resolvedCanvasShape = profile
      ? resolveUnifiedCanvasShape({
          profile,
          adapter: opt.adapter,
          document: EMPTY_SHAPE_PROBE_DOC,
        })
      : null;
    const shape =
      resolvedCanvasShape?.labelShape?.kind ?? opt.shape ?? asMediaString(profile?.media_shape);
    const hasCenterHole = opt.centerHoleNoPrintMm !== null || opt.mediaCode === "58dia";
    const resolvedKind = classifyMediaKind({
      shape,
      rawKind: opt.kind,
      hasCenterHole,
      adapter: opt.adapter,
      mediaType: opt.mediaType,
    });
    if (opt.widthMm === null && !resolvedKind) return null;
    return {
      adapter: opt.adapter,
      widthMm: opt.widthMm,
      lengthMm: opt.lengthMm,
      mediaKind: resolvedKind ?? "tape",
      mediaType: opt.mediaType,
      ...(shape ? { mediaShape: shape } : {}),
      ...(opt.centerHoleNoPrintMm !== null ? { centerHoleNoPrintMm: opt.centerHoleNoPrintMm } : {}),
      ...(opt.mediaCode ? { mediaCode: opt.mediaCode } : {}),
    };
  }
  if (!printer && !capabilities && !media) return null;
  const adapter = capabilities?.adapter ?? printer?.adapter ?? "";
  const mediaRec = asMediaRecord(media);
  const mediaAppearance = asMediaRecord(media?.appearance);
  const capLoaded = asMediaRecord(capabilities?.loaded_media);
  const capAppearance = asMediaRecord(capLoaded?.appearance);
  const printerCaps = asMediaRecord(printer?.capabilities);
  const printerLoaded = asMediaRecord(printerCaps?.loaded_media);
  const printerSupply = asMediaRecord(printer?.supply);

  const activeProfile = resolveEffectivePrintProfile(capabilities, draft ?? null, printer);
  const resolvedCanvasShape = activeProfile
    ? resolveUnifiedCanvasShape({ profile: activeProfile, document: EMPTY_SHAPE_PROBE_DOC })
    : null;
  const deviceLabelShape =
    resolvedCanvasShape?.source === "device" ? resolvedCanvasShape.labelShape : null;

  const shape =
    asMediaString(mediaRec?.shape) ??
    asMediaString(capLoaded?.shape) ??
    asMediaString(printerLoaded?.shape) ??
    deviceLabelShape?.kind ??
    asMediaString(activeProfile?.media_shape);

  const mediaCode =
    asMediaString(mediaRec?.matched_code) ??
    asMediaString(mediaAppearance?.media_code) ??
    asMediaString(capLoaded?.matched_code) ??
    asMediaString(capAppearance?.media_code) ??
    asMediaString(printerLoaded?.matched_code) ??
    asMediaString(activeProfile?.media_code);

  const centerHoleNoPrintMm =
    asPositiveNumber(mediaRec?.center_hole_no_print_mm) ??
    asPositiveNumber(capLoaded?.center_hole_no_print_mm) ??
    asPositiveNumber(printerLoaded?.center_hole_no_print_mm) ??
    (resolvedCanvasShape?.source === "device"
      ? asPositiveNumber(resolvedCanvasShape.centerHoleNoPrintMm)
      : null);

  const hasCenterHole = centerHoleNoPrintMm !== null || mediaCode === "58dia";

  const rawType = media?.media_type ?? capLoaded?.media_type ?? printerCaps?.media_type;
  const mediaType = typeof rawType === "number" && Number.isFinite(rawType) ? rawType : null;

  const isExplicitNoMedia =
    (mediaRec?.kind === "no_media" && !mediaAppearance) ||
    (!mediaRec && capLoaded?.kind === "no_media" && !capAppearance);
  if (isExplicitNoMedia) return null;

  const rawKind = pickPreferredRawKind(
    [
      mediaAppearance?.kind,
      mediaRec?.kind,
      capAppearance?.kind,
      capLoaded?.media_kind,
      capLoaded?.kind,
      printerSupply?.kind,
    ],
    hasCenterHole,
  );
  const resolvedKind = classifyMediaKind({
    shape,
    rawKind,
    hasCenterHole,
    adapter,
    mediaType,
  });

  const widthMm = extractLoadedNominalWidthMm(printer, capabilities, media);
  if (widthMm === null && !resolvedKind) return null;

  return {
    adapter,
    widthMm,
    lengthMm: extractLoadedLengthMm(printer, capabilities, media),
    mediaKind: resolvedKind ?? "tape",
    mediaType,
    ...(shape ? { mediaShape: shape } : {}),
    ...(centerHoleNoPrintMm !== null ? { centerHoleNoPrintMm } : {}),
    ...(mediaCode ? { mediaCode } : {}),
  };
}

/** Builds `MarginContextLike` consumed by LayoutWizardDialog and TableWizardDialog. */
export function buildMarginContext(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
  draft?: Partial<UnifiedPrintDraftSettings> | null,
  editingMedia?: ResolvedEditingMedia | null,
): MarginContextLike | null {
  if (editingMedia?.isManual) {
    if (
      editingMedia.isCustom ||
      !editingMedia.editingProfile ||
      !editingMedia.editingCapabilities
    ) {
      return null;
    }
    const opt = editingMedia.selectedOption;
    const profile = editingMedia.editingProfile;
    const caps = editingMedia.editingCapabilities;
    const resolvedCanvasShape = resolveUnifiedCanvasShape({
      profile,
      adapter: caps.adapter,
      document: EMPTY_SHAPE_PROBE_DOC,
    });
    const deviceLabelShape =
      resolvedCanvasShape.source === "device" ? resolvedCanvasShape.labelShape : null;
    const syntheticLoaded: Record<string, unknown> = {
      ...(opt?.widthMm !== null && opt?.widthMm !== undefined ? { width_mm: opt.widthMm } : {}),
      ...(opt?.lengthMm !== null && opt?.lengthMm !== undefined ? { length_mm: opt.lengthMm } : {}),
      ...(opt?.mediaType !== null && opt?.mediaType !== undefined
        ? { media_type: opt.mediaType }
        : {}),
      ...(opt?.mediaCode ? { matched_code: opt.mediaCode } : {}),
    };
    return {
      adapter: caps.adapter,
      capabilities: {
        adapter: caps.adapter,
        model: caps.model,
        native: caps.native,
        loaded_media: syntheticLoaded,
        fields: caps.fields as Record<string, unknown>,
        default_settings: caps.default_settings as Record<string, unknown>,
      },
      profile,
      loadedMedia: syntheticLoaded,
      deviceLabelShape,
    } as MarginContextLike;
  }
  if (!printer && !capabilities) return null;
  const profile = resolveEffectivePrintProfile(capabilities, draft, printer);
  const resolvedCanvasShape = profile
    ? resolveUnifiedCanvasShape({ profile, document: EMPTY_SHAPE_PROBE_DOC })
    : null;
  const deviceLabelShape =
    resolvedCanvasShape?.source === "device" ? resolvedCanvasShape.labelShape : null;
  const loadedWidth = extractLoadedNominalWidthMm(printer, capabilities, media);
  const loadedLength = extractLoadedLengthMm(printer, capabilities, media);
  const capLoaded = asMediaRecord(capabilities?.loaded_media);
  const loadedMedia: Record<string, unknown> = {
    ...(capLoaded ?? {}),
    ...(media ? { ...media } : {}),
    ...(loadedWidth !== null ? { width_mm: loadedWidth } : {}),
    ...(loadedLength !== null ? { length_mm: loadedLength } : {}),
  };

  return {
    adapter: capabilities?.adapter ?? printer?.adapter ?? "",
    capabilities: capabilities
      ? {
          adapter: capabilities.adapter,
          model: capabilities.model,
          native: capabilities.native,
          loaded_media: loadedMedia,
          fields: capabilities.fields as Record<string, unknown>,
          default_settings: capabilities.default_settings as Record<string, unknown>,
        }
      : null,
    profile: profile ?? null,
    loadedMedia,
    deviceLabelShape,
  } as MarginContextLike;
}

function isUsableAppearanceColor(entry: Record<string, unknown> | null): boolean {
  if (!entry) return false;
  const finish = asMediaString(entry.finish);
  if (finish === "other" || finish === "special") return false;
  return asMediaString(entry.rgb) !== null;
}

function normalizeAppearanceFinish(rawFinish: string | null): string {
  switch (rawFinish) {
    case "clear":
    case "matte":
    case "matte_clear":
    case "metallic":
    case "fluorescent":
      return rawFinish;
    default:
      return "plain";
  }
}

/** Maps live device supply appearance into `TapePreviewInput` for `UnifiedStageCanvas`. */
export function buildTapePreviewInput(
  enabled: boolean,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): TapePreviewInput | null {
  if (!enabled) return null;
  const appearance =
    asMediaRecord(media?.appearance) ??
    asMediaRecord(asMediaRecord(capabilities?.loaded_media)?.appearance);
  const tapeObj = asMediaRecord(appearance?.tape);
  const textObj = asMediaRecord(appearance?.text);
  const hasNestedLook = Boolean(tapeObj || textObj);

  const tapeRgb = tapeObj
    ? isUsableAppearanceColor(tapeObj)
      ? asMediaString(tapeObj.rgb)
      : null
    : (asMediaString(appearance?.tape_rgb) ?? asMediaString(appearance?.background_rgb));
  const inkRgb = textObj
    ? isUsableAppearanceColor(textObj)
      ? asMediaString(textObj.rgb)
      : null
    : (asMediaString(appearance?.ink_rgb) ?? asMediaString(appearance?.text_rgb));
  const rawFinish = tapeObj
    ? isUsableAppearanceColor(tapeObj)
      ? asMediaString(tapeObj.finish)
      : null
    : asMediaString(appearance?.finish);
  const finish = normalizeAppearanceFinish(rawFinish);

  return {
    enabled: true,
    ...(hasNestedLook && appearance ? { look: appearance } : {}),
    ...(tapeRgb ? { tapeRgb } : {}),
    ...(inkRgb ? { inkRgb } : {}),
    finish,
  };
}

export { formatSupplyRemain };

/** Formats a short supply summary without duplicating nominal width or leaking series codes (UF-23). */
export function formatSupplySummary(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): string | undefined {
  const mediaRec = asMediaRecord(media);
  const capLoaded = asMediaRecord(capabilities?.loaded_media);
  const printerCaps = asMediaRecord(printer?.capabilities);
  const printerRoll = asMediaRecord(printerCaps?.loaded_roll);
  const rawKind =
    asMediaString(media?.media_name) ??
    asMediaString(capLoaded?.media_name) ??
    asMediaString(asMediaRecord(printer?.supply)?.kind_name) ??
    asMediaString(asMediaRecord(printer?.supply)?.name);
  const kind = rawKind
    ? rawKind
        .replace(/\s*\(CZ-\d+\)/gi, "")
        .replaceAll("全彩连续卷", "彩色连续卷")
        .trim()
    : null;
  const isNoMedia =
    mediaRec?.kind === "no_media" ||
    media?.media_type === 0 ||
    capLoaded?.kind === "no_media" ||
    printerRoll?.present === false ||
    kind === "未装标签带" ||
    kind === "未装标签卷";
  if (isNoMedia) {
    return kind || undefined;
  }

  const width = extractLoadedNominalWidthMm(printer, capabilities, media);
  if (width !== null && kind) {
    const widthNum = Number(width.toFixed(1));
    const esc = String(widthNum).replace(".", "\\.");
    const leadingWidthRe = new RegExp(`^${esc}(?:\\.0)?\\s*mm\\s*[·•\\-]?\\s*`, "i");
    if (leadingWidthRe.test(kind)) {
      const stripped = kind.replace(leadingWidthRe, "").trim();
      if (!stripped) return t("uApp.device.supplyWidth", { width: widthNum });
      return t("uApp.device.supplyLine", { width: widthNum, kind: stripped });
    }
    const embeddedWidthRe = new RegExp(`(?:^|[\\s×xØ])${esc}(?:\\.0)?\\s*(?:mm|×|x)`, "i");
    if (embeddedWidthRe.test(kind)) {
      return kind;
    }
    return t("uApp.device.supplyLine", { width: widthNum, kind });
  }
  if (width !== null) {
    return t("uApp.device.supplyWidth", { width: Number(width.toFixed(1)) });
  }
  return kind || undefined;
}
