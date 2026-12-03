/**
 * Editing-profile synthesizer and canvas-patch builder for manually selected consumables.
 */
import * as M from "../model/index.ts";
import { areAllMarginsEqual } from "../shared-mono/editor-margins.ts";
import {
  DEFAULT_MARGINS,
  defaultMarginsForDevice,
  deviceMarginSpec,
  MM_PER_INCH,
} from "../shared-mono/editor-page.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import type { UnifiedCanvasUpdatePatch } from "./unified-document-slice.ts";
import {
  asMediaNonNegNum,
  asMediaPosNum,
  closeMediaMm,
  type ResolvedEditingMedia,
  type UnifiedMediaCatalogModel,
  type UnifiedMediaOption,
} from "./unified-media-catalog-types.ts";
import {
  isMonoNativeEditingActive,
  resolveNoMarginFloorPatchForDocument,
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedSafeAreaBoxMm,
} from "./unified-media-printable.ts";
import { computeDocumentCrossBoundsMm } from "./unified-media-recenter.ts";
import {
  computeUnifiedDevicePaperSync,
  type PaperLengthTracker,
  type UnifiedPaperSyncMode,
} from "./unified-paper-sync.ts";

export { isMonoNativeEditingActive, resolveUnifiedSafeAreaBoxMm, type UnifiedSafeAreaBoxMm };

const DEFAULT_CONTINUOUS_FEED_MM = 60;
const FULL_COLOR_DEFAULT_BLEED_MM = 0.508;
const FULL_COLOR_NO_BLEED_MIN_MM = 45;
const MARGIN_EPS_MM = 0.001;
const DEVICE_MARGIN_ADAPTERS = new Set([
  "brother_raster",
  "brother_ql",
  "brother_ql2",
  "brother_tdrj",
]);

/**
 * Preserves explicit `"无边距"` (`margin_preset === "none"`) across consumable/printer switches
 * by adapting to the target consumable's hardware minimum floor, and restores a visible
 * cross-axis boundary ONLY when an untouched built-in zero-cross tape template
 * (`restoreTemplateZeroCross: true`) is switched to a different tape width.
 */
