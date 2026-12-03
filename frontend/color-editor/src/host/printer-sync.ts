import type { Vc500wDeviceResolution, Vc500wPrintMode } from "../model/index.ts";
import type {
  ColorCapabilityKind,
  PrinterSummaryProjection,
  RollMediaKind,
} from "../store/index.ts";
import type { PrinterSummary } from "./bridge.ts";

/**
 * Single canonical mapping between print preference mode ("vivid" | "color")
 * and backend PrintMode values ("vivid" | "standard").
 */
export function mapPrintPrefModeToBackend(mode: Vc500wPrintMode | string): string {
  return mode === "color" ? "standard" : mode;
}

export function mapBackendModeToPrintPref(mode: string): Vc500wPrintMode {
  return mode === "vivid" ? "vivid" : "color";
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asFiniteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function parseColorCapability(value: unknown): ColorCapabilityKind {
  if (
    value === "monochrome_1bit" ||
    value === "bicolor_black_red" ||
    value === "full_color_rgb24"
  ) {
    return value;
  }
  return "unknown";
}

function parseRollMediaKind(
  raw: PrinterSummary,
  caps: Record<string, unknown> | null,
): RollMediaKind {
  const direct = raw.roll_media_kind ?? caps?.roll_media_kind;
  if (direct === "dk_2251_bicolor" || direct === "dk_2205_mono") {
    return direct;
  }
  const loaded = asRecord(caps?.loaded_media);
  if (loaded?.two_color_detected === true) {
    return "dk_2251_bicolor";
  }
  return "unknown";
}

export function projectPrinterSummary(raw: PrinterSummary): PrinterSummaryProjection {
  const caps = asRecord(raw.capabilities);
  const loaded = asRecord(caps?.loaded_media);
  const loadedRoll = asRecord(caps?.loaded_roll);
  const supply = asRecord(raw.supply);
  const deviceState = asRecord(caps?.device_state);

  const colorCapability = parseColorCapability(raw.color_capability ?? caps?.color_capability);
  const enabled = raw.enabled !== false;
  const status = typeof raw.status === "string" ? raw.status : undefined;
  const agentBusy = status === "agent_busy";
  const online =
    enabled &&
    (status !== undefined
      ? status === "ready" || status === "port_ready" || status === "busy" || agentBusy
      : raw.online === true);
  const busy = status === "busy" || deviceState?.category === "busy" || raw.busy === true;

  const mediaWidthMm =
    asFiniteNumber(loadedRoll?.nominal_width_mm) ??
    asFiniteNumber(loaded?.width_mm) ??
    asFiniteNumber(raw.tape_width_mm) ??
    asFiniteNumber(supply?.width_mm) ??
    asFiniteNumber(raw.media_width_mm);

  const remainCandidate =
    asFiniteNumber(caps?.remain) ??
    asFiniteNumber(caps?.media_remain_percent) ??
    asFiniteNumber(loaded?.remain_percent) ??
    asFiniteNumber(raw.media_remain_percent);
  const mediaRemainPercent =
    remainCandidate !== null && remainCandidate >= 0 && remainCandidate <= 100
      ? Math.round(remainCandidate)
      : null;

  const mediaRemainInches =
    asFiniteNumber(loadedRoll?.remain_inches) ??
    asFiniteNumber(caps?.remain_inches) ??
    asFiniteNumber(supply?.remain_inches);
  const lowMediaWarning =
    loadedRoll?.low_media_warning === true ||
    caps?.low_media_warning === true ||
    supply?.low_media_warning === true;

  const rollMediaConfirmable =
    raw.roll_media_confirmable === true ||
    (raw.adapter === "brother_ql" &&
      loaded?.two_color_capable === true &&
      loaded?.kind === "continuous" &&
      loaded?.matched_code === "62" &&
      loaded?.two_color_detected !== true);

  const mediaTypeRaw =
    loadedRoll?.part_number ??
    loaded?.matched_code ??
    loaded?.kind ??
    supply?.kind_name ??
    supply?.kind ??
    raw.media_type ??
    null;
  const mediaType =
    typeof mediaTypeRaw === "string" && mediaTypeRaw.length > 0 ? mediaTypeRaw : null;

  const dynamicGeometry =
    raw.dynamic_geometry === true ||
    caps?.dynamic_geometry === true ||
    colorCapability === "full_color_rgb24";

  return {
    id: raw.id,
    name: raw.name,
    model: typeof raw.model === "string" ? raw.model : undefined,
    colorCapability,
    online,
    mediaWidthMm,
    mediaRemainPercent,
    mediaRemainInches,
    lowMediaWarning,
    mediaType,
    rollMediaKind: parseRollMediaKind(raw, caps),
    rollMediaConfirmable,
    busy,
    agentBusy,
    dynamicGeometry,
  };
}

export interface Vc500wCapabilitiesLike {
  readonly color_capability?: string;
  readonly modes: readonly {
    readonly id?: string;
    readonly head_dpi: number;
    readonly feed_dpi: number;
    readonly dynamic_geometry?: boolean;
    readonly color_capability?: string;
  }[];
}

export function extractVc500wResolution(
  capabilities: Vc500wCapabilitiesLike,
  preferredMode?: string,
): Vc500wDeviceResolution | null {
  if (
    capabilities.color_capability !== "full_color_rgb24" &&
    !capabilities.modes.some((m) => m.dynamic_geometry || m.color_capability === "full_color_rgb24")
  ) {
    return null;
  }
  const normalizedTarget = preferredMode ? mapPrintPrefModeToBackend(preferredMode) : undefined;
  const matched =
    capabilities.modes.find((m) => m.id === preferredMode) ??
    capabilities.modes.find((m) => m.id === normalizedTarget) ??
    capabilities.modes.find((m) => m.id === "vivid") ??
    capabilities.modes[0];
  if (!matched || matched.head_dpi <= 0 || matched.feed_dpi <= 0) {
    return null;
  }
  return {
    crosswebDpi: matched.head_dpi,
    lpi: matched.feed_dpi,
  };
}
