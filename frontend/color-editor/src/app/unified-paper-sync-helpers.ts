/**
 * App-layer bridge combining device capabilities, print draft settings, and the
 * store's mono-backed paper sync engine (`store/unified-paper-sync.ts`).
 */
import {
  type DeviceSupplyColorTarget,
  resolveDeviceColorMode,
} from "../features/color-mode/index.ts";
import {
  DEFAULT_UNIFIED_DRAFT_SETTINGS,
  resolveActiveProfile,
  toUnifiedCapabilities,
  type UnifiedPrintDraftSettings,
} from "../features/print-dialog/index.ts";
import { extractVc500wResolution } from "../host/printer-sync.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import {
  type LabelShape,
  labelShapesEqual,
  MM_PER_INCH,
  QL_BICOLOR_WIDTH_MM,
  resolveProfileLabelShape,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedOrientation,
  VC500W_ROLL_SPECS,
  type Vc500wDeviceResolution,
} from "../model/index.ts";
import {
  deviceMarginSpec,
  formatLabelLength,
  formatLabelLengthWithUnit,
  formatLengthWithUnit,
  type LengthUnit,
  splitMargins,
} from "../shared-mono/editor-page.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile as SharedPrintModeProfile,
} from "../shared-mono/index.ts";
import { supplySelect } from "../shared-mono/index.ts";
import {
  computeUnifiedDevicePaperSync,
  isFollowingLoadedMedia,
  isMonoNativeEditingActive,
  type PaperLengthTracker,
  projectUnifiedCanvasToMonoDoc,
  selectUnifiedIsDirty,
  type UnifiedCanvasUpdatePatch,
  type UnifiedDevicePaperSyncResult,
  type UnifiedEditorStoreApi,
  type UnifiedPaperSyncMode,
} from "../store/index.ts";

/** Default per-side overprint bleed (0.02 in = 0.508 mm) for 9–25 mm VC-500W rolls. */
export const FULL_COLOR_DEFAULT_BLEED_MM = 0.508;

/** Cross-width threshold (mm) at or above which VC-500W rolls have zero physical bleed (50 mm roll). */
export const FULL_COLOR_BLEED_MAX_CROSS_MM = 45;

/** Returns true when a full-color VC-500W roll supports overprint bleed (9–25 mm; false for 50 mm). */
export function supportsFullColorBleed(
  widthMm: number,
  heightMm: number,
  orientation?: UnifiedOrientation,
): boolean {
  const crossMm =
    orientation === "portrait"
      ? widthMm
      : orientation === "landscape"
        ? heightMm
        : Math.min(widthMm, heightMm);
  return Number.isFinite(crossMm) && crossMm > 0 && crossMm < FULL_COLOR_BLEED_MAX_CROSS_MM;
}