export function restoreZeroCrossMarginsOnWidthChange(params: {
  readonly doc: M.UnifiedDocument;
  readonly patch: UnifiedCanvasUpdatePatch;
  readonly capabilities: PrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly colorMode?: M.UnifiedColorMode;
  readonly restoreTemplateZeroCross?: boolean;
}): UnifiedCanvasUpdatePatch {
  const { doc, patch, capabilities, profile, colorMode, restoreTemplateZeroCross = false } = params;
  if (doc.canvas.margin_preset === "none") {
    const noMargin = resolveNoMarginFloorPatchForDocument({
      doc,
      patch,
      colorMode: colorMode ?? doc.color_mode,
      capabilities,
      profile,
    });
    return { ...patch, ...noMargin };
  }
  if (!restoreTemplateZeroCross || profile?.upright_bitmap) return patch;
  const prevOrientation = doc.canvas.orientation;
  const nextOrientation = patch.orientation ?? prevOrientation;
  const prevCross = prevOrientation === "portrait" ? doc.canvas.width_mm : doc.canvas.height_mm;
  const nextW = patch.width_mm ?? doc.canvas.width_mm;
  const nextH = patch.height_mm ?? doc.canvas.height_mm;
  const nextCross = nextOrientation === "portrait" ? nextW : nextH;
  if (Math.abs(nextCross - prevCross) <= 0.05) return patch;

  const baseMargins: M.CanvasMarginsMm = {
    ...doc.canvas.margins_mm,
    ...(patch.margins_mm ?? {}),
  };
  const crossStart = nextOrientation === "portrait" ? baseMargins.left : baseMargins.top;
  const crossEnd = nextOrientation === "portrait" ? baseMargins.right : baseMargins.bottom;
  const feedStart = nextOrientation === "portrait" ? baseMargins.top : baseMargins.left;
  const feedEnd = nextOrientation === "portrait" ? baseMargins.bottom : baseMargins.right;
  if (
    crossStart > MARGIN_EPS_MM ||
    crossEnd > MARGIN_EPS_MM ||
    (feedStart <= MARGIN_EPS_MM && feedEnd <= MARGIN_EPS_MM)
  ) {
    return patch;
  }

  const floor2 = (v: number) =>
    Number.isFinite(v) && v > 0 ? Math.floor(v * 100 + 1e-9) / 100 : 0;
  const defaults =
    capabilities && profile
      ? defaultMarginsForDevice(capabilities, profile, nextOrientation)
      : {
          ...DEFAULT_MARGINS,
          top: Math.min(DEFAULT_MARGINS.top, floor2(Math.max(0, (nextCross - 1) / 2))),
          bottom: Math.min(DEFAULT_MARGINS.bottom, floor2(Math.max(0, (nextCross - 1) / 2))),
        };
  let targetCross = nextOrientation === "portrait" ? defaults.left : defaults.top;
  if (targetCross <= MARGIN_EPS_MM) return patch;

  const contentSpan = computeDocumentCrossBoundsMm(doc, nextOrientation)?.span ?? null;
  if (
    contentSpan !== null &&
    contentSpan < nextCross - 0.2 &&
    nextCross - 2 * targetCross < contentSpan
  ) {
    targetCross = Math.max(0.2, floor2((nextCross - contentSpan) / 2));
  }
  const nextMargins: M.CanvasMarginsMm =
    nextOrientation === "portrait"
      ? { top: baseMargins.top, bottom: baseMargins.bottom, left: targetCross, right: targetCross }
      : { top: targetCross, bottom: targetCross, left: baseMargins.left, right: baseMargins.right };
  return {
    ...patch,
    margins_mm: nextMargins,
    margin_uniform: areAllMarginsEqual(nextMargins),
    margin_preset: M.inferMarginPreset(nextMargins),
  };
}

function synthesizeLabelShapeForOption(
  option: UnifiedMediaOption,
  capabilities: PrintCapabilities | null,
  docHeightMm: number,
): M.LabelShape | undefined {
  const fromSpec = option.spec?.label_shape ? M.parseLabelShape(option.spec.label_shape) : null;
  if (fromSpec) return fromSpec;
  if (option.rfid) {
    const rules = capabilities?.fields?.rfid_media?.label_shapes;
    if (Array.isArray(rules) && rules.length > 0) {
      let chosen = rules[0]?.label_shape;
      for (const rule of rules) {
        if (
          rule.min_label_length_mm_exclusive === null ||
          docHeightMm > rule.min_label_length_mm_exclusive
        ) {
          chosen = rule.label_shape;
        }
      }
      const parsed = M.parseLabelShape(chosen);
      if (parsed) return parsed;
    }
    return {
      kind: "rectangular",
      keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: { feed_start_mm: 5 } }],
    };
  }
  if (option.kind === "die_cut_round" || option.shape === "round") {
    return option.centerHoleNoPrintMm
      ? { kind: "round", center_hole: { diameter_mm: option.centerHoleNoPrintMm } }
      : { kind: "round" };
  }
  if (option.kind === "die_cut_oval" || option.shape === "oval") return { kind: "oval" };
  if (option.kind === "flag") return { kind: "flag" };
  if (option.kind === "folder") return { kind: "folder" };
  if (option.kind === "tube" || option.kind === "pvc_tube") return { kind: "tube" };
  if (option.kind === "self_laminating") return { kind: "self_laminating" };
  if (
    option.kind === "wristband" ||
    option.kind === "price_tag" ||
    option.kind === "glasses" ||
    option.kind === "self_expiring"
  ) {
    return { kind: option.kind };
  }
  if (option.kind === "die_cut" && !M.isUserSuppliedRollAdapter(option.adapter)) {
    return { kind: "rectangular" };
  }
  return undefined;
}

