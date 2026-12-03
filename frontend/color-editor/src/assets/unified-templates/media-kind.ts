/**
 * Single source of truth for normalizing backend supply kinds, `LabelShapeKind` values,
 * and fallback device status media-type codes into canonical `UnifiedTemplateMediaKind`
 * values shared by:
 * - Layout wizard media compatibility (`features/layouts/layout-media-compat.ts`)
 * - Template library media filtering (`features/library/library-media.ts`)
 * - Built-in template catalog filtering (`assets/unified-templates/loader.ts`)
 *
 * Precedence: backend profile shape & supply kind always take priority ("device decides");
 * raw status media-type codes are only used as fallback when profile shape/kind are coarse
 * or absent.
 */
import { UNIFIED_TEMPLATE_MEDIA_KINDS, type UnifiedTemplateMediaKind } from "./types.ts";

const CANONICAL_MEDIA_KIND_SET: ReadonlySet<string> = new Set(UNIFIED_TEMPLATE_MEDIA_KINDS);
const COARSE_MEDIA_KINDS: ReadonlySet<string> = new Set(["tape", "die_cut"]);
const EMPTY_KIND_TOKENS: ReadonlySet<string> = new Set(["no_media", "unspecified", "unknown"]);

/**
 * Specific physical shapes (`LabelShapeKind`) that directly determine a dedicated supply kind
 * even when the raw `appearance.kind` or `loaded_media.kind` is coarse (`"die_cut"` / `"tape"`).
 */
const SPECIFIC_SHAPE_TO_MEDIA_KIND: Readonly<Record<string, UnifiedTemplateMediaKind>> =
  Object.freeze({
    oval: "die_cut_oval",
    wristband: "wristband",
    price_tag: "price_tag",
    glasses: "glasses",
    self_expiring: "self_expiring",
    flag: "flag",
    folder: "folder",
    self_laminating: "self_laminating",
    tube: "tube",
  });

/** Coarse physical shapes that distinguish continuous rolls vs rectangular/pre-cut labels. */
const COARSE_SHAPE_TO_MEDIA_KIND: Readonly<Record<string, UnifiedTemplateMediaKind>> =
  Object.freeze({
    continuous: "tape",
    rectangular: "die_cut",
    rectangle: "die_cut",
    rounded_rectangle: "die_cut",
    hang_tag: "die_cut",
    notched: "die_cut",
  });

export interface MediaKindClassificationInput {
  /** Backend `label_shape.kind`, `loaded_media.shape`, or `profile.media_shape`. */
  readonly shape?: unknown;
  /** Backend `appearance.kind`, `loaded_media.kind`, `supply.kind`, or selected filter kind. */
  readonly rawKind?: unknown;
  /** True when the medium has a center keepout hole (e.g. `center_hole.diameter_mm > 0` or `58dia`). */
  readonly hasCenterHole?: boolean;
  /** Printer adapter ID; used only for status-code fallback. */
  readonly adapter?: string | null;
  /** Raw status media-type byte/code; used only as fallback when profile shape/kind are absent/coarse. */
  readonly mediaType?: number | null;
}

export interface MediaContextLikeInput {
  readonly adapter?: string | null;
  readonly widthMm?: number | null;
  readonly lengthMm?: number | null;
  readonly mediaKind?: string | null;
  readonly mediaType?: number | null;
  readonly mediaShape?: string | null;
  readonly centerHoleNoPrintMm?: number | null;
  readonly mediaCode?: string | null;
}

export interface MediaClassificationSource {
  readonly mediaContext?: MediaContextLikeInput | null;
  readonly marginContext?: unknown;
  readonly capabilities?: unknown;
  readonly activeProfile?: unknown;
  readonly printer?: unknown;
}

