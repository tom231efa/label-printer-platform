/**
 * Single source of truth for the physical printable rectangle and inside-margin safe area
 * on the unified editor canvas across all printer families, color modes, and orientations.
 *
 * Every boundary consumer (dashed guides, snapping, alignment, auto-fit text, page frames,
 * margin-overflow detection, page inspector margin bounds/actual readout, and export cropping)
 * reads from this module so dots inside the dashed guide are guaranteed to print and dots
 * outside the physical printable rectangle always report overflow.
 *
 * Effective boundary on each side: `max(physicalUnprintableInsetMm, userMarginMm)`.
 */
import * as M from "../model/index.ts";
import { MIN_CONTENT_MM } from "../shared-mono/editor-margins.ts";
import {
  DEFAULT_MARGINS,
  formatLength,
  formatLengthWithUnit,
  type LengthUnit,
  MM_PER_INCH,
  splitMargins,
} from "../shared-mono/editor-page.ts";
import type {
  MarginAxisLimits,
  MonoDocument,
  PrintCapabilities,
  PrintModeProfile,
} from "../shared-mono/index.ts";

const MARGIN_EPS_MM = 0.001;
const WIDTH_MATCH_EPS_MM = 0.01;
const MAX_MARGIN_MM = 500;
const EPS = 1e-4;

const roundMm = (mm: number): number => Math.round(mm * 1000) / 1000;
const ceil2 = (mm: number): number =>
  Number.isFinite(mm) && mm > 0 ? Math.ceil(mm * 100 - 1e-9) / 100 : 0;

export interface UnifiedEdgeInsetsMm {
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly left: number;
}

export interface UnifiedPhysicalPrintableAreaMm {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  /** Physical unprintable inset on each edge of the canvas (mm). */
  readonly physicalInsetMm: UnifiedEdgeInsetsMm;
  /** True when the printable cross-axis is narrower than the nominal canvas cross-axis (e.g. QL/QL2 62 mm bicolor). */
  readonly cropsCrossAxis: boolean;
  /** True when native export crops device feed margins from both feed ends (PT/QL/QL2/TD-RJ mono). */
  readonly cropsFeedAxis: boolean;
  readonly headDpi: number;
  readonly feedDpi: number;
  /** Printable cross-axis pins when applicable (e.g. 696 for QL-8xx, 697 for QL2 720-pin). */
  readonly printablePins: number | null;
}

export interface UnifiedSafeAreaBoxMm {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly guide: UnifiedEdgeInsetsMm;
  /** Regular margin + hardware-inset guide BEFORE special-media strip trimming (laminate / no_print). */
  readonly marginGuide: UnifiedEdgeInsetsMm;
  readonly physical: UnifiedPhysicalPrintableAreaMm;
  readonly hasVisibleMargins: boolean;
}

export interface UnifiedPrintableAreaOptions {
  readonly printablePins?: number;
  readonly settingsMarginMm?: number | null;
  /** Optional explicit label shape override (falls back to profile/document shape). */
  readonly labelShape?: M.LabelShape | null;
  readonly uprightBitmap?: boolean;
}

export interface UnifiedEditingMediaContext {
  readonly capabilities: PrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
}

/** Projects a v3 `UnifiedDocument` into the `MonoDocument` canvas fields used by `editor-page`. */
export function projectUnifiedCanvasToMonoDoc(
  doc: M.UnifiedDocument,
  options?: { readonly includeExplicitMargins?: boolean; readonly mediaWidthMm?: number | null },
): MonoDocument {
  const monoDoc: MonoDocument = {
    schema_version: 1,
    width_mm: doc.canvas.width_mm,
    height_mm: doc.canvas.height_mm,
    dpi: doc.canvas.dpi,
    type_id: doc.canvas.type_id,
    orientation: doc.canvas.orientation,
    length_mode: doc.canvas.length_mode,
    margin_uniform: doc.canvas.margin_uniform,
    mirror_output: doc.mirror_output,
    media_width_mm: options?.mediaWidthMm ?? null,
    objects: doc.objects.map((o) => ({
      id: o.id,
      type: o.type === "shape" ? o.shape_kind : o.type === "sticker" ? "image" : o.type,
      x_mm: o.x_mm,
      y_mm: o.y_mm,
      width_mm: o.width_mm,
      height_mm: o.height_mm,
      rotation: o.rotation_deg,
      hidden: !o.visible,
    })),
  };
  if (options?.includeExplicitMargins !== false) {
    monoDoc.margins_mm = { ...doc.canvas.margins_mm };
  }
  return monoDoc;
}

