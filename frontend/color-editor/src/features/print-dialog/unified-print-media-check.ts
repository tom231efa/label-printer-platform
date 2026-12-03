/**
 * Pre-submit media consistency guard and local mismatch preview renderer for `UnifiedPrintDialog`.
 *
 * Compares the document's edited consumable (`doc.canvas.media_selection` or canvas dimensions)
 * against the target printer's live loaded consumable (and every selected print-pool candidate).
 * - Blocks submission across all paths (single, pool, split, batch, resume, retry) when mismatched.
 * - Preserves existing confirmation UX for non-reporting devices (FBPL, TD/RJ, IPP, raw_tcp,
 *   and unconfirmed QL 62 mm rolls).
 * - Renders a clean local preview for the selected consumable even when mismatched so users can
 *   inspect layout before swapping consumables or clicking "匹配当前装载".
 */
import {
  exportUnifiedPages,
  type UnifiedBatchPlanInput,
  type UnifiedExportServices,
  type UnifiedExportTargetSpec,
} from "../../canvas/export/index.ts";
import { extractVc500wResolution } from "../../host/printer-sync.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  buildUnifiedMediaCatalog,
  formatDocumentMediaLabel,
  isFollowingLoadedMedia,
  resolveEditingMedia,
  type UnifiedMediaOption,
} from "../../store/index.ts";
import { asRecord, isNativePrinter, toMonoCapabilities } from "./unified-mono-adapters.ts";
import { isNoMediaLoaded } from "./unified-print-devices.ts";
import {
  isBicolorPrintActive,
  resolveActiveProfile,
  resolveEffectivePrintSettings,
} from "./unified-print-settings.ts";
import type {
  UnifiedPoolState,
  UnifiedPreparedPreview,
  UnifiedPreviewPageView,
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
  UnifiedPrintRangeState,
  UnifiedTilingState,
} from "./unified-print-types.ts";

const SIZE_TOLERANCE_MM = 0.5;
const MM_PER_INCH = 25.4;
const NO_SENSOR_ADAPTERS = new Set(["brother_fbpl", "brother_tdrj", "ipp", "raw_tcp"]);
const PROMPT_MAX_CHARS = 20;

export type PrintMediaMismatchReason = "no_media" | "width" | "length" | "kind" | "pool" | null;

export interface PrintMediaMismatchResult {
  readonly mismatch: boolean;
  readonly prompt: string;
  readonly selectedLabel: string;
  readonly loadedLabel: string;
  readonly reason: PrintMediaMismatchReason;
  readonly editingProfile: PrintModeProfile | null;
  readonly editingCapabilities: PrintCapabilities | null;
  readonly incompatiblePoolIds: readonly string[];
}

export interface EvaluatePrintMediaMismatchParams {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly settings: UnifiedPrintDraftSettings;
  readonly tiling: UnifiedTilingState;
  readonly pool: UnifiedPoolState;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly capabilitiesById: ReadonlyMap<string, UnifiedPrintCapabilities>;
  readonly supplyCatalog?: unknown;
}

const NO_MISMATCH: PrintMediaMismatchResult = Object.freeze({
  mismatch: false,
  prompt: "",
  selectedLabel: "",
  loadedLabel: "",
  reason: null,
  editingProfile: null,
  editingCapabilities: null,
  incompatiblePoolIds: [],
});

function posNum(v: unknown): number | null {
  return typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null;
}

function nonEmptyStr(v: unknown): string | null {
  return typeof v === "string" && v.trim().length > 0 ? v.trim() : null;
}

function fmtNum(n: number): string {
  return String(Number(n.toFixed(1)));
}

