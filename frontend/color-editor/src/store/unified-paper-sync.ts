/**
 * Unified editor device/supply -> canvas synchronization engine.
 *
 * Monochrome native devices (`brother_raster`, `brother_ql`, `brother_ql2`,
 * `brother_tdrj`, `brother_fbpl`, `epson_labelworks`) delegate directly to
 * `shared-mono/editor-page.ts` (`applyDevicePaper`, `defaultMarginsForDevice`,
 * `splitMargins`, `setCrossHeightMm`, `setFeedLengthMm`, `updateMarginsFromDeviceFeed`)
 * and `shared-mono/editor-margins.ts` (`areAllMarginsEqual`), guaranteeing exact
 * parity with the legacy monochrome editor.
 *
 * Color devices (`brother_vc500w` full-color and 62 mm `bicolor_black_red`)
 * preserve the existing color-editor geometry rules.
 */
import * as M from "../model/index.ts";
import { areAllMarginsEqual } from "../shared-mono/editor-margins.ts";
import {
  applyDevicePaper,
  DEFAULT_MARGINS,
  defaultMarginsForDevice,
  documentLengthMode,
  documentOrientation,
  feedLengthMm,
  MM_PER_INCH,
  setCrossHeightMm,
  setFeedLengthMm,
  splitMargins,
  updateMarginsFromDeviceFeed,
} from "../shared-mono/editor-page.ts";
import type {
  MarginAxisLimits,
  MonoMargins,
  PrintCapabilities,
  PrintModeProfile,
} from "../shared-mono/index.ts";
import type { UnifiedCanvasUpdatePatch } from "./unified-document-slice.ts";
import {
  computeQlBicolorDefaultCrossMarginMm,
  computeQlBicolorPhysicalCrossInsetMm,
  projectUnifiedCanvasToMonoDoc,
} from "./unified-media-printable.ts";
import {
  type RecenterCrossAxisOptions,
  recenterDocumentCrossAxisInDraft,
} from "./unified-media-recenter.ts";

export { projectUnifiedCanvasToMonoDoc };

const EPS = 1e-4;
const DEFAULT_CONTINUOUS_LENGTH_MM = 60;
const BICOLOR_DEFAULT_LENGTH_MM = 100;

const VC500W_DEFAULT_LENGTH_BY_WIDTH: Readonly<Record<M.Vc500wRollWidthMm, number>> = {
  9: 50,
  12: 50,
  19: 60,
  25: 70,
  50: 85,
};

export type UnifiedPaperSyncMode = "monochrome_native" | "bicolor_black_red" | "full_color";

/**
 * Tracks whether a pristine blank document took its feed length from a fixed-length,
 * upright, or color-default device so switching back to a continuous monochrome tape
 * restores the continuous feed length (default 60 mm), matching `web/printer-linkage.js`.
 */
export interface PaperLengthTracker {
  fromFixed: boolean;
  savedFeedMm: number | null;
  savedLengthMode: M.UnifiedLengthMode | null;
  savedOrientation: M.UnifiedOrientation | null;
}

export function createPaperLengthTracker(): PaperLengthTracker {
  return {
    fromFixed: false,
    savedFeedMm: null,
    savedLengthMode: null,
    savedOrientation: null,
  };
}

export function resetPaperLengthTracker(tracker: PaperLengthTracker): void {
  tracker.fromFixed = false;
  tracker.savedFeedMm = null;
  tracker.savedLengthMode = null;
  tracker.savedOrientation = null;
}

export interface UnifiedDevicePaperSyncInput {
  readonly doc: M.UnifiedDocument;
  readonly syncMode: UnifiedPaperSyncMode;
  readonly capabilities: PrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly mediaWidthMm?: number | null;
  readonly vc500wResolution?: M.Vc500wDeviceResolution | null;
  readonly pristine?: boolean;
  readonly tracker?: PaperLengthTracker | null;
}

export interface UnifiedDevicePaperSyncResult {
  readonly patch: UnifiedCanvasUpdatePatch;
  readonly mediaWidthMm: number | null;
  readonly changed: boolean;
}

