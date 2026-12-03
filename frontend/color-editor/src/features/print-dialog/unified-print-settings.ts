/**
 * Adapter-aware print settings initialization, coordination, validation, serialization,
 * and diagnostic warning evaluation across all 8 device families.
 */
import { mapPrintPrefModeToBackend } from "../../host/printer-sync.ts";
import type { UnifiedPrintSettingsPayload } from "../../host/unified-host-types.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import {
  applyDocumentPrintSettingsToDraft,
  type DeriveDocumentPrintDraftOptions,
  deriveDocumentPrintDraftPatch,
  documentPrintSettingsKey,
} from "./unified-document-print-settings.ts";
import {
  type ResolvedEffectivePrintSettings,
  type ResolveEffectivePrintSettingsInput,
  resolveEffectivePrintSettings,
} from "./unified-effective-print-settings.ts";
import {
  normalizeDieCutOffsetsForCapabilities,
  serializeDieCutOffsetsForEpson,
  validateDieCutOffsets,
} from "./unified-epson-die-cut.ts";
import {
  normalizePrePrintCutForCapabilities,
  serializePrePrintCutForEpson,
  validatePrePrintCut,
} from "./unified-epson-precut.ts";
import {
  adaptPrintSettingsSafe,
  asRecord,
  coordinatePrintSettingsSafe,
  printSettings,
  toMonoCapabilities,
  toMonoSettings,
} from "./unified-mono-adapters.ts";
import { isNoMediaLoaded } from "./unified-print-devices.ts";
import { isBicolorPrintActive, resolveActiveProfile } from "./unified-print-diagnostics.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";
import { isTdrjContinuousMedia, isTdrjMarginAvailable } from "./unified-tdrj-media.ts";

export {
  buildUnifiedSourceRef,
  type DeviceDiagnosticItem,
  evaluateDeviceDiagnostics,
  evaluateRollConfirmInfo,
  isBicolorCapableDevice,
  isBicolorPrintActive,
  isPreviewErrorRetryable,
  isVc500wAdapter,
  type RollConfirmInfo,
  resolveActiveProfile,
  type UnifiedSourceRef,
} from "./unified-print-diagnostics.ts";
export { buildMatchDesignPayload } from "./unified-print-match.ts";
export {
  applyDocumentPrintSettingsToDraft,
  type DeriveDocumentPrintDraftOptions,
  deriveDocumentPrintDraftPatch,
  documentPrintSettingsKey,
  type ResolvedEffectivePrintSettings,
  type ResolveEffectivePrintSettingsInput,
  resolveEffectivePrintSettings,
};

export const DEFAULT_UNIFIED_DRAFT_SETTINGS: UnifiedPrintDraftSettings = {
  mode: "default",
  density: null,
  cut_mode: "each_label",
  cut_every_n: null,
  cut_first_group_n: null,
  cut_at_end: null,
  half_cut: false,
  half_cut_continuous: false,
  half_cut_error_detection: false,
  drop_stop: false,
  chain_print: false,
  special_tape_no_cut: false,
  margin_mm: null,
  mirror: false,
  reverse_order: false,
  collate: false,
  expected_media_type: null,
  acknowledge_media_recommendations: false,
  media_code: null,
  media_sense: null,
  label_width_mm: null,
  label_length_mm: null,
  gap_mm: null,
  gap_offset_mm: null,
  media_block_base64: null,
  custom_record: null,
  speed_ips: null,
  thermal_mode: null,
  fbpl_quality: null,
  post_print: null,
  backfeed_after_cut: false,
  rfid_media: false,
  peeler: false,
  wait_sec: null,
  rotate_180: false,
  two_color: false,
  bicolor_dither: false,
  brightness: 0,
  color_balance: [0, 0, 0],
  die_cut_width_offset: null,
  die_cut_length_offset: null,
  pre_print_cut: true,
};

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, Math.round(n)));
}

function clampColorBalance(value: unknown): readonly [number, number, number] {
  if (!Array.isArray(value) || value.length !== 3) return [0, 0, 0];
  return [clampInt(value[0], -3, 3, 0), clampInt(value[1], -3, 3, 0), clampInt(value[2], -3, 3, 0)];
}