function normalizeShapeName(shape: string | null | undefined): string | null {
  if (!shape) return null;
  return shape === "rectangle" ? "rectangular" : shape;
}

/**
 * Returns true only when `baseProfile` already describes the same physical geometry as the
 * observed `option` (nominal width, die-cut length, and shape). Prevents a stale or
 * registered-width `baseProfile` from overriding a live-probed consumable under "跟随装载".
 */
function loadedOptionMatchesBaseProfile(
  option: UnifiedMediaOption,
  baseProfile: PrintModeProfile,
): boolean {
  if (option.adapter === "brother_fbpl") return true;
  if (
    option.widthMm !== null &&
    typeof baseProfile.tape_width_mm === "number" &&
    Number.isFinite(baseProfile.tape_width_mm) &&
    baseProfile.tape_width_mm > 0 &&
    Math.abs(option.widthMm - baseProfile.tape_width_mm) > 0.15
  ) {
    return false;
  }
  if (
    option.lengthMm !== null &&
    typeof baseProfile.label_length_mm === "number" &&
    Number.isFinite(baseProfile.label_length_mm) &&
    baseProfile.label_length_mm > 0 &&
    Math.abs(option.lengthMm - baseProfile.label_length_mm) > 0.5
  ) {
    return false;
  }
  const optShape = normalizeShapeName(option.shape);
  const baseShape = normalizeShapeName(baseProfile.media_shape);
  if (optShape && baseShape && optShape !== baseShape) {
    return false;
  }
  return true;
}