function clampMarginsInsideCanvas(
  margins: M.CanvasMarginsMm,
  widthMm: number,
  heightMm: number,
): M.CanvasMarginsMm {
  const out: M.CanvasMarginsMm = { ...margins };
  const maxW = Math.max(0, widthMm - 0.1);
  if (out.left + out.right > maxW) {
    const r = out.left + out.right > 0 ? maxW / (out.left + out.right) : 0;
    out.left = Math.floor(out.left * r * 1000) / 1000;
    out.right = Math.floor(out.right * r * 1000) / 1000;
  }
  const maxH = Math.max(0, heightMm - 0.1);
  if (out.top + out.bottom > maxH) {
    const r = out.top + out.bottom > 0 ? maxH / (out.top + out.bottom) : 0;
    out.top = Math.floor(out.top * r * 1000) / 1000;
    out.bottom = Math.floor(out.bottom * r * 1000) / 1000;
  }
  return out;
}

function nearestVc500wRollSpec(widthMm: number | null | undefined): M.Vc500wRollSpec {
  const fallback = M.VC500W_ROLL_SPECS[M.VC500W_ROLL_SPECS.length - 1] as M.Vc500wRollSpec;
  if (typeof widthMm !== "number" || !Number.isFinite(widthMm) || widthMm <= 0) {
    return fallback;
  }
  let best = M.VC500W_ROLL_SPECS[0] as M.Vc500wRollSpec;
  let bestDiff = Math.abs(best.nominalWidthMm - widthMm);
  for (const spec of M.VC500W_ROLL_SPECS) {
    const diff = Math.abs(spec.nominalWidthMm - widthMm);
    if (diff < bestDiff) {
      best = spec;
      bestDiff = diff;
    }
  }
  return best;
}

function vc500wBleedMm(spec: M.Vc500wRollSpec): number {
  if (spec.overprintMarginPerSideInches <= 0) return 0;
  return Number((spec.overprintMarginPerSideInches * M.MM_PER_INCH).toFixed(3));
}

function marginsFromMono(margins: MonoMargins | undefined): M.CanvasMarginsMm {
  if (!margins) return { ...DEFAULT_MARGINS };
  return {
    top: margins.top,
    right: margins.right,
    bottom: margins.bottom,
    left: margins.left,
  };
}

function numbersClose(a: number | undefined, b: number | undefined): boolean {
  if (a === b) return true;
  if (typeof a !== "number" || typeof b !== "number") return false;
  return Math.abs(a - b) <= EPS;
}

function resolveDeviceLabelShape(
  profile: PrintModeProfile | null,
  adapter?: string | null,
): M.LabelShape | undefined {
  return (
    M.resolveProfileLabelShape(profile as unknown as M.LabelShapeProfileLike | null, adapter) ??
    undefined
  );
}

function buildSyncedLabelShapePatch(
  profile: PrintModeProfile | null,
  adapter?: string | null,
): Pick<UnifiedCanvasUpdatePatch, "label_shape"> {
  const effectiveAdapter =
    (profile as { readonly adapter?: string | null } | null)?.adapter ?? adapter;
  const deviceShape = resolveDeviceLabelShape(profile, effectiveAdapter);
  if (deviceShape === undefined && M.isUserSuppliedRollAdapter(effectiveAdapter)) {
    return {};
  }
  return { label_shape: deviceShape };
}

function areLabelShapesEqual(a: M.LabelShape | undefined, b: M.LabelShape | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return JSON.stringify(a) === JSON.stringify(b);
}

