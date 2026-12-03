/**
 * Device-derived page size & margin constraint calculator for `UnifiedPageInspector`,
 * delegating directly to `shared-mono/editor-page.ts` and `shared-mono/editor-margins.ts`.
 */
import type { CanvasMarginsMm, UnifiedDocument } from "../../../model/index.ts";
import {
  areAllMarginsEqual,
  evaluateMarginEdit,
  evaluateMarginLockToggle,
  formatActualMarginSummary,
  inspectMarginGroups,
  marginAxisLimits,
} from "../../../shared-mono/editor-margins.ts";
import {
  deviceMarginSpec,
  lengthModeLabelsForAdapter,
  orientationLabelsForAdapter,
  splitMargins,
} from "../../../shared-mono/editor-page.ts";
import type {
  MarginAxisLimits,
  PrintCapabilities,
  PrintModeProfile,
} from "../../../shared-mono/index.ts";
import {
  computePhysicalMarginLimitsAndSummary,
  isMonoNativeEditingActive,
  projectUnifiedCanvasToMonoDoc,
} from "../../../store/index.ts";
import type { CoreLengthUnit } from "./core-inspector-types.ts";

export interface PagePaperConstraints {
  readonly monoNativeActive: boolean;
  readonly uprightBitmap: boolean;
  readonly fixedLength: boolean;
  readonly fixedCross: boolean;
  readonly widthMinMm: number;
  readonly widthMaxMm: number;
  readonly heightMinMm: number;
  readonly heightMaxMm: number;
  readonly widthDisabled: boolean;
  readonly heightDisabled: boolean;
  readonly orientationDisabled: boolean;
  readonly autoLengthDisabled: boolean;
  readonly landscapeLabel: string | null;
  readonly portraitLabel: string | null;
  readonly autoLengthLabel: string | null;
  readonly marginLimits: MarginAxisLimits | null;
  readonly uniformToggleDisabled: boolean;
  readonly uniformDisabledReason: string;
  readonly feedMarginFixed: boolean;
  readonly actualMarginSummary: string;
}

