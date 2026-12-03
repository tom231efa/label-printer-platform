/**
 * Pure tiling geometry bounds and default-dimension helpers for `TileSelectModal`
 * and `useUnifiedPrintState` (UF-15).
 */
import { t } from "../../i18n/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import type { UnifiedTilingState } from "./unified-print-types.ts";

function floorTenthMm(mm: number): number {
  if (!Number.isFinite(mm) || mm <= 0) return 1;
  return Math.max(1, Math.floor(mm * 10 + 1e-6) / 10);
}

function ceilTenthMm(mm: number): number {
  if (!Number.isFinite(mm) || mm <= 0) return 1;
  return Math.max(1, Math.ceil(mm * 10 - 1e-6) / 10);
}

function mmToDots(mm: number, dpi: number): number {
  return Math.max(1, Math.round((mm / 25.4) * dpi));
}

/**
 * Computes the maximum tile height in mm (floored to 0.1 mm) guaranteed to rasterize
 * at or below `profile.printable_height_points`.
 */
export function computeSafePrintableHeightMm(
  profile: PrintModeProfile | null | undefined,
): number | null {
  if (
    !profile ||
    typeof profile.printable_height_points !== "number" ||
    profile.printable_height_points <= 0 ||
    typeof profile.head_dpi !== "number" ||
    profile.head_dpi <= 0
  ) {
    return null;
  }
  return floorTenthMm((profile.printable_height_points * 25.4) / profile.head_dpi);
}

/**
 * Computes safe default single-tile width & height (never rounding up above printable height).
 */
export function computeDefaultTileDimensions(
  docWidthMm: number,
  docHeightMm: number,
  profile?: PrintModeProfile | null,
): { readonly width_mm: number; readonly height_mm: number } {
  const safeMaxH = computeSafePrintableHeightMm(profile);
  const rawH = floorTenthMm(docHeightMm);
  const height_mm = safeMaxH !== null ? Math.min(rawH, safeMaxH) : rawH;

  let width_mm = Math.max(10, floorTenthMm(docWidthMm));
  const feedDpi = profile?.feed_dpi || profile?.head_dpi || 0;
  if (profile && feedDpi > 0) {
    if (typeof profile.min_length_dots === "number" && profile.min_length_dots > 0) {
      const minW = ceilTenthMm((profile.min_length_dots * 25.4) / feedDpi);
      if (width_mm < minW) width_mm = minW;
    }
    if (typeof profile.max_length_dots === "number" && profile.max_length_dots > 0) {
      const maxW = floorTenthMm((profile.max_length_dots * 25.4) / feedDpi);
      if (width_mm > maxW) width_mm = maxW;
    }
  }
  return { width_mm, height_mm };
}

export interface TileDimensionValidation {
  readonly error: string | null;
  readonly heightExceedsPrintable: boolean;
}

/**
 * Validates tile width & height against the active print profile's head height and feed-length
 * limits before allowing the user to confirm in `TileSelectModal`.
 */
export function validateTileDimensions(
  draft: Pick<UnifiedTilingState, "enabled" | "width_mm" | "height_mm" | "overlap_mm">,
  profile: PrintModeProfile | null | undefined,
): TileDimensionValidation {
  if (!draft.enabled) return { error: null, heightExceedsPrintable: false };
  if (
    !Number.isFinite(draft.width_mm) ||
    draft.width_mm <= 0 ||
    !Number.isFinite(draft.height_mm) ||
    draft.height_mm <= 0 ||
    !Number.isFinite(draft.overlap_mm) ||
    draft.overlap_mm < 0 ||
    draft.overlap_mm >= draft.width_mm ||
    draft.overlap_mm >= draft.height_mm
  ) {
    return { error: t("uPrint.err.settingsInvalid"), heightExceedsPrintable: false };
  }
  if (!profile) return { error: null, heightExceedsPrintable: false };

  const safeMaxH = computeSafePrintableHeightMm(profile);
  if (safeMaxH !== null && profile.head_dpi > 0) {
    const heightDots = mmToDots(draft.height_mm, profile.head_dpi);
    if (heightDots > profile.printable_height_points) {
      return {
        error: t("uPrint.tile.heightExceeds", { max: safeMaxH }),
        heightExceedsPrintable: true,
      };
    }
  }

  const feedDpi = profile.feed_dpi || profile.head_dpi || 0;
  if (feedDpi > 0) {
    const widthDots = mmToDots(draft.width_mm, feedDpi);
    if (
      typeof profile.min_length_dots === "number" &&
      profile.min_length_dots > 0 &&
      widthDots < profile.min_length_dots
    ) {
      const minW = ceilTenthMm((profile.min_length_dots * 25.4) / feedDpi);
      return {
        error: t("uPrint.tile.widthTooSmall", { min: minW }),
        heightExceedsPrintable: false,
      };
    }
    if (
      typeof profile.max_length_dots === "number" &&
      profile.max_length_dots > 0 &&
      widthDots > profile.max_length_dots
    ) {
      const maxW = floorTenthMm((profile.max_length_dots * 25.4) / feedDpi);
      return {
        error: t("uPrint.tile.widthTooLarge", { max: maxW }),
        heightExceedsPrintable: false,
      };
    }
  }

  return { error: null, heightExceedsPrintable: false };
}