function areMediaSelectionsEqual(
  a: M.UnifiedMediaSelection | undefined,
  b: M.UnifiedMediaSelection | undefined,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Returns true when applying `patch` (and optional `colorMode`) actually changes `doc`. */
export function hasCanvasSyncDiff(
  doc: M.UnifiedDocument,
  patch: UnifiedCanvasUpdatePatch,
  colorMode?: M.UnifiedColorMode,
): boolean {
  if (colorMode !== undefined && colorMode !== doc.color_mode) return true;
  const c = doc.canvas;
  if (patch.width_mm !== undefined && !numbersClose(c.width_mm, patch.width_mm)) return true;
  if (patch.height_mm !== undefined && !numbersClose(c.height_mm, patch.height_mm)) return true;
  if (patch.dpi !== undefined && !numbersClose(c.dpi, patch.dpi)) return true;
  if (patch.orientation !== undefined && c.orientation !== patch.orientation) return true;
  if (patch.length_mode !== undefined && c.length_mode !== patch.length_mode) return true;
  if (patch.bleed_mm !== undefined && !numbersClose(c.bleed_mm, patch.bleed_mm)) return true;
  if (patch.margin_uniform !== undefined && c.margin_uniform !== patch.margin_uniform) return true;
  if (patch.margin_preset !== undefined && c.margin_preset !== patch.margin_preset) return true;
  if ("label_shape" in patch && !areLabelShapesEqual(c.label_shape, patch.label_shape)) return true;
  if (
    "media_selection" in patch &&
    !areMediaSelectionsEqual(c.media_selection, patch.media_selection)
  ) {
    return true;
  }
  if (patch.margins_mm) {
    const m = c.margins_mm;
    const pm = patch.margins_mm;
    if (pm.top !== undefined && !numbersClose(m.top, pm.top)) return true;
    if (pm.right !== undefined && !numbersClose(m.right, pm.right)) return true;
    if (pm.bottom !== undefined && !numbersClose(m.bottom, pm.bottom)) return true;
    if (pm.left !== undefined && !numbersClose(m.left, pm.left)) return true;
  }
  return false;
}

/** Writes a computed device paper sync patch onto an Immer `UnifiedDocument` draft. */
export function applyCanvasPaperSyncToDraft(
  draft: M.UnifiedDocument,
  patch: UnifiedCanvasUpdatePatch,
  colorMode?: M.UnifiedColorMode,
  options?: { readonly recenterCrossAxis?: boolean } & RecenterCrossAxisOptions,
): boolean {
  if (!hasCanvasSyncDiff(draft, patch, colorMode)) return false;
  const prevOrientation = draft.canvas.orientation;
  const prevCrossMm =
    prevOrientation === "portrait" ? draft.canvas.width_mm : draft.canvas.height_mm;
  if (colorMode !== undefined && colorMode !== draft.color_mode) {
    draft.color_mode = colorMode;
    if (colorMode === "monochrome") {
      draft.background = { kind: "color", color: M.MONO_WHITE };
      draft.page_frame = null;
      draft.canvas.bleed_mm = 0;
    } else if (colorMode === "bicolor_black_red") {
      draft.canvas.bleed_mm = 0;
    }
  }
  const {
    margins_mm: marginPatch,
    label_shape: nextLabelShape,
    media_selection: nextMediaSelection,
    ...rest
  } = patch;
  Object.assign(draft.canvas, rest);
  if ("label_shape" in patch) {
    const parsedShape = nextLabelShape !== undefined ? M.parseLabelShape(nextLabelShape) : null;
    if (parsedShape) {
      draft.canvas.label_shape = parsedShape;
    } else {
      delete draft.canvas.label_shape;
    }
  }
  if ("media_selection" in patch) {
    if (nextMediaSelection !== undefined) {
      draft.canvas.media_selection = { ...nextMediaSelection };
    } else {
      delete draft.canvas.media_selection;
    }
  }
  if (marginPatch) {
    Object.assign(draft.canvas.margins_mm, marginPatch);
    if (patch.margin_preset === undefined) {
      draft.canvas.margin_preset = M.inferMarginPreset(draft.canvas.margins_mm);
    }
    if (patch.margin_uniform === undefined) {
      draft.canvas.margin_uniform = areAllMarginsEqual(draft.canvas.margins_mm);
    }
  }
  if (options?.recenterCrossAxis) {
    recenterDocumentCrossAxisInDraft(draft, prevCrossMm, prevOrientation, options);
  }
  return true;
}

function isValidMonoProfile(profile: PrintModeProfile | null): profile is PrintModeProfile {
  if (!profile) return false;
  if (!Number.isFinite(profile.head_dpi) || profile.head_dpi <= 0) return false;
  if (profile.upright_bitmap) {
    return (
      typeof profile.label_width_mm === "number" &&
      profile.label_width_mm > 0 &&
      typeof profile.label_length_mm === "number" &&
      profile.label_length_mm > 0
    );
  }
  return typeof profile.printable_height_points === "number" && profile.printable_height_points > 0;
}

function computeMonoPristinePaperSync(
  doc: M.UnifiedDocument,
  capabilities: PrintCapabilities | null,
  profile: PrintModeProfile,
  mediaWidthMm: number | null,
  tracker: PaperLengthTracker | null,
): UnifiedDevicePaperSyncResult {
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, {
    includeExplicitMargins: false,
    mediaWidthMm,
  });
  const state = tracker ?? createPaperLengthTracker();

  if (profile.upright_bitmap) {
    if (!state.fromFixed) {
      state.savedFeedMm = feedLengthMm(monoDoc);
      state.savedLengthMode = documentLengthMode(monoDoc);
      state.savedOrientation = documentOrientation(monoDoc);
    }
    state.fromFixed = true;
    applyDevicePaper(monoDoc, capabilities, profile, null);
    const margins = clampMarginsInsideCanvas(
      marginsFromMono(monoDoc.margins_mm),
      monoDoc.width_mm,
      monoDoc.height_mm,
    );
    const patch: UnifiedCanvasUpdatePatch = {
      width_mm: monoDoc.width_mm,
      height_mm: monoDoc.height_mm,
      dpi: monoDoc.dpi,
      orientation: documentOrientation(monoDoc),
      length_mode: documentLengthMode(monoDoc),
      bleed_mm: 0,
      margins_mm: margins,
      margin_uniform: areAllMarginsEqual(margins),
      margin_preset: M.inferMarginPreset(margins),
      ...buildSyncedLabelShapePatch(profile, capabilities?.adapter),
    };
    return {
      patch,
      mediaWidthMm: null,
      changed: hasCanvasSyncDiff(doc, patch),
    };
  }

  const heightMm = (profile.printable_height_points * MM_PER_INCH) / profile.head_dpi;
  if (state.fromFixed && state.savedOrientation) {
    monoDoc.orientation = state.savedOrientation;
  }
  monoDoc.dpi = profile.head_dpi;
  setCrossHeightMm(monoDoc, heightMm);
  monoDoc.media_width_mm = mediaWidthMm;
  const orientation = documentOrientation(monoDoc);
  const rawDefaults = defaultMarginsForDevice(capabilities, profile, orientation);
  monoDoc.margins_mm = rawDefaults;
  monoDoc.margin_uniform = areAllMarginsEqual(rawDefaults);

  const split = splitMargins(monoDoc, capabilities, profile);
  const fixedFinalLengthMm = split.spec.fixedFinalLengthMm;
  if (split.spec.fixedLength && typeof fixedFinalLengthMm === "number" && fixedFinalLengthMm > 0) {
    if (!state.fromFixed) {
      state.savedFeedMm = feedLengthMm(monoDoc);
      state.savedLengthMode = documentLengthMode(monoDoc);
      state.savedOrientation = orientation;
    }
    state.fromFixed = true;
    monoDoc.length_mode = "fixed";
    setFeedLengthMm(monoDoc, fixedFinalLengthMm);
  } else if (state.fromFixed) {
    const targetFeed =
      typeof state.savedFeedMm === "number" &&
      Number.isFinite(state.savedFeedMm) &&
      state.savedFeedMm > 0
        ? state.savedFeedMm
        : DEFAULT_CONTINUOUS_LENGTH_MM;
    const minMm = Number.isFinite(split.spec.minFinalMm) ? split.spec.minFinalMm : 10;
    const maxMm = Number.isFinite(split.spec.maxFinalMm) ? split.spec.maxFinalMm : 1000;
    monoDoc.length_mode = state.savedLengthMode || "fixed";
    setFeedLengthMm(monoDoc, Math.min(maxMm, Math.max(minMm, targetFeed)));
    resetPaperLengthTracker(state);
  } else {
    // Clamp continuous feed length only when outside the active device's legal bounds.
    const currentFeed = feedLengthMm(monoDoc);
    const minMm = Number.isFinite(split.spec.minFinalMm) ? split.spec.minFinalMm : 0;
    const maxMm = Number.isFinite(split.spec.maxFinalMm) ? split.spec.maxFinalMm : Infinity;
    if (minMm > 0 && currentFeed < minMm) setFeedLengthMm(monoDoc, minMm);
    else if (Number.isFinite(maxMm) && currentFeed > maxMm) setFeedLengthMm(monoDoc, maxMm);
  }

  const margins = clampMarginsInsideCanvas(
    marginsFromMono(monoDoc.margins_mm),
    monoDoc.width_mm,
    monoDoc.height_mm,
  );
  const patch: UnifiedCanvasUpdatePatch = {
    width_mm: monoDoc.width_mm,
    height_mm: monoDoc.height_mm,
    dpi: monoDoc.dpi,
    orientation: documentOrientation(monoDoc),
    length_mode: documentLengthMode(monoDoc),
    bleed_mm: 0,
    margins_mm: margins,
    margin_uniform: areAllMarginsEqual(margins),
    margin_preset: M.inferMarginPreset(margins),
    ...buildSyncedLabelShapePatch(profile, capabilities?.adapter),
  };
  return {
    patch,
    mediaWidthMm: monoDoc.media_width_mm ?? null,
    changed: hasCanvasSyncDiff(doc, patch),
  };
}