/** Builds a synthetic `PrintModeProfile` and `PrintCapabilities` for a selected catalog consumable. */
export function buildProfileForMediaOption(params: {
  readonly option: UnifiedMediaOption;
  readonly capabilities: PrintCapabilities | null;
  readonly baseProfile: PrintModeProfile | null;
  readonly doc: M.UnifiedDocument;
}): { readonly profile: PrintModeProfile | null; readonly capabilities: PrintCapabilities | null } {
  const { option, capabilities, baseProfile, doc } = params;
  if (option.isCustom) return { profile: null, capabilities: null };
  if (option.isLoaded && baseProfile && loadedOptionMatchesBaseProfile(option, baseProfile)) {
    return { profile: baseProfile, capabilities };
  }

  if (option.adapter === "brother_fbpl") {
    const headDpi = baseProfile?.head_dpi ?? 203;
    const dpmm = baseProfile?.dots_per_mm ?? (headDpi === 600 ? 24 : headDpi === 300 ? 12 : 8);
    const labelShape = synthesizeLabelShapeForOption(option, capabilities, doc.canvas.height_mm);
    const profile: PrintModeProfile = {
      ...(baseProfile ?? {
        feed_dpi: headDpi,
        head_dpi: headDpi,
        printable_height_points: Math.round(doc.canvas.width_mm * dpmm),
        min_length_dots: Math.round(10 * dpmm),
        max_length_dots: Math.round(2000 * dpmm),
      }),
      upright_bitmap: true,
      dots_per_mm: dpmm,
      label_width_mm: doc.canvas.width_mm,
      label_length_mm: doc.canvas.height_mm,
      media_shape: option.shape ?? (option.kind === "tape" ? "continuous" : "rectangular"),
      label_shape: labelShape,
    };
    const sameCaps = capabilities?.adapter === "brother_fbpl" ? capabilities : null;
    return {
      profile,
      capabilities: {
        ...(sameCaps ?? {}),
        native: true,
        adapter: "brother_fbpl",
        fields: {
          ...(sameCaps?.fields ?? {}),
          margin_mm: {
            supported: false,
            adjustable: false,
            min: 0,
            max: 0,
            cross_min_mm: 0,
          },
        },
      },
    };
  }

  if (option.adapter === "brother_vc500w") {
    const spec = option.spec;
    const nominalW = asMediaPosNum(spec?.nominal_width_mm) ?? option.widthMm ?? 50;
    const minLenMm = asMediaPosNum(spec?.min_length_mm) ?? 25.4;
    const maxLenMm = asMediaPosNum(spec?.max_length_mm) ?? 431.8;
    const dpi = baseProfile?.head_dpi ?? 313;
    const pts =
      asMediaPosNum(spec?.editor_313dpi_width_px) ?? Math.round((nominalW * dpi) / MM_PER_INCH);
    const profile: PrintModeProfile = {
      head_dpi: dpi,
      feed_dpi: dpi,
      printable_height_points: pts,
      min_length_dots: Math.round((minLenMm * dpi) / MM_PER_INCH),
      max_length_dots: Math.round((maxLenMm * dpi) / MM_PER_INCH),
      margin_dots: 0,
      min_margin_dots: 0,
      max_margin_dots: 0,
      tape_width_mm: nominalW,
      cross_min_margin_mm: 0,
      media_code: option.mediaCode ?? undefined,
      media_shape: "continuous",
    };
    const sameCaps = capabilities?.adapter === "brother_vc500w" ? capabilities : null;
    return {
      profile,
      capabilities: {
        ...(sameCaps ?? {}),
        native: true,
        adapter: "brother_vc500w",
        fields: {
          ...(sameCaps?.fields ?? {}),
          margin_mm: {
            supported: false,
            adjustable: false,
            min: 0,
            max: 0,
            cross_min_mm: 0,
          },
        },
      },
    };
  }

  const spec = option.spec;
  const printablePts = asMediaPosNum(spec?.printable_height_points);
  const headDpi = asMediaPosNum(spec?.head_dpi) ?? baseProfile?.head_dpi ?? 300;
  if (printablePts === null) return { profile: null, capabilities };

  const specFeedDpi = asMediaPosNum(spec?.feed_dpi) ?? headDpi;
  const minLenDots = asMediaPosNum(spec?.min_length_dots) ?? 1;
  const maxLenDots = asMediaPosNum(spec?.max_length_dots) ?? 10_000;
  const isFixed = minLenDots > 0 && minLenDots === maxLenDots;
  const sameAdapterCaps = capabilities?.adapter === option.adapter ? capabilities : null;
  const feedDpi =
    !isFixed &&
    baseProfile &&
    sameAdapterCaps !== null &&
    baseProfile.head_dpi === headDpi &&
    baseProfile.feed_dpi > 0 &&
    baseProfile.min_length_dots !== baseProfile.max_length_dots
      ? baseProfile.feed_dpi
      : specFeedDpi;

  const deviceMarginSupported =
    typeof spec?.device_margin_supported === "boolean"
      ? spec.device_margin_supported
      : DEVICE_MARGIN_ADAPTERS.has(option.adapter);
  const scale = feedDpi !== specFeedDpi && specFeedDpi > 0 ? feedDpi / specFeedDpi : 1;
  const scaledMinLen = Math.round(minLenDots * scale);
  const scaledMaxLen = Math.round(maxLenDots * scale);

  const printableMm = (printablePts * MM_PER_INCH) / headDpi;
  const tapeWidthMm = asMediaPosNum(spec?.tape_width_mm) ?? option.widthMm ?? printableMm;
  const explicitCrossMm = asMediaNonNegNum(spec?.cross_min_margin_mm);
  const widthOffsetDots = asMediaNonNegNum(spec?.width_offset_dots);
  const crossMinMm =
    explicitCrossMm !== null
      ? explicitCrossMm
      : widthOffsetDots !== null
        ? (widthOffsetDots * MM_PER_INCH) / headDpi
        : Math.max(0, (tapeWidthMm - printableMm) / 2);

  const labelShape = synthesizeLabelShapeForOption(option, capabilities, doc.canvas.height_mm);
  const mediaShape = labelShape?.kind ?? option.shape ?? (isFixed ? "rectangular" : "continuous");

  let scaledMarginDots = 0;
  let maxMarginDots = 0;
  let marginField: NonNullable<NonNullable<PrintCapabilities["fields"]>["margin_mm"]>;

  if (!deviceMarginSupported) {
    marginField = {
      supported: false,
      adjustable: false,
      min: 0,
      max: 0,
      cross_min_mm: crossMinMm,
    };
  } else {
    const rawMarginDots = asMediaNonNegNum(spec?.margin_dots) ?? 0;
    scaledMarginDots = Math.round(rawMarginDots * scale);
    const minMarginMm = (scaledMarginDots * MM_PER_INCH) / feedDpi;

    const specMaxMarginDots = asMediaPosNum(spec?.max_margin_dots);
    const specContMinDots = asMediaNonNegNum(spec?.continuous_min_margin_dots);
    const specContMaxDots = asMediaPosNum(spec?.continuous_max_margin_dots);
    const capsMargin = sameAdapterCaps?.fields?.margin_mm;
    const capsContMin = asMediaNonNegNum(capsMargin?.continuous_min);
    const capsContMax =
      asMediaPosNum(capsMargin?.continuous_max) ??
      (capsMargin?.supported !== false && capsMargin?.adjustable !== false
        ? asMediaPosNum(capsMargin?.max)
        : null);

    const contMinMm =
      specContMinDots !== null
        ? (Math.round(specContMinDots * scale) * MM_PER_INCH) / feedDpi
        : (capsContMin ?? minMarginMm);
    const contMaxMm =
      specContMaxDots !== null
        ? (Math.round(specContMaxDots * scale) * MM_PER_INCH) / feedDpi
        : !isFixed && specMaxMarginDots !== null
          ? (Math.round(specMaxMarginDots * scale) * MM_PER_INCH) / feedDpi
          : (capsContMax ?? 127);

    maxMarginDots = isFixed
      ? scaledMarginDots
      : Math.max(
          scaledMarginDots,
          specMaxMarginDots !== null
            ? Math.round(specMaxMarginDots * scale)
            : Math.round((contMaxMm * feedDpi) / MM_PER_INCH),
        );

    const maxMarginMm = (maxMarginDots * MM_PER_INCH) / feedDpi;
    marginField = isFixed
      ? {
          supported: false,
          adjustable: false,
          fixed: minMarginMm,
          min: minMarginMm,
          max: minMarginMm,
          continuous_min: contMinMm,
          continuous_max: contMaxMm,
          cross_min_mm: crossMinMm,
        }
      : {
          supported: true,
          adjustable: maxMarginDots > scaledMarginDots,
          min: minMarginMm,
          max: maxMarginMm,
          continuous_min: contMinMm,
          continuous_max: contMaxMm,
          cross_min_mm: crossMinMm,
        };
  }

  const profile: PrintModeProfile = {
    head_dpi: headDpi,
    feed_dpi: feedDpi,
    printable_height_points: printablePts,
    min_length_dots: scaledMinLen,
    max_length_dots: scaledMaxLen,
    total_max_length_dots: deviceMarginSupported
      ? scaledMaxLen + 2 * scaledMarginDots
      : scaledMaxLen,
    margin_dots: scaledMarginDots,
    min_margin_dots: scaledMarginDots,
    max_margin_dots: maxMarginDots,
    actual_margin_mm: (scaledMarginDots * MM_PER_INCH) / feedDpi,
    tape_width_mm: tapeWidthMm,
    cross_min_margin_mm: crossMinMm,
    ...(option.mediaCode ? { media_code: option.mediaCode } : {}),
    media_shape: mediaShape,
    ...(option.lengthMm !== null ? { label_length_mm: option.lengthMm } : {}),
    ...(option.centerHoleNoPrintMm ? { center_hole_no_print_mm: option.centerHoleNoPrintMm } : {}),
    ...(labelShape ? { label_shape: labelShape } : {}),
  };

  const effectiveCaps: PrintCapabilities = {
    ...(sameAdapterCaps ?? {}),
    native: true,
    adapter: option.adapter,
    fields: {
      ...(sameAdapterCaps?.fields ?? {}),
      margin_mm: marginField,
    },
  };

  return { profile, capabilities: effectiveCaps };
}