export function computePagePaperConstraints(params: {
  readonly doc: UnifiedDocument;
  readonly adapter?: string;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly unit?: CoreLengthUnit;
}): PagePaperConstraints {
  const { doc, adapter, capabilities, profile, unit = "mm" } = params;
  const isMono = isMonoNativeEditingActive({
    colorMode: doc.color_mode,
    capabilities,
    profile,
  });
  const isPortrait = doc.canvas.orientation === "portrait";
  const autoLength = doc.canvas.length_mode === "auto";
  const effectiveAdapter = capabilities?.adapter ?? adapter;
  const orientLabels = effectiveAdapter ? orientationLabelsForAdapter(effectiveAdapter) : null;
  const lengthLabels = effectiveAdapter ? lengthModeLabelsForAdapter(effectiveAdapter) : null;

  if (!capabilities?.native || !profile) {
    const physicalMargins = computePhysicalMarginLimitsAndSummary({
      doc,
      capabilities: null,
      profile: null,
      unit,
    });
    const uniformToggleDisabled =
      !doc.canvas.margin_uniform &&
      Boolean(physicalMargins.marginLimits && !physicalMargins.marginLimits.locked.canLock);
    return {
      monoNativeActive: false,
      uprightBitmap: false,
      fixedLength: false,
      fixedCross: false,
      widthMinMm: 1,
      widthMaxMm: 1000,
      heightMinMm: 1,
      heightMaxMm: 1000,
      widthDisabled: autoLength && !isPortrait,
      heightDisabled: autoLength && isPortrait,
      orientationDisabled: false,
      autoLengthDisabled: false,
      landscapeLabel: orientLabels?.landscape ?? null,
      portraitLabel: orientLabels?.portrait ?? null,
      autoLengthLabel: lengthLabels?.auto ?? null,
      marginLimits: physicalMargins.marginLimits,
      uniformToggleDisabled,
      uniformDisabledReason: "",
      feedMarginFixed: false,
      actualMarginSummary: physicalMargins.actualMarginSummary,
    };
  }

  if (!isMono) {
    const spec = deviceMarginSpec(capabilities, profile);
    const fixedLength = !profile.upright_bitmap && Boolean(spec.fixedLength);
    const hasCrossSpan =
      (typeof spec.printableHeightMm === "number" &&
        Number.isFinite(spec.printableHeightMm) &&
        spec.printableHeightMm > 0) ||
      (typeof profile.tape_width_mm === "number" &&
        Number.isFinite(profile.tape_width_mm) &&
        profile.tape_width_mm > 0);
    const fixedCross = !profile.upright_bitmap && !spec.customSize && hasCrossSpan;
    const feedLocked = fixedLength || autoLength;
    const physicalMargins = computePhysicalMarginLimitsAndSummary({
      doc,
      capabilities,
      profile,
      unit,
    });
    const uniformToggleDisabled =
      !doc.canvas.margin_uniform &&
      Boolean(physicalMargins.marginLimits && !physicalMargins.marginLimits.locked.canLock);
    return {
      monoNativeActive: false,
      uprightBitmap: Boolean(profile.upright_bitmap),
      fixedLength,
      fixedCross,
      widthMinMm: 1,
      widthMaxMm: 1000,
      heightMinMm: 1,
      heightMaxMm: 1000,
      widthDisabled: isPortrait ? fixedCross : feedLocked,
      heightDisabled: isPortrait ? feedLocked : fixedCross,
      orientationDisabled: Boolean(profile.upright_bitmap),
      autoLengthDisabled: fixedLength || Boolean(profile.upright_bitmap),
      landscapeLabel: orientLabels?.landscape ?? null,
      portraitLabel: orientLabels?.portrait ?? null,
      autoLengthLabel: lengthLabels?.auto ?? null,
      marginLimits: physicalMargins.marginLimits,
      uniformToggleDisabled,
      uniformDisabledReason: "",
      feedMarginFixed: false,
      actualMarginSummary: physicalMargins.actualMarginSummary,
    };
  }

  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const spec = deviceMarginSpec(capabilities, profile);
  const split = splitMargins(monoDoc, capabilities, profile);
  const limits = marginAxisLimits(monoDoc, capabilities, profile);
  const groupState = inspectMarginGroups(monoDoc);
  const actualMarginSummary = formatActualMarginSummary(split, unit, groupState);
  const uniformToggleDisabled = !doc.canvas.margin_uniform && !limits.locked.canLock;

  if (profile.upright_bitmap) {
    const bounds = capabilities.size_bounds;
    return {
      monoNativeActive: true,
      uprightBitmap: true,
      fixedLength: true,
      fixedCross: false,
      widthMinMm: bounds?.min_width_mm ?? 15,
      widthMaxMm: bounds?.max_width_mm ?? 108,
      heightMinMm: bounds?.min_length_mm ?? 10,
      heightMaxMm: bounds?.max_length_mm ?? 2000,
      widthDisabled: false,
      heightDisabled: false,
      orientationDisabled: true,
      autoLengthDisabled: true,
      landscapeLabel: orientLabels?.landscape ?? null,
      portraitLabel: orientLabels?.portrait ?? null,
      autoLengthLabel: lengthLabels?.auto ?? null,
      marginLimits: limits,
      uniformToggleDisabled,
      uniformDisabledReason: "",
      feedMarginFixed: Boolean(limits.locked.fixed),
      actualMarginSummary,
    };
  }

  const feedMin = Number.isFinite(spec.minFinalMm) && spec.minFinalMm > 0 ? spec.minFinalMm : 1;
  const feedMax = Number.isFinite(spec.maxFinalMm) && spec.maxFinalMm > 0 ? spec.maxFinalMm : 1000;
  const fixedLength = Boolean(spec.fixedLength);
  const fixedCross =
    !spec.customSize &&
    typeof spec.printableHeightMm === "number" &&
    Number.isFinite(spec.printableHeightMm) &&
    spec.printableHeightMm > 0;
  const feedLocked = fixedLength || autoLength;

  return {
    monoNativeActive: true,
    uprightBitmap: false,
    fixedLength,
    fixedCross,
    widthMinMm: isPortrait ? 1 : feedMin,
    widthMaxMm: isPortrait ? 1000 : feedMax,
    heightMinMm: isPortrait ? feedMin : 1,
    heightMaxMm: isPortrait ? feedMax : 1000,
    widthDisabled: isPortrait ? fixedCross : feedLocked,
    heightDisabled: isPortrait ? feedLocked : fixedCross,
    orientationDisabled: false,
    autoLengthDisabled: fixedLength,
    landscapeLabel: orientLabels?.landscape ?? null,
    portraitLabel: orientLabels?.portrait ?? null,
    autoLengthLabel: lengthLabels?.auto ?? null,
    marginLimits: limits,
    uniformToggleDisabled,
    uniformDisabledReason: "",
    feedMarginFixed: Boolean(limits.locked.fixed),
    actualMarginSummary,
  };
}