export function buildInitialDraftSettings(
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  doc: UnifiedDocument,
  savedSettings?: Partial<UnifiedPrintDraftSettings> | null,
): UnifiedPrintDraftSettings {
  const base: UnifiedPrintDraftSettings = {
    ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
    ...(capabilities?.default_settings
      ? (capabilities.default_settings as Partial<UnifiedPrintDraftSettings>)
      : {}),
    ...(savedSettings ?? {}),
  };

  if (!capabilities?.native) {
    return applyDocumentPrintSettingsToDraft(
      {
        ...base,
        die_cut_width_offset: null,
        die_cut_length_offset: null,
        pre_print_cut: true,
      },
      doc,
      printer,
      capabilities,
    );
  }

  if (capabilities.adapter === "brother_vc500w") {
    const docPatch = deriveDocumentPrintDraftPatch(doc, printer, capabilities, {
      syncCanvasGeometry: false,
    });
    return {
      ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
      ...docPatch,
      cut_mode: "each_label",
      collate: true,
      mirror: false,
    };
  }

  const adapted = adaptPrintSettingsSafe(base, capabilities);

  const merged: UnifiedPrintDraftSettings = {
    ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
    ...adapted,
    speed_ips: adapted.speed_ips != null ? String(adapted.speed_ips) : null,
    brightness: 0,
    color_balance: [0, 0, 0],
    two_color: false,
    bicolor_dither: Boolean(savedSettings?.bicolor_dither),
  };

  if (capabilities.adapter === "brother_fbpl") {
    if (!Number.isFinite(merged.label_width_mm)) merged.label_width_mm = doc.canvas.width_mm;
    if (!Number.isFinite(merged.label_length_mm)) merged.label_length_mm = doc.canvas.height_mm;
  }

  if (capabilities.adapter === "brother_tdrj" && merged.media_code === "custom") {
    if (!Number.isFinite(merged.label_width_mm)) merged.label_width_mm = doc.canvas.height_mm;
    if (merged.media_sense !== "continuous" && !Number.isFinite(merged.label_length_mm)) {
      merged.label_length_mm = doc.canvas.width_mm;
    }
  }

  if (merged.expected_media_type === 0 && isNoMediaLoaded(printer, capabilities)) {
    merged.expected_media_type = null;
  }

  // Sync expected_media_type to the device's loaded media when caller did not explicitly choose auto/override.
  if (
    (capabilities.adapter === "brother_raster" || capabilities.adapter === "epson_labelworks") &&
    savedSettings?.expected_media_type === undefined &&
    merged.expected_media_type === null &&
    !isNoMediaLoaded(printer, capabilities)
  ) {
    const loadedType = capabilities.loaded_media?.media_type;
    const allowedValues = capabilities.fields?.expected_media_type?.values;
    if (
      typeof loadedType === "number" &&
      Number.isInteger(loadedType) &&
      Array.isArray(allowedValues) &&
      allowedValues.some((entry) => Number(asRecord(entry)?.value) === loadedType)
    ) {
      merged.expected_media_type = loadedType;
    }
  }

  const coordinated = coordinateDraftSettings(merged, printer, capabilities, doc);
  const profile = resolveActiveProfile(capabilities, coordinated);
  const withDocSettings = applyDocumentPrintSettingsToDraft(
    coordinated,
    doc,
    printer,
    capabilities,
    {
      profile,
      preserveNonNoneBicolorCutMode: false,
      syncCanvasGeometry: true,
    },
  );
  return withDocSettings === coordinated
    ? coordinated
    : coordinateDraftSettings(withDocSettings, printer, capabilities, doc);
}