/**
 * Returns true when monochrome-native printable-area and device-margin rules apply.
 * Notably stays true when a bicolor-capable QL printer manually edits a non-62 mm
 * monochrome roll or die-cut, while keeping full-color VC-500W and 62 mm bicolor rolls
 * on their dedicated color/bicolor paths.
 */
export function isMonoNativeEditingActive(params: {
  readonly colorMode: M.UnifiedColorMode;
  readonly capabilities: PrintCapabilities | null | undefined;
  readonly profile: PrintModeProfile | null | undefined;
}): boolean {
  const { colorMode, capabilities, profile } = params;
  if (!capabilities?.native || !profile) return false;
  if (colorMode === "full_color" || capabilities.adapter === "brother_vc500w") return false;
  if (colorMode === "monochrome") return true;
  if (colorMode === "bicolor_black_red") {
    const isQlAdapter =
      capabilities.adapter === "brother_ql" || capabilities.adapter === "brother_ql2";
    const isContinuous =
      !profile.upright_bitmap && profile.min_length_dots !== profile.max_length_dots;
    if (
      isQlAdapter &&
      isContinuous &&
      typeof profile.tape_width_mm === "number" &&
      Math.abs(profile.tape_width_mm - M.QL_BICOLOR_WIDTH_MM) <= 0.15
    ) {
      return false;
    }
    return true;
  }
  return false;
}

/** Resolves effective cross-axis printable pins for QL / QL2 62 mm black/red rolls (696 vs 697). */
export function resolveQlBicolorPrintablePins(
  profile?: PrintModeProfile | null,
  explicitPins?: number,
): number {
  if (typeof explicitPins === "number" && Number.isFinite(explicitPins) && explicitPins > 0) {
    return Math.round(explicitPins);
  }
  const fromProfile = profile?.printable_height_points;
  if (typeof fromProfile === "number" && Number.isFinite(fromProfile) && fromProfile > 0) {
    return Math.round(fromProfile);
  }
  return M.QL_BICOLOR_PRINTABLE_PINS;
}

/**
 * True when the canvas uses Brother QL / QL2 62 mm nominal cross-width in `bicolor_black_red`
 * mode, where export centers the nominal 62 mm canvas into `printablePins` (696 or 697 px).
 */
export function isQlBicolor62Canvas(
  doc: M.UnifiedDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
): boolean {
  if (doc.color_mode !== "bicolor_black_red") return false;
  if (isMonoNativeEditingActive({ colorMode: doc.color_mode, capabilities, profile })) {
    return false;
  }
  const rollWidthMm =
    doc.canvas.orientation === "portrait" ? doc.canvas.width_mm : doc.canvas.height_mm;
  return Math.abs(rollWidthMm - M.QL_BICOLOR_WIDTH_MM) <= WIDTH_MATCH_EPS_MM;
}

/** Exact physical cross-axis unprintable inset (mm per side) on a 62 mm QL / QL2 bicolor canvas. */
export function computeQlBicolorPhysicalCrossInsetMm(
  profile?: PrintModeProfile | null,
  explicitPins?: number,
  nominalWidthMm = M.QL_BICOLOR_WIDTH_MM,
): number {
  const dpi =
    profile && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
      ? profile.head_dpi
      : M.QL_BICOLOR_DPI;
  const pins = resolveQlBicolorPrintablePins(profile, explicitPins);
  const printableMm = (pins * MM_PER_INCH) / dpi;
  return Math.max(0, (nominalWidthMm - printableMm) / 2);
}

/** Default pristine cross-axis margin (mm) for QL / QL2 62 mm bicolor (`>= physical floor`). */
export function computeQlBicolorDefaultCrossMarginMm(profile?: PrintModeProfile | null): number {
  const crossFloor = ceil2(computeQlBicolorPhysicalCrossInsetMm(profile));
  return Math.max(DEFAULT_MARGINS.top, crossFloor);
}