export interface MediaClassificationSnapshot {
  readonly adapter: string;
  readonly mediaKind: UnifiedTemplateMediaKind | null;
  readonly mediaShape: string | null;
  readonly mediaType: number | null;
  readonly centerHoleNoPrintMm: number | null;
  readonly mediaCode: string | null;
  readonly hasCenterHole: boolean;
  readonly widthMm: number | null;
  readonly lengthMm: number | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asNonEmptyString(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function asPositiveNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

function asInt(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) ? value : null;
}

function isSpecificMediaKind(
  kind: UnifiedTemplateMediaKind | null,
): kind is UnifiedTemplateMediaKind {
  return kind !== null && !COARSE_MEDIA_KINDS.has(kind);
}

function classifyShape(
  rawShape: unknown,
  hasCenterHole: boolean,
): {
  readonly specific: UnifiedTemplateMediaKind | null;
  readonly coarse: UnifiedTemplateMediaKind | null;
  readonly normalizedShape: string | null;
} {
  const token = asNonEmptyString(rawShape)?.toLowerCase() ?? null;
  if (!token) return { specific: null, coarse: null, normalizedShape: null };
  if (token === "round") {
    return {
      specific: hasCenterHole ? "cd_dvd" : "die_cut_round",
      coarse: null,
      normalizedShape: "round",
    };
  }
  const specific = SPECIFIC_SHAPE_TO_MEDIA_KIND[token] ?? null;
  if (specific) return { specific, coarse: null, normalizedShape: token };
  const coarse = COARSE_SHAPE_TO_MEDIA_KIND[token] ?? null;
  return {
    specific: null,
    coarse,
    normalizedShape: token === "rectangle" ? "rectangular" : token,
  };
}

/** Normalizes a backend or filter raw supply kind token without shape or status-code fallback. */
export function normalizeRawMediaKind(
  rawKind: unknown,
  hasCenterHole = false,
): UnifiedTemplateMediaKind | null {
  const token = asNonEmptyString(rawKind)?.toLowerCase() ?? null;
  if (!token || EMPTY_KIND_TOKENS.has(token)) return null;
  if (token === "continuous") return "tape";
  if (token === "pvc_tube") return "tube";
  if (token === "die_cut_round") return hasCenterHole ? "cd_dvd" : "die_cut_round";
  if (CANONICAL_MEDIA_KIND_SET.has(token)) {
    return token as UnifiedTemplateMediaKind;
  }
  return null;
}

/**
 * Fallback classification from raw adapter + status `media_type` code when backend profile
 * shape and structured kind do not already identify a specific specialty medium.
 */
export function inferMediaKindFromStatusCode(
  adapter: string | null | undefined,
  mediaType: number | null | undefined,
  hasCenterHole = false,
): UnifiedTemplateMediaKind | null {
  const code = asInt(mediaType);
  if (code === null || !adapter) return null;
  if (adapter === "brother_raster") {
    if (code === 0x13) return "flag";
    if (code === 0x11 || code === 0x12 || code === 0x17) return "tube";
    if (code === 0x15) return "ribbon";
    if (code === 0x14) return "flexible";
    if (code === 0x04) return "fabric";
    if (code === 0x16) return "self_laminating";
    if (code === 0x01 || code === 0x03 || code === 0x09) return "tape";
  }
  if (adapter === "epson_labelworks") {
    if (code === 16) return "self_laminating";
    if (code === 17) return "folder";
    if (code === 82 || (code >= 112 && code <= 118)) return "tube";
    if (code === 96) return hasCenterHole ? "cd_dvd" : "die_cut_round";
    if (code === 97) return "die_cut_oval";
    if (code === 146) return "ribbon";
    if ((code >= 84 && code <= 88) || code === 98 || code === 151) return "die_cut";
    if (code === 150) return "fabric";
    if ([0, 1, 64, 80, 81, 83, 128, 145, 147, 148, 149].includes(code)) return "tape";
  }
  if (adapter === "brother_ql" || adapter === "brother_ql2") {
    if (code === 0x0a || code === 0x4a || code === 0x8a) return "tape";
    if (code === 0x0b || code === 0x0c || code === 0x4b || code === 0x8b) return "die_cut";
  }
  if (adapter === "brother_tdrj") {
    if (code === 0x0a || code === 0x4a) return "tape";
    if (code === 0x0b || code === 0x4b) return "die_cut";
  }
  return null;
}

/**
 * Classifies a loaded or selected supply into a canonical `UnifiedTemplateMediaKind`.
 *
 * Precedence:
 * 1. Specific backend profile shape (`round`+centerHole -> `cd_dvd`, `self_laminating`, `tube`, etc.)
 * 2. Specific backend supply kind (`pvc_tube` -> `tube`, `fabric`, `flexible`, `ribbon`, etc.)
 * 3. Center-hole flag when no conflicting specific kind/shape is present -> `cd_dvd`
 * 4. Specific status-code fallback (`adapter` + `mediaType`) when profile shape/kind are absent or coarse
 * 5. Coarse backend profile shape (`continuous` -> `tape`, `rectangular` -> `die_cut`) or coarse kind
 * 6. Coarse status-code fallback
 */
export function classifyMediaKind(
  input: MediaKindClassificationInput,
): UnifiedTemplateMediaKind | null {
  const hasCenterHole = Boolean(input.hasCenterHole);
  const shapeInfo = classifyShape(input.shape, hasCenterHole);
  if (shapeInfo.specific) return shapeInfo.specific;

  const normalizedKind = normalizeRawMediaKind(input.rawKind, hasCenterHole);
  if (isSpecificMediaKind(normalizedKind)) return normalizedKind;

  if (hasCenterHole) return "cd_dvd";

  const codeKind = inferMediaKindFromStatusCode(input.adapter, input.mediaType, hasCenterHole);
  if (isSpecificMediaKind(codeKind)) return codeKind;

  return shapeInfo.coarse ?? normalizedKind ?? codeKind ?? null;
}

function pickPreferredShape(candidates: readonly unknown[]): string | null {
  let firstCoarse: string | null = null;
  for (const raw of candidates) {
    const token = asNonEmptyString(raw);
    if (!token) continue;
    const { specific, normalizedShape } = classifyShape(token, false);
    if (specific && normalizedShape) return normalizedShape;
    if (firstCoarse === null && normalizedShape) firstCoarse = normalizedShape;
  }
  return firstCoarse;
}

export function pickPreferredRawKind(
  candidates: readonly unknown[],
  hasCenterHole: boolean,
): UnifiedTemplateMediaKind | null {
  let firstCoarse: UnifiedTemplateMediaKind | null = null;
  for (const raw of candidates) {
    const normalized = normalizeRawMediaKind(raw, hasCenterHole);
    if (!normalized) continue;
    if (isSpecificMediaKind(normalized)) return normalized;
    if (firstCoarse === null) firstCoarse = normalized;
  }
  return firstCoarse;
}

/**
 * Extracts and classifies the active supply metadata from any combination of host `mediaContext`,
 * `marginContext`, `capabilities`, `activeProfile`, and `printer` snapshots.
 */
export function extractMediaClassificationSnapshot(
  source: MediaClassificationSource,
): MediaClassificationSnapshot {
  const margin = asRecord(source.marginContext);
  const printer = asRecord(source.printer) ?? asRecord(margin?.printer);
  const caps = asRecord(source.capabilities) ?? asRecord(margin?.capabilities);
  const profile = asRecord(source.activeProfile) ?? asRecord(margin?.profile);
  const loaded = asRecord(caps?.loaded_media) ?? asRecord(margin?.loadedMedia);
  const supply = asRecord(printer?.supply);
  const appearance = asRecord(loaded?.appearance);
  const deviceLabelShape = asRecord(margin?.deviceLabelShape);
  const profileLabelShape = asRecord(profile?.label_shape);
  const effectiveShapeObj = deviceLabelShape ?? profileLabelShape;
  const mc = source.mediaContext ?? null;

  const adapter =
    asNonEmptyString(mc?.adapter) ??
    asNonEmptyString(caps?.adapter) ??
    asNonEmptyString(printer?.adapter) ??
    asNonEmptyString(margin?.adapter) ??
    "";

  const mediaCode =
    asNonEmptyString(mc?.mediaCode) ??
    asNonEmptyString(loaded?.matched_code) ??
    asNonEmptyString(profile?.media_code) ??
    null;

  const deviceHoleObj = asRecord(deviceLabelShape?.center_hole);
  const profileHoleObj = asRecord(profileLabelShape?.center_hole);
  const centerHoleNoPrintMm =
    asPositiveNumber(mc?.centerHoleNoPrintMm) ??
    asPositiveNumber(loaded?.center_hole_no_print_mm) ??
    asPositiveNumber(deviceHoleObj?.diameter_mm) ??
    asPositiveNumber(profileHoleObj?.diameter_mm) ??
    asPositiveNumber(profile?.center_hole_no_print_mm) ??
    null;

  const hasCenterHole = centerHoleNoPrintMm !== null || mediaCode === "58dia";

  const mediaShape = pickPreferredShape([
    effectiveShapeObj?.kind,
    profileLabelShape?.kind,
    loaded?.shape,
    mc?.mediaShape,
    profile?.media_shape,
  ]);

  const mediaType = asInt(mc?.mediaType) ?? asInt(loaded?.media_type) ?? null;

  const preferredRawKind = pickPreferredRawKind(
    [mc?.mediaKind, appearance?.kind, loaded?.media_kind, loaded?.kind, supply?.kind],
    hasCenterHole,
  );

  const mediaKind = classifyMediaKind({
    shape: mediaShape,
    rawKind: preferredRawKind,
    hasCenterHole,
    adapter,
    mediaType,
  });

  const widthMm =
    asPositiveNumber(mc?.widthMm) ??
    asPositiveNumber(loaded?.width_mm) ??
    asPositiveNumber(appearance?.width_mm) ??
    asPositiveNumber(supply?.width_mm) ??
    null;

  const lengthMm = asPositiveNumber(mc?.lengthMm) ?? asPositiveNumber(loaded?.length_mm) ?? null;

  return {
    adapter,
    mediaKind,
    mediaShape,
    mediaType,
    centerHoleNoPrintMm,
    mediaCode,
    hasCenterHole,
    widthMm,
    lengthMm,
  };
}

export interface DeviceSupportedMediaSource extends MediaClassificationSource {
  readonly adapter?: string | null;
}

export interface DeviceSupportedMediaInfo {
  readonly adapter: string;
  readonly mediaKinds: ReadonlySet<UnifiedTemplateMediaKind>;
  readonly supportsHeatShrink: boolean;
  readonly supportsPvcTube: boolean;
  readonly maxWidthMm: number | null;
}

const DEFAULT_MEDIA_KINDS_BY_ADAPTER: Readonly<
  Record<string, readonly UnifiedTemplateMediaKind[]>
> = Object.freeze({
  brother_raster: ["tape", "flexible", "fabric", "ribbon", "flag", "self_laminating", "tube"],
  epson_labelworks: [
    "tape",
    "fabric",
    "ribbon",
    "self_laminating",
    "tube",
    "die_cut",
    "die_cut_round",
    "die_cut_oval",
    "folder",
  ],
  brother_ql: ["tape", "die_cut", "die_cut_round", "cd_dvd"],
  brother_ql2: [
    "tape",
    "die_cut",
    "die_cut_round",
    "wristband",
    "price_tag",
    "glasses",
    "self_expiring",
  ],
  brother_tdrj: ["tape", "die_cut"],
  brother_fbpl: ["tape", "die_cut"],
  brother_vc500w: ["tape"],
});

/**
 * Resolves the canonical set of `UnifiedTemplateMediaKind` values a device model can physically
 * support, using backend capability choice lists (`fields.expected_media_type.values`,
 * `fields.media_code.values`, `fields.media_sense.values`) and `classifyMediaKind`.
 *
 * Returns `null` when no device is bound or for generic IPP / raw TCP printers (no filtering).
 */
export function resolveDeviceSupportedMedia(
  source: DeviceSupportedMediaSource,
): DeviceSupportedMediaInfo | null {
  const margin = asRecord(source.marginContext);
  const printer = asRecord(source.printer) ?? asRecord(margin?.printer);
  const caps = asRecord(source.capabilities) ?? asRecord(margin?.capabilities);
  const fields = asRecord(caps?.fields);
  const mc = source.mediaContext ?? null;

  const adapter =
    asNonEmptyString(source.adapter) ??
    asNonEmptyString(mc?.adapter) ??
    asNonEmptyString(caps?.adapter) ??
    asNonEmptyString(printer?.adapter) ??
    asNonEmptyString(margin?.adapter) ??
    "";

  if (!adapter || adapter === "ipp" || adapter === "raw_tcp") return null;
  const fallbackKinds = DEFAULT_MEDIA_KINDS_BY_ADAPTER[adapter];
  if (!fallbackKinds) return null;

  const kinds = new Set<UnifiedTemplateMediaKind>();
  let supportsHeatShrink = false;
  let supportsPvcTube = false;
  let maxWidthMm: number | null = null;
  let derivedFromFields = false;

  const trackWidth = (raw: unknown) => {
    const w = asPositiveNumber(raw);
    if (w !== null) maxWidthMm = maxWidthMm === null ? w : Math.max(maxWidthMm, w);
  };

  if (adapter === "brother_vc500w") {
    kinds.add("tape");
    maxWidthMm = 50;
    derivedFromFields = true;
  } else if (adapter === "brother_raster" || adapter === "epson_labelworks") {
    const expectedField = asRecord(fields?.expected_media_type);
    const values = Array.isArray(expectedField?.values) ? expectedField.values : [];
    const numericCodes: number[] = [];
    for (const entry of values) {
      const rec = asRecord(entry);
      const code = asInt(rec ? rec.value : entry);
      if (code !== null) numericCodes.push(code);
    }
    if (numericCodes.length > 0) {
      derivedFromFields = true;
      for (const code of numericCodes) {
        const classified = inferMediaKindFromStatusCode(adapter, code, false);
        if (classified) kinds.add(classified);
        if (adapter === "brother_raster") {
          if (code === 0x11 || code === 0x17) supportsHeatShrink = true;
          if (code === 0x12) supportsPvcTube = true;
        } else if (adapter === "epson_labelworks") {
          if (code === 82 || (code >= 112 && code <= 118)) supportsHeatShrink = true;
          if (code === 82) supportsPvcTube = true;
          // Epson TR=151 50 mm big-roll die-cut supports die-cut, cable self-lam, and tube sleeves.
          if (code === 151) {
            kinds.add("die_cut");
            kinds.add("tube");
            kinds.add("self_laminating");
            supportsHeatShrink = true;
            supportsPvcTube = true;
          }
        }
      }
      if (kinds.size === 0) kinds.add("tape");
    } else {
      for (const k of fallbackKinds) kinds.add(k);
      supportsHeatShrink = true;
      supportsPvcTube = true;
    }
  } else if (adapter === "brother_ql" || adapter === "brother_ql2" || adapter === "brother_tdrj") {
    const mediaCodeField = asRecord(fields?.media_code);
    const values = Array.isArray(mediaCodeField?.values) ? mediaCodeField.values : [];
    if (values.length > 0) {
      derivedFromFields = true;
      for (const entry of values) {
        const rec = asRecord(entry);
        if (!rec) continue;
        const code = asNonEmptyString(rec.code);
        const labelShape = asRecord(rec.label_shape);
        const holeObj = asRecord(labelShape?.center_hole);
        const hasCenterHole =
          asPositiveNumber(rec.center_hole_no_print_mm) !== null ||
          asPositiveNumber(holeObj?.diameter_mm) !== null ||
          code === "58dia";
        const classified = classifyMediaKind({
          shape: labelShape?.kind ?? rec.shape,
          rawKind: rec.kind,
          hasCenterHole,
          adapter,
        });
        if (classified) kinds.add(classified);
        trackWidth(rec.width_mm);
      }
    }
    if (!derivedFromFields && adapter === "brother_tdrj") {
      const senseField = asRecord(fields?.media_sense);
      const senses = Array.isArray(senseField?.values) ? senseField.values : [];
      if (senses.length > 0) {
        derivedFromFields = true;
        for (const s of senses) {
          if (s === "continuous") kinds.add("tape");
          else if (s === "gap" || s === "black_mark") kinds.add("die_cut");
        }
      }
    }
    if (kinds.size === 0) {
      for (const k of fallbackKinds) kinds.add(k);
    }
  } else if (adapter === "brother_fbpl") {
    const senseField = asRecord(fields?.media_sense);
    const senses = Array.isArray(senseField?.values) ? senseField.values : [];
    if (senses.length > 0) {
      derivedFromFields = true;
      for (const s of senses) {
        if (s === "continuous") kinds.add("tape");
        else if (s === "gap" || s === "black_mark") kinds.add("die_cut");
      }
    }
    if (kinds.size === 0) {
      for (const k of fallbackKinds) kinds.add(k);
    }
    const widthField = asRecord(fields?.label_width_mm);
    trackWidth(widthField?.max);
  }

  // When explicit field lists were absent, preserve the active loaded media kind if known.
  if (!derivedFromFields) {
    const loadedSnap = extractMediaClassificationSnapshot(source);
    if (loadedSnap.mediaKind) kinds.add(loadedSnap.mediaKind);
  }

  return {
    adapter,
    mediaKinds: kinds,
    supportsHeatShrink,
    supportsPvcTube,
    maxWidthMm,
  };
}