function computeMonoActivePaperSync(
  doc: M.UnifiedDocument,
  capabilities: PrintCapabilities | null,
  profile: PrintModeProfile,
  mediaWidthMm: number | null,
): UnifiedDevicePaperSyncResult {
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, {
    includeExplicitMargins: true,
    mediaWidthMm,
  });
  applyDevicePaper(monoDoc, capabilities, profile, mediaWidthMm);
  const margins = clampMarginsInsideCanvas(
    marginsFromMono(monoDoc.margins_mm),
    monoDoc.width_mm,
    monoDoc.height_mm,
  );
  const patch: UnifiedCanvasUpdatePatch = {
    width_mm: monoDoc.width_mm,
    height_mm: monoDoc.height_mm,
    dpi: monoDoc.dpi,
    orientation: documentOrientation(monoDoc),
    length_mode: documentLengthMode(monoDoc),
    bleed_mm: 0,
    margins_mm: margins,
    margin_uniform:
      monoDoc.margin_uniform !== undefined
        ? Boolean(monoDoc.margin_uniform) && areAllMarginsEqual(margins)
        : areAllMarginsEqual(margins),
    margin_preset: M.inferMarginPreset(margins),
    ...buildSyncedLabelShapePatch(profile, capabilities?.adapter),
  };
  return {
    patch,
    mediaWidthMm: monoDoc.media_width_mm ?? null,
    changed: hasCanvasSyncDiff(doc, patch),
  };
}