/** Resolves the active editing profile & capabilities, decoupling manual selections from loaded media. */
export function resolveEditingMedia(params: {
  readonly doc: M.UnifiedDocument;
  readonly catalog: UnifiedMediaCatalogModel;
  readonly capabilities: PrintCapabilities | null;
  readonly loadedProfile: PrintModeProfile | null;
}): ResolvedEditingMedia {
  const { doc, catalog, capabilities, loadedProfile } = params;
  const selectedOption = catalog.options.find((o) => o.id === catalog.selectedOptionId) ?? null;

  if (!catalog.isManual) {
    if (
      selectedOption &&
      !selectedOption.isCustom &&
      (!loadedProfile || !loadedOptionMatchesBaseProfile(selectedOption, loadedProfile))
    ) {
      const built = buildProfileForMediaOption({
        option: selectedOption,
        capabilities,
        baseProfile: loadedProfile,
        doc,
      });
      if (built.profile) {
        return {
          editingProfile: built.profile,
          editingCapabilities: built.capabilities ?? capabilities,
          selectedOption,
          isManual: false,
          isCustom: false,
        };
      }
    }
    return {
      editingProfile: loadedProfile,
      editingCapabilities: capabilities,
      selectedOption,
      isManual: false,
      isCustom: false,
    };
  }
  if (catalog.isCustom || !selectedOption || selectedOption.isCustom) {
    return {
      editingProfile: null,
      editingCapabilities: null,
      selectedOption,
      isManual: true,
      isCustom: true,
    };
  }
  const built = buildProfileForMediaOption({
    option: selectedOption,
    capabilities,
    baseProfile: loadedProfile,
    doc,
  });
  return {
    editingProfile: built.profile,
    editingCapabilities: built.capabilities,
    selectedOption,
    isManual: true,
    isCustom: false,
  };
}