export function coordinateDraftSettings(
  draft: UnifiedPrintDraftSettings,
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  doc: UnifiedDocument,
  changedField?: string,
): UnifiedPrintDraftSettings {
  if (!capabilities?.native) {
    return {
      ...draft,
      die_cut_width_offset: null,
      die_cut_length_offset: null,
      pre_print_cut: true,
    };
  }

  if (capabilities.adapter === "brother_vc500w") {
    const modeValues = Array.isArray(capabilities.fields?.mode?.values)
      ? capabilities.fields.mode.values.filter((v): v is string => typeof v === "string")
      : ["vivid", "standard"];
    const mappedMode = mapPrintPrefModeToBackend(draft.mode || "vivid");
    return {
      ...draft,
      mode: modeValues.includes(mappedMode) ? mappedMode : (modeValues[0] ?? "vivid"),
      cut_mode: "each_label",
      cut_every_n: null,
      cut_first_group_n: null,
      half_cut: Boolean(draft.half_cut),
      collate: true,
      mirror: false,
      reverse_order: false,
      margin_mm: null,
      density: null,
      two_color: false,
      bicolor_dither: false,
      brightness: clampInt(draft.brightness, -3, 3, 0),
      color_balance: clampColorBalance(draft.color_balance),
      die_cut_width_offset: null,
      die_cut_length_offset: null,
      pre_print_cut: true,
    };
  }

  const coordinated = coordinatePrintSettingsSafe(draft, capabilities, changedField);

  const next: UnifiedPrintDraftSettings = {
    ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
    ...draft,
    ...coordinated,
    speed_ips:
      coordinated.speed_ips != null
        ? String(coordinated.speed_ips)
        : draft.speed_ips != null
          ? String(draft.speed_ips)
          : null,
  };

  if (capabilities.adapter === "brother_ql" || capabilities.adapter === "brother_ql2") {
    const bicolor = isBicolorPrintActive(doc, printer, capabilities);
    next.two_color = bicolor;
    next.bicolor_dither = bicolor ? Boolean(draft.bicolor_dither) : false;
    if (bicolor) {
      const twoColorModes = capabilities.fields?.two_color_modes?.values;
      const allowed = Array.isArray(twoColorModes)
        ? twoColorModes.filter((v): v is string => typeof v === "string")
        : [];
      if (allowed.length > 0 && !allowed.includes(next.mode)) {
        next.mode = allowed[0] ?? "standard";
      } else if (allowed.length === 0) {
        next.mode = "standard";
      }
      if (!capabilities.fields?.media_code?.locked) {
        next.media_code = "62";
      }
    }
  } else {
    next.two_color = false;
    next.bicolor_dither = false;
  }

  if (
    next.cut_mode !== "every_n" ||
    !next.cut_every_n ||
    (next.cut_first_group_n != null &&
      (next.cut_first_group_n < 1 || next.cut_first_group_n >= next.cut_every_n))
  ) {
    next.cut_first_group_n = null;
  }

  Object.assign(next, normalizeDieCutOffsetsForCapabilities(next, capabilities));
  Object.assign(next, normalizePrePrintCutForCapabilities(next, capabilities));
  return next;
}

/**
 * Serializes `UnifiedPrintDraftSettings` into a strict backend `PrintSettings` JSON object
 * containing ONLY fields accepted by the active adapter (`#[serde(deny_unknown_fields)]`).
 */