function computeBicolorPaperSync(
  doc: M.UnifiedDocument,
  profile: PrintModeProfile | null,
  pristine: boolean,
  tracker: PaperLengthTracker | null,
): UnifiedDevicePaperSyncResult {
  const portrait = doc.canvas.orientation === "portrait";
  const dpi =
    profile && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
      ? profile.head_dpi
      : M.QL_BICOLOR_DPI;
  const crossMm = M.QL_BICOLOR_WIDTH_MM;
  const currentFeed = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;

  if (pristine && tracker && !tracker.fromFixed) {
    tracker.savedFeedMm = DEFAULT_CONTINUOUS_LENGTH_MM;
    tracker.savedLengthMode = doc.canvas.length_mode;
    tracker.savedOrientation = doc.canvas.orientation;
    tracker.fromFixed = true;
  }

  const targetFeed = pristine
    ? BICOLOR_DEFAULT_LENGTH_MM
    : Math.min(M.QL_BICOLOR_MAX_LENGTH_MM, Math.max(M.QL_BICOLOR_MIN_LENGTH_MM, currentFeed));
  const width_mm = portrait ? crossMm : targetFeed;
  const height_mm = portrait ? targetFeed : crossMm;
  const ceil2 = (v: number) => (Number.isFinite(v) && v > 0 ? Math.ceil(v * 100 - 1e-9) / 100 : 0);
  const crossFloor = ceil2(computeQlBicolorPhysicalCrossInsetMm(profile, undefined, crossMm));
  const defaultCross = computeQlBicolorDefaultCrossMarginMm(profile);
  const baseMargins: M.CanvasMarginsMm = pristine
    ? portrait
      ? {
          top: DEFAULT_MARGINS.top,
          bottom: DEFAULT_MARGINS.bottom,
          left: defaultCross,
          right: defaultCross,
        }
      : {
          top: defaultCross,
          bottom: defaultCross,
          left: DEFAULT_MARGINS.left,
          right: DEFAULT_MARGINS.right,
        }
    : portrait
      ? {
          ...doc.canvas.margins_mm,
          left: Math.max(crossFloor, doc.canvas.margins_mm.left),
          right: Math.max(crossFloor, doc.canvas.margins_mm.right),
        }
      : {
          ...doc.canvas.margins_mm,
          top: Math.max(crossFloor, doc.canvas.margins_mm.top),
          bottom: Math.max(crossFloor, doc.canvas.margins_mm.bottom),
        };
  const margins = clampMarginsInsideCanvas(baseMargins, width_mm, height_mm);
  const patch: UnifiedCanvasUpdatePatch = {
    width_mm,
    height_mm,
    dpi,
    orientation: doc.canvas.orientation,
    length_mode: pristine ? "fixed" : doc.canvas.length_mode,
    bleed_mm: 0,
    margins_mm: margins,
    margin_uniform: areAllMarginsEqual(margins),
    margin_preset: M.inferMarginPreset(margins),
    label_shape: resolveDeviceLabelShape(profile),
  };
  return {
    patch,
    mediaWidthMm: crossMm,
    changed: hasCanvasSyncDiff(doc, patch),
  };
}

