import {
  type DeviceSupportedMediaInfo,
  type DeviceSupportedMediaSource,
  extractMediaClassificationSnapshot,
  resolveDeviceSupportedMedia,
  UNIFIED_TEMPLATE_MEDIA_KINDS,
  type UnifiedTemplateMediaKind,
} from "../../assets/unified-templates/index.ts";
import { t } from "../../i18n/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import type {
  LayoutMediaCompatibilityResult,
  LayoutMediaContext,
  LayoutStyleCompatibilitySpec,
  LayoutStyleSpec,
} from "./layout-types.ts";
import { SPECIAL_SHAPE_LAYOUT_STYLES } from "./special-shape-specs.ts";

export { type DeviceSupportedMediaInfo, resolveDeviceSupportedMedia };

export const ALL_MEDIA = UNIFIED_TEMPLATE_MEDIA_KINDS;

const CONTINUOUS_MEDIA = ALL_MEDIA;
const TEXT_STRIP_MEDIA = ["tape", "fabric", "flexible", "ribbon"] as const;
const RIBBON_MEDIA = ["ribbon", "tape", "fabric"] as const;
const CARD_MEDIA = ["tape", "flexible", "die_cut", "die_cut_round", "die_cut_oval"] as const;
const DIE_CUT_MEDIA = ["die_cut", "die_cut_round", "die_cut_oval", "cd_dvd"] as const;
const WRAP_MEDIA = ["tape", "flexible", "self_laminating"] as const;
const TAPE_CABLE_MEDIA = ["tape", "flexible"] as const;
const FLAG_MEDIA = ["flag"] as const;
const SELF_LAM_MEDIA = ["self_laminating", "tape", "flexible"] as const;
const TUBE_MEDIA = ["tube"] as const;

export const DEFAULT_LAYOUT_COMPAT: Readonly<Record<string, LayoutStyleCompatibilitySpec>> = {
  general: { media_kinds: ALL_MEDIA },
  vertical_text: { media_kinds: TEXT_STRIP_MEDIA },
  mix_length: { media_kinds: TEXT_STRIP_MEDIA },
  ribbon_repeat: { min_width_mm: 9, media_kinds: RIBBON_MEDIA },
  import_horizontal: { media_kinds: CONTINUOUS_MEDIA },
  import_vertical: { media_kinds: TEXT_STRIP_MEDIA },
  asset: { min_width_mm: 12, media_kinds: CARD_MEDIA },
  die_cut: { media_kinds: DIE_CUT_MEDIA },
  address: { min_width_mm: 18, media_kinds: CARD_MEDIA },
  barcode: { min_width_mm: 12, media_kinds: CARD_MEDIA },
  cable_wrap: { min_width_mm: 9, media_kinds: WRAP_MEDIA },
  cable_flag: { min_width_mm: 9, media_kinds: TAPE_CABLE_MEDIA },
  diecut_flag: { media_kinds: FLAG_MEDIA },
  self_laminating: { min_width_mm: 18, media_kinds: SELF_LAM_MEDIA },
  heat_shrink: { media_kinds: TUBE_MEDIA },
  pvc_tube: { media_kinds: TUBE_MEDIA },
  faceplate: { min_width_mm: 6, media_kinds: TAPE_CABLE_MEDIA },
  patch_panel: { min_width_mm: 9, media_kinds: TAPE_CABLE_MEDIA },
  punchdown_block: { min_width_mm: 12, media_kinds: TAPE_CABLE_MEDIA },
  block_66: { min_width_mm: 6, media_kinds: TAPE_CABLE_MEDIA },
  terminal_block: { min_width_mm: 6, media_kinds: TAPE_CABLE_MEDIA },
  breaker_box: { min_width_mm: 12, media_kinds: TAPE_CABLE_MEDIA },
  ...Object.fromEntries(
    SPECIAL_SHAPE_LAYOUT_STYLES.map((s) => [s.id, s.compatibility ?? { media_kinds: ALL_MEDIA }]),
  ),
};

/** Extracts loaded-media info from a margin context using the shared media classifier; returns null when unavailable. */
export function extractMediaContext(
  marginContext: MarginContextLike | null | undefined,
): LayoutMediaContext | null {
  if (!marginContext) return null;
  const ctx = marginContext as Record<string, unknown>;
  if (!ctx.printer && !ctx.capabilities && !ctx.profile) return null;

  const snap = extractMediaClassificationSnapshot({ marginContext });
  if (snap.widthMm === null && !snap.mediaKind) return null;
  return {
    adapter: snap.adapter,
    widthMm: snap.widthMm,
    lengthMm: snap.lengthMm,
    mediaKind: snap.mediaKind ?? "tape",
    mediaType: snap.mediaType,
    ...(snap.mediaShape ? { mediaShape: snap.mediaShape } : {}),
    ...(snap.centerHoleNoPrintMm !== null ? { centerHoleNoPrintMm: snap.centerHoleNoPrintMm } : {}),
    ...(snap.mediaCode ? { mediaCode: snap.mediaCode } : {}),
  };
}