/** Evaluates toggling uniform margin lock using `shared-mono/editor-margins.ts`. */
export function computeMonoMarginLockTogglePatch(params: {
  readonly doc: UnifiedDocument;
  readonly nextLocked: boolean;
  readonly capabilities: PrintCapabilities;
  readonly profile: PrintModeProfile;
  readonly unit: CoreLengthUnit;
}): {
  readonly ok: boolean;
  readonly margins_mm?: CanvasMarginsMm;
  readonly margin_uniform?: boolean;
  readonly error?: string;
} {
  const { doc, nextLocked, capabilities, profile, unit } = params;
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const res = evaluateMarginLockToggle(monoDoc, nextLocked, { capabilities, profile, unit });
  if (!res.ok) {
    return { ok: false, error: res.error };
  }
  const m = res.margins;
  return {
    ok: true,
    margins_mm: { top: m.top, right: m.right, bottom: m.bottom, left: m.left },
    margin_uniform: Boolean(res.marginUniform) && areAllMarginsEqual(m),
  };
}

/** Evaluates editing uniform margins using `shared-mono/editor-margins.ts`. */
export function computeMonoUniformMarginPatch(params: {
  readonly doc: UnifiedDocument;
  readonly valueMm: number;
  readonly capabilities: PrintCapabilities;
  readonly profile: PrintModeProfile;
  readonly unit: CoreLengthUnit;
}): {
  readonly ok: boolean;
  readonly margins_mm?: CanvasMarginsMm;
  readonly margin_uniform?: boolean;
  readonly error?: string;
} {
  const { doc, valueMm, capabilities, profile, unit } = params;
  const monoDoc = projectUnifiedCanvasToMonoDoc(doc, { includeExplicitMargins: true });
  const res = evaluateMarginEdit(monoDoc, {
    axis: "horizontal",
    valueMm,
    locked: true,
    capabilities,
    profile,
    unit,
  });
  if (!res.ok) {
    return { ok: false, error: res.error };
  }
  const m = res.margins;
  return {
    ok: true,
    margins_mm: { top: m.top, right: m.right, bottom: m.bottom, left: m.left },
    margin_uniform: Boolean(res.marginUniform) && areAllMarginsEqual(m),
  };
}

/** Bounds a single-side margin edit against device `MarginAxisLimits` and canvas span. */
export function clampSideMarginWithLimits(params: {
  readonly doc: UnifiedDocument;
  readonly side: keyof CanvasMarginsMm;
  readonly valueMm: number;
  readonly limits: MarginAxisLimits | null;
}): {
  readonly valueMm: number;
  readonly disabled: boolean;
  readonly minMm: number;
  readonly maxMm: number;
} {
  const { doc, side, valueMm, limits } = params;
  const { canvas } = doc;
  const isHorizontal = side === "left" || side === "right";
  const opp =
    side === "left"
      ? canvas.margins_mm.right
      : side === "right"
        ? canvas.margins_mm.left
        : side === "top"
          ? canvas.margins_mm.bottom
          : canvas.margins_mm.top;
  const span = isHorizontal ? canvas.width_mm : canvas.height_mm;
  const fallbackMax = Math.max(0, Number((span - opp - 0.5).toFixed(2)));

  if (!limits) {
    return {
      valueMm: Number(Math.max(0, Math.min(valueMm, fallbackMax)).toFixed(2)),
      disabled: false,
      minMm: 0,
      maxMm: fallbackMax,
    };
  }

  const axisLimit = isHorizontal ? limits.horizontal : limits.vertical;
  const minMm = Math.max(0, axisLimit.minInput);
  const maxMm = Math.max(minMm, Math.min(fallbackMax, axisLimit.max));
  return {
    valueMm: Number(Math.max(minMm, Math.min(valueMm, maxMm)).toFixed(2)),
    disabled: Boolean(axisLimit.fixed),
    minMm,
    maxMm,
  };
}