function computeFullColorPaperSync(
  doc: M.UnifiedDocument,
  profile: PrintModeProfile | null,
  mediaWidthMm: number | null,
  vc500wResolution: M.Vc500wDeviceResolution | null | undefined,
  pristine: boolean,
  tracker: PaperLengthTracker | null,
): UnifiedDevicePaperSyncResult {
  const portrait = doc.canvas.orientation === "portrait";
  const spec = nearestVc500wRollSpec(mediaWidthMm ?? profile?.tape_width_mm);
  const dpi = vc500wResolution
    ? Math.max(vc500wResolution.crosswebDpi, vc500wResolution.lpi)
    : profile && Number.isFinite(profile.head_dpi) && profile.head_dpi > 0
      ? profile.head_dpi
      : M.VC500W_DEFAULT_CROSSWEB_DPI;
  const bleed_mm = vc500wBleedMm(spec);
  const currentFeed = portrait ? doc.canvas.height_mm : doc.canvas.width_mm;

  if (pristine && tracker && !tracker.fromFixed) {
    tracker.savedFeedMm = DEFAULT_CONTINUOUS_LENGTH_MM;
    tracker.savedLengthMode = doc.canvas.length_mode;
    tracker.savedOrientation = doc.canvas.orientation;
    tracker.fromFixed = true;
  }

  const targetFeed = pristine
    ? VC500W_DEFAULT_LENGTH_BY_WIDTH[spec.nominalWidthMm]
    : Math.min(spec.maxLengthMm, Math.max(spec.minLengthMm, currentFeed));
  const width_mm = portrait ? spec.nominalWidthMm : targetFeed;
  const height_mm = portrait ? targetFeed : spec.nominalWidthMm;
  const baseMargins: M.CanvasMarginsMm = pristine
    ? { ...DEFAULT_MARGINS }
    : { ...doc.canvas.margins_mm };
  const margins = clampMarginsInsideCanvas(baseMargins, width_mm, height_mm);
  const patch: UnifiedCanvasUpdatePatch = {
    width_mm,
    height_mm,
    dpi,
    orientation: doc.canvas.orientation,
    length_mode: pristine ? "fixed" : doc.canvas.length_mode,
    bleed_mm,
    margins_mm: margins,
    margin_uniform: areAllMarginsEqual(margins),
    margin_preset: M.inferMarginPreset(margins),
    label_shape: resolveDeviceLabelShape(profile),
  };
  return {
    patch,
    mediaWidthMm: spec.nominalWidthMm,
    changed: hasCanvasSyncDiff(doc, patch),
  };
}