/**
 * Refines a host-supplied `mediaContext` with exact special-shape metadata from `marginContext`
 * (`label_shape`, `loaded_media.shape`, `profile.media_shape`, `pvc_tube`, Epson big-roll,
 * center hole) via the single shared media classifier.
 */
export function refineLayoutMediaContext(
  mediaContext: LayoutMediaContext | null | undefined,
  marginContext: MarginContextLike | null | undefined,
): LayoutMediaContext | null {
  if (!mediaContext) return extractMediaContext(marginContext);
  const snap = extractMediaClassificationSnapshot({ mediaContext, marginContext });
  return {
    ...mediaContext,
    mediaKind: snap.mediaKind ?? mediaContext.mediaKind,
    ...(snap.mediaShape ? { mediaShape: snap.mediaShape } : {}),
    ...(snap.centerHoleNoPrintMm !== null ? { centerHoleNoPrintMm: snap.centerHoleNoPrintMm } : {}),
    ...(snap.mediaCode ? { mediaCode: snap.mediaCode } : {}),
  };
}

const CONTINUOUS_STRIP_MEDIA_SET: ReadonlySet<string> = new Set([
  "tape",
  "flexible",
  "fabric",
  "ribbon",
  "self_laminating",
]);

/**
 * Returns true when `style` can physically be used on the device described by `deviceInfo`.
 * Returns true when `deviceInfo` is null (no device selected or generic printer).
 */
export function isStyleSupportedByDevice(
  style: LayoutStyleSpec | null | undefined,
  deviceInfo: DeviceSupportedMediaInfo | null | undefined,
): boolean {
  if (!style || !deviceInfo) return true;
  const compat = style.compatibility ?? DEFAULT_LAYOUT_COMPAT[style.id] ?? null;
  if (!compat) return true;

  if (style.id === "heat_shrink" && !deviceInfo.supportsHeatShrink) return false;
  if (style.id === "pvc_tube" && !deviceInfo.supportsPvcTube) return false;

  const allowed = Array.isArray(compat.media_kinds) ? compat.media_kinds : [];
  if (
    allowed.length > 0 &&
    !allowed.some((k) => deviceInfo.mediaKinds.has(k as UnifiedTemplateMediaKind))
  ) {
    return false;
  }

  if (
    deviceInfo.maxWidthMm !== null &&
    typeof compat.min_width_mm === "number" &&
    Number.isFinite(compat.min_width_mm) &&
    deviceInfo.maxWidthMm + 1e-6 < compat.min_width_mm
  ) {
    return false;
  }

  return true;
}

/** Convenience wrapper that resolves device capabilities from any host/margin/media source. */
export function resolveLayoutDeviceMedia(
  source: DeviceSupportedMediaSource,
): DeviceSupportedMediaInfo | null {
  return resolveDeviceSupportedMedia(source);
}

