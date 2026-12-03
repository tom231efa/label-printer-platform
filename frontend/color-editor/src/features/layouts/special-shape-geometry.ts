import {
  type FoldLine,
  type LabelShape,
  type LabelShapeProfileLike,
  resolveProfileLabelShape,
} from "../../model/index.ts";
import { sanitizeLayoutMargins } from "../../shared-mono/editor-layouts.ts";
import { areAllMarginsEqual } from "../../shared-mono/editor-margins.ts";
import {
  createObject,
  type MarginContextLike,
  type MonoDocument,
} from "../../shared-mono/editor-model.ts";
import {
  defaultMarginsForDevice,
  deviceMarginSpec,
  MM_PER_INCH,
  type MonoMargins,
} from "../../shared-mono/editor-page.ts";
import { extractMediaContext } from "./layout-media-compat.ts";
import type {
  LayoutGlassesPreset,
  LayoutMediaContext,
  LayoutRoundPreset,
  LayoutWizardParams,
} from "./layout-types.ts";
import {
  SPECIAL_FOLDER_WIDTHS,
  SPECIAL_SHAPE_GEOMETRY,
  SPECIAL_SHAPE_STYLE_IDS,
} from "./special-shape-specs.ts";

interface ContextWithDeviceShape extends MarginContextLike {
  readonly deviceLabelShape?: LabelShape | null;
}

/**
 * Reads the canonical device `LabelShape` from `context`.
 * Prefers `context.deviceLabelShape` (pre-resolved via `src/app/unified-label-shape.ts`)
 * and falls back to `resolveProfileLabelShape(context.profile)` for direct unit callers.
 */
export function extractContextDeviceLabelShape(
  context: MarginContextLike | null | undefined,
): LabelShape | null {
  if (!context) return null;
  const extended = context as ContextWithDeviceShape;
  if ("deviceLabelShape" in extended && extended.deviceLabelShape !== undefined) {
    return extended.deviceLabelShape;
  }
  return resolveProfileLabelShape((context.profile ?? null) as LabelShapeProfileLike | null);
}

/**
 * Returns true when `context` carries a live native `PrintProfile` whose loaded supply matches
 * the requested special-shape / specialty layout `styleId`.
 */
export function isDeviceProfileMatchedForStyle(
  styleId: string,
  context: MarginContextLike | null | undefined,
): boolean {
  if (!context?.capabilities?.native || !context.profile) return false;
  const profile = context.profile;
  if (profile.upright_bitmap) return false;
  if (
    typeof profile.head_dpi !== "number" ||
    !Number.isFinite(profile.head_dpi) ||
    profile.head_dpi <= 0 ||
    typeof profile.printable_height_points !== "number" ||
    !Number.isFinite(profile.printable_height_points) ||
    profile.printable_height_points <= 0
  ) {
    return false;
  }

  const deviceShape = extractContextDeviceLabelShape(context);
  const media = extractMediaContext(context);

  switch (styleId) {
    case "round_label":
      return deviceShape?.kind === "round";
    case "cd_dvd_label": {
      if (deviceShape?.kind !== "round") return false;
      const hasHole =
        Boolean(deviceShape.center_hole) ||
        (typeof profile.center_hole_no_print_mm === "number" &&
          profile.center_hole_no_print_mm > 0) ||
        (typeof media?.centerHoleNoPrintMm === "number" && media.centerHoleNoPrintMm > 0);
      const isCdCode = profile.media_code === "58dia" || media?.mediaCode === "58dia";
      return hasHole || isCdCode;
    }
    case "oval_label":
      return deviceShape?.kind === "oval";
    case "wristband":
      return deviceShape?.kind === "wristband";
    case "price_tag":
      return deviceShape?.kind === "price_tag";
    case "glasses_tag":
      return deviceShape?.kind === "glasses";
    case "self_expiring":
      return deviceShape?.kind === "self_expiring";
    case "folder_index": {
      if (deviceShape?.kind === "folder" || media?.mediaKind === "folder") return true;
      const spec = deviceMarginSpec(context.capabilities, profile);
      const tapeWidth = profile.tape_width_mm ?? media?.widthMm ?? 0;
      return !spec.fixedLength && media?.mediaKind === "tape" && tapeWidth >= 18;
    }
    case "diecut_flag":
      return deviceShape?.kind === "flag" || media?.mediaKind === "flag";
    case "self_laminating":
      return deviceShape?.kind === "self_laminating" || media?.mediaKind === "self_laminating";
    case "heat_shrink":
    case "pvc_tube":
      return deviceShape?.kind === "tube" || media?.mediaKind === "tube";
    default:
      return false;
  }
}

/**
 * Resolves the canonical `LabelShape` for a special-shape wizard layout, preferring a matching
 * device profile shape (via `unified-label-shape.ts` -> `context.deviceLabelShape`).
 */