/**
 * Computes the physical printable rectangle on the logical editor canvas from device & consumable
 * specs alone (before applying user margins).
 *
 * - Monochrome native (Brother PT/QL/QL2/TD-RJ): cross height is already `printable_height_points`
 *   (0 cross inset on canvas); feed ends are physically unprintable within `minDeviceMm` when the
 *   hardware supplies device feed margins.
 * - Brother QL/QL2 62 mm bicolor (loaded, manual, or unbound): canvas cross is nominal 62 mm while
 *   the print head prints `printablePins` (696 for QL-8xx, 697 for QL2 720-pin), leaving a physical
 *   unprintable strip of `(62 - printablePins * 25.4 / dpi) / 2` mm on each cross side; feed axis
 *   is uncropped on canvas (`0 mm`, printer feeds `ESC i d` outside the raster).
 * - Epson LabelWorks, Brother FBPL, Brother VC-500W (full_color): entire canvas is physically
 *   printable (`0 mm` inset on all 4 sides).
 */
export function resolveUnifiedPhysicalPrintableAreaMm(
  doc: M.UnifiedDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  options?: UnifiedPrintableAreaOptions,
): UnifiedPhysicalPrintableAreaMm {
  const portrait = doc.canvas.orientation === "portrait";

  if (isMonoNativeEditingActive({ colorMode: doc.color_mode, capabilities, profile })) {
    const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
    const split = splitMargins(monoDoc, capabilities ?? null, profile ?? null, {
      settingsMarginMm: options?.settingsMarginMm ?? null,
    });
    const feedInset = split.spec.hasDeviceMargin ? Math.max(0, split.spec.minDeviceMm) : 0;
    const physicalInsetMm: UnifiedEdgeInsetsMm = portrait
      ? { top: feedInset, bottom: feedInset, left: 0, right: 0 }
      : { top: 0, bottom: 0, left: feedInset, right: feedInset };
    const x_mm = Math.max(0, Math.min(doc.canvas.width_mm, physicalInsetMm.left));
    const y_mm = Math.max(0, Math.min(doc.canvas.height_mm, physicalInsetMm.top));
    const width_mm = Math.max(
      0,
      doc.canvas.width_mm - physicalInsetMm.left - physicalInsetMm.right,
    );
    const height_mm = Math.max(
      0,
      doc.canvas.height_mm - physicalInsetMm.top - physicalInsetMm.bottom,
    );
    const headDpi = split.spec.headDpi ?? doc.canvas.dpi ?? 300;
    const feedDpi = split.spec.feedDpi ?? headDpi;
    return {
      x_mm,
      y_mm,
      width_mm,
      height_mm,
      physicalInsetMm,
      cropsCrossAxis: false,
      cropsFeedAxis: feedInset > 1e-6,
      headDpi,
      feedDpi,
      printablePins:
        profile && Number.isFinite(profile.printable_height_points)
          ? Math.round(profile.printable_height_points)
          : null,
    };
  }

  if (isQlBicolor62Canvas(doc, capabilities, profile)) {
    const headDpi =
      profile && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
        ? profile.head_dpi
        : M.QL_BICOLOR_DPI;
    const printablePins = resolveQlBicolorPrintablePins(profile, options?.printablePins);
    const rollWidthMm = portrait ? doc.canvas.width_mm : doc.canvas.height_mm;
    const crossInset = computeQlBicolorPhysicalCrossInsetMm(profile, printablePins, rollWidthMm);
    const physicalInsetMm: UnifiedEdgeInsetsMm = portrait
      ? { top: 0, bottom: 0, left: crossInset, right: crossInset }
      : { top: crossInset, bottom: crossInset, left: 0, right: 0 };
    const x_mm = Math.max(0, Math.min(doc.canvas.width_mm, physicalInsetMm.left));
    const y_mm = Math.max(0, Math.min(doc.canvas.height_mm, physicalInsetMm.top));
    const width_mm = Math.max(
      0,
      doc.canvas.width_mm - physicalInsetMm.left - physicalInsetMm.right,
    );
    const height_mm = Math.max(
      0,
      doc.canvas.height_mm - physicalInsetMm.top - physicalInsetMm.bottom,
    );
    return {
      x_mm,
      y_mm,
      width_mm,
      height_mm,
      physicalInsetMm,
      cropsCrossAxis: crossInset > 1e-6,
      cropsFeedAxis: false,
      headDpi,
      feedDpi: headDpi,
      printablePins,
    };
  }

  const fallbackDpi =
    profile && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
      ? profile.head_dpi
      : doc.canvas.dpi || 300;
  return {
    x_mm: 0,
    y_mm: 0,
    width_mm: Math.max(0, doc.canvas.width_mm),
    height_mm: Math.max(0, doc.canvas.height_mm),
    physicalInsetMm: { top: 0, right: 0, bottom: 0, left: 0 },
    cropsCrossAxis: false,
    cropsFeedAxis: false,
    headDpi: fallbackDpi,
    feedDpi: fallbackDpi,
    printablePins:
      profile && Number.isFinite(profile.printable_height_points)
        ? Math.round(profile.printable_height_points)
        : null,
  };
}