export function styleMediaCompatibility(
  style: LayoutStyleSpec | null | undefined,
  mediaContext: LayoutMediaContext | null | undefined,
): LayoutMediaCompatibilityResult {
  if (!style || !mediaContext) return { compatible: true, reason: "" };
  const compat = style.compatibility ?? DEFAULT_LAYOUT_COMPAT[style.id] ?? null;
  if (!compat) return { compatible: true, reason: "" };

  const allowed = Array.isArray(compat.media_kinds) ? compat.media_kinds : [];
  const kind = mediaContext.mediaKind || "";
  if (allowed.length > 0 && kind && !allowed.includes(kind)) {
    if (allowed.length === 1 && allowed[0] === "flag") {
      return { compatible: false, reason: t("uLayout.compat.flagOnly") };
    }
    if (allowed.length === 1 && allowed[0] === "tube") {
      return {
        compatible: false,
        reason:
          style.id === "pvc_tube"
            ? t("uLayout.compat.pvcOnly")
            : t("uLayout.compat.heatShrinkOnly"),
      };
    }
    const singleOnlyKey: Readonly<Record<string, string>> = {
      wristband: "uLayout.compat.wristbandOnly",
      price_tag: "uLayout.compat.priceTagOnly",
      glasses: "uLayout.compat.glassesOnly",
      self_expiring: "uLayout.compat.expiringOnly",
      die_cut_oval: "uLayout.compat.ovalOnly",
    };
    if (allowed.length === 1 && allowed[0] && singleOnlyKey[allowed[0]]) {
      return {
        compatible: false,
        reason: t(singleOnlyKey[allowed[0]] ?? "uLayout.compat.notCurrent"),
      };
    }
    if (allowed.every((item) => item === "die_cut_round" || item === "cd_dvd")) {
      return {
        compatible: false,
        reason:
          style.id === "cd_dvd_label" ? t("uLayout.compat.cdOnly") : t("uLayout.compat.roundOnly"),
      };
    }
    if (
      allowed.every((item) => item === "folder" || item === "tape") &&
      style.id === "folder_index"
    ) {
      return { compatible: false, reason: t("uLayout.compat.folderOnly") };
    }
    if (
      allowed.every(
        (item) =>
          item === "die_cut" ||
          item === "die_cut_round" ||
          item === "die_cut_oval" ||
          item === "cd_dvd",
      )
    ) {
      return { compatible: false, reason: t("uLayout.compat.dieCutOnly") };
    }
    if (allowed.every((item) => CONTINUOUS_STRIP_MEDIA_SET.has(item))) {
      return { compatible: false, reason: t("uLayout.compat.needContinuous") };
    }
    if (allowed.includes("tape") && allowed.includes("die_cut")) {
      return { compatible: false, reason: t("uLayout.compat.needRegular") };
    }
    const byLoadedKey: Readonly<Record<string, string>> = {
      flag: "uLayout.compat.notFlag",
      tube: "uLayout.compat.notTube",
      ribbon: "uLayout.compat.notRibbon",
      self_laminating: "uLayout.compat.notSelfLam",
      die_cut: "uLayout.compat.notDieCut",
      die_cut_round: "uLayout.compat.notDieCut",
      die_cut_oval: "uLayout.compat.notOval",
      cd_dvd: "uLayout.compat.notCd",
      wristband: "uLayout.compat.notWristband",
      price_tag: "uLayout.compat.notPriceTag",
      glasses: "uLayout.compat.notGlasses",
      self_expiring: "uLayout.compat.notExpiring",
      folder: "uLayout.compat.notFolder",
    };
    return {
      compatible: false,
      reason: t(byLoadedKey[kind] ?? "uLayout.compat.notCurrent"),
    };
  }

  const widthMm = mediaContext.widthMm;
  if (typeof widthMm === "number" && Number.isFinite(widthMm) && widthMm > 0) {
    if (typeof compat.min_width_mm === "number" && widthMm + 1e-6 < compat.min_width_mm) {
      return {
        compatible: false,
        reason: t("uLayout.compat.minWidth", { width: compat.min_width_mm }),
      };
    }
    if (typeof compat.max_width_mm === "number" && widthMm - 1e-6 > compat.max_width_mm) {
      return {
        compatible: false,
        reason: t("uLayout.compat.maxWidth", { width: compat.max_width_mm }),
      };
    }
  }
  return { compatible: true, reason: "" };
}

/**
 * Returns the ordered dedicated style IDs for a loaded specialty supply, or an empty list
 * when offline or loaded with ordinary tape / rectangular die-cut media.
 */
export function preferredSpecialtyStyleIds(
  mediaContext: LayoutMediaContext | null | undefined,
): readonly string[] {
  if (!mediaContext?.mediaKind) return [];
  switch (mediaContext.mediaKind) {
    case "cd_dvd":
      return ["cd_dvd_label", "round_label"];
    case "die_cut_round":
      return mediaContext.centerHoleNoPrintMm || mediaContext.mediaCode === "58dia"
        ? ["cd_dvd_label", "round_label"]
        : ["round_label"];
    case "die_cut_oval":
      return ["oval_label"];
    case "wristband":
      return ["wristband"];
    case "price_tag":
      return ["price_tag"];
    case "glasses":
      return ["glasses_tag"];
    case "self_expiring":
      return ["self_expiring"];
    case "folder":
      return ["folder_index"];
    case "flag":
      return ["diecut_flag"];
    case "self_laminating":
      return ["self_laminating"];
    case "tube":
      return mediaContext.adapter === "brother_raster" && mediaContext.mediaType === 0x12
        ? ["pvc_tube", "heat_shrink"]
        : ["heat_shrink", "pvc_tube"];
    case "ribbon":
      return ["ribbon_repeat"];
    default:
      return [];
  }
}

/**
 * Sorts styles so that when a specialty supply is loaded, its matching compatible dedicated
 * layout(s) appear first (pulling their category group first in "all" view), followed by other
 * compatible styles and then incompatible styles. Ordinary media keeps the original catalog order.
 */
export function prioritizeStylesForLoadedMedia(
  styles: readonly LayoutStyleSpec[],
  mediaContext: LayoutMediaContext | null | undefined,
): LayoutStyleSpec[] {
  const preferred = preferredSpecialtyStyleIds(mediaContext);
  if (preferred.length === 0) return [...styles];

  const rankOf = (style: LayoutStyleSpec): number => {
    const compat = styleMediaCompatibility(style, mediaContext).compatible;
    if (!compat) return 200;
    const prefIdx = preferred.indexOf(style.id);
    if (prefIdx >= 0) return prefIdx;
    return 100;
  };

  return styles
    .map((style, index) => ({ style, index, rank: rankOf(style) }))
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map((entry) => entry.style);
}