function normalizeMediaFamily(
  adapter: string,
  kind: string | null,
  mediaType: number | null,
  shape: string | null,
): string {
  if (shape === "round" || kind === "die_cut_round") return "round";
  if (shape === "oval" || kind === "die_cut_oval") return "oval";
  if (
    kind === "tube" ||
    kind === "pvc_tube" ||
    shape === "tube" ||
    (adapter === "brother_raster" && (mediaType === 0x11 || mediaType === 0x17)) ||
    (adapter === "epson_labelworks" &&
      mediaType !== null &&
      (mediaType === 82 || (mediaType >= 112 && mediaType <= 118)))
  ) {
    return "tube";
  }
  if (kind === "flag" || shape === "flag" || (adapter === "brother_raster" && mediaType === 0x13)) {
    return "flag";
  }
  if (
    kind === "ribbon" ||
    mediaType === 146 ||
    (adapter === "brother_raster" && mediaType === 0x15)
  ) {
    return "ribbon";
  }
  if (
    kind === "iron_on" ||
    mediaType === 150 ||
    (adapter === "brother_raster" && (mediaType === 0x14 || mediaType === 4))
  ) {
    return "iron_on";
  }
  if (
    kind === "self_laminating" ||
    shape === "self_laminating" ||
    (adapter === "brother_raster" && mediaType === 0x16) ||
    (adapter === "epson_labelworks" && mediaType === 16)
  ) {
    return "self_laminating";
  }
  if (
    kind === "folder" ||
    shape === "folder" ||
    (adapter === "epson_labelworks" && mediaType === 17)
  ) {
    return "folder";
  }
  if (kind === "transfer" || (adapter === "epson_labelworks" && mediaType === 1)) return "transfer";
  if (kind === "magnetic" || (adapter === "epson_labelworks" && mediaType === 147))
    return "magnetic";
  if (kind === "die_cut") return "die_cut";
  if (adapter === "brother_vc500w" || kind === "full_color") return "full_color";
  return "tape";
}

function familyNoun(adapter: string, family: string): string {
  switch (family) {
    case "tube":
      return "热缩管";
    case "flag":
      return "模切旗帜";
    case "ribbon":
      return "缎带";
    case "iron_on":
      return "烫印带";
    case "self_laminating":
      return "自覆膜带";
    case "folder":
      return "文件夹带";
    case "transfer":
      return "转印带";
    case "magnetic":
      return "磁性带";
    case "round":
      return "圆形";
    case "oval":
      return "椭圆";
    case "die_cut":
      return "模切";
    case "full_color":
      return "彩色卷";
    default:
      return adapter === "brother_ql" || adapter === "brother_ql2" ? "连续卷" : "标签带";
  }
}

interface LoadedPrinterMedia {
  readonly hasSensor: boolean;
  readonly noMedia: boolean;
  readonly adapter: string;
  readonly widthMm: number | null;
  readonly printableCrossMm: number | null;
  readonly lengthMm: number | null;
  readonly printableFeedMm: number | null;
  readonly mediaType: number | null;
  readonly kind: string | null;
  readonly shape: string | null;
  readonly unconfirmedQl62: boolean;
  readonly label: string;
}