/**
 * Single source of truth for the effective printable safe-area box on the canvas (in mm).
 * On every side: `effectiveMargin = max(physicalUnprintableInset, userMargin)`, additionally
 * trimming edge-aligned full-span unprintable strips (in-printable transparent `laminate_zone`,
 * edge-aligned `mask` keepout zones, and `no_print` guide regions) so auto-fit, page frames,
 * alignment, and safe-area guides stay strictly inside the true printable white zone.
 */
export function resolveUnifiedSafeAreaBoxMm(
  doc: M.UnifiedDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  options?: UnifiedPrintableAreaOptions,
): UnifiedSafeAreaBoxMm {
  const physical = resolveUnifiedPhysicalPrintableAreaMm(doc, capabilities, profile, options);
  const m = doc.canvas.margins_mm;
  const p = physical.physicalInsetMm;
  const marginGuide: UnifiedEdgeInsetsMm = {
    top: Math.max(p.top, Math.max(0, m.top)),
    right: Math.max(p.right, Math.max(0, m.right)),
    bottom: Math.max(p.bottom, Math.max(0, m.bottom)),
    left: Math.max(p.left, Math.max(0, m.left)),
  };
  let x0 = Math.max(0, Math.min(doc.canvas.width_mm, marginGuide.left));
  let y0 = Math.max(0, Math.min(doc.canvas.height_mm, marginGuide.top));
  let x1 = Math.max(x0, doc.canvas.width_mm - marginGuide.right);
  let y1 = Math.max(y0, doc.canvas.height_mm - marginGuide.bottom);

  const effectiveShape =
    options?.labelShape !== undefined
      ? M.parseLabelShape(options.labelShape)
      : M.resolveEffectiveLabelShape({
          profile: (profile ?? null) as unknown as M.LabelShapeProfileLike | null,
          adapter: capabilities?.adapter,
          documentShape: doc.canvas.label_shape,
        }).shape;
  const shapeGeom =
    effectiveShape && x1 > x0 && y1 > y0
      ? M.resolveLabelShapeCanvasGeometry(effectiveShape, {
          widthMm: doc.canvas.width_mm,
          heightMm: doc.canvas.height_mm,
          orientation: doc.canvas.orientation,
          uprightBitmap: options?.uprightBitmap ?? Boolean(profile?.upright_bitmap),
          mirrorOutput: false,
        })
      : null;

  if (shapeGeom && x1 > x0 && y1 > y0) {
    if (shapeGeom.laminateZone && !shapeGeom.laminateZone.outsidePrintable) {
      [x0, y0, x1, y1] = M.trimEdgeAlignedRect(x0, y0, x1, y1, shapeGeom.laminateZone.rect);
    }
    for (const zone of shapeGeom.keepoutZones) {
      if (zone.enforcement === "mask" && zone.geometry.kind === "rect") {
        [x0, y0, x1, y1] = M.trimEdgeAlignedRect(x0, y0, x1, y1, zone.geometry);
      }
    }
  }

  if (doc.guide_regions.length > 0 && x1 > x0 && y1 > y0) {
    for (const region of doc.guide_regions) {
      if (![region.x_mm, region.y_mm, region.width_mm, region.height_mm].every(Number.isFinite)) {
        continue;
      }
      const isLaminateRegion =
        region.name === "透明覆膜区" || Boolean(region.name?.includes("透明覆膜"));
      const isNonPrintRegion =
        region.no_print === true ||
        region.name === "非打印绕线尾" ||
        (isLaminateRegion && !shapeGeom?.laminateZone);
      if (!isNonPrintRegion) continue;
      [x0, y0, x1, y1] = M.trimEdgeAlignedRect(x0, y0, x1, y1, {
        xMm: region.x_mm,
        yMm: region.y_mm,
        widthMm: region.width_mm,
        heightMm: region.height_mm,
      });
    }
  }

  const guide: UnifiedEdgeInsetsMm = {
    top: Math.max(marginGuide.top, y0),
    right: Math.max(marginGuide.right, Math.max(0, doc.canvas.width_mm - x1)),
    bottom: Math.max(marginGuide.bottom, Math.max(0, doc.canvas.height_mm - y1)),
    left: Math.max(marginGuide.left, x0),
  };
  const x_mm = Math.max(0, Math.min(doc.canvas.width_mm, guide.left));
  const y_mm = Math.max(0, Math.min(doc.canvas.height_mm, guide.top));
  const width_mm = Math.max(0, doc.canvas.width_mm - guide.left - guide.right);
  const height_mm = Math.max(0, doc.canvas.height_mm - guide.top - guide.bottom);
  return {
    x_mm,
    y_mm,
    width_mm,
    height_mm,
    guide,
    marginGuide,
    physical,
    hasVisibleMargins:
      guide.top > MARGIN_EPS_MM ||
      guide.right > MARGIN_EPS_MM ||
      guide.bottom > MARGIN_EPS_MM ||
      guide.left > MARGIN_EPS_MM,
  };
}