export function serializeSettingsForBackend(
  draft: UnifiedPrintDraftSettings,
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  doc: UnifiedDocument,
  options?: { readonly tiled?: boolean },
): UnifiedPrintSettingsPayload {
  if (!capabilities?.native) return {};
  const adapter = capabilities.adapter;
  const fields = capabilities.fields ?? {};
  const effective = resolveEffectivePrintSettings({
    doc,
    draft,
    printer,
    capabilities,
    tiled: options?.tiled,
  });

  if (adapter === "brother_vc500w") {
    return {
      mode: effective.mode,
      cut_mode: "each_label",
      half_cut: effective.halfCut,
      collate: true,
      brightness: effective.brightness,
      color_balance: [...effective.colorBalance] as [number, number, number],
    };
  }

  const out: {
    -readonly [K in keyof UnifiedPrintSettingsPayload]: UnifiedPrintSettingsPayload[K];
  } = {
    mode: effective.mode,
    cut_mode: effective.cutMode,
    mirror: effective.backendMirror,
    reverse_order: Boolean(fields.reverse_order?.supported !== false && draft.reverse_order),
    collate: Boolean(fields.collate?.supported !== false && draft.collate),
  };

  if (
    draft.cut_mode === "every_n" &&
    typeof draft.cut_every_n === "number" &&
    Number.isInteger(draft.cut_every_n)
  ) {
    const everyN = draft.cut_every_n;
    const firstN = draft.cut_first_group_n;
    out.cut_every_n = everyN;
    if (
      (adapter === "brother_raster" || adapter === "epson_labelworks") &&
      typeof firstN === "number" &&
      Number.isInteger(firstN) &&
      firstN >= 1 &&
      firstN < everyN
    ) {
      out.cut_first_group_n = firstN;
    }
  }

  // An acknowledgement left over from another medium is not sent where it does not apply.
  const acknowledgesMedia =
    draft.acknowledge_media_recommendations &&
    fields.acknowledge_media_recommendations?.supported !== false;

  if (adapter === "brother_raster") {
    if (draft.expected_media_type !== null) out.expected_media_type = draft.expected_media_type;
    if (fields.half_cut?.supported) out.half_cut = Boolean(draft.half_cut);
    if (fields.chain_print?.supported) out.chain_print = Boolean(draft.chain_print);
    if (fields.special_tape_no_cut?.supported) {
      out.special_tape_no_cut = Boolean(draft.special_tape_no_cut);
    }
    if (fields.margin_mm?.supported && draft.margin_mm !== null) out.margin_mm = draft.margin_mm;
    if (acknowledgesMedia) out.acknowledge_media_recommendations = true;
    return out;
  }

  if (adapter === "epson_labelworks") {
    if (fields.density?.supported && draft.density !== null) out.density = draft.density;
    if (draft.expected_media_type !== null) out.expected_media_type = draft.expected_media_type;
    if (fields.half_cut?.supported) out.half_cut = Boolean(draft.half_cut);
    if (fields.half_cut_continuous?.supported) {
      out.half_cut_continuous = Boolean(draft.half_cut_continuous);
    }
    if (fields.half_cut_error_detection?.supported) {
      out.half_cut_error_detection = Boolean(draft.half_cut_error_detection);
    }
    if (fields.drop_stop?.supported) out.drop_stop = Boolean(draft.drop_stop);
    Object.assign(out, serializeDieCutOffsetsForEpson(draft, capabilities));
    Object.assign(out, serializePrePrintCutForEpson(draft, capabilities));
    if (acknowledgesMedia) out.acknowledge_media_recommendations = true;
    return out;
  }

  if (adapter === "brother_ql" || adapter === "brother_ql2") {
    if (draft.media_code) out.media_code = draft.media_code;
    if (fields.cut_mode?.supported === false) {
      out.cut_mode = "none";
      delete out.cut_every_n;
    } else if (fields.cut_at_end?.supported && typeof draft.cut_at_end === "boolean") {
      out.cut_at_end = draft.cut_at_end;
    }
    const qlActiveProfile = resolveActiveProfile(capabilities, draft);
    const qlDieCut =
      qlActiveProfile?.media_shape !== "continuous" && qlActiveProfile?.label_length_mm != null;
    const qlMarginSupported =
      Boolean(fields.margin_mm?.supported) ||
      (typeof fields.margin_mm?.continuous_max === "number" &&
        fields.margin_mm.continuous_max > (fields.margin_mm.continuous_min ?? 0));
    if (qlMarginSupported && !qlDieCut && draft.margin_mm !== null) {
      out.margin_mm = draft.margin_mm;
    }
    if (adapter === "brother_ql2") {
      if (fields.density?.supported && draft.density !== null) out.density = draft.density;
      if (
        fields.custom_record?.supported &&
        draft.custom_record &&
        draft.custom_record.length > 0
      ) {
        out.custom_record = draft.custom_record;
      }
    }
    if (isBicolorPrintActive(doc, printer, capabilities)) {
      out.two_color = true;
      out.bicolor_dither = Boolean(draft.bicolor_dither);
    }
    return out;
  }

  if (adapter === "brother_tdrj") {
    if (!fields.mode?.supported) out.mode = "standard";
    if (draft.media_code) out.media_code = draft.media_code;
    if (fields.cut_mode?.supported === false) {
      out.cut_mode = "none";
      delete out.cut_every_n;
    }
    if (draft.media_code === "custom" && fields.label_width_mm?.supported !== false) {
      if (draft.media_sense) out.media_sense = draft.media_sense;
      if (draft.label_width_mm !== null) out.label_width_mm = draft.label_width_mm;
      if (draft.media_sense !== "continuous") {
        if (draft.label_length_mm !== null) out.label_length_mm = draft.label_length_mm;
        if (draft.gap_mm !== null) out.gap_mm = draft.gap_mm;
        if (draft.media_sense === "black_mark" && draft.gap_offset_mm !== null) {
          out.gap_offset_mm = draft.gap_offset_mm;
        }
      }
    } else if (draft.media_code === "raw" && draft.media_block_base64) {
      out.media_block_base64 = draft.media_block_base64;
    }
    if (
      out.cut_mode !== "none" &&
      fields.cut_at_end?.supported &&
      typeof draft.cut_at_end === "boolean"
    ) {
      out.cut_at_end = draft.cut_at_end;
    }
    if (fields.peeler?.supported) out.peeler = Boolean(draft.peeler);
    if (fields.wait_sec?.supported && draft.wait_sec !== null) out.wait_sec = draft.wait_sec;
    if (fields.rotate_180?.supported) out.rotate_180 = Boolean(draft.rotate_180);
    if (isTdrjMarginAvailable(capabilities) && draft.margin_mm !== null) {
      const activeProfile = resolveActiveProfile(capabilities, draft);
      if (isTdrjContinuousMedia(capabilities, draft, activeProfile)) {
        out.margin_mm = draft.margin_mm;
      }
    }
    return out;
  }

  if (adapter === "brother_fbpl") {
    out.mode = "standard";
    if (draft.label_width_mm !== null) out.label_width_mm = draft.label_width_mm;
    if (draft.label_length_mm !== null) out.label_length_mm = draft.label_length_mm;
    if (draft.media_sense) out.media_sense = draft.media_sense;
    if (draft.media_sense && draft.media_sense !== "continuous") {
      if (draft.gap_mm !== null) out.gap_mm = draft.gap_mm;
      if (draft.gap_offset_mm !== null) out.gap_offset_mm = draft.gap_offset_mm;
    }
    if (draft.speed_ips !== null && String(draft.speed_ips).length > 0) {
      out.speed_ips = String(draft.speed_ips);
    }
    if (fields.density?.supported && draft.density !== null) out.density = draft.density;
    if (fields.thermal_mode?.supported && draft.thermal_mode) out.thermal_mode = draft.thermal_mode;
    if (fields.fbpl_quality?.supported && draft.fbpl_quality) out.fbpl_quality = draft.fbpl_quality;
    if (draft.post_print) out.post_print = draft.post_print;
    const cutterPost = draft.post_print === "full_cutter" || draft.post_print === "partial_cutter";
    if (!cutterPost) {
      out.cut_mode = "none";
      delete out.cut_every_n;
    }
    if (draft.post_print === "full_cutter" && fields.backfeed_after_cut?.supported) {
      out.backfeed_after_cut = Boolean(draft.backfeed_after_cut);
    }
    if (fields.rfid_media?.supported) out.rfid_media = Boolean(draft.rfid_media);
    if (fields.rotate_180?.supported) out.rotate_180 = Boolean(draft.rotate_180);
    return out;
  }

  return out;
}

