import type { PrintModeProfile } from "../../shared-mono/index.ts";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintDraftSettings,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";
import { isTdrjTilingAllowed } from "./unified-tdrj-media.ts";

const BROTHER_DISALLOWED_TILING = new Set([0x11, 0x13, 0x17]);
const EPSON_DISALLOWED_TILING = new Set([
  82, 84, 85, 86, 87, 88, 96, 97, 98, 112, 113, 114, 115, 116, 117, 118, 151,
]);

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export interface TilingSupportVerdict {
  readonly supported: boolean;
  readonly reasonKey: string | null;
  readonly rawReason: string;
}

/** Mirrors backend `src/print_profiles_tiling.rs::tiling_support` across all 8 adapters. */
export function evaluateTilingSupport(params: {
  readonly printer: UnifiedPrintPrinter | null;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly settings: Partial<UnifiedPrintDraftSettings> | null;
}): TilingSupportVerdict {
  const { printer, capabilities, profile, settings } = params;
  const adapter = capabilities?.adapter || printer?.adapter || "";

  if (capabilities?.fields?.tiling?.supported === false) {
    const rawReason = capabilities.fields.tiling.reason ?? "";
    return {
      supported: false,
      reasonKey: rawReason ? null : "uPrint.tile.unsupported",
      rawReason,
    };
  }
  if (adapter === "brother_vc500w") {
    return { supported: false, reasonKey: "uPrint.tile.noVc500w", rawReason: "" };
  }
  if (adapter === "brother_raster") {
    const rawCaps = asRecord(printer?.capabilities);
    if (Number(rawCaps?.media_length_mm) > 0) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    const kind =
      settings?.expected_media_type ??
      (Number.isInteger(rawCaps?.media_type) ? Number(rawCaps?.media_type) : null);
    if (kind === 0x11 || kind === 0x17) {
      return { supported: false, reasonKey: "uPrint.tile.noTube", rawReason: "" };
    }
    if (kind !== null && BROTHER_DISALLOWED_TILING.has(kind)) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    if (
      profile &&
      Number.isFinite(profile.min_length_dots) &&
      profile.min_length_dots > 0 &&
      profile.min_length_dots === profile.max_length_dots
    ) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    return { supported: true, reasonKey: null, rawReason: "" };
  }

  if (adapter === "brother_ql" || adapter === "brother_ql2") {
    const profileRec = asRecord(profile);
    if (
      (profileRec?.media_shape && profileRec.media_shape !== "continuous") ||
      profileRec?.label_length_mm != null
    ) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    const code =
      settings?.media_code ||
      (typeof profileRec?.media_code === "string" ? profileRec.media_code : null);
    const values = capabilities?.fields?.media_code?.values;
    if (code && Array.isArray(values)) {
      const itemRec = asRecord(values.find((entry) => asRecord(entry)?.code === code));
      if (
        itemRec &&
        ((itemRec.kind && itemRec.kind !== "continuous") ||
          (itemRec.shape && itemRec.shape !== "continuous"))
      ) {
        return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
      }
    }
    const loaded = asRecord(
      capabilities?.loaded_media ?? asRecord(printer?.capabilities)?.loaded_media,
    );
    if (!code && (loaded?.shape === "die_cut" || loaded?.kind === "die_cut")) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    return { supported: true, reasonKey: null, rawReason: "" };
  }

  if (adapter === "brother_fbpl") {
    const sense =
      settings?.media_sense ??
      (typeof capabilities?.default_settings?.media_sense === "string"
        ? capabilities.default_settings.media_sense
        : null);
    if (sense && sense !== "continuous") {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    return { supported: true, reasonKey: null, rawReason: "" };
  }

  if (adapter === "brother_tdrj") {
    if (!isTdrjTilingAllowed({ printer, capabilities, profile, settings })) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    return { supported: true, reasonKey: null, rawReason: "" };
  }

  if (adapter === "epson_labelworks") {
    const rawCaps = asRecord(printer?.capabilities);
    const proOpt = Number(asRecord(rawCaps?.raw_fields)?.PRO_OPT || 0);
    if ((proOpt & 0x80) !== 0) {
      return { supported: false, reasonKey: "uPrint.tile.noDieCut", rawReason: "" };
    }
    const kind =
      settings?.expected_media_type ??
      (Number.isInteger(rawCaps?.media_type) ? Number(rawCaps?.media_type) : null);
    if (kind != null && EPSON_DISALLOWED_TILING.has(kind)) {
      const isTube = kind === 82 || (kind >= 112 && kind <= 118);
      return {
        supported: false,
        reasonKey: isTube ? "uPrint.tile.noTube" : "uPrint.tile.noDieCut",
        rawReason: "",
      };
    }
    return { supported: true, reasonKey: null, rawReason: "" };
  }

  return { supported: true, reasonKey: null, rawReason: "" };
}