/**
 * Returns `doc` (or a shallow copy with `canvas.margins_mm` replaced by `safeArea.guide`)
 * when physical printable insets tighten any side beyond user `margins_mm`.
 */
export function withUnifiedSafeAreaCanvas(
  doc: M.UnifiedDocument,
  capabilities?: PrintCapabilities | null,
  profile?: PrintModeProfile | null,
  options?: UnifiedPrintableAreaOptions,
): { readonly doc: M.UnifiedDocument; readonly safeArea: UnifiedSafeAreaBoxMm } {
  const safeArea = resolveUnifiedSafeAreaBoxMm(doc, capabilities, profile, options);
  const raw = doc.canvas.margins_mm;
  const differs =
    Math.abs(safeArea.guide.top - raw.top) > EPS ||
    Math.abs(safeArea.guide.right - raw.right) > EPS ||
    Math.abs(safeArea.guide.bottom - raw.bottom) > EPS ||
    Math.abs(safeArea.guide.left - raw.left) > EPS;
  if (!differs) return { doc, safeArea };
  return {
    safeArea,
    doc: {
      ...doc,
      canvas: {
        ...doc.canvas,
        margins_mm: { ...safeArea.guide },
      },
    },
  };
}

/**
 * Computes inspector `MarginAxisLimits` and `"实际 ..."` readout for non-monochrome consumables
 * that carry physical unprintable insets on the canvas (Brother QL / QL2 62 mm bicolor).
 */
