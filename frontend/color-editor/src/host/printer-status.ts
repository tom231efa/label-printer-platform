/**
 * Single source of truth for printer usability filtering, canonical device state
 * classification, status wording, picker/dropdown sorting, and remaining supply formatting.
 *
 * Shared by both `src/app/` (top bar, device popover, status bar issues, cold-start picker)
 * and `src/features/print-dialog/` (device dropdown, diagnostics, supply remain badge).
 */
import { t } from "../i18n/index.ts";
import { type DisplayLengthUnit, formatDisplayLength } from "../model/index.ts";

const NATIVE_PRINTER_ADAPTERS = new Set([
  "brother_raster",
  "brother_ql",
  "brother_ql2",
  "brother_tdrj",
  "brother_fbpl",
  "brother_vc500w",
  "epson_labelworks",
]);

const POOL_PRINTER_ADAPTERS = new Set(["brother_raster", "epson_labelworks"]);

const GENERIC_STATE_LABELS = new Set(["就绪", "停机", "离线", "未知", "忙碌", "代理繁忙"]);

export interface PrinterStatusTarget {
  readonly id?: string;
  readonly name?: string;
  readonly adapter?: string;
  readonly status?: string;
  readonly enabled?: boolean;
  readonly online?: boolean;
  readonly busy?: boolean;
  readonly media_width_mm?: number | null;
  readonly tape_width_mm?: number | null;
  readonly color_capability?: string;
  readonly roll_media_kind?: string | null;
  readonly roll_media_confirmable?: boolean;
  readonly media_remain_percent?: number | null;
  readonly pool_ready?: boolean;
  readonly unsettled_jobs?: number;
  readonly last_error?: string | null;
  readonly supply?: unknown;
  readonly capabilities?: unknown;
}

export interface StructuredDeviceStateIssue {
  readonly code?: string;
  readonly label?: string;
  readonly severity?: string;
  readonly action?: string;
  readonly category?: string;
}

export interface StructuredDeviceState {
  readonly category?: string;
  readonly label?: string;
  readonly severity?: string;
  readonly blocking?: boolean;
  readonly recoverable_busy?: boolean;
  readonly issues?: readonly StructuredDeviceStateIssue[];
}

export type DeviceSemanticState =
  | "ready"
  | "busy"
  | "agent_busy"
  | "stopped"
  | "offline"
  | "unknown";

export type DeviceTopBarStatus = "ready" | "busy" | "offline" | "warning" | "none";

export type DeviceStatusTone = "good" | "busy" | "warn" | "bad" | "neutral";

export interface DeviceStatusTagInfo {
  readonly label: string;
  readonly tone: DeviceStatusTone;
}

export interface DeviceStateInfo {
  readonly state: DeviceSemanticState;
  readonly topBarStatus: DeviceTopBarStatus;
  readonly statusTone: DeviceStatusTone;
  readonly badgeLabel: string | null;
  readonly dropdownStatus: string;
  readonly reason: string | null;
  readonly blockingReason: string | null;
  readonly issueId: string | null;
  readonly issueMessage: string | null;
  readonly issueCategory?: string | null;
  readonly issueCode?: string | null;
  readonly issueAction?: string | null;
  readonly blocking: boolean;
}