export function resolveSpecialShapeLabelShape(
  fallback: LabelShape,
  context: MarginContextLike | null | undefined,
  styleId?: string,
): LabelShape {
  if (
    styleId &&
    context?.capabilities?.native &&
    !isDeviceProfileMatchedForStyle(styleId, context)
  ) {
    return fallback;
  }
  const p = extractContextDeviceLabelShape(context);
  if (p && p.kind === fallback.kind) {
    return fallback.center_hole && !p.center_hole ? { ...p, center_hole: fallback.center_hole } : p;
  }
  return fallback;
}

export function halfFold(axis: "feed" | "cross", invert?: boolean): FoldLine[] {
  return [
    {
      position_axis: axis,
      position_ratio: 0.5,
      style: "fold",
      ...(invert != null && { invert_back_panel: invert }),
    },
  ];
}

export function round2(v: number): number {
  return Math.round(v * 100) / 100;
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}

/** Matches `store/unified-paper-sync.ts::clampMarginsInsideCanvas` exactly. */
export function clampMarginsInsideCanvas(
  margins: MonoMargins,
  widthMm: number,
  heightMm: number,
): MonoMargins {
  const out: MonoMargins = { ...margins };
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

/**
 * Computes the preview canvas width/height (mm) for a special-shape layout in `LayoutParamsForm`,
 * preferring the live matched device `PrintProfile` and otherwise reflecting the active preset.
 */
export function resolveSpecialShapePreviewSizeMm(
  styleId: string,
  params: LayoutWizardParams,
  context: MarginContextLike | null | undefined,
): { readonly widthMm: number; readonly heightMm: number; readonly fromDevice: boolean } | null {
  if (!SPECIAL_SHAPE_STYLE_IDS.has(styleId)) return null;
  const portrait = styleId === "price_tag" || styleId === "glasses_tag";
  const matched = isDeviceProfileMatchedForStyle(styleId, context);

  if (matched && context?.capabilities && context?.profile) {
    const spec = deviceMarginSpec(context.capabilities, context.profile);
    const crossMm =
      (context.profile.printable_height_points * MM_PER_INCH) / context.profile.head_dpi;
    const feedMm =
      spec.fixedLength && typeof spec.fixedFinalLengthMm === "number" && spec.fixedFinalLengthMm > 0
        ? spec.fixedFinalLengthMm
        : styleId === "folder_index"
          ? clamp(params.folderLengthMm, 20, 200)
          : crossMm;
    return {
      widthMm: round2(portrait ? crossMm : feedMm),
      heightMm: round2(portrait ? feedMm : crossMm),
      fromDevice: true,
    };
  }

  if (styleId === "round_label") {
    const preset =
      SPECIAL_SHAPE_GEOMETRY.round[params.roundPreset] ?? SPECIAL_SHAPE_GEOMETRY.round["24dia"];
    return { widthMm: preset.widthMm, heightMm: preset.heightMm, fromDevice: false };
  }
  if (styleId === "cd_dvd_label") {
    return {
      widthMm: SPECIAL_SHAPE_GEOMETRY.cdDvd.widthMm,
      heightMm: SPECIAL_SHAPE_GEOMETRY.cdDvd.heightMm,
      fromDevice: false,
    };
  }
  if (styleId === "oval_label") {
    return {
      widthMm: SPECIAL_SHAPE_GEOMETRY.oval.widthMm,
      heightMm: SPECIAL_SHAPE_GEOMETRY.oval.heightMm,
      fromDevice: false,
    };
  }
  if (styleId === "wristband") {
    return {
      widthMm: SPECIAL_SHAPE_GEOMETRY.wristband.widthMm,
      heightMm: SPECIAL_SHAPE_GEOMETRY.wristband.heightMm,
      fromDevice: false,
    };
  }
  if (styleId === "price_tag") {
    return {
      widthMm: SPECIAL_SHAPE_GEOMETRY.priceTag.widthMm,
      heightMm: SPECIAL_SHAPE_GEOMETRY.priceTag.heightMm,
      fromDevice: false,
    };
  }
  if (styleId === "glasses_tag") {
    const preset =
      SPECIAL_SHAPE_GEOMETRY.glasses[params.glassesPreset] ??
      SPECIAL_SHAPE_GEOMETRY.glasses["35x21glasses"];
    return { widthMm: preset.widthMm, heightMm: preset.heightMm, fromDevice: false };
  }
  if (styleId === "self_expiring") {
    return {
      widthMm: SPECIAL_SHAPE_GEOMETRY.selfExpiring.widthMm,
      heightMm: SPECIAL_SHAPE_GEOMETRY.selfExpiring.heightMm,
      fromDevice: false,
    };
  }
  const fg = SPECIAL_SHAPE_GEOMETRY.folderIndex;
  const tapeW = SPECIAL_FOLDER_WIDTHS.includes(params.folderWidthMm)
    ? params.folderWidthMm
    : fg.defaultWidthMm;
  const crossFallback = fg.printableCrossByTapeMm[tapeW] ?? fg.printableCrossByTapeMm[18] ?? 15.24;
  return {
    widthMm: round2(clamp(params.folderLengthMm, 20, 200)),
    heightMm: crossFallback,
    fromDevice: false,
  };
}

/** Syncs multi-size special-shape preset dropdowns to the currently loaded matching device supply. */
export function syncSpecialShapeParamsFromMedia(
  prev: LayoutWizardParams,
  styleId: string,
  mediaContext: LayoutMediaContext | null | undefined,
  marginContext: MarginContextLike | null | undefined,
): LayoutWizardParams {
  if (!isDeviceProfileMatchedForStyle(styleId, marginContext)) return prev;
  const code = mediaContext?.mediaCode ?? marginContext?.profile?.media_code ?? null;
  const widthMm = mediaContext?.widthMm ?? marginContext?.profile?.tape_width_mm ?? null;

  if (styleId === "round_label") {
    let nextPreset: LayoutRoundPreset | null = null;
    if (code === "12dia") nextPreset = "12dia";
    else if (code === "24dia") nextPreset = "24dia";
    else if (mediaContext?.adapter === "epson_labelworks" || mediaContext?.mediaType === 96) {
      nextPreset = "epson_25";
    } else if (typeof widthMm === "number") {
      if (Math.abs(widthMm - 12) <= 1.5) nextPreset = "12dia";
      else if (Math.abs(widthMm - 24) <= 1.5) nextPreset = "24dia";
      else if (Math.abs(widthMm - 25.4) <= 1.5) nextPreset = "epson_25";
    }
    return nextPreset && nextPreset !== prev.roundPreset
      ? { ...prev, roundPreset: nextPreset }
      : prev;
  }

  if (styleId === "glasses_tag") {
    let nextPreset: LayoutGlassesPreset | null = null;
    if (code === "30x18glasses") nextPreset = "30x18glasses";
    else if (code === "35x21glasses") nextPreset = "35x21glasses";
    else if (typeof widthMm === "number") {
      if (Math.abs(widthMm - 30) <= 1.5) nextPreset = "30x18glasses";
      else if (Math.abs(widthMm - 35) <= 1.5) nextPreset = "35x21glasses";
    }
    return nextPreset && nextPreset !== prev.glassesPreset
      ? { ...prev, glassesPreset: nextPreset }
      : prev;
  }

  if (styleId === "folder_index" && typeof widthMm === "number") {
    const matchedWidth = SPECIAL_FOLDER_WIDTHS.find((w) => Math.abs(w - widthMm) <= 1);
    return matchedWidth && matchedWidth !== prev.folderWidthMm
      ? { ...prev, folderWidthMm: matchedWidth }
      : prev;
  }

  return prev;
}

/**
 * Applies canvas geometry to `doc`. When `lockToDevice` is true and `context` has a matching native
 * profile, reproduces `store/unified-paper-sync.ts::computeMonoPristinePaperSync` exactly so the
 * generated canvas has zero paper-sync diff against the active printer.
 */
export function applyFixedGeometry(
  doc: MonoDocument,
  fallbackW: number,
  fallbackH: number,
  orientation: "landscape" | "portrait",
  context: MarginContextLike | null | undefined,
  lockToDevice: boolean,
  fallbackDpi?: number,
): void {
  doc.orientation = orientation;
  doc.length_mode = "fixed";
  const spec =
    context?.capabilities && context?.profile
      ? deviceMarginSpec(context.capabilities, context.profile)
      : null;

  if (
    lockToDevice &&
    spec?.native &&
    !spec.upright &&
    context?.profile &&
    typeof context.profile.head_dpi === "number" &&
    context.profile.head_dpi > 0 &&
    typeof context.profile.printable_height_points === "number" &&
    context.profile.printable_height_points > 0
  ) {
    const crossMm =
      (context.profile.printable_height_points * MM_PER_INCH) / context.profile.head_dpi;
    const requestedFeed = orientation === "portrait" ? fallbackH : fallbackW;
    let feedMm: number;
    if (
      spec.fixedLength &&
      typeof spec.fixedFinalLengthMm === "number" &&
      spec.fixedFinalLengthMm > 0
    ) {
      feedMm = spec.fixedFinalLengthMm;
    } else {
      const minMm = Number.isFinite(spec.minFinalMm) && spec.minFinalMm > 0 ? spec.minFinalMm : 1;
      const maxMm =
        Number.isFinite(spec.maxFinalMm) && spec.maxFinalMm > 0 ? spec.maxFinalMm : 1000;
      feedMm = clamp(requestedFeed, minMm, maxMm);
    }
    doc.dpi = context.profile.head_dpi;
    doc.width_mm = orientation === "portrait" ? crossMm : feedMm;
    doc.height_mm = orientation === "portrait" ? feedMm : crossMm;
    const rawDefaults = defaultMarginsForDevice(context.capabilities, context.profile, orientation);
    doc.margins_mm = clampMarginsInsideCanvas(rawDefaults, doc.width_mm, doc.height_mm);
    doc.margin_uniform = areAllMarginsEqual(doc.margins_mm);
    return;
  }

  if (typeof fallbackDpi === "number" && Number.isFinite(fallbackDpi) && fallbackDpi > 0) {
    doc.dpi = fallbackDpi;
  }
  doc.width_mm = round2(fallbackW);
  doc.height_mm = round2(fallbackH);
  const smallMargin = Math.min(1, round2(Math.min(fallbackW, fallbackH) * 0.06));
  doc.margins_mm = {
    top: smallMargin,
    right: smallMargin,
    bottom: smallMargin,
    left: smallMargin,
  };
  doc.margin_uniform = areAllMarginsEqual(doc.margins_mm);
  sanitizeLayoutMargins(doc);
}

const MIN_SPECIAL_TEXT_FONT_MM = 0.5;

function estimateTextLineEm(line: string): number {
  let units = 0;
  for (const ch of line) {
    const code = ch.codePointAt(0) ?? 0;
    if (ch === " ") {
      units += 0.35;
    } else if (
      (code >= 0x2e80 && code <= 0x9fff) ||
      (code >= 0xf900 && code <= 0xfaff) ||
      (code >= 0xff00 && code <= 0xffef)
    ) {
      units += 1.05;
    } else {
      units += 0.65;
    }
  }
  return Math.max(1, units);
}

function fitSpecialTextFontMm(
  text: string,
  widthMm: number,
  heightMm: number,
  preferredFontMm: number,
  bold: boolean,
): number {
  const lines = String(text ?? "").split(/\r?\n/);
  const maxEm = Math.max(1, ...lines.map(estimateTextLineEm));
  const boldFactor = bold ? 1.06 : 1;
  const widthCap = (widthMm * 0.92) / (maxEm * boldFactor);
  const heightCap = (heightMm * 0.92) / (Math.max(1, lines.length) * 1.2);
  const fitted = Math.min(preferredFontMm, widthCap, heightCap);
  return round2(Math.max(MIN_SPECIAL_TEXT_FONT_MM, fitted));
}

export function pushText(
  doc: MonoDocument,
  x: number,
  y: number,
  w: number,
  h: number,
  text: string,
  fontSize: number,
  extra: Record<string, unknown> = {},
): void {
  const safeW = round2(Math.max(0.4, w));
  const safeH = round2(Math.max(0.4, h));
  const fittedFont = fitSpecialTextFontMm(text, safeW, safeH, fontSize, Boolean(extra.bold));
  doc.objects.push(
    createObject("text", doc, {
      x_mm: round2(x),
      y_mm: round2(y),
      width_mm: safeW,
      height_mm: safeH,
      text,
      font_size_mm: fittedFont,
      align: "center",
      valign: "middle",
      text_box_mode: "fixed_frame",
      fix_frame_size: true,
      ...extra,
    }),
  );
}

export function pushQr(doc: MonoDocument, x: number, y: number, side: number, text: string): void {
  if (side < 4) return;
  const dpi = typeof doc.dpi === "number" && doc.dpi > 0 ? doc.dpi : 300;
  const sidePx = (side * dpi) / MM_PER_INCH;
  // Version 1–3 QR codes need ~29–37 modules incl. quiet zone; drop to 1 px/module on tight badges
  // so small labels like 57x26 price_tag render cleanly without triggering barcode_too_small.
  const scale = sidePx >= 76 ? 2 : 1;
  doc.objects.push(
    createObject("barcode", doc, {
      x_mm: round2(x),
      y_mm: round2(y),
      width_mm: round2(side),
      height_mm: round2(side),
      text: text || "LABEL-01",
      symbology: "QR_CODE",
      scale,
      include_text: false,
    }),
  );
}

export function pushLine(
  doc: MonoDocument,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  lineStyle: "solid" | "dash" = "dash",
): void {
  const minX = Math.min(x1, x2);
  const minY = Math.min(y1, y2);
  doc.objects.push(
    createObject("line", doc, {
      x_mm: round2(minX),
      y_mm: round2(minY),
      width_mm: round2(Math.max(0.1, Math.abs(x2 - x1))),
      height_mm: round2(Math.max(0.1, Math.abs(y2 - y1))),
      stroke_mm: 0.25,
      line_style: lineStyle,
    }),
  );
}