export function computePhysicalMarginLimitsAndSummary(params: {
  readonly doc: M.UnifiedDocument;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly safeArea?: UnifiedSafeAreaBoxMm;
  readonly unit?: LengthUnit;
}): {
  readonly marginLimits: MarginAxisLimits | null;
  readonly actualMarginSummary: string;
} {
  const { doc, capabilities = null, profile = null, unit = "mm" } = params;
  const safeArea = params.safeArea ?? resolveUnifiedSafeAreaBoxMm(doc, capabilities, profile);
  if (!safeArea.physical.cropsCrossAxis && !safeArea.physical.cropsFeedAxis) {
    return { marginLimits: null, actualMarginSummary: "" };
  }

  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const baseSplit = splitMargins(monoDoc, capabilities, profile);
  const portrait = doc.canvas.orientation === "portrait";
  const autoLen = doc.canvas.length_mode === "auto" && !baseSplit.spec.fixedLength;
  const p = safeArea.physical.physicalInsetMm;

  const vFloor = Math.max(p.top, p.bottom);
  const hFloor = Math.max(p.left, p.right);
  const vIsFeed = portrait;
  const hIsFeed = !portrait;

  const axisCap = (axisLen: number, hardwareFloor: number, isAutoFeed: boolean): number => {
    const effectiveLen =
      isAutoFeed && doc.objects.some((o) => M.isEffectivelyVisible(doc, o))
        ? Math.max(axisLen, M.QL_BICOLOR_MAX_LENGTH_MM)
        : axisLen;
    const minClear = Math.min(
      MIN_CONTENT_MM,
      Math.max(0.1, effectiveLen - 2 * ceil2(hardwareFloor)),
    );
    return roundMm(Math.min(MAX_MARGIN_MM, Math.max(0, (effectiveLen - minClear) / 2)));
  };

  const vMax = axisCap(doc.canvas.height_mm, vFloor, vIsFeed && autoLen);
  const hMax = axisCap(doc.canvas.width_mm, hFloor, hIsFeed && autoLen);
  const lockedFloor = Math.max(vFloor, hFloor);
  const lockedMax = Math.min(vMax, hMax);
  const canLock = lockedFloor <= lockedMax + EPS;

  const marginLimits: MarginAxisLimits = {
    split: baseSplit,
    spec: baseSplit.spec,
    vertical: {
      isFeed: vIsFeed,
      floor: vFloor,
      minInput: ceil2(vFloor),
      max: vMax,
      fixed: false,
    },
    horizontal: {
      isFeed: hIsFeed,
      floor: hFloor,
      minInput: ceil2(hFloor),
      max: hMax,
      fixed: false,
    },
    locked: {
      floor: lockedFloor,
      minInput: ceil2(lockedFloor),
      max: lockedMax,
      canLock,
      fixed: false,
    },
  };

  const fmtPair = (a: number, b: number): string =>
    Math.abs(a - b) < 5e-3
      ? formatLength(a, unit)
      : `${formatLength(a, unit)}/${formatLength(b, unit)}`;
  const g = safeArea.marginGuide;
  const vText = fmtPair(g.top, g.bottom);
  const hText = fmtPair(g.left, g.right);
  const actualMarginSummary =
    vText === hText
      ? `实际 ${formatLengthWithUnit(g.top, unit)}`
      : `实际 上下 ${vText} / 左右 ${hText} ${unit === "in" ? "in" : "mm"}`;

  return { marginLimits, actualMarginSummary };
}

/**
 * Resolves the hardware-clamped "无边距" (`margin_preset: "none"`) margins for a target
 * canvas + device consumable, using the unified physical printable area so switching
 * consumables preserves the user's no-margin intent at the new consumable's hardware floor.
 */
export function resolveNoMarginFloorPatchForDocument(params: {
  readonly doc: M.UnifiedDocument;
  readonly patch?: {
    readonly width_mm?: number;
    readonly height_mm?: number;
    readonly orientation?: M.UnifiedOrientation;
  } | null;
  readonly colorMode?: M.UnifiedColorMode;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly printablePins?: number;
}): {
  readonly margins_mm: M.CanvasMarginsMm;
  readonly margin_preset: "none";
  readonly margin_uniform: boolean;
} {
  const { doc, patch, colorMode, capabilities = null, profile = null, printablePins } = params;
  const targetDoc: M.UnifiedDocument = {
    ...doc,
    color_mode: colorMode ?? doc.color_mode,
    canvas: {
      ...doc.canvas,
      ...(patch?.width_mm !== undefined ? { width_mm: patch.width_mm } : {}),
      ...(patch?.height_mm !== undefined ? { height_mm: patch.height_mm } : {}),
      ...(patch?.orientation !== undefined ? { orientation: patch.orientation } : {}),
      margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
    },
  };
  const physical = resolveUnifiedPhysicalPrintableAreaMm(targetDoc, capabilities, profile, {
    printablePins,
  });
  const p = physical.physicalInsetMm;
  const clampAxis = (rawFloor: number, span: number): number => {
    const maxAllowed = Math.max(0, Math.floor(((span - 0.5) / 2) * 100 + 1e-9) / 100);
    return Math.min(maxAllowed, ceil2(rawFloor));
  };
  const vVal = clampAxis(Math.max(p.top, p.bottom), targetDoc.canvas.height_mm);
  const hVal = clampAxis(Math.max(p.left, p.right), targetDoc.canvas.width_mm);
  const next: M.CanvasMarginsMm = { top: vVal, right: hVal, bottom: vVal, left: hVal };
  const uniform = Math.abs(vVal - hVal) < EPS;
  return {
    margins_mm: next,
    margin_preset: "none",
    margin_uniform: uniform,
  };
}