/**
 * Computes the exact canvas patch to synchronize a unified document with a printer/supply.
 *
 * - Monochrome native devices call `shared-mono/editor-page.ts` directly.
 * - Bicolor black/red keeps 62 mm nominal width (`computeQlBicolorGeometry`).
 * - Full-color VC-500W keeps CZ roll widths (`9/12/19/25/50 mm`) and exact overprint bleed
 *   (`0.508 mm` for 9–25 mm, `0 mm` for 50 mm).
 */
export function computeUnifiedDevicePaperSync(
  input: UnifiedDevicePaperSyncInput,
): UnifiedDevicePaperSyncResult | null {
  const {
    doc,
    syncMode,
    capabilities,
    profile,
    mediaWidthMm = null,
    vc500wResolution = null,
    pristine = false,
    tracker = null,
  } = input;

  if (syncMode === "bicolor_black_red") {
    return computeBicolorPaperSync(doc, profile, pristine, tracker);
  }
  if (syncMode === "full_color") {
    return computeFullColorPaperSync(
      doc,
      profile,
      mediaWidthMm,
      vc500wResolution,
      pristine,
      tracker,
    );
  }
  if (!isValidMonoProfile(profile)) {
    return null;
  }
  return pristine
    ? computeMonoPristinePaperSync(doc, capabilities, profile, mediaWidthMm, tracker)
    : computeMonoActivePaperSync(doc, capabilities, profile, mediaWidthMm);
}

/**
 * Syncs canvas margins when the user edits the device feed margin (`margin_mm`) in print settings,
 * delegating directly to `shared-mono/editor-page.ts::updateMarginsFromDeviceFeed`.
 */
export function computeMonoDeviceFeedMarginPatch(
  doc: M.UnifiedDocument,
  deviceMarginMm: number,
  crossMinMm = 0,
): UnifiedCanvasUpdatePatch | null {
  if (!Number.isFinite(deviceMarginMm) || deviceMarginMm < 0) return null;
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  updateMarginsFromDeviceFeed(monoDoc, deviceMarginMm, crossMinMm);
  const margins = clampMarginsInsideCanvas(
    marginsFromMono(monoDoc.margins_mm),
    doc.canvas.width_mm,
    doc.canvas.height_mm,
  );
  const patch: UnifiedCanvasUpdatePatch = {
    margins_mm: margins,
    margin_uniform: areAllMarginsEqual(margins),
    margin_preset: M.inferMarginPreset(margins),
  };
  return hasCanvasSyncDiff(doc, patch) ? patch : null;
}

/**
 * Formats a margin in mm to at most 2 decimals while staying strictly inside `[field.min, field.max]`,
 * matching `web/printer-linkage.js::formatMarginMmDisplay`.
 */
export function formatMarginMmDisplay(
  mm: number | null | undefined,
  field?: { readonly min?: number; readonly max?: number } | null,
): string {
  if (mm === null || mm === undefined) return "";
  const value = Number(mm);
  if (!Number.isFinite(value)) return "";
  let display = Math.round(value * 100) / 100;
  if (
    field &&
    typeof field.min === "number" &&
    Number.isFinite(field.min) &&
    display < field.min - 1e-9 &&
    value >= field.min - EPS
  ) {
    display = Math.ceil(field.min * 100 - 1e-9) / 100;
  }
  if (
    field &&
    typeof field.max === "number" &&
    Number.isFinite(field.max) &&
    display > field.max + 1e-9 &&
    value <= field.max + EPS
  ) {
    display = Math.floor(field.max * 100 + 1e-9) / 100;
  }
  return String(Number(display.toFixed(2)));
}

/**
 * Computes the device `margin_mm` value corresponding to the document's current canvas margins,
 * matching `web/printer-linkage.js::syncedDeviceMarginMm`.
 */