function extractLoadedPrinterMedia(
  printer: UnifiedPrintPrinter,
  capabilities: UnifiedPrintCapabilities | null,
  profile: PrintModeProfile | null,
  catalogLoadedLabel: string | null,
): LoadedPrinterMedia {
  const adapter = capabilities?.adapter ?? printer.adapter ?? "";
  if (!isNativePrinter(printer) || NO_SENSOR_ADAPTERS.has(adapter)) {
    return {
      hasSensor: false,
      noMedia: false,
      adapter,
      widthMm: null,
      printableCrossMm: null,
      lengthMm: null,
      printableFeedMm: null,
      mediaType: null,
      kind: null,
      shape: null,
      unconfirmedQl62: false,
      label: "",
    };
  }

  if (isNoMediaLoaded(printer, capabilities)) {
    return {
      hasSensor: true,
      noMedia: true,
      adapter,
      widthMm: null,
      printableCrossMm: null,
      lengthMm: null,
      printableFeedMm: null,
      mediaType: null,
      kind: "no_media",
      shape: null,
      unconfirmedQl62: false,
      label: t("uPrint.media.notLoaded"),
    };
  }

  const capLoaded = asRecord(capabilities?.loaded_media);
  const capRoll = asRecord(capabilities?.loaded_roll);
  const printerCaps = asRecord(printer.capabilities);
  const printerLoaded = asRecord(printerCaps?.loaded_media);
  const printerRoll = asRecord(printerCaps?.loaded_roll);
  const supply = asRecord(printer.supply);

  const widthMm =
    posNum(capRoll?.nominal_width_mm) ??
    posNum(capLoaded?.width_mm) ??
    posNum(printerRoll?.nominal_width_mm) ??
    posNum(printerLoaded?.width_mm) ??
    posNum(supply?.width_mm) ??
    posNum(printer.tape_width_mm) ??
    posNum(printer.media_width_mm) ??
    posNum(profile?.tape_width_mm);

  const printableCrossMm =
    profile &&
    !profile.upright_bitmap &&
    profile.printable_height_points > 0 &&
    profile.head_dpi > 0
      ? (profile.printable_height_points * MM_PER_INCH) / profile.head_dpi
      : null;

  const lengthMm =
    posNum(capLoaded?.length_mm) ??
    posNum(printerLoaded?.length_mm) ??
    posNum(supply?.length_mm) ??
    posNum(profile?.label_length_mm);

  const printableFeedMm =
    profile &&
    !profile.upright_bitmap &&
    profile.min_length_dots > 0 &&
    profile.min_length_dots === profile.max_length_dots &&
    profile.feed_dpi > 0
      ? (profile.min_length_dots * MM_PER_INCH) / profile.feed_dpi
      : null;

  const rawType = capLoaded?.media_type ?? printerLoaded?.media_type ?? printerCaps?.media_type;
  const mediaType = typeof rawType === "number" && Number.isInteger(rawType) ? rawType : null;
  const kind =
    nonEmptyStr(asRecord(capLoaded?.appearance)?.kind) ??
    nonEmptyStr(capLoaded?.kind) ??
    nonEmptyStr(printerLoaded?.kind) ??
    nonEmptyStr(supply?.kind);
  const shape =
    nonEmptyStr(asRecord(profile?.label_shape)?.kind) ?? nonEmptyStr(profile?.media_shape);

  const rollKindRaw = capabilities?.roll_media_kind ?? printer.roll_media_kind;
  const rollConfirmed = rollKindRaw === "dk_2251_bicolor" || rollKindRaw === "dk_2205_mono";
  const matchedCode =
    nonEmptyStr(capLoaded?.matched_code) ?? nonEmptyStr(printerLoaded?.matched_code);
  const unconfirmedQl62 =
    adapter === "brother_ql" &&
    (matchedCode === "62" || (widthMm !== null && Math.abs(widthMm - 62) <= SIZE_TOLERANCE_MM)) &&
    lengthMm === null &&
    (capabilities?.roll_media_confirmable === true || printer.roll_media_confirmable === true) &&
    !rollConfirmed &&
    capLoaded?.two_color_detected !== true;

  const family = normalizeMediaFamily(adapter, kind, mediaType, shape);
  const fallbackLabel =
    widthMm !== null && lengthMm !== null
      ? `${fmtNum(widthMm)} × ${fmtNum(lengthMm)} mm ${familyNoun(adapter, family)}`
      : widthMm !== null
        ? `${fmtNum(widthMm)} mm ${familyNoun(adapter, family)}`
        : t("uPrint.media.notLoaded");

  return {
    hasSensor: true,
    noMedia: false,
    adapter,
    widthMm,
    printableCrossMm,
    lengthMm,
    printableFeedMm,
    mediaType,
    kind,
    shape,
    unconfirmedQl62,
    label: catalogLoadedLabel || fallbackLabel,
  };
}

function buildShortSwapPrompt(
  doc: UnifiedDocument,
  selectedOption: UnifiedMediaOption | null,
  fallbackAdapter: string,
): string {
  const sel = doc.canvas.media_selection;
  const adapter = sel?.adapter ?? selectedOption?.adapter ?? fallbackAdapter;
  const widthMm =
    sel?.mode === "manual" && !sel.custom
      ? (sel.width_mm ?? selectedOption?.widthMm ?? null)
      : doc.canvas.orientation === "portrait"
        ? doc.canvas.width_mm
        : doc.canvas.height_mm;
  const lengthMm =
    sel?.mode === "manual" && !sel.custom
      ? (sel.length_mm ?? selectedOption?.lengthMm ?? null)
      : null;

  let mediaDesc = "";
  if (sel?.mode === "manual" && !sel.custom) {
    const family = normalizeMediaFamily(
      adapter,
      sel.kind ?? selectedOption?.kind ?? null,
      sel.media_type ?? selectedOption?.mediaType ?? null,
      selectedOption?.shape ?? doc.canvas.label_shape?.kind ?? null,
    );
    const noun = familyNoun(adapter, family);
    if (family === "round" && widthMm !== null) {
      mediaDesc = `Ø${fmtNum(widthMm)} mm ${noun}`;
    } else if (widthMm !== null && lengthMm !== null) {
      mediaDesc = `${fmtNum(widthMm)}×${fmtNum(lengthMm)} ${noun}`;
    } else if (widthMm !== null) {
      mediaDesc = `${fmtNum(widthMm)} mm ${noun}`;
    }
  } else if (widthMm !== null) {
    const shape = doc.canvas.label_shape?.kind ?? null;
    if (shape === "round") {
      mediaDesc = `Ø${fmtNum(widthMm)} mm 圆形`;
    } else {
      mediaDesc = `${fmtNum(widthMm)} mm 耗材`;
    }
  }

  if (mediaDesc) {
    const candidate = t("uPrint.media.needSwap", { media: mediaDesc });
    if (candidate.length <= PROMPT_MAX_CHARS) return candidate;
  }
  return t("uPrint.media.mismatch");
}