/** Clamps full-color bleed to `0` on 50 mm rolls while preserving valid bleed on 9–25 mm rolls (P-17). */
export function resolveFullColorBleedMm(
  widthMm: number,
  heightMm: number,
  requestedBleedMm?: number,
  orientation?: UnifiedOrientation,
): number {
  if (!supportsFullColorBleed(widthMm, heightMm, orientation)) return 0;
  if (typeof requestedBleedMm === "number" && Number.isFinite(requestedBleedMm)) {
    return Math.max(0, requestedBleedMm);
  }
  return FULL_COLOR_DEFAULT_BLEED_MM;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asFiniteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

function asNonEmptyString(value: unknown): string | null {
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : null;
}

export interface PaperMismatchInfo {
  readonly kind: "cross" | "upright" | "fixed_length";
  readonly label: string;
  readonly issueMessage: string;
}

export interface PaperSyncOptions {
  readonly draft?: Partial<UnifiedPrintDraftSettings> | null;
  readonly supplyCatalog?: unknown;
  readonly pristine?: boolean;
  readonly tracker?: PaperLengthTracker | null;
  readonly targetColorMode?: UnifiedColorMode | null;
}

/** Checks whether the store currently holds an untouched blank document following loaded media. */
export function isPristineBlankUnifiedDoc(
  store: UnifiedEditorStoreApi,
  hasActiveTemplate = false,
): boolean {
  if (hasActiveTemplate) return false;
  const s = store.getState();
  const doc = s.document;
  if (!isFollowingLoadedMedia(doc)) return false;
  return (
    !selectUnifiedIsDirty(s) &&
    doc.objects.length === 0 &&
    doc.groups.length === 0 &&
    doc.table_groups.length === 0 &&
    doc.page_frame === null &&
    doc.background.kind === "color" &&
    doc.background.color.toUpperCase() === "#FFFFFF"
  );
}

/**
 * Resolves the effective print mode profile taking active print settings (`mode`, `media_code`,
 * `media_sense`, `label_width_mm`, `label_length_mm`, `media_block_base64`, and optional supply
 * selection) into account, matching `web/print-settings.js::profile()`.
 */
export function resolveEffectivePrintProfile(
  capabilities: PrinterPrintCapabilities | null,
  draft?: Partial<UnifiedPrintDraftSettings> | null,
  printer?: PrinterSummary | null,
  supplyCatalog?: unknown,
): SharedPrintModeProfile | null {
  if (!capabilities || !Array.isArray(capabilities.modes) || capabilities.modes.length === 0) {
    return null;
  }
  const unifiedCaps = toUnifiedCapabilities(capabilities);
  const preferredMode =
    asNonEmptyString(draft?.mode && draft.mode !== "default" ? draft.mode : null) ??
    asNonEmptyString(capabilities.last_used_settings?.mode) ??
    asNonEmptyString(capabilities.default_settings?.mode) ??
    "default";
  const mergedDraft: UnifiedPrintDraftSettings = {
    ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
    ...(capabilities.default_settings as Partial<UnifiedPrintDraftSettings> | undefined),
    ...(draft ?? {}),
    mode: preferredMode,
  };
  let profile = resolveActiveProfile(unifiedCaps, mergedDraft);
  if (!profile) {
    const fallback =
      capabilities.modes.find((m) => m.id === preferredMode) ?? capabilities.modes[0];
    profile = (fallback ?? null) as SharedPrintModeProfile | null;
  }
  if (!profile) return null;

  if (
    supplyCatalog &&
    typeof mergedDraft.expected_media_type === "number" &&
    (capabilities.adapter === "brother_raster" || capabilities.adapter === "epson_labelworks")
  ) {
    try {
      const cat = supplySelect.buildSupplyCatalog({
        catalogue: supplyCatalog,
        capabilities: capabilities as unknown as MonoPrintCapabilities,
        printer: (printer ?? null) as never,
      });
      const hit = cat.options.find(
        (item) => !item.disabled && item.expectedMediaType === mergedDraft.expected_media_type,
      );
      if (hit) {
        profile = supplySelect.effectiveSupplyProfile(profile, hit) ?? profile;
      }
    } catch {
      // Keep base profile when supply catalog is partial.
    }
  }
  return profile;
}

/** Determines whether a printer/supply synchronizes via monochrome native, bicolor 62mm, or VC-500W rules. */
export function resolvePaperSyncMode(params: {
  readonly printer: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly docColorMode: UnifiedColorMode;
  readonly targetColorMode?: UnifiedColorMode | null;
  readonly colorTarget?: DeviceSupplyColorTarget | null;
}): UnifiedPaperSyncMode | null {
  const { printer, capabilities, media, docColorMode, targetColorMode, colorTarget } = params;
  const adapter = capabilities?.adapter ?? printer?.adapter ?? "";
  const effectiveMode = targetColorMode ?? docColorMode;

  if (adapter === "brother_vc500w") {
    return "full_color";
  }
  if (adapter === "brother_ql" || adapter === "brother_ql2") {
    const targetMax = colorTarget ? resolveDeviceColorMode(colorTarget) : null;
    const isBicolorSupply =
      media?.two_color_detected === true ||
      capabilities?.roll_media_kind === "dk_2251_bicolor" ||
      media?.roll_media_kind === "dk_2251_bicolor" ||
      (targetMax === "bicolor_black_red" &&
        capabilities?.roll_media_kind !== "dk_2205_mono" &&
        media?.roll_media_kind !== "dk_2205_mono");
    if (effectiveMode === "bicolor_black_red" && isBicolorSupply) {
      return "bicolor_black_red";
    }
  }
  if (capabilities?.native) {
    return "monochrome_native";
  }
  return null;
}

/** Extracts VC-500W crossweb/feed resolution when active adapter is `brother_vc500w`. */
export function resolveVc500wResolution(
  capabilities: PrinterPrintCapabilities | null,
  mode?: string | null,
): Vc500wDeviceResolution | null {
  if (capabilities?.adapter !== "brother_vc500w") return null;
  const normalizedMode = mode === "standard" || mode === "color" ? "color" : "vivid";
  return extractVc500wResolution(capabilities, normalizedMode);
}

/** Computes printable cross height in mm for a non-upright native monochrome profile. */
export function resolvePrintableCrossMm(profile: SharedPrintModeProfile | null): number | null {
  if (!profile || profile.upright_bitmap) return null;
  if (!Number.isFinite(profile.printable_height_points) || profile.printable_height_points <= 0) {
    return null;
  }
  if (!Number.isFinite(profile.head_dpi) || profile.head_dpi <= 0) return null;
  return (profile.printable_height_points * MM_PER_INCH) / profile.head_dpi;
}

/** Computes the full `UnifiedDevicePaperSyncResult` for the given device, settings, and document. */
export function computeDevicePaperSyncResult(params: {
  readonly printer: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly doc: UnifiedDocument;
  readonly colorTarget: DeviceSupplyColorTarget | null;
  readonly loadedWidthMm: number | null;
  readonly options?: PaperSyncOptions;
}): UnifiedDevicePaperSyncResult | null {
  const { printer, capabilities, media, doc, colorTarget, loadedWidthMm, options } = params;
  const syncMode = resolvePaperSyncMode({
    printer,
    capabilities,
    media,
    docColorMode: doc.color_mode,
    targetColorMode: options?.targetColorMode ?? null,
    colorTarget,
  });
  if (!syncMode) return null;

  const profile = resolveEffectivePrintProfile(
    capabilities,
    options?.draft ?? null,
    printer,
    options?.supplyCatalog,
  );
  const vc500wResolution =
    syncMode === "full_color"
      ? resolveVc500wResolution(capabilities, options?.draft?.mode ?? null)
      : null;

  const result = computeUnifiedDevicePaperSync({
    doc,
    syncMode,
    capabilities: (capabilities as unknown as MonoPrintCapabilities | null) ?? null,
    profile,
    mediaWidthMm: loadedWidthMm,
    vc500wResolution,
    pristine: options?.pristine ?? false,
    tracker: options?.tracker ?? null,
  });
  if (result && syncMode === "full_color") {
    const nextW = result.patch.width_mm ?? doc.canvas.width_mm;
    const nextH = result.patch.height_mm ?? doc.canvas.height_mm;
    const nextOrientation = result.patch.orientation ?? doc.canvas.orientation;
    if (!supportsFullColorBleed(nextW, nextH, nextOrientation) && result.patch.bleed_mm !== 0) {
      return { ...result, patch: { ...result.patch, bleed_mm: 0 } };
    }
  }
  return result;
}

/**
 * Formats a concise nominal-width vs printable-height readout matching legacy
 * `web/printer-linkage.js::editorTargetMediaSummary` (e.g. `"耗材 24 mm · 可打印高 20.32 mm"`).
 */
export function formatTargetMediaMeta(params: {
  readonly printer: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly profile: SharedPrintModeProfile | null;
  readonly colorMode: UnifiedColorMode;
  readonly loadedWidthMm: number | null;
  readonly unit?: LengthUnit;
}): string | null {
  const { printer, capabilities, profile, colorMode, loadedWidthMm, unit = "mm" } = params;
  if (
    !isMonoNativeEditingActive({
      colorMode,
      capabilities: (capabilities as unknown as MonoPrintCapabilities | null) ?? null,
      profile,
    }) ||
    printer?.adapter === "brother_vc500w" ||
    !profile
  ) {
    return null;
  }

  if (profile.upright_bitmap) {
    const w = asFiniteNumber(profile.label_width_mm);
    const h = asFiniteNumber(profile.label_length_mm);
    if (w !== null && h !== null) {
      return t("uPaper.labelSize", {
        width: formatLabelLength(w, unit),
        height: formatLabelLengthWithUnit(h, unit),
      });
    }
    return null;
  }

  const printableMm = resolvePrintableCrossMm(profile);
  if (printableMm === null) return null;
  const tapeMm = asFiniteNumber(profile.tape_width_mm) ?? loadedWidthMm;
  if (tapeMm !== null && printableMm > tapeMm + 0.05) {
    return null;
  }
  const printableText = formatLengthWithUnit(printableMm, unit);
  if (tapeMm !== null && Math.abs(tapeMm - printableMm) > 0.15) {
    return t("uPaper.tapeVsPrintable", {
      tape: formatLabelLengthWithUnit(tapeMm, unit),
      printable: printableText,
    });
  }
  return t("uPaper.printableHeight", { printable: printableText });
}

/**
 * Evaluates whether the document canvas dimensions mismatch the active device's printable paper geometry.
 */
export function evaluatePaperMismatch(params: {
  readonly printer: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly doc: UnifiedDocument;
  readonly profile: SharedPrintModeProfile | null;
  readonly colorTarget: DeviceSupplyColorTarget | null;
  readonly loadedWidthMm: number | null;
  readonly unit?: LengthUnit;
}): PaperMismatchInfo | null {
  const {
    printer,
    capabilities,
    media,
    doc,
    profile,
    colorTarget,
    loadedWidthMm,
    unit = "mm",
  } = params;
  if (!printer) return null;

  const syncMode = resolvePaperSyncMode({
    printer,
    capabilities,
    media,
    docColorMode: doc.color_mode,
    colorTarget,
  });

  const portrait = doc.canvas.orientation === "portrait";
  const docCrossMm = portrait ? doc.canvas.width_mm : doc.canvas.height_mm;
  const docFeedMm = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;

  if (syncMode === "monochrome_native" && profile && capabilities?.native) {
    if (profile.upright_bitmap) {
      const targetW = asFiniteNumber(profile.label_width_mm);
      const targetH = asFiniteNumber(profile.label_length_mm);
      if (
        targetW !== null &&
        targetH !== null &&
        (Math.abs(doc.canvas.width_mm - targetW) > 0.5 ||
          Math.abs(doc.canvas.height_mm - targetH) > 0.5)
      ) {
        const docText = `${formatLabelLength(doc.canvas.width_mm, unit)}×${formatLabelLength(doc.canvas.height_mm, unit)}`;
        const targetText = `${formatLabelLength(targetW, unit)}×${formatLabelLength(targetH, unit)}`;
        return {
          kind: "upright",
          label: t("uPaper.mismatchSize", { doc: docText, target: targetText }),
          issueMessage: t("uPaper.issueSizeMismatch", { doc: docText, target: targetText }),
        };
      }
      return null;
    }

    const printableMm = resolvePrintableCrossMm(profile);
    if (printableMm !== null && Math.abs(docCrossMm - printableMm) > 0.5) {
      const docText = formatLengthWithUnit(docCrossMm, unit);
      const targetText = formatLengthWithUnit(printableMm, unit);
      return {
        kind: "cross",
        label: t("uPaper.mismatchCross", { doc: docText, target: targetText }),
        issueMessage: t("uPaper.issueCrossMismatch", {
          target: Number(printableMm.toFixed(2)),
          doc: Number(docCrossMm.toFixed(2)),
        }),
      };
    }

    const spec = deviceMarginSpec(capabilities as unknown as MonoPrintCapabilities, profile);
    if (
      spec.fixedLength &&
      typeof spec.fixedFinalLengthMm === "number" &&
      spec.fixedFinalLengthMm > 0 &&
      Math.abs(docFeedMm - spec.fixedFinalLengthMm) > 0.5
    ) {
      const docText = formatLabelLengthWithUnit(docFeedMm, unit);
      const targetText = formatLabelLengthWithUnit(spec.fixedFinalLengthMm, unit);
      return {
        kind: "fixed_length",
        label: t("uPaper.mismatchSize", { doc: docText, target: targetText }),
        issueMessage: t("uPaper.issueSizeMismatch", {
          target: Number(spec.fixedFinalLengthMm.toFixed(1)),
          doc: Number(docFeedMm.toFixed(1)),
        }),
      };
    }
    return null;
  }

  if (syncMode === "bicolor_black_red") {
    if (Math.abs(docCrossMm - QL_BICOLOR_WIDTH_MM) > 0.5) {
      return {
        kind: "cross",
        label: t("uPaper.mismatchSize", {
          doc: formatLabelLengthWithUnit(docCrossMm, unit),
          target: formatLabelLengthWithUnit(QL_BICOLOR_WIDTH_MM, unit),
        }),
        issueMessage: t("uPaper.issueSizeMismatch", {
          target: QL_BICOLOR_WIDTH_MM,
          doc: Number(docCrossMm.toFixed(1)),
        }),
      };
    }
    return null;
  }

  if (syncMode === "full_color" && loadedWidthMm !== null) {
    const matched = VC500W_ROLL_SPECS.reduce((best, s) =>
      Math.abs(s.nominalWidthMm - loadedWidthMm) < Math.abs(best.nominalWidthMm - loadedWidthMm)
        ? s
        : best,
    );
    if (Math.abs(docCrossMm - matched.nominalWidthMm) > 0.5) {
      return {
        kind: "cross",
        label: t("uPaper.mismatchSize", {
          doc: formatLabelLengthWithUnit(docCrossMm, unit),
          target: formatLabelLengthWithUnit(matched.nominalWidthMm, unit),
        }),
        issueMessage: t("uPaper.issueSizeMismatch", {
          target: matched.nominalWidthMm,
          doc: Number(docCrossMm.toFixed(1)),
        }),
      };
    }
    return null;
  }

  // Fallback when capabilities are unavailable (e.g. offline printer summary only).
  if (!capabilities && loadedWidthMm !== null && Math.abs(loadedWidthMm - docCrossMm) > 1.5) {
    return {
      kind: "cross",
      label: t("uPaper.mismatchSize", {
        doc: formatLabelLengthWithUnit(docCrossMm, unit),
        target: formatLabelLengthWithUnit(loadedWidthMm, unit),
      }),
      issueMessage: t("uApp.device.issueWidthMismatch", {
        loaded: Number(loadedWidthMm.toFixed(1)),
        doc: Number(docCrossMm.toFixed(1)),
      }),
    };
  }
  return null;
}

/** Computes concise status-bar margin summary via `shared-mono/editor-page.ts::splitMargins`. */
export function computeMonoMarginSplit(
  doc: UnifiedDocument,
  capabilities: PrinterPrintCapabilities | null,
  profile: SharedPrintModeProfile | null,
  settingsMarginMm?: number | null,
) {
  if (
    !isMonoNativeEditingActive({
      colorMode: doc.color_mode,
      capabilities: (capabilities as unknown as MonoPrintCapabilities | null) ?? null,
      profile,
    }) ||
    !profile
  ) {
    return null;
  }
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  return splitMargins(monoDoc, capabilities as unknown as MonoPrintCapabilities, profile, {
    settingsMarginMm: settingsMarginMm ?? null,
  });
}

/** Returns true when two `SharedPrintModeProfile` objects differ in paper-sync geometry. */
export function profilesDifferInPaperGeometry(
  a: SharedPrintModeProfile | null,
  b: SharedPrintModeProfile | null,
): boolean {
  if (a === b) return false;
  if (!a || !b) return true;
  return (
    a.head_dpi !== b.head_dpi ||
    a.feed_dpi !== b.feed_dpi ||
    a.printable_height_points !== b.printable_height_points ||
    a.min_length_dots !== b.min_length_dots ||
    a.max_length_dots !== b.max_length_dots ||
    a.margin_dots !== b.margin_dots ||
    Boolean(a.upright_bitmap) !== Boolean(b.upright_bitmap) ||
    a.label_width_mm !== b.label_width_mm ||
    a.label_length_mm !== b.label_length_mm ||
    a.fixed_length_mm !== b.fixed_length_mm ||
    a.media_shape !== b.media_shape ||
    a.cross_min_margin_mm !== b.cross_min_margin_mm ||
    !labelShapesEqual(resolveProfileLabelShape(a), resolveProfileLabelShape(b))
  );
}

function isPlainRfidOnlyShape(shape: LabelShape | undefined): boolean {
  if (shape?.kind !== "rectangular") return false;
  if (
    shape.corner_radius_mm !== undefined ||
    shape.center_hole !== undefined ||
    shape.tails !== undefined ||
    (shape.folds?.length ?? 0) > 0 ||
    shape.laminate_zone !== undefined ||
    shape.tab !== undefined ||
    shape.manual_cut_lines !== undefined ||
    shape.multi_column !== undefined
  ) {
    return false;
  }
  return Boolean(
    shape.keepout_zones?.length && shape.keepout_zones.every((zone) => zone.kind === "rfid_inlay"),
  );
}

/**
 * Clears a stale device-synced `rfid_inlay` `doc.canvas.label_shape` when toggling FBPL RFID off
 * (or switching to continuous sense), while preserving any custom user-authored shapes.
 */
export function reconcileDeviceRfidLabelShapeSync(params: {
  readonly syncRes: UnifiedDevicePaperSyncResult | null;
  readonly doc: UnifiedDocument;
  readonly prevProfile: SharedPrintModeProfile | null;
  readonly nextProfile: SharedPrintModeProfile | null;
}): UnifiedDevicePaperSyncResult | null {
  const { syncRes, doc, prevProfile, nextProfile } = params;
  const prevShape = resolveProfileLabelShape(prevProfile);
  const nextShape = resolveProfileLabelShape(nextProfile);
  const prevHasRfid = Boolean(prevShape?.keepout_zones?.some((z) => z.kind === "rfid_inlay"));
  if (!prevHasRfid || nextShape !== null) return syncRes;
  const docShape = doc.canvas.label_shape;
  if (!docShape) return syncRes;
  if (!labelShapesEqual(docShape, prevShape) && !isPlainRfidOnlyShape(docShape)) {
    return syncRes;
  }
  const nextPatch: UnifiedCanvasUpdatePatch = {
    ...(syncRes?.patch ?? {}),
    label_shape: undefined,
  };
  if (syncRes) {
    return { ...syncRes, changed: true, patch: nextPatch };
  }
  return { patch: nextPatch, mediaWidthMm: null, changed: true };
}

/** Extracts loaded nominal width (mm) from a capabilities/media/printer triple. */
export function extractLoadedNominalWidthMm(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): number | null {
  const capLoaded = asRecord(capabilities?.loaded_media);
  const printerCaps = asRecord(printer?.capabilities);
  const printerRoll = asRecord(printerCaps?.loaded_roll);
  const printerLoaded = asRecord(printerCaps?.loaded_media);
  const printerSupply = asRecord(printer?.supply);

  return (
    asFiniteNumber(media?.width_mm) ??
    asFiniteNumber(capLoaded?.width_mm) ??
    asFiniteNumber(printerRoll?.nominal_width_mm) ??
    asFiniteNumber(printerLoaded?.width_mm) ??
    asFiniteNumber(printerSupply?.width_mm) ??
    asFiniteNumber(printer?.tape_width_mm) ??
    asFiniteNumber(printer?.media_width_mm)
  );
}

/** Extracts loaded die-cut length (mm) when present (null for continuous tape/roll). */
export function extractLoadedLengthMm(
  printer: PrinterSummary | null,
  capabilities: PrinterPrintCapabilities | null,
  media: PrinterMediaResponse | null,
): number | null {
  const capLoaded = asRecord(capabilities?.loaded_media);
  const printerCaps = asRecord(printer?.capabilities);
  const printerLoaded = asRecord(printerCaps?.loaded_media);
  const printerSupply = asRecord(printer?.supply);

  return (
    asFiniteNumber(media?.length_mm) ??
    asFiniteNumber(capLoaded?.length_mm) ??
    asFiniteNumber(printerLoaded?.length_mm) ??
    asFiniteNumber(printerSupply?.length_mm)
  );
}

/**
 * Applies pristine device paper synchronization silently (no undo history, stays clean)
 * onto the unified editor store when the current document is an untouched blank canvas.
 */
export function applyPristineDevicePaperToStore(params: {
  readonly store: UnifiedEditorStoreApi;
  readonly printer: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly media: PrinterMediaResponse | null;
  readonly colorTarget: DeviceSupplyColorTarget | null;
  readonly tracker: PaperLengthTracker;
  readonly requestedColorMode?: UnifiedColorMode;
}): boolean {
  const { store, printer, capabilities, media, colorTarget, tracker, requestedColorMode } = params;
  if (!isFollowingLoadedMedia(store.getState().document)) return false;
  const targetColorMode = requestedColorMode ?? resolveDeviceColorMode(colorTarget);
  const loadedWidthMm = extractLoadedNominalWidthMm(printer, capabilities, media);
  const res = computeDevicePaperSyncResult({
    printer,
    capabilities,
    media,
    doc: store.getState().document,
    colorTarget,
    loadedWidthMm,
    options: { pristine: true, tracker, targetColorMode },
  });
  if (!res) return false;
  const applied = store
    .getState()
    .applyDevicePaperSync(res.patch, { silentPristine: true, colorMode: targetColorMode });
  return applied.ok && applied.value;
}