export function computeSyncedDeviceMarginMm(
  doc: M.UnifiedDocument,
  capabilities: PrintCapabilities | null,
  profile: PrintModeProfile | null,
): number | null {
  if (!capabilities?.native || !profile) return null;
  const field = capabilities.fields?.margin_mm;
  if (!field) return null;
  // A die-cut roll closes the field, yet a manually chosen continuous roll keeps its own range
  // (same rule as the shared `deviceMarginSpec`).
  const continuousOverride =
    profile.media_shape === "continuous" &&
    typeof field.continuous_max === "number" &&
    Number.isFinite(field.continuous_max) &&
    field.continuous_max > (field.continuous_min ?? 0);
  if (!continuousOverride && (!field.supported || field.adjustable === false)) return null;
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const split = splitMargins(monoDoc, capabilities, profile);
  if (!split.spec.native || split.spec.fixedLength || !split.spec.adjustable) return null;

  const rawMin = continuousOverride ? field.continuous_min : field.min;
  const rawMax = continuousOverride ? field.continuous_max : field.max;
  const min = typeof rawMin === "number" && Number.isFinite(rawMin) ? rawMin : 0;
  const max = typeof rawMax === "number" && Number.isFinite(rawMax) ? rawMax : 127;
  const feedDpi = split.spec.feedDpi;
  const desiredStart = split.orientation === "portrait" ? split.desired.top : split.desired.left;
  const desiredEnd = split.orientation === "portrait" ? split.desired.bottom : split.desired.right;
  if (
    split.explicit &&
    typeof feedDpi === "number" &&
    Number.isFinite(feedDpi) &&
    feedDpi > 0 &&
    Number.isFinite(desiredStart) &&
    Number.isFinite(desiredEnd) &&
    Math.abs(desiredStart - desiredEnd) < EPS
  ) {
    const desired = desiredStart;
    const desiredDots = Math.round((desired * feedDpi) / MM_PER_INCH);
    if (desiredDots === split.deviceMarginDots && desired >= min - EPS && desired <= max + EPS) {
      const text = formatMarginMmDisplay(desired, { min, max });
      return text === "" ? null : Number(text);
    }
  }
  if (!Number.isFinite(split.deviceMarginMm)) return null;
  const clamped = Math.min(max, Math.max(min, split.deviceMarginMm));
  const text = formatMarginMmDisplay(clamped, { min, max });
  return text === "" ? null : Number(text);
}

/**
 * Computes the bounded canvas margin patch for a named preset (`none`/`small`/`medium`/`large`),
 * shared by `UnifiedPageInspector` and `PageTab` so both honor hardware feed minimums consistently.
 */
export function computeMarginPresetPatch(params: {
  readonly canvas: M.UnifiedCanvasSpec;
  readonly preset: Exclude<M.MarginPreset, "custom">;
  readonly limits?: MarginAxisLimits | null;
}): UnifiedCanvasUpdatePatch {
  const { canvas, preset, limits } = params;
  const targetMm = M.UNIFIED_MARGIN_PRESET_MM[preset];
  if (limits) {
    const h = limits.horizontal;
    const v = limits.vertical;
    const hVal = h.fixed
      ? preset === "none"
        ? h.minInput
        : canvas.margins_mm.left
      : Number(Math.max(h.minInput, Math.min(targetMm, h.max)).toFixed(2));
    const vVal = v.fixed
      ? preset === "none"
        ? v.minInput
        : canvas.margins_mm.top
      : Number(Math.max(v.minInput, Math.min(targetMm, v.max)).toFixed(2));
    const next: M.CanvasMarginsMm = { top: vVal, bottom: vVal, left: hVal, right: hVal };
    const uniform = Math.abs(hVal - vVal) < EPS && limits.locked.canLock;
    return {
      margin_preset: preset === "none" ? "none" : M.inferMarginPreset(next),
      margin_uniform: uniform,
      margins_mm: next,
    };
  }
  const maxSafe = Math.max(0, Math.min(canvas.width_mm, canvas.height_mm) / 2 - 0.5);
  const clamped = Number(Math.min(targetMm, maxSafe).toFixed(2));
  if (clamped === targetMm) {
    return { margin_preset: preset };
  }
  return {
    margin_preset: "custom",
    margin_uniform: true,
    margins_mm: { top: clamped, right: clamped, bottom: clamped, left: clamped },
  };
}
