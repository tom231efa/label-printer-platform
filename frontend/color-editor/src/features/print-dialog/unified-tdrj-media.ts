/**
 * Brother TD/RJ media sensing, continuous-margin eligibility (S-06), and
 * raw/preset tiling checks (S-11), mirroring `src/print_profiles_tdrj.rs` and
 * `src/print_profiles_tiling.rs`.
 */
import { type PrintModeProfile, printSettingsBrother } from "../../shared-mono/index.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

function asRec(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

/**
 * Decodes a 127B TD/RJ media block or 132B `ESC i U w 01` command and returns:
 * - `true` when the block describes continuous media (`sensorMode === "continuous"` with zero length),
 * - `false` when it describes die-cut or black-mark media (including wire-zero fixed-length blocks),
 * - `null` when empty or unparseable.
 */
export function parseTdrjRawMediaContinuous(
  mediaBlockBase64: string | null | undefined,
): boolean | null {
  if (typeof mediaBlockBase64 !== "string" || !mediaBlockBase64.trim()) return null;
  const parsed = printSettingsBrother.parseTdrjMediaBlockBase64(mediaBlockBase64);
  if (!parsed) return null;
  return (
    parsed.sensorMode === "continuous" && parsed.lengthMm === 0 && parsed.printableLengthDots === 0
  );
}

function isProfileFixedOrNonContinuous(
  profile: PrintModeProfile | null | undefined,
): boolean | null {
  const rec = asRec(profile);
  if (!rec) return null;
  if (typeof rec.media_shape === "string") {
    return rec.media_shape !== "continuous";
  }
  if (rec.label_length_mm != null) return true;
  if (
    typeof profile?.min_length_dots === "number" &&
    Number.isFinite(profile.min_length_dots) &&
    profile.min_length_dots > 0 &&
    profile.min_length_dots === profile.max_length_dots
  ) {
    return true;
  }
  return null;
}

function isLoadedMediaNonContinuous(
  capabilities: UnifiedPrintCapabilities | null,
  printer: UnifiedPrintPrinter | null,
): boolean {
  const loaded = asRec(capabilities?.loaded_media ?? asRec(printer?.capabilities)?.loaded_media);
  const kind = typeof loaded?.kind === "string" ? loaded.kind : "";
  return kind === "die_cut" || kind === "black_mark";
}

function lookupTdrjPresetContinuous(
  capabilities: UnifiedPrintCapabilities | null,
  code: string | null | undefined,
): boolean | null {
  if (!code || code === "custom" || code === "raw") return null;
  const values = capabilities?.fields?.media_code?.values;
  if (!Array.isArray(values)) return null;
  const item = asRec(values.find((entry) => asRec(entry)?.code === code));
  if (!item) return null;
  if (typeof item.sensor_mode === "string") return item.sensor_mode === "continuous";
  if (typeof item.kind === "string") return item.kind === "continuous";
  if (typeof item.shape === "string") return item.shape === "continuous";
  if (typeof item.length_mm === "number" && item.length_mm > 0) return false;
  return null;
}

/** True when the TD/RJ printer supports continuous margin (either directly or via `continuous_max`). */
export function isTdrjMarginAvailable(capabilities: UnifiedPrintCapabilities | null): boolean {
  const field = capabilities?.fields?.margin_mm;
  if (!field) return false;
  if (field.supported) return true;
  return (
    typeof field.continuous_max === "number" &&
    Number.isFinite(field.continuous_max) &&
    field.continuous_max > 0
  );
}

/**
 * Determines whether the selected TD/RJ media is continuous (editable feed margin)
 * versus die-cut / black-mark (fixed 0 mm margin, `media_shape === "rectangular"`).
 */
export function isTdrjContinuousMedia(
  capabilities: UnifiedPrintCapabilities,
  settings: Partial<UnifiedPrintDraftSettings>,
  profile: PrintModeProfile | null,
): boolean {
  const rawCode = settings.media_code ?? capabilities.default_settings?.media_code ?? null;
  const code = typeof rawCode === "string" ? rawCode : null;
  if (code === "custom") {
    return (settings.media_sense ?? "continuous") === "continuous";
  }
  if (code === "raw") {
    const rawCont = parseTdrjRawMediaContinuous(settings.media_block_base64);
    if (rawCont !== null) return rawCont;
    const profNonCont = isProfileFixedOrNonContinuous(profile);
    if (profNonCont !== null) return !profNonCont;
    return false;
  }
  const presetCont = lookupTdrjPresetContinuous(capabilities, code);
  if (presetCont !== null) return presetCont;
  const profNonCont = isProfileFixedOrNonContinuous(profile);
  if (profNonCont !== null) return !profNonCont;
  return Boolean(capabilities.fields?.margin_mm?.supported);
}

/** Evaluates TD/RJ tiling eligibility across custom, raw paper block, preset, and profile states. */
export function isTdrjTilingAllowed(params: {
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly settings: Partial<UnifiedPrintDraftSettings> | null;
}): boolean {
  const { printer, capabilities, profile, settings } = params;
  const rawCode = settings?.media_code ?? capabilities?.default_settings?.media_code ?? null;
  const code = typeof rawCode === "string" ? rawCode : null;
  if (code === "custom") {
    return (settings?.media_sense ?? "continuous") === "continuous";
  }
  if (code === "raw") {
    const rawCont = parseTdrjRawMediaContinuous(settings?.media_block_base64);
    if (rawCont !== null) return rawCont;
    const profNonCont = isProfileFixedOrNonContinuous(profile);
    if (profNonCont !== null) return !profNonCont;
    return !isLoadedMediaNonContinuous(capabilities, printer);
  }
  const presetCont = lookupTdrjPresetContinuous(capabilities, code);
  if (presetCont !== null) return presetCont;
  const profNonCont = isProfileFixedOrNonContinuous(profile);
  if (profNonCont !== null) return !profNonCont;
  if (!code && isLoadedMediaNonContinuous(capabilities, printer)) return false;
  return true;
}