export function validateDraftSettings(
  draft: UnifiedPrintDraftSettings,
  printer: UnifiedPrintPrinter | null,
  capabilities: UnifiedPrintCapabilities | null,
  doc: UnifiedDocument,
): readonly string[] {
  if (!capabilities?.native) return [];
  const errors: string[] = [];

  if (capabilities.adapter === "brother_vc500w") {
    if (draft.brightness < -3 || draft.brightness > 3) errors.push("VC500W_BRIGHTNESS_RANGE");
    if (draft.color_balance.some((v) => v < -3 || v > 3)) errors.push("VC500W_BALANCE_RANGE");
    return errors;
  }

  const dieCutErrors = validateDieCutOffsets(draft, capabilities);
  errors.push(...dieCutErrors);
  const preCutErrors = validatePrePrintCut(draft, capabilities);
  errors.push(...preCutErrors);
  const serialized = serializeSettingsForBackend(draft, printer, capabilities, doc);
  const forLegacyValidation: Record<string, unknown> = { ...serialized };
  delete forLegacyValidation.two_color;
  delete forLegacyValidation.bicolor_dither;
  delete forLegacyValidation.brightness;
  delete forLegacyValidation.color_balance;
  try {
    printSettings.validatePrintSettings(
      toMonoSettings(forLegacyValidation),
      toMonoCapabilities(capabilities),
      { requireAcknowledgement: true },
    );
  } catch (error) {
    if (error instanceof Error && error.message) {
      const dupDieCut =
        dieCutErrors.length > 0 &&
        (error.message.includes("模切对齐偏移") || error.message.includes("模切标签对齐"));
      const dupPreCut = preCutErrors.length > 0 && error.message.includes("打印前裁切");
      if (!dupDieCut && !dupPreCut && !errors.includes(error.message)) errors.push(error.message);
    }
  }
  return errors;
}