function checkSinglePrinter(params: {
  readonly doc: UnifiedDocument;
  readonly loaded: LoadedPrinterMedia;
  readonly selectedOption: UnifiedMediaOption | null;
  readonly tilingEnabled: boolean;
}): PrintMediaMismatchReason {
  const { doc, loaded, selectedOption, tilingEnabled } = params;
  if (!loaded.hasSensor) return null;
  if (loaded.noMedia) return "no_media";
  if (loaded.widthMm === null && loaded.printableCrossMm === null) return null;

  const sel = doc.canvas.media_selection;
  const isManualCatalog = sel?.mode === "manual" && sel.custom !== true;

  if (isManualCatalog && sel) {
    const editedAdapter = sel.adapter ?? selectedOption?.adapter ?? loaded.adapter;
    const editedWidth = sel.width_mm ?? selectedOption?.widthMm ?? null;
    const editedLength = sel.length_mm ?? selectedOption?.lengthMm ?? null;
    const editedFamily = normalizeMediaFamily(
      editedAdapter,
      sel.kind ?? selectedOption?.kind ?? null,
      sel.media_type ?? selectedOption?.mediaType ?? null,
      selectedOption?.shape ?? doc.canvas.label_shape?.kind ?? null,
    );
    const loadedFamily = normalizeMediaFamily(
      loaded.adapter,
      loaded.kind,
      loaded.mediaType,
      loaded.shape,
    );

    if (
      editedWidth !== null &&
      loaded.widthMm !== null &&
      Math.abs(editedWidth - loaded.widthMm) > SIZE_TOLERANCE_MM
    ) {
      return "width";
    }
    if ((editedLength !== null) !== (loaded.lengthMm !== null)) {
      return "length";
    }
    if (
      editedLength !== null &&
      loaded.lengthMm !== null &&
      Math.abs(editedLength - loaded.lengthMm) > SIZE_TOLERANCE_MM
    ) {
      return "length";
    }
    if (
      loaded.unconfirmedQl62 &&
      editedWidth !== null &&
      Math.abs(editedWidth - 62) <= SIZE_TOLERANCE_MM &&
      editedLength === null &&
      (editedFamily === "tape" || editedFamily === "full_color")
    ) {
      return null;
    }
    if (editedFamily !== loadedFamily) {
      // Skip false positives on pool candidates lacking detailed media_type metadata when both are standard tape.
      if (!(loaded.mediaType === null && loaded.kind === null && editedFamily === "tape")) {
        return "kind";
      }
    }
    return null;
  }

  // Follow-loaded, legacy document, or custom free-size mode:
  if (tilingEnabled) return null;

  const isPortrait = doc.canvas.orientation === "portrait";
  const docCrossMm = isPortrait ? doc.canvas.width_mm : doc.canvas.height_mm;
  const docFeedMm = isPortrait ? doc.canvas.height_mm : doc.canvas.width_mm;

  const widthMatchesPrintable =
    loaded.printableCrossMm !== null &&
    Math.abs(docCrossMm - loaded.printableCrossMm) <= SIZE_TOLERANCE_MM;
  const widthMatchesNominal =
    loaded.widthMm !== null && Math.abs(docCrossMm - loaded.widthMm) <= SIZE_TOLERANCE_MM;
  if (!widthMatchesPrintable && !widthMatchesNominal) {
    return "width";
  }

  if (loaded.lengthMm !== null || loaded.printableFeedMm !== null) {
    const lenMatchesPrintable =
      loaded.printableFeedMm !== null &&
      Math.abs(docFeedMm - loaded.printableFeedMm) <= SIZE_TOLERANCE_MM;
    const lenMatchesNominal =
      loaded.lengthMm !== null && Math.abs(docFeedMm - loaded.lengthMm) <= SIZE_TOLERANCE_MM;
    if (!lenMatchesPrintable && !lenMatchesNominal) {
      return "length";
    }
  }

  const docShape = doc.canvas.label_shape?.kind ?? null;
  const specialShapes = new Set(["round", "oval", "flag", "tube", "folder", "self_laminating"]);
  if (docShape && specialShapes.has(docShape)) {
    const loadedFamily = normalizeMediaFamily(
      loaded.adapter,
      loaded.kind,
      loaded.mediaType,
      loaded.shape,
    );
    if (loadedFamily !== docShape && !(docShape === "round" && loadedFamily === "round")) {
      return "kind";
    }
  }

  return null;
}

