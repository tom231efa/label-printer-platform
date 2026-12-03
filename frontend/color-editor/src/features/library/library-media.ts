import {
  extractMediaClassificationSnapshot,
  type UnifiedTemplateMediaKind,
} from "../../assets/unified-catalog.ts";

/** Ordered supply choices exposed in the Template Library supply ("耗材") filter. */
export const TEMPLATE_MEDIA_FILTER_OPTIONS: readonly UnifiedTemplateMediaKind[] = Object.freeze([
  "tape",
  "die_cut",
  "die_cut_round",
  "cd_dvd",
  "die_cut_oval",
  "flag",
  "tube",
  "self_laminating",
  "fabric",
  "ribbon",
  "wristband",
  "price_tag",
  "glasses",
  "self_expiring",
  "folder",
]);

export interface TemplateMediaContext {
  readonly loadedMediaKind: string | null;
  readonly loadedMediaShape: string | null;
  readonly hasCenterHole: boolean;
}

export interface TemplateMediaContextSource {
  readonly mediaContext?: {
    readonly adapter?: string | null;
    readonly mediaKind?: string | null;
    readonly mediaType?: number | null;
    readonly mediaShape?: string | null;
    readonly centerHoleNoPrintMm?: number | null;
    readonly mediaCode?: string | null;
  } | null;
  readonly marginContext?: unknown;
  readonly capabilities?: unknown;
  readonly activeProfile?: unknown;
}

/**
 * Extracts active supply kind, physical shape, and center-hole flag for Template Library
 * supply-gated filtering from host media/margin/capability snapshots using the single shared
 * media classifier.
 */
export function extractTemplateMediaContext(
  source: TemplateMediaContextSource,
): TemplateMediaContext {
  const snap = extractMediaClassificationSnapshot(source);
  return {
    loadedMediaKind: snap.mediaKind,
    loadedMediaShape: snap.mediaShape,
    hasCenterHole: snap.hasCenterHole,
  };
}
