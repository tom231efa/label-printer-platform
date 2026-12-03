export type ShellLayoutTier = "wide" | "standard" | "compact" | "narrow";

export interface ShellResponsivePolicy {
  readonly tier: ShellLayoutTier;
  /** Priority 1: Asset library drawer floats over left edge instead of squeezing canvas. */
  readonly leftDrawerOverlay: boolean;
  /** Priority 2: Layers panel auto-collapses and opens as an overlay over canvas. */
  readonly layersOverlay: boolean;
  /** Priority 3: Inspector panel auto-collapses and opens as an overlay over canvas. */
  readonly inspectorOverlay: boolean;
}

/**
 * Container inline-size breakpoints (`.shell` width = viewport minus 68px navigation rail):
 * - >= 1440px (1920@100% = 1852px): wide — all three panes can dock while keeping canvas >= 1056px.
 * - 1100..1439px (1440@100% = 1372px, 1280@100% & 1920@150% = 1212px): standard —
 *   Priority 1: asset drawer floats so canvas stays >= 704px even when browsing assets.
 * - 860..1099px (1440@150% = 892px): compact —
 *   Priority 2: layers auto-collapses to overlay; inspector stays docked (canvas >= 616px).
 * - < 860px (1280@150% = 785px): narrow —
 *   Priority 3: inspector also auto-collapses to overlay, mutually exclusive with layers/drawer (canvas = 785px).
 */
export const SHELL_WIDE_MIN_PX = 1440;
export const SHELL_STANDARD_MIN_PX = 1100;
export const SHELL_COMPACT_MIN_PX = 860;

export function resolveShellResponsivePolicy(shellWidthPx: number): ShellResponsivePolicy {
  if (!Number.isFinite(shellWidthPx) || shellWidthPx <= 0 || shellWidthPx >= SHELL_WIDE_MIN_PX) {
    return {
      tier: "wide",
      leftDrawerOverlay: false,
      layersOverlay: false,
      inspectorOverlay: false,
    };
  }
  if (shellWidthPx >= SHELL_STANDARD_MIN_PX) {
    return {
      tier: "standard",
      leftDrawerOverlay: true,
      layersOverlay: false,
      inspectorOverlay: false,
    };
  }
  if (shellWidthPx >= SHELL_COMPACT_MIN_PX) {
    return {
      tier: "compact",
      leftDrawerOverlay: true,
      layersOverlay: true,
      inspectorOverlay: false,
    };
  }
  return {
    tier: "narrow",
    leftDrawerOverlay: true,
    layersOverlay: true,
    inspectorOverlay: true,
  };
}