/** Evaluates edited vs loaded consumable consistency for primary printer and pool candidates. */
export function evaluatePrintMediaMismatch(
  params: EvaluatePrintMediaMismatchParams,
): PrintMediaMismatchResult {
  const {
    doc,
    printer,
    capabilities,
    settings,
    tiling,
    pool,
    printers,
    capabilitiesById,
    supplyCatalog = null,
  } = params;

  if (!printer || !isNativePrinter(printer) || !capabilities?.native) {
    return NO_MISMATCH;
  }

  const loadedProfile = resolveActiveProfile(capabilities, settings);
  const monoCaps = toMonoCapabilities(capabilities);
  const catalog = buildUnifiedMediaCatalog({
    printer,
    capabilities: monoCaps,
    supplyCatalog,
    colorMode: doc.color_mode,
    loadedProfile,
    doc,
  });
  const editing = resolveEditingMedia({
    doc,
    catalog,
    capabilities: monoCaps,
    loadedProfile,
  });

  const primaryLoaded = extractLoadedPrinterMedia(
    printer,
    capabilities,
    loadedProfile,
    catalog.loadedLabel,
  );
  const selectedLabel = formatDocumentMediaLabel(
    doc,
    editing.selectedOption?.label ?? primaryLoaded.label,
  );

  const primaryReason = checkSinglePrinter({
    doc,
    loaded: primaryLoaded,
    selectedOption: editing.selectedOption,
    tilingEnabled: tiling.enabled,
  });

  if (primaryReason) {
    return {
      mismatch: true,
      prompt: buildShortSwapPrompt(doc, editing.selectedOption, primaryLoaded.adapter),
      selectedLabel,
      loadedLabel: primaryLoaded.label,
      reason: primaryReason,
      editingProfile: editing.editingProfile,
      editingCapabilities: editing.editingCapabilities,
      incompatiblePoolIds: [],
    };
  }

  // Check every selected print-pool candidate against the edited consumable.
  const activeCandidateIds = pool.candidateIds.filter((id) => id !== printer.id);
  const incompatiblePoolIds: string[] = [];
  for (const candId of activeCandidateIds) {
    const candPrinter = printers.find((p) => p.id === candId);
    if (!candPrinter) continue;
    const candCaps = capabilitiesById.get(candId) ?? null;
    const candProfile = candCaps ? resolveActiveProfile(candCaps, settings) : null;
    const candLoaded = extractLoadedPrinterMedia(candPrinter, candCaps, candProfile, null);
    const candReason = checkSinglePrinter({
      doc,
      loaded: candLoaded,
      selectedOption: editing.selectedOption,
      tilingEnabled: tiling.enabled,
    });
    if (candReason) incompatiblePoolIds.push(candId);
  }

  if (incompatiblePoolIds.length > 0) {
    return {
      mismatch: true,
      prompt: t("uPrint.media.poolMismatch"),
      selectedLabel,
      loadedLabel: primaryLoaded.label,
      reason: "pool",
      editingProfile: editing.editingProfile,
      editingCapabilities: editing.editingCapabilities,
      incompatiblePoolIds,
    };
  }

  return {
    mismatch: false,
    prompt: "",
    selectedLabel,
    loadedLabel: primaryLoaded.label,
    reason: null,
    editingProfile: editing.editingProfile,
    editingCapabilities: editing.editingCapabilities,
    incompatiblePoolIds: [],
  };
}