export interface SupplyRemainingInfo {
  readonly summary: string;
  readonly remainText: string;
  readonly low: boolean;
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

function asNonEmptyString(value: unknown): string | null {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}

function firstFiniteNonNegative(values: readonly unknown[]): number | null {
  for (const v of values) {
    if (typeof v === "number" && Number.isFinite(v) && v >= 0) return v;
  }
  return null;
}

/** True when a printer uses one of the platform's native protocol adapters. */
export function isNativePrinterLike(printer: PrinterStatusTarget | null | undefined): boolean {
  if (!printer) return false;
  if (typeof printer.adapter === "string" && NATIVE_PRINTER_ADAPTERS.has(printer.adapter)) {
    return true;
  }
  return asRecord(printer.capabilities)?.native === true;
}

/** True when a printer is enabled and uses an adapter supported by the label editor and print dialog. */
export function isEditorUsablePrinter<T extends PrinterStatusTarget>(
  printer: T | null | undefined,
): printer is T {
  return Boolean(printer && printer.enabled !== false && printer.adapter !== "raw_tcp");
}

/** Excludes disabled and `raw_tcp` printers that cannot be used by the label editor (UF-09). */
export function filterEditorPrinters<T extends PrinterStatusTarget>(printers: readonly T[]): T[] {
  return printers.filter(isEditorUsablePrinter);
}

/** Extracts structured backend `device_state` from capabilities or cached printer summary. */
export function resolveStructuredDeviceState(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
): StructuredDeviceState | null {
  const fromCaps = asRecord(asRecord(capabilities)?.device_state);
  const fromPrinter = asRecord(asRecord(printer?.capabilities)?.device_state);
  const raw = fromCaps ?? fromPrinter;
  if (!raw) return null;
  const rawIssues = Array.isArray(raw.issues) ? raw.issues : [];
  const issues = rawIssues
    .map((item) => asRecord(item))
    .filter((item): item is Record<string, unknown> => item !== null)
    .map((item) => ({
      code: asNonEmptyString(item.code) ?? undefined,
      label: asNonEmptyString(item.label) ?? undefined,
      severity: asNonEmptyString(item.severity) ?? undefined,
      action: asNonEmptyString(item.action) ?? undefined,
      category: asNonEmptyString(item.category) ?? undefined,
    }));
  return {
    category: asNonEmptyString(raw.category) ?? undefined,
    label: asNonEmptyString(raw.label) ?? undefined,
    severity: asNonEmptyString(raw.severity) ?? undefined,
    blocking: raw.blocking === true,
    recoverable_busy: raw.recoverable_busy === true,
    issues,
  };
}

/** Returns true when the printer reports no media loaded (e.g. Brother PT/QL `no_media` / type 0 / absent roll). */
export function isPrinterNoMediaLoaded(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
  media?: unknown,
): boolean {
  const mediaRec = asRecord(media);
  const capObj = asRecord(capabilities);
  const printerCaps = asRecord(printer?.capabilities);
  const capMedia = asRecord(capObj?.loaded_media);
  const printerMedia = asRecord(printerCaps?.loaded_media);
  for (const entry of [mediaRec, capMedia, printerMedia]) {
    if (!entry) continue;
    if (entry.kind === "no_media") return true;
    if (entry.media_type === 0 && (entry.width_mm === 0 || entry.width_mm == null)) return true;
  }
  const capRoll = asRecord(capObj?.loaded_roll);
  const printerRoll = asRecord(printerCaps?.loaded_roll);
  if (capRoll?.present === false || printerRoll?.present === false) {
    return true;
  }
  const ds = resolveStructuredDeviceState(printer, capabilities);
  if (
    ds?.issues?.some(
      (issue) =>
        issue.code === "no_media" || issue.code === "tape_empty" || issue.code === "media_empty",
    )
  ) {
    return true;
  }
  return false;
}

function hasLowMediaWarning(printer: PrinterStatusTarget, capabilities?: unknown): boolean {
  const capObj = asRecord(capabilities);
  const capRoll = asRecord(capObj?.loaded_roll);
  const printerCaps = asRecord(printer.capabilities);
  const printerRoll = asRecord(printerCaps?.loaded_roll);
  const supply = asRecord(printer.supply);
  return (
    capObj?.low_media_warning === true ||
    capRoll?.low_media_warning === true ||
    printerCaps?.low_media_warning === true ||
    printerRoll?.low_media_warning === true ||
    supply?.low_media_warning === true
  );
}

function hasUnconfirmedBicolorRoll(printer: PrinterStatusTarget): boolean {
  const caps = asRecord(printer.capabilities);
  const loaded = asRecord(caps?.loaded_media);
  const rollKindRaw = printer.roll_media_kind ?? caps?.roll_media_kind;
  const rollKind =
    rollKindRaw === "dk_2251_bicolor" || rollKindRaw === "dk_2205_mono"
      ? rollKindRaw
      : loaded?.two_color_detected === true
        ? "dk_2251_bicolor"
        : "unknown";
  const confirmable =
    printer.roll_media_confirmable === true ||
    (printer.adapter === "brother_ql" &&
      loaded?.two_color_capable === true &&
      loaded?.kind === "continuous" &&
      loaded?.matched_code === "62" &&
      loaded?.two_color_detected !== true);
  return confirmable && rollKind === "unknown";
}

function extractPrimaryStopIssue(
  ds: StructuredDeviceState | null,
): StructuredDeviceStateIssue | null {
  const errorIssue = ds?.issues?.find(
    (issue) => issue.severity === "error" && issue.label && !GENERIC_STATE_LABELS.has(issue.label),
  );
  if (errorIssue) return errorIssue;
  return ds?.issues?.find((issue) => issue.label && !GENERIC_STATE_LABELS.has(issue.label)) ?? null;
}

function extractSpecificStopReason(
  printer: PrinterStatusTarget,
  ds: StructuredDeviceState | null,
  capabilities?: unknown,
  media?: unknown,
): string | null {
  const primaryIssue = extractPrimaryStopIssue(ds);
  if (primaryIssue?.label) return primaryIssue.label;

  if (ds?.label && !GENERIC_STATE_LABELS.has(ds.label)) return ds.label;

  const mediaRec = asRecord(media);
  const capObj = asRecord(capabilities);
  const printerCaps = asRecord(printer.capabilities);
  const loadedMedia = asRecord(capObj?.loaded_media) ?? asRecord(printerCaps?.loaded_media);
  const loadedRoll = asRecord(capObj?.loaded_roll) ?? asRecord(printerCaps?.loaded_roll);
  if (mediaRec?.kind === "no_media" || loadedMedia?.kind === "no_media") {
    const label =
      asNonEmptyString(mediaRec?.media_name) ?? asNonEmptyString(loadedMedia?.display_name);
    if (label) return label;
  }
  if (loadedRoll?.present === false) {
    const label = asNonEmptyString(loadedRoll.display_name);
    if (label) return label;
  }
  const lastError = asNonEmptyString(printer.last_error);
  if (lastError && lastError.length <= 16) return lastError;
  return null;
}

/**
 * Classifies a printer into canonical status semantics shared by the topbar trigger,
 * device popover, status-bar `!` issue drawer, and print-dialog pickers (UF-02).
 */
export function resolveDeviceStateInfo(
  printer: PrinterStatusTarget,
  capabilities?: unknown,
  media?: unknown,
): DeviceStateInfo {
  const ds = resolveStructuredDeviceState(printer, capabilities);
  const rawStatus = typeof printer.status === "string" ? printer.status.trim() : "";
  const noMedia = isPrinterNoMediaLoaded(printer, capabilities, media);

  if (
    printer.enabled === false ||
    rawStatus === "offline" ||
    rawStatus === "error" ||
    (rawStatus === "" && printer.online === false)
  ) {
    const label = t("uPrint.status.offline");
    return {
      state: "offline",
      topBarStatus: "offline",
      statusTone: "bad",
      badgeLabel: label,
      dropdownStatus: label,
      reason: null,
      blockingReason: null,
      issueId: "device-offline",
      issueMessage: t("uApp.device.issueOffline"),
      blocking: true,
    };
  }

  if (rawStatus === "stopped" || ds?.category === "stopped" || ds?.blocking === true || noMedia) {
    const primaryIssue = extractPrimaryStopIssue(ds);
    const specificReason = extractSpecificStopReason(printer, ds, capabilities, media);
    const reason = specificReason ?? (noMedia ? t("uPrint.warn.noMedia") : null);
    const blockingReason = reason ?? t("uPrint.status.stopped");
    return {
      state: "stopped",
      topBarStatus: "offline",
      statusTone: "warn",
      badgeLabel: t("uPrint.status.stopped"),
      dropdownStatus: blockingReason,
      reason,
      blockingReason,
      issueId: "device-stopped",
      issueMessage: reason
        ? t("uApp.device.issueStoppedReason", { reason })
        : t("uApp.device.issueStopped"),
      issueCategory: primaryIssue?.category ?? (noMedia ? "no_media" : null),
      issueCode: primaryIssue?.code ?? null,
      issueAction: primaryIssue?.action ?? null,
      blocking: true,
    };
  }

  if (rawStatus === "agent_busy") {
    const label = t("uPrint.status.agentBusy");
    return {
      state: "agent_busy",
      topBarStatus: "busy",
      statusTone: "busy",
      badgeLabel: label,
      dropdownStatus: label,
      reason: null,
      blockingReason: null,
      issueId: "device-agent-busy",
      issueMessage: t("uApp.device.issueAgentBusy"),
      blocking: false,
    };
  }

  if (rawStatus === "busy" || ds?.category === "busy" || printer.busy === true) {
    const label = t("uPrint.status.busy");
    return {
      state: "busy",
      topBarStatus: "busy",
      statusTone: "busy",
      badgeLabel: label,
      dropdownStatus: label,
      reason: null,
      blockingReason: null,
      issueId: "device-busy",
      issueMessage: t("uApp.device.issueBusy"),
      blocking: false,
    };
  }

  const isReadyStatus =
    rawStatus === "ready" ||
    rawStatus === "port_ready" ||
    (rawStatus === "" && printer.online === true);
  if (!isReadyStatus) {
    const label = t("uPrint.status.unknown");
    return {
      state: "unknown",
      topBarStatus: "warning",
      statusTone: "neutral",
      badgeLabel: label,
      dropdownStatus: label,
      reason: null,
      blockingReason: null,
      issueId: "device-unknown",
      issueMessage: t("uApp.device.issueUnknown"),
      blocking: true,
    };
  }

  const hasSoftWarning =
    hasLowMediaWarning(printer, capabilities) ||
    hasUnconfirmedBicolorRoll(printer) ||
    ds?.severity === "warn";
  return {
    state: "ready",
    topBarStatus: hasSoftWarning ? "warning" : "ready",
    statusTone: "good",
    badgeLabel: null,
    dropdownStatus: t("uPrint.status.ready"),
    reason: null,
    blockingReason: null,
    issueId: null,
    issueMessage: null,
    blocking: false,
  };
}

/** Resolves the single authoritative blocking reason for a stopped/faulted printer, or `null` when non-blocking. */
export function resolvePrinterBlockingReason(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
  media?: unknown,
): string | null {
  if (!printer) return null;
  return resolveDeviceStateInfo(printer, capabilities, media).blockingReason;
}

/** Concise status text shown in printer pickers (without parentheses). */
export function formatPrinterDropdownStatus(
  printer: PrinterStatusTarget,
  capabilities?: unknown,
  media?: unknown,
): string {
  return resolveDeviceStateInfo(printer, capabilities, media).dropdownStatus;
}

/** Status tag text and semantic color tone for device pickers and pool rows. */
export function resolvePrinterStatusTag(
  printer: PrinterStatusTarget,
  capabilities?: unknown,
  media?: unknown,
): DeviceStatusTagInfo {
  const info = resolveDeviceStateInfo(printer, capabilities, media);
  return { label: info.dropdownStatus, tone: info.statusTone };
}

function printerHasSortWarning(printer: PrinterStatusTarget): boolean {
  if (printer.last_error) return true;
  const ds = resolveStructuredDeviceState(printer);
  if (ds?.blocking || ds?.severity === "warn" || ds?.severity === "error") return true;
  if ((ds?.issues?.length ?? 0) > 0) return true;
  const caps = asRecord(printer.capabilities);
  if (Array.isArray(caps?.warnings) && caps.warnings.length > 0) return true;
  const loaded = asRecord(caps?.loaded_media);
  if (Array.isArray(loaded?.warnings) && loaded.warnings.length > 0) return true;
  if (isPrinterNoMediaLoaded(printer)) return true;
  if (hasLowMediaWarning(printer) || hasUnconfirmedBicolorRoll(printer)) return true;
  if (Number(printer.unsettled_jobs) > 0) return true;
  if (
    printer.pool_ready === false &&
    POOL_PRINTER_ADAPTERS.has(printer.adapter ?? "") &&
    (printer.status === "ready" || printer.status === "port_ready")
  ) {
    return true;
  }
  return false;
}

/**
 * Health/availability rank for sorting printer pickers and dropdowns (lower sorts higher):
 * healthy ready native (0) -> ready native with warning (1) -> agent_busy native (2) ->
 * healthy ready non-native (3) -> ready non-native with warning (4) -> agent_busy non-native (5) ->
 * busy (6) -> unknown (7) -> stopped/blocking (8) -> offline (9).
 */
export function printerHealthScore(printer: PrinterStatusTarget): number {
  const info = resolveDeviceStateInfo(printer);
  const native = isNativePrinterLike(printer);
  const warn = printerHasSortWarning(printer);

  if (info.state === "ready") {
    if (native) return warn ? 1 : 0;
    return warn ? 4 : 3;
  }
  if (info.state === "agent_busy") return native ? 2 : 5;
  if (info.state === "busy") return 6;
  if (info.state === "unknown") return 7;
  if (info.state === "stopped") return 8;
  return 9;
}

/** Stable sort placing healthy ready native printers first and stopped/offline devices last (UF-09). */
export function sortPrintersForPicker<T extends PrinterStatusTarget>(printers: readonly T[]): T[] {
  return printers
    .map((printer, index) => ({ printer, index, score: printerHealthScore(printer) }))
    .sort((a, b) => a.score - b.score || a.index - b.index)
    .map((entry) => entry.printer);
}

/** Excludes disabled and `raw_tcp` devices and stably sorts printable printers by availability. */
export function sortPrintablePrinters<T extends PrinterStatusTarget>(
  printers: readonly T[],
): readonly T[] {
  return sortPrintersForPicker(filterEditorPrinters(printers));
}

/**
 * Extracts remaining roll/tape length (`remain_inches`, e.g. VC-500W) or percentage
 * (`remaining_percent`, e.g. QL2) with unified print-dialog display wording (`余 30 cm`, `余 62.5%`).
 */
export function extractSupplyRemainingInfo(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
  unit: DisplayLengthUnit = "mm",
  media?: unknown,
): SupplyRemainingInfo | null {
  if (!printer && !capabilities && !media) return null;
  const capsRec = asRecord(capabilities);
  const loadedRoll = asRecord(capsRec?.loaded_roll);
  const loadedMedia = asRecord(capsRec?.loaded_media);
  const printerCaps = asRecord(printer?.capabilities);
  const printerRoll = asRecord(printerCaps?.loaded_roll);
  const printerMedia = asRecord(printerCaps?.loaded_media);
  const supply = asRecord(printer?.supply);
  const mediaRec = asRecord(media);
  const mediaAppearance = asRecord(mediaRec?.appearance);

  const remainInches = firstFiniteNonNegative([
    mediaRec?.remain_inches,
    mediaAppearance?.remain_inches,
    loadedRoll?.remain_inches,
    capsRec?.remain_inches,
    printerRoll?.remain_inches,
    printerCaps?.remain_inches,
    supply?.remain_inches,
  ]);

  const rawPercent = firstFiniteNonNegative([
    mediaRec?.remaining_percent,
    capsRec?.remaining_percent,
    capsRec?.remain,
    capsRec?.media_remain_percent,
    loadedMedia?.remain_percent,
    loadedMedia?.remaining_percent,
    printerCaps?.remaining_percent,
    printerCaps?.remain,
    printerCaps?.media_remain_percent,
    printerMedia?.remain_percent,
    printerMedia?.remaining_percent,
    supply?.remaining_percent,
    supply?.remain_percent,
    printer?.media_remain_percent,
  ]);
  const remainPercent = rawPercent !== null && rawPercent <= 100 ? rawPercent : null;

  let remainText: string | null = null;
  if (remainInches !== null) {
    if (unit === "in") {
      remainText = t("uPrint.supply.remainLength", {
        length: `${Number(remainInches.toFixed(1))} in`,
      });
    } else {
      const cm = remainInches * 2.54;
      const lenStr =
        Math.round(cm) >= 100 ? `${Number((cm / 100).toFixed(2))} m` : `${Math.round(cm)} cm`;
      remainText = t("uPrint.supply.remainLength", { length: lenStr });
    }
  } else if (remainPercent !== null) {
    remainText = t("uPrint.supply.remainPercent", {
      percent: Number(remainPercent.toFixed(1)),
    });
  }
  if (!remainText) return null;

  const widthMm = firstFiniteNonNegative([
    mediaRec?.width_mm,
    loadedRoll?.nominal_width_mm,
    loadedMedia?.width_mm,
    printerRoll?.nominal_width_mm,
    printerMedia?.width_mm,
    printer?.media_width_mm,
  ]);
  const widthPrefix =
    widthMm !== null && widthMm > 0
      ? `${formatDisplayLength(widthMm, unit)} ${unit === "in" ? "in" : "mm"}`
      : null;

  const low =
    capsRec?.low_media_warning === true ||
    loadedRoll?.low_media_warning === true ||
    printerCaps?.low_media_warning === true ||
    printerRoll?.low_media_warning === true ||
    supply?.low_media_warning === true ||
    (remainPercent !== null && remainPercent <= 15);

  return {
    summary: widthPrefix ? `${widthPrefix} · ${remainText}` : remainText,
    remainText,
    low,
  };
}

/** Formats reported remaining supply text (`余 30 cm` / `余 72%`) or `null` when unavailable. */
export function formatSupplyRemain(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
  media?: unknown,
  unit: DisplayLengthUnit = "mm",
): string | null {
  return extractSupplyRemainingInfo(printer, capabilities, unit, media)?.remainText ?? null;
}

export const REGISTERED_WIDTH_MISMATCH_WARNING = "装载与登记带宽不符";

const REGISTERED_WIDTH_CONFLICT_SNIPPETS: readonly string[] = [
  REGISTERED_WIDTH_MISMATCH_WARNING,
  "装载带宽与任务不符",
  "装载带宽与配置不符",
  "装载带宽与所选不符或不支持",
];

/** Returns true when a warning or backend preview/dispatch error describes a registered-vs-loaded width conflict. */
export function isRegisteredWidthConflictMessage(message: string | null | undefined): boolean {
  if (!message) return false;
  return REGISTERED_WIDTH_CONFLICT_SNIPPETS.some((snippet) => message.includes(snippet));
}

function asPositiveFiniteNumber(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

/**
 * Single source of truth for detecting a discrepancy between a Brother P-touch / Epson
 * printer's live-probed consumable width and its registered `media_width_mm`.
 */
export function hasRegisteredWidthMismatch(
  printer: PrinterStatusTarget | null | undefined,
  capabilities?: unknown,
  media?: unknown,
): boolean {
  if (!printer) return false;
  const capsRec = asRecord(capabilities);
  const warnings = Array.isArray(capsRec?.warnings) ? capsRec.warnings : [];
  if (
    warnings.some(
      (entry) => typeof entry === "string" && entry === REGISTERED_WIDTH_MISMATCH_WARNING,
    )
  ) {
    return true;
  }
  const adapter =
    (typeof capsRec?.adapter === "string" ? capsRec.adapter : null) ??
    (typeof printer.adapter === "string" ? printer.adapter : null);
  if (adapter !== "brother_raster" && adapter !== "epson_labelworks") {
    return false;
  }
  const registeredCode = asPositiveFiniteNumber(printer.media_width_mm);
  if (registeredCode === null) return false;

  const mediaRec = asRecord(media);
  const capLoaded = asRecord(capsRec?.loaded_media);
  const printerCaps = asRecord(printer.capabilities);
  const printerSupply = asRecord(printer.supply);

  if (adapter === "brother_raster") {
    const tubeBay = asRecord(capLoaded?.tube_bay) ?? asRecord(mediaRec?.tube_bay);
    if (tubeBay?.ready === true && registeredCode >= 25 && registeredCode <= 65) {
      return false;
    }
    const observedCode =
      asPositiveFiniteNumber(mediaRec?.media_width_code) ??
      asPositiveFiniteNumber(capLoaded?.media_width_code) ??
      asPositiveFiniteNumber(printerCaps?.media_width_code) ??
      (printerCaps?.source !== "brother_web"
        ? asPositiveFiniteNumber(printerCaps?.media_width_mm)
        : null);
    if (observedCode !== null) {
      return Math.round(observedCode) !== Math.round(registeredCode);
    }
  }

  const observedWidthMm =
    asPositiveFiniteNumber(mediaRec?.width_mm) ??
    asPositiveFiniteNumber(capLoaded?.width_mm) ??
    (adapter === "epson_labelworks"
      ? asPositiveFiniteNumber(printerCaps?.media_width_mm)
      : asPositiveFiniteNumber(printerCaps?.width_mm)) ??
    asPositiveFiniteNumber(printerSupply?.width_mm);
  if (observedWidthMm === null) return false;

  const registeredWidthMm =
    asPositiveFiniteNumber((printer as { tape_width_mm?: unknown }).tape_width_mm) ??
    registeredCode;
  return Math.abs(observedWidthMm - registeredWidthMm) > 0.15;
}