/** Computes the complete canvas update patch when the user picks a consumable from the `"耗材"` selector. */
export function buildCanvasPatchForMediaOption(params: {
  readonly doc: M.UnifiedDocument;
  readonly option: UnifiedMediaOption;
  readonly capabilities: PrintCapabilities | null;
  readonly loadedProfile: PrintModeProfile | null;
  readonly colorMode: M.UnifiedColorMode;
  readonly vc500wResolution?: M.Vc500wDeviceResolution | null;
  readonly tracker?: PaperLengthTracker | null;
  readonly restoreTemplateZeroCross?: boolean;
}): UnifiedCanvasUpdatePatch {
  const {
    doc,
    option,
    capabilities,
    loadedProfile,
    colorMode,
    vc500wResolution,
    tracker,
    restoreTemplateZeroCross = false,
  } = params;

  if (option.isCustom) {
    return {
      media_selection: {
        mode: "manual",
        label: option.label,
        custom: true,
        ...(option.adapter ? { adapter: option.adapter } : {}),
        ...(option.mediaCode ? { media_code: option.mediaCode } : {}),
      },
    };
  }

  const selection: M.UnifiedMediaSelection = option.isLoaded
    ? { mode: "follow_loaded" }
    : {
        mode: "manual",
        adapter: option.adapter,
        media_id: option.id,
        label: option.label,
        kind: option.kind,
        width_mm: option.widthMm,
        length_mm: option.lengthMm,
        media_type: option.mediaType,
        media_code: option.mediaCode,
        custom: false,
      };

  const built = buildProfileForMediaOption({
    option,
    capabilities,
    baseProfile: loadedProfile,
    doc,
  });
  const useLoadedBase =
    option.isLoaded &&
    loadedProfile !== null &&
    loadedOptionMatchesBaseProfile(option, loadedProfile);
  const targetProfile = useLoadedBase ? loadedProfile : built.profile;
  const targetCaps = useLoadedBase && capabilities ? capabilities : built.capabilities;

  const isVc = option.adapter === "brother_vc500w";
  const isBicolor =
    colorMode === "bicolor_black_red" &&
    (option.adapter === "brother_ql" || option.adapter === "brother_ql2") &&
    option.kind === "tape" &&
    closeMediaMm(option.widthMm, M.QL_BICOLOR_WIDTH_MM);
  const syncMode: UnifiedPaperSyncMode = isVc
    ? "full_color"
    : isBicolor
      ? "bicolor_black_red"
      : "monochrome_native";

  const isBlank =
    doc.objects.length === 0 && doc.groups.length === 0 && doc.table_groups.length === 0;
  const syncRes = computeUnifiedDevicePaperSync({
    doc,
    syncMode,
    capabilities: targetCaps,
    profile: targetProfile,
    mediaWidthMm: option.widthMm,
    vc500wResolution: isVc ? vc500wResolution : null,
    pristine: isBlank,
    tracker: tracker ?? null,
  });

  if (syncRes) {
    let patch: UnifiedCanvasUpdatePatch = { ...syncRes.patch, media_selection: selection };
    if (doc.canvas.margin_preset === "none") {
      const noMargin = resolveNoMarginFloorPatchForDocument({
        doc,
        patch,
        colorMode,
        capabilities: targetCaps,
        profile: targetProfile,
      });
      return { ...patch, ...noMargin };
    }
    if (!isBlank && targetProfile && !targetProfile.upright_bitmap) {
      if (syncMode === "monochrome_native") {
        const nextSpec = deviceMarginSpec(targetCaps, targetProfile);
        const nextW = patch.width_mm ?? doc.canvas.width_mm;
        const nextH = patch.height_mm ?? doc.canvas.height_mm;
        const m = patch.margins_mm ?? doc.canvas.margins_mm;
        if (
          !nextSpec.fixedLength &&
          ((m.left ?? 0) + (m.right ?? 0) >= nextW - 1 ||
            (m.top ?? 0) + (m.bottom ?? 0) >= nextH - 1)
        ) {
          const defaults = defaultMarginsForDevice(
            targetCaps,
            targetProfile,
            patch.orientation ?? doc.canvas.orientation,
          );
          patch = {
            ...patch,
            margins_mm: defaults,
            margin_uniform: areAllMarginsEqual(defaults),
            margin_preset: M.inferMarginPreset(defaults),
          };
        }
      }
      patch = restoreZeroCrossMarginsOnWidthChange({
        doc,
        patch,
        capabilities: targetCaps,
        profile: targetProfile,
        colorMode,
        restoreTemplateZeroCross,
      });
    }
    return patch;
  }

  const portrait = doc.canvas.orientation === "portrait";
  const crossMm = option.widthMm ?? (portrait ? doc.canvas.width_mm : doc.canvas.height_mm);
  const feedMm = option.lengthMm ?? DEFAULT_CONTINUOUS_FEED_MM;
  const width_mm = portrait ? crossMm : feedMm;
  const height_mm = portrait ? feedMm : crossMm;
  const bleed_mm =
    colorMode === "full_color" && crossMm < FULL_COLOR_NO_BLEED_MIN_MM
      ? FULL_COLOR_DEFAULT_BLEED_MM
      : 0;
  const keepNone = doc.canvas.margin_preset === "none";
  return {
    width_mm,
    height_mm,
    bleed_mm,
    margins_mm: keepNone ? { top: 0, right: 0, bottom: 0, left: 0 } : { ...DEFAULT_MARGINS },
    margin_uniform: true,
    margin_preset: keepNone ? "none" : "small",
    media_selection: selection,
  };
}