export interface PrepareLocalMismatchPreviewParams {
  readonly doc: UnifiedDocument;
  readonly printer: UnifiedPrintPrinter;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly settings: UnifiedPrintDraftSettings;
  readonly range: UnifiedPrintRangeState;
  readonly tiling: UnifiedTilingState;
  readonly planInput: UnifiedBatchPlanInput;
  readonly services: UnifiedExportServices;
  readonly mismatch: PrintMediaMismatchResult;
  readonly signal?: AbortSignal;
}

/**
 * Renders a local print preview using the document's selected consumable profile so users can
 * still preview labels normally when loaded media differs, without sending an invalid payload
 * to backend `/api/print/preview` or creating any submittable job request.
 */
export async function prepareLocalMismatchPreview(
  params: PrepareLocalMismatchPreviewParams,
): Promise<UnifiedPreparedPreview> {
  const {
    doc,
    printer,
    capabilities,
    settings,
    range,
    tiling,
    planInput,
    services,
    mismatch,
    signal,
  } = params;

  const useEditingProfile =
    !isFollowingLoadedMedia(doc) && mismatch.editingProfile !== null
      ? mismatch.editingProfile
      : null;
  const useEditingCaps = useEditingProfile ? mismatch.editingCapabilities : null;
  const vc500w = useEditingCaps?.adapter === "brother_vc500w";
  const bicolor = isBicolorPrintActive(doc, printer, capabilities);
  const effective = resolveEffectivePrintSettings({
    doc,
    draft: settings,
    printer,
    capabilities,
    profile: useEditingProfile,
    forceBitmapMirror: true,
    tiled: tiling.enabled,
  });
  const resolution =
    vc500w && capabilities
      ? (extractVc500wResolution(capabilities, effective.mode) ?? undefined)
      : undefined;

  const targetSpec: UnifiedExportTargetSpec = {
    capabilities: useEditingCaps,
    profile: useEditingProfile,
    settingsMarginMm: null,
    mirrorOutput: effective.bitmapMirror,
    ...(resolution ? { resolution } : {}),
    ...(bicolor && useEditingProfile
      ? { printablePins: useEditingProfile.printable_height_points }
      : {}),
    ...(bicolor ? { bicolorMode: effective.bicolorDither ? "dither" : "threshold" } : {}),
    includeBleed: doc.color_mode === "full_color",
    tiling: tiling.enabled
      ? {
          enabled: true,
          width_mm: tiling.width_mm,
          height_mm: tiling.height_mm,
          overlap_mm: tiling.overlap_mm,
          selected_tiles: tiling.selected_tiles,
        }
      : null,
    allowAutoLength: true,
    autoRowLength: range.auto_row_length,
    rasterizeMonochrome: doc.color_mode === "monochrome",
    enforceNativePadding: Boolean(useEditingProfile),
    signal,
  };

  const batchExport = await exportUnifiedPages(doc, planInput, targetSpec, services);
  const copies = Math.max(1, batchExport.plan.uniformCopies);
  const previewPages: UnifiedPreviewPageView[] = batchExport.pages.map((p, idx) => ({
    pngBase64: p.pngBase64,
    widthPx: p.widthPx,
    heightPx: p.heightPx,
    widthMm: p.widthMm,
    heightMm: p.heightMm,
    finalLengthMm: p.finalLengthMm,
    deviceMarginMm: p.deviceMarginMm,
    hasDeviceMargin: p.hasDeviceMargin,
    sourceIndex: idx,
    cutAfter: false,
    halfCutAfter: null,
  }));
  const outputOrder: number[] = [];
  for (let copy = 0; copy < copies; copy += 1) {
    for (let idx = 0; idx < previewPages.length; idx += 1) outputOrder.push(idx);
  }

  return {
    kind: isNativePrinter(printer) ? "native" : "ipp",
    printerId: printer.id,
    adapter: capabilities?.adapter ?? printer.adapter ?? "brother_raster",
    totalSourcePages: previewPages.length,
    totalOutputPages: outputOrder.length,
    pages: previewPages,
    outputOrder,
    cutAfter: outputOrder.map(() => false),
    halfCutAfter: outputOrder.map(() => null),
    warnings: batchExport.warnings,
    profile: useEditingProfile,
    effectiveSettings: null,
    schedulingSummary: null,
    dispatchMode: "fixed",
    autoDistribute: false,
    splitPlan: null,
    variants: [],
    groupRejections: {},
    nativeRequest: null,
    batchRequest: null,
    plan: batchExport.plan,
    nextSequence: batchExport.nextSequence,
    mediaMismatchBlocked: true,
  };
}
