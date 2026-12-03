/**
 * Builds `POST /api/print/match-design` request payloads matching `src/design_match.rs::Requirements`
 * (`#[serde(deny_unknown_fields)]`), carrying the document's effective label shape, color mode,
 * RFID requirements, media family, and cross-device-safe print constraints.
 */
import type { MatchDesignFamily, MatchDesignRequest } from "../../host/unified-host-types.ts";
import {
  type LabelShape,
  resolveEffectiveLabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import { collectUnifiedContentHints } from "./unified-mono-adapters.ts";
import type { UnifiedPrintCapabilities, UnifiedPrintDraftSettings } from "./unified-print-types.ts";

function resolveExpectedMediaFamily(
  mediaType: number | null,
  adapter: string | undefined,
): MatchDesignFamily {
  if (mediaType === 146 || mediaType === 21) return "ribbon";
  if (mediaType === 150 || mediaType === 4) return "iron_on";
  if (
    (adapter === "brother_raster" && (mediaType === 0x11 || mediaType === 0x17)) ||
    (adapter === "epson_labelworks" &&
      mediaType !== null &&
      (mediaType === 82 || (mediaType >= 112 && mediaType <= 118)))
  ) {
    return "tube";
  }
  if (adapter === "brother_raster" && mediaType === 0x13) return "flag";
  if (
    (adapter === "brother_raster" && mediaType === 0x16) ||
    (adapter === "epson_labelworks" && mediaType === 16)
  ) {
    return "self_laminating";
  }
  if (adapter === "epson_labelworks" && mediaType === 17) return "folder";
  if (adapter === "epson_labelworks" && mediaType === 1) return "transfer";
  if (adapter === "epson_labelworks" && mediaType === 147) return "magnetic";
  return "ordinary";
}

function resolveFamilyFromManualSelection(
  sel: UnifiedDocument["canvas"]["media_selection"],
): MatchDesignFamily | null {
  if (sel?.mode !== "manual" || sel.custom) return null;
  if (sel.kind === "tube" || sel.kind === "pvc_tube") return "tube";
  if (sel.kind === "flag") return "flag";
  if (sel.kind === "ribbon") return "ribbon";
  if (sel.kind === "iron_on") return "iron_on";
  if (sel.kind === "self_laminating") return "self_laminating";
  if (sel.kind === "folder") return "folder";
  if (sel.kind === "transfer") return "transfer";
  if (sel.kind === "magnetic") return "magnetic";
  if (sel.media_type != null) {
    return resolveExpectedMediaFamily(sel.media_type, sel.adapter);
  }
  return "ordinary";
}

function hasRfidKeepoutZone(shape: LabelShape | null): boolean {
  return Boolean(shape?.keepout_zones?.some((zone) => zone.kind === "rfid_inlay"));
}

export function buildMatchDesignPayload(
  doc: UnifiedDocument,
  capabilities: UnifiedPrintCapabilities | null,
  draft: UnifiedPrintDraftSettings,
  resolvedLabelShape?: LabelShape | null,
): MatchDesignRequest {
  const isPortrait = doc.canvas.orientation === "portrait";
  const lengthMm = Number((isPortrait ? doc.canvas.height_mm : doc.canvas.width_mm).toFixed(2));
  const heightMm = Number((isPortrait ? doc.canvas.width_mm : doc.canvas.height_mm).toFixed(2));

  const effectiveLabelShape: LabelShape | null =
    resolvedLabelShape !== undefined
      ? resolvedLabelShape
      : resolveEffectiveLabelShape({
          profile: null,
          documentShape: doc.canvas.label_shape,
        }).shape;

  const requireRfid = Boolean(draft.rfid_media) || hasRfidKeepoutZone(effectiveLabelShape);

  // Leave `family` omitted when full_color, an explicit document shape, or RFID is requested so
  // backend `Requirements::effective_family()` uses `Family::Any` across all 7 native adapters.
  const manualFamily = resolveFamilyFromManualSelection(doc.canvas.media_selection);
  const family: MatchDesignFamily | undefined =
    doc.color_mode === "full_color" || effectiveLabelShape !== null || requireRfid
      ? undefined
      : (manualFamily ??
        resolveExpectedMediaFamily(draft.expected_media_type, capabilities?.adapter));

  // Do not carry the currently selected (possibly mismatched) device's speed/quality mode,
  // default cut mode, or loaded tape width into cross-device matching: mode names are
  // adapter-specific (e.g. Epson variable-speed models reject "standard" while QL/VC-500W
  // reject "fast"), so `mode: null` lets backend `print_configuration` pick per candidate.
  const defaultCutMode = capabilities?.default_settings?.cut_mode ?? null;
  const crossDeviceCutMode =
    !draft.cut_mode ||
    (defaultCutMode !== null && draft.cut_mode === defaultCutMode) ||
    (defaultCutMode === null && draft.cut_mode === "each_label")
      ? null
      : draft.cut_mode;

  const rawMargin = draft.margin_mm;
  const feedMarginMm =
    typeof rawMargin === "number" &&
    Number.isFinite(rawMargin) &&
    rawMargin >= 0 &&
    rawMargin <= 500 &&
    2 * rawMargin < lengthMm
      ? rawMargin
      : null;

  return {
    length_mm: lengthMm,
    height_mm: heightMm,
    feed_margin_mm: feedMarginMm,
    tape_width_mm: null,
    ...(family !== undefined ? { family } : {}),
    ...(effectiveLabelShape
      ? {
          media_shape: effectiveLabelShape.kind,
          label_shape: effectiveLabelShape,
        }
      : {}),
    color_mode: doc.color_mode,
    require_rfid: requireRfid,
    mode: null,
    cut_mode: crossDeviceCutMode,
    cut_every_n: crossDeviceCutMode === "every_n" ? draft.cut_every_n : null,
    require_half_cut: Boolean(draft.half_cut),
    content: collectUnifiedContentHints(doc),
  };
}
